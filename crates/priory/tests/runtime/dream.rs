use super::*;

#[test]
fn remember_refuses_an_exact_repeat_of_a_memory_a_pending_and_a_dropped_candidate() {
    let mut setup = Setup::with_workflow("remember-repeat", STEPS);
    let memories = setup.dir.join("factory/memories");
    fs::create_dir_all(&memories).unwrap();
    fs::write(
        memories.join("deploys.md"),
        "---\nname: deploys\ndescription: What deploys says.\n---\nDeploys need the VPN.\n",
    )
    .unwrap();
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    let runs = setup.until("runs", |rows| rows.len() == 2);
    let (first, second) = (runs[0][4].clone(), runs[1][4].clone());
    let call = |session: &str, call| reply(&setup.mcp(session, &[mcp_call(call)])[0]);

    assert_eq!(
        call(&first, remember("deploys", "Deploys need the VPN.")),
        ("deploys already holds this text".to_owned(), true)
    );
    assert!(!call(&first, remember("release-day", "Tuesdays.")).1);
    assert_eq!(
        call(&first, remember("release-day", "Tuesdays.")),
        ("release-day already holds this text".to_owned(), true),
        "its own task sees it"
    );
    let candidates = setup.until_candidates(|candidates| {
        candidates.len() == 1 && candidates[0]["state"] == "pending"
    });
    let id = candidates[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        call(&second, remember("release-day", "Tuesdays.")),
        (
            format!(
                "candidate {id} already proposes this text for release-day, and waits for a person"
            ),
            true
        )
    );

    setup.decide("drop", &id);
    let decided = setup.candidates()[0]["decided"].as_str().unwrap()[..10].to_owned();
    assert_eq!(
        call(&second, remember("release-day", "Tuesdays.")),
        (
            format!(
                "a person dropped this text for release-day on {decided}: propose it again only with new evidence"
            ),
            true
        )
    );
    assert!(
        !call(&second, remember("release-day", "Wednesdays.")).1,
        "a changed text is a correction"
    );
    setup.until_candidates(|candidates| candidates.len() == 2);
}

#[test]
fn a_recap_prints_the_days_results_answers_says_and_stuck_tasks_and_nothing_else() {
    let mut setup = Setup::with_workflow("recap", STEPS);
    let token = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZ0123";
    setup.calls(&[
        json!([
            { "name": "Bash", "arguments": { "command": "env" }, "output": "TRANSCRIPT-ONLY" },
            ask()
        ]),
        result("unsure"),
        json!({ "name": "result", "arguments": {
            "outcome": "passed", "summary": format!("Shipped with {token}.") } }),
        json!({ "name": "Write", "arguments": { "file_path": "x" } }),
    ]);
    setup.hold("undecided");
    let mut first = requested(42);
    first.data["prompt"] = json!("ISSUE-BODY-ONLY");
    setup.publish(&first);
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);
    let answered = setup.priory(&["answer", "1", "postgres", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("asks", |rows| rows.iter().any(|row| row[0] == "2"));
    let said = setup.priory(&["say", "1", "Prefer Postgres from now on."]);
    assert!(said.status.success(), "{said:?}");
    let answered = setup.priory(&["answer", "2", "approved", "--revision", "2"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until_task("done");
    setup.publish(&requested(43));
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "blocked");

    let recap = setup.priory(&["recap"]);
    assert!(recap.status.success(), "{recap:?}");
    let recap = String::from_utf8(recap.stdout).unwrap();
    for absent in [token, "TRANSCRIPT-ONLY", "ISSUE-BODY-ONLY"] {
        assert!(!recap.contains(absent), "{absent} in {recap}");
    }
    let at = |text: &str| {
        recap
            .find(text)
            .unwrap_or_else(|| panic!("no {text:?} in {recap}"))
    };
    for text in [
        "## Answer on task 1 (github:owner/repo#42)",
        "A person said to task 1",
        "Shipped with [redacted].",
        "## task 2 (github:owner/repo#43) is blocked",
    ] {
        at(text);
    }
    // The state keeps whole seconds, so records of one second keep a fixed order among themselves.
    let times: Vec<i64> = recap
        .lines()
        .skip(1)
        .flat_map(|line| line.split(' '))
        .filter_map(|word| word.trim_end_matches(['.', ':']).parse().ok())
        .map(|time: jiff::Timestamp| time.as_second())
        .collect();
    assert!(times.len() >= 8, "{times:?} in {recap}");
    assert!(times.is_sorted(), "{times:?} in {recap}");
    assert!(
        at("## Answer on task 1") < at("## task 2 (github:owner/repo#43) is blocked"),
        "{recap}"
    );
    at("Recommended: sqlite: one file. The answer went against it.");
    at("``` task 1 (github:owner/repo#42), by agent implementer\nWhich database?\n```");
    at("``` task 1 (github:owner/repo#42), by a person\nPrefer Postgres from now on.\n```");
    at("Workflow implement, step plan, outcome unsure");

    let bounded = setup.priory(&["recap", "--max-bytes", "900"]);
    let bounded = String::from_utf8(bounded.stdout).unwrap();
    assert!(bounded.len() <= 900, "{} bytes: {bounded}", bounded.len());
    assert!(
        bounded.contains("is blocked"),
        "the newest stays: {bounded}"
    );
    assert!(!bounded.contains("## Answer on"), "{bounded}");
    assert!(
        bounded
            .trim_end()
            .ends_with("records to stay under 900 bytes."),
        "{bounded}"
    );
}

#[test]
fn a_recap_names_pending_and_recently_dropped_candidates_and_nothing_of_their_text() {
    let mut setup = Setup::with_workflow("recap-names", STEPS);
    setup.publish(&requested(42));
    setup.start();
    let session = setup.until("runs", |rows| rows.len() == 1)[0][4].clone();
    for (name, text) in [
        ("old-drop", "OLD-DROP-TEXT"),
        ("new-drop", "NEW-DROP-TEXT"),
        ("pending-one", "PENDING-TEXT"),
    ] {
        let (text, failed) = reply(&setup.mcp(&session, &[mcp_call(remember(name, text))])[0]);
        assert!(!failed, "{text}");
    }
    let candidates = setup.until_candidates(|candidates| {
        candidates.len() == 3 && candidates.iter().all(|c| c["state"] == "pending")
    });
    for (name, text) in [("old-drop", "OLD-DROP-TEXT"), ("new-drop", "NEW-DROP-TEXT")] {
        setup.decide("drop", &candidate(&candidates, name, Some(text)));
    }
    let decided = setup.candidates()[0]["decided"]
        .as_str()
        .unwrap()
        .parse::<jiff::Timestamp>()
        .unwrap();
    let recap = |days: i64| {
        let now = decided + jiff::SignedDuration::from_hours(24 * days);
        let output = setup
            .command(env!("CARGO_BIN_EXE_priory"))
            .arg("recap")
            .env("PRIORY_NOW", now.to_string())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };

    let soon = recap(3);
    assert!(soon.contains("- `old-drop`: dropped on "), "{soon}");
    assert!(soon.contains("- `new-drop`: dropped on "), "{soon}");
    assert!(soon.contains("- `pending-one`: pending since "), "{soon}");
    for text in [
        "OLD-DROP-TEXT",
        "NEW-DROP-TEXT",
        "PENDING-TEXT",
        "What old-drop says",
    ] {
        assert!(!soon.contains(text), "{text} in {soon}");
    }
    let later = recap(31);
    assert!(!later.contains("drop`"), "{later}");
    assert!(later.contains("- `pending-one`"), "{later}");
}

const DREAMER: &str = include_str!("../../../../examples/dreaming/agents/dreamer/agent.md");
const DREAM: &str = include_str!("../../../../examples/dreaming/workflows/dream.toml");

/// A firing of the nightly `dream` schedule, at `scheduled`.
fn dream_night(scheduled: &str) -> Message {
    let key = "schedule:dream";
    Message::new(
        "factory.task.requested",
        json!({
            "workflow": "dream",
            "repo": "owner/repo",
            "key": key,
            "band": "later",
            "lane": null,
            "trigger": "nightly",
            "source": format!("source-{scheduled}"),
            "scheduled": scheduled,
            "prompt": null
        }),
    )
    .subject(key)
}

#[test]
fn a_nightly_dream_proposes_candidates_that_reach_other_tasks_only_once_accepted() {
    let mut setup = Setup::new("dream");
    let busy_day = DREAM.replace("priory recap --outcome", "echo day");
    for (path, content) in [
        ("factory/agents/dreamer/agent.md", DREAMER),
        ("factory/workflows/dream.toml", busy_day.as_str()),
        (
            "factory/prices.toml",
            "[claude-fake-5]\ninput = 1.0\noutput = 1.0\ncache_read = 0.0\ncache_write = 0.0\n",
        ),
    ] {
        let file = setup.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    let checked = setup.priory(&["check", setup.dir.join("factory").to_str().unwrap()]);
    assert!(checked.status.success(), "{checked:?}");
    setup.calls(&[json!([
        remember("release-day", "Releases go out on Tuesdays."),
        remember("staging-vpn", "The staging database needs the VPN."),
        { "name": "result", "arguments": { "outcome": "proposed", "summary": "Two memories." } }
    ])]);
    setup.hold("hold-call");
    setup.publish(&dream_night("2026-11-22T03:00:00Z"));
    setup.start();

    let args = setup.claude_args(0);
    let settings: serde_json::Value =
        serde_json::from_str(&arg(&args, "--settings").unwrap()).unwrap();
    let deny = &settings["permissions"]["deny"];
    for tool in ["mcp__priory__ask", "mcp__priory__wait"] {
        assert!(
            deny.as_array().unwrap().contains(&json!(tool)),
            "{settings}"
        );
    }
    assert_eq!(arg(&args, "--permission-mode").as_deref(), Some("dontAsk"));

    setup.publish(&dream_night("2026-11-23T03:00:00Z"));
    setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(
        setup.rows("tasks").len(),
        1,
        "the second firing joins the first task"
    );
    setup.release("hold-call");
    setup.until_task("done");
    let candidates = setup.until_candidates(|candidates| {
        candidates.len() == 2 && candidates.iter().all(|c| c["state"] == "pending")
    });
    let desk = setup.priory(&["desk", "--json"]);
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    let rows: Vec<&serde_json::Value> = desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "memories")
        .collect();
    assert_eq!(rows.len(), 1, "{desk}");
    assert_eq!(rows[0]["candidates"].as_array().unwrap().len(), 2, "{desk}");

    setup.publish(&requested(1));
    assert_eq!(remembered(&setup.claude_args(1)), [], "no accept yet");
    for candidate in &candidates {
        setup.decide("accept", candidate["id"].as_str().unwrap());
    }
    setup.publish(&requested(2));
    assert_eq!(
        remembered(&setup.claude_args(2))
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        ["release-day.md", "staging-vpn.md"]
    );
}

#[test]
fn a_quiet_night_ends_before_any_model_runs_and_a_night_after_a_result_starts_the_dreamer() {
    let mut setup = Setup::new("dream-look");
    let exe = env!("CARGO_BIN_EXE_priory");
    let dream = DREAM.replace("run = \"priory recap", &format!("run = \"{exe} recap"));
    for (path, content) in [
        ("factory/agents/dreamer/agent.md", DREAMER),
        ("factory/workflows/dream.toml", dream.as_str()),
        (
            "factory/prices.toml",
            "[claude-fake-5]\ninput = 1.0\noutput = 1.0\ncache_read = 0.0\ncache_write = 0.0\n",
        ),
    ] {
        let file = setup.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    setup.calls(&[result("passed"), result("nothing")]);
    setup.publish(&dream_night("2026-11-22T03:00:00Z"));
    setup.start();

    setup.until_task("done");
    assert!(setup.rows("runs").is_empty(), "a quiet night starts no run");

    setup.publish(&requested(1));
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "done");
    std::thread::sleep(Duration::from_millis(1100));
    let since = jiff::Timestamp::from_second(jiff::Timestamp::now().as_second()).unwrap();
    setup.publish(&dream_night("2026-11-23T03:00:00Z"));
    let tasks = setup.until("tasks", |rows| rows.len() == 3 && rows[2][4] == "done");
    let runs = setup.rows("runs");
    assert_eq!(
        runs.len(),
        2,
        "a day with a result starts the dreamer: {runs:?}"
    );

    let outcome = |task: Option<&str>| {
        let mut command = setup.command(exe);
        command.args(["recap", "--outcome", "--since", &since.to_string()]);
        if let Some(task) = task {
            command.env("PRIORY_TASK", task);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(outcome(None), "day\n", "the dream's own result is a record");
    assert_eq!(
        outcome(Some(&tasks[2][0])),
        "empty\n",
        "a dream counts no record of its own key's tasks"
    );
}
