use super::*;

#[test]
fn a_title_made_from_a_request_drops_its_markdown_heading_mark() {
    let db = state::memory();
    let requests = [
        ("one", "# A red check\nMore"),
        ("three", "### A red check"),
        ("issue", "#123 fix the login"),
        ("plain", "Fix the login\nSteps"),
    ];
    for (key, text) in requests {
        db.execute(
            "INSERT INTO inbox (id, type, time, data, links, outcome)
             VALUES (?1, 'priory.task.requested', '2026-12-25T09:00:00Z', ?2, '[]', 'ok')",
            rusqlite::params![key, serde_json::json!({ "text": text }).to_string()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
             VALUES (?1, 'w', 'build', 'queued', 't', ?1)",
            [key],
        )
        .unwrap();
    }

    let listed = tasks(&db, None, None, &[], true).unwrap();

    let mut titles: Vec<_> = listed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| {
            (
                task["key"].as_str().unwrap(),
                task["title"].as_str().unwrap(),
            )
        })
        .collect();
    titles.sort();
    assert_eq!(
        titles,
        [
            ("issue", "#123 fix the login"),
            ("one", "A red check"),
            ("plain", "Fix the login"),
            ("three", "A red check"),
        ]
    );
}

#[test]
fn a_schedule_task_with_no_text_is_titled_by_its_schedule_and_when_it_was_due() {
    let db = state::memory();
    let fired = |key: &str, trigger: &str, data: serde_json::Value| {
        db.execute(
            "INSERT INTO inbox (id, type, time, data, links, outcome)
             VALUES (?1, 'priory.task.requested', '2026-12-25T01:00:00Z', ?2, '[]', 'ok')",
            rusqlite::params![key, data.to_string()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
             VALUES (?1, 'w', 'w', 'queued', ?2, ?1)",
            [key, trigger],
        )
        .unwrap();
    };
    let due =
        serde_json::json!({ "scheduled": "2026-12-25T01:00:00Z", "due": "2026-12-25T02:00:00" });
    fired(
        "schedule:mutation-cleanup@2026-12-25T01:00:00Z",
        "mutation-cleanup",
        due.clone(),
    );
    fired("schedule:dev-break", "dev_break", due.clone());
    fired(
        "schedule:old@2026-12-25T01:00:00Z",
        "old",
        serde_json::json!({ "scheduled": "2026-12-25T01:00:00Z" }),
    );
    fired(
        "schedule:dropped-time",
        "dropped-time",
        serde_json::json!({}),
    );
    let mut prompted = due;
    prompted["prompt"] = "Sweep the mutants\nThen report".into();
    fired("schedule:prompted", "prompted", prompted);
    fired("github:o/n#7", "issues", serde_json::json!({}));

    let listed = tasks(&db, None, None, &[], true).unwrap();

    let mut titles: Vec<_> = listed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| {
            (
                task["key"].as_str().unwrap(),
                task["title"].as_str().unwrap(),
            )
        })
        .collect();
    titles.sort();
    assert_eq!(
        titles,
        [
            ("github:o/n#7", ""),
            ("schedule:dev-break", "Dev break, 25 Dec 02:00"),
            ("schedule:dropped-time", "Dropped time"),
            (
                "schedule:mutation-cleanup@2026-12-25T01:00:00Z",
                "Mutation cleanup, 25 Dec 02:00"
            ),
            ("schedule:old@2026-12-25T01:00:00Z", "Old, 25 Dec 01:00 UTC"),
            ("schedule:prompted", "Sweep the mutants"),
        ]
    );
}
