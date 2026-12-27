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

/// The outbox texts that start with `line`, past any outside line.
fn woke_with(setup: &Setup, line: &str) -> Vec<String> {
    setup
        .rows("outbox")
        .into_iter()
        .map(|row| unmarked(&row[4]).to_owned())
        .filter(|text| text.starts_with(line))
        .collect()
}

impl Setup {
    /// The intake on host `a` polls `owner/repo` now, with `error` or cleanly.
    fn polled_now(&self, error: Option<&str>) {
        let polled = Message::new(
            "factory.intake.polled",
            json!({ "host": "a", "sources": { "github": error }, "repos": { "owner/repo": error } }),
        )
        .subject("intake")
        .time(herdr_bus::Timestamp::now());
        self.publish(&polled);
    }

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
        rows.iter()
            .any(|row| unmarked(&row[4]).starts_with("wait 2 fired"))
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
fn a_conflict_after_a_cloud_run_asks_only_for_a_merge() {
    let setup = gated("conflict-cloud");
    // The run that sent the result ran in the cloud, which pushes on top of its start.
    setup.edit("UPDATE runs SET harness = 'claude-cloud' WHERE id = 2");

    setup.publish(&conflicted());

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| unmarked(&row[4]).starts_with("wait 2 fired"))
    });
    let woke = woke_with(&setup, "wait 2 fired");
    assert!(
        woke[0].contains(
            "conflicts with its base main at bbb0000. Merge main into the branch, with no rebase \
             and no force push: a cloud step pushes on top of the commit it started from. \
             Resolve the conflicts"
        ),
        "{woke:?}"
    );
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
        "github:owner/repo#7 at abc0000 still conflicts with main, which was at bbb0000 when the \
         conflict started. The worker was woken once to update this commit, and pushed none. What \
         should the worker do?"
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
    setup.polled_now(None);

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

/// The commit of #7's branch `priory/1-a` in task 1's worktree, which its events name as the head.
fn lower_head(setup: &Setup) -> String {
    setup
        .git(&setup.worktree(1), &["rev-parse", "priory/1-a"])
        .trim()
        .to_owned()
}

/// A stack of two pull requests: `event` hits #7, and the worker repairs it and sends a new top commit.
fn stack_repaired(name: &str, mut event: Message) -> Setup {
    let top = format!("8{}", "0".repeat(39));
    let next = format!("81{}", "0".repeat(38));
    let mut setup = Setup::new(name);
    setup.calls(&[
        wait(json!({ "type": "review", "repo": "owner/repo", "pull_request": 8 })),
        passed_at(&top),
        passed_at(&next),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.made(&["priory/1-a"]);
    let mut opened = opened_on(7, "priory/1-a", "main");
    opened.data["head_sha"] = json!(lower_head(&setup));
    event.data["head_sha"] = opened.data["head_sha"].clone();
    setup.publish(&opened);
    setup.publish(&opened_on(8, "priory/1", "priory/1-a"));
    setup.until("inbox", |rows| rows.len() == 3);
    setup.publish(&on_stack(
        8,
        "github.pull_request_review.submitted",
        json!({ "state": "approved", "actor": "ana", "github_id": 300 }),
    ));
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    setup.publish(&event);
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    std::thread::sleep(Duration::from_millis(1500));
    setup
}

#[test]
fn a_lower_pull_request_repaired_of_its_conflict_asks_nobody() {
    let mut event = on_stack(
        7,
        "github.pull_request.conflicted",
        json!({ "url": "u", "base_sha": TIP }),
    );
    event.data["head_branch"] = json!("priory/1-a");
    let setup = stack_repaired("stack-conflict-repaired", event);
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));
}

/// The intake cannot poll GitHub, so no check was ever seen: nothing says no check ran.
#[test]
fn an_intake_outage_past_the_timeout_asks_as_before() {
    let setup = gated("conflict-outage");
    setup.polled_now(Some("HTTP 502"));
    stays_asleep_after(&setup, 2);

    setup.age_gate_by(2, "-2 hours");

    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(open_asks(&setup)[0]["id"], "ci-timeout-1-2");
    assert_eq!(woke_with(&setup, "wait 2 fired"), Vec::<String>::new());
}

/// The intake's read that the conflict of pull request 7 ended, with `main` now at `tip`.
fn conflict_ended(tip: &str) -> Message {
    on_pull(
        "github.pull_request.conflict_ended",
        json!({ "url": "https://github.com/owner/repo/pull/7", "base_sha": tip }),
    )
}

#[test]
fn a_conflict_that_ends_at_the_same_head_lets_its_green_checks_finish_the_task() {
    let setup = gated("conflict-ended");
    setup.calls(&[passed_at(ABC)]);
    setup.publish(&conflicted());
    setup.until("asks", |rows| rows.len() == 1);
    setup.calls(&[passed_at(ABC)]);
    setup.publish(&conflict_ended(&"c".repeat(40)));
    setup.publish(&check(1, 0));

    let answered = setup.priory(&["answer", "1", "try again", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert!(open_asks(&setup).is_empty(), "{:?}", open_asks(&setup));
}

/// The conflict at base tip `base`.
fn conflicted_at(base: char) -> Message {
    let mut message = conflicted();
    message.data["base_sha"] = json!(base.to_string().repeat(40));
    message
}

/// A task that opened #7 subscribes to it. It sleeps on a wait of its own, with no gate.
#[test]
fn a_moving_base_wakes_no_subscriber_without_a_gate() {
    let setup = asleep_on(
        "conflict-subscriber",
        json!({ "type": "time", "until": "1 hour" }),
    );
    person(&setup, "subscribe", &["1", "github:owner/repo#7"]);
    setup.calls(&[
        wait(json!({ "type": "time", "until": "1 hour" })),
        wait(json!({ "type": "time", "until": "1 hour" })),
    ]);
    for base in ['b', 'c'] {
        setup.publish(&conflicted_at(base));
        std::thread::sleep(Duration::from_secs(4));
    }
    assert_eq!(setup.rows("runs").len(), 1);
}

/// The `ci-conflict` ask is open, and the base moves on.
#[test]
fn a_moving_base_wakes_no_task_past_its_open_conflict_ask() {
    let setup = gated("conflict-ask-open");
    person(&setup, "subscribe", &["1", "github:owner/repo#7"]);
    setup.calls(&[passed_at(ABC)]);
    setup.publish(&conflicted());
    setup.until("asks", |rows| rows.len() == 1);
    let runs = setup.rows("runs").len();
    setup.publish(&conflicted_at('c'));
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(setup.rows("runs").len(), runs);
}

/// An event on #7, the stack's lower pull request, from its branch `priory/1-a`.
fn on_seven(kind: &str, extra: serde_json::Value) -> Message {
    let mut event = on_stack(7, kind, extra);
    event.data["head_branch"] = json!("priory/1-a");
    event
}

/// #7 was green, then conflicts. The worker changes nothing on it and sends a result.
#[test]
fn a_lower_pull_request_that_still_conflicts_is_never_green() {
    let next = format!("81{}", "0".repeat(38));
    let setup = stack_repaired(
        "stack-still-conflicts",
        on_seven(
            "github.pull_request.conflicted",
            json!({ "url": "u", "base_sha": TIP }),
        ),
    );
    let mut green7 = on_seven(
        "github.check_run.completed",
        json!({ "name": "ci", "conclusion": "success", "github_id": 5, "pending": 0, "failing": 0 }),
    );
    green7.data["head_sha"] = json!(lower_head(&setup));
    setup.publish(&green7);
    let mut green8 = on_stack(
        8,
        "github.check_run.completed",
        json!({ "name": "ci", "conclusion": "success", "github_id": 6, "pending": 0, "failing": 0 }),
    );
    green8.data["head_sha"] = json!(next);
    green8.data["head_branch"] = json!("priory/1");

    setup.publish(&green8);

    std::thread::sleep(Duration::from_millis(1500));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let lower: Option<bool> = db
        .query_row(
            "SELECT green FROM waits WHERE daemon AND fired IS NULL AND withdrawn IS NULL
             AND resource = 'github:owner/repo#7'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_ne!(lower, Some(true));
    let desk = setup.priory(&["desk", "--json"]);
    assert!(!String::from_utf8_lossy(&desk.stdout).contains("is green"));
}

/// The base moves three times while the worker is in its turn.
#[test]
fn a_moving_base_types_nothing_into_a_running_worker() {
    let mut setup = Setup::new("conflict-running");
    setup.calls(&[wait(on_pull_7("review"))]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.hold("hold-stop");
    setup.publish(&reviewed());
    setup.until("tasks", |rows| rows[0][4] == "running");

    for base in ['b', 'c', 'd'] {
        setup.publish(&conflicted_at(base));
    }

    setup.until("inbox", |rows| rows.len() == 5);
    setup.release("hold-stop");
    std::thread::sleep(Duration::from_secs(4));
    let prompts: Vec<_> = setup
        .rows("outbox")
        .into_iter()
        .filter(|row| row[4].contains("pull_request.conflicted"))
        .collect();
    assert!(prompts.is_empty(), "{prompts:?}");
}

/// The intake polled once cleanly just after the gate began, then its host went away.
#[test]
fn an_intake_that_stopped_polling_wakes_nobody() {
    let setup = gated("conflict-dead-intake");
    let at = (jiff::Timestamp::now() - jiff::SignedDuration::from_mins(115))
        .strftime("%Y-%m-%dT%H:%M:%SZ");
    setup.publish(
        &Message::new(
            "factory.intake.polled",
            json!({ "host": "a", "sources": { "github": null }, "repos": { "owner/repo": null } }),
        )
        .subject("intake")
        .time(at.to_string().parse().unwrap()),
    );
    stays_asleep_after(&setup, 2);

    setup.age_gate_by(2, "-2 hours");

    setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(open_asks(&setup)[0]["id"], "ci-timeout-1-2");
    assert_eq!(woke_with(&setup, "wait 2 fired"), Vec::<String>::new());
}
