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
