use super::*;

#[test]
fn green_checks_leave_a_task_before_a_step_after_the_merge_asleep_and_the_merge_enters_it() {
    let mut setup = Setup::with_workflow("done-gate-after-merge", AFTER_MERGE);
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
    setup.publish(&closed());

    setup.until("tasks", |rows| rows[0][4] == "done");
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_eq!(runs[2][2], "watch");
    assert!(
        setup
            .typed()
            .iter()
            .any(|text| text.contains("Watch the release.")),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_merge_that_moves_a_said_run_to_another_agent_kills_its_session_and_starts_the_next_step() {
    let workflow = AFTER_MERGE.replace(
        "agent = \"implementer\"\nprompt = \"Watch",
        "agent = \"reviewer\"\nprompt = \"Watch",
    );
    let mut setup = Setup::with_workflow("after-merge-said", &workflow);
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
        serde_json::Value::Null,
        json!({ "name": "result", "arguments": { "outcome": "quiet", "summary": "all quiet" } }),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    // The person's turn is still going when the pull request merges: it took its call, so the
    // next agent's turn gets the result.
    setup.hold("hold-stop");
    setup.say_in_turn("Hold on.");
    setup.calls_left(1);
    let said = fs::read_to_string(setup.dir.join("fake/pid")).unwrap();

    setup.publish(&closed());
    setup.release("hold-stop");

    setup.until("tasks", |rows| rows[0][4] == "done");
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 4, "{runs:?}");
    assert_eq!(runs[3][2], "watch");
    // Killing its session hangs the agent up, and it exits once it is scheduled.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !exited(said.trim()) {
        assert!(
            Instant::now() < deadline,
            "the said run's agent {said} still runs"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_say_a_merge_cuts_before_its_submit_stays_on_the_desk_and_reaches_the_next_step() {
    let workflow = AFTER_MERGE.replace(
        "agent = \"implementer\"\nprompt = \"Watch",
        "agent = \"reviewer\"\nprompt = \"Watch",
    );
    let mut setup = Setup::with_workflow("after-merge-unsubmitted-say", &workflow);
    let quiet =
        json!({ "name": "result", "arguments": { "outcome": "quiet", "summary": "all quiet" } });
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
        quiet.clone(),
        quiet,
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    setup.hold("hold-submit");
    assert!(setup.priory(&["say", "1", "Hold on."]).status.success());
    let said = |state: &'static str| {
        move |rows: &[Vec<String>]| {
            rows.iter()
                .any(|row| row[3] == state && row[4].starts_with("A person says: Hold on."))
        }
    };
    setup.until("outbox", said("attempted"));

    setup.publish(&closed());

    setup.until("outbox", said("uncertain"));
    let desk = setup.priory(&["desk", "--json"]);
    let desk = String::from_utf8_lossy(&desk.stdout);
    assert!(
        desk.contains("never confirmed: A person says: Hold on."),
        "{desk}"
    );
    setup.release("hold-submit");
    setup.until("tasks", |rows| rows[0][4] == "done");
    let copy = setup
        .typed()
        .into_iter()
        .find(|text| text.starts_with("Priory typed the prompt below once already"))
        .expect("the say's copy was typed");
    assert!(copy.contains("A person says: Hold on."), "{copy}");
}

#[test]
fn a_merge_that_carries_a_said_run_into_the_next_step_queues_only_that_steps_ending() {
    let mut setup = Setup::with_workflow("after-merge-said-ending", AFTER_MERGE);
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
        serde_json::Value::Null,
        json!({ "name": "result", "arguments": { "outcome": "quiet", "summary": "all quiet" } }),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    setup.hold("hold-stop");
    setup.say_in_turn("Hold on.");
    // The run is busy, so this one stays queued, with the ending of the step the task is at.
    assert!(setup.priory(&["say", "1", "And this."]).status.success());

    setup.publish(&closed());
    setup.until("runs", |rows| rows.len() == 4 && rows[3][2] == "watch");
    setup.release("hold-stop");

    setup.until("tasks", |rows| rows[0][4] == "done");
    let typed = setup.typed();
    let watch = typed
        .iter()
        .find(|text| text.contains("Watch the release."))
        .expect("the watch step's prompt was typed");
    assert!(watch.contains("A person says: And this."), "{watch}");
    assert!(watch.contains("outcomes: quiet."), "{watch}");
    assert!(!watch.contains("outcomes: failed, passed"), "{watch}");
}

#[test]
fn a_merge_after_a_said_runs_silent_turn_drops_its_nudge_from_the_next_steps_prompt() {
    let mut setup = Setup::with_workflow("after-merge-said-nudge", AFTER_MERGE);
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
        serde_json::Value::Null,
        json!({ "name": "result", "arguments": { "outcome": "quiet", "summary": "all quiet" } }),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    setup.hold("hold-stop");
    setup.say_in_turn("Hold on.");
    // The Stop and the merge come in either order: entering `watch` drops a queued nudge, and
    // the turn carried into `watch` is not nudged.
    setup.publish(&closed());
    setup.release("hold-stop");

    setup.until("tasks", |rows| rows[0][4] == "done");
    no_nudge_in_the_watch_prompt(&setup);
}

#[test]
fn a_merge_before_a_said_runs_submit_drops_its_nudge_from_the_next_steps_prompt() {
    let mut setup = Setup::with_workflow("after-merge-unsubmitted-nudge", AFTER_MERGE);
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
        serde_json::Value::Null,
        json!({ "name": "result", "arguments": { "outcome": "quiet", "summary": "all quiet" } }),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    // The say's prompt is typed in `implement`, and the task enters `watch` before its submit.
    setup.hold("hold-submit");
    assert!(setup.priory(&["say", "1", "Hold on."]).status.success());
    setup.until("outbox", |rows| with(rows, 3, "attempted") == 1);
    setup.publish(&closed());
    setup.until("runs", |rows| rows.len() == 4 && rows[3][2] == "watch");
    setup.release("hold-submit");

    setup.until("tasks", |rows| rows[0][4] == "done");
    no_nudge_in_the_watch_prompt(&setup);
}

fn no_nudge_in_the_watch_prompt(setup: &Setup) {
    let typed = setup.typed();
    let watch = typed
        .iter()
        .find(|text| text.contains("Watch the release."))
        .expect("the watch step's prompt was typed");
    assert!(
        !watch.contains("Your last turn ended in text only"),
        "{watch}"
    );
    assert!(!watch.contains("outcomes listed below"), "{watch}");
    assert!(watch.contains("outcomes: quiet."), "{watch}");
}

#[test]
fn a_merge_that_marks_a_task_done_ends_its_said_run_and_kills_its_session() {
    let setup = gated("gate-said-done");
    setup.calls(&[serde_json::Value::Null]);
    setup.hold("hold-stop");
    setup.say_in_turn("Hold on.");

    setup.publish(&closed());
    setup.until("tasks", |rows| rows[0][4] == "done");
    setup.release("hold-stop");

    setup.gone("priory-1");
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_eq!(runs[2][7], "done", "{runs:?}");
}

#[test]
fn a_merge_with_a_check_still_running_marks_the_task_done() {
    let setup = gated("gate-merged");
    setup.publish(&check(1, 1));
    stays_asleep_after(&setup, 2);

    setup.publish(&closed());

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(setup.rows("runs").len(), 2);
}

#[test]
fn a_close_without_a_merge_with_a_check_still_running_wakes_the_agent() {
    let setup = gated("gate-closed");
    setup.publish(&check(1, 1));
    stays_asleep_after(&setup, 2);

    setup.publish(&on_pull(
        "github.pull_request.closed",
        json!({ "merged": false, "github_id": 400 }),
    ));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[2]).starts_with(
            "wait 2 fired: github:owner/repo#7 closed without a merge\ngithub.pull_request.closed owner/repo#7 {"
        ),
        "{typed:?}"
    );
}

#[test]
fn a_result_after_the_agent_heard_of_the_close_marks_the_task_done() {
    let setup = gated("gate-closed-result");
    setup.calls(&[passed_at("abc0000000000000000000000000000000000000")]);

    setup.publish(&closed_unmerged(400));

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(setup.rows("runs").len(), 3);
}

#[test]
fn a_result_after_the_agents_own_wait_fired_on_the_close_marks_the_task_done() {
    let mut setup = Setup::new("review-wait-closed-result");
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");

    setup.publish(&closed_unmerged(400));

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(setup.rows("runs").len(), 2);
}

#[test]
fn a_result_after_a_close_blocks_a_task_whose_next_step_waits_for_the_merge() {
    let mut setup = Setup::with_workflow("done-gate-after-merge-closed", AFTER_MERGE);
    let passed = passed_at("abc0000000000000000000000000000000000000");
    setup.calls(&[wait(on_pull_7("review")), passed.clone(), passed]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");

    setup.publish(&closed_unmerged(400));

    setup.until("tasks", |rows| rows[0][4] == "blocked");
    assert_eq!(setup.rows("runs").len(), 3);
}

#[test]
fn a_pull_request_reopened_after_its_close_gates_the_next_result_and_a_second_close_wakes_again() {
    let setup = gated("gate-closed-reopened");
    setup.calls(&[passed_at("abc0000000000000000000000000000000000000")]);
    setup.hold("hold-stop");
    setup.publish(&closed_unmerged(400));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let mut pending = check(1, 1);
    pending.data["open"] = json!(true);
    setup.publish(&pending);
    setup.until("inbox", |rows| rows.len() == 4);
    setup.release("hold-stop");
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    stays_asleep_after(&setup, 3);

    setup.publish(&closed_unmerged(401));

    setup.until("runs", |rows| rows.len() == 4);
}

fn closed_unmerged(github_id: u64) -> Message {
    on_pull(
        "github.pull_request.closed",
        json!({ "merged": false, "github_id": github_id }),
    )
}

#[test]
fn a_thread_comment_from_someone_else_wakes_the_agent_asleep_on_the_done_gate() {
    let setup = gated("gate-comment");

    setup.publish(&thread_comment());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    let lines: Vec<_> = unmarked(&typed[2]).lines().collect();
    assert_eq!(
        lines[0],
        "wait 2 fired: ana commented on src/lib.rs:12 of github:owner/repo#7: Rename this. https://github.com/owner/repo/pull/7#discussion_r802",
        "{typed:?}"
    );
    assert!(lines[1].starts_with("github.pull_request_review_comment owner/repo#7 {"));
}

#[test]
fn a_comment_written_before_the_done_gate_wakes_nothing_and_a_later_one_wakes_the_agent() {
    let setup = gated("gate-own-comment");
    // The agent's own comment, posted in the turn that reached done, reaches the intake later.
    let written = herdr_bus::Timestamp::now().as_second() - 60;
    let own = thread_comment().time(herdr_bus::Timestamp::from_second(written).unwrap());

    let mut other = thread_comment();
    other.data["actor"] = json!("sam");
    other.data["github_id"] = json!(803);

    setup.publish(&own);
    setup.until("inbox", |rows| rows.len() == 3);
    stays_asleep_after(&setup, 2);
    setup.publish(&other);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[2]).starts_with("wait 2 fired: sam commented"),
        "{typed:?}"
    );
}

#[test]
fn a_comment_on_a_pull_request_reopened_after_its_close_reopens_the_done_task() {
    let setup = gated("reopen-after-close");
    setup.publish(&check(1, 0));
    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_millis(1100));
    let mut close = closed().time(herdr_bus::Timestamp::now());
    close.data["merged"] = json!(false);
    close.data["open"] = json!(false);
    setup.publish(&close);
    setup.until("inbox", |rows| rows.len() == 4);
    std::thread::sleep(Duration::from_millis(1100));

    let mut comment = commented();
    comment.data["open"] = json!(true);
    setup.publish(&comment);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert!(
        unmarked(&setup.typed()[2]).starts_with(
            "Feedback reopened this done task as generation 2: ana commented on github:owner/repo#7"
        ),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_done_task_whose_open_pull_request_gets_a_comment_reopens_and_resumes_its_session() {
    let setup = gated("reopen");
    setup.publish(&check(1, 0));
    setup.until("tasks", |rows| rows[0][4] == "done");
    // The comment comes after the task was done, to the second.
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&commented());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[2]).starts_with(
            "Feedback reopened this done task as generation 2: ana commented on github:owner/repo#7: One more thing. u\ngithub.pull_request.comment owner/repo#7 {"
        ),
        "{typed:?}"
    );
    let runs = setup.rows("runs");
    assert_eq!(
        runs[2][4], runs[0][4],
        "the reopened run resumes the session"
    );
    let reopened: Vec<_> = setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.task.reopened")
        .collect();
    assert_eq!(reopened.len(), 1);
    assert_eq!(reopened[0]["data"]["generation"], 2);
    assert_eq!(reopened[0]["data"]["step"], "implement");
    assert_eq!(reopened[0]["data"]["pull_request"], "github:owner/repo#7");
    assert_eq!(reopened[0]["data"]["resource"], "github:owner/repo#7");
}

/// A review in `state` by bot, written now.
fn review_in(state: &str, github_id: u64) -> Message {
    on_pull(
        "github.pull_request_review.submitted",
        json!({ "state": state, "actor": "bot", "github_id": github_id }),
    )
    .time(herdr_bus::Timestamp::now())
}

#[test]
fn an_approving_or_dismissed_review_neither_wakes_the_done_gate_nor_reopens_a_done_task() {
    let setup = gated("reopen-approved");
    setup.publish(&review_in("approved", 310));
    setup.until("inbox", |rows| rows.len() == 3);
    stays_asleep_after(&setup, 2);
    setup.publish(&check(1, 0));
    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&review_in("approved", 311));
    setup.publish(&review_in("dismissed", 312));
    setup.until("inbox", |rows| rows.len() == 6);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "done");
    assert_eq!(setup.rows("runs").len(), 2);

    setup.publish(&review_in("changes_requested", 313));
    setup.until("runs", |rows| rows.len() == 3);
}

#[test]
fn a_comment_that_names_no_pull_request_state_on_a_merged_pull_request_reopens_nothing() {
    let setup = gated("reopen-merged");
    setup.publish(&closed());
    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&commented());

    setup.until("inbox", |rows| rows.len() == 4);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "done");
    assert_eq!(setup.rows("runs").len(), 2);
}

/// Task 1 of `gated`, done at green checks with pull request 7 open, a second ago.
fn done_with_open_pull_request(name: &str) -> Setup {
    let setup = gated(name);
    setup.publish(&check(1, 0));
    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_millis(1100));
    setup
}

/// Asserts `say` on task 1 is refused with `why`, starting no run.
fn say_refused(setup: &Setup, why: &str) {
    let (runs, before) = (setup.rows("runs").len(), generation(setup));
    let said = setup.priory(&["say", "1", "Fix the empty case."]);
    assert!(!said.status.success(), "{said:?}");
    let error = String::from_utf8_lossy(&said.stderr);
    assert!(error.contains(why), "{error}");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("runs").len(), runs);
    assert_eq!(generation(setup), before);
}

#[test]
fn a_say_on_a_done_task_whose_pull_request_is_open_reopens_it_and_resumes_its_session() {
    let setup = done_with_open_pull_request("say-reopen");
    let before = branch(&setup);

    let said = setup.priory(&["say", "1", "/fix the empty case."]);

    assert!(said.status.success(), "{said:?}");
    assert_eq!(
        String::from_utf8_lossy(&said.stdout).trim(),
        "task 1 reopened at implement, generation 2"
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert!(
        typed[2].starts_with(
            "A person says: /fix the empty case.\nThis reopened your done task as generation 2: github:owner/repo#7 is still open."
        ),
        "{typed:?}"
    );
    let runs = setup.rows("runs");
    assert_eq!(runs[2][4], runs[0][4], "the run resumes the session");
    assert_eq!(generation(&setup), 2);
    assert_eq!(branch(&setup), before, "the run keeps the branch");
    assert_eq!(
        setup
            .trace()
            .iter()
            .filter(|record| record["type"] == "factory.task.reopened"
                && record["data"]["pull_request"] == "github:owner/repo#7")
            .count(),
        1
    );
}

#[test]
fn paused_holds_a_done_task_a_say_reopens_until_unpause() {
    let setup = done_with_open_pull_request("say-reopen-paused");
    person(&setup, "pause", &["budget"]);
    let runs = setup.rows("runs").len();

    let said = person(&setup, "say", &["1", "/fix the empty case."]);

    assert_eq!(said, "task 1 reopened at implement, generation 2\n");
    let paused = "waits: priory is paused: budget";
    setup.until("tasks", |rows| {
        rows[0][4] == "ready" && rows[0][7] == paused
    });
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(held_as(&setup, "1"), ["ready", paused]);
    assert_eq!(setup.rows("runs").len(), runs);
    person(&setup, "unpause", &[]);
    setup.until("runs", |rows| rows.len() == runs + 1);
}

#[test]
fn a_say_with_a_generation_checks_it_against_this_runners_task() {
    let setup = done_with_open_pull_request("say-generation");
    let key: String = rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row("SELECT key FROM tasks WHERE id = 1", [], |row| row.get(0))
        .unwrap();
    let factory = setup.dir.join("factory");
    let factory = factory.to_str().unwrap();

    let stale = setup.priory(&["say", "--generation", "2", factory, &key, "Fix it."]);
    let said = setup.priory(&["say", "--generation", "1", "1", "/fix the empty case."]);

    assert_eq!(stale.status.code(), Some(1), "{stale:?}");
    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        "priory say: task 1 is at generation 1, not 2\n"
    );
    assert!(said.status.success(), "{said:?}");
    assert_eq!(
        String::from_utf8_lossy(&said.stdout),
        "task 1 reopened at implement, generation 2\n"
    );
}

#[test]
fn a_say_on_a_done_task_whose_pull_request_merged_is_refused() {
    let setup = gated("done-gate-say-merged");
    setup.publish(&closed());
    setup.until("tasks", |rows| rows[0][4] == "done");

    say_refused(
        &setup,
        "task 1 is done and its pull request github:owner/repo#7 is merged",
    );
}

#[test]
fn a_say_on_a_done_task_is_refused_once_its_pull_request_closed_until_it_reads_open() {
    let setup = done_with_open_pull_request("say-closed");
    let mut close = closed().time(herdr_bus::Timestamp::now());
    close.data["merged"] = json!(false);
    setup.publish(&close);
    setup.until("inbox", |rows| rows.len() == 4);

    say_refused(
        &setup,
        "task 1 is done and its pull request github:owner/repo#7 is closed",
    );

    let mut green = check(2, 0);
    green.data["open"] = json!(true);
    setup.publish(&green);
    setup.until("inbox", |rows| rows.len() == 5);
    let said = setup.priory(&["say", "1", "Fix the empty case."]);
    assert!(said.status.success(), "{said:?}");
}

#[test]
fn a_say_on_a_done_task_is_refused_once_feedback_reads_its_pull_request_closed() {
    let setup = done_with_open_pull_request("say-read-closed");
    let mut late = review_in("approved", 350);
    late.data["open"] = json!(false);
    setup.publish(&late);
    setup.until("inbox", |rows| rows.len() == 4);

    say_refused(
        &setup,
        "task 1 is done and its pull request github:owner/repo#7 is closed",
    );
}

#[test]
fn a_say_on_a_done_task_whose_pull_request_another_active_task_owns_is_refused() {
    let setup = done_with_open_pull_request("say-rival");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "INSERT INTO tasks (key, workflow, step, state, band, trigger, source)
           SELECT 'cli:rival', workflow, step, 'blocked', band, trigger, source FROM tasks WHERE id = 1;
         INSERT INTO subscriptions (task, resource) VALUES (2, 'github:owner/repo#7');",
    )
    .unwrap();

    say_refused(&setup, "task 2 is already active on github:owner/repo#7");
}

/// Adds the inbox event `id` that reads pull request `number` of `repo` open.
fn read_open(setup: &Setup, id: &str, repo: &str, number: i64) {
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
               (?1, 'github.pull_request.opened', ?2 || '#' || ?3, '2026-11-17T10:00:00Z',
                json_object('repo', ?2, 'pull_request', ?3, 'open', json('true')), '[]', 'ignored')",
            rusqlite::params![id, repo, number],
        )
        .unwrap();
}

/// Runs `sql` on the state database of `setup`.
fn state_sql(setup: &Setup, sql: &str) {
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute_batch(sql)
        .unwrap();
}

#[test]
fn a_say_on_a_done_task_whose_pull_request_merged_is_refused_though_it_subscribes_to_an_open_one() {
    let setup = gated("say-merged-held");
    setup.publish(&closed());
    setup.until("tasks", |rows| rows[0][4] == "done");
    state_sql(
        &setup,
        "INSERT INTO subscriptions (task, resource) VALUES (1, 'github:owner/repo#9');",
    );
    read_open(&setup, "nine", "owner/repo", 9);

    say_refused(
        &setup,
        "task 1 is done and its pull request github:owner/repo#7 is merged",
    );
}

#[test]
fn a_say_reopens_no_done_task_through_a_spent_wait_another_repository_or_an_unread_pull_request() {
    let setup = done_with_open_pull_request("say-stale-holds");
    let mut close = closed().time(herdr_bus::Timestamp::now());
    close.data["merged"] = json!(false);
    setup.publish(&close);
    setup.until("inbox", |rows| rows.len() == 4);
    state_sql(
        &setup,
        "INSERT INTO waits (id, task, run, kind, resource, fired)
           VALUES (0, 1, 1, 'pull_request', 'github:owner/repo#9', '2026-11-17T10:00:00Z');
         INSERT INTO subscriptions (task, resource) VALUES (1, 'github:other/repo#9'),
           (1, 'github:owner/repo#10');",
    );
    read_open(&setup, "nine", "owner/repo", 9);
    read_open(&setup, "other", "other/repo", 9);

    say_refused(
        &setup,
        "task 1 is done and its pull request github:owner/repo#7 is closed",
    );
}

#[test]
fn a_say_on_a_done_task_is_refused_while_another_active_task_holds_a_pull_request_of_its_stack() {
    let setup = done_with_open_pull_request("say-stack-rival");
    state_sql(
        &setup,
        "INSERT INTO tasks (key, workflow, step, state, band, trigger, source)
           SELECT 'cli:above', workflow, step, 'blocked', band, trigger, source FROM tasks WHERE id = 1;
         INSERT INTO subscriptions (task, resource) VALUES (2, 'github:owner/repo#7'),
           (1, 'github:owner/repo#8');",
    );
    read_open(&setup, "eight", "owner/repo", 8);

    say_refused(&setup, "task 2 is already active on github:owner/repo#7");
}

#[test]
fn a_say_through_the_api_reopens_a_done_task_on_the_pull_request_it_names() {
    let setup = done_with_open_pull_request("say-names-pr");
    state_sql(
        &setup,
        "INSERT INTO subscriptions (task, resource) VALUES (1, 'github:owner/repo#9');",
    );
    read_open(&setup, "nine", "owner/repo", 9);
    let (mut server, address) = served(&setup);
    let say = |pull_request: &str| {
        post(
            &address,
            "/api/tasks/1/say",
            json!({ "text": "Fix the empty case.", "pull_request": pull_request }),
        )
    };

    let foreign = say("github:owner/repo#11");
    let said = say("github:owner/repo#9");

    server.kill().unwrap();
    server.wait().unwrap();
    assert!(
        foreign
            .1
            .to_string()
            .contains("task 1 is done and does not hold github:owner/repo#11"),
        "{foreign:?}"
    );
    assert_eq!(said.0, 200, "{said:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert!(
        typed[2].contains("generation 2: github:owner/repo#9 is still open."),
        "{typed:?}"
    );
    let reopened: Vec<_> = setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.task.reopened")
        .map(|record| record["data"]["pull_request"].clone())
        .collect();
    assert_eq!(reopened, [json!("github:owner/repo#9")]);
}

#[test]
fn a_say_on_a_task_done_at_a_step_no_agent_runs_is_refused_and_names_the_reopen_key() {
    let setup = done_with_open_pull_request("say-code-step");
    state_sql(&setup, "UPDATE tasks SET step = 'gate' WHERE id = 1;");

    say_refused(
        &setup,
        "task 1 is done and would reopen at step gate, which no agent runs: name the step it goes back to in its workflow's `reopen`",
    );
}

#[test]
fn a_say_on_a_failed_or_dropped_task_with_an_open_pull_request_is_refused() {
    let setup = done_with_open_pull_request("say-failed");
    for state in ["failed", "dropped"] {
        rusqlite::Connection::open(setup.dir.join("priory.db"))
            .unwrap()
            .execute("UPDATE tasks SET state = ?1 WHERE id = 1", [state])
            .unwrap();
        say_refused(&setup, &format!("task 1 is {state}"));
    }
}

#[test]
fn a_comment_from_someone_outside_the_repository_reopens_nothing_and_stays_in_the_inbox() {
    let setup = gated("reopen-outsider");
    setup.publish(&check(1, 0));
    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_millis(1100));
    let mut stranger = commented();
    stranger.data["association"] = json!("NONE");

    setup.publish(&stranger);

    let inbox = setup.until("inbox", |rows| rows.len() == 4);
    assert_eq!(inbox[3][1], "github.pull_request.comment");
    assert!(inbox[3].contains(&"outsider".to_owned()), "{inbox:?}");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "done");
    assert_eq!(setup.rows("runs").len(), 2);
}

fn check_runs(runs: u64) -> Message {
    on_pull("github.pull_request.check_runs", json!({ "runs": runs }))
}

#[test]
fn a_head_with_no_check_runs_at_the_result_commit_marks_the_task_done_and_starts_no_run() {
    let setup = gated("gate-no-checks");

    setup.publish(&check_runs(0));

    setup.until("tasks", |rows| rows[0][4] == "done");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("runs").len(), 2);
    assert!(setup.rows("waits").is_empty());
}

#[test]
fn a_check_run_appearing_after_none_at_the_same_head_is_judged_as_any_check() {
    let mut setup = Setup::new("gate-late-check");
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&check_runs(0));
    setup.publish(&check_runs(1));
    setup.until("inbox", |rows| rows.len() == 3);

    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.gone("priory-1");

    stays_asleep_after(&setup, 2);
    setup.publish(&check(2, 0));
    setup.until("tasks", |rows| rows[0][4] == "done");
}

#[test]
fn a_snapshot_with_runs_after_green_checks_leaves_the_checks_to_decide() {
    let mut setup = Setup::new("gate-upgrade");
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&check(1, 0));
    setup.publish(&check_runs(1));
    setup.until("inbox", |rows| rows.len() == 3);

    setup.publish(&reviewed());

    setup.until("tasks", |rows| rows[0][4] == "done");
}
