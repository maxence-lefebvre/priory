use super::*;

const SCOPE: &str =
    "cgroup/user.slice/user-1000.slice/user@1000.service/priory.slice/priory-agents.slice";

/// Starts a run of task 1 held at its `Stop`, in the fake scope `run-r1.scope`, once the daemon
/// recorded that scope as the run's.
fn scoped_run(name: &str) -> (Setup, Vec<Vec<String>>) {
    let mut setup = Setup::new(name);
    setup.hold("hold-stop");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    // The first prompt reached the agent, so its pane runs.
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let runs = setup.rows("runs");
    scoped(&setup, &runs[0][3], 0);
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while db
        .query_row("SELECT count(*) FROM run_scopes", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap_or(0)
        == 0
    {
        assert!(
            Instant::now() < deadline,
            "the daemon never recorded the scope"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    (setup, runs)
}

/// A `sleep` the run leaves behind in `cgroup`'s `cgroup.procs`.
fn left_in(setup: &Setup, cgroup: &str) -> Child {
    let sleep = setup.command("sleep").arg("60").spawn().unwrap();
    let procs = setup.dir.join(cgroup).join("cgroup.procs");
    write_atomic(&procs, &format!("{}\n", sleep.id()));
    sleep
}

fn until_exited(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !exited(&pid.to_string()) {
        assert!(Instant::now() < deadline, "process {pid} still runs");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn kills(setup: &Setup) -> Vec<String> {
    let kill = |line: &String| line.starts_with("--user kill");
    fake_log(setup, "systemctl.log")
        .into_iter()
        .filter(kill)
        .collect()
}

#[test]
fn a_process_left_in_its_scope_ends_when_its_run_ends() {
    let (setup, _) = scoped_run("leftover");
    let mut sleep = left_in(&setup, &format!("{SCOPE}/run-r1.scope"));
    let pid = sleep.id();

    setup.release("hold-stop");

    setup.until("tasks", |rows| rows[0][4] == "done");
    until_exited(pid);
    sleep.wait().unwrap();
    assert_eq!(
        kills(&setup),
        ["--user kill --kill-whom=all --signal=TERM run-r1.scope"]
    );
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    let ended = format!("run 1 of task 1 ended and left sleep {pid} in run-r1.scope: ending them");
    assert!(log.contains(&ended), "daemon log: {log}");
}

#[test]
fn a_held_grant_keeps_its_runs_scope_until_it_ends() {
    let (setup, runs) = scoped_run("leftover-grant");
    let mut sleep = left_in(&setup, &format!("{SCOPE}/run-r1.scope"));
    let mut gated = setup.command(env!("CARGO_BIN_EXE_priory"));
    gated.args(["memory", "acquire", "--gb", "1", "--", "sleep", "8"]);
    let pane = setup.in_pane(&runs[0][4], &gated);
    setup.until("memory", |rows| rows.len() == 1);

    setup.release("hold-stop");

    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_secs(2));
    assert!(
        kills(&setup).is_empty(),
        "the grant's command runs in the scope"
    );
    assert!(!exited(&sleep.id().to_string()));
    assert!(pane.output().status.success());
    until_exited(sleep.id());
    sleep.wait().unwrap();
}

#[test]
fn a_process_outside_a_recorded_scope_is_never_signalled() {
    let (setup, _) = scoped_run("leftover-other");
    // Another daemon's run, or a person's process, in a scope of the same slice.
    let other = format!("{SCOPE}/run-r2.scope");
    fs::create_dir_all(setup.dir.join(&other)).unwrap();
    let mut sleep = left_in(&setup, &other);

    setup.release("hold-stop");

    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_secs(2));
    assert!(kills(&setup).is_empty());
    assert!(!exited(&sleep.id().to_string()));
    sleep.kill().unwrap();
    sleep.wait().unwrap();
}
