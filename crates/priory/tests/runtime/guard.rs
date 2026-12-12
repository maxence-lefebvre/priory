use super::*;

#[test]
fn a_merge_in_a_step_no_person_approved_is_denied_however_it_is_wrapped() {
    let mut setup = Setup::new("guard-merge");
    let merges = [
        "gh pr merge 12",
        "gh -R o/r pr merge 12",
        "bash -c 'gh pr merge 12'",
        "env X=1 gh pr merge 12",
    ];
    setup.calls(&[json!(merges.map(bash))]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(merges.len());
    for (command, reply) in merges.iter().zip(&replies) {
        let reason = guard_denied(reply).unwrap_or_else(|| panic!("{command}: {reply}"));
        assert!(reason.contains("gh-pr-merge"), "{reason}");
        assert!(reason.contains("ask tool"), "{reason}");
    }
}

#[test]
fn a_script_too_deeply_nested_for_the_guard_to_read_is_denied() {
    let mut setup = Setup::new("guard-deep");
    let deep = format!("{}echo hi{}", "echo $(".repeat(20), ")".repeat(20));
    setup.calls(&[json!([bash(&deep)])]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(1);
    let reason = guard_denied(&replies[0]).unwrap_or_else(|| panic!("{}", replies[0]));
    assert!(
        reason.contains("too deeply nested for the guard to read"),
        "{reason}"
    );
}

const MERGE: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "approve-merge", failed = "stop" }

[[steps]]
id = "approve-merge"
decides = "human"
effect = "none"
approves = ["merge"]
options = ["merge", "stop"]
next = { merge = "merge", stop = "stop" }

[[steps]]
id = "merge"
decides = "model"
agent = "implementer"
prompt = "Merge the pull request."
effect = "irreversible"
guard = { allow = ["gh-pr-merge"] }
next = { merged = "done", failed = "stop" }
"#;

#[test]
fn a_merge_in_the_step_a_person_approved_passes_however_it_is_wrapped() {
    let mut setup = Setup::with_workflow("guard-approved", MERGE);
    let merges = [
        "gh pr merge 12",
        "gh -R o/r pr merge 12",
        "bash -c 'gh pr merge 12'",
        "env X=1 gh pr merge 12",
    ];
    let mut calls: Vec<_> = merges.iter().map(|command| bash(command)).collect();
    calls.push(bash("gh pr comment 12 --body hi"));
    calls.push(bash("git commit -am fix && gh pr merge 12"));
    setup.calls(&[result("passed"), json!(calls)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    setup.commit(1, "widget.txt");

    let answered = setup.priory(&["answer", "1", "merge", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let replies = setup.replied(1 + calls.len());
    for (command, reply) in merges.iter().zip(&replies[1..]) {
        assert_eq!(guard_denied(reply), None, "{command}: {reply}");
        assert_eq!(
            reply["hookSpecificOutput"]["hookEventName"], "PermissionRequest",
            "{command}"
        );
    }
    let unlisted = &replies[calls.len() - 1];
    let reason = guard_denied(unlisted).unwrap_or_else(|| panic!("{unlisted}"));
    assert!(reason.contains("gh-pr-comment"), "{reason}");
    let last = &replies[calls.len()];
    let reason = guard_denied(last).unwrap_or_else(|| panic!("{last}"));
    assert!(reason.contains("a call of its own"), "{reason}");
}

#[test]
fn an_approved_merge_in_a_staged_task_is_recorded_and_never_runs() {
    let mut setup = Setup::with_workflow("guard-staged", MERGE);
    setup.staged();
    setup.calls(&[
        result("passed"),
        json!([bash("gh pr merge 12"), result("merged")]),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    setup.commit(1, "widget.txt");

    let answered = setup.priory(&["answer", "1", "merge", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let replies = setup.replied(3);
    let reason = guard_denied(&replies[1]).unwrap_or_else(|| panic!("{}", replies[1]));
    assert!(reason.contains("is a staged trial"), "{reason}");
    setup.until("tasks", |rows| rows[0][4] == "blocked");
    let types: Vec<_> = setup
        .trace()
        .into_iter()
        .filter_map(|event| event["type"].as_str().map(str::to_owned))
        .filter(|kind| kind.starts_with("factory.tool."))
        .collect();
    assert_eq!(types, ["factory.tool.staged"]);
}

#[test]
fn an_autonomous_step_that_names_no_guard_may_make_no_guarded_call() {
    let mut setup = Setup::with_workflow("guard-autonomous-none", &autonomous_build(""));
    let calls = [
        ("gh pr comment 12 --body hi", "gh-pr-comment"),
        ("gh pr merge 12", "gh-pr-merge"),
        ("git push origin main", "git-push-default"),
    ];
    setup.calls(&[json!(calls.map(|(command, _)| bash(command)))]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(calls.len());
    for ((command, guard), reply) in calls.iter().zip(&replies) {
        let reason = guard_denied(reply).unwrap_or_else(|| panic!("{command}: {reply}"));
        assert!(reason.contains(guard), "{reason}");
    }
}

#[test]
fn an_autonomous_step_may_make_the_calls_it_names_but_never_a_merge() {
    let mut setup = Setup::with_workflow(
        "guard-autonomous-named",
        &autonomous_build(r#"guard = { allow = ["gh-pr-comment", "gh-api-write", "mcp-write"] }"#),
    );
    let merges = [
        bash("gh pr merge 12"),
        bash("gh api -X PUT repos/o/r/pulls/12/merge"),
        json!({ "name": "mcp__github__merge_pull_request", "arguments": { "pullNumber": 12 } }),
    ];
    let mut calls = vec![bash("gh pr comment 12 --body hi")];
    calls.extend(merges.clone());
    setup.calls(&[json!(calls)]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(calls.len());
    assert_eq!(guard_denied(&replies[0]), None, "{}", replies[0]);
    for (call, reply) in merges.iter().zip(&replies[1..]) {
        let reason = guard_denied(reply).unwrap_or_else(|| panic!("{call}: {reply}"));
        assert!(reason.contains("gh-pr-merge"), "{reason}");
    }
}

#[test]
fn a_push_to_the_default_branch_or_a_force_push_is_denied_and_recorded_on_the_task() {
    let mut setup = Setup::new("guard-push");
    let calls = [
        ("git push origin main", Some("git-push-default")),
        ("git push --force", Some("git-push-force")),
        ("git push origin priory/1", None),
        ("gh pr view 12", None),
        (
            "gh pr create --title T --body \"$(cat <<'EOF'\nThen run:\ngit push origin main\nEOF\n)\"",
            None,
        ),
        // A known hole: a program named by a variable is not read.
        ("x=gh; $x pr merge 12", None),
    ];
    setup.calls(&[json!(calls.map(|(command, _)| bash(command)))]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(calls.len());
    for ((command, guard), reply) in calls.iter().zip(&replies) {
        let denied = guard_denied(reply);
        assert_eq!(denied.is_some(), guard.is_some(), "{command}: {reply}");
        if let (Some(reason), Some(guard)) = (denied, guard) {
            assert!(reason.contains(guard), "{reason}");
        }
    }
    let denials: Vec<_> = setup
        .trace()
        .into_iter()
        .filter(|event| event["type"] == "factory.tool.denied")
        .map(|event| event["data"].clone())
        .collect();
    assert_eq!(denials.len(), 2, "{denials:?}");
    assert_eq!(
        [
            &denials[0]["task"],
            &denials[0]["step"],
            &denials[0]["guard"],
            &denials[0]["call"]
        ],
        [
            &json!("1"),
            &json!("implement"),
            &json!("git-push-default"),
            &json!("git push origin main")
        ]
    );
}

#[test]
fn a_read_passes_the_tool_guard_with_no_daemon_to_ask() {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("guard-no-daemon");
    priory_runtime::runtime::remove_sealed(&home);
    fs::create_dir_all(&home).unwrap();

    let (printed, _) = guard_hook(&home, "gh pr view 12");

    assert_eq!(printed, "");
}

fn creates(task: u64, count: usize) -> Vec<serde_json::Value> {
    (1..=count)
        .map(|n| bash(&format!("linear issue create --title 'Error {task}.{n}'")))
        .collect()
}

#[test]
fn a_run_with_five_matches_files_three_under_max_per_run() {
    let mut setup = Setup::with_workflow(
        "guard-max-per-run",
        &autonomous_build("guard = { allow = [\"linear-write\"] }\nmax_per_run = 3"),
    );
    setup.calls(&[json!(creates(1, 5))]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(5);
    let denied: Vec<_> = replies.iter().map(guard_denied).collect();
    assert!(denied[..3].iter().all(Option::is_none), "{replies:?}");
    for reason in &denied[3..] {
        let reason = reason.unwrap_or_else(|| panic!("{replies:?}"));
        assert!(reason.contains("`max_per_run` of 3"), "{reason}");
    }
    let allowed = setup
        .trace()
        .into_iter()
        .filter(|event| event["type"] == "factory.tool.allowed")
        .count();
    assert_eq!(allowed, 3);
}

#[test]
fn a_days_runs_of_one_trigger_stop_at_max_per_day() {
    let mut setup = Setup::with_workflow(
        "guard-max-per-day",
        &autonomous_build("guard = { allow = [\"linear-write\"] }\nmax_per_day = 10"),
    );
    let passed =
        json!({ "name": "result", "arguments": { "outcome": "passed", "summary": "Filed" } });
    let turns: Vec<_> = (1..=5)
        .map(|task| {
            let mut calls = creates(task, if task == 5 { 1 } else { 3 });
            calls.push(passed.clone());
            json!(calls)
        })
        .collect();
    setup.calls(&turns);
    setup.start();

    let mut seen = 0;
    for task in 1..=4 {
        setup.publish(&requested(task));
        seen += 4;
        setup.replied(seen);
    }
    let other = Message::new(
        "factory.task.requested",
        json!({ "workflow": "implement", "key": "github:owner/repo#5", "band": null,
            "lane": null, "trigger": "other-trigger", "repo": "owner/repo", "source": "source" }),
    )
    .subject("github:owner/repo#5");
    setup.publish(&other);
    let replies = setup.replied(seen + 2);

    let calls: Vec<_> = replies[..seen]
        .iter()
        .enumerate()
        .filter(|(index, _)| index % 4 != 3)
        .map(|(_, reply)| guard_denied(reply))
        .collect();
    assert_eq!(calls.len(), 12, "{replies:?}");
    assert!(calls[..10].iter().all(Option::is_none), "{replies:?}");
    for reason in &calls[10..] {
        let reason = reason.unwrap_or_else(|| panic!("{replies:?}"));
        assert!(reason.contains("`max_per_day` of 10"), "{reason}");
    }
    assert_eq!(guard_denied(&replies[seen]), None, "{replies:?}");
}

#[test]
fn a_cap_counts_the_calls_the_workflows_allow_also_lets_through() {
    let workflow = format!(
        "guard = {{ allow = [\"linear-write\"] }}\n{}",
        autonomous_build("guard = { allow = [\"linear-write\"] }\nmax_per_run = 3")
    );
    let mut setup = Setup::with_workflow("guard-cap-overlap", &workflow);
    setup.calls(&[json!(creates(1, 5))]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(5);
    let denied: Vec<_> = replies.iter().map(guard_denied).collect();
    assert!(denied[..3].iter().all(Option::is_none), "{replies:?}");
    for reason in &denied[3..] {
        let reason = reason.unwrap_or_else(|| panic!("{replies:?}"));
        assert!(reason.contains("`max_per_run` of 3"), "{reason}");
    }
    let allowed = setup
        .trace()
        .into_iter()
        .filter(|event| event["type"] == "factory.tool.allowed")
        .count();
    assert_eq!(allowed, 3);
}

#[test]
fn an_uncapped_step_records_no_call_the_workflows_allow_lets_through() {
    let workflow = format!(
        "guard = {{ allow = [\"linear-write\"] }}\n{}",
        autonomous_build("guard = { allow = [\"linear-write\"] }")
    );
    let mut setup = Setup::with_workflow("guard-uncapped-overlap", &workflow);
    setup.calls(&[json!(creates(1, 2))]);
    setup.publish(&requested(42));

    setup.start();

    let replies = setup.replied(2);
    assert!(
        replies.iter().all(|reply| guard_denied(reply).is_none()),
        "{replies:?}"
    );
    let allowed = setup
        .trace()
        .into_iter()
        .filter(|event| event["type"] == "factory.tool.allowed")
        .count();
    assert_eq!(allowed, 0);
}

/// A daemon whose autonomous `build` step has `step`, and whose factory caps guards with `caps`.
fn with_guard_caps(name: &str, step: &str, caps: &str) -> Setup {
    let setup = Setup::with_workflow(name, &autonomous_build(step));
    fs::write(
        setup.dir.join("factory/factory.toml"),
        format!("name = \"demo\"\n\n[guard.caps]\n{caps}\n"),
    )
    .unwrap();
    setup
}

/// The reasons the guard gave for the calls it denied, `None` for each it let through.
fn decisions(setup: &mut Setup, calls: usize) -> Vec<Option<String>> {
    setup
        .replied(calls)
        .iter()
        .map(|reply| guard_denied(reply).map(str::to_owned))
        .collect()
}

#[test]
fn a_guard_cap_lets_its_calls_through_and_denies_the_one_past_it() {
    let mut setup = with_guard_caps(
        "guard-cap-run",
        "guard = { allow = [\"linear-write\"] }",
        "linear-write = { max_per_run = 2 }",
    );
    setup.calls(&[json!(creates(1, 3))]);
    setup.publish(&requested(42));

    setup.start();

    let decisions = decisions(&mut setup, 3);
    assert_eq!(decisions[..2], [None, None], "{decisions:?}");
    let reason = decisions[2]
        .as_deref()
        .unwrap_or_else(|| panic!("{decisions:?}"));
    assert!(
        reason.contains("calls of guard `linear-write` in this task, the guard's `[guard.caps]` `max_per_run` of 2"),
        "{reason}"
    );
    let allowed = setup
        .trace()
        .into_iter()
        .filter(|event| event["type"] == "factory.tool.allowed")
        .count();
    assert_eq!(allowed, 2);
}

#[test]
fn a_guard_cap_below_the_steps_cap_wins() {
    let mut setup = with_guard_caps(
        "guard-cap-lower",
        "guard = { allow = [\"linear-write\"] }\nmax_per_run = 3",
        "linear-write = { max_per_run = 1 }",
    );
    setup.calls(&[json!(creates(1, 2))]);
    setup.publish(&requested(42));

    setup.start();

    let decisions = decisions(&mut setup, 2);
    assert_eq!(decisions[0], None, "{decisions:?}");
    let reason = decisions[1]
        .as_deref()
        .unwrap_or_else(|| panic!("{decisions:?}"));
    assert!(
        reason.contains("`[guard.caps]` `max_per_run` of 1"),
        "{reason}"
    );
}

#[test]
fn a_step_cap_below_the_guards_cap_wins() {
    let mut setup = with_guard_caps(
        "guard-cap-higher",
        "guard = { allow = [\"linear-write\"] }\nmax_per_run = 1",
        "linear-write = { max_per_run = 5 }",
    );
    setup.calls(&[json!(creates(1, 2))]);
    setup.publish(&requested(42));

    setup.start();

    let decisions = decisions(&mut setup, 2);
    assert_eq!(decisions[0], None, "{decisions:?}");
    let reason = decisions[1]
        .as_deref()
        .unwrap_or_else(|| panic!("{decisions:?}"));
    assert!(
        reason.contains("guarded calls in this task, its `max_per_run` of 1"),
        "{reason}"
    );
    assert!(!reason.contains("[guard.caps]"), "{reason}");
}

#[test]
fn a_guard_cap_leaves_the_other_guards_of_its_step_alone() {
    let mut setup = with_guard_caps(
        "guard-cap-other",
        "guard = { allow = [\"linear-write\", \"slack-write\"] }",
        "slack-write = { max_per_run = 1 }",
    );
    let mut calls = creates(1, 3);
    calls.push(bash("slack chat send --text one"));
    calls.push(bash("slack chat send --text two"));
    setup.calls(&[json!(calls)]);
    setup.publish(&requested(42));

    setup.start();

    let decisions = decisions(&mut setup, 5);
    assert_eq!(decisions[..4], [None, None, None, None], "{decisions:?}");
    let reason = decisions[4]
        .as_deref()
        .unwrap_or_else(|| panic!("{decisions:?}"));
    assert!(reason.contains("guard `slack-write`"), "{reason}");
}
