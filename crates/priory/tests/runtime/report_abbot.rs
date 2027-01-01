//! Comments on a report whose task ended go to the abbot that wrote it: stored all or none, one
//! message that wakes it once, and its run's reply lands in the thread.

use super::abbot_wakes::{entries, lookout, sorted};
use super::*;

fn db(setup: &Setup) -> rusqlite::Connection {
    rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap()
}

/// `priory report comment --batch` of two comments on task 1's report, with call id `call`.
fn two_comments(setup: &Setup) -> Exit {
    let file = setup.dir.join("comments.json");
    let body = json!({ "report": "1", "revision": 1, "call": "5b0b3f4e-3c1f-4d25-9a3e-6f1d2c3b4a59",
        "comments": [{ "row": "eng-2409", "text": "Did the fix land?" },
                     { "anchor": { "kind": "headline" }, "text": "Which release?" }] });
    fs::write(&file, body.to_string()).unwrap();
    setup.priory(&["report", "comment", "--batch", file.to_str().unwrap()])
}

#[test]
fn two_comments_on_a_done_report_wake_its_abbot_once_and_its_reply_lands_in_the_thread() {
    let mut setup = lookout("report-abbot");
    let write = json!([{ "name": "report", "arguments": bonjour(serde_json::Value::Null) },
                       sorted("acted")]);
    // A message always gets `act`, whatever its triage says.
    setup.calls(&[sorted("act"), write, sorted("note"), sorted("acted")]);
    setup.publish(&super::abbot_wakes::woken(1));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "done");
    setup.hold("hold-call");

    let sent = two_comments(&setup);
    let again = two_comments(&setup);

    let line = "comments 1, 2 on task 1's report at revision 2, for abbot lookout\n";
    assert_eq!(String::from_utf8_lossy(&sent.stdout), line, "{sent:?}");
    assert_eq!(String::from_utf8_lossy(&again.stdout), line, "{again:?}");
    setup.until("runs", |rows| rows.len() == 3);
    let session = setup.rows("runs")[2][4].clone();
    let mut reply = setup.command(env!("CARGO_BIN_EXE_priory"));
    reply.args(["report", "reply", "1", "It landed in 1.4."]);
    let replied = setup.in_pane(&session, &reply).output();
    setup.release("hold-call");

    assert!(replied.status.success(), "{replied:?}");
    assert_eq!(
        String::from_utf8_lossy(&replied.stdout),
        "reply 3 in thread 1 at revision 3\n"
    );
    setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|task| task[4] == "done")
    });
    let heard: Vec<serde_json::Value> = entries(&setup)
        .into_iter()
        .filter(|(kind, ..)| kind == "heard")
        .map(|(_, body, _)| body)
        .collect();
    assert_eq!(heard.len(), 1, "{heard:?}");
    let message = heard[0].as_str().unwrap();
    assert!(
        message.starts_with(
            "The person sent 2 comments on your report of 2026-11-20, from task 1, which is done."
        ),
        "{message}"
    );
    assert!(
        message.contains("\nIts headline:\n> Bonjour, Sam\n"),
        "{message}"
    );
    assert!(message.contains("Comment 1, thread 1, on a row:\n> row eng-2409\n> Release build pauses\n| Did the fix land?"));
    let thread: (String, String) = db(&setup)
        .query_row(
            "SELECT author, text FROM row_comments WHERE reply_to = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(thread, ("agent".to_owned(), "It landed in 1.4.".to_owned()));
}
