use super::*;

#[test]
fn a_report_put_from_a_file_reads_back_in_its_order_with_its_task_and_revision() {
    let setup = Setup::new("report-put", SERVE);
    setup.seed();
    let file = setup.dir.join("report.json");
    fs::write(&file, report().to_string()).unwrap();

    let put = setup.priory(&["report", "put", "1", file.to_str().unwrap()]);

    succeeded(&put);
    assert_eq!(
        String::from_utf8_lossy(&put.stdout),
        "task 1's report is at revision 1\n"
    );
    let mut expected = report();
    expected["task"] = json!(1);
    expected["revision"] = json!(1);
    expected["writer"] =
        json!({ "abbot": null, "trigger": "cli", "source": "cli", "workflow": "implement" });
    expected["series"] = json!(null);
    expected["picks"] = json!({ "open": 1, "total": 1 });
    expected["comments_open"] = json!(0);
    expected["comments"] = json!([]);
    expected["older"] = json!(null);
    expected["newer"] = json!(null);
    expected["changes"] = json!(null);
    assert_eq!(setup.shown(&[])["report"], expected);
    assert_eq!(setup.shown(&["1"])["report"], expected);
}

#[test]
fn a_report_of_a_bad_shape_is_refused_with_why_and_nothing_stored() {
    let setup = Setup::new("report-bad", SERVE);
    setup.seed();
    let mut untitled = report();
    untitled["sections"][1]
        .as_object_mut()
        .unwrap()
        .remove("title");
    let mut stray = report();
    stray["sections"][0]["rows"][0]["pick"]["recommended"] = json!("Maybe");
    let mut commented = report();
    commented["sections"][1]["rows"][0]["comments"] = json!([{ "text": "hi" }]);
    let cases = [
        (untitled, "missing field `title`"),
        (
            stray,
            r#"pick "2026-11-20_sentry_eng-2409": "Maybe" is not one of its options"#,
        ),
        (commented, r#"section "backlog": comments must be empty"#),
    ];

    for (report, why) in cases {
        let put = setup.put("1", &report);

        assert!(!put.status.success());
        let stderr = String::from_utf8_lossy(&put.stderr);
        assert!(
            stderr.starts_with("priory report put: the report is refused: ")
                && stderr.contains(why),
            "{stderr}"
        );
    }
    let shown = setup.priory(&["report", "show", "--json"]);
    assert!(!shown.status.success());
    assert_eq!(
        String::from_utf8_lossy(&shown.stderr),
        "priory report show: no task has a report\n"
    );
}

#[test]
fn the_report_endpoints_return_what_report_show_json_prints() {
    let mut setup = Setup::new("report-api", SERVE);
    setup.seed();
    succeeded(&setup.put("2", &report()));
    let mut first = report();
    first["greeting"] = json!("Earlier");
    first["sections"][0]["rows"][0]["pick"]["id"] = json!("2026-11-20_sentry_other");
    succeeded(&setup.put("1", &first));
    let address = setup.start(&["serve", &setup.factory()]);

    // The page also reads who takes the comments and whether the person opened the report, which
    // `report show` does not print.
    let served = |path: &str| {
        let mut read = api(&address, path);
        assert!(read["report"]["reader"]["kind"].is_string(), "{read}");
        assert!(read["report"]["read_at"].is_null(), "{read}");
        let report = read["report"].as_object_mut().unwrap();
        report.remove("reader");
        report.remove("read_at");
        read
    };
    assert_eq!(served("/api/reports/latest"), setup.shown(&[]));
    assert_eq!(served("/api/reports/latest")["report"]["task"], 1);
    assert_eq!(served("/api/reports/2"), setup.shown(&["2"]));
    assert_eq!(get(&address, "/api/reports/3", Some(TOKEN)).0, 404);
}

#[test]
fn the_latest_report_of_a_factory_with_none_is_an_empty_state() {
    let mut setup = Setup::new("report-none", SERVE);
    setup.seed();
    let address = setup.start(&["serve", &setup.factory()]);

    let latest = api(&address, "/api/reports/latest");

    assert_eq!(latest["report"], Value::Null);
    assert!(latest["revision"].is_i64(), "{latest}");
}

#[test]
fn report_list_names_every_report_newest_first_as_its_endpoint_returns_them() {
    let mut setup = Setup::new("report-list", SERVE);
    setup.seed();
    let listed = setup.priory(&["report", "list", "--json"]);
    succeeded(&listed);
    let empty: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(empty["reports"], json!([]));
    succeeded(&setup.put("2", &report()));
    let mut later = report();
    later["date"] = json!("2026-11-21");
    later["greeting"] = json!("Later");
    later["sections"][0]["rows"][0]["pick"]["id"] = json!("2026-11-21_sentry_eng-2409");
    succeeded(&setup.put("1", &later));
    let address = setup.start(&["serve", &setup.factory()]);

    let listed = setup.priory(&["report", "list", "--json"]);

    succeeded(&listed);
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    let heads: Vec<_> = listed["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|head| {
            (
                head["task"].clone(),
                head["date"].clone(),
                head["greeting"].clone(),
                head["headline"].clone(),
                head["line"].clone(),
            )
        })
        .collect();
    assert_eq!(
        heads,
        [
            (
                json!(1),
                json!("2026-11-21"),
                json!("Later"),
                json!("Later"),
                Value::Null
            ),
            (
                json!(2),
                json!("2026-11-20"),
                json!("Bonjour, Sam"),
                json!("Bonjour, Sam"),
                Value::Null
            ),
        ]
    );
    assert!(listed["revision"].is_i64());
    assert_eq!(api(&address, "/api/reports"), listed);
}

#[test]
fn report_list_keeps_one_series_or_one_abbot_as_its_endpoint_does() {
    let mut setup = Setup::new("report-list-filters", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE tasks SET trigger = 'morning', labels = '{\"abbot\":\"wren\"}' WHERE id = 2",
        [],
    )
    .unwrap();
    succeeded(&setup.put("2", &report()));
    let mut other = report();
    other["sections"][0]["rows"][0]["pick"]["id"] = json!("2026-11-20_sentry_other");
    succeeded(&setup.put("1", &other));
    let address = setup.start(&["serve", &setup.factory()]);
    let listed = |args: &[&str]| -> Value {
        let listed = setup.priory(&[&["report", "list", "--json"], args].concat());
        succeeded(&listed);
        serde_json::from_slice(&listed.stdout).unwrap()
    };
    let tasks = |listed: &Value| -> Vec<Value> {
        let reports = listed["reports"].as_array().unwrap();
        reports.iter().map(|head| head["task"].clone()).collect()
    };

    let series = listed(&["--series", "trigger/morning"]);
    let abbot = listed(&["--abbot", "wren"]);

    assert_eq!(
        (tasks(&series), tasks(&abbot)),
        (vec![json!(2)], vec![json!(2)])
    );
    assert_eq!(series["reports"][0]["writer"]["abbot"]["id"], "wren");
    assert_eq!(
        api(&address, "/api/reports?series=trigger%2Fmorning"),
        series
    );
    assert_eq!(api(&address, "/api/reports?abbot=wren"), abbot);
    assert_eq!(tasks(&listed(&["--abbot", "nobody"])), Vec::<Value>::new());
    assert_eq!(get(&address, "/api/reports?unread=1", Some(TOKEN)).0, 400);
}

#[test]
fn an_abbots_list_keeps_an_older_report_of_a_trigger_it_owns_and_says_which_rule_kept_it() {
    let mut setup = super::abbots::with_abbot("report-list-owned");
    setup.seed();
    setup
        .db()
        .execute("UPDATE tasks SET trigger = 'standup' WHERE id = 2", [])
        .unwrap();
    succeeded(&setup.put("2", &report()));
    // As a release before the writer was kept left it.
    setup
        .db()
        .execute("UPDATE report_heads SET writer = NULL, abbot = NULL", [])
        .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let listed = setup
        .command()
        .env("PRIORY_FACTORY", setup.factory())
        .args(["report", "list", "--json", "--abbot", "bonjour"])
        .output()
        .unwrap();
    succeeded(&listed);
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();

    let reports = listed["reports"].as_array().unwrap();
    assert_eq!(
        reports
            .iter()
            .map(|head| (head["task"].clone(), head["matched"].clone()))
            .collect::<Vec<_>>(),
        [(json!(2), json!("series"))]
    );
    assert_eq!(api(&address, "/api/reports?abbot=bonjour"), listed);
}

#[test]
fn a_report_whose_pick_another_tasks_report_has_is_refused() {
    let setup = Setup::new("report-shared-pick", SERVE);
    setup.seed();
    succeeded(&setup.put("1", &report()));

    let put = setup.put("2", &report());

    assert!(!put.status.success());
    assert_eq!(
        String::from_utf8_lossy(&put.stderr),
        "priory report put: the report is refused: task 1's report already has the pick \"2026-11-20_sentry_eng-2409\"\n"
    );
    let missing = setup.priory(&["report", "show", "2", "--json"]);
    assert!(!missing.status.success());
}

#[test]
fn a_series_report_reads_by_its_date_and_a_date_with_none_names_the_nearest() {
    let setup = Setup::new("report-series-date", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("UPDATE tasks SET trigger = 'morning'", [])
        .unwrap();
    succeeded(&setup.put("2", &report()));
    let mut later = report();
    later["greeting"] = json!("Later");
    later["sections"][0]["rows"][0]["pick"]["id"] = json!("2026-11-20_sentry_other");
    succeeded(&setup.put("1", &later));
    db.execute(
        "UPDATE reports SET put = iif(task = 1, '2026-11-20T09:00:00Z', '2026-11-20T08:00:00Z')",
        [],
    )
    .unwrap();
    // Task 1's run began last too, since two reports of one date keep the order their runs began.
    db.execute_batch(
        "UPDATE inbox SET time = iif(id = (SELECT source FROM tasks WHERE id = 1),
           '2026-11-20T07:30:00Z', '2026-11-20T07:00:00Z')
         WHERE id IN (SELECT source FROM tasks WHERE id IN (1, 2));
         UPDATE task_ends SET created = iif(task = 1, '2026-11-20T07:30:00Z', '2026-11-20T07:00:00Z')
         WHERE task IN (1, 2);
         UPDATE tasks SET created = iif(id = 1, '2026-11-20T07:30:00Z', '2026-11-20T07:00:00Z')
         WHERE id IN (1, 2);",
    )
    .unwrap();
    let show = |args: &[&str]| setup.priory(&[&["report", "show"], args].concat());

    let text = show(&["--series", "trigger/morning", "--date", "2026-11-20"]);
    let json = show(&[
        "--series",
        "trigger/morning",
        "--date",
        "2026-11-20",
        "--json",
    ]);
    let gap = show(&["--series", "trigger/morning", "--date", "2026-11-19"]);

    succeeded(&text);
    let text = String::from_utf8_lossy(&text.stdout);
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("task 1 revision 1 2026-11-20: Later"));
    assert_eq!(
        lines.next(),
        Some("the run that began last of 2 reports of 2026-11-20 in its series")
    );
    succeeded(&json);
    let json: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(
        [&json["report"]["task"], &json["report"]["on_date"]],
        [&json!(1), &json!(2)]
    );
    let newest = show(&["--series", "trigger/morning", "--json"]);
    assert_eq!(
        serde_json::from_slice::<Value>(&newest.stdout).unwrap(),
        json
    );
    assert!(!gap.status.success());
    assert_eq!(
        String::from_utf8_lossy(&gap.stderr),
        "priory report show: series trigger/morning has no report of 2026-11-19: \
         the nearest are none before and 2026-11-20 after\n"
    );
    let none = show(&["--series", "trigger/noon"]);
    assert_eq!(
        String::from_utf8_lossy(&none.stderr),
        "priory report show: series trigger/noon has no report\n"
    );
    let bad = show(&["--series", "trigger/morning", "--date", "20-11-2026"]);
    assert_eq!(
        String::from_utf8_lossy(&bad.stderr),
        "priory report show: 20-11-2026 is not a YYYY-MM-DD date\n"
    );
    assert!(!show(&["1", "--series", "trigger/morning"]).status.success());
    assert!(!show(&["--date", "2026-11-20"]).status.success());
}

#[test]
fn report_list_of_a_series_names_its_runs_that_wrote_no_report_as_its_endpoint_does() {
    let mut setup = Setup::new("report-list-missing", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "UPDATE tasks SET trigger = 'morning';
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source, reason)
           VALUES (3, 'schedule:morning@2026-11-19T06:00:00Z', 'implement', 'code', 'failed',
             'morning', 'e3', 'exit 2');",
    )
    .unwrap();
    succeeded(&setup.put("2", &report()));
    let address = setup.start(&["serve", &setup.factory()]);
    let listed = |args: &[&str]| setup.priory(&[&["report", "list"], args].concat());

    let json = listed(&["--series", "trigger/morning", "--json"]);
    let text = listed(&["--series", "trigger/morning"]);

    succeeded(&json);
    let json: Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(
        json["missing"],
        json!([{ "date": "2026-11-19", "task": 3, "runner": null, "reason": "failed: exit 2" }])
    );
    assert_eq!(json["reports"][0]["task"], 2);
    assert_eq!(api(&address, "/api/reports?series=trigger%2Fmorning"), json);
    succeeded(&text);
    assert!(
        String::from_utf8_lossy(&text.stdout)
            .ends_with("missing 2026-11-19 task 3: failed: exit 2\n"),
        "{}",
        String::from_utf8_lossy(&text.stdout)
    );
    let all = api(&address, "/api/reports");
    assert_eq!(
        all.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["reports", "revision"]
    );
}

#[test]
fn a_report_of_blocks_prints_each_block_stands_in_as_rows_and_lists_its_headline() {
    let setup = Setup::new("report-blocks", SERVE);
    setup.seed();
    let mut blocks = report();
    blocks["headline"] = json!("Two fixes ship today");
    blocks["line"] = json!("CI is green and one pick waits");
    blocks["sections"] = json!([
        { "id": "n", "title": "Numbers", "kind": "stats",
          "stats": [{ "label": "Open PRs", "value": 41, "previous": 35, "better": "down" }] },
        { "id": "c", "title": "CI", "kind": "chart",
          "chart": { "form": "line", "labels": ["Mon", "Tue"], "values": [3, 4.5], "unit": "min" } },
        { "id": "t", "title": "Spend", "kind": "table",
          "table": { "columns": [{ "title": "Repo" }, { "title": "Cost", "align": "right" }],
                     "cells": [["web", "$12"], ["api", "$3.50"]] } },
        { "id": "p", "title": "Notes", "kind": "prose", "text": "Ship the cache.\nThen rest." }
    ]);
    succeeded(&setup.put("1", &blocks));

    let shown = setup.priory(&["report", "show", "1"]);
    let json = setup.shown(&["1"]);
    let listed = setup.priory(&["report", "list", "--json"]);

    succeeded(&shown);
    assert_eq!(
        String::from_utf8_lossy(&shown.stdout)
            .lines()
            .skip(1)
            .collect::<Vec<_>>(),
        [
            "Two fixes ship today",
            "CI is green and one pick waits",
            "Numbers",
            "  Open PRs: 41 (was 35)",
            "CI",
            "  Mon: 3 min",
            "  Tue: 4.5 min",
            "Spend",
            "  Repo   Cost",
            "  web     $12",
            "  api   $3.50",
            "Notes",
            "  Ship the cache.",
            "  Then rest.",
        ]
    );
    let rows: Vec<_> = json["report"]["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|section| section["rows"].as_array().unwrap().len())
        .collect();
    assert_eq!(rows, [1, 2, 3, 1]);
    assert_eq!(
        json["report"]["sections"][2]["rows"][0]["text"],
        "Repo · Cost"
    );
    let mut read_back = json["report"].clone();
    for added in [
        "task",
        "revision",
        "writer",
        "series",
        "picks",
        "comments_open",
        "comments",
        "older",
        "newer",
        "changes",
    ] {
        read_back.as_object_mut().unwrap().remove(added);
    }
    read_back["sections"][0]["stats"][0]["value"] = json!(42);
    succeeded(&setup.put("1", &read_back));
    let rewritten = setup.shown(&["1"])["report"]["sections"].clone();
    let (rewritten, read) = (rewritten.as_array().unwrap(), sections_of(&json));
    assert_eq!(rewritten[0]["rows"][0]["text"], "Open PRs: 42 (was 35)");
    assert_eq!(rewritten[1..], read[1..]);
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(
        [
            &listed["reports"][0]["headline"],
            &listed["reports"][0]["line"]
        ],
        [
            &json!("Two fixes ship today"),
            &json!("CI is green and one pick waits")
        ]
    );
}

fn sections_of(shown: &Value) -> &Vec<Value> {
    shown["report"]["sections"].as_array().unwrap()
}

#[test]
fn a_report_opened_in_the_reader_stays_read_after_a_later_write_and_the_unread_mark_follows() {
    let mut setup = Setup::new("report-read", SERVE);
    setup.seed();
    succeeded(&setup.put("1", &report()));
    setup
        .db()
        .execute(
            r#"INSERT INTO remote_reports (runner, task, key, revision, written, put, report) VALUES
                 ('a', 7, 'cli:c', 1, 1, '2026-11-19T09:00:00Z',
                  '{"date":"2026-11-19","greeting":"Yo","sections":[]}')"#,
            [],
        )
        .unwrap();
    let address = setup.start(&["daemon", &setup.factory()]);
    let read = |report: &str| {
        let body = json!({ "report": report }).to_string();
        post(&address, "/api/reports/read", "", &body)
    };
    let read_at = |task: Value| {
        let listed = api(&address, "/api/reports")["reports"].clone();
        let head = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|head| head["task"] == task);
        head.unwrap()["read_at"].clone()
    };
    let unread = || api(&address, "/api/reports/unread")["unread"].clone();
    assert_eq!(unread(), true);

    // The daemon serves before its loop runs, and serve gives up on a reply after 10 s.
    let deadline = Instant::now() + Duration::from_secs(60);
    let (status, reply) = loop {
        let (status, reply) = read("1");
        if status != 504 || Instant::now() > deadline {
            break (status, reply);
        }
    };

    assert_eq!(status, 200, "{reply}");
    let first = read_at(json!(1));
    assert!(first.is_string(), "{first}");
    assert_eq!(api(&address, "/api/reports/1")["report"]["read_at"], first);
    assert_eq!(read("1").0, 200);
    succeeded(&setup.put("1", &report()));
    assert_eq!(read_at(json!(1)), first, "a later write leaves it read");
    assert_eq!(unread(), true, "another runner's report is still unread");
    assert_eq!(read("a:7").0, 200);
    assert_eq!(unread(), false);
    setup
        .db()
        .execute("UPDATE remote_reports SET key = 'cli:d' WHERE task = 7", [])
        .unwrap();
    assert_eq!(
        read_at(json!("a:7")),
        Value::Null,
        "a reused number is a new report"
    );
    assert_eq!(unread(), true);
    assert_eq!(read("9").0, 404);
    assert_eq!(read("a:8").0, 404);
    assert_eq!(
        post(&address, "/api/reports/read", "", r#"{"task": 1}"#).0,
        400
    );
}

#[test]
fn the_compare_read_pairs_two_reports_of_a_series_by_row_key_and_the_show_read_counts_them() {
    let mut setup = Setup::new("report-compare", SERVE);
    setup.seed();
    setup
        .db()
        .execute("UPDATE tasks SET trigger = 'morning'", [])
        .unwrap();
    succeeded(&setup.put("2", &report()));
    let mut later = report();
    later["date"] = json!("2026-11-21");
    later["sections"][0]["rows"][0]["id"] = json!("eng-2410");
    later["sections"][0]["rows"][0]["key"] = json!("ENG-2410");
    later["sections"][0]["rows"][0]["pick"]["id"] = json!("2026-11-21_sentry_eng-2410");
    succeeded(&setup.put("1", &later));
    let address = setup.start(&["serve", &setup.factory()]);

    let compared = api(&address, "/api/reports/compare?report=1&against=2");
    let shown = api(&address, "/api/reports/1");

    assert_eq!(compared["series"], "trigger/morning", "{compared}");
    assert_eq!(compared["new"][0]["key"], "ENG-2410", "{compared}");
    assert_eq!(compared["gone"][0]["key"], "ENG-2409", "{compared}");
    assert_eq!(compared["kept"], json!([]), "{compared}");
    let changes = &shown["report"]["changes"];
    assert_eq!(changes["with"], 2, "{shown}");
    assert_eq!(
        (changes["new"].clone(), changes["gone"].clone()),
        (json!(1), json!(1))
    );
    let status = |path: &str| get(&address, path, Some(TOKEN)).0;
    assert_eq!(status("/api/reports/compare?report=1&against=9"), 404);
    assert_eq!(status("/api/reports/compare?report=1"), 400);
}

#[test]
fn the_due_read_lists_each_schedule_that_wrote_a_report_with_its_last_and_next_slot() {
    let mut setup = Setup::new("report-due", SERVE);
    setup.seed();
    let daily = "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"00:00\"\ntimezone = \"UTC\"\nworkflow = \"implement\"\n";
    setup.schedule("morning", daily);
    setup.schedule("cleanup", daily);
    setup
        .db()
        .execute("UPDATE tasks SET trigger = 'morning' WHERE id = 2", [])
        .unwrap();
    succeeded(&setup.put("2", &report()));
    let address = setup.start(&["serve", &setup.factory()]);

    let due = api(&address, "/api/reports/due");

    let listed = due["due"].as_array().unwrap();
    assert_eq!(
        listed.len(),
        1,
        "a schedule with no report is not due: {due}"
    );
    assert_eq!(listed[0]["series"], "trigger/morning");
    assert_eq!(listed[0]["abbot"], Value::Null);
    assert_eq!(listed[0]["last"]["state"], "written", "{due}");
    assert_eq!(listed[0]["last"]["task"], 2);
    assert!(
        listed[0]["next"].as_str().unwrap().ends_with("T00:00:00Z"),
        "{due}"
    );
    assert_eq!(due["paused"], false);
    assert!(due["revision"].is_i64());
}
