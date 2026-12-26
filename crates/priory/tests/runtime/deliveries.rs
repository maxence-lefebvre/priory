use super::*;

#[test]
fn an_answered_outside_ask_runs_the_deliver_command_once_with_its_name_revision_session_and_answer()
{
    let mut setup = delivering("deliver-once", "exit 0");
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);

    let answered = setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "ship"]);

    assert!(answered.status.success(), "{answered:?}");
    let done = delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "delivered"
    });
    assert_eq!(done["tries"], 1);
    assert_eq!(
        delivered(&setup),
        [["cache.ship", "1", "cache-worker", "answered", "ship"]]
    );
}

#[test]
fn deliver_runs_the_command_of_a_relative_factory_folder() {
    let mut setup = delivering("deliver-relative", "exit 0");
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    setup.start_on(exe, &[], Path::new("factory"));
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);

    setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "ship"]);

    let done = delivery(&setup, "cache.ship", |delivery| {
        ["delivered", "failed"].contains(&delivery["state"].as_str().unwrap_or_default())
    });
    assert_eq!(
        (&done["state"], &done["tries"]),
        (&"delivered".into(), &1.into())
    );
}

#[test]
fn a_failing_deliver_command_is_retried_with_a_backoff_then_its_failure_shows_on_the_desk() {
    let mut setup = delivering("deliver-fails", "echo 'hc is down' >&2; exit 3");
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);
    let started = Instant::now();

    setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "ship"]);

    let failed = delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "failed"
    });
    assert_eq!(failed["tries"], 5);
    assert_eq!(failed["error"], "exit 3: hc is down");
    assert_eq!(delivered(&setup).len(), 5);
    assert!(
        started.elapsed() >= Duration::from_secs(15),
        "{:?}",
        started.elapsed()
    );
    let desk = setup.rows("desk");
    let item = desk.iter().find(|item| item[1] == "delivery").unwrap();
    assert_eq!(
        [&item[2], &item[5]],
        [
            "cache.ship",
            "the answer did not reach cache-worker after 5 tries: exit 3: hc is down"
        ]
    );
}

#[test]
fn a_failed_delivery_can_be_cleared_from_the_desk_then_retried() {
    let mut setup = delivering(
        "deliver-retry",
        "[ -e \"$FAKE_DIR/up\" ] || { echo 'hc is down' >&2; exit 3; }",
    );
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);
    setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "ship"]);
    delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "failed"
    });
    let early = setup.priory(&["deliver", "cache.ship", "--retry", "--clear"]);
    assert!(!early.status.success(), "{early:?}");

    let cleared = setup.priory(&["deliver", "cache.ship", "--clear"]);

    assert_eq!(
        String::from_utf8_lossy(&cleared.stdout),
        "the delivery of cache.ship is cleared from the desk\n"
    );
    assert!(setup.rows("desk").iter().all(|item| item[1] != "delivery"));
    let failed = delivery(&setup, "cache.ship", |_| true);
    assert_eq!(failed["state"], "failed");
    assert!(failed["cleared"].is_string(), "{failed}");
    fs::write(setup.dir.join("fake/up"), "").unwrap();

    let retried = setup.priory(&["deliver", "cache.ship", "--retry"]);

    assert_eq!(
        String::from_utf8_lossy(&retried.stdout),
        "the delivery of cache.ship is queued again\n"
    );
    let done = delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "delivered"
    });
    assert_eq!(done["tries"], 1);
    assert_eq!(delivered(&setup).len(), 6);
    let again = setup.priory(&["deliver", "cache.ship", "--retry"]);
    assert_eq!(
        String::from_utf8_lossy(&again.stderr),
        "priory deliver: the delivery of cache.ship has not failed\n"
    );
}

#[test]
fn a_failed_delivery_of_an_older_revision_than_the_ask_has_is_not_retried() {
    let mut setup = delivering("deliver-retry-stale", "exit 3");
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);
    setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "ship"]);
    delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "failed"
    });
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "drop"])]);

    let retried = setup.priory(&["deliver", "cache.ship", "--retry"]);

    assert_eq!(
        String::from_utf8_lossy(&retried.stderr),
        "priory deliver: the failed delivery of cache.ship is of revision 1, and the ask is at revision 2 now: answer it again\n"
    );
    assert_eq!(delivery(&setup, "cache.ship", |_| true)["state"], "failed");
}

#[test]
fn a_daemon_restarted_while_a_delivery_runs_waits_for_that_command_and_delivers_once() {
    let mut setup = delivering(
        "deliver-restart",
        "while [ ! -e \"$FAKE_DIR/go\" ]; do sleep 0.05; done",
    );
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);
    setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "ship"]);
    delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "running"
    });
    setup.written("fake/deliver.log");
    // The command runs before the daemon stores its pid: a crash before that fails the delivery.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let pid = rusqlite::Connection::open(setup.dir.join("priory.db")).and_then(|db| {
            db.query_row("SELECT pid FROM deliveries", [], |row| {
                row.get::<_, Option<u32>>(0)
            })
        });
        if pid.as_ref().is_ok_and(Option::is_some) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the pid was never stored: {pid:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    setup.crash();
    setup.start();
    listening(&setup);
    fs::write(setup.dir.join("fake/go"), "").unwrap();

    let done = delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "delivered"
    });
    assert_eq!(done["tries"], 1);
    assert_eq!(delivered(&setup).len(), 1);
}

#[test]
fn a_retried_delivery_goes_to_the_session_that_asked_even_after_the_ask_changed() {
    let mut setup = delivering(
        "deliver-session",
        "[ -e \"$FAKE_DIR/failed\" ] || { touch \"$FAKE_DIR/failed\"; exit 3; }",
    );
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);
    setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "ship"]);
    setup.written("fake/deliver.log");

    let moved = fleet_ask(&["ship", "wait"]).replace("cache-worker", "other-worker");
    setup.priory(&["ask", "cache.ship", &moved]);

    delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "delivered"
    });
    let sessions: Vec<String> = delivered(&setup)
        .into_iter()
        .map(|call| call[2].clone())
        .collect();
    assert_eq!(sessions, ["cache-worker", "cache-worker"]);
    assert_eq!(answerers(&setup), ["person", "person"]);
}

#[test]
fn a_delivery_names_the_session_or_person_that_answered_or_dismissed_the_ask() {
    let mut setup = delivering("deliver-answerer", "exit 0");
    setup.start();
    listening(&setup);
    let asker = [
        ("HC_TERMINAL_ID", "t9"),
        ("CLAUDE_CODE_SESSION_ID", "8f3c2a10"),
    ];
    let other = [
        ("HC_TERMINAL_ID", "t8"),
        ("CLAUDE_CODE_SESSION_ID", "77aa0001"),
    ];
    for id in ["cache.ship", "cache.test", "cache.lint"] {
        let (text, failed) = setup.outside_call(&asker, "ask", mcp_ask(id, &["ship", "wait"]));
        assert!(!failed, "{text}");
    }

    let (answered, failed) = setup.outside_call(
        &other,
        "answer",
        json!({"ask": "cache.ship", "revision": 1, "answer": "ship"}),
    );
    assert!(!failed, "{answered}");
    delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "delivered"
    });
    let (dismissed, failed) = setup.outside_call(
        &other,
        "dismiss",
        json!({"ask": "cache.test", "revision": 1}),
    );
    assert!(!failed, "{dismissed}");
    delivery(&setup, "cache.test", |delivery| {
        delivery["state"] == "delivered"
    });
    setup.priory(&["dismiss", "--expected", "1", "cache.lint"]);
    delivery(&setup, "cache.lint", |delivery| {
        delivery["state"] == "delivered"
    });

    let calls: Vec<(String, String)> = delivered(&setup)
        .into_iter()
        .map(|call| (call[0].clone(), call[3].clone()))
        .zip(answerers(&setup))
        .map(|((id, state), by)| (format!("{id} {state}"), by))
        .collect();
    assert_eq!(
        calls,
        [
            (
                "cache.ship answered".to_owned(),
                "session:t8 77aa0001".to_owned()
            ),
            (
                "cache.test dismissed".to_owned(),
                "session:t8 77aa0001".to_owned()
            ),
            ("cache.lint dismissed".to_owned(), "person".to_owned()),
        ]
    );
}

#[test]
fn without_a_deliver_command_an_outside_answer_is_only_stored() {
    let mut setup = Setup::new("deliver-none");
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);

    setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "ship"]);

    let output = setup.priory(&["asks", "--json"]);
    let asks: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let ask = &asks["asks"][0];
    assert_eq!([&ask["state"], &ask["answer"]], ["answered", "ship"]);
    assert_eq!(ask.get("delivery"), Some(&serde_json::Value::Null));
}

#[test]
fn an_answer_with_shell_metacharacters_reaches_the_deliver_command_unchanged() {
    let mut setup = delivering("deliver-quoting", "exit 0");
    setup.start();
    listening(&setup);
    let session = "worker'; touch \"$FAKE_DIR/pwned\" #";
    let ask = fleet_ask(&[]).replace("cache-worker", &session.replace('"', "\\\""));
    setup.priory(&["ask", "cache.ship", &ask]);
    let answer = "ship it; $(touch pwned) `id` \"quoted\" 'single' $HOME *\nand a second line\\";

    setup.priory(&["answer", "--expected", "1", "--", "cache.ship", answer]);

    delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "delivered"
    });
    assert_eq!(
        delivered(&setup),
        [["cache.ship", "1", session, "answered", answer]]
    );
    assert!(!setup.dir.join("fake/pwned").exists());
}

#[test]
fn a_dismissed_outside_ask_is_delivered_as_dismissed_with_no_answer() {
    let mut setup = delivering("deliver-dismiss", "exit 0");
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);

    let dismissed = setup.priory(&["dismiss", "cache.ship"]);

    assert!(dismissed.status.success(), "{dismissed:?}");
    delivery(&setup, "cache.ship", |delivery| {
        delivery["state"] == "delivered"
    });
    assert_eq!(
        delivered(&setup),
        [["cache.ship", "1", "cache-worker", "dismissed", ""]]
    );
}

#[test]
fn an_outside_ask_without_a_session_records_the_hc_terminal_and_claude_session_that_asked() {
    let setup = Setup::new("ask-session");
    let ask = |json: &str| {
        setup
            .command(env!("CARGO_BIN_EXE_priory"))
            .args(["ask", "cache.ship", json])
            .env("HC_TERMINAL_ID", "t9")
            .env("CLAUDE_CODE_SESSION_ID", "8f3c2a10")
            .output()
            .unwrap()
    };

    let asked = ask(r#"{"title": "Ship?"}"#);
    assert!(asked.status.success(), "{asked:?}");
    assert_eq!(setup.rows("asks")[0][15], "t9 8f3c2a10");

    ask(r#"{"title": "Ship?", "session": "cache-worker"}"#);
    assert_eq!(setup.rows("asks")[0][15], "cache-worker");
}
