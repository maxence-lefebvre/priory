use super::*;

const CAPPED: &str = "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n\n[caps.usage.seven_day]\nceiling = 60\n";

/// Starts the server with `HOME` in the test's own folder, so the snapshot file of the person who
/// runs the suite stays out of it.
fn serve(setup: &mut Setup) -> String {
    let user = setup.dir.join("user");
    fs::create_dir_all(&user).unwrap();
    let mut command = setup.command();
    command.env("HOME", user).args(["serve", &setup.factory()]);
    setup.listen(command)
}

#[test]
fn the_usage_endpoint_shows_each_accounts_reading_against_the_usage_cap() {
    let mut setup = Setup::new("usage", CAPPED);
    let home = setup.dir.join("home");
    fs::create_dir_all(home.join("usage")).unwrap();
    fs::create_dir_all(setup.dir.join("user")).unwrap();
    fs::write(
        setup.dir.join("user/.claude.json"),
        r#"{"oauthAccount": {"accountUuid": "acct-1", "accessToken": "never-shown"}}"#,
    )
    .unwrap();
    // Two minutes before PRIORY_NOW, with two days of the seven left.
    fs::write(
        home.join("usage/acct-1.json"),
        r#"{"at": 1794916680, "five_hour": null, "seven_day": {"used_percentage": 51, "resets_at": 1795089600}}"#,
    )
    .unwrap();
    let address = serve(&mut setup);

    let usage = api(&address, "/api/usage");
    let (status, refused) = post(&address, "/api/usage", "", "{}");

    assert_eq!(
        usage,
        json!({"accounts": [{
            "account": "acct-1",
            "api": false,
            "windows": [{
                "window": "seven_day",
                "used": 51.0,
                "at": "2026-11-17T11:58:00Z",
                "resets_at": "2026-11-19T12:00:00Z",
                "pace": 71.4,
                "cap": {"ceiling": 60.0, "when": null, "applies": true},
                "state": "fresh",
            }],
        }]})
    );
    assert!(!usage.to_string().contains("never-shown"), "{usage}");
    assert_eq!(status, 405, "{refused}");
}

#[test]
fn the_queue_endpoint_gives_each_usage_cap_with_its_numbers() {
    let mut setup = Setup::new(
        "usage-queue",
        &CAPPED.replace("ceiling = 60", "ceiling = 50"),
    );
    let home = setup.dir.join("home");
    fs::create_dir_all(home.join("usage")).unwrap();
    fs::create_dir_all(setup.dir.join("user")).unwrap();
    fs::write(
        setup.dir.join("user/.claude.json"),
        r#"{"oauthAccount": {"accountUuid": "acct-1"}}"#,
    )
    .unwrap();
    // Two minutes before PRIORY_NOW, a Tuesday at noon in UTC.
    fs::write(
        home.join("usage/acct-1.json"),
        r#"{"at": 1794916680, "five_hour": null, "seven_day": {"used_percentage": 51, "resets_at": 1795089600}}"#,
    )
    .unwrap();
    let user = setup.dir.join("user");
    let mut command = setup.command();
    command
        .env("HOME", user)
        .env("TZ", "UTC")
        .args(["serve", &setup.factory()]);
    let address = setup.listen(command);

    let queue = api(&address, "/api/queue");

    assert_eq!(
        queue["usage_caps"],
        json!([{
            "window": "seven_day",
            "ceiling": 50.0,
            "set_until": null,
            "next_day": "2026-11-18T00:00:00Z",
            "used": 51.0,
            "at": "2026-11-17T11:58:00Z",
            "source": null,
            "taken": "2026-11-17T11:58:00Z",
            "reset": null,
            "pending": [],
            "fresh": true,
            "holds": true,
            "line": "usage cap: seven_day at 51% of its ceiling of 50%; new runs wait for the reset on Thu 12:00",
        }])
    );
}

#[test]
fn the_usage_endpoint_lists_no_account_with_no_reading_and_no_cap() {
    let mut setup = Setup::new("usage-empty", SERVE);
    let address = serve(&mut setup);

    assert_eq!(api(&address, "/api/usage"), json!({"accounts": []}));
}

#[test]
fn the_usage_endpoint_names_each_account_of_the_runner_file_main_first() {
    let mut setup = Setup::new("usage-accounts", CAPPED);
    let (home, user) = (setup.dir.join("home"), setup.dir.join("user"));
    fs::create_dir_all(home.join("usage")).unwrap();
    fs::create_dir_all(user.join(".claude-second")).unwrap();
    fs::write(
        user.join(".claude.json"),
        r#"{"oauthAccount": {"accountUuid": "acct-1"}}"#,
    )
    .unwrap();
    fs::write(
        user.join(".claude-second/.claude.json"),
        r#"{"oauthAccount": {"accountUuid": "acct-2"}}"#,
    )
    .unwrap();
    for (account, used) in [("acct-1", 51), ("acct-2", 7)] {
        fs::write(
            home.join(format!("usage/{account}.json")),
            format!(
                r#"{{"at": 1794916680, "five_hour": null, "seven_day": {{"used_percentage": {used}, "resets_at": 1795089600}}}}"#
            ),
        )
        .unwrap();
    }
    fs::create_dir_all(setup.dir.join("factory/runners")).unwrap();
    fs::write(
        setup.dir.join("factory/runners/runner.toml"),
        "platform = { os = \"linux\" }\naccounts = [{ name = \"second\", dir = \"~/.claude-second\" }]\n",
    )
    .unwrap();
    let proc = setup.dir.join("proc");
    fs::create_dir_all(proc.join("sys/kernel")).unwrap();
    fs::write(proc.join("sys/kernel/hostname"), "runner\n").unwrap();
    let mut command = setup.command();
    command
        .env("HOME", &user)
        .env("PRIORY_PROC", &proc)
        .args(["serve", &setup.factory()]);
    let address = setup.listen(command);

    let usage = api(&address, "/api/usage");

    let shown: Vec<_> = usage["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|account| {
            (
                account["name"].clone(),
                account["account"].clone(),
                account["windows"][0]["used"].clone(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (json!("main"), json!("acct-1"), json!(51.0)),
            (json!("second"), json!("acct-2"), json!(7.0)),
        ]
    );
}
