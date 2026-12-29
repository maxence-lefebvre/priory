//! `priory hold` on a running task (docs/daemon/runs.md#holds).

use super::preempt::{SAME_AGENT, SHIP, URGENT_TYPE, on};
use super::*;

const HELD: &str = "held: room for task 2, until a person releases it";
/// How a marked task's reason ends while its idle run at an irreversible step shows no command.
const WAITS_FOR_RESULT: &str =
    "Priory cannot tell whether its agent's work still runs, so the hold waits for its result";
const MARK: &str = "holds after this turn: room for task 2, until a person releases it";

/// Starts task 1 and keeps it inside its first turn.
fn mid_turn(setup: &mut Setup, request: Message) {
    setup.hold("hold-stop");
    setup.publish(&request);
    setup.go();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 1);
}

fn hold(setup: &Setup, flags: &[&str]) -> String {
    let args = [&["1", "--reason", "room for task 2"], flags].concat();
    person(setup, "hold", &args)
}

fn refused(setup: &Setup, flags: &[&str]) -> String {
    let args = [&["hold", "1", "--reason", "room for task 2"], flags].concat();
    let output = setup.priory(&args);
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

fn until_state(setup: &Setup, state: &str) {
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == state)
    });
}

/// Task 1's `held` rows on the desk: what each says.
fn on_desk(setup: &Setup) -> Vec<String> {
    let desk = setup.rows("desk");
    let held = desk.iter().filter(|row| row[1] == "held");
    held.map(|row| row[5].clone()).collect()
}

/// Releases task 1 and asserts that its next run resumes the first one's session in a worktree
/// that still has `draft.txt`, with a prompt starting with `first`.
fn resumes(setup: &Setup, first: &str) {
    assert_eq!(person(setup, "release", &["1"]), "task 1 is ready\n");
    let runs = setup.until("runs", |rows| rows.len() == 2);
    assert_eq!(
        [&runs[0][7], &runs[1][4]],
        ["held", &runs[0][4]],
        "{runs:?}"
    );
    setup.until("runs", |_| has(&launched(setup), ["--resume", &runs[0][4]]));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(typed[1].starts_with(first), "{typed:?}");
    let draft = setup.dir.join("home/worktrees/owner/repo/1/draft.txt");
    assert_eq!(fs::read_to_string(draft).unwrap(), "uncommitted\n");
}

fn draft(setup: &Setup) {
    let worktree = setup.dir.join("home/worktrees/owner/repo/1");
    fs::write(worktree.join("draft.txt"), "uncommitted\n").unwrap();
}

#[test]
fn a_running_task_is_held_at_its_turn_end_and_resumes_its_session() {
    let mut setup = Setup::new("hold-after-turn");
    mid_turn(&mut setup, requested(42));
    draft(&setup);

    assert_eq!(hold(&setup, &[]), format!("task 1 {MARK}\n"));

    assert_eq!(held_as(&setup, "1"), ["running", MARK]);
    assert_eq!(on_desk(&setup), ["holds after this turn: room for task 2"]);
    std::thread::sleep(Duration::from_millis(2100));
    assert_eq!(held_as(&setup, "1")[0], "running");
    // The mark is stored, so it outlives the daemon.
    setup.crash();
    setup.go();
    setup.release("hold-stop");
    until_state(&setup, "held");
    assert_eq!(held_as(&setup, "1")[1], HELD);
    assert_eq!(on_desk(&setup), [HELD]);
    setup.gone("priory-1");
    resumes(
        &setup,
        "A person held this task at the end of your turn: room for task 2, until a person releases it. The hold is released.\nYour session and worktree are as you left them. Continue.\n",
    );
}

#[test]
fn hold_now_interrupts_the_turn_and_the_task_resumes_its_session() {
    let mut setup = Setup::new("hold-now");
    mid_turn(&mut setup, requested(42));
    draft(&setup);

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));

    setup.gone("priory-1");
    assert_eq!(held_as(&setup, "1"), ["held", HELD]);
    setup.release("hold-stop");
    resumes(
        &setup,
        "A person interrupted your last turn to hold this task: room for task 2, until a person releases it. The hold is released. Your last call may not have finished.\nYour session and worktree are as you left them. Check the worktree, then continue.\n",
    );
}

#[test]
fn hold_now_on_a_marked_task_replaces_the_mark() {
    let mut setup = Setup::new("hold-mark-now");
    mid_turn(&mut setup, requested(42));
    hold(&setup, &["--until", "2000-01-01T00:00:00Z"]);

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));

    assert_eq!(on_desk(&setup), [HELD]);
}

#[test]
fn hold_now_holds_a_task_that_waits_in_the_queue() {
    let setup = queued_without_room("hold-now-queued");

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));
}

#[test]
fn a_hold_whose_condition_is_met_by_the_turn_end_lets_the_task_go_on() {
    let mut setup = Setup::new("hold-after-met");
    mid_turn(&mut setup, requested(42));
    hold(&setup, &["--until", "2000-01-01T00:00:00Z"]);

    setup.release("hold-stop");

    // The hold is met at the turn end, before it would stop the run.
    setup.until("runs", |_| {
        setup.sql("SELECT idle FROM runs WHERE id = 1") == Some("1".to_owned())
    });
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(held_as(&setup, "1"), ["running", "-"]);
    let runs = setup.rows("runs");
    assert_eq!((runs.len(), runs[0][7].as_str()), (1, "-"), "{runs:?}");
}

#[test]
fn a_result_into_a_step_of_the_same_agent_is_held_before_that_step() {
    let mut setup = Setup::new("hold-carry");
    setup.workflow("two", SAME_AGENT);
    setup.calls(&[result("passed")]);
    mid_turn(&mut setup, on("two", requested(42)));
    hold(&setup, &[]);

    setup.release("hold-stop");

    until_state(&setup, "held");
    assert_eq!(setup.rows("tasks")[0][3], "check");
    assert_eq!(setup.rows("runs").len(), 1);
    let prompts = setup.prompts("1");
    assert!(
        prompts.last().unwrap().contains("Check the change."),
        "{prompts:?}"
    );
}

#[test]
fn a_marked_task_that_asks_sleeps_and_is_held_once_it_is_answered() {
    let mut setup = Setup::new("hold-ask");
    setup.calls(&[ask()]);
    mid_turn(&mut setup, requested(42));
    hold(&setup, &[]);

    setup.release("hold-stop");

    until_state(&setup, "asleep");
    assert_eq!(on_desk(&setup), ["holds once it is ready: room for task 2"]);
    person(&setup, "answer", &["1", "sqlite", "--revision", "1"]);
    until_state(&setup, "held");
    assert_eq!(setup.rows("runs").len(), 1);
    assert_eq!(person(&setup, "release", &["1"]), "task 1 is ready\n");
    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn release_withdraws_the_mark_of_a_running_task() {
    let mut setup = Setup::new("hold-withdraw");
    mid_turn(&mut setup, requested(42));
    hold(&setup, &[]);

    assert_eq!(
        person(&setup, "release", &["1"]),
        "task 1 is no longer to be held\n"
    );

    assert_eq!(held_as(&setup, "1"), ["running", "-"]);
    assert!(on_desk(&setup).is_empty());
    setup.release("hold-stop");
    setup.until("outbox", |rows| rows.len() == 2);
    assert_eq!(setup.rows("runs")[0][7], "-");
}

#[test]
fn a_cancelled_marked_task_leaves_no_hold() {
    let mut setup = Setup::new("hold-cancel");
    mid_turn(&mut setup, requested(42));
    hold(&setup, &[]);

    person(&setup, "cancel", &["1"]);

    assert_eq!(held_as(&setup, "1")[0], "dropped");
    assert!(on_desk(&setup).is_empty());
}

#[test]
fn a_marked_task_that_ends_leaves_no_hold() {
    let mut setup = Setup::new("hold-ended");
    setup.calls(&[result("passed")]);
    mid_turn(&mut setup, requested(42));
    hold(&setup, &[]);

    setup.release("hold-stop");

    until_state(&setup, "done");
    setup.until("tasks", |_| {
        setup.sql("SELECT released_as FROM holds") == Some("its task ended".to_owned())
    });
}

#[test]
fn an_irreversible_step_refuses_hold_now_and_is_not_stopped_at_its_turn_end() {
    let mut setup = Setup::new("hold-irreversible");
    setup.workflow("ship", SHIP);
    mid_turn(&mut setup, on("ship", requested(42)));

    assert_eq!(
        refused(&setup, &["--now"]),
        "priory hold: task 1 is at irreversible step ship: leave out --now to hold it after its turn\n"
    );
    assert_eq!(held_as(&setup, "1"), ["running", "-"]);
    hold(&setup, &[]);
    setup.release("hold-stop");
    // Its turn ended with no tool, so it goes on with a nudge.
    setup.until("outbox", |rows| rows.len() == 2);
    assert_eq!(setup.rows("runs")[0][7], "-");
}

#[test]
fn an_irreversible_step_idle_after_a_typed_turn_keeps_its_run_until_its_result() {
    let mut setup = Setup::new("hold-irreversible-idle");
    setup.workflow("ship", SHIP);
    mid_turn(&mut setup, on("ship", requested(42)));
    typed(&setup);
    hold(&setup, &[]);

    // The agent shows no command, as a subagent between two commands shows none.
    setup.release("hold-stop");

    setup.until("tasks", |_| {
        held_as(&setup, "1")[1].ends_with(WAITS_FOR_RESULT)
    });
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(held_as(&setup, "1")[0], "running");
    assert_eq!(setup.rows("runs")[0][7], "-");
}

#[test]
fn a_shared_session_refuses_hold_now() {
    let mut setup = shared("hold-shared");
    mid_turn(&mut setup, requested(42));

    assert_eq!(
        refused(&setup, &["--now"]),
        "priory hold: task 1 runs in a shared session: leave out --now to hold it after its turn\n"
    );
}

#[test]
fn a_held_keyboard_keeps_the_run_until_it_is_let_go() {
    let mut setup = Setup::new("hold-keyboard");
    fs::write(setup.dir.join("factory/factory.toml"), URGENT_TYPE).unwrap();
    mid_turn(&mut setup, requested(42));
    setup.hold_keyboard("1");
    assert!(refused(&setup, &["--now"]).contains("keyboard is held"));
    hold(&setup, &[]);

    setup.release("hold-stop");
    setup.until("runs", |_| {
        setup.sql("SELECT idle FROM runs WHERE id = 1") == Some("1".to_owned())
    });
    std::thread::sleep(Duration::from_millis(2100));
    assert_eq!(held_as(&setup, "1")[0], "running");

    // The run is idle, so the tick holds it.
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute("UPDATE keyboard_grants SET ended = 'now'", [])
        .unwrap();
    until_state(&setup, "held");
    assert_eq!(setup.rows("runs")[0][7], "held");
}

#[test]
fn an_asleep_task_cannot_be_held() {
    let mut setup = Setup::new("hold-asleep");
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.go();
    until_state(&setup, "asleep");

    assert_eq!(
        refused(&setup, &[]),
        "priory hold: task 1 is asleep: only a queued, ready or running task can be held\n"
    );
}

#[test]
fn hold_now_keeps_a_result_the_turn_already_sent() {
    let mut setup = Setup::new("hold-now-result");
    setup.workflow("two", SAME_AGENT);
    setup.calls(&[result("passed")]);
    mid_turn(&mut setup, on("two", requested(42)));
    setup.written("fake/tools.log");
    setup.until("runs", |_| {
        setup.sql("SELECT count(*) FROM results") == Some("1".to_owned())
    });

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));

    assert_eq!(setup.rows("tasks")[0][3], "check");
    let prompts = setup.prompts("1");
    assert!(
        prompts.last().unwrap().contains("Check the change."),
        "{prompts:?}"
    );
}

#[test]
fn hold_now_with_an_unconfirmed_prompt_leaves_it_on_the_desk_and_the_task_resumes() {
    let mut setup = Setup::new("hold-now-unconfirmed");
    fs::write(setup.dir.join("fake/trailer"), " Wait for approval.").unwrap();
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.go();
    setup.written("fake/submitted");
    draft(&setup);

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));

    assert_eq!(unconfirmed_on_desk(&setup).len(), 1);
    setup.gone("priory-1");
    fs::remove_file(setup.dir.join("fake/trailer")).unwrap();
    setup.release("hold-stop");
    assert_eq!(person(&setup, "release", &["1"]), "task 1 is ready\n");
    let runs = setup.until("runs", |rows| rows.len() == 2);
    assert_eq!(runs[0][4], runs[1][4], "{runs:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    assert!(setup.typed()[1].starts_with("A person interrupted your last turn"));
}

/// Task 1's `prompt` rows on the desk: the text of each prompt typed but not confirmed.
fn unconfirmed_on_desk(setup: &Setup) -> Vec<String> {
    let desk = setup.rows("desk");
    let prompts = desk.iter().filter(|row| row[1] == "prompt");
    prompts.map(|row| row[5].clone()).collect()
}

#[test]
fn hold_now_with_an_unconfirmed_entry_prompt_leaves_it_on_the_desk() {
    let mut setup = Setup::new("hold-now-entry");
    setup.workflow("two", SAME_AGENT);
    setup.calls(&[result("passed")]);
    mid_turn(&mut setup, on("two", requested(42)));
    setup.hold("hold-submit");
    setup.release("hold-stop");
    setup.until("outbox", |rows| with(rows, 3, "attempted") == 1);

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));

    let prompts = unconfirmed_on_desk(&setup);
    assert!(
        matches!(&prompts[..], [prompt] if prompt.contains("Check the change.")),
        "{prompts:?}"
    );
}

#[test]
fn hold_now_on_a_resumed_codex_run_leaves_its_launch_prompt_on_the_desk() {
    let mut setup = Setup::new("hold-now-codex-resumed");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.go();
    until_state(&setup, "asleep");
    setup.hold("hold-submit");
    person(&setup, "answer", &["1", "sqlite", "--revision", "1"]);
    setup.until("runs", |_| {
        setup.sql("SELECT count(*) FROM runs WHERE ready AND ended IS NULL") == Some("1".to_owned())
    });

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));

    let prompts = unconfirmed_on_desk(&setup);
    assert!(
        matches!(&prompts[..], [prompt] if prompt.contains("sqlite")),
        "{prompts:?}"
    );
    setup.gone("priory-1");
    setup.hold("hold-stop");
    setup.release("hold-submit");
    person(&setup, "release", &["1"]);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 2);
    let typed = setup.typed();
    assert!(!typed[1].contains("sqlite"), "{typed:?}");
}

#[test]
fn hold_now_during_a_compaction_names_no_interrupted_turn() {
    let mut setup = Setup::new("hold-now-compact");
    setup.calls(&[compact("the plan")]);
    mid_turn(&mut setup, requested(42));
    setup.hold("hold-submit");
    setup.release("hold-stop");
    setup.until("outbox", |rows| with(rows, 3, "attempted") == 1);

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));

    let prompts = setup.prompts("1");
    assert!(
        prompts
            .iter()
            .any(|prompt| prompt.starts_with("A person held this task at the end of your turn")),
        "{prompts:?}"
    );
}

#[test]
fn hold_now_before_the_session_starts_keeps_the_step_prompt() {
    let mut setup = Setup::new("hold-now-unready");
    fs::write(setup.dir.join("fake/silent"), "Starting").unwrap();
    setup.publish(&requested(42));
    setup.go();
    setup.until("runs", |rows| rows.len() == 1);

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));

    setup.gone("priory-1");
    fs::remove_file(setup.dir.join("fake/silent")).unwrap();
    person(&setup, "release", &["1"]);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let typed = setup.typed();
    assert!(typed[0].contains("Implement the issue."), "{typed:?}");
}

#[test]
fn hold_now_before_a_budgeted_steps_first_tokens_holds_it() {
    let mut setup = Setup::with_workflow("hold-now-budget", &budgeted("5.00"));
    fs::write(setup.dir.join("factory/prices.toml"), DEAR).unwrap();
    fs::write(setup.dir.join("fake/silent"), "Starting").unwrap();
    setup.publish(&requested(42));
    setup.go();
    setup.until("runs", |rows| rows.len() == 1);

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));
}

/// Lets a person's hold on every keyboard go.
fn let_keyboards_go(setup: &Setup) {
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute("UPDATE keyboard_grants SET ended = 'now'", [])
        .unwrap();
}

/// Releases task 1 and asserts that its next run starts a session of its own with the step's
/// prompt, and reads of no interrupted turn.
fn starts_afresh(setup: &Setup) {
    person(setup, "release", &["1"]);
    let runs = setup.until("runs", |rows| rows.len() == 2);
    assert_ne!(runs[0][4], runs[1][4], "{runs:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 1);
    let typed = setup.typed();
    assert_eq!(typed.len(), 1, "{typed:?}");
    assert!(
        typed[0].starts_with("A person held this task before your turn started: room for task 2"),
        "{typed:?}"
    );
    assert!(typed[0].contains("Implement the issue."), "{typed:?}");
    assert_eq!(
        typed[0].matches("End this step by calling").count(),
        1,
        "{typed:?}"
    );
    assert_eq!(setup.rows("outbox").len(), 1);
}

#[test]
fn hold_now_before_a_codex_session_starts_keeps_the_step_prompt() {
    let mut setup = Setup::new("hold-now-codex");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    fs::write(setup.dir.join("fake/silent"), "Starting").unwrap();
    setup.publish(&requested(42));
    setup.go();
    // Its first prompt is a launch argument, so it is attempted before any hook.
    setup.until("outbox", |rows| with(rows, 3, "attempted") == 1);

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));

    setup.gone("priory-1");
    fs::remove_file(setup.dir.join("fake/silent")).unwrap();
    setup.hold("hold-stop");
    starts_afresh(&setup);
}

#[test]
fn hold_now_between_a_codex_session_start_and_its_prompt_keeps_the_step_prompt() {
    let mut setup = Setup::new("hold-now-codex-started");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.hold("hold-submit");
    setup.publish(&requested(42));
    setup.go();
    setup.until("runs", |_| {
        setup.sql("SELECT count(*) FROM runs WHERE ready") == Some("1".to_owned())
    });

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));

    setup.gone("priory-1");
    setup.hold("hold-stop");
    setup.release("hold-submit");
    starts_afresh(&setup);
}

#[test]
fn hold_now_before_the_first_prompt_is_submitted_does_not_resume_the_session() {
    let mut setup = Setup::new("hold-now-unprompted");
    setup.hold("hold-submit");
    setup.publish(&requested(42));
    setup.go();
    setup.written("fake/pending");

    assert_eq!(hold(&setup, &["--now"]), format!("task 1 {HELD}\n"));

    setup.gone("priory-1");
    setup.hold("hold-stop");
    setup.release("hold-submit");
    starts_afresh(&setup);
    let args = launched(&setup);
    assert!(!args.contains(&"--resume".to_owned()), "{args:?}");
}

#[test]
fn a_hold_before_the_first_prompt_waits_for_that_prompts_turn() {
    let mut setup = Setup::new("hold-unprompted");
    fs::write(setup.dir.join("factory/factory.toml"), URGENT_TYPE).unwrap();
    setup.hold("hold-stop");
    setup.go();
    // A grant from the run's first moment keeps it without a prompt until the mark is there.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER typing AFTER INSERT ON runs WHEN NEW.id = 1 BEGIN
           INSERT INTO keyboard_grants (run, hash, label, started, ends)
           VALUES (NEW.id, 'typing', 'person', 'now', '9999-12-31T00:00:00Z'); END",
    )
    .unwrap();
    setup.publish(&requested(42));
    setup.until("runs", |_| {
        setup.sql("SELECT count(*) FROM runs WHERE idle AND ready") == Some("1".to_owned())
    });
    hold(&setup, &[]);
    let_keyboards_go(&setup);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 1);
    assert_eq!(held_as(&setup, "1")[0], "running");
    draft(&setup);
    setup.release("hold-stop");
    until_state(&setup, "held");
    resumes(
        &setup,
        "A person held this task at the end of your turn: room for task 2",
    );
}

#[test]
fn a_raised_cap_leaves_a_marked_task_held_with_its_hold_s_reason() {
    let mut setup = Setup::new("hold-cap");
    cap(&setup);
    mid_turn(&mut setup, requested(42));
    setup.hold_keyboard("1");
    hold(&setup, &[]);
    held_at_cap(&mut setup);

    person(&setup, "answer", &["1", "raise", "--revision", "1"]);

    assert_eq!(held_as(&setup, "1"), ["held", HELD]);
    assert_eq!(on_desk(&setup), [HELD]);
    person(&setup, "release", &["1"]);
    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn hold_now_while_a_gate_grades_says_the_process_goes_on() {
    let go = Path::new(env!("CARGO_TARGET_TMPDIR")).join("rt/hold-now-gate-go");
    let _ = fs::remove_file(&go);
    let script = format!(
        "#!/bin/sh\nwhile [ ! -e {} ]; do sleep 0.1; done\n",
        go.display()
    );
    let (setup, _) = gated_step("hold-now-gate", &script, 1);
    setup.until("runs", |_| {
        setup.sql("SELECT count(*) FROM gates WHERE stopped") == Some("1".to_owned())
    });

    assert_eq!(
        hold(&setup, &["--now"]),
        format!("task 1 {MARK}; its process goes on until the gate's verdict\n")
    );
    // As while the turn runs on after its result.
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute("UPDATE gates SET stopped = 0", [])
        .unwrap();
    assert_eq!(
        hold(&setup, &["--now"]),
        format!(
            "task 1 {MARK}; its turn still runs, and its process goes on until the turn's end and the gate's verdict\n"
        )
    );
    assert_eq!(setup.rows("runs")[0][7], "-");
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute("UPDATE gates SET stopped = 1", [])
        .unwrap();

    fs::write(&go, "").unwrap();
    until_state(&setup, "done");
}

/// Two model steps of the implementer with a command between them, which ends once
/// `home/worktrees/owner/repo/go` exists.
const COMMAND: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "measure", failed = "stop" }

[[steps]]
id = "measure"
decides = "code"
action = "run"
run = "while [ ! -e ../go ]; do sleep 0.1; done"
effect = "reversible"
next = { ok = "check", failed = "stop" }

[[steps]]
id = "check"
decides = "model"
agent = "implementer"
prompt = "Check the change."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

const ONCE_READY: &str = "holds once it is ready: room for task 2, until a person releases it";

/// Marks task 1 with `flags`, then holds it at its spend cap: `before` happens in between.
fn capped_while_marked(setup: &mut Setup, flags: &[&str], before: &Message) {
    setup.hold_keyboard("1");
    hold(setup, flags);
    setup.publish(before);
    setup.until("runs", |_| {
        setup.sql(&format!(
            "SELECT count(*) FROM inbox WHERE id = '{}'",
            before.id
        )) == Some("1".to_owned())
    });
    held_at_cap(setup);
}

/// Ends task 1's turn while a person holds its keyboard, then lets its spend cap hold it.
fn held_at_cap(setup: &mut Setup) {
    setup.release("hold-stop");
    // A daemon killed before it acknowledges the `Stop` gets it again, and would hold the run on it.
    setup.written("fake/stops.log");
    // The cap's check comes before the hold's on a tick, so a whole tick must see the grant end.
    setup.crash();
    let_keyboards_go(setup);
    setup.go();
    until_state(setup, "held");
    let held = held_as(setup, "1");
    assert!(held[1].starts_with("held: spent $"), "{held:?}");
}

fn cap(setup: &Setup) {
    setup.caps(&format!(
        "[caps]\ntask = 50.0\n\n{}",
        URGENT_TYPE.split_once("\n\n").unwrap().1
    ));
}

#[test]
fn a_merge_seen_while_a_capped_task_was_marked_releases_it_once_the_cap_is_raised() {
    let mut setup = Setup::new("hold-cap-merge");
    cap(&setup);
    mid_turn(&mut setup, requested(42));
    capped_while_marked(&mut setup, &["--merge", "7"], &closed_7(true, 400));

    person(&setup, "answer", &["1", "raise", "--revision", "1"]);

    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn a_task_left_held_before_its_met_merge_was_judged_is_released_once_the_cap_is_raised() {
    let mut setup = Setup::new("hold-cap-merge-left");
    cap(&setup);
    mid_turn(&mut setup, requested(42));
    capped_while_marked(&mut setup, &["--merge", "7"], &closed_7(true, 400));
    // As a daemon that judged nothing at the cap stored it.
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute("UPDATE holds SET met = NULL, met_as = NULL", [])
        .unwrap();

    person(&setup, "answer", &["1", "raise", "--revision", "1"]);

    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn blockers_gone_while_a_capped_task_was_marked_release_it_once_the_cap_is_raised() {
    let mut setup = Setup::new("hold-cap-blockers");
    cap(&setup);
    let source = linear_7("linear.issue.blockers", &["ENG-4"]);
    let mut request = requested(42);
    request.data["key"] = json!("linear:ENG-7");
    request.data["source"] = json!(source.id.to_string());
    setup.publish(&source);
    mid_turn(&mut setup, request);
    let unblocked = linear_7("linear.issue.blockers", &[]);
    capped_while_marked(&mut setup, &["--blockers"], &unblocked);

    person(&setup, "answer", &["1", "raise", "--revision", "1"]);

    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn hold_now_after_an_ask_says_the_hold_still_applies_and_the_task_keeps_its_reason() {
    let mut setup = Setup::new("hold-now-ask");
    setup.calls(&[ask()]);
    mid_turn(&mut setup, requested(42));
    setup.until("asks", |rows| rows.len() == 1);

    assert_eq!(
        hold(&setup, &["--now"]),
        "task 1 is asleep; the hold still applies\n"
    );

    assert_eq!(held_as(&setup, "1"), ["asleep", ONCE_READY]);
    person(&setup, "answer", &["1", "sqlite", "--revision", "1"]);
    until_state(&setup, "held");
}

#[test]
fn hold_now_after_the_last_result_says_the_hold_no_longer_applies() {
    let mut setup = Setup::new("hold-now-done");
    setup.calls(&[result("passed")]);
    mid_turn(&mut setup, requested(42));
    setup.until("runs", |_| {
        setup.sql("SELECT count(*) FROM results") == Some("1".to_owned())
    });

    assert_eq!(
        hold(&setup, &["--now"]),
        "task 1 is done; the hold no longer applies\n"
    );
}

#[test]
fn a_marked_task_carried_into_its_next_step_keeps_its_reason() {
    let mut setup = Setup::new("hold-carry-reason");
    fs::write(setup.dir.join("factory/factory.toml"), URGENT_TYPE).unwrap();
    setup.workflow("two", SAME_AGENT);
    setup.calls(&[result("passed")]);
    mid_turn(&mut setup, on("two", requested(42)));
    setup.hold_keyboard("1");
    hold(&setup, &[]);

    setup.release("hold-stop");

    setup.until("tasks", |rows| rows[0][3] == "check");
    assert_eq!(held_as(&setup, "1"), ["running", MARK]);
    person(&setup, "release", &["1"]);
    assert_eq!(held_as(&setup, "1"), ["running", "-"]);
}

#[test]
fn a_task_running_a_steps_command_is_held_before_its_next_step() {
    let mut setup = Setup::new("hold-command");
    setup.workflow("command", COMMAND);
    setup.calls(&[result("passed")]);
    setup.publish(&on("command", requested(42)));
    setup.go();
    setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|row| row[3] == "measure" && row[4] == "running")
    });

    assert_eq!(
        refused(&setup, &["--now"]),
        "priory hold: task 1 has no live run to interrupt: leave out --now to hold it once its command ends\n"
    );
    assert_eq!(hold(&setup, &[]), format!("task 1 {ONCE_READY}\n"));

    assert_eq!(held_as(&setup, "1"), ["running", ONCE_READY]);
    assert_eq!(on_desk(&setup), ["holds once it is ready: room for task 2"]);
    person(&setup, "release", &["1"]);
    assert_eq!(held_as(&setup, "1"), ["running", "-"]);
    hold(&setup, &[]);
    fs::write(setup.dir.join("home/worktrees/owner/repo/go"), "").unwrap();
    until_state(&setup, "held");
    assert_eq!(setup.rows("tasks")[0][3], "check");
    assert_eq!(held_as(&setup, "1")[1], HELD);
    assert_eq!(setup.rows("runs").len(), 1);
}

/// Marks the run's turns as typed by a person, whose silent turn gets no nudge.
fn typed(setup: &Setup) {
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute("UPDATE runs SET nudgeable = 0", [])
        .unwrap();
}

#[test]
fn an_irreversible_step_idle_with_a_build_running_keeps_its_run_and_says_why() {
    let mut setup = Setup::new("hold-irreversible-build");
    setup.workflow("ship", SHIP);
    mid_turn(&mut setup, on("ship", requested(42)));
    typed(&setup);
    let session = setup.rows("runs")[0][4].clone();
    setup.hold("hold-a");
    let mut gated = setup.command(env!("CARGO_BIN_EXE_priory"));
    gated
        .args([
            "memory",
            "acquire",
            "--gb",
            "1",
            "--",
            "sh",
            "-c",
            &held("a"),
        ])
        .current_dir(setup.dir.join("fake"));
    let pane = setup.in_pane(&session, &gated);
    setup.until("memory", |rows| {
        rows.first().is_some_and(|row| row[2] == "held")
    });
    hold(&setup, &[]);

    // The turn ends with the build still running.
    setup.release("hold-stop");
    setup.until("tasks", |_| {
        held_as(&setup, "1")[1].ends_with(
            "its agent's command still holds a memory grant, so the hold waits for its result",
        )
    });
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(held_as(&setup, "1")[0], "running");
    assert_eq!(setup.rows("runs")[0][7], "-");

    setup.release("hold-a");
    assert!(pane.output().status.success());
    setup.until("tasks", |_| {
        held_as(&setup, "1")[1].ends_with(WAITS_FOR_RESULT)
    });
    assert_eq!(setup.rows("runs")[0][7], "-");
}

#[test]
fn a_timed_hold_that_passed_during_the_turn_stops_nothing() {
    let mut setup = Setup::new("hold-until-passed");
    setup.workflow("ship", SHIP);
    mid_turn(&mut setup, on("ship", requested(42)));
    typed(&setup);
    let until = (jiff::Timestamp::now() + jiff::SignedDuration::from_secs(2)).to_string();
    hold(&setup, &["--until", &until]);
    std::thread::sleep(Duration::from_secs(3));

    setup.release("hold-stop");
    setup.until("runs", |_| {
        setup.sql("SELECT idle FROM runs WHERE id = 1") == Some("1".to_owned())
    });
    std::thread::sleep(Duration::from_secs(3));

    assert_eq!(held_as(&setup, "1"), ["running", "-"]);
    assert_eq!(setup.rows("runs")[0][7], "-");
}
