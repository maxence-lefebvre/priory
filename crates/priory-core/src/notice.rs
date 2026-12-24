//! The budget notice (docs/daemon/health.md): a run whose step spent most of its `budget` hears it
//! once, through the `PreToolUse` hook, so it wraps up before the budget ends it.

use priory_runtime::{jail, runtime};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// The share of a step's budget at which its run hears how much is left.
pub(crate) const SHARE: f64 = 0.8;

/// The hook's line: `{"budget": {"session": ...}}`. The hook sends it again with `"heard": true`
/// once it shows the notice, and the daemon takes the notice only then, so a late answer loses nothing.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Line {
    pub budget: Asked,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Asked {
    pub session: String,
    #[serde(default)]
    pub heard: bool,
}

/// The file that holds the notice for the hook of `session` under `home`. Its presence tells the
/// hook to ask, so a call costs no socket round trip without it.
pub fn marker(home: &Path, session: &str) -> PathBuf {
    jail::news_dir(home, session).join("budget")
}

/// What the run hears once its step spent `spent` of `budget` dollars.
pub(crate) fn text(spent: f64, budget: f64) -> String {
    format!(
        "Priory: this step spent ${spent:.2} of its ${budget:.2} budget. Wrap up: commit what works, then send your result before the budget ends the run."
    )
}

/// Records that `run` heard its notice, and says whether this is the first time. The record
/// outlives a daemon restart, so a run hears its notice once.
pub(crate) fn first(db: &Connection, run: i64) -> rusqlite::Result<bool> {
    let changed = db.execute("INSERT OR IGNORE INTO notices (run) VALUES (?1)", [run])?;
    Ok(changed == 1)
}

/// Leaves `text` for the hook of `session`. Best effort: a notice that cannot be written is lost.
pub(crate) fn leave(session: &str, text: &str) {
    let marker = marker(&runtime::home(), session);
    if let Some(folder) = marker.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::write(marker, text);
}

/// The hook's answer: the notice left for the live run of `asked.session`, or an empty text. A
/// heard line takes it, so it shows once.
pub(crate) fn taken(db: &Connection, asked: &Asked) -> rusqlite::Result<Result<String, String>> {
    // Only a live run's session names a folder: the caller's may be any text.
    let live: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM runs WHERE session = ?1 AND ended IS NULL)",
        [&asked.session],
        |row| row.get(0),
    )?;
    if !live {
        return Ok(Ok(String::new()));
    }
    let marker = marker(&runtime::home(), &asked.session);
    if asked.heard {
        let _ = std::fs::remove_file(marker);
        return Ok(Ok(String::new()));
    }
    Ok(Ok(std::fs::read_to_string(&marker).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_hears_its_notice_once_and_the_record_outlives_the_daemon() {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:a', 'build', 'implement', 'running', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
             INSERT INTO runs (task, step, agent, tmux, session, harness)
             VALUES (1, 'implement', 'implementer', 'priory-1', 's', 'claude-code');",
        )
        .unwrap();
        assert!(first(&db, 1).unwrap());
        assert!(!first(&db, 1).unwrap(), "the same daemon sends it once");
        let noticed: i64 = db
            .query_row("SELECT count(*) FROM notices WHERE run = 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(noticed, 1);
        // A restarted daemon starts with no memory of the run, and reads the same row.
        assert!(!first(&db, 1).unwrap(), "a restart does not send it again");
    }
}
