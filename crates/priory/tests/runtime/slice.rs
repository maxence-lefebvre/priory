use super::*;

#[test]
fn a_run_starts_in_its_own_scope_inside_the_agents_slice_capped_at_90_percent() {
    let mut setup = Setup::new("slice");
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert_eq!(
        fake_log(&setup, "systemd-run.log"),
        scopes("priory.slice", "priory-agents.slice")
    );
    let cpus = std::thread::available_parallelism().unwrap().get();
    // CPU weights split the CPU between siblings, so the weight goes on the top-level slice.
    assert_eq!(
        fake_log(&setup, "systemctl.log"),
        [
            "--user set-property --runtime priory.slice CPUWeight=20".to_owned(),
            format!(
                "--user set-property --runtime priory-agents.slice CPUQuota={}% MemoryHigh=90%",
                cpus * 90
            )
        ]
    );
    assert_eq!(setup.rows("runs")[0][7], "-");
}

/// The `systemd-run` options of the tmux server's scope in `server`, then of the run's in `run`.
fn scopes(server: &str, run: &str) -> [String; 2] {
    [server, run].map(|slice| {
        format!("--user --scope --quiet --collect --expand-environment=no --slice={slice}")
    })
}

#[test]
fn the_tmux_server_starts_in_its_own_scope_so_a_stop_of_the_daemons_unit_spares_it() {
    let mut setup = Setup::new("slice-server");
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert_eq!(
        fake_log(&setup, "systemd-run.log"),
        scopes("priory.slice", "priory-agents.slice")
    );
    let pid = setup.tmux(&["display-message", "-p", "#{pid}"]);
    let pid = String::from_utf8(pid.stdout).unwrap();
    let Ok(environ) = fs::read(format!("/proc/{}/environ", pid.trim())) else {
        eprintln!("skipped the check: this host has no /proc to read the tmux server's scope");
        return;
    };
    let scope = environ
        .split(|byte| *byte == 0)
        .find_map(|variable| variable.strip_prefix(b"FAKE_SCOPE="));
    assert_eq!(scope, Some(&b"priory.slice"[..]));
}

#[test]
fn agent_text_reaches_the_agent_as_written_through_a_scope_that_would_expand_it() {
    let mut setup = Setup::new("slice-literal");
    let agent = AGENT.replace("You implement one issue.", "Keep ${HOME} as written.");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), agent).unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let args = fs::read_to_string(setup.dir.join("fake/args.log")).unwrap();
    assert!(
        args.lines().any(|line| line == "Keep ${HOME} as written."),
        "{args}"
    );
}

#[test]
fn a_systemd_older_than_254_starts_runs_without_the_expand_environment_option() {
    let mut setup = Setup::new("slice-old");
    fs::write(setup.dir.join("fake/systemd-version"), "252\n").unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert_eq!(
        fake_log(&setup, "systemd-run.log"),
        [
            "--user --scope --quiet --collect --slice=priory.slice",
            "--user --scope --quiet --collect --slice=priory-agents.slice"
        ]
    );
}

#[test]
fn the_agents_slice_takes_its_name_from_priory_slice_and_its_caps_from_the_runner() {
    let mut setup = Setup::new("slice-share");
    let runner = "platform = { os = \"linux\" }\nagents = { cpu = \"50%\", memory = \"60%\" }\n";
    fs::create_dir_all(setup.dir.join("factory/runners")).unwrap();
    fs::write(setup.dir.join("factory/runners/runner.toml"), runner).unwrap();
    setup.publish(&requested(42));

    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_SLICE", "scratch.slice")],
    );

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    // A top-level slice has no parent outside its quota, so the server goes to the default slice.
    assert_eq!(
        fake_log(&setup, "systemd-run.log"),
        [
            "--user --scope --quiet --collect --expand-environment=no",
            "--user --scope --quiet --collect --expand-environment=no --slice=scratch.slice"
        ]
    );
    let cpus = std::thread::available_parallelism().unwrap().get();
    assert_eq!(
        fake_log(&setup, "systemctl.log"),
        [
            "--user set-property --runtime scratch.slice CPUWeight=20".to_owned(),
            format!(
                "--user set-property --runtime scratch.slice CPUQuota={}% MemoryHigh=60%",
                cpus * 50
            )
        ]
    );
}

#[test]
fn the_slices_quota_counts_the_machines_cpus_not_the_daemons_own_limit() {
    let mut setup = Setup::new("slice-online-cpus");
    let stat: String = (0..22).map(|cpu| format!("cpu{cpu} 1 2 3\n")).collect();
    fs::write(
        setup.dir.join("proc/stat"),
        format!("cpu  1 2 3\n{stat}intr 1\n"),
    )
    .unwrap();
    // One CPU for the daemon, as under a one-CPU quota.
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let allowed = status
        .lines()
        .find_map(|line| line.strip_prefix("Cpus_allowed_list:"))
        .unwrap();
    let cpu = allowed.trim().split([',', '-']).next().unwrap();
    let pinned = setup.dir.join("pinned");
    fs::write(
        &pinned,
        format!(
            "#!/bin/sh\nexec taskset -c {cpu} '{}' \"$@\"\n",
            env!("CARGO_BIN_EXE_priory")
        ),
    )
    .unwrap();
    fs::set_permissions(&pinned, fs::Permissions::from_mode(0o755)).unwrap();
    setup.publish(&requested(42));

    setup.start_as(&pinned);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert_eq!(
        fake_log(&setup, "systemctl.log")[1],
        "--user set-property --runtime priory-agents.slice CPUQuota=1980% MemoryHigh=90%"
    );
}

/// The daemon left the slice's limits alone, logged `why`, and started its run in the slice.
fn left_alone(setup: &Setup, why: &str) {
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert!(fake_log(setup, "systemctl.log").is_empty());
    assert_eq!(
        fake_log(setup, "systemd-run.log"),
        scopes("priory.slice", "priory-agents.slice")
    );
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    let line = format!("left the limits of priory-agents.slice alone: {why}");
    assert!(log.contains(&line), "daemon log: {log}");
}

#[test]
fn a_daemon_inside_the_agents_slice_leaves_its_limits_alone() {
    let mut setup = Setup::new("slice-nested");
    fs::create_dir_all(setup.dir.join("proc/self")).unwrap();
    fs::write(
        setup.dir.join("proc/self/cgroup"),
        "0::/user.slice/user@1000.service/priory.slice/priory-agents.slice/run-r1.scope/inner\n",
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start();

    left_alone(&setup, "this daemon runs inside it");
}

const UNIT: &str = "/user.slice/user-1000.slice/user@1000.service/app.slice/priory-daemon.service";

/// A daemon run by the user unit `priory-daemon.service` with KillMode `mode`, started with a tmux
/// server in the unit's cgroup when `server` holds, once its run started, and that server's pid.
fn started_by_a_unit(name: &str, mode: &str, server: bool) -> (Setup, Option<String>) {
    let mut setup = Setup::new(name);
    let in_unit = |pid: &str| {
        fs::create_dir_all(setup.dir.join("proc").join(pid)).unwrap();
        fs::write(
            setup.dir.join("proc").join(pid).join("cgroup"),
            format!("0::{UNIT}\n"),
        )
        .unwrap();
    };
    in_unit("self");
    let pid = server.then(|| {
        assert!(
            setup
                .tmux(&["new-session", "-d", "-s", "old", "sleep 600"])
                .status
                .success()
        );
        let pid = setup.tmux(&["display-message", "-p", "#{pid}"]).stdout;
        String::from_utf8(pid).unwrap().trim().to_owned()
    });
    if let Some(pid) = &pid {
        in_unit(pid);
    }
    fs::write(setup.dir.join("fake/kill-mode"), format!("{mode}\n")).unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    (setup, pid)
}

fn daemon_log(setup: &Setup) -> String {
    fs::read_to_string(setup.dir.join("daemon.log")).unwrap()
}

const KILLS: &str = "the daemon's unit priory-daemon.service has KillMode=control-group, so a stop of it kills every process left in its cgroup: set KillMode=process";

#[test]
fn a_daemon_whose_unit_kills_its_whole_cgroup_says_so_once() {
    let (setup, _) = started_by_a_unit("unit-control-group", "control-group", false);

    let (desk, log) = (desk_text(&setup), daemon_log(&setup));
    assert_eq!(desk.matches(KILLS).count(), 1, "desk: {desk}");
    assert_eq!(log.matches(KILLS).count(), 1, "daemon log: {log}");
    assert!(!desk.contains("tmux server"), "desk: {desk}");
}

#[test]
fn a_daemon_whose_unit_kills_its_whole_cgroup_names_the_tmux_server_inside_it() {
    let (setup, pid) = started_by_a_unit("unit-server", "mixed", true);

    let said = format!(
        "the tmux server {} runs in the cgroup of priory-daemon.service, so a stop of it ends every run",
        pid.unwrap()
    );
    let desk = desk_text(&setup);
    assert!(desk.contains("has KillMode=mixed"), "desk: {desk}");
    assert_eq!(desk.matches(&said).count(), 1, "desk: {desk}");
    assert_eq!(daemon_log(&setup).matches(&said).count(), 1);
}

#[test]
fn a_daemon_whose_unit_kills_only_the_daemon_says_nothing_even_with_the_server_inside() {
    let (setup, _) = started_by_a_unit("unit-process", "process", true);

    let (desk, log) = (desk_text(&setup), daemon_log(&setup));
    assert!(!desk.contains("priory-daemon.service"), "desk: {desk}");
    assert!(!log.contains("priory-daemon.service"), "daemon log: {log}");
}

#[test]
fn a_restart_with_killmode_process_takes_the_warning_off_the_desk() {
    let (mut setup, _) = started_by_a_unit("unit-fixed", "control-group", false);
    assert!(desk_text(&setup).contains(KILLS));

    setup.crash();
    fs::write(setup.dir.join("fake/kill-mode"), "process\n").unwrap();
    setup.start();

    let deadline = Instant::now() + Duration::from_secs(10);
    while desk_text(&setup).contains(KILLS) {
        assert!(Instant::now() < deadline, "{}", desk_text(&setup));
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Another home whose daemon runs until the returned lock drops, as the slice's owner.
fn owned_by_another(setup: &Setup) -> (PathBuf, fs::File) {
    let owner = setup.dir.join("other-home");
    fs::create_dir_all(&owner).unwrap();
    let lock = fs::File::create(owner.join("daemon.lock")).unwrap();
    lock.lock().unwrap();
    fs::create_dir_all(setup.tmux.path().join("priory")).unwrap();
    let file = setup.tmux.path().join("priory/priory-agents.slice.owner");
    write_atomic(&file, owner.to_str().unwrap());
    (owner, lock)
}

fn every_second(setup: &Setup) {
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[sweep]\nevery = \"1s\"\n",
    )
    .unwrap();
}

fn desk_text(setup: &Setup) -> String {
    String::from_utf8(setup.priory(&["desk"]).stdout).unwrap()
}

#[test]
fn a_daemon_takes_the_slice_once_the_daemon_of_its_owner_is_gone() {
    let mut setup = Setup::new("slice-owner");
    every_second(&setup);
    let (owner, lock) = owned_by_another(&setup);
    setup.publish(&requested(42));

    setup.start();

    let why = format!("the daemon of {} set them", owner.display());
    left_alone(&setup, &why);
    std::thread::sleep(Duration::from_millis(2500));
    assert!(fake_log(&setup, "systemctl.log").is_empty());
    let said = format!("left the limits of priory-agents.slice alone: {why}");
    assert_eq!(desk_text(&setup).matches(&said).count(), 1);
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert_eq!(log.matches(&said).count(), 1, "daemon log: {log}");

    drop(lock);
    capped(&setup, 2);

    let home = fs::canonicalize(setup.dir.join("home")).unwrap();
    let file = setup.tmux.path().join("priory/priory-agents.slice.owner");
    assert_eq!(fs::read_to_string(&file).unwrap(), home.to_str().unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    while desk_text(&setup).contains("the limits of") {
        assert!(Instant::now() < deadline, "{}", desk_text(&setup));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!desk_text(&setup).contains("another process set"));
}

#[test]
fn a_daemon_whose_bus_is_not_its_runtime_directorys_leaves_the_limits_alone() {
    let mut setup = Setup::new("slice-foreign-bus");
    setup.publish(&requested(42));

    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bus")],
    );

    left_alone(&setup, "DBUS_SESSION_BUS_ADDRESS is not the bus of");
}

#[test]
fn a_daemon_whose_socket_falls_back_to_tmp_still_claims_the_slice() {
    let mut setup = Setup::new("slice-long-run");
    let run = setup.dir.join("r".repeat(100));
    fs::create_dir_all(&run).unwrap();

    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("XDG_RUNTIME_DIR", run.to_str().unwrap())],
    );

    capped(&setup, 2);
    let home = fs::canonicalize(setup.dir.join("home")).unwrap();
    let owner = fs::read_to_string(run.join("priory/priory-agents.slice.owner")).unwrap();
    assert_eq!(owner, home.to_str().unwrap());
    let socket = priory_runtime::runtime::socket_in(Some(&run), &home);
    assert!(socket.starts_with("/tmp"));
    setup.crash();
    let _ = fs::remove_file(socket);
}

#[test]
fn the_sweep_restores_the_quota_of_a_slice_with_no_memory_limit() {
    let mut setup = Setup::new("slice-no-memory");
    every_second(&setup);
    let stat: String = (0..22).map(|cpu| format!("cpu{cpu} 1 2 3\n")).collect();
    fs::write(setup.dir.join("proc/stat"), stat).unwrap();
    slice_file(&setup, "cpu.max", "90000 100000\n");
    fs::write(setup.dir.join("fake/capped"), "90000 100000\n").unwrap();
    setup.start();
    capped(&setup, 2);
    fs::write(setup.dir.join("fake/capped"), "1980000 100000\n").unwrap();

    capped(&setup, 4);

    let said = "another process set priory-agents.slice to CPUQuota=90%; the sweep restored";
    let deadline = Instant::now() + Duration::from_secs(10);
    while !desk_text(&setup).contains(said) {
        assert!(Instant::now() < deadline, "{}", desk_text(&setup));
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn the_sweep_restores_the_slices_limits_another_process_changed_and_says_so_once() {
    let mut setup = Setup::new("slice-restored");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[sweep]\nevery = \"1s\"\n",
    )
    .unwrap();
    let stat: String = (0..22).map(|cpu| format!("cpu{cpu} 1 2 3\n")).collect();
    fs::write(setup.dir.join("proc/stat"), stat).unwrap();
    let high = |share: f64| format!("{}\n", ((64u64 << 30) as f64 * share) as u64);
    slice_file(&setup, "cpu.max", "1980000 100000\n");
    slice_file(&setup, "memory.high", &high(0.9));
    setup.start();
    listening(&setup);
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(fake_log(&setup, "systemctl.log").len(), 2);

    fs::write(setup.dir.join("fake/capped"), "1980000 100000\n").unwrap();
    slice_file(&setup, "cpu.max", "90000 100000\n");
    let deadline = Instant::now() + Duration::from_secs(30);
    while fake_log(&setup, "systemctl.log").len() < 4 {
        assert!(Instant::now() < deadline, "nothing restored the slice");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(2500));

    let calls = fake_log(&setup, "systemctl.log");
    assert_eq!(calls.len(), 4, "{calls:?}");
    assert_eq!(
        calls[3],
        "--user set-property --runtime priory-agents.slice CPUQuota=1980% MemoryHigh=90%"
    );
    let said = "another process set priory-agents.slice to CPUQuota=90% MemoryHigh=90%; the sweep restored its limits";
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert_eq!(log.matches(said).count(), 1, "daemon log: {log}");
    let desk = setup.priory(&["desk"]);
    let desk = String::from_utf8(desk.stdout).unwrap();
    assert_eq!(desk.matches(said).count(), 1, "{desk}");

    // Another home takes the slice, so this daemon's next sweep leaves a change alone.
    let _owner = owned_by_another(&setup);
    slice_file(&setup, "cpu.max", "90000 100000\n");
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(fake_log(&setup, "systemctl.log").len(), 4);
}

#[test]
fn a_late_run_at_a_ready_prompt_gets_no_trust_advice() {
    let mut setup = Setup::new("late-ready");

    // A quota of `max` throttles nothing, whatever the counters say.
    let reason = late(&mut setup, READY_PROMPT, Some("max 100000\n"));

    assert!(
        reason.starts_with(
            "claude showed no SessionStart within 60s; its prompt is ready and asks for no trust, so its SessionStart hook is late or never reached the daemon. Resume the task to try again. Its pane ended with: "
        ),
        "{reason}"
    );
    assert!(!reason.contains("trust the"), "{reason}");
    assert!(!reason.contains("throttled"), "{reason}");
}

#[test]
fn a_late_run_at_a_ready_prompt_in_a_throttled_slice_names_the_throttling() {
    let mut setup = Setup::new("late-throttled");

    let reason = late(&mut setup, READY_PROMPT, Some("90000 100000\n"));

    let prefix = format!(
        "claude showed no SessionStart within 60s; {THROTTLING}. Resume the task to try again. Its pane ended with: "
    );
    assert!(reason.starts_with(&prefix), "{reason}");
    assert!(!reason.contains("trust the"), "{reason}");
}

#[test]
fn a_late_run_in_a_slice_throttled_only_before_it_started_names_no_throttling() {
    let mut setup = Setup::new("late-throttled-before");
    slice_file(&setup, "cpu.max", "90000 100000\n");

    let reason = late(&mut setup, READY_PROMPT, None);

    assert!(!reason.contains("throttled"), "{reason}");
}

#[test]
fn a_late_codex_run_in_a_throttled_slice_keeps_its_hooks_command() {
    let mut setup = Setup::new("late-throttled-codex");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();

    let reason = late(
        &mut setup,
        "  Hooks need review\n\n  3 hooks are new or changed\n",
        Some("90000 100000\n"),
    );

    let tail = format!(
        "type /hooks and trust Priory's hooks, then exit; {THROTTLING}. Resume the task to try again. Its pane ended with: Hooks need review | 3 hooks are new or changed"
    );
    assert!(reason.ends_with(&tail), "{reason}");
}

#[test]
fn a_host_without_systemd_starts_its_runs_as_before_and_logs_why() {
    let mut setup = Setup::new("no-systemd");
    fs::write(setup.dir.join("fake/no-systemd"), "").unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert_eq!(setup.rows("tasks")[0][4], "running");
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(
        log.contains("no systemd user manager, so runs start outside priory-agents.slice"),
        "daemon log: {log}"
    );
}
