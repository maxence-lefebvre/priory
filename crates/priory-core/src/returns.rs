//! What came back from a fold: when a cause clears, each item it folded that is still there is
//! marked with the cause and the time, so a person sees what returned and why.

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// How long a return shows, unless its item leaves the desk or someone acknowledges it first.
const SHOWN: jiff::SignedDuration = jiff::SignedDuration::from_hours(24);

/// A folded item as `fold_members` keeps it: its cause, the cause's line, and its kind and id.
type Member = (String, String, String, String);

/// Records what each cause folds now, and marks each item whose cause cleared since the last pass
/// as returned at `now`. It writes only when what the causes fold changed.
pub(crate) fn tick(db: &Connection, now: jiff::Timestamp) -> rusqlite::Result<()> {
    let causes = crate::suppress::causes(db)?;
    let folded: BTreeSet<Member> = causes
        .iter()
        .flat_map(|cause| {
            cause.folds.iter().map(|(kind, item)| {
                (
                    cause.id.clone(),
                    cause.line.clone(),
                    (*kind).to_owned(),
                    item.clone(),
                )
            })
        })
        .collect();
    let kept: BTreeSet<Member> = db
        .prepare_cached("SELECT cause, line, kind, item FROM fold_members")?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    if folded == kept {
        return Ok(());
    }
    let holding: BTreeSet<&str> = causes.iter().map(|cause| cause.id.as_str()).collect();
    let at = now.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    // Immediate, so a write never fails to upgrade a read lock another process holds.
    let tx = rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Immediate)?;
    for (cause, line, kind, item) in kept.difference(&folded) {
        // An item that left its fold while the cause holds, such as a task that started, did not
        // come back.
        if holding.contains(cause.as_str()) {
            continue;
        }
        tx.execute(
            "INSERT INTO fold_returns (kind, item, cause, line, at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (kind, item) DO UPDATE SET cause = ?3, line = ?4, at = ?5",
            params![kind, item, cause, line, at],
        )?;
    }
    for (_, _, kind, item) in &folded {
        tx.execute(
            "DELETE FROM fold_returns WHERE kind = ?1 AND item = ?2",
            params![kind, item],
        )?;
    }
    let shown = (now - SHOWN).strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    tx.execute("DELETE FROM fold_returns WHERE at < ?1", [shown])?;
    tx.execute("DELETE FROM fold_members", [])?;
    for (cause, line, kind, item) in &folded {
        tx.execute(
            "INSERT INTO fold_members (cause, line, kind, item) VALUES (?1, ?2, ?3, ?4)",
            params![cause, line, kind, item],
        )?;
    }
    tx.commit()
}

/// Gives each item of `items` that came back from a fold `returned`, its `cause` and `at`, and
/// returns the desk's `returned`: one entry per cause, with its `line`, its latest `at` and its
/// `items`, each as `kind`, `id` and `task`. A return shows for 24 hours, until its item leaves the desk,
/// or until someone acknowledges it.
pub(crate) fn mark(
    db: &Connection,
    items: &mut [Value],
    now: jiff::Timestamp,
) -> rusqlite::Result<Value> {
    let shown = (now - SHOWN).strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    let returns: Vec<Member> = db
        .prepare_cached(
            "SELECT kind, item, cause, line, at FROM fold_returns WHERE at >= ?1 ORDER BY at, cause",
        )?
        .query_map([shown], |row| {
            Ok((
                row.get::<_, String>(0)? + "\u{0}" + &row.get::<_, String>(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut causes: Vec<Value> = Vec::new();
    if returns.is_empty() {
        return Ok(Value::Array(causes));
    }
    for item in items.iter_mut() {
        let id = match (&item["kind"], &item["task"], &item["id"]) {
            (kind, task, _) if *kind == "queue" => task.to_string(),
            (_, _, Value::String(name)) => name.clone(),
            (_, _, id) => id.to_string(),
        };
        let key = format!("{}\u{0}{id}", item["kind"].as_str().unwrap_or_default());
        let Some((_, cause, line, at)) = returns.iter().find(|(listed, ..)| *listed == key) else {
            continue;
        };
        if item["acknowledged_at"]
            .as_str()
            .is_some_and(|seen| seen >= at.as_str())
        {
            continue;
        }
        item["returned"] = json!({ "cause": cause, "at": at });
        let shown = json!({ "kind": item["kind"], "id": item["id"], "task": item["task"] });
        match causes.iter_mut().find(|entry| entry["cause"] == *cause) {
            Some(entry) => {
                entry["items"].as_array_mut().expect("an array").push(shown);
                if entry["at"].as_str() < Some(at.as_str()) {
                    entry["at"] = json!(at);
                }
            }
            None => {
                causes.push(json!({ "cause": cause, "line": line, "at": at, "items": [shown] }))
            }
        }
    }
    Ok(Value::Array(causes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-11-17T10:00:00Z";

    /// A usage cap on the seven-day window that holds task 1, and task 2 that waits on another
    /// window.
    fn capped(db: &Connection) {
        db.execute_batch(
            "INSERT INTO spend_reached (cap, line)
               VALUES ('usage.seven_day', 'usage cap: seven_day at 92% of 80%');
             INSERT INTO tasks (id, key, workflow, step, state, trigger, source, reason)
               VALUES (1, 'cli:held', 'build', 'code', 'queued', 'cli', 'a',
                        'waits: usage cap: seven_day at 92% of 80%'),
                      (2, 'cli:other', 'build', 'code', 'queued', 'cli', 'b',
                        'waits: usage cap: five_hour at 95% of 90%');",
        )
        .unwrap();
    }

    fn desk(db: &Connection, now: &str) -> Value {
        let home = std::env::temp_dir().join(format!("priory-returns-{}", std::process::id()));
        crate::listing::desk(db, &home, true, now.parse().unwrap()).unwrap()
    }

    fn task_item(desk: &Value, task: i64) -> Option<Value> {
        desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["kind"] == "queue" && item["task"] == task)
            .cloned()
    }

    #[test]
    fn a_usage_cap_folds_only_the_tasks_of_its_window() {
        let db = crate::state::memory();
        capped(&db);

        let desk = desk(&db, NOW);
        let caps = desk["spend_caps"].as_array().unwrap();
        assert_eq!(caps.len(), 1, "{desk}");
        assert_eq!(caps[0]["cap"], "usage.seven_day");
        let folded: Vec<_> = caps[0]["folded"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["task"].clone())
            .collect();
        assert_eq!(folded, [json!(1)], "{desk}");
        assert!(task_item(&desk, 1).is_none(), "{desk}");
        assert!(task_item(&desk, 2).is_some(), "{desk}");
    }

    #[test]
    fn a_cleared_cap_marks_what_it_folded_as_returned_for_a_day() {
        let db = crate::state::memory();
        capped(&db);
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, reason)
             VALUES (3, 'cli:started', 'build', 'code', 'queued', 'cli', 'c',
               'waits: usage cap: seven_day at 92% of 80%')",
            [],
        )
        .unwrap();
        let now: jiff::Timestamp = NOW.parse().unwrap();
        tick(&db, now).unwrap();
        // Task 3 starts while the cap holds: it did not come back from the fold.
        db.execute(
            "UPDATE tasks SET state = 'running', reason = NULL WHERE id = 3",
            [],
        )
        .unwrap();
        tick(&db, now).unwrap();
        db.execute("DELETE FROM spend_reached", []).unwrap();
        db.execute(
            "UPDATE tasks SET reason = 'waits: lane core runs 2 of max_running 2' WHERE id = 1",
            [],
        )
        .unwrap();
        let later = now + jiff::SignedDuration::from_mins(5);
        tick(&db, later).unwrap();

        let shown = desk(&db, "2026-11-17T10:06:00Z");
        let item = task_item(&shown, 1).unwrap_or_else(|| panic!("{shown}"));
        assert_eq!(
            item["returned"],
            json!({ "cause": "cap:usage.seven_day", "at": "2026-11-17T10:05:00Z" })
        );
        assert!(
            task_item(&shown, 2).unwrap()["returned"].is_null(),
            "{shown}"
        );
        let returned = shown["returned"].as_array().unwrap();
        assert_eq!(returned.len(), 1, "{shown}");
        assert_eq!(returned[0]["line"], "usage cap: seven_day at 92% of 80%");
        assert_eq!(returned[0]["items"].as_array().unwrap().len(), 1, "{shown}");

        let tomorrow = desk(&db, "2026-11-18T10:06:00Z");
        assert!(
            task_item(&tomorrow, 1).unwrap()["returned"].is_null(),
            "{tomorrow}"
        );
        assert_eq!(tomorrow["returned"], json!([]));
    }

    #[test]
    fn a_pass_with_nothing_folded_and_nothing_kept_writes_nothing() {
        let db = crate::state::memory();
        let before = crate::state::revision(&db).unwrap();
        tick(&db, NOW.parse().unwrap()).unwrap();
        assert_eq!(crate::state::revision(&db).unwrap(), before);
    }
}
