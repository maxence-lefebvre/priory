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
