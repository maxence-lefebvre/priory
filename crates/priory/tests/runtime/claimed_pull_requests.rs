use super::*;

#[test]
fn a_done_linear_task_hears_a_comment_on_the_pull_request_it_opened_and_reopens() {
    let mut setup = linear_task("owned-reopen", AUTONOMOUS);
    setup.calls(&[passed_with_evidence()]);
    setup.start();
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][5], "github:owner/repo#7");
    assert_eq!(
        subscriptions(&setup, "1"),
        ["github:owner/repo#7", "linear:ENG-7"]
    );
    let mut green = check(1, 0);
    green.data["head_sha"] = json!(actions[0][6]);
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    setup.publish(&green);
    setup.until("tasks", |rows| rows[0][4] == "done");
    setup.github(&[github_pull(7, "priory/1", &[701])]);

    setup.intake();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[1]).starts_with(
            "Feedback reopened this done task as generation 2: ana commented on github:owner/repo#7: One more thing."
        ),
        "{typed:?}"
    );
    let runs = setup.rows("runs");
    assert_eq!(
        runs[1][4], runs[0][4],
        "the reopened run resumes the session"
    );
}

#[test]
fn a_pull_request_the_worker_opened_on_its_branch_is_claimed_and_its_comments_wake_the_task() {
    let mut setup = linear_task("owned-claim", WORKFLOW);
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.github(&[github_pull(8, "priory/1", &[])]);

    setup.intake();

    setup.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "github.pull_request.opened")
    });
    assert_eq!(
        subscriptions(&setup, "1"),
        ["github:owner/repo#8", "linear:ENG-7"]
    );
    setup.github(&[github_pull(8, "priory/1", &[801])]);
    setup.intake();
    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("github.pull_request.comment owner/repo#8 {"))
    });
}

#[test]
fn a_closed_subscribed_pull_request_keeps_its_repository_polled_while_its_task_is_active() {
    let mut setup = linear_task("owned-closed", WORKFLOW);
    // No free memory keeps the task queued, with no branch of its own to poll.
    setup.memory(0);
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    let subscribed = setup.priory(&["subscribe", "1", "github:owner/repo#7"]);
    assert!(subscribed.status.success(), "{subscribed:?}");
    setup.github(&[github_pull(7, "feature", &[])]);
    setup.intake();
    let polled = setup.api_calls();
    assert!(polled > 0, "the subscribed repository was not polled");
    setup.publish(&off_branch(closed()));
    setup.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "github.pull_request.closed")
    });

    setup.intake();

    // Feedback after the close still reaches the task, so its pull request is still read.
    assert!(setup.api_calls() > polled, "{:?}", setup.gh());
}

#[test]
fn a_pull_request_on_another_tasks_branch_is_not_claimed() {
    let mut setup = Setup::new("owned-other-branch");
    let asleep = wait(json!({ "type": "time", "until": "1 hour" }));
    setup.calls(&[asleep.clone(), asleep]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    setup.until("runs", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[7] == "asleep")
    });
    let mut opened = on_pull("github.pull_request.opened", json!({}));
    opened.data["head_branch"] = json!("priory/2");

    setup.publish(&opened);

    setup.until("inbox", |rows| rows.len() == 3);
    assert_eq!(subscriptions(&setup, "1"), ["github:owner/repo#42"]);
    assert_eq!(
        subscriptions(&setup, "2"),
        ["github:owner/repo#43", "github:owner/repo#7"]
    );
}

#[test]
fn a_pull_request_from_a_branch_the_task_never_made_or_from_a_fork_is_not_claimed() {
    let mut setup = Setup::new("claim-stranger");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    let mut named_alike = on_pull("github.pull_request.opened", json!({}));
    named_alike.data["head_branch"] = json!("priory/1-x");
    let mut forked = on_pull("github.pull_request.opened", json!({}));
    forked.data["pull_request"] = json!(8);
    forked.data["head_branch"] = json!("priory/1");
    forked.data["head_repo"] = json!("stranger/repo");

    setup.publish(&named_alike);
    setup.publish(&forked);

    setup.until("inbox", |rows| rows.len() == 3);
    assert_eq!(subscriptions(&setup, "1"), ["github:owner/repo#42"]);
    assert_eq!(task_json(&setup, "1")["stack"], json!([]));
}

#[test]
fn an_open_wait_on_a_subscribed_pull_request_decides_which_events_wake_the_task() {
    let mut setup = Setup::new("subscribe-wait");
    let mut on = on_pull_7("checks");
    on["head_sha"] = json!("def0000000000000000000000000000000000000");
    setup.calls(&[json!([subscribe("subscribe"), wait(on)])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");

    setup.publish(&off_branch(check(1, 0)));

    setup.until("inbox", |rows| rows.len() == 2);
    stays_asleep_after(&setup, 1);
}

#[test]
fn a_claimed_pull_request_gates_done_on_its_checks() {
    let setup = claimed(
        "claim-gate",
        passed_at("abc0000000000000000000000000000000000000"),
    );

    let waits = setup.until("waits", |rows| rows.iter().any(|row| row[3] == "checks"));

    let gate = waits.iter().find(|row| row[3] == "checks").unwrap();
    assert_eq!(gate[4], "github:owner/repo#8");
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
}

#[test]
fn an_unsubscribed_claimed_pull_request_is_not_claimed_again() {
    let setup = claimed("claim-unsubscribe", serde_json::Value::Null);
    let output = setup.priory(&["unsubscribe", "1", "github:owner/repo#8"]);
    assert!(output.status.success(), "{output:?}");
    let mut comment = commented();
    comment.data["pull_request"] = json!(8);
    comment.data["github_id"] = json!(802);

    setup.publish(&comment);

    setup.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "github.pull_request.comment")
    });
    assert_eq!(subscriptions(&setup, "1"), ["linear:ENG-7"]);
}

#[test]
fn a_done_tasks_closed_pull_request_is_polled_for_7_days_then_stops() {
    let mut setup = linear_task("claim-closed", WORKFLOW);
    setup.calls(&[result("passed")]);
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    setup.publish(&on_pull("github.pull_request.opened", json!({})));
    setup.publish(&closed());
    setup.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "github.pull_request.closed")
    });
    setup.github(&[]);
    setup.intake();
    let polled = setup.api_calls();
    assert!(
        polled > 0,
        "a pull request closed after done was not polled"
    );
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute(
            "UPDATE tasks SET changed = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-8 days')",
            [],
        )
        .unwrap();

    setup.intake();

    assert_eq!(setup.api_calls(), polled, "{:?}", setup.gh());
}
