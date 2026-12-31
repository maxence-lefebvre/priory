use super::*;

/// Task 1 on `workflow`, asked to open the stack `branches`, bottom first, whose last is its own
/// branch: one commit per branch, each lower branch below the next.
fn asked_to_open_stack(name: &str, workflow: &str, branches: &[&str]) -> Setup {
    let mut setup = Setup::with_workflow(name, workflow);
    setup.calls(&[stacked(branches)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    setup.gone("priory-1");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    for (at, branch) in branches.iter().enumerate() {
        let commit = setup.commit(1, &format!("part-{at}.txt"));
        if *branch != "priory/1" {
            assert!(
                git(&worktree)
                    .args(["branch", branch, &commit])
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }
    setup
}

#[test]
fn open_pr_with_three_branches_opens_three_pull_requests_each_based_on_the_one_below() {
    let setup = asked_to_open_stack(
        "stack-open",
        OPEN_PR,
        &["priory/1-a", "priory/1-b", "priory/1"],
    );

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("actions", |rows| rows.len() == 1);
    let created: Vec<[String; 3]> = setup
        .gh()
        .into_iter()
        .filter(|call| call[..2] == ["pr", "create"])
        .map(|call| [call[5].clone(), call[7].clone(), call[9].clone()])
        .collect();
    assert_eq!(
        created,
        [
            ["main", "priory/1-a", "Add the widget (1 of 3)"],
            ["priory/1-a", "priory/1-b", "Add the widget (2 of 3)"],
            ["priory/1-b", "priory/1", "Add the widget (3 of 3)"],
        ]
        .map(|call| call.map(str::to_owned))
    );
    for branch in ["priory/1-a", "priory/1-b", "priory/1"] {
        assert!(!setup.pushed(branch).is_empty(), "{branch} was not pushed");
    }
    let stack = &task_json(&setup, "1")["stack"];
    assert_eq!(
        *stack,
        json!([
            { "pull_request": "github:owner/repo#7", "number": 7, "branch": "priory/1-a", "base": "main", "state": "open" },
            { "pull_request": "github:owner/repo#8", "number": 8, "branch": "priory/1-b", "base": "priory/1-a", "state": "open" },
            { "pull_request": "github:owner/repo#9", "number": 9, "branch": "priory/1", "base": "priory/1-b", "state": "open" },
        ])
    );
}

const FOUR: [&str; 4] = ["priory/1-a", "priory/1-b", "priory/1-c", "priory/1"];

fn pull_requests_created(setup: &Setup) -> usize {
    setup
        .gh()
        .iter()
        .filter(|call| call[..2] == ["pr", "create"])
        .count()
}

#[test]
fn a_stack_past_the_workflows_max_prs_is_refused_and_opens_nothing() {
    let setup = asked_to_open_stack("stack-capped", &format!("max_prs = 3\n{OPEN_PR}"), &FOUR);

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][4], "failed");
    assert_eq!(
        actions[0][7],
        "the stack has 4 branches, past max_prs = 3 of workflow implement"
    );
    assert_eq!(pull_requests_created(&setup), 0);
}

#[test]
fn with_no_max_prs_a_stack_of_four_opens_four_pull_requests() {
    let setup = asked_to_open_stack("stack-uncapped", OPEN_PR, &FOUR);

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][4], "opened");
    assert_eq!(pull_requests_created(&setup), 4);
}

/// Task 1, which opened the stack `STACK` and sleeps on its checks. Its result came before its
/// lower branches, so GitHub's read of each lower head confirms the head its events name.
pub(crate) fn opened_stack(name: &str) -> Setup {
    let setup = asked_to_open_stack(name, OPEN_PR, &STACK);
    for number in [7, 8] {
        let head = format!("{number}{} 0", "0".repeat(39));
        fs::write(setup.dir.join(format!("fake/pr-head-{number}")), head).unwrap();
    }
    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    setup
}

#[test]
fn a_stack_is_done_only_once_every_pull_request_merged() {
    let setup = opened_stack("stack-done");

    setup.publish(&merged(9));
    setup.publish(&merged(8));
    stays_asleep_after(&setup, 1);
    setup.publish(&merged(7));

    setup.until("tasks", |rows| rows[0][4] == "done");
    let states: Vec<_> = task_json(&setup, "1")["stack"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pull| pull["state"].clone())
        .collect();
    assert_eq!(states, ["merged", "merged", "merged"]);
}

#[test]
fn the_bottom_pull_request_merging_wakes_the_task_to_restack_the_rest() {
    let setup = opened_stack("stack-restack");

    setup.publish(&merged(7));

    let outbox = setup.until("outbox", |rows| {
        rows.iter().any(|row| row[4].contains("merged; rebase"))
    });
    let woke = outbox
        .iter()
        .find(|row| row[4].contains("merged; rebase"))
        .unwrap();
    assert!(
        unmarked(&woke[4]).starts_with("#7 merged; rebase #8 and #9 onto main\\n"),
        "{woke:?}"
    );
    let gates: Vec<_> = withdrawn_reasons(&setup, "waits")
        .into_iter()
        .filter(|reason| !reason.is_null())
        .collect();
    assert_eq!(gates, ["sibling-fired", "sibling-fired"]);
}

#[test]
fn a_comment_on_the_middle_pull_request_wakes_the_task_naming_its_place_in_the_stack() {
    let setup = opened_stack("stack-comment");
    let comment = on_stack(
        8,
        "github.pull_request.comment",
        json!({ "actor": "ana", "body": "One more thing.", "url": "u", "github_id": 801 }),
    )
    .time(herdr_bus::Timestamp::now());

    setup.publish(&comment);

    let outbox = setup.until("outbox", |rows| rows.len() == 2);
    assert!(
        outbox[1][4]
            .contains("ana commented on github:owner/repo#8 (#8, 2 of 3): One more thing. u"),
        "{outbox:?}"
    );
}

#[test]
fn a_comment_on_a_merged_pull_request_of_an_open_stack_wakes_the_task() {
    let setup = opened_stack("stack-merged-comment");
    setup.publish(&merged(9));
    stays_asleep_after(&setup, 1);
    let comment = on_stack(
        9,
        "github.pull_request.comment",
        json!({ "actor": "ana", "body": "This drops the BOM, fix it in #8.", "url": "u",
                "github_id": 901, "open": false }),
    )
    .time(herdr_bus::Timestamp::now());

    setup.publish(&comment);

    let outbox = setup.until("outbox", |rows| rows.len() == 2);
    assert!(
        outbox[1][4].contains(
            "ana commented on github:owner/repo#9 (#9, 3 of 3): This drops the BOM, fix it in #8. u"
        ),
        "{outbox:?}"
    );
    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn a_lower_pull_request_that_conflicts_wakes_the_task_once() {
    let setup = opened_stack("stack-conflict");
    setup.until("waits", |rows| rows.len() == 3);
    let tip = "bbb0000000000000000000000000000000000000";

    setup.publish(&on_stack(
        7,
        "github.pull_request.conflicted",
        json!({ "url": "u", "base_sha": tip }),
    ));

    let conflict = |row: &Vec<String>| row[4].contains("conflicts with its base main");
    let outbox = setup.until("outbox", |rows| rows.iter().any(conflict));
    assert_eq!(outbox.iter().filter(|row| conflict(row)).count(), 1);
    let gates: Vec<_> = withdrawn_reasons(&setup, "waits")
        .into_iter()
        .filter(|reason| !reason.is_null())
        .collect();
    assert_eq!(gates, ["sibling-fired", "sibling-fired"]);
}

#[test]
fn a_superseded_red_check_fires_no_gate_of_a_stack() {
    let setup = opened_stack("stack-superseded");
    let gate = |id: u64, conclusion: &str| {
        on_stack(
            7,
            "github.check_run.completed",
            json!({ "name": "gate", "app": "github-actions", "conclusion": conclusion,
                    "github_id": id, "pending": 0, "failing": 6 }),
        )
    };
    setup.until("waits", |rows| rows.len() == 3);

    // The cancelled duplicate's job ends after the rerun of the other run passed.
    setup.publish(&gate(3, "success"));
    setup.publish(&gate(1, "failure"));
    setup.publish(&gate(2, "failure"));

    setup.until("inbox", |rows| rows.len() == 4);
    stays_asleep_after(&setup, 1);
    assert_eq!(setup.rows("waits").len(), 3);
}

#[test]
fn a_stack_whose_every_pull_request_is_green_posts_one_report_naming_the_one_to_merge_first() {
    let setup = opened_stack("stack-green");
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let top = git(&worktree)
        .args(["rev-parse", "priory/1"])
        .output()
        .unwrap();
    let top = String::from_utf8(top.stdout).unwrap().trim().to_owned();
    let green = |number: u64, github_id: u64| {
        let mut message = on_stack(
            number,
            "github.check_run.completed",
            json!({ "name": "ci", "conclusion": "success", "github_id": github_id, "pending": 0, "failing": 0 }),
        );
        if number == 9 {
            message.data["head_sha"] = json!(top);
        }
        message
    };
    let reports = || -> Vec<serde_json::Value> {
        let desk = setup.priory(&["desk", "--json"]);
        let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
        desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "report")
            .map(|item| item["what"].clone())
            .collect()
    };

    // #7 turns green, then moves to a head no check has run on yet.
    let mut moved = on_stack(
        7,
        "github.pull_request.synchronize",
        json!({ "github_id": 702 }),
    );
    moved.data["head_sha"] = json!(format!("71{}", "0".repeat(38)));
    let mut green_again = green(7, 703);
    green_again.data["head_sha"] = moved.data["head_sha"].clone();
    setup.publish(&green(7, 701));
    setup.publish(&green(8, 801));
    setup.publish(&moved);
    setup.publish(&green(9, 901));
    setup.publish(&green(9, 902));
    // The daemon's own reads of the lower heads land between these rows at any time.
    let read = |row: &Vec<String>| row[1] == "priory.pull_request.head_read";
    setup.until("inbox", |rows| {
        rows.iter().filter(|row| !read(row)).count() == 6
            && rows.iter().any(|row| read(row) && row[2] == "owner/repo#8")
    });
    stays_asleep_after(&setup, 1);
    assert_eq!(reports(), Vec::<serde_json::Value>::new());

    // GitHub reads #7 at its new head too.
    let read = format!("{} 0", moved.data["head_sha"].as_str().unwrap());
    fs::write(setup.dir.join("fake/pr-head-7"), read).unwrap();
    setup.publish(&green_again);

    // The reads of #7 and #8 land in any order, so wait for the report, not for a row count.
    let deadline = Instant::now() + Duration::from_secs(60);
    while reports().is_empty() {
        assert!(
            Instant::now() < deadline,
            "no report: {:?}",
            setup.rows("inbox")
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    stays_asleep_after(&setup, 1);
    assert_eq!(
        reports(),
        [json!(
            "priory: the stack of task 1 (github:owner/repo#42) is green: merge #7 first"
        )]
    );
}

#[test]
fn the_bottom_pull_request_closed_without_a_merge_asks_a_person_once() {
    let setup = opened_stack("stack-closed");
    let closed = |github_id: u64| {
        on_stack(
            7,
            "github.pull_request.closed",
            json!({ "merged": false, "github_id": github_id }),
        )
    };

    setup.publish(&closed(470));
    setup.publish(&closed(471));

    setup.until("inbox", |rows| rows.len() == 3);
    setup.until("asks", |rows| rows.len() == 1);
    stays_asleep_after(&setup, 1);
    let shown = setup.priory(&["asks", "--json"]);
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    let shown: Vec<_> = shown["asks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|ask| ask["state"] == "open")
        .collect();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0]["id"], "stack-1-closed-7");
    assert_eq!(
        shown[0]["question"],
        "#7 (1 of 3) closed without a merge, and #8 and #9 are based on it. What should the worker do?"
    );
    assert_eq!(shown[0]["options"], json!(["restack onto main", "stop"]));
}

#[test]
fn a_bottom_pull_request_retargeted_off_the_trunk_asks_a_person() {
    let setup = opened_stack("stack-retargeted");
    let mut moved = on_stack(
        7,
        "github.pull_request.labeled",
        json!({ "github_id": 472 }),
    );
    moved.data["base_branch"] = json!("release");

    setup.publish(&moved);

    setup.until("asks", |rows| rows.len() == 1);
    let shown = setup.priory(&["asks", "--json"]);
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    let ask = shown["asks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ask| ask["state"] == "open")
        .unwrap()
        .clone();
    assert_eq!(ask["id"], "stack-1-retargeted-7");
    assert_eq!(
        ask["question"],
        "#7, the bottom of the stack, is now based on release, not main. What should the worker do?"
    );
    assert_eq!(ask["options"], json!(["restack onto main", "stop"]));
    stays_asleep_after(&setup, 1);
    let gates: Vec<_> = withdrawn_reasons(&setup, "waits")
        .into_iter()
        .filter(|reason| !reason.is_null())
        .collect();
    assert_eq!(gates, ["asked", "asked", "asked"]);
}

#[test]
fn a_stack_the_worker_opened_itself_is_claimed_bottom_first() {
    let mut setup = Setup::new("stack-claimed");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.made(&["priory/1-api", "priory/1-other"]);
    let opened = |number: u64, head: &str, base: &str| {
        let mut message = on_stack(
            number,
            "github.pull_request.opened",
            json!({ "github_id": 900 + number }),
        );
        message.data["head_branch"] = json!(head);
        message.data["base_branch"] = json!(base);
        message
    };

    setup.publish(&opened(8, "priory/1", "priory/1-api"));
    setup.publish(&opened(7, "priory/1-api", "main"));
    setup.publish(&opened(9, "priory/1-other", "priory/2"));

    setup.until("inbox", |rows| rows.len() == 4);
    assert_eq!(
        task_json(&setup, "1")["stack"],
        json!([
            { "pull_request": "github:owner/repo#7", "number": 7, "branch": "priory/1-api", "base": "main", "state": "open" },
            { "pull_request": "github:owner/repo#8", "number": 8, "branch": "priory/1", "base": "priory/1-api", "state": "open" },
        ])
    );
}

#[test]
fn a_comment_on_a_claimed_stack_reaches_the_running_task_naming_the_place() {
    let mut setup = Setup::new("stack-subscribed");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.made(&STACK[..2]);
    setup.publish(&on_stack(
        7,
        "github.pull_request.opened",
        json!({ "github_id": 907 }),
    ));
    setup.publish(&on_stack(
        8,
        "github.pull_request.opened",
        json!({ "github_id": 908 }),
    ));
    // Both opens go out first, so the comment's delivery is its own.
    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("github.pull_request.opened owner/repo#8"))
    });
    let comment = on_stack(
        8,
        "github.pull_request.comment",
        json!({ "actor": "ana", "body": "Nit.", "url": "u", "github_id": 809 }),
    );

    setup.publish(&comment);

    setup.until("outbox", |rows| {
        rows.iter().any(|row| {
            unmarked(&row[4]).starts_with("#8, 2 of 2: github.pull_request.comment owner/repo#8 {")
        })
    });
}

#[test]
fn a_result_whose_branches_do_not_end_with_the_tasks_branch_is_refused() {
    for (at, branches) in [
        &["priory/1", "priory/1-a"][..],
        &["main", "priory/1"],
        &["priory/1-a", "priory/1-a", "priory/1"],
        &[],
    ]
    .into_iter()
    .enumerate()
    {
        let mut setup = Setup::with_workflow(&format!("stack-refused-{at}"), OPEN_PR);
        setup.calls(&[stacked(branches)]);
        setup.publish(&requested(42));

        setup.start();

        setup.written("fake/tools.log");
        let (text, error) = reply(&setup.replies()[0]);
        assert!(error, "{branches:?}: {text}");
        assert_eq!(
            text,
            "branches must list the stack's branches bottom first, each once, ending with the task's branch priory/1, each lower one named priory/1-<name>"
        );
        assert!(setup.rows("asks").is_empty());
    }
}

#[test]
fn a_pull_request_that_replaces_a_closed_one_on_the_same_branch_is_a_stack_of_one() {
    let setup = asleep_with_a_branch("stack-replaced", serde_json::Value::Null);
    let mut closed = opened_on(7, "priory/1", "main");
    closed.kind = "github.pull_request.closed".to_owned();
    closed.data["merged"] = json!(false);
    closed.data["github_id"] = json!(470);

    setup.publish(&opened_on(7, "priory/1", "main"));
    setup.publish(&closed);
    setup.publish(&opened_on(8, "priory/1", "main"));

    setup.until("inbox", |rows| rows.len() == 4);
    let stack = &task_json(&setup, "1")["stack"];
    assert_eq!(stack.as_array().unwrap().len(), 1, "{stack}");
    assert_eq!(stack[0]["number"], 8);
}

#[test]
fn a_stack_keeps_its_order_when_a_pull_request_was_retargeted_onto_the_trunk() {
    let setup = asleep_with_a_branch("stack-order", serde_json::Value::Null);

    setup.publish(&opened_on(9, "priory/1", "priory/1-b"));
    setup.publish(&opened_on(7, "priory/1-a", "main"));
    setup.publish(&opened_on(8, "priory/1-b", "main"));

    setup.until("inbox", |rows| rows.len() == 4);
    let numbers: Vec<_> = task_json(&setup, "1")["stack"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pull| pull["number"].clone())
        .collect();
    assert_eq!(numbers, [7, 8, 9]);
}

#[test]
fn reaching_done_with_a_closed_pull_request_no_one_decided_on_asks_instead() {
    let setup = asleep_with_a_branch(
        "stack-closed-done",
        passed_at("abc0000000000000000000000000000000000000"),
    );
    let mut closed = opened_on(7, "priory/1-a", "main");
    closed.kind = "github.pull_request.closed".to_owned();
    closed.data["merged"] = json!(false);
    closed.data["github_id"] = json!(470);

    setup.publish(&opened_on(7, "priory/1-a", "main"));
    setup.publish(&opened_on(8, "priory/1", "priory/1-a"));
    setup.publish(&closed);

    setup.until("asks", |rows| rows.len() == 1);
    let shown = setup.priory(&["asks", "--json"]);
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    assert_eq!(shown["asks"][0]["id"], "stack-1-closed-7");
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert!(
        !setup
            .rows("waits")
            .iter()
            .any(|row| row[3] == "checks" && row[9] == "-"),
        "{:?}",
        setup.rows("waits")
    );
}

#[test]
fn a_dismissed_stack_ask_is_asked_again_as_a_new_revision_when_the_task_reaches_done_again() {
    let commit = "abc0000000000000000000000000000000000000";
    let mut setup = Setup::new("stack-asked-again");
    setup.calls(&[
        wait(json!({ "type": "time", "until": "1 hour" })),
        passed_at(commit),
        passed_at(commit),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.made(&["priory/1-a"]);
    let mut closed = opened_on(7, "priory/1-a", "main");
    closed.kind = "github.pull_request.closed".to_owned();
    closed.data["merged"] = json!(false);
    closed.data["github_id"] = json!(470);
    setup.publish(&opened_on(7, "priory/1-a", "main"));
    setup.publish(&opened_on(8, "priory/1", "priory/1-a"));
    setup.publish(&closed);
    setup.until("asks", |rows| rows.len() == 1);

    let dismissed = setup.priory(&["dismiss", "stack-1-closed-7"]);

    assert!(dismissed.status.success(), "{dismissed:?}");
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    let shown = setup.priory(&["asks", "--json"]);
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    let open: Vec<_> = shown["asks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|ask| ask["state"] == "open")
        .collect();
    assert_eq!(open.len(), 1, "{shown}");
    assert_eq!(open[0]["id"], "stack-1-closed-7");
    assert_eq!(open[0]["revision"], 2);
}

#[test]
fn reusing_a_pull_request_on_another_base_than_the_branch_below_fails() {
    let setup = asked_to_open_stack("stack-reused-base", OPEN_PR, &["priory/1-a", "priory/1"]);
    // Every head already has pull request 5 open, on main.
    fs::write(setup.dir.join("fake/open-pr"), "5").unwrap();

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][4], "failed");
    assert_eq!(
        actions[0][7],
        "pull request #5 from priory/1 is based on main, not priory/1-a"
    );
}

/// The checks gates of task 1, as (pull request, pinned head), once there are `count` of them.
fn gates(setup: &Setup, count: usize) -> Vec<(String, Option<String>)> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let found: Vec<(String, Option<String>)> =
            rusqlite::Connection::open(setup.dir.join("priory.db"))
                .unwrap()
                .prepare(
                    "SELECT resource, head_sha FROM waits WHERE kind = 'checks' AND daemon
                     AND fired IS NULL AND withdrawn IS NULL ORDER BY resource",
                )
                .unwrap()
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
        if found.len() >= count {
            return found;
        }
        assert!(Instant::now() < deadline, "gates: {found:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Task 1 with the stack 7 and 8, whose result names 7's head: its gates are 7 pinned there and 8.
fn pinned_below(name: &str) -> Setup {
    let lower = format!("7{}", "0".repeat(39));
    let mut setup = Setup::new(name);
    setup.calls(&[
        wait(json!({ "type": "review", "repo": "owner/repo", "pull_request": 8 })),
        passed_at(&lower),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.made(&["priory/1-a"]);
    setup.publish(&opened_on(7, "priory/1-a", "main"));
    setup.publish(&opened_on(8, "priory/1", "priory/1-a"));
    setup.until("inbox", |rows| rows.len() == 3);

    setup.publish(&on_stack(
        8,
        "github.pull_request_review.submitted",
        json!({ "state": "approved", "actor": "ana", "github_id": 300 }),
    ));

    setup.until("runs", |_| setup.replies().len() == 2);
    let (stored, error) = reply(&setup.replies()[1]);
    assert!(!error, "{stored}");
    assert_eq!(
        gates(&setup, 2),
        [
            ("github:owner/repo#7".to_owned(), Some(lower)),
            ("github:owner/repo#8".to_owned(), None)
        ]
    );
    setup
}

#[test]
fn a_stack_result_at_the_lower_pull_requests_head_is_pinned_there() {
    pinned_below("stack-sibling-head");
}

#[test]
fn a_gated_top_the_result_does_not_pin_closing_wakes_the_worker_and_asks_no_one() {
    let setup = pinned_below("stack-unpinned-top-closed");

    setup.publish(&on_stack(
        8,
        "github.pull_request.closed",
        json!({ "merged": false, "github_id": 480 }),
    ));

    setup.until("runs", |_| {
        setup
            .typed()
            .iter()
            .any(|text| text.contains("github:owner/repo#8 closed without a merge"))
    });
    assert!(setup.rows("asks").is_empty(), "{:?}", setup.rows("asks"));
}

#[test]
fn the_top_closed_without_a_merge_wakes_the_worker_and_moves_the_link_to_the_one_below() {
    let lower = format!("7{}", "0".repeat(39));
    let setup = asleep_with_a_branch(
        "stack-top-closed",
        json!([passed_at(&lower), passed_at(&lower)]),
    );
    let mut closed = opened_on(8, "priory/1", "priory/1-a");
    closed.kind = "github.pull_request.closed".to_owned();
    closed.data["merged"] = json!(false);
    closed.data["github_id"] = json!(480);
    setup.publish(&opened_on(7, "priory/1-a", "main"));
    setup.publish(&opened_on(8, "priory/1", "priory/1-a"));
    setup.until("inbox", |rows| rows.len() == 3);

    setup.publish(&closed);

    setup.until("runs", |_| setup.replies().len() == 3);
    let (held, error) = reply(&setup.replies()[1]);
    assert!(
        error && held.contains("closed pull request owner/repo#8 without merging it"),
        "{held}"
    );
    let (stored, error) = reply(&setup.replies()[2]);
    assert!(!error, "{stored}");
    assert_eq!(
        gates(&setup, 1),
        [("github:owner/repo#7".to_owned(), Some(lower))]
    );
    assert!(setup.rows("asks").is_empty(), "{:?}", setup.rows("asks"));
}

#[test]
fn a_pull_request_the_task_waits_on_below_its_own_is_not_its_pull_request() {
    let own = format!("8{}", "0".repeat(39));
    let mut setup = Setup::new("stack-waited-base");
    setup.calls(&[
        wait(json!({ "type": "review", "repo": "owner/repo", "pull_request": 7 })),
        json!([passed_at(&own)]),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.made(&["priory/1-next"]);
    setup.publish(&opened_on(7, "feature", "main"));
    setup.publish(&opened_on(8, "priory/1-next", "feature"));
    setup.until("inbox", |rows| rows.len() == 3);

    let shown = task_json(&setup, "1")["pull_request"]["number"].clone();
    setup.publish(&on_stack(
        7,
        "github.pull_request_review.submitted",
        json!({ "state": "approved", "actor": "ana", "github_id": 300 }),
    ));
    setup.until("runs", |_| setup.replies().len() == 2);
    let (stored, error) = reply(&setup.replies()[1]);
    assert_eq!((shown, error), (json!(8), false), "{stored}");
}

/// Task 1's stack 7, 8 and 9 with 7 and 8 green and 9 pending past `ci_timeout`, its ask open.
fn stack_timed_out_at_the_top(name: &str) -> Setup {
    let setup = opened_stack(name);
    setup.publish(&stack_check(7, 701, "success", 0));
    setup.publish(&stack_check(8, 801, "success", 0));
    setup.publish(&top_check(&setup, 901, 2));
    stays_asleep_after(&setup, 1);
    setup.edit(
        "UPDATE waits SET created = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-2 hours') WHERE daemon",
    );
    setup.until("asks", |rows| rows.len() == 1);
    setup
}

/// A check `ci` of pull request `number` of the stack, at its head, GitHub's check run `id`.
pub(crate) fn stack_check(number: u64, id: u64, conclusion: &str, pending: u64) -> Message {
    let failing = u64::from(conclusion == "failure");
    on_stack(
        number,
        "github.check_run.completed",
        json!({ "name": "ci", "conclusion": conclusion, "github_id": id, "pending": pending, "failing": failing }),
    )
}

/// A green check `ci` of the top of the stack, at the commit the result pinned, with `pending`
/// checks still running there.
pub(crate) fn top_check(setup: &Setup, id: u64, pending: u64) -> Message {
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    let top = git(&worktree)
        .args(["rev-parse", "priory/1"])
        .output()
        .unwrap();
    let mut check = stack_check(9, id, "success", pending);
    check.data["head_sha"] = json!(String::from_utf8(top.stdout).unwrap().trim());
    check
}

/// The reports the desk shows.
fn desk_reports(setup: &Setup) -> Vec<serde_json::Value> {
    let desk = setup.priory(&["desk", "--json"]);
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "report")
        .map(|item| item["what"].clone())
        .collect()
}

#[test]
fn a_stack_timeout_ask_hears_a_red_check_below_and_posts_no_green_stack() {
    let setup = stack_timed_out_at_the_top("stack-timeout-red-below");

    setup.publish(&stack_check(7, 702, "failure", 0));
    setup.until("runs", |rows| rows.len() == 2);
    setup.publish(&top_check(&setup, 902, 0));

    setup.until("outbox", |_| {
        setup
            .typed()
            .iter()
            .any(|typed| typed.contains("check ci at 7") && typed.contains("concluded failure"))
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert!(open_asks(&setup).is_empty());
    assert_eq!(desk_reports(&setup), Vec::<serde_json::Value>::new());
}

#[test]
fn a_stack_timeout_ask_stays_at_its_revision_while_the_top_stays_pending() {
    let setup = stack_timed_out_at_the_top("stack-timeout-pending");

    for id in 902..905 {
        setup.publish(&top_check(&setup, id, 1));
    }

    setup.until("inbox", |rows| rows.len() >= 7);
    std::thread::sleep(Duration::from_millis(3000));
    let asks = open_asks(&setup);
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["revision"], 1, "{asks:?}");
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn a_stack_timeout_ask_hears_a_red_check_below_that_a_rerun_turned_green_again() {
    let setup = stack_timed_out_at_the_top("stack-timeout-red-green");

    setup.publish(&stack_check(7, 702, "failure", 0));
    setup.publish(&stack_check(7, 703, "success", 0));

    setup.until("runs", |rows| rows.len() == 2);
    setup.until("outbox", |_| {
        setup
            .typed()
            .iter()
            .any(|typed| typed.contains("concluded failure"))
    });
    assert!(open_asks(&setup).is_empty());
    assert_eq!(desk_reports(&setup), Vec::<serde_json::Value>::new());
}
