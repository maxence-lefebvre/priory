use super::*;

#[test]
fn a_filter_window_names_its_timezone_in_a_factory_of_several_runners() {
    let runner = format!(
        "{RUNNER}\n[[filters]]\nmatch = \"!project=oss\"\nwhen = {{ hours = \"08:00-18:00\" }}\n"
    );
    let mut files = with("runners/server.toml", RUNNER);
    files.retain(|(path, _)| *path != "runners/desktop.toml");
    files.push(("runners/desktop.toml", &runner));

    let several = check(&factory("filter-zone-several", &files));
    files.retain(|(path, _)| *path != "runners/server.toml");
    let one = check(&factory("filter-zone-one", &files));

    assert_eq!(
        (several.code, several.stderr.as_str()),
        (
            1,
            "runners/desktop.toml:2: filter `!project=oss` has a window with no `timezone`, which a factory of 2 runners needs\n"
        )
    );
    assert_eq!(one.code, 0, "{}", one.stderr);
}

#[test]
fn trigger_labels_and_runner_filters_pass_and_each_bad_one_names_its_line() {
    let trigger = format!("{TRIGGER}labels = {{ project = \"oss\" }}\n");
    let runner = format!(
        "{RUNNER}\n[[filters]]\nmatch = \"!project=oss\"\n\
         when = {{ days = [\"mon\", \"fri\"], hours = \"08:00-18:00\", timezone = \"Europe/Paris\" }}\n"
    );
    let mut files = with("triggers/agent-label.toml", &trigger);
    files.retain(|(path, _)| *path != "runners/desktop.toml");
    files.push(("runners/desktop.toml", &runner));
    let outcome = check(&factory("filters-valid", &files));
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);

    let cases = [
        (
            "triggers/agent-label.toml",
            "\"oss\" }",
            "\"o s\" }",
            "triggers/agent-label.toml:8:10: label project has value \"o s\": use letters, digits, `_`, `.`, `:`, `/` or `-`\n",
        ),
        (
            "runners/desktop.toml",
            "\"!project=oss\"",
            "\"project\"",
            "runners/desktop.toml:3:9: \"project\" is not a match such as \"project=oss\" or \"!project=oss\"\n",
        ),
        (
            "runners/desktop.toml",
            "\"08:00-18:00\"",
            "\"8am-6pm\"",
            "runners/desktop.toml:4:41: \"8am-6pm\" is not hours such as \"08:00-18:00\"\n",
        ),
        (
            "runners/desktop.toml",
            "\"fri\"",
            "\"fry\"",
            "runners/desktop.toml:4:17: \"fry\" is not a day: use mon, tue, wed, thu, fri, sat or sun\n",
        ),
        (
            "runners/desktop.toml",
            "[\"mon\", \"fri\"]",
            "\"mon-fri\"",
            "runners/desktop.toml:4:17: `days` is not a list such as [\"mon\", \"fri\"]\n",
        ),
        (
            "runners/desktop.toml",
            "Europe/Paris",
            "Europe/Atlantis",
            "runners/desktop.toml:4:67: \"Europe/Atlantis\" is not a time zone such as \"Europe/Paris\"\n",
        ),
    ];
    for (index, (path, from, to, error)) in cases.into_iter().enumerate() {
        let (trigger, runner) = match path {
            "triggers/agent-label.toml" => (trigger.replace(from, to), runner.clone()),
            _ => (trigger.clone(), runner.replace(from, to)),
        };
        let mut files = with("triggers/agent-label.toml", &trigger);
        files.retain(|(path, _)| *path != "runners/desktop.toml");
        files.push(("runners/desktop.toml", &runner));
        let outcome = check(&factory(&format!("filters-bad-{index}"), &files));
        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (1, error),
            "{to:?}"
        );
    }
}

#[test]
fn github_tokens_maps_github_owners_to_variable_names() {
    let settings = "name = \"demo\"\n\n[intake]\ngithub_tokens = { acme = \"GH_TOKEN_ACME\", \"-bad\" = \"GH_TOKEN_BAD\", other = \"1-TOKEN\" }\ngithub_login = \"sam/x\"\nhost = \"-runner\"\n";

    let outcome = check(&factory(
        "github-tokens-refused",
        &with("factory.toml", settings),
    ));

    assert_eq!(outcome.code, 1);
    for problem in [
        "`[intake] github_tokens` names `-bad`: a GitHub owner, such as `acme`\n",
        "`[intake] github_tokens.other` is `1-TOKEN`: an environment variable name, such as `GH_TOKEN_ACME`\n",
        "`[intake] github_login` is `sam/x`: a GitHub login, such as `octocat`\n",
        "`[intake] host` is `-runner`: a host name, such as `diocese`\n",
    ] {
        assert!(outcome.stderr.contains(problem), "{}", outcome.stderr);
    }
}

#[test]
fn github_tokens_refuses_the_variables_gh_reads_for_every_call() {
    let names = [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "GITHUB_ENTERPRISE_TOKEN",
    ];
    let entries: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(index, name)| format!("owner{index} = \"{name}\""))
        .collect();
    let settings = format!(
        "name = \"demo\"\n\n[intake]\ngithub_tokens = {{ {} }}\n",
        entries.join(", ")
    );

    let outcome = check(&factory(
        "github-tokens-gh-variables",
        &with("factory.toml", &settings),
    ));

    assert_eq!(outcome.code, 1);
    for (index, name) in names.iter().enumerate() {
        let problem = format!(
            "`[intake] github_tokens.owner{index}` is `{name}`, which `gh` reads for every call: name a variable of its own, such as `GH_TOKEN_ACME`\n"
        );
        assert!(outcome.stderr.contains(&problem), "{}", outcome.stderr);
    }
}

#[test]
fn github_tokens_owners_that_differ_only_in_case_are_refused() {
    let settings = "name = \"demo\"\n\n[intake]\ngithub_tokens = { Acme = \"GH_TOKEN_ONE\", acme = \"GH_TOKEN_TWO\" }\n";

    let outcome = check(&factory(
        "github-tokens-case",
        &with("factory.toml", settings),
    ));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.contains(
            "`[intake] github_tokens` names `Acme` and `acme`, which differ only in case: GitHub owners match without case, so keep one\n"
        ),
        "{}",
        outcome.stderr
    );
}

#[test]
fn an_unset_github_token_variable_is_a_warning() {
    let settings =
        "name = \"demo\"\n\n[intake]\ngithub_tokens = { acme = \"GH_TOKEN_TEST_UNSET\" }\n";
    let dir = factory("github-tokens-unset", &with("factory.toml", settings));

    let outcome = check(&dir);

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(
        outcome.stderr,
        "warning: factory.toml:3: `[intake] github_tokens.acme` names `GH_TOKEN_TEST_UNSET`, which is unset or empty here: the intake fails the polls of `acme`'s repositories without it\n"
    );
    let set = harness::priory()
        .arg("check")
        .arg(&dir)
        .env("GH_TOKEN_TEST_UNSET", "x")
        .output()
        .unwrap();
    assert!(set.status.success());
    assert_eq!(String::from_utf8_lossy(&set.stderr), "");
}

#[test]
fn a_machine_the_factory_does_not_name_as_the_intake_host_gets_no_token_warning() {
    let settings = "name = \"demo\"\n\n[intake]\nhost = \"diocese-elsewhere\"\ngithub_tokens = { acme = \"GH_TOKEN_TEST_UNSET\" }\n";

    let outcome = check(&factory(
        "github-tokens-elsewhere",
        &with("factory.toml", settings),
    ));

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(outcome.stderr, "");
}

#[test]
fn linear_blocker_closes_takes_closed_or_released() {
    let settings = "name = \"demo\"\n\n[intake]\nlinear_blocker_closes = \"merged\"\n";

    let outcome = check(&factory(
        "linear-blocker-closes-refused",
        &with("factory.toml", settings),
    ));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome
            .stderr
            .contains("unknown variant `merged`, expected `closed` or `released`"),
        "{}",
        outcome.stderr
    );
    let released = "name = \"demo\"\n\n[intake]\nlinear_blocker_closes = \"released\"\n";
    let outcome = check(&factory(
        "linear-blocker-closes-released",
        &with("factory.toml", released),
    ));
    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn a_runner_file_s_accounts_refuse_main_a_name_or_folder_twice_and_a_relative_folder() {
    let runner = |accounts: &str| format!("{RUNNER}\naccounts = [{accounts}]\n");
    let refused = |name: &str, accounts: &str| {
        let outcome = check(&factory(
            name,
            &with("runners/desktop.toml", &runner(accounts)),
        ));
        assert_eq!(outcome.code, 1, "{}", outcome.stderr);
        outcome.stderr
    };

    let main = refused(
        "accounts-main",
        r#"{ name = "main", dir = "~/.claude-main" }"#,
    );
    let names = refused(
        "accounts-names",
        r#"{ name = "second", dir = "~/.claude-a" }, { name = "second", dir = "~/.claude-b" }"#,
    );
    let shared = refused(
        "accounts-shared",
        r#"{ name = "second", dir = "~/.claude-second" }, { name = "third", dir = "~/.claude-second/" }"#,
    );
    let relative = refused(
        "accounts-relative",
        r#"{ name = "second", dir = ".claude-second" }, { name = "third", dir = "" }"#,
    );
    let apart = check(&factory(
        "accounts-apart",
        &with(
            "runners/desktop.toml",
            &runner(
                r#"{ name = "second", dir = "~/.claude-second" }, { name = "third", dir = "/srv/claude-third" }"#,
            ),
        ),
    ));

    assert_eq!(
        main,
        "runners/desktop.toml:2: `accounts` names `main`, which is the daemon's own account and needs no entry\n"
    );
    assert_eq!(
        names,
        "runners/desktop.toml:2: `accounts` names `second` twice: give each account its own name\n"
    );
    assert_eq!(
        shared,
        "runners/desktop.toml:2: `accounts` gives `second` and `third` one folder, ~/.claude-second/: give each account its own\n"
    );
    assert_eq!(
        relative,
        "runners/desktop.toml:2: `accounts` gives `second` the folder \".claude-second\": give `~/` and a path, or an absolute path\n\
         runners/desktop.toml:2: `accounts` gives `third` the folder \"\": give `~/` and a path, or an absolute path\n"
    );
    assert_eq!((apart.code, apart.stderr.as_str()), (0, ""));
}

#[test]
fn a_runner_file_s_account_in_the_main_folder_gets_a_warning() {
    let runner =
        format!("{RUNNER}\naccounts = [{{ name = \"second\", dir = \"/srv/main-claude\" }}]\n");

    let dir = factory(
        "accounts-main-folder",
        &with("runners/desktop.toml", &runner),
    );
    let outcome = harness::priory()
        .env("CLAUDE_CONFIG_DIR", "/srv/main-claude")
        .arg("check")
        .arg(&dir)
        .output()
        .unwrap();

    assert_eq!(
        (
            outcome.status.code().unwrap(),
            String::from_utf8_lossy(&outcome.stderr).as_ref()
        ),
        (
            0,
            "warning: runners/desktop.toml:2: `accounts` gives `second` the main account's folder, /srv/main-claude: it shows the main account's readings, and the main account needs no entry\n"
        )
    );
}
