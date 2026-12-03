use super::*;

#[test]
fn an_outside_ask_takes_fleets_json_shows_on_the_desk_and_a_changed_one_is_a_new_revision() {
    let setup = Setup::new("outside-ask");

    let asked = setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);

    assert!(asked.status.success(), "{asked:?}");
    assert_eq!(String::from_utf8_lossy(&asked.stdout), "cache.ship\n");
    assert_eq!(
        String::from_utf8_lossy(&asked.stderr),
        "priory ask: ignored unknown field colour\n"
    );
    let row = |revision: &'static str, options: &'static str| {
        vec![
            "cache.ship",
            "-",
            revision,
            "Ship the cache today?",
            options,
            "-",
            "-",
            "Ship the cache today?",
            r"The cache is ready.\n\nThe docs are not.",
            "the cache PR",
            "merge the PR",
            "-",
            "cache-lead",
            "cache",
            "run-7",
            "cache-worker",
            "-",
            "-",
        ]
    };
    assert_eq!(setup.rows("asks"), [row("1", r#"["ship","wait"]"#)]);
    let desk = setup.rows("desk");
    assert_eq!(
        [&desk[0][1], &desk[0][2], &desk[0][3]],
        ["ask", "cache.ship", "-"]
    );

    let same = setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);
    let changed = setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "drop"])]);

    assert!(same.status.success() && changed.status.success());
    assert_eq!(setup.rows("asks"), [row("2", r#"["ship","drop"]"#)]);
}

#[test]
fn a_dismissed_agent_ask_wakes_its_task_with_one_line_and_a_stale_dismiss_is_refused() {
    let mut setup = Setup::with_workflow("dismiss", STEPS);
    setup.calls(&[ask()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    let stale = setup.priory(&["dismiss", "--expected", "2", "1"]);
    let dismissed = setup.priory(&["dismiss", "--expected", "1", "1"]);
    let answered = setup.priory(&["answer", "--expected", "1", "--", "1", "sqlite"]);

    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        "priory dismiss: ask 1 is at revision 1, not 2\n"
    );
    assert!(dismissed.status.success(), "{dismissed:?}");
    assert_eq!(
        String::from_utf8_lossy(&dismissed.stdout),
        "ask 1 dismissed\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&answered.stderr),
        "priory answer: ask 1 was dismissed\n"
    );
    assert!(setup.rows("asks").is_empty());
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert_eq!(
        setup.typed()[1],
        "A person dismissed ask 1 without an answer. Continue your task.\nEnd this step by calling the result tool of the priory MCP server with one of these outcomes: hopeless, ready, unsure.\n"
    );
}

#[test]
fn an_outside_ask_takes_an_answer_or_a_dismiss_only_at_its_current_revision() {
    let mut setup = Setup::new("outside-answer");
    setup.start();
    listening(&setup);
    for options in [["ship", "wait"], ["ship", "drop"]] {
        setup.priory(&["ask", "cache.ship", &fleet_ask(&options)]);
        setup.priory(&["ask", "cache.notes", &fleet_ask(&options)]);
    }

    let stale = setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "ship"]);
    let answered = setup.priory(&["answer", "--expected", "2", "--", "cache.ship", "ship"]);
    let stale_dismiss = setup.priory(&["dismiss", "--expected", "1", "cache.notes"]);
    let dismissed = setup.priory(&["dismiss", "cache.notes"]);
    setup.priory(&["ask", "-1", &fleet_ask(&["ship"])]);
    let negative = setup.priory(&["dismiss", "--", "-1"]);

    assert_eq!(
        String::from_utf8_lossy(&negative.stdout),
        "ask -1 dismissed\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&stale.stderr),
        "priory answer: ask cache.ship is at revision 2, not 1\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&answered.stdout),
        "ask cache.ship answered\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&stale_dismiss.stderr),
        "priory dismiss: ask cache.notes is at revision 2, not 1\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&dismissed.stdout),
        "ask cache.notes dismissed\n"
    );
    assert!(setup.rows("asks").is_empty());
    let notes = |setup: &Setup| {
        let asks: serde_json::Value =
            serde_json::from_slice(&setup.priory(&["asks", "--all", "--json"]).stdout).unwrap();
        asks["asks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|ask| ask["id"] == "cache.notes")
            .unwrap()["withdrawn_reason"]
            .clone()
    };
    assert_eq!(notes(&setup), "dismissed");
    setup.priory(&["ask", "cache.notes", &fleet_ask(&["later"])]);
    assert_eq!(notes(&setup), serde_json::Value::Null);
}

#[test]
fn an_outside_ask_snoozes_by_the_id_asks_lists() {
    let mut setup = Setup::new("outside-snooze");
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);

    let snoozed = setup.priory(&["snooze", "ask", "cache.ship", "--for", "20h"]);

    assert!(snoozed.status.success(), "{snoozed:?}");
    let asks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    assert_eq!(asks["asks"][0]["id"], "cache.ship");
    assert!(asks["asks"][0]["snoozed_until"].is_string(), "{asks}");
    let desk: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["desk", "--json"]).stdout).unwrap();
    assert_eq!(desk["counts"]["snoozed"], 1, "{desk}");
    let cleared = setup.priory(&["snooze", "ask", "cache.ship", "--clear"]);
    assert!(cleared.status.success(), "{cleared:?}");
    let asks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    assert!(asks["asks"][0]["snoozed_until"].is_null(), "{asks}");
}

#[test]
fn a_revised_ask_lists_each_revision_oldest_first() {
    let mut setup = Setup::new("ask-revisions");
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "drop"])]);

    let asks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--all", "--json"]).stdout).unwrap();

    let revisions = &asks["asks"][0]["revisions"];
    assert_eq!(revisions.as_array().unwrap().len(), 2, "{revisions}");
    for (at, options) in [json!(["ship", "wait"]), json!(["ship", "drop"])]
        .iter()
        .enumerate()
    {
        let revision = &revisions[at];
        assert_eq!(revision["revision"], at + 1);
        assert_eq!(revision["question"], "Ship the cache today?");
        assert_eq!(&revision["options"], options);
        assert_eq!(revision["recommendation"], "ship");
        assert_eq!(revision["text"], "The cache is ready.\n\nThe docs are not.");
        assert!(revision["at"].is_string(), "{revision}");
    }
}

#[test]
fn an_answered_revision_keeps_its_answer_after_the_ask_is_revised() {
    let mut setup = Setup::new("ask-revision-answer");
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);
    setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "wait"]);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "drop"])]);

    let asks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--all", "--json"]).stdout).unwrap();

    let ask = &asks["asks"][0];
    assert_eq!(ask["answer"], serde_json::Value::Null);
    assert_eq!(ask["revisions"][0]["answer"], "wait");
    assert!(ask["revisions"][0]["answered_at"].is_string(), "{ask}");
    assert_eq!(ask["revisions"][1]["answer"], serde_json::Value::Null);
}

#[test]
fn a_stale_answer_is_listed_under_refused_with_the_revision_it_answered() {
    let mut setup = Setup::new("ask-refused");
    setup.start();
    listening(&setup);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "wait"])]);
    setup.priory(&["ask", "cache.ship", &fleet_ask(&["ship", "drop"])]);

    setup.priory(&["answer", "--expected", "1", "--", "cache.ship", "wait"]);
    setup.priory(&["answer", "--expected", "2", "--", "cache.ship", "ship"]);
    let asks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--all", "--json"]).stdout).unwrap();

    let ask = &asks["asks"][0];
    assert_eq!(ask["answer"], "ship");
    let refused = ask["refused"].as_array().unwrap();
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert_eq!(refused[0]["revision"], 1);
    assert_eq!(refused[0]["answer"], "wait");
    assert_eq!(refused[0]["by"], "cli");
    assert_eq!(refused[0]["why"], "ask cache.ship is at revision 2, not 1");
    assert!(refused[0]["at"].is_string());
}

#[test]
fn an_outside_ask_named_only_dots_or_with_a_slash_is_refused() {
    let setup = Setup::new("outside-names");

    let refused: Vec<_> = [".", "..", "...", "a/b"]
        .into_iter()
        .map(|name| setup.priory(&["ask", name, &fleet_ask(&["ship"])]))
        .collect();
    let dotted = setup.priory(&["ask", ".cache.", &fleet_ask(&["ship"])]);

    for asked in &refused {
        assert!(!asked.status.success(), "{asked:?}");
        assert!(
            String::from_utf8_lossy(&asked.stderr).contains("not an ask id"),
            "{asked:?}"
        );
    }
    assert!(dotted.status.success(), "{dotted:?}");
    let asks: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--all", "--json"]).stdout).unwrap();
    assert_eq!(asks["asks"].as_array().unwrap().len(), 1, "{asks}");
}
