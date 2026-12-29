use super::*;

#[test]
fn serve_without_a_daemon_gets_503_on_writes_and_200_on_reads() {
    let mut setup = Setup::new("web-no-daemon", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["serve", &setup.factory()]);

    let (status, body) = post(
        &address,
        "/api/asks/1/answer",
        "",
        r#"{"option": "left", "revision": 2}"#,
    );

    assert_eq!(status, 503, "{body}");
    assert!(body.contains("Start `priory daemon`"), "{body}");
    assert_eq!(get(&address, "/api/asks", Some(TOKEN)).0, 200);
    assert_eq!(setup.ask()["state"], "open");
}

#[test]
fn a_daemon_that_takes_a_write_but_does_not_reply_gets_504_and_the_state_stays_unread() {
    let mut setup = Setup::new("web-504", SERVE);
    setup.asleep_on_ask();
    let socket =
        priory_runtime::runtime::socket_in(Some(setup.tmux.path()), &setup.dir.join("home"));
    fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let silent = std::thread::spawn(move || {
        // Reads the line, then drops the connection with no reply.
        let (stream, _) = listener.accept().unwrap();
        BufReader::new(stream)
            .read_line(&mut String::new())
            .unwrap();
    });
    let address = setup.start(&["serve", &setup.factory()]);

    let (status, body) = post(
        &address,
        "/api/snooze",
        "",
        r#"{"kind": "ask", "id": 1, "for": "1h"}"#,
    );

    silent.join().unwrap();
    assert_eq!(status, 504, "{body}");
    assert!(
        body.contains("it may still apply this call: read the state"),
        "{body}"
    );
    assert!(setup.ask()["snoozed_until"].is_null());
}

#[test]
fn a_write_body_over_16_kib_gets_413_and_one_not_json_415() {
    let mut setup = Setup::new("web-limits", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["daemon", &setup.factory()]);
    let long = format!(r#"{{"text": "{}", "revision": 2}}"#, "a".repeat(16 * 1024));

    let (status, body) = post(&address, "/api/asks/1/answer", "", &long);
    let form = raw(
        &address,
        &format!(
            "POST /api/asks/1/answer HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\n\
             Content-Type: application/x-www-form-urlencoded\r\nContent-Length: 6\r\n\r\noption"
        ),
    );

    assert_eq!(status, 413, "{body}");
    assert_eq!(form.0, 415, "{}", form.1);
    assert_eq!(setup.ask()["state"], "open");
}

#[test]
fn snooze_takes_a_named_ask_and_refuses_a_name_for_another_kind() {
    let mut setup = Setup::new("web-snooze-named", SERVE);
    setup.seed_bands();
    let address = setup.start(&["daemon", &setup.factory()]);
    let named = |desk: &Value| ranked(desk).contains(&(json!("ask"), json!("review-7")));
    let until = || {
        let asks = api(&address, "/api/asks");
        let ask = asks["asks"].as_array().unwrap().iter();
        ask.filter(|ask| ask["id"] == "review-7")
            .map(|ask| ask["snoozed_until"].clone())
            .next()
    };
    assert!(named(&json_of(&setup, "desk")));

    let snoozed = post(
        &address,
        "/api/snooze",
        "",
        r#"{"kind": "ask", "id": "review-7", "for": "1h"}"#,
    );

    assert_eq!(snoozed.0, 200, "{}", snoozed.1);
    assert!(until().unwrap().is_string());
    assert!(!named(&json_of(&setup, "desk")));
    let cleared = post(
        &address,
        "/api/snooze",
        "",
        r#"{"kind": "ask", "id": "review-7", "clear": true}"#,
    );
    assert_eq!(cleared.0, 200, "{}", cleared.1);
    assert_eq!(until(), Some(Value::Null));
    assert!(named(&json_of(&setup, "desk")));
    let unknown = post(
        &address,
        "/api/snooze",
        "",
        r#"{"kind": "ask", "id": "review-8", "for": "1h"}"#,
    );
    assert_eq!(unknown.0, 404, "{}", unknown.1);
    let blocked = post(
        &address,
        "/api/snooze",
        "",
        r#"{"kind": "blocked", "id": "x", "for": "1h"}"#,
    );
    assert_eq!(blocked.0, 400, "{}", blocked.1);
    assert!(
        blocked.1.contains("a blocked id is a number"),
        "{}",
        blocked.1
    );
}

#[test]
fn dismiss_and_snooze_through_their_endpoints_do_what_their_cli_verbs_do() {
    let mut setup = Setup::new("web-dismiss", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["daemon", &setup.factory()]);

    let snoozed = post(
        &address,
        "/api/snooze",
        "",
        r#"{"kind": "ask", "id": 1, "for": "1h"}"#,
    );
    assert_eq!(snoozed.0, 200, "{}", snoozed.1);
    assert!(setup.ask()["snoozed_until"].is_string());
    let cleared = post(
        &address,
        "/api/snooze",
        "",
        r#"{"kind": "ask", "id": 1, "clear": true}"#,
    );
    assert_eq!(cleared.0, 200, "{}", cleared.1);
    assert!(setup.ask()["snoozed_until"].is_null());
    let both = post(
        &address,
        "/api/snooze",
        "",
        r#"{"kind": "ask", "id": 1, "for": "1h", "clear": true}"#,
    );
    assert_eq!(both.0, 400, "{}", both.1);
    let unknown = post(
        &address,
        "/api/snooze",
        "",
        r#"{"kind": "run", "id": 1, "for": "1h"}"#,
    );
    assert_eq!(unknown.0, 422, "{}", unknown.1);

    let dismissed = post(&address, "/api/asks/1/dismiss", "", r#"{"revision": 2}"#);

    assert_eq!(dismissed.0, 200, "{}", dismissed.1);
    let ask = setup.ask();
    assert_eq!(
        [&ask["state"], &ask["withdrawn_why"]],
        ["withdrawn", "dismissed"]
    );
    let again = post(&address, "/api/asks/1/dismiss", "", r#"{"revision": 2}"#);
    assert_eq!(again.0, 409, "{}", again.1);
    assert_eq!(get(&address, "/api/asks/1/answer", Some(TOKEN)).0, 405);
    assert_eq!(
        post(
            &address,
            "/api/asks/9/answer",
            "",
            r#"{"text": "x", "revision": 1}"#
        )
        .0,
        404
    );
}

#[test]
fn todos_added_and_done_through_their_endpoints_do_what_their_cli_verbs_do() {
    let mut setup = Setup::new("web-todos", SERVE);
    setup.seed();
    let address = setup.start(&["daemon", &setup.factory()]);
    let desk_todos = || -> Vec<Value> {
        let desk = json_of(&setup, "desk");
        desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "todo")
            .cloned()
            .collect()
    };

    let added = post(
        &address,
        "/api/todos",
        "",
        r#"{"text": "Renew the TLS cert", "band": "today", "due": "2026-12-01T09:00:00Z"}"#,
    );
    let todos = desk_todos();
    let bad_band = post(
        &address,
        "/api/todos",
        "",
        r#"{"text": "x", "band": "someday"}"#,
    );
    let foreign = post(
        &address,
        "/api/todos",
        "Origin: http://evil.example\r\n",
        r#"{"text": "x"}"#,
    );
    let done = post(&address, "/api/todos/1/done", "", "{}");
    let again = post(&address, "/api/todos/1/done", "", "{}");

    assert_eq!(added, (200, r#"{"ok":"1"}"#.to_owned()));
    assert_eq!(todos.len(), 1);
    assert_eq!(
        todos[0]["what"],
        "Renew the TLS cert, due 2026-12-01T09:00:00Z"
    );
    assert_eq!(bad_band.0, 422, "{}", bad_band.1);
    assert_eq!(foreign.0, 403, "{}", foreign.1);
    assert_eq!(done, (200, r#"{"ok":"to-do 1 is done"}"#.to_owned()));
    assert_eq!(again.0, 422, "{}", again.1);
    assert!(desk_todos().is_empty());
    assert_eq!(post(&address, "/api/todos/x/done", "", "{}").0, 405);
}

#[test]
fn a_report_and_a_held_task_leave_the_desk_through_the_read_and_release_endpoints() {
    let mut setup = Setup::new("web-clear", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    let posted = setup.priory(&["post", "ci", "the nightly build broke"]);
    succeeded(&posted);
    let seq = String::from_utf8(posted.stdout).unwrap().trim().to_owned();
    let address = setup.start(&["daemon", &setup.factory()]);
    succeeded(&setup.priory(&["hold", "1", "--reason", "after the freeze"]));
    let kinds = || -> Vec<Value> {
        json_of(&setup, "desk")["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["kind"].clone())
            .collect()
    };
    assert!(kinds().contains(&json!("report")), "{:?}", kinds());
    assert!(kinds().contains(&json!("held")), "{:?}", kinds());

    let read = post(&address, &format!("/api/inbox/{seq}/read"), "", "{}");
    let released = post(&address, "/api/tasks/1/release", "", "{}");

    assert_eq!(read.0, 200, "{}", read.1);
    assert_eq!(released.0, 200, "{}", released.1);
    assert!(!kinds().contains(&json!("report")), "{:?}", kinds());
    assert!(!kinds().contains(&json!("held")), "{:?}", kinds());
    assert_eq!(post(&address, "/api/inbox/1/read", "", "{}").0, 422);
}

#[test]
fn move_through_its_endpoint_does_what_priory_move_does_at_the_revision_the_page_drew() {
    let mut setup = Setup::new("web-move", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    // The daemon's first pass records a summary per task after it listens, which bumps the revision.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while db
        .query_row(
            "SELECT count(*) FROM tasks
             WHERE id NOT IN (SELECT task FROM summaries WHERE answered IS NOT NULL)",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
        > 0
    {
        assert!(
            Instant::now() < deadline,
            "the daemon never summarized the tasks"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let queue = || json_of(&setup, "queue");
    let order = || -> Vec<(Value, Value)> {
        queue()["waiting"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| (task["id"].clone(), task["band"].clone()))
            .collect()
    };
    let at = |revision: i64, rest: &str| format!(r#"{{"revision": {revision}{rest}}}"#);
    let revision = queue()["revision"].as_i64().unwrap();

    let topped = post(
        &address,
        "/api/tasks/2/move",
        "",
        &at(revision, r#", "top": true"#),
    );
    let topped_order = order();
    let stale = post(
        &address,
        "/api/tasks/1/move",
        "",
        &at(revision, r#", "top": true"#),
    );
    let banded = post(
        &address,
        "/api/tasks/1/move",
        "",
        &at(queue()["revision"].as_i64().unwrap(), r#", "band": "now""#),
    );

    assert_eq!(topped.0, 200, "{}", topped.1);
    assert_eq!(
        topped_order,
        [(json!(2), json!("later")), (json!(1), json!("later"))]
    );
    assert_eq!(stale.0, 409, "{}", stale.1);
    assert_eq!(banded.0, 200, "{}", banded.1);
    assert_eq!(
        order(),
        [(json!(1), json!("now")), (json!(2), json!("later"))]
    );
    let before = post(
        &address,
        "/api/tasks/2/move",
        "",
        &at(queue()["revision"].as_i64().unwrap(), r#", "before": 1"#),
    );
    assert_eq!(before.0, 200, "{}", before.1);
    assert_eq!(
        order(),
        [(json!(2), json!("now")), (json!(1), json!("now"))]
    );
    let after = post(
        &address,
        "/api/tasks/2/move",
        "",
        &at(queue()["revision"].as_i64().unwrap(), r#", "after": 1"#),
    );
    assert_eq!(after.0, 200, "{}", after.1);
    assert_eq!(
        order(),
        [(json!(1), json!("now")), (json!(2), json!("now"))]
    );
    let revision = queue()["revision"].as_i64().unwrap();
    let both = post(
        &address,
        "/api/tasks/2/move",
        "",
        &at(revision, r#", "top": true, "after": 1"#),
    );
    let neither = post(&address, "/api/tasks/2/move", "", &at(revision, ""));
    let no_band = post(
        &address,
        "/api/tasks/2/move",
        "",
        &at(revision, r#", "band": "someday""#),
    );
    assert_eq!(both.0, 400, "{}", both.1);
    assert_eq!(neither.0, 400, "{}", neither.1);
    assert_eq!(no_band.0, 422, "{}", no_band.1);
}

#[test]
fn resume_say_cancel_and_revive_through_their_endpoints_do_what_their_cli_verbs_do() {
    let mut setup = Setup::new("web-act", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    setup
        .db()
        .execute_batch(
            "UPDATE tasks SET state = 'blocked', reason = 'needs a key' WHERE id = 1;
             UPDATE tasks SET state = 'asleep' WHERE id = 2;
             INSERT INTO runs (task, step, tmux, session, ended, ended_as)
               VALUES (2, 'implement', 'priory-2', 's2', '2026-11-17T10:00:00Z', 'asleep');",
        )
        .unwrap();
    let address = setup.start(&["daemon", &setup.factory()]);
    let state = |task: usize| {
        json_of(&setup, "tasks")["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == task)
            .unwrap()["state"]
            .clone()
    };
    let revision = || json_of(&setup, "tasks")["revision"].as_i64().unwrap();

    let resumed = post(&address, "/api/tasks/1/resume", "", "{}");
    assert_eq!(resumed.0, 200, "{}", resumed.1);
    assert_eq!(
        serde_json::from_str::<Value>(&resumed.1).unwrap(),
        json!({ "ok": "task 1 is queued" })
    );
    let said = post(
        &address,
        "/api/tasks/2/say",
        "",
        r#"{"text": "also fix the link"}"#,
    );
    assert_eq!(said.0, 200, "{}", said.1);
    let stale = post(&address, "/api/tasks/2/cancel", "", r#"{"revision": 1}"#);
    assert_eq!(stale.0, 409, "{}", stale.1);
    assert_ne!(state(2), "dropped");
    // The daemon may move the state between the read and the cancel, as it may for any client.
    let cancel = || {
        let body = format!(r#"{{"revision": {}}}"#, revision());
        post(&address, "/api/tasks/2/cancel", "", &body)
    };
    let cancelled = (0..20)
        .map(|_| cancel())
        .find(|(status, _)| *status != 409)
        .unwrap();
    assert_eq!(cancelled.0, 200, "{}", cancelled.1);
    assert_eq!(state(2), "dropped");
    let revived = post(
        &address,
        "/api/tasks/2/revive",
        "",
        r#"{"step": "implement"}"#,
    );
    assert_eq!(revived.0, 200, "{}", revived.1);
    assert_ne!(state(2), "dropped");
    let foreign = post(
        &address,
        "/api/tasks/2/cancel",
        "Origin: http://evil.example\r\n",
        "{}",
    );
    assert_eq!(foreign.0, 403, "{}", foreign.1);
    assert_eq!(get(&address, "/api/tasks/2/cancel", Some(TOKEN)).0, 405);
    assert_eq!(post(&address, "/api/tasks/9/resume", "", "{}").0, 404);
    assert_eq!(post(&address, "/api/tasks/2/say", "", "{}").0, 400);
}

#[test]
fn a_say_that_resumes_gives_no_second_copy_of_words_a_cut_runs_copy_carries() {
    let mut setup = Setup::new("web-say-resume-copy", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    // Task 1's say was typed and its run ended before the submit, so its copy waits.
    setup
        .db()
        .execute_batch(&format!(
            "UPDATE tasks SET state = 'blocked', reason = 'run 1 exited' WHERE id = 1;
             INSERT INTO runs (task, step, tmux, session, ready, ended, ended_as)
               VALUES (1, 'implement', 'priory-1', 's1', 1, '2026-11-17T10:00:00Z', 'exited');
             INSERT INTO outbox (task, text, state) VALUES
               (1, 'A person says: rebase on main', 'uncertain'),
               (1, '{RESENT}A person says: rebase on main', 'queued');
             INSERT INTO outbox_resent (outbox, copy)
               SELECT min(id), max(id) FROM outbox WHERE task = 1;",
            RESENT = "Priory typed the prompt below once already. "
        ))
        .unwrap();
    let address = setup.start(&["daemon", &setup.factory()]);
    let rebase = r#"{"text": "rebase on main", "resume": true}"#;

    let said = post(&address, "/api/tasks/1/say", "", rebase);

    assert_eq!(said.0, 200, "{}", said.1);
    assert!(said.1.contains("already has this say queued"), "{}", said.1);
    let queued: i64 = setup
        .db()
        .query_row(
            "SELECT count(*) FROM outbox WHERE task = 1 AND state = 'queued'
               AND instr(text, 'rebase on main') > 0",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(queued, 1);
}

#[test]
fn a_say_that_resumes_a_blocked_task_leaves_blocked_and_two_presses_queue_one_text() {
    let mut setup = Setup::new("web-say-resume", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    setup
        .db()
        .execute_batch(
            "UPDATE tasks SET state = 'blocked', reason = 'run 1 exited' WHERE id IN (1, 2);
             INSERT INTO runs (task, step, tmux, session, ready, ended, ended_as)
               VALUES (1, 'implement', 'priory-1', 's1', 1, '2026-11-17T10:00:00Z', 'exited'),
                      (2, 'implement', 'priory-2', 's2', 1, '2026-11-17T10:00:00Z', 'exited');",
        )
        .unwrap();
    let address = setup.start(&["daemon", &setup.factory()]);
    let state = |task: i64| -> String {
        setup
            .db()
            .query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
                row.get(0)
            })
            .unwrap()
    };
    let says = |task: i64| -> i64 {
        setup
            .db()
            .query_row(
                "SELECT count(*) FROM outbox WHERE task = ?1 AND instr(text, 'rebase on main') > 0",
                [task],
                |row| row.get(0),
            )
            .unwrap()
    };
    let rebase = r#"{"text": "rebase on main", "resume": true}"#;

    let first = post(&address, "/api/tasks/1/say", "", rebase);
    let second = post(&address, "/api/tasks/1/say", "", rebase);
    let plain = post(
        &address,
        "/api/tasks/2/say",
        "",
        r#"{"text": "rebase on main"}"#,
    );

    assert_eq!(first.0, 200, "{}", first.1);
    assert_eq!(second.0, 200, "{}", second.1);
    assert_eq!(state(1), "ready");
    assert_eq!(says(1), 1);
    assert_eq!(plain.0, 200, "{}", plain.1);
    assert_eq!(
        state(2),
        "blocked",
        "an ordinary say keeps today's behaviour"
    );
    let resume = post(&address, "/api/tasks/2/resume", "", r#"{"resume": true}"#);
    assert_eq!(resume.0, 400, "{}", resume.1);
}

#[test]
fn the_links_endpoint_lists_the_factorys_links_in_file_order_then_the_built_in_ones_it_keeps() {
    let plain = Setup::new("links-built-in", SERVE);
    let built_in = plain.priory(&["links", &plain.factory(), "--json"]);
    succeeded(&built_in);
    let github = json!({ "pattern": r"\B#(\d+)\b", "url": "https://github.com/{repo}/issues/$1" });
    assert_eq!(
        serde_json::from_slice::<Value>(&built_in.stdout).unwrap(),
        json!({ "links": [github] })
    );

    let settings = format!(
        "{SERVE}\n[links]\n'\\b([A-Z]{{2,5}}-\\d+)\\b' = \"https://linear.app/acme/issue/$1\"\n'\\B#(\\d+)\\b' = \"https://github.com/acme/app/issues/$1\"\n"
    );
    let mut setup = Setup::new("links", &settings);
    let address = setup.start(&["serve", &setup.factory()]);

    let links = api(&address, "/api/links");

    assert_eq!(
        links,
        json!({ "links": [
            { "pattern": r"\b([A-Z]{2,5}-\d+)\b", "url": "https://linear.app/acme/issue/$1" },
            { "pattern": r"\B#(\d+)\b", "url": "https://github.com/acme/app/issues/$1" },
        ] })
    );
    let cli = setup.priory(&["links", &setup.factory(), "--json"]);
    succeeded(&cli);
    assert_eq!(serde_json::from_slice::<Value>(&cli.stdout).unwrap(), links);
}

#[test]
fn a_bulk_hand_over_with_no_daemon_sends_nothing_and_lists_every_ask_as_unsent() {
    let mut setup = Setup::new("handovers-no-daemon", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["serve", &setup.factory()]);
    let asks = json!([{ "id": 1, "revision": 2 }, { "id": 2, "revision": 1 }]);

    let (status, reply) = post(
        &address,
        "/api/handovers",
        "",
        &json!({ "asks": asks }).to_string(),
    );
    let blank = post(
        &address,
        "/api/handovers",
        "",
        &json!({ "asks": asks, "person": " " }).to_string(),
    );
    let blank_one = post(
        &address,
        "/api/asks/1/handover",
        "",
        r#"{"revision": 2, "person": ""}"#,
    );

    assert_eq!(status, 200, "{reply}");
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(
        reply,
        json!({ "handed": [], "refused": [], "unknown": [], "unsent": [1, 2] })
    );
    assert_eq!(blank.0, 400, "{}", blank.1);
    assert_eq!(blank_one.0, 400, "{}", blank_one.1);
}
