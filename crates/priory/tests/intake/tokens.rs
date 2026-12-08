use super::*;

#[test]
fn log_intake_role_prints_the_roles_sql_and_refuses_a_name_that_is_no_identifier() {
    let printed = harness::priory()
        .args(["log", "intake-role", "priory_intake"])
        .output()
        .unwrap();
    assert!(printed.status.success());
    let sql = String::from_utf8(printed.stdout).unwrap();
    assert_eq!(
        sql.trim_end(),
        priory_intake::log::sql::intake_role("priory_intake")
            .unwrap()
            .trim_end()
    );
    assert!(sql.contains("CREATE ROLE priory_intake LOGIN"));

    let refused = harness::priory()
        .args(["log", "intake-role", "x; DROP TABLE y"])
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("is no role name"));
}

#[test]
fn log_intake_role_refuses_a_name_whose_policy_names_postgres_would_cut() {
    let refused = harness::priory()
        .args(["log", "intake-role", &"r".repeat(50)])
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("longer than 49 bytes"));
    let longest = harness::priory()
        .args(["log", "intake-role", &"r".repeat(49)])
        .output()
        .unwrap();
    assert!(longest.status.success());
}

#[test]
fn each_owner_is_read_with_its_own_token_for_a_trigger_and_for_a_watch() {
    let setup = Setup::new("github-tokens", &[]);
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[intake]\ngithub_tokens = { acme = \"TOKEN_A\", other = \"TOKEN_B\" }\n",
    );
    write(
        &setup.dir.join("factory/triggers/agent-label.toml"),
        &TRIGGER.replace("owner/repo", "acme/app"),
    );
    let log = setup.dir.join("tokens.log");
    Setup::fake_gh(
        &setup.dir,
        &format!(
            "#!/bin/sh\necho \"$GH_TOKEN $*\" >> '{}'\necho '[]'\n",
            log.display()
        ),
    );
    // Without a state file, the intake polls the waits the runners post.
    let poll = || {
        let output = setup
            .command()
            .env_remove("PRIORY_DB")
            .env("GH_TOKEN", "ambient")
            .env("TOKEN_A", "marker-a")
            .env("TOKEN_B", "marker-b")
            .output()
            .unwrap();
        succeeded(&output);
    };
    poll();
    // A runner's wait on a pull request of a repository no trigger polls.
    let watch = Message::new(
        "priory.watch.posted",
        json!({
            "runner": "desktop",
            "watches": [{ "resource": "github:other/lib#7", "since": "2026-11-17T10:00:00Z", "rank": 0 }]
        }),
    );
    Bus::open(&setup.dir.join("bus.db"))
        .unwrap()
        .publish("factory.intake", &watch)
        .unwrap();

    poll();

    let log = fs::read_to_string(&log).unwrap();
    let calls: Vec<(&str, &str)> = log
        .lines()
        .filter_map(|line| line.split_once(' '))
        .collect();
    for (owner, marker) in [("acme", "marker-a"), ("other", "marker-b")] {
        let tokens: BTreeSet<&str> = calls
            .iter()
            .filter(|(_, args)| {
                args.contains(&format!("repos/{owner}/"))
                    || args.contains(&format!("owner={owner}"))
            })
            .map(|(token, _)| *token)
            .collect();
        assert_eq!(tokens, BTreeSet::from([marker]), "{owner}: {log}");
    }
}

#[test]
fn a_token_file_is_read_again_at_each_call() {
    let setup = Setup::new("github-tokens-file", &[]);
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[intake]\ngithub_tokens = { owner = \"TOKEN_OWNER\" }\n",
    );
    let file = setup.dir.join("owner.token");
    write(&file, "first\n");
    let log = setup.dir.join("tokens.log");
    // Each call rotates the token, as a GitHub App token's refresher would between polls.
    Setup::fake_gh(
        &setup.dir,
        &format!(
            "#!/bin/sh\necho \"$GH_TOKEN\" >> '{}'\necho rotated > '{}'\necho '[]'\n",
            log.display(),
            file.display()
        ),
    );

    let output = setup
        .command()
        .env("TOKEN_OWNER", format!("@{}", file.display()))
        .output()
        .unwrap();

    succeeded(&output);
    let log = fs::read_to_string(&log).unwrap();
    let tokens: Vec<&str> = log.lines().collect();
    assert!(tokens.len() > 1, "{log}");
    assert_eq!(tokens[0], "first");
    assert!(tokens[1..].iter().all(|token| *token == "rotated"), "{log}");
}

#[test]
fn an_unset_token_variable_fails_the_poll_and_names_the_variable_in_the_health() {
    let setup = Setup::new("github-tokens-unset", &[]);
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[intake]\ngithub_tokens = { owner = \"TOKEN_MISSING\" }\n",
    );

    let output = setup.intake_at(&minutes_ago(0));

    assert_eq!(output.status.code(), Some(1));
    let error = format!(
        "gh api {EVENTS_PATH}: the GitHub token of `owner`: `TOKEN_MISSING` is unset or empty"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(&error),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let banner = setup.desk()["intake"].as_str().unwrap().to_owned();
    assert!(banner.ends_with(&format!(": {error}")), "{banner}");
}
