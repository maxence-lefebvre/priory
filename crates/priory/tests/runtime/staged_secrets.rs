//! The credentials of a staged run: `[staged] secrets` and the short list
//! (docs/daemon/secrets.md#a-staged-run). Every value here is fake.

use super::*;

const READ: &str = "fake-read-value-1234";
const REVIEW: &str = "fake-review-value-5678";
const DAEMON_GH: &str = "fake-daemon-gh-value";

/// A read token for staged runs, the agent's own token, and the fake harness's folder. A confined
/// run keeps no variable it is not given, so the fake finds its folder through a declared secret.
fn factory(setup: &Setup) -> String {
    format!(
        "name = \"demo\"\n\n[secrets.github-read]\nenv = \"FAKE_GH_READ\"\nas = \"GH_TOKEN\"\n\n\
         [secrets.review]\nenv = \"FAKE_REVIEW_TOKEN\"\nas = \"GH_TOKEN\"\n\n\
         [secrets.fake]\nenv = \"FAKE_FOLDER\"\nas = \"FAKE_DIR\"\n\n\
         [staged]\nsecrets = [\"github-read\", \"fake\"]\n\n\
         [sandboxes.jail]\nkind = \"bwrap\"\nwrite = [\"{}\"]\n",
        setup.dir.join("fake").display()
    )
}

/// A reversible `plan` step, then an irreversible `build` step, both of the implementer.
const PLAN_THEN_BUILD: &str = r#"
start = "plan"

[[steps]]
id = "plan"
decides = "model"
agent = "implementer"
prompt = "Plan the change."
effect = "reversible"
next = { passed = "build", failed = "stop" }

[[steps]]
id = "build"
decides = "model"
agent = "implementer"
prompt = "Build and attach the change."
effect = "irreversible"
autonomous = "it only comments on its own pull request"
next = { passed = "done", failed = "stop" }
"#;

/// What each run's harness appends to `fake/seen.log` at start, one block per run. Its git lines
/// are the settings of the run's environment, not the person's files.
const PROBE: &str = r#"{
echo "GH_TOKEN=${GH_TOKEN-unset}"
echo "SSH_AUTH_SOCK=${SSH_AUTH_SOCK-unset}"
echo "OTHER_VARIABLE=${OTHER_VARIABLE-unset}"
echo "GIT_TERMINAL_PROMPT=${GIT_TERMINAL_PROMPT-unset}"
if [ -n "${GH_CONFIG_DIR-}" ]; then echo "GH_CONFIG_DIR holds $(ls -A "$GH_CONFIG_DIR" | wc -l | tr -d ' ')"; else echo "GH_CONFIG_DIR unset"; fi
echo "GITHUB_TOKEN=${GITHUB_TOKEN-unset}"
git config --show-scope --get-regexp '^url\.https://github\.com/\.insteadof' | grep '^command'
git config --show-scope --get-all credential.helper | grep '^command'
echo ---
} >> "$FAKE_DIR/seen.log""#;

/// The daemon's environment: both tokens, the fake's folder, a `GH_TOKEN` and an SSH agent of its
/// own, and an unrelated variable.
fn daemon(setup: &Setup) -> Vec<(&'static str, String)> {
    let fake = setup.dir.join("fake").display().to_string();
    vec![
        ("FAKE_GH_READ", READ.to_owned()),
        ("FAKE_REVIEW_TOKEN", REVIEW.to_owned()),
        ("FAKE_FOLDER", fake),
        ("GH_TOKEN", DAEMON_GH.to_owned()),
        ("SSH_AUTH_SOCK", "/nonexistent/agent.sock".to_owned()),
        ("OTHER_VARIABLE", "kept".to_owned()),
    ]
}

/// A setup of `workflow` whose implementer names its own token and the fake's folder, and whose
/// harness runs [`PROBE`].
fn staged_setup(name: &str, workflow: &str) -> Setup {
    let setup = Setup::with_workflow(name, workflow);
    fs::write(setup.dir.join("factory/factory.toml"), factory(&setup)).unwrap();
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\nsecrets = [\"review\", \"fake\"]\n+++\nYou implement one issue.\n",
    )
    .unwrap();
    fs::write(setup.dir.join("fake/probe"), PROBE).unwrap();
    setup
}

/// Starts the daemon with [`daemon`]'s variables, publishes task 42 and returns the first `runs` blocks its harness logged.
fn seen(setup: &mut Setup, runs: usize) -> Vec<String> {
    let env = daemon(setup);
    setup.calls(&vec![result("passed"); runs]);
    setup.publish(&requested(42));
    let env: Vec<(&str, &str)> = env
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &env);
    logged(setup, runs)
}

/// The first `runs` blocks the harness logged, once it has.
fn logged(setup: &Setup, runs: usize) -> Vec<String> {
    let path = setup.dir.join("fake/seen.log");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let log = fs::read_to_string(&path).unwrap_or_default();
        // The last part is a block the harness is still writing.
        let mut blocks: Vec<String> = log.split("---\n").map(str::to_owned).collect();
        blocks.pop();
        if blocks.len() >= runs {
            return blocks;
        }
        assert!(
            Instant::now() < deadline,
            "{runs} runs never started: {log}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What a staged irreversible run sees: the read token, no SSH agent, nothing else of the daemon's,
/// an empty `gh` config, no prompt, and git that sends GitHub over HTTPS with `gh` as its helper.
const CONFINED: &str = "GH_TOKEN=fake-read-value-1234\n\
                        SSH_AUTH_SOCK=unset\n\
                        OTHER_VARIABLE=unset\n\
                        GIT_TERMINAL_PROMPT=0\n\
                        GH_CONFIG_DIR holds 0\n\
                        GITHUB_TOKEN=unset\n\
                        command\turl.https://github.com/.insteadof git@github.com:\n\
                        command\turl.https://github.com/.insteadof ssh://git@github.com/\n\
                        command\t\n\
                        command\t!gh auth git-credential\n";

/// The first five lines of what a run that keeps today's environment sees.
const OWN: &str = "GH_TOKEN=fake-review-value-5678\n\
                   SSH_AUTH_SOCK=/nonexistent/agent.sock\n\
                   OTHER_VARIABLE=kept\n\
                   GIT_TERMINAL_PROMPT=unset\n\
                   GH_CONFIG_DIR unset\n";

#[test]
fn a_staged_irreversible_run_gets_the_staged_secrets_and_the_short_list_and_its_reversible_step_does_not()
 {
    let mut setup = staged_setup("staged-secrets", PLAN_THEN_BUILD);
    setup.staged();

    let blocks = seen(&mut setup, 2);

    assert!(blocks[0].starts_with(OWN), "{}", blocks[0]);
    assert_eq!(blocks[1], CONFINED);
    let runs = setup.rows("runs");
    let session = &runs.last().unwrap()[4];
    let tmux = setup.tmux_out(&["show-environment", "-g"]);
    assert!(!tmux.contains(READ), "{tmux}");
    assert!(
        !setup
            .dir
            .join("home/secrets/")
            .read_dir()
            .unwrap()
            .any(|_| true)
    );
    assert!(
        setup
            .dir
            .join("home/spools")
            .join(session)
            .join("gh")
            .is_dir()
    );
}

#[test]
fn the_irreversible_step_of_a_task_that_is_not_staged_keeps_its_agents_credentials() {
    let mut setup = staged_setup("staged-secrets-real", &autonomous_build(""));

    let blocks = seen(&mut setup, 1);

    assert!(blocks[0].starts_with(OWN), "{}", blocks[0]);
}

#[test]
fn a_jailed_staged_irreversible_run_gets_the_same_credentials() {
    let workflow = format!("sandbox = \"jail\"\n{}", autonomous_build(""));
    let mut setup = staged_setup("staged-secrets-jail", &workflow);
    setup.staged();

    let blocks = seen(&mut setup, 1);

    assert_eq!(blocks[0], CONFINED);
    let jail = fs::read_to_string(setup.dir.join("fake/bwrap.log")).unwrap();
    assert!(!jail.contains(READ), "{jail}");
}

#[test]
fn a_missing_staged_secret_blocks_the_task_with_its_name_and_no_value() {
    let mut setup = staged_setup("staged-secrets-missing", &autonomous_build(""));
    setup.staged();
    setup.publish(&requested(42));
    let env: Vec<_> = daemon(&setup)
        .into_iter()
        .filter(|(name, _)| *name != "FAKE_GH_READ")
        .collect();
    let env: Vec<(&str, &str)> = env
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();

    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &env);

    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "blocked")
    });
    assert_eq!(
        tasks[0][7],
        "staged: secret github-read: FAKE_GH_READ is not set"
    );
    assert_eq!(setup.rows("runs"), Vec::<Vec<String>>::new());
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    for value in [REVIEW, DAEMON_GH] {
        assert!(!log.contains(value), "{log}");
    }
}

#[test]
fn a_staged_runs_envrc_cannot_replace_its_read_token() {
    envrc_cannot_replace("staged-secrets-envrc", "");
}

#[test]
fn a_jailed_staged_runs_envrc_cannot_replace_its_read_token() {
    envrc_cannot_replace("staged-secrets-envrc-jail", "sandbox = \"jail\"\n");
}

/// A trusted `.envrc` that exports both GitHub token variables, under a workflow that starts with
/// `head`: the staged run still sees only its read token.
fn envrc_cannot_replace(name: &str, head: &str) {
    let workflow = format!("{head}{}", autonomous_build(""));
    let mut setup = staged_setup(name, &workflow);
    let toml = setup.dir.join("factory/factory.toml");
    let text = fs::read_to_string(&toml).unwrap();
    fs::write(&toml, format!("trust_worktrees = true\n{text}")).unwrap();
    let work = setup.dir.join("work");
    fs::write(
        work.join(".envrc"),
        "export GH_TOKEN=fake-envrc-value GITHUB_TOKEN=fake-envrc-value\n",
    )
    .unwrap();
    committed(&work, ".envrc");
    let bare = setup.dir.join("origin/owner/repo.git");
    assert!(
        git(&work)
            .args(["push", "-q", bare.to_str().unwrap(), "main"])
            .status()
            .unwrap()
            .success()
    );
    setup.staged();
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    let env = daemon(&setup);
    let env: Vec<(&str, &str)> = env
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();

    start_direnv(&mut setup, true, "", &env);

    assert_eq!(logged(&setup, 1)[0], CONFINED);
}
