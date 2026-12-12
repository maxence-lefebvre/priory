use super::*;

/// A thread comment from ana on pull request 7 at `url`.
fn thread_comment_at(id: u64) -> Message {
    let mut comment = thread_comment();
    comment.data["github_id"] = json!(id);
    comment.data["url"] = json!(format!(
        "https://github.com/owner/repo/pull/7#discussion_r{id}"
    ));
    comment
}

/// Task 1 sleeps three seconds. A thread comment on its pull request wakes it, then a second one
/// and a review reach it. Returns once all three are typed.
fn woken_by_feedback(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.calls(&[wait(json!({ "type": "time", "until": "3 seconds" }))]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&thread_comment_at(802));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    // Until its wait fires, the run sleeps again at each Stop, and a tool call finds no live run.
    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[3] == "confirmed" && row[4].contains("wait 1 fired"))
    });
    setup.publish(&thread_comment_at(803));
    setup.publish(&changes_requested());
    // A nudge can take a prompt between them, so count the items, not the prompts.
    setup.until("outbox", |rows| {
        [OTHER_URL, REVIEW_URL].iter().all(|url| {
            rows.iter()
                .any(|row| row[3] == "confirmed" && row[4].contains(url))
        })
    });
    setup
}

const REVIEW_URL: &str = "https://github.com/owner/repo/pull/7#pullrequestreview-301";
const THREAD_URL: &str = "https://github.com/owner/repo/pull/7#discussion_r802";
const OTHER_URL: &str = "https://github.com/owner/repo/pull/7#discussion_r803";

/// Calls `result` on task 1's live run with `feedback`, and returns the reply's text and error flag.
fn result_sorting(setup: &Setup, feedback: serde_json::Value) -> (String, bool) {
    let session = setup.rows("runs").last().unwrap()[4].clone();
    let mut call = passed_at("abc0000000000000000000000000000000000000");
    call["arguments"]["feedback"] = feedback;
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": call });
    reply(&setup.mcp(&session, &[call])[0])
}

/// Raises an agent ask on task 1's live run whose question names `urls`.
fn ask_about(setup: &Setup, urls: &[&str]) {
    let session = setup.rows("runs").last().unwrap()[4].clone();
    let mut call = ask();
    call["arguments"]["question"] = json!(format!("Your call on {}?", urls.join(" and ")));
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": call });
    let (text, error) = reply(&setup.mcp(&session, &[call])[0]);
    assert!(!error, "{text}");
}

#[test]
fn a_comment_that_wakes_the_task_comes_with_the_rule_for_sorting_it() {
    let setup = woken_by_feedback("triage-wake");

    let typed = setup.typed();
    assert!(
        typed[1].contains("sort each item by its URL as one of: trivial"),
        "{typed:?}"
    );
}

#[test]
fn a_result_sorting_every_item_stores_the_triage_and_task_json_shows_it() {
    let setup = woken_by_feedback("triage-stored");
    let sorted =
        json!({ REVIEW_URL: "persons-call", THREAD_URL: "trivial", OTHER_URL: "nothing-to-do" });
    ask_about(&setup, &[REVIEW_URL]);
    answer_the_ask(&setup);

    let (text, error) = result_sorting(&setup, sorted);

    assert!(!error, "{text}");
    let triage = task_json(&setup, "1")["triage"].clone();
    let mut classes: Vec<_> = triage
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["item"].as_str().unwrap(),
                item["class"].as_str().unwrap(),
            )
        })
        .collect();
    classes.sort();
    assert_eq!(
        classes,
        [
            (THREAD_URL, "trivial"),
            (OTHER_URL, "nothing-to-do"),
            (REVIEW_URL, "persons-call")
        ]
    );
}

#[test]
fn a_result_leaving_items_unsorted_is_refused_once_with_every_item_named() {
    let setup = woken_by_feedback("triage-refused");
    let partial = json!({ REVIEW_URL: "persons-call" });

    let (text, error) = result_sorting(&setup, partial);

    assert!(error, "{text}");
    assert!(
        text.starts_with(&format!(
            "feedback items {THREAD_URL}, {OTHER_URL} have no class"
        )),
        "{text}"
    );
    assert_eq!(task_json(&setup, "1")["triage"], json!([]));
}

#[test]
fn a_result_need_not_sort_an_item_typed_before_the_tasks_last_result() {
    let setup = woken_by_feedback("triage-since-result");
    // An earlier run's result, as an upgrade leaves one, came after the first comment was typed.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(&format!(
        "INSERT INTO runs (id, task, step, tmux, session, ended, ended_as)
           VALUES (0, 1, 'implement', 'priory-1', 'old', '2026-11-19T08:00:00Z', 'moved');
         INSERT INTO results (run, task, step, outcome, summary) VALUES (0, 1, 'implement', 'passed', 'old');
         UPDATE outbox SET run = 0 WHERE instr(text, '{THREAD_URL}') > 0;"
    ))
    .unwrap();
    ask_about(&setup, &[REVIEW_URL]);
    answer_the_ask(&setup);

    let (text, error) = result_sorting(
        &setup,
        json!({ REVIEW_URL: "persons-call", OTHER_URL: "trivial" }),
    );

    assert!(!error, "{text}");
}

#[test]
fn a_persons_call_without_an_open_ask_naming_it_is_refused() {
    let setup = woken_by_feedback("triage-no-ask");
    let sorted =
        json!({ REVIEW_URL: "persons-call", THREAD_URL: "trivial", OTHER_URL: "nothing-to-do" });

    let (text, error) = result_sorting(&setup, sorted.clone());
    assert!(error, "{text}");
    assert!(
        text.contains(REVIEW_URL) && text.contains("persons-call"),
        "{text}"
    );

    ask_about(&setup, &[OTHER_URL]);
    answer_the_ask(&setup);
    let (text, error) = result_sorting(&setup, sorted);
    assert!(error, "an ask about another item does not cover it: {text}");
    assert_eq!(task_json(&setup, "1")["triage"], json!([]));
}

#[test]
fn a_persons_call_whose_ask_the_person_dismissed_is_accepted() {
    let setup = woken_by_feedback("triage-dismissed");
    let sorted =
        json!({ REVIEW_URL: "persons-call", THREAD_URL: "trivial", OTHER_URL: "nothing-to-do" });
    ask_about(&setup, &[REVIEW_URL]);
    let dismissed = setup.priory(&["dismiss", "--expected", "1", "1"]);
    assert!(dismissed.status.success(), "{dismissed:?}");

    let (text, error) = result_sorting(&setup, sorted);

    assert!(!error, "{text}");
}

#[test]
fn the_persons_own_review_item_is_not_put_to_the_agent_and_is_recorded_as_a_persons_call() {
    let mut setup = Setup::new("triage-own");
    // The person's comment, not the wait, wakes the task, so it is written while the task sleeps.
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.len() == 1 && rows[0][7] == "asleep" && rows[0][6] != "-"
    });
    setup.hold("hold-stop");
    let mut own = thread_comment_at(802);
    own.data["own"] = json!(true);
    setup.publish(&own);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    let typed = setup.typed();
    assert!(typed[1].contains("discussion_r802"), "{typed:?}");
    assert!(!typed[1].contains("sort each item"), "{typed:?}");
    let (text, error) = result_sorting(&setup, serde_json::Value::Null);

    assert!(!error, "{text}");
    assert_eq!(task_json(&setup, "1")["triage"][0]["class"], "persons-call");
    assert_eq!(task_json(&setup, "1")["triage"][0]["item"], THREAD_URL);
}

#[test]
fn the_agents_own_reply_written_during_its_run_is_not_recorded_as_feedback() {
    let mut setup = Setup::new("triage-agent-reply");
    setup.calls(&[wait(json!({ "type": "time", "until": "3 seconds" }))]);
    setup.publish(&requested(42));
    // The turn lasts past its first second, as a real one does.
    setup.hold("hold-stop");
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);
    std::thread::sleep(Duration::from_millis(2100));
    setup.release("hold-stop");
    setup.until("runs", |rows| rows[0][7] == "asleep");
    setup.hold("hold-stop");
    // The agent replied from the person's gh account while it ran; the poll reads it later.
    let started: herdr_bus::Timestamp = setup.rows("runs")[0][5].parse().unwrap();
    let during = herdr_bus::Timestamp::from_second(started.as_second() + 1).unwrap();
    let mut reply = thread_comment_at(802).time(during);
    reply.data["own"] = json!(true);
    setup.publish(&reply);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    let (text, error) = result_sorting(&setup, serde_json::Value::Null);

    assert!(!error, "{text}");
    assert_eq!(task_json(&setup, "1")["triage"], json!([]));
}

#[test]
fn the_persons_unmarked_comment_written_during_a_run_is_recorded_as_a_persons_call_with_no_ask() {
    let mut setup = Setup::new("triage-person-during-run");
    setup.calls(&[wait(json!({ "type": "time", "until": "3 seconds" }))]);
    setup.publish(&requested(42));
    setup.hold("hold-stop");
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);
    std::thread::sleep(Duration::from_millis(2100));
    setup.release("hold-stop");
    setup.until("runs", |rows| rows[0][7] == "asleep");
    setup.hold("hold-stop");
    // The person commented from their own gh account while the agent ran, with no agent marker.
    let started: herdr_bus::Timestamp = setup.rows("runs")[0][5].parse().unwrap();
    let during = herdr_bus::Timestamp::from_second(started.as_second() + 1).unwrap();
    let mut comment = thread_comment_at(802).time(during);
    comment.data["own"] = json!(true);
    comment.data["agent"] = json!(false);
    setup.publish(&comment);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    let typed = setup.typed();
    assert!(!typed[1].contains("sort each item"), "{typed:?}");
    let (text, error) = result_sorting(&setup, serde_json::Value::Null);

    assert!(!error, "{text}");
    assert_eq!(task_json(&setup, "1")["triage"][0]["class"], "persons-call");
    assert_eq!(task_json(&setup, "1")["triage"][0]["item"], THREAD_URL);
    assert!(setup.rows("asks").is_empty());
}

/// The fake model's answers by the text a question holds: thanks are `nothing-to-do` at 0.97.
const ANSWERS: &str = "Thanks\tnothing-to-do\t0.97\tjev-1.14.0\nRename\ttrivial\t0.95\tjev-1.14.0\nShould we\tpersons-call\t0.9\tjev-1.14.0\n";

/// Task 1, asleep on a `review` wait of pull request 7, in a factory whose triage decision model
/// answers by `answers` and was calibrated when `calibrated`.
fn asleep_with_decisions(name: &str, answers: &str, calibrated: bool) -> Setup {
    asleep_deciding(name, answers, calibrated, |_| {}, &[KEY])
}

/// As `asleep_with_decisions`, with `change` made to the factory after the calibration and the
/// daemon started with `env`.
fn asleep_deciding(
    name: &str,
    answers: &str,
    calibrated: bool,
    change: impl Fn(&Path),
    env: &[(&str, &str)],
) -> Setup {
    let mut setup = Setup::new(name);
    setup.decides(ANSWERS);
    if calibrated {
        let output = setup.calibrate();
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("needs 90%: calibrated"), "{stdout}");
    }
    fs::write(setup.dir.join("factory/answers.tsv"), answers).unwrap();
    change(&setup.dir.join("factory"));
    setup.calls(&[wait(on_pull_7("review"))]);
    setup.publish(&requested(42));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), env);
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup
}

/// A comment from ana on pull request 7 that says `body`.
fn pull_comment(body: &str) -> Message {
    on_pull(
        "github.pull_request.comment",
        json!({
            "actor": "ana", "body": body, "github_id": 701,
            "url": "https://github.com/owner/repo/pull/7#issuecomment-701"
        }),
    )
}

/// Restarts `setup`'s daemon over four comments whose triage sleeps 4 s each, so every pass of the
/// catch-up is under the 10 s of a long tick, and asserts that it reports the whole hold.
fn reports_a_held_catch_up(mut setup: Setup) {
    setup.decides(ANSWERS);
    let output = setup.calibrate();
    assert!(output.status.success(), "{output:?}");
    fs::write(
        setup.dir.join("factory/answers.tsv"),
        "Thanks\tsleep\t4\t-\n",
    )
    .unwrap();
    setup.calls(&[wait(on_pull_7("review"))]);
    setup.publish(&requested(42));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_with(exe, &[KEY]);
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.crash();
    for id in 701..705 {
        let mut comment = pull_comment("Thanks, looks good.");
        comment.data["github_id"] = json!(id);
        comment.data["url"] = json!(format!(
            "https://github.com/owner/repo/pull/7#issuecomment-{id}"
        ));
        setup.publish(&comment);
    }

    setup.start_with(exe, &[KEY]);

    let deadline = Instant::now() + Duration::from_secs(60);
    let log = loop {
        let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
        if log.contains("a tick took") {
            break log;
        }
        assert!(Instant::now() < deadline, "no long tick: {log}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(log.contains("a tick runs for over 10s: messages"), "{log}");
    let messages = log
        .split_once("s: messages for ")
        .and_then(|(_, rest)| rest.split_once('s'))
        .and_then(|(seconds, _)| seconds.parse::<u64>().ok());
    assert!(messages.is_some_and(|seconds| seconds >= 14), "{log}");
    let noted = fs::read_to_string(setup.dir.join("home/tick.json")).unwrap();
    assert!(noted.contains("messages for"), "{noted}");
    setup.crash();
}

#[test]
fn a_held_catch_up_of_short_passes_is_reported_as_one_long_tick() {
    reports_a_held_catch_up(Setup::new("held-catch-up"));
}

#[test]
fn a_runners_held_catch_up_of_short_passes_is_reported_as_one_long_tick() {
    reports_a_held_catch_up(runner("held-catch-up", "a", None));
}

#[test]
fn a_thanks_a_calibrated_model_sorts_as_nothing_to_do_wakes_no_one() {
    let setup = asleep_with_decisions("decision-settles", ANSWERS, true);

    setup.publish(&pull_comment("Thanks, looks good."));

    // The daemon records the decision before it routes the comment, so the wait starts after it.
    setup.until_decided(1);
    stays_asleep(&setup);
    let decided = setup.decided();
    assert_eq!(decided.len(), 1, "{decided:?}");
    assert_eq!(decided[0]["choice"], "nothing-to-do");
    assert_eq!(decided[0]["acted"], true);
    assert_eq!(decided[0]["model"], "jev-1.14.0");
    let seen = fs::read_to_string(setup.dir.join("factory/seen-env")).unwrap();
    assert!(seen.contains("TYPESAFE_API_KEY=test-key"), "{seen}");
    assert!(seen.contains("PATH="), "{seen}");
    assert!(!seen.contains("PRIORY_DB"), "{seen}");
}

#[test]
fn a_settled_item_is_neither_listed_nor_counted_as_unheard() {
    let setup = asleep_with_decisions("decision-not-unheard", ANSWERS, true);
    let written = herdr_bus::Timestamp::now() - jiff::SignedDuration::from_mins(10);

    setup.publish(&pull_comment("Thanks, looks good.").time(written));

    stays_asleep(&setup);
    assert_eq!(setup.decided()[0]["acted"], true);
    let output = setup.priory(&["inbox", "--unrouted", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(listed["unrouted"]["unheard"], json!([]), "{listed}");
    let desk = setup.priory(&["desk", "--json"]);
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    assert_eq!(desk["counts"]["unheard"], 0, "{desk}");
}

#[test]
fn the_next_wake_carries_a_settled_item_and_the_result_records_it_unasked() {
    let setup = asleep_with_decisions("decision-carried", ANSWERS, true);
    setup.publish(&pull_comment("Thanks, looks good."));
    stays_asleep(&setup);

    setup.publish(&thread_comment());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let woken = &setup.typed()[1];
    assert!(woken.contains("Thanks, looks good."), "{woken}");
    assert!(woken.contains("sort each item by its URL"), "{woken}");
    let (text, error) = result_sorting(&setup, json!({ THREAD_URL: "trivial" }));
    assert!(!error, "{text}");
    let triage = task_json(&setup, "1")["triage"].clone();
    let classes: Vec<_> = triage
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["item"].as_str().unwrap(),
                item["class"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(
        classes.contains(&(
            "https://github.com/owner/repo/pull/7#issuecomment-701",
            "nothing-to-do"
        )),
        "{classes:?}"
    );
    assert!(classes.contains(&(THREAD_URL, "trivial")), "{classes:?}");
}

/// Publishes a thanks on pull request 7 and asserts it fires task 1's wait as it does with no
/// decision model, and that the one `factory.decision.answered` record says why it did not act.
fn wakes_as_today(setup: &Setup, why: &str) {
    setup.publish(&pull_comment("Thanks, looks good."));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let woken = &setup.typed()[1];
    assert!(woken.starts_with("wait 1 fired: ana commented"), "{woken}");
    assert!(woken.contains("sort each item by its URL"), "{woken}");
    let decided = setup.decided();
    assert_eq!(decided.len(), 1, "{decided:?}");
    assert_eq!(decided[0]["acted"], false, "{decided:?}");
    let given = decided[0]["why"].as_str().unwrap_or_default();
    assert!(given.starts_with(why), "{given} does not start with {why}");
}

#[test]
fn the_triage_model_reads_the_intent_and_noop_cases_of_the_task_it_sorts_for() {
    let intent = |factory: &Path| {
        fs::write(
            factory.join("triggers/agent-label.toml"),
            format!("{TRIGGER}{INTENT}"),
        )
        .unwrap();
    };
    let setup = asleep_deciding("decision-intent", ANSWERS, true, intent, &[KEY]);

    setup.publish(&pull_comment("Thanks, looks good."));

    stays_asleep(&setup);
    let calls = fs::read_to_string(setup.dir.join("factory/calls.log")).unwrap();
    let last: serde_json::Value = serde_json::from_str(calls.lines().last().unwrap()).unwrap();
    assert_eq!(
        last["state"]["intent"],
        "Fix each labeled bug with a reviewed pull request."
    );
    assert_eq!(
        last["state"]["noop"],
        json!(["The issue is a question, not a bug."])
    );
    assert_eq!(last["state"]["body"], "Thanks, looks good.");
}

#[test]
fn a_thanks_under_the_threshold_wakes_the_task_as_today() {
    let answers = "Thanks\tnothing-to-do\t0.6\tjev-1.14.0\n";
    let setup = asleep_with_decisions("decision-under", answers, true);
    wakes_as_today(&setup, "under the threshold 0.9");
}

#[test]
fn an_item_sorted_trivial_wakes_the_task_as_today() {
    let answers = "Thanks\ttrivial\t0.97\tjev-1.14.0\n";
    let setup = asleep_with_decisions("decision-trivial", answers, true);
    wakes_as_today(&setup, "Priory leaves trivial to the agent");
}

#[test]
fn an_uncalibrated_model_is_not_called_and_the_task_wakes_as_today() {
    let setup = asleep_with_decisions("decision-uncalibrated", ANSWERS, false);
    wakes_as_today(&setup, "not calibrated: no calibration");
    assert!(!setup.dir.join("factory/calls.log").exists());
}

#[test]
fn editing_the_labeled_cases_after_calibration_makes_the_model_uncalibrated() {
    let edit = |factory: &Path| {
        let cases = factory.join("triage.eval.toml");
        let text = fs::read_to_string(&cases).unwrap();
        fs::write(cases, format!("# edited\n{text}")).unwrap();
    };
    let setup = asleep_deciding("decision-edited", ANSWERS, true, edit, &[KEY]);
    wakes_as_today(&setup, "not calibrated: no calibration");
}

#[test]
fn a_failing_slow_or_malformed_call_wakes_the_task_as_today() {
    for (name, answers, why) in [
        (
            "decision-fails",
            "Rename\ttrivial\t0.9\tjev-1.14.0\n",
            "it exited 1: no answer for",
        ),
        ("decision-slow", "Thanks\tsleep\t3\t-\n", "it ran past 1s"),
        (
            "decision-garbage",
            "Thanks\tgarbage\t-\t-\n",
            "the answer is not JSON",
        ),
        (
            "decision-other-model",
            "Thanks\tnothing-to-do\t0.97\tjev-1.15.0\n",
            "answered by jev-1.15.0, calibrated on jev-1.14.0",
        ),
    ] {
        // Only the slow call gets a short limit, so load cannot push a fast call past it.
        let limit = |factory: &Path| {
            if name == "decision-slow" {
                let file = factory.join("factory.toml");
                let text = fs::read_to_string(&file).unwrap();
                fs::write(file, text.replace("timeout = \"10s\"", "timeout = \"1s\"")).unwrap();
            }
        };
        let setup = asleep_deciding(name, answers, true, limit, &[KEY]);
        wakes_as_today(&setup, why);
    }
}

#[test]
fn an_unset_key_wakes_the_task_as_today() {
    let setup = asleep_deciding("decision-no-key", ANSWERS, true, |_| {}, &[]);
    wakes_as_today(&setup, "TYPESAFE_API_KEY is unset");
}

#[test]
fn past_its_daily_calls_the_model_is_not_called_and_the_task_wakes_as_today() {
    let once = |factory: &Path| {
        let file = factory.join("factory.toml");
        let text = fs::read_to_string(&file).unwrap();
        fs::write(file, format!("{text}daily_calls = 1\n")).unwrap();
    };
    let setup = asleep_deciding("decision-daily", ANSWERS, true, once, &[KEY]);
    setup.publish(&pull_comment("Thanks, looks good."));
    stays_asleep(&setup);
    let mut second = pull_comment("Thanks again.");
    second.data["github_id"] = json!(702);
    second.data["url"] = json!("https://github.com/owner/repo/pull/7#issuecomment-702");

    setup.publish(&second);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let decided = setup.decided();
    assert_eq!(decided.len(), 2, "{decided:?}");
    assert_eq!(decided[1]["why"], "the day's 1 calls are spent");
}

#[test]
fn a_mark_an_event_arrives_with_settles_nothing() {
    let setup = asleep_on("decision-forged", on_pull_7("review"));
    let mut forged = pull_comment("Thanks, looks good.");
    forged.data["decided"] = json!({ "class": "nothing-to-do", "probability": 1.0, "model": "m" });

    setup.publish(&forged);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(setup.typed()[1].starts_with("wait 1 fired: ana commented"));
}

#[test]
fn a_request_sorted_nothing_to_do_at_the_threshold_fails_the_calibration() {
    let setup = Setup::new("decision-miss");
    setup.decides("Thanks\tnothing-to-do\t0.97\tjev-1.14.0\nRename\tnothing-to-do\t0.95\tjev-1.14.0\nShould we\tpersons-call\t0.9\tjev-1.14.0\n");

    let output = setup.calibrate();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    assert!(
        stdout.contains("not calibrated: it sorted rename-1, rename-2, rename-3 as nothing-to-do at the threshold"),
        "{stdout}"
    );
}

#[test]
fn a_calibration_with_a_failed_call_stores_nothing() {
    let setup = Setup::new("decision-calibration-fails");
    setup.decides("Thanks\tnothing-to-do\t0.97\tjev-1.14.0\nRename\ttrivial\t0.95\tjev-1.14.0\n");

    let output = setup.calibrate();

    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("the call for question-1 failed, so nothing was stored"),
        "{stderr}"
    );
    let stored = setup.trace();
    assert!(
        !stored
            .iter()
            .any(|record| record["type"] == "factory.decision.calibrated"),
        "{stored:?}"
    );
}

#[test]
fn a_failing_call_keeps_the_key_out_of_the_trace() {
    let answers = "Thanks\tleak\t-\t-\n";
    let setup = asleep_with_decisions("decision-leak", answers, true);

    wakes_as_today(&setup, "it exited 1: bad key <TYPESAFE_API_KEY>");

    let trace = serde_json::to_string(&setup.trace()).unwrap();
    assert!(!trace.contains(KEY.1), "{trace}");
}

#[test]
fn editing_the_script_run_names_after_calibration_makes_the_model_uncalibrated() {
    let named = |factory: &Path| {
        let file = factory.join("factory.toml");
        let text = fs::read_to_string(&file).unwrap();
        fs::write(
            file,
            text.replace("run = \"decision\"", "run = \"decision script.sh\""),
        )
        .unwrap();
        fs::write(factory.join("script.sh"), "edited\n").unwrap();
    };
    let mut setup = Setup::new("decision-script-edited");
    setup.decides(ANSWERS);
    let factory = setup.dir.join("factory");
    let file = factory.join("factory.toml");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(
        &file,
        text.replace("run = \"decision\"", "run = \"decision script.sh\""),
    )
    .unwrap();
    fs::write(factory.join("script.sh"), "first\n").unwrap();
    let output = setup.calibrate();
    assert!(output.status.success(), "{output:?}");
    named(&factory);
    setup.calls(&[wait(on_pull_7("review"))]);
    setup.publish(&requested(42));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &[KEY]);
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");

    wakes_as_today(&setup, "not calibrated: no calibration");
}

#[test]
fn the_agents_own_class_for_a_settled_item_wins() {
    let setup = asleep_with_decisions("decision-corrected", ANSWERS, true);
    setup.publish(&pull_comment("Thanks, looks good."));
    stays_asleep(&setup);
    setup.publish(&thread_comment());
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let comment = "https://github.com/owner/repo/pull/7#issuecomment-701";

    let (text, error) =
        result_sorting(&setup, json!({ THREAD_URL: "trivial", comment: "trivial" }));

    assert!(!error, "{text}");
    let triage = task_json(&setup, "1")["triage"].clone();
    let class = triage
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["item"] == comment)
        .map(|item| item["class"].clone());
    assert_eq!(class, Some(json!("trivial")), "{triage:?}");
}

#[test]
fn a_failed_call_counts_toward_the_daily_calls() {
    let once = |factory: &Path| {
        let file = factory.join("factory.toml");
        let text = fs::read_to_string(&file).unwrap();
        fs::write(file, format!("{text}daily_calls = 1\n")).unwrap();
    };
    let answers = "Thanks\tgarbage\t-\t-\n";
    let setup = asleep_deciding("decision-daily-failed", answers, true, once, &[KEY]);
    setup.publish(&pull_comment("Thanks, looks good."));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let calls = || {
        fs::read_to_string(setup.dir.join("factory/calls.log"))
            .unwrap()
            .lines()
            .count()
    };
    let before = calls();
    let mut second = pull_comment("Thanks again.");
    second.data["github_id"] = json!(702);
    second.data["url"] = json!("https://github.com/owner/repo/pull/7#issuecomment-702");

    setup.publish(&second);

    let decided = (0..50)
        .map(|_| {
            std::thread::sleep(Duration::from_millis(100));
            setup.decided()
        })
        .find(|decided| decided.len() == 2)
        .expect("a second record");
    assert_eq!(decided[1]["why"], "the day's 1 calls are spent");
    assert_eq!(calls(), before);
}

#[test]
fn a_settled_comment_on_a_subscribed_issue_wakes_no_one() {
    let mut setup = Setup::new("decision-subscribed");
    setup.decides(ANSWERS);
    let output = setup.calibrate();
    assert!(output.status.success(), "{output:?}");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.publish(&requested(42));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &[KEY]);
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    let mut thanks = issue_commented(901);
    thanks.data["body"] = json!("Thanks, looks good.");
    thanks.data["url"] = json!("https://github.com/owner/repo/issues/42#issuecomment-901");

    setup.publish(&thanks);

    setup.until_decided(1);
    stays_asleep(&setup);
    assert_eq!(setup.decided()[0]["acted"], true);
}

const QUESTION_URL: &str = "https://github.com/owner/repo/pull/7#issuecomment-701";

/// Task 1, asleep, after a question its calibrated model sorts `persons-call` at 0.9, the
/// threshold. Returns the daemon's ask about it, as `asks --json` lists it.
fn asked_about_a_persons_call(name: &str) -> (Setup, serde_json::Value) {
    let setup = asleep_with_decisions(name, ANSWERS, true);

    setup.publish(&pull_comment("Should we drop the cache?"));

    setup.until_decided(1);
    stays_asleep(&setup);
    let listed: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    let asks = listed["asks"].as_array().unwrap().clone();
    assert_eq!(asks.len(), 1, "{listed}");
    (setup, asks[0].clone())
}

/// Asserts the next run's prompt carries `line` and the question, and that a result with no
/// `feedback` records the question as a persons-call.
fn goes_on_with(setup: &Setup, line: &str) {
    setup.until("runs", |rows| rows.len() == 2);
    let woken = setup.typed_with(line);
    assert!(woken.contains("Should we drop the cache?"), "{woken}");
    assert!(!woken.contains("sort each item by its URL"), "{woken}");
    let (text, error) = result_sorting(setup, serde_json::Value::Null);
    assert!(!error, "{text}");
    let triage = &task_json(setup, "1")["triage"];
    assert_eq!(triage[0]["item"], QUESTION_URL, "{triage}");
    assert_eq!(triage[0]["class"], "persons-call", "{triage}");
}

#[test]
fn a_persons_call_at_the_threshold_asks_the_person_and_starts_no_run() {
    let (setup, ask) = asked_about_a_persons_call("decision-persons-call");

    let decided = setup.decided();
    assert_eq!(decided[0]["choice"], "persons-call");
    assert_eq!(decided[0]["acted"], true, "{decided:?}");
    assert!(decided[0]["ask"].is_i64(), "{decided:?}");
    let question = ask["question"].as_str().unwrap();
    assert!(question.contains(QUESTION_URL), "{question}");
    assert!(question.contains("Should we drop the cache?"), "{question}");
    assert!(
        question.contains("at 0.9, at or above the threshold 0.9"),
        "{question}"
    );
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn answering_the_persons_call_ask_wakes_the_task_with_the_answer_and_the_item() {
    let (setup, _) = asked_about_a_persons_call("decision-persons-call-answered");
    let id = setup.decided()[0]["ask"].to_string();

    let answered = setup.priory(&["answer", &id, "Keep the cache", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    goes_on_with(
        &setup,
        &format!("Answer to ask {id} (revision 1): Keep the cache"),
    );
}

#[test]
fn dismissing_the_persons_call_ask_wakes_the_task_with_the_item() {
    let (setup, _) = asked_about_a_persons_call("decision-persons-call-dismissed");
    let id = setup.decided()[0]["ask"].to_string();

    let dismissed = setup.priory(&["dismiss", &id]);

    assert!(dismissed.status.success(), "{dismissed:?}");
    goes_on_with(&setup, "without an answer. Continue your task.");
}

#[test]
fn a_persons_call_under_the_threshold_wakes_the_task_as_today() {
    let answers = "Thanks\tpersons-call\t0.6\tjev-1.14.0\n";
    let setup = asleep_with_decisions("decision-persons-call-under", answers, true);
    wakes_as_today(&setup, "under the threshold 0.9");
    assert!(setup.rows("asks").is_empty());
}
