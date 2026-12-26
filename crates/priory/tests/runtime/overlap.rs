use super::*;

const TWO_MODEL_STEPS: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "check", failed = "stop" }

[[steps]]
id = "check"
decides = "model"
agent = "reviewer"
prompt = "Check the change."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

/// Task 1 edits `shared.txt` and sits in its `check` run. Task 2 then edits `second` and ends its
/// `implement` run. Returns once task 2 left `implement`.
fn overlapping(name: &str, second: &str, factory: &str) -> Setup {
    overlapping_after(name, second, factory, |_| {})
}

fn overlapping_after(name: &str, second: &str, factory: &str, first: impl Fn(&Setup)) -> Setup {
    overlapping_as(name, &requested(43), factory, first, |setup| {
        setup.commit(2, second);
    })
}

/// `request` starts task 2, and `work` is what its `implement` run does.
pub(super) fn overlapping_as(
    name: &str,
    request: &Message,
    factory: &str,
    first: impl Fn(&Setup),
    work: impl Fn(&Setup),
) -> Setup {
    overlapping_in(name, &[], request, factory, first, work)
}

/// As `overlapping_as`, with each `(name, toml)` of `workflows` written over the default ones.
fn overlapping_in(
    name: &str,
    workflows: &[(&str, &str)],
    request: &Message,
    factory: &str,
    first: impl Fn(&Setup),
    work: impl Fn(&Setup),
) -> Setup {
    let mut setup = Setup::with_workflow(name, TWO_MODEL_STEPS);
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
    for (workflow, toml) in workflows {
        let file = setup.dir.join(format!("factory/workflows/{workflow}.toml"));
        fs::write(file, toml).unwrap();
    }
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| with(rows, 4, "running") == 1);
    setup.commit(1, "shared.txt");
    setup.calls(&[passed_with_evidence()]);
    setup.until("runs", |rows| {
        rows.len() == 2 && rows[1][2] == "check" && rows[1][6] == "-"
    });
    // Task 1's silent turn gets its nudge, whose turn would take the next queued call.
    setup.until("outbox", |rows| {
        rows.iter().any(|row| {
            row[2] == "2" && row[3] == "confirmed" && row[4].starts_with("Your last turn ended")
        })
    });
    first(&setup);
    setup.publish(request);
    setup.until("tasks", |rows| with(rows, 4, "running") == 2);
    work(&setup);
    setup.calls(&[passed_with_evidence()]);
    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[0] == "2" && row[3] != "implement")
    });
    setup
}

fn state_of(setup: &Setup, task: &str) -> (String, String) {
    let tasks = setup.rows("tasks");
    let row = tasks.iter().find(|row| row[0] == task).unwrap();
    (row[4].clone(), row[7].clone())
}

#[test]
fn a_task_whose_files_overlap_an_earlier_active_task_is_held_until_that_task_ends() {
    let setup = overlapping("overlap-held", "shared.txt", "name = \"demo\"");
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] != "ready")
    });

    let (state, reason) = state_of(&setup, "2");

    assert_eq!(state, "held");
    assert!(
        reason.starts_with("held: overlaps task 1 on shared.txt, until task 1 ends"),
        "{reason}"
    );
}

#[test]
fn a_task_held_on_one_asleep_on_checks_is_released_once_that_pull_request_merges() {
    let setup = overlapping("overlap-checks-merged", "shared.txt", "name = \"demo\"");
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "held")
    });
    setup.calls(&[wait(on_pull_7("checks"))]);
    assert!(
        setup
            .priory(&["say", "1", "Wait for the checks."])
            .status
            .success()
    );
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "1" && row[4] == "asleep")
    });
    // The merge releases task 2 at once, so either task may take either call.
    let passed = passed_at("abc0000000000000000000000000000000000000");
    setup.calls(&[passed.clone(), passed]);

    setup.publish(&closed().time(herdr_bus::Timestamp::now()));

    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "1" && row[4] == "done")
    });
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] != "held")
    });
}

#[test]
fn a_task_asleep_on_checks_is_not_held_on_an_earlier_task_once_its_pull_request_merges() {
    let setup = overlapping_after(
        "overlap-own-merged",
        "shared.txt",
        "name = \"demo\"",
        |setup| {
            records_pull_requests(setup, "(2, 'github:owner/repo#7', 'priory/2', 'main')");
        },
    );
    // Task 2's silent check turn gets its nudge, so the next call is the one `say` asks for.
    setup.until("outbox", |rows| {
        rows.iter().any(|row| {
            row[2] == "4" && row[3] == "confirmed" && row[4].starts_with("Your last turn ended")
        })
    });
    setup.calls(&[wait(on_pull_7("checks"))]);
    assert!(
        setup
            .priory(&["say", "2", "Wait for the checks."])
            .status
            .success()
    );
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "asleep")
    });
    setup.calls(&[passed_at("abc0000000000000000000000000000000000000")]);

    let merged = json!({ "merged": true, "github_id": 400, "head_branch": "priory/2" });
    setup.publish(&on_pull("github.pull_request.closed", merged).time(herdr_bus::Timestamp::now()));

    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[0] == "2" && (row[4] == "done" || row[4] == "held"))
    });
    assert_eq!(
        state_of(&setup, "2").0,
        "done",
        "{:?}",
        state_of(&setup, "2")
    );
    assert_eq!(state_of(&setup, "1").0, "running");
}

#[test]
fn a_task_on_other_files_than_an_earlier_task_is_not_held() {
    let setup = overlapping("overlap-disjoint", "other.txt", "name = \"demo\"");

    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "running")
    });

    assert_eq!(state_of(&setup, "2").0, "running");
}

#[test]
fn a_task_overlapping_only_on_ignored_files_is_not_held() {
    let setup = overlapping(
        "overlap-ignored",
        "shared.txt",
        "name = \"demo\"\n\n[queue]\noverlap_ignore = [\"shared.txt\"]\n",
    );

    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "running")
    });

    assert_eq!(state_of(&setup, "2").0, "running");
}

#[test]
fn a_factory_with_overlap_off_holds_no_task() {
    let setup = overlapping(
        "overlap-off",
        "shared.txt",
        "name = \"demo\"\n\n[queue]\noverlap = false\n",
    );

    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "running")
    });

    assert_eq!(state_of(&setup, "2").0, "running");
}

#[test]
fn a_task_whose_workflow_turns_overlap_off_is_not_held() {
    let setup = overlapping_in(
        "overlap-workflow-off",
        &[("implement", &format!("overlap = false\n{TWO_MODEL_STEPS}"))],
        &requested(43),
        "name = \"demo\"",
        |_| {},
        |setup| {
            setup.commit(2, "shared.txt");
        },
    );

    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[0] == "2" && row[3] == "check" && row[4] != "ready")
    });

    assert_eq!(state_of(&setup, "2").0, "running");
}

#[test]
fn a_task_whose_workflow_turns_overlap_off_still_holds_a_later_task_of_another_workflow() {
    let key = "github:owner/repo#43";
    let request = Message::new(
        "factory.task.requested",
        json!({
            "workflow": "strict",
            "key": key,
            "band": null,
            "lane": null,
            "trigger": "agent-label",
            "source": "source"
        }),
    )
    .subject(key);
    let setup = overlapping_in(
        "overlap-workflow-off-holds",
        &[
            ("implement", &format!("overlap = false\n{TWO_MODEL_STEPS}")),
            ("strict", TWO_MODEL_STEPS),
        ],
        &request,
        "name = \"demo\"",
        |_| {},
        |setup| {
            setup.commit(2, "shared.txt");
        },
    );
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] != "ready")
    });

    let (state, reason) = state_of(&setup, "2");

    assert_eq!(state, "held", "{reason}");
    assert!(
        reason.starts_with("held: overlaps task 1 on shared.txt"),
        "{reason}"
    );
}

#[test]
fn a_task_overlapping_one_with_an_open_pull_request_is_held_until_it_merges() {
    let setup = overlapping_after("overlap-merge", "shared.txt", "name = \"demo\"", |setup| {
        let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
        db.execute(
            "INSERT INTO pull_requests (task, resource, branch, base)
             VALUES (1, 'github:owner/repo#7', 'priory/1', 'main')",
            [],
        )
        .unwrap();
        setup.push_to(1, "priory/1");
    });
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] != "ready")
    });

    let (state, reason) = state_of(&setup, "2");

    assert_eq!(state, "held");
    assert!(
        reason.contains("until owner/repo#7 merges")
            || reason.contains("until github:owner/repo#7 merges"),
        "{reason}"
    );
}

/// Task 1 opened a pull request, and task 2, requested next, works on it. `rows` records
/// that pull request.
fn own_pull_request(name: &str, rows: &'static str) -> Setup {
    overlapping_after(name, "shared.txt", "name = \"demo\"", move |setup| {
        records_pull_requests(setup, rows);
    })
}

fn assert_runs_its_check(setup: &Setup) {
    setup.until("tasks", |rows| {
        rows.iter().any(|row| {
            row[0] == "2" && (row[4] == "held" || row[3] == "check" && row[4] == "running")
        })
    });
    assert_eq!(
        state_of(setup, "2").0,
        "running",
        "{:?}",
        state_of(setup, "2")
    );
}

#[test]
fn a_task_working_on_the_open_pull_request_it_overlaps_is_not_held_on_it() {
    let setup = own_pull_request(
        "overlap-own-pr",
        "(1, 'github:owner/repo#7', 'priory/1', 'main'), (2, 'github:owner/repo#7', 'priory/1', 'main')",
    );

    assert_runs_its_check(&setup);
}

#[test]
fn a_task_keyed_on_the_open_pull_request_it_overlaps_is_not_held_on_it() {
    // Task 2's key is `github:owner/repo#43`, as for a task requested on pull request 43.
    let setup = own_pull_request(
        "overlap-own-key",
        "(1, 'github:owner/repo#43', 'priory/1', 'main')",
    );

    assert_runs_its_check(&setup);
}

#[test]
fn a_task_held_on_an_overlap_is_released_once_its_own_pull_request_is_known() {
    // The agent opened its pull request inside the run, and its event came after the hold.
    let setup = overlapping("overlap-own-pr-later", "shared.txt", "name = \"demo\"");
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "held")
    });

    records_pull_requests(&setup, "(2, 'github:owner/repo#8', 'priory/2', 'main')");

    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[0] == "2" && row[3] == "check" && row[4] == "running")
    });
    let met: String = rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row(
            "SELECT met_as FROM holds JOIN overlap_holds ON overlap_holds.hold = holds.id
             WHERE holds.task = 2",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        met,
        "task 2 has its own open pull request github:owner/repo#8"
    );
}

/// A task request keyed `key`, as `priory request` publishes it.
fn requested_as(key: &str) -> Message {
    let mut request = requested(43);
    request.data["key"] = json!(key);
    request.subject(key)
}

/// Task 1's branch is pushed and is the head of the open pull request 7.
fn opened_pull_request(setup: &Setup) {
    setup.push_to(1, "priory/1");
    records_pull_requests(setup, "(1, 'github:owner/repo#7', 'priory/1', 'main')");
}

/// Moves task 2's branch to the pull request's head.
fn checks_out_the_pull_request(setup: &Setup) {
    setup.git(
        &setup.worktree(2),
        &["reset", "-q", "--hard", "origin/priory/1"],
    );
}

#[test]
fn a_task_that_pushed_to_the_open_pull_request_it_overlaps_is_not_held_on_it() {
    let setup = overlapping_as(
        "overlap-pushed",
        &requested_as("cli:fix-435"),
        "name = \"demo\"",
        opened_pull_request,
        |setup| {
            checks_out_the_pull_request(setup);
            setup.commit(2, "fix.txt");
            setup.push_to(2, "priory/1");
            // Task 1 pushes on top, so the pull request is ahead of task 2.
            setup.commit(2, "more.txt");
            setup.push_to(2, "priory/1");
            setup.git(&setup.worktree(2), &["reset", "-q", "--hard", "HEAD~1"]);
        },
    );

    assert_runs_its_check(&setup);
}

#[test]
fn a_task_built_on_the_open_pull_request_it_overlaps_is_not_held_on_it_before_it_pushes() {
    let setup = overlapping_as(
        "overlap-built-on",
        &requested_as("cli:fix-435"),
        "name = \"demo\"",
        opened_pull_request,
        |setup| {
            checks_out_the_pull_request(setup);
            setup.commit(2, "fix.txt");
        },
    );

    assert_runs_its_check(&setup);
}

#[test]
fn a_task_whose_cli_key_names_the_open_pull_request_it_overlaps_is_not_held_on_it() {
    let setup = overlapping_as(
        "overlap-cli-key",
        &requested_as("cli:github:owner/repo#7"),
        "name = \"demo\"",
        opened_pull_request,
        |setup| {
            setup.commit(2, "shared.txt");
        },
    );

    assert_runs_its_check(&setup);
}

/// Task 2 is held on pull request 7, which its branch diverged from.
fn held_on_the_pull_request(name: &str) -> Setup {
    let setup = overlapping_as(
        name,
        &requested_as("cli:fix-435"),
        "name = \"demo\"",
        opened_pull_request,
        |setup| {
            setup.commit(2, "shared.txt");
            setup.commit(2, "fix.txt");
        },
    );
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] == "held")
    });
    setup
}

#[test]
fn a_restart_keeps_a_task_held_on_another_tasks_pull_request() {
    let mut setup = held_on_the_pull_request("overlap-restart-held");
    setup.crash();

    setup.start();
    // A request the restarted daemon routes proves that its start is over.
    setup.publish(&requested(44));
    setup.until("tasks", |rows| rows.iter().any(|row| row[0] == "3"));

    assert_eq!(state_of(&setup, "2").0, "held");
}

#[test]
fn a_restart_keeps_a_persons_hold_whatever_its_reason_says() {
    let mut setup = queued_without_room("overlap-person-hold");
    setup.publish(&requested(43));
    setup.publish(&requested(44));
    setup.until("tasks", |rows| rows.len() == 3);
    let own = "(1, 'github:owner/repo#7', 'priory/1', 'main'),
               (2, 'github:owner/repo#7', 'priory/1', 'main')";
    records_pull_requests(&setup, own);
    for (task, reason) in [
        ("2", "overlaps task 1 on shared.txt"),
        ("3", "overlaps task 999 elsewhere"),
    ] {
        person(&setup, "hold", &[task, "--reason", reason, "--after", "1"]);
    }
    setup.crash();

    setup.start();
    setup.publish(&requested(45));
    setup.until("tasks", |rows| rows.len() == 4);

    assert_eq!(state_of(&setup, "2").0, "held");
    assert_eq!(state_of(&setup, "3").0, "held");
}

/// Records the open pull requests `rows`.
fn records_pull_requests(setup: &Setup, rows: &str) {
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute_batch(&format!(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO pull_requests (task, resource, branch, base) VALUES {rows};"
        ))
        .unwrap();
}

/// Adds the done task 0, which changed `shared.txt` too and has the open pull request 6.
fn earlier_pull_request(setup: &Setup) {
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, branch, worktree, files)
             SELECT 0, 'cli:earlier', workflow, step, 'done', trigger, source, 'priory/0',
               substr(worktree, 1, length(worktree) - 1) || '0', '[\"shared.txt\"]'
             FROM tasks WHERE id = 1",
            [],
        )
        .unwrap();
    records_pull_requests(setup, "(0, 'github:owner/repo#6', 'priory/0', 'main')");
}

#[test]
fn a_fix_task_is_not_held_on_earlier_tasks_either() {
    let setup = overlapping_as(
        "overlap-fix-earlier",
        &requested_as("cli:fix-435"),
        "name = \"demo\"",
        |setup| {
            opened_pull_request(setup);
            earlier_pull_request(setup);
        },
        |setup| {
            checks_out_the_pull_request(setup);
            setup.commit(2, "fix.txt");
        },
    );

    assert_runs_its_check(&setup);
}

#[test]
fn two_fix_tasks_are_not_held_on_each_others_pull_requests() {
    let setup = overlapping_as(
        "overlap-fix-both",
        &requested_as("cli:fix-7"),
        "name = \"demo\"",
        |setup| {
            opened_pull_request(setup);
            earlier_pull_request(setup);
        },
        |setup| {
            checks_out_the_pull_request(setup);
            setup.commit(2, "fix.txt");
        },
    );
    assert_runs_its_check(&setup);
    setup.until("outbox", |rows| {
        rows.iter().any(|row| {
            row[2] == "4" && row[3] == "confirmed" && row[4].starts_with("Your last turn ended")
        })
    });

    setup.publish(&requested_as("cli:fix-6"));
    setup.until("tasks", |rows| with(rows, 4, "running") == 3);
    setup.commit(3, "shared.txt");
    setup.commit(3, "fix-6.txt");
    setup.push_to(3, "priory/0");
    setup.calls(&[passed_with_evidence()]);

    setup.until("tasks", |rows| {
        rows.iter().any(|row| {
            row[0] == "3" && (row[4] == "held" || row[3] == "check" && row[4] == "running")
        })
    });
    assert_eq!(state_of(&setup, "3").0, "running");
}

#[test]
fn a_task_with_its_own_open_pull_request_is_not_held_on_an_earlier_one() {
    let setup = own_pull_request(
        "overlap-own-red",
        "(1, 'github:owner/repo#7', 'priory/1', 'main'), (2, 'github:owner/repo#8', 'priory/2', 'main')",
    );

    assert_runs_its_check(&setup);
}

#[test]
fn a_task_built_on_the_newer_pull_request_of_a_stack_is_not_held_on_the_older() {
    let setup = overlapping_as(
        "overlap-stack",
        &requested_as("cli:fix-435"),
        "name = \"demo\"",
        |setup| {
            records_pull_requests(setup, "(1, 'github:owner/repo#5', 'priory/1-a', 'main')");
            opened_pull_request(setup);
            let tree = ["-c", "user.name=t", "-c", "user.email=t@t", "commit-tree"];
            let rewritten = [
                &tree[..],
                &["HEAD^{tree}", "-p", "HEAD~1", "-m", "rewritten"],
            ];
            let commit = setup.git(&setup.worktree(1), &rewritten.concat());
            let refspec = format!("{}:refs/heads/priory/1-a", commit.trim());
            setup.git(&setup.worktree(1), &["push", "-q", "origin", &refspec]);
        },
        |setup| {
            checks_out_the_pull_request(setup);
            setup.commit(2, "fix.txt");
        },
    );

    assert_runs_its_check(&setup);
}

#[test]
fn new_work_is_held_beside_an_open_pull_request_whose_branch_is_in_the_trunk() {
    let setup = overlapping_as(
        "overlap-new-work",
        &requested_as("cli:new-work"),
        "name = \"demo\"",
        |setup| {
            earlier_pull_request(setup);
            let trunk = "origin/HEAD:refs/heads/priory/0";
            setup.git(&setup.worktree(1), &["push", "-q", "origin", trunk]);
        },
        |setup| {
            setup.commit(2, "shared.txt");
            setup.commit(2, "new.txt");
        },
    );
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] != "ready")
    });

    assert_eq!(state_of(&setup, "2").0, "held");
}

#[test]
fn a_stacked_entry_is_held_on_a_task_it_is_not_stacked_on() {
    let setup = overlapping_as(
        "overlap-stacked-entry",
        &requested_as("cli:stacked"),
        "name = \"demo\"",
        |setup| {
            opened_pull_request(setup);
            earlier_pull_request(setup);
        },
        |setup| {
            rusqlite::Connection::open(setup.dir.join("priory.db"))
                .unwrap()
                .execute("UPDATE tasks SET base_task = 1 WHERE id = 2", [])
                .unwrap();
            checks_out_the_pull_request(setup);
            setup.commit(2, "new.txt");
        },
    );
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[4] != "ready")
    });

    let (state, reason) = state_of(&setup, "2");

    assert_eq!(state, "held");
    assert!(
        reason.starts_with("held: overlaps task 0 on shared.txt"),
        "{reason}"
    );
}
