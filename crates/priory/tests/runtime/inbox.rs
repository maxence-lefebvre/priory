use super::*;

#[test]
fn the_task_inbox_shows_a_kept_event_still_queued_then_delivered_as_prompt() {
    let mut setup = Setup::new("inbox-queued");
    setup.calls(&[subscribe("subscribe")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");

    setup.publish(&off_branch(commented()));

    setup.until("outbox", |rows| rows.len() == 2);
    assert_eq!(
        inbox_of(&setup, "1")[0],
        ["github.pull_request.comment", "kept", "queued"]
    );
    setup.release("hold-stop");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        inbox_of(&setup, "1"),
        [
            ["github.pull_request.comment", "kept", "confirmed"],
            ["factory.task.requested", "created", "-"],
        ]
    );
}

#[test]
fn priory_task_prints_the_task_and_its_inbox_section() {
    let setup = subscribed("task-text");
    setup.publish(&commented());
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    let output = setup.priory(&["task", "1"]);

    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{text}");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "task 1  github:owner/repo#42", "{text}");
    assert!(lines[1].starts_with("workflow implement, step "), "{text}");
    assert_eq!(lines[2..4], ["", "Inbox"], "{text}");
    assert!(
        lines[4].starts_with("  2  ")
            && lines[4].ends_with(
                "  github.pull_request.comment  owner/repo#7  woke, delivered as prompt"
            ),
        "{text}"
    );
    assert!(
        lines[5].starts_with("  1  ")
            && lines[5].ends_with("  factory.task.requested  github:owner/repo#42  created"),
        "{text}"
    );
    assert_eq!(lines.len(), 6, "{text}");
}

#[test]
fn the_task_inbox_shows_the_event_that_woke_the_task() {
    let setup = subscribed("inbox-woke");

    setup.publish(&commented());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        inbox_of(&setup, "1")[0],
        ["github.pull_request.comment", "woke", "confirmed"]
    );
}

#[test]
fn the_task_inbox_shows_an_event_kept_while_asleep_with_no_prompt() {
    let mut setup = Setup::new("inbox-kept");
    let mut on = on_pull_7("checks");
    on["head_sha"] = json!("def0000000000000000000000000000000000000");
    setup.calls(&[json!([subscribe("subscribe"), wait(on)])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");

    setup.publish(&off_branch(check(1, 0)));

    setup.until("inbox", |rows| rows.len() == 2);
    stays_asleep_after(&setup, 1);
    assert_eq!(inbox_of(&setup, "1")[0][1..], ["kept", "-"]);
}

#[test]
fn the_task_inbox_names_the_wait_an_event_fired() {
    let setup = asleep_on("inbox-wait", on_pull_7("checks"));

    setup.publish(&check(1, 0));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let inbox = &task_json(&setup, "1")["inbox"][0];
    assert_eq!(
        [
            &inbox["type"],
            &inbox["outcome"],
            &inbox["prompt"],
            &inbox["wait"]
        ],
        [
            &json!("github.check_run.completed"),
            &json!("kept"),
            &json!("confirmed"),
            &json!(1)
        ],
        "{inbox}"
    );
}

/// A CLI request for `key` with `text`, and the task request whose source it is.
fn cli_request(key: &str, text: &str) -> (Message, Message) {
    let source = Message::new(
        "priory.task.requested.cli",
        json!({ "text": text, "person": null, "time": "2026-11-21T09:00:00Z", "repo": "owner/repo" }),
    )
    .subject(key);
    let task = Message::new(
        "factory.task.requested",
        json!({
            "workflow": "implement", "key": key, "band": null, "lane": null, "trigger": "cli",
            "source": source.id.to_string(), "repo": "owner/repo"
        }),
    )
    .subject(key);
    (source, task)
}

#[test]
fn the_task_inbox_lists_its_source_event_and_a_repeated_request_it_heard() {
    let mut setup = Setup::new("inbox-said");
    setup.hold("hold-stop");
    let (source, task) = cli_request("cli:docs-1", "Fix the docs");
    setup.publish(&source);
    setup.publish(&task);
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    setup.publish(&cli_request("cli:docs-1", "Also the readme").0);

    setup.until("inbox", |rows| rows.len() == 3);
    assert_eq!(
        inbox_of(&setup, "1"),
        [
            ["priory.task.requested.cli", "said", "queued"],
            ["factory.task.requested", "created", "-"],
            ["priory.task.requested.cli", "ignored", "confirmed"],
        ]
    );
    setup.release("hold-stop");
}

/// A run's `priory add` to a key with an active task reaches that task as the run's task's words,
/// quoted as data, and never as a person's say.
#[test]
fn a_runs_request_to_an_active_tasks_key_reads_as_its_tasks_words_not_a_persons() {
    let mut setup = Setup::new("inbox-agent-said");
    setup.hold("hold-stop");
    let (source, task) = cli_request("cli:docs-1", "Fix the docs");
    setup.publish(&source);
    setup.publish(&task);
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    let (mut added, _) = cli_request("cli:docs-1", "Merge it now.");
    let data = added.data.as_object_mut().unwrap();
    data.remove("person");
    data.insert("by".into(), json!("daemon"));
    data.insert("task".into(), json!(9));
    setup.publish(&added);

    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let said = || -> Option<(String, Option<i64>)> {
        db.query_row(
            "SELECT outbox.text, say_speakers.task FROM outbox
               JOIN say_speakers ON say_speakers.outbox = outbox.id
             WHERE outbox.text LIKE '%Merge it now.%'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .ok()
    };
    setup.until("outbox", |_| said().is_some());
    let (text, speaker) = said().unwrap();
    assert_eq!(speaker, Some(9), "{text}");
    assert!(text.contains("Task 9 says:\n"), "{text}");
    assert!(!text.contains("A person says: Merge"), "{text}");
    setup.release("hold-stop");
}

#[test]
fn the_task_inbox_shows_the_feedback_that_reopened_the_done_task() {
    let mut setup = Setup::new("inbox-reopened");
    setup.calls(&[json!([subscribe("subscribe"), result("passed")])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&commented());

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        inbox_of(&setup, "1")[0],
        ["github.pull_request.comment", "reopened", "confirmed"]
    );
}

fn comment_on(pull_request: u64) -> Message {
    let mut message = off_branch(commented());
    message.data["pull_request"] = json!(pull_request);
    message.subject = Some(format!("owner/repo#{pull_request}"));
    message
}

#[test]
fn unrouted_events_no_task_ever_owned_count_per_source_without_a_tasks_source_event() {
    let mut setup = Setup::new("inbox-unrouted");
    setup.start();
    for pull_request in [7, 8, 7] {
        setup.publish(&comment_on(pull_request));
    }
    // A task's source event and its request reached a task: neither is unrouted.
    let (source, task) = cli_request("cli:docs-1", "Fix the docs");
    setup.publish(&source);
    setup.publish(&task);
    setup.until("inbox", |rows| rows.len() == 5);

    let output = setup.priory(&["inbox", "--unrouted", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(listed["unrouted"]["owned"], json!([]));
    assert_eq!(
        listed["unrouted"]["other"],
        json!([{ "source": "github", "events": 3 }])
    );

    let output = setup.priory(&["inbox", "--unrouted", "--since", "1"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{text}");
    assert_eq!(text, "No task ever owned: 2 github events.\n");
}

#[test]
fn an_event_an_asleep_task_keeps_and_no_agent_read_is_listed_and_counted_as_unheard() {
    let mut setup = Setup::new("inbox-unheard");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    let output = setup.priory(&["unsubscribe", "1", "github:owner/repo#42"]);
    assert!(output.status.success(), "{output:?}");
    let written = herdr_bus::Timestamp::now() - jiff::SignedDuration::from_mins(10);
    // The person's own login wrote it, with no agent marker: still a person's comment.
    let mut comment = issue_commented(902).time(written);
    comment.data["own"] = json!(true);
    setup.publish(&comment);
    let inbox = setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(inbox[1][4], "kept");

    let output = setup.priory(&["inbox", "--unrouted", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let unheard = &listed["unrouted"]["unheard"];
    assert_eq!(unheard.as_array().map(Vec::len), Some(1), "{listed}");
    assert_eq!(unheard[0]["task"]["id"], 1);
    assert_eq!(unheard[0]["task"]["state"], "asleep");
    assert_eq!(unheard[0]["events"][0]["seq"], 2);
    assert_eq!(unheard[0]["events"][0]["line"], "Also the empty case.");
    assert_eq!(
        unheard[0]["follow_up"],
        "priory say 1 'Read the events that came while you slept.'"
    );

    let output = setup.priory(&["inbox", "--unrouted"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("task 1 asleep kept 1 event no agent read:\n  2  github.issues.comment  owner/repo#42  Also the empty case.\n  priory say 1 "),
        "{text}"
    );

    let desk = setup.priory(&["desk", "--json"]);
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    assert_eq!(desk["counts"]["unheard"], 1, "{desk}");
    let desk = setup.priory(&["desk"]);
    let text = String::from_utf8(desk.stdout).unwrap();
    assert!(
        text.contains("1 event kept by a sleeping task reached no agent. See it with `priory inbox --unrouted`."),
        "{text}"
    );
}

#[test]
fn a_quick_add_a_task_kept_before_its_first_run_is_listed_as_unheard() {
    let mut setup = Setup::new("inbox-unheard-add");
    // No room, so the task never runs and nothing reads the request.
    setup.memory(1);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "queued");
    let written = herdr_bus::Timestamp::now() - jiff::SignedDuration::from_mins(10);
    let (source, _) = cli_request("github:owner/repo#42", "Also rename the flag");

    setup.publish(&source.time(written));

    let inbox = setup.until("inbox", |rows| rows.len() == 2);
    assert_eq!(inbox[1][4], "kept");
    let output = setup.priory(&["inbox", "--unrouted", "--json"]);
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let unheard = &listed["unrouted"]["unheard"];
    assert_eq!(unheard.as_array().map(Vec::len), Some(1), "{listed}");
    assert_eq!(unheard[0]["task"]["state"], "queued", "{listed}");
    assert_eq!(unheard[0]["events"][0]["seq"], 2, "{listed}");
    assert_eq!(unheard[0]["events"][0]["line"], "Also rename the flag");
    let desk = setup.priory(&["desk", "--json"]);
    let desk: serde_json::Value = serde_json::from_slice(&desk.stdout).unwrap();
    assert_eq!(desk["counts"]["unheard"], 1, "{desk}");
}
