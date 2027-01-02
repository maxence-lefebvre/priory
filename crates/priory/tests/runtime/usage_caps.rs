use super::*;
use serde_json::Value;
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

const SNAPSHOT: &str = "~/.cache/over9k/usage/claude.json";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A plan snapshot of `used` percent of the seven-day window, taken `ago` seconds back, which
/// resets `resets_in` seconds from now.
fn plan(used: f64, ago: u64, resets_in: i64) -> String {
    let resets = now() as i64 + resets_in;
    format!(
        r#"{{"at": {}, "five_hour": null, "seven_day": {{"used_percentage": {used}, "resets_at": {resets}}}}}"#,
        now() - ago
    )
}

/// Starts a daemon whose factory caps the seven-day window with `cap`, in a HOME whose snapshot
/// file holds `snapshot`, or with no snapshot file when `snapshot` is empty, with task 42 requested.
fn capped(name: &str, cap: &str, snapshot: &str) -> Setup {
    capped_with(name, cap, snapshot, &[])
}

/// `capped`, with each of `fake` written in the fake's folder first: a file name and its content.
fn capped_with(name: &str, cap: &str, snapshot: &str, fake: &[(&str, String)]) -> Setup {
    capped_kept(name, cap, snapshot, None, fake)
}

/// `capped_with`, with `kept` as the reading the daemon kept of its runs and probe, if given.
fn capped_kept(
    name: &str,
    cap: &str,
    snapshot: &str,
    kept: Option<&str>,
    fake: &[(&str, String)],
) -> Setup {
    let mut setup = Setup::new(name);
    if let Some(kept) = kept {
        let file = setup.dir.join("home/usage/default.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, kept).unwrap();
    }
    for (file, content) in fake {
        fs::write(setup.dir.join("fake").join(file), content).unwrap();
    }
    fs::write(
        setup.dir.join("factory/factory.toml"),
        format!("name = \"demo\"\n\n[caps.usage.seven_day]\n{cap}"),
    )
    .unwrap();
    let home = setup.dir.join("home");
    let file = home.join(".cache/over9k/usage/claude.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    if !snapshot.is_empty() {
        fs::write(&file, snapshot).unwrap();
    }
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &[("HOME", home.to_str().unwrap())]);
    setup
}

/// The wait reason of task 42, once it has one.
fn waits(setup: &Setup) -> String {
    let tasks = setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[7].starts_with("waits: usage cap"))
    });
    assert_eq!(tasks[0][4], "queued", "{tasks:?}");
    assert!(setup.open_asks().is_empty());
    tasks[0][7].clone()
}

/// The first line of `priory desk` that names a usage cap, once there is one.
fn desk_line(setup: &Setup) -> String {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let desk = setup.priory(&["desk"]);
        let desk = String::from_utf8(desk.stdout).unwrap();
        if let Some(line) = desk.lines().find(|line| line.starts_with("usage cap: ")) {
            return line.to_owned();
        }
        assert!(Instant::now() < deadline, "no usage cap line: {desk}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn done(setup: &Setup) {
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
}

#[test]
fn usage_cap_below_its_ceiling_lets_a_new_run_start() {
    let setup = capped("usage-below", "ceiling = 40\n", &plan(39.0, 30, 3600));
    done(&setup);
}

#[test]
fn usage_cap_at_its_ceiling_makes_a_new_run_wait() {
    let setup = capped("usage-at", "ceiling = 40\n", &plan(40.0, 30, 3600));
    assert_eq!(
        waits(&setup),
        "waits: usage cap: seven_day at 40% of its ceiling of 40%"
    );
}

#[test]
fn usage_cap_above_its_ceiling_makes_a_new_run_wait_and_the_desk_shows_it() {
    let setup = capped("usage-above", "ceiling = 40\n", &plan(41.0, 30, 3600));
    assert_eq!(
        waits(&setup),
        "waits: usage cap: seven_day at 41% of its ceiling of 40%"
    );
    let line = desk_line(&setup);
    assert!(
        line.starts_with(
            "usage cap: seven_day at 41% of its ceiling of 40%; new runs wait for the reset on "
        ),
        "{line}"
    );
}

#[test]
fn usage_cap_on_a_stale_reading_makes_a_new_run_wait() {
    let setup = capped(
        "usage-stale",
        "ceiling = 40\nmax_age = \"10m\"\n",
        &plan(12.0, 3600, 3600),
    );
    let reason = waits(&setup);
    assert!(
        reason.starts_with("waits: usage cap: no seven_day reading since "),
        "{reason}"
    );
    assert!(
        // The desk adds the count of the queued tasks the cap folds.
        desk_line(&setup).contains("; new runs wait for a new one"),
        "{reason}"
    );
}

#[test]
fn usage_cap_after_its_window_reset_makes_a_new_run_wait() {
    let setup = capped("usage-reset", "ceiling = 40\n", &plan(12.0, 30, -60));
    let reason = waits(&setup);
    assert!(
        reason.starts_with("waits: usage cap: no seven_day reading since its reset at "),
        "{reason}"
    );
}

#[test]
fn usage_cap_on_a_malformed_snapshot_makes_a_new_run_wait() {
    let setup = capped("usage-malformed", "ceiling = 40\n", "{\"at\": ");
    let reason = waits(&setup);
    assert!(
        reason.starts_with(&format!(
            "waits: usage cap: no seven_day reading: {SNAPSHOT} is not a usage snapshot"
        )),
        "{reason}"
    );
}

#[test]
fn usage_cap_holds_nothing_for_an_account_billed_by_use_and_keeps_the_desk_clear() {
    let snapshot = format!(r#"{{"at": {}, "api": "API"}}"#, now());
    let setup = capped("usage-api", "ceiling = 40\n", &snapshot);
    done(&setup);
    let desk = setup.priory(&["desk"]);
    let desk = String::from_utf8(desk.stdout).unwrap();
    assert!(!desk.contains("usage cap"), "{desk}");
}

#[test]
fn usage_cap_with_no_snapshot_file_makes_a_new_run_wait() {
    let setup = capped("usage-missing", "ceiling = 40\n", "");
    assert_eq!(
        waits(&setup),
        format!("waits: usage cap: no seven_day reading: {SNAPSHOT} is missing")
    );
}

#[test]
fn usage_cap_inside_its_when_makes_a_new_run_wait() {
    let every_day =
        "when = { days = [\"mon\", \"tue\", \"wed\", \"thu\", \"fri\", \"sat\", \"sun\"] }";
    let setup = capped(
        "usage-when",
        &format!("ceiling = 40\n{every_day}\n"),
        &plan(90.0, 30, 3600),
    );
    assert_eq!(
        waits(&setup),
        "waits: usage cap: seven_day at 90% of its ceiling of 40%"
    );
}

/// The `rate_limits` of a status line, or a probe's `rate_limit_info`, at `used` percent of the
/// seven-day window, which resets in an hour.
fn rate_limits(used: f64) -> String {
    let resets = now() + 3600;
    format!(
        r#"{{"five_hour": null, "seven_day": {{"used_percentage": {used}, "resets_at": {resets}}}}}"#
    )
}

fn rate_limit_info(utilization: f64) -> String {
    let resets = now() + 3600;
    format!(
        r#"{{"rateLimitType": "seven_day", "resetsAt": {resets}, "status": "allowed", "unifiedWindows": {{"seven_day": {{"utilization": {utilization}}}}}}}"#
    )
}

/// The wait reason of the task of issue `issue`, once it has one that names a usage cap.
fn task_waits(setup: &Setup, issue: u64) -> String {
    let of = |row: &Vec<String>| row[1].ends_with(&format!("#{issue}"));
    let tasks = setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| of(row) && row[7].starts_with("waits: usage cap"))
    });
    let row = tasks.iter().find(|row| of(row)).unwrap();
    assert_eq!(row[4], "queued", "{tasks:?}");
    row[7].clone()
}

/// How many times the daemon ran the usage probe.
fn probes(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("fake/usage-probe.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| *line == "---")
        .count()
}

#[test]
fn usage_cap_reads_the_reading_a_run_s_status_line_sends() {
    let setup = capped_with(
        "usage-status-line",
        "ceiling = 40\n",
        &plan(30.0, 30, 3600),
        &[("rate-limits", rate_limits(41.0))],
    );
    done(&setup);
    setup.publish(&requested(43));
    assert_eq!(
        task_waits(&setup, 43),
        "waits: usage cap: seven_day at 41% of its ceiling of 40%"
    );
}

/// Starts `priory hook StatusLine` with a status line input at `used` percent of the seven-day
/// window, from the run of `session`, or from no run when it is none.
fn status_line_hook(setup: &Setup, session: Option<&str>, used: f64) -> std::process::Child {
    let input = format!(
        r#"{{"session_id": "s", "rate_limits": {}}}"#,
        rate_limits(used)
    );
    let mut hook = setup.command(env!("CARGO_BIN_EXE_priory"));
    match session {
        Some(session) => hook.env("PRIORY_SESSION", session),
        None => hook.env_remove("PRIORY_SESSION"),
    };
    let mut hook = hook
        .args(["hook", "StatusLine"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // With no run's session the hook exits without reading its input.
    feed(&mut hook, input.as_bytes());
    hook
}

/// Runs the hook to its end: it succeeds and prints nothing, so the status line stays empty.
fn send_status_line(setup: &Setup, session: Option<&str>, used: f64) {
    let hook = status_line_hook(setup, session, used)
        .wait_with_output()
        .unwrap();
    assert!(hook.status.success());
    assert!(hook.stdout.is_empty(), "{:?}", hook.stdout);
}

#[test]
fn usage_cap_ignores_a_status_line_reading_from_no_live_run() {
    let setup = capped(
        "usage-status-no-run",
        "ceiling = 40\n",
        &plan(50.0, 5, 3600),
    );
    let held = "waits: usage cap: seven_day at 50% of its ceiling of 40%";
    assert_eq!(waits(&setup), held);
    send_status_line(&setup, None, 12.0);
    send_status_line(&setup, Some("not-a-run"), 12.0);
    setup.publish(&requested(43));
    assert_eq!(task_waits(&setup, 43), held);
}

#[test]
fn usage_cap_takes_a_live_run_s_status_line_reading_over_the_snapshot_file() {
    let setup = capped_with(
        "usage-status-live-run",
        "ceiling = 40\n",
        &plan(30.0, 5, 3600),
        &[("hold-stop", String::new())],
    );
    let runs = setup.until("runs", |rows| rows.len() == 1);
    let snapshot = setup.dir.join("home/.cache/over9k/usage/claude.json");
    fs::write(&snapshot, plan(50.0, 5, 3600)).unwrap();
    setup.publish(&requested(43));
    assert_eq!(
        task_waits(&setup, 43),
        "waits: usage cap: seven_day at 50% of its ceiling of 40%"
    );
    send_status_line(&setup, Some(&runs[0][4]), 12.0);
    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn a_live_run_s_status_line_from_another_config_folder_keeps_nothing() {
    let setup = capped_with(
        "usage-status-other-folder",
        "ceiling = 40\n",
        &plan(30.0, 5, 3600),
        &[("hold-stop", String::new())],
    );
    let runs = setup.until("runs", |rows| rows.len() == 1);
    let input = format!(r#"{{"rate_limits": {}}}"#, rate_limits(12.0));
    let kept = setup.dir.join("home/usage/default.json");
    for (folder, lands) in [("second", false), ("claude", true)] {
        let mut hook = setup
            .command(env!("CARGO_BIN_EXE_priory"))
            .env("CLAUDE_CONFIG_DIR", setup.dir.join(folder))
            .env("PRIORY_SESSION", &runs[0][4])
            .args(["hook", "StatusLine"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        feed(&mut hook, input.as_bytes());
        assert!(hook.wait().unwrap().success());
        let reading = fs::read_to_string(&kept).unwrap_or_default();
        let used = serde_json::from_str::<Value>(&reading)
            .ok()
            .and_then(|kept| kept["seven_day"]["used_percentage"].as_f64());
        assert_eq!(used == Some(12.0), lands, "{folder}: {reading}");
    }
}

#[test]
fn a_snapshot_that_names_no_config_folder_counts_only_while_no_other_folder_runs_a_status_line() {
    let mut setup = Setup::new("usage-shared-status-line");
    let second = setup.dir.join("second");
    fs::create_dir_all(&second).unwrap();
    fs::write(
        second.join("settings.json"),
        r#"{"statusLine": {"type": "command", "command": "over9k"}}"#,
    )
    .unwrap();
    fs::create_dir_all(setup.dir.join("factory/runners")).unwrap();
    fs::write(
        setup.dir.join("factory/runners/runner.toml"),
        format!(
            "platform = {{ os = \"linux\" }}\naccounts = [{{ name = \"second\", dir = \"{}\" }}]\n",
            second.display()
        ),
    )
    .unwrap();
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 40\n",
    )
    .unwrap();
    let home = setup.dir.join("home");
    let snapshot = home.join(".cache/over9k/usage/claude.json");
    fs::create_dir_all(snapshot.parent().unwrap()).unwrap();
    fs::write(&snapshot, plan(12.0, 5, 3600)).unwrap();
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &[("HOME", home.to_str().unwrap())]);
    let reason = waits(&setup);
    assert!(
        reason.starts_with(&format!(
            "waits: usage cap: no seven_day reading: {SNAPSHOT} names no config_dir, and {} runs a status line too",
            second.display()
        )),
        "{reason}"
    );
    let mut named: Value = serde_json::from_str(&plan(12.0, 0, 3600)).unwrap();
    named["config_dir"] = setup.dir.join("claude").display().to_string().into();
    fs::write(&snapshot, named.to_string()).unwrap();
    done(&setup);
}

#[test]
fn a_status_line_hook_never_reads_the_claude_config() {
    let setup = Setup::new("usage-status-config");
    let config = setup.dir.join("fifo-config");
    fs::create_dir_all(&config).unwrap();
    // A pipe with no writer blocks whoever opens it to read.
    let made = setup
        .command("mkfifo")
        .arg(config.join(".claude.json"))
        .status()
        .unwrap();
    assert!(made.success());
    let mut hook = setup.command(env!("CARGO_BIN_EXE_priory"));
    hook.env("CLAUDE_CONFIG_DIR", &config)
        .env("PRIORY_SESSION", "a-run")
        .args(["hook", "StatusLine"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    let mut hook = hook.spawn().unwrap();
    let input = format!(r#"{{"rate_limits": {}}}"#, rate_limits(12.0));
    hook.stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while hook.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            hook.kill().unwrap();
            panic!("the hook read the Claude config and blocked on it");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(hook.wait().unwrap().success());
}

#[test]
fn usage_cap_with_no_reading_probes_and_starts_on_the_probe_s_reading() {
    let setup = capped_with(
        "usage-probe",
        "ceiling = 40\n",
        "",
        &[("rate-limit-info", rate_limit_info(0.12))],
    );
    done(&setup);
    assert_eq!(probes(&setup), 1);
    let args = fs::read_to_string(setup.dir.join("fake/usage-probe.log")).unwrap();
    assert!(
        args.contains("stream-json\n--verbose\n--model\nhaiku\n"),
        "{args}"
    );
}

#[test]
fn usage_cap_keeps_waiting_when_the_probe_fails_and_probes_once_in_ten_minutes() {
    let setup = capped_with(
        "usage-probe-fails",
        "ceiling = 40\n",
        "",
        &[("usage-probe-fail", String::new())],
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while probes(&setup) == 0 {
        assert!(Instant::now() < deadline, "no probe ran");
        std::thread::sleep(Duration::from_millis(100));
    }
    // Ticks run every second or so: a probe a tick would show here.
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(probes(&setup), 1);
    assert_eq!(
        waits(&setup),
        format!("waits: usage cap: no seven_day reading: {SNAPSHOT} is missing")
    );
}

/// The seven-day window of a reading taken `ago` seconds back at `used` percent, which resets at
/// `resets`, with the kept reading's `source` when it has one.
fn window(used: f64, ago: u64, resets: u64, source: &str) -> String {
    format!(
        r#"{{"at": {}, "seven_day": {{"used_percentage": {used}, "resets_at": {resets}{source}}}}}"#,
        now() - ago
    )
}

/// A probe's `rate_limit_info` at `utilization` of the seven-day window, which resets at `resets`.
fn probe_reads(utilization: f64, resets: u64) -> (&'static str, String) {
    let info = format!(
        r#"{{"rateLimitType": "seven_day", "resetsAt": {resets}, "status": "allowed", "unifiedWindows": {{"seven_day": {{"utilization": {utilization}}}}}}}"#
    );
    ("rate-limit-info", info)
}

/// Runs `priory budget` with the daemon's HOME and time zone.
fn budget(setup: &Setup) -> String {
    let out = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("HOME", setup.dir.join("home"))
        .arg("budget")
        .arg(setup.dir.join("factory"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn usage_cap_probes_a_snapshot_far_below_the_kept_reading_and_takes_the_probe_s_reset() {
    let resets = now() + 3600;
    let setup = capped_kept(
        "usage-reset-probe",
        "ceiling = 40\n",
        &window(0.0, 0, resets, ""),
        Some(&window(64.0, 60, resets, r#", "source": "run""#)),
        &[probe_reads(0.0, resets)],
    );
    done(&setup);
    assert_eq!(probes(&setup), 1);
    let shown = budget(&setup);
    assert!(
        shown.starts_with(
            "seven_day: 0% used of today's ceiling of 40%; new runs start; read by the probe at "
        ),
        "{shown}"
    );
    assert!(shown.contains(", from 64% to 0%"), "{shown}");
}

#[test]
fn usage_cap_never_starts_on_a_stale_low_snapshot_and_probes_it_once() {
    let resets = now() + 3600;
    let setup = capped_kept(
        "usage-stale-low",
        "ceiling = 50\n",
        &window(42.0, 0, resets, ""),
        Some(&window(64.0, 60, resets, r#", "source": "run""#)),
        &[probe_reads(0.64, resets)],
    );
    let held = "waits: usage cap: seven_day at 64% of its ceiling of 50%";
    assert_eq!(waits(&setup), held);
    let deadline = Instant::now() + Duration::from_secs(60);
    while probes(&setup) == 0 {
        assert!(Instant::now() < deadline, "no probe ran");
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(probes(&setup), 1);
    assert_eq!(waits(&setup), held);
    assert!(!budget(&setup).contains(" for a probe"));
}

/// A stale snapshot of 60%, read before the probe that reads 0%: the probe's reading counts.
#[test]
fn rev_probe_newer_than_an_old_snapshot() {
    let resets = now() + 3600;
    let setup = capped_with(
        "rev-old-snap",
        "ceiling = 40\n",
        &window(60.0, 700, resets, ""),
        &[probe_reads(0.0, resets)],
    );
    done(&setup);
    assert_eq!(probes(&setup), 1);
    let shown = budget(&setup);
    assert!(
        shown.starts_with(
            "seven_day: 0% used of today's ceiling of 40%; new runs start; read by the probe at "
        ),
        "{shown}"
    );
}

/// A machine fed only by the person's sessions, with a kept reading gone stale and a probe that
/// fails: the snapshot then dates the window, so the task starts.
#[test]
fn rev_two_snapshot_only_with_a_failing_probe() {
    let resets = now() + 3600;
    let mk = |used: u32, ago: u64| {
        format!(
            r#"{{"at": {}, "seven_day": {{"used_percentage": {used}, "resets_at": {resets}}}}}"#,
            now() - ago
        )
    };
    let mut setup = Setup::new("rev-two-fail");
    let home = setup.dir.join("home");
    fs::create_dir_all(home.join("usage")).unwrap();
    fs::write(home.join("usage/default.json"), mk(5, 700)).unwrap();
    fs::write(setup.dir.join("fake/usage-probe-fail"), "").unwrap();
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 40\n",
    )
    .unwrap();
    let file = home.join(".cache/over9k/usage/claude.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, mk(6, 0)).unwrap();
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("HOME", home.to_str().unwrap())],
    );
    // The probe fails, so the person's own snapshot dates the stale kept reading.
    done(&setup);
    assert_eq!(probes(&setup), 1);
}

/// Starts a daemon whose probe fails, with `kept` as its kept reading and a fresh snapshot of
/// `used`, and returns it with a writer of the snapshot.
fn outage(name: &str, kept: &str, used: u32, resets: u64) -> (Setup, impl Fn(u32)) {
    let mut setup = Setup::new(name);
    let home = setup.dir.join("home");
    fs::create_dir_all(home.join("usage")).unwrap();
    fs::write(home.join("usage/default.json"), kept).unwrap();
    fs::write(setup.dir.join("fake/usage-probe-fail"), "").unwrap();
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 40\n",
    )
    .unwrap();
    let file = home.join(".cache/over9k/usage/claude.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let show = move |used: u32| {
        let snapshot = format!(
            r#"{{"at": {}, "seven_day": {{"used_percentage": {used}, "resets_at": {resets}}}}}"#,
            now()
        );
        fs::write(&file, snapshot).unwrap();
    };
    show(used);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("HOME", home.to_str().unwrap())],
    );
    (setup, show)
}

/// The probe read a reset from 64% to 1% over an hour ago and fails since. An idle session
/// redraws the old 64 once, then the person's live session shows 1 again: the doubted 64 counts
/// only while it shows, so the task starts.
#[test]
fn usage_cap_with_a_failing_probe_counts_an_old_high_number_only_while_it_shows() {
    let (n, resets) = (now(), now() + 86400);
    let kept = format!(
        r#"{{"at": {}, "seven_day": {{"used_percentage": 1, "resets_at": {resets}, "source": "snapshot", "taken": {}, "failed": {{"since": {}, "why": "it gave no rate_limit_event"}}, "refuted": [{{"used": 64.0, "at": {}}}], "reset": {{"at": {}, "from": 64.0, "to": 1.0}}}}}}"#,
        n - 60,
        n - 60,
        n - 300,
        n - 4000,
        n - 4000
    );
    let (setup, show) = outage("outage-old-high", &kept, 64, resets);
    std::thread::sleep(Duration::from_secs(4));
    let rows = String::from_utf8(setup.priory(&["tasks"]).stdout).unwrap();
    assert!(
        !rows.contains("done"),
        "the 64 counts while it shows: {rows}"
    );
    show(1);
    done(&setup);
    let kept = fs::read_to_string(setup.dir.join("home/usage/default.json")).unwrap();
    let kept: serde_json::Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(kept["seven_day"]["used_percentage"], 1.0, "{kept}");
}

/// A free reset from 64% while the probe fails: the snapshot's 1 is never confirmed, so new runs
/// wait, and `priory budget` says that the probe fails, since when and why.
#[test]
fn usage_cap_with_a_failing_probe_keeps_waiting_on_a_reset_and_budget_says_why() {
    let (n, resets) = (now(), now() + 86400);
    let kept = format!(
        r#"{{"at": {}, "seven_day": {{"used_percentage": 64, "resets_at": {resets}}}}}"#,
        n - 60
    );
    let (setup, _show) = outage("outage-reset", &kept, 1, resets);
    let deadline = Instant::now() + Duration::from_secs(30);
    let line = loop {
        let line = budget(&setup);
        if line.contains("; the probe fails since ") || Instant::now() > deadline {
            break line;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(line.contains("; new runs wait"), "{line}");
    assert!(line.contains(": it gave no rate_limit_event"), "{line}");
    assert_eq!(probes(&setup), 1);
    let rows = String::from_utf8(setup.priory(&["tasks"]).stdout).unwrap();
    assert!(!rows.contains("done"), "{rows}");
}

/// The kept file 1.3.119 writes, with no notes, holds an old 64% under today's ceiling of 80%,
/// and the cap starts runs on a stale reading. No cap holds, yet the run's 3% waits for a probe:
/// one probe reads it and settles it.
#[test]
fn usage_cap_that_holds_nothing_probes_a_number_that_waits() {
    let resets = now() + 86400;
    let limits = format!(
        r#"{{"five_hour": null, "seven_day": {{"used_percentage": 3, "resets_at": {resets}}}}}"#
    );
    let setup = capped_kept(
        "usage-open-waits",
        "ceiling = 80\nstale = \"start\"\n",
        "",
        Some(&window(64.0, 5 * 3600, resets, "")),
        &[("rate-limits", limits), probe_reads(0.03, resets)],
    );
    done(&setup);
    let deadline = Instant::now() + Duration::from_secs(60);
    let shown = loop {
        let shown = budget(&setup);
        if shown.contains("by the probe") || Instant::now() > deadline {
            break shown;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(
        shown.starts_with(
            "seven_day: 3% used of today's ceiling of 80%; new runs start; read by the probe at "
        ),
        "{shown}"
    );
    assert!(shown.contains(", from 64% to 3%"), "{shown}");
    assert!(!shown.contains(" for a probe"), "{shown}");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(probes(&setup), 1);
}

/// A person's machine with several open sessions: nine numbers of the snapshot wait for a probe
/// under a cap that holds nothing. `priory budget` shows their count and range, `--json` keeps
/// each, and one probe settles them all.
#[test]
fn usage_cap_settles_nine_waiting_numbers_with_one_probe() {
    let (n, resets) = (now(), now() + 86400);
    let waiting = [3, 5, 42, 43, 52, 53, 50, 35, 48]
        .map(|used| format!(r#"{{"used": {used}.0, "from": "snapshot"}}"#))
        .join(", ");
    let kept = format!(
        r#"{{"at": {}, "seven_day": {{"used_percentage": 64, "resets_at": {resets}, "source": "run", "taken": {}, "pending": [{waiting}]}}}}"#,
        n - 5 * 3600,
        n - 5 * 3600
    );
    let mut setup = Setup::new("usage-nine-waiting");
    let home = setup.dir.join("home");
    fs::create_dir_all(home.join("usage")).unwrap();
    fs::write(home.join("usage/default.json"), kept).unwrap();
    let (file, info) = probe_reads(0.03, resets);
    fs::write(setup.dir.join("fake").join(file), info).unwrap();
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 80\nstale = \"start\"\n",
    )
    .unwrap();
    let shown = budget(&setup);
    assert!(
        shown.ends_with("; 9 numbers from 3% to 53% wait for a probe\n"),
        "{shown}"
    );
    let json = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("HOME", &home)
        .arg("budget")
        .arg(setup.dir.join("factory"))
        .arg("--json")
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(
        json[0]["pending"].as_array().map(Vec::len),
        Some(9),
        "{json}"
    );
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("HOME", home.to_str().unwrap())],
    );
    done(&setup);
    let deadline = Instant::now() + Duration::from_secs(60);
    let shown = loop {
        let shown = budget(&setup);
        if shown.contains("by the probe") || Instant::now() > deadline {
            break shown;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(
        shown.starts_with("seven_day: 3% used of today's ceiling of 80%"),
        "{shown}"
    );
    assert!(!shown.contains(" for a probe"), "{shown}");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(probes(&setup), 1);
}
