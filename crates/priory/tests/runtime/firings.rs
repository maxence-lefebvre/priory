use super::*;

#[test]
fn a_fixed_key_firing_wakes_an_asleep_task_and_its_ask_stays_open() {
    let mut setup = support_day("tick-wakes");
    setup.calls(&[ask()]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    setup.publish(&tick("2026-11-19T09:00:00Z"));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    let lines: Vec<_> = typed[1].lines().collect();
    assert_eq!(lines[0], "Sweep the support queue.", "{typed:?}");
    assert!(
        lines[1].starts_with("factory.task.requested schedule:support-day {")
            && lines[1].contains(r#""scheduled":"2026-11-19T09:00:00Z""#),
        "{typed:?}"
    );
    assert_eq!(setup.rows("tasks").len(), 1);
    assert_eq!(setup.rows("asks").len(), 1);

    // The tick's run sleeps again on the ask it inherits, so the next tick wakes it again.
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    setup.publish(&tick("2026-11-19T10:00:00Z"));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert_eq!(setup.rows("asks").len(), 1);
}

#[test]
fn a_woken_run_that_waits_keeps_the_ask_it_took_over_and_the_answer_wakes_the_task() {
    let mut setup = support_day("tick-wait-keeps");
    setup.calls(&[ask(), wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    setup.publish(&tick("2026-11-19T09:00:00Z"));

    setup.until("waits", |rows| rows.len() == 1);
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    assert_eq!(setup.rows("asks").len(), 1);
    let answer = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);
    assert!(answer.status.success(), "{answer:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert!(
        setup
            .typed()
            .last()
            .is_some_and(|typed| typed.starts_with("Answer to ask 1 (revision 1): sqlite")),
        "{:?}",
        setup.typed()
    );
    assert_eq!(withdrawn_reasons(&setup, "waits"), ["answered-elsewhere"]);
}

#[test]
fn an_answer_before_the_waiting_run_stops_withdraws_its_wait_and_is_its_next_prompt() {
    let mut setup = support_day("tick-wait-answer-early");
    setup.calls(&[ask(), wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup.hold("hold-stop");

    setup.publish(&tick("2026-11-19T09:00:00Z"));
    setup.until("waits", |rows| rows.len() == 1);
    let answer = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);
    assert!(answer.status.success(), "{answer:?}");
    setup.release("hold-stop");

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert!(
        setup
            .typed()
            .last()
            .is_some_and(|typed| typed.starts_with("Answer to ask 1 (revision 1): sqlite")),
        "{:?}",
        setup.typed()
    );
    assert_eq!(withdrawn_reasons(&setup, "waits"), ["answered-elsewhere"]);
}

#[test]
fn a_wait_that_holds_at_once_keeps_the_ask_its_run_took_over() {
    let mut setup = support_day("tick-wait-holds");
    let past = json!({ "type": "time", "until": "2020-01-01T00:00:00Z" });
    setup.calls(&[ask(), wait(past)]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    setup.publish(&tick("2026-11-19T09:00:00Z"));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert!(
        setup
            .typed()
            .last()
            .is_some_and(|typed| unmarked(typed).starts_with("wait 1 fired")
                && typed.contains("\nask 1 is still open: ")),
        "{:?}",
        setup.typed()
    );
    assert_eq!(withdrawn_reasons(&setup, "asks"), [serde_json::Value::Null]);
}

#[test]
fn a_woken_run_that_reports_progress_keeps_the_ask_it_took_over() {
    let mut setup = support_day("tick-progress-keeps");
    let progress =
        json!({ "name": "progress", "arguments": { "nextAction": "Wait for the answer" } });
    setup.calls(&[ask(), progress]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    setup.publish(&tick("2026-11-19T09:00:00Z"));

    setup.calls_left(0);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    assert_eq!(setup.rows("asks").len(), 1);
    assert_eq!(withdrawn_reasons(&setup, "asks"), [serde_json::Value::Null]);
}

/// Wakes the support-day task asleep on ask 1, and checks the woken run's `call` is refused and
/// leaves the ask open.
fn a_woken_run_is_refused(name: &str, call: serde_json::Value) -> Setup {
    let mut setup = support_day(name);
    setup.calls(&[ask(), call]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    setup.publish(&tick("2026-11-19T09:00:00Z"));

    setup.calls_left(0);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    let replies = setup.replies();
    let (text, failed) = reply(replies.last().unwrap());
    assert!(
        failed && text.ends_with("already waits on ask 1: end your turn; the answer or event arrives as your next prompt"),
        "{replies:?}"
    );
    assert_eq!(withdrawn_reasons(&setup, "asks"), [serde_json::Value::Null]);
    setup
}

#[test]
fn a_woken_run_that_results_is_refused_and_keeps_the_ask_of_an_earlier_run() {
    let setup = a_woken_run_is_refused("tick-result-keeps", result("passed"));

    setup.calls(&[result("passed")]);
    answer_the_ask(&setup);

    setup.until("tasks", |rows| rows[0][4] == "done");
}

#[test]
fn a_woken_run_that_compacts_is_refused_and_keeps_the_ask_of_an_earlier_run() {
    a_woken_run_is_refused("tick-compact-keeps", compact("the queue"));
}

#[test]
fn a_woken_run_that_hands_over_is_refused_and_keeps_the_ask_of_an_earlier_run() {
    let hand_over = json!({ "name": "hand_over", "arguments": { "task": 2, "summary": "Left." } });
    a_woken_run_is_refused("tick-hand-over-keeps", hand_over);
}

#[test]
fn a_woken_run_that_asks_again_withdraws_the_ask_it_took_over() {
    let mut setup = support_day("tick-ask-again");
    setup.calls(&[ask(), ask()]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    setup.publish(&tick("2026-11-19T09:00:00Z"));

    setup.calls_left(0);
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    assert_eq!(
        withdrawn_reasons(&setup, "asks"),
        [json!("moved-on"), serde_json::Value::Null]
    );
}

#[test]
fn a_woken_run_that_waits_on_another_condition_is_caught_up_on_the_events_of_its_turn() {
    let mut setup = support_day("tick-rewait");
    // The first wait is on another pull request, so the close of #7 fires none of the task's waits.
    let review_8 = json!({ "type": "review", "repo": "owner/repo", "pull_request": 8 });
    setup.calls(&[wait(review_8), wait(on_pull_7("pull_request"))]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup.gone("priory-1");
    setup.hold("hold-call");
    setup.publish(&tick("2026-11-19T09:00:00Z"));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.publish(&closed());
    setup.until("inbox", |rows| rows.len() == 3);

    setup.release("hold-call");

    setup.until("runs", |_| setup.replies().len() == 2);
    let (text, error) = reply(&setup.replies()[1]);
    assert!(!error, "{text}");
    assert!(
        unmarked(&text).starts_with("wait 2 already holds"),
        "{text}"
    );
    assert_eq!(withdrawn_reasons(&setup, "waits")[0], "moved-on");
}

#[test]
fn an_event_that_satisfies_the_wait_of_a_woken_task_waiting_for_room_fires_it() {
    let mut setup = support_day("tick-wait");
    setup.calls(&[wait(on_pull_7("pull_request")), result("failed")]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    setup.gone("priory-1");
    setup.memory(0);
    setup.publish(&tick("2026-11-19T09:00:00Z"));
    setup.until("tasks", |rows| rows[0][4] == "ready");

    setup.publish(&closed());

    setup.until("waits", |rows| rows.is_empty());
    setup.memory(60);
    setup.until("tasks", |rows| rows[0][4] == "dropped");
}

#[test]
fn a_firing_at_a_human_step_is_coalesced() {
    let mut setup = support_day_with("tick-human", STEPS);
    setup.calls(&[result("unsure")]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    setup.publish(&tick("2026-11-19T09:00:00Z"));

    setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(setup.rows("inbox")[1][4], "coalesced");
    let tasks = setup.rows("tasks");
    assert_eq!([&tasks[0][3], &tasks[0][4]], ["approve", "asleep"]);
}

#[test]
fn a_firing_while_the_task_runs_is_coalesced_and_not_typed() {
    let mut setup = support_day("tick-coalesced");
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.hold("hold-stop");
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    setup.publish(&tick("2026-11-19T09:00:00Z"));

    setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(setup.rows("inbox")[1][4], "coalesced");
    setup.release("hold-stop");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    std::thread::sleep(Duration::from_millis(1500));
    let typed = setup.typed();
    assert_eq!(typed.len(), 2, "{typed:?}");
    assert!(typed[1].starts_with("Your last turn ended"), "{typed:?}");
    assert!(!typed[1].contains("09:00"), "{typed:?}");
}

#[test]
fn the_task_inbox_shows_a_coalesced_firing() {
    let mut setup = support_day_with("inbox-coalesced", STEPS);
    setup.calls(&[result("unsure")]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    setup.publish(&tick("2026-11-19T09:00:00Z"));

    setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(
        inbox_of(&setup, "1"),
        [
            ["factory.task.requested", "coalesced", "-"],
            ["factory.task.requested", "created", "-"],
        ]
    );
}

#[test]
fn a_firing_later_than_late_wakes_nothing_and_creates_nothing() {
    let mut setup = support_day("tick-late");
    fs::write(
        setup.dir.join("factory/triggers/support-day.toml"),
        format!("{SUPPORT_DAY}late = \"1h\"\n"),
    )
    .unwrap();
    setup.calls(&[ask()]);
    // 30m old at the pinned clock: it creates the task, as today.
    setup.publish(&tick("2026-11-19T12:00:00Z"));
    start_at(&mut setup, "2026-11-19T12:30:00Z");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    // 90m old: no wake. A keyless firing as old creates no task.
    setup.publish(&tick("2026-11-19T11:00:00Z"));
    let mut keyless = tick("2026-11-19T11:00:00Z");
    keyless.data["key"] = json!("schedule:support-day@2026-11-19T11:00:00Z");
    keyless.subject = Some("schedule:support-day@2026-11-19T11:00:00Z".into());
    setup.publish(&keyless);
    // 15m old: it wakes the asleep task, as today.
    setup.publish(&tick("2026-11-19T12:15:00Z"));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(setup.rows("tasks").len(), 1);
    let typed = setup.typed();
    assert!(
        typed[1].contains(r#""scheduled":"2026-11-19T12:15:00Z""#),
        "{typed:?}"
    );
    assert_eq!(
        inbox_of(&setup, "1"),
        [
            ["factory.task.requested", "woke", "confirmed"],
            ["factory.task.requested", "late", "-"],
            ["factory.task.requested", "created", "-"],
        ]
    );
    let outcomes: Vec<_> = setup
        .rows("inbox")
        .into_iter()
        .map(|row| row[4].clone())
        .collect();
    assert_eq!(
        outcomes.iter().filter(|outcome| *outcome == "late").count(),
        2,
        "{outcomes:?}"
    );
}
