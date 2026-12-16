//! Desktop notifications: `notify-send` with the title of each new next item on the desk that is an
//! ask or an alarm, and of each worker's note, and nothing else, as Web Push sends.

use crate::listing;
use rusqlite::{Connection, OptionalExtension};
use std::io::ErrorKind;
use std::process::{Child, Command, Stdio};

/// The longest title a notification carries, in characters, as Web Push's.
const TITLE: usize = 120;

/// The `notify-send` runs not yet reaped. What was told is in the `notified` table.
#[derive(Default)]
pub(crate) struct Desktop {
    running: Vec<Child>,
    missing: bool,
    /// The program run in place of `notify-send`, for a test.
    program: Option<&'static str>,
}

/// Runs `notify-send` once for the desk's next item, when it is an ask or an alarm not told yet,
/// once for each unread note not told yet, and once for each repeat in `again`. While quiet holds,
/// the next item and the notes count as told and nothing runs.
pub(crate) fn tick(
    db: &Connection,
    desktop: &mut Desktop,
    again: &[String],
) -> rusqlite::Result<()> {
    desktop
        .running
        .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
    let now = crate::stall::clock();
    let quiet = crate::quiet::until(db, now)?.is_some();
    if !quiet {
        for title in again {
            if let Err(error) = send(desktop, title) {
                log(desktop, &error);
            }
        }
    }
    notes(db, desktop, quiet)?;
    let Some(next) = listing::next(db, now)? else {
        return Ok(());
    };
    if next["kind"] != "ask" && next["priority"] != "alarm" {
        return Ok(());
    }
    let told = db.execute(
        "INSERT OR IGNORE INTO notified (kind, item) VALUES (?1, ?2)",
        [next["kind"].to_string(), told_as(db, &next)?],
    )?;
    if told == 0 || quiet {
        return Ok(());
    }
    if let Err(error) = send(desktop, next["title"].as_str().unwrap_or_default()) {
        // A launch that failed told nobody: forget the item so a fixed `notify-send` tells it.
        forget(db, &next)?;
        log(desktop, &error);
    }
    Ok(())
}

/// Tells each unread note of this machine's tasks once, by its title.
fn notes(db: &Connection, desktop: &mut Desktop, quiet: bool) -> rusqlite::Result<()> {
    let untold = db
        .prepare(
            "SELECT seq, data ->> '$.title' FROM inbox
             WHERE type = ?1 AND subject = ?2 AND read IS NULL AND data ->> '$.runner' IS NULL
             AND data ->> '$.title' IS NOT NULL
             AND NOT EXISTS (SELECT 1 FROM notified
               WHERE notified.kind = ?2 AND notified.item = CAST(inbox.seq AS TEXT))
             ORDER BY seq",
        )?
        .query_map([crate::post::REPORT, crate::notes::SOURCE], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (seq, title) in untold {
        let item = seq.to_string();
        db.execute(
            "INSERT OR IGNORE INTO notified (kind, item) VALUES (?1, ?2)",
            [crate::notes::SOURCE, &item],
        )?;
        if !quiet && let Err(error) = send(desktop, &title) {
            // A launch that failed told nobody: forget the note so a fixed `notify-send` tells it.
            db.execute(
                "DELETE FROM notified WHERE kind = ?1 AND item = ?2",
                [crate::notes::SOURCE, &item],
            )?;
            log(desktop, &error);
        }
    }
    Ok(())
}

fn send(desktop: &mut Desktop, title: &str) -> std::io::Result<()> {
    let title: String = title.chars().take(TITLE).collect();
    // `--` keeps a title that starts with `-` from reading as an option.
    let child = Command::new(desktop.program.unwrap_or("notify-send"))
        .args(["--", &title])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    desktop.running.push(child);
    Ok(())
}

fn log(desktop: &mut Desktop, error: &std::io::Error) {
    if error.kind() != ErrorKind::NotFound {
        eprintln!("priory daemon: notify-send: {error}");
    } else if !std::mem::replace(&mut desktop.missing, true) {
        eprintln!("priory daemon: desktop notifications are off: notify-send is not on PATH");
    }
}

fn forget(db: &Connection, next: &serde_json::Value) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM notified WHERE kind = ?1 AND item = ?2",
        [next["kind"].to_string(), told_as(db, next)?],
    )?;
    Ok(())
}

/// The `notified` item of `next`: its id and its ask's revision, or the time it came on the desk,
/// so an ask asked again or a task blocked again is told again, as Web Push tells it.
fn told_as(db: &Connection, next: &serde_json::Value) -> rusqlite::Result<String> {
    let id = &next["id"];
    let when = if next["kind"] == "ask" {
        let revision: Option<i64> = match id {
            serde_json::Value::Number(number) => db.query_row(
                "SELECT revision FROM asks WHERE id = ?1 AND name IS NULL",
                [number.as_i64()],
                |row| row.get(0),
            ),
            _ => db.query_row(
                "SELECT revision FROM asks WHERE name = ?1",
                [id.as_str()],
                |row| row.get(0),
            ),
        }
        .optional()?
        .flatten();
        revision.map(|revision| revision.to_string())
    } else {
        next["since"].as_str().map(str::to_owned)
    };
    Ok(format!("{id}@{}", when.unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_tells_a_note_as_told_and_runs_nothing() {
        let db = crate::state::memory();
        crate::quiet::set(&db, "2999-01-01T00:00:00Z").unwrap();
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES ('n', 'priory.report', 'notify', '2026-12-16T10:00:00Z',
               json_object('line', 'PR 7 is green', 'title', 'PR 7 is green', 'task', 1),
               '[]', 'report')",
            [],
        )
        .unwrap();
        let mut desktop = Desktop::default();

        tick(&db, &mut desktop, &[]).unwrap();

        assert!(desktop.running.is_empty());
        let told: i64 = db
            .query_row(
                "SELECT count(*) FROM notified WHERE kind = 'notify'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(told, 1, "the quiet note never tells later");
    }

    fn told(db: &Connection) -> i64 {
        db.query_row(
            "SELECT count(*) FROM notified WHERE kind = 'notify'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn a_note_whose_notify_send_fails_is_told_once_it_runs() {
        let db = crate::state::memory();
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES ('n', 'priory.report', 'notify', '2026-12-16T10:00:00Z',
               json_object('line', 'PR 7 is green', 'title', 'PR 7 is green', 'task', 1),
               '[]', 'report')",
            [],
        )
        .unwrap();
        let mut desktop = Desktop {
            program: Some("/nonexistent/notify-send"),
            ..Desktop::default()
        };

        tick(&db, &mut desktop, &[]).unwrap();

        assert_eq!(told(&db), 0, "a failed launch keeps the note untold");
        desktop.program = Some("true");
        tick(&db, &mut desktop, &[]).unwrap();
        assert_eq!(told(&db), 1);
        assert_eq!(desktop.running.len(), 1);
    }

    #[test]
    fn a_titleless_notify_report_from_before_the_tool_tells_nothing_and_stops_nothing() {
        let db = crate::state::memory();
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES ('n', 'priory.report', 'notify', '2026-12-16T10:00:00Z',
               json_object('line', 'backup done'), '[]', 'report')",
            [],
        )
        .unwrap();
        let mut desktop = Desktop {
            program: Some("true"),
            ..Desktop::default()
        };

        tick(&db, &mut desktop, &[]).unwrap();

        assert_eq!(told(&db), 0);
    }
}
