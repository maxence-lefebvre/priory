use super::*;

#[test]
fn a_commit_made_after_the_approval_asks_again_instead_of_opening() {
    let setup = asked_to_open("open-pr-moved", APPROVE_THEN_POLISH);
    setup.calls(&[passed_with_evidence()]);
    setup.hold("hold-stop");
    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.written("fake/tools.log");
    while setup.replies().len() < 2 {
        std::thread::sleep(Duration::from_millis(50));
    }
    let commit = setup.commit(1, "polish.txt");

    setup.release("hold-stop");

    let asks = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(asks[0][2], "2");
    assert!(
        asks[0][3].contains(&format!(" to {commit} since")),
        "{asks:?}"
    );
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["approve-pr", "asleep"]);
    assert!(setup.rows("actions").is_empty());
    assert!(setup.gh().is_empty());
    assert_eq!(
        asks_json(&setup)["asks"][0].get("answered_by"),
        Some(&json!(null))
    );

    setup.calls(&[passed_with_evidence()]);
    let stale = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    let again = setup.priory(&["answer", "1", "open", "--revision", "2"]);

    assert!(!stale.status.success(), "{stale:?}");
    assert!(again.status.success(), "{again:?}");
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][4..6], ["opened", "github:owner/repo#7"]);
    assert_eq!(setup.pushed("priory/1"), actions[0][6]);
}

#[test]
fn a_new_revision_of_a_snoozed_ask_brings_it_back_early() {
    let setup = asked_to_open("snooze-revision", APPROVE_THEN_POLISH);
    let snoozed = setup.priory(&["snooze", "ask", "1", "--for", "1d"]);
    assert!(snoozed.status.success(), "{snoozed:?}");
    assert!(setup.rows("asks").is_empty());
    setup.calls(&[passed_with_evidence()]);
    setup.hold("hold-stop");
    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.written("fake/tools.log");
    while setup.replies().len() < 2 {
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.commit(1, "polish.txt");

    setup.release("hold-stop");

    let asks = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(asks[0][2], "2");
    assert_eq!(asks[0][5], "-");
    let json: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    let json = &json["asks"];
    assert_eq!(json[0]["back_early"]["reason"], "new revision", "{json}");
    assert!(json[0]["snoozed_until"].is_null(), "{json}");
    let ended = until_traced(&setup, "factory.task.snooze_ended");
    assert_eq!(ended["data"]["reason"], "new revision");
}

#[test]
fn an_autonomous_irreversible_step_runs_without_an_ask() {
    let mut setup = Setup::with_workflow("open-pr-autonomous", AUTONOMOUS);
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));

    setup.start();

    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(
        actions[0][2..6],
        ["open-pr", "open-pr", "opened", "github:owner/repo#7"]
    );
    assert!(setup.rows("asks").is_empty());
}

#[test]
fn a_staged_task_records_the_pull_request_it_would_open_and_blocks_on_the_desk() {
    let mut setup = Setup::with_workflow("open-pr-staged", AUTONOMOUS);
    setup.staged();
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));

    setup.start();

    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(
        actions[0][2..8],
        ["open-pr", "open-pr", "staged", "-", "-", "-"]
    );
    let preview = &actions[0][8];
    assert!(
        preview.contains("would open a pull request on owner/repo from priory/1 into main"),
        "{preview}"
    );
    assert!(preview.contains("title: Add the widget"), "{preview}");
    assert!(
        preview.contains("Add the widget\\nIt draws a box.\\n\\ncargo test passed"),
        "{preview}"
    );
    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(tasks[0][3], "open-pr");
    let desk = desk(&setup, &[]);
    assert_eq!(desk.len(), 1, "{desk:?}");
    assert_eq!(desk[0][1], "blocked");
    let shown = desk[0].join(" ");
    assert!(
        shown.contains("staged: step open-pr would run open-pr, and wrote nothing"),
        "{shown}"
    );
    assert!(
        !setup.gh().iter().any(|call| call[..2] == ["pr", "create"]),
        "{:?}",
        setup.gh()
    );
    let bare = setup.dir.join("origin/owner/repo.git");
    let branch = git(&bare)
        .args(["rev-parse", "--verify", "-q", "priory/1"])
        .output();
    assert!(!branch.unwrap().status.success(), "nothing is pushed");
}

#[test]
fn a_staged_task_resumed_once_its_trigger_is_no_longer_staged_opens_its_pull_request() {
    let mut setup = Setup::with_workflow("open-pr-unstaged", AUTONOMOUS);
    setup.staged();
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    let trigger = setup.dir.join("factory/triggers/agent-label.toml");
    fs::write(trigger, TRIGGER).unwrap();
    setup.crash();
    fs::remove_file(setup.socket()).unwrap();
    setup.start();
    listening(&setup);

    let resumed = setup.priory(&["resume", "1"]);

    assert!(resumed.status.success(), "{resumed:?}");
    let actions = setup.until("actions", |rows| rows.len() == 2);
    assert_eq!(actions[0][4], "staged");
    assert_eq!(actions[1][4..6], ["opened", "github:owner/repo#7"]);
}

#[test]
fn a_staged_irreversible_model_step_runs_and_records_the_writes_it_would_make() {
    let mut setup = Setup::with_workflow(
        "build-staged",
        &autonomous_build(r#"guard = { allow = ["gh-pr-comment"] }"#),
    );
    setup.staged();
    let comment = "gh pr comment 12 --body hi";
    let create = "gh pr create --title T --body B";
    setup.calls(&[json!([bash(comment), bash(create), result("passed")])]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(3);
    for reply in &replies[..2] {
        let reason = guard_denied(reply).unwrap_or_else(|| panic!("{reply}"));
        assert!(reason.contains("is a staged trial"), "{reason}");
    }
    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(tasks[0][3], "build");
    let actions = setup.rows("actions");
    assert_eq!(actions.len(), 1, "{actions:?}");
    assert_eq!(actions[0][2..5], ["build", "model-step", "staged"]);
    let preview = &actions[0][8];
    assert!(
        preview.contains(&format!("would run (gh-pr-comment): {}", json!(comment))),
        "{preview}"
    );
    assert!(
        preview.contains(&format!("would run (staged-publish): {}", json!(create))),
        "{preview}"
    );
    let shown = desk(&setup, &[])[0].join(" ");
    assert!(
        shown.contains("staged: step build ran as a trial and wrote nothing, holding back 2 calls"),
        "{shown}"
    );
}

#[test]
fn a_done_task_reopens_at_the_model_step_whose_result_opened_its_pull_request() {
    let mut setup = Setup::with_workflow("reopen-opened", AUTONOMOUS);
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));
    setup.start();
    let actions = setup.until("actions", |rows| rows.len() == 1);
    let mut green = check(1, 0);
    green.data["head_sha"] = json!(actions[0][6]);
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    setup.publish(&green);
    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&commented());

    let tasks = setup.until("tasks", |rows| rows[0][4] != "done");
    assert_eq!(tasks[0][3], "implement", "{tasks:?}");
    assert_eq!(setup.rows("actions").len(), 1, "open-pr does not run again");
}

#[test]
fn a_comment_read_closed_that_names_no_pull_request_state_reopens_nothing_before_its_close() {
    let setup = gated("reopen-closed");
    setup.publish(&check(1, 0));
    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_millis(1100));
    let mut late = commented();
    late.data["open"] = json!(false);

    setup.publish(&late);

    setup.until("inbox", |rows| rows.len() == 4);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "done");
    assert_eq!(setup.rows("runs").len(), 2);
}

const UNKNOWN_ACTION: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "merge", failed = "stop" }

[[steps]]
id = "merge"
decides = "code"
action = "merge-pr"
effect = "reversible"
next = { merged = "done" }
"#;

#[test]
fn pause_holds_a_new_task_whose_workflow_starts_at_a_code_step() {
    let workflow = UNKNOWN_ACTION
        .replace("start = \"implement\"", "start = \"merge\"")
        .replace("merged = \"done\"", "merged = \"implement\"");
    let mut setup = Setup::with_workflow("pause-code", &workflow);
    assert!(setup.priory(&["pause"]).status.success());
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "queued");

    assert!(setup.priory(&["unpause"]).status.success());

    setup.until("tasks", |rows| rows[0][4] == "blocked");
}

#[test]
fn an_action_that_is_not_built_blocks_the_task_with_its_name() {
    let mut setup = Setup::with_workflow("unknown-action", UNKNOWN_ACTION);
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));

    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(
        [&tasks[0][3], &tasks[0][7]],
        ["merge", "action merge-pr is not built yet"]
    );
    assert!(setup.rows("actions").is_empty());
}

#[test]
fn reusing_a_pull_request_another_active_task_owns_fails() {
    let mut setup = Setup::with_workflow("open-pr-owned", AUTONOMOUS);
    setup.calls(&[wait(on_pull_7("review")), passed_with_evidence()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });

    setup.publish(&requested(43));

    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][1..6], ["2", "open-pr", "open-pr", "failed", "-"]);
    assert_eq!(
        actions[0][7],
        "github:owner/repo#7 belongs to task 1, not this one"
    );
    assert_eq!(setup.rows("tasks")[1][4], "dropped");
}

#[test]
fn an_irreversible_model_step_asks_again_after_a_commit_instead_of_starting() {
    let setup = asked_to_open("ship-moved", APPROVE_THEN_SHIP);
    setup.calls(&[passed_with_evidence()]);
    setup.hold("hold-stop");
    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.written("fake/tools.log");
    while setup.replies().len() < 2 {
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.commit(1, "polish.txt");

    setup.release("hold-stop");

    let asks = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(asks[0][2], "2");
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["approve-pr", "asleep"]);
    let runs = setup.rows("runs");
    assert!(runs.iter().all(|run| run[2] != "ship"), "{runs:?}");

    setup.calls(&[passed_with_evidence()]);
    let again = setup.priory(&["answer", "1", "open", "--revision", "2"]);

    assert!(again.status.success(), "{again:?}");
    let ship = prompted("Ship it.", "passed");
    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4] == ship.replace('\n', "\\n") && row[3] == "confirmed")
    });
    let typed = setup.typed();
    assert_eq!(
        typed[2..4],
        [
            format!("{}\n", prompted("Polish the change.", "passed")),
            format!("{ship}\n")
        ]
    );
}

#[test]
fn a_run_that_finds_its_worktree_detached_puts_it_back_and_keeps_its_commit() {
    let setup = asked_to_open("recover-detached", APPROVE_THEN_SHIP);
    let worktree = setup.worktree(1);
    setup.git(&worktree, &["checkout", "-q", "--detach"]);
    let head = setup.commit(1, "loose.txt");
    let short = setup.git(&worktree, &["rev-parse", "--short", "HEAD"]);
    setup.calls(&[passed_with_evidence()]);

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let event = until_traced(&setup, "factory.worktree.recovered");
    let kept = format!("priory/1-kept-{}", short.trim());
    let data = &event["data"];
    assert_eq!(data["task"], "1");
    assert_eq!(data["worktree"], worktree.display().to_string());
    assert_eq!(data["head"], head);
    assert_eq!(data["branch"], "priory/1");
    assert_eq!(data["kept_branch"], kept);
    assert_eq!(data["kept_commits"], 1);
    assert!(data.get("from_branch").is_none(), "{event}");
    assert_eq!(setup.git(&worktree, &["rev-parse", &kept]).trim(), head);
    assert_eq!(
        setup.git(&worktree, &["branch", "--show-current"]).trim(),
        "priory/1"
    );
}

#[test]
fn a_reopened_approval_shows_the_verification_a_later_result_sent() {
    let setup = asked_to_open("ship-reopen-text", APPROVE_THEN_SHIP);
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "passed", "summary": "Polished", "verification": "cargo test polish"
    } })]);
    setup.hold("hold-stop");
    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.written("fake/tools.log");
    while setup.replies().len() < 2 {
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.commit(1, "polish.txt");

    setup.release("hold-stop");

    setup.until("asks", |rows| rows.len() == 1 && rows[0][2] == "2");
    let ask = &asks_json(&setup)["asks"][0];
    assert!(
        ask["text"]
            .as_str()
            .is_some_and(|text| text.contains("Verification: cargo test polish")),
        "{ask}"
    );
}
