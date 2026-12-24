use super::*;

#[test]
fn a_comment_on_a_done_tasks_own_issue_or_thread_reopens_it() {
    let issue_comment = Message::new(
        "github.issues.comment",
        json!({ "repo": "owner/repo", "issue": 42, "actor": "ana", "body": "Still broken.\nSee the log.",
                "url": "u", "github_id": 901 }),
    )
    .subject("owner/repo#42");
    let mut linear = linear_event(
        "linear.comment.created",
        "ENG-7",
        json!({ "body": "Still broken.", "actor": "Ana" }),
    );
    linear.data["url"] = json!("u");
    for (name, key, event, line) in [
        (
            "reopen-issue",
            "github:owner/repo#42".to_owned(),
            issue_comment,
            "ana commented on github:owner/repo#42: Still broken. u",
        ),
        (
            "reopen-linear",
            "linear:ENG-7".to_owned(),
            linear,
            "Ana commented on linear:ENG-7: Still broken. u",
        ),
        (
            "reopen-slack",
            format!("slack:C0123:{THREAD}"),
            replied(THREAD, "1763500001.000009", herdr_bus::Timestamp::now()),
            "U0PERSON replied in slack:C0123:1763500000.000100: reply 1763500001.000009",
        ),
    ] {
        let mut setup = Setup::new(name);
        setup.calls(&[result("passed")]);
        let mut request = requested(42);
        request.data["key"] = json!(key);
        setup.publish(&request.subject(&key));
        setup.start();
        setup.until("tasks", |rows| {
            rows.first().is_some_and(|row| row[4] == "done")
        });
        // The comment comes after the task was done, to the second.
        std::thread::sleep(Duration::from_millis(1100));

        setup.publish(&event.time(herdr_bus::Timestamp::now()));

        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        let typed = setup.typed();
        assert!(
            unmarked(&typed[1]).starts_with(&format!(
                "Feedback reopened this done task as generation 2: {line}\n"
            )),
            "{name}: {typed:?}"
        );
    }
}

#[test]
fn a_comment_kept_during_the_turn_refuses_the_result_until_the_agent_read_it() {
    let mut setup = Setup::new("kept-during-turn");
    let read = json!({ "name": "result", "arguments": { "outcome": "passed", "summary": "passed it",
                                                      "feedback": { "u": "trivial" } } });
    setup.calls(&[result("passed"), read]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");
    setup.publish(&issue_commented(801));
    setup.until("inbox", |rows| rows.len() == 2 && rows[1][4] == "kept");

    setup.release("hold-call");

    setup.until("tasks", |rows| rows[0][4] == "done");
    let (text, error) = reply(&setup.replies()[0]);
    assert!(error, "{text}");
    assert_eq!(
        text,
        "feedback for this run is queued: end your turn to read it"
    );
    assert!(
        setup.typed()[1].contains("\ngithub.issues.comment owner/repo#42 {"),
        "{:?}",
        setup.typed()
    );
    let (text, error) = reply(&setup.replies()[1]);
    assert!(!error, "{text}");
}

#[test]
fn a_comment_kept_during_the_turn_refuses_a_wait_until_the_agent_read_it() {
    let mut setup = Setup::new("kept-before-wait");
    let wait =
        json!({ "name": "wait", "arguments": { "on": { "type": "time", "until": "1 hour" } } });
    let read = json!({ "name": "result", "arguments": { "outcome": "passed", "summary": "passed it",
                                                      "feedback": { "u": "trivial" } } });
    setup.calls(&[wait, read]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");
    setup.publish(&issue_commented(803));
    setup.until("inbox", |rows| rows.len() == 2 && rows[1][4] == "kept");

    setup.release("hold-call");

    setup.until("tasks", |rows| rows[0][4] == "done");
    let (text, error) = reply(&setup.replies()[0]);
    assert!(error, "{text}");
    assert_eq!(
        text,
        "feedback for this run is queued: end your turn to read it"
    );
    assert!(
        setup.typed()[1].contains("\ngithub.issues.comment owner/repo#42 {"),
        "{:?}",
        setup.typed()
    );
    assert!(setup.rows("waits").is_empty(), "{:?}", setup.rows("waits"));
}

/// A task at its `approve` step of `IMPLEMENT_THEN_APPROVE`, asking its first revision.
pub(super) fn at_approve(name: &str) -> Setup {
    let mut setup = Setup::with_workflow(name, IMPLEMENT_THEN_APPROVE);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[3] == "approve" && row[4] == "asleep")
    });
    setup.until("asks", |rows| rows.len() == 1 && rows[0][2] == "1");
    setup
}

#[test]
fn a_comment_kept_while_a_person_decides_joins_the_steps_ask_and_gets_no_say() {
    let setup = at_approve("kept-at-human-step");
    let written = herdr_bus::Timestamp::now() - jiff::SignedDuration::from_mins(10);

    setup.publish(&issue_commented(804).time(written));

    setup.until("asks", |rows| rows.len() == 1 && rows[0][2] == "2");
    let ask = &asks_json(&setup)["asks"][0];
    assert!(
        ask["text"]
            .as_str()
            .unwrap_or_default()
            .ends_with("While this waited: ana on owner/repo#42: Also the empty case. u"),
        "{ask}"
    );
    let output = setup.priory(&["inbox", "--unrouted", "--json"]);
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let unheard = &listed["unrouted"]["unheard"][0];
    assert_eq!(unheard["task"]["id"], 1, "{listed}");
    assert_eq!(unheard["follow_up"], json!(null), "{listed}");
    assert_eq!(unheard["say_text"], json!(null), "{listed}");
    let stale = setup.priory(&["answer", "1", "approved", "--revision", "1"]);
    assert!(!stale.status.success(), "{stale:?}");
    let answered = setup.priory(&["answer", "1", "approved", "--revision", "2"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| rows[0][4] == "done");
}

#[test]
fn say_while_a_person_decides_joins_the_steps_ask_and_reaches_the_next_agent_run() {
    let setup = at_approve("say-at-human-step");

    let said = setup.priory(&["say", "1", "Use the v2 API."]);

    let text = String::from_utf8_lossy(&said.stdout);
    assert!(said.status.success(), "{said:?}");
    assert!(
        text.contains(
            "task 1 waits at step approve: its ask shows it, and its next agent run reads it"
        ),
        "{text}"
    );
    setup.until("asks", |rows| rows.len() == 1 && rows[0][2] == "2");
    let ask = &asks_json(&setup)["asks"][0];
    assert!(
        ask["text"]
            .as_str()
            .unwrap_or_default()
            .ends_with("While this waited: A person says: Use the v2 API."),
        "{ask}"
    );
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    setup.calls(&[result("passed")]);
    let answered = setup.priory(&["answer", "1", "revise", "--revision", "2"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        typed[1].starts_with("Implement the issue.")
            && typed[1].contains("\nA person says: Use the v2 API.")
            && !typed[1].contains(OUTSIDE),
        "{typed:?}"
    );
}

#[test]
fn a_second_subscriber_that_cannot_hear_an_event_keeps_it_for_its_next_run() {
    let mut setup = Setup::with_workflow("kept-by-subscriber", IMPLEMENT_THEN_APPROVE);
    setup.calls(&[
        result("passed"),
        result("passed"),
        result("passed"),
        result("passed"),
    ]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    setup.until("tasks", |rows| {
        rows.len() == 2
            && rows
                .iter()
                .all(|row| row[3] == "approve" && row[4] == "asleep")
    });
    let subscribed = setup.priory(&["subscribe", "2", "github:owner/repo#7"]);
    assert!(subscribed.status.success(), "{subscribed:?}");
    let written = herdr_bus::Timestamp::now() - jiff::SignedDuration::from_mins(10);

    // Task 1 owns the pull request's branch, so routing gives it the comment.
    setup.publish(&commented().time(written));

    let inbox = setup.until("inbox", |rows| rows.len() == 3);
    assert_eq!([&inbox[2][3], &inbox[2][4]], ["1", "kept"], "{inbox:?}");
    let heard = task_json(&setup, "2")["inbox"].clone();
    let comment = heard
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["type"] == "github.pull_request.comment")
        .unwrap_or_else(|| panic!("{heard}"));
    assert_eq!(comment["outcome"], "kept", "{heard}");
    let output = setup.priory(&["inbox", "--unrouted", "--json"]);
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let unheard = listed["unrouted"]["unheard"].as_array().unwrap().clone();
    assert!(
        unheard.iter().any(|group| group["task"]["id"] == 2),
        "{listed}"
    );
    let asks = asks_json(&setup);
    let ask = asks["asks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ask| ask["key"] == "github:owner/repo#43")
        .unwrap_or_else(|| panic!("{asks}"));
    assert_eq!(ask["revision"], 2, "{ask}");

    let id = ask["id"].to_string();
    let answered = setup.priory(&["answer", &id, "revise", "--revision", "2"]);

    assert!(answered.status.success(), "{answered:?}");
    // Its next run reads the comment after the step's prompt, before its result.
    setup.until("outbox", |rows| {
        rows.iter().any(|row| {
            row[1] == "2"
                && row[3] == "confirmed"
                && row[4].contains("github.pull_request.comment owner/repo#7 {")
        })
    });
}

#[test]
fn a_comment_on_a_dropped_tasks_own_issue_posts_a_report_that_names_its_revive() {
    let mut setup = Setup::new("dropped-comment");
    setup.calls(&[result("failed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    // The comment comes after the task was dropped, to the second.
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&issue_commented(802));

    let inbox = setup.until("inbox", |rows| rows.len() == 4);
    assert_eq!(inbox[2][4], "ignored", "{inbox:?}");
    let desk = setup.priory(&["desk"]);
    let desk = String::from_utf8_lossy(&desk.stdout);
    assert!(
        desk.contains(
            "priory: github:owner/repo#42 has a new comment; its task 1 dropped: priory revive 1"
        ),
        "{desk}"
    );
    assert_eq!(setup.rows("tasks").len(), 1);
}

#[test]
fn a_comment_on_a_done_tasks_issue_reopens_nothing_once_it_unsubscribed_or_the_issue_closed() {
    let closed = Message::new(
        "github.issues.closed",
        json!({ "repo": "owner/repo", "issue": 42, "title": "t", "url": "u", "actor": "ana", "github_id": 5 }),
    )
    .subject("owner/repo#42");
    for (name, close) in [
        ("issue-reopen-unsubscribed", false),
        ("issue-reopen-closed", true),
    ] {
        let mut setup = Setup::new(name);
        setup.calls(&[result("passed")]);
        setup.publish(&requested(42));
        setup.start();
        setup.until("tasks", |rows| {
            rows.first().is_some_and(|row| row[4] == "done")
        });
        std::thread::sleep(Duration::from_millis(1100));
        if close {
            setup.publish(&closed.clone().time(herdr_bus::Timestamp::now()));
            setup.until("inbox", |rows| rows.len() == 2);
            assert_eq!(task_json(&setup, "1")["subscriptions"], json!([]), "{name}");
        } else {
            let output = setup.priory(&["unsubscribe", "1", "github:owner/repo#42"]);
            assert!(output.status.success(), "{output:?}");
        }

        setup.publish(&issue_commented(902));

        let inbox = setup.until("inbox", |rows| {
            rows.iter().any(|row| row[1] == "github.issues.comment")
        });
        assert_eq!(inbox.last().unwrap()[4], "ignored", "{name}: {inbox:?}");
        assert_eq!(setup.rows("tasks")[0][4], "done", "{name}");
    }
}

#[test]
fn the_tasks_own_comment_or_state_change_on_its_key_wakes_nothing_and_a_later_comment_does() {
    let mut setup = Setup::with_workflow("own-key-own-comment", STEPS);
    setup.calls(&[ask()]);
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    setup.publish(&request.subject("linear:ENG-7"));
    // The turn lasts past its first second, as a real one does.
    setup.hold("hold-stop");
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);
    std::thread::sleep(Duration::from_millis(1100));
    setup.release("hold-stop");
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    // The agent commented and moved the issue in the turn that asked; the next poll reads both.
    let during: herdr_bus::Timestamp = setup.rows("runs")[0][5].parse().unwrap();
    let mut own = linear_event(
        "linear.comment.created",
        "ENG-7",
        json!({ "body": "Plan ready.", "actor": "Sam" }),
    );
    own.data["linear_id"] = json!("own-comment");
    let moved = linear_event(
        "linear.issue.state_changed",
        "ENG-7",
        json!({ "from": "Todo", "to": "In Progress", "actor": "Sam" }),
    );

    setup.publish(&own.time(during));
    setup.publish(&moved.time(during));
    setup.until("inbox", |rows| rows.len() == 3);
    stays_asleep(&setup);
    setup.publish(
        &linear_event(
            "linear.comment.created",
            "ENG-7",
            json!({ "body": "Also the empty case.", "actor": "Ana" }),
        )
        .time(herdr_bus::Timestamp::now()),
    );

    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn a_comment_on_the_tasks_issue_while_it_sleeps_at_its_checks_gate_wakes_the_agent() {
    let setup = gated("gate-issue-comment");

    setup.publish(&issue_commented(901));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert!(
        typed[2].starts_with(&format!(
            "{OUTSIDE}\nwait 2 fired: ana commented on github:owner/repo#42: Also the empty case. u\ngithub.issues.comment owner/repo#42 {{"
        )) && typed[2].matches(OUTSIDE).count() == 1,
        "{typed:?}"
    );
}

#[test]
fn a_comment_on_the_issue_of_a_done_task_whose_pull_request_merged_reopens_nothing() {
    let setup = gated("reopen-issue-merged");
    setup.publish(&closed());
    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&issue_commented(901));

    setup.until("inbox", |rows| rows.len() == 4);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "done");
    assert_eq!(setup.rows("runs").len(), 2);
}

#[test]
fn a_check_run_on_a_task_keyed_on_its_pull_request_wakes_nothing_and_a_comment_does() {
    let mut setup = Setup::new("own-key-checks");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.publish(&requested(7));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let mut green = check(1, 0);
    green.data["head_branch"] = json!("feature");

    setup.publish(&green);

    setup.until("inbox", |rows| rows.len() == 2);
    stays_asleep(&setup);
    setup.publish(&off_branch(commented()));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        unmarked(&setup.typed()[1]).starts_with("github.pull_request.comment owner/repo#7 {"),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn an_explicit_subscribe_to_the_tasks_own_pull_request_wakes_it_on_a_check_run() {
    let mut setup = Setup::new("own-key-subscribed");
    setup.calls(&[json!([
        subscribe("subscribe"),
        wait(json!({ "type": "time", "until": "1 hour" }))
    ])]);
    setup.publish(&requested(7));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let mut green = check(1, 0);
    green.data["head_branch"] = json!("feature");

    setup.publish(&green);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        unmarked(&setup.typed()[1]).starts_with("github.check_run.completed owner/repo#7 {"),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_comment_on_an_issue_wakes_the_task_keyed_on_it() {
    let setup = asleep_on(
        "issue-comment-wakes",
        json!({ "type": "time", "until": "1 hour" }),
    );

    setup.publish(&issue_commented(901));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[1]).starts_with("github.issues.comment owner/repo#42 {")
            && typed[1].contains("Also the empty case."),
        "{typed:?}"
    );
}
