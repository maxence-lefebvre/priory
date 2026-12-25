use super::*;

const SCHEDULE: &str = r#"
source = "schedule"
repo = "owner/repo"
at = "09:00"
timezone = "Europe/Paris"
workflow = "implement"
band = "today"
"#;

/// A factory with the `standup` schedule trigger, firing at 09:00 Paris time.
fn scheduled(name: &str) -> Setup {
    let setup = Setup::new(name, &[]);
    write(&setup.dir.join("factory/triggers/standup.toml"), SCHEDULE);
    setup
}

#[test]
fn a_schedule_triggers_repository_is_polled_without_a_github_trigger() {
    let setup = Setup::new(
        "schedule-repo",
        &[(
            "repos/other/repo/issues/events",
            json!([labeled(100, 41, "bug")]),
        )],
    );
    fs::remove_file(setup.dir.join("factory/triggers/agent-label.toml")).unwrap();
    write(
        &setup.dir.join("factory/triggers/standup.toml"),
        &SCHEDULE.replace("owner/repo", "other/repo"),
    );

    succeeded(&setup.intake_at("2026-11-19T07:00:00Z"));

    let repos: Vec<_> = setup
        .output()
        .into_iter()
        .filter(|stored| stored.message.kind == "factory.intake.baseline")
        .map(|stored| stored.message.data["repo"].clone())
        .collect();
    assert!(repos.contains(&json!("other/repo")), "{repos:?}");
}

#[test]
fn a_due_schedule_requests_one_task() {
    let setup = scheduled("schedule-due");

    succeeded(&setup.intake_at("2026-11-19T08:30:00Z"));

    let published = setup.published();
    assert_eq!(
        kinds(&published),
        ["schedule.fired", "factory.task.requested"]
    );
    let (source, task) = (&published[0].message, &published[1].message);
    assert_eq!(
        source.data,
        json!({ "trigger": "standup", "scheduled": "2026-11-19T08:00:00Z" })
    );
    assert_eq!(
        task.data,
        json!({
            "workflow": "implement",
            "key": "schedule:standup@2026-11-19T08:00:00Z",
            "band": "today",
            "lane": null,
            "trigger": "standup",
            "source": source.id.to_string(),
            "scheduled": "2026-11-19T08:00:00Z",
            "due": "2026-11-19T09:00:00",
            "prompt": null
        })
    );
}

const SUPPORT_DAY: &str = r#"
source = "schedule"
repo = "owner/repo"
at = "09:00"
every = "1h"
until = "12:00"
timezone = "Europe/Paris"
key = "support-day"
prompt = "Sweep the support queue."
workflow = "implement"
"#;

#[test]
fn a_recurring_schedule_fires_every_slot_until_its_end_under_one_key() {
    let setup = scheduled("schedule-until");
    write(
        &setup.dir.join("factory/triggers/standup.toml"),
        SUPPORT_DAY,
    );

    // 10:30, 12:30 and 13:30 in Paris: the 10:00 and 12:00 firings, then none past 12:00.
    for now in [
        "2026-11-19T09:30:00Z",
        "2026-11-19T11:30:00Z",
        "2026-11-19T12:30:00Z",
    ] {
        succeeded(&setup.intake_at(now));
    }

    let tasks = tasks(&setup);
    let fired: Vec<_> = tasks.iter().map(|task| &task.data["scheduled"]).collect();
    assert_eq!(fired, ["2026-11-19T09:00:00Z", "2026-11-19T11:00:00Z"]);
    assert!(
        tasks
            .iter()
            .all(|task| task.data["key"] == "schedule:support-day"
                && task.data["prompt"] == "Sweep the support queue."),
        "{tasks:?}"
    );
}

#[test]
fn a_second_poll_in_the_same_slot_requests_no_task() {
    let setup = scheduled("schedule-same-slot");
    succeeded(&setup.intake_at("2026-11-19T08:30:00Z"));

    succeeded(&setup.intake_at("2026-11-19T08:31:00Z"));

    assert_eq!(tasks(&setup).len(), 1);
}

#[test]
fn a_restart_after_several_missed_slots_requests_one_task() {
    let setup = scheduled("schedule-missed");
    succeeded(&setup.intake_at("2026-11-16T08:30:00Z"));

    succeeded(&setup.intake_at("2026-11-19T10:00:00Z"));

    let keys: Vec<_> = tasks(&setup)
        .into_iter()
        .map(|task| task.data["key"].clone())
        .collect();
    assert_eq!(
        keys,
        [
            "schedule:standup@2026-11-16T08:00:00Z",
            "schedule:standup@2026-11-19T08:00:00Z"
        ]
    );
}

#[test]
fn a_firing_older_than_late_is_skipped_and_a_younger_one_fires() {
    let late = format!("{SCHEDULE}late = \"1h\"\n");
    let stale = scheduled("schedule-late-stale");
    write(&stale.dir.join("factory/triggers/standup.toml"), &late);
    let fresh = scheduled("schedule-late-fresh");
    write(&fresh.dir.join("factory/triggers/standup.toml"), &late);

    // The 09:00 Paris slot is 08:00Z: 2h old, then 30m old.
    let skipped = stale.intake_at("2026-11-19T10:00:00Z");
    succeeded(&fresh.intake_at("2026-11-19T08:30:00Z"));

    succeeded(&skipped);
    assert_eq!(
        kinds(&stale.published()),
        Vec::<&str>::new(),
        "a late firing publishes nothing"
    );
    let stderr = String::from_utf8_lossy(&skipped.stderr);
    assert!(
        stderr.contains("schedule standup: skipped the 2026-11-19T08:00:00Z firing"),
        "{stderr}"
    );
    let keys: Vec<_> = tasks(&fresh)
        .into_iter()
        .map(|task| task.data["key"].clone())
        .collect();
    assert_eq!(keys, ["schedule:standup@2026-11-19T08:00:00Z"]);
}

#[test]
fn a_schedule_waits_for_its_time_and_its_days() {
    let setup = scheduled("schedule-days");
    let weekdays = format!("{SCHEDULE}days = [\"mon\", \"tue\", \"wed\", \"thu\", \"fri\"]\n");
    write(&setup.dir.join("factory/triggers/standup.toml"), &weekdays);

    // Saturday 2026-11-21, after 09:00 Paris: the latest firing is Friday's.
    succeeded(&setup.intake_at("2026-11-21T10:00:00Z"));
    // Monday before 09:00 Paris: still Friday's.
    succeeded(&setup.intake_at("2026-11-23T07:59:00Z"));

    let tasks = tasks(&setup);
    assert_eq!(tasks.len(), 1);
    assert_eq!(
        tasks[0].data["key"],
        "schedule:standup@2026-11-20T08:00:00Z"
    );
}

#[test]
fn a_duration_until_ends_at_midnight() {
    let setup = scheduled("schedule-midnight");
    let late = "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"23:00\"\ndays = [\"fri\"]\nevery = \"1h\"\nuntil = \"2h\"\ntimezone = \"UTC\"\nworkflow = \"implement\"\n";
    write(&setup.dir.join("factory/triggers/standup.toml"), late);

    // Friday 23:30, then Saturday 00:30.
    succeeded(&setup.intake_at("2026-11-20T23:30:00Z"));
    succeeded(&setup.intake_at("2026-11-21T00:30:00Z"));

    let fired: Vec<_> = tasks(&setup)
        .into_iter()
        .map(|task| task.data["scheduled"].clone())
        .collect();
    assert_eq!(fired, ["2026-11-20T23:00:00Z"]);
}

#[test]
fn a_trigger_lane_goes_into_its_task_request() {
    let setup = Setup::baseline("trigger-lane");
    write(
        &setup.dir.join("factory/triggers/agent-label.toml"),
        &format!("{TRIGGER}lane = \"3D/mobile\"\n"),
    );
    setup.answer(&[(EVENTS_PATH, json!([labeled(101, 42, "agent")]))]);

    succeeded(&setup.intake());

    let published = setup.published();
    assert_eq!(published[2].message.data["lane"], "3D/mobile");
}

const BONJOUR: &str =
    "name = \"Bonjour\"\nagent = \"bonjour\"\nlane = \"me/standup\"\ntriggers = [\"standup\"]\n";

const TRIAGER: &str = "+++\ndescription = \"Sorts Bonjour's wakes.\"\nharness = \"claude-code\"\nmodel = \"haiku\"\n+++\nSort the wake.\n";

const WAKE: &str = "start = \"triage\"\n\n[[steps]]\nid = \"triage\"\ndecides = \"model\"\nagent = \"triager\"\nprompt = \"Sort it.\"\neffect = \"read\"\nnext = { ignore = \"done\", note = \"done\", act = \"done\", ask = \"done\" }\n";

/// The schedule factory with the abbot Bonjour, whose `standup` wakes start with a triage step.
fn with_bonjour(name: &str, abbot: &str) -> Setup {
    let setup = scheduled(name);
    let factory = setup.dir.join("factory");
    write(&factory.join("agents/bonjour/agent.md"), SPEAKER);
    write(&factory.join("agents/triager/agent.md"), TRIAGER);
    write(&factory.join("workflows/wake.toml"), WAKE);
    write(
        &factory.join("triggers/standup.toml"),
        &SCHEDULE.replace("\"implement\"", "\"wake\""),
    );
    write(&factory.join("abbots/bonjour.toml"), abbot);
    setup
}

const SPEAKER: &str = "+++\ndescription = \"Speaks for Bonjour.\"\nharness = \"claude-code\"\n+++\nYou keep the person's day.\n";

#[test]
fn an_abbots_schedule_starts_a_task_with_its_lane_and_label() {
    let setup = with_bonjour("schedule-abbot", BONJOUR);

    succeeded(&setup.intake_at("2026-11-19T08:30:00Z"));
    let output = harness::priory()
        .args([
            "daemon",
            setup.dir.join("factory").to_str().unwrap(),
            "--once",
        ])
        .env("HERDR_BUS_DB", setup.dir.join("bus.db"))
        .env("PRIORY_DB", setup.dir.join("priory.db"))
        .output()
        .unwrap();
    succeeded(&output);

    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let (lane, labels): (String, String) = db
        .query_row(
            "SELECT lane, labels FROM tasks WHERE key = 'schedule:standup@2026-11-19T08:00:00Z'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(lane, "me/standup");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&labels).unwrap(),
        json!({ "abbot": "bonjour" })
    );
}

#[test]
fn an_abbots_daily_compaction_fires_at_its_compact_at_with_its_lane_and_label() {
    let abbot = format!("{BONJOUR}compact_at = \"04:17\"\n");
    let setup = with_bonjour("schedule-compaction", &abbot);

    succeeded(&setup.intake_at("2026-11-19T08:30:00Z"));

    let published = setup.published();
    let compaction = published
        .iter()
        .map(|stored| &stored.message)
        .find(|message| {
            message.kind == "factory.task.requested"
                && message.data["trigger"] == "abbot-bonjour-compact"
        })
        .expect("the compaction fired");
    assert_eq!(compaction.data["workflow"], "abbot-bonjour-compact");
    assert_eq!(compaction.data["lane"], "me/standup");
    assert_eq!(compaction.data["labels"], json!({ "abbot": "bonjour" }));
    let slot = compaction.data["scheduled"].as_str().unwrap();
    assert!(slot.ends_with(":17:00Z"), "{slot}");
}
