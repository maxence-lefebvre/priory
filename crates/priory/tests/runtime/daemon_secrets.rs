//! The commands the daemon starts for itself start without the factory's secret variables
//! (docs/daemon/secrets.md), and no secrets file outlives its run. Every value here is fake.

use super::mcp_servers::{plant_connectors, with_connectors};
use super::*;

const SERVE: &str = "fake-serve-value-9012";
const DECLARED: &str = "fake-declared-value-3456";

/// A factory that declares one secret, so its `env` is a secret variable of the daemon.
const DECLARES: &str = "[secrets.review]\nenv = \"FAKE_REVIEW_TOKEN\"\nas = \"GH_TOKEN\"\n";

/// The daemon's environment: the server's token and the declared secret's variable.
const DAEMON: [(&str, &str); 2] = [("PRIORY_TOKEN", SERVE), ("FAKE_REVIEW_TOKEN", DECLARED)];

/// What a probe writes when its process got neither secret and kept `PATH`.
const SCRUBBED: &str = "token-gone\ndeclared-gone\npath-kept\n";

/// Writes the shell script `fake/<name>.sh`, which records whether its process sees each secret
/// variable and `PATH` in `fake/<name>.log`, then runs `then`. Returns the script's path.
fn probe(setup: &Setup, name: &str, then: &str) -> PathBuf {
    let script = setup.dir.join(format!("fake/{name}.sh"));
    let log = setup.dir.join(format!("fake/{name}.log"));
    fs::write(
        &script,
        format!(
            "{{ printenv PRIORY_TOKEN || echo token-gone; printenv FAKE_REVIEW_TOKEN || echo declared-gone; \
             [ -n \"${{PATH-}}\" ] && echo path-kept; }} > '{log}.tmp' && mv '{log}.tmp' '{log}'\n{then}\n",
            log = log.display()
        ),
    )
    .unwrap();
    script
}

/// What the probe `name` recorded, once it ran.
fn probed(setup: &Setup, name: &str) -> String {
    setup.written(&format!("fake/{name}.log"));
    fs::read_to_string(setup.dir.join(format!("fake/{name}.log"))).unwrap()
}

fn factory(setup: &Setup, toml: &str) {
    fs::write(
        setup.dir.join("factory/factory.toml"),
        format!("name = \"demo\"\n{toml}\n{DECLARES}"),
    )
    .unwrap();
}

/// Appends the declared secret to the setup's own factory file.
fn declare(setup: &Setup) {
    let path = setup.dir.join("factory/factory.toml");
    let toml = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{toml}\n{DECLARES}")).unwrap();
}

/// Writes the probe `name` as the fake `claude`'s hook `fake/<hook>`, which it runs first.
fn hooked(setup: &Setup, name: &str, hook: &str) {
    let script = probe(setup, name, "");
    fs::rename(script, setup.dir.join(format!("fake/{hook}"))).unwrap();
}

/// Requests a held task, so the daemon has a request's text to embed or summarize.
fn held_request(setup: &Setup) {
    let factory = setup.dir.join("factory");
    let requested = setup.priory(&[
        "request",
        factory.to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        "held",
        "--hold",
        "held only",
        "--repo",
        "owner/repo",
        "Cache the build.",
    ]);
    assert!(requested.status.success(), "{requested:?}");
}

fn start(setup: &mut Setup, env: &[(&str, &str)]) {
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), env);
}

#[test]
fn a_sweep_script_starts_without_the_factorys_secret_variables() {
    let mut setup = Setup::new("daemon-secrets-sweep");
    let script = probe(&setup, "sweep", "");
    factory(
        &setup,
        &format!(
            "[sweep]\nscripts = [{{ run = \"sh '{}'\", every = \"10s\" }}]\n",
            script.display()
        ),
    );

    start(&mut setup, &DAEMON);

    assert_eq!(probed(&setup, "sweep"), SCRUBBED);
}

#[test]
fn a_delivery_command_starts_without_the_factorys_secret_variables() {
    let mut setup = delivering("daemon-secrets-deliver", "");
    let script = probe(&setup, "deliver-env", "");
    declare(&setup);
    let deliver = setup.dir.join("factory/bin/deliver");
    let command = fs::read_to_string(&deliver).unwrap();
    fs::write(&deliver, format!("{command}sh '{}'\n", script.display())).unwrap();
    start(&mut setup, &DAEMON);
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);

    setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "ship"]);

    assert_eq!(probed(&setup, "deliver-env"), SCRUBBED);
}

#[test]
fn the_attach_command_starts_without_the_factorys_secret_variables_and_gets_its_run() {
    let workflow = WORKFLOW.replace(
        "prompt = \"Implement the issue.\"\n",
        "prompt = \"Implement the issue.\"\nattach = true\n",
    );
    let mut setup = Setup::with_workflow("daemon-secrets-attach", &workflow);
    let script = probe(
        &setup,
        "attach",
        "echo \"$PRIORY_TASK $PRIORY_RUN $PRIORY_TMUX\" > \"$FAKE_DIR/attached\"",
    );
    factory(&setup, "[runs]\nattach = \"bin/attach\"\n");
    let attach = setup.dir.join("factory/bin/attach");
    fs::create_dir_all(attach.parent().unwrap()).unwrap();
    fs::write(
        &attach,
        format!("#!/bin/sh\nexec sh '{}'\n", script.display()),
    )
    .unwrap();
    fs::set_permissions(&attach, fs::Permissions::from_mode(0o755)).unwrap();
    setup.publish(&requested(42));

    start(&mut setup, &DAEMON);

    assert_eq!(probed(&setup, "attach"), SCRUBBED);
    setup.written("fake/attached");
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/attached")).unwrap(),
        "1 1 priory-1\n"
    );
}

#[test]
fn an_embedding_command_starts_without_the_factorys_secret_variables() {
    let mut setup = Setup::new("daemon-secrets-embed");
    let script = probe(&setup, "embed", "cat > /dev/null; echo '[1.0]'");
    factory(
        &setup,
        &format!(
            "[search]\nembeddings = true\ncommand = \"sh '{}'\"\n",
            script.display()
        ),
    );
    held_request(&setup);

    start(&mut setup, &DAEMON);

    assert_eq!(probed(&setup, "embed"), SCRUBBED);
}

#[test]
fn a_handler_call_starts_without_the_factorys_secret_variables() {
    let mut setup = stalls("daemon-secrets-handler", WORKFLOW);
    factory(&setup, "handler = \"implementer\"\nstalled = \"2s\"\n");
    hooked(&setup, "handler-call", "handler-probe");
    setup.answers(&[json!({ "action": "leave", "why": "a test" })]);
    setup.publish(&requested(42));

    start(&mut setup, &DAEMON);

    assert_eq!(probed(&setup, "handler-call"), SCRUBBED);
}

#[test]
fn a_summarizer_call_starts_without_the_factorys_secret_variables() {
    let mut setup = Setup::new("daemon-secrets-summary");
    factory(&setup, "[search]\ntldr = \"implementer\"\n");
    hooked(&setup, "summary-call", "handler-probe");
    held_request(&setup);

    start(&mut setup, &DAEMON);

    assert_eq!(probed(&setup, "summary-call"), SCRUBBED);
}

#[test]
fn a_gate_judge_starts_without_the_factorys_secret_variables() {
    let mut setup = Setup::with_workflow(
        "daemon-secrets-judge",
        &GATED_STEP.replace("check", "asked"),
    );
    declare(&setup);
    judge_scorer(&setup, "0.8");
    let mut answers = AGREE_NINE.to_vec();
    answers.push("pass\nIt adds a.txt.");
    judge_answers(&setup, &answers);
    assert!(calibrate(&setup, &["--budget", "1"]).status.success());
    hooked(&setup, "judge-call", "handler-probe");
    setup.hold("hold-call");
    setup.publish(&requested(42));
    start(&mut setup, &DAEMON);
    setup.until("runs", |rows| rows.len() == 1);
    let commit = setup.commit(1, "a.txt");
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "passed", "summary": "Adds a.txt.", "commit": commit
    } })]);

    setup.release("hold-call");

    assert_eq!(probed(&setup, "judge-call"), SCRUBBED);
}

#[test]
fn a_connector_check_starts_without_the_factorys_secret_variables() {
    let mut setup = Setup::new("daemon-secrets-connector");
    plant_connectors(&setup, &["claude.ai Linear"]);
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        with_connectors("[\"Linear\"]"),
    )
    .unwrap();
    declare(&setup);
    hooked(&setup, "connector-check", "mcp-get-probe");
    setup.publish(&requested(42));

    start(&mut setup, &DAEMON);

    assert_eq!(probed(&setup, "connector-check"), SCRUBBED);
}

#[test]
fn a_cloud_wake_starts_without_the_factorys_secret_variables() {
    let mut setup = cloud("daemon-secrets-cloud", CLOUD);
    declare(&setup);
    hooked(&setup, "cloud-wake", "cloud-wake-probe");
    setup.publish(&requested(42));

    start(&mut setup, &DAEMON);

    assert_eq!(probed(&setup, "cloud-wake"), SCRUBBED);
}

#[test]
fn a_usage_probe_starts_without_the_factorys_secret_variables() {
    let mut setup = Setup::new("daemon-secrets-usage-probe");
    // A usage cap with no reading holds the queued task, so the daemon probes.
    factory(&setup, "[caps.usage.seven_day]\nceiling = 40\n");
    hooked(&setup, "usage-probe-env", "handler-probe");
    let home = setup.dir.join("home");
    fs::create_dir_all(&home).unwrap();
    setup.publish(&requested(42));

    start(
        &mut setup,
        &[DAEMON[0], DAEMON[1], ("HOME", home.to_str().unwrap())],
    );

    assert_eq!(probed(&setup, "usage-probe-env"), SCRUBBED);
}

#[test]
fn a_jailed_runs_secrets_file_is_removed_when_its_pane_dies_before_the_wrapper_reads_it() {
    let mut setup = Setup::new("daemon-secrets-jail-dies");
    let fake = setup.dir.join("fake");
    factory(
        &setup,
        &format!(
            "[sandboxes.jail]\nkind = \"bwrap\"\nwrite = [\"{}\"]\nenv = [\"FAKE_DIR\"]\n",
            fake.display()
        ),
    );
    let agent = setup.dir.join("factory/agents/implementer/agent.md");
    let named = fs::read_to_string(&agent).unwrap().replacen(
        "harness = \"claude-code\"\n",
        "harness = \"claude-code\"\nsecrets = [\"review\"]\n",
        1,
    );
    fs::write(&agent, named).unwrap();
    let workflow = setup.dir.join("factory/workflows/implement.toml");
    let jailed = format!(
        "sandbox = \"jail\"\n{}",
        fs::read_to_string(&workflow).unwrap()
    );
    fs::write(&workflow, jailed).unwrap();
    // The run's jail dies before the wrapper that reads and removes the file runs, as a jail that
    // cannot start would. Other calls of the tests' fake bwrap, such as the daemon's check, still run.
    let shim = setup.dir.join("shim");
    fs::create_dir_all(&shim).unwrap();
    fs::write(
        shim.join("bwrap"),
        format!(
            "#!/bin/sh\ncase \"$*\" in *'rm -f'*) echo died >> \"$FAKE_DIR/jail-died\"; exit 1;; esac\nexec '{}' \"$@\"\n",
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fake/bwrap")
                .display()
        ),
    )
    .unwrap();
    // The fake tmux finds the real one by dropping PATH's first folder, which is now the shim's.
    let tmux = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join("tmux"))
        .find(|path| path.is_file())
        .expect("tmux is on PATH");
    fs::write(
        shim.join("tmux"),
        format!("#!/bin/sh\nexec '{}' \"$@\"\n", tmux.display()),
    )
    .unwrap();
    for program in ["bwrap", "tmux"] {
        fs::set_permissions(shim.join(program), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::join_paths(
        [
            shim,
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake"),
        ]
        .into_iter()
        .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let mut env = DAEMON.to_vec();
    env.push(("PATH", path.to_str().unwrap()));
    setup.publish(&requested(42));

    start(&mut setup, &env);

    setup.written("fake/jail-died");
    // The daemon wrote the file before tmux ran the jail that died.
    let deadline = Instant::now() + Duration::from_secs(30);
    while !jailed_secrets(&setup).is_empty() {
        assert!(
            Instant::now() < deadline,
            "{:?} stayed",
            jailed_secrets(&setup)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(holding(&setup.dir, DECLARED).is_empty());
}

/// The secrets file in each run's spool.
fn jailed_secrets(setup: &Setup) -> Vec<PathBuf> {
    fs::read_dir(setup.dir.join("home/spools"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join("secrets"))
        .filter(|file| file.exists())
        .collect()
}

#[test]
fn a_secrets_file_of_no_live_run_is_removed_once_the_daemon_runs() {
    let mut setup = Setup::new("daemon-secrets-stale");
    factory(&setup, "");
    let home = setup.dir.join("home");
    let stale = [
        home.join("secrets/gone-session"),
        home.join("spools/gone-session/secrets"),
    ];
    for file in &stale {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, format!("export GH_TOKEN='{DECLARED}'\n")).unwrap();
    }

    start(&mut setup, &DAEMON);
    listening(&setup);

    let deadline = Instant::now() + Duration::from_secs(30);
    while stale.iter().any(|file| file.exists()) {
        assert!(Instant::now() < deadline, "{stale:?} stayed");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(holding(&setup.dir, DECLARED).is_empty());
}

/// Each file under `dir` that holds `value`.
fn holding(dir: &Path, value: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind)
                    if kind.is_file()
                        && fs::read(&path).is_ok_and(|bytes| {
                            bytes.windows(value.len()).any(|w| w == value.as_bytes())
                        }) =>
                {
                    found.push(path)
                }
                _ => {}
            }
        }
    }
    found
}
