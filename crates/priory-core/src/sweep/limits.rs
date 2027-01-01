//! Notes the desk shows as banners: the agents slice limits and folders moved aside.

use priory_runtime::slice;
use std::path::Path;

/// In `<home>`: why the daemon leaves the agents slice's limits alone, or the last time the sweep
/// restored them.
const SLICE: &str = "slice.json";

/// In `<home>`: the last removal that left files elsewhere than it found them.
pub(super) const MOVED: &str = "moved.json";

/// What `SLICE` or `MOVED` keeps for the desk.
#[derive(serde::Serialize, serde::Deserialize)]
struct Noted {
    at: jiff::Timestamp,
    what: String,
    #[serde(default)]
    refused: bool,
}

pub(crate) fn note(home: &Path, name: &str, what: String, refused: bool) {
    eprintln!("priory daemon: {what}");
    let file = home.join(name);
    let at = priory_runtime::clock::wall();
    let json = serde_json::to_vec(&Noted { at, what, refused }).expect("serializes");
    if let Err(error) = std::fs::write(&file, json) {
        eprintln!("priory daemon: recording {}: {error}", file.display());
    }
}

fn noted(home: &Path, name: &str) -> Option<Noted> {
    serde_json::from_slice(&std::fs::read(home.join(name)).ok()?).ok()
}

/// Takes the note in `<home>/<name>` off the desk.
pub(crate) fn clear(home: &Path, name: &str) {
    let file = home.join(name);
    if let Err(error) = std::fs::remove_file(&file)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("priory daemon: removing {}: {error}", file.display());
    }
}

/// Takes a refusal that no longer holds off the desk.
pub(crate) fn clear_refusal(home: &Path) {
    let file = home.join(SLICE);
    if noted(home, SLICE).is_some_and(|noted| noted.refused)
        && let Err(error) = std::fs::remove_file(&file)
    {
        eprintln!("priory daemon: removing {}: {error}", file.display());
    }
}

/// The sweep's check of the agents slice's limits.
pub(crate) struct Limits {
    refused: Option<String>,
    /// It took the slice and has not set its limits yet.
    uncapped: bool,
    failed: bool,
}

impl Limits {
    /// The check of a daemon whose claim of `slice` was `refused`, if it was.
    pub(crate) fn new(slice: &str, home: &Path, refused: Option<String>) -> Self {
        let mut limits = Limits {
            refused: None,
            uncapped: false,
            failed: false,
        };
        if let Some(why) = refused {
            limits.refuse(slice, home, why);
        }
        limits
    }

    /// Says on the desk and in the log, once per reason, why the limits are left alone.
    fn refuse(&mut self, slice: &str, home: &Path, why: String) {
        if self.refused.as_ref() != Some(&why) {
            note(
                home,
                SLICE,
                format!("left the limits of {slice} alone: {why}"),
                true,
            );
            self.refused = Some(why);
        }
    }

    /// Sets the limits of a `slice` this daemon just took, or restores those another process
    /// changed, and says so in the log and on the desk. A check that keeps failing is logged once.
    pub(crate) fn check(&mut self, slice: &str, share: &crate::room::Share, home: &Path) {
        if let Err(why) = slice::claim(slice, home) {
            self.refuse(slice, home, why);
            return;
        }
        if self.refused.take().is_some() {
            eprintln!("priory daemon: took {slice}");
            clear_refusal(home);
            self.uncapped = true;
        }
        let checked = if self.uncapped {
            slice::cap(slice, share.cpu, share.memory).map(|()| None)
        } else {
            slice::restore(slice, share.cpu, share.memory)
        };
        let found = match checked {
            Ok(found) => found,
            Err(error) => {
                if !std::mem::replace(&mut self.failed, true) {
                    eprintln!("priory daemon: checking the limits of {slice}: {error}");
                }
                return;
            }
        };
        self.failed = false;
        self.uncapped = false;
        if let Some(found) = found {
            let what =
                format!("another process set {slice} to {found}; the sweep restored its limits");
            note(home, SLICE, what, false);
        }
    }
}

/// Why the daemon leaves the agents slice's limits alone, or their last restore, for a day.
pub fn slice_banner(home: &Path) -> Option<String> {
    banner(home, SLICE)
}

/// The last removal that left files elsewhere than it found them, for a day.
pub fn moved_banner(home: &Path) -> Option<String> {
    banner(home, MOVED)
}

pub(crate) fn banner(home: &Path, name: &str) -> Option<String> {
    let noted = noted(home, name)?;
    if noted.refused {
        return Some(noted.what);
    }
    let day = jiff::SignedDuration::from_hours(24);
    (noted.at + day > priory_runtime::clock::wall()).then(|| {
        let at = noted.at.round(jiff::Unit::Second).unwrap_or(noted.at);
        format!("{} at {at}", noted.what)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sweep::tests::ignoring_target;
    use priory_runtime::worktrees;
    use std::time::Duration;

    #[test]
    fn a_folder_that_took_a_worktrees_place_is_named_on_the_desk() {
        let mut home = ignoring_target("taken-place");
        let tree = home.task(1, "asleep");
        let found = worktrees::found(&home.dir).remove(0);
        let taken = worktrees::take(&home.dir, &found).unwrap();
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join("theirs"), "x").unwrap();
        let dir = home.dir.clone();
        home.sweeping
            .delete(&dir, taken, found, None, false, Some(1));
        while home.sweeping.busy() {
            home.sweep_tick();
            std::thread::sleep(Duration::from_millis(5));
        }

        assert!(tree.join("a.txt").exists());
        let moved = "what took its place moved to the trash folder";
        let banner = moved_banner(&home.dir).unwrap();
        assert!(banner.contains(moved), "{banner}");
        let reason: String = home
            .db
            .query_row("SELECT reason FROM tasks", [], |row| row.get(0))
            .unwrap();
        assert!(reason.contains(moved), "{reason}");
    }
}
