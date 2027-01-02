//! A cloud run on another Claude account: it starts there only when that account names its own
//! cloud environment, and every later `claude` call for its session uses that account's folder.

use super::account_picks::{accounts, start};
use super::*;

/// A cloud setup whose main account is full while `second` has room, and whose runner file gives
/// `second` the cloud environment `environment`, if any. Its cloud step ends 12 s after its start.
fn full_main(name: &str, environment: Option<&str>) -> Setup {
    let workflow = CLOUD.replace(
        "effect = \"reversible\"",
        "effect = \"reversible\"\ntimeout = \"12s\"",
    );
    let setup = accounts(cloud(name, &workflow), "room", 90.0, 10.0);
    let settings = setup.dir.join("factory/factory.toml");
    let text = fs::read_to_string(&settings).unwrap();
    let text = text.replacen(
        "name = \"demo\"\n",
        "name = \"demo\"\ntrust_worktrees = true\n",
        1,
    );
    fs::write(&settings, format!("{text}{CLOUD_ON}")).unwrap();
    if let Some(id) = environment {
        let runner = setup.dir.join("factory/runners/runner.toml");
        let text = fs::read_to_string(&runner).unwrap();
        let text = text.replace(
            "ceiling = { seven_day = 60 } }",
            &format!("ceiling = {{ seven_day = 60 }}, cloud_environment = \"{id}\" }}"),
        );
        fs::write(&runner, text).unwrap();
    }
    setup
}

/// Each cloud call of the fake `claude`: `create`, its config folder and its `--settings`, or
/// `wake`, the session and its config folder.
fn cloud_calls(setup: &Setup) -> Vec<String> {
    setup
        .faked("cloud-accounts.log")
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_cloud_run_starts_on_second_while_main_is_full_and_its_session_stays_there() {
    let mut setup = full_main("cloud-on-second", Some("env_01second"));
    setup.publish(&requested(42));
    start(&mut setup);
    setup.cloud_started();
    assert_eq!(setup.rows("runs")[0][12], "second");
    setup.crash();

    start(&mut setup);

    let nudges = setup.until_wakes(1);
    assert!(nudges[0].contains("Priory has seen no push"), "{nudges:?}");
    let second = setup.dir.join("second").display().to_string();
    assert_eq!(
        cloud_calls(&setup),
        [
            format!("create {second} {{\"remote\":{{\"defaultEnvironmentId\":\"env_01second\"}}}}"),
            format!("wake session_01Fake1 {second}"),
            format!("wake session_01Fake1 {second}"),
        ]
    );
    let trusted = fs::read_to_string(setup.dir.join("second/.claude.json")).unwrap();
    assert!(trusted.contains("hasTrustDialogAccepted"), "{trusted}");

    let cancelled = setup.priory(&["cancel", "1"]);

    assert!(cancelled.status.success(), "{cancelled:?}");
    setup.until("tasks", |rows| rows[0][4] == "dropped");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(cloud_calls(&setup).len(), 3, "a cancel runs no claude");
}

#[test]
fn a_cloud_run_waits_for_main_while_no_other_account_names_its_cloud_environment() {
    let mut setup = full_main("cloud-waits-for-main", None);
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
    assert!(cloud_calls(&setup).is_empty());
}
