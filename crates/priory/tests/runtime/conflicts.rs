//! A pull request that conflicts with its base wakes its worker once per head, and a gate whose
//! head no check ran on wakes it once before `ci_timeout` asks a person
//! (docs/daemon/waits.md#a-pull-request-that-conflicts-with-its-base).

use super::*;

const TIP: &str = "bbb0000000000000000000000000000000000000";

/// The intake's read that pull request 7 conflicts with `main` at `TIP`.
fn conflicted() -> Message {
    on_pull(
        "github.pull_request.conflicted",
        json!({ "url": "https://github.com/owner/repo/pull/7", "base_sha": TIP }),
    )
}

const WOKEN: &str = "wait 2 fired: github:owner/repo#7 at abc0000 conflicts with its base main at \
    bbb0000. Update the branch onto main: follow the repository's own rule for a rebase or a \
    merge, and without one merge main in, with no force push. Resolve the conflicts, run the \
    checks they touch, push, and send your result again with the new commit.";

/// The outbox texts that start with `line`.
fn woke_with(setup: &Setup, line: &str) -> Vec<String> {
    setup
        .rows("outbox")
        .into_iter()
        .map(|row| row[4].clone())
        .filter(|text| text.starts_with(line))
        .collect()
}

impl Setup {
    fn age_gate_by(&self, wait: i64, ago: &str) {
        self.edit(&format!(
            "UPDATE waits SET created = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '{ago}') WHERE id = {wait}"
        ));
    }
}

#[test]
fn a_conflict_wakes_the_worker_at_once_with_no_ask() {
    let setup = gated("conflict-wakes");
    setup.publish(&check(1, 1));
    stays_asleep_after(&setup, 2);

    setup.publish(&conflicted());

    setup.until("runs", |rows| rows.len() == 3);
    setup.until("outbox", |rows| {
        rows.iter().any(|row| row[4].starts_with("wait 2 fired"))
    });
    assert_eq!(woke_with(&setup, "wait 2 fired").len(), 1);
    assert!(
        woke_with(&setup, "wait 2 fired")[0].starts_with(WOKEN),
        "{:?}",
        woke_with(&setup, "wait 2 fired")
    );
    assert!(open_asks(&setup).is_empty());
}

#[test]
fn the_same_conflict_after_a_wake_asks_a_person_once() {
    let setup = gated("conflict-again");
    setup.calls(&[passed_at(ABC)]);

    setup.publish(&conflicted());

    setup.until("asks", |rows| rows.len() == 1);
    let asks = open_asks(&setup);
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["id"], "ci-conflict-1-3");
    assert_eq!(
        asks[0]["title"],
        "ci-conflict: github:owner/repo#7 at abc0000"
    );
    assert_eq!(
        asks[0]["question"],
        "github:owner/repo#7 at abc0000 still conflicts with main, now at bbb0000. The worker \
         was woken once to update this commit, and pushed none. What should the worker do?"
    );
    assert_eq!(woke_with(&setup, "wait 2 fired").len(), 1);
    stays_asleep_after(&setup, 3);
    assert_eq!(open_asks(&setup).len(), 1);
}

#[test]
fn a_green_gate_that_waits_for_the_merge_wakes_on_a_conflict() {
    let mut setup = Setup::with_workflow("conflict-green", AFTER_MERGE);
    setup.calls(&[wait(on_pull_7("review")), passed_at(ABC)]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.publish(&check(1, 0));
    stays_asleep_after(&setup, 2);

    setup.publish(&conflicted());

    setup.until("runs", |rows| rows.len() == 3);
    assert!(woke_with(&setup, "wait 2 fired")[0].starts_with(WOKEN));
    assert!(open_asks(&setup).is_empty());
}

#[test]
fn a_timeout_with_no_check_run_wakes_the_worker_first_then_asks() {
    let setup = gated("conflict-no-checks");
    setup.calls(&[passed_at(DEF)]);

    setup.age_gate_by(2, "-2 hours");

    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    let woke = woke_with(&setup, "wait 2 fired");
    assert_eq!(woke.len(), 1, "{woke:?}");
    assert!(
        woke[0].starts_with(
            "wait 2 fired: no check ran on github:owner/repo#7 at abc0000 in 1h. Find out why, \
             and as a first attempt: Update the branch onto main: follow the repository's own \
             rule"
        ),
        "{woke:?}"
    );
    assert!(open_asks(&setup).is_empty());

    setup.age_gate_by(3, "-2 hours");

    setup.until("asks", |rows| rows.len() == 1);
    let asks = open_asks(&setup);
    assert_eq!(asks[0]["id"], "ci-timeout-1-3");
    assert_eq!(
        asks[0]["question"],
        "No check ran on github:owner/repo#7 at def0000 in 1h, and the worker already had one \
         wake to find out why. What should the worker do?"
    );
    assert_eq!(setup.rows("runs").len(), 3);
}
