use super::*;

#[test]
fn a_request_through_the_endpoint_queues_the_task_priory_add_does_and_answers_its_key_and_id() {
    let mut setup = Setup::new("web-request", DEFAULTS);
    // No run starts, so a run's git and tmux commands never hold up the daemon's reply.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);

    let (status, body) = post(
        &address,
        "/api/request",
        "",
        r#"{"text": "Fix https://github.com/cli/cli/issues/42", "lane": "docs/site"}"#,
    );
    let (bad, refusal) = post(
        &address,
        "/api/request",
        "",
        r#"{"text": "Fix the docs", "repo": "../escape"}"#,
    );
    let (wrong, _) = raw(
        &address,
        &format!(
            "POST /api/request HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer nope\r\n\
             Content-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}"
        ),
    );
    let (foreign, _) = post(
        &address,
        "/api/request",
        "Origin: http://evil.example\r\n",
        r#"{"text": "Fix the docs", "repo": "owner/repo"}"#,
    );

    assert_eq!(status, 200, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({ "key": "github:cli/cli#42", "id": 1, "outcome": "created" }),
        "the reply named no task the daemon took in; its tasks: {}\nits log:\n{}",
        json_of(&setup, "tasks"),
        setup.server_log()
    );
    let task = json_of(&setup, "tasks")["tasks"][0].clone();
    assert_eq!(
        [
            &task["key"],
            &task["workflow"],
            &task["band"],
            &task["lane"]
        ],
        ["github:cli/cli#42", "implement", "today", "docs/site"]
    );
    assert_eq!(bad, 422, "{refusal}");
    assert!(refusal.contains("owner/name"), "{refusal}");
    assert_eq!((wrong, foreign), (401, 403));
    assert_eq!(
        json_of(&setup, "tasks")["tasks"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn a_repeated_add_of_the_same_linked_text_is_refused_with_the_task_it_reached() {
    let mut setup = Setup::new("web-request-again", DEFAULTS);
    // No run starts, so the daemon answers each request at once.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    let text = r#"{"text": "Review https://github.com/cli/cli/pull/42"}"#;
    let (first, _) = post(&address, "/api/request", "", text);

    let (status, body) = post(&address, "/api/request", "", text);
    let cli = setup.priory(&[
        "add",
        &setup.factory(),
        "Review https://github.com/cli/cli/pull/42",
    ]);

    assert_eq!((first, status), (200, 409), "{body}");
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        [&body["key"], &body["id"]],
        [&json!("github:cli/cli#42"), &json!(1)]
    );
    assert!(
        body["error"].as_str().unwrap().contains("already"),
        "{body}"
    );
    assert_eq!(cli.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&cli.stderr);
    assert!(
        stderr.starts_with("priory add: github:cli/cli#42 already got this exact request"),
        "{stderr}"
    );
    succeeded(&setup.priory(&["cancel", "1"]));
    let (ended, body) = post(&address, "/api/request", "", text);
    assert_eq!(ended, 409, "{body}");
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        [body.get("key"), body.get("id")],
        [Some(&json!("github:cli/cli#42")), Some(&Value::Null)],
        "{body}"
    );
    assert_eq!(
        json_of(&setup, "tasks")["tasks"].as_array().unwrap().len(),
        1
    );
}

#[test]
fn a_request_onto_a_task_with_no_run_yet_answers_that_the_task_kept_it() {
    let mut setup = Setup::new("web-request-kept", DEFAULTS);
    // No run starts, so task 1 has no agent to hear the second text yet.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    let (first, _) = post(
        &address,
        "/api/request",
        "",
        r#"{"text": "Fix https://github.com/cli/cli/issues/42"}"#,
    );

    let (status, body) = post(
        &address,
        "/api/request",
        "",
        r#"{"text": "Also rename the flag https://github.com/cli/cli/issues/42"}"#,
    );

    assert_eq!((first, status), (200, 200), "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        json!({ "key": "github:cli/cli#42", "id": 1, "outcome": "kept" })
    );
}

#[test]
fn a_request_without_a_daemon_gets_503() {
    let mut setup = Setup::new("web-request-no-daemon", DEFAULTS);
    let address = setup.start(&["serve", &setup.factory()]);

    let (status, body) = post(&address, "/api/request", "", r#"{"text": "Fix the docs"}"#);

    assert_eq!(status, 503, "{body}");
}

#[test]
fn a_request_for_a_workflow_that_is_not_requestable_gets_400_before_it_reaches_the_daemon() {
    let mut setup = Setup::new("web-request-scheduled", DEFAULTS);
    let scheduled = format!("requestable = false\n{WORKFLOW}");
    fs::write(setup.dir.join("factory/workflows/sweep.toml"), scheduled).unwrap();
    // No daemon runs: a request that got past the check would get 503.
    let address = setup.start(&["serve", &setup.factory()]);

    let (status, body) = post(
        &address,
        "/api/request",
        "",
        r#"{"text": "Sweep now", "workflow": "sweep"}"#,
    );

    assert_eq!(status, 400, "{body}");
    assert!(
        body.contains("workflow `sweep` is not requestable"),
        "{body}"
    );
    for workflow in ["implement", "nope"] {
        let body = json!({"text": "Fix it", "workflow": workflow}).to_string();
        let (status, body) = post(&address, "/api/request", "", &body);
        assert_eq!(status, 503, "{workflow}: {body}");
    }
}

#[test]
fn the_request_default_stays_requestable_when_its_workflow_opts_out() {
    let mut setup = Setup::new("web-request-default-out", DEFAULTS);
    let opted_out = format!("requestable = false\n{WORKFLOW}");
    fs::write(
        setup.dir.join("factory/workflows/implement.toml"),
        opted_out,
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let offered = api(&address, "/api/request")["workflows"].clone();
    let (status, body) = post(
        &address,
        "/api/request",
        "",
        r#"{"text": "Fix it", "workflow": "implement"}"#,
    );

    assert_eq!(offered, json!(["implement"]));
    assert_eq!(status, 503, "{body}");
}

#[test]
fn editing_requestable_under_a_running_serve_changes_what_it_offers_and_refuses() {
    let mut setup = Setup::new("reload-requestable", DEFAULTS);
    let sweep = setup.dir.join("factory/workflows/sweep.toml");
    fs::write(&sweep, WORKFLOW).unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let request = r#"{"text": "Sweep now", "workflow": "sweep"}"#;
    assert_eq!(
        api(&address, "/api/request")["workflows"],
        json!(["implement", "sweep"])
    );

    fs::write(&sweep, format!("requestable = false\n{WORKFLOW}")).unwrap();
    eventually("the opt-out", || {
        api(&address, "/api/request")["opted_out"] == json!(["sweep"])
    });
    assert_eq!(
        api(&address, "/api/queue")["workflows"],
        json!(["implement"])
    );
    assert_eq!(post(&address, "/api/request", "", request).0, 400);

    fs::write(&sweep, WORKFLOW).unwrap();
    eventually("the opt-in", || {
        api(&address, "/api/request")["opted_out"] == json!([])
    });
    // No daemon runs, so a request that passes the check gets 503.
    assert_eq!(post(&address, "/api/request", "", request).0, 503);
}

#[test]
fn the_request_endpoint_reads_the_defaults_and_choices_the_add_control_offers() {
    let mut setup = Setup::new("web-request-defaults", DEFAULTS);
    let scheduled = format!("requestable = false\n{WORKFLOW}");
    fs::write(setup.dir.join("factory/workflows/sweep.toml"), scheduled).unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let mut bare = Setup::new("web-request-no-defaults", SERVE);
    let bare_address = bare.start(&["serve", &bare.factory()]);

    assert_eq!(
        api(&address, "/api/request"),
        json!({
            "workflow": "implement",
            "band": "today",
            "workflows": ["implement"],
            "opted_out": ["sweep"],
            "bands": ["blocker", "now", "today", "later"],
            "repos": [],
        })
    );
    assert_eq!(api(&bare_address, "/api/request")["workflow"], Value::Null);
    assert_eq!(get(&address, "/api/request", None).0, 401);
}

#[test]
fn the_comment_endpoints_do_what_their_cli_verbs_do() {
    let mut setup = Setup::new("web-comments", SERVE);
    setup.asleep_on_ask();
    setup
        .db()
        .execute(
            "INSERT INTO runs (task, step, tmux, session, ended) VALUES (1, 'implement', 'gone', 'gone', '2026-11-20T08:00:00Z')",
            [],
        )
        .unwrap();
    succeeded(&setup.put("1", &report()));
    let address = setup.start(&["daemon", &setup.factory()]);
    let ok = |path: &str, body: &str| {
        let (status, reply) = post(&address, path, "", body);
        assert_eq!(status, 200, "{reply}");
        serde_json::from_str::<Value>(&reply).unwrap()["ok"].clone()
    };

    assert_eq!(
        ok(
            "/api/reports/comment",
            r#"{"row": "eng-2409", "text": "Why?", "revision": 1}"#
        ),
        "comment 1 on row eng-2409 at revision 2"
    );
    assert_eq!(
        ok(
            "/api/reports/reply",
            r#"{"comment": 1, "text": "And when?"}"#
        ),
        "reply 2 in thread 1 at revision 3"
    );
    assert_eq!(
        ok("/api/reports/resolve", r#"{"comment": 1}"#),
        "thread 1 is resolved at revision 4"
    );
    assert_eq!(
        ok("/api/reports/reopen", r#"{"comment": 1}"#),
        "thread 1 is open at revision 5"
    );
    let stale = post(
        &address,
        "/api/reports/comment",
        "",
        r#"{"row": "eng-2409", "text": "Late", "revision": 1}"#,
    );
    assert_eq!(stale.0, 422, "{}", stale.1);
    assert!(
        stale.1.contains("task 1's report is at revision 5, not 1"),
        "{}",
        stale.1
    );
    for (path, body) in [
        ("/api/reports/resolve", r#"{"comment": 1, "text": "Fixed"}"#),
        ("/api/reports/reply", r#"{"comment": 1}"#),
        (
            "/api/reports/comment",
            r#"{"row": "eng-2409", "revision": 5}"#,
        ),
        (
            "/api/reports/comment",
            r#"{"comment": 1, "text": "Hi", "revision": 5}"#,
        ),
        (
            "/api/reports/comment",
            r#"{"row": "eng-2409", "anchor": {"kind": "headline"}, "text": "Hi", "revision": 5}"#,
        ),
    ] {
        let (status, reply) = post(&address, path, "", body);
        assert_eq!(status, 400, "{path} {body}: {reply}");
    }
    assert_eq!(
        ok(
            "/api/reports/comment",
            r#"{"anchor": {"kind": "headline"}, "text": "Title?", "revision": 5, "report": "1"}"#
        ),
        "comment 3 on headline at revision 6"
    );
    let threads = api(&address, "/api/reports/latest")["report"]["comments"].clone();
    assert_eq!(
        [
            &threads[1]["anchor"],
            &threads[1]["part"],
            &threads[1]["text"]
        ],
        [
            &json!({ "kind": "headline" }),
            &json!("here"),
            &json!("Title?")
        ]
    );
    let thread =
        api(&address, "/api/reports/latest")["report"]["sections"][0]["rows"][0]["comments"][0]
            .clone();
    assert_eq!(
        [&thread["text"], &thread["author"], &thread["resolved"]],
        [&json!("Why?"), &json!("person"), &json!(false)]
    );
    assert_eq!(thread["replies"][0]["text"], "And when?");
    // The page also reads who takes the comments, which `report show` does not print.
    let mut report = api(&address, "/api/reports/latest")["report"].clone();
    let reader = report.as_object_mut().unwrap().remove("reader");
    assert_eq!(reader, Some(json!({ "kind": "task" })));
    // and whether the person opened it, which the web view marks
    let read_at = report.as_object_mut().unwrap().remove("read_at");
    assert_eq!(read_at, Some(json!(null)));
    assert_eq!(report, setup.shown(&[])["report"]);
}

#[test]
fn the_pick_endpoint_records_a_choice_and_tells_a_stale_one_by_409() {
    let mut setup = Setup::new("web-pick", SERVE);
    setup.asleep_on_ask();
    setup
        .db()
        .execute(
            "INSERT INTO runs (task, step, tmux, session, ended) VALUES (1, 'implement', 'gone', 'gone', '2026-11-20T08:00:00Z')",
            [],
        )
        .unwrap();
    succeeded(&setup.put("1", &report()));
    let address = setup.start(&["daemon", &setup.factory()]);
    let pick = |option: &str, revision: i64| {
        post(
            &address,
            "/api/reports/pick",
            "",
            &json!({ "pick": "2026-11-20_sentry_eng-2409", "option": option, "revision": revision })
                .to_string(),
        )
    };

    // The daemon serves before its loop runs, and serve gives up on a reply after 10 s. A stale
    // pick changes nothing, so it is sent until the daemon answers.
    let deadline = Instant::now() + Duration::from_secs(60);
    let (stale, reply) = loop {
        let (status, reply) = pick("Take", 0);
        if status != 504 || Instant::now() > deadline {
            break (status, reply);
        }
    };
    assert_eq!(stale, 409, "{reply}");
    let (status, reply) = pick("Later", 1);
    assert_eq!(status, 200, "{reply}");
    assert_eq!(
        serde_json::from_str::<Value>(&reply).unwrap()["ok"],
        "pick 2026-11-20_sentry_eng-2409 is Later at revision 2"
    );
    let (same, reply) = pick("Later", 1);
    assert_eq!(same, 409, "{reply}");
    let (again, reply) = pick("Later", 2);
    assert_eq!(again, 409, "{reply}");
    assert!(reply.contains("already Later"), "{reply}");
    let (changed, reply) = pick("Take", 2);
    assert_eq!(changed, 200, "{reply}");
    let (unknown, reply) = pick("Maybe", 3);
    assert_eq!(unknown, 422, "{reply}");
    assert_eq!(
        api(&address, "/api/reports/latest")["report"]["sections"][0]["rows"][0]["pick"]["chosen"],
        "Take"
    );
    let mut applied = report();
    applied["sections"][0]["rows"][0]["pick"]["applied"] = json!("took it");
    succeeded(&setup.put("1", &applied));
    let (stands, reply) = pick("Later", 4);
    assert_eq!(stands, 409, "{reply}");
    assert!(reply.contains("already Take"), "{reply}");
    // A write that leaves `applied` empty keeps the applied choice.
    succeeded(&setup.put("1", &report()));
    let (still, reply) = pick("Later", 5);
    assert_eq!(still, 409, "{reply}");
    assert_eq!(
        api(&address, "/api/reports/latest")["report"]["sections"][0]["rows"][0]["pick"]["applied"],
        "took it"
    );
    assert_eq!(
        post(
            &address,
            "/api/reports/pick",
            "",
            r#"{"pick": "gone", "option": "Take", "revision": 2}"#
        )
        .0,
        404
    );
    assert_eq!(
        post(&address, "/api/reports/pick", "", r#"{"pick": "x"}"#).0,
        400
    );
}

#[test]
fn the_comments_endpoint_stores_all_or_none_and_names_the_comment_it_refuses() {
    let mut setup = Setup::new("web-comments-together", SERVE);
    setup.asleep_on_ask();
    setup
        .db()
        .execute(
            "INSERT INTO runs (task, step, tmux, session, ended) VALUES (1, 'implement', 'gone', 'gone', '2026-11-20T08:00:00Z')",
            [],
        )
        .unwrap();
    succeeded(&setup.put("1", &report()));
    let address = setup.start(&["daemon", &setup.factory()]);
    let send = |revision: i64, comments: Value| {
        let body = json!({ "report": "1", "revision": revision, "comments": comments,
                           "call": "00000000-0000-0000-0000-000000000007" });
        let (status, reply) = post(&address, "/api/reports/comments", "", &body.to_string());
        (status, serde_json::from_str::<Value>(&reply).unwrap())
    };
    let two = json!([
        { "row": "eng-2409", "text": "Why?" },
        { "anchor": { "kind": "headline" }, "text": "Title?" },
    ]);
    let mut three = two.clone();
    three
        .as_array_mut()
        .unwrap()
        .push(json!({ "row": "eng-1", "text": "Gone?" }));

    let (status, refused) = send(1, three);
    assert_eq!(
        (status, &refused["comment"], &refused["error"]),
        (
            422,
            &json!(3),
            &json!("comment 3: no report has the row eng-1")
        )
    );
    let (status, stale) = send(4, two.clone());
    assert_eq!(status, 409, "{stale}");
    let many: Vec<Value> = (0..21)
        .map(|_| json!({ "row": "eng-2409", "text": "Again" }))
        .collect();
    let (status, many) = send(1, json!(many));
    assert_eq!((status, &many["comment"]), (422, &Value::Null), "{many}");
    let (status, _) = send(1, json!([{ "row": "eng-2409" }]));
    assert_eq!(status, 400);
    assert_eq!(setup.shown(&[])["report"]["revision"], 1);

    let (status, sent) = send(1, two.clone());
    let (again_status, again) = send(1, two);
    assert_eq!(
        (status, &sent["ok"]),
        (
            200,
            &json!("comments 1, 2 on task 1's report at revision 2")
        )
    );
    assert_eq!((again_status, again), (status, sent));
    let report = setup.shown(&[])["report"].clone();
    assert_eq!(
        [&report["revision"], &report["comments_open"]],
        [&json!(2), &json!(2)]
    );
}
