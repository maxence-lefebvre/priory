use super::*;

#[test]
fn a_comment_on_a_subscribed_pull_request_wakes_the_asleep_task() {
    let setup = subscribed("subscribe-wake");
    let (text, error) = reply(&setup.replies()[0]);
    assert!(!error, "{text}");
    assert_eq!(text, "task 1 subscribes to github:owner/repo#7");

    setup.publish(&commented());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[1]).starts_with("github.pull_request.comment owner/repo#7 {"),
        "{typed:?}"
    );
}

#[test]
fn a_comment_on_a_subscribed_pull_request_is_queued_while_the_task_runs() {
    let mut setup = Setup::new("subscribe-running");
    setup.calls(&[subscribe("subscribe")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");

    setup.publish(&off_branch(commented()));

    let outbox = setup.until("outbox", |rows| rows.len() == 2);
    assert_eq!(outbox[1][3], "queued");
    assert!(
        unmarked(&outbox[1][4]).starts_with("github.pull_request.comment owner/repo#7 {"),
        "{outbox:?}"
    );
    setup.release("hold-stop");
}

#[test]
fn a_comment_on_a_subscribed_pull_request_reopens_the_done_task() {
    let mut setup = Setup::new("subscribe-done");
    setup.calls(&[json!([subscribe("subscribe"), result("passed")])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&commented());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[1]).starts_with(
            "Feedback reopened this done task as generation 2: ana commented on github:owner/repo#7: One more thing. u"
        ),
        "{typed:?}"
    );
}

#[test]
fn an_unsubscribed_pull_request_no_longer_wakes_the_task() {
    let setup = subscribed("unsubscribe");
    let output = setup.priory(&["unsubscribe", "1", "github:owner/repo#7"]);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "task 1 unsubscribed from github:owner/repo#7\n"
    );

    setup.publish(&off_branch(commented()));

    let inbox = setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(inbox[1][4], "ignored");
    stays_asleep_after(&setup, 1);
}

#[test]
fn the_unsubscribe_tool_ends_the_subscription_without_ending_the_turn() {
    let mut setup = Setup::new("unsubscribe-tool");
    setup.calls(&[json!([
        subscribe("subscribe"),
        subscribe("unsubscribe"),
        wait(json!({ "type": "time", "until": "1 hour" }))
    ])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");

    let (text, error) = reply(&setup.replies()[1]);
    assert!(!error, "{text}");
    assert_eq!(text, "task 1 unsubscribed from github:owner/repo#7");
    assert_eq!(subscriptions(&setup, "1"), ["github:owner/repo#42"]);
}

#[test]
fn a_subscription_owned_by_another_active_task_is_refused_naming_it() {
    let mut setup = Setup::new("subscribe-refused");
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 2);
    let subscribe = |task: &str| setup.priory(&["subscribe", task, "github:owner/repo#7"]);
    assert!(subscribe("1").status.success());

    let output = subscribe("2");

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "priory subscribe: github:owner/repo#7 belongs to task 1, not this one\n"
    );
    assert_eq!(
        subscriptions(&setup, "1"),
        ["github:owner/repo#42", "github:owner/repo#7"]
    );
    assert_eq!(subscriptions(&setup, "2"), ["github:owner/repo#43"]);
}

#[test]
fn a_subscription_on_a_stale_revision_is_refused_and_subscribes_nothing() {
    let setup = Setup::new("subscribe-expected");
    setup.publish(&requested(42));
    route(&setup);
    let read = revision(&setup);
    person(&setup, "tldr", &["1", "Changed since the read"]);
    let current = revision(&setup);
    let subscribe = |revision: i64| {
        setup.priory(&[
            "subscribe",
            "1",
            "github:owner/repo#7",
            "--expected",
            &revision.to_string(),
        ])
    };

    let stale = subscribe(read);

    assert_eq!(stale.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        format!("priory subscribe: the state is at revision {current}, not {read}\n")
    );
    assert_eq!(subscriptions(&setup, "1"), ["github:owner/repo#42"]);
    assert!(subscribe(current).status.success());
    assert_eq!(
        subscriptions(&setup, "1"),
        ["github:owner/repo#42", "github:owner/repo#7"]
    );
}

#[test]
fn a_done_tasks_subscription_yields_to_an_active_task() {
    let mut setup = Setup::new("subscribe-yields");
    setup.calls(&[json!([subscribe("subscribe"), result("passed")])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    setup.publish(&requested(43));
    setup.until("tasks", |rows| rows.len() == 2);

    let output = setup.priory(&["subscribe", "2", "github:owner/repo#07"]);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(subscriptions(&setup, "1"), ["github:owner/repo#42"]);
    assert_eq!(
        subscriptions(&setup, "2"),
        ["github:owner/repo#43", "github:owner/repo#7"]
    );
    let output = setup.priory(&["unsubscribe", "2", "github:owner/repo#7"]);
    assert!(output.status.success(), "{output:?}");
    std::thread::sleep(Duration::from_millis(1100));
    setup.publish(&off_branch(commented()));
    let inbox = setup.until("inbox", |rows| rows.len() == 3);
    assert_eq!(inbox[2][4], "ignored", "the yielded task reopens no more");
}

#[test]
fn a_closed_pull_request_wakes_its_subscriber_and_ends_its_subscriptions() {
    let setup = subscribed("subscribe-closed");

    setup.publish(&off_branch(closed()));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        unmarked(&setup.typed()[1]).starts_with("github.pull_request.closed owner/repo#7 {"),
        "{:?}",
        setup.typed()
    );
    assert_eq!(subscriptions(&setup, "1"), ["github:owner/repo#42"]);
}

#[test]
fn a_pull_request_reopened_after_its_close_gives_back_the_subscriptions_the_close_ended() {
    let setup = subscribed("subscribe-reopened");
    let mut close = off_branch(closed());
    close.data["merged"] = json!(false);
    setup.publish(&close);
    setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(subscriptions(&setup, "1"), ["github:owner/repo#42"]);

    let mut reopened = off_branch(on_pull(
        "github.pull_request.synchronize",
        json!({ "github_id": 702, "open": true }),
    ));
    reopened.data["head_sha"] = json!(format!("72{}", "0".repeat(38)));
    setup.publish(&reopened);

    setup.until("inbox", |rows| rows.len() == 3);
    assert_eq!(
        subscriptions(&setup, "1"),
        ["github:owner/repo#42", "github:owner/repo#7"]
    );
}

#[test]
fn a_subscriber_hears_events_that_the_task_keyed_by_the_pull_request_takes() {
    let setup = subscribed("subscribe-secondary");
    setup.publish(&requested(7));
    setup.until("tasks", |rows| rows.len() == 2);

    setup.publish(&off_branch(commented()));

    let inbox = setup.until("inbox", |rows| rows.len() == 3);
    assert_eq!(inbox[2][3..5], ["2", "kept"]);
    setup.until("outbox", |rows| {
        rows.iter()
            .filter(|row| row[1] == "1" && row[3] == "confirmed")
            .count()
            >= 2
    });
}

#[test]
fn an_event_a_subscription_delivered_to_a_second_task_is_in_that_tasks_inbox() {
    let setup = subscribed("inbox-secondary");
    setup.publish(&requested(7));
    setup.until("tasks", |rows| rows.len() == 2);

    setup.publish(&off_branch(commented()));

    setup.until("outbox", |rows| {
        rows.iter()
            .filter(|row| row[1] == "1" && row[3] == "confirmed")
            .count()
            >= 2
    });
    let inbox = &task_json(&setup, "1")["inbox"][0];
    assert_eq!(
        [
            &inbox["type"],
            &inbox["task"],
            &inbox["outcome"],
            &inbox["prompt"]
        ],
        [
            &json!("github.pull_request.comment"),
            &json!(2),
            &json!("woke"),
            &json!("confirmed")
        ],
        "{inbox}"
    );
}

#[test]
fn an_event_a_subscription_delivered_to_a_running_second_task_shows_its_queued_prompt() {
    let mut setup = Setup::new("inbox-secondary-running");
    setup.calls(&[subscribe("subscribe")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");
    setup.publish(&requested(7));
    setup.until("tasks", |rows| rows.len() == 2);

    setup.publish(&off_branch(commented()));

    setup.until("outbox", |rows| {
        rows.iter().filter(|row| row[1] == "1").count() == 2
    });
    let inbox = &task_json(&setup, "1")["inbox"][0];
    assert_eq!(
        [
            &inbox["type"],
            &inbox["task"],
            &inbox["outcome"],
            &inbox["prompt"]
        ],
        [
            &json!("github.pull_request.comment"),
            &json!(2),
            &json!("kept"),
            &json!("queued")
        ],
        "{inbox}"
    );
    setup.release("hold-stop");
}

#[test]
fn subscribe_refuses_a_resource_it_cannot_name() {
    let setup = Setup::new("subscribe-unknown");

    let output = setup.priory(&["subscribe", "1", "owner/repo#7"]);

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "priory subscribe: `owner/repo#7` is not a resource: name github:owner/name#7, linear:ENG-7 or slack:C0123:1763500000.000100\n"
    );
}
