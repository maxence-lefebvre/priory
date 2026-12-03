use super::*;

#[test]
fn a_setup_runs_in_a_new_worktree_before_its_agent_starts() {
    let mut setup = Setup::new("recipe-setup");
    setup.recipes(
        r#"setup = { shell = "echo $PRIORY_TASK $PWD > $FAKE_DIR/set-up; while [ -e $FAKE_DIR/hold-setup ]; do sleep 0.05; done" }"#,
    );
    setup.hold("hold-setup");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();

    setup.written("fake/set-up");
    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[7] == "runs its setup")
    });
    assert_eq!(tasks[0][4], "queued");
    assert_eq!(setup.rows("runs"), Vec::<Vec<String>>::new());

    setup.release("hold-setup");

    let tasks = setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(tasks[0][7], "-");
    assert_eq!(
        setup.faked("set-up"),
        format!("1 {}\n", setup.worktree(1).display())
    );
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn a_failed_setup_blocks_the_task_with_its_redacted_tail_and_a_resume_runs_it_again() {
    let mut setup = Setup::new("recipe-setup-failed");
    setup.recipes(
        r#"setup = { shell = "[ -e $FAKE_DIR/fixed ] && exit 0; echo installing; echo token ghp_aaaaaaaaaaaaaaaaaaaaaaaa; echo 'npm ERR! missing script: build' >&2; exit 3" }"#,
    );
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });

    assert_eq!(
        tasks[0][7],
        "setup failed: exit 3. Its output ended with: installing | token [redacted] | npm ERR! missing script: build"
    );
    assert_eq!(setup.rows("runs"), Vec::<Vec<String>>::new());
    let desk: Vec<_> = setup
        .rows("desk")
        .into_iter()
        .filter(|row| row[1] == "blocked")
        .map(|row| row[5].clone())
        .collect();
    assert_eq!(desk, [tasks[0][7].clone()]);

    fs::write(setup.dir.join("fake/fixed"), "").unwrap();
    let resumed = setup.priory(&["resume", "1"]);

    assert!(resumed.status.success(), "{resumed:?}");
    setup.until("tasks", |rows| rows[0][4] == "done");
    assert!(setup.typed()[0].starts_with("Implement the issue."));
}

#[test]
fn a_setup_a_stopped_daemon_left_running_blocks_its_task() {
    let mut setup = Setup::new("recipe-setup-restart");
    setup.recipes(
        r#"setup = { shell = "touch $FAKE_DIR/set-up; while [ -e $FAKE_DIR/hold-setup ]; do sleep 0.05; done" }"#,
    );
    setup.hold("hold-setup");
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[7] == "runs its setup")
    });

    setup.crash();
    setup.start();

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(tasks[0][7], "setup failed: interrupted by a daemon restart");
    assert_eq!(setup.rows("runs"), Vec::<Vec<String>>::new());
}

#[test]
fn a_teardown_runs_in_the_worktree_before_the_sweep_removes_it() {
    let mut setup = Setup::ended("recipe-teardown", 1);
    let torn = setup.dir.join("fake/torn");
    setup.recipes(&format!(
        r#"teardown = {{ argv = ["cp", "README.md", "{}"] }}"#,
        torn.display()
    ));

    setup.swept();

    assert_eq!(fs::read_to_string(torn).unwrap(), "demo\n");
}

#[test]
fn a_failed_teardown_keeps_the_worktree_and_the_desk_says_why() {
    let mut setup = Setup::ended("recipe-teardown-failed", 1);
    setup.recipes(r#"teardown = { shell = "echo cannot stop the database; exit 1" }"#);
    setup.work_on(1);
    setup.push(1);
    setup.merge(1);

    setup.start();

    let deadline = Instant::now() + Duration::from_secs(60);
    let wanted = "teardown failed: exit 1. Its output ended with: cannot stop the database";
    while setup.stays(1).as_deref() != Some(wanted) {
        assert!(
            Instant::now() < deadline,
            "the desk says {:?}\ndaemon: {}",
            setup.stays(1),
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(setup.worktree(1).is_dir());
}

#[test]
fn a_retiring_task_tears_down_first_and_resumes_when_it_resurrects_without_a_new_setup() {
    let mut setup = Setup::new("recipe-retire");
    setup.recipes(concat!(
        r#"setup = { shell = "echo $PRIORY_TASK >> $FAKE_DIR/set-up" }"#,
        "\n",
        r#"resume = { shell = "echo $PRIORY_TASK $PWD >> $FAKE_DIR/resumed" }"#,
        "\n",
        r#"teardown = { shell = "echo $PRIORY_TASK >> $FAKE_DIR/torn" }"#,
    ));
    setup.calls(&[wait(on_pull_7("pull_request")), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    setup.gone("priory-1");
    setup.commit(1, "widget.txt");
    setup.disk(10);
    setup.publish(&requested(43));

    setup.removed(1);

    assert_eq!(setup.faked("torn"), "1\n");
    assert_eq!(setup.faked("resumed"), "");
    setup.disk(100);
    setup.until("tasks", |rows| rows[1][4] == "done");
    setup.publish(&closed());
    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[2] == "3" && row[3] == "confirmed")
    });
    assert_eq!(
        setup.faked("resumed"),
        format!("1 {}\n", setup.worktree(1).display())
    );
    assert_eq!(setup.faked("set-up"), "1\n2\n");
}

#[test]
fn a_done_task_whose_worktree_the_sweep_removed_gets_it_back_and_resumes_when_feedback_reopens_it()
{
    let mut setup = Setup::new("recipe-reopen-retired");
    setup.recipes(concat!(
        r#"setup = { shell = "echo $PRIORY_TASK >> $FAKE_DIR/set-up" }"#,
        "\n",
        r#"resume = { shell = "echo $PRIORY_TASK $PWD >> $FAKE_DIR/resumed" }"#,
    ));
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.gone("priory-1");
    setup.publish(&check(1, 0));
    setup.until("tasks", |rows| rows[0][4] == "done");
    setup.work_on(1);
    setup.push(1);
    setup.crash();
    setup.start();
    setup.removed(1);
    assert!(setup.branches().contains("priory/1"));
    // The comment comes after the task was done, to the second.
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&commented());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.faked("resumed").is_empty() {
        assert!(Instant::now() < deadline, "the resume recipe never ran");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        setup.faked("resumed"),
        format!("1 {}\n", setup.worktree(1).display())
    );
    assert_eq!(setup.faked("set-up"), "1\n");
}

#[test]
fn a_task_that_waited_on_a_linear_issue_is_done_on_its_result_without_a_pull_request() {
    let mut setup = Setup::new("linear-done");
    setup.calls(&[
        wait(json!({ "type": "linear_comment", "issue": "ENG-7" })),
        {
            let mut passed = result("passed");
            passed["arguments"]["feedback"] =
                json!({ "https://linear.app/acme/issue/ENG-7": "nothing-to-do" });
            passed
        },
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });

    setup.publish(&linear_event(
        "linear.comment.created",
        "ENG-7",
        json!({ "body": "Go ahead." }),
    ));

    setup.until("tasks", |rows| rows[0][4] == "done");
}

#[test]
fn an_agents_own_linear_comment_or_slack_reply_before_its_wait_neither_fires_it_nor_withdraws_its_ask()
 {
    let linear = || {
        linear_event(
            "linear.comment.created",
            "ENG-7",
            json!({ "body": "Which database?" }),
        )
    };
    let slack = || replied(THREAD, "1763500001.000001", herdr_bus::Timestamp::now());
    let cases: [(&str, serde_json::Value, &dyn Fn() -> Message); 2] = [
        (
            "linear-own",
            json!({ "type": "linear_comment", "issue": "ENG-7" }),
            &linear,
        ),
        (
            "slack-own",
            json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
            &slack,
        ),
    ];
    for (name, on, own) in cases {
        let mut setup = Setup::new(name);
        setup.calls(&[json!([ask(), wait(on)])]);
        setup.hold("hold-call");
        setup.publish(&requested(42));
        setup.start();
        setup.written("fake/submitted");
        setup.until("outbox", |rows| with(rows, 3, "confirmed") == 1);
        // The agent posts its question in its turn, after its prompt and before its wait.
        setup.publish(&own());
        setup.until("inbox", |rows| rows.len() == 2);
        std::thread::sleep(Duration::from_millis(1100));

        setup.release("hold-call");

        setup.until("runs", |rows| {
            rows.first().is_some_and(|row| row[7] == "asleep")
        });
        stays_asleep(&setup);
        let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);
        assert!(answered.status.success(), "{name}: {answered:?}");
        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        assert!(
            setup.typed()[1].starts_with("Answer to ask 1 (revision 1): sqlite\n"),
            "{name}: {:?}",
            setup.typed()
        );
    }
}
