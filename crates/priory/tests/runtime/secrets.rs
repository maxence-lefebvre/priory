//! Named secrets: what a run, a `run` action and the screen get (docs/daemon/runs.md). Every value
//! here is fake.

use super::*;

const VALUE: &str = "fake-review-value-1234";
const WRITE: &str = "fake-write-value-5678";
const SERVE: &str = "fake-serve-value-9012";
const HOOK: &str = "fake-hook-value-3456";
const DAEMON_GH: &str = "fake-daemon-gh-value";
const HEADERS: &str = "x-fake-key=fake-otlp-value-7788";

/// Telemetry to a closed port, its headers in a variable of the factory's own name.
const TELEMETRY: &str =
    "\n[telemetry]\notlp = \"http://127.0.0.1:9\"\nheaders_env = \"FAKE_OTLP_HEADERS\"\n";

/// Two secrets under one `as`, as a review token and a write token would be.
const TWO: &str = "name = \"demo\"\n\n[secrets.review]\nenv = \"FAKE_REVIEW_TOKEN\"\nas = \"GH_TOKEN\"\n\n\
                   [secrets.write]\nenv = \"FAKE_WRITE_TOKEN\"\nas = \"GH_TOKEN\"\n";

/// The same two, each for one repository.
const PER_REPO: &str = "name = \"demo\"\n\n[secrets.here]\nenv = \"FAKE_REVIEW_TOKEN\"\nas = \"GH_TOKEN\"\nrepos = [\"owner/repo\"]\n\n\
                        [secrets.there]\nenv = \"FAKE_WRITE_TOKEN\"\nas = \"GH_TOKEN\"\nrepos = [\"owner/other\"]\n";

/// The daemon's environment: both secrets, the server's token, the GitHub webhook's secret, a
/// `GH_TOKEN` of its own and an unrelated variable.
const DAEMON: [(&str, &str); 6] = [
    ("FAKE_REVIEW_TOKEN", VALUE),
    ("FAKE_WRITE_TOKEN", WRITE),
    ("PRIORY_TOKEN", SERVE),
    ("PRIORY_GITHUB_WEBHOOK_SECRET", HOOK),
    ("GH_TOKEN", DAEMON_GH),
    ("OTHER_VARIABLE", "kept"),
];

/// A factory of `factory.toml` text `factory` whose implementer names `named`, if anything, and
/// whose fake harness prints its `GH_TOKEN` at start.
fn named(name: &str, factory: &str, named: Option<&str>) -> Setup {
    let setup = Setup::new(name);
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
    let secrets = named
        .map(|named| format!("secrets = [{named}]\n"))
        .unwrap_or_default();
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        format!(
            "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\n{secrets}+++\nYou implement one issue.\n"
        ),
    )
    .unwrap();
    fs::write(
        setup.dir.join("fake/probe"),
        "printf '%s\\n' \"${GH_TOKEN-unset}\"\n",
    )
    .unwrap();
    setup
}

impl Setup {
    /// Starts the daemon with `env`, publishes one task and returns what its run's harness saw:
    /// its `GH_TOKEN` and its variables' names.
    fn harness_saw(&mut self, env: &[(&str, &str)]) -> (String, Vec<String>) {
        self.publish(&requested(42));
        self.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), env);
        self.written("fake/probe.log");
        let token = fs::read_to_string(self.dir.join("fake/probe.log")).unwrap();
        let names = fs::read_to_string(self.dir.join("fake/env.log"))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        (token, names)
    }
}

/// Each file under `dir` that holds `value`, but `fake/probe.log`, which the run wrote itself.
fn holding(dir: &Path, value: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file()
                && path != dir.join("fake/probe.log")
                && fs::read(&path).is_ok_and(|bytes| {
                    bytes
                        .windows(value.len())
                        .any(|window| window == value.as_bytes())
                })
            {
                found.push(path);
            }
        }
    }
    found
}

#[test]
fn a_run_gets_its_named_secret_under_as_and_none_of_the_factorys_secret_variables() {
    let mut setup = named("secrets-named", TWO, Some("\"review\""));

    let (token, names) = setup.harness_saw(&DAEMON);

    assert_eq!(token, format!("{VALUE}\n"));
    for gone in [
        "FAKE_REVIEW_TOKEN",
        "FAKE_WRITE_TOKEN",
        "PRIORY_TOKEN",
        "PRIORY_GITHUB_WEBHOOK_SECRET",
    ] {
        assert!(!names.iter().any(|name| name == gone), "{gone}: {names:?}");
    }
    assert!(
        names.iter().any(|name| name == "OTHER_VARIABLE"),
        "{names:?}"
    );
    let tmux = setup.tmux_out(&["show-environment", "-g"])
        + &setup.tmux_out(&["show-environment", "-t", "=priory-1"]);
    assert!(!tmux.contains(VALUE), "{tmux}");
    let leaked = holding(&setup.dir, VALUE);
    assert!(leaked.is_empty(), "{leaked:?}");
    assert!(
        !setup
            .dir
            .join("home/secrets/")
            .read_dir()
            .unwrap()
            .any(|_| true)
    );
}

#[test]
fn a_run_of_an_agent_without_secrets_loses_the_factorys_secret_variables_and_keeps_the_rest() {
    let mut setup = named("secrets-none", &format!("{TWO}{TELEMETRY}"), None);
    let mut env = DAEMON.to_vec();
    env.push(("FAKE_OTLP_HEADERS", HEADERS));

    let (token, names) = setup.harness_saw(&env);

    assert_eq!(token, format!("{DAEMON_GH}\n"));
    for gone in [
        "FAKE_REVIEW_TOKEN",
        "FAKE_WRITE_TOKEN",
        "PRIORY_TOKEN",
        "PRIORY_GITHUB_WEBHOOK_SECRET",
        "FAKE_OTLP_HEADERS",
    ] {
        assert!(!names.iter().any(|name| name == gone), "{gone}: {names:?}");
    }
    assert!(
        names.iter().any(|name| name == "OTHER_VARIABLE"),
        "{names:?}"
    );
    let tmux = setup.tmux_out(&["show-environment", "-g"])
        + &setup.tmux_out(&["show-environment", "-t", "=priory-1"]);
    assert!(!tmux.contains(HEADERS), "{tmux}");
}

#[test]
fn a_run_gets_the_standard_otlp_headers_only_through_a_secret_it_names() {
    let telemetry = "\n[telemetry]\notlp = \"http://127.0.0.1:9\"\nheaders_env = \"OTEL_EXPORTER_OTLP_HEADERS\"\n";
    let declared = "\n[secrets.otlp]\nenv = \"OTEL_EXPORTER_OTLP_HEADERS\"\nas = \"OTEL_EXPORTER_OTLP_HEADERS\"\n";
    let probe = "printf '%s\\n' \"${OTEL_EXPORTER_OTLP_HEADERS-unset}\"\n";
    let mut env = DAEMON.to_vec();
    env.push(("OTEL_EXPORTER_OTLP_HEADERS", HEADERS));
    for (name, factory, named, saw) in [
        (
            "secrets-otlp-default",
            format!("{TWO}{telemetry}"),
            None,
            "unset\n".to_owned(),
        ),
        (
            "secrets-otlp-named",
            format!("{TWO}{declared}{telemetry}"),
            Some("\"otlp\""),
            format!("{HEADERS}\n"),
        ),
    ] {
        let mut setup = self::named(name, &factory, named);
        fs::write(setup.dir.join("fake/probe"), probe).unwrap();

        let (headers, _) = setup.harness_saw(&env);

        assert_eq!(headers, saw, "{name}");
    }
}

#[test]
fn a_missing_secret_variable_blocks_the_task_and_names_the_variable() {
    let mut setup = named("secrets-missing", TWO, Some("\"review\""));
    setup.publish(&requested(42));
    let env: Vec<_> = DAEMON
        .into_iter()
        .filter(|(name, _)| *name != "FAKE_REVIEW_TOKEN")
        .collect();

    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &env);

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(
        tasks[0][7],
        "agent implementer: secret review: FAKE_REVIEW_TOKEN is not set"
    );
    assert_eq!(setup.rows("runs"), Vec::<Vec<String>>::new());
}

#[test]
fn a_run_gets_the_secret_of_its_tasks_repository_among_two_under_one_as() {
    let mut setup = named("secrets-repo", PER_REPO, Some("\"there\", \"here\""));

    let (token, _) = setup.harness_saw(&DAEMON);

    assert_eq!(token, format!("{VALUE}\n"));
}

#[test]
fn a_run_gets_the_secret_of_its_tasks_repository_written_in_another_case() {
    let factory = PER_REPO.replace("owner/repo", "Owner/Repo");
    let mut setup = named("secrets-repo-case", &factory, Some("\"here\""));

    let (token, _) = setup.harness_saw(&DAEMON);

    assert_eq!(token, format!("{VALUE}\n"));
}

#[test]
fn a_run_whose_secret_serves_another_repository_gets_none_and_loses_the_daemons_as_variable() {
    let mut setup = named("secrets-other-repo", PER_REPO, Some("\"there\""));

    let (token, _) = setup.harness_saw(&DAEMON);

    assert_eq!(token, "unset\n");
}

/// One code step that runs a command naming the secret `review`, which writes what it saw.
const RUN_ACTION: &str = r#"
start = "poll"

[[steps]]
id = "poll"
decides = "code"
action = "run"
run = 'printf "%s\n" "${GH_TOKEN-unset}" > "$FAKE_DIR/run.log"; env | cut -d= -f1 > "$FAKE_DIR/run-env.log"; echo found'
secrets = ["review"]
effect = "reversible"
next = { found = "done", failed = "stop" }
"#;

#[test]
fn a_run_action_gets_its_steps_secret_and_loses_the_factorys_secret_variables() {
    let mut setup = Setup::with_workflow("secrets-run-action", RUN_ACTION);
    fs::write(setup.dir.join("factory/factory.toml"), TWO).unwrap();
    setup.publish(&requested(42));

    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &DAEMON);

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    let token = fs::read_to_string(setup.dir.join("fake/run.log")).unwrap();
    assert_eq!(token, format!("{VALUE}\n"));
    let names = fs::read_to_string(setup.dir.join("fake/run-env.log")).unwrap();
    let names: Vec<&str> = names.lines().collect();
    for gone in [
        "FAKE_REVIEW_TOKEN",
        "FAKE_WRITE_TOKEN",
        "PRIORY_TOKEN",
        "PRIORY_GITHUB_WEBHOOK_SECRET",
    ] {
        assert!(!names.contains(&gone), "{gone}: {names:?}");
    }
    assert!(names.contains(&"OTHER_VARIABLE"), "{names:?}");
}

#[test]
fn priory_screen_hides_a_declared_secrets_value() {
    let setup = Setup::running("secrets-screen");
    fs::write(setup.dir.join("factory/factory.toml"), TWO).unwrap();
    setup.shows("=priory-1:", &format!("gh token {VALUE} here"));

    let cli = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .args(["screen", setup.dir.join("factory").to_str().unwrap(), "1"])
        .envs(DAEMON)
        .output()
        .unwrap();

    assert!(cli.status.success(), "{cli:?}");
    let shown = String::from_utf8(cli.stdout).unwrap();
    assert_eq!(shown.lines().next(), Some("gh token [redacted] here"));
}

/// Each fake value of `values` that `seen` shows, by its variable.
fn shown<'a>(seen: &str, values: &[(&'a str, &str)]) -> Vec<&'a str> {
    values
        .iter()
        .filter(|(_, value)| seen.contains(value))
        .map(|(name, _)| *name)
        .collect()
}

#[test]
fn an_answers_command_gets_its_agents_secret_and_no_other_secret() {
    let mut setup = named(
        "secrets-answer",
        &format!("{PER_REPO}\n[asks.targets]\nops = \"ops\"\n"),
        Some("\"here\""),
    );
    let ops = setup.dir.join("factory/ops");
    fs::create_dir_all(&ops).unwrap();
    // The rename makes `env.log` appear only once `env` finished writing it.
    fs::write(
        ops.join("go"),
        "#!/bin/sh\nenv > env.part && mv env.part env.log\n",
    )
    .unwrap();
    fs::set_permissions(ops.join("go"), fs::Permissions::from_mode(0o755)).unwrap();
    setup.calls(&[command_ask(json!({ "argv": ["./go"], "target": "ops" }))]);
    setup.publish(&requested(42));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &DAEMON);
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    let answered = setup.priory(&["answer", "--run", "1", "deploy", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.written("factory/ops/env.log");
    let seen = fs::read_to_string(ops.join("env.log")).unwrap();
    assert!(seen.contains(&format!("GH_TOKEN={VALUE}\n")), "{seen}");
    assert_eq!(
        shown(&seen, &DAEMON[..5]),
        ["FAKE_REVIEW_TOKEN"],
        "only the agent's own secret, under GH_TOKEN"
    );
}

#[test]
fn a_setup_recipe_gets_no_secret_of_the_factory() {
    let mut setup = named("secrets-recipe", TWO, Some("\"review\""));
    let log = setup.dir.join("fake/recipe-env.log");
    let factory = format!(
        "{TWO}\n[repos.\"owner/repo\"]\nsetup = {{ shell = \"env > '{}'\" }}\n",
        log.display()
    );
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();

    setup.harness_saw(&DAEMON);

    let seen = fs::read_to_string(&log).unwrap();
    assert!(seen.contains("OTHER_VARIABLE=kept"), "{seen}");
    assert_eq!(
        shown(&seen, &DAEMON[..5]),
        ["GH_TOKEN"],
        "only the daemon's own GH_TOKEN"
    );
}

#[test]
fn a_jailed_run_gets_its_secret_with_no_value_on_any_command_line() {
    let mut setup = named("secrets-jail", TWO, Some("\"review\""));
    let fake = setup.dir.join("fake");
    let factory = format!(
        "{TWO}\n[sandboxes.jail]\nkind = \"bwrap\"\nwrite = [\"{}\"]\nenv = [\"FAKE_DIR\"]\n",
        fake.display()
    );
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
    let workflow = setup.dir.join("factory/workflows/implement.toml");
    let jailed = format!(
        "sandbox = \"jail\"\n{}",
        fs::read_to_string(&workflow).unwrap()
    );
    fs::write(&workflow, jailed).unwrap();
    // Each `env` the run's start execs logs its own command line, as `ps` would show it. It goes
    // after the fake folder, whose `tmux` finds the real one by dropping PATH's first folder.
    let shim = setup.dir.join("shim");
    fs::create_dir_all(&shim).unwrap();
    fs::write(
        shim.join("env"),
        "#!/bin/sh\ntr '\\0' ' ' < /proc/$$/cmdline >> \"$FAKE_DIR/cmdlines.log\"\necho >> \"$FAKE_DIR/cmdlines.log\"\nexec /usr/bin/env \"$@\"\n",
    )
    .unwrap();
    fs::set_permissions(shim.join("env"), fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        [
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake"),
            shim,
        ]
        .into_iter()
        .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let mut env = DAEMON.to_vec();
    env.push(("PATH", path.to_str().unwrap()));

    let (token, _) = setup.harness_saw(&env);

    assert_eq!(token, format!("{VALUE}\n"));
    let cmdlines = fs::read_to_string(fake.join("cmdlines.log")).unwrap();
    assert!(cmdlines.contains("env -i"), "{cmdlines}");
    let leaked = holding(&setup.dir, VALUE);
    assert!(leaked.is_empty(), "{leaked:?}");
}

#[test]
fn a_tmux_server_started_elsewhere_gives_the_first_runs_envrc_none_of_the_daemons_secrets() {
    let mut setup = trusting("secrets-tmux-global");
    let work = setup.dir.join("work");
    fs::write(
        work.join(".envrc"),
        "printf '%s %s\\n' \"${PRIORY_TOKEN-unset}\" \"${FAKE_OTLP_HEADERS-unset}\" > \"$FAKE_DIR/envrc.log\"\n",
    )
    .unwrap();
    let factory = setup.dir.join("factory/factory.toml");
    let text = fs::read_to_string(&factory).unwrap();
    fs::write(&factory, format!("{text}{TELEMETRY}")).unwrap();
    let bare = setup.dir.join("origin/owner/repo.git");
    for args in [
        &["add", ".envrc"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "envrc",
        ],
        &["push", "-q", bare.to_str().unwrap(), "main"],
    ] {
        assert!(git(&work).args(args).status().unwrap().success());
    }
    let elsewhere = setup
        .command("tmux")
        .env("PRIORY_TOKEN", SERVE)
        .env("FAKE_OTLP_HEADERS", HEADERS)
        .args(["new-session", "-d", "-s", "elsewhere", "sleep 600"])
        .output()
        .unwrap();
    assert!(elsewhere.status.success(), "{elsewhere:?}");
    let global = setup.tmux_out(&["show-environment", "-g"]);
    assert!(global.contains(SERVE) && global.contains(HEADERS));
    setup.hold("hold-stop");
    setup.publish(&requested(42));

    start_direnv(
        &mut setup,
        true,
        "",
        &[("PRIORY_TOKEN", SERVE), ("FAKE_OTLP_HEADERS", HEADERS)],
    );

    setup.written("fake/envrc.log");
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/envrc.log")).unwrap(),
        "unset unset\n"
    );
    let global = setup.tmux_out(&["show-environment", "-g"]);
    assert!(!global.contains(SERVE) && !global.contains(HEADERS));
}
