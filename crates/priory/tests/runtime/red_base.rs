//! A done gate whose red checks its base branch fails too waits for the base to turn green
//! (docs/daemon/waits.md#a-red-base-branch).

use super::*;

/// The checks at the tip `sha` of `main` in `owner/repo`, as the intake publishes them.
fn base(sha: &str, red: &[&str], passed: &[&str]) -> Message {
    base_lines(sha, red, passed, json!({}))
}

/// `base`, with `errors` the error line of each red check.
fn base_lines(sha: &str, red: &[&str], passed: &[&str], errors: serde_json::Value) -> Message {
    branch_at("main", sha, red, passed, errors)
}

/// The checks at the tip `sha` of `branch`, which an open pull request into `below` heads.
fn stacked(branch: &str, below: &str, sha: &str, red: &[&str], passed: &[&str]) -> Message {
    let mut snapshot = branch_at(branch, sha, red, passed, json!({}));
    snapshot.data["base_branch"] = json!(below);
    snapshot
}

fn branch_at(
    branch: &str,
    sha: &str,
    red: &[&str],
    passed: &[&str],
    errors: serde_json::Value,
) -> Message {
    Message::new(
        "github.branch.check_runs",
        json!({
            "repo": "owner/repo",
            "branch": branch,
            "head_sha": sha,
            "url": format!("https://github.com/owner/repo/commit/{sha}"),
            "red": red,
            "pending": [],
            "passed": passed,
            "errors": errors,
        }),
    )
    .subject(format!("owner/repo@{branch}"))
}

/// A red check `name` at `commit` of pull request `number`, GitHub's check run `id`.
fn red_on(number: u64, id: u64, name: &str, commit: &str) -> Message {
    let mut red = check(id, 0);
    red.data["pull_request"] = json!(number);
    red.data["name"] = json!(name);
    red.data["conclusion"] = json!("failure");
    red.data["failing"] = json!(1);
    red.data["head_sha"] = json!(commit);
    red.subject(format!("owner/repo#{number}"))
}

/// As `gated`, with `table` the body of the factory's `[repos."owner/repo"]` table.
fn gated_with(name: &str, table: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.recipes(table);
    setup.calls(&[wait(on_pull_7("review")), passed_at(ABC)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.gone("priory-1");
    setup
}

/// A mapping where a red `install` on the trunk fails the pull request's `ci` and `e2e`.
const INSTALL: &str = r#"base_checks = { install = ["ci", "e2e"] }"#;

const GHI: &str = "9990000000000000000000000000000000000000";

/// The reason of task `task`.
fn reason(setup: &Setup, task: i64) -> Option<String> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.query_row("SELECT reason FROM tasks WHERE id = ?1", [task], |row| {
        row.get(0)
    })
    .unwrap()
}

/// Polls until task `task`'s reason says it waits for main.
fn until_parked(setup: &Setup, task: i64) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(reason) = reason(setup, task).filter(|reason| reason.contains("main of")) {
            return reason;
        }
        assert!(
            Instant::now() < deadline,
            "task {task} never waited for main"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Polls until task `task`'s reason is `expected`, and returns its last reason.
fn until_reason(setup: &Setup, task: i64, expected: &str) -> Option<String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let now = reason(setup, task);
        if now.as_deref() == Some(expected) || Instant::now() > deadline {
            return now;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether the wait `wait` fired, and whether it was withdrawn.
fn gate_state(setup: &Setup, wait: i64) -> (bool, bool) {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.query_row(
        "SELECT fired IS NOT NULL, withdrawn IS NOT NULL FROM waits WHERE id = ?1",
        [wait],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .unwrap()
}

/// The desk's `base` rows.
fn base_rows(setup: &Setup) -> Vec<Vec<String>> {
    desk(setup, &[])
        .into_iter()
        .filter(|row| row[1] == "base")
        .collect()
}

#[test]
fn a_pull_request_failing_checks_its_red_base_fails_waits_for_the_base_and_wakes_once_green() {
    let setup = gated("red-base-waits");
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&base("m1", &["lint", "test"], &["build"]));

    setup.publish(&red_on(7, 1, "test", ABC));
    let reason = until_parked(&setup, 1);
    setup.publish(&red_on(7, 2, "lint", ABC));
    stays_asleep_after(&setup, 2);

    assert_eq!(
        reason,
        "waits for main of owner/repo to turn green: test fail there too"
    );
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));
    assert_eq!(
        until_parked(&setup, 1),
        "waits for main of owner/repo to turn green: lint, test fail there too"
    );
    assert_eq!(gate_state(&setup, 2), (false, false), "the gate stays open");
    let rows = base_rows(&setup);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0][2], "owner/repo@main");
    assert_eq!(
        rows[0][5],
        "main of owner/repo is red: lint, test; 1 task waits on it: 1"
    );

    setup.publish(&base("m2", &[], &["build", "lint", "test"]));

    let outbox = setup.until("outbox", |rows| {
        rows.iter().any(|row| row[4].contains("is green again"))
    });
    let line = outbox
        .iter()
        .find(|row| row[4].contains("is green again"))
        .unwrap();
    assert!(
        unmarked(&line[4]).starts_with(
            "wait 2 fired: main of owner/repo is green again at m2. Merge origin/main into your \
             branch (no rebase), push, and send your result again with the new commit"
        ),
        "{line:?}"
    );
    setup.until("runs", |rows| rows.len() == 3);
    assert!(base_rows(&setup).is_empty());
}

#[test]
fn a_check_the_base_passes_still_wakes_the_agent() {
    let setup = gated("red-base-own");
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&base("m1", &["lint"], &["test"]));

    setup.publish(&red_on(7, 1, "test", ABC));

    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("check test at abc0000"))
    });
    assert!(base_rows(&setup).is_empty(), "{outbox:?}");
    assert!(reason(&setup, 1).is_none_or(|reason| !reason.contains("main of")));
}

#[test]
fn a_check_with_no_base_reading_wakes_the_agent() {
    let setup = gated("red-base-unknown");
    setup.calls(&[passed_at(DEF)]);

    setup.publish(&red_on(7, 1, "test", ABC));

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("check test at abc0000"))
    });
    assert!(base_rows(&setup).is_empty());
}

#[test]
fn a_gate_that_waits_for_its_base_does_not_time_out() {
    let setup = gated("red-base-no-timeout");
    setup.publish(&base("m1", &["test"], &[]));
    setup.publish(&red_on(7, 1, "test", ABC));
    until_parked(&setup, 1);

    setup.edit(
        "UPDATE waits SET created = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-2 hours') WHERE id = 2",
    );

    stays_asleep_after(&setup, 2);
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));
    assert_eq!(base_rows(&setup).len(), 1);
}

#[test]
fn two_tasks_waiting_on_one_red_base_show_one_desk_row() {
    let setup = gated("red-base-two");
    setup.calls(&[wait(
        json!({ "type": "review", "repo": "owner/repo", "pull_request": 8 }),
    )]);
    setup.publish(&requested(43));
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    setup.calls(&[passed_at(GHI)]);
    let mut review = reviewed();
    review.data["pull_request"] = json!(8);
    review.data["github_id"] = json!(301);
    review.data["head_sha"] = json!(GHI);
    setup.publish(&review.subject("owner/repo#8"));
    setup.until("runs", |rows| rows.len() == 4 && rows[3][7] != "-");
    setup.publish(&base("m1", &["test"], &[]));

    setup.publish(&red_on(7, 1, "test", ABC));
    setup.publish(&red_on(8, 2, "test", GHI));
    until_parked(&setup, 1);
    until_parked(&setup, 2);

    let rows = base_rows(&setup);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(
        rows[0][5].starts_with("main of owner/repo is red: test; 2 tasks wait on it: "),
        "{rows:?}"
    );
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));
}

#[test]
fn a_gate_that_waits_for_its_base_past_red_base_timeout_asks_once() {
    let setup = gated("red-base-timeout");
    setup.publish(&base("m1", &["test"], &[]));
    setup.publish(&red_on(7, 1, "test", ABC));
    until_parked(&setup, 1);

    setup.edit("UPDATE parked_gates SET since = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-5 hours')");

    setup.until("asks", |rows| rows.len() == 1);
    let asks = open_asks(&setup);
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["id"], "red-base-timeout-1-2");
    assert_eq!(
        asks[0]["question"],
        "github:owner/repo#7 has waited 4h for main of owner/repo to turn green: test still \
         fail there. What should the worker do?"
    );
    assert_eq!(
        gate_state(&setup, 2),
        (false, true),
        "the ask ends the gate"
    );
    stays_asleep_after(&setup, 2);
    assert_eq!(open_asks(&setup).len(), 1, "it asks once");
    let stops: Vec<serde_json::Value> = setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.loop.stopped")
        .map(|record| record["data"].clone())
        .collect();
    assert_eq!(stops.len(), 1, "{stops:?}");
    assert_eq!(
        [&stops[0]["reason"], &stops[0]["ask"], &stops[0]["waited_s"]],
        [
            &json!("red-base-timeout"),
            &json!("red-base-timeout-1-2"),
            &json!(14400)
        ]
    );
}

#[test]
fn a_check_its_base_fails_with_another_error_line_wakes_the_agent() {
    let setup = gated("red-base-other-line");
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&base_lines(
        "m1",
        &["test"],
        &[],
        json!({ "test": "test a::b panicked" }),
    ));

    let mut red = red_on(7, 1, "test", ABC);
    red.data["error"] = json!("test fix::c panicked");
    setup.publish(&red);

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("check test at abc0000"))
    });
    assert!(base_rows(&setup).is_empty());
    assert!(reason(&setup, 1).is_none_or(|reason| !reason.contains("main of")));
}

#[test]
fn a_check_its_base_fails_with_the_same_error_line_waits() {
    let setup = gated("red-base-same-line");
    setup.publish(&base_lines(
        "m1",
        &["test"],
        &[],
        json!({ "test": "test a::b panicked" }),
    ));

    let mut red = red_on(7, 1, "test", ABC);
    red.data["error"] = json!("test a::b panicked");
    setup.publish(&red);

    assert_eq!(
        until_parked(&setup, 1),
        "waits for main of owner/repo to turn green: test fail there too"
    );
}

#[test]
fn a_check_with_no_run_at_the_new_tip_keeps_the_gate_waiting() {
    let setup = gated("red-base-no-run");
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&base("m1", &["test"], &["build"]));
    setup.publish(&red_on(7, 1, "test", ABC));
    until_parked(&setup, 1);

    setup.publish(&base("m2", &[], &["build"]));

    stays_asleep_after(&setup, 2);
    assert_eq!(gate_state(&setup, 2), (false, false), "the gate stays open");
    assert!(
        !setup
            .rows("outbox")
            .iter()
            .any(|row| row[4].contains("is green again")),
    );

    setup.publish(&base("m3", &[], &["build", "test"]));

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("is green again at m3"))
    });
}

#[test]
fn the_desk_row_of_a_red_base_carries_its_newest_error_line() {
    let setup = gated("red-base-new-line");
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&base_lines(
        "m1",
        &["lint", "test"],
        &[],
        json!({ "test": "test a::b panicked" }),
    ));
    setup.publish(&red_on(7, 1, "test", ABC));
    until_parked(&setup, 1);
    assert_eq!(
        base_rows(&setup)[0][5],
        "main of owner/repo is red: lint, test (test a::b panicked); 1 task waits on it: 1"
    );

    // Main moves to a new tip that fails the same checks for another reason.
    setup.publish(&base_lines(
        "m2",
        &["lint", "test"],
        &[],
        json!({ "lint": "src/c.rs:3: unused import", "test": "test d::e panicked" }),
    ));

    let deadline = Instant::now() + Duration::from_secs(30);
    let row = loop {
        let row = base_rows(&setup)[0][5].clone();
        if row.contains("d::e") || Instant::now() > deadline {
            break row;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(
        row,
        "main of owner/repo is red: lint (src/c.rs:3: unused import), test (test d::e panicked); \
         1 task waits on it: 1"
    );
    assert_eq!(gate_state(&setup, 2), (false, false), "the gate stays open");
}

#[test]
fn a_stack_on_a_red_trunk_waits_for_the_trunk_and_wakes_once_it_is_green() {
    let setup = gated("red-base-stack");
    setup.calls(&[passed_at(DEF)]);
    // The pull request merges into `lower`, another pull request's branch, which merges into main.
    setup.publish(&stacked("lower", "main", "l1", &["ci"], &[]));
    setup.publish(&base("m1", &["e2e"], &["build"]));

    let mut ci = red_on(7, 1, "ci", ABC);
    ci.data["base_branch"] = json!("lower");
    let mut e2e = red_on(7, 2, "e2e", ABC);
    e2e.data["base_branch"] = json!("lower");
    setup.publish(&ci);
    setup.publish(&e2e);

    let parked = "waits for main of owner/repo to turn green: ci, e2e fail there too";
    assert_eq!(until_reason(&setup, 1, parked).as_deref(), Some(parked));
    stays_asleep_after(&setup, 2);
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));

    // Main never runs `ci`, so its green `e2e` is enough.
    setup.publish(&base("m2", &[], &["build", "e2e"]));

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("main of owner/repo is green again at m2"))
    });
}

#[test]
fn a_pull_request_check_a_red_trunk_check_stands_for_waits_whatever_its_error_line() {
    let setup = gated_with("red-base-mapped", INSTALL);
    setup.publish(&base("m1", &["install"], &["build"]));

    let mut ci = red_on(7, 1, "ci", ABC);
    ci.data["error"] = json!("ERR! lockfile out of date");
    setup.publish(&ci);
    setup.publish(&red_on(7, 2, "e2e", ABC));

    let parked = "waits for main of owner/repo to turn green: ci, e2e fail there too";
    assert_eq!(until_reason(&setup, 1, parked).as_deref(), Some(parked));
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));

    setup.publish(&base("m2", &[], &["build", "install"]));

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("main of owner/repo is green again at m2"))
    });
}

#[test]
fn a_pull_request_check_no_red_trunk_check_stands_for_wakes_the_agent() {
    let setup = gated_with("red-base-unmapped", INSTALL);
    setup.calls(&[passed_at(DEF)]);
    setup.publish(&base("m1", &["install"], &["lint"]));

    setup.publish(&red_on(7, 1, "lint", ABC));

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("check lint at abc0000"))
    });
    assert!(base_rows(&setup).is_empty());
}
