use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A snapshot of `used` percent of the seven-day window, taken `ago` seconds back, which resets in
/// a day.
fn plan(used: f64, ago: u64) -> String {
    format!(
        r#"{{"at": {}, "five_hour": null, "seven_day": {{"used_percentage": {used}, "resets_at": {}}}}}"#,
        now() - ago,
        now() + 86400
    )
}

/// A `ceiling` table that gives today, in UTC, `today` percent, and every other day 100.
fn table(today: u8) -> String {
    let index = jiff::Timestamp::now()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .weekday()
        .to_monday_zero_offset() as usize;
    let days: Vec<String> = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
        .iter()
        .enumerate()
        .map(|(at, day)| format!("{day} = {}", if at == index { today } else { 100 }))
        .collect();
    format!("ceiling = {{ {} }}\n", days.join(", "))
}

/// Starts a daemon in UTC whose seven-day cap is `cap`, in a HOME whose snapshot file holds
/// `snapshot`, or none when it is empty, with task 42 requested.
fn budgeted(name: &str, cap: &str, snapshot: &str) -> Setup {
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
    setup.start_with(exe, &[("HOME", home.to_str().unwrap()), ("TZ", "UTC")]);
    setup
}

/// Runs `priory budget` with `args` as the daemon would read it: the same HOME and time zone.
fn budget(setup: &Setup, args: &[&str]) -> (bool, String) {
    let factory = setup.dir.join("factory");
    let mut command = setup.command(env!("CARGO_BIN_EXE_priory"));
    command
        .env("HOME", setup.dir.join("home"))
        .env("TZ", "UTC")
        .arg("budget");
    match args.split_first() {
        Some((&"set", rest)) => command.arg("set").arg(&factory).args(rest),
        _ => command.arg(&factory).args(args),
    };
    let out = command.output().unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

/// Task 42's state and wait reason, once its reason is `reason`.
fn waits_for(setup: &Setup, reason: &str) {
    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[7] == reason)
    });
    assert_eq!(tasks[0][4], "queued", "{tasks:?}");
}

fn done(setup: &Setup) {
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
}

/// Stays a moment, then checks that task 42 still waits with `reason`.
fn still_waits(setup: &Setup, reason: &str) {
    std::thread::sleep(Duration::from_millis(1500));
    let tasks = setup.rows("tasks");
    assert_eq!(
        [&tasks[0][4], &tasks[0][7]],
        ["queued", reason],
        "{tasks:?}"
    );
}

const HELD: &str = "waits: usage cap: seven_day at 41% of today's ceiling of 40%";

#[test]
fn budget_reached_holds_new_starts() {
    let setup = budgeted("budget-reached", &table(40), &plan(41.0, 30));

    waits_for(&setup, HELD);

    let (ok, shown) = budget(&setup, &[]);
    assert!(ok, "{shown}");
    assert!(
        shown.starts_with(
            "seven_day: 41% used of today's ceiling of 40%; new runs wait; read by the snapshot at "
        ),
        "{shown}"
    );
    let (ok, json) = budget(&setup, &["--json"]);
    assert!(ok, "{json}");
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        [&json[0]["ceiling"], &json[0]["used"], &json[0]["holds"]],
        [
            &serde_json::json!(40.0),
            &serde_json::json!(41.0),
            &serde_json::json!(true)
        ]
    );
}

#[test]
fn budget_set_releases_held_starts_with_no_other_command() {
    let setup = budgeted("budget-raised", &table(40), &plan(41.0, 30));
    waits_for(&setup, HELD);

    let (ok, set) = budget(&setup, &["set", "60"]);

    assert!(ok, "{set}");
    assert!(
        set.starts_with("seven_day: today's ceiling is 60% until "),
        "{set}"
    );
    done(&setup);
    let (_, shown) = budget(&setup, &[]);
    assert!(
        shown.starts_with("seven_day: 41% used of today's ceiling of 60%, set until "),
        "{shown}"
    );
}

#[test]
fn budget_release_keeps_a_persons_pause() {
    let setup = budgeted("budget-paused", &table(40), &plan(41.0, 30));
    waits_for(&setup, HELD);
    assert!(setup.priory(&["pause"]).status.success());
    waits_for(&setup, "waits: priory is paused");

    assert!(budget(&setup, &["set", "60"]).0);

    still_waits(&setup, "waits: priory is paused");
    assert!(setup.priory(&["unpause"]).status.success());
    done(&setup);
}

#[test]
fn budget_hold_outlasts_a_persons_unpause() {
    let setup = budgeted("budget-unpaused", &table(40), &plan(41.0, 30));
    assert!(setup.priory(&["pause"]).status.success());
    waits_for(&setup, "waits: priory is paused");

    assert!(setup.priory(&["unpause"]).status.success());

    waits_for(&setup, HELD);
    still_waits(&setup, HELD);
}

#[test]
fn budget_on_a_stale_reading_above_the_ceiling_keeps_holding() {
    let cap = format!("{}stale = \"start\"\nmax_age = \"10m\"\n", table(40));
    let setup = budgeted("budget-stale", &cap, &plan(41.0, 30));
    waits_for(&setup, HELD);
    let file = setup.dir.join("home/.cache/over9k/usage/claude.json");
    fs::write(&file, plan(41.0, 3600)).unwrap();

    still_waits(&setup, HELD);

    let (_, shown) = budget(&setup, &[]);
    assert!(
        shown.starts_with("seven_day: no fresh reading (no seven_day reading since ")
            && shown.contains("of today's ceiling of 40%; new runs wait; read by the snapshot at "),
        "{shown}"
    );
}

#[test]
fn budget_on_a_stale_reading_past_its_reset_holds_nothing() {
    let cap = format!("{}stale = \"start\"\nmax_age = \"10m\"\n", table(40));
    let reset = format!(
        r#"{{"at": {}, "seven_day": {{"used_percentage": 90, "resets_at": {}}}}}"#,
        now() - 3600,
        now() - 60
    );
    let setup = budgeted("budget-reset", &cap, &reset);

    done(&setup);
}

#[test]
fn budget_with_no_usage_file_holds_nothing() {
    let cap = format!("{}stale = \"start\"\n", table(40));
    let setup = budgeted("budget-missing", &cap, "");

    done(&setup);
}

#[test]
fn budget_set_refuses_a_bad_percent_or_a_window_with_no_cap() {
    let setup = Setup::new("budget-refused");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 40\n",
    )
    .unwrap();

    let (ok, refused) = budget(&setup, &["set", "0"]);
    assert!(!ok);
    assert!(refused.contains("\"0\" is not a ceiling"), "{refused}");
    let (ok, refused) = budget(&setup, &["set", "60", "--window", "five_hour"]);
    assert!(!ok);
    assert!(
        refused.contains("the factory has no usage cap on five_hour"),
        "{refused}"
    );
}
