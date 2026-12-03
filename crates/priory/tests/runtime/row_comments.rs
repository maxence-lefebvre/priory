use super::*;

#[test]
fn a_comment_on_a_row_stores_shows_as_a_thread_and_wakes_the_task_with_one_line() {
    let setup = asleep_on_a_report("report-comment", &bonjour(serde_json::Value::Null));

    let commented = setup.priory(&[
        "report",
        "comment",
        "fnd-2409",
        "--expected",
        "1",
        "Check the release branch first",
    ]);

    assert!(commented.status.success(), "{commented:?}");
    assert_eq!(
        String::from_utf8_lossy(&commented.stdout),
        "comment 1 on row fnd-2409 at revision 2\n"
    );
    let shown = shown(&setup);
    assert_eq!(shown["revision"], 2);
    let thread = &shown["sections"][0]["rows"][0]["comments"][0];
    assert_eq!(
        [
            &thread["id"],
            &thread["author"],
            &thread["text"],
            &thread["resolved"]
        ],
        [
            &json!(1),
            &json!("person"),
            &json!("Check the release branch first"),
            &json!(false)
        ]
    );
    assert!(
        thread["created"]
            .as_str()
            .is_some_and(|at| at.ends_with('Z')),
        "{thread}"
    );
    assert_eq!(thread["replies"], json!([]));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert_eq!(
        setup.typed()[2].lines().next(),
        Some(
            "The person commented on row fnd-2409 in your report (reply with `priory report reply 1 TEXT`): Check the release branch first"
        )
    );
}

#[test]
fn a_comment_on_a_rows_key_lands_on_that_row() {
    let setup = asleep_on_a_report("report-comment-key", &ask_rows(&["cache.ship"]));

    let commented = setup.priory(&["report", "comment", "cache.ship", "--expected", "1", "Why?"]);

    assert!(commented.status.success(), "{commented:?}");
    let comments = &shown(&setup)["sections"][0]["rows"][0]["comments"];
    assert_eq!(comments[0]["text"], "Why?", "{comments}");
}

#[test]
fn a_comment_on_an_id_lands_on_that_row_before_a_newer_reports_key() {
    let setup = asleep_on_a_report("report-comment-id-first", &ask_rows(&["cache.ship"]));
    // Task 2's newer report has a row whose key is task 1's row id.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "CREATE TEMP TABLE copy AS SELECT * FROM tasks WHERE id = 1;
         UPDATE copy SET id = 2, key = 'cli:other';
         INSERT INTO tasks SELECT * FROM copy;
         INSERT INTO reports SELECT 2, 1, json_set(report,
             '$.sections[0].rows[0].id', 'other', '$.sections[0].rows[0].key', 'ask-cache.ship'),
           '9999-01-01T00:00:00Z' FROM reports WHERE task = 1;",
    )
    .unwrap();
    drop(db);

    let commented = setup.priory(&[
        "report",
        "comment",
        "ask-cache.ship",
        "--expected",
        "1",
        "Why?",
    ]);

    assert!(commented.status.success(), "{commented:?}");
    assert_eq!(
        String::from_utf8_lossy(&commented.stdout),
        "comment 1 on row ask-cache.ship at revision 2\n"
    );
}

/// A report with one row per outside ask, whose `Dismiss ask` and `Not today` act on it.
fn ask_rows(asks: &[&str]) -> serde_json::Value {
    let rows: Vec<serde_json::Value> = asks
        .iter()
        .map(|ask| {
            json!({
                "id": format!("ask-{ask}"), "key": ask, "text": "Ship the cache today?",
                "pick": { "id": format!("2026-11-23_t1_ask_{ask}"),
                          "options": ["Not today", "Dismiss ask"],
                          "asks": {
                              "Not today": { "act": "snooze", "ask": ask, "until": "2099-11-24T06:00:00Z" },
                              "Dismiss ask": { "act": "dismiss", "ask": ask },
                          } },
                "comments": []
            })
        })
        .collect();
    json!({
        "date": "2026-11-23",
        "since": "2026-11-22T18:00:00+01:00",
        "greeting": "Bonjour, Max",
        "sections": [{ "id": "agree", "title": "To agree", "rows": rows }]
    })
}

#[test]
fn a_pick_on_an_ask_row_dismisses_or_snoozes_the_ask_and_wakes_no_agent() {
    let setup = asleep_on_a_report("report-ask-pick", &ask_rows(&["cache.ship", "cache.notes"]));
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);
    setup.priory(&["ask", "cache.notes", &fleet_ask(&["ship", "wait"])]);
    let prompts = setup.rows("outbox").len();

    let dismissed = setup.priory(&[
        "report",
        "pick",
        "2026-11-23_t1_ask_cache.ship",
        "Dismiss ask",
        "--expected",
        "1",
    ]);
    let snoozed = setup.priory(&[
        "report",
        "pick",
        "2026-11-23_t1_ask_cache.notes",
        "Not today",
        "--expected",
        "2",
    ]);

    assert!(dismissed.status.success(), "{dismissed:?}");
    assert!(snoozed.status.success(), "{snoozed:?}");
    let asks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    let asks = &asks["asks"];
    assert_eq!(
        [&asks[0]["id"], &asks[0]["withdrawn_reason"]],
        ["cache.ship", "dismissed"]
    );
    assert_eq!([&asks[1]["id"], &asks[1]["state"]], ["cache.notes", "open"]);
    assert_eq!(asks[1]["snoozed_until"], "2099-11-24T06:00:00Z");
    let rows = &shown(&setup)["sections"][0]["rows"];
    assert_eq!(rows[0]["pick"]["applied"], "dismissed");
    assert_eq!(
        rows[1]["pick"]["applied"],
        "snoozed until 2099-11-24T06:00:00Z"
    );
    assert_eq!(
        setup.rows("outbox").len(),
        prompts,
        "no prompt for the agent"
    );
}

#[test]
fn a_snooze_pick_made_after_its_time_snoozes_until_the_next_six_utc() {
    let mut report = ask_rows(&["cache.notes"]);
    report["sections"][0]["rows"][0]["pick"]["asks"]["Not today"]["until"] =
        json!("2020-01-01T06:00:00Z");
    let setup = asleep_on_a_report("report-ask-snooze-late", &report);
    setup.priory(&["ask", "cache.notes", &fleet_ask(&["ship", "wait"])]);

    let snoozed = setup.priory(&[
        "report",
        "pick",
        "2026-11-23_t1_ask_cache.notes",
        "Not today",
        "--expected",
        "1",
    ]);

    assert!(snoozed.status.success(), "{snoozed:?}");
    let asks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    let until = asks["asks"][0]["snoozed_until"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        until.ends_with("T06:00:00Z") && until.as_str() > "2026-11-23",
        "{until}"
    );
    assert_eq!(
        shown(&setup)["sections"][0]["rows"][0]["pick"]["applied"],
        format!("snoozed until {until}")
    );
}

#[test]
fn a_reply_by_the_tasks_own_agent_is_stored_and_does_not_wake_the_task() {
    let setup = asleep_on_a_report("report-agent-reply", &bonjour(serde_json::Value::Null));
    setup.hold("hold-stop");
    let commented = setup.priory(&["report", "comment", "fnd-2409", "--expected", "1", "Why?"]);
    assert!(commented.status.success(), "{commented:?}");
    let runs = setup.until("runs", |rows| rows.iter().any(|row| row[6] == "-"));
    let session = runs.iter().find(|row| row[6] == "-").unwrap()[4].clone();
    let prompts = setup.rows("outbox").len();

    let replied = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_SESSION", &session)
        .args(["report", "reply", "1", "Because the release is cut today"])
        .output()
        .unwrap();

    assert!(replied.status.success(), "{replied:?}");
    assert_eq!(
        String::from_utf8_lossy(&replied.stdout),
        "reply 2 in thread 1 at revision 3\n"
    );
    let replies = &shown(&setup)["sections"][0]["rows"][0]["comments"][0]["replies"];
    assert_eq!(
        [
            &replies[0]["id"],
            &replies[0]["author"],
            &replies[0]["text"]
        ],
        [
            &json!(2),
            &json!("agent"),
            &json!("Because the release is cut today")
        ]
    );
    assert_eq!(setup.rows("outbox").len(), prompts);
    setup.release("hold-stop");
}

#[test]
fn resolve_and_reopen_change_the_threads_state_and_a_resolved_thread_takes_no_reply() {
    let setup = asleep_on_a_report("report-resolve", &bonjour(serde_json::Value::Null));
    let commented = setup.priory(&["report", "comment", "fnd-2409", "--expected", "1", "Why?"]);
    assert!(commented.status.success(), "{commented:?}");
    let resolved =
        |setup: &Setup| shown(setup)["sections"][0]["rows"][0]["comments"][0]["resolved"].clone();

    let resolve = setup.priory(&["report", "resolve", "1"]);

    assert_eq!(
        String::from_utf8_lossy(&resolve.stdout),
        "thread 1 is resolved at revision 3\n"
    );
    assert_eq!(resolved(&setup), true);
    let refused = setup.priory(&["report", "reply", "1", "One more thing"]);
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory report reply: thread 1 is resolved: reopen it to reply\n"
    );
    let reopen = setup.priory(&["report", "reopen", "1"]);
    assert_eq!(
        String::from_utf8_lossy(&reopen.stdout),
        "thread 1 is open at revision 4\n"
    );
    assert_eq!(resolved(&setup), false);
}

#[test]
fn a_comment_at_a_stale_revision_is_refused_and_stores_nothing() {
    let setup = asleep_on_a_report("report-comment-stale", &bonjour(serde_json::Value::Null));

    let stale = setup.priory(&["report", "comment", "fnd-2409", "--expected", "7", "Why?"]);

    assert!(!stale.status.success());
    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        "priory report comment: task 1's report is at revision 1, not 7\n"
    );
    let shown = shown(&setup);
    assert_eq!(shown["revision"], 1);
    assert_eq!(shown["sections"][0]["rows"][0]["comments"], json!([]));
    assert_eq!(setup.rows("tasks")[0][4], "asleep");
}

#[test]
fn rows_that_share_an_id_in_two_sections_share_their_threads() {
    let mut report = bonjour(serde_json::Value::Null);
    report["sections"][1]["rows"] = json!([{ "id": "fnd-2409", "text": "Moved to review" }]);
    let setup = asleep_on_a_report("report-shared-row", &report);

    let commented = setup.priory(&["report", "comment", "fnd-2409", "--expected", "1", "Why?"]);

    assert!(commented.status.success(), "{commented:?}");
    let shown = shown(&setup);
    let first = &shown["sections"][0]["rows"][0]["comments"];
    assert_eq!(first[0]["text"], "Why?");
    assert_eq!(&shown["sections"][1]["rows"][0]["comments"], first);
}
