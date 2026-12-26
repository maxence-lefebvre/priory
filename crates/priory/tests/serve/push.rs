use super::*;

#[test]
fn the_push_key_endpoint_serves_the_public_key_once_a_daemon_made_the_pair() {
    let mut setup = Setup::new("push-key", SERVE);
    let alone = setup.start(&["serve", &setup.factory()]);
    let before = get(&alone, "/api/push/key", Some(TOKEN));
    let mut server = setup.server.take().unwrap();
    server.kill().unwrap();
    server.wait().unwrap();

    let address = setup.start(&["daemon", &setup.factory()]);
    let (status, body) = get(&address, "/api/push/key", Some(TOKEN));

    assert_eq!(before.0, 503, "{}", before.1);
    assert_eq!(get(&address, "/api/push/key", None).0, 401);
    assert_eq!(status, 200, "{body}");
    let reply: Value = serde_json::from_str(&body).unwrap();
    let key = reply["key"].as_str().unwrap();
    use base64ct::{Base64UrlUnpadded, Encoding};
    let point = Base64UrlUnpadded::decode_vec(key).unwrap();
    assert!(p256::PublicKey::from_sec1_bytes(&point).is_ok(), "{key}");
    assert_eq!(reply.as_object().unwrap().len(), 1, "{body}");
    let private = setup.dir.join("home/push/vapid.key");
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(&private).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let secret = fs::read_to_string(&private).unwrap();
    assert!(!body.contains(secret.trim()));
}

#[test]
fn subscribe_and_unsubscribe_store_and_drop_a_subscription_behind_the_token_and_origin() {
    let mut setup = Setup::new("push-subscribe", SERVE);
    let address = setup.start(&["daemon", &setup.factory()]);
    let (browser, _) = subscription("https://web.push.apple.com/send/abc");
    let body = browser.to_string();
    let stored = |setup: &Setup| -> Vec<String> {
        let db = setup.db();
        let mut rows = db
            .prepare("SELECT endpoint FROM push_subscriptions")
            .unwrap();
        rows.query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };

    let wrong = raw(
        &address,
        &format!(
            "POST /api/push/subscribe HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer nope\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    );
    let foreign = post(
        &address,
        "/api/push/subscribe",
        "Origin: http://evil.example\r\n",
        &body,
    );
    let long = post(
        &address,
        "/api/push/subscribe",
        "",
        &json!({ "endpoint": "a".repeat(16 * 1024) }).to_string(),
    );
    let extra = post(
        &address,
        "/api/push/subscribe",
        "",
        &json!({ "endpoint": "https://web.push.apple.com/x", "keys": browser["keys"], "brief": "x" })
            .to_string(),
    );
    let (plain, _) = subscription("http://web.push.apple.com/send/abc");
    let (local, _) = subscription("https://127.0.0.1/send/abc");
    let insecure = post(&address, "/api/push/subscribe", "", &plain.to_string());
    let loopback = post(&address, "/api/push/subscribe", "", &local.to_string());
    let others: Vec<(u16, String)> = [
        "https://127.1/send/abc",
        "https://intranet.corp.example/send/abc",
        "https://fcm.googleapis.com.evil.example/send/abc",
        "https://user@fcm.googleapis.com/send/abc",
    ]
    .iter()
    .map(|endpoint| {
        post(
            &address,
            "/api/push/subscribe",
            "",
            &subscription(endpoint).0.to_string(),
        )
    })
    .collect();

    assert_eq!(wrong.0, 401, "{}", wrong.1);
    assert_eq!(foreign.0, 403, "{}", foreign.1);
    assert_eq!(long.0, 413, "{}", long.1);
    assert_eq!(extra.0, 400, "{}", extra.1);
    assert_eq!(insecure.0, 422, "{}", insecure.1);
    assert_eq!(loopback.0, 422, "{}", loopback.1);
    for (status, body) in &others {
        assert_eq!(*status, 422, "{body}");
    }
    assert!(stored(&setup).is_empty());

    let own = post(
        &address,
        "/api/push/subscribe",
        &format!("Origin: http://{address}\r\n"),
        &body,
    );
    assert_eq!(own.0, 200, "{}", own.1);
    assert_eq!(stored(&setup), ["https://web.push.apple.com/send/abc"]);

    let gone = post(
        &address,
        "/api/push/unsubscribe",
        "",
        &json!({ "endpoint": "https://web.push.apple.com/send/abc" }).to_string(),
    );
    assert_eq!(gone.0, 200, "{}", gone.1);
    assert!(stored(&setup).is_empty());
}

#[test]
fn a_new_ask_pushes_one_notification_per_subscription_with_only_its_title_and_url() {
    let mut setup = Setup::new("push-ask", SERVE);
    setup.seed();
    // No task starts, so none turns blocked and sends an alarm of its own.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    let phone = setup.subscribe(&address, "https://web.push.apple.com/phone");
    let laptop = setup.subscribe(&address, "https://fcm.googleapis.com/laptop");

    let ask = setup.ask_more(&setup.db(), "Merge the docs fix?");

    let pushes = setup.until_pushes(2);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.pushes().len(), 2, "{pushes:?}");
    let mut urls: Vec<&str> = pushes
        .iter()
        .map(|push| push["url"].as_str().unwrap())
        .collect();
    urls.sort();
    assert_eq!(
        urls,
        [
            "https://fcm.googleapis.com/laptop",
            "https://web.push.apple.com/phone"
        ]
    );
    for push in &pushes {
        let (key, auth) = if push["url"] == "https://web.push.apple.com/phone" {
            &phone
        } else {
            &laptop
        };
        let plain = decrypt(&base64(&push["body"]), key, auth);
        let payload = without_id(serde_json::from_slice(&plain).unwrap());
        assert_eq!(
            payload,
            json!({ "title": "Merge the docs fix?", "url": format!("/tasks/1#ask-{ask}") })
        );
        let headers = push["headers"].as_str().unwrap();
        assert!(headers.contains("Content-Encoding: aes128gcm"), "{headers}");
        assert!(headers.contains("Authorization: vapid t="), "{headers}");
        assert!(
            push["args"].as_str().unwrap().contains("--proto =https"),
            "{push}"
        );
    }
    let secret = fs::read_to_string(setup.dir.join("home/push/vapid.key")).unwrap();
    let secret = secret.trim();
    assert!(!secret.is_empty());
    for file in ["fake/push.jsonl", "fake/curl.log", "server.log"] {
        let text = fs::read_to_string(setup.dir.join(file)).unwrap_or_default();
        assert!(!text.contains(secret), "{file} holds the private key");
    }
    assert!(
        !get(&address, "/api/push/key", Some(TOKEN))
            .1
            .contains(secret)
    );
}

#[test]
fn each_subscription_gets_the_kinds_it_chose() {
    const PHONE: &str = "https://web.push.apple.com/phone";
    const LAPTOP: &str = "https://fcm.googleapis.com/laptop";
    const DESKTOP: &str = "https://fcm.googleapis.com/desktop";
    let mut setup = Setup::new("push-kinds", SERVE);
    setup.seed();
    // No task starts, so none turns blocked and sends an alarm of its own.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    let ask_only =
        json!({ "ask": true, "stopped": false, "intake": false, "uncertain": false, "cap": false });
    setup.subscribe_to(&address, PHONE, Some(ask_only));
    let resend = |endpoint: &str, kinds: Option<Value>| {
        let (mut browser, _) = subscription(endpoint);
        if let Some(kinds) = kinds {
            browser["kinds"] = kinds;
        }
        post(&address, "/api/push/subscribe", "", &browser.to_string())
    };
    for refused in [
        json!({ "weather": true }),
        json!(["ask"]),
        json!({ "ask": "yes" }),
    ] {
        let (status, body) = resend(PHONE, Some(refused));
        assert_eq!(status, 400, "{body}");
    }
    // A page that knows no kinds sends the subscription again, and the choice stays.
    let kinds = |reply: (u16, String)| -> Value {
        let reply: Value = serde_json::from_str(&reply.1).unwrap();
        assert_eq!(reply["ok"], "subscribed");
        reply["kinds"].clone()
    };
    assert_eq!(
        kinds(resend(PHONE, Some(json!({ "cap": true }))))["stopped"],
        false
    );
    resend(PHONE, Some(json!({ "cap": false })));
    setup.subscribe(&address, LAPTOP);
    assert_eq!(
        kinds(resend(LAPTOP, None)),
        json!({ "ask": true, "stopped": true, "intake": true, "uncertain": true, "cap": true, "landed": false, "stall": false, "jam": true })
    );
    assert_eq!(
        kinds(resend(PHONE, None)),
        json!({ "ask": true, "stopped": false, "intake": false, "uncertain": false, "cap": false, "landed": false, "stall": false, "jam": true })
    );
    let urls = |from: usize, count: usize| {
        setup.until_pushes(from + count);
        std::thread::sleep(Duration::from_millis(1500));
        let mut urls: Vec<String> = setup.pushes()[from..]
            .iter()
            .map(|push| push["url"].as_str().unwrap().to_owned())
            .collect();
        urls.sort();
        urls
    };
    let db = setup.db();

    setup.ask_more(&db, "Merge it?");
    db.execute("UPDATE tasks SET state = 'blocked' WHERE id = 1", [])
        .unwrap();
    assert_eq!(urls(0, 3), [LAPTOP, LAPTOP, PHONE]);

    // The desk, which a landed-wrong notice reads, parses an open ask's command as JSON.
    db.execute("UPDATE asks SET answer = 'yes'", []).unwrap();
    let late = json!({ "stopped": false, "landed": true, "stall": true });
    setup.subscribe_to(&address, DESKTOP, Some(late));
    db.execute(
        "INSERT INTO inbox (id, time, type, subject, data, links, outcome)
         VALUES ('r900', '2026-11-17T09:00:00Z', 'priory.report', 'priory',
           '{\"line\":\"landed wrong: o/r#4 of task 1 is red on main\"}', '[]', 'report')",
        [],
    )
    .unwrap();
    assert_eq!(urls(3, 1), [DESKTOP]);
}

#[test]
fn a_snoozed_ask_pushes_nothing() {
    let mut setup = Setup::new("push-snoozed", SERVE);
    setup.seed();
    // No task starts, so none turns blocked and sends an alarm of its own.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    setup.subscribe(&address, "https://web.push.apple.com/phone");

    let mut db = setup.db();
    let tx = db.transaction().unwrap();
    let snoozed = setup.ask_more(&tx, "Snoozed one");
    tx.execute(
        "INSERT INTO snoozes (kind, item, task, snoozed, until)
         VALUES ('ask', ?1, 1, '2026-11-17T12:00:00Z', '2999-01-01T00:00:00Z')",
        [snoozed],
    )
    .unwrap();
    tx.commit().unwrap();
    setup.ask_more(&db, "Awake one");

    let pushes = setup.until_pushes(1);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.pushes().len(), 1, "{pushes:?}");
}

#[test]
fn a_subscription_the_push_service_calls_gone_is_removed() {
    let mut setup = Setup::new("push-gone", SERVE);
    setup.seed();
    // No task starts, so none turns blocked and sends an alarm of its own.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    setup.subscribe(&address, "https://web.push.apple.com/phone");
    fs::write(setup.dir.join("fake/push-status"), "410").unwrap();

    setup.ask_more(&setup.db(), "Anyone there?");

    setup.until_pushes(1);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let left: i64 = setup
            .db()
            .query_row("SELECT count(*) FROM push_subscriptions", [], |row| {
                row.get(0)
            })
            .unwrap();
        if left == 0 {
            break;
        }
        assert!(Instant::now() < deadline, "the gone subscription stayed");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn an_ask_without_a_title_pushes_its_task_and_step_not_its_question() {
    let mut setup = Setup::new("push-untitled", SERVE);
    setup.seed();
    // No task starts, so none turns blocked and sends an alarm of its own.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    let phone = setup.subscribe(&address, "https://web.push.apple.com/phone");

    setup
        .db()
        .execute(
            "INSERT INTO asks (task, step, kind, question, options)
             VALUES (1, 'implement', 'step', 'implement: ran rm -rf /srv with the deploy key', '[]')",
            [],
        )
        .unwrap();

    let pushes = setup.until_pushes(1);
    let plain = decrypt(&base64(&pushes[0]["body"]), &phone.0, &phone.1);
    let payload: Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(payload["title"], "task cli:docs-1 asks at implement");
}

#[test]
fn an_ask_asked_again_pushes_again() {
    let mut setup = Setup::new("push-again", SERVE);
    setup.seed();
    // No task starts, so none turns blocked and sends an alarm of its own.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    setup.subscribe(&address, "https://web.push.apple.com/phone");
    let db = setup.db();
    let ask = setup.ask_more(&db, "Approve the push?");
    setup.until_pushes(1);
    db.execute(
        "UPDATE asks SET answer = 'yes', answered = '2026-11-17T12:00:00Z' WHERE id = ?1",
        [ask],
    )
    .unwrap();

    db.execute(
        "UPDATE asks SET revision = revision + 1, answer = NULL, answered = NULL WHERE id = ?1",
        [ask],
    )
    .unwrap();

    setup.until_pushes(2);
}

#[test]
fn a_failing_intake_and_an_uncertain_prompt_push_an_alarm_with_only_a_title_and_url() {
    let mut setup = Setup::new("push-alarms", SERVE);
    setup.seed();
    // No task starts, so none turns blocked and sends an alarm of its own.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    let phone = setup.subscribe(&address, "https://web.push.apple.com/phone");
    let db = setup.db();

    db.execute(
        "INSERT INTO inbox (id, time, type, subject, data, links, outcome)
         VALUES ('r900', '2026-11-17T09:00:00Z', 'priory.report', 'intake',
           '{\"line\":\"github: HTTP 401: token abc\"}', '[]', 'report')",
        [],
    )
    .unwrap();
    setup.until_pushes(1);
    db.execute(
        "INSERT INTO outbox (task, text, state) VALUES (1, 'the secret plan', 'attempted')",
        [],
    )
    .unwrap();
    db.execute("UPDATE outbox SET state = 'uncertain'", [])
        .unwrap();

    let pushes = setup.until_pushes(2);
    let payloads: Vec<Value> = pushes
        .iter()
        .map(|push| {
            without_id(
                serde_json::from_slice(&decrypt(&base64(&push["body"]), &phone.0, &phone.1))
                    .unwrap(),
            )
        })
        .collect();
    assert_eq!(
        payloads,
        [
            json!({ "title": "the intake fails to poll github", "url": "/" }),
            json!({ "title": "task cli:docs-1 prompt", "url": "/tasks/1" }),
        ]
    );
}

#[test]
fn an_ask_asked_again_before_its_first_push_went_out_pushes_once() {
    let mut setup = Setup::new("push-superseded", SERVE);
    setup.seed();
    // No task starts, so none turns blocked and sends an alarm of its own.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    setup.subscribe(&address, "https://web.push.apple.com/phone");

    let mut db = setup.db();
    let tx = db.transaction().unwrap();
    let ask = setup.ask_more(&tx, "Approve the push?");
    tx.execute(
        "UPDATE asks SET revision = revision + 1 WHERE id = ?1",
        [ask],
    )
    .unwrap();
    tx.commit().unwrap();
    setup.ask_more(&db, "Later one");

    let pushes = setup.until_pushes(2);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.pushes().len(), 2, "{pushes:?}");
}

#[test]
fn a_timed_out_wait_folded_under_a_failing_source_pushes_nothing() {
    let mut setup = Setup::new("push-folded", SERVE);
    setup.seed();
    // No task starts, so none turns blocked and sends an alarm of its own.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    setup.subscribe(&address, "https://web.push.apple.com/phone");

    let mut db = setup.db();
    let tx = db.transaction().unwrap();
    tx.execute_batch(
        "INSERT INTO inbox (seq, id, time, type, subject, data, links, outcome)
           VALUES (900, 'r900', '2026-11-17T09:00:00Z', 'priory.report', 'intake',
             '{\"line\":\"github on a: HTTP 502\"}', '[]', 'report');
         INSERT INTO intake_sources (host, source, polled, error, failing_since, report)
           VALUES ('a', 'github', '2026-11-17T09:00:00Z', 'HTTP 502', '2026-11-17T08:00:00Z', 900);
         INSERT INTO intake_repos (host, repo, polled, error, failing_since)
           VALUES ('a', 'owner/repo', '2026-11-17T09:00:00Z', 'HTTP 502', '2026-11-17T08:00:00Z');
         INSERT INTO runs (id, task, step, tmux, session, ended, ended_as)
           VALUES (50, 1, 'implement', 'priory-1', 's1', '2026-11-17T08:30:00Z', 'exited');
         INSERT INTO waits (id, task, run, kind, resource, daemon)
           VALUES (50, 1, 50, 'checks', 'github:owner/repo#7', 1);
         INSERT INTO asks (task, step, kind, question, options, name, title)
           VALUES (1, 'implement', 'agent', 'Still pending', '[\"try again\",\"stop\"]',
             'ci-timeout-1-50', 'ci-timeout: github:owner/repo#7');",
    )
    .unwrap();
    tx.commit().unwrap();
    setup.ask_more(&db, "Awake one");

    let pushes = setup.until_pushes(2);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.pushes().len(), 2, "{pushes:?}");
}
