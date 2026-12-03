use super::*;

#[test]
fn a_review_re_request_wakes_its_asleep_task() {
    let mut setup = reviews("review-wakes");
    setup.calls(&[ask()]);
    setup.publish_all(&review_request(1));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    setup.publish_all(&review_request(2));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let inbox = setup.rows("inbox");
    assert_eq!([&inbox[2][4], &inbox[3][4]], ["kept", "woke"]);
    assert_eq!(setup.rows("tasks").len(), 1);
}

#[test]
fn a_removed_review_request_drops_its_running_task_and_ends_its_run() {
    let mut setup = reviews("review-withdrawn");
    setup.hold("hold-stop");
    setup.publish_all(&review_request(1));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    setup.publish(&review_event(
        "github.pull_request.review_request_removed",
        2,
    ));

    let tasks = setup.until("tasks", |rows| rows[0][4] == "dropped");
    assert_eq!(tasks[0][7], "review request removed");
    assert_eq!(setup.rows("runs")[0][7], "cancelled");
    setup.gone("priory-1");
}

#[test]
fn a_removed_review_request_withdraws_its_tasks_open_agent_ask() {
    let mut setup = reviews("review-withdrawn-ask");
    setup.calls(&[ask()]);
    setup.publish_all(&review_request(1));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    setup.publish(&review_event(
        "github.pull_request.review_request_removed",
        2,
    ));

    setup.until("tasks", |rows| rows[0][4] == "dropped");
    assert_eq!(withdrawn_reasons(&setup, "asks"), ["task-ended"]);
}

#[test]
fn a_start_over_a_backlog_runs_no_task_that_the_rest_of_the_log_withdraws() {
    let mut setup = reviews("review-withdrawn-in-backlog");
    setup.publish_all(&review_request(1));
    // Over one pass's 100 messages, so the removal comes in a later pass than the request.
    for at in 0..150 {
        setup.publish(&Message::new("t.event", json!({ "at": at })));
    }
    setup.publish(&review_event(
        "github.pull_request.review_request_removed",
        2,
    ));

    setup.start();

    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "dropped");
    assert!(setup.rows("runs").is_empty());
}

#[test]
fn a_review_task_finishes_without_owning_its_pull_request() {
    let mut setup = reviews("review-done");
    setup.calls(&[result("passed")]);
    setup.publish_all(&review_request(1));
    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[4] != "queued" && row[4] != "running")
    });

    assert_eq!([&tasks[0][4], &tasks[0][7]], ["done", "-"]);
}

/// A task request for `workflow`, as the intake publishes it for `trigger`.
fn starter_request(workflow: &str, trigger: &str, key: &str) -> Message {
    Message::new(
        "factory.task.requested",
        json!({
            "workflow": workflow,
            "key": key,
            "band": null,
            "lane": null,
            "trigger": trigger,
            "source": "source",
            "repo": "owner/repo"
        }),
    )
    .subject(key)
}

#[test]
fn the_review_starter_grades_its_merge_risk_writes_its_pending_review_then_asks_the_person_to_submit_it()
 {
    let mut setup = Setup::starter("starter-review", "review");
    setup.calls(&[verdict("high"), result("written")]);
    let key = "github:owner/repo:pulls/7:review:your-login";
    setup.publish(&starter_request("review", "review-requests", key));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    assert_eq!(tasks[0][3], "submit");
    let runs = setup.rows("runs");
    assert_eq!([&runs[0][2], &runs[1][2]], ["risk", "review"]);
    assert_eq!(task_json(&setup, "1")["runs"][0]["agent"], "risk");
    let asks = setup.rows("asks");
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0][3], "submit: written it", "{asks:?}");
    assert_eq!(asks_json(&setup)["asks"][0]["risk"], json!(["high"]));
}

/// A groom task whose groom step ends `grade`, and whose later turns take `then`.
fn groomed(name: &str, grade: &str, then: &[serde_json::Value]) -> Setup {
    let mut setup = Setup::starter(name, "groom");
    let groom = json!({ "name": "result", "arguments": {
        "outcome": grade, "summary": "Brief: fix the typo", "reason": "one line in the README"
    } });
    setup.calls(&[&[groom], then].concat());
    setup.publish(&starter_request(
        "groom",
        "groom-label",
        "github:owner/repo#42",
    ));
    setup.start();
    setup
}

#[test]
fn a_green_groom_goes_straight_to_implement() {
    let setup = groomed("starter-groom-green", "green", &[]);

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[3] == "implement-green")
    });

    assert_eq!(grade(&tasks), ["green", "one line in the README"]);
    assert!(setup.rows("asks").is_empty());
}

#[test]
fn a_yellow_groom_is_reviewed_on_codex_graded_for_merge_risk_then_described_before_its_pull_request_opens()
 {
    let then = [
        result("passed"),
        result("clean"),
        verdict("low"),
        result("described"),
    ];
    let setup = groomed("starter-groom-yellow", "yellow", &then);

    setup.until("actions", |rows| !rows.is_empty());

    let steps: Vec<_> = setup
        .rows("runs")
        .into_iter()
        .map(|run| run[2].clone())
        .collect();
    assert_eq!(steps, ["groom", "implement", "review", "risk", "describe"]);
    assert_eq!(task_json(&setup, "1")["merge_risk"]["verdict"], "low");
    assert!(
        setup.dir.join("fake/codex-args.log").exists(),
        "review ran on codex"
    );
    assert_eq!(setup.rows("actions")[0][2], "open-pr");
}

#[test]
fn a_red_groom_stops_at_approve_plan() {
    let setup = groomed("starter-groom-red", "red", &[]);

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    assert_eq!(tasks[0][3], "approve-plan");
    assert_eq!(grade(&tasks), ["red", "one line in the README"]);
    let asks = setup.rows("asks");
    assert!(asks[0][3].starts_with("approve-plan"), "{asks:?}");
}
