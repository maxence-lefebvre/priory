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
    expected["older"] = json!(null);
    expected["newer"] = json!(null);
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

    assert_eq!(api(&address, "/api/reports/latest"), setup.shown(&[]));
    assert_eq!(api(&address, "/api/reports/latest")["report"]["task"], 1);
    assert_eq!(api(&address, "/api/reports/2"), setup.shown(&["2"]));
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
            )
        })
        .collect();
    assert_eq!(
        heads,
        [
            (json!(1), json!("2026-11-21"), json!("Later")),
            (json!(2), json!("2026-11-20"), json!("Bonjour, Sam")),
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
