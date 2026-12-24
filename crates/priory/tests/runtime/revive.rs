use super::*;

const REVIVED: &str = "A person revived this task as generation 2 after it was dropped: hopeless it. The asks and waits of its earlier generation are withdrawn. Check the worktree, then continue.\nPlan the change.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: hopeless, ready, unsure.\n";

#[test]
fn a_dropped_task_revives_at_its_step_in_its_session_as_generation_2() {
    let mut setup = Setup::with_workflow("revive", STEPS);
    setup.calls(&[result("hopeless"), result("ready")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    let session = setup.rows("runs")[0][4].clone();
    setup.gone("priory-1");

    let revived = setup.priory(&["revive", "1"]);

    assert!(revived.status.success(), "{revived:?}");
    assert_eq!(
        String::from_utf8_lossy(&revived.stdout),
        "task 1 is ready at plan, generation 2\n"
    );
    let tasks = setup.until("tasks", |rows| rows[0][3] == "implement");
    assert_eq!([&tasks[0][4], &tasks[0][9]], ["running", "2"]);
    assert_eq!(setup.rows("runs")[1][4], session);
    let args = fs::read_to_string(setup.dir.join("fake/args.log")).unwrap();
    assert!(args.contains(&format!("--resume\n{session}\n")), "{args}");
    assert_eq!(setup.typed()[1], REVIVED);
    let ended: Vec<_> = setup
        .trace()
        .iter()
        .map(|record| {
            (
                record["data"]["outcome"].clone(),
                record["data"]["generation"].clone(),
            )
        })
        .collect();
    assert_eq!(
        ended,
        [(json!("hopeless"), json!(1)), (json!("ready"), json!(2))]
    );
}

#[test]
fn a_task_keeps_the_commit_its_worktree_started_from_after_the_origin_moves_and_a_revive() {
    let mut setup = Setup::with_workflow("base-sha", STEPS);
    setup.calls(&[result("hopeless"), result("ready")]);
    let bare = setup.dir.join("origin/owner/repo.git");
    let origin_head = || {
        let head = git(&bare).args(["rev-parse", "main"]).output().unwrap();
        String::from_utf8(head.stdout).unwrap().trim().to_owned()
    };
    let started = origin_head();
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    let base = |setup: &Setup| {
        let shown = setup.priory(&["task", "1", "--json"]);
        assert!(shown.status.success(), "{shown:?}");
        serde_json::from_slice::<serde_json::Value>(&shown.stdout).unwrap()["base_sha"].clone()
    };
    assert_eq!(base(&setup), json!(started));
    let work = setup.dir.join("work");
    fs::write(work.join("later.txt"), "later\n").unwrap();
    for args in [
        &["add", "later.txt"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "later",
        ],
    ] {
        assert!(git(&work).args(args).status().unwrap().success());
    }
    let pushed = git(&work)
        .args(["push", "-q"])
        .arg(&bare)
        .arg("main")
        .status();
    assert!(pushed.unwrap().success());
    assert_ne!(origin_head(), started);
    setup.gone("priory-1");

    assert!(setup.priory(&["revive", "1"]).status.success());

    setup.until("tasks", |rows| rows[0][3] == "implement");
    assert_eq!(base(&setup), json!(started));
}

#[test]
fn an_answer_to_the_ask_of_an_earlier_generation_is_refused() {
    let mut setup = Setup::with_workflow("revive-ask", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    assert!(setup.priory(&["cancel", "1"]).status.success());
    assert!(setup.priory(&["revive", "1"]).status.success());
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(!answered.status.success());
    assert_eq!(
        String::from_utf8_lossy(&answered.stderr),
        "priory answer: ask 1 was withdrawn when task 1 ended\n"
    );
    assert_eq!(withdrawn_reasons(&setup, "asks"), ["task-ended"]);
    assert!(setup.rows("asks").is_empty());
    assert_eq!(setup.rows("tasks")[0][4], "running");
}

#[test]
fn an_event_for_the_wait_of_an_earlier_generation_does_not_wake_the_revived_task() {
    let mut setup = Setup::new("revive-wait");
    setup.calls(&[wait(on_pull_7("pull_request")), ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    assert!(setup.priory(&["cancel", "1"]).status.success());
    assert!(setup.priory(&["revive", "1"]).status.success());
    setup.until("runs", |rows| {
        rows.get(1).is_some_and(|row| row[7] == "asleep")
    });
    setup.gone("priory-1");
    assert!(setup.rows("waits").is_empty());
    assert_eq!(withdrawn_reasons(&setup, "waits"), ["revived"]);
    let asked: Vec<_> = setup
        .rows("desk")
        .into_iter()
        .filter(|row| row[1] == "ask")
        .map(|row| [row[2].clone(), row[6].clone()])
        .collect();
    assert_eq!(asked, [["1", "2"]]);

    setup.publish(&closed());

    setup.until("inbox", |rows| with(rows, 4, "kept") == 1);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert_eq!(setup.rows("runs").len(), 2);
}

#[test]
fn a_result_that_stops_the_task_keeps_its_summary_as_the_reason_and_posts_a_report() {
    let mut setup = Setup::new("stopped-reason");
    let failed = json!({ "name": "result", "arguments": { "outcome": "failed",
        "summary": "The issue holds no acceptance criteria.\nAdd them and revive it." } });
    setup.calls(&[failed]);
    setup.publish(&requested(42));
    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });

    assert_eq!(tasks[0][7], "The issue holds no acceptance criteria.");
    let inbox = setup.priory(&["inbox", "--json"]);
    let inbox = String::from_utf8_lossy(&inbox.stdout);
    assert!(
        inbox.contains(
            "task 1 (github:owner/repo#42) stopped at implement, failed: The issue holds no acceptance criteria."
        ),
        "{inbox}"
    );
    let desk = setup.priory(&["desk"]);
    let desk = String::from_utf8_lossy(&desk.stdout);
    assert!(
        desk.contains("priory: task 1 (github:owner/repo#42) stopped"),
        "{desk}"
    );
}

#[test]
fn a_revive_on_a_key_that_another_task_holds_is_refused() {
    let mut setup = Setup::new("revive-key");
    setup.calls(&[result("failed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    setup.publish(&requested(42));
    setup.until("tasks", |rows| rows.len() == 2);

    let revived = setup.priory(&["revive", "1"]);

    assert!(!revived.status.success());
    assert_eq!(
        String::from_utf8_lossy(&revived.stderr),
        "priory revive: task 2 is already active on key github:owner/repo#42\n"
    );
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][4], &tasks[0][9]], ["dropped", "1"]);
}

/// Task 1 waited on pull request 7 and was dropped; task 2 now sleeps on a wait on it.
fn dropped_beside_a_waiter(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    let on = on_pull_7("review");
    setup.calls(&[wait(on.clone()), result("failed"), wait(on)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup.publish(&reviewed());
    setup.until("tasks", |rows| rows[0][4] == "dropped");
    setup.publish(&requested(43));
    // Task 1's own wait may still show as the one row, so wait for task 2 to sleep on the pull.
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "asleep");
    setup
}

#[test]
fn a_revive_while_another_task_only_waits_on_one_of_its_resources_revives_it() {
    let setup = dropped_beside_a_waiter("revive-waiter");

    let revived = setup.priory(&["revive", "1"]);

    assert!(revived.status.success(), "{revived:?}");
    assert_eq!(setup.rows("tasks")[1][4], "asleep");
}

#[test]
fn a_revive_while_another_task_subscribes_to_one_of_its_resources_is_refused() {
    let setup = dropped_beside_a_waiter("revive-resource");
    setup.edit("INSERT INTO subscriptions (task, resource) VALUES (2, 'github:owner/repo#7')");

    let revived = setup.priory(&["revive", "1"]);

    assert!(!revived.status.success());
    assert_eq!(
        String::from_utf8_lossy(&revived.stderr),
        "priory revive: task 2 is already active on github:owner/repo#7\n"
    );
}

#[test]
fn a_failed_task_offers_revive_on_the_desk_and_revives_at_a_chosen_step_in_its_recreated_worktree()
{
    let mut setup = Setup::with_workflow("revive-failed", STEPS);
    setup.calls(&[result("ready"), result("failed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    setup.gone("priory-1");
    let commit = setup.commit(1, "widget.txt");
    // Nothing fails a task yet (R7.5 will), so the test fails it by hand.
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute(
            "UPDATE tasks SET state = 'failed', reason = 'the repair found no cause' WHERE id = 1",
            [],
        )
        .unwrap();
    let clone = setup.dir.join("home/repos/owner/repo");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    assert!(
        git(&clone)
            .args(["worktree", "remove", "--force"])
            .arg(&worktree)
            .status()
            .unwrap()
            .success()
    );
    let failed: Vec<_> = setup
        .rows("desk")
        .into_iter()
        .filter(|row| row[1] == "failed")
        .collect();
    assert_eq!(
        [&failed[0][2], &failed[0][3], &failed[0][5], &failed[0][6]],
        [
            "1",
            "1",
            "the repair found no cause; revive: priory revive 1",
            "1"
        ]
    );

    let revived = setup.priory(&["revive", "1", "--step", "plan"]);

    assert!(revived.status.success(), "{revived:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert_eq!(
        setup.typed()[2],
        "A person revived this task as generation 2 after it was failed: the repair found no cause. The asks and waits of its earlier generation are withdrawn. Check the worktree, then continue.\nPlan the change.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: hopeless, ready, unsure.\n"
    );
    let tasks = setup.rows("tasks");
    assert_eq!(
        [&tasks[0][3], &tasks[0][4], &tasks[0][9]],
        ["plan", "running", "2"]
    );
    let head = git(&worktree).args(["rev-parse", "HEAD"]).output().unwrap();
    assert_eq!(String::from_utf8(head.stdout).unwrap().trim(), commit);
    assert!(!setup.rows("desk").iter().any(|row| row[1] == "failed"));
}

#[test]
fn a_report_by_lane_counts_each_lane_apart() {
    let mut setup = Setup::with_workflow("report-lane", TWO_AGENTS);
    setup.calls(&[
        result("passed"),
        result("changes"),
        result("passed"),
        result("approved"),
    ]);
    let in_lane = |issue, lane: &str| {
        let mut request = requested(issue);
        request.data["lane"] = json!(lane);
        request
    };
    setup.publish(&in_lane(42, "3D/mobile"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    setup.publish(&in_lane(43, "FND/desktop"));
    setup.until("runs", |rows| rows.iter().any(|row| row[1] == "2"));

    let report = setup.report(&["--workflow", "implement", "--by", "lane"]);

    assert_eq!(
        report,
        [
            ["lane", "step", "outcome", "count", "reached", "rate"],
            ["3D/mobile", "implement", "passed", "2", "2", "100.0%"],
            ["3D/mobile", "review", "approved", "1", "2", "50.0%"],
            ["3D/mobile", "review", "changes", "1", "2", "50.0%"],
        ]
    );
}

#[test]
fn a_revive_at_an_irreversible_step_asks_its_withdrawn_approval_again() {
    let setup = asked_to_open("revive-approval", APPROVE_THEN_POLISH);
    setup.calls(&[passed_with_evidence()]);
    setup.hold("hold-stop");
    assert!(
        setup
            .priory(&["answer", "1", "open", "--revision", "1"])
            .status
            .success()
    );
    setup.written("fake/tools.log");
    while setup.replies().len() < 2 {
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.commit(1, "polish.txt");
    setup.release("hold-stop");
    setup.until("asks", |rows| rows.first().is_some_and(|row| row[2] == "2"));
    assert!(setup.priory(&["cancel", "1"]).status.success());

    let revived = setup.priory(&["revive", "1", "--step", "open-pr"]);

    assert!(revived.status.success(), "{revived:?}");
    let asks = setup.until("asks", |rows| rows.first().is_some_and(|row| row[2] == "3"));
    assert_eq!(asks[0][..2], ["1", "1"]);
    assert_eq!(withdrawn_reasons(&setup, "asks"), [serde_json::Value::Null]);
    setup.calls(&[passed_with_evidence()]);
    let answered = setup.priory(&["answer", "1", "open", "--revision", "3"]);
    assert!(answered.status.success(), "{answered:?}");
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][4], "opened");
}

#[test]
fn a_revive_at_an_irreversible_step_asks_again_though_the_commit_is_the_approved_one() {
    let setup = asked_to_open("revive-same-commit", APPROVE_THEN_POLISH);
    setup.calls(&[passed_with_evidence()]);
    setup.hold("hold-stop");
    assert!(
        setup
            .priory(&["answer", "1", "open", "--revision", "1"])
            .status
            .success()
    );
    setup.written("fake/tools.log");
    assert!(setup.priory(&["cancel", "1"]).status.success());
    setup.release("hold-stop");

    let revived = setup.priory(&["revive", "1", "--step", "open-pr"]);

    assert!(revived.status.success(), "{revived:?}");
    setup.until("asks", |rows| rows.first().is_some_and(|row| row[2] == "2"));
    assert!(setup.rows("actions").is_empty());
}

#[test]
fn an_approval_stored_before_generations_were_kept_is_asked_again_after_the_upgrade() {
    let mut setup = asked_to_open("approval-upgrade", APPROVE_THEN_POLISH);
    setup.calls(&[passed_with_evidence()]);
    setup.hold("hold-stop");
    assert!(
        setup
            .priory(&["answer", "1", "open", "--revision", "1"])
            .status
            .success()
    );
    setup.written("fake/tools.log");
    setup.crash();
    // The state file as version 64 left it: an approval names no generation.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(UNDO_PRE).unwrap();
    db.execute_batch(
        "ALTER TABLE claims DROP COLUMN generation; ALTER TABLE claims DROP COLUMN published_generation; ALTER TABLE tasks DROP COLUMN parent_pull_request; ALTER TABLE tasks DROP COLUMN parent_branch; ALTER TABLE tasks DROP COLUMN parent_head; DROP TABLE memories_repo; ALTER TABLE runs DROP COLUMN memories_commit; DROP TABLE kit; ALTER TABLE runs DROP COLUMN debate; ALTER TABLE runs DROP COLUMN kit_commit; ALTER TABLE runs DROP COLUMN preempted_for; ALTER TABLE tasks DROP COLUMN intent; ALTER TABLE tasks DROP COLUMN noop; ALTER TABLE runs DROP COLUMN marked; ALTER TABLE tasks DROP COLUMN preempted; ALTER TABLE tasks DROP COLUMN protected; ALTER TABLE tasks DROP COLUMN base_sha; ALTER TABLE runs DROP COLUMN kit_hash; ALTER TABLE deliveries DROP COLUMN cleared; ALTER TABLE snoozes DROP COLUMN ended;
         DROP TRIGGER ask_withdrawn_at; DROP TRIGGER wait_withdrawn_at;
         ALTER TABLE asks DROP COLUMN withdrawn_at; ALTER TABLE waits DROP COLUMN withdrawn_at;
         ALTER TABLE tasks DROP COLUMN base_task; ALTER TABLE tasks DROP COLUMN batch; ALTER TABLE tasks DROP COLUMN batch_entry; DROP TABLE idle_compactions; ALTER TABLE shared_sessions DROP COLUMN definition; DROP INDEX todos_open_connector; ALTER TABLE todos DROP COLUMN connector; ALTER TABLE waits DROP COLUMN after;
         ALTER TABLE subscriptions DROP COLUMN chosen; ALTER TABLE approvals DROP COLUMN generation;
         PRAGMA user_version = 64;",
    )
    .unwrap();
    drop(db);

    setup.start();
    setup.release("hold-stop");

    setup.until("asks", |rows| rows.first().is_some_and(|row| row[2] == "2"));
    assert!(setup.rows("actions").is_empty());
}
