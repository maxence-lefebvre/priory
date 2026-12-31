//! `priory report comment --batch FILE`: a person's comments on one report, stored all or none
//! with one wake, on this machine's report or through the log on another runner's.

use super::*;

/// `priory report comment --batch` of `comments` on `report` at `revision`, from `setup`'s folder.
fn batch(setup: &Setup, report: &str, revision: i64, comments: serde_json::Value) -> Exit {
    let file = setup.dir.join(format!("comments-{revision}.json"));
    let body = json!({ "report": report, "revision": revision, "comments": comments });
    fs::write(&file, body.to_string()).unwrap();
    setup.priory(&["report", "comment", "--batch", file.to_str().unwrap()])
}

fn stdout(exit: &Exit) -> String {
    String::from_utf8_lossy(&exit.stdout).into_owned()
}

fn stderr(exit: &Exit) -> String {
    String::from_utf8_lossy(&exit.stderr).into_owned()
}

#[test]
fn twenty_comments_sent_together_reach_the_pane_as_one_numbered_prompt() {
    let setup = asleep_on_a_report("report-batch", &bonjour(serde_json::Value::Null));
    // A tty in canonical mode, as the fake agent reads one, cuts a line at 4 KB: the text holds 64.
    let longest = format!("{}\n", "x".repeat(63)).repeat(64);
    let mut comments = vec![
        json!({ "row": "eng-2409", "text": "Check the release branch first" }),
        json!({ "anchor": { "kind": "headline" }, "text": "Which release?" }),
    ];
    comments.extend((0..18).map(|_| json!({ "row": "ENG-2409", "text": longest })));

    let sent = batch(&setup, "1", 1, json!(comments));

    assert!(sent.status.success(), "{sent:?}");
    let threads: Vec<String> = (1..=20).map(|id| id.to_string()).collect();
    assert_eq!(
        stdout(&sent),
        format!(
            "comments {} on task 1's report at revision 2\n",
            threads.join(", ")
        )
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = &setup.typed()[2];
    let lines: Vec<&str> = typed.lines().collect();
    assert!(
        lines[0].starts_with("The person sent 20 comments on your report."),
        "{lines:?}"
    );
    assert_eq!(
        lines[1..11],
        [
            "",
            "Comment 1, thread 1, on a row:",
            "> row eng-2409",
            "> Release build pauses",
            "| Check the release branch first",
            "",
            "Comment 2, thread 2, on the headline:",
            "> headline",
            "> Bonjour, Sam",
            "| Which release?",
        ]
    );
    assert!(typed.contains("Comment 20, thread 20, on a row:"));
    assert!(typed.len() > 18 * longest.len(), "{}", typed.len());
}

#[test]
fn comments_from_a_view_only_machine_go_to_the_runner_as_one_message_its_checks_refuse_whole() {
    let (a, laptop, _, address) = asked_on_a_viewed("view-only-report-batch");
    let report = json!({
        "date": "2026-11-21", "since": "2026-11-20T18:00:00Z", "greeting": "Bonjour, Sam",
        "sections": [{ "id": "agree", "title": "To agree", "rows": [
            { "id": "ship", "text": "Ship the cache today?" },
            { "id": "rest", "text": "Rest the queue?" },
        ] }],
    });
    let file = a.dir.join("report.json");
    fs::write(&file, report.to_string()).unwrap();
    assert!(
        a.priory(&["report", "put", "1", file.to_str().unwrap()])
            .status
            .success()
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while runner_http(&address, "GET", "/api/reports/a:1", "").0 != 200 {
        assert!(Instant::now() < deadline, "the view never mirrored a:1");
        std::thread::sleep(Duration::from_millis(100));
    }
    let two = json!([{ "row": "ship", "text": "Why?" }, { "row": "rest", "text": "When?" }]);
    let mut three = two.clone();
    three
        .as_array_mut()
        .unwrap()
        .push(json!({ "row": "gone", "text": "Where?" }));

    // The view's copy refuses a comment on no row before anything reaches the log.
    let (status, refused) = post(
        &address,
        "/api/reports/comments",
        json!({ "report": "a:1", "revision": 1, "comments": three }),
    );
    assert_eq!((status, &refused["comment"]), (422, &json!(3)), "{refused}");

    // The approve step runs no agent, so the runner refuses what would wake it, all of it.
    let (status, body) = post(
        &address,
        "/api/reports/comments",
        json!({ "report": "a:1", "revision": 1, "comments": two }),
    );
    let on_a = batch(&a, "1", 1, two.clone());
    let file = laptop.dir.join("comments.json");
    fs::write(
        &file,
        json!({ "report": "a:1", "revision": 1, "comments": two }).to_string(),
    )
    .unwrap();
    let sent = laptop
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_FACTORY", laptop.dir.join("factory"))
        .env("PRIORY_NOW", T0)
        .args(["report", "comment", "--batch", file.to_str().unwrap()])
        .output()
        .unwrap();

    let refused = stderr(&on_a);
    assert!(
        refused.starts_with("priory report comment: task 1 "),
        "{refused}"
    );
    assert_eq!((status, &body["sent"]), (202, &json!("a")), "{body}");
    assert_eq!(stderr(&sent), refused);
    let own = a.priory(&["report", "show", "1", "--json"]);
    let own: serde_json::Value = serde_json::from_slice(&own.stdout).unwrap();
    assert_eq!(
        [&own["report"]["revision"], &own["report"]["comments"]],
        [&json!(1), &json!([])]
    );
    let messages = a
        .rows("inbox")
        .into_iter()
        .filter(|row| row[1] == "priory.report.commented")
        .count();
    assert_eq!(
        messages, 2,
        "one message from the view, one from the laptop"
    );
}
