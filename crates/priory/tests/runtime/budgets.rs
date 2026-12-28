use super::*;

#[test]
fn a_task_past_its_spend_cap_is_held_after_its_turn_with_one_ask_and_a_raise_lets_it_go_on() {
    let mut setup = Setup::new("cap-raise");
    setup.caps("[caps]\ntask = 50.0\n");
    setup.calls(&[serde_json::Value::Null, result("passed")]);
    setup.publish(&requested(42));
    setup.start();

    let held = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "held")
    });
    setup.gone("priory-1");

    assert_eq!(
        held[0][7],
        "held: spent $101.00 of the factory's task cap of $50.00, until a person raises the cap or stops the task"
    );
    let asks = setup.open_asks();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(
        asks[0]["question"],
        "Task 1 spent $101.00 of the factory's task cap of $50.00. Raise the cap for this task by $50.00, or stop the task?"
    );
    assert_eq!(asks[0]["options"], json!(["raise", "stop"]));
    let runs = setup.rows("runs");
    assert_eq!(runs[0][7], "capped", "{runs:?}");

    let answered = setup.priory(&["answer", "1", "raise", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    assert!(setup.open_asks().is_empty());
    assert!(
        setup
            .typed()
            .iter()
            .any(|typed| typed.contains("A person raised the spend cap this task reached")),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn stop_drops_a_task_held_at_its_spend_cap() {
    let mut setup = Setup::new("cap-stop");
    setup.caps("[caps]\ntask = 50.0\n");
    setup.calls(&[serde_json::Value::Null, result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "held")
    });

    let answered = setup.priory(&["answer", "1", "stop", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let tasks = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    assert_eq!(tasks[0][7], "stopped by a person at a spend cap");
}

#[test]
fn a_lane_day_cap_holds_new_starts_without_an_ask_and_the_desk_shows_it() {
    let mut setup = Setup::new("cap-lane");
    setup.caps("[caps.lanes.\"none/misc\"]\nday = 50.0\n");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });

    setup.publish(&requested(43));

    let reason = "waits: spend cap: lane none/misc spent $101.00 of its day cap of $50.00";
    let tasks = setup.until("tasks", |rows| rows.iter().any(|row| row[7] == reason));
    assert_eq!(tasks[1][4], "queued", "{tasks:?}");
    assert_eq!(tasks[1][6], "none/misc", "{tasks:?}");
    assert!(setup.open_asks().is_empty());
    let desk = setup.priory(&["desk"]);
    let desk = String::from_utf8(desk.stdout).unwrap();
    assert!(
        desk.lines().next().is_some_and(|line| line
            == "spend cap reached: lane none/misc spent $101.00 of its day cap of $50.00; its new runs wait for the next day; 1 queued task waits for it; see it with `priory queue`"),
        "{desk}"
    );
}

#[test]
fn a_trigger_day_cap_holds_its_running_task_after_the_turn_that_crossed_it() {
    let mut setup = Setup::new("cap-trigger");
    setup.caps("");
    fs::write(
        setup.dir.join("factory/triggers/agent-label.toml"),
        format!("{TRIGGER}caps = {{ day = 150.0 }}\n"),
    )
    .unwrap();
    setup.calls(&[
        serde_json::Value::Null,
        serde_json::Value::Null,
        result("passed"),
    ]);
    setup.publish(&requested(42));
    setup.start();

    let held = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "held")
    });

    assert_eq!(
        held[0][7],
        "held: spent $203.00 of trigger agent-label's day cap of $150.00, until a person raises the cap or stops the task, or the day ends"
    );
    assert_eq!(setup.open_asks().len(), 1);
}

#[test]
fn a_task_held_at_a_day_cap_goes_on_by_itself_once_the_day_ends() {
    let mut setup = Setup::new("cap-day-ends");
    setup.caps("[caps]\nday = 150.0\n");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    // Task 1 spent $101 today; task 2's silent turn takes the day to $203.
    setup.calls(&[serde_json::Value::Null, result("passed")]);
    setup.publish(&requested(43));
    setup.until("tasks", |rows| {
        rows.get(1).is_some_and(|row| row[4] == "held")
    });
    assert_eq!(setup.open_asks().len(), 1);

    // The day ends: task 1's record and task 2's hold now belong to yesterday.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "UPDATE trace SET time = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 day');
         UPDATE holds SET created = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day');",
    )
    .unwrap();

    let tasks = setup.until("tasks", |rows| {
        rows.get(1).is_some_and(|row| row[4] == "done")
    });
    assert_eq!(tasks[1][4], "done", "{tasks:?}");
    assert!(setup.open_asks().is_empty());
    assert!(
        setup
            .typed()
            .iter()
            .any(|typed| typed.contains("The day of the spend cap this task reached ended")),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_turn_over_its_steps_budget_with_no_result_fails_the_task_and_one_under_it_goes_on() {
    let over = Setup::spend("budget-over", "0.01", DEAR, &[json!(null)]);
    assert_eq!(
        over.until_task("failed"),
        "step implement spent $0.011200, over its budget of $0.01"
    );
    assert_eq!(over.rows("runs")[0][7], "budget");

    let under = Setup::spend(
        "budget-under",
        "1.00",
        DEAR,
        &[json!(null), result("passed")],
    );
    under.until_task("done");
    assert_eq!(under.rows("runs").len(), 1, "the nudged run went on");
}

#[test]
fn a_turn_over_its_budget_that_sent_its_result_moves_the_task_and_its_record_carries_the_overrun() {
    // The turn's tokens arrive after its result, and the daemon reads them while its turn holds:
    // a run that sent its result is left to its turn end.
    let setup = Setup::spend_held(
        "budget-result",
        "0.01",
        DEAR,
        &[result("passed")],
        &["late-tokens", "hold-stop"],
    );
    setup.written("fake/transcript.jsonl");
    setup.release("hold-stop");
    setup.until_task("done");
    let ended: Vec<serde_json::Value> = setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.step.ended")
        .collect();
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0]["data"]["outcome"], "passed");
    assert_eq!(
        ended[0]["data"]["overrun"],
        json!({ "budget_usd": 0.01, "spent_usd": 0.0112 })
    );
}

#[test]
fn a_budget_whose_cost_is_unknown_fails_the_task() {
    let missing = Setup::spend_held(
        "budget-no-transcript",
        "1.00",
        DEAR,
        &[result("passed")],
        &["no-transcript"],
    );
    let reason = missing.until_task("failed");
    assert!(reason.contains("cost is unknown"), "{reason}");
    assert_eq!(
        reason,
        "step implement has a budget, and run 1's cost is unknown: its transcript gave no tokens"
    );

    let other = "[other-model]\ninput = 1.0\noutput = 1.0\ncache_read = 1.0\ncache_write = 1.0\n";
    let unpriced = Setup::spend("budget-unpriced", "1.00", other, &[result("passed")]);
    assert_eq!(
        unpriced.until_task("failed"),
        "step implement has a budget, and run 1's cost is unknown: price missing for claude-fake-5"
    );
}

#[test]
fn a_resumed_run_counts_the_steps_earlier_turns_toward_its_budget() {
    let setup = Setup::spend("budget-resumed", "0.02", DEAR, &[ask(), json!(null)]);
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    assert_eq!(
        setup.until_task("failed"),
        "step implement spent $0.022600, over its budget of $0.02"
    );
    assert_eq!(setup.rows("runs").len(), 2);
}

/// Each turn n of the fake `codex` costs (220 + 2n) * $0.0001 at this price: Codex's cached input
/// is apart from its input.
const DEAR_CODEX: &str =
    "[gpt-6-astra]\ninput = 100.0\noutput = 100.0\ncache_read = 0.0\ncache_write = 0.0\n";

#[test]
fn a_codex_turn_over_its_steps_budget_fails_the_task() {
    let mut setup = Setup::with_workflow("budget-codex", &budgeted("0.01"));
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    fs::write(setup.dir.join("factory/prices.toml"), DEAR_CODEX).unwrap();
    setup.calls(&[json!(null)]);
    setup.publish(&requested(42));
    setup.start();

    assert_eq!(
        setup.until_task("failed"),
        "step implement spent $0.02, over its budget of $0.01"
    );
    assert_eq!(setup.rows("runs")[0][7], "budget");
}

#[test]
fn a_codex_task_past_its_spend_cap_is_held_with_one_ask() {
    let mut setup = Setup::new("cap-codex");
    setup.caps("[caps]\ntask = 50.0\n");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    fs::write(
        setup.dir.join("factory/prices.toml"),
        DOLLAR_A_TOKEN.replace("\"claude-fake-5\"", "\"gpt-6-astra\""),
    )
    .unwrap();
    setup.calls(&[serde_json::Value::Null, result("passed")]);
    setup.publish(&requested(42));
    setup.start();

    let held = setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "held")
    });

    // Turn 1 read 301 input tokens, 100 of them from Codex's cache.
    assert_eq!(
        held[0][7],
        "held: spent $201.00 of the factory's task cap of $50.00, until a person raises the cap or stops the task"
    );
    assert_eq!(setup.open_asks().len(), 1);
    assert_eq!(setup.rows("runs")[0][7], "capped");
}

#[test]
fn a_turn_that_passes_its_steps_budget_ends_before_its_turn_does() {
    // The fake writes the turn's tokens, then holds before its tool call: the turn never ends.
    let over = Setup::spend_held(
        "budget-in-turn",
        "0.01",
        DEAR,
        &[result("passed")],
        &["hold-call"],
    );
    assert_eq!(
        over.until_task("failed"),
        "step implement spent $0.011200, over its budget of $0.01"
    );
    assert_eq!(over.rows("runs")[0][7], "budget");
    assert_eq!(
        fs::read_to_string(over.dir.join("fake/calls"))
            .unwrap()
            .lines()
            .count(),
        1,
        "the turn never reached its result"
    );

    let other = "[other-model]\ninput = 1.0\noutput = 1.0\ncache_read = 1.0\ncache_write = 1.0\n";
    let unpriced = Setup::spend_held(
        "budget-in-turn-unpriced",
        "1.00",
        other,
        &[result("passed")],
        &["hold-call"],
    );
    assert_eq!(
        unpriced.until_task("failed"),
        "step implement has a budget, and run 1's cost is unknown: price missing for claude-fake-5"
    );

    let under = Setup::spend_held(
        "budget-in-turn-under",
        "1.00",
        DEAR,
        &[result("passed")],
        &["hold-call"],
    );
    under.written("fake/submitted");
    under.release("hold-call");
    under.until_task("done");
}

/// Each turn n of the fake `claude` costs (111 + 2n) * $0.01 at this price.
const DEARER: &str =
    "[claude-fake-5]\ninput = 10000.0\noutput = 10000.0\ncache_read = 0.0\ncache_write = 0.0\n";

#[test]
fn a_run_past_most_of_its_steps_budget_hears_it_once_during_its_turn() {
    let mut first = bash("ls");
    first["until"] = "Priory: this step spent".into();
    let turn = json!([first, bash("ls"), result("passed")]);
    let setup = Setup::spend_held("budget-notice", "1.25", DEARER, &[turn], &["hold-call"]);
    setup.written("fake/submitted");
    let session = setup.rows("runs")[0][4].clone();
    setup.written(&format!("home/news/{session}/budget"));

    setup.release("hold-call");

    let replies = setup.replied(3);
    let context = |reply: &serde_json::Value| {
        reply["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .map(str::to_owned)
    };
    assert_eq!(
        context(&replies[0]).as_deref(),
        Some(
            "Priory: this step spent $1.12 of its $1.25 budget. Wrap up: commit what works, then send your result before the budget ends the run."
        ),
        "{}",
        replies[0]
    );
    assert_eq!(context(&replies[1]), None, "{}", replies[1]);
    setup.until_task("done");
}

#[test]
fn a_budget_notice_the_daemon_answers_too_late_comes_with_the_next_call_once() {
    let setup = Setup::spend_held(
        "budget-notice-late",
        "1.25",
        DEARER,
        &[result("passed")],
        &["hold-call"],
    );
    setup.written("fake/submitted");
    let session = setup.rows("runs")[0][4].clone();
    setup.written(&format!("home/news/{session}/budget"));
    let daemon = setup.daemon.as_ref().unwrap().id();

    send_signal(daemon, "STOP");
    let late = setup.hook_call(&session, "ls", None);
    send_signal(daemon, "CONT");
    let shown = setup.hook_until(&session, "ls", "Priory: this step spent");
    let after = setup.hook_call(&session, "ls", None);

    assert!(!late.contains("Priory: this step spent"), "{late}");
    assert!(shown.contains("Priory: this step spent $1.12"), "{shown}");
    assert!(!after.contains("Priory: this step spent"), "{after}");
    setup.release("hold-call");
    setup.until_task("done");
}

/// Reaches lane `b/y`'s day cap with task 1, then queues task 4 on that cap while task 3 waits on
/// lane `a/x`'s `max_running` behind task 2, which the fake holds at its stop.
pub(super) fn capped_and_crowded(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.caps("[caps.lanes.\"b/y\"]\nday = 50.0\n");
    fs::write(
        setup.dir.join("factory/lanes.toml"),
        "[lane.\"a/x\"]\nmax_running = 1\n",
    )
    .unwrap();
    setup.calls(&vec![result("passed"); 3]);
    setup.publish(&requested_lane(42, "b/y"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    setup.hold("hold-stop");
    setup.publish(&requested_lane(43, "a/x"));
    setup.publish(&requested_lane(44, "a/x"));
    setup.publish(&requested_lane(45, "b/y"));
    setup.until("tasks", |rows| {
        rows.len() == 4
            && rows[1][4] == "running"
            && rows[2][7] == "waits for its lane: 1 of 1 running"
            && rows[3][7] == CAPPED
    });
    setup
}

/// Task 4's reason while lane `b/y`'s day cap holds it.
pub(super) const CAPPED: &str = "waits: spend cap: lane b/y spent $101.00 of its day cap of $50.00";

/// The tasks of the desk's `queue` items, and its `spend_caps` as each cap's id and folded tasks.
pub(super) fn desk_folds(setup: &Setup) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
    let desk = setup.priory(&["desk", "--json"]);
    assert!(desk.status.success(), "{desk:?}");
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    let tasks = |items: &serde_json::Value| -> Vec<serde_json::Value> {
        let items = items.as_array().unwrap().iter();
        let queue = items.filter(|item| item["kind"] == "queue");
        queue.map(|item| item["task"].clone()).collect()
    };
    let caps = desk["spend_caps"].as_array().unwrap().iter();
    let caps = caps.map(|cap| json!([cap["cap"], tasks(&cap["folded"])]));
    (tasks(&desk["items"]), caps.collect())
}

#[test]
fn a_reached_cap_folds_only_the_tasks_that_wait_on_it_until_it_clears() {
    let mut setup = capped_and_crowded("cap-folds");

    let (queue, caps) = desk_folds(&setup);
    assert_eq!(queue, [3]);
    assert_eq!(caps, [json!(["lane:b/y.day", [4]])]);
    let desk = setup.priory(&["desk"]);
    let line = "spend cap reached: lane b/y spent $101.00 of its day cap of $50.00; its new runs \
                wait for the next day; 1 queued task waits for it; see it with `priory queue`";
    assert!(
        String::from_utf8_lossy(&desk.stdout)
            .lines()
            .any(|text| text == line),
        "{desk:?}"
    );

    // The day ends: the tick forgets the cap, and the daemon is down, so task 4 stays queued.
    setup.crash();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("DELETE FROM spend_reached", []).unwrap();
    let (queue, caps) = desk_folds(&setup);
    assert_eq!(queue, [3, 4]);
    assert_eq!(caps, Vec::<serde_json::Value>::new());
}
