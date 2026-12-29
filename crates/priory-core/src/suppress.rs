//! Suppression by a known cause: the desk folds the items a cause explains under that cause, so one
//! situation shows as one line (docs/design/desk-alerts.md#suppression-by-a-known-cause).

use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The reason a queued task stores while the pause holds it, before its optional end and reason.
const PAUSED: &str = "waits: priory is paused";

/// The desk's `pause`: null unless a pause holds, else its `line`, its `until` and the `queue`
/// items it folds, which leave `items`. A task folds by its stored reason, never by the row's text.
pub(crate) fn pause(db: &Connection, items: &mut Vec<Value>) -> rusqlite::Result<Value> {
    let Some((line, until)) = crate::state::pause_banner(db)? else {
        return Ok(Value::Null);
    };
    let held = waiting(db, PAUSED, "")?;
    let (folded, kept) = fold(std::mem::take(items), &held);
    *items = kept;
    Ok(json!({ "line": line, "until": until, "folded": folded }))
}

/// The desk's `spend_caps`: one entry per day or week cap reached and per usage cap that holds,
/// with its `cap` id, its `line` and the `queue` items of the tasks that wait on it, which leave
/// `items`. A task folds by its stored reason, never by the row's text.
pub(crate) fn caps(db: &Connection, items: &mut Vec<Value>) -> rusqlite::Result<Value> {
    let mut caps = Vec::new();
    for [cap, line, start, part] in crate::spend::reached_waits(db)? {
        let held = waiting(db, &start, &part)?;
        let (folded, kept) = fold(std::mem::take(items), &held);
        *items = kept;
        caps.push(json!({ "cap": cap, "line": line, "folded": folded }));
    }
    Ok(Value::Array(caps))
}

/// The queued or ready tasks whose stored reason starts with `start` and holds `part`.
fn waiting(db: &Connection, start: &str, part: &str) -> rusqlite::Result<HashSet<i64>> {
    db.prepare_cached(
        "SELECT id FROM tasks
         WHERE state IN ('queued', 'ready') AND substr(reason, 1, length(?1)) = ?1
           AND instr(reason, ?2) > 0",
    )?
    .query_map([start, part], |row| row.get(0))?
    .collect()
}

/// One cause that folds desk items now: its id, its line, and what it folds, each as the desk's
/// kind and id. A `queue` item is named by its task, an ask by the name the desk lists.
pub(crate) struct Cause {
    pub(crate) id: String,
    pub(crate) line: String,
    pub(crate) folds: Vec<(&'static str, String)>,
}

/// Every cause that folds desk items now, by the same rules the desk folds with.
pub(crate) fn causes(db: &Connection) -> rusqlite::Result<Vec<Cause>> {
    let queue = |id: String, line: String, held: HashSet<i64>| Cause {
        id,
        line,
        folds: held
            .into_iter()
            .map(|task| ("queue", task.to_string()))
            .collect(),
    };
    let mut causes = Vec::new();
    if let Some((line, _)) = crate::state::pause_banner(db)? {
        causes.push(queue("pause".to_owned(), line, waiting(db, PAUSED, "")?));
    }
    for [cap, line, start, part] in crate::spend::reached_waits(db)? {
        causes.push(queue(
            format!("cap:{cap}"),
            line,
            waiting(db, &start, &part)?,
        ));
    }
    if let Some(line) = crate::link::banner(db)? {
        let held = waiting(db, crate::runners::CLAIMING, "")?;
        causes.push(queue("log".to_owned(), line, held));
    }
    let mut intake: Vec<Cause> = Vec::new();
    let folds = db
        .prepare(&format!(
            "SELECT folds.name, folds.report, inbox.subject || ': ' || json_extract(inbox.data, '$.line')
             FROM ({INTAKE_FOLDS}) AS folds JOIN inbox ON inbox.seq = folds.report"
        ))?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (name, report, line) in folds {
        let id = format!("intake:{report}");
        match intake.iter_mut().find(|cause| cause.id == id) {
            Some(cause) => cause.folds.push(("ask", name)),
            None => intake.push(Cause {
                id,
                line,
                folds: vec![("ask", name)],
            }),
        }
    }
    causes.extend(intake);
    Ok(causes)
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
    let held = waiting(db, crate::runners::CLAIMING, "")?;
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

/// Each open timeout ask of a daemon's gate on a GitHub repository whose poll fails, as its `ask`
/// id and `name` and the `report` of the failing intake's `github` source it folds under. It needs
/// the repository to have failed since the gate's wait started, its parking for a red-base gate,
/// and no live intake to poll it cleanly. Errors that name no repository, such as a review poll's or
/// the thread backlog, fold nothing. Two failing intakes fold an ask under the first report only.
pub(crate) const INTAKE_FOLDS: &str = "SELECT timeout.id AS ask, timeout.name AS name,
       min(sources.report) AS report
     FROM asks AS timeout
     JOIN waits AS gate ON gate.task = timeout.task AND timeout.name IN
       ('ci-timeout-' || gate.task || '-' || gate.id, 'red-base-timeout-' || gate.task || '-' || gate.id)
     LEFT JOIN parked_gates AS parked ON parked.wait = gate.id
     JOIN intake_repos AS failing ON failing.error IS NOT NULL
       AND substr(gate.resource, 1, length(failing.repo) + 8) = 'github:' || failing.repo || '#'
       AND unixepoch(failing.failing_since) <= unixepoch(CASE
         WHEN timeout.name LIKE 'red-base-timeout-%' THEN parked.since ELSE gate.created END)
     JOIN intake_sources AS sources ON sources.host = failing.host AND sources.source = 'github'
       AND sources.error IS NOT NULL
     JOIN inbox AS report ON report.seq = sources.report AND report.read IS NULL
     WHERE timeout.answer IS NULL AND timeout.withdrawn IS NULL
       AND NOT EXISTS (SELECT 1 FROM intake_repos AS clean
         WHERE clean.repo = failing.repo AND clean.error IS NULL
         AND clean.polled >= (SELECT strftime('%Y-%m-%dT%H:%M:%SZ', max(polled), '-5 minutes')
           FROM intake_repos))
     GROUP BY timeout.id";

/// Folds the asks `INTAKE_FOLDS` names under their source's `report` item, as its `folded`, and
/// gives every other report of a failing source an empty `folded`. Each folded ask leaves `items`.
pub(crate) fn intake(db: &Connection, items: &mut Vec<Value>) -> rusqlite::Result<()> {
    let folds = db
        .prepare(&format!("SELECT name, report FROM ({INTAKE_FOLDS})"))?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<HashMap<String, i64>>>()?;
    let reports = db
        .prepare(
            "SELECT report FROM intake_sources WHERE error IS NOT NULL AND report IS NOT NULL",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<HashSet<i64>>>()?;
    let (folded, kept): (Vec<Value>, Vec<Value>) =
        std::mem::take(items).into_iter().partition(|item| {
            item["kind"] == "ask" && item["id"].as_str().is_some_and(|id| folds.contains_key(id))
        });
    *items = kept;
    for report in items.iter_mut().filter(|item| item["kind"] == "report") {
        let Some(seq) = report["id"].as_i64().filter(|seq| reports.contains(seq)) else {
            continue;
        };
        let under: Vec<Value> = folded
            .iter()
            .filter(|ask| ask["id"].as_str().and_then(|id| folds.get(id)) == Some(&seq))
            .cloned()
            .collect();
        let what = report["what"].as_str().unwrap_or_default();
        report["what"] = json!(match under.len() {
            0 => what.to_owned(),
            1 => format!("{what}; it folds 1 timed-out wait; see it with `priory asks`"),
            n => format!("{what}; it folds {n} timed-out waits; see them with `priory asks`"),
        });
        report["folded"] = Value::Array(under);
    }
    Ok(())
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
        crate::listing::desk(db, &home, true, NOW.parse().unwrap()).unwrap()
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

    /// A task with two gates on `owner/a`, one parked on its red base since 09:30, one gate on
    /// `owner/b` and one on another source, all made at 08:00 and timed out at 10:00. Host `a`'s
    /// `github` source fails since 07:00 with unread report 10; `repos` are the `intake_repos` rows.
    fn gates(repos: &str) -> Connection {
        let db = crate::state::in_memory().unwrap();
        db.execute_batch(&format!(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'cli:a', 'w', 'done', 'asleep', 't', 'cli');
             INSERT INTO waits (id, task, run, kind, resource, created) VALUES
               (2, 1, 1, 'checks', 'github:owner/a#7', '2026-12-12T08:00:00Z'),
               (3, 1, 1, 'checks', 'github:owner/b#8', '2026-12-12T08:00:00Z'),
               (4, 1, 1, 'checks', 'github:owner/a#9', '2026-12-12T08:00:00Z'),
               (5, 1, 1, 'checks', 'githubber:owner/a#1', '2026-12-12T08:00:00Z');
             INSERT INTO parked_gates (wait, repo, branch, checks, since)
               VALUES (4, 'owner/a', 'main', '[]', '2026-12-12T09:30:00Z');
             INSERT INTO asks (task, step, kind, question, options, name, created) VALUES
               (1, 'done', 'agent', 'q', '[]', 'ci-timeout-1-2', '2026-12-12T10:00:00Z'),
               (1, 'done', 'agent', 'q', '[]', 'ci-timeout-1-3', '2026-12-12T10:00:00Z'),
               (1, 'done', 'agent', 'q', '[]', 'red-base-timeout-1-4', '2026-12-12T10:00:00Z'),
               (1, 'done', 'agent', 'q', '[]', 'ci-timeout-1-5', '2026-12-12T10:00:00Z'),
               (1, 'done', 'agent', 'q', '[]', 'approve-1', '2026-12-12T10:00:00Z');
             INSERT INTO inbox (seq, id, type, subject, time, data, links, outcome) VALUES
               (10, 'r10', 'priory.report', 'intake', '2026-12-12T07:30:00Z',
                 '{{\"line\":\"github on a: HTTP 502\"}}', '[]', 'report'),
               (11, 'r11', 'priory.report', 'intake', '2026-12-12T07:30:00Z',
                 '{{\"line\":\"linear on a: 401\"}}', '[]', 'report');
             INSERT INTO intake_sources (host, source, polled, error, failing_since, report) VALUES
               ('a', 'github', '2026-12-12T10:00:00Z', 'HTTP 502', '2026-12-12T07:00:00Z', 10),
               ('a', 'linear', '2026-12-12T10:00:00Z', '401', '2026-12-12T07:00:00Z', 11);
             {repos}"
        ))
        .unwrap();
        db
    }

    /// The ids of the asks `intake` folds under report 10, and of the items it keeps.
    fn folds(db: &Connection) -> (Vec<Value>, Vec<Value>) {
        let ask = |id: &str| json!({ "kind": "ask", "id": id });
        let report = |seq: i64| json!({ "kind": "report", "id": seq, "what": "intake: x" });
        let mut items = vec![
            ask("ci-timeout-1-2"),
            ask("ci-timeout-1-3"),
            ask("red-base-timeout-1-4"),
            ask("ci-timeout-1-5"),
            ask("approve-1"),
            report(10),
            report(11),
        ];
        intake(db, &mut items).unwrap();
        let under = items.iter().find(|item| item["id"] == 10).unwrap()["folded"]
            .as_array()
            .unwrap()
            .iter()
            .map(|ask| ask["id"].clone())
            .collect();
        (under, items.iter().map(|item| item["id"].clone()).collect())
    }

    #[test]
    fn a_repo_failing_to_poll_folds_only_the_timeouts_of_its_own_gates() {
        let db = gates(
            "INSERT INTO intake_repos (host, repo, polled, error, failing_since) VALUES
               ('a', 'owner/a', '2026-12-12T10:00:00Z', 'HTTP 404', '2026-12-12T07:00:00Z'),
               ('a', 'owner/b', '2026-12-12T10:00:00Z', NULL, NULL);",
        );

        let (under, kept) = folds(&db);

        assert_eq!(
            under,
            [json!("ci-timeout-1-2"), json!("red-base-timeout-1-4")]
        );
        assert_eq!(
            kept,
            [
                json!("ci-timeout-1-3"),
                json!("ci-timeout-1-5"),
                json!("approve-1"),
                json!(10),
                json!(11)
            ]
        );
        let mut items = vec![
            json!({ "kind": "ask", "id": "ci-timeout-1-2" }),
            json!({ "kind": "ask", "id": "red-base-timeout-1-4" }),
            json!({ "kind": "report", "id": 10, "what": "intake: x" }),
        ];
        intake(&db, &mut items).unwrap();
        assert_eq!(
            items[0]["what"],
            "intake: x; it folds 2 timed-out waits; see them with `priory asks`"
        );
    }

    #[test]
    fn a_github_error_that_names_no_repo_folds_nothing() {
        // A review poll's error or the thread backlog fails the source while every repo polls.
        let db = gates(
            "INSERT INTO intake_repos (host, repo, polled, error, failing_since) VALUES
               ('a', 'owner/a', '2026-12-12T10:00:00Z', NULL, NULL),
               ('a', 'owner/b', '2026-12-12T10:00:00Z', NULL, NULL);",
        );

        let (under, kept) = folds(&db);

        assert_eq!(under, Vec::<Value>::new());
        assert_eq!(kept.len(), 7);
    }

    #[test]
    fn a_live_host_that_polls_the_repo_cleanly_blocks_the_fold() {
        let db = gates(
            "INSERT INTO intake_repos (host, repo, polled, error, failing_since) VALUES
               ('a', 'owner/a', '2026-12-12T10:00:00Z', 'HTTP 404', '2026-12-12T07:00:00Z'),
               ('b', 'owner/a', '2026-12-12T10:00:00Z', NULL, NULL);",
        );
        assert_eq!(folds(&db).0, Vec::<Value>::new());

        // A host 5 minutes behind the newest poll no longer polls.
        db.execute(
            "UPDATE intake_repos SET polled = '2026-12-12T09:54:00Z' WHERE host = 'b'",
            [],
        )
        .unwrap();
        assert_eq!(
            folds(&db).0,
            [json!("ci-timeout-1-2"), json!("red-base-timeout-1-4")]
        );
    }

    #[test]
    fn a_repo_that_began_failing_after_the_wait_started_folds_nothing() {
        let db = gates(
            "INSERT INTO intake_repos (host, repo, polled, error, failing_since) VALUES
               ('a', 'owner/a', '2026-12-12T10:00:00Z', 'HTTP 404', '2026-12-12T09:59:00Z');",
        );
        assert_eq!(folds(&db).0, Vec::<Value>::new());

        // Failing since between the gate's start and its parking folds only the red-base ask.
        db.execute(
            "UPDATE intake_repos SET failing_since = '2026-12-12T09:00:00Z'",
            [],
        )
        .unwrap();
        assert_eq!(folds(&db).0, [json!("red-base-timeout-1-4")]);

        db.execute(
            "UPDATE intake_repos SET failing_since = '2026-12-12T08:00:00Z'",
            [],
        )
        .unwrap();
        assert_eq!(
            folds(&db).0,
            [json!("ci-timeout-1-2"), json!("red-base-timeout-1-4")]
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
