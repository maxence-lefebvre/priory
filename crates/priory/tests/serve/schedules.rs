use super::*;

const WEEKDAYS: &str = r#"
source = "schedule"
repo = "owner/repo"
at = "09:00"
days = ["mon", "tue", "wed", "thu", "fri"]
timezone = "Europe/Paris"
workflow = "implement"
"#;

#[test]
fn a_weekday_schedule_seen_on_friday_evening_fires_on_monday_morning() {
    let setup = Setup::new("schedules-weekday", SERVE);
    setup.schedule("standup", WEEKDAYS);

    let schedules = setup.json_at(
        "2026-11-20T19:00:00Z",
        &["schedules", &setup.factory(), "--json"],
    );

    assert_eq!(
        schedules["schedules"],
        json!([{
            "trigger": "standup",
            "workflow": "implement",
            "next": "2026-11-23T08:00:00Z",
            "key": null,
            "task": null,
            "task_state": null,
            "last": null,
            "last_outcome": null,
            "last_reason": null,
            "last_task": null,
            "last_task_state": null,
            "last_failed": null,
        }])
    );
}

const SUPPORT_DAY: &str = r#"
source = "schedule"
repo = "owner/repo"
at = "09:00"
every = "1h"
until = "18:00"
timezone = "Europe/Paris"
key = "support-day"
workflow = "implement"
"#;

#[test]
fn a_schedule_past_its_until_fires_next_at_the_start_of_its_next_day_and_names_its_task() {
    let setup = Setup::new("schedules-until", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE tasks SET key = 'schedule:support-day', state = 'asleep' WHERE id = 2",
        [],
    )
    .unwrap();
    setup.schedule("support", SUPPORT_DAY);

    let factory = setup.factory();
    let args = ["schedules", factory.as_str(), "--json"];
    let during = setup.json_at("2026-11-19T10:30:00Z", &args);
    let after = setup.json_at("2026-11-19T17:30:00Z", &args);
    let queue = setup.json_at("2026-11-19T17:30:00Z", &["queue", &factory, "--json"]);

    assert_eq!(during["schedules"][0]["next"], "2026-11-19T11:00:00Z");
    assert_eq!(
        after["schedules"],
        json!([{
            "trigger": "support",
            "workflow": "implement",
            "next": "2026-11-20T08:00:00Z",
            "key": "schedule:support-day",
            "task": 2,
            "task_state": "asleep",
            "last": null,
            "last_outcome": null,
            "last_reason": null,
            "last_task": null,
            "last_task_state": null,
            "last_failed": null,
        }])
    );
    assert_eq!(
        [&queue["up_next"][1]["task"], &queue["up_next"][1]["title"]],
        [&json!(2), &json!("Fix the")]
    );
}

#[test]
fn up_next_lists_the_next_three_runs_queued_held_or_scheduled_in_time_order() {
    let mut setup = Setup::new("up-next", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "UPDATE tasks SET state = 'held', reason = 'until tonight' WHERE id = 2;
         INSERT INTO holds (task, reason, kind, until, resume)
         VALUES (2, 'until tonight', 'time', '2026-11-17T20:00:00Z', 'queued');",
    )
    .unwrap();
    setup.schedule(
        "friday",
        &WEEKDAYS.replace(r#"["mon", "tue", "wed", "thu", "fri"]"#, r#"["fri"]"#),
    );
    setup.schedule(
        "nightly",
        "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"23:00\"\ntimezone = \"UTC\"\nworkflow = \"implement\"\n",
    );
    let factory = setup.factory();
    let address = setup.start(&["serve", &factory]);

    let queue = setup.json_at("2026-11-17T12:00:00Z", &["queue", &factory, "--json"]);

    assert_eq!(
        queue["up_next"],
        json!([
            {
                "at": "2026-11-17T12:00:00Z", "kind": "queued", "task": 1, "key": "cli:docs-1",
                "title": "Fix the docs", "trigger": null, "why": "first in the queue",
            },
            {
                "at": "2026-11-17T20:00:00Z", "kind": "held", "task": 2, "key": "cli:docs-2",
                "title": "Fix the", "trigger": null, "why": "held until 2026-11-17T20:00:00Z",
            },
            {
                "at": "2026-11-17T23:00:00Z", "kind": "scheduled", "task": null, "key": null,
                "title": null, "trigger": "nightly", "why": "schedule nightly fires",
            },
        ])
    );
    assert_eq!(api(&address, "/api/queue"), queue);
}

#[test]
fn up_next_says_a_queued_task_waits_for_its_own_reason_before_its_place() {
    let setup = Setup::new("up-next-reason", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE tasks SET reason = 'waits for its claim to reach the log' WHERE id = 1",
        [],
    )
    .unwrap();
    let factory = setup.factory();

    let queue = setup.json_at("2026-11-17T12:00:00Z", &["queue", &factory, "--json"]);

    let whys: Vec<&Value> = queue["up_next"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["why"])
        .collect();
    assert_eq!(
        whys,
        [
            &json!("waits for its claim to reach the log"),
            &json!("queue position 2")
        ]
    );
}

#[test]
fn up_next_lists_each_firing_of_a_keyless_schedule_and_none_of_a_held_one() {
    let setup = Setup::new("up-next-firings", SERVE);
    setup.schedule(
        "hourly",
        "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"13:00\"\nevery = \"1h\"\ntimezone = \"UTC\"\nworkflow = \"implement\"\n",
    );
    setup.schedule(
        "held",
        "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"12:30\"\ntimezone = \"UTC\"\nworkflow = \"implement\"\nhold = { reason = \"a person starts it\" }\n",
    );
    let factory = setup.factory();

    let queue = setup.json_at("2026-11-17T12:00:00Z", &["queue", &factory, "--json"]);

    let at: Vec<&Value> = queue["up_next"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["at"])
        .collect();
    assert_eq!(
        at,
        [
            "2026-11-17T13:00:00Z",
            "2026-11-17T14:00:00Z",
            "2026-11-17T15:00:00Z"
        ]
    );
}

const POLL: &str = r#"
source = "schedule"
repo = "owner/repo"
at = "09:00"
every = "5m"
timezone = "UTC"
key = "poll"
workflow = "implement"

[pre]
argv = ["scripts/check"]
"#;

impl Setup {
    /// A 5-minute schedule whose `pre` script is `check`, a shell script.
    fn polling(&self, check: &str) {
        use std::os::unix::fs::PermissionsExt;
        self.schedule("poll", POLL);
        let script = self.dir.join("factory/scripts/check");
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, format!("#!/bin/sh\ncat >/dev/null\n{check}")).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Fires the schedule's latest slot at `now`, routes it, and returns its `priory schedules`
    /// entry.
    fn fire_at(&self, now: &str) -> Value {
        let factory = self.factory();
        self.poll_at(&[], now);
        let routed = self
            .command()
            .env("PRIORY_NOW", now)
            .args(["daemon", &factory, "--once"])
            .output()
            .unwrap();
        succeeded(&routed);
        self.json_at(now, &["schedules", &factory, "--json"])["schedules"][0].clone()
    }

    fn task_count(&self) -> i64 {
        self.db()
            .query_row("SELECT count(*) FROM tasks", [], |row| row.get(0))
            .unwrap()
    }
}

fn last(entry: &Value) -> Value {
    json!([
        entry["last"],
        entry["last_outcome"],
        entry["last_reason"],
        entry["last_task"],
        entry["last_failed"],
    ])
}

#[test]
fn a_firing_its_pre_check_drops_leaves_no_task_and_shows_as_the_last_firing() {
    let setup = Setup::new("schedules-quiet", SERVE);
    setup.polling("echo 'the branch is green'\nexit 1\n");

    let first = setup.fire_at("2026-11-17T09:02:00Z");
    let second = setup.fire_at("2026-11-17T09:07:00Z");

    assert_eq!(
        last(&first),
        json!([
            "2026-11-17T09:00:00Z",
            "dropped",
            "the branch is green",
            null,
            null
        ])
    );
    assert_eq!(
        last(&second),
        json!([
            "2026-11-17T09:05:00Z",
            "dropped",
            "the branch is green",
            null,
            null
        ])
    );
    assert_eq!(setup.task_count(), 0);
}

#[test]
fn a_firing_whose_pre_check_fails_still_creates_a_task_and_shows_the_failure() {
    let setup = Setup::new("schedules-check-fails", SERVE);
    setup.polling("echo 'cannot reach the server' >&2\nexit 2\n");

    let entry = setup.fire_at("2026-11-17T09:02:00Z");

    assert_eq!(
        last(&entry),
        json!([
            "2026-11-17T09:00:00Z",
            "created",
            null,
            1,
            "exit 2: cannot reach the server"
        ])
    );
    assert_eq!(setup.task_count(), 1);
}

#[test]
fn a_firing_its_pre_check_passes_creates_a_task_that_a_later_drop_keeps() {
    let setup = Setup::new("schedules-check-passes", SERVE);
    setup.polling("[ -e \"$PRIORY_FACTORY/broken\" ] && exit 0\necho green\nexit 1\n");
    fs::write(setup.dir.join("factory/broken"), "").unwrap();

    let broken = setup.fire_at("2026-11-17T09:02:00Z");
    fs::remove_file(setup.dir.join("factory/broken")).unwrap();
    let green = setup.fire_at("2026-11-17T09:07:00Z");

    assert_eq!(
        last(&broken),
        json!(["2026-11-17T09:00:00Z", "created", null, 1, null])
    );
    assert_eq!(
        last(&green),
        json!(["2026-11-17T09:05:00Z", "dropped", "green", null, null])
    );
    assert_eq!(green["task"], 1, "the drop leaves the key's live task");
    assert_eq!(setup.task_count(), 1);
}

#[test]
fn a_firing_routing_skipped_or_the_intake_model_dropped_shows_that_reason() {
    let setup = Setup::new("schedules-routed-reason", SERVE);
    setup.polling("exit 0\n");
    setup.fire_at("2026-11-17T09:02:00Z");
    let factory = setup.factory();
    let entry = || {
        setup.json_at("2026-11-17T09:03:00Z", &["schedules", &factory, "--json"])["schedules"][0]
            .clone()
    };
    let db = setup.db();
    // As a skip leaves a request whose subject another workflow's task holds.
    db.execute(
        "UPDATE inbox SET outcome = 'skipped', task = NULL,
           reason = 'skipped: github:owner/repo is held by cli:docs-1 in workflow implement'
         WHERE type = 'factory.task.requested'",
        [],
    )
    .unwrap();
    let skipped = entry();
    // As the intake model's drop leaves it: the request `dropped`, its reason on its own message.
    db.execute_batch(
        "UPDATE inbox SET outcome = 'dropped', reason = NULL WHERE type = 'factory.task.requested';
         INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         SELECT 'model-drop', 'factory.intake.dropped', subject, time,
           json_object('trigger', 'poll', 'script', 'decision model m', 'reason', 'noise at 0.97',
             'request', id),
           '[]', 'ignored'
         FROM inbox WHERE type = 'factory.task.requested';",
    )
    .unwrap();
    let dropped = entry();

    assert_eq!(
        last(&skipped),
        json!([
            "2026-11-17T09:00:00Z",
            "skipped",
            "skipped: github:owner/repo is held by cli:docs-1 in workflow implement",
            null,
            null
        ])
    );
    assert_eq!(
        last(&dropped),
        json!([
            "2026-11-17T09:00:00Z",
            "dropped",
            "noise at 0.97",
            null,
            null
        ])
    );
}
