//! A person's claim of a key: no task of it starts until the claim lapses or is released, a task
//! that started goes on, and every runner reads the claim (docs/daemon/runs.md#a-persons-claim).

use super::*;

const KEY: &str = "github:owner/repo#1";
const HELD: &str = "a person holds github:owner/repo#1 until ";

impl Setup {
    /// `priory claim` on this test's factory, with `args` after the key.
    fn claim(&self, args: &[&str]) -> Exit {
        let factory = self.dir.join("factory");
        let mut all = vec!["claim", factory.to_str().unwrap(), KEY, "--by", "a-person"];
        all.extend_from_slice(args);
        self.priory(&all)
    }

    fn release_claim(&self) -> Exit {
        let factory = self.dir.join("factory");
        self.priory(&["claim", "--release", factory.to_str().unwrap(), KEY])
    }

    /// Waits until `priory tasks` lists the claim of `KEY` as `claimed`, or no longer does.
    fn until_claimed(&self, claimed: bool) {
        self.until("tasks", |rows| {
            rows.iter().any(|row| row[1] == KEY && row[4] == "claimed") == claimed
        });
    }
}

fn reason(rows: &[Vec<String>]) -> Option<String> {
    rows.iter()
        .find(|row| row[0] == "1")
        .map(|row| row[7].clone())
}

#[test]
fn a_request_for_a_claimed_key_waits_and_starts_once_the_claim_is_released() {
    let mut setup = Setup::new("claim-release");
    setup.calls(&[result("passed")]);
    setup.start();
    listening(&setup);
    let claimed = setup.claim(&["--for", "2h"]);
    assert!(claimed.status.success(), "{claimed:?}");
    setup.until_claimed(true);
    let desk = setup.rows("desk");
    assert!(
        desk.iter().any(|item| item[2] == KEY
            && item[5]
                .starts_with("claimed by a-person: a person holds github:owner/repo#1 until ")),
        "{desk:?}"
    );

    setup.publish(&requested(1));

    let rows = setup.until("tasks", |rows| {
        reason(rows).is_some_and(|reason| reason.starts_with(HELD))
    });
    assert_eq!(with(&rows, 4, "queued"), 1, "{rows:?}");
    std::thread::sleep(Duration::from_secs(2));
    assert!(setup.own_tasks()[0][7].starts_with(HELD));

    let released = setup.release_claim();
    assert!(released.status.success(), "{released:?}");
    setup.until("tasks", |rows| with(rows, 4, "done") == 1);
    setup.until_claimed(false);
}

#[test]
fn a_claim_lapses_at_its_time_with_no_release() {
    let mut setup = Setup::new("claim-lapse");
    setup.calls(&[result("passed")]);
    setup.start();
    listening(&setup);
    assert!(setup.claim(&["--for", "4s"]).status.success());
    setup.until_claimed(true);
    setup.publish(&requested(1));
    setup.until("tasks", |rows| {
        reason(rows).is_some_and(|reason| reason.starts_with(HELD))
    });

    setup.until("tasks", |rows| with(rows, 4, "done") == 1);

    setup.until_claimed(false);
}

#[test]
fn a_claim_of_a_running_tasks_key_leaves_it_running_and_says_so() {
    let mut setup = Setup::new("claim-running");
    setup.hold("hold-call");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(1));
    setup.start();
    setup.until("tasks", |rows| with(rows, 4, "running") == 1);

    let claimed = setup.claim(&[]);

    assert!(claimed.status.success(), "{claimed:?}");
    assert!(
        String::from_utf8_lossy(&claimed.stdout).contains(
            "task 1 of github:owner/repo#1 started already and keeps running: a claim never stops a task. Run `priory cancel 1` if you mean to stop it"
        ),
        "{claimed:?}"
    );
    setup.until_claimed(true);
    setup.release("hold-call");
    setup.until("tasks", |rows| with(rows, 4, "done") == 1);
}

#[test]
fn a_sessions_claim_holds_its_key_and_the_session_end_releases_only_its_own() {
    let mut setup = Setup::new("claim-session");
    setup.calls(&[result("passed")]);
    setup.start();
    listening(&setup);
    let session = [("HC_TERMINAL_ID", "t9"), ("CLAUDE_CODE_SESSION_ID", "8f3c")];

    let (text, failed) = setup.outside_call(&session, "claim", json!({ "key": KEY, "for": "2h" }));

    assert!(!failed, "{text}");
    assert!(
        text.starts_with("github:owner/repo#1 claimed by session:t9 8f3c until "),
        "{text}"
    );
    setup.until_claimed(true);
    let other = setup.outside_call(&[], "claim", json!({ "key": "linear:ENG-7" }));
    assert!(!other.1, "{}", other.0);
    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[1] == "linear:ENG-7" && row[4] == "claimed")
    });
    setup.publish(&requested(1));
    setup.until("tasks", |rows| {
        reason(rows).is_some_and(|reason| reason.starts_with(HELD))
    });

    // A run's agent that names the person's session ends nothing, quietly.
    let in_run = session_end(&setup, Some("priory-run-1"));
    assert!(in_run.status.success(), "{in_run:?}");
    assert!(
        in_run.stdout.is_empty() && in_run.stderr.is_empty(),
        "{in_run:?}"
    );
    // A later claim reaches the log after any release the hook sent.
    let later = setup.outside_call(&[], "claim", json!({ "key": "linear:ENG-8" }));
    assert!(!later.1, "{}", later.0);
    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[1] == "linear:ENG-8" && row[4] == "claimed")
    });
    let rows = setup.rows("tasks");
    assert!(
        rows.iter().any(|row| row[1] == KEY && row[4] == "claimed"),
        "{rows:?}"
    );

    let ended = session_end(&setup, None);

    assert!(ended.status.success(), "{ended:?}");
    assert!(ended.stdout.is_empty(), "{ended:?}");
    setup.until("tasks", |rows| with(rows, 4, "done") == 1);
    setup.until_claimed(false);
    let rows = setup.rows("tasks");
    assert!(
        rows.iter()
            .any(|row| row[1] == "linear:ENG-7" && row[4] == "claimed"),
        "{rows:?}"
    );
}

/// `priory hook SessionEnd --outside` for the session `t9 8f3c`, in the run `run` if any.
fn session_end(setup: &Setup, run: Option<&str>) -> std::process::Output {
    let mut hook = setup.command(env!("CARGO_BIN_EXE_priory"));
    hook.args(["hook", "SessionEnd", "--outside"])
        .env("HC_TERMINAL_ID", "t9")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if let Some(run) = run {
        hook.env("PRIORY_SESSION", run);
    }
    let mut hook = hook.spawn().unwrap();
    // In a run the hook exits without reading its input, which can break the pipe.
    let _ = std::io::Write::write_all(
        &mut hook.stdin.take().unwrap(),
        br#"{"session_id": "8f3c", "hook_event_name": "SessionEnd"}"#,
    );
    hook.wait_with_output().unwrap()
}

#[test]
fn a_second_runner_reads_the_claim_and_no_runner_starts_its_keys_task() {
    let mut a = runner("claim-runners", "a", None);
    let mut b = runner("claim-runners", "b", Some(&a));
    a.calls(&[result("passed")]);
    b.calls(&[result("passed")]);
    a.start();
    b.start();
    listening(&a);
    listening(&b);

    assert!(a.claim(&["--for", "2h"]).status.success());

    b.until_claimed(true);
    a.publish(&requested(1));
    let held = |setup: &Setup| {
        setup
            .own_tasks()
            .iter()
            .any(|row| row[1] == KEY && row[7].starts_with(HELD))
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while !held(&a) && !held(&b) {
        assert!(
            Instant::now() < deadline,
            "{:?} {:?}",
            a.rows("tasks"),
            b.rows("tasks")
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    assert!(b.release_claim().status.success());
    let done = |setup: &Setup| with(&setup.own_tasks(), 4, "done") == 1;
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(&a) && !done(&b) {
        assert!(
            Instant::now() < deadline,
            "{:?} {:?}",
            a.rows("tasks"),
            b.rows("tasks")
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}
