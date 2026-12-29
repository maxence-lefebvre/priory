use super::*;

#[test]
fn each_endpoint_returns_what_the_cli_shows_and_its_json() {
    let mut setup = Setup::new("endpoints", SERVE);
    setup.seed();
    let address = setup.start(&["serve", &setup.factory()]);

    for verb in ["desk", "inbox", "asks", "tasks", "queue"] {
        let mut served = api(&address, &format!("/api/{verb}"));
        // The asks and tasks endpoints add the count of rows they left out, and the desk each
        // abbot's count and each ask's lead, from the factory `serve` reads.
        served.as_object_mut().unwrap().remove("older");
        served.as_object_mut().unwrap().remove("abbots");
        without_leads(&mut served);
        assert_eq!(served, json_of(&setup, verb), "{verb}");
    }
    let tasks = api(&address, "/api/tasks");
    assert_eq!(
        tasks["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| (
                task["id"].clone(),
                task["key"].clone(),
                task["state"].clone()
            ))
            .collect::<Vec<_>>(),
        vec![
            (json!(1), json!("cli:docs-1"), json!("queued")),
            (json!(2), json!("cli:docs-2"), json!("queued")),
        ]
    );
    let text = String::from_utf8(setup.priory(&["tasks"]).stdout).unwrap();
    assert!(text.starts_with(
        "id\tkey\tworkflow\tstep\tstate\tband\tlane\treason\tposition\tgeneration\tretired\tgrade\tgrade_reason\n"
    ));
    let asks = api(&address, "/api/asks");
    let ask = &asks["asks"][0];
    assert_eq!(
        [
            &ask["id"],
            &ask["task"],
            &ask["key"],
            &ask["state"],
            &ask["revision"],
            &ask["question"],
            &ask["options"]
        ],
        [
            &json!(1),
            &json!(1),
            &json!("cli:docs-1"),
            &json!("open"),
            &json!(2),
            &json!("Which way?\nPick one."),
            &json!(["left", "right"])
        ]
    );
    let asks = String::from_utf8(setup.priory(&["asks"]).stdout).unwrap();
    assert_eq!(
        asks,
        "id\ttask\trevision\tquestion\toptions\tsnoozed_until\tback_early\ttitle\ttext\twhat_waits\tnext_action\tcommand\tcoordinator\tkey\trun_id\tsession\tmerge_risk\trisk_estimate\n1\t1\t2\tWhich way?\\nPick one.\t[\"left\",\"right\"]\t-\t-\t-\t-\t-\t-\t-\t-\tcli:docs-1\t-\t-\t-\t-\n"
    );
    let queue = api(&address, "/api/queue");
    let waiting = &queue["waiting"];
    assert_eq!(
        [
            &waiting[0]["id"],
            &waiting[0]["position"],
            &waiting[1]["id"],
            &waiting[1]["band_position"]
        ],
        [&json!(1), &json!(1), &json!(2), &json!(2)]
    );
    assert_eq!(queue["running"], json!([]));
    assert_eq!(
        api(&address, "/api/desk")["counts"],
        json!({ "asleep": 0, "snoozed": 0, "unrouted": 0, "unheard": 0, "dropped": 0, "outsider": 0 })
    );
    let desk = api(&address, "/api/desk");
    assert_eq!(desk["banner"], Value::Null);
    assert_eq!(desk["items"][0]["kind"], "ask");
    let inbox = api(&address, "/api/inbox");
    let text = String::from_utf8(setup.priory(&["inbox"]).stdout).unwrap();
    assert_eq!(
        inbox["inbox"].as_array().unwrap().len(),
        text.lines().count() - 1
    );
}

#[test]
fn asks_band_lists_only_the_asks_of_tasks_in_that_band() {
    let setup = Setup::new("asks-band", "name = \"demo\"\n");
    setup.seed_bands();

    let output = setup.priory(&["asks", "--band", "now", "--json"]);
    succeeded(&output);
    let now: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(ids(&now), vec![json!(2)]);
    assert_eq!(now["asks"][0]["band"], "now");

    let both = setup.priory(&["asks", "--band", "now,later", "--json"]);
    assert_eq!(
        ids(&serde_json::from_slice(&both.stdout).unwrap()),
        vec![json!(1), json!(2)]
    );
    let repeated = setup.priory(&["asks", "--band", "now", "--band", "later", "--json"]);
    assert_eq!(repeated.stdout, both.stdout);
    let text = String::from_utf8(setup.priory(&["asks", "--band", "now"]).stdout).unwrap();
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(
        text.lines().nth(1).unwrap().starts_with("2\t3\t1\tNow?"),
        "{text}"
    );
}

#[test]
fn asks_refuses_an_unknown_band_with_the_factorys_bands() {
    let mut setup = Setup::new("asks-unknown-band", SERVE);
    setup.seed_bands();
    let address = setup.start(&["serve", &setup.factory()]);

    let output = setup.priory(&["asks", "--band", "now,someday"]);
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "priory asks: band `someday` is not one of blocker, now, today, later\n"
    );
    let (status, body) = get(&address, "/api/asks?band=someday", Some(TOKEN));
    assert_eq!(status, 400);
    assert!(
        body.contains("band `someday` is not one of blocker, now, today, later"),
        "{body}"
    );
}

#[test]
fn the_asks_endpoint_filters_by_band_as_the_cli_does_and_an_outside_ask_has_none() {
    let mut setup = Setup::new("asks-band-api", SERVE);
    setup.seed_bands();
    let address = setup.start(&["serve", &setup.factory()]);

    let cli = setup.priory(&["asks", "--band", "now", "--json"]);
    succeeded(&cli);
    let cli: Value = serde_json::from_slice(&cli.stdout).unwrap();
    let mut served = api(&address, "/api/asks?band=now&all=1");
    assert_eq!(served["older"], json!({ "answered": 0, "withdrawn": 0 }));
    served.as_object_mut().unwrap().remove("older");
    assert_eq!(served, cli);
    assert_eq!(
        api(&address, "/api/asks?band=now%2Clater"),
        api(&address, "/api/asks?band=now&band=later")
    );

    let all = api(&address, "/api/asks");
    assert_eq!(all["bands"], json!(["blocker", "now", "today", "later"]));
    let outside = &all["asks"][2];
    assert_eq!(
        [&outside["id"], &outside["band"]],
        [&json!("review-7"), &Value::Null]
    );
    assert_eq!(all["asks"][0]["band"], "later");
}

fn risks(asks: &Value) -> Vec<(Value, Value)> {
    asks["asks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|ask| (ask["id"].clone(), ask["risk"].clone()))
        .collect()
}

#[test]
fn an_ask_lists_irreversible_when_its_answer_lets_an_irreversible_step_run_and_its_tasks_grade() {
    let setup = Setup::new("asks-risk", "name = \"demo\"\n");
    setup.seed_risks();

    let asks = json_of(&setup, "asks");
    assert_eq!(
        risks(&asks)[..2],
        [
            (json!(1), json!(["irreversible", "red"])),
            (json!(2), json!(["green"]))
        ]
    );
}

#[test]
fn a_command_ask_is_irreversible_and_an_outside_ask_has_no_risk() {
    let setup = Setup::new("asks-risk-command", "name = \"demo\"\n");
    setup.seed_risks();

    let asks = json_of(&setup, "asks");
    assert_eq!(
        risks(&asks)[2..],
        [
            (json!(3), json!(["irreversible"])),
            (json!(4), json!([])),
            (json!("review-7"), json!([]))
        ]
    );
}

#[test]
fn asks_risk_lists_only_the_asks_with_that_risk_and_none_lists_those_with_neither() {
    let setup = Setup::new("asks-risk-filter", "name = \"demo\"\n");
    setup.seed_risks();
    let listed = |args: &[&str]| {
        let output = setup.priory(&[&["asks"], args, &["--json"]].concat());
        succeeded(&output);
        ids(&serde_json::from_slice(&output.stdout).unwrap())
    };

    assert_eq!(listed(&["--risk", "none"]), [json!(4), json!("review-7")]);
    assert_eq!(listed(&["--risk", "irreversible"]), [json!(1), json!(3)]);
    assert_eq!(
        listed(&["--risk", "green,none"]),
        [json!(2), json!(4), json!("review-7")]
    );
    assert_eq!(
        listed(&["--risk", "green", "--risk", "none"]),
        listed(&["--risk", "green,none"])
    );
    let output = setup.priory(&["asks", "--risk", "grey"]);
    assert!(!output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "priory asks: risk `grey` is not one of irreversible, high, medium, low, red, yellow, green, none\n"
    );
}

#[test]
fn the_asks_endpoint_filters_by_risk_as_the_cli_does() {
    let mut setup = Setup::new("asks-risk-api", SERVE);
    setup.seed_risks();
    let address = setup.start(&["serve", &setup.factory()]);

    let cli = setup.priory(&["asks", "--risk", "red", "--json"]);
    succeeded(&cli);
    let cli: Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert_eq!(ids(&cli), [json!(1)]);
    let mut served = api(&address, "/api/asks?risk=red&all=1");
    served.as_object_mut().unwrap().remove("older");
    assert_eq!(served, cli);
    assert_eq!(
        api(&address, "/api/asks?risk=green%2Cnone"),
        api(&address, "/api/asks?risk=green&risk=none")
    );
    let (status, body) = get(&address, "/api/asks?risk=grey", Some(TOKEN));
    assert_eq!(status, 400);
    assert!(body.contains("risk `grey` is not one of"), "{body}");

    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE asks SET answer = 'open', answered = '2026-01-01T00:00:00Z' WHERE id = 1",
        [],
    )
    .unwrap();
    let red = api(&address, "/api/asks?risk=red");
    assert_eq!((ids(&red), &red["older"]["answered"]), (vec![], &json!(1)));
    assert_eq!(
        api(&address, "/api/asks?risk=green")["older"]["answered"],
        0
    );
}
