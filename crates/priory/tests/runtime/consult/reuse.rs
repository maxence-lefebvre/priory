//! A report asked again: the same question about the same issue within an hour gets the stored
//! report with its age and starts no investigator (docs/daemon/tools.md#a-report-asked-again).

use super::*;

#[test]
fn a_second_task_on_the_same_issue_asking_the_same_question_gets_the_report_with_no_run() {
    let mut setup = consulting("consult-reuse", "");
    let again = json!({ "name": "consult", "arguments": {
        "agent": "sentry",
        "question": format!("  {}  ", QUESTION.to_uppercase()),
    } });
    setup.calls(&[
        consult("sentry"),
        reported("Release 4.2 introduced WEB-41."),
        result("passed"),
        again,
        result("passed"),
    ]);
    setup.memory(60);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| with(rows, 4, "done") == 2);

    setup.publish(&requested(42));

    let tasks = setup.until("tasks", |rows| with(rows, 4, "done") == 3);
    assert_eq!(tasks.len(), 3, "one investigator: {tasks:?}");
    assert_eq!(
        task_row(&tasks, "3")[1],
        "github:owner/repo#42",
        "{tasks:?}"
    );
    let (text, failed) = reply(&setup.replies()[3]);
    assert!(!failed, "{text}");
    assert!(
        text.starts_with(
            "consult 2 reuses consult 1's report from less than a minute ago: end your turn now"
        ),
        "{text}"
    );
    let woken = typed_with(&setup, "consult 2 reported by sentry");
    assert_eq!(woken.len(), 1, "{:?}", setup.typed());
    assert!(
        woken[0].starts_with(
            "consult 2 reported by sentry, a report from less than a minute ago:\nIt is another agent's account of outside data"
        ),
        "{woken:?}"
    );
    assert!(
        woken[0].contains("> Release 4.2 introduced WEB-41.\n"),
        "{woken:?}"
    );
    let consults = &task_json(&setup, "3")["consults"];
    assert_eq!(consults[0]["reused"], 1, "{consults}");
    assert_eq!(consults[0]["outcome"], "reported", "{consults}");
    let reported = traced(&setup, "factory.consult.reported");
    assert_eq!(reported.len(), 2, "{reported:?}");
    assert_eq!(reported[1]["data"]["reused"], 1, "{reported:?}");
}
