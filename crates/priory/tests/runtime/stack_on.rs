use super::*;

/// Requests a task keyed `key` on the `OPEN_PR` workflow, with `extra` flags.
fn request(setup: &Setup, key: &str, extra: &[&str]) {
    let factory = setup.dir.join("factory");
    let args = [
        &[
            "request",
            factory.to_str().unwrap(),
            "--workflow",
            "implement",
            "--key",
            key,
            "--repo",
            "owner/repo",
        ][..],
        extra,
        &[key],
    ]
    .concat();
    let requested = setup.priory(&args);
    assert!(requested.status.success(), "{requested:?}");
}

/// Waits for task `task`'s approve-pr ask, commits `file` on its branch and opens its pull request.
fn opens(setup: &Setup, task: i64, file: &str) {
    let asks = setup.until("asks", |rows| {
        rows.iter().any(|row| row[1] == task.to_string())
    });
    let ask = asks.iter().find(|row| row[1] == task.to_string()).unwrap();
    setup.gone(&format!("priory-{task}"));
    setup.commit(task, file);
    person(setup, "answer", &[&ask[0], "open", "--revision", "1"]);
}

#[test]
fn a_chain_requested_by_key_with_stack_on_builds_one_stack_of_pull_requests_with_no_overlap_hold() {
    let mut setup = Setup::with_workflow("stack-on-chain", OPEN_PR);
    request(&setup, "one", &[]);
    request(&setup, "two", &["--stack-on", "cli:one"]);
    request(&setup, "three", &["--stack-on", "cli:two"]);
    setup.calls(&[
        passed_with_evidence(),
        passed_with_evidence(),
        passed_with_evidence(),
    ]);
    setup.start();
    setup.until("tasks", |rows| rows.len() == 3);
    assert_eq!(
        held_as(&setup, "2"),
        [
            "held".to_owned(),
            "held: stacks on cli:one, until task 1 waits on its pull request".to_owned()
        ]
    );

    opens(&setup, 1, "one.txt");
    opens(&setup, 2, "two.txt");
    opens(&setup, 3, "three.txt");
    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[0] == "3" && ["asleep", "done"].contains(&row[4].as_str()))
    });

    let worktree = |task: i64| setup.dir.join(format!("home/worktrees/owner/repo/{task}"));
    assert!(worktree(2).join("one.txt").exists());
    assert!(worktree(3).join("two.txt").exists());
    let created: Vec<[String; 2]> = setup
        .gh()
        .into_iter()
        .filter(|call| call[..2] == ["pr", "create"])
        .map(|call| [call[5].clone(), call[7].clone()])
        .collect();
    assert_eq!(
        created,
        [
            ["main", "priory/1"],
            ["priory/1", "priory/2"],
            ["priory/2", "priory/3"]
        ]
        .map(|call| call.map(str::to_owned))
    );
    let typed = setup.typed();
    assert!(
        typed.iter().any(|text| text.starts_with(
            "You start from task 2's branch priory/2, whose pull request github:owner/repo#"
        )),
        "{typed:?}"
    );
    let overlap_holds: i64 = rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row("SELECT count(*) FROM overlap_holds", [], |row| row.get(0))
        .unwrap();
    assert_eq!(overlap_holds, 0);
}

#[test]
fn a_stack_on_a_key_no_task_has_holds_the_task_for_a_person_with_the_reason() {
    let mut setup = Setup::with_workflow("stack-on-unknown", OPEN_PR);
    request(&setup, "lonely", &["--stack-on", "cli:nowhere"]);
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);

    let [state, reason] = held_as(&setup, "1");

    assert_eq!(state, "held");
    assert_eq!(
        reason,
        "held: stacks on cli:nowhere, until a person releases it, since its condition failed: \
         stack_on must name another task: no task of this runner has key cli:nowhere"
    );
}
