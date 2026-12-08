use super::*;

#[test]
fn an_answer_through_the_endpoint_wakes_the_task_as_priory_answer_does() {
    let mut setup = Setup::new("web-answer", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["daemon", &setup.factory()]);
    let (status, body) = post(
        &address,
        "/api/asks/1/answer",
        "",
        r#"{"text": " ", "revision": 2}"#,
    );
    assert_eq!(status, 422, "{body}");
    assert!(body.contains("ask 1 takes no blank answer"), "{body}");

    let (status, body) = post(
        &address,
        "/api/asks/1/answer",
        "",
        r#"{"option": "left", "revision": 2}"#,
    );

    assert_eq!(status, 200, "{body}");
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["ok"], "ask 1 answered");
    let ask = setup.ask();
    assert_eq!([&ask["state"], &ask["answer"]], ["answered", "left"]);
    assert_eq!(
        [&body["ask"]["state"], &body["ask"]["answer"]],
        ["answered", "left"]
    );
    let prompt: String = setup
        .db()
        .query_row(
            "SELECT text FROM outbox WHERE task = 1 ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        prompt.starts_with("Answer to ask 1 (revision 2): left"),
        "{prompt}"
    );
}

#[test]
fn a_resent_answer_gets_the_first_reply_and_applies_once_also_after_a_restart() {
    let mut setup = Setup::new("web-resend", SERVE);
    setup.asleep_on_ask();
    // A written answer to a hold's ask leaves it open, so a resend would queue its text twice.
    setup
        .db()
        .execute_batch(
            "INSERT INTO holds (task, reason, kind, target, resume, ask)
             VALUES (1, 'b', 'person', 2, 'ready', 1)",
        )
        .unwrap();
    let call = "0a1b2c3d-0000-4000-8000-000000000001";
    let body = json!({ "text": "use the new schema", "revision": 2, "call": call }).to_string();
    let address = setup.start(&["daemon", &setup.factory()]);

    let first = post(&address, "/api/asks/1/answer", "", &body);
    let resent = post(&address, "/api/asks/1/answer", "", &body);
    setup.server_log();
    let address = setup.start(&["daemon", &setup.factory()]);
    let restarted = post(&address, "/api/asks/1/answer", "", &body);
    let other = post(
        &address,
        "/api/asks/1/answer",
        "",
        &json!({ "text": "no", "revision": 2, "call": call }).to_string(),
    );

    assert_eq!(first.0, 200, "{}", first.1);
    let said = |reply: &str| serde_json::from_str::<Value>(reply).unwrap()["ok"].clone();
    assert_eq!((resent.0, said(&resent.1)), (200, said(&first.1)));
    assert_eq!((restarted.0, said(&restarted.1)), (200, said(&first.1)));
    assert_eq!(other.0, 422, "{}", other.1);
    let queued: i64 = setup
        .db()
        .query_row(
            "SELECT count(*) FROM outbox WHERE text LIKE '%use the new schema%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(queued, 1);
    let bad = r#"{"text": "x", "revision": 2, "call": "not an id"}"#;
    assert_eq!(post(&address, "/api/asks/1/answer", "", bad).0, 400);
}

#[test]
fn a_listing_the_client_holds_gets_304_with_the_new_revision() {
    let mut setup = Setup::new("unchanged", SERVE);
    setup.seed();
    let address = setup.start(&["serve", &setup.factory()]);
    let read = |tag: &str| {
        let mut stream = TcpStream::connect(&address).unwrap();
        let head = format!(
            "GET /api/asks HTTP/1.1\r\nAuthorization: Bearer {TOKEN}\r\nIf-None-Match: {tag}\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    };
    let header = |response: &str, name: &str| {
        let line = response.lines().find(|line| line.starts_with(name));
        line.unwrap_or_default()[name.len()..].trim().to_owned()
    };
    let first = read("\"other\"");
    assert!(first.starts_with("HTTP/1.1 200"), "{first}");
    let tag = header(&first, "ETag:");
    let revision = api(&address, "/api/asks")["revision"].as_i64().unwrap();

    // Another row moves the revision, and no ask.
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    setup
        .db()
        .execute("UPDATE inbox SET read = 'x'", [])
        .unwrap();
    let same = read(&tag);
    setup
        .db()
        .execute("UPDATE asks SET question = 'Which?' WHERE id = 1", [])
        .unwrap();
    let changed = read(&tag);

    assert!(same.starts_with("HTTP/1.1 304 Not Modified"), "{same}");
    assert!(same.ends_with("\r\n\r\n"), "{same}");
    let moved: i64 = header(&same, "Priory-Revision:").parse().unwrap();
    assert!(moved > revision, "{moved} after {revision}");
    assert!(changed.starts_with("HTTP/1.1 200"), "{changed}");
    assert!(changed.contains("Which?"), "{changed}");
}

#[test]
fn an_answer_is_stored_while_slow_listing_reads_and_long_polls_wait() {
    let mut setup = Setup::new("web-busy", SERVE);
    setup.asleep_on_ask();
    // Enough asks that each read of all of them is slow, as a long inbox makes it.
    setup
        .db()
        .execute_batch(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1500)
             INSERT INTO asks (kind, name, question, options, text)
             SELECT 'outside', 'bulk-' || i, 'q', '[\"yes\"]', printf('%.*c', 4000, 't') FROM n",
        )
        .unwrap();
    let address = setup.start(&["daemon", &setup.factory()]);
    let revision = api(&address, "/api/tasks")["revision"].as_i64().unwrap();
    let started = Instant::now();
    assert_eq!(get(&address, "/api/asks?all=1", Some(TOKEN)).0, 200);
    let alone = started.elapsed();
    let timed = |path: String| {
        let address = address.clone();
        std::thread::spawn(move || get(&address, &path, Some(TOKEN)).0)
    };
    // Reads several times over every worker but the writers.
    let reads: Vec<_> = (0..40)
        .map(|_| timed("/api/asks?all=1".to_owned()))
        .collect();
    let polls: Vec<_> = (0..16)
        .map(|_| timed(format!("/api/events?since={revision}&timeout=25")))
        .collect();
    std::thread::sleep(Duration::from_millis(100));

    let body = r#"{"option": "left", "revision": 2}"#;
    let started = Instant::now();
    let (status, reply) = post(&address, "/api/asks/1/answer", "", body);
    let answered = started.elapsed();

    assert_eq!(status, 200, "{reply}");
    assert_eq!(setup.ask()["state"], "answered");
    // A slow runner may give a read 503 after its 10 s wait for a worker: reads degrade first.
    for read in reads {
        assert!([200, 503].contains(&read.join().unwrap()));
    }
    // Behind the reads, the answer would wait for rounds of them.
    assert!(
        answered < alone * 2,
        "answered in {answered:?}, a read alone took {alone:?}"
    );
    for poll in polls {
        assert_eq!(poll.join().unwrap(), 200);
    }
}

#[test]
fn an_answer_that_runs_a_command_needs_run_true_and_the_ask_then_shows_what_it_ran() {
    let mut setup = Setup::new("web-command", SERVE);
    setup.asleep_on_ask();
    let command = json!({
        "argv": ["sh", "-c", "echo ran >> ran.log; echo shipped"],
        "target": "worktree",
        "dir": setup.dir,
        "runs": ["left"],
    });
    setup
        .db()
        .execute(
            "UPDATE asks SET command = ?1 WHERE id = 1",
            [command.to_string()],
        )
        .unwrap();
    let address = setup.start(&["daemon", &setup.factory()]);
    let answer = |body: &str| post(&address, "/api/asks/1/answer", "", body);

    let (unconfirmed, refusal) = answer(r#"{"option": "left", "revision": 2}"#);
    let (status, body) = answer(r#"{"option": "left", "revision": 2, "run": true}"#);

    assert_eq!(unconfirmed, 422, "{refusal}");
    let shown = r#"["sh","-c","echo ran >> ran.log; echo shipped"]"#;
    let dir = setup.dir.display();
    assert_eq!(
        serde_json::from_str::<Value>(&refusal).unwrap()["error"],
        format!(
            "ask 1 runs {shown} in {dir} (target worktree), bound to revision 2, when answered \"left\": answer again with --run to run it"
        )
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["ok"],
        format!("ask 1 answered: running {shown} in {dir}")
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while setup.ask()["ran"]["status"] == "running" {
        assert!(std::time::Instant::now() < deadline, "{}", setup.ask());
        std::thread::sleep(Duration::from_millis(50));
    }
    let ask = setup.ask();
    assert_eq!(
        ask["command"]["argv"][2],
        "echo ran >> ran.log; echo shipped"
    );
    assert_eq!(
        ask["ran"],
        json!({ "status": "done", "revision": 2, "error": null, "stdout": "shipped", "stderr": "" })
    );
    assert_eq!(
        fs::read_to_string(setup.dir.join("ran.log")).unwrap(),
        "ran\n"
    );
}

#[test]
fn a_stale_revision_gets_409_with_the_current_ask_and_changes_only_its_refused_answers() {
    let mut setup = Setup::new("web-stale", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["daemon", &setup.factory()]);
    let before = setup.ask();

    let (status, body) = post(
        &address,
        "/api/asks/1/answer",
        "",
        r#"{"option": "left", "revision": 1}"#,
    );

    assert_eq!(status, 409, "{body}");
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["error"], "ask 1 is at revision 2, not 1");
    let mut after = setup.ask();
    assert_eq!(body["ask"], after);
    let refused = after["refused"].take();
    assert_eq!(refused[0]["answer"], "left");
    assert_eq!(refused[0]["by"], "serve");
    assert_eq!(refused.as_array().unwrap().len(), 1);
    after["refused"] = before["refused"].clone();
    assert_eq!(after, before);
}

#[test]
fn a_wrong_token_gets_401_and_a_foreign_origin_403_and_neither_changes_anything() {
    let mut setup = Setup::new("web-refused", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["daemon", &setup.factory()]);
    let before = setup.ask();
    let body = r#"{"option": "left", "revision": 2}"#;

    let wrong = raw(
        &address,
        &format!(
            "POST /api/asks/1/answer HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer nope\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    );
    let foreign = post(
        &address,
        "/api/asks/1/answer",
        "Origin: http://evil.example\r\n",
        body,
    );
    let null = post(&address, "/api/asks/1/dismiss", "Origin: null\r\n", body);

    assert_eq!(wrong.0, 401, "{}", wrong.1);
    assert_eq!(foreign.0, 403, "{}", foreign.1);
    assert_eq!(null.0, 403, "{}", null.1);
    assert_eq!(setup.ask(), before);
    let own = post(
        &address,
        "/api/asks/1/answer",
        &format!("Origin: http://{address}\r\n"),
        body,
    );
    assert_eq!(own.0, 200, "{}", own.1);
}

const EXTENSION: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";

#[test]
fn an_extension_origin_writes_only_when_serve_lists_it_and_still_needs_the_token() {
    let listed = format!("{SERVE}extension_origins = [\"{EXTENSION}\"]\n");
    let mut setup = Setup::new("web-extension", &listed);
    setup.asleep_on_ask();
    let address = setup.start(&["daemon", &setup.factory()]);
    let before = setup.ask();
    let body = r#"{"option": "left", "revision": 2}"#;
    let origin = format!("Origin: {EXTENSION}\r\n");

    let other = post(
        &address,
        "/api/asks/1/answer",
        "Origin: chrome-extension://ponmlkjihgfedcbaponmlkjihgfedcba\r\n",
        body,
    );
    let tokenless = raw(
        &address,
        &format!(
            "POST /api/asks/1/answer HTTP/1.1\r\nHost: {address}\r\n{origin}\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    );

    assert_eq!(other.0, 403, "{}", other.1);
    assert_eq!(tokenless.0, 401, "{}", tokenless.1);
    assert_eq!(setup.ask(), before);
    let listed = post(&address, "/api/asks/1/answer", &origin, body);
    assert_eq!(listed.0, 200, "{}", listed.1);
}

#[test]
fn an_extension_origin_cannot_write_when_serve_lists_none() {
    let mut setup = Setup::new("web-extension-unlisted", SERVE);
    setup.asleep_on_ask();
    let address = setup.start(&["daemon", &setup.factory()]);
    let before = setup.ask();

    let (status, body) = post(
        &address,
        "/api/asks/1/answer",
        &format!("Origin: {EXTENSION}\r\n"),
        r#"{"option": "left", "revision": 2}"#,
    );

    assert_eq!(status, 403, "{body}");
    assert_eq!(setup.ask(), before);
}

#[test]
fn check_refuses_an_extension_origin_that_is_not_an_exact_extension_origin() {
    for bad in ["https://github.com", "chrome-extension://abc/", "*"] {
        let setup = Setup::new(
            "extension-check",
            "name = \"demo\"\n\n[serve]\nlisten = \"127.0.0.1:0\"\ntoken_env = \"TEST_TOKEN\"\n",
        );
        fs::write(
            setup.dir.join("factory/factory.toml"),
            format!("name = \"demo\"\n[serve]\nextension_origins = [\"{bad}\"]\n"),
        )
        .unwrap();
        let output = setup.priory(&["check", &setup.factory()]);
        assert!(!output.status.success(), "{bad} passed check");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(&format!(
                "`[serve] extension_origins` {bad} is not a Chromium extension's origin"
            )),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
