//! The config folder of another account: the parts of the main account's folder it links to, how
//! `priory accounts add` sets it up, the drift `priory accounts` reports, and when the snapshot
//! file may come from it. See `docs/design/multiple-accounts.md#what-each-folder-must-hold-again`.

use priory_factory::factory::folder_path;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// The parts of the main account's folder that another account's folder links to. Claude Code
/// 2.1.358 reads each one through a link, and writes through the link to `settings.json`.
pub const PARTS: [&str; 7] = [
    "settings.json",
    "CLAUDE.md",
    "skills",
    "agents",
    "commands",
    "plugins",
    "projects",
];

/// The file that holds a folder's login on Linux.
const CREDENTIALS: &str = ".credentials.json";

/// Why the account of `folder` takes no run before Claude Code's first start there finished, and
/// the command that finishes it. Its theme question would wait for a person in a run's tmux.
pub fn first_start(folder: &str) -> String {
    format!(
        "{folder} has not finished Claude Code's first start, whose theme question a run would wait on: run CLAUDE_CONFIG_DIR={folder} claude once and pick a theme"
    )
}

/// What `set_up` made, so a later failure can take it away again.
#[derive(Debug)]
pub struct Made {
    folder: Option<PathBuf>,
    /// Each part it linked.
    pub linked: Vec<&'static str>,
    links: Vec<PathBuf>,
}

impl Made {
    /// Removes each link it made, then the folder if it made it.
    pub fn undo(self) {
        for link in self.links.iter().rev() {
            let _ = fs::remove_file(link);
        }
        if let Some(folder) = self.folder {
            let _ = fs::remove_dir(folder);
        }
    }
}

/// Makes `folder` another account's config folder: creates it for its owner only when it is
/// missing, links each of `PARTS` that `main` holds to it, and writes a `.claude.json` that says
/// Claude Code's first start finished when it has none. It copies nothing of the main folder's
/// login or state. It refuses a folder that holds a
/// credential file or any part it would link, and then changes nothing. After a failure it leaves
/// nothing it made.
pub fn set_up(main: &Path, folder: &Path) -> Result<Made, String> {
    let shown = folder.display();
    let exists = match fs::symlink_metadata(folder) {
        Ok(found) if found.is_dir() => true,
        Ok(_) => return Err(format!("{shown} is not a folder")),
        Err(_) => false,
    };
    if let Some(why) = exposed(folder).filter(|_| exists) {
        return Err(why);
    }
    if fs::symlink_metadata(folder.join(CREDENTIALS)).is_ok() {
        return Err(format!(
            "{shown} holds a {CREDENTIALS}, so it is signed in already: give a new folder, or add its entry to the runner file by hand, and `priory accounts` then lists each part it lacks"
        ));
    }
    let parts: Vec<&'static str> = PARTS
        .into_iter()
        .filter(|part| fs::symlink_metadata(main.join(part)).is_ok())
        .collect();
    if let Some(part) = parts
        .iter()
        .find(|part| fs::symlink_metadata(folder.join(part)).is_ok())
    {
        return Err(format!(
            "{shown} holds {part}, which the link to the main account's would replace: move it away first"
        ));
    }
    let mut made = Made {
        folder: None,
        linked: Vec::new(),
        links: Vec::new(),
    };
    if !exists {
        fs::DirBuilder::new()
            .mode(0o700)
            .create(folder)
            .map_err(|error| format!("cannot create {shown}: {error}"))?;
        made.folder = Some(folder.to_owned());
    }
    for part in parts {
        let link = folder.join(part);
        if let Err(error) = std::os::unix::fs::symlink(main.join(part), &link) {
            made.undo();
            return Err(format!("cannot link {}: {error}", link.display()));
        }
        made.linked.push(part);
        made.links.push(link);
    }
    let config = folder.join(".claude.json");
    if fs::symlink_metadata(&config).is_err() {
        let written = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&config)
            .and_then(|mut file| {
                use std::io::Write;
                writeln!(file, "{{\"{}\": true}}", super::readings::ONBOARDED)
            });
        if let Err(error) = written {
            let _ = fs::remove_file(&config);
            made.undo();
            return Err(format!("cannot write {}: {error}", config.display()));
        }
        made.links.push(config);
    }
    Ok(made)
}

/// Why the folder `folder` may not hold a login, if it may not: another user owns it, or its group
/// or others can open it.
pub fn exposed(folder: &Path) -> Option<String> {
    let found = fs::metadata(folder).ok()?;
    let shown = folder.display();
    if found.uid() != priory_runtime::peer::own_uid() {
        return Some(format!(
            "{shown} belongs to another user: give a folder of your own"
        ));
    }
    let mode = found.mode() & 0o777;
    (mode & 0o077 != 0).then(|| {
        format!("{shown} is open to its group or others (mode {mode:o}): run chmod 700 {shown}")
    })
}

/// Each part of `PARTS` that `main` holds and `folder` no longer links to it, with what it is now.
/// It changes nothing.
pub fn drift(main: &Path, folder: &Path) -> Vec<String> {
    PARTS
        .into_iter()
        .filter_map(|part| {
            let target = main.join(part);
            fs::symlink_metadata(&target).ok()?;
            let link = folder.join(part);
            let Ok(found) = fs::symlink_metadata(&link) else {
                return Some(format!(
                    "{part} is missing, not a link to {}",
                    target.display()
                ));
            };
            if !found.file_type().is_symlink() {
                let what = if found.is_dir() { "a folder" } else { "a file" };
                return Some(format!(
                    "{part} is {what}, not a link to {}",
                    target.display()
                ));
            }
            let to = folder.join(fs::read_link(&link).ok()?);
            let same = match (fs::canonicalize(&to), fs::canonicalize(&target)) {
                (Ok(to), Ok(target)) => to == target,
                _ => to == target,
            };
            (!same).then(|| {
                format!(
                    "{part} links to {}, not to {}",
                    to.display(),
                    target.display()
                )
            })
        })
        .collect()
}

/// Whether the settings of `folder` name a status line command, which then runs in its sessions.
pub fn runs_status_line(folder: &Path) -> bool {
    fs::read_to_string(folder.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|settings| {
            settings
                .get("statusLine")
                .is_some_and(|line| !line.is_null())
        })
}

/// Why the snapshot file `text` does not count for the main account, whose folder is `main`, if it
/// does not. It names the folder it came from in `config_dir`, empty for `~/.claude`. One that
/// names none counts unless one of `others` runs a status line too, which may have written it.
pub fn not_main(text: &str, main: &str, others: &[PathBuf]) -> Option<String> {
    let named = serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|snapshot| snapshot.get("config_dir")?.as_str().map(str::to_owned));
    match named {
        Some(dir) => {
            let dir = if dir.is_empty() { "~/.claude".to_owned() } else { dir };
            (folder_path(&dir) != folder_path(main))
                .then(|| format!("comes from {dir}, not the main account's folder, {main}"))
        }
        None => others.iter().find(|other| runs_status_line(other)).map(|other| {
            format!(
                "names no config_dir, and {} runs a status line too: make the status line write config_dir from $CLAUDE_CONFIG_DIR",
                other.display()
            )
        }),
    }
}
