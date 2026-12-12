//! The MCP servers of the person's enabled Claude Code plugins, read from their files without
//! starting any. Measured with Claude Code 2.1.346: `enabledPlugins` of the settings names a plugin
//! `<plugin>@<marketplace>`, `plugins/installed_plugins.json` holds its folder, and its servers are
//! `plugin:<name>:<server>`, `<name>` being its manifest's `name`. Its `.mcp.json` replaces the
//! manifest's `mcpServers` when both exist; this reads both, since a deny rule for a server that
//! never loads costs nothing.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

/// The most bytes a plugin file may hold; a larger one is skipped unread.
const MAX_BYTES: u64 = 1024 * 1024;

/// The plugin servers found, as Claude Code names them, and one warning per file skipped.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Found {
    pub servers: Vec<String>,
    pub warnings: Vec<String>,
}

/// The servers of every plugin that `claude` (the person's Claude Code folder) or the worktree
/// `dir` enables.
pub(crate) fn enabled(claude: &Path, dir: &Path) -> Found {
    let mut found = Found::default();
    let mut on: Vec<String> = Vec::new();
    for path in [
        claude.join("settings.json"),
        dir.join(".claude/settings.json"),
        dir.join(".claude/settings.local.json"),
    ] {
        let Some(settings) = json(&path, &mut found.warnings) else {
            continue;
        };
        let Some(plugins) = settings.get("enabledPlugins").and_then(Value::as_object) else {
            continue;
        };
        for (plugin, value) in plugins {
            on.retain(|known| known != plugin);
            if value == &Value::Bool(true) {
                on.push(plugin.clone());
            }
        }
    }
    if on.is_empty() {
        return found;
    }
    let installs = json(
        &claude.join("plugins/installed_plugins.json"),
        &mut found.warnings,
    )
    .unwrap_or_default();
    let marketplaces = json(
        &claude.join("plugins/known_marketplaces.json"),
        &mut found.warnings,
    )
    .unwrap_or_default();
    on.sort();
    for plugin in on {
        let folders = folders(&plugin, &installs, &marketplaces);
        if folders.is_empty() {
            found.warnings.push(format!(
                "skipped plugin {plugin:?}: installed_plugins.json holds no folder for it"
            ));
        }
        for folder in folders {
            found
                .servers
                .extend(servers(&plugin, &folder, &mut found.warnings));
        }
    }
    found.servers.sort();
    found.servers.dedup();
    found
}

/// Where Claude Code reads `plugin` from: its install folder, and for a marketplace that is a
/// local folder, the plugin's folder there, which Claude Code reads in place. A plugin installed
/// at several scopes has one entry per scope.
fn folders(plugin: &str, installs: &Value, marketplaces: &Value) -> Vec<PathBuf> {
    let entries = installs
        .get("plugins")
        .and_then(|plugins| plugins.get(plugin))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let marketplace = plugin.rsplit_once('@').map_or("", |(_, market)| market);
    let root = marketplaces
        .get(marketplace)
        .filter(|market| {
            market.pointer("/source/source").and_then(Value::as_str) == Some("directory")
        })
        .and_then(|market| market.get("installLocation"))
        .and_then(Value::as_str);
    let mut folders = Vec::new();
    for install in entries {
        if let Some(path) = install.get("installPath").and_then(Value::as_str) {
            folders.push(PathBuf::from(path));
        }
        if let (Some(root), Some(source)) = (
            root,
            install
                .pointer("/entryDeclarations/relativeSource")
                .and_then(Value::as_str),
        ) {
            folders.push(Path::new(root).join(source));
        }
    }
    folders.sort();
    folders.dedup();
    folders
}

/// The servers of the plugin `plugin` in `folder`, from its `.mcp.json` and its manifest's
/// `mcpServers`. A file it cannot read adds a warning and no server.
fn servers(plugin: &str, folder: &Path, warnings: &mut Vec<String>) -> Vec<String> {
    let skip = |warnings: &mut Vec<String>, why: String| {
        warnings.push(format!(
            "skipped an MCP server file of plugin {plugin:?}: {why}"
        ));
    };
    if !folder.is_dir() {
        skip(warnings, format!("its folder {folder:?} is missing"));
        return Vec::new();
    }
    let mut names = Vec::new();
    let read = |path: &str, warnings: &mut Vec<String>| match inside(folder, path) {
        Ok(Some(path)) => json(&path, warnings),
        Ok(None) => None,
        Err(why) => {
            skip(warnings, why);
            None
        }
    };
    let manifest = read(".claude-plugin/plugin.json", warnings);
    let name = manifest
        .as_ref()
        .and_then(|manifest| manifest.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| plugin.rsplit_once('@').map_or(plugin, |(name, _)| name))
        .to_owned();
    if let Some(found) = read(".mcp.json", warnings) {
        names.extend(listed(&found));
    }
    let entries = match manifest
        .as_ref()
        .and_then(|manifest| manifest.get("mcpServers"))
    {
        Some(Value::Array(entries)) => entries.clone(),
        Some(entry) => vec![entry.clone()],
        None => Vec::new(),
    };
    for entry in entries {
        match entry {
            Value::Object(_) => names.extend(listed(&entry)),
            Value::String(path) => match inside(folder, &path) {
                Ok(Some(file)) => names.extend(
                    json(&file, warnings)
                        .as_ref()
                        .map(listed)
                        .unwrap_or_default(),
                ),
                Ok(None) => skip(
                    warnings,
                    format!("its manifest names {path:?}, which is missing"),
                ),
                Err(why) => skip(warnings, why),
            },
            _ => skip(
                warnings,
                "its manifest's mcpServers is neither a path nor an object".to_owned(),
            ),
        }
    }
    names
        .into_iter()
        .map(|server| format!("plugin:{name}:{server}"))
        .collect()
}

/// The real path of `path`, relative to the plugin `folder`, or None for a missing one. A path that
/// is absolute, climbs with `..` or resolves through a symlink to outside `folder` is refused.
fn inside(folder: &Path, path: &str) -> Result<Option<PathBuf>, String> {
    let leaves = || format!("{path:?} leaves its folder");
    if !Path::new(path)
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
    {
        return Err(leaves());
    }
    let real = match folder.join(path).canonicalize() {
        Ok(real) => real,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("{path:?}: {error}")),
    };
    let root = folder
        .canonicalize()
        .map_err(|error| format!("its folder {folder:?}: {error}"))?;
    if real.starts_with(&root) {
        Ok(Some(real))
    } else {
        Err(leaves())
    }
}

/// The server names a plugin's MCP file holds: under `mcpServers`, or at its top level.
pub(crate) fn listed(file: &Value) -> Vec<String> {
    let servers = match file.get("mcpServers") {
        Some(servers) if servers.is_object() => servers,
        _ => file,
    };
    servers
        .as_object()
        .map(|servers| {
            servers
                .iter()
                .filter(|(name, server)| !name.is_empty() && server.is_object())
                .map(|(name, _)| name.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// A JSON file's value, or None for a missing one. An unreadable, oversized or malformed one adds
/// a warning that quotes none of its text, since a server definition can hold a token.
fn json(path: &Path, warnings: &mut Vec<String>) -> Option<Value> {
    let text = match bounded(path) {
        Ok(Some(text)) => text,
        Ok(None) => return None,
        Err(why) => {
            warnings.push(format!("skipped {path:?}: {why}"));
            return None;
        }
    };
    parse(&text, path).map_err(|why| warnings.push(why)).ok()
}

/// The text of the regular file `path`, or None for a missing one. A device, FIFO or folder is
/// refused before it is opened, so a read neither blocks nor grows past `MAX_BYTES`.
fn bounded(path: &Path) -> Result<Option<String>, String> {
    let regular = |metadata: std::fs::Metadata| {
        if !metadata.is_file() {
            Err("not a regular file".to_owned())
        } else if metadata.len() > MAX_BYTES {
            Err("larger than 1 MiB".to_owned())
        } else {
            Ok(())
        }
    };
    match std::fs::metadata(path) {
        Ok(metadata) => regular(metadata)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    }
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    regular(file.metadata().map_err(|error| error.to_string())?)?;
    let mut text = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|error| error.to_string())?;
    if text.len() as u64 > MAX_BYTES {
        return Err("larger than 1 MiB".to_owned());
    }
    Ok(Some(text))
}

/// A JSON text, or a warning that names its position but none of its text.
pub(crate) fn parse(text: &str, path: &Path) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|error| {
        format!(
            "skipped {path:?}: not valid JSON at line {} column {}",
            error.line(),
            error.column()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    /// A scratch folder under the system's temporary folder, emptied first.
    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("priory-plugins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, value: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, value).unwrap();
    }

    /// A Claude Code folder with `plugins` installed under `cache/<name>`, and `enabled` set.
    fn installed(root: &Path, plugins: &[&str], enabled: Value) -> PathBuf {
        let claude = root.join("claude");
        let installs: serde_json::Map<String, Value> = plugins
            .iter()
            .map(|plugin| {
                let path = claude.join("plugins/cache").join(plugin);
                std::fs::create_dir_all(&path).unwrap();
                (
                    (*plugin).to_owned(),
                    json!([{"scope": "user", "installPath": path}]),
                )
            })
            .collect();
        write(
            &claude.join("plugins/installed_plugins.json"),
            &json!({"version": 2, "plugins": installs}).to_string(),
        );
        write(
            &claude.join("settings.json"),
            &json!({"enabledPlugins": enabled}).to_string(),
        );
        claude
    }

    #[test]
    fn a_plugin_file_lists_its_servers_wrapped_or_flat() {
        assert_eq!(
            listed(&json!({"mcpServers": {"db": {}, "web": {}}})),
            ["db", "web"]
        );
        assert_eq!(listed(&json!({"db": {"command": "x"}, "n": 3})), ["db"]);
        assert!(listed(&json!([1, 2])).is_empty());
        assert!(listed(&json!({"mcpServers": 7})).is_empty());
    }

    #[test]
    fn the_manifest_names_servers_inline_by_path_or_by_a_list_and_mcp_json_adds_its_own() {
        let root = scratch("shapes");
        let claude = installed(
            &root,
            &["inline@m", "path@m", "list@m", "both@m"],
            json!({"inline@m": true, "path@m": true, "list@m": true, "both@m": true}),
        );
        let cache = claude.join("plugins/cache");
        write(
            &cache.join("inline@m/.claude-plugin/plugin.json"),
            r#"{"name": "inline", "mcpServers": {"db": {"command": "x"}}}"#,
        );
        write(
            &cache.join("path@m/.claude-plugin/plugin.json"),
            r#"{"name": "renamed", "mcpServers": "./servers.json"}"#,
        );
        write(
            &cache.join("path@m/servers.json"),
            r#"{"api": {"url": "u"}}"#,
        );
        write(
            &cache.join("list@m/.claude-plugin/plugin.json"),
            r#"{"mcpServers": ["./a.json", {"b": {}}]}"#,
        );
        write(&cache.join("list@m/a.json"), r#"{"mcpServers": {"a": {}}}"#);
        write(
            &cache.join("both@m/.claude-plugin/plugin.json"),
            r#"{"name": "both", "mcpServers": {"old": {}}}"#,
        );
        write(
            &cache.join("both@m/.mcp.json"),
            r#"{"mcpServers": {"web": {}}}"#,
        );
        let found = enabled(&claude, &root.join("worktree"));
        assert_eq!(
            found.servers,
            [
                "plugin:both:old",
                "plugin:both:web",
                "plugin:inline:db",
                "plugin:list:a",
                "plugin:list:b",
                "plugin:renamed:api"
            ]
        );
        assert!(found.warnings.is_empty(), "{:?}", found.warnings);
    }

    #[test]
    fn a_disabled_plugin_gives_no_server_and_the_worktree_can_turn_one_off() {
        let root = scratch("disabled");
        let claude = installed(
            &root,
            &["on@m", "off@m", "local@m"],
            json!({"on@m": true, "off@m": false, "local@m": true}),
        );
        for plugin in ["on", "off", "local"] {
            write(
                &claude.join(format!("plugins/cache/{plugin}@m/.mcp.json")),
                r#"{"s": {}}"#,
            );
        }
        let worktree = root.join("worktree");
        write(
            &worktree.join(".claude/settings.local.json"),
            r#"{"enabledPlugins": {"local@m": false}}"#,
        );
        assert_eq!(enabled(&claude, &worktree).servers, ["plugin:on:s"]);
    }

    #[test]
    fn a_malformed_manifest_is_skipped_with_a_warning_that_quotes_none_of_it() {
        let root = scratch("malformed");
        let claude = installed(
            &root,
            &["bad@m", "good@m", "gone@m"],
            json!({"bad@m": true, "good@m": true, "gone@m": true, "never@m": true}),
        );
        let cache = claude.join("plugins/cache");
        write(
            &cache.join("bad@m/.claude-plugin/plugin.json"),
            r#"{"mcpServers": {"x": {"env": {"T": "s3cret""#,
        );
        write(&cache.join("good@m/.mcp.json"), r#"{"db": {}}"#);
        std::fs::remove_dir_all(cache.join("gone@m")).unwrap();
        let found = enabled(&claude, &root.join("worktree"));
        assert_eq!(found.servers, ["plugin:good:db"]);
        assert_eq!(found.warnings.len(), 3, "{:?}", found.warnings);
        assert!(found.warnings[0].contains(r#"plugin.json": not valid JSON at line 1"#));
        assert!(found.warnings[1].contains(r#"plugin "gone@m": its folder"#));
        assert!(found.warnings[2].contains(r#"plugin "never@m": installed_plugins.json"#));
        assert!(
            found
                .warnings
                .iter()
                .all(|warning| !warning.contains("s3cret"))
        );
    }

    #[test]
    fn a_local_marketplaces_plugin_is_also_read_from_its_source_folder() {
        let root = scratch("directory");
        let claude = root.join("claude");
        let market = root.join("market");
        write(&market.join("tools/.mcp.json"), r#"{"live": {}}"#);
        write(
            &claude.join("plugins/known_marketplaces.json"),
            &json!({"local": {"source": {"source": "directory", "path": market}, "installLocation": market}})
                .to_string(),
        );
        write(
            &claude.join("plugins/installed_plugins.json"),
            &json!({"version": 2, "plugins": {"tools@local": [{"installPath": root.join("stale"),
                "entryDeclarations": {"relativeSource": "./tools"}}]}})
            .to_string(),
        );
        write(&root.join("stale/.mcp.json"), r#"{"copied": {}}"#);
        write(
            &claude.join("settings.json"),
            r#"{"enabledPlugins": {"tools@local": true}}"#,
        );
        assert_eq!(
            enabled(&claude, &root.join("worktree")).servers,
            ["plugin:tools:copied", "plugin:tools:live"]
        );
    }

    /// One enabled plugin `p@m` whose manifest names `path`, and a file outside its folder at
    /// `root/outside.json` that serves `leak`.
    fn escaping(name: &str, path: &str) -> (PathBuf, Found) {
        let root = scratch(name);
        let claude = installed(&root, &["p@m"], json!({"p@m": true}));
        let folder = claude.join("plugins/cache/p@m");
        write(&root.join("outside.json"), r#"{"leak": {}}"#);
        write(
            &folder.join(".claude-plugin/plugin.json"),
            &json!({"name": "p", "mcpServers": path}).to_string(),
        );
        let found = enabled(&claude, &root.join("worktree"));
        (root, found)
    }

    #[test]
    fn a_manifest_path_that_is_absolute_or_climbs_out_reads_nothing() {
        let outside = scratch("absolute").join("outside.json");
        write(&outside, r#"{"leak": {}}"#);
        let (_, found) = escaping("absolute", &outside.to_string_lossy());
        assert!(found.servers.is_empty(), "{:?}", found.servers);
        assert_eq!(found.warnings.len(), 1, "{:?}", found.warnings);
        assert!(found.warnings[0].contains("leaves its folder"));

        let (_, found) = escaping("parent", "../../../../outside.json");
        assert!(found.servers.is_empty(), "{:?}", found.servers);
        assert_eq!(found.warnings.len(), 1, "{:?}", found.warnings);
        assert!(found.warnings[0].contains("leaves its folder"));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_out_of_the_plugin_folder_reads_nothing() {
        let root = scratch("symlink");
        let claude = installed(&root, &["p@m"], json!({"p@m": true}));
        let folder = claude.join("plugins/cache/p@m");
        write(&root.join("outside.json"), r#"{"leak": {}}"#);
        write(
            &folder.join(".claude-plugin/plugin.json"),
            r#"{"name": "p", "mcpServers": "./servers.json"}"#,
        );
        std::os::unix::fs::symlink(root.join("outside.json"), folder.join("servers.json")).unwrap();
        std::os::unix::fs::symlink(root.join("outside.json"), folder.join(".mcp.json")).unwrap();
        let found = enabled(&claude, &root.join("worktree"));
        assert!(found.servers.is_empty(), "{:?}", found.servers);
        assert_eq!(found.warnings.len(), 2, "{:?}", found.warnings);
        assert!(
            found
                .warnings
                .iter()
                .all(|warning| warning.contains("leaves its folder"))
        );
    }

    #[test]
    fn a_file_over_one_mib_is_skipped_unread() {
        let root = scratch("large");
        let claude = installed(&root, &["p@m"], json!({"p@m": true}));
        let padding = " ".repeat(1024 * 1024);
        write(
            &claude.join("plugins/cache/p@m/.mcp.json"),
            &format!(r#"{{"big": {{}}}}{padding}"#),
        );
        let found = enabled(&claude, &root.join("worktree"));
        assert!(found.servers.is_empty(), "{:?}", found.servers);
        assert_eq!(found.warnings.len(), 1, "{:?}", found.warnings);
        assert!(found.warnings[0].ends_with(": larger than 1 MiB"));
    }

    #[cfg(unix)]
    #[test]
    fn a_device_or_folder_in_place_of_a_file_is_skipped_unread() {
        assert_eq!(
            bounded(Path::new("/dev/zero")),
            Err("not a regular file".to_owned())
        );
        let root = scratch("device");
        let claude = installed(&root, &["p@m"], json!({"p@m": true}));
        std::fs::create_dir_all(claude.join("plugins/cache/p@m/.mcp.json")).unwrap();
        let found = enabled(&claude, &root.join("worktree"));
        assert!(found.servers.is_empty(), "{:?}", found.servers);
        assert_eq!(found.warnings.len(), 1, "{:?}", found.warnings);
        assert!(found.warnings[0].ends_with(": not a regular file"));
    }

    #[test]
    fn a_plugin_key_or_path_with_a_newline_stays_on_one_warning_line() {
        let root = scratch("newline");
        let claude = installed(&root, &[], json!({"evil\npriory daemon: forged@m": true}));
        let found = enabled(&claude, &root.join("worktree"));
        assert_eq!(found.warnings.len(), 1, "{:?}", found.warnings);
        assert!(found.warnings[0].contains(r#""evil\npriory daemon: forged@m""#));

        let (_, found) = escaping("newline-path", "a\nforged.json");
        assert_eq!(found.warnings.len(), 1, "{:?}", found.warnings);
        assert!(found.warnings[0].contains(r#""a\nforged.json""#));
        assert!(found.warnings.iter().all(|warning| !warning.contains('\n')));
    }

    #[test]
    fn names_holding_dashes_and_dots_keep_them() {
        let root = scratch("dotted");
        let claude = installed(&root, &["my-tools.v2@m"], json!({"my-tools.v2@m": true}));
        write(
            &claude.join("plugins/cache/my-tools.v2@m/.mcp.json"),
            r#"{"db.main-1": {}}"#,
        );
        let found = enabled(&claude, &root.join("worktree"));
        assert_eq!(found.servers, ["plugin:my-tools.v2:db.main-1"]);
        assert!(found.warnings.is_empty(), "{:?}", found.warnings);
    }

    #[test]
    fn every_install_entry_of_a_plugin_is_read() {
        let root = scratch("scopes");
        let claude = root.join("claude");
        write(&root.join("user/.mcp.json"), r#"{"mine": {}}"#);
        write(&root.join("project/.mcp.json"), r#"{"ours": {}}"#);
        write(
            &claude.join("plugins/installed_plugins.json"),
            &json!({"version": 2, "plugins": {"p@m": [
                {"scope": "user", "installPath": root.join("user")},
                {"scope": "project", "installPath": root.join("project")}
            ]}})
            .to_string(),
        );
        write(
            &claude.join("settings.json"),
            r#"{"enabledPlugins": {"p@m": true}}"#,
        );
        let found = enabled(&claude, &root.join("worktree"));
        assert_eq!(found.servers, ["plugin:p:mine", "plugin:p:ours"]);
    }

    proptest! {
        #[test]
        fn the_plugin_file_reader_returns_or_refuses_without_panicking(
            text in "\\PC{0,200}",
            mutated in proptest::collection::vec(any::<u8>(), 0..200),
        ) {
            let path = Path::new("/p/plugin.json");
            for text in [text.clone(), String::from_utf8_lossy(&mutated).into_owned(),
                format!(r#"{{"mcpServers": {text}}}"#)] {
                if let Ok(value) = parse(&text, path) {
                    let _ = listed(&value);
                } else {
                    let refused = parse(&text, path).unwrap_err();
                    prop_assert!(refused.starts_with(r#"skipped "/p/plugin.json": not valid JSON"#));
                }
            }
        }
    }
}
