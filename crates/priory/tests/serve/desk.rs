use super::*;

impl Setup {
    /// `seed_risks`, with each ask asked at its own minute and task 2 blocked last.
    fn seed_ranks(&self) {
        self.seed_risks();
        let db = rusqlite::Connection::open(self.dir.join("priory.db")).unwrap();
        db.execute_batch(
            "UPDATE asks SET created = CASE id WHEN 1 THEN '2026-11-17T10:05:00Z'
               WHEN 2 THEN '2026-11-17T10:01:00Z' WHEN 3 THEN '2026-11-17T10:04:00Z'
               WHEN 4 THEN '2026-11-17T10:00:00Z' ELSE '2026-11-17T10:02:00Z' END;
             UPDATE tasks SET state = 'blocked', reason = 'tests fail',
               changed = '2026-11-17T11:00:00Z' WHERE id = 2;",
        )
        .unwrap();
    }
}

#[test]
fn the_desk_ranks_alarms_then_irreversible_asks_then_plans_then_the_rest_each_oldest_first() {
    let setup = Setup::new("desk-rank", "name = \"demo\"\n");
    setup.seed_ranks();

    let desk = json_of(&setup, "desk");

    assert_eq!(
        ranked(&desk),
        [
            (json!("blocked"), json!(2)),
            (json!("ask"), json!(3)),
            (json!("ask"), json!(1)),
            (json!("ask"), json!(2)),
            (json!("ask"), json!(4)),
            (json!("ask"), json!("review-7")),
        ]
    );
    assert_eq!(desk["next"]["kind"], "blocked");
    assert_eq!(desk["next"]["why"], "work stopped and waits on a person");
    assert_eq!(desk["ranked"][2]["why"], "it lets step `open-pr` run");
    assert_eq!(desk["ranked"][3]["why"], "it approves a plan");
}

#[test]
fn a_command_ask_says_what_it_runs_and_where() {
    let setup = Setup::new("desk-why-command", "name = \"demo\"\n");
    setup.seed_ranks();

    let desk = json_of(&setup, "desk");

    assert_eq!(desk["ranked"][1]["id"], 3);
    assert_eq!(desk["ranked"][1]["why"], "it runs `make` in worktree");
}

#[test]
fn an_approval_recorded_before_the_step_was_kept_keeps_the_general_why() {
    let setup = Setup::new("desk-why-upgraded", "name = \"demo\"\n");
    setup.seed_ranks();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("UPDATE irreversible_asks SET lets = ''", [])
        .unwrap();

    let desk = json_of(&setup, "desk");

    assert_eq!(desk["ranked"][2]["id"], 1);
    assert_eq!(
        desk["ranked"][2]["why"],
        "its answer lets an irreversible step run"
    );
}

#[test]
fn an_ask_that_reviews_a_pull_request_ranks_with_the_irreversible_ones() {
    let setup = Setup::new("desk-rank-review", "name = \"demo\"\n");
    setup.seed_ranks();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE tasks SET key = 'github:owner/repo:pulls/43:review:octocat' WHERE id = 3",
        [],
    )
    .unwrap();
    db.execute(
        "UPDATE asks SET created = '2026-11-17T10:03:00Z' WHERE id = 4",
        [],
    )
    .unwrap();

    let desk = json_of(&setup, "desk");

    assert_eq!(
        ranked(&desk)[1..4],
        [
            (json!("ask"), json!(4)),
            (json!("ask"), json!(3)),
            (json!("ask"), json!(1)),
        ]
    );
    assert_eq!(desk["ranked"][1]["why"], "it reviews a pull request");
}

#[test]
fn a_snoozed_item_never_ranks_even_when_the_desk_shows_it() {
    let setup = Setup::new("desk-rank-snoozed", "name = \"demo\"\n");
    setup.seed_ranks();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "INSERT INTO snoozes (kind, item, task, snoozed, until)
           VALUES ('task', 2, 2, '2026-11-17T11:00:00Z', '2999-01-01T00:00:00Z'),
                  ('ask', 3, 3, '2026-11-17T11:00:00Z', '2999-01-01T00:00:00Z');",
    )
    .unwrap();

    let output = setup.priory(&["desk", "--json", "--all"]);
    succeeded(&output);
    let desk: Value = serde_json::from_slice(&output.stdout).unwrap();

    assert_eq!(
        ranked(&desk)[..2],
        [(json!("ask"), json!(1)), (json!("ask"), json!(2)),]
    );
    assert_eq!(desk["next"]["id"], 1);
    assert_eq!(desk["ranked"].as_array().unwrap().len(), 4);
}

#[test]
fn a_failing_intake_ranks_as_an_alarm_whose_title_names_the_source_not_the_error() {
    let setup = Setup::new("desk-rank-intake", "name = \"demo\"\n");
    setup.seed_ranks();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "INSERT INTO inbox (seq, id, time, type, subject, data, links, outcome)
         VALUES (900, 'r900', '2026-11-17T09:00:00Z', 'priory.report', 'intake',
           '{\"line\":\"github: HTTP 401: token abc\"}', '[]', '')",
        [],
    )
    .unwrap();

    let desk = json_of(&setup, "desk");

    assert_eq!(
        (
            &desk["next"]["kind"],
            &desk["next"]["title"],
            &desk["next"]["why"]
        ),
        (
            &json!("report"),
            &json!("the intake fails to poll github"),
            &json!("work stopped and waits on a person")
        )
    );
}

#[test]
fn the_desk_endpoints_next_is_the_clis() {
    let mut setup = Setup::new("desk-rank-api", SERVE);
    setup.seed_ranks();
    let address = setup.start(&["serve", &setup.factory()]);

    let served = api(&address, "/api/desk");

    assert_eq!(served["next"], json_of(&setup, "desk")["next"]);
    assert_eq!(
        (&served["next"]["kind"], &served["next"]["title"]),
        (&json!("blocked"), &json!("task cli:docs-2 blocked"))
    );
}

#[test]
fn the_desk_endpoint_lists_since_you_looked_for_a_person_as_the_cli_does() {
    let mut setup = Setup::new("looked", SERVE);
    setup.seed();
    let before = json_of(&setup, "desk")["revision"].clone();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "INSERT INTO trace (id, type, time, event) VALUES ('e1', 'factory.step.ended',
           '2999-01-01T00:00:00.000Z',
           '{\"data\":{\"task\":\"1\",\"step\":\"implement\",\"outcome\":\"passed\"}}')",
        [],
    )
    .unwrap();
    assert_ne!(json_of(&setup, "desk")["revision"], before);
    succeeded(&setup.priory(&["seen", "--person", "Ana Li", "--at", "2998-01-01T00:00:00Z"]));
    let address = setup.start(&["serve", &setup.factory()]);

    let mine = api(&address, "/api/desk");
    let ana = api(&address, "/api/desk?person=Ana%20Li");

    assert_eq!(mine, json_of(&setup, "desk"));
    assert!(mine["since_you_looked"].as_array().unwrap().len() > 1);
    let cli: Value = serde_json::from_slice(
        &setup
            .priory(&["desk", "--json", "--person", "Ana Li"])
            .stdout,
    )
    .unwrap();
    assert_eq!(ana, cli);
    assert_eq!(
        ana["since_you_looked"],
        json!([{ "time": "2999-01-01T00:00:00.000Z", "task": 1, "key": "cli:docs-1",
                 "what": "factory.step.ended implement: passed" }])
    );
    for path in [
        "/api/desk?person=%zz",
        "/api/desk?person=%2",
        "/api/desk?who=me",
        "/api/desk?person=Ana%20Li&who=me",
        "/api/desk?person=a&person=b",
    ] {
        assert_eq!(get(&address, path, Some(TOKEN)).0, 400, "{path}");
    }
}

#[test]
fn seen_through_its_endpoint_records_the_visit_as_the_cli_verb_does() {
    let mut setup = Setup::new("web-seen", SERVE);
    setup.seed();
    let address = setup.start(&["daemon", &setup.factory()]);
    let body = r#"{"at": "2000-01-01T00:00:00.250+01:00"}"#;

    let foreign = post(
        &address,
        "/api/seen",
        "Origin: http://evil.example\r\n",
        body,
    );
    let bad = post(&address, "/api/seen", "", r#"{"at": "yesterday"}"#);
    let extra = post(
        &address,
        "/api/seen",
        "",
        r#"{"at": "2998-01-01T00:00:00Z", "person": "Ana"}"#,
    );

    assert_eq!(foreign.0, 403, "{}", foreign.1);
    assert_eq!(bad.0, 400, "{}", bad.1);
    assert_eq!(extra.0, 400, "{}", extra.1);
    assert!(json_of(&setup, "desk")["last_visit"].is_null());
    let seen = post(&address, "/api/seen", "", body);
    assert_eq!(seen.0, 200, "{}", seen.1);
    assert_eq!(
        json_of(&setup, "desk")["last_visit"],
        "1999-12-31T23:00:00Z"
    );
}

#[test]
fn seen_of_a_task_through_its_endpoint_clears_only_that_tasks_changed_mark() {
    let mut setup = Setup::new("web-seen-task", SERVE);
    let address = setup.start(&["daemon", &setup.factory()]);
    // Blocked tasks wait on a person, so only this test changes them.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source) VALUES
           (1, 'issue-1', 'implement', 'work', 'blocked', 'default', 'cli', 'cli-1'),
           (2, 'issue-2', 'implement', 'work', 'blocked', 'default', 'cli', 'cli-2');",
    )
    .unwrap();
    let changed = || {
        let tasks = api(&address, "/api/tasks");
        let tasks = tasks["tasks"].as_array().unwrap().iter();
        tasks
            .map(|task| (task["id"].as_i64().unwrap(), task["changed"].is_string()))
            .collect::<Vec<_>>()
    };

    let seen = post(
        &address,
        "/api/seen",
        "",
        r#"{"at": "2000-01-01T00:00:00Z"}"#,
    );
    assert_eq!(seen.0, 200, "{}", seen.1);
    assert_eq!(
        api(&address, "/api/tasks")["last_visit"],
        "2000-01-01T00:00:00Z"
    );
    assert_eq!(changed(), [(1, true), (2, true)]);
    // A visit counts changes from its own second on, so it comes a second after the inserts.
    std::thread::sleep(Duration::from_millis(1100));
    // A clock ahead is taken as now, so the task's next change still shows.
    let task = r#"{"at": "2998-01-01T00:00:00Z", "task": 1}"#;
    let seen = post(&address, "/api/seen", "", task);
    assert_eq!(seen.0, 200, "{}", seen.1);

    assert_eq!(changed(), [(1, false), (2, true)]);
    std::thread::sleep(Duration::from_millis(1100));
    db.execute("UPDATE tasks SET step = 'review' WHERE id = 1", [])
        .unwrap();
    assert_eq!(changed(), [(1, true), (2, true)]);

    // A desk visit from a clock ahead is taken as now too.
    std::thread::sleep(Duration::from_millis(1100));
    let desk = r#"{"at": "2998-01-01T00:00:00Z"}"#;
    let seen = post(&address, "/api/seen", "", desk);
    assert_eq!(seen.0, 200, "{}", seen.1);
    let visit = api(&address, "/api/tasks")["last_visit"].clone();
    assert!(visit.as_str().unwrap() < "2998", "{visit}");
    assert_eq!(changed(), [(1, false), (2, false)]);
    std::thread::sleep(Duration::from_millis(1100));
    db.execute("UPDATE tasks SET step = 'review' WHERE id = 2", [])
        .unwrap();
    assert_eq!(changed(), [(1, false), (2, true)]);
}

#[test]
fn autopilot_off_through_its_endpoint_ends_it_as_the_cli_verb_does() {
    let mut setup = Setup::new("web-autopilot-off", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["autopilot", "on", &setup.factory(), "--for", "1h"]));
    let address = setup.start(&["daemon", &setup.factory()]);

    let bad = post(&address, "/api/autopilot/off", "", r#"{"for": "1h"}"#);
    assert_eq!(bad.0, 400, "{}", bad.1);
    assert!(json_of(&setup, "desk")["autopilot"].is_object());
    let off = post(&address, "/api/autopilot/off", "", "{}");
    let again = post(&address, "/api/autopilot/off", "", "{}");

    assert_eq!(off.0, 200, "{}", off.1);
    assert_eq!(
        serde_json::from_str::<Value>(&off.1).unwrap(),
        json!({ "ok": "autopilot is off: see `priory autopilot report`", "untold": null })
    );
    assert_eq!(
        serde_json::from_str::<Value>(&again.1).unwrap()["ok"],
        "autopilot was not on"
    );
    assert!(json_of(&setup, "desk")["autopilot"].is_null());
}

#[test]
fn autopilot_off_without_a_daemon_gets_503_and_stays_on() {
    let mut setup = Setup::new("web-autopilot-no-daemon", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["autopilot", "on", &setup.factory(), "--for", "1h"]));
    let address = setup.start(&["serve", &setup.factory()]);

    let (status, body) = post(&address, "/api/autopilot/off", "", "{}");

    assert_eq!(status, 503, "{body}");
    assert!(json_of(&setup, "desk")["autopilot"].is_object());
}
