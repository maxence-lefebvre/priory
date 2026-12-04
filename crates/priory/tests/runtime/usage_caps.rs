use super::*;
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
    let mut setup = Setup::new(name);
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
        desk_line(&setup).ends_with("; new runs wait for a new one"),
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
