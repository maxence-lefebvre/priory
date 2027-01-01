use super::*;

#[test]
fn a_pull_request_event_naming_the_task_branch_reaches_the_task() {
    let mut setup = Setup::new("branch");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    setup.publish(&on_pull("github.pull_request.opened", json!({})));

    let inbox = setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(
        inbox[1][1..5],
        ["github.pull_request.opened", "owner/repo#7", "1", "kept"]
    );
}

#[test]
fn an_unknown_condition_is_refused_and_nothing_is_stored() {
    let mut setup = Setup::new("unknown-wait");
    setup.calls(&[wait(json!({ "type": "moon" }))]);
    setup.publish(&requested(42));

    setup.start();

    setup.written("fake/tools.log");
    let (text, error) = reply(&setup.replies()[0]);
    assert!(error, "{text}");
    assert_eq!(
        text,
        "unknown condition \"moon\": wait on pull_request, checks, review, time, task, linear_comment, linear_state, slack_reply or disk"
    );
    std::thread::sleep(Duration::from_millis(1500));
    assert!(setup.rows("waits").is_empty());
    assert_eq!(setup.rows("tasks")[0][4], "running");
    assert_eq!(setup.rows("runs")[0][7], "-");
}

#[test]
fn a_run_waiting_on_checks_sleeps_and_only_the_last_check_wakes_it() {
    let setup = asleep_on("checks", on_pull_7("checks"));
    let (text, error) = reply(&setup.replies()[0]);
    assert!(!error, "{text}");
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
    assert_eq!(
        setup.rows("waits")[0][1..5],
        ["1", "1", "checks", "github:owner/repo#7"]
    );

    setup.publish(&check(1, 1));
    stays_asleep(&setup);
    setup.publish(&check(2, 0));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    let lines: Vec<_> = unmarked(&typed[1]).lines().collect();
    assert!(
        lines[0].starts_with("github.check_run.completed owner/repo#7 {")
            && lines[0].contains(r#""github_id":2"#),
        "{typed:?}"
    );
    assert!(lines[1].contains(r#""github_id":1"#), "{typed:?}");
    assert!(setup.rows("waits").is_empty());
    let runs = setup.rows("runs");
    assert_eq!(runs[0][4], runs[1][4], "the woken run resumes the session");
    assert_eq!(setup.rows("tasks")[0][4], "running");
}

#[test]
fn a_review_a_comment_or_a_close_wakes_a_task_waiting_on_it() {
    for (at, case) in [
        (
            "review",
            reviewed(),
            "wait 1 fired: ana reviewed github:owner/repo#7: approved\ngithub.pull_request_review.submitted owner/repo#7 {",
        ),
        (
            "pull_request",
            closed(),
            "github.pull_request.closed owner/repo#7 {",
        ),
        (
            "review",
            thread_comment(),
            "wait 1 fired: ana commented on src/lib.rs:12 of github:owner/repo#7: Rename this. https://github.com/owner/repo/pull/7#discussion_r802\n",
        ),
        (
            "pull_request",
            on_pull(
                "github.pull_request.comment",
                json!({ "actor": "ana", "body": "Split this?", "url": "u", "github_id": 701 }),
            ),
            "wait 1 fired: ana commented on github:owner/repo#7: Split this? u\n",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let (kind, event, line) = case;
        let setup = asleep_on(&format!("wake-{at}"), on_pull_7(kind));

        setup.publish(&event.time(herdr_bus::Timestamp::now()));

        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        let typed = setup.typed();
        assert!(unmarked(&typed[1]).starts_with(line), "{kind}: {typed:?}");
        assert_eq!(setup.rows("tasks")[0][4], "running");
    }
}

#[test]
fn a_merge_or_a_close_wakes_a_task_waiting_on_the_checks_or_reviews_of_its_pull_request() {
    let unmerged = on_pull(
        "github.pull_request.closed",
        json!({ "merged": false, "github_id": 401 }),
    );
    for (name, kind, event) in [
        ("merged-checks", "checks", closed()),
        ("merged-review", "review", closed()),
        ("closed-checks", "checks", unmerged.clone()),
        ("closed-review", "review", unmerged),
    ] {
        let setup = asleep_on(name, on_pull_7(kind));

        setup.publish(&event.time(herdr_bus::Timestamp::now()));

        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        let typed = setup.typed();
        assert!(
            unmarked(&typed[1]).starts_with("github.pull_request.closed owner/repo#7 {"),
            "{name}: {typed:?}"
        );
        assert!(setup.rows("waits").is_empty(), "{name}");
        assert_eq!(setup.rows("tasks")[0][4], "running", "{name}");
    }
}

#[test]
fn a_review_that_asks_for_changes_wakes_its_wait_with_the_first_line_of_its_body() {
    let setup = asleep_on("wake-review-body", on_pull_7("review"));
    let review = on_pull(
        "github.pull_request_review.submitted",
        json!({ "state": "changes_requested", "actor": "ana", "body": "Split the parser.\nIt is too long.", "url": "u", "github_id": 301 }),
    );

    setup.publish(&review.time(herdr_bus::Timestamp::now()));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[1]).starts_with(
            "wait 1 fired: ana reviewed github:owner/repo#7: changes_requested: Split the parser. u\n"
        ),
        "{typed:?}"
    );
}

#[test]
fn a_task_request_for_a_key_another_task_owns_as_a_resource_creates_its_task() {
    let setup = asleep_on("request-owned", on_pull_7("review"));

    setup.publish(&requested(7));

    let tasks = setup.until("tasks", |rows| rows.len() == 2);
    assert_eq!(tasks[1][1], "github:owner/repo#7");
    assert_eq!(setup.rows("inbox")[1][4], "created");
}

#[test]
fn an_event_on_a_key_goes_to_its_task_and_still_fires_another_owners_wait() {
    let setup = asleep_on("request-owned-event", on_pull_7("review"));
    setup.calls(&[wait(on_pull_7("checks"))]);
    setup.publish(&requested(7));
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    setup.calls(&[wait(on_pull_7("pull_request"))]);
    setup.hold("hold-call");

    setup.publish(&reviewed());

    let inbox = setup.until("inbox", |rows| rows.len() == 3);
    assert_eq!(inbox[2][3..5], ["2", "kept"]);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    // Task 2 keeps a second review, which fires no checks wait; task 1, mid-turn, waits on it next
    // and is caught up.
    setup.publish(&on_pull(
        "github.pull_request_review.submitted",
        json!({ "state": "commented", "actor": "bo", "github_id": 301 }),
    ));
    setup.until("inbox", |rows| rows.len() == 4);
    setup.release("hold-call");
    setup.until("runs", |_| setup.replies().len() == 3);
    let (text, error) = reply(&setup.replies()[2]);
    assert!(!error, "{text}");
    assert!(
        unmarked(&text).starts_with("wait 3 already holds"),
        "{text}"
    );
    // Task 2 still reads the review that fired task 1's wait.
    setup.publish(&check(1, 0));
    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "2" && row[4].contains("check_run"))
    });
    let woke = outbox.iter().rev().find(|row| row[1] == "2").unwrap();
    assert!(
        woke[4].contains("pull_request_review.submitted"),
        "{outbox:?}"
    );
}

#[test]
fn an_event_that_does_not_match_the_wait_stays_kept_and_reaches_the_next_run() {
    let setup = asleep_on("unmatched", on_pull_7("pull_request"));

    setup.publish(&check(1, 0));
    setup.until("inbox", |rows| rows.len() == 2);
    stays_asleep(&setup);
    assert_eq!(setup.rows("inbox")[1][4], "kept");
    setup.publish(&closed());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    std::thread::sleep(Duration::from_millis(1500));
    let typed = setup.typed();
    assert_eq!(typed.len(), 3, "{typed:?}");
    let lines: Vec<_> = unmarked(&typed[1]).lines().collect();
    assert!(
        lines[0].starts_with("github.pull_request.closed owner/repo#7 {"),
        "{typed:?}"
    );
    assert!(
        lines[1].starts_with("github.check_run.completed owner/repo#7 {"),
        "{typed:?}"
    );
}

#[test]
fn a_checks_wait_on_a_head_ignores_checks_of_another_commit() {
    let mut on = on_pull_7("checks");
    on["head_sha"] = json!("def0000000000000000000000000000000000000");
    let setup = asleep_on("checks-head", on);

    setup.publish(&check(1, 0));
    stays_asleep(&setup);
    let mut last = check(2, 0);
    last.data["head_sha"] = json!("def0000000000000000000000000000000000000");
    setup.publish(&last);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(typed[1].contains(r#""github_id":2"#), "{typed:?}");
}

#[test]
fn a_time_wait_fires_after_its_instant_and_not_before() {
    let setup = asleep_on("time", json!({ "type": "time", "until": "4 seconds" }));
    let waits = setup.rows("waits");
    assert_eq!(waits[0][3], "time");

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        setup.typed()[1],
        format!(
            "wait 1 fired: {} passed\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed.\n",
            waits[0][4]
        )
    );
    let runs = setup.rows("runs");
    let (asleep, woken) = (&runs[0][6], &runs[1][5]);
    assert!(
        woken.as_str() >= waits[0][4].as_str(),
        "woke at {woken}, before {}",
        waits[0][4]
    );
    assert!(asleep.as_str() < waits[0][4].as_str());
}

#[test]
fn a_task_wait_fires_when_the_other_task_is_done() {
    let mut setup = Setup::new("task-wait");
    // Room for one run, so the two runs take the shared fake's calls in turn.
    setup.memory(12);
    setup.calls(&[wait(json!({ "type": "task", "task": 2 })), result("passed")]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));

    setup.start();

    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "done");
    setup.until("outbox", |rows| {
        rows.iter().any(|row| {
            row[1] == "1"
                && row[3] == "confirmed"
                && unmarked(&row[4]).starts_with("wait 1 fired: task 2 is done\\nEnd this step")
        })
    });
    assert_eq!(setup.rows("tasks")[0][4], "running");
}

#[test]
fn an_event_that_already_satisfies_the_wait_when_it_is_stored_wakes_the_task_at_once() {
    let mut setup = Setup::new("already");
    setup.calls(&[wait(on_pull_7("pull_request"))]);
    setup.hold("hold-submit");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/pending");
    // The pull request closes after the agent read its prompt and before it calls wait.
    setup.publish(&closed());
    setup.until("outbox", |rows| rows.len() == 2);

    setup.release("hold-submit");

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let (text, error) = reply(&setup.replies()[0]);
    assert!(!error, "{text}");
    assert!(
        unmarked(&text).starts_with("wait 1 already holds"),
        "{text}"
    );
    assert!(
        unmarked(&setup.typed()[1]).starts_with("github.pull_request.closed owner/repo#7 {"),
        "{:?}",
        setup.typed()
    );
    assert!(setup.rows("waits").is_empty());
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 1, "the run never slept: {runs:?}");
    assert_eq!(runs[0][7], "-");
}

#[test]
fn a_persons_comment_written_during_the_agents_last_turn_fires_the_checks_gate() {
    let mut setup = Setup::new("gate-comment-during-turn");
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    // The turn lasts past its first second, as a real one does.
    setup.hold("hold-stop");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2);
    std::thread::sleep(Duration::from_millis(1100));
    setup.release("hold-stop");
    setup.until("waits", |rows| rows.iter().any(|row| row[3] == "checks"));
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    // A person commented while the agent worked; the poll reads it after the run ended.
    let during: herdr_bus::Timestamp = setup.rows("runs")[1][5].parse().unwrap();
    let mut comment = commented().time(during);
    comment.data["own"] = json!(false);

    setup.publish(&comment);

    setup.until("runs", |rows| rows.len() == 3);
}

#[test]
fn an_agents_review_written_during_its_last_turn_does_not_fire_the_checks_gate() {
    let mut setup = Setup::new("gate-agent-review-during-turn");
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.hold("hold-stop");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2);
    std::thread::sleep(Duration::from_millis(1100));
    setup.release("hold-stop");
    setup.until("waits", |rows| rows.iter().any(|row| row[3] == "checks"));
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    let during: herdr_bus::Timestamp = setup.rows("runs")[1][5].parse().unwrap();
    let reply = on_pull(
        "github.pull_request_review.submitted",
        json!({ "state": "commented", "actor": "sam", "body": "", "github_id": 301, "own": true, "agent": true }),
    )
    .time(during);

    setup.publish(&reply);
    setup.publish(&check(1, 0));

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(setup.rows("runs").len(), 2);
}

#[test]
fn a_result_commit_in_capitals_matches_the_same_head_in_lower_case() {
    let setup = gated_at("gate-capitals", "ABC0000000000000000000000000000000000000");

    setup.publish(&check(1, 0));

    setup.until("tasks", |rows| rows[0][4] == "done");
}

#[test]
fn a_checks_wait_on_an_abbreviated_head_is_refused_and_nothing_is_stored() {
    let mut on = on_pull_7("checks");
    on["head_sha"] = json!("def0000");
    let mut setup = Setup::new("checks-short-head");
    setup.calls(&[wait(on)]);
    setup.publish(&requested(42));

    setup.start();

    setup.written("fake/tools.log");
    let (text, error) = reply(&setup.replies()[0]);
    assert!(error, "{text}");
    assert_eq!(
        text,
        "commit \"def0000\" is not a full commit SHA: send the 40 characters that git rev-parse HEAD prints"
    );
    assert!(setup.rows("waits").is_empty());
}

#[test]
fn reaching_done_with_an_owned_pull_request_sleeps_the_task_on_its_checks() {
    let setup = gated("gate");

    let (text, error) = reply(&setup.replies()[1]);
    assert!(!error, "{text}");
    assert_eq!(setup.rows("runs")[1][7], "asleep");
    stays_asleep_after(&setup, 2);
    assert_eq!(
        setup.rows("waits")[0][1..5],
        ["1", "2", "checks", "github:owner/repo#7"]
    );
}

#[test]
fn green_checks_at_the_result_commit_mark_the_task_done_and_start_no_run() {
    let setup = gated("gate-green");
    // A red check completed in the same poll, so its event comes next.
    let mut seen_red = check(4, 0);
    seen_red.data["failing"] = json!(1);

    setup.publish(&check(1, 1));
    setup.publish(&seen_red);
    stays_asleep_after(&setup, 2);
    setup.publish(&check(2, 0));

    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("runs").len(), 2);
    assert_eq!(setup.typed().len(), 2, "{:?}", setup.typed());
    assert!(setup.rows("waits").is_empty());
}

#[test]
fn a_linear_comment_wait_fires_on_a_comment_on_its_issue_and_not_another() {
    let setup = asleep_on(
        "linear-comment",
        json!({ "type": "linear_comment", "issue": "ENG-7" }),
    );
    assert_eq!(
        setup.rows("waits")[0][3..5],
        ["linear_comment", "linear:ENG-7"]
    );

    setup.publish(&linear_event(
        "linear.comment.created",
        "ENG-8",
        json!({ "body": "elsewhere" }),
    ));
    stays_asleep(&setup);
    setup.publish(&linear_event(
        "linear.comment.created",
        "ENG-7",
        json!({ "body": "Please cover the empty case." }),
    ));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[1]).starts_with("linear.comment.created ENG-7 {")
            && typed[1].contains("Please cover the empty case."),
        "{typed:?}"
    );
    assert_eq!(setup.rows("tasks")[0][4], "running");
}

#[test]
fn a_linear_state_wait_fires_when_its_issue_moves_to_its_state_and_not_otherwise() {
    let setup = asleep_on(
        "linear-state",
        json!({ "type": "linear_state", "issue": "ENG-7", "state": "Done" }),
    );
    let moved = |issue: &str, to: &str| {
        linear_event(
            "linear.issue.state_changed",
            issue,
            json!({ "linear_id": format!("{issue}-{to}"), "from": "In Progress", "to": to }),
        )
    };

    setup.publish(&moved("ENG-8", "Done"));
    setup.publish(&moved("ENG-7", "In Review"));
    stays_asleep(&setup);
    setup.publish(&moved("ENG-7", "Done"));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    let lines: Vec<_> = unmarked(&typed[1]).lines().collect();
    assert!(
        lines[0].starts_with("linear.issue.state_changed ENG-7 {")
            && lines[0].contains(r#""to":"Done""#),
        "{typed:?}"
    );
    assert!(lines[1].contains(r#""to":"In Review""#), "{typed:?}");
}

fn wait_any(conditions: &[serde_json::Value]) -> serde_json::Value {
    json!({ "name": "wait", "arguments": { "any": conditions } })
}

fn linear_done(issue: &str) -> serde_json::Value {
    json!({ "type": "linear_state", "issue": issue, "state": "Done" })
}

#[test]
fn a_wait_whose_any_is_a_json_string_stores_the_array_forms_waits_and_a_result_after_it_is_told_to_end_the_turn()
 {
    let mut setup = Setup::new("any-as-string");
    let conditions = json!([on_pull_7("pull_request"), linear_done("ENG-7")]);
    setup.calls(&[json!([
        json!({ "name": "wait", "arguments": { "any": "[{\"type\"" } }),
        json!({ "name": "wait", "arguments": { "any": conditions.to_string() } }),
        result("passed"),
    ])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });

    let replies: Vec<_> = setup.replies().iter().map(reply).collect();
    assert_eq!(
        replies,
        [
            (
                "wait takes either on, one condition, or any, a non-empty list of conditions"
                    .to_owned(),
                true
            ),
            (
                "waits 1, 2 stored: end your turn now; Priory wakes you with the first event that satisfies one of them"
                    .to_owned(),
                false
            ),
            (
                "run 1 already waits on wait 1: end your turn; the answer or event arrives as your next prompt"
                    .to_owned(),
                true
            ),
        ]
    );
    let open = setup.rows("waits");
    assert_eq!(
        [&open[0][4], &open[1][4]],
        ["github:owner/repo#7", "linear:ENG-7"]
    );
}

#[test]
fn a_wait_on_a_merge_or_a_linear_state_wakes_on_the_first_and_withdraws_the_other() {
    let mut setup = Setup::new("any-of");
    setup.calls(&[wait_any(&[on_pull_7("pull_request"), linear_done("ENG-7")])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    setup.gone("priory-1");
    let (text, error) = reply(&setup.replies()[0]);
    assert!(!error, "{text}");
    assert_eq!(
        text,
        "waits 1, 2 stored: end your turn now; Priory wakes you with the first event that satisfies one of them"
    );
    let open = setup.rows("waits");
    assert_eq!(
        [&open[0][3], &open[0][4], &open[1][3], &open[1][4]],
        [
            "pull_request",
            "github:owner/repo#7",
            "linear_state",
            "linear:ENG-7"
        ]
    );
    fs::write(setup.dir.join("fake/hold-call"), "").unwrap();

    setup.publish(&closed());
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(setup.rows("waits"), Vec::<Vec<String>>::new());
    setup.publish(&moved_to_done("ENG-7"));
    std::thread::sleep(Duration::from_millis(1500));

    let typed = setup.typed();
    assert!(
        unmarked(&typed[1]).starts_with("github.pull_request.closed owner/repo#7 {"),
        "{typed:?}"
    );
    assert_eq!(setup.rows("waits"), Vec::<Vec<String>>::new());
    assert_eq!(
        withdrawn_reasons(&setup, "waits"),
        [serde_json::Value::Null, json!("sibling-fired")]
    );
}

#[test]
fn a_linear_state_wait_on_an_issue_already_in_that_state_wakes_the_task_at_once() {
    let mut setup = Setup::new("linear-state-already");
    setup.calls(&[wait(linear_done("ENG-7"))]);
    fs::write(
        setup.dir.join("fake/linear"),
        json!({ "data": { "issue": { "state": { "name": "Done" } } } }).to_string(),
    )
    .unwrap();
    setup.publish(&requested(42));

    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("LINEAR_API_KEY", "lin_api_test")],
    );

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let (text, error) = reply(&setup.replies()[0]);
    assert_eq!(
        (text.as_str(), error),
        (
            "wait 1 stored: end your turn now; Priory wakes you with the event that satisfies it",
            false
        )
    );
    assert!(
        unmarked(&setup.typed()[1]).starts_with("wait 1 fired: ENG-7 is already Done\n"),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn an_answer_beside_a_wait_wakes_the_task_and_withdraws_the_wait() {
    let mut setup = Setup::new("ask-and-wait");
    setup.calls(&[json!([ask(), wait(on_pull_7("pull_request"))])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let replies = setup.replies();
    assert!(
        replies.iter().all(|reply| !self::reply(reply).1),
        "{replies:?}"
    );
    assert_eq!(setup.rows("waits").len(), 1);
    fs::write(setup.dir.join("fake/hold-call"), "").unwrap();

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        setup.typed()[1].starts_with("Answer to ask 1 (revision 1): sqlite\n"),
        "{:?}",
        setup.typed()
    );
    assert_eq!(setup.rows("waits"), Vec::<Vec<String>>::new());
    setup.publish(&closed());
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("waits"), Vec::<Vec<String>>::new());
    assert_eq!(setup.typed().len(), 2, "{:?}", setup.typed());
    assert_eq!(withdrawn_reasons(&setup, "waits"), ["answered-elsewhere"]);
}

#[test]
fn a_dismiss_beside_a_wait_withdraws_both_as_dismissed() {
    let mut setup = Setup::new("dismiss-and-wait");
    setup.calls(&[json!([ask(), wait(on_pull_7("pull_request"))])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    fs::write(setup.dir.join("fake/hold-call"), "").unwrap();

    let dismissed = setup.priory(&["dismiss", "1"]);

    assert!(dismissed.status.success(), "{dismissed:?}");
    assert_eq!(withdrawn_reasons(&setup, "asks"), ["dismissed"]);
    assert_eq!(withdrawn_reasons(&setup, "waits"), ["dismissed"]);
}

#[test]
fn an_event_beside_an_ask_wakes_the_task_and_a_late_answer_still_reaches_it() {
    let mut setup = Setup::new("wait-and-ask");
    setup.calls(&[json!([wait(on_pull_7("pull_request")), ask()])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    fs::write(setup.dir.join("fake/hold-call"), "").unwrap();

    setup.publish(&closed());
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    assert_eq!(withdrawn_reasons(&setup, "asks"), [serde_json::Value::Null]);
    fs::remove_file(setup.dir.join("fake/hold-call")).unwrap();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    // The woken run ended its turn in text only, so its nudge comes before the answer.
    assert!(
        setup.typed()[2].contains("\nAnswer to ask 1 (revision 1): sqlite\n"),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_time_wait_beside_an_ask_fires_and_the_next_run_sleeps_on_the_ask_until_its_answer() {
    let mut setup = Setup::new("ask-and-time");
    let soon = json!({ "type": "time", "until": "4 seconds" });
    setup.calls(&[json!([ask(), wait(soon)])]);
    setup.publish(&requested(42));
    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let woken = &setup.typed()[1];
    assert!(unmarked(woken).starts_with("wait 1 fired: "), "{woken}");
    assert!(
        woken.contains(
            "\nask 1 is still open: a person's answer comes as a later prompt; call ask again to replace it\n"
        ),
        "{woken}"
    );
    setup.until("runs", |rows| {
        rows.iter().any(|row| row[0] == "2" && row[7] == "asleep")
    });
    let ask = &task_json(&setup, "1")["asks"][0];
    assert_eq!(ask["run"], 2, "{ask}");
    assert_eq!(ask["withdrawn_reason"], serde_json::Value::Null, "{ask}");

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert!(
        setup.typed()[2].starts_with("Answer to ask 1 (revision 1): sqlite\n"),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_pull_request_wait_on_one_already_merged_wakes_the_task_at_once() {
    let mut setup = Setup::new("pull-already");
    setup.calls(&[wait_any(&[
        json!({ "type": "time", "until": "2 hours" }),
        on_pull_7("pull_request"),
    ])]);
    fs::write(setup.dir.join("fake/pr-state"), "MERGED\n").unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        unmarked(&setup.typed()[1])
            .starts_with("wait 2 fired: github:owner/repo#7 is already merged\n"),
        "{:?}",
        setup.typed()
    );
    assert_eq!(setup.rows("waits"), Vec::<Vec<String>>::new());
}

#[test]
fn a_checks_or_review_wait_on_a_pull_request_already_merged_or_closed_wakes_the_task_at_once() {
    for (name, kind, state) in [
        ("checks-already", "checks", "merged"),
        ("review-already", "review", "closed"),
    ] {
        let mut setup = Setup::new(name);
        setup.calls(&[wait(on_pull_7(kind))]);
        fs::write(
            setup.dir.join("fake/pr-state"),
            format!("{}\n", state.to_uppercase()),
        )
        .unwrap();
        setup.publish(&requested(42));

        setup.start();

        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        assert!(
            setup.typed()[1].starts_with(&format!(
                "wait 1 fired: github:owner/repo#7 is already {state}\n"
            )),
            "{name}: {:?}",
            setup.typed()
        );
    }
}

#[test]
fn an_answer_before_the_stop_of_a_run_beside_a_wait_keeps_the_run_going() {
    let mut setup = Setup::new("answer-before-stop");
    setup.calls(&[json!([ask(), wait(on_pull_7("pull_request"))])]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.until("waits", |rows| rows.len() == 1);

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.release("hold-stop");

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        setup.typed()[1].starts_with("Answer to ask 1 (revision 1): sqlite\n"),
        "{:?}",
        setup.typed()
    );
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn a_pull_request_wait_whose_first_read_fails_reads_again_and_wakes_the_task() {
    let mut setup = Setup::new("pull-read-again");
    setup.calls(&[wait(on_pull_7("pull_request"))]);
    fs::write(setup.dir.join("fake/pr-state"), "MERGED\n").unwrap();
    fs::write(setup.dir.join("fake/pr-view-fail"), "").unwrap();
    setup.publish(&requested(42));

    setup.start();

    setup.within(120, "outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        unmarked(&setup.typed()[1])
            .starts_with("wait 1 fired: github:owner/repo#7 is already merged\n"),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_pull_request_wait_whose_read_fails_then_hangs_starts_no_third_read() {
    let mut setup = Setup::new("pull-read-hangs");
    setup.calls(&[wait(on_pull_7("pull_request"))]);
    fs::write(setup.dir.join("fake/pr-view-fail"), "").unwrap();
    fs::write(setup.dir.join("fake/pr-view-hang"), "").unwrap();
    setup.publish(&requested(42));
    let log = setup.dir.join("fake/gh.log");
    let views = || {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter(|line| line.starts_with(r#"["pr","view""#))
            .count()
    };

    setup.start();

    let deadline = Instant::now() + Duration::from_secs(120);
    while views() < 2 {
        assert!(Instant::now() < deadline, "no read again after the failure");
        std::thread::sleep(Duration::from_millis(100));
    }
    // The retry hangs, so the next 30 s retry window must start no third read.
    std::thread::sleep(Duration::from_secs(40));
    assert_eq!(views(), 2);
}

#[test]
fn a_say_wakes_a_task_asleep_on_a_time_wait_an_hour_away() {
    let setup = asleep_on("say-time", json!({ "type": "time", "until": "1 hour" }));

    let said = setup.priory(&["say", "1", "Look at the README first."]);
    assert!(said.status.success(), "{said:?}");

    setup.until("runs", |rows| rows.len() == 2);
    setup.until("outbox", |_| {
        setup
            .typed()
            .iter()
            .any(|typed| typed.contains("A person says: Look at the README first."))
    });
}
