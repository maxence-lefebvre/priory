use super::*;
use crate::sections;
use rusqlite::Connection;

/// A task of `trigger` with `key`, in `state` and with `reason`, and a report when `date` is some.
fn task(db: &mut Connection, id: i64, trigger: &str, key: &str, state: &str, date: Option<&str>) {
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, created)
         VALUES (?1, ?2, 'digest', 'write', 'ready', ?3, 'e' || ?1, '2026-11-01T05:00:00Z')",
        params![id, key, trigger],
    )
    .unwrap();
    if let Some(date) = date {
        let report = serde_json::from_value(json!({
            "date": date, "since": "2026-11-01T00:00:00Z", "greeting": "Hi", "sections": [],
        }))
        .unwrap();
        sections::put(db, id, report, None).unwrap();
    }
    db.execute(
        "UPDATE tasks SET state = ?2, reason = iif(?2 = 'failed', 'exit 2', NULL) WHERE id = ?1",
        params![id, state],
    )
    .unwrap();
}

fn inbox(
    db: &Connection,
    id: &str,
    kind: &str,
    subject: &str,
    data: Value,
    (task, outcome, reason): (Option<i64>, &str, Option<&str>),
) {
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, task, outcome, reason)
         VALUES (?1, ?2, ?3, '2026-11-01T05:00:00Z', ?4, '[]', ?5, ?6, ?7)",
        params![id, kind, subject, data.to_string(), task, outcome, reason],
    )
    .unwrap();
}

/// A firing of `trigger` at `slot`, and its decision: a request routed to `outcome`, a `pre`
/// script's drop, or none yet. It returns the source event's id.
fn fired(
    db: &Connection,
    trigger: &str,
    slot: &str,
    decision: Option<(&str, Option<i64>, Option<&str>)>,
) -> String {
    let source = format!("fired-{trigger}-{slot}");
    let subject = format!("schedule:{trigger}@{slot}");
    inbox(
        db,
        &source,
        "schedule.fired",
        &subject,
        json!({ "trigger": trigger, "scheduled": slot }),
        (None, "ignored", None),
    );
    let request = format!("request-{trigger}-{slot}");
    let due = format!("{}T07:00:00", &slot[..10]);
    match decision {
        Some((DROPPED, _, reason)) => inbox(
            db,
            &request,
            DROPPED,
            &subject,
            json!({ "trigger": trigger, "source": source, "key": subject, "reason": reason }),
            (None, "noted", None),
        ),
        Some((outcome, task, reason)) => inbox(
            db,
            &request,
            "factory.task.requested",
            &subject,
            json!({ "trigger": trigger, "source": source, "key": subject, "workflow": "digest",
                    "due": due }),
            (task, outcome, reason),
        ),
        None => {}
    }
    source
}

fn missed(db: &Connection, series: &str) -> Vec<(String, Value, String)> {
    let found = missing(db, series).unwrap();
    found
        .as_array()
        .unwrap()
        .iter()
        .map(|run| {
            (
                run["date"].as_str().unwrap().to_owned(),
                run["task"].clone(),
                run["reason"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn a_series_names_each_task_and_firing_that_wrote_no_report_and_why() {
    let mut db = crate::state::memory();
    let slot = |day: u32| format!("2026-11-{day:02}T06:00:00Z");
    let key = |day: u32| format!("schedule:morning@{}", slot(day));
    for (id, day, state, report) in [
        (1, 16, "done", Some("2026-11-16")),
        (2, 17, "failed", None),
        (3, 18, "dropped", None),
        (4, 19, "done", None),
        (5, 20, "ready", None),
    ] {
        task(&mut db, id, "morning", &key(day), state, report);
        fired(
            &db,
            "morning",
            &slot(day),
            Some(("created", Some(id), None)),
        );
    }
    task(
        &mut db,
        6,
        "evening",
        "schedule:evening@2026-11-19T18:00:00Z",
        "failed",
        None,
    );
    fired(&db, "morning", &slot(21), Some(("late", None, None)));
    fired(
        &db,
        "morning",
        &slot(22),
        Some((
            "skipped",
            None,
            Some("skipped: o/r#1 is held by k in workflow fix"),
        )),
    );
    fired(
        &db,
        "morning",
        &slot(23),
        Some((DROPPED, None, Some("nothing new"))),
    );
    fired(
        &db,
        "morning",
        &slot(24),
        Some(("coalesced", Some(5), None)),
    );
    fired(&db, "morning", &slot(25), None);
    let source = fired(&db, "morning", &slot(26), Some(("dropped", None, None)));
    let noise =
        json!({ "trigger": "morning", "source": source, "request": "r", "reason": "noise" });
    let subject = format!("schedule:morning@{}", slot(26));
    inbox(
        &db,
        "model",
        DROPPED,
        &subject,
        noise,
        (None, "noted", None),
    );

    assert_eq!(
        missed(&db, "trigger/morning"),
        [
            ("2026-11-26".into(), Value::Null, "dropped".into()),
            (
                "2026-11-23".into(),
                Value::Null,
                "dropped by its pre script: nothing new".into()
            ),
            (
                "2026-11-22".into(),
                Value::Null,
                "skipped: o/r#1 is held by k in workflow fix".into()
            ),
            ("2026-11-21".into(), Value::Null, "late".into()),
            ("2026-11-19".into(), json!(4), "no report".into()),
            ("2026-11-18".into(), json!(3), "dropped".into()),
            ("2026-11-17".into(), json!(2), "failed: exit 2".into()),
        ]
    );
    assert_eq!(missed(&db, "trigger/evening").len(), 1);
    assert!(missed(&db, "trigger/noon").is_empty());
    assert!(missed(&db, "nonsense").is_empty());
}

#[test]
fn a_dated_request_by_hand_misses_only_its_own_series_on_the_day_its_key_names() {
    let mut db = crate::state::memory();
    task(&mut db, 1, "cli", "cli:digest-2026-11-18", "failed", None);
    task(&mut db, 2, "cli", "cli:other-2026-11-18", "failed", None);
    task(
        &mut db,
        3,
        "cli",
        "cli:digest-2026-11-19",
        "done",
        Some("2026-11-19"),
    );
    task(&mut db, 4, "cli", "cli:once", "failed", None);

    assert_eq!(
        missed(&db, "cli/digest/cli:digest-*"),
        [("2026-11-18".into(), json!(1), "failed: exit 2".into())]
    );
}

#[test]
fn another_runners_task_is_missing_as_far_as_its_ended_hold_says() {
    let db = crate::state::memory();
    db.execute(
        "INSERT OR REPLACE INTO runner (id, name) VALUES (1, 'b')",
        [],
    )
    .unwrap();
    for (key, runner, outcome) in [
        ("k1", "a", Some("failed")),
        ("k2", "a", Some("done")),
        ("k3", "a", Some("done")),
        ("k4", "a", Some("moved")),
        ("k5", "b", Some("failed")),
        ("k6", "a", None),
        ("k7", "a", Some("person")),
    ] {
        let data = json!({ "trigger": "morning", "key": key, "workflow": "digest", "due": "2026-11-20T07:00:00" });
        inbox(
            &db,
            &format!("r-{key}"),
            "factory.task.requested",
            key,
            data,
            (None, "elsewhere", None),
        );
        db.execute(
            "INSERT INTO claims (key, runner, request, hold) VALUES (?1, ?2, 'r-' || ?1, ?3)",
            params![
                key,
                runner,
                if outcome.is_some() { "ended" } else { "kept" }
            ],
        )
        .unwrap();
        if let Some(outcome) = outcome {
            db.execute(
                "INSERT INTO claim_ends (key, outcome, ended) VALUES (?1, ?2, '2026-11-20T08:00:00Z')",
                params![key, outcome],
            )
            .unwrap();
        }
    }
    db.execute(
        "INSERT INTO remote_reports (runner, task, key, revision, written, put, report)
         VALUES ('a', 9, 'k2', 1, 1, '2026-11-20T08:00:00Z', '{}')",
        [],
    )
    .unwrap();

    let mut found = missed(&db, "trigger/morning");
    found.sort_by(|a, b| a.1.as_str().cmp(&b.1.as_str()));

    assert_eq!(
        found,
        [
            ("2026-11-20".into(), json!("a:k1"), "failed".into()),
            ("2026-11-20".into(), json!("a:k3"), "no report".into()),
            (
                "2026-11-20".into(),
                json!("a:k7"),
                "dropped by a person".into()
            ),
        ]
    );
    assert_eq!(missing(&db, "trigger/morning").unwrap()[0]["runner"], "a");
}

#[test]
fn the_missing_runs_take_no_more_steps_with_many_more_unrelated_inbox_rows() {
    let mut db = crate::state::memory();
    fired(
        &db,
        "morning",
        "2026-11-21T06:00:00Z",
        Some(("late", None, None)),
    );
    let steps = |db: &mut Connection| {
        crate::state::vm_steps(db, |db| missing(db, "trigger/morning").unwrap()).1
    };
    let before = steps(&mut db);
    db.execute_batch(
        "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
         INSERT INTO inbox (id, type, subject, time, data, links, outcome)
           SELECT 'n' || i, 'github.check_run.completed', 'github:o/r#1', '2026-12-01T00:00:00Z',
             '{}', '[]', 'ignored' FROM n;",
    )
    .unwrap();

    assert_eq!(steps(&mut db), before);
}
