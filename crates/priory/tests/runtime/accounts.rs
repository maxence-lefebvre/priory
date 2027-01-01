//! A runner with a second Claude account: `priory accounts`, a probe per account, and readings
//! that never hold or release a run of the main account.

use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A probe's `rate_limit_info` at `utilization` of the seven-day window, which resets in an hour.
fn rate_limit_info(utilization: f64) -> String {
    let resets = now() + 3600;
    format!(
        r#"{{"rateLimitType": "seven_day", "resetsAt": {resets}, "status": "allowed", "unifiedWindows": {{"seven_day": {{"utilization": {utilization}}}}}}}"#
    )
}

/// A kept reading of `used` percent of the seven-day window, taken now, which resets in an hour.
fn kept(used: f64) -> String {
    format!(
        r#"{{"at": {}, "seven_day": {{"used_percentage": {used}, "resets_at": {}}}}}"#,
        now(),
        now() + 3600
    )
}

/// A factory capped at 40% of the seven-day window, whose runner file names `second` and
/// `third`, both signed in to `acct-2`, with task 42 requested. The main account's folder is the
/// setup's `claude`, signed in, and `second`'s is signed out. `kept` holds the readings the
/// daemon kept, by account id. The daemon starts with `env`, unless `env` is None.
fn runner(name: &str, kept: &[(&str, String)], env: Option<&[(&str, &str)]>) -> Setup {
    let setup = Setup::new(name);
    for folder in ["second", "third"] {
        fs::create_dir_all(setup.dir.join(folder)).unwrap();
        fs::write(
            setup.dir.join(folder).join(".claude.json"),
            r#"{"oauthAccount": {"accountUuid": "acct-2", "emailAddress": "person@example.com"}}"#,
        )
        .unwrap();
    }
    fs::create_dir_all(setup.dir.join("claude")).unwrap();
    fs::write(setup.dir.join("claude/signed-in"), "").unwrap();
    fs::create_dir_all(setup.dir.join("factory/runners")).unwrap();
    fs::write(
        setup.dir.join("factory/runners/runner.toml"),
        format!(
            "platform = {{ os = \"linux\" }}\naccounts = {{ second = \"{}\", third = \"{}/\" }}\n",
            setup.dir.join("second").display(),
            setup.dir.join("third").display()
        ),
    )
    .unwrap();
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 40\n",
    )
    .unwrap();
    let usage = setup.dir.join("home/usage");
    fs::create_dir_all(&usage).unwrap();
    for (account, reading) in kept {
        fs::write(usage.join(format!("{account}.json")), reading).unwrap();
    }
    let Some(env) = env else {
        return setup;
    };
    let mut setup = setup;
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    let home = setup.dir.join("home");
    let mut all = vec![("HOME", home.to_str().unwrap())];
    all.extend_from_slice(env);
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &all);
    setup
}

/// What `priory` prints for `args`, with the setup's HOME, once it succeeds.
fn printed(setup: &Setup, args: &[&str]) -> String {
    let out = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("HOME", setup.dir.join("home"))
        .env("TZ", "UTC")
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// Each config folder the probe ran with, once `count` probes ran.
fn probed(setup: &Setup, count: usize) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let log =
            fs::read_to_string(setup.dir.join("fake/usage-probe-dirs.log")).unwrap_or_default();
        let dirs: Vec<String> = log.lines().map(str::to_owned).collect();
        if dirs.len() >= count {
            return dirs;
        }
        assert!(
            Instant::now() < deadline,
            "{count} probes never ran: {dirs:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn accounts_lists_each_folder_signed_in_or_out_with_its_readings_and_never_its_email() {
    let setup = runner("accounts-list", &[("acct-2", kept(12.0))], None);
    let factory = setup.dir.join("factory");
    let dir = setup.dir.display().to_string();

    let text = printed(&setup, &["accounts", factory.to_str().unwrap()]);
    let json: serde_json::Value = serde_json::from_str(&printed(
        &setup,
        &["accounts", factory.to_str().unwrap(), "--json"],
    ))
    .unwrap();

    let at = |line: &str| line.rsplit_once(" at ").map(|(head, _)| head.to_owned());
    let lines: Vec<String> = text
        .lines()
        .map(|line| at(line).unwrap_or_else(|| line.to_owned()))
        .collect();
    assert_eq!(
        lines,
        [
            "account\tfolder\tsigned in\treadings".to_owned(),
            format!("main\t{dir}/claude\tyes\tnone"),
            format!("second\t{dir}/second\tno\tseven_day 12.0%"),
            format!("third\t{dir}/third/\tno\tthose of second"),
            "third is signed in to the same account as second: one set of readings shows for both"
                .to_owned(),
        ]
    );
    assert_eq!(json["accounts"][1]["name"], "second");
    assert_eq!(json["accounts"][1]["signed_in"], false);
    assert_eq!(json["accounts"][1]["windows"][0]["used"], 12.0);
    assert_eq!(json["accounts"][0]["signed_in"], true);
    for shown in [&text, &json.to_string()] {
        assert!(!shown.contains("person@example.com"), "{shown}");
        assert!(!shown.contains("Example Org"), "{shown}");
    }
    let asked = fs::read_to_string(setup.dir.join("fake/auth-status.log")).unwrap();
    assert!(asked.contains(&format!("{dir}/second\n")), "{asked}");
}

#[test]
fn another_account_s_low_reading_never_starts_a_run_the_main_account_holds() {
    let setup = runner("accounts-main-holds", &[("default", kept(90.0))], Some(&[]));
    fs::write(
        setup.dir.join("second/rate-limit-info"),
        rate_limit_info(0.10),
    )
    .unwrap();
    fs::write(
        setup.dir.join("fake/rate-limit-info"),
        rate_limit_info(0.90),
    )
    .unwrap();
    let dir = setup.dir.display().to_string();

    let dirs = probed(&setup, 2);
    // Ticks run every second or so: a probe of third, or a second one of either, would show here.
    std::thread::sleep(Duration::from_secs(5));

    let reason = setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[7].starts_with("waits: usage cap"))
    })[0][7]
        .clone();
    assert_eq!(
        reason,
        "waits: usage cap: seven_day at 90% of its ceiling of 40%"
    );
    assert_eq!(dirs, [format!("{dir}/claude"), format!("{dir}/second")]);
    assert_eq!(probed(&setup, 2).len(), 2);
    let second = fs::read_to_string(setup.dir.join("home/usage/acct-2.json")).unwrap();
    assert!(second.contains(r#""used_percentage":10.0"#), "{second}");
    let budget = printed(
        &setup,
        &["budget", setup.dir.join("factory").to_str().unwrap()],
    );
    let blocks: Vec<&str> = budget
        .lines()
        .map(|line| line.split(" of today's").next().unwrap())
        .collect();
    assert_eq!(
        blocks,
        [
            "main:",
            "  seven_day: 90% used",
            "second:",
            "  seven_day: 10% used",
            "third is signed in to the same account as second: one set of readings shows for both",
        ]
    );
}

#[test]
fn another_account_s_high_reading_never_holds_a_run_of_the_main_account() {
    let setup = runner("accounts-main-starts", &[("acct-2", kept(90.0))], Some(&[]));
    fs::write(
        setup.dir.join("fake/rate-limit-info"),
        rate_limit_info(0.12),
    )
    .unwrap();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
}

#[test]
fn with_a_token_set_the_daemon_probes_only_the_main_account_and_accounts_says_why() {
    let setup = runner(
        "accounts-token",
        &[("default", kept(90.0))],
        Some(&[("CLAUDE_CODE_OAUTH_TOKEN", "not-a-token")]),
    );
    fs::write(
        setup.dir.join("fake/rate-limit-info"),
        rate_limit_info(0.90),
    )
    .unwrap();
    let dir = setup.dir.display().to_string();

    let dirs = probed(&setup, 1);
    std::thread::sleep(Duration::from_secs(5));
    let text = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("HOME", setup.dir.join("home"))
        .env("ANTHROPIC_API_KEY", "not-a-key")
        .args(["accounts", setup.dir.join("factory").to_str().unwrap()])
        .output()
        .unwrap();

    assert_eq!(dirs, [format!("{dir}/claude")]);
    assert_eq!(probed(&setup, 1).len(), 1);
    let text = String::from_utf8(text.stdout).unwrap();
    assert_eq!(
        text.lines().last(),
        Some(
            "ANTHROPIC_API_KEY is set, so every config folder would read one account: only main is probed"
        ),
        "{text}"
    );
}
