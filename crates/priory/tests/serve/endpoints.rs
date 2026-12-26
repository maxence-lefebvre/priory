use super::*;

#[test]
fn the_unsubscribe_endpoint_ends_a_subscription_as_priory_unsubscribe_does() {
    let mut setup = Setup::new("web-unsubscribe", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    let pull = "github:owner/repo#7";
    succeeded(&setup.priory(&["subscribe", "1", pull]));
    let address = setup.start(&["daemon", &setup.factory()]);
    let unsubscribe =
        |extra: &str, body: Value| post(&address, "/api/unsubscribe", extra, &body.to_string());

    let foreign = unsubscribe(
        "Origin: http://evil.example\r\n",
        json!({ "task": 1, "resource": pull }),
    );
    let malformed = unsubscribe("", json!({ "task": 1, "resource": "owner/repo#7" }));
    let revised = unsubscribe("", json!({ "task": 1, "resource": pull, "revision": 1 }));
    let missing = unsubscribe("", json!({ "task": 9, "resource": pull }));
    let done = unsubscribe("", json!({ "task": 1, "resource": pull }));
    let again = unsubscribe("", json!({ "task": 1, "resource": pull }));

    assert_eq!(foreign.0, 403, "{}", foreign.1);
    assert_eq!(malformed.0, 400, "{}", malformed.1);
    assert_eq!(
        revised.0, 400,
        "unsubscribe takes no revision: {}",
        revised.1
    );
    assert_eq!(missing.0, 404, "{}", missing.1);
    assert_eq!(
        done,
        (
            200,
            json!({ "ok": "task 1 unsubscribed from github:owner/repo#7" }).to_string()
        )
    );
    assert_eq!(again.0, 422, "{}", again.1);
    let output = setup.priory(&["task", "1", "--json"]);
    succeeded(&output);
    let task_json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        !task_json["subscriptions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["resource"] == pull && row["chosen"] == true),
        "{task_json}"
    );
}

#[test]
fn the_label_endpoint_marks_a_task_wrong_and_clears_it_as_priory_label_does() {
    let mut setup = Setup::new("web-label", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    let label = |extra: &str, task: &str, body: Value| {
        post(
            &address,
            &format!("/api/tasks/{task}/label"),
            extra,
            &body.to_string(),
        )
    };
    let evidence = "https://github.com/owner/repo/pull/91";

    let foreign = label(
        "Origin: http://evil.example\r\n",
        "1",
        json!({ "evidence": evidence }),
    );
    let both = label("", "1", json!({ "evidence": evidence, "clear": true }));
    let neither = label("", "1", json!({}));
    let missing = label("", "9", json!({ "evidence": evidence }));
    let no_url = label("", "1", json!({ "evidence": "the fix" }));
    let not_marked = label("", "1", json!({ "clear": true }));
    let marked = label(
        "",
        "1",
        json!({ "evidence": evidence, "happened": "2026-10-02" }),
    );

    assert_eq!(foreign.0, 403, "{}", foreign.1);
    assert_eq!(both.0, 400, "{}", both.1);
    assert_eq!(neither.0, 400, "{}", neither.1);
    assert_eq!(missing.0, 404, "{}", missing.1);
    assert_eq!(no_url.0, 422, "{}", no_url.1);
    assert!(no_url.1.contains("is not a URL"), "{}", no_url.1);
    assert_eq!(not_marked.0, 422, "{}", not_marked.1);
    assert_eq!(
        marked,
        (
            200,
            json!({ "ok": format!("task 1 marked wrong: {evidence}") }).to_string()
        )
    );
    let cleared = label("", "1", json!({ "clear": true }));
    assert_eq!(
        cleared,
        (
            200,
            json!({ "ok": "task 1 is no longer marked wrong" }).to_string()
        )
    );
    let output = setup.priory(&["label", &setup.factory(), "1", "wrong", "--clear"]);
    assert!(
        !output.status.success(),
        "the web's clear withdrew the mark"
    );
}

impl Setup {
    /// Two memory candidates on the log that wait for a person: `release-day`, written by task 1
    /// on runner `laptop`, and `search-staging`, written here.
    fn candidates(&self) {
        self.db()
            .execute_batch(
                "INSERT INTO memory_candidates (id, name, description, text, key, runner, written, logged)
                 VALUES ('c-release', 'release-day', 'When releases go out.',
                   'Releases go out on Wednesdays.', 'docs-1', 'laptop', '2026-11-17T10:00:00Z', 1),
                 ('c-search', 'search-staging', 'Which cluster the tests use.',
                   'Use staging-b.', 'docs-2', NULL, '2026-11-17T11:00:00Z', 2)",
            )
            .unwrap();
    }

    /// Each memory candidate's id and state, as `priory memories --all --json` lists them.
    fn candidate_states(&self) -> Vec<(Value, Value)> {
        let output = self.priory(&["memories", "--all", "--json"]);
        succeeded(&output);
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|candidate| (candidate["id"].clone(), candidate["state"].clone()))
            .collect()
    }
}

#[test]
fn a_person_accepts_or_drops_a_memory_candidate_through_its_endpoint_as_the_cli_does() {
    let mut setup = Setup::new("web-memories", SERVE);
    setup.seed();
    setup.candidates();
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);

    let accepted = post(&address, "/api/memories/c-release/accept", "", "{}");
    let dropped = post(&address, "/api/memories/c-search/drop", "", "{}");

    assert_eq!(
        accepted,
        (
            200,
            json!({ "ok": "release-day accepted: every runner applies it as it reads the log" })
                .to_string()
        )
    );
    assert_eq!(dropped.0, 200, "{}", dropped.1);
    let deadline = Instant::now() + Duration::from_secs(30);
    let applied = [
        (json!("c-release"), json!("accepted")),
        (json!("c-search"), json!("dropped")),
    ];
    while setup.candidate_states() != applied {
        assert!(
            Instant::now() < deadline,
            "the daemon never applied them: {:?}",
            setup.candidate_states()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let again = post(&address, "/api/memories/c-release/accept", "", "{}");
    assert_eq!(
        again,
        (
            409,
            json!({ "error": "candidate c-release is accepted" }).to_string()
        )
    );
    assert_eq!(post(&address, "/api/memories/nope/accept", "", "{}").0, 404);
    assert_eq!(
        post(&address, "/api/memories/c-search/accept", "", r#"{"x":1}"#).0,
        400
    );
    assert_eq!(
        post(
            &address,
            "/api/memories/c-search/accept",
            "Origin: http://evil.example\r\n",
            "{}"
        )
        .0,
        403
    );
}

#[test]
fn each_memory_candidate_on_the_desk_says_whether_it_replaces_a_memory_runs_get_and_its_current_text()
 {
    let mut setup = Setup::new(
        "web-memories-desk",
        &format!("{SERVE}\n[kit]\nrepo = \"kit\"\n"),
    );
    let kit = setup.dir.join("home/kit/c0ffee/memories");
    fs::create_dir_all(&kit).unwrap();
    fs::write(
        kit.join("kit-fact.md"),
        "---\nname: kit-fact\ndescription: Where the kit lives.\n---\nThe kit lives in git.\n",
    )
    .unwrap();
    let memories = setup.dir.join("factory/memories");
    fs::create_dir_all(&memories).unwrap();
    fs::write(
        memories.join("release-day.md"),
        "---\nname: release-day\ndescription: When releases go out.\n---\nReleases go out on Tuesdays.\n",
    )
    .unwrap();
    setup.seed();
    setup.candidates();
    let unchecked = setup.priory(&["memories", &setup.factory(), "--json"]);
    succeeded(&unchecked);
    let unchecked: Value = serde_json::from_slice(&unchecked.stdout).unwrap();
    assert_eq!(
        unchecked["candidates"][1]["replaces"],
        Value::Null,
        "with a kit no commit of which is checked out here, whether it replaces one is unknown"
    );
    setup
        .db()
        .execute_batch(
            "INSERT INTO kit (id, kit_commit) VALUES (1, 'c0ffee');
             INSERT INTO memory_candidates (id, name, key, written, logged)
             VALUES ('c-forget', 'kit-fact', 'docs-1', '2026-11-17T11:30:00Z', 3)",
        )
        .unwrap();
    let listed = setup.priory(&["memories", &setup.factory(), "--json"]);
    let address = setup.start(&["serve", &setup.factory()]);

    let desk = api(&address, "/api/desk");

    let item = desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "memories")
        .unwrap_or_else(|| panic!("{desk}"));
    let fields: Vec<(&Value, &Value, &Value)> = item["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|candidate| {
            (
                &candidate["name"],
                &candidate["replaces"],
                &candidate["current_text"],
            )
        })
        .collect();
    assert_eq!(
        fields,
        [
            (
                &json!("release-day"),
                &json!(true),
                &json!("Releases go out on Tuesdays.")
            ),
            (&json!("search-staging"), &json!(false), &Value::Null),
            (
                &json!("kit-fact"),
                &json!(true),
                &json!("The kit lives in git.")
            ),
        ]
    );
    succeeded(&listed);
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(
        listed["candidates"], item["candidates"],
        "priory memories DIR --json, which Herdr reads, marks them the same"
    );
}

#[test]
fn a_day_cap_reached_pushes_its_line_once() {
    let settings = format!("{SERVE}\n[caps]\nday = 1.0\n");
    let mut setup = Setup::new("push-cap", &settings);
    fs::write(
        setup.dir.join("factory/prices.toml"),
        "[\"claude-fake-5\"]\ninput = 1.0\noutput = 0.0\ncache_read = 0.0\ncache_write = 0.0\n",
    )
    .unwrap();
    setup.seed();
    // No task starts, so none turns blocked and sends an alarm of its own.
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    let phone = setup.subscribe(&address, "https://web.push.apple.com/phone");
    let db = setup.db();
    // The daemon counts the spend in its day, so the spend and that read must fall in one day.
    let left: i64 = db
        .query_row(
            "SELECT strftime('%s', 'now', 'localtime', 'start of day', '+1 day', 'utc')
               - strftime('%s', 'now')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    if left < 60 {
        std::thread::sleep(Duration::from_secs(left.unsigned_abs() + 1));
    }

    // Two million input tokens at a dollar per million: $2.00 of today's $1.00.
    db.execute(
        "INSERT INTO trace (id, type, time, event) VALUES ('spent-1', 'factory.step.ended',
           strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
           '{\"data\":{\"decider\":\"model\",\"model\":\"claude-fake-5\",\"tokens\":{\"input\":2000000}}}')",
        [],
    )
    .unwrap();
    setup.until_pushes(1);
    let ask = setup.ask_more(&db, "Merge the docs fix?");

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
            json!({
                "title": "spend cap reached: factory spent $2.00 of its day cap of $1.00; its new runs wait for the next day",
                "url": "/"
            }),
            json!({ "title": "Merge the docs fix?", "url": format!("/?card=ask%3A{ask}") }),
        ]
    );
}

/// Trigger `daily`, which keeps 500 entries and reads `other`, and trigger `other`.
const DAILY: &str = "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"07:00\"\nworkflow = \"implement\"\n\n[journal]\nkeep = 500\nreads = [\"other\"]\n";
const OTHER: &str =
    "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"08:00\"\nworkflow = \"implement\"\n";

/// The journal tables, as a reply holds them, to see that a refused write changed nothing.
fn journal_rows(db: &rusqlite::Connection) -> String {
    let rows: Vec<String> = db
        .prepare(
            "SELECT json_array(id, kind, body, written) FROM journal_entries
             UNION ALL SELECT json_array(name, body, written) FROM journal_documents",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    rows.join("\n")
}

#[test]
fn the_journal_endpoints_list_page_and_show_documents_and_refuse_every_write() {
    let mut setup = Setup::new("journals", SERVE);
    setup.seed();
    for (name, text) in [("daily", DAILY), ("other", OTHER)] {
        let file = setup.dir.join(format!("factory/triggers/{name}.toml"));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "INSERT INTO journal_entries (id, trigger, kind, body, task, runner, written, at, seq) VALUES
           ('e1', 'daily', 'run', '{\"run\":1}', 'cli:docs-1', 'a', '2026-11-17T07:00:00Z', 0, 1),
           ('e2', 'daily', 'note', '{\"summary\":\"<b>hi</b>\"}', '', NULL, '2026-11-17T08:00:00Z', 0, 2);
         INSERT INTO journal_documents (trigger, name, id, body, task, runner, written, seq) VALUES
           ('daily', 'history', 'd1', '{\"seen\":[1]}', 'cli:docs-1', 'a', '2026-11-17T07:30:00Z', 3);",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let listed = api(&address, "/api/journals");
    let daily = &listed["journals"][0];
    assert_eq!(daily["trigger"], "daily");
    assert_eq!(
        (daily["entries"].clone(), daily["documents"].clone()),
        (json!(2), json!(1))
    );
    assert_eq!(daily["bytes"], 9 + 23 + 12);
    assert_eq!(daily["limit"], 8 * 1024 * 1024);
    assert_eq!(daily["written"], "2026-11-17T08:00:00Z");
    assert_eq!(
        (daily["keep"].clone(), daily["reads"].clone()),
        (json!(500), json!(["other"]))
    );
    assert_eq!(daily["summary"], "<b>hi</b>");
    assert_eq!(daily.get("last"), None, "the list sends no entry body");

    let page = api(&address, "/api/journals/daily");
    let kinds: Vec<&Value> = page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["kind"])
        .collect();
    assert_eq!(kinds, [&json!("note"), &json!("run")], "newest first");
    assert_eq!(page["entries"][1]["task_id"], 1);
    assert_eq!(page["kinds"], json!(["note", "run"]));
    assert_eq!(page["next"], Value::Null);
    let runs = api(&address, "/api/journals/daily?kind=run");
    assert_eq!(runs["entries"].as_array().unwrap().len(), 1);
    let older = api(&address, "/api/journals/daily?before=2");
    assert_eq!(older["entries"][0]["id"], "e1");
    let documents = api(&address, "/api/journals/daily/documents");
    assert_eq!(documents["documents"][0]["name"], "history");
    assert_eq!(documents["documents"][0]["bytes"], 12);
    assert_eq!(documents["documents"][0]["task_id"], 1);
    assert_eq!(
        documents["documents"][0].get("body"),
        None,
        "the list sends no body"
    );
    let opened = api(&address, "/api/journals/daily/documents/history");
    assert_eq!(opened["body"], json!({ "seen": [1] }));
    assert_eq!(
        get(
            &address,
            "/api/journals/daily/documents/nothing",
            Some(TOKEN)
        )
        .0,
        404
    );
    assert_eq!(
        get(&address, "/api/journals/daily?before=x", Some(TOKEN)).0,
        400
    );
    assert_eq!(get(&address, "/api/journals", None).0, 401);

    let before = journal_rows(&db);
    for path in [
        "/api/journals",
        "/api/journals/daily",
        "/api/journals/daily/documents",
        "/api/journals/daily/documents/history",
    ] {
        assert_eq!(post(&address, path, "", "{}").0, 405, "POST {path}");
        for method in ["PUT", "DELETE"] {
            let (status, _) = raw(
                &address,
                &format!(
                    "{method} {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\nConnection: close\r\n\r\n"
                ),
            );
            assert_eq!(status, 405, "{method} {path}");
        }
    }
    assert_eq!(journal_rows(&db), before, "a refused write changed nothing");
}
