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
