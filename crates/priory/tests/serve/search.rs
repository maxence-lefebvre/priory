use super::*;

fn found(address: &str, query: &str) -> Vec<Value> {
    api(address, &format!("/api/search?{query}"))["results"]
        .as_array()
        .unwrap()
        .clone()
}

fn tasks(results: &[Value]) -> Vec<i64> {
    results
        .iter()
        .filter_map(|result| result["task"].as_i64())
        .collect()
}

#[test]
fn search_finds_a_task_by_any_form_of_its_key_first_and_by_a_word_still_being_typed() {
    let mut setup = Setup::new("search-keys", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "UPDATE tasks SET key = 'linear:ENG-212' WHERE id = 1;
         UPDATE tasks SET key = 'github:owner/repo#212',
           tldr = 'Export invoices as PDF, as ENG-212 asked' WHERE id = 2;",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    // Task 2's TL;DR names ENG-212 too, so it follows wherever the words split as the text's do.
    for (typed, ranked) in [("ENG-212", [1, 2]), ("eng%20212", [1, 2])] {
        assert_eq!(
            tasks(&found(&address, &format!("q={typed}"))),
            ranked,
            "{typed}"
        );
    }
    assert_eq!(tasks(&found(&address, "q=eng212")), [1]);
    assert_eq!(tasks(&found(&address, "q=owner%2Frepo%23212")), [2]);
    assert_eq!(tasks(&found(&address, "q=%23212")), [2, 1]);

    let typing = found(&address, "q=invo");
    assert_eq!(tasks(&typing), [2]);
    let task = &typing[0];
    assert_eq!(task["key"], "github:owner/repo#212");
    assert_eq!(task["href"], "/tasks/2");
    assert!(task["turn"]["party"].is_string(), "{task}");
    let marked: Vec<&Value> = task["passage"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|span| span["match"] == true)
        .collect();
    assert_eq!(marked, [&json!({ "text": "invoices", "match": true })]);

    let workflow = found(&address, "q=implem");
    assert_eq!(
        workflow,
        [
            json!({ "kind": "workflow", "id": "implement", "title": "implement",
            "href": "/workflow#flow-implement" })
        ]
    );
    assert_eq!(get(&address, "/api/search?q=docs", None).0, 401);
}

#[test]
fn search_refuses_a_bad_query_and_no_hostile_text_breaks_it() {
    let mut setup = Setup::new("search-hostile", SERVE);
    setup.seed();
    let address = setup.start(&["serve", &setup.factory()]);
    let long = "a".repeat(201);

    for refused in [
        "",
        "q=",
        "q=%20",
        "limit=3",
        "q=a&q=b",
        "q=a&limit=0",
        "q=a&limit=51",
        "q=a&x=1",
        "q=%ZZ",
        &format!("q={long}"),
    ] {
        assert_eq!(
            get(&address, &format!("/api/search?{refused}"), Some(TOKEN)).0,
            400,
            "{refused}"
        );
    }
    let hostile = [
        "%22",
        "%22%22",
        "NEAR(a%20b)",
        "title%3Adocs",
        "*",
        "%5Edocs",
        "docs%20OR",
        "-",
        "%00",
        "%F0%9F%98%80",
        "%E2%80%AEdocs",
        "a%20AND%20NOT%20b",
        "%7Btitle%7D%3Ax",
        "docs%22%20OR%20%22",
        &"a+".repeat(100),
    ];
    for query in hostile {
        let (status, body) = get(&address, &format!("/api/search?q={query}"), Some(TOKEN));
        assert_eq!(status, 200, "{query}: {body}");
    }
    let (status, _) = get(
        &address,
        &format!("/api/search?q={}", "a".repeat(10_000)),
        Some(TOKEN),
    );
    assert!((400..500).contains(&status), "{status}");
}

#[test]
fn a_held_write_does_not_hold_up_a_search() {
    let mut setup = Setup::new("search-write", SERVE);
    setup.seed();
    let address = setup.start(&["serve", &setup.factory()]);
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch("BEGIN IMMEDIATE; UPDATE tasks SET tldr = 'Rewritten docs' WHERE id = 1;")
        .unwrap();

    assert_eq!(tasks(&found(&address, "q=rewrit")), Vec::<i64>::new());
    db.execute_batch("COMMIT").unwrap();
    assert_eq!(tasks(&found(&address, "q=rewrit")), [1]);
}
