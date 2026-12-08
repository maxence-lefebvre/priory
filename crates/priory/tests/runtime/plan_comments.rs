use super::*;
use serde_json::Value;

const PLAN: &str = "# Plan\n- a table";

/// `asked_on_a`, with the plan `PLAN` stored as the one its ask shows, as a plan step's summary.
/// Returns both runners, the ask as the hub names it and the hub's address.
fn planned_on_a(test: &str) -> (Setup, Setup, String, String) {
    let (mut a, b, ask, address) = asked_on_a(test);
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");
    a.crash();
    let db = rusqlite::Connection::open(a.dir.join("priory.db")).unwrap();
    db.execute_batch(&format!(
        "INSERT INTO runs (task, step, tmux, session, started, ended)
           VALUES (1, 'plan', 't', 'planned', '{T0}', '{T0}');
         INSERT INTO results (run, task, step, outcome, summary)
           VALUES (last_insert_rowid(), 1, 'plan', 'planned', '{PLAN}');
         INSERT INTO ask_plans (ask, step, run, files, contents)
           SELECT {ask}, 'plan', max(id), json_array(json_object('path', NULL, 'text', '{PLAN}',
             'truncated', json('false'))), '[null,null]' FROM runs;
         UPDATE ask_versions SET version = version + 1 WHERE ask = {ask};"
    ))
    .unwrap();
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    until_ask(&address, &id, |ask| ask["plan_file"]["comments"].is_array());
    (a, b, id, address)
}

/// The answer of `setup`'s first ask, and each comment's first line, last line and body.
fn stored_answer(setup: &Setup) -> (String, Vec<(i64, i64, String)>) {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let answer = db
        .query_row(
            "SELECT coalesce(answer, '') FROM asks ORDER BY id LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut comments = db
        .prepare("SELECT first, last, body FROM ask_comments ORDER BY id")
        .unwrap();
    let comments = comments
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    (answer, comments)
}

fn task(setup: &Setup) -> Value {
    let shown = setup.priory(&["task", "1", "--json"]);
    serde_json::from_slice(&shown.stdout).unwrap()
}

#[test]
fn a_comment_sent_to_another_runners_plan_lands_on_its_runner_and_its_removal_too() {
    let (a, _b, id, address) = planned_on_a("remote-comment");
    let path = format!("/api/asks/{id}/comments");
    let comment = |revision: i64, quote: &str| {
        let body = json!({ "revision": revision, "file": null, "first": 2, "last": 2,
          "quote": quote, "body": "Why a table?" });
        runner_http(&address, "POST", &path, &body.to_string())
    };

    let (stale, refused) = comment(2, "- a table");
    let (unquoted, _) = comment(1, "- a column");
    let (sent, _) = comment(1, "- a table");

    assert_eq!(
        (stale, &refused["error"]),
        (409, &json!(format!("ask {id} is at revision 1, not 2")))
    );
    assert_eq!((unquoted, sent), (422, 202));
    let shown = until_ask(&address, &id, |ask| {
        ask["plan_file"]["comments"][0]["body"] == "Why a table?"
    });
    let held = &task(&a)["plan_file"]["comments"][0];
    assert_eq!(
        (&held["first"], &held["quote"]),
        (&json!(2), &json!("- a table"))
    );
    let comment = &shown["plan_file"]["comments"][0]["id"];
    let (removed, _) = runner_http(
        &address,
        "POST",
        &format!("{path}/{comment}/delete"),
        r#"{"revision": 1}"#,
    );
    assert_eq!(removed, 202);
    until_ask(&address, &id, |ask| {
        ask["plan_file"]["comments"] == json!([])
    });
    assert_eq!(task(&a)["plan_file"]["comments"], json!([]));
}

#[test]
fn an_answer_with_comments_refuses_lines_the_plan_lacks_and_carries_the_rest_to_its_task() {
    let (a, _b, id, _address) = planned_on_a("cli-comment");
    let ask = id.trim_start_matches("a:");

    let past = a.priory(&[
        "answer",
        "--revision",
        "1",
        "--comment",
        "summary:5",
        "Past the end",
        ask,
        "rejected",
    ]);
    let answered = a.priory(&[
        "answer",
        "--revision",
        "1",
        "--comment",
        "summary:2",
        "Why a table?",
        ask,
        "rejected",
    ]);

    assert_eq!(
        String::from_utf8_lossy(&past.stderr),
        "priory answer: comment 1 refused: that part has no lines 5-5: it has 2\n"
    );
    assert!(
        answered.status.success(),
        "{}",
        String::from_utf8_lossy(&answered.stderr)
    );
    let (answer, comments) = stored_answer(&a);
    assert!(
        answer.contains("Comment 1, The result's summary, line 2:\n> - a table\n| Why a table?"),
        "{answer}"
    );
    assert_eq!(comments, vec![(2, 2, "Why a table?".to_owned())]);
}

#[test]
fn an_answer_with_comments_to_another_runners_ask_reaches_that_runner() {
    let (a, b, id, _address) = planned_on_a("remote-cli-comment");
    let factory = b.dir.join("factory");
    let dir = factory.to_str().unwrap();

    let sent = b.priory(&[
        "answer",
        "--revision",
        "1",
        "--comment",
        "summary:2",
        "Why a table?",
        dir,
        &id,
        "rejected",
    ]);

    assert!(
        sent.status.success(),
        "{}",
        String::from_utf8_lossy(&sent.stderr)
    );
    a.until("tasks", |rows| rows[0][4] == "dropped");
    let (answer, comments) = stored_answer(&a);
    assert!(answer.contains("> - a table\n| Why a table?"), "{answer}");
    assert_eq!(comments, vec![(2, 2, "Why a table?".to_owned())]);
}

#[test]
fn a_comment_resent_with_its_call_id_lands_once_on_its_runner() {
    let (a, _b, id, address) = planned_on_a("remote-comment-call");
    let path = format!("/api/asks/{id}/comments");
    let send = |body: &str, call: Option<&str>| {
        let body = json!({ "revision": 1, "file": null, "first": 2, "last": 2,
          "quote": "- a table", "body": body, "call": call });
        runner_http(&address, "POST", &path, &body.to_string())
    };
    let call = "6f1c1d2e-3b4a-4c5d-8e6f-7a8b9c0d1e2f";

    let (first, sent) = send("Why a table?", Some(call));
    until_ask(&address, &id, |ask| {
        ask["plan_file"]["comments"].as_array().unwrap().len() == 1
    });
    let (again, resent) = send("Why a table?", Some(call));
    let (other, _) = send("And its index?", None);

    assert_eq!((first, again, other), (202, 202, 202));
    assert_eq!(sent["submission"], resent["submission"]);
    let shown = until_ask(&address, &id, |ask| {
        ask["plan_file"]["comments"].as_array().unwrap().len() == 2
    });
    let (_, held) = stored_answer(&a);
    assert_eq!(
        held,
        vec![
            (2, 2, "Why a table?".to_owned()),
            (2, 2, "And its index?".to_owned())
        ]
    );
    let sent: Vec<_> = shown["comment_submissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sent| (sent["verb"].clone(), sent["outcome"].clone()))
        .collect();
    assert_eq!(sent.len(), 2, "{shown}");
}

#[test]
fn a_runners_refusal_of_a_relayed_removal_shows_on_the_hub() {
    let (_a, _b, id, address) = planned_on_a("remote-comment-refused");

    let (sent, _) = runner_http(
        &address,
        "POST",
        &format!("/api/asks/{id}/comments/99/delete"),
        r#"{"revision": 1}"#,
    );

    assert_eq!(sent, 202);
    let shown = until_ask(&address, &id, |ask| {
        ask["comment_submissions"][0]["outcome"] == "refused"
    });
    let refused = &shown["comment_submissions"][0];
    assert_eq!(
        (&refused["verb"], &refused["comment"], &refused["revision"]),
        (&json!("uncomment"), &json!(99), &json!(1))
    );
    assert!(
        refused["why"].as_str().is_some_and(|why| !why.is_empty()),
        "{refused}"
    );
}

#[test]
fn the_hub_refuses_a_comment_too_long_or_for_a_runner_it_does_not_know() {
    let (_a, _b, id, address) = planned_on_a("remote-comment-hub-refuses");
    let comment = |ask: &str, body: &str| {
        let body = json!({ "revision": 1, "file": null, "first": 2, "last": 2,
          "quote": "- a table", "body": body });
        runner_http(
            &address,
            "POST",
            &format!("/api/asks/{ask}/comments"),
            &body.to_string(),
        )
    };

    let (long, too_long) = comment(&id, &"x".repeat(5000));
    let (unknown, unknown_runner) = comment("zz:1", "Why a table?");

    assert_eq!(
        (long, &too_long["error"]),
        (
            422,
            &json!("a comment takes a text and a quote of at most 4 KB each")
        )
    );
    assert_eq!(
        (unknown, &unknown_runner["error"]),
        (404, &json!("runner zz has no runner file in runners/"))
    );
}
