use super::*;

const CONTINUED: &str = "Priory compacted this conversation, as you asked. You are on task 1, at step implement. Carry on with the step.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: failed, passed.\n";

#[test]
fn the_compact_tool_types_compact_once_idle_then_a_continuation_after_the_compaction() {
    let mut setup = Setup::new("compact-tool");
    setup.calls(&[compact("the failing test")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert_eq!(typed[1], "/compact the failing test\n", "{typed:?}");
    assert_eq!(typed[2], CONTINUED, "{typed:?}");
    assert_eq!(
        typed
            .iter()
            .filter(|prompt| prompt.starts_with("/compact"))
            .count(),
        1,
        "{typed:?}"
    );
}

#[test]
fn a_second_compact_before_the_first_is_typed_is_refused() {
    let mut setup = Setup::new("compact-twice");
    setup.calls(&[compact("the plan")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");
    let session = setup.rows("runs")[0][4].clone();

    // The same turn asks again before its Stop, so the first is still queued.
    let replies = setup.mcp(
        &session,
        &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": compact("again")})],
    );

    let (text, error) = reply(&replies[0]);
    assert!(error, "{text}");
    assert_eq!(
        text,
        "a compact is already queued for this run; end your turn"
    );
    assert_eq!(setup.typed().len(), 1, "nothing is typed into a busy turn");
    setup.release("hold-stop");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert_eq!(typed[1], "/compact the plan\n", "{typed:?}");
    assert_eq!(
        typed
            .iter()
            .filter(|prompt| prompt.starts_with("/compact"))
            .count(),
        1,
        "{typed:?}"
    );
}

#[test]
fn a_result_after_a_compact_in_the_same_turn_is_refused_so_the_compact_reaches_its_own_conversation()
 {
    let mut setup = Setup::with_workflow("compact-result", STEPS);
    setup.calls(&[compact("the plan")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");
    let session = setup.rows("runs")[0][4].clone();

    let replies = setup.mcp(
        &session,
        &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": result("ready")})],
    );

    let (text, error) = reply(&replies[0]);
    assert!(error, "{text}");
    assert_eq!(
        text,
        "a compact is queued for this run; end your turn and call result after the compaction"
    );
}

#[test]
fn a_queued_answer_and_its_nudge_are_typed_before_the_compact_asked_ahead_of_them() {
    let mut setup = Setup::with_workflow("compact-answer", STEPS);
    setup.calls(&[compact("the plan")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");
    let session = setup.rows("runs")[0][4].clone();
    setup.mcp(
        &session,
        &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": ask()})],
    );
    setup.release("hold-stop");
    setup.until("tasks", |rows| rows[0][4] == "asleep");

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 5);
    let typed = setup.typed();
    assert!(
        typed[1].starts_with("Answer to ask 1 (revision 1): sqlite\n"),
        "{typed:?}"
    );
    assert!(typed[2].starts_with("Your last turn ended"), "{typed:?}");
    assert_eq!(typed[3], "/compact the plan\n", "{typed:?}");
    assert!(
        typed[4].starts_with(
            "Priory compacted this conversation, as you asked. You are on task 1, at step plan."
        ),
        "{typed:?}"
    );
}

#[test]
fn a_codex_run_gets_a_bare_compact_and_its_post_compact_hook_brings_the_continuation() {
    let mut setup = Setup::new("compact-codex");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.calls(&[compact("the failing test")]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert_eq!(typed[1], "/compact\n", "{typed:?}");
    assert_eq!(typed[2], CONTINUED, "{typed:?}");
}

#[test]
fn a_session_past_compact_at_gets_one_compaction_once_idle_then_the_continuation() {
    let mut setup = Setup::new("auto-compact");
    setup.compact_at(5000, &[6000]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert!(
        typed[1].starts_with("/compact Keep what task "),
        "{typed:?}"
    );
    assert!(
        typed[2].starts_with(CONTINUED.lines().next().unwrap()),
        "{typed:?}"
    );
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.compactions(), 1, "{:?}", setup.typed());
}

#[test]
fn an_agent_without_compact_at_is_never_compacted_though_another_agent_sets_it() {
    let mut setup = Setup::new("auto-compact-unset");
    let reviewer = REVIEWER.replace("+++\nYou", "compactAt = 5000\n+++\nYou");
    fs::write(setup.dir.join("factory/agents/reviewer/agent.md"), reviewer).unwrap();
    setup.contexts(&[900_000, 900_000]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.typed().len(), 2, "{:?}", setup.typed());
    assert_eq!(setup.compactions(), 0);
}

#[test]
fn a_turn_past_compact_at_that_asks_is_compacted_before_the_task_sleeps() {
    let mut setup = Setup::with_workflow("auto-compact-ask", STEPS);
    setup.compact_at(5000, &[6000]);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let typed = setup.typed();
    assert!(
        typed[1].starts_with("/compact Keep what task "),
        "{typed:?}"
    );
    assert!(
        typed[2].starts_with(
            "Priory compacted this conversation, as you asked. You are on task 1, at step plan."
        ),
        "{typed:?}"
    );
    assert_eq!(typed.len(), 3, "{typed:?}");
}

#[test]
fn a_new_run_of_the_session_does_not_compact_again_while_the_context_stays_over() {
    let mut setup = Setup::with_workflow("auto-compact-wake", STEPS);
    setup.compact_at(5000, &[6000, 7000, 7000]);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 4);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("runs").len(), 2);
    assert_eq!(setup.compactions(), 1, "{:?}", setup.typed());
}

#[test]
fn a_result_carried_into_the_next_step_compacts_there() {
    let mut setup = Setup::with_workflow("auto-compact-result", STEPS);
    setup.compact_at(5000, &[6000, 6000]);
    setup.calls(&[result("ready")]);
    setup.publish(&requested(42));

    setup.start();

    // The carried pane compacts before the next step's prompt, which the continuation carries.
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert_eq!(setup.compactions(), 1, "{typed:?}");
    assert!(
        typed.iter().any(|prompt| prompt.starts_with(
            "Priory compacted this conversation, as you asked. You are on task 1, at step implement."
        )),
        "{typed:?}"
    );
}

#[test]
fn a_compact_tool_call_after_an_automatic_compaction_still_follows_the_answer() {
    let mut setup = Setup::with_workflow("auto-compact-then-tool", STEPS);
    setup.compact_at(5000, &[6000, 7000]);
    // The continuation after the automatic compaction asks for another compact, then asks.
    setup.calls(&[serde_json::Value::Null, json!([compact("the plan"), ask()])]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    assert_eq!(setup.compactions(), 1, "{:?}", setup.typed());
}

#[test]
fn a_turn_past_compact_at_is_not_compacted_until_it_ends() {
    let mut setup = Setup::new("auto-compact-busy");
    setup.compact_at(5000, &[6000]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");

    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.typed().len(), 1, "{:?}", setup.typed());

    setup.release("hold-stop");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert_eq!(setup.compactions(), 1, "{:?}", setup.typed());
}

#[test]
fn a_codex_session_past_compact_at_gets_one_compaction_once_idle_then_the_continuation() {
    let mut setup = Setup::new("auto-compact-codex");
    let agent = CODEX.replace("effort = \"low\"\n", "effort = \"low\"\ncompactAt = 5000\n");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), agent).unwrap();
    setup.contexts(&[6000]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert_eq!(typed[1], "/compact\n", "{typed:?}");
    assert!(
        typed[2].starts_with(CONTINUED.lines().next().unwrap()),
        "{typed:?}"
    );
}

#[test]
fn a_session_is_compacted_again_only_after_its_context_reads_below_compact_at_and_ten_minutes_pass()
{
    // Turns: the intro, the continuation after the compaction, its nudge. A crossing within 10
    // minutes of the compaction waits for a turn after them.
    for (name, contexts, prompts, compactions) in [
        ("auto-compact-stays-over", [6000, 7000, 7000], 4, 1),
        (
            "auto-compact-crosses-again-too-soon",
            [6000, 1000, 6000],
            4,
            1,
        ),
    ] {
        let mut setup = Setup::new(name);
        setup.compact_at(5000, &contexts);
        setup.publish(&requested(42));

        setup.start();

        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= prompts);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(
            setup.compactions(),
            compactions,
            "{name}: {:?}",
            setup.typed()
        );
    }
}

impl Setup {
    /// Gives the implementer a 10,000 token window, so its gauge warns and compacts from 8,500
    /// tokens, and sets the context size the fake reports on each turn.
    fn gauged(&self, contexts: &[u64]) {
        let agent = AGENT.replace(
            "effort = \"low\"\n",
            "effort = \"low\"\ncontextWindow = 10000\n",
        );
        fs::write(self.dir.join("factory/agents/implementer/agent.md"), agent).unwrap();
        self.contexts(contexts);
    }
}

fn read_notes() -> serde_json::Value {
    json!({ "name": "Read", "arguments": { "file_path": "notes.md" } })
}

#[test]
fn a_tool_call_past_the_context_gauge_hears_the_usage_once_per_five_points() {
    let mut setup = Setup::new("gauge");
    setup.gauged(&[8600]);
    let mut first = read_notes();
    first["until"] = "Context at 86%".into();
    setup.calls(&[json!([first, read_notes()])]);
    setup.publish(&requested(42));

    setup.start();

    let deadline = Instant::now() + Duration::from_secs(60);
    while fake_log(&setup, "tools.log").len() < 2 {
        assert!(
            Instant::now() < deadline,
            "{:?}",
            fake_log(&setup, "tools.log")
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let log = fake_log(&setup, "tools.log").join("\n");
    assert_eq!(
        log.matches("Context at 86%. Finish the current step, then record what the next step needs in the journal or your handoff.").count(),
        1,
        "{log}"
    );
    let task = loop {
        let task = setup.priory(&["task", "1", "--json"]);
        let task: serde_json::Value = serde_json::from_slice(&task.stdout).unwrap();
        if task["context"][0]["kind"] == "warned" {
            break task;
        }
        assert!(Instant::now() < deadline, "{task}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(task["context"][0]["percent"], 86, "{task}");
}

#[test]
fn a_tool_call_below_the_context_gauge_hears_nothing() {
    let mut setup = Setup::new("gauge-below");
    setup.gauged(&[8400]);
    setup.calls(&[read_notes()]);
    setup.publish(&requested(42));

    setup.start();

    setup.written("fake/tools.log");
    let log = fake_log(&setup, "tools.log").join("\n");
    assert!(!log.contains("Context at"), "{log}");
}

#[test]
fn a_turn_past_the_gauge_types_compact_with_its_focus_before_a_say_then_delivers_the_say() {
    let mut setup = Setup::with_workflow("gauge-compact", STEPS);
    setup.gauged(&[9000, 2000]);
    setup.calls(&[ask()]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");

    let said = setup.priory(&["say", "1", "read the review"]);
    assert!(said.status.success(), "{said:?}");
    setup.release("hold-stop");

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    let transcript = setup.dir.join("fake/transcript.jsonl");
    assert!(
        typed[1].starts_with("/compact Keep what task 1 needs next."),
        "{typed:?}"
    );
    assert!(
        typed[1].contains(&format!(
            "The full transcript stays at {}",
            transcript.display()
        )),
        "{typed:?}"
    );
    assert!(
        typed[2].starts_with("Priory compacted this conversation, as you asked."),
        "{typed:?}"
    );
    assert!(
        typed[2].contains("A person says: read the review"),
        "{typed:?}"
    );
    // The turn after the compaction reads the context after it.
    let deadline = Instant::now() + Duration::from_secs(60);
    let compacted = loop {
        let task = setup.priory(&["task", "1", "--json"]);
        let task: serde_json::Value = serde_json::from_slice(&task.stdout).unwrap();
        let found = task["context"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["kind"] == "compacted").cloned());
        if let Some(found) = found {
            break found;
        }
        assert!(Instant::now() < deadline, "{task}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(compacted["before"], 9000, "{compacted}");
    assert_eq!(compacted["after"], 2000, "{compacted}");
}

#[test]
fn a_run_of_a_known_model_compacts_from_the_window_its_transcript_names_after_a_carried_result() {
    let mut setup = Setup::with_workflow("gauge-model", STEPS);
    // claude-haiku-4-5 has a 200,000 token window, so 180,000 tokens is 90%.
    fs::write(setup.dir.join("fake/model"), "claude-haiku-4-5").unwrap();
    setup.contexts(&[180_000, 2000]);
    setup.calls(&[result("ready")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");

    let said = setup.priory(&["say", "1", "read the review"]);
    assert!(said.status.success(), "{said:?}");
    setup.release("hold-stop");

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    // The pane carries into step implement, and compacts before that step's prompt and the say.
    assert!(
        typed[1].starts_with("/compact Keep what task 1 needs next."),
        "{typed:?}"
    );
    assert!(
        typed[2].starts_with(
            "Priory compacted this conversation, as you asked. You are on task 1, at step implement."
        ),
        "{typed:?}"
    );
    assert!(typed[2].contains("Implement the plan."), "{typed:?}");
    assert!(
        typed[2].contains("A person says: read the review"),
        "{typed:?}"
    );
}

#[test]
fn a_say_that_beats_the_stop_of_a_result_that_ends_the_task_is_typed_before_it_ends() {
    let mut setup = Setup::new("say-before-done");
    // The follow-up turn records what it did with the say: a tool that ends no step works there.
    let progress =
        json!({ "goal": "Ship", "latestChange": "Read the review.", "nextAction": "None" });
    setup.calls(&[
        result("passed"),
        json!({ "name": "progress", "arguments": progress }),
    ]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");

    let said = setup.priory(&["say", "1", "read the review"]);
    assert!(said.status.success(), "{said:?}");
    setup.release("hold-stop");

    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.listed(&["tasks", "--all"])[0][4] != "done" {
        assert!(Instant::now() < deadline, "{:?}", setup.typed());
        std::thread::sleep(Duration::from_millis(100));
    }
    let typed = setup.typed();
    assert_eq!(typed.len(), 2, "{typed:?}");
    assert!(
        typed[1].starts_with("A person says: read the review"),
        "{typed:?}"
    );
    let replies = setup.replies();
    assert_eq!(replies.len(), 2, "{replies:?}");
    assert!(!reply(&replies[1]).1, "{replies:?}");
}

#[test]
fn a_codex_session_past_compact_at_compacts_again_within_ten_minutes_with_no_focus() {
    let mut setup = Setup::new("compact-at-codex-again");
    let agent = CODEX.replace("effort = \"low\"\n", "effort = \"low\"\ncompactAt = 5000\n");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), agent).unwrap();
    setup.contexts(&[6000, 1000, 6000]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 7);
    let typed = setup.typed();
    let compacts: Vec<&String> = typed
        .iter()
        .filter(|prompt| prompt.starts_with("/compact"))
        .collect();
    assert_eq!(compacts, ["/compact\n", "/compact\n"], "{typed:?}");
}

#[test]
fn a_codex_run_past_any_window_is_never_compacted_by_the_gauge() {
    let mut setup = Setup::new("gauge-codex");
    fs::write(setup.dir.join("factory/agents/implementer/agent.md"), CODEX).unwrap();
    setup.contexts(&[990_000, 990_000]);
    setup.publish(&requested(42));

    setup.start();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.compactions(), 0, "{:?}", setup.typed());
}

#[test]
fn a_turn_past_the_gauge_that_ends_inside_a_tool_call_is_not_compacted() {
    let mut setup = Setup::new("gauge-in-call");
    setup.gauged(&[9000]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");

    let open = r#"{"type":"assistant","message":{"id":"m_open","content":[{"type":"tool_use","id":"t_open"}]}}"#;
    let mut transcript = fs::OpenOptions::new()
        .append(true)
        .open(setup.dir.join("fake/transcript.jsonl"))
        .unwrap();
    std::io::Write::write_all(&mut transcript, format!("{open}\n").as_bytes()).unwrap();
    setup.release("hold-stop");

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.compactions(), 0, "{:?}", setup.typed());
}

#[test]
fn a_compact_whose_enter_tmux_refused_is_pressed_again_though_the_input_row_reads_empty() {
    let mut setup = Setup::new("compact-refused");
    setup.calls(&[compact("the failing test")]);
    // The row the first turn drew stays empty on screen while the /compact's paste waits unread.
    setup.hold("input-row");
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup.hold("tmux-fail-enter");

    setup.release("hold-call");

    setup.logged("tmux: refused");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert_eq!(typed[1], "/compact the failing test\n", "{typed:?}");
    assert_eq!(typed[2], CONTINUED, "{typed:?}");
}
