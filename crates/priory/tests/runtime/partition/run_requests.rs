//! A run's `priory request` on a Postgres log: the run starts without the log's connection string,
//! so its daemon publishes the request for it (docs/daemon/sessions.md).

use super::*;

/// What `priory request` says, today as before, when nothing can reach the Postgres log.
const UNSET: &str = "priory request: [log] backend = \"postgres\" reads its connection string from $PRIORY_LOG_URL, which is not set\n";

/// `priory request` for the factory folder `factory`, as a run's agent types it: with the run's
/// environment, which holds no `PRIORY_LOG_URL`.
fn requesting(setup: &Setup, factory: &Path, key: &str) -> Command {
    let mut request = setup.command(env!("CARGO_BIN_EXE_priory"));
    request
        .env_remove("PRIORY_LOG_URL")
        .args(["request", factory.to_str().unwrap()])
        .args(["--workflow", "work", "--key", key, "--repo", "owner/repo"])
        .arg("Fix the flaky checkout test.");
    request
}

/// Runner `a` on `database`, with its one task's run asleep on an ask; returns the run's session.
fn asleep(database: &Database, test: &str) -> (Setup, Proxy, String) {
    let (mut setup, proxy) = runner_on(database, test, "a");
    database.publish(&work(1));
    setup.calls(&[ask()]);
    setup.start();
    let runs = setup.until("runs", |rows| {
        rows.first().is_some_and(|run| run[7] == "asleep")
    });
    let session = runs[0][4].clone();
    (setup, proxy, session)
}

#[test]
fn a_runs_request_without_the_logs_url_lands_on_the_log_and_starts_a_task() {
    let Some(database) = Database::new("run_request") else {
        return;
    };
    let (setup, _link, session) = asleep(&database, "run-request");
    let task = setup.own_tasks()[0][0].clone();
    let factory = setup.dir.join("factory");

    let requested = setup
        .in_pane(&session, &requesting(&setup, &factory, "run-asked"))
        .output();

    assert!(requested.status.success(), "{}", stderr(&requested));
    let tasks = setup.until_own_tasks(|rows| {
        rows.iter()
            .any(|row| row.contains(&"cli:run-asked".to_owned()))
    });
    assert_eq!(tasks.len(), 2);
    let source = json!({ "task": task.parse::<i64>().unwrap() });
    database.logged(&setup, "priory.task.requested.cli", source);
}

#[test]
fn a_runs_request_that_names_another_factory_is_refused() {
    let Some(database) = Database::new("run_request_other") else {
        return;
    };
    let (setup, _link, session) = asleep(&database, "run-request-other");
    let other = setup.dir.join("other-factory");
    copy_dir(&setup.dir.join("factory"), &other);

    let requested = setup
        .in_pane(&session, &requesting(&setup, &other, "elsewhere"))
        .output();

    assert!(!requested.status.success(), "{requested:?}");
    assert!(
        stderr(&requested).contains("request refused: it names the factory "),
        "{}",
        stderr(&requested)
    );
    assert_eq!(setup.own_tasks().len(), 1);
}

#[test]
fn a_request_that_claims_a_runs_session_outside_its_pane_is_refused() {
    let Some(database) = Database::new("run_request_claim") else {
        return;
    };
    let (setup, _link, session) = asleep(&database, "run-request-claim");
    let factory = setup.dir.join("factory");

    let claimed = requesting(&setup, &factory, "claimed")
        .env("PRIORY_SESSION", &session)
        .output()
        .unwrap();

    assert!(!claimed.status.success(), "{claimed:?}");
    assert!(
        stderr(&claimed).contains("request refused: process ")
            && stderr(&claimed).contains("sets PRIORY_SESSION outside a pane"),
        "{}",
        stderr(&claimed)
    );
    assert_eq!(setup.own_tasks().len(), 1);
}

#[test]
fn a_request_outside_a_run_without_the_logs_url_fails_as_before() {
    let setup = Setup::new("run-request-outside");
    let factory = setup.dir.join("factory");
    let toml = "name = \"demo\"\n[log]\nbackend = \"postgres\"\n";
    fs::write(factory.join("factory.toml"), toml).unwrap();

    let requested = setup.priory(&[
        "request",
        factory.to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        "outside",
        "--repo",
        "owner/repo",
        "Fix the flaky checkout test.",
    ]);

    assert!(!requested.status.success(), "{requested:?}");
    assert_eq!(stderr(&requested), UNSET);
}

/// Copies the folder `from` into `to`, files and folders alike.
fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let path = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &path);
        } else {
            fs::copy(entry.path(), path).unwrap();
        }
    }
}
