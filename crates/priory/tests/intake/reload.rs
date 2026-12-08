use super::*;

/// A `priory intake` that polls until the test drops it, with its stderr in the file `stderr`.
struct Running(Child);

impl Running {
    /// Starts the intake and waits for the end of its first poll, when it records GitHub's health.
    fn start(setup: &Setup, envs: &[(&str, &str)]) -> Running {
        let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
        db.execute("DELETE FROM intake_sources", []).unwrap();
        let mut command = setup.command();
        command.envs(envs.iter().copied());
        let args: Vec<_> = command
            .get_args()
            .filter(|arg| *arg != "--once")
            .map(ToOwned::to_owned)
            .collect();
        let mut intake = harness::priory();
        intake.args(args);
        for (key, value) in command.get_envs() {
            if let Some(value) = value {
                intake.env(key, value);
            }
        }
        let child = intake
            .stdout(Stdio::null())
            .stderr(fs::File::create(setup.dir.join("stderr")).unwrap())
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let running = Running(child);
        within(20, "the first poll", || {
            db.query_row(
                "SELECT count(*) FROM intake_sources WHERE source = 'github'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
                == 1
        });
        running
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Polls `done` until it holds, for at most `seconds`.
fn within(seconds: u64, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_trigger_edit_is_followed_without_a_restart() {
    let setup = Setup::baseline("trigger-edit");
    let _intake = Running::start(&setup, &[]);
    // The running intake polls GitHub again only after 60 seconds; the restarted one polls first.
    setup.answer(&[(
        EVENTS_PATH,
        json!([labeled(101, 42, "go"), labeled(100, 41, "bug")]),
    )]);

    write(
        &setup.dir.join("factory/triggers/agent-label.toml"),
        &TRIGGER.replace("label = \"agent\"", "label = \"go\""),
    );
    within(20, "the reload", || {
        stderr(&setup).contains("priory intake: reloaded the factory")
    });

    within(20, "the task request", || !requested(&setup).is_empty());
    assert_eq!(requested(&setup), ["agent-label"]);
}

#[test]
fn an_invalid_trigger_edit_keeps_the_old_trigger_and_reports_once() {
    let setup = Setup::baseline("trigger-edit-invalid");
    let _intake = Running::start(&setup, &[]);

    write(
        &setup.dir.join("factory/triggers/agent-label.toml"),
        &TRIGGER.replace("workflow = \"implement\"", "workflow = \"missing\""),
    );
    within(20, "the refusal", || {
        stderr(&setup).contains("priory intake: kept the last good factory")
    });
    setup.answer(&[(
        EVENTS_PATH,
        json!([labeled(101, 42, "agent"), labeled(100, 41, "bug")]),
    )]);

    // The intake polls GitHub every 60 seconds.
    within(90, "the next poll's task request", || {
        !requested(&setup).is_empty()
    });
    assert_eq!(requested(&setup), ["agent-label"]);
    let stderr = stderr(&setup);
    let problems: Vec<&str> = stderr
        .lines()
        .filter(|line| line.contains("agent-label.toml"))
        .collect();
    assert_eq!(problems.len(), 1, "{stderr}");
    assert!(problems[0].contains("missing"), "{stderr}");
    assert_eq!(
        stderr.matches("kept the last good factory").count(),
        1,
        "{stderr}"
    );
    assert!(!stderr.contains("reloaded the factory"), "{stderr}");
}

impl Setup {
    /// Makes the fake `curl` answer Slack's `auth.test` with `invalid_auth`, as during an outage.
    fn fail_slack_auth(&self) {
        write(
            &self.dir.join("slack-auth.json"),
            &json!({ "ok": false, "error": "invalid_auth" }).to_string(),
        );
    }
}

#[test]
fn a_failing_slack_auth_still_lets_github_request_a_task() {
    let setup = Setup::baseline("slack-auth-down");
    write(
        &setup.dir.join("factory/triggers/deploys.toml"),
        SLACK_TRIGGER,
    );
    setup.answer_slack(&[]);
    setup.fail_slack_auth();
    setup.answer(&[(
        EVENTS_PATH,
        json!([labeled(101, 42, "agent"), labeled(100, 41, "bug")]),
    )]);

    let output = setup.slack_intake();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("invalid_auth"), "{stderr}");
    assert_eq!(requested(&setup), ["agent-label"]);
}

#[test]
fn a_trigger_edit_during_a_slack_outage_keeps_github_polling() {
    let setup = Setup::baseline("trigger-edit-slack-down");
    write(
        &setup.dir.join("factory/triggers/deploys.toml"),
        SLACK_TRIGGER,
    );
    setup.answer_slack(&[]);
    let _intake = Running::start(&setup, &[("SLACK_BOT_TOKEN", "xoxb-secret-test-token")]);
    setup.fail_slack_auth();
    setup.answer(&[(
        EVENTS_PATH,
        json!([labeled(101, 42, "go"), labeled(100, 41, "bug")]),
    )]);

    write(
        &setup.dir.join("factory/triggers/agent-label.toml"),
        &TRIGGER.replace("label = \"agent\"", "label = \"go\""),
    );
    within(20, "the reload", || {
        stderr(&setup).contains("priory intake: reloaded the factory")
    });

    within(20, "the task request", || !requested(&setup).is_empty());
    assert_eq!(requested(&setup), ["agent-label"]);
    within(20, "the Slack poll's failure", || {
        stderr(&setup).contains("invalid_auth")
    });
}
