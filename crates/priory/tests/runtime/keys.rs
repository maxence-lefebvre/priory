use super::*;

/// Takes the keyboard of run 1 and returns the grant's secret.
fn take_keyboard(address: &str) -> String {
    take_keyboard_as(address, "")["secret"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The grant `take_keyboard` gets, sent with the `extra` headers.
fn take_keyboard_as(address: &str, extra: &str) -> serde_json::Value {
    let (status, grant) = http(address, "POST", "/api/runs/1/keyboard", extra, "{}");
    assert_eq!(status, 200, "{grant}");
    serde_json::from_str(&grant).unwrap()
}

/// How many times the screen of run 1 shows `text`, once it shows it `times` times.
fn on_screen(address: &str, text: &str, times: usize) -> usize {
    let screen = screen_once(address, |screen| {
        screen["lines"].to_string().matches(text).count() >= times
    });
    screen["lines"].to_string().matches(text).count()
}

#[test]
fn keys_type_text_as_text_and_send_a_listed_key_as_that_key() {
    let (_setup, mut server, address) = Setup::typing("keys-text");
    let secret = take_keyboard(&address);
    let text = "a; -t =other ünïcödé 漢字 C-c";

    let (status, typed) = post(
        &address,
        "/api/runs/1/keys",
        json!({ "secret": secret, "request": "r1", "text": text }),
    );
    assert_eq!(
        (status, &typed["outcome"]),
        (200, &json!("sent")),
        "{typed}"
    );
    let (status, pressed) = post(
        &address,
        "/api/runs/1/keys",
        json!({ "secret": secret, "request": "r2", "key": "Enter" }),
    );
    assert_eq!(
        (status, &pressed["outcome"]),
        (200, &json!("sent")),
        "{pressed}"
    );

    // `cat` echoes the line as typed, then prints it back once Enter ends it.
    assert_eq!(on_screen(&address, text, 2), 2);
    assert_eq!(screen_once(&address, |_| true)["keyboard"], json!(true));
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn keys_refuse_a_control_character_in_text_and_a_key_off_the_list_and_send_nothing() {
    let (setup, mut server, address) = Setup::typing("keys-refused");
    let secret = take_keyboard(&address);

    for text in ["a\nb", "\u{1b}[A", "a\tb", "\u{7f}", "\u{85}", "\r", ""] {
        let (status, refused) = keys(&address, &secret, "t", json!({ "text": text }));
        assert_eq!(status, 400, "{text:?}: {refused}");
    }
    for key in ["F1", "Enter; kill-server", "-t", "enter"] {
        let (status, refused) = keys(&address, &secret, "k", json!({ "key": key }));
        assert_eq!(status, 400, "{key:?}: {refused}");
    }
    let both = keys(
        &address,
        &secret,
        "b",
        json!({ "text": "a", "key": "Enter" }),
    );
    let long = keys(&address, &secret, "l", json!({ "text": "x".repeat(1025) }));
    assert_eq!((both.0, long.0), (400, 400));
    let (status, sent) = keys(&address, &secret, "ok", json!({ "text": "only this" }));
    assert_eq!((status, &sent["outcome"]), (200, &json!("sent")));
    assert_eq!(on_screen(&address, "only this", 1), 1);
    let kinds: Vec<_> = setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.terminal.keys")
        .map(|record| {
            (
                record["data"]["input"].clone(),
                record["data"]["length"].clone(),
            )
        })
        .collect();
    assert_eq!(kinds, [(json!("text"), json!(9))]);
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn a_repeated_request_id_gets_the_first_outcome_and_sends_nothing() {
    let (setup, mut server, address) = Setup::typing("keys-repeat");
    let secret = take_keyboard(&address);

    let first = keys(&address, &secret, "same", json!({ "text": "once" }));
    let again = keys(&address, &secret, "same", json!({ "text": "twice" }));
    let other = keys(&address, &secret, "other", json!({ "text": "-again" }));

    assert_eq!(first, (200, json!({ "outcome": "sent" })));
    assert_eq!(again, (200, json!({ "outcome": "sent", "repeated": true })));
    assert_eq!(other.0, 200);
    assert_eq!(on_screen(&address, "once-again", 1), 1);
    assert_eq!(on_screen(&address, "twice", 0), 0);
    let sent = setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.terminal.keys")
        .count();
    assert_eq!(sent, 2);
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn a_request_a_crash_cut_before_its_outcome_is_uncertain_and_never_sent_again() {
    let (mut setup, mut server, address) = Setup::typing("keys-crash");
    let secret = take_keyboard(&address);
    setup.crash();
    // What a crash between the stored request and its send leaves behind.
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute(
            "INSERT INTO keyboard_keys (grant_id, request, input, length) VALUES (1, 'cut', 'text', 4)",
            [],
        )
        .unwrap();
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("TEST_TOKEN", SERVE_TOKEN)],
    );
    answering(&address);

    // A repeated request id sends nothing, so a reply lost to serve's timeout is asked again.
    let deadline = Instant::now() + Duration::from_secs(60);
    let (status, repeated) = loop {
        let reply = keys(&address, &secret, "cut", json!({ "text": "lost" }));
        if reply.0 != 504 || Instant::now() > deadline {
            break reply;
        }
    };
    assert_eq!(
        (status, repeated),
        (200, json!({ "outcome": "uncertain", "repeated": true }))
    );
    let records: Vec<_> = setup
        .trace()
        .into_iter()
        .filter(|record| record["type"] == "factory.terminal.keys")
        .map(|record| {
            (
                record["data"]["request"].clone(),
                record["data"]["outcome"].clone(),
            )
        })
        .collect();
    assert_eq!(records, [(json!("cut"), json!("uncertain"))]);
    assert_eq!(on_screen(&address, "lost", 0), 0);
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn an_expired_returned_or_replaced_grant_is_refused_and_each_end_is_recorded() {
    let (setup, mut server, address) = Setup::typing("keys-ended");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();

    let expired = take_keyboard(&address);
    db.execute(
        "UPDATE keyboard_grants SET ends = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 second')",
        [],
    )
    .unwrap();
    let (status, refused) = keys(&address, &expired, "a", json!({ "text": "zz-refused" }));
    assert_eq!(status, 403, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("(expired)"),
        "{refused}"
    );

    let returned = take_keyboard(&address);
    let (status, _) = post(
        &address,
        "/api/runs/1/keyboard/return",
        json!({ "secret": returned }),
    );
    assert_eq!(status, 200);
    assert_eq!(
        keys(&address, &returned, "b", json!({ "text": "zz-refused" })).0,
        403
    );
    let again = post(
        &address,
        "/api/runs/1/keyboard/return",
        json!({ "secret": returned }),
    );
    assert_eq!(again.0, 403);

    let replaced = take_keyboard(&address);
    let current = take_keyboard(&address);
    assert_eq!(
        keys(&address, &replaced, "c", json!({ "text": "zz-refused" })).0,
        403
    );
    assert_eq!(
        keys(&address, &current, "d", json!({ "text": "zz-typed" })).0,
        200
    );
    let wrong = keys(
        &address,
        "not-a-secret",
        "e",
        json!({ "text": "zz-refused" }),
    );
    assert_eq!(wrong.0, 403);

    let trace = setup.trace();
    let of = |kind: &str| -> Vec<serde_json::Value> {
        trace
            .iter()
            .filter(|record| record["type"] == kind)
            .map(|record| record["data"].clone())
            .collect()
    };
    let reasons: Vec<_> = of("factory.terminal.returned")
        .iter()
        .map(|data| (data["grant"].clone(), data["reason"].clone()))
        .collect();
    assert_eq!(
        reasons,
        [
            (json!("1"), json!("expired")),
            (json!("2"), json!("returned")),
            (json!("3"), json!("replaced")),
        ]
    );
    let taken = of("factory.terminal.taken");
    assert_eq!(taken.len(), 4);
    assert_eq!(
        (&taken[0]["run"], &taken[0]["task"]),
        (&json!("1"), &json!("1"))
    );
    assert!(taken[0]["ends"].is_string(), "{}", taken[0]);
    assert_eq!(on_screen(&address, "zz-typed", 1), 1);
    assert_eq!(on_screen(&address, "zz-refused", 0), 0);
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn a_run_carried_into_the_next_step_keeps_its_keyboard_grant_and_its_prompt_waits_for_it() {
    let mut setup = Setup::with_workflow("keys-carried", STEPS);
    setup.calls(&[result("ready")]);
    setup.hold("hold-call");
    let (mut server, address) = serving(&setup, TYPE, &[("TEST_TOKEN", SERVE_TOKEN)]);
    setup.publish(&requested(42));
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("TEST_TOKEN", SERVE_TOKEN)],
    );
    setup.written("fake/submitted");
    let secret = take_keyboard(&address);

    setup.release("hold-call");
    let runs = setup.until("runs", |rows| rows.len() == 2);

    assert_eq!(runs[0][7], "moved");
    let grants: (i64, Option<String>) = rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row("SELECT run, why FROM keyboard_grants", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(grants, (2, None));
    assert_eq!(setup.rows("outbox")[1][3], "queued");
    assert_eq!(setup.typed().len(), 1);
    // A page that still draws run 1 reaches the grant on the same pane.
    let (status, _) = post(
        &address,
        "/api/runs/1/keyboard/return",
        json!({ "secret": secret }),
    );
    assert_eq!(status, 200);
    setup.until("outbox", |rows| rows[1][3] == "confirmed");
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn the_outbox_types_nothing_into_a_run_whose_keyboard_a_person_holds() {
    let (setup, mut server, address) = Setup::typing("keys-outbox");
    let secret = take_keyboard(&address);
    // An idle run with no prompt in flight, as a nudge the restart replayed may have left one.
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute_batch(
            "UPDATE runs SET idle = 1 WHERE id = 1; UPDATE outbox SET state = 'confirmed';",
        )
        .unwrap();
    let said = setup.priory(&["say", "1", "hello from the desk"]);
    assert!(said.status.success(), "{said:?}");

    std::thread::sleep(Duration::from_secs(3));
    let queued = setup.rows("outbox");
    assert_eq!(queued.last().unwrap()[3], "queued", "{queued:?}");

    let (status, _) = post(
        &address,
        "/api/runs/1/keyboard/return",
        json!({ "secret": secret }),
    );
    assert_eq!(status, 200);
    setup.until("outbox", |rows| rows.last().unwrap()[3] != "queued");
    screen_once(&address, |screen| {
        screen["lines"].to_string().contains("hello from the desk")
    });
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn a_pasted_prompts_enter_waits_while_a_person_holds_the_keyboard() {
    let (setup, mut server, address) = Setup::typing("keys-enter");
    // As a `Stop` leaves the run, which the killed agent may not have sent.
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute_batch(
            "UPDATE runs SET idle = 1, turn = NULL WHERE id = 1; UPDATE outbox SET state = 'confirmed';",
        )
        .unwrap();
    let said = setup.priory(&["say", "1", "hello"]);
    assert!(said.status.success(), "{said:?}");
    setup.until("outbox", |rows| rows.last().unwrap()[3] == "attempted");

    let secret = take_keyboard(&address);
    let typed = keys(&address, &secret, "a", json!({ "text": "zz-mine" }));
    assert_eq!(typed.0, 200, "{typed:?}");
    // Past the second Enter, 5 s after the first: `cat` prints a line back once Enter ends it.
    std::thread::sleep(Duration::from_secs(7));
    assert_eq!(on_screen(&address, "zz-mine", 1), 1);

    let (status, _) = post(
        &address,
        "/api/runs/1/keyboard/return",
        json!({ "secret": secret }),
    );
    assert_eq!(status, 200);
    assert_eq!(on_screen(&address, "zz-mine", 2), 2);
    server.kill().unwrap();
    server.wait().unwrap();
}

#[test]
fn every_keys_endpoint_is_404_unless_the_terminal_types_and_behind_the_token_and_origin() {
    let (mut setup, mut server, address) = Setup::typing("keys-gated");
    let secret = take_keyboard(&address);
    let paths = [
        ("/api/runs/1/keyboard", json!({ "revision": 0 })),
        ("/api/runs/1/keyboard/return", json!({ "secret": secret })),
        (
            "/api/runs/1/keys",
            json!({ "secret": secret, "request": "r", "text": "x" }),
        ),
    ];
    for (path, body) in &paths {
        let body = body.to_string();
        let no_token = http(
            &address,
            "POST",
            path,
            "Authorization: Bearer nope\r\n",
            &body,
        );
        let foreign = http(
            &address,
            "POST",
            path,
            "Origin: http://evil.example\r\n",
            &body,
        );
        assert_eq!((no_token.0, foreign.0), (401, 403), "{path}");
    }
    server.kill().unwrap();
    server.wait().unwrap();

    for terminal in ["watch", "off"] {
        let factory = setup.dir.join("factory/factory.toml");
        let settings = fs::read_to_string(&factory).unwrap();
        let start = settings.find("[serve]").unwrap();
        fs::write(&factory, &settings[..start]).unwrap();
        let serve = format!("{WATCH}terminal = \"{terminal}\"\n");
        let (mut server, address) = serving(&setup, &serve, &[("TEST_TOKEN", SERVE_TOKEN)]);
        for (path, body) in &paths {
            for method in ["POST", "GET", "PUT"] {
                let body = if method == "POST" {
                    body.to_string()
                } else {
                    String::new()
                };
                let status = http(&address, method, path, "", &body).0;
                assert_eq!(status, 404, "{terminal} {method} {path}");
            }
        }
        server.kill().unwrap();
        server.wait().unwrap();
    }

    // The daemon reads its own factory: no longer "type", it ends the open grant.
    setup.crash();
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("TEST_TOKEN", SERVE_TOKEN)],
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let returned: Vec<_> = setup
            .trace()
            .into_iter()
            .filter(|record| record["type"] == "factory.terminal.returned")
            .map(|record| record["data"]["reason"].clone())
            .collect();
        if !returned.is_empty() {
            assert_eq!(returned, [json!("terminal not \"type\"")]);
            break;
        }
        assert!(Instant::now() < deadline, "the daemon kept the grant");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn taking_the_keyboard_records_its_label_and_no_record_or_log_holds_the_secret() {
    let (setup, mut server, address) = Setup::typing("keys-secret");
    let desk = http(&address, "GET", "/api/desk", "", "").1;
    let revision = serde_json::from_str::<serde_json::Value>(&desk).unwrap()["revision"].clone();
    // Writes elsewhere move the state's revision; a run's keyboard does not wait for them.
    let behind = post(
        &address,
        "/api/runs/1/keyboard",
        json!({ "revision": revision.as_i64().unwrap() - 1 }),
    );
    assert_eq!(behind.0, 200, "{}", behind.1);
    let grant = take_keyboard_as(
        &address,
        &format!("User-Agent: {}\r\n", "Phone ".repeat(20)),
    );
    let secret = grant["secret"].as_str().unwrap();
    assert_eq!(secret.len(), 32);
    let pressed = keys(&address, secret, "r", json!({ "key": "C-c" }));
    assert_eq!(pressed, (200, json!({ "outcome": "sent" })));
    // A line serve would never build, holding typed text: the daemon refuses it without logging it.
    let mut socket = std::os::unix::net::UnixStream::connect(setup.socket()).unwrap();
    let malformed = json!({ "keys": { "run": 1, "hash": "h", "request": "m",
        "input": { "text": "typed-pass-sentinel" }, "extra": 1 } });
    std::io::Write::write_all(&mut socket, format!("{malformed}\n").as_bytes()).unwrap();
    let mut reply = String::new();
    std::io::Read::read_to_string(&mut socket, &mut reply).unwrap();
    assert!(reply.contains("unreadable line"), "{reply}");
    let missing = post(
        &address,
        "/api/runs/9/keyboard",
        json!({ "revision": revision }),
    );
    assert_eq!(missing.0, 404);

    let taken = setup
        .trace()
        .into_iter()
        .find(|record| {
            record["type"] == "factory.terminal.taken"
                && record["data"]["grant"] == json!(grant["grant"].to_string())
        })
        .unwrap();
    assert_eq!(taken["data"]["label"], json!("Phone ".repeat(11)[..64]));
    assert_eq!(taken["data"]["grant"], json!(grant["grant"].to_string()));
    let db = fs::read(setup.dir.join("priory.db")).unwrap();
    let wal = fs::read(setup.dir.join("priory.db-wal")).unwrap_or_default();
    let daemon_log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(!daemon_log.contains("typed-pass-sentinel"), "{daemon_log}");
    let logs = [
        daemon_log,
        fs::read_to_string(setup.dir.join("serve.log")).unwrap(),
        String::from_utf8_lossy(&db).into_owned(),
        String::from_utf8_lossy(&wal).into_owned(),
        setup.trace().iter().map(ToString::to_string).collect(),
    ];
    for log in logs {
        assert!(!log.contains(secret));
    }
    server.kill().unwrap();
    server.wait().unwrap();
}
