//! Suppression by a known cause: the desk folds the items a cause explains under that cause, so one
//! situation shows as one line (docs/design/desk-alerts.md#suppression-by-a-known-cause).

use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashSet;

/// The reason a queued task stores while the pause holds it, before its optional end and reason.
const PAUSED: &str = "waits: priory is paused";

/// The desk's `pause`: null unless a pause holds, else its `line`, its `until` and the `queue`
/// items it folds, which leave `items`. A task folds by its stored reason, never by the row's text.
pub(crate) fn pause(db: &Connection, items: &mut Vec<Value>) -> rusqlite::Result<Value> {
    let Some((line, until)) = crate::state::pause_banner(db)? else {
        return Ok(Value::Null);
    };
    let held = db
        .prepare(
            "SELECT id FROM tasks
             WHERE state IN ('queued', 'ready') AND substr(reason, 1, length(?1)) = ?1",
        )?
        .query_map([PAUSED], |row| row.get(0))?
        .collect::<rusqlite::Result<HashSet<i64>>>()?;
    let (folded, kept) = fold(std::mem::take(items), &held);
    *items = kept;
    Ok(json!({ "line": line, "until": until, "folded": folded }))
}

/// The desk's `spend_caps`: one entry per day or week cap reached, with its `cap` id, its `line`
/// and the `queue` items of the tasks that wait on it, which leave `items`. A task folds by its
/// stored reason, never by the row's text.
pub(crate) fn caps(db: &Connection, items: &mut Vec<Value>) -> rusqlite::Result<Value> {
    let mut caps = Vec::new();
    for [cap, line, start, part] in crate::spend::reached_waits(db)? {
        let held = db
            .prepare(
                "SELECT id FROM tasks
                 WHERE state IN ('queued', 'ready') AND substr(reason, 1, length(?1)) = ?1
                   AND instr(reason, ?2) > 0",
            )?
            .query_map([&start, &part], |row| row.get(0))?
            .collect::<rusqlite::Result<HashSet<i64>>>()?;
        let (folded, kept) = fold(std::mem::take(items), &held);
        *items = kept;
        caps.push(json!({ "cap": cap, "line": line, "folded": folded }));
    }
    Ok(Value::Array(caps))
}

/// The desk's `log`: null while this runner reaches its log, else its banner `line`, its `since`
/// and the `queue` items of its tasks that wait for their claim to reach the log, which leave
/// `items`. A task folds by its stored reason, never by the row's text. A `stall` report never
/// folds: a started run goes on during the cut and its hook events reach this daemon, so a stall
/// then is a real hang.
pub(crate) fn log(db: &Connection, items: &mut Vec<Value>) -> rusqlite::Result<Value> {
    let Some(line) = crate::link::banner(db)? else {
        return Ok(Value::Null);
    };
    let since: String = db.query_row("SELECT since FROM log_link", [], |row| row.get(0))?;
    let held = db
        .prepare(
            "SELECT id FROM tasks
             WHERE state IN ('queued', 'ready') AND substr(reason, 1, length(?1)) = ?1",
        )?
        .query_map([crate::runners::CLAIMING], |row| row.get(0))?
        .collect::<rusqlite::Result<HashSet<i64>>>()?;
    let (folded, kept) = fold(std::mem::take(items), &held);
    *items = kept;
    Ok(json!({ "line": line, "since": since, "folded": folded }))
}

/// Folds the keep busy `waiting` entries of each pool off or down under that pool in
/// `skipped_pools`, as its `folded`. An entry folds by its `pool` name, never by a line's text.
pub(crate) fn pools(keep_busy: &mut Value) {
    let mut kept = match keep_busy["waiting"].take() {
        Value::Array(waiting) => waiting,
        _ => Vec::new(),
    };
    for pool in keep_busy["skipped_pools"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        let folded;
        (folded, kept) = kept
            .into_iter()
            .partition(|entry| entry["pool"] == pool["name"]);
        pool["folded"] = Value::Array(folded);
    }
    keep_busy["waiting"] = Value::Array(kept);
}

/// Splits `items` into the `queue` items of the `held` tasks and the rest.
fn fold(items: Vec<Value>, held: &HashSet<i64>) -> (Vec<Value>, Vec<Value>) {
    items.into_iter().partition(|item| {
        item["kind"] == "queue"
            && item["task"]
                .as_i64()
                .is_some_and(|task| held.contains(&task))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-11-17T10:00:00Z";

    /// Runner `a` with a push subscription, a task that waits on the log and one that waits on
    /// `max_running`, a run's stall report, an intake report, and an open ask of runner `b`, which
    /// has been quiet since long before `NOW`.
    fn runner(db: &Connection) {
        db.execute_batch(&format!(
            "INSERT INTO runner (id, name) VALUES (1, 'a');
             INSERT INTO push_subscriptions (endpoint, p256dh, auth) VALUES ('https://e', 'k', 'a');
             INSERT INTO tasks (id, key, workflow, step, state, trigger, source, reason)
               VALUES (1, 'cli:claiming', 'build', 'code', 'queued', 'cli', 'a', '{}'),
                      (2, 'cli:limited', 'build', 'code', 'queued', 'cli', 'b',
                        'waits: lane core runs 2 of max_running 2');
             INSERT INTO remote_asks (runner, ask, version, data) VALUES ('b', 4, 1,
               json_object('state', 'open', 'kind', 'agent', 'question', 'Ship it?',
                 'options', json_array('yes', 'no'), 'since', '2026-11-17T08:00:00Z'));",
            crate::runners::CLAIMING
        ))
        .unwrap();
        crate::post::report(
            db,
            crate::handler::STALL,
            "run 7 of task 1 sent no hook event and its screen did not change for 10m",
        )
        .unwrap();
        crate::post::report(db, "intake", "github on a desktop: 504").unwrap();
    }

    fn tried(db: &Connection, reached: bool) {
        let tried: Result<(), Box<dyn std::error::Error>> = if reached {
            Ok(())
        } else {
            Err(Box::new(priory_intake::log::Unreachable(
                "connection refused".into(),
            )))
        };
        crate::link::Link::default().tried(db, tried).unwrap();
    }

    fn desk(db: &Connection) -> Value {
        let home = std::env::temp_dir().join(format!("priory-log-fold-{}", std::process::id()));
        crate::listing::desk(db, &home, true, "me", NOW.parse().unwrap()).unwrap()
    }

    /// Each of `items` as its kind and its `what`.
    fn shown(items: &Value) -> Vec<(String, String)> {
        let mut shown: Vec<_> = items
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] != "worktree")
            .map(|item| {
                (
                    item["kind"].as_str().unwrap().to_owned(),
                    item["what"].as_str().unwrap_or_default().to_owned(),
                )
            })
            .collect();
        shown.sort();
        shown
    }

    fn pushes(db: &Connection) -> i64 {
        db.query_row("SELECT count(*) FROM push_queue", [], |row| row.get(0))
            .unwrap()
    }

    const STALLED: &str =
        "stall: run 7 of task 1 sent no hook event and its screen did not change for 10m";

    fn claiming() -> (String, String) {
        (
            "queue".to_owned(),
            format!("-: {}", crate::runners::CLAIMING),
        )
    }

    #[test]
    fn a_cut_off_runner_folds_only_its_log_waits_and_its_stall_report_stays_next() {
        let db = crate::state::memory();
        runner(&db);
        tried(&db, false);

        let desk = desk(&db);
        assert_eq!(shown(&desk["log"]["folded"]), [claiming()]);
        assert!(
            desk["log"]["line"]
                .as_str()
                .unwrap()
                .starts_with("the log is unreachable since "),
            "{desk}"
        );
        let stall = desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["what"] == STALLED)
            .unwrap_or_else(|| panic!("{desk}"));
        assert_eq!(stall["priority"], "alarm", "{stall}");
        let kept = shown(&desk["items"]);
        for row in [
            ("report", "intake: github on a desktop: 504"),
            ("queue", "-: waits: lane core runs 2 of max_running 2"),
        ] {
            assert!(
                kept.contains(&(row.0.to_owned(), row.1.to_owned())),
                "{kept:?}"
            );
        }
        assert!(
            kept.iter()
                .any(|(kind, what)| kind == "ask" && what.starts_with("Ship it?")),
            "{kept:?}"
        );
        assert!(!kept.contains(&claiming()), "{kept:?}");
        // A stall during the cut is a real hang: it stays next.
        let next = crate::listing::next(&db, NOW.parse().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(next["what"], STALLED);
    }

    #[test]
    fn a_runner_that_reaches_its_log_folds_nothing_while_another_runner_is_quiet() {
        let db = crate::state::memory();
        runner(&db);
        tried(&db, true);

        let desk = desk(&db);
        assert_eq!(desk["log"], Value::Null);
        let kept = shown(&desk["items"]);
        assert!(
            kept.contains(&("report".to_owned(), STALLED.to_owned())),
            "{kept:?}"
        );
        assert!(kept.contains(&claiming()), "{kept:?}");
        assert!(kept.iter().any(|(kind, _)| kind == "ask"), "{kept:?}");
    }

    #[test]
    fn a_reconnect_returns_the_log_waits_and_queues_no_push() {
        let db = crate::state::memory();
        runner(&db);
        tried(&db, false);
        assert_eq!(shown(&desk(&db)["log"]["folded"]), [claiming()]);
        let before = pushes(&db);

        tried(&db, true);

        let desk = desk(&db);
        assert_eq!(desk["log"], Value::Null);
        assert!(shown(&desk["items"]).contains(&claiming()), "{desk}");
        assert_eq!(pushes(&db), before);
    }

    #[test]
    fn a_pool_off_or_down_folds_only_its_own_waiting_entry() {
        let mut keep_busy = json!({
            "skipped_pools": [{ "name": "errors", "reason": "off" }],
            "waiting": [{ "pool": "errors", "items": 2 }, { "pool": "backlog", "items": 1 }],
        });
        pools(&mut keep_busy);
        assert_eq!(
            keep_busy["skipped_pools"],
            json!([{ "name": "errors", "reason": "off", "folded": [{ "pool": "errors", "items": 2 }] }])
        );
        assert_eq!(
            keep_busy["waiting"],
            json!([{ "pool": "backlog", "items": 1 }])
        );
    }

    #[test]
    fn a_record_without_waiting_folds_nothing() {
        let mut keep_busy = json!({ "skipped_pools": [{ "name": "errors", "reason": "off" }] });
        pools(&mut keep_busy);
        assert_eq!(keep_busy["skipped_pools"][0]["folded"], json!([]));
        assert_eq!(keep_busy["waiting"], json!([]));
    }
}
