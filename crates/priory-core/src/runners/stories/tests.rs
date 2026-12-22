use super::*;

fn text(bytes: usize) -> String {
    "x".repeat(bytes)
}

fn size(value: &Value) -> usize {
    serde_json::to_vec(value).unwrap().len()
}

#[test]
fn a_brief_keeps_20_kb_of_its_request_and_description() {
    let task = json!({ "brief": {
        "request": text(10 * 1024),
        "description": text(30 * 1024),
        "title": text(10 * 1024),
    }});
    let brief = &story(&task)["brief"];
    assert_eq!(
        brief["request"],
        text(10 * 1024),
        "a 10 KB request is whole"
    );
    assert_eq!(
        brief["description"],
        format!("{}{CUT}", text(BRIEF)),
        "a 30 KB description is cut at 20 KB"
    );
    assert_eq!(
        brief["title"],
        format!("{}{CUT}", text(TEXT)),
        "any other text at 4 KB"
    );
}

#[test]
fn a_result_text_is_cut_at_4_kb_and_an_asks_revisions_keep_the_newest_40() {
    let revisions: Vec<Value> = (0..100).map(|n| json!({ "revision": n })).collect();
    let task = json!({
        "results": [{ "run": 1, "summary": text(10 * 1024) }],
        "asks": [{ "id": 1, "revisions": revisions }],
    });
    let story = story(&task);
    assert_eq!(
        story["results"][0]["summary"],
        format!("{}{CUT}", text(TEXT))
    );
    let kept = story["asks"][0]["revisions"].as_array().unwrap();
    assert_eq!(kept.len(), NEWEST);
    assert_eq!(kept[0]["revision"], 60, "the oldest go");
    assert!(
        story.get("dropped").is_none(),
        "a nested list's cut is not a drop"
    );
}

#[test]
fn every_attachment_keeps_only_its_kind_and_caption() {
    let result = json!({ "run": 1, "attachments": [{
        "id": 7, "run": 1, "kind": "image", "caption": "The Tasks table",
        "commit_sha": "abc", "bytes": 10, "sha256": "def", "created": "2026-12-17T00:00:00Z",
    }]});
    let task = json!({
        "brief": { "result": result },
        "plan": result,
        "results": [result],
    });
    let story = story(&task);
    let named = json!([{ "kind": "image", "caption": "The Tasks table" }]);
    assert_eq!(story["results"][0]["attachments"], named);
    assert_eq!(story["brief"]["result"]["attachments"], named);
    assert_eq!(story["plan"]["attachments"], named);
    let text = story.to_string();
    assert!(
        !text.contains("\"id\"") && !text.contains("\"sha256\""),
        "{text}"
    );
}

#[test]
fn a_large_brief_and_plan_still_fit_in_64_kb() {
    let data: Map<String, Value> = (0..20)
        .map(|n| (format!("field{n}"), json!(text(4 * 1024))))
        .collect();
    let plan = json!({ "step": "plan", "run": 2, "summary": "The plan", "data": data });
    let task = json!({
        "key": "linear:ENG-1",
        "brief": {
            "request": text(30 * 1024),
            "description": text(30 * 1024),
            "result": { "step": "brief", "run": 1, "summary": "The brief", "data": data },
        },
        "plan": plan,
        "results": [plan],
    });
    let story = story(&task);
    assert!(size(&story) <= POST, "{} bytes", size(&story));
    assert!(story["plan"].get("data").is_none(), "the plan's data goes");
    assert_eq!(story["plan"]["summary"], "The plan", "its texts stay");
    assert_eq!(story["dropped"]["plan"], json!(["data"]));
    assert_eq!(story["dropped"]["brief.result"], json!(["data"]));
    assert_eq!(story["dropped"]["results"], 1);
    assert_eq!(
        story["brief"]["description"],
        format!("{}{CUT}", text(BRIEF)),
        "the brief keeps its description"
    );
}

#[test]
fn a_plan_too_long_without_its_data_cuts_its_texts() {
    let mut plan: Map<String, Value> = (0..30)
        .map(|n| (format!("part{n}"), json!(text(4 * 1024))))
        .collect();
    plan.insert("data".to_owned(), json!({ "files": ["a.rs"] }));
    let story = story(&json!({ "plan": plan }));
    assert!(size(&story) <= POST, "{} bytes", size(&story));
    assert_eq!(story["plan"]["part0"], format!("{}{CUT}", text(SHORT)));
    assert_eq!(story["dropped"]["plan"], json!(["data", "texts"]));
}

#[test]
fn a_plan_that_fits_keeps_its_data() {
    let task = json!({ "plan": { "step": "plan", "data": { "files": ["a.rs"] } } });
    let story = story(&task);
    assert_eq!(story["plan"]["data"], json!({ "files": ["a.rs"] }));
    assert!(story.get("dropped").is_none());
}

#[test]
fn an_oversized_task_drops_its_oldest_results_first_and_says_so() {
    let items = |name: &str| -> Value {
        (0..60)
            .map(|n| json!({ "id": n, name: text(1024) }))
            .collect()
    };
    let task = json!({
        "key": "linear:ENG-1",
        "results": items("summary"),
        "asks": items("question"),
        "steps": items("step"),
    });
    let story = story(&task);
    assert!(size(&story) <= POST, "{} bytes", size(&story));
    let results = story["results"].as_array().unwrap();
    assert!(results.is_empty(), "results drop before asks");
    let asks = story["asks"].as_array().unwrap();
    assert!(
        !asks.is_empty() && asks.len() < NEWEST,
        "then the oldest asks"
    );
    assert_eq!(asks.last().unwrap()["id"], 59, "the newest ask stays");
    assert_eq!(
        story["steps"].as_array().unwrap().len(),
        NEWEST,
        "steps last"
    );
    assert_eq!(story["dropped"]["results"], 60);
    assert_eq!(story["dropped"]["asks"], json!(60 - asks.len()));
    assert_eq!(story["dropped"]["steps"], 20, "the 20 over 40 count too");
}

#[test]
fn a_small_task_drops_nothing() {
    let task = json!({ "key": "linear:ENG-1", "results": [{ "run": 1 }] });
    let story = story(&task);
    assert!(story.get("dropped").is_none());
    assert_eq!(story["results"], json!([{ "run": 1 }]));
}

#[test]
fn cut_stops_at_a_character_and_marks_the_cut() {
    let mut value = json!(["é".repeat(10)]);
    cut(&mut value, 5);
    assert_eq!(value, json!([format!("éé{CUT}")]));
    let mut short = json!({ "a": "short" });
    cut(&mut short, 5);
    assert_eq!(short, json!({ "a": "short" }));
}

#[test]
fn the_changed_tasks_look_up_each_issue_by_the_issue_index() {
    let db = crate::state::memory();

    let plan = crate::state::query_plan(&db, &changed());

    assert!(
        plan.contains("INDEX inbox_by_issue (<expr>=?)"),
        "without it each claim reads the whole inbox:\n{plan}"
    );
}

#[test]
fn a_posted_tasks_events_are_looked_up_without_reading_the_whole_inbox() {
    let db = crate::state::memory();

    let plan = crate::state::query_plan(&db, crate::listing::TASK_INBOX);

    assert!(plan.contains("INDEX inbox_by_task (task=?)"), "{plan}");
    assert!(!plan.contains("SCAN inbox"), "{plan}");
}

/// A runner's state about the size that slowed 1.3.75: 200,000 inbox rows, 1 in 100 a Linear
/// issue event, and 1,000 claims of this runner, 1 in 10 a Linear task, 1 in 20 still running.
fn large() -> Connection {
    let db = crate::state::memory();
    db.execute_batch(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           SELECT i, CASE WHEN i % 10 = 0 THEN 'linear:ENG-' || i ELSE 'cli:task-' || i END,
             'build', 'code', CASE WHEN i % 20 = 0 THEN 'running' ELSE 'done' END, 'cli', 'e' || i
           FROM n;
         INSERT INTO claims (key, runner, request) SELECT key, 'desktop', '{}' FROM tasks;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 200000)
         INSERT INTO inbox (id, type, subject, time, data, links, outcome)
           SELECT 'e' || i,
             CASE WHEN i % 100 = 0 THEN 'linear.issue.state_changed'
               ELSE 'github.check_run.completed' END,
             'owner/repo', '2026-12-01T00:00:00Z',
             CASE WHEN i % 100 = 0 THEN json_object('issue', 'ENG-' || (i / 100 % 1000), 'to', 'Done')
               ELSE json_object('repo', 'owner/repo', 'head_sha', 'sha' || i) END,
             '[]', 'noted'
           FROM n;",
    )
    .unwrap();
    db
}

#[test]
fn a_tick_over_200000_inbox_rows_and_1000_claims_takes_under_15_seconds() {
    let mut db = large();
    let now = "2026-12-17T08:00:00Z".parse().unwrap();

    let started = std::time::Instant::now();
    crate::runners::tick(&mut db, "desktop", &Default::default(), now, &mut None).unwrap();
    let took = started.elapsed();

    let posted: i64 = db
        .query_row("SELECT count(*) FROM task_posts", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        posted, CHUNK,
        "the tick posted its first chunk of running tasks"
    );
    assert!(took.as_secs() < 15, "a tick took {took:?}");
}

#[test]
fn a_tick_says_a_tasks_hold_before_it_posts_the_page_that_reflects_it() {
    let mut db = crate::state::memory();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'cli:a', 'approve', 'approve', 'asleep', 'cli', 'e1');
         INSERT INTO claims (key, runner, request, published) VALUES ('cli:a', 'desktop', '{}', 'waiting');",
    )
    .unwrap();
    let now = "2026-12-17T08:00:00Z".parse().unwrap();

    crate::runners::tick(&mut db, "desktop", &Default::default(), now, &mut Some(0)).unwrap();

    let sent: Vec<String> = db
        .prepare("SELECT json_extract(message, '$.type') FROM sends ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let held = sent.iter().position(|kind| kind == "priory.task.held");
    let posted = sent.iter().position(|kind| kind == "priory.task.posted");
    assert!(
        held.is_some() && posted.is_some() && held < posted,
        "a reader of the post would see the old hold: {sent:?}"
    );
}

#[test]
fn a_post_over_64_kb_drops_whole_links_with_their_results_and_counts_them() {
    let url = format!("https://example.com/{}", text(2000));
    let link = json!({ "title": "Review", "url": url, "kind": "page" });
    let results: Vec<Value> = (1..=12)
        .map(|run| json!({ "run": run, "summary": text(3 * 1024), "links": vec![link.clone(); 2] }))
        .collect();
    let story = story(&json!({ "results": results }));
    assert!(size(&story) <= POST);
    let kept = story["results"].as_array().unwrap();
    let gone = 12 - kept.len() as u64;
    assert!(gone > 0, "the post is over 64 KB");
    assert_eq!(story["dropped"]["results"], gone);
    assert_eq!(story["dropped"]["links"], gone * 2);
    for result in kept {
        assert_eq!(result["links"], json!([link, link]), "a kept link is whole");
    }
}
