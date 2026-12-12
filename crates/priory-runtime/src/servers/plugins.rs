//! The MCP servers of the person's enabled Claude Code plugins, read from their files without
//! starting any. Measured with Claude Code 2.1.346: `enabledPlugins` of the settings names a plugin
//! `<plugin>@<marketplace>`, `plugins/installed_plugins.json` holds its folder, and its servers are
//! `plugin:<name>:<server>`, `<name>` being its manifest's `name`. Its `.mcp.json` replaces the
//! manifest's `mcpServers` when both exist; this reads both, since a deny rule for a server that
//! never loads costs nothing.

use std::path::{Path, PathBuf};

use serde_json::Value;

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
                "skipped plugin {plugin}: installed_plugins.json holds no folder for it"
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
/// local folder, the plugin's folder there, which Claude Code reads in place.
fn folders(plugin: &str, installs: &Value, marketplaces: &Value) -> Vec<PathBuf> {
    let Some(install) = installs
        .get("plugins")
        .and_then(|plugins| plugins.get(plugin))
        .and_then(Value::as_array)
        .and_then(|installs| installs.first())
    else {
        return Vec::new();
    };
    let mut folders: Vec<PathBuf> = install
        .get("installPath")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .into_iter()
        .collect();
    let marketplace = plugin.rsplit_once('@').map_or("", |(_, market)| market);
    let source = install
        .get("entryDeclarations")
        .and_then(|entry| entry.get("relativeSource"))
        .and_then(Value::as_str);
    if let Some(market) = marketplaces.get(marketplace)
        && market.pointer("/source/source").and_then(Value::as_str) == Some("directory")
        && let (Some(root), Some(source)) = (
            market.get("installLocation").and_then(Value::as_str),
            source,
        )
    {
        folders.push(Path::new(root).join(source));
    }
    folders
}

/// The servers of the plugin `plugin` in `folder`, from its `.mcp.json` and its manifest's
/// `mcpServers`. A file it cannot read adds a warning and no server.
fn servers(plugin: &str, folder: &Path, warnings: &mut Vec<String>) -> Vec<String> {
    let skip = |warnings: &mut Vec<String>, why: String| {
        warnings.push(format!(
            "skipped an MCP server file of plugin {plugin}: {why}"
        ));
    };
    if !folder.is_dir() {
        skip(
            warnings,
            format!("its folder {} is missing", folder.display()),
        );
        return Vec::new();
    }
    let mut names = Vec::new();
    let manifest = folder.join(".claude-plugin/plugin.json");
    let manifest = json(&manifest, warnings);
    let name = manifest
        .as_ref()
        .and_then(|manifest| manifest.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| plugin.rsplit_once('@').map_or(plugin, |(name, _)| name))
        .to_owned();
    if let Some(found) = json(&folder.join(".mcp.json"), warnings) {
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
            Value::String(path) => match json(&folder.join(&path), warnings) {
                Some(found) => names.extend(listed(&found)),
                None if !folder.join(&path).exists() => {
                    skip(
                        warnings,
                        format!("its manifest names {path}, which is missing"),
                    );
                }
                None => {}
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

/// A JSON file's value, or None for a missing one. An unreadable or malformed one adds a warning
/// that quotes none of its text, since a server definition can hold a token.
fn json(path: &Path, warnings: &mut Vec<String>) -> Option<Value> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            warnings.push(format!("skipped {}: {error}", path.display()));
            return None;
        }
    };
    parse(&text, path).map_err(|why| warnings.push(why)).ok()
}

/// A JSON text, or a warning that names its position but none of its text.
pub(crate) fn parse(text: &str, path: &Path) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|error| {
        format!(
            "skipped {}: not valid JSON at line {} column {}",
            path.display(),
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
        assert!(found.warnings[0].contains("plugin.json: not valid JSON at line 1"));
        assert!(found.warnings[1].contains("plugin gone@m: its folder"));
        assert!(found.warnings[2].contains("plugin never@m: installed_plugins.json"));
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
                    prop_assert!(refused.starts_with("skipped /p/plugin.json: not valid JSON"));
                }
            }
        }
    }
}
