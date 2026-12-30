//! A task owns the pull request it opened on a branch of any name, by its result at the pull
//! request's head (docs/daemon/waits.md#red-checks-with-no-wait).

use super::red_ci::{an_hour, publish_routed, red};
use super::*;

/// One step that may push, as a nightly cleanup's: its result's commit is the head it pushed.
pub(super) const PUSHES: &str = r#"
start = "implement"
overlap = false

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Clean up."
effect = "irreversible"
autonomous = "a draft for review, which a person merges"
next = { passed = "done", failed = "stop" }
"#;

/// One step that only reads, as a review's: its result names the commit it read.
const READS: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Review the change."
effect = "read"
next = { passed = "done", failed = "stop" }
"#;

/// A schedule with no `key`: each firing is a task of its own.
const NIGHTLY: &str = r#"
source = "schedule"
repo = "owner/repo"
at = "02:00"
prompt = "Clean up."
workflow = "implement"
"#;

const CLEANUP: &str = "cleanup/2026-12-26";

/// The `nightly` firing due at `scheduled`.
fn nightly(scheduled: &str) -> Message {
    let key = format!("schedule:nightly@{scheduled}");
    Message::new(
        "factory.task.requested",
        json!({
            "workflow": "implement", "key": key, "band": null, "lane": null, "trigger": "nightly",
            "source": format!("source-{scheduled}"), "scheduled": scheduled, "prompt": "Clean up."
        }),
    )
    .subject(key)
}

/// Pull request 7, opened from `CLEANUP` at `head`.
fn opened_at(head: &str) -> Message {
    on_pull(
        "github.pull_request.opened",
        json!({ "head_branch": CLEANUP, "head_sha": head, "github_id": 600 }),
    )
}

/// Task 1, started by `first`, which commits on its own branch, makes `CLEANUP` there, and holds
/// before it sends `passed` at that commit, which the fake `gh` reads as pull request 7's head.
fn committed(
    name: &str,
    workflow: &str,
    trigger: (&str, &str),
    first: &Message,
) -> (Setup, String) {
    let mut setup = Setup::with_workflow(name, workflow);
    fs::write(
        setup
            .dir
            .join(format!("factory/triggers/{}.toml", trigger.0)),
        trigger.1,
    )
    .unwrap();
    setup.hold("hold-submit");
    setup.publish(first);
    setup.start();
    setup.written("fake/pending");
    let commit = setup.commit(1, "cleanup.txt");
    setup.made(&[CLEANUP]);
    fs::write(setup.dir.join("fake/pr-head-7"), &commit).unwrap();
    setup.calls(&[passed_at(&commit)]);
    (setup, commit)
}

/// `committed` for a `nightly` task.
fn nightly_committed(name: &str, workflow: &str) -> (Setup, String) {
    let first = nightly("2026-12-26T02:00:00Z");
    committed(name, workflow, ("nightly", NIGHTLY), &first)
}

/// The number of the pull request `priory task` shows for `task`, or null.
fn pull_request(setup: &Setup, task: &str) -> serde_json::Value {
    task_json(setup, task)["pull_request"]["number"].clone()
}

#[test]
fn a_nightly_task_that_opened_a_pull_request_from_a_branch_of_its_own_naming_wakes_on_red_ci() {
    let (setup, commit) = nightly_committed("adopted-event-first", PUSHES);
    publish_routed(&setup, &[opened_at(&commit)]);

    setup.release("hold-submit");

    let waits = setup.until("waits", |rows| rows.iter().any(|row| row[3] == "checks"));
    let gate = waits.iter().find(|row| row[3] == "checks").unwrap();
    assert_eq!(gate[4], "github:owner/repo#7");
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert_eq!(pull_request(&setup, "1"), json!(7));
    setup.publish(&red(2, "test", &commit, 1));
    let woke = format!("fired: check test at {commit} concluded failure");
    setup.until("outbox", |rows| {
        rows.iter().any(|row| row[4].contains(&woke))
    });
}

#[test]
fn a_result_before_the_pull_request_opened_is_adopted_at_the_event_and_red_ci_reopens_the_task() {
    let (setup, commit) = nightly_committed("adopted-result-first", PUSHES);
    setup.release("hold-submit");
    setup.until("tasks", |rows| rows[0][4] == "done");

    publish_routed(&setup, &[opened_at(&commit)]);

    assert_eq!(pull_request(&setup, "1"), json!(7));
    setup.publish(&red(2, "test", &commit, 1));
    let reopened = "Red CI reopened this done task as generation 2: checks at ";
    setup.until("outbox", |rows| {
        rows.iter().any(|row| row[4].contains(reopened))
    });
}

#[test]
fn a_reviewer_whose_result_names_the_head_owns_nothing() {
    let (setup, commit) = nightly_committed("adopted-reviewer", READS);
    publish_routed(&setup, &[opened_at(&commit)]);

    setup.release("hold-submit");

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(pull_request(&setup, "1"), json!(null));
}

#[test]
fn a_head_a_person_pushed_is_not_adopted() {
    let (setup, _) = nightly_committed("adopted-person", PUSHES);
    let mut person = opened_at(DEF);
    person.data["head_branch"] = json!("feature");
    publish_routed(&setup, &[person]);
    setup.calls(&[passed_at(DEF)]);

    setup.release("hold-submit");

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(pull_request(&setup, "1"), json!(null));
}

#[test]
fn a_pull_request_from_a_fork_is_not_adopted() {
    let (setup, commit) = nightly_committed("adopted-fork", PUSHES);
    let mut forked = opened_at(&commit);
    forked.data["head_repo"] = json!("stranger/repo");
    publish_routed(&setup, &[forked]);

    setup.release("hold-submit");

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(pull_request(&setup, "1"), json!(null));
}

#[test]
fn the_next_nightly_runs_while_ci_runs_and_a_result_at_the_same_head_leaves_the_owner() {
    let (setup, commit) = nightly_committed("adopted-two-tasks", PUSHES);
    publish_routed(&setup, &[opened_at(&commit)]);
    setup.release("hold-submit");
    setup.until("waits", |rows| rows.iter().any(|row| row[3] == "checks"));
    setup.calls(&[passed_at(&commit)]);

    setup.publish(&nightly("2026-12-27T02:00:00Z"));

    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "done");
    assert_eq!(setup.rows("tasks")[0][4], "asleep", "CI still runs");
    assert_eq!(pull_request(&setup, "1"), json!(7));
    assert_eq!(pull_request(&setup, "2"), json!(null));
}

/// Guards that a fixed key's task gets no gate: on it, the next firing would be coalesced.
#[test]
fn a_fixed_keys_next_firing_while_ci_runs_starts_a_new_task() {
    let (setup, commit) = committed(
        "adopted-fixed-key",
        PUSHES,
        ("support-day", SUPPORT_DAY),
        &tick("2026-12-26T09:00:00Z"),
    );
    publish_routed(&setup, &[opened_at(&commit)]);
    setup.calls(&[passed_at(&commit), an_hour()]);
    setup.release("hold-submit");
    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(pull_request(&setup, "1"), json!(7));

    setup.publish(&tick("2026-12-26T10:00:00Z"));

    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    assert_eq!(setup.rows("tasks").len(), 2);
}

/// Task 2 stacked on task 1, whose pull request 7 is from `CLEANUP` at task 1's commit. With
/// `local`, task 1 also has a local `CLEANUP` branch; else it only pushed its own branch's head
/// to `CLEANUP` on origin.
fn stacked_on_cleanup(name: &str, local: bool) -> Setup {
    let mut setup = Setup::with_workflow(name, PUSHES);
    let factory = setup.dir.join("factory").to_str().unwrap().to_owned();
    let ask = |setup: &Setup, key: &str, extra: &[&str]| {
        let base = [
            "request",
            &factory,
            "--workflow",
            "implement",
            "--key",
            key,
            "--repo",
            "owner/repo",
        ];
        let out = setup.priory(&[&base[..], extra, &[key]].concat());
        assert!(out.status.success(), "{out:?}");
    };
    setup.hold("hold-submit");
    ask(&setup, "one", &[]);
    setup.start();
    setup.written("fake/pending");
    let commit = setup.commit(1, "cleanup.txt");
    if local {
        setup.made(&[CLEANUP]);
    } else {
        let to = format!("HEAD:refs/heads/{CLEANUP}");
        setup.git(&setup.worktree(1), &["push", "-q", "origin", &to]);
    }
    fs::write(setup.dir.join("fake/pr-head-7"), &commit).unwrap();
    setup.calls(&[passed_at(&commit), an_hour()]);
    publish_routed(&setup, &[opened_at(&commit)]);
    setup.release("hold-submit");
    setup.until("waits", |rows| rows.iter().any(|row| row[3] == "checks"));
    assert_eq!(pull_request(&setup, "1"), json!(7));
    ask(&setup, "two", &["--stack-on", "cli:one"]);
    setup.until("runs", |rows| rows.iter().any(|row| row[1] == "2"));
    setup
}

#[test]
fn a_stack_on_a_pull_request_pushed_only_to_origin_starts_from_its_commits() {
    let setup = stacked_on_cleanup("adopted-stack-pushed", false);

    assert!(setup.worktree(2).join("cleanup.txt").exists());
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let parent: (Option<String>, Option<String>) = db
        .query_row(
            "SELECT parent_branch, parent_head FROM tasks WHERE id = 2",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(parent.0.as_deref(), Some(CLEANUP));
    assert!(parent.1.is_some(), "the parent's head is recorded");
}

#[test]
fn a_stack_on_an_adopted_pull_request_says_where_it_starts() {
    let setup = stacked_on_cleanup("adopted-stack-line", true);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let typed = loop {
        let typed = setup.typed();
        if typed.len() > 1 || std::time::Instant::now() > deadline {
            break typed;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let line = format!("You start from task 1's branch {CLEANUP}");
    assert!(typed.iter().any(|text| text.contains(&line)), "{typed:?}");
}
