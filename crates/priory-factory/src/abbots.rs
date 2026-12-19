//! `abbots/<name>.toml`: a named agent with a face that works one lane and owns its triggers.
//! [abbots.md](../../../docs/design/abbots.md) explains it.

use crate::factory::{Factory, Harness, Loaded, Problem, Session};
use crate::rules::problem;
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The label every task of an abbot carries, with the abbot's id as its value.
pub const LABEL: &str = "abbot";

/// The largest avatar, in bytes.
pub const AVATAR_LIMIT: u64 = 64 * 1024;

/// `abbots/<name>.toml` or `.yaml`: an abbot. The file name is its id.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "abbot")]
pub struct Abbot {
    /// The name views show, such as `Wren`.
    #[schemars(length(min = 1))]
    pub name: String,
    /// A square PNG or SVG in the factory folder, at most 64 KB, relative to the factory folder.
    /// Unset, views draw the name's first letter.
    pub avatar: Option<PathBuf>,
    /// What the abbot does, in one line.
    pub description: Option<String>,
    /// The `claude-code` agent with `session = "shared"` that speaks for the abbot.
    pub agent: String,
    /// The lane of every task its triggers start, `<team>/<theme>`.
    pub lane: String,
    /// The triggers it owns, by file name. A trigger belongs to one abbot at most.
    #[serde(default)]
    pub triggers: Vec<String>,
}

/// The kind of image an avatar file holds, from its first bytes, or none.
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    let head = head.trim_start_matches('\u{feff}').trim_start();
    (head.starts_with('<') && head.contains("<svg")).then_some("image/svg+xml")
}

/// The id of the abbot that owns `trigger`, if one does.
pub fn owner<'a>(factory: &'a Factory, trigger: &str) -> Option<&'a str> {
    factory
        .abbots
        .iter()
        .find(|(_, abbot)| abbot.value.triggers.iter().any(|name| name == trigger))
        .map(|(id, _)| id.as_str())
}

/// Gives each trigger an abbot owns the abbot's lane, when it names none, and the `abbot` label,
/// when it carries none, so every task it starts has both. `check` refuses the conflicts.
pub(crate) fn tag(factory: &mut Factory) {
    let owned: Vec<(String, String, String)> = factory
        .abbots
        .iter()
        .flat_map(|(id, abbot)| {
            abbot
                .value
                .triggers
                .iter()
                .map(|trigger| (trigger.clone(), id.clone(), abbot.value.lane.clone()))
        })
        .collect();
    for (trigger, id, lane) in owned {
        let Some(trigger) = factory.triggers.get_mut(&trigger) else {
            continue;
        };
        let value = &mut trigger.value;
        value.lane.get_or_insert(lane);
        value
            .labels
            .get_or_insert_with(BTreeMap::new)
            .entry(LABEL.to_owned())
            .or_insert(id);
    }
}

/// The problems of every abbot of `factory`.
pub(crate) fn check(factory: &Factory, problems: &mut Vec<Problem>) {
    // How many abbots list each trigger, each abbot once however often it lists it.
    let mut owners: BTreeMap<&str, usize> = BTreeMap::new();
    for abbot in factory.abbots.values() {
        let listed: std::collections::BTreeSet<&str> =
            abbot.value.triggers.iter().map(String::as_str).collect();
        for name in listed {
            *owners.entry(name).or_default() += 1;
        }
    }
    for (name, trigger) in &factory.triggers {
        let labelled = trigger
            .value
            .labels
            .as_ref()
            .is_some_and(|labels| labels.contains_key(LABEL));
        if labelled && !owners.contains_key(name.as_str()) {
            let message = format!(
                "the trigger sets the label `{LABEL}`, which only an abbot's own triggers carry: list it in the abbot's `triggers` instead"
            );
            problems.push(problem(trigger, trigger.lines.field("labels"), message));
        }
    }
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    for (id, abbot) in &factory.abbots {
        let at = |field: &str| abbot.lines.field(field);
        if !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            || id.starts_with('-')
        {
            problems.push(problem(
                abbot,
                None,
                format!("the abbot's id `{id}` is not lowercase letters, digits and hyphens"),
            ));
        }
        check_agent(factory, abbot, problems);
        if !crate::lanes::well_formed(&abbot.value.lane) {
            let message = format!("`lane` is `{}`, not `<team>/<theme>`", abbot.value.lane);
            problems.push(problem(abbot, at("lane"), message));
        }
        let mut listed = std::collections::BTreeSet::new();
        for name in &abbot.value.triggers {
            if !listed.insert(name.as_str()) {
                let message = format!("`triggers` lists `{name}` twice");
                problems.push(problem(abbot, at("triggers"), message));
                continue;
            }
            let Some(trigger) = factory.triggers.get(name) else {
                let message = format!("`triggers` names `{name}`, which does not exist");
                problems.push(problem(abbot, at("triggers"), message));
                continue;
            };
            if let Some(other) = seen.insert(name, id) {
                let message = format!("the trigger `{name}` belongs to the abbot `{other}` too");
                problems.push(problem(abbot, at("triggers"), message));
            }
            // `tag` filled an unset lane with the abbot's, so a different lane is the trigger's own.
            let lane = trigger.value.lane.as_ref();
            if let Some(lane) =
                lane.filter(|lane| **lane != abbot.value.lane && owners[&**name] == 1)
            {
                let message = format!(
                    "the trigger `{name}` names lane `{lane}`, but its abbot works `{}`",
                    abbot.value.lane
                );
                problems.push(problem(abbot, at("triggers"), message));
            }
            let label = trigger
                .value
                .labels
                .as_ref()
                .and_then(|labels| labels.get(LABEL));
            // With two owners, `tag` labelled it for the first, and the line above reports that.
            if let Some(label) = label.filter(|label| *label != id && owners[&**name] == 1) {
                let message = format!(
                    "the trigger `{name}` sets the label `{LABEL}={label}`, which is not this abbot"
                );
                problems.push(problem(abbot, at("triggers"), message));
            }
        }
        if let Some(avatar) = &abbot.value.avatar
            && let Err(why) = read_avatar(&factory.dir, avatar)
        {
            problems.push(problem(abbot, at("avatar"), why));
        }
    }
}

fn check_agent(factory: &Factory, abbot: &Loaded<Abbot>, problems: &mut Vec<Problem>) {
    let name = &abbot.value.agent;
    let at = abbot.lines.field("agent");
    let why = match factory.agents.get(name).map(|agent| &agent.value) {
        None => format!("`agent` names `{name}`, which does not exist"),
        Some(agent) if !matches!(agent.harness, Harness::ClaudeCode) => format!(
            "`agent` names `{name}`, a {} agent: an abbot's agent runs Claude Code",
            agent.harness.name()
        ),
        Some(agent) if !matches!(agent.session, Session::Shared) => format!(
            "`agent` names `{name}`, whose session is per-task: an abbot's agent needs `session = \"shared\"`"
        ),
        Some(_) => return,
    };
    problems.push(problem(abbot, at, why));
}

/// The avatar's bytes and content type, or why not. The path must be relative, its last part must
/// not be a symlink, and the file it opened must sit under `dir`'s canonical path, read back from
/// the open handle so a folder swapped for a symlink after the path check is caught. The file must
/// be regular, at most 64 KB, and a PNG or SVG. Serve calls it on every read, so a file swapped
/// since load is checked. Off Linux and macOS, where the handle's path cannot be read, it refuses.
pub fn read_avatar(dir: &Path, avatar: &Path) -> Result<(Vec<u8>, &'static str), String> {
    use std::io::Read;
    let shown = avatar.display();
    let outside = || format!("`avatar` is {shown}, which is outside the factory folder");
    if avatar.is_absolute() {
        return Err(outside());
    }
    let root = dir.canonicalize().map_err(|error| error.to_string())?;
    let path = dir
        .join(avatar)
        .canonicalize()
        .map_err(|_| format!("`avatar` is {shown}, which does not exist"))?;
    if !path.starts_with(&root) {
        return Err(outside());
    }
    let file = open_inside(&root, &path)
        .map_err(|error| format!("`avatar` is {shown}: {error}"))?
        .ok_or_else(outside)?;
    if !file.metadata().is_ok_and(|meta| meta.is_file()) {
        return Err(format!("`avatar` is {shown}, which is not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(AVATAR_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("`avatar` is {shown}: {error}"))?;
    if bytes.len() as u64 > AVATAR_LIMIT {
        let size = std::fs::metadata(&path).map_or(AVATAR_LIMIT + 1, |meta| meta.len());
        return Err(format!(
            "`avatar` is {shown}, {} KB, over the 64 KB limit",
            size.div_ceil(1024)
        ));
    }
    match image_type(&bytes) {
        Some(kind) => Ok((bytes, kind)),
        None => Err(format!(
            "`avatar` is {shown}, which is neither a PNG nor an SVG"
        )),
    }
}

/// Opens `path` as `open_plain` does, or none when the opened file is not under `root`.
fn open_inside(root: &Path, path: &Path) -> std::io::Result<Option<std::fs::File>> {
    let file = open_plain(path)?;
    Ok(opened_path(&file)?.starts_with(root).then_some(file))
}

/// Where the open `file` is, from the handle rather than the path it was opened by.
#[cfg(target_os = "linux")]
fn opened_path(file: &std::fs::File) -> std::io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(target_os = "macos")]
fn opened_path(file: &std::fs::File) -> std::io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStringExt;
    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes at most PATH_MAX bytes, NUL included, into `buf`.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    buf.truncate(buf.iter().position(|byte| *byte == 0).unwrap_or(buf.len()));
    Ok(PathBuf::from(std::ffi::OsString::from_vec(buf)))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn opened_path(_: &std::fs::File) -> std::io::Result<PathBuf> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "this platform cannot tell where an opened file is, so the avatar is refused",
    ))
}

/// Opens `path` for reading without following a final symlink, and without waiting on a FIFO.
#[cfg(unix)]
fn open_plain(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(not(unix))]
fn open_plain(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(path)
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn a_folder_swapped_for_a_symlink_after_the_path_check_is_refused() {
        let base = std::env::temp_dir().join(format!("priory-avatar-{}", std::process::id()));
        let (factory, outside) = (base.join("factory"), base.join("outside"));
        std::fs::create_dir_all(factory.join("abbots")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("face.svg"), "<svg/>").unwrap();
        let root = factory.canonicalize().unwrap();
        // The path `read_avatar` checked: inside, until `abbots/` becomes a symlink.
        let checked = root.join("abbots/face.svg");
        std::fs::write(&checked, "<svg/>").unwrap();
        let inside = open_inside(&root, &checked).unwrap();

        std::fs::remove_dir_all(factory.join("abbots")).unwrap();
        std::os::unix::fs::symlink(&outside, factory.join("abbots")).unwrap();
        let swapped = open_inside(&root, &checked).unwrap();

        std::fs::remove_dir_all(&base).unwrap();
        assert!(inside.is_some());
        assert!(swapped.is_none());
    }
}
