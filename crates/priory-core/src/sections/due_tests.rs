use super::*;
use crate::sections;

fn writer(name: &str, at: &str, zone: &str) -> Writer {
    let trigger = serde_json::from_value(json!({
        "source": "schedule", "repo": "o/n", "at": at, "timezone": zone, "workflow": "digest",
    }))
    .unwrap();
    Writer {
        name: name.into(),
        trigger,
        abbot: None,
    }
}

/// A task of `trigger` with `key` in `state`, created at the slot its key names, with a report put
/// at `put` when it is some.
fn task(db: &mut Connection, id: i64, trigger: &str, key: &str, state: &str, put: Option<&str>) {
    let created = key
        .split_once('@')
        .map_or("2026-11-01T05:00:00Z", |(_, slot)| slot);
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
         VALUES (?1, ?2, 'digest', 'write', 'ready', ?3, 'e' || ?1)",
        params![id, key, trigger],
    )
    .unwrap();
    db.execute(
        "UPDATE tasks SET created = ?2 WHERE id = ?1",
        params![id, created],
    )
    .unwrap();
    if let Some(put) = put {
        let report = serde_json::from_value(json!({
            "date": &put[..10], "since": "2026-11-01T00:00:00Z", "greeting": "Hi", "sections": [],
        }))
        .unwrap();
        sections::put(db, id, report, None).unwrap();
        db.execute(
            "UPDATE reports SET put = ?2 WHERE task = ?1",
            params![id, put],
        )
        .unwrap();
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
    task: Option<i64>,
    outcome: &str,
) {
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, task, outcome)
         VALUES (?1, ?2, ?3, '2026-11-01T05:00:00Z', ?4, '[]', ?5, ?6)",
        params![id, kind, subject, data.to_string(), task, outcome],
    )
    .unwrap();
}

/// A firing of `trigger` at `slot` and its request, routed to `outcome` with `task`. It returns
/// the request's id.
fn fired(
    db: &Connection,
    trigger: &str,
    slot: &str,
    kind: &str,
    task: Option<i64>,
    outcome: &str,
) -> String {
    let source = format!("fired-{trigger}-{slot}");
    let subject = format!("schedule:{trigger}@{slot}");
    inbox(
        db,
        &source,
        "schedule.fired",
        &subject,
        json!({ "trigger": trigger, "scheduled": slot }),
        None,
        "ignored",
    );
    let request = format!("request-{trigger}-{slot}");
    let data = json!({ "trigger": trigger, "source": source, "key": subject, "reason": "its pre script said no" });
    inbox(db, &request, kind, &subject, data, task, outcome);
    request
}

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn last(db: &Connection, writers: &[Writer], now: &str) -> Vec<Value> {
    let due = due(db, writers, at(now)).unwrap();
    due["due"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["last"].clone())
        .collect()
}

#[test]
fn a_schedule_that_never_wrote_a_report_is_not_due() {
    let mut db = crate::state::memory();
    task(
        &mut db,
        1,
        "morning",
        "schedule:morning@2026-11-30T07:00:00Z",
        "done",
        Some("2026-11-30T07:02:00.000Z"),
    );

    let due = due(
        &db,
        &[
            writer("morning", "07:00", "UTC"),
            writer("cleanup", "03:00", "UTC"),
        ],
        at("2026-12-01T09:00:00Z"),
    )
    .unwrap();

    let listed: Vec<_> = due["due"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["trigger"].clone())
        .collect();
    assert_eq!(listed, [json!("morning")]);
    assert_eq!(due["due"][0]["series"], "trigger/morning");
    assert_eq!(due["due"][0]["next"], "2026-12-02T07:00:00Z");
    assert_eq!(due["paused"], false);
}

#[test]
fn the_last_slot_is_written_started_or_waiting_then_late_with_no_cause_recorded() {
    let mut db = crate::state::memory();
    let writers = [
        writer("morning", "07:00", "UTC"),
        writer("stock", "06:30", "UTC"),
        writer("backup", "04:00", "UTC"),
    ];
    task(
        &mut db,
        1,
        "morning",
        "schedule:morning@2026-12-01T07:00:00Z",
        "done",
        Some("2026-12-01T07:02:00.000Z"),
    );
    task(
        &mut db,
        2,
        "stock",
        "schedule:stock@2026-11-30T06:30:00Z",
        "done",
        Some("2026-11-30T06:34:00.000Z"),
    );
    task(
        &mut db,
        3,
        "stock",
        "schedule:stock@2026-12-01T06:30:00Z",
        "running",
        None,
    );
    fired(
        &db,
        "stock",
        "2026-12-01T06:30:00Z",
        "factory.task.requested",
        Some(3),
        "created",
    );
    task(
        &mut db,
        4,
        "backup",
        "schedule:backup@2026-11-30T04:00:00Z",
        "done",
        Some("2026-11-30T04:09:00.000Z"),
    );

    let early = last(&db, &writers, "2026-12-01T07:05:00Z");

    assert_eq!(early[0]["state"], "written");
    assert_eq!(early[0]["task"], 1);
    assert_eq!(early[1]["state"], "started");
    assert_eq!(early[1]["task"], 3);
    assert_eq!(early[2]["at"], "2026-12-01T04:00:00Z");
    assert_eq!(early[2]["state"], "late");
    assert_eq!(early[2]["reason"], Value::Null);
    let fresh = last(
        &db,
        &[writer("backup", "07:05", "UTC")],
        "2026-12-01T07:10:00Z",
    );
    assert_eq!(fresh[0]["state"], "waiting");
}

#[test]
fn a_late_or_skipped_slot_names_the_cause_its_run_or_firing_recorded() {
    let mut db = crate::state::memory();
    let slot = "2026-12-01T04:00:00Z";
    let mut writers = Vec::new();
    for (id, name) in [
        (1, "failed"),
        (2, "empty"),
        (3, "skipped"),
        (4, "pre"),
        (5, "deciding"),
        (6, "overdue"),
        (7, "resting"),
    ] {
        task(
            &mut db,
            id,
            name,
            &format!("schedule:{name}@2026-11-30T04:00:00Z"),
            "done",
            Some("2026-11-30T04:09:00.000Z"),
        );
        writers.push(writer(name, "04:00", "UTC"));
    }
    task(
        &mut db,
        11,
        "failed",
        &format!("schedule:failed@{slot}"),
        "failed",
        None,
    );
    fired(
        &db,
        "failed",
        slot,
        "factory.task.requested",
        Some(11),
        "created",
    );
    task(
        &mut db,
        12,
        "empty",
        &format!("schedule:empty@{slot}"),
        "done",
        None,
    );
    fired(
        &db,
        "empty",
        slot,
        "factory.task.requested",
        Some(12),
        "created",
    );
    fired(
        &db,
        "skipped",
        slot,
        "factory.task.requested",
        None,
        "skipped",
    );
    fired(&db, "pre", slot, DROPPED, None, "noted");
    fired(
        &db,
        "deciding",
        slot,
        "factory.task.requested",
        None,
        "deciding",
    );
    fired(&db, "overdue", slot, "factory.task.requested", None, "late");
    fired(
        &db,
        "resting",
        slot,
        "factory.task.requested",
        None,
        "retired",
    );

    let reasons: Vec<_> = last(&db, &writers, "2026-12-01T06:12:00Z")
        .into_iter()
        .map(|last| (last["state"].clone(), last["reason"].clone()))
        .collect();

    assert_eq!(
        reasons,
        [
            (json!("late"), json!("failed: exit 2")),
            (json!("late"), json!("no report")),
            (json!("skipped"), json!("skipped")),
            (
                json!("skipped"),
                json!("dropped by its pre script: its pre script said no")
            ),
            (json!("late"), json!("its request is still deciding")),
            (
                json!("skipped"),
                json!("first read past its trigger's late limit")
            ),
            (json!("skipped"), json!("its abbot was retired")),
        ]
    );
}

#[test]
fn another_runners_run_of_the_slot_is_started_late_or_written_as_its_holds_and_posts_say() {
    let mut db = crate::state::memory();
    db.execute(
        "INSERT OR REPLACE INTO runner (id, name) VALUES (1, 'b')",
        [],
    )
    .unwrap();
    let slot = "2026-12-01T04:00:00Z";
    let mut writers = Vec::new();
    for (id, name, ended) in [
        (1, "kept", None),
        (2, "failed", Some("failed")),
        (3, "posted", Some("done")),
        (4, "unheard", None),
    ] {
        task(
            &mut db,
            id,
            name,
            &format!("schedule:{name}@2026-11-30T04:00:00Z"),
            "done",
            Some("2026-11-30T04:09:00.000Z"),
        );
        writers.push(writer(name, "04:00", "UTC"));
        let request = fired(&db, name, slot, "factory.task.requested", None, "elsewhere");
        if name == "unheard" {
            continue;
        }
        let key = format!("schedule:{name}@{slot}");
        db.execute(
            "INSERT INTO claims (key, runner, request, hold) VALUES (?1, 'a', ?2, 'kept')",
            params![key, request],
        )
        .unwrap();
        if let Some(outcome) = ended {
            db.execute(
                "INSERT INTO claim_ends (key, outcome, ended) VALUES (?1, ?2, '2026-12-01T04:30:00Z')",
                params![key, outcome],
            )
            .unwrap();
        }
    }
    db.execute_batch(
        "INSERT INTO remote_reports (runner, task, key, revision, written, put, report)
           VALUES ('a', 9, 'schedule:posted@2026-12-01T04:00:00Z', 1, 1, '2026-12-01T04:20:00.000Z', '{}');
         UPDATE remote_report_heads SET series = 'trigger/posted' WHERE runner = 'a' AND task = 9;",
    )
    .unwrap();

    let found: Vec<_> = last(&db, &writers, "2026-12-01T06:00:00Z")
        .into_iter()
        .map(|last| {
            (
                last["state"].clone(),
                last["task"].clone(),
                last["runner"].clone(),
                last["reason"].clone(),
            )
        })
        .collect();

    assert_eq!(
        found,
        [
            (
                json!("started"),
                json!("a:schedule:kept@2026-12-01T04:00:00Z"),
                json!("a"),
                Value::Null
            ),
            (
                json!("late"),
                json!("a:schedule:failed@2026-12-01T04:00:00Z"),
                json!("a"),
                json!("failed")
            ),
            (json!("written"), json!("a:9"), Value::Null, Value::Null),
            (json!("late"), Value::Null, Value::Null, Value::Null),
        ]
    );
}

#[test]
fn a_slot_in_a_change_of_clocks_is_the_one_the_intake_fires() {
    let mut db = crate::state::memory();
    task(
        &mut db,
        1,
        "night",
        "schedule:night@2027-03-27T01:30:00Z",
        "done",
        Some("2027-03-27T01:40:00.000Z"),
    );
    let night = [writer("night", "02:30", "Europe/Paris")];

    // 02:30 does not exist on 28 March in Paris: the slot moves to 03:30 summer time.
    let spring = due(&db, &night, at("2027-03-28T05:00:00Z")).unwrap();
    // 02:30 happens twice on 31 October: the slot is the first, in summer time.
    let autumn = due(&db, &night, at("2027-10-31T05:00:00Z")).unwrap();

    assert_eq!(spring["due"][0]["last"]["at"], "2027-03-28T01:30:00Z");
    assert_eq!(spring["due"][0]["next"], "2027-03-29T00:30:00Z");
    assert_eq!(autumn["due"][0]["last"]["at"], "2027-10-31T00:30:00Z");
    assert_eq!(autumn["due"][0]["next"], "2027-11-01T01:30:00Z");
}

#[test]
fn the_due_read_takes_no_more_steps_with_many_more_unrelated_inbox_rows() {
    let mut db = crate::state::memory();
    task(
        &mut db,
        1,
        "morning",
        "schedule:morning@2026-11-30T07:00:00Z",
        "done",
        Some("2026-11-30T07:02:00.000Z"),
    );
    fired(
        &db,
        "morning",
        "2026-12-01T07:00:00Z",
        "factory.task.requested",
        None,
        "skipped",
    );
    let writers = [writer("morning", "07:00", "UTC")];
    let steps = |db: &mut Connection| {
        crate::state::vm_steps(db, |db| {
            due(db, &writers, at("2026-12-01T09:00:00Z")).unwrap()
        })
        .1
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

#[test]
fn an_older_report_revised_after_the_slot_does_not_make_the_slot_written() {
    let mut db = crate::state::memory();
    db.execute(
        "INSERT OR REPLACE INTO runner (id, name) VALUES (1, 'b')",
        [],
    )
    .unwrap();
    let slot = "2026-12-01T07:00:00Z";
    let writers = [
        writer("morning", "07:00", "UTC"),
        writer("remote", "07:00", "UTC"),
        writer("retried", "07:00", "UTC"),
    ];
    // Yesterday's report, revised after today's slot when its asleep run answered a pick.
    task(
        &mut db,
        1,
        "morning",
        "schedule:morning@2026-11-30T07:00:00Z",
        "done",
        Some("2026-12-01T07:30:00.000Z"),
    );
    // The answer revived its task, which starts its `created` again.
    db.execute_batch(
        "UPDATE tasks SET state = 'running' WHERE id = 1;
         UPDATE tasks SET state = 'done' WHERE id = 1;",
    )
    .unwrap();
    // The same on another runner: its claim's request came at yesterday's slot.
    task(
        &mut db,
        2,
        "remote",
        "schedule:remote@2026-11-29T07:00:00Z",
        "done",
        Some("2026-11-29T07:09:00.000Z"),
    );
    let request = fired(
        &db,
        "remote",
        "2026-11-30T07:00:00Z",
        "factory.task.requested",
        None,
        "elsewhere",
    );
    db.execute(
        "INSERT INTO claims (key, runner, request, hold) VALUES ('schedule:remote@2026-11-30T07:00:00Z', 'a', ?1, 'kept')",
        [request],
    )
    .unwrap();
    db.execute(
        "UPDATE inbox SET time = '2026-11-30T07:00:00Z' WHERE id = ?1",
        ["request-remote-2026-11-30T07:00:00Z"],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO remote_reports (runner, task, key, revision, written, put, report)
           VALUES ('a', 9, 'schedule:remote@2026-11-30T07:00:00Z', 2, 1, '2026-12-01T07:40:00.000Z', '{}');
         UPDATE remote_report_heads SET series = 'trigger/remote' WHERE runner = 'a' AND task = 9;",
    )
    .unwrap();
    // The slot's own run failed, and a later run of the series wrote the slot's report.
    task(
        &mut db,
        3,
        "retried",
        "schedule:retried@2026-11-30T07:00:00Z",
        "done",
        Some("2026-11-30T07:09:00.000Z"),
    );
    task(
        &mut db,
        4,
        "retried",
        &format!("schedule:retried@{slot}"),
        "failed",
        None,
    );
    fired(
        &db,
        "retried",
        slot,
        "factory.task.requested",
        Some(4),
        "created",
    );
    task(
        &mut db,
        5,
        "retried",
        "schedule:retried@2026-12-01T07:20:00Z",
        "done",
        Some("2026-12-01T07:35:00.000Z"),
    );

    let found: Vec<_> = last(&db, &writers, "2026-12-01T08:00:00Z")
        .into_iter()
        .map(|last| (last["state"].clone(), last["task"].clone()))
        .collect();

    assert_eq!(
        found,
        [
            (json!("late"), Value::Null),
            (json!("late"), Value::Null),
            (json!("written"), json!(5)),
        ]
    );
}

#[test]
fn a_retired_abbots_schedules_are_left_out_until_it_resumes() {
    let mut db = crate::state::memory();
    task(
        &mut db,
        1,
        "morning",
        "schedule:morning@2026-11-30T07:00:00Z",
        "done",
        Some("2026-11-30T07:02:00.000Z"),
    );
    let writers = [Writer {
        abbot: Some(("lark".into(), "Lark".into())),
        ..writer("morning", "07:00", "UTC")
    }];
    let listed = |db: &Connection| {
        due(db, &writers, at("2026-12-01T09:00:00Z")).unwrap()["due"]
            .as_array()
            .unwrap()
            .len()
    };
    db.execute(
        "INSERT INTO abbot_states (abbot, retired, at, message) VALUES ('lark', 1, 't', 'm')",
        [],
    )
    .unwrap();
    let retired = listed(&db);
    db.execute(
        "UPDATE abbot_states SET retired = 0 WHERE abbot = 'lark'",
        [],
    )
    .unwrap();

    assert_eq!((retired, listed(&db)), (0, 1));
}
