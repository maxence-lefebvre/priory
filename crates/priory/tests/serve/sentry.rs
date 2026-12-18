use super::*;

/// Sentry's `issue` `created` example payload, trimmed, for project `python`.
fn sentry_issue(action: &str, project: &str) -> Value {
    json!({
        "action": action,
        "installation": { "uuid": "24b397fc-a86e-43ef-9297-949e21b82480" },
        "data": {
            "issue": {
                "url": "https://sentry.io/api/0/organizations/example-org/issues/1234567890/",
                "web_url": "https://example-org.sentry.io/issues/1234567890/",
                "project_url": "https://example-org.sentry.io/issues/?project=4509877862268928",
                "id": "1234567890",
                "shortId": "PYTHON-Y",
                "title": "ZeroDivisionError: division by zero",
                "culprit": "app.views in divide",
                "permalink": "https://example-org.sentry.io/issues/1234567890/",
                "level": "error",
                "status": "unresolved",
                "substatus": "new",
                "platform": "python",
                "project": { "id": "112313123123134", "name": project, "slug": project, "platform": "python" },
                "type": "default",
                "issueType": "error",
                "issueCategory": "error",
                "priority": "high",
                "count": "3",
                "userCount": 3,
                "firstSeen": "2026-11-17T11:59:00.679000+00:00",
                "lastSeen": "2026-11-17T11:59:00.738000+00:00"
            }
        },
        "actor": { "type": "application", "id": "sentry", "name": "Sentry" }
    })
}

#[test]
fn a_signed_sentry_issue_created_delivery_publishes_the_event_and_requests_a_task() {
    let mut setup = Setup::sentry_hooks("sentry-created");
    let address = setup.start(&["serve", &setup.factory()]);

    let (status, reply) = setup.send_sentry(&address, "issue", &sentry_issue("created", "python"));

    assert_eq!(status, 202, "{reply}");
    assert_eq!(reply, r#"{"outcome":"published"}"#);
    let published = setup.published();
    let kinds: Vec<_> = published.iter().map(|m| m.kind.as_str()).collect();
    assert_eq!(kinds, ["sentry.issue.created", "factory.task.requested"]);
    assert_eq!(published[0].subject.as_deref(), Some("PYTHON-Y"));
    assert_eq!(
        published[0].data,
        json!({
            "issue": "1234567890",
            "short_id": "PYTHON-Y",
            "title": "ZeroDivisionError: division by zero",
            "culprit": "app.views in divide",
            "url": "https://example-org.sentry.io/issues/1234567890/",
            "project": "python",
            "level": "error",
            "category": "error",
            "actor": "Sentry",
            "delivery": "req-1",
            "time": "2026-11-17T11:59:00.679000+00:00",
            "baseline": false,
            "triggers": ["sentry-errors"]
        })
    );
    assert_eq!(published[1].subject.as_deref(), Some("sentry:1234567890"));
}

#[test]
fn a_sentry_delivery_gets_its_202_before_the_pre_script_ends_and_the_key_stays_sentrys() {
    let mut setup = Setup::sentry_pre("sentry-pre");
    let address = setup.start(&["serve", &setup.factory()]);

    let (status, reply) = setup.send_sentry(&address, "issue", &sentry_issue("created", "python"));

    assert_eq!(
        (status, reply.as_str()),
        (202, r#"{"outcome":"published"}"#)
    );
    let kinds: Vec<_> = setup.published().into_iter().map(|m| m.kind).collect();
    assert_eq!(kinds, ["sentry.issue.created"]);
    fs::write(setup.dir.join("factory/go"), "").unwrap();
    let requests = setup.until_requests(1);
    assert_eq!(requests[0].data["key"], "sentry:github:owner/name#42");
    assert_eq!(
        requests[0].data["pre"]["key"],
        json!({ "from": "sentry:1234567890", "to": "sentry:github:owner/name#42" })
    );
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let owned: Vec<String> = db
        .prepare("SELECT resource FROM owns")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(owned, ["sentry:github:owner/name#42"]);
}

#[test]
fn a_server_restarted_before_the_pre_script_ended_runs_it_again_and_publishes_once() {
    let mut setup = Setup::sentry_pre("sentry-pre-restart");
    let address = setup.start(&["serve", &setup.factory()]);
    let (status, _) = setup.send_sentry(&address, "issue", &sentry_issue("created", "python"));
    assert_eq!(status, 202);
    assert_eq!(setup.pending(), 1);
    let runs = setup.dir.join("factory/runs");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !runs.exists() {
        assert!(Instant::now() < deadline, "the script never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    setup.server_log();

    fs::write(setup.dir.join("factory/go"), "").unwrap();
    setup.start(&["serve", &setup.factory()]);

    let requests = setup.until_requests(1);
    let deadline = Instant::now() + Duration::from_secs(30);
    while setup.pending() > 0 {
        assert!(Instant::now() < deadline, "the request stays pending");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(requests.len(), 1);
    assert_eq!(setup.until_requests(1).len(), 1);
    let ran = fs::read_to_string(&runs).unwrap();
    assert_eq!(
        ran.lines().count(),
        2,
        "once before the restart, once after"
    );
}

#[test]
fn a_waiting_pre_script_does_not_hold_back_another_triggers_webhook_request() {
    use std::os::unix::fs::PermissionsExt;
    let mut setup = Setup::sentry_pre("sentry-pre-beside");
    let factory = setup.dir.join("factory");
    fs::write(
        factory.join("triggers/sentry-web.toml"),
        "source = \"sentry\"\non = \"issue.created\"\nfilter = { project = \"web\", level = \"error\" }\nrepo = \"owner/repo\"\nworkflow = \"implement\"\nkey = \"issue.id\"\n\n[pre]\nargv = [\"scripts/fast\"]\n",
    )
    .unwrap();
    let fast = factory.join("scripts/fast");
    fs::write(&fast, "#!/bin/sh\ncat >/dev/null\n").unwrap();
    fs::set_permissions(&fast, fs::Permissions::from_mode(0o755)).unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let (status, _) = setup.send_sentry(&address, "issue", &sentry_issue("created", "python"));
    assert_eq!(status, 202);

    let mut web = sentry_issue("created", "web");
    web["data"]["issue"]["id"] = json!("1234567891");
    let body = web.to_string();
    let signature = linear_signature(&setup.secret, &body);
    let (status, _) = deliver_sentry(&address, "issue", "req-2", Some(&signature), &body);
    assert_eq!(status, 202);

    let requests = setup.until_requests(1);
    assert_eq!(requests[0].data["trigger"], "sentry-web");
    // The web request's row goes once its publish is on the log; the python one's stays.
    let deadline = Instant::now() + Duration::from_secs(30);
    while setup.pending() > 1 {
        assert!(Instant::now() < deadline, "the web request stays pending");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        setup.until_requests(1).len(),
        1,
        "the python request waits for its script"
    );
    fs::write(factory.join("go"), "").unwrap();
    let requests = setup.until_requests(2);
    assert_eq!(requests[1].data["trigger"], "sentry-errors");
}

#[test]
fn a_server_whose_triggers_lost_their_pre_still_publishes_stored_requests_past_a_broken_one() {
    let mut setup = Setup::sentry_pre("sentry-pre-removed");
    let address = setup.start(&["serve", &setup.factory()]);
    let (status, _) = setup.send_sentry(&address, "issue", &sentry_issue("created", "python"));
    assert_eq!(status, 202);
    let runs = setup.dir.join("factory/runs");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !runs.exists() {
        assert!(Instant::now() < deadline, "the script never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    setup.server_log();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "INSERT INTO pending_requests (seq, id, pending) VALUES (0, 'broken', 'not json')",
        [],
    )
    .unwrap();
    let trigger = setup.dir.join("factory/triggers/sentry-errors.toml");
    let text = fs::read_to_string(&trigger).unwrap();
    let (kept, _) = text.split_once("\n[pre]").unwrap();
    fs::write(&trigger, kept).unwrap();

    setup.start(&["serve", &setup.factory()]);

    let requests = setup.until_requests(1);
    assert_eq!(requests[0].data["key"], "sentry:1234567890");
    let deadline = Instant::now() + Duration::from_secs(30);
    while setup.pending() > 0 {
        assert!(Instant::now() < deadline, "a request stays pending");
        std::thread::sleep(Duration::from_millis(20));
    }
    let reports: Vec<String> = db
        .prepare("SELECT json_extract(data, '$.line') FROM inbox WHERE outcome = 'report'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(
        reports[0].starts_with("dropped a stored webhook request that does not parse: "),
        "{reports:?}"
    );
    let dir = setup.dir.clone();
    drop(setup);
    let left = tmux_dir::within(&dir);
    assert!(
        left.is_empty(),
        "the killed server's script still runs: {left:?}"
    );
}

#[test]
fn a_sentry_delivery_with_a_wrong_or_missing_signature_gets_401_before_it_is_read() {
    let mut setup = Setup::sentry_hooks("sentry-refused");
    let address = setup.start(&["serve", &setup.factory()]);
    let body = sentry_issue("created", "python").to_string();
    let signatures = [
        Some(linear_signature("not-the-secret", &body)),
        None,
        Some("zz".to_owned()),
        Some(sign(&setup.secret, body.as_bytes())),
    ];
    for signature in &signatures {
        let (status, reply) =
            deliver_sentry(&address, "issue", "req-1", signature.as_deref(), &body);

        assert_eq!(status, 401, "{signature:?}");
        assert_eq!(
            reply,
            r#"{"error":"Sentry-Hook-Signature is missing or does not match the body"}"#
        );
    }
    let garbage = "not json, secret-marker";
    let (status, _) = deliver_sentry(&address, "issue", "req-1", Some("00"), garbage);
    assert_eq!(status, 401);
    assert!(setup.published().is_empty());
    let log = setup.server_log();
    assert!(
        !log.contains("secret-marker") && !log.contains("ZeroDivisionError"),
        "{log}"
    );
}

#[test]
fn a_replayed_sentry_delivery_publishes_nothing_even_under_a_new_request_id() {
    let mut setup = Setup::sentry_hooks("sentry-replay");
    let address = setup.start(&["serve", &setup.factory()]);
    let body = sentry_issue("created", "python").to_string();
    let signature = linear_signature(&setup.secret, &body);
    let (status, _) = deliver_sentry(&address, "issue", "req-1", Some(&signature), &body);
    assert_eq!(status, 202);
    let first = setup.published();

    for request_id in ["req-1", "req-forged"] {
        let (status, reply) =
            deliver_sentry(&address, "issue", request_id, Some(&signature), &body);

        assert_eq!(status, 202, "{reply}");
        assert_eq!(reply, r#"{"outcome":"dropped"}"#);
    }
    assert_eq!(setup.published(), first);
}

#[test]
fn a_sentry_delivery_no_trigger_matches_or_priory_does_not_map_gets_202_and_publishes_nothing() {
    let mut setup = Setup::sentry_hooks("sentry-dropped");
    let address = setup.start(&["serve", &setup.factory()]);
    let mut warning = sentry_issue("created", "python");
    warning["data"]["issue"]["level"] = json!("warning");
    let deliveries = [
        ("issue", sentry_issue("created", "other")),
        ("issue", warning),
        ("issue", sentry_issue("resolved", "python")),
        ("error", sentry_issue("created", "python")),
        ("installation", json!({ "action": "created", "data": {} })),
    ];

    for (resource, body) in deliveries {
        let (status, reply) = setup.send_sentry(&address, resource, &body);

        assert_eq!(status, 202, "{resource}: {reply}");
        assert_eq!(reply, r#"{"outcome":"dropped"}"#);
    }
    assert!(setup.published().is_empty());
}

#[test]
fn a_sentry_issue_without_its_id_gets_400_and_a_body_over_1_mib_gets_413() {
    let mut setup = Setup::sentry_hooks("sentry-invalid");
    let address = setup.start(&["serve", &setup.factory()]);
    let mut nameless = sentry_issue("created", "python");
    nameless["data"]["issue"]["id"] = Value::Null;

    let (status, reply) = setup.send_sentry(&address, "issue", &nameless);
    let (big, _) = raw(
        &address,
        &format!(
            "POST /hooks/sentry HTTP/1.1\r\nHost: {address}\r\nSentry-Hook-Signature: 00\r\n\
             Content-Length: {}\r\n\r\n",
            1024 * 1024 + 1
        ),
    );

    assert_eq!(status, 400);
    assert_eq!(reply, r#"{"error":"the payload lacks the issue's `id`"}"#);
    assert_eq!(big, 413);
    assert!(setup.published().is_empty());
}
