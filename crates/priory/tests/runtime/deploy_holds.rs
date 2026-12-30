use super::*;

pub(crate) const C: &str = "18e5f79";
const MERGE: &str = "9c1d0e7a52b4f3e8d6a1c0b9f2e4d7a8b3c6e1f0";
const STATUS: &str = "github.deployment.status";

/// A time `hours` from now, to the second, as GitHub writes it.
pub(crate) fn hours_from_now(hours: i64) -> String {
    let at = herdr_bus::Timestamp::now().as_second() + hours * 3600;
    herdr_bus::Timestamp::from_second(at).unwrap().to_string()
}

/// A deployment of production in owner/repo that reached `state` at `at`, holding `contains`.
pub(crate) fn status(id: i64, state: &str, at: &str, contains: &[&str]) -> Message {
    let succeeded = matches!(state, "success" | "inactive").then_some(at);
    Message::new(
        STATUS,
        json!({ "repo": "owner/repo", "environment": "production", "deployment": id,
            "ref": "main", "sha": MERGE, "state": state, "time": at, "succeeded": succeeded,
            "contains": contains }),
    )
}

fn live(commit: &str, id: i64, at: &str) -> Message {
    Message::new(
        "github.deployment.live",
        json!({ "repo": "owner/repo", "environment": "production", "commit": commit,
            "deployment": id, "ref": "main", "sha": MERGE, "time": at }),
    )
}

/// Holds task 1 until `reference` is live in production, then `then`.
pub(crate) fn deploy_hold(setup: &Setup, reference: &str, then: &str) -> String {
    let output = setup.priory(&[
        "hold",
        "1",
        "--reason",
        "check the error rate",
        "--deployed",
        reference,
        "--environment",
        "production",
        "--then",
        then,
    ]);
    assert!(
        output.status.success(),
        "stderr: {}\ndaemon.log: {}",
        String::from_utf8_lossy(&output.stderr),
        std::fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
    );
    String::from_utf8(output.stdout).unwrap()
}

/// Waits until task 1's state and reason are `state` and `reason`.
fn until_held_as(setup: &Setup, state: &str, reason: &str) {
    setup.until("tasks", |rows| rows[0][4] == state && rows[0][7] == reason);
}

fn waits(then: &str) -> String {
    format!("held: check the error rate, waits for owner/repo {C} in production{then}")
}

/// `then 24 h` after a deploy at `at`, as the reason reads it.
fn deployed_at(at: &str) -> String {
    let until: herdr_bus::Timestamp = at.parse().unwrap();
    let until = herdr_bus::Timestamp::from_second(until.as_second() + 24 * 3600).unwrap();
    format!("held: check the error rate, waits until {until}, deployed at {at}")
}

#[test]
fn deploy_hold_names_the_commit_then_its_deploy_and_releases_once_the_delay_passed() {
    let setup = queued_without_room("deploy-hold-phases");
    let reply = deploy_hold(&setup, &format!("owner/repo@{C}"), "24h");
    assert_eq!(reply, format!("task 1 {}\n", waits(", then 24 h")));

    let recent = hours_from_now(-1);
    setup.publish(&status(5, "success", &recent, &[C]));
    until_held_as(&setup, "held", &deployed_at(&recent));
}

#[test]
fn deploy_hold_on_a_commit_already_live_at_the_call_counts_from_its_deploy() {
    let setup = queued_without_room("deploy-hold-live");
    setup.publish(&status(5, "success", "2026-01-01T00:00:00Z", &[]));
    setup.publish(&live(C, 5, "2026-01-01T00:00:00Z"));
    std::thread::sleep(Duration::from_secs(2));

    deploy_hold(&setup, &format!("owner/repo@{C}"), "1h");

    setup.until("tasks", |rows| rows[0][4] == "queued");
}

#[test]
fn deploy_hold_on_a_pull_request_deployed_before_its_merge_event_takes_the_merge_commit() {
    let mut setup = queued_without_room("deploy-hold-merge");
    let reply = deploy_hold(&setup, "owner/repo#7", "24h");
    assert_eq!(
        reply,
        "task 1 held: check the error rate, waits for owner/repo#7 to merge, then for its merge commit in production, then 24 h\n"
    );
    let recent = hours_from_now(-2);
    setup.publish(&status(5, "success", &recent, &[]));

    setup.crash();
    setup.start();
    setup.publish(&on_pull(
        "github.pull_request.closed",
        json!({ "merged": true, "merge_commit": MERGE, "github_id": 400, "head_branch": "feature" }),
    ));
    until_held_as(
        &setup,
        "held",
        "held: check the error rate, waits for owner/repo 9c1d0e7 in production, then 24 h",
    );

    setup.crash();
    setup.start();
    setup.publish(&live(MERGE, 5, &recent));
    until_held_as(&setup, "held", &deployed_at(&recent));

    setup.crash();
    setup.start();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(held_as(&setup, "1")[1], deployed_at(&recent));
}

#[test]
fn deploy_hold_counts_the_first_good_deploy_that_holds_the_commit() {
    let setup = queued_without_room("deploy-hold-two");
    deploy_hold(&setup, &format!("owner/repo@{C}"), "24h");
    let (first, second, third) = (hours_from_now(-5), hours_from_now(-3), hours_from_now(-1));

    setup.publish(&status(5, "success", &first, &[]));
    setup.publish(&status(6, "failure", &second, &[]));
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(held_as(&setup, "1")[1], waits(", then 24 h"));
    setup.publish(&status(7, "success", &third, &[C]));

    until_held_as(&setup, "held", &deployed_at(&third));
}

#[test]
fn deploy_hold_rolled_back_in_its_delay_waits_for_the_commit_again() {
    let setup = queued_without_room("deploy-hold-rollback");
    deploy_hold(&setup, &format!("owner/repo@{C}"), "24h");
    let (good, back, again) = (hours_from_now(-5), hours_from_now(-3), hours_from_now(-1));
    setup.publish(&status(5, "success", &good, &[C]));
    until_held_as(&setup, "held", &deployed_at(&good));

    setup.publish(&status(5, "inactive", &back, &[C]));
    setup.publish(&status(6, "success", &back, &[]));
    until_held_as(
        &setup,
        "held",
        &format!("{} (rolled back at {back})", waits(", then 24 h")),
    );

    setup.publish(&status(7, "success", &again, &[C]));
    until_held_as(&setup, "held", &deployed_at(&again));
}

#[test]
fn deploy_hold_for_a_full_utc_day_ends_at_the_second_midnight_after_the_deploy() {
    let setup = queued_without_room("deploy-hold-day");
    deploy_hold(&setup, &format!("owner/repo@{C}"), "full_utc_day");

    setup.publish(&status(5, "success", "2099-12-31T23:59:59Z", &[C]));

    until_held_as(
        &setup,
        "held",
        "held: check the error rate, waits until 2100-01-02T00:00:00Z, deployed at 2099-12-31T23:59:59Z",
    );
}

#[test]
fn deploy_hold_that_waits_past_its_give_up_day_asks_once_and_still_waits() {
    let setup = queued_without_room("deploy-hold-give-up");
    person(
        &setup,
        "hold",
        &[
            "1",
            "--reason",
            "check",
            "--deployed",
            &format!("owner/repo@{C}"),
            "--environment",
            "production",
            "--give-up-days",
            "30",
        ],
    );
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE deploy_holds SET give_up = '2000-01-01T00:00:00.000Z'",
        [],
    )
    .unwrap();

    let asks = setup.until("asks", |rows| !rows.is_empty());
    std::thread::sleep(Duration::from_secs(2));

    assert_eq!(setup.rows("asks").len(), 1, "{asks:?}");
    let question = asks[0].join(" ");
    assert!(
        question.contains(&format!(
            "Commit owner/repo {C} is still not live in production after 30 days"
        )),
        "{question}"
    );
    assert_eq!(held_as(&setup, "1")[0], "held");
    setup.publish(&status(5, "success", "2000-01-01T00:00:00Z", &[C]));
    setup.until("tasks", |rows| rows[0][4] == "queued");
}

#[test]
fn deploy_hold_shows_an_unreadable_environment_and_a_new_call_is_refused() {
    let setup = queued_without_room("deploy-hold-unreadable");
    deploy_hold(&setup, &format!("owner/repo@{C}"), "24h");

    setup.publish(&Message::new(
        "github.deployment.unreadable",
        json!({ "repo": "owner/repo", "environment": "production", "cause": "environment",
            "error": "owner/repo has no environment production", "time": hours_from_now(0) }),
    ));

    until_held_as(
        &setup,
        "held",
        &format!(
            "{} (cannot read deployments of production in owner/repo: owner/repo has no environment production)",
            waits(", then 24 h")
        ),
    );
    setup.priory(&["release", "1"]);
    setup.until("tasks", |rows| rows[0][4] == "queued");
    let refused = setup.priory(&[
        "hold",
        "1",
        "--reason",
        "again",
        "--deployed",
        &format!("owner/repo@{C}"),
        "--environment",
        "production",
    ]);
    let said = String::from_utf8_lossy(&refused.stdout).to_string()
        + &String::from_utf8_lossy(&refused.stderr);
    assert!(
        said.contains("owner/repo has no environment production"),
        "{said}"
    );
}

#[test]
fn deploy_hold_is_polled_by_the_intake_and_released_by_a_tag_deploy() {
    let setup = queued_without_room("deploy-hold-intake");
    deploy_hold(&setup, &format!("owner/repo@{C}"), "1h");
    let at = "2026-01-01T10:00:00Z";
    let list = json!([{ "id": 9, "sha": MERGE, "ref": "v1.2.0", "environment": "production",
        "updated_at": at }]);
    let statuses = json!([{ "state": "success", "created_at": at }]);
    let gh = setup.dir.join("bin/gh");
    fs::create_dir_all(gh.parent().unwrap()).unwrap();
    for (name, answer) in [("list", &list), ("statuses", &statuses)] {
        fs::write(
            setup.dir.join(format!("gh-{name}.json")),
            answer.to_string(),
        )
        .unwrap();
    }
    fs::write(
        &gh,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{dir}/gh-args'\ncase \"$*\" in\n  \"api repos/owner/repo/deployments/9/statuses\"*) cat '{dir}/gh-statuses.json' ;;\n  \"api repos/owner/repo/deployments\"*) cat '{dir}/gh-list.json' ;;\n  \"api repos/owner/repo/compare/{C}...{MERGE}\"*) echo '{{\"status\":\"ahead\"}}' ;;\n  *) echo '[]' ;;\nesac\n",
            dir = setup.dir.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();

    setup.intake();

    setup.until("tasks", |rows| rows[0][4] == "queued");
    let args = fs::read_to_string(setup.dir.join("gh-args")).unwrap();
    let lists = args
        .lines()
        .filter(|line| line.starts_with("api repos/owner/repo/deployments -X"))
        .count();
    assert_eq!(lists, 1, "{args}");
}

#[test]
fn deploy_hold_past_its_delay_waits_while_its_environment_is_unreadable_then_a_read_releases_it() {
    let setup = queued_without_room("deploy-hold-unread-delay");
    deploy_hold(&setup, "owner/repo#7", "1h");
    let recent = hours_from_now(-2);
    setup.publish(&status(5, "success", &recent, &[MERGE]));
    setup.publish(&Message::new(
        "github.deployment.unreadable",
        json!({ "repo": "owner/repo", "environment": "production",
            "error": "Bad credentials (HTTP 401)", "time": hours_from_now(0) }),
    ));
    setup.publish(&on_pull(
        "github.pull_request.closed",
        json!({ "merged": true, "merge_commit": MERGE, "github_id": 401, "head_branch": "feature" }),
    ));

    setup.until("tasks", |rows| {
        rows[0][4] == "held"
            && rows[0][7].contains("deployed at")
            && rows[0][7].contains(
                "(cannot read deployments of production in owner/repo: Bad credentials (HTTP 401))",
            )
    });
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(held_as(&setup, "1")[0], "held");

    setup.publish(&Message::new(
        "github.deployment.read",
        json!({ "repo": "owner/repo", "environment": "production", "unknown": [],
            "time": hours_from_now(0) }),
    ));
    setup.until("tasks", |rows| rows[0][4] == "queued");
}

#[test]
fn deploy_hold_on_a_commit_github_does_not_know_says_so() {
    let setup = queued_without_room("deploy-hold-unknown");
    deploy_hold(&setup, &format!("owner/repo@{C}"), "24h");

    setup.publish(&Message::new(
        "github.deployment.read",
        json!({ "repo": "owner/repo", "environment": "production", "unknown": [C],
            "time": hours_from_now(0) }),
    ));

    until_held_as(
        &setup,
        "held",
        &format!(
            "{} (GitHub does not know commit {C} in owner/repo: a commit lost in a squash merge never deploys, so hold on its pull request)",
            waits(", then 24 h")
        ),
    );
}

#[test]
fn deploy_later_check_keeps_until_null_and_names_what_it_waits_for() {
    let mut setup = super::later_checks::leaving("deploy-later");
    setup.calls(&[json!([
        { "name": "check_later", "arguments": {
            "title": "Compare errors",
            "text": "Compare the error counts with the day before the deploy.",
            "when": { "deployed": { "commit": C, "environment": "production" }, "then": { "hours": 24 } },
        } },
        result("passed")
    ])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        super::later_checks::checks_of(rows, super::later_checks::PARENT)
            .iter()
            .any(|row| row[4] == "held")
    });

    let parent = setup.task_json("1");
    assert_eq!(
        parent["checks"][0]["until"],
        serde_json::Value::Null,
        "{parent}"
    );
    assert_eq!(
        parent["checks"][0]["waits"],
        format!("owner/repo {C} is live in production, then 24 h"),
        "{parent}"
    );
    let reason = parent["reason"].as_str().unwrap_or_default();
    assert!(
        reason.contains(&format!(
            "waits until owner/repo {C} is live in production, then 24 h"
        )),
        "{reason}"
    );
}

#[test]
fn deploy_hold_probe2_rolled_back_before_the_hold() {
    let setup = queued_without_room("deploy-hold-p2");
    deploy_hold(&setup, &format!("owner/repo@{C}"), "1h");
    let at = "2026-01-01T10:00:00Z";
    let list = json!([{ "id": 10, "sha": "0000000000000000000000000000000000000001", "ref": "v1.1.0", "environment": "production",
        "updated_at": "2026-01-02T10:00:00Z" }, { "id": 9, "sha": MERGE, "ref": "v1.2.0", "environment": "production",
        "updated_at": at }]);
    let statuses = json!([{ "state": "success", "created_at": at }]);
    let gh = setup.dir.join("bin/gh");
    fs::create_dir_all(gh.parent().unwrap()).unwrap();
    for (name, answer) in [
        ("list", &list),
        ("statuses", &statuses),
        (
            "statuses10",
            &json!([{ "state": "success", "created_at": "2026-01-02T10:00:00Z" }]),
        ),
    ] {
        fs::write(
            setup.dir.join(format!("gh-{name}.json")),
            answer.to_string(),
        )
        .unwrap();
    }
    fs::write(
        &gh,
        format!(
            "#!/bin/sh\necho \"$*\" >> '{dir}/gh-args'\ncase \"$*\" in\n  \"api repos/owner/repo/deployments/9/statuses\"*) cat '{dir}/gh-statuses.json' ;;\n  \"api repos/owner/repo/deployments/10/statuses\"*) cat '{dir}/gh-statuses10.json' ;;\n  \"api repos/owner/repo/deployments\"*) cat '{dir}/gh-list.json' ;;\n  \"api repos/owner/repo/compare/{C}...{MERGE}\"*) echo '{{\"status\":\"ahead\"}}' ;;\n  \"api repos/owner/repo/compare/\"*) echo '{{\"status\":\"behind\"}}' ;;\n  *) echo '[]' ;;\nesac\n",
            dir = setup.dir.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();

    setup.intake();

    // Deployment 9 holds the commit and stays `success`, but 10, deployed after it, does not.
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(held_as(&setup, "1")[0], "held", "{:?}", setup.rows("tasks"));
}

#[test]
fn deploy_hold_probe2_unreadable_after_its_deploy_asks_someone() {
    let setup = queued_without_room("deploy-hold-p2-ask");
    deploy_hold(&setup, &format!("owner/repo@{C}"), "3h");
    setup.publish(&status(5, "success", &hours_from_now(-2), &[C]));
    setup.until("tasks", |rows| rows[0][7].contains("deployed at"));
    let quiet = || {
        rusqlite::Connection::open(setup.dir.join("priory.db"))
            .unwrap()
            .query_row("SELECT value FROM revision", [], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    std::thread::sleep(Duration::from_secs(3));
    let first = quiet();
    std::thread::sleep(Duration::from_secs(10));
    let quiet_bumps = quiet() - first;
    setup.publish(&Message::new(
        "github.deployment.unreadable",
        json!({ "repo": "owner/repo", "environment": "production",
            "error": "Not Found (HTTP 404)", "time": hours_from_now(-2) }),
    ));
    setup.until("tasks", |rows| rows[0][7].contains("cannot read"));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch("PRAGMA busy_timeout=5000; UPDATE deploy_holds SET give_up = '2000-01-01T00:00:00.000Z', then_minutes = 1; UPDATE holds SET until = '2026-01-01T00:00:00.000Z';").unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let revision = || {
        db.query_row("SELECT value FROM revision", [], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    let before = revision();
    std::thread::sleep(Duration::from_secs(10));
    // Judged on every tick, it writes no more than a quiet hold does.
    let bumps = revision() - before;
    assert!(
        bumps <= quiet_bumps + 1,
        "{bumps} bumps against {quiet_bumps}"
    );
    assert_eq!(setup.rows("asks").len(), 1, "{:?}", setup.rows("asks"));
}

/// An event of production in owner/repo from the intake, at `hours` from now.
fn read_event(kind: &str, hours: i64, extra: serde_json::Value) -> Message {
    let mut data =
        json!({ "repo": "owner/repo", "environment": "production", "time": hours_from_now(hours) });
    for (key, value) in extra.as_object().unwrap() {
        data[key] = value.clone();
    }
    Message::new(kind, data)
}

fn outage(hours: i64) -> Message {
    read_event(
        "github.deployment.unreadable",
        hours,
        json!({ "error": "Bad credentials (HTTP 401)" }),
    )
}

fn good_read() -> Message {
    read_event("github.deployment.read", 0, json!({ "unknown": [] }))
}

#[test]
fn deploy_hold_whose_rollback_reads_after_an_outage_withdraws_the_ask_and_can_give_up_later() {
    let setup = queued_without_room("deploy-hold-outage-rollback");
    deploy_hold(&setup, &format!("owner/repo@{C}"), "3h");
    setup.publish(&status(5, "success", &hours_from_now(-2), &[C]));
    setup.until("tasks", |rows| rows[0][7].contains("deployed at"));
    setup.publish(&outage(-2));
    setup.until("tasks", |rows| rows[0][7].contains("cannot read"));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch("PRAGMA busy_timeout=5000; UPDATE deploy_holds SET then_minutes = 1; UPDATE holds SET until = '2026-01-01T00:00:00.000Z';").unwrap();
    let asks = setup.until("asks", |rows| !rows.is_empty());
    assert!(
        asks[0].join(" ").contains("was deployed to production"),
        "{asks:?}"
    );

    setup.publish(&status(6, "success", &hours_from_now(-1), &[]));
    setup.publish(&good_read());
    setup.until("tasks", |rows| rows[0][7].contains("rolled back"));
    setup.until("asks", |rows| rows.is_empty());
    let withdrawn: String = db
        .query_row("SELECT withdrawn_reason FROM asks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(withdrawn, "moved-on");
    assert_eq!(held_as(&setup, "1")[0], "held");

    db.execute_batch("UPDATE deploy_holds SET give_up = '2000-01-01T00:00:00.000Z';")
        .unwrap();
    let asks = setup.until("asks", |rows| !rows.is_empty());
    assert!(
        asks[0]
            .join(" ")
            .contains("is still not live in production"),
        "{asks:?}"
    );
    setup.publish(&status(8, "success", &hours_from_now(-1), &[C]));
    setup.until("tasks", |rows| rows[0][4] == "queued");
}

#[test]
fn deploy_hold_past_its_delay_asks_no_one_for_one_fresh_bad_read() {
    let setup = queued_without_room("deploy-hold-one-bad-read");
    deploy_hold(&setup, &format!("owner/repo@{C}"), "3h");
    setup.publish(&outage(0));
    setup.publish(&status(5, "success", &hours_from_now(-5), &[C]));
    setup.until("tasks", |rows| rows[0][7].contains("cannot read"));
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(setup.rows("asks").len(), 0, "{:?}", setup.rows("asks"));
    setup.publish(&good_read());
    setup.until("tasks", |rows| rows[0][4] == "queued");
}

/// Holds task `task` until commit C is live in `environment`, and returns the exit.
fn hold_on(setup: &Setup, task: &str, environment: &str) -> std::process::Output {
    setup.priory(&[
        "hold",
        task,
        "--reason",
        "check",
        "--deployed",
        &format!("owner/repo@{C}"),
        "--environment",
        environment,
    ])
}

fn open_asks(setup: &Setup) -> Vec<String> {
    setup.rows("asks").iter().map(|row| row.join(" ")).collect()
}

#[test]
fn deploy_holds_on_an_environment_unreadable_for_an_hour_share_one_ask_until_a_read_works() {
    let setup = queued_without_room("deploy-hold-shared-ask");
    setup.publish(&requested(43));
    setup.publish(&requested(44));
    setup.until("tasks", |rows| rows.len() == 3);
    for task in ["1", "2"] {
        assert!(hold_on(&setup, task, "production").status.success());
    }
    setup.publish(&read_event(
        "github.deployment.unreadable",
        -2,
        json!({ "error": "Resource not accessible by integration (HTTP 403)",
            "cause": "permission", "permission": "Deployments: read" }),
    ));

    let asks = setup.until("asks", |rows| !rows.is_empty());
    let question = asks[0].join(" ");
    for words in [
        "its token lacks Deployments: read",
        "make a new installation token",
        &format!("Task 1 waits on commit owner/repo {C}"),
        "task 2 waits on",
    ] {
        assert!(question.contains(words), "{words}: {question}");
    }
    // A missing permission refuses no new hold, which joins the open ask.
    let third = hold_on(&setup, "3", "production");
    assert!(third.status.success(), "{third:?}");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let shared = || {
        db.query_row(
            "SELECT count(DISTINCT ask), count(*) FROM holds WHERE ask IS NOT NULL AND released IS NULL",
            [],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
        .unwrap()
    };
    let started = std::time::Instant::now();
    while shared() != (1, 3) && started.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(shared(), (1, 3));
    assert_eq!(open_asks(&setup).len(), 1);

    setup.publish(&good_read());
    setup.until("asks", |rows| rows.is_empty());
    assert_eq!(shared(), (0, 0));
    assert_eq!(held_as(&setup, "2")[0], "held");
    setup.publish(&status(5, "success", &hours_from_now(-1), &[C]));
    setup.until("tasks", |rows| rows.iter().all(|row| row[4] == "queued"));
}

#[test]
fn deploy_hold_on_a_name_the_repository_does_not_have_is_refused_once_the_intake_listed_its_environments()
 {
    let mut setup = Setup::new("deploy-hold-wrong-name");
    setup.memory(0);
    // Published before the task's request, so the daemon has read it once the task is there.
    setup.publish(&Message::new(
        "github.deployment.read",
        json!({ "repo": "owner/repo", "environment": "staging", "unknown": [],
            "environments": ["production-eu", "staging"], "environment_count": 2,
            "time": hours_from_now(0) }),
    ));
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1);
    let refused = hold_on(&setup, "1", "production");
    let refused = String::from_utf8_lossy(&refused.stdout).to_string()
        + &String::from_utf8_lossy(&refused.stderr);
    assert!(
        refused.contains(
            "owner/repo has no environment production: wait on one of production-eu, staging"
        ),
        "{refused}"
    );
    assert!(hold_on(&setup, "1", "production-eu").status.success());
}

#[test]
fn deploy_hold_on_a_wrong_name_asks_with_the_real_ones_and_waits_on_the_one_answered() {
    let setup = queued_without_room("deploy-hold-wait-on");
    assert!(hold_on(&setup, "1", "production").status.success());
    setup.publish(&read_event(
        "github.deployment.unreadable",
        -2,
        json!({ "error": "owner/repo has no environment production", "cause": "environment",
            "environments": ["production-eu", "staging"], "environment_count": 2 }),
    ));
    let asks = setup.until("asks", |rows| !rows.is_empty());
    let question = asks[0].join(" ");
    assert!(
        question.contains("Its environments are production-eu, staging")
            && question.contains("wait on production-eu"),
        "{question}"
    );

    person(
        &setup,
        "answer",
        &["--revision", "1", "1", "wait on production-eu"],
    );
    setup.until("tasks", |rows| {
        rows[0][7] == format!("held: check, waits for owner/repo {C} in production-eu")
    });
    setup.publish(&Message::new(
        STATUS,
        json!({ "repo": "owner/repo", "environment": "production-eu", "deployment": 9,
            "ref": "main", "sha": MERGE, "state": "success", "time": hours_from_now(-1),
            "succeeded": hours_from_now(-1), "contains": [C] }),
    ));
    setup.until("tasks", |rows| rows[0][4] == "queued");
}

/// The open asks as id, task, revision and question.
fn open_ask_rows(setup: &Setup) -> Vec<(i64, i64, i64, String)> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    db.prepare(
        "SELECT id, task, revision, question FROM asks
         WHERE answer IS NULL AND withdrawn IS NULL ORDER BY id",
    )
    .unwrap()
    .query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// Waits until the one open ask satisfies `done`, and returns it.
fn until_ask(
    setup: &Setup,
    done: impl Fn(&(i64, i64, i64, String)) -> bool,
) -> (i64, i64, i64, String) {
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    loop {
        let asks = open_ask_rows(setup);
        if let [one] = asks.as_slice()
            && done(one)
        {
            return one.clone();
        }
        assert!(std::time::Instant::now() < deadline, "{asks:#?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Three queued tasks, each held on commit C in production, which turned unreadable two hours ago.
fn three_unreadable(name: &str) -> Setup {
    let setup = queued_without_room(name);
    setup.publish(&requested(43));
    setup.publish(&requested(44));
    setup.until("tasks", |rows| rows.len() == 3);
    for task in ["1", "2", "3"] {
        assert!(hold_on(&setup, task, "production").status.success());
    }
    setup.publish(&read_event(
        "github.deployment.unreadable",
        -2,
        json!({ "error": "Resource not accessible by integration (HTTP 403)",
            "cause": "permission", "permission": "Deployments: read" }),
    ));
    setup
}

fn names(question: &str, task: i64) -> bool {
    question.contains(&format!("ask {task} waits on"))
}

#[test]
fn a_task_that_leaves_a_shared_ask_leaves_it_open_and_rewritten_for_the_others() {
    let setup = three_unreadable("deploy-hold-leave");
    let (ask, owner, _, _) = until_ask(&setup, |one| (1..=3).all(|task| names(&one.3, task)));
    assert_eq!(owner, 1);

    person(&setup, "release", &["2"]);
    let (id, _, after_release, _) = until_ask(&setup, |one| !names(&one.3, 2));
    assert_eq!(id, ask, "a release by hand keeps the ask");

    person(&setup, "cancel", &["1"]);
    let (id, owner, _, question) = until_ask(&setup, |one| !names(&one.3, 1));
    assert_eq!(
        (id, owner),
        (ask, 3),
        "the ask moves to a task that still waits"
    );
    assert!(names(&question, 3), "{question}");

    person(&setup, "revive", &["1"]);
    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[0] == "1" && ["queued", "ready"].contains(&row[4].as_str()))
    });
    assert!(hold_on(&setup, "1", "production").status.success());
    let (id, _, revision, _) = until_ask(&setup, |one| names(&one.3, 1));
    assert_eq!(id, ask, "a hold that joins rewrites the open ask");
    assert!(revision > after_release, "{revision} after {after_release}");
    let stale = setup.priory(&[
        "answer",
        "--revision",
        &after_release.to_string(),
        &ask.to_string(),
        "drop",
    ]);
    assert!(!stale.status.success(), "{stale:?}");
    assert_eq!(held_as(&setup, "3")[0], "held");
}

#[test]
fn holds_whose_shared_ask_closed_for_another_reason_are_asked_again_with_the_newest_cause() {
    let setup = three_unreadable("deploy-hold-closed");
    let (first, owner, _, _) = until_ask(&setup, |one| (1..=3).all(|task| names(&one.3, task)));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(5)).unwrap();
    // The owner ends where no hold code runs, so only the task-ended trigger closes its ask.
    db.execute("UPDATE tasks SET state = 'failed' WHERE id = ?1", [owner])
        .unwrap();
    let (second, owner, _, _) = until_ask(&setup, |one| one.0 != first);
    assert_ne!(owner, 1);

    // An answer that is none of the options goes to the task as text: the ask stays open for all.
    let revision = open_ask_rows(&setup)[0].2.to_string();
    person(
        &setup,
        "answer",
        &[
            "--revision",
            &revision,
            &second.to_string(),
            "not yet, ask the platform team",
        ],
    );
    std::thread::sleep(Duration::from_secs(3));
    let (third, _, _, _) = until_ask(&setup, |one| one.0 == second);

    setup.publish(&read_event(
        "github.deployment.unreadable",
        0,
        json!({ "error": "owner/repo has no environment production", "cause": "environment",
            "since": hours_from_now(-2), "environments": ["production-eu"], "environment_count": 1 }),
    ));
    let (id, _, _, question) = until_ask(&setup, |one| {
        one.3.contains("has no environment production")
    });
    assert_eq!(id, third);
    assert!(!question.contains("Deployments: read"), "{question}");
}
