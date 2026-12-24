//! An open pull request wait whose close event never arrived is read again once it is 30 minutes
//! stale (docs/daemon/waits.md#waits).

use super::*;

impl Setup {
    /// How many times the fake `gh` printed a pull request's state.
    fn views(&self) -> usize {
        fs::read_to_string(self.dir.join("fake/gh.log"))
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with(r#"["pr","view""#))
            .count()
    }

    /// Waits up to `seconds` until the fake `gh` printed `count` states.
    #[track_caller]
    fn until_views(&self, count: usize, seconds: u64) {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        while self.views() < count {
            assert!(
                Instant::now() < deadline,
                "{} views, not {count}",
                self.views()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        // Lets each read print its state before the test changes it.
        std::thread::sleep(Duration::from_secs(1));
    }

    /// Stores every wait as if its last read was 31 minutes ago.
    fn age_waits(&self) {
        self.edit(
            "UPDATE waits SET created = strftime('%Y-%m-%dT%H:%M:%SZ', created, '-31 minutes')",
        );
    }
}

#[test]
fn a_stale_wait_on_a_pull_request_whose_close_was_lost_wakes_the_task() {
    let setup = asleep_on("reread-lost-close", on_pull_7("checks"));
    setup.until_views(1, 60);

    fs::write(setup.dir.join("fake/pr-state"), "MERGED\n").unwrap();
    setup.age_waits();

    setup.within(120, "outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        unmarked(&setup.typed()[1])
            .starts_with("wait 1 fired: github:owner/repo#7 is already merged\n"),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_stale_wait_on_an_open_pull_request_is_read_again_and_stays_open() {
    let setup = asleep_on("reread-open", on_pull_7("review"));
    setup.until_views(1, 60);

    setup.age_waits();

    setup.until_views(2, 120);
    stays_asleep(&setup);
    assert_eq!(setup.rows("waits").len(), 1);
}

#[test]
fn one_sweep_reads_at_most_five_stale_waits() {
    let pulls: Vec<_> = (7..=12)
        .map(|number| json!({ "type": "checks", "repo": "owner/repo", "pull_request": number }))
        .collect();
    let mut setup = Setup::new("reread-bound");
    setup.calls(&[json!({ "name": "wait", "arguments": { "any": pulls } })]);
    setup.publish(&requested(42));
    setup.start();
    setup.until_views(6, 60);

    setup.age_waits();

    setup.until_views(11, 120);
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(setup.views(), 11, "one sweep read more than five");
    setup.until_views(12, 120);
    assert_eq!(setup.rows("waits").len(), 6);
}

#[test]
fn a_green_gate_whose_merge_was_lost_enters_the_step_after_the_merge() {
    let mut setup = Setup::with_workflow("reread-gate-merged", AFTER_MERGE);
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
        json!({ "name": "result", "arguments": { "outcome": "quiet", "summary": "all quiet" } }),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.publish(&check(1, 0));
    stays_asleep_after(&setup, 2);

    fs::write(setup.dir.join("fake/pr-state"), "MERGED\n").unwrap();
    setup.age_waits();

    setup.within(120, "tasks", |rows| rows[0][4] == "done");
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_eq!(runs[2][2], "watch");
}

#[test]
fn a_gate_whose_close_was_lost_wakes_the_agent() {
    let setup = gated("reread-gate-closed");
    setup.publish(&check(1, 1));
    stays_asleep_after(&setup, 2);

    fs::write(setup.dir.join("fake/pr-state"), "CLOSED\n").unwrap();
    setup.age_waits();

    setup.within(120, "outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[2])
            .starts_with("wait 2 fired: github:owner/repo#7 closed without a merge\n"),
        "{typed:?}"
    );
}

#[test]
fn a_gate_on_an_open_pull_request_is_read_again_and_stays_open() {
    let setup = gated("reread-gate-open");
    setup.publish(&check(1, 1));
    stays_asleep_after(&setup, 2);
    let views = setup.views();

    setup.age_waits();

    setup.until_views(views + 1, 120);
    stays_asleep_after(&setup, 2);
}

#[test]
fn a_stacked_merge_the_reread_recorded_restacks_once_onto_the_base_the_stack_holds() {
    let setup = super::batch_entries::stacked_entry_opened("reread-gate-restack");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let commit: String = db
        .query_row(
            "SELECT head_sha FROM waits WHERE daemon AND resource = 'github:owner/repo#7'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    // The intake's newest pull request event on #7 names a base that a restack since moved to main.
    setup.publish(&on_pull_2(
        "github.pull_request.labeled",
        json!({ "title": "t", "label": "docs", "github_id": 9, "base_branch": "priory/0", "head_sha": commit }),
    ));
    setup.within(60, "outbox", |_| closes(&setup) == (0, 1));
    setup.edit("UPDATE pull_requests SET base = 'main' WHERE resource = 'github:owner/repo#7'");
    fs::write(setup.dir.join("fake/pr-state"), "MERGED\n").unwrap();
    setup.edit(
        "UPDATE waits SET created = strftime('%Y-%m-%dT%H:%M:%SZ', created, '-31 minutes')
         WHERE resource = 'github:owner/repo#7'",
    );

    let outbox = setup.within(120, "outbox", |rows| restacks(rows).len() == 1);
    let restack = restacks(&outbox);
    assert!(
        unmarked(&restack[0]).starts_with("#7 merged; rebase #8 onto main"),
        "{restack:?}"
    );
    assert_eq!(closes(&setup).0, 1);

    setup.publish(&on_pull_2(
        "github.pull_request.closed",
        json!({ "merged": true, "github_id": 400 }),
    ));
    setup.within(60, "outbox", |_| closes(&setup).0 == 2);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(restacks(&setup.rows("outbox")).len(), 1);
    let labels: Vec<_> = trace_records(&setup, "factory.step.labeled")
        .into_iter()
        .filter(|record| record["task"] == "2")
        .collect();
    assert_eq!(labels.len(), 1, "{labels:?}");
}

/// The prompts that tell task 3 to restack.
fn restacks(outbox: &[Vec<String>]) -> Vec<String> {
    outbox
        .iter()
        .filter(|row| row[1] == "3" && row[4].contains("merged; rebase"))
        .map(|row| row[4].clone())
        .collect()
}

/// How many closes and how many `docs` labels of #7 the inbox holds.
fn closes(setup: &Setup) -> (i64, i64) {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let count = |sql: &str| db.query_row(sql, [], |row| row.get(0)).unwrap();
    (
        count(
            "SELECT count(*) FROM inbox WHERE type = 'github.pull_request.closed'
             AND json_extract(data, '$.pull_request') = 7",
        ),
        count(
            "SELECT count(*) FROM inbox WHERE type = 'github.pull_request.labeled'
             AND json_extract(data, '$.label') = 'docs'",
        ),
    )
}
