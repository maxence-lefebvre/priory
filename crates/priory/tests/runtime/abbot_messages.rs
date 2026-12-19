//! A person's message to an abbot: it starts a wake through the abbot's triage, queues behind a
//! wake that runs, is never deduped or ignored, and still reaches a retired abbot, whose other
//! triggers start nothing.

use super::abbot_wakes::{lookout, run_steps, settled, sorted, woken};
use super::*;

fn factory(setup: &Setup) -> String {
    setup.dir.join("factory").to_str().unwrap().to_owned()
}

/// Runs `priory abbot DIR ARGS...`, which must succeed.
fn abbot(setup: &Setup, args: &[&str]) {
    let dir = factory(setup);
    let mut all = vec!["abbot", dir.as_str()];
    all.extend_from_slice(args);
    let done = setup.priory(&all);
    assert!(done.status.success(), "{done:?}");
}

fn db(setup: &Setup) -> rusqlite::Connection {
    rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap()
}

/// Each task request's trigger and outcome, in log order, once there are `count`.
#[track_caller]
fn requests(setup: &Setup, count: usize) -> Vec<(String, String)> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let found: Vec<(String, String)> = db(setup)
            .prepare(
                "SELECT json_extract(data, '$.trigger'), coalesce(outcome, '') FROM inbox
                 WHERE type = 'factory.task.requested' ORDER BY seq",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        if found.len() >= count {
            return found;
        }
        assert!(Instant::now() < deadline, "the inbox holds {found:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until the daemon applied `count` retires and resumes.
#[track_caller]
fn applied(setup: &Setup, count: i64) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let noted: i64 = db(setup)
            .query_row(
                "SELECT count(*) FROM inbox WHERE type = 'priory.abbot.set' AND outcome = 'noted'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        if noted >= count {
            return;
        }
        assert!(Instant::now() < deadline, "{noted} of {count} applied");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The request of Lookout's daily compaction, as its schedule publishes it.
fn compaction() -> Message {
    let key = "schedule:abbot-lookout-compact";
    Message::new(
        "factory.task.requested",
        json!({
            "workflow": "abbot-lookout-compact",
            "key": key,
            "lane": "me/lookout",
            "trigger": "abbot-lookout-compact",
            "source": "source",
            "labels": { "abbot": "lookout" },
        }),
    )
    .subject(key)
}

fn state(setup: &Setup) -> serde_json::Value {
    let listed = setup.priory(&["abbots", &factory(setup), "--json"]);
    assert!(listed.status.success(), "{listed:?}");
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    listed["abbots"][0]["state"].clone()
}

#[test]
fn a_retired_abbots_triggers_and_schedule_start_nothing_and_a_message_still_starts_a_wake() {
    let note = json!({ "name": "note", "arguments": { "text": "Here." } });
    let mut setup = lookout("abbot-retired");
    setup.calls(&[sorted("act"), note, sorted("acted")]);
    setup.start();
    abbot(&setup, &["retire", "lookout"]);
    applied(&setup, 1);

    setup.publish(&woken(1));
    setup.publish(&compaction());
    abbot(&setup, &["say", "lookout", "Are you there?"]);

    let requests = requests(&setup, 3);
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "done");
    let journal = settled(&setup, |entries| entries.len() == 3);
    assert_eq!(
        requests,
        [
            ("agent-label".to_owned(), "retired".to_owned()),
            ("abbot-lookout-compact".to_owned(), "retired".to_owned()),
            ("abbot-lookout".to_owned(), "created".to_owned()),
        ]
    );
    assert_eq!(run_steps(&setup), ["triage", "act"]);
    assert_eq!(journal[0], ("heard".to_owned(), json!("Are you there?"), 1));
    assert_eq!(journal[1].1["outcome"], "act");
    assert_eq!(journal[2], ("said".to_owned(), json!("Here."), 1));
    assert_eq!(state(&setup), "retired");
}

#[test]
fn a_retire_outlives_a_restart_and_resume_turns_the_triggers_back_on() {
    let mut setup = lookout("abbot-resume");
    setup.calls(&[sorted("ignore")]);
    setup.start();
    abbot(&setup, &["retire", "lookout"]);
    applied(&setup, 1);
    setup.crash();
    setup.start();
    setup.publish(&woken(1));
    requests(&setup, 1);

    abbot(&setup, &["resume", "lookout"]);
    applied(&setup, 2);
    setup.publish(&woken(2));

    let requests = requests(&setup, 2);
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "done");
    assert_eq!(
        requests,
        [
            ("agent-label".to_owned(), "retired".to_owned()),
            ("agent-label".to_owned(), "created".to_owned()),
        ]
    );
    assert_eq!(state(&setup), "asleep");
}

#[test]
fn a_message_while_awake_queues_behind_the_wake_and_is_never_deduped_or_ignored() {
    let note = json!({ "name": "note", "arguments": { "text": "On it." } });
    let mut setup = lookout("abbot-awake");
    setup.calls(&[sorted("ignore"), sorted("note"), note, sorted("acted")]);
    setup.hold("hold-call");
    setup.publish(&woken(1));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);

    abbot(&setup, &["say", "lookout", "Look at checkout."]);
    abbot(&setup, &["say", "lookout", "Look at checkout."]);
    requests(&setup, 3);
    let waits = |setup: &Setup| -> Option<String> {
        db(setup)
            .query_row(
                "SELECT reason FROM tasks WHERE key = 'abbot:lookout'",
                [],
                |row| row.get(0),
            )
            .ok()
            .flatten()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while !waits(&setup).is_some_and(|reason| reason.contains("is awake")) {
        assert!(
            Instant::now() < deadline,
            "the message reads {:?}",
            waits(&setup)
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(state(&setup), "awake");
    setup.release("hold-call");

    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|task| task[4] == "done")
    });
    let journal = settled(&setup, |entries| entries.len() == 5);
    let kinds: Vec<&str> = journal.iter().map(|(kind, ..)| kind.as_str()).collect();
    assert_eq!(kinds, ["heard", "heard", "triage", "triage", "said"]);
    assert_eq!(journal[0].1, journal[1].1);
    assert_eq!(journal[2].1["outcome"], "ignore");
    assert_eq!(
        (&journal[3].1["outcome"], &journal[3].1["triaged"]),
        (&json!("act"), &json!("note"))
    );
    assert_eq!(run_steps(&setup), ["triage", "triage", "act"]);
}
