use super::*;
use std::os::unix::fs::PermissionsExt;

const COUNT: &str = "repo = \"acme/api\"\nargv = [\"scripts/count\"]\nunit = \"operation\"\nunits = \"operations\"\ntimeout = \"2s\"\nenv = [\"COUNT_TOKEN\"]\n";

/// Counts the files left in `todo/` of the checkout, out of 4, in one group whose issue is a
/// Linear one. `mode` beside the factory makes it print a count that does not add up, or sleep.
const SCRIPT: &str = r#"#!/bin/sh
cat > "$PRIORY_FACTORY/../seen-input"
env > "$PRIORY_FACTORY/../seen-env"
echo "the script read a secret" >&2
mode=$(cat "$PRIORY_FACTORY/../mode" 2>/dev/null)
[ "$mode" = slow ] && exec sleep 30
left=$(ls todo | wc -l | tr -d ' ')
merged=$((4 - left))
[ "$mode" = bad ] && merged=$((merged + 1))
printf '{"version":1,"total":4,"groups":[{"key":"billing","title":"Billing","issue":"linear:ENG-412","total":4,"merged":%s,"in_pull_request":0,"left":%s,"set_aside":[]},{"key":"unknown","title":"No group","total":0,"merged":0,"in_pull_request":0,"left":0,"set_aside":[]}]}' "$merged" "$left"
"#;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = harness::command("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=a", "-c", "user.email=a@example.com"])
        .args(args)
        .output()
        .unwrap();
    succeeded(&output);
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn a_count_run_reaches_the_runbooks_endpoint_and_a_failed_one_says_why_over_the_last_numbers() {
    let mut setup = Setup::new("counts", SERVE);
    let factory = setup.factory();
    let dir = setup.dir.clone();
    fs::create_dir_all(dir.join("factory/counts")).unwrap();
    fs::create_dir_all(dir.join("factory/scripts")).unwrap();
    fs::write(dir.join("factory/counts/framework-move.toml"), COUNT).unwrap();
    fs::write(dir.join("factory/scripts/count"), SCRIPT).unwrap();
    fs::set_permissions(
        dir.join("factory/scripts/count"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    // The repository the script reads: 3 of its 4 operations still to port, as files in todo/.
    let work = dir.join("work");
    fs::create_dir_all(work.join("todo")).unwrap();
    for name in ["a", "b", "c"] {
        fs::write(work.join("todo").join(name), name).unwrap();
    }
    git(&work, &["init", "-q", "-b", "main"]);
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "start"]);
    let start = git(&work, &["rev-parse", "HEAD"]);
    let origin = dir.join("origin/acme/api.git");
    fs::create_dir_all(origin.parent().unwrap()).unwrap();
    git(
        &dir,
        &[
            "clone",
            "-q",
            "--bare",
            work.to_str().unwrap(),
            origin.to_str().unwrap(),
        ],
    );
    git(
        &work,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    succeeded(&setup.priory(&[
        "runbook",
        "new",
        &factory,
        "--title",
        "Framework move",
        "--key",
        "framework-move",
        "--by",
        "ana",
        "Backfill order numbers",
    ]));
    succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    // It takes `setup`, which `start` borrows mutably between counts.
    let count = |setup: &Setup, mode: &str| {
        fs::write(dir.join("mode"), mode).unwrap();
        let output = setup
            .command()
            .env("GIT_CONFIG_COUNT", "1")
            .env(
                "GIT_CONFIG_KEY_0",
                format!("url.file://{}/.insteadOf", dir.join("origin").display()),
            )
            .env("GIT_CONFIG_VALUE_0", "https://github.com/")
            .env("COUNT_TOKEN", "named")
            .env("OTHER_SECRET", "unnamed")
            .args(["count", "run", &factory, "framework-move"])
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    };
    let first = count(&setup, "good");
    // A run compares with the last count the inbox noted, once the daemon read it from the log.
    succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    let again = count(&setup, "good");
    fs::remove_file(work.join("todo/c")).unwrap();
    git(&work, &["commit", "-q", "-am", "port c"]);
    git(&work, &["push", "-q", "origin", "main"]);
    let head = git(&work, &["rev-parse", "HEAD"]);
    let ported = count(&setup, "good");
    succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    let address = setup.start(&["serve", &factory]);
    let taken = api(&address, "/api/runbooks");
    // A person's run and cron's at once would share one checkout: the second says so and
    // publishes nothing.
    let lock = fs::File::open(dir.join("home/counts/framework-move.lock")).unwrap();
    lock.try_lock().unwrap();
    let busy = count(&setup, "good");
    drop(lock);
    let bad = count(&setup, "bad");
    let slow = count(&setup, "slow");
    succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    let failed = api(&address, "/api/runbooks");

    let said = format!(
        "runbook:framework-move: 1 of 4 operations merged, on main {}. Published priory.count.taken.\n",
        &start[..7]
    );
    assert_eq!(first, (true, said));
    assert!(
        again.1.ends_with("Published priory.count.same.\n"),
        "{again:?}"
    );
    assert!(
        ported
            .1
            .starts_with("runbook:framework-move: 2 of 4 operations merged"),
        "{ported:?}"
    );
    let shown = &taken["runbooks"][0]["count"];
    assert_eq!(
        (
            &shown["merged"],
            &shown["left"],
            &shown["total"],
            &shown["units"],
            &shown["commit"],
            &shown["branch"],
            &shown["failed"]
        ),
        (
            &json!(2),
            &json!(2),
            &json!(4),
            &json!("operations"),
            &json!(head),
            &json!("main"),
            &Value::Null
        ),
        "{shown}"
    );
    assert_eq!(shown["groups"][0]["issue"], "linear:ENG-412");
    assert_eq!(
        busy,
        (false, String::new()),
        "a second count at once publishes nothing"
    );
    assert_eq!(bad, (false, "runbook:framework-move: the count failed: It does not add up: Billing's parts make 5, and its total is 4. Published priory.count.failed.\n".to_owned()));
    assert_eq!(slow, (false, "runbook:framework-move: the count failed: It timed out after 2 s. Published priory.count.failed.\n".to_owned()));
    let shown = &failed["runbooks"][0]["count"];
    assert_eq!(
        (&shown["merged"], &shown["commit"]),
        (&json!(2), &json!(head)),
        "the last numbers stay, as the last"
    );
    assert_eq!(shown["failed"]["reason"], "It timed out after 2 s.");
    let seen = fs::read_to_string(dir.join("seen-env")).unwrap();
    assert!(
        seen.contains("COUNT_TOKEN=named") && !seen.contains("OTHER_SECRET"),
        "{seen}"
    );
    let input: Value =
        serde_json::from_str(&fs::read_to_string(dir.join("seen-input")).unwrap()).unwrap();
    assert_eq!(
        (&input["repo"], &input["commit"], &input["pull_requests"]),
        (&json!("acme/api"), &json!(head), &json!([]))
    );
    let db = rusqlite::Connection::open(dir.join("priory.db")).unwrap();
    let logged: i64 = db
        .query_row(
            "SELECT count(*) FROM inbox WHERE type LIKE 'priory.count.%' AND outcome = 'noted'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let leaked: i64 = db
        .query_row(
            "SELECT count(*) FROM inbox WHERE data LIKE '%read a secret%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        (logged, leaked),
        (5, 0),
        "every count is on the log, and no stderr"
    );
    let errors = dir.join("home/counts/framework-move.stderr");
    assert!(
        fs::read_to_string(&errors)
            .unwrap()
            .contains("read a secret")
    );
    assert_eq!(
        fs::metadata(&errors).unwrap().permissions().mode() & 0o777,
        0o600,
        "only its owner reads what the script read"
    );
}
