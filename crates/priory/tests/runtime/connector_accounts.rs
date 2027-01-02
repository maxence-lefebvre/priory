//! An agent that names connectors, under `[accounts] pick = "room"`: its run may start on an
//! account whose runner file entry lists each connector, and the check asks that account.

use super::account_picks::{accounts, start};
use super::*;

/// `accounts` with main full, second at 10%, and the implementer naming `Linear`. Second's entry
/// lists `listed`, and its claude.ai account has `has`, one server a line.
fn setup(name: &str, listed: Option<&str>, has: &str) -> Setup {
    let setup = accounts(Setup::new(name), "room", 90.0, 10.0);
    let agent = setup.dir.join("factory/agents/implementer/agent.md");
    let text = fs::read_to_string(&agent).unwrap();
    fs::write(
        &agent,
        text.replacen("model = ", "connectors = [\"Linear\"]\nmodel = ", 1),
    )
    .unwrap();
    if let Some(listed) = listed {
        let runner = setup.dir.join("factory/runners/runner.toml");
        let text = fs::read_to_string(&runner).unwrap();
        fs::write(
            &runner,
            text.replacen(
                "ceiling = { seven_day = 60 } }",
                &format!("ceiling = {{ seven_day = 60 }}, connectors = {listed} }}"),
                1,
            ),
        )
        .unwrap();
    }
    fs::write(setup.dir.join("second/connectors"), has).unwrap();
    fs::write(setup.dir.join("fake/connectors"), "claude.ai Linear\n").unwrap();
    setup
}

fn log(setup: &Setup, name: &str) -> Vec<String> {
    fs::read_to_string(setup.dir.join("fake").join(name))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_run_starts_on_second_when_it_lists_and_has_the_connector_and_asks_second() {
    let mut setup = setup(
        "connectors-second",
        Some("[\"Linear\"]"),
        "claude.ai Linear\n",
    );
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    start(&mut setup);
    let second = format!("{}/second", setup.dir.display());

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    assert_eq!(setup.rows("runs")[0][12], "second");
    assert_eq!(
        log(&setup, "config-dirs.log"),
        std::slice::from_ref(&second)
    );
    assert_eq!(log(&setup, "mcp-get-dirs.log"), [second.clone(), second]);
}

#[test]
fn a_connector_missing_on_second_leaves_the_task_waiting_for_main_without_a_new_lookup() {
    let mut setup = setup(
        "connectors-missing",
        Some("[\"Linear\"]"),
        "claude.ai Figma\n",
    );
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    start(&mut setup);

    let reason = setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[7].contains("second: connector Linear"))
    })[0][7]
        .clone();
    assert!(
        reason.starts_with("waits: usage cap: no account this run may use has room: main: seven_day at 90% of its ceiling of 40%;"),
        "{reason}"
    );
    assert!(
        reason.contains(
            "which the claude.ai account that claude signs in with on this runner does not have"
        ),
        "{reason}"
    );
    let lookups = log(&setup, "mcp-get.log").len();
    std::thread::sleep(std::time::Duration::from_secs(3));
    let task = &setup.rows("tasks")[0];
    assert_ne!(task[4], "blocked", "{task:?}");
    assert_eq!(
        log(&setup, "mcp-get.log").len(),
        lookups,
        "second is not asked again"
    );
    assert!(log(&setup, "config-dirs.log").is_empty());
    let factory = setup.dir.join("factory");
    let out = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("HOME", setup.dir.join("home"))
        .args(["accounts", factory.to_str().unwrap()])
        .output()
        .unwrap();
    let listed = String::from_utf8(out.stdout).unwrap();
    assert!(
        listed.contains("second skips runs that name connector Linear until"),
        "{listed}"
    );
}

#[test]
fn main_s_found_connector_never_counts_for_second() {
    let mut setup = setup(
        "connectors-per-account",
        Some("[\"Linear\"]"),
        "claude.ai Linear\n",
    );
    reading_main(&setup, 10.0);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    start(&mut setup);
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    reading_main(&setup, 90.0);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(43));
    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[4] == "done")
    });

    let (main, second) = (
        format!("{}/claude", setup.dir.display()),
        format!("{}/second", setup.dir.display()),
    );
    assert_eq!(
        log(&setup, "mcp-get-dirs.log"),
        [main.as_str(), &main, &second, &second]
    );
    assert_eq!(setup.rows("runs")[1][12], "second");
}

#[test]
fn without_the_key_a_connector_run_waits_for_main() {
    let mut setup = setup("connectors-unlisted", None, "claude.ai Linear\n");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    start(&mut setup);

    let reason = setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[7].starts_with("waits: usage cap"))
    })[0][7]
        .clone();
    assert_eq!(
        reason,
        "waits: usage cap: seven_day at 90% of its ceiling of 40%"
    );
    assert!(log(&setup, "config-dirs.log").is_empty());
    assert!(log(&setup, "mcp-get.log").is_empty());
}

/// Sets main's seven-day reading to `used` percent.
fn reading_main(setup: &Setup, used: f64) {
    super::account_picks::reading(
        setup,
        "default",
        &setup.dir.join("fake/rate-limit-info"),
        used,
    );
}
