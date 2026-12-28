use super::*;
use rusqlite::OptionalExtension;

const CALL: &str = "0a1b2c3d-0000-4000-8000-0000000000a1";

fn held(text: &str, revision: i64, hold_ms: u64, call: &str) -> String {
    json!({ "text": text, "revision": revision, "hold_ms": hold_ms, "call": call }).to_string()
}

fn delete(address: &str, path: &str, extra: &str) -> (u16, String) {
    raw(
        address,
        &format!(
            "DELETE {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\n{extra}\r\n"
        ),
    )
}

fn listed(address: &str, id: i64) -> Value {
    let asks = api(address, "/api/asks");
    asks["asks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ask| ask["id"] == id)
        .cloned()
        .unwrap()
}

fn prompts(setup: &Setup, text: &str) -> i64 {
    setup
        .db()
        .query_row(
            "SELECT count(*) FROM outbox WHERE text LIKE '%' || ?1 || '%'",
            [text],
            |row| row.get(0),
        )
        .unwrap()
}

fn outcome(setup: &Setup, call: &str) -> Option<String> {
    setup
        .db()
        .query_row(
            "SELECT outcome FROM pending_answers WHERE call = ?1",
            [call],
            |row| row.get(0),
        )
        .optional()
        .unwrap()
        .flatten()
}

fn waiting(setup: &Setup) -> i64 {
    setup
        .db()
        .query_row(
            "SELECT count(*) FROM pending_answers WHERE outcome IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn a_held_answer_shows_on_every_client_and_applies_once_with_no_page_left_to_send_it() {
    let mut setup = Setup::new("undo-applies", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["daemon", &setup.factory()]);

    let first = post(
        &address,
        "/api/asks/1/answer",
        "",
        &held("left", 2, 1500, CALL),
    );
    let resent = post(
        &address,
        "/api/asks/1/answer",
        "",
        &held("left", 2, 1500, CALL),
    );
    let other_tab = listed(&address, 1);

    assert_eq!(first.0, 200, "{}", first.1);
    let said = |reply: &str| serde_json::from_str::<Value>(reply).unwrap()["ok"].clone();
    assert_eq!((resent.0, said(&resent.1)), (200, said(&first.1)));
    assert_eq!(other_tab["state"], "open");
    assert_eq!(other_tab["pending"]["answer"], "left");
    assert_eq!(other_tab["pending"]["call"], CALL);
    // The page sends nothing more: the daemon applies it at its deadline.
    eventually("the held answer to apply", || {
        listed(&address, 1)["state"] == "answered"
    });
    let ask = listed(&address, 1);
    assert_eq!(
        (&ask["answer"], &ask["answered_by"]),
        (&json!("left"), &json!("serve"))
    );
    assert!(ask["pending"].is_null(), "{ask}");
    assert_eq!(prompts(&setup, "Answer to ask 1 (revision 2): left"), 1);
    assert_eq!(outcome(&setup, CALL).as_deref(), Some("applied"));
    // An undo that comes too late says the answer applied, never that it was refused.
    let undo = delete(&address, &format!("/api/asks/1/answer/{CALL}"), "");
    assert_eq!(undo.0, 409, "{}", undo.1);
    assert!(
        undo.1.contains(r#"ask 1: the answer \"left\" applied at "#),
        "{}",
        undo.1
    );
    // Once `calls` forgot the call, a resend is refused and the daemon keeps serving.
    setup
        .db()
        .execute("DELETE FROM calls WHERE id = ?1", [CALL])
        .unwrap();
    let late = post(
        &address,
        "/api/asks/1/answer",
        "",
        &held("left", 2, 1500, CALL),
    );
    assert_eq!(late.0, 409, "{}", late.1);
    assert!(late.1.contains("already held an answer"), "{}", late.1);
    assert_eq!(listed(&address, 1)["answer"], "left");
}

#[test]
fn a_held_answer_outlives_a_killed_daemon_and_applies_once_after_its_restart() {
    let mut setup = Setup::new("undo-restart", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["daemon", &setup.factory()]);

    let sent = post(
        &address,
        "/api/asks/1/answer",
        "",
        &held("left", 2, 3000, CALL),
    );
    // `stop` sends SIGKILL, as a crash would.
    setup.stop();
    let after_crash = waiting(&setup);
    let address = setup.start(&["daemon", &setup.factory()]);

    assert_eq!(sent.0, 200, "{}", sent.1);
    assert_eq!(after_crash, 1, "it still waits");
    eventually("the held answer to apply", || {
        outcome(&setup, CALL).as_deref() == Some("applied")
    });
    assert_eq!(listed(&address, 1)["answer"], "left");
    assert_eq!(prompts(&setup, "Answer to ask 1 (revision 2): left"), 1);
}

#[test]
fn a_withdraw_sends_nothing_and_one_that_meets_the_deadline_never_applies_with_it() {
    let mut setup = Setup::new("undo-withdraw", SERVE);
    setup.asleep_on_ask();
    // A written answer to a hold's ask leaves the ask open, so it takes one held answer after another.
    setup
        .db()
        .execute_batch(
            "INSERT INTO holds (task, reason, kind, target, resume, ask)
             VALUES (1, 'b', 'person', 2, 'ready', 1)",
        )
        .unwrap();
    let address = setup.start(&["daemon", &setup.factory()]);

    let sent = post(
        &address,
        "/api/asks/1/answer",
        "",
        &held("first try", 2, 10_000, CALL),
    );
    let undone = delete(&address, &format!("/api/asks/1/answer/{CALL}"), "");
    let again = delete(&address, &format!("/api/asks/1/answer/{CALL}"), "");
    let early = "0a1b2c3d-0000-4000-8000-0000000000ff";
    let before_its_answer = delete(&address, &format!("/api/asks/1/answer/{early}"), "");
    let delayed = post(
        &address,
        "/api/asks/1/answer",
        "",
        &held("too late", 2, 500, early),
    );

    assert_eq!(sent.0, 200, "{}", sent.1);
    assert_eq!(undone.0, 200, "{}", undone.1);
    let said = |reply: &str| serde_json::from_str::<Value>(reply).unwrap()["ok"].clone();
    assert_eq!(
        said(&undone.1),
        r#"ask 1: the answer "first try" is withdrawn, and nothing was sent"#
    );
    assert_eq!(
        said(&before_its_answer.1),
        "ask 1: the answer is withdrawn before it arrived, and nothing will be sent"
    );
    assert_eq!((again.0, said(&again.1)), (200, said(&undone.1)));
    assert_eq!(before_its_answer.0, 200, "{}", before_its_answer.1);
    assert_eq!(delayed.0, 422, "{}", delayed.1);
    assert!(delayed.1.contains("withdrawn before"), "{}", delayed.1);
    assert_eq!(prompts(&setup, "too late"), 0);
    assert!(listed(&address, 1)["pending"].is_null());
    assert_eq!(prompts(&setup, "first try"), 0);
    for (round, wait) in [0, 400, 800, 1200, 1600].into_iter().enumerate() {
        let call = format!("0a1b2c3d-0000-4000-8000-0000000001{round:02}");
        let text = format!("round {round}");
        let sent = post(
            &address,
            "/api/asks/1/answer",
            "",
            &held(&text, 2, 500, &call),
        );
        assert_eq!(sent.0, 200, "{}", sent.1);
        std::thread::sleep(Duration::from_millis(wait));
        let undo = delete(&address, &format!("/api/asks/1/answer/{call}"), "");
        eventually("the held answer to end", || {
            outcome(&setup, &call).is_some()
        });
        let ended = outcome(&setup, &call).unwrap();
        match undo.0 {
            200 => assert_eq!((ended.as_str(), prompts(&setup, &text)), ("withdrawn", 0)),
            409 => assert_eq!((ended.as_str(), prompts(&setup, &text)), ("applied", 1)),
            status => panic!("{status}: {}", undo.1),
        }
    }
}

#[test]
fn a_held_answer_to_an_ask_that_closed_or_moved_meanwhile_is_refused_and_says_why() {
    let mut setup = Setup::new("undo-moved", SERVE);
    setup.asleep_on_ask();
    setup
        .db()
        .execute_batch(
            "INSERT INTO asks (task, step, kind, revision, question, options)
             VALUES (1, 'implement', 'agent', 1, 'Two?', '[\"a\",\"b\"]'),
                    (1, 'implement', 'agent', 1, 'Three?', '[\"a\",\"b\"]');",
        )
        .unwrap();
    let address = setup.start(&["daemon", &setup.factory()]);
    let calls = [
        (1, 2, "0a1b2c3d-0000-4000-8000-0000000002a1"),
        (2, 1, "0a1b2c3d-0000-4000-8000-0000000002a2"),
        (3, 1, "0a1b2c3d-0000-4000-8000-0000000002a3"),
    ];
    for (ask, revision, call) in calls {
        let path = format!("/api/asks/{ask}/answer");
        let sent = post(&address, &path, "", &held("left", revision, 2000, call));
        assert_eq!(sent.0, 200, "{}", sent.1);
    }

    let db = setup.db();
    db.execute(
        "UPDATE asks SET withdrawn = 1, withdrawn_reason = 'moved-on' WHERE id = 1",
        [],
    )
    .unwrap();
    db.execute("UPDATE asks SET revision = 2 WHERE id = 2", [])
        .unwrap();
    db.execute(
        "UPDATE asks SET answer = 'b', answered = '2026-12-25T10:00:00Z', answered_by = 'auto'
         WHERE id = 3",
        [],
    )
    .unwrap();

    for (ask, _, call) in calls {
        eventually("the held answer to end", || outcome(&setup, call).is_some());
        assert_eq!(
            outcome(&setup, call).as_deref(),
            Some("refused"),
            "ask {ask}"
        );
        let listed = listed(&address, ask);
        assert!(listed["pending"].is_null(), "{listed}");
        let refused = &listed["refused"][0];
        assert_eq!(
            (&refused["answer"], &refused["by"]),
            (&json!("left"), &json!("serve"))
        );
    }
    assert_eq!(listed(&address, 3)["answer"], "b");
    assert_eq!(prompts(&setup, "left"), 0);
}

#[test]
fn a_held_answer_refused_at_once_stays_on_the_ask_as_a_refused_answer_does() {
    let mut setup = Setup::new("undo-refused-at-once", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["daemon", &setup.factory()]);

    // Ask 1 is at revision 2, so an answer to revision 1 is refused before it is held.
    let refused = post(
        &address,
        "/api/asks/1/answer",
        "",
        &held("left", 1, 5000, CALL),
    );

    assert!(refused.0 >= 400, "{}", refused.1);
    assert_eq!(outcome(&setup, CALL), None);
    let ask = listed(&address, 1);
    assert!(ask["pending"].is_null(), "{ask}");
    let kept = &ask["refused"][0];
    assert_eq!(
        (&kept["answer"], &kept["by"]),
        (&json!("left"), &json!("serve")),
        "{ask}"
    );
}

#[test]
fn an_answer_that_cannot_be_undone_takes_no_hold_and_the_server_says_so() {
    let mut setup = Setup::new("undo-refused", SERVE);
    fs::write(setup.dir.join("factory/workflows/implement.toml"), GATED).unwrap();
    setup.asleep_on_ask();
    setup
        .db()
        .execute_batch(
            // The gate names no real run.
            "PRAGMA foreign_keys = OFF;
             INSERT INTO asks (task, step, kind, revision, question, options, command)
             VALUES (1, 'implement', 'agent', 1, 'Deploy?', '[\"deploy\",\"wait\"]',
               json_object('argv', json_array('deploy'), 'target', 'prod', 'dir', '/tmp',
                 'runs', json_array('deploy')));
             INSERT INTO asks (task, step, kind, revision, question, options)
             VALUES (1, 'implement', 'agent', 1, 'Read this?', '[\"ok\",\"no\"]');
             INSERT INTO ask_reviews (ask) VALUES (3);
             INSERT INTO asks (task, step, kind, revision, question, options)
             VALUES (2, 'implement', 'step', 1, 'Approve?', '[\"approved\",\"rejected\"]');
             INSERT INTO asks (task, step, kind, revision, question, options)
             VALUES (2, 'approve-pr', 'agent', 1, 'Release?', '[\"release\",\"drop\"]');
             INSERT INTO holds (task, reason, kind, resume, ask) VALUES (2, 'b', 'person', 'queued', 5);
             UPDATE tasks SET step = 'approve-pr' WHERE id = 2;
             INSERT INTO asks (task, step, kind, revision, question, options)
             VALUES (1, 'implement', 'agent', 1, 'Gates hold results.',
               '[\"grade again\",\"let it through\"]');
             INSERT INTO gates (run, task, step, outcome, arguments, result, scorers, ask)
             VALUES (1, 1, 'implement', 'passed', '{}', '{}', '[]', 6);
             INSERT INTO asks (task, step, kind, revision, question, options, answer, answered,
               answered_by)
             VALUES (1, 'implement', 'agent', 1, 'Again?', '[\"a\",\"b\"]', 'a',
               '2026-12-25T10:00:00Z', 'autopilot');",
        )
        .unwrap();
    let address = setup.start(&["daemon", &setup.factory()]);

    for (ask, text, why) in [
        (2, "deploy", "irreversible step or a command"),
        (3, "ok", "review ask"),
        (4, "rejected", "drops its task"),
        (5, "release", "held before an irreversible step"),
        (6, "let it through", "lets a gate's results through"),
        (7, "b", "already answered by autopilot"),
    ] {
        let path = format!("/api/asks/{ask}/answer");
        let call = format!("0a1b2c3d-0000-4000-8000-0000000003{ask:02}");
        let refused = post(&address, &path, "", &held(text, 1, 5000, &call));
        // An answered ask is closed, so its refusal carries the ask.
        let status = if ask == 7 { 409 } else { 422 };
        assert_eq!(refused.0, status, "ask {ask}: {}", refused.1);
        assert!(refused.1.contains(why), "ask {ask}: {}", refused.1);
        assert_eq!(outcome(&setup, &call), None);
    }
    let rows: i64 = setup
        .db()
        .query_row("SELECT count(*) FROM pending_answers", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0);
    let state: String = setup
        .db()
        .query_row("SELECT state FROM tasks WHERE id = 2", [], |row| row.get(0))
        .unwrap();
    assert_ne!(state, "dropped");
    assert_eq!(listed(&address, 5)["state"], "open");
}

#[test]
fn an_irreversible_ask_holds_only_the_options_that_let_nothing_irreversible_run() {
    let mut setup = Setup::new("undo-per-option", SERVE);
    let workflow = GATED.replace(
        "options = [\"open\", \"stop\"]\nnext = { open = \"open-pr\", stop = \"stop\" }",
        "options = [\"open\", \"wait\", \"stop\"]\nnext = { open = \"open-pr\", wait = \"approve-pr\", stop = \"stop\" }",
    );
    assert_ne!(workflow, GATED);
    fs::write(setup.dir.join("factory/workflows/implement.toml"), workflow).unwrap();
    setup.asleep_on_ask();
    setup
        .db()
        .execute_batch(
            "INSERT INTO asks (task, step, kind, revision, question, options, command)
             VALUES (1, 'implement', 'agent', 1, 'Deploy?', '[\"deploy\",\"wait\"]',
               json_object('argv', json_array('deploy'), 'target', 'prod', 'dir', '/tmp',
                 'runs', json_array('deploy')));
             UPDATE tasks SET step = 'approve-pr', state = 'asleep' WHERE id = 2;
             INSERT INTO asks (task, step, kind, revision, question, options)
             VALUES (2, 'approve-pr', 'step', 1, 'Open it?', '[\"open\",\"wait\",\"stop\"]');
             INSERT INTO asks (task, step, kind, revision, question, options, command)
             VALUES (1, 'implement', 'agent', 1, 'Deploy now?', '[\"deploy\",\"wait\"]',
               json_object('argv', json_array('deploy'), 'target', 'prod', 'dir', '/tmp',
                 'runs', json_array('deploy')));",
        )
        .unwrap();
    let address = setup.start(&["daemon", &setup.factory()]);

    assert_eq!(listed(&address, 2)["undoable"], json!(["wait"]));
    assert_eq!(listed(&address, 3)["undoable"], json!(["wait", "stop"]));
    for (ask, text) in [(2, "deploy"), (3, "open")] {
        let call = format!("0a1b2c3d-0000-4000-8000-0000000004{ask:02}");
        let refused = post(
            &address,
            &format!("/api/asks/{ask}/answer"),
            "",
            &held(text, 1, 5000, &call),
        );
        assert_eq!(refused.0, 422, "ask {ask}: {}", refused.1);
        assert!(
            refused.1.contains("irreversible step or a command"),
            "ask {ask}: {}",
            refused.1
        );
    }
    // Words that answer an option a tap arms first need its second press, which sends the option.
    for (ask, words, option) in [
        (3, " Open ", "open"),
        (3, "open: after the release", "open"),
        (4, "Deploy", "deploy"),
    ] {
        let path = format!("/api/asks/{ask}/answer");
        let written = json!({ "text": words, "revision": 1 }).to_string();
        let refused = post(&address, &path, "", &written);
        assert_eq!(refused.0, 422, "{words}: {}", refused.1);
        let why = format!("these words answer {option}, which cannot be undone");
        assert!(refused.1.contains(&why), "{words}: {}", refused.1);
    }
    let other = json!({ "text": "Not yet: check the logs.", "revision": 1 }).to_string();
    let sent = post(&address, "/api/asks/4/answer", "", &other);
    assert_eq!(sent.0, 200, "{}", sent.1);
    for ask in [2, 3] {
        let call = format!("0a1b2c3d-0000-4000-8000-0000000005{ask:02}");
        let path = format!("/api/asks/{ask}/answer");
        let held = post(&address, &path, "", &held("wait", 1, 1000, &call));
        assert_eq!(held.0, 200, "ask {ask}: {}", held.1);
        eventually("the held wait to apply", || {
            outcome(&setup, &call).as_deref() == Some("applied")
        });
        assert_eq!(listed(&address, ask)["answer"], "wait");
    }
}

#[test]
fn a_held_answer_blocks_a_dismiss_but_not_a_new_revision_and_its_refusal_reaches_the_report() {
    let mut setup = Setup::new("undo-revision", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["daemon", &setup.factory()]);
    let sent = post(
        &address,
        "/api/asks/1/answer",
        "",
        &held("left", 2, 2000, CALL),
    );

    let dismissed = post(&address, "/api/asks/1/dismiss", "", r#"{"revision": 2}"#);
    setup
        .db()
        .execute("UPDATE asks SET revision = 3 WHERE id = 1", [])
        .unwrap();
    let answered = post(
        &address,
        "/api/asks/1/answer",
        "",
        &json!({ "option": "right", "revision": 3 }).to_string(),
    );

    assert_eq!(sent.0, 200, "{}", sent.1);
    assert_eq!(dismissed.0, 409, "{}", dismissed.1);
    assert!(dismissed.1.contains("holds the answer"), "{}", dismissed.1);
    assert_eq!(answered.0, 200, "{}", answered.1);
    eventually("the held answer to end", || outcome(&setup, CALL).is_some());
    assert_eq!(outcome(&setup, CALL).as_deref(), Some("refused"));
    let ask = listed(&address, 1);
    assert_eq!(
        (&ask["state"], &ask["answer"]),
        (&json!("answered"), &json!("right"))
    );
    let reported: i64 = setup
        .db()
        .query_row(
            "SELECT count(*) FROM inbox WHERE outcome = 'report'
               AND json_extract(data, '$.line') LIKE '%held answer \"left\" to ask 1 was refused%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(reported, 1);
}

#[test]
fn a_held_answer_turns_away_a_second_person_priory_answer_and_autopilot_until_it_is_undone() {
    let mut setup = Setup::new("undo-others", SERVE);
    setup.asleep_on_ask();
    // Autopilot judges the open asks in order, so a note on ask 2 means it passed ask 1.
    setup
        .db()
        .execute(
            "INSERT INTO asks (task, step, kind, revision, question, options)
             VALUES (1, 'implement', 'agent', 1, 'Witness?', '[\"a\",\"b\"]')",
            [],
        )
        .unwrap();
    let address = setup.start(&["daemon", &setup.factory()]);
    let sent = post(
        &address,
        "/api/asks/1/answer",
        "",
        &held("left", 2, 10_000, CALL),
    );

    let second = post(
        &address,
        "/api/asks/1/answer",
        "",
        &json!({ "option": "right", "revision": 2 }).to_string(),
    );
    let terminal = setup.priory(&["answer", "--revision", "2", "1", "right"]);
    succeeded(&setup.priory(&["autopilot", "on", &setup.factory(), "--for", "1h"]));
    let judged = |ask: i64| -> i64 {
        setup
            .db()
            .query_row(
                "SELECT count(*) FROM autopilot_asks WHERE ask = ?1",
                [ask],
                |row| row.get(0),
            )
            .unwrap()
    };
    eventually("autopilot to judge ask 2", || judged(2) > 0);
    let while_held = judged(1);
    let undone = delete(&address, &format!("/api/asks/1/answer/{CALL}"), "");

    assert_eq!(sent.0, 200, "{}", sent.1);
    assert_eq!(second.0, 409, "{}", second.1);
    let second: Value = serde_json::from_str(&second.1).unwrap();
    let error = second["error"].as_str().unwrap();
    assert!(error.contains("holds the answer \"left\""), "{second}");
    assert_eq!(second["ask"]["pending"]["answer"], "left");
    assert!(!terminal.status.success());
    let said = String::from_utf8_lossy(&terminal.stderr);
    assert!(said.contains("holds the answer \"left\""), "{said}");
    assert_eq!(while_held, 0, "autopilot left the held ask alone");
    assert_eq!(undone.0, 200, "{}", undone.1);
    eventually("autopilot to judge ask 1 once it is free", || judged(1) > 0);
    assert_eq!(prompts(&setup, "right"), 0);
}

#[test]
fn a_hold_the_server_cannot_keep_is_refused_before_it_reaches_the_daemon() {
    let mut setup = Setup::new("undo-bad", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["serve", &setup.factory()]);
    let answer = |body: &Value| post(&address, "/api/asks/1/answer", "", &body.to_string()).0;

    assert_eq!(
        answer(&json!({ "text": "left", "revision": 2, "hold_ms": 5000 })),
        400
    );
    for hold_ms in [0, 10_001] {
        let body = json!({ "text": "left", "revision": 2, "hold_ms": hold_ms, "call": CALL });
        assert_eq!(answer(&body), 400, "{hold_ms}");
    }
    let remote = post(
        &address,
        "/api/asks/other%3A5/answer",
        "",
        &held("left", 1, 5000, CALL),
    );
    assert_eq!(remote.0, 422, "{}", remote.1);
    assert!(remote.1.contains("another runner's"), "{}", remote.1);
    assert_eq!(delete(&address, "/api/asks/1/answer/not-a-call", "").0, 400);
    let posted = post(&address, &format!("/api/asks/1/answer/{CALL}"), "", "{}");
    assert_eq!(posted.0, 405, "{}", posted.1);
    let foreign = delete(
        &address,
        &format!("/api/asks/1/answer/{CALL}"),
        "Origin: http://evil.example\r\n",
    );
    assert_eq!(foreign.0, 403, "{}", foreign.1);
}
