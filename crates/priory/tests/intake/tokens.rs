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

/// A factory with only `github_tokens` and a review request trigger for `sam`, whose fake `gh`
/// logs the token of each call and answers the search with `search.json`.
fn review_tokens(name: &str, tokens: &str, trigger: &str) -> (Setup, PathBuf) {
    let setup = Setup::new(name, &[]);
    fs::remove_file(setup.dir.join("factory/triggers/agent-label.toml")).unwrap();
    write(
        &setup.dir.join("factory/factory.toml"),
        &format!("name = \"demo\"\n\n[intake]\ngithub_tokens = {tokens}\n"),
    );
    write(&setup.dir.join("factory/triggers/review.toml"), trigger);
    let log = setup.dir.join("tokens.log");
    let search = setup.dir.join("search.json");
    let reviews =
        json!({ "data": { "repository": { "pullRequest": { "reviews": { "nodes": [] } } } } });
    Setup::fake_gh(
        &setup.dir,
        &format!(
            "#!/bin/sh\necho \"$GH_TOKEN $*\" >> '{}'\ncase \"$*\" in\n  *search/issues*) cat '{}' ;;\n  *graphql*) echo '{reviews}' ;;\n  *) echo '[]' ;;\nesac\n",
            log.display(),
            search.display()
        ),
    );
    (setup, log)
}

/// The search's answer: `pulls`, each `owner/name` and number.
fn searched(setup: &Setup, pulls: &[(&str, u64)]) {
    let items: Vec<serde_json::Value> = pulls
        .iter()
        .map(|(repo, number)| {
            json!({
                "number": number,
                "title": "Tidy the parser",
                "html_url": format!("https://github.com/{repo}/pull/{number}"),
                "repository_url": format!("https://api.github.com/repos/{repo}"),
                "user": { "login": "alice" },
            })
        })
        .collect();
    let answer = json!({ "total_count": items.len(), "incomplete_results": false, "items": items });
    write(&setup.dir.join("search.json"), &answer.to_string());
}

/// The tokens of the logged calls whose arguments contain `part`.
fn tokens_of<'a>(log: &'a str, part: &str) -> BTreeSet<&'a str> {
    log.lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(_, args)| args.contains(part))
        .map(|(token, _)| token)
        .collect()
}

#[test]
fn a_review_request_search_runs_with_the_reviewers_own_token() {
    let trigger = "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"sam\"\nteams = [\"other/core\"]\nworkflow = \"implement\"\n";
    let (setup, log) = review_tokens(
        "review-tokens-reviewer",
        "{ Sam = \"TOKEN_SAM\", acme = \"TOKEN_A\" }",
        trigger,
    );
    let poll = || {
        setup
            .command()
            .env_remove("GH_TOKEN")
            .env("TOKEN_SAM", "marker-sam")
            .env("TOKEN_A", "marker-a")
            .output()
            .unwrap()
    };
    searched(&setup, &[("acme/app", 7), ("other/lib", 8)]);
    let first = poll();
    // Both requests leave, so the intake reads the reviews of each.
    searched(&setup, &[]);
    let second = poll();

    let log = fs::read_to_string(&log).unwrap();
    assert_eq!(
        tokens_of(&log, "search/issues"),
        BTreeSet::from(["marker-sam"]),
        "{log}"
    );
    assert!(
        log.contains("team-review-requested%3Aother%2Fcore"),
        "{log}"
    );
    assert_eq!(
        tokens_of(&log, "owner=acme"),
        BTreeSet::from(["marker-a"]),
        "{log}"
    );
    assert_eq!(
        tokens_of(&log, "owner=other"),
        BTreeSet::from(["marker-sam"]),
        "{log}"
    );
    for output in [first, second] {
        succeeded(&output);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("marker-"), "{stderr}");
    }
    assert!(!setup.desk().to_string().contains("marker-"));
}

#[test]
fn a_review_request_trigger_names_the_owner_whose_token_searches() {
    let trigger = "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"sam\"\nowner = \"acme\"\nworkflow = \"implement\"\n";
    let (setup, log) = review_tokens(
        "review-tokens-owner",
        "{ acme = \"TOKEN_A\", sam = \"TOKEN_SAM\" }",
        trigger,
    );
    searched(&setup, &[("acme/app", 7)]);

    let output = setup
        .command()
        .env_remove("GH_TOKEN")
        .env("TOKEN_A", "marker-a")
        .env("TOKEN_SAM", "marker-sam")
        .output()
        .unwrap();

    succeeded(&output);
    let log = fs::read_to_string(&log).unwrap();
    assert_eq!(
        tokens_of(&log, "search/issues"),
        BTreeSet::from(["marker-a"]),
        "{log}"
    );
}

#[test]
fn a_watched_repository_without_a_token_reads_with_the_review_owner_that_lists_it() {
    let trigger = "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"sam\"\nowner = \"acme\"\nrepos = [\"Other/Lib\"]\nworkflow = \"implement\"\n";
    let (setup, log) = review_tokens("review-tokens-watch", "{ acme = \"TOKEN_A\" }", trigger);
    searched(&setup, &[]);
    let poll = || {
        let output = setup
            .command()
            .env_remove("PRIORY_DB")
            .env("GH_TOKEN", "ambient")
            .env("TOKEN_A", "marker-a")
            .output()
            .unwrap();
        succeeded(&output);
    };
    poll();
    // A runner's waits on a repository the trigger lists and on one it does not.
    let watch = Message::new(
        "priory.watch.posted",
        json!({
            "runner": "desktop",
            "watches": [
                { "resource": "github:other/lib#7", "since": "2026-11-17T10:00:00Z", "rank": 0 },
                { "resource": "github:third/app#3", "since": "2026-11-17T10:00:00Z", "rank": 1 }
            ]
        }),
    );
    Bus::open(&setup.dir.join("bus.db"))
        .unwrap()
        .publish("factory.intake", &watch)
        .unwrap();

    poll();

    let log = fs::read_to_string(&log).unwrap();
    for (owner, marker) in [("other", "marker-a"), ("third", "ambient")] {
        let mut tokens = tokens_of(&log, &format!("repos/{owner}/"));
        tokens.extend(tokens_of(&log, &format!("owner={owner}")));
        assert_eq!(tokens, BTreeSet::from([marker]), "{owner}: {log}");
    }
}

#[test]
fn a_gh_call_sees_only_its_own_owners_token_variable() {
    let setup = Setup::new("github-tokens-scope", &[]);
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[intake]\ngithub_tokens = { acme = \"TOKEN_A\", other = \"TOKEN_B\" }\n",
    );
    write(
        &setup.dir.join("factory/triggers/agent-label.toml"),
        &TRIGGER.replace("owner/repo", "acme/app"),
    );
    write(
        &setup.dir.join("factory/triggers/unlisted.toml"),
        &TRIGGER.replace("owner/repo", "third/app"),
    );
    let log = setup.dir.join("names.log");
    // The script logs the names it sees, never a value.
    Setup::fake_gh(
        &setup.dir,
        &format!(
            "#!/bin/sh\nfor name in GH_TOKEN PATH HOME TOKEN_A TOKEN_B GITHUB_TOKEN GH_ENTERPRISE_TOKEN GITHUB_ENTERPRISE_TOKEN; do\n  if printenv \"$name\" > /dev/null; then printf '%s ' \"$name\" >> '{log}'; fi\ndone\necho \"| $*\" >> '{log}'\necho '[]'\n",
            log = log.display()
        ),
    );

    let output = setup
        .command()
        .env_remove("PRIORY_DB")
        .env("GH_TOKEN", "ambient")
        .env("TOKEN_A", "marker-a")
        .env("TOKEN_B", "marker-b")
        .env("GITHUB_TOKEN", "marker-github")
        .env("GH_ENTERPRISE_TOKEN", "marker-enterprise")
        .output()
        .unwrap();
    succeeded(&output);

    let log = fs::read_to_string(&log).unwrap();
    for (owner, seen) in [
        ("acme", "GH_TOKEN PATH HOME"),
        // An owner with no entry keeps the intake's own tokens, and sees no owner's variable.
        (
            "third",
            "GH_TOKEN PATH HOME GITHUB_TOKEN GH_ENTERPRISE_TOKEN",
        ),
    ] {
        let calls: Vec<&str> = log
            .lines()
            .filter(|line| line.contains(&format!("repos/{owner}/")))
            .collect();
        assert!(!calls.is_empty(), "{log}");
        for call in calls {
            let (names, _) = call.split_once('|').unwrap();
            assert_eq!(names.trim(), seen, "{log}");
        }
    }
}

#[test]
fn on_an_enterprise_host_a_gh_call_gets_its_owners_token_as_the_enterprise_token() {
    let setup = Setup::new("github-tokens-enterprise", &[]);
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[intake]\ngithub_tokens = { acme = \"TOKEN_A\" }\n",
    );
    write(
        &setup.dir.join("factory/triggers/agent-label.toml"),
        &TRIGGER.replace("owner/repo", "acme/app"),
    );
    let log = setup.dir.join("enterprise.log");
    // The script logs whether each variable holds the owner's token, never a value.
    Setup::fake_gh(
        &setup.dir,
        &format!(
            "#!/bin/sh\nfor name in GH_TOKEN GH_ENTERPRISE_TOKEN GITHUB_ENTERPRISE_TOKEN; do\n  [ \"$(printenv \"$name\")\" = marker-a ] && printf '%s ' \"$name\" >> '{log}'\ndone\necho \"| $*\" >> '{log}'\necho '[]'\n",
            log = log.display()
        ),
    );

    let output = setup
        .command()
        .env_remove("PRIORY_DB")
        .env("GH_HOST", "ghe.example.com")
        .env("GH_ENTERPRISE_TOKEN", "ambient")
        .env("TOKEN_A", "marker-a")
        .output()
        .unwrap();
    succeeded(&output);

    let log = fs::read_to_string(&log).unwrap();
    let calls: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("repos/acme/"))
        .collect();
    assert!(!calls.is_empty(), "{log}");
    for call in calls {
        let (names, _) = call.split_once('|').unwrap();
        assert_eq!(names.trim(), "GH_TOKEN GH_ENTERPRISE_TOKEN", "{log}");
    }
}

#[test]
fn an_explicit_fallback_wins_over_the_review_owner_that_lists_the_repository() {
    let review = |reviewer: &str, owner: &str| {
        format!(
            "source = \"github\"\non = \"pull_request.review_requested\"\nreviewer = \"{reviewer}\"\nowner = \"{owner}\"\nrepos = [\"acme/app\", \"other/lib\"]\nworkflow = \"implement\"\n"
        )
    };
    let (setup, log) = review_tokens(
        "review-tokens-fallback",
        "{ acme = \"TOKEN_A\", bob = \"TOKEN_B\" }",
        &review("sam", "acme"),
    );
    // `review` sorts first, so acme is the review owner of both listed repositories.
    write(
        &setup.dir.join("factory/triggers/z-bob.toml"),
        &review("kim", "bob"),
    );
    let poll = || {
        let output = setup
            .command()
            .env_remove("GH_TOKEN")
            .env("TOKEN_A", "marker-a")
            .env("TOKEN_B", "marker-b")
            .output()
            .unwrap();
        succeeded(&output);
    };
    searched(&setup, &[("acme/app", 7), ("other/lib", 8)]);
    poll();
    // Both requests leave, so each trigger reads the reviews of each.
    searched(&setup, &[]);
    poll();

    let log = fs::read_to_string(&log).unwrap();
    let read = |owner: &str, reviewer: &str| -> BTreeSet<&str> {
        log.lines()
            .filter_map(|line| line.split_once(' '))
            .filter(|(_, args)| {
                args.contains(&format!("owner={owner} "))
                    && args.contains(&format!("author={reviewer} "))
            })
            .map(|(token, _)| token)
            .collect()
    };
    assert_eq!(read("other", "kim"), BTreeSet::from(["marker-b"]), "{log}");
    assert_eq!(read("other", "sam"), BTreeSet::from(["marker-a"]), "{log}");
    // A repository with its own entry keeps it over the search's token.
    assert_eq!(read("acme", "kim"), BTreeSet::from(["marker-a"]), "{log}");
}

#[test]
fn an_intake_without_its_own_token_reads_an_unlisted_owners_repository_with_a_listed_token() {
    let setup = Setup::new("borrowed-token", &[]);
    write(
        &setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[intake]\ngithub_tokens = { zeta = \"TOKEN_Z\", acme = \"TOKEN_A\" }\n",
    );
    write(
        &setup.dir.join("factory/triggers/agent-label.toml"),
        &TRIGGER.replace("owner/repo", "acme/app"),
    );
    let log = setup.dir.join("tokens.log");
    // No stored login: `gh auth token` fails, as on an intake that only has installation tokens.
    Setup::fake_gh(
        &setup.dir,
        &format!(
            "#!/bin/sh\n[ \"$1 $2\" = 'auth token' ] && exit 1\necho \"$GH_TOKEN $*\" >> '{}'\necho '[]'\n",
            log.display()
        ),
    );
    let poll = || {
        let output = setup
            .command()
            .env_remove("PRIORY_DB")
            .env_remove("GH_TOKEN")
            .env_remove("GITHUB_TOKEN")
            .env("TOKEN_A", "marker-a")
            .env("TOKEN_Z", "marker-z")
            .output()
            .unwrap();
        succeeded(&output);
    };
    poll();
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
    let mut tokens = tokens_of(&log, "repos/other/");
    tokens.extend(tokens_of(&log, "owner=other"));
    assert_eq!(tokens, BTreeSet::from(["marker-a"]), "{log}");
}
