use super::*;
use proptest::prelude::*;

fn issue(id: &str, waits: Option<&str>, done: bool) -> Issue {
    Issue {
        id: Some(id.to_owned()),
        title: None,
        waits: waits.map(str::to_owned),
        done,
    }
}

fn worker(state: &str, asks: bool) -> Worker {
    Worker {
        id: json!(1),
        key: "cli:w".into(),
        title: None,
        workflow: None,
        state: state.into(),
        since: None,
        runner: None,
        asks,
        subjects: Vec::new(),
    }
}

fn plan(issues: &[Issue]) -> BTreeMap<&str, bool> {
    issues
        .iter()
        .filter_map(|issue| Some((issue.id.as_deref()?, issue.done)))
        .collect()
}

#[test]
fn an_issue_takes_the_first_state_that_holds_from_done_to_next() {
    let open = issue("ENG-2", None, false);
    let done = issue("ENG-1", None, true);
    let issues = [issue("ENG-1", None, true), issue("ENG-2", None, false)];
    let ids = plan(&issues);
    let cases = [
        (&done, vec![worker("running", false)], State::Done),
        (
            &open,
            vec![worker("running", false), worker("blocked", false)],
            State::Stopped,
        ),
        (&open, vec![worker("failed", false)], State::Stopped),
        (
            &open,
            vec![worker("running", false), worker("failed", false)],
            State::Running,
        ),
        (
            &open,
            vec![worker("blocked", true), worker("asleep", true)],
            State::Stopped,
        ),
        (
            &open,
            vec![worker("asleep", true), worker("running", false)],
            State::YourTurn,
        ),
        (&open, vec![worker("queued", false)], State::Running),
        (&open, vec![worker("dropped", false)], State::Next),
        (&open, vec![worker("done", false)], State::Next),
        (&open, vec![], State::Next),
    ];
    for (issue, tasks, expected) in cases {
        let states: Vec<&str> = tasks.iter().map(|task| task.state.as_str()).collect();
        assert_eq!(state(issue, &ids, &tasks).0, expected, "{states:?}");
    }
}

#[test]
fn an_issue_is_next_only_once_every_issue_its_waits_name_is_done() {
    let issues = [
        issue("ENG-1", None, true),
        issue("ENG-2", Some("ENG-1 merges"), false),
        issue("ENG-3", Some("ENG-1 and ENG-2"), false),
        issue("ENG-4", Some("ENG-5"), false),
        issue("ENG-5", Some("ENG-4, ENG-1"), false),
        issue("ENG-6", Some("the design review"), false),
        issue("ENG-7", Some("ENG-99 merges"), false),
        issue("ENG-10", Some("ENG-1."), false),
    ];
    let ids = plan(&issues);

    let states: Vec<(State, Vec<String>)> =
        issues.iter().map(|issue| state(issue, &ids, &[])).collect();

    let on = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        states,
        [
            (State::Done, on(&[])),
            (State::Next, on(&[])),
            (State::Waiting, on(&["ENG-2"])),
            (State::Waiting, on(&["ENG-5"])),
            (State::Waiting, on(&["ENG-4"])),
            (State::Waiting, on(&[])),
            (State::Waiting, on(&[])),
            (State::Next, on(&[])),
        ]
    );
}

#[test]
fn a_plan_that_is_no_issue_list_serves_no_issues_and_odd_entries_are_left_out() {
    let db = crate::state::memory();
    let plans = [
        json!("# Plan\n\n- First the shell"),
        json!({ "issues": "ENG-1, ENG-2" }),
        json!(null),
    ];
    for plan in plans {
        assert_eq!(
            shown(&db, ("lookout", "admin"), &plan).unwrap(),
            (json!([]), json!(0)),
            "{plan}"
        );
    }

    let plan = json!({ "issues": [
        "ENG-1",
        { "id": 7, "title": "A number id\nand a second line", "waits": ["ENG-8", 9] },
        { "title": "No id" },
    ]});
    let (issues, left_out) = shown(&db, ("lookout", "admin"), &plan).unwrap();

    assert_eq!(left_out, 1);
    assert_eq!(issues[0]["id"], "7");
    assert_eq!(issues[0]["title"], "A number id");
    assert_eq!(issues[0]["waits"], "ENG-8, 9");
    assert_eq!(issues[0]["state"], "waiting");
    assert_eq!(issues[1]["id"], Value::Null);
    assert_eq!(issues[1]["state"], "next");
}

fn add(db: &Connection, id: i64, key: &str, state: &str, changed: &str, subject: Option<&str>) {
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, changed, labels)
         VALUES (?1, ?2, 'implement', 'implement', ?3, 'now', 'me/lookout', 0, 'cli', 's', ?4, ?4,
           '{\"abbot\":\"lookout\",\"project\":\"admin\"}')",
        params![id, key, state, changed],
    )
    .unwrap();
    if let Some(subject) = subject {
        db.execute(
            "INSERT INTO task_subjects (task, subject) VALUES (?1, ?2)",
            params![id, subject],
        )
        .unwrap();
    }
}

#[test]
fn an_issues_tasks_join_by_key_or_subject_here_and_on_another_runner() {
    let db = crate::state::memory();
    add(
        &db,
        1,
        "cli:2026-12-27-1",
        "dropped",
        "2026-12-27T08:00:00Z",
        Some("linear:ENG-1"),
    );
    add(
        &db,
        2,
        "linear:ENG-1",
        "running",
        "2026-12-27T09:00:00Z",
        None,
    );
    add(&db, 3, "cli:ENG-2", "done", "2026-12-27T07:00:00Z", None);
    add(&db, 4, "cli:other", "running", "2026-12-27T07:00:00Z", None);
    db.execute(
        "UPDATE tasks SET labels = '{\"abbot\":\"lookout\",\"project\":\"ops\"}' WHERE id = 4",
        [],
    )
    .unwrap();
    db.execute_batch(
        "INSERT INTO claim_subjects (key, subject) VALUES ('cli:2026-12-26-4', 'linear:ENG-3');
         INSERT INTO remote_task_posts (runner, key, version, data) VALUES
           ('laptop', 'cli:2026-12-26-4', 3, '{\"key\":\"cli:2026-12-26-4\",\"workflow\":\"implement\",\"state\":\"asleep\",\"since\":\"2026-12-27T10:00:00Z\",\"tldr\":\"Users table\",\"asks\":[{\"state\":\"open\"}]}'),
           ('laptop', 'cli:unrelated', 1, '{\"state\":\"running\"}');",
    )
    .unwrap();
    let plan = json!({ "issues": [
        { "id": "ENG-1", "title": "Shell" },
        { "id": "ENG-2", "title": "Routes", "done": true },
        { "id": "ENG-3", "title": "Users" },
        { "id": "other", "title": "A task of another project" },
    ]});

    let (issues, _) = shown(&db, ("lookout", "admin"), &plan).unwrap();

    let ids = |issue: &Value| -> Vec<Value> {
        issue["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["id"].clone())
            .collect()
    };
    assert_eq!(issues[0]["state"], "running", "{}", issues[0]);
    assert_eq!(ids(&issues[0]), [json!(2), json!(1)], "newest first");
    assert_eq!(issues[1]["state"], "done");
    assert_eq!(ids(&issues[1]), [json!(3)]);
    assert_eq!(issues[2]["state"], "your_turn", "{}", issues[2]);
    assert_eq!(ids(&issues[2]), [json!("laptop:cli:2026-12-26-4")]);
    assert_eq!(issues[2]["tasks"][0]["runner"], "laptop");
    assert_eq!(issues[2]["tasks"][0]["title"], "Users table");
    assert_eq!(ids(&issues[3]), Vec::<Value>::new());
}

#[test]
fn a_plan_of_310_issues_and_1000_tasks_serves_300_issues_and_5_tasks_each() {
    let db = crate::state::memory();
    for id in 1..=1000 {
        let changed = format!("2026-12-27T{:02}:{:02}:00Z", id / 60 % 24, id % 60);
        let subject = format!("linear:ENG-{}", id % 100 + 1);
        add(
            &db,
            id,
            &format!("cli:w{id}"),
            "done",
            &changed,
            Some(&subject),
        );
    }
    let issues: Vec<Value> = (1..=310)
        .map(|n| json!({ "id": format!("ENG-{n}"), "title": "x".repeat(500) }))
        .collect();

    let (issues, left_out) =
        shown(&db, ("lookout", "admin"), &json!({ "issues": issues })).unwrap();

    let issues = issues.as_array().unwrap();
    assert_eq!((issues.len(), left_out), (300, json!(10)));
    assert_eq!(issues[0]["tasks"].as_array().unwrap().len(), 5);
    assert!(
        issues[0]["tasks_left_out"].as_u64().unwrap() >= 1,
        "{}",
        issues[0]
    );
    assert_eq!(issues[0]["title"].as_str().unwrap().chars().count(), 200);
}

proptest! {
    #[test]
    fn any_plan_gives_each_issue_a_state(
        entries in proptest::collection::vec(
            (proptest::option::of("[A-C]-[0-9]"), proptest::option::of("[A-C0-9 ,.-]{0,12}"), any::<bool>()),
            0..12,
        ),
        noise in "\\PC{0,40}",
    ) {
        let mut issues: Vec<Value> = entries
            .iter()
            .map(|(id, waits, done)| json!({ "id": id, "waits": waits, "done": done, "title": noise }))
            .collect();
        issues.push(json!(noise));
        let (parsed, skipped) = issues_of(&json!({ "issues": issues })).unwrap();
        let ids = plan(&parsed);
        for issue in &parsed {
            let (state, on) = state(issue, &ids, &[]);
            prop_assert!(on.is_empty() || state == State::Waiting);
        }
        prop_assert_eq!((parsed.len(), skipped), (entries.len(), 1));
    }
}
