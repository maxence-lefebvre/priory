use super::*;

#[test]
fn an_approved_open_pr_pushes_the_branch_opens_a_pull_request_and_the_task_owns_it() {
    let setup = asked_to_open("open-pr", OPEN_PR);
    let commit = setup.commit(1, "widget.txt");

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(
        actions[0][1..],
        [
            "1",
            "open-pr",
            "open-pr",
            "opened",
            "github:owner/repo#7",
            &commit,
            "-",
            "-",
            "-"
        ]
    );
    assert_eq!(setup.pushed("priory/1"), commit);
    let created = setup.gh().pop().unwrap();
    let wanted: Vec<String> = [
        "pr",
        "create",
        "-R",
        "owner/repo",
        "--base",
        "main",
        "--head",
        "priory/1",
        "--title",
        "Add the widget",
        "--body",
        "Add the widget\nIt draws a box.\n\ncargo test passed",
    ]
    .map(str::to_owned)
    .into();
    assert_eq!(created, wanted);
    let waits = setup.rows("waits");
    assert_eq!(waits[0][3..5], ["checks", "github:owner/repo#7"]);
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["implement", "asleep"]);
}

#[test]
fn a_failing_open_pr_follows_next_failed_with_the_error() {
    let setup = asked_to_open("open-pr-fails", OPEN_PR);
    setup.hold("gh-fail");

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][4..7], ["failed", "-", "-"]);
    assert!(
        actions[0][7].ends_with("pull request create failed: GraphQL: denied"),
        "{actions:?}"
    );
    assert_eq!(setup.rows("tasks")[0][4], "dropped");
}

#[test]
fn a_gh_call_past_the_command_timeout_is_killed_and_its_action_fails() {
    let mut setup = Setup::with_workflow("open-pr-hangs", OPEN_PR);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\ncommand_timeout = \"5s\"\n",
    )
    .unwrap();
    setup.cloned();
    setup.calls(&[passed_with_evidence()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    setup.gone("priory-1");
    setup.hold("gh-hang");

    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let actions = setup.until("actions", |rows| rows.len() == 1);
    assert_eq!(actions[0][4], "failed");
    assert!(actions[0][7].ends_with("timed out after 5s"), "{actions:?}");
}

#[test]
fn a_run_step_whose_last_line_names_an_outcome_routes_there() {
    let (setup, actions) = ran(
        "run-found",
        "echo checking; echo \"task $PRIORY_TASK\" >&2; echo found",
        "",
    );

    assert_eq!(actions[0][1..5], ["1", "poll", "run", "found"]);
    assert_eq!(actions[0][8..], ["checking\\nfound", "task 1"]);
    assert_eq!(setup.rows("tasks")[0][4], "done");
}

#[test]
fn a_run_step_routes_ok_on_exit_0_and_failed_on_another_exit() {
    let (_quiet, quiet) = ran("run-ok", "echo nothing new", "");
    let (setup, broken) = ran("run-failed", "echo found; exit 3", "");

    assert_eq!(quiet[0][4..8], ["ok", "-", "-", "-"]);
    // A named last line routes even on a failing exit, which the error keeps.
    assert_eq!(broken[0][4..9], ["found", "-", "-", "exit 3", "found"]);
    let (_crashed, crashed) = ran("run-crashed", "echo oops >&2; exit 1", "");
    assert_eq!(
        crashed[0][4..10],
        ["failed", "-", "-", "exit 1", "", "oops"]
    );
    assert_eq!(setup.rows("tasks")[0][4], "done");
}

#[test]
fn a_run_step_past_its_timeout_is_killed_with_its_children_and_fails() {
    let (setup, actions) = ran(
        "run-timeout",
        "sleep 60 & echo $! > child; echo found; wait",
        "timeout = \"1s\"",
    );

    assert_eq!(actions[0][4], "failed");
    assert_eq!(actions[0][7], "timed out after 1s");
    let child = fs::read_to_string(setup.dir.join("factory/child")).unwrap();
    assert!(!alive(child.trim()), "the backgrounded sleep still runs");
    assert_eq!(setup.rows("tasks")[0][4], "dropped");
}

#[test]
fn a_restart_while_a_run_step_runs_kills_it_and_fails_it_without_running_it_again() {
    let mut setup = Setup::with_workflow(
        "run-restart",
        &run_step(
            "echo started >> starts; echo $$ > pid; sleep 60; echo found",
            "",
        ),
    );
    setup.publish(&requested(42));
    setup.start();
    setup.written("factory/pid");
    let pid = fs::read_to_string(setup.dir.join("factory/pid")).unwrap();

    setup.crash();
    setup.start();

    let actions = setup.until("actions", |rows| rows[0][4] != "running");
    assert_eq!(actions.len(), 1);
    assert_eq!(
        actions[0][4..8],
        ["failed", "-", "-", "interrupted by a daemon restart"]
    );
    assert!(!alive(pid.trim()), "the interrupted command still runs");
    let starts = fs::read_to_string(setup.dir.join("factory/starts")).unwrap();
    assert_eq!(starts, "started\n");
    assert_eq!(setup.rows("tasks")[0][4], "dropped");
}

#[test]
fn an_outcome_named_running_is_an_ended_action_a_restart_leaves_alone() {
    let mut setup = Setup::with_workflow("run-named-running", &run_step("echo running", ""));
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let actions = setup.rows("actions");

    setup.crash();
    setup.start();
    // A second task's action ends after the restarted daemon reaped its predecessor's commands.
    setup.publish(&requested(43));
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "done");

    assert_eq!(actions[0][4], "running");
    assert_eq!(setup.rows("actions")[0], actions[0]);
}

#[test]
fn a_tmux_load_buffer_past_the_command_timeout_is_killed_and_logged() {
    let mut setup = Setup::new("load-buffer-hangs");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\ncommand_timeout = \"5s\"\n",
    )
    .unwrap();
    setup.cloned();
    // Long enough that the commands before load-buffer finish under load instead of timing out.
    setup.hold("tmux-hang");
    setup.publish(&requested(42));

    setup.start();

    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
        if log.contains("load-buffer") && log.contains("timed out after 5s") {
            break;
        }
        assert!(Instant::now() < deadline, "daemon log: {log}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_git_fetch_that_hangs_is_cut_off_at_30_seconds_and_its_task_waits() {
    let mut setup = Setup::new("fetch-hangs");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\ncommand_timeout = \"20m\"\n",
    )
    .unwrap();
    setup.hold("git-hang");
    setup.publish(&requested(42));
    let started = Instant::now();

    setup.start();

    let reason = "waits to fetch owner/repo: timed out after 30s";
    let deadline = started + Duration::from_secs(60);
    loop {
        let tasks = setup.rows("tasks");
        if tasks.first().is_some_and(|row| row[7] == reason) {
            assert_eq!(tasks[0][4], "queued", "{tasks:?}");
            break;
        }
        assert!(Instant::now() < deadline, "{tasks:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
    let fetches = || {
        let log = fs::read_to_string(setup.dir.join("fake/git-fetches")).unwrap_or_default();
        log.lines().count()
    };
    let tried = fetches();
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(fetches(), tried, "no tick fetches again at once");
}

#[test]
fn a_systemctl_that_hangs_is_cut_off_at_30_seconds() {
    let mut setup = Setup::new("systemctl-hangs");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\ncommand_timeout = \"20m\"\n",
    )
    .unwrap();
    setup.hold("systemctl-hang");

    setup.start();

    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
        if log.contains("systemctl") && log.contains("timed out after 30s") {
            break;
        }
        assert!(Instant::now() < deadline, "daemon log: {log}");
        std::thread::sleep(Duration::from_millis(100));
    }
}
