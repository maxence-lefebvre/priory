//! Events from outside that reach a task after its first prompt follow the outside line, once per
//! prompt (docs/daemon/outbox.md#what-a-prompt-holds).

use super::feedback::at_approve;
use super::*;

#[test]
fn a_comment_that_reaches_a_running_task_follows_the_outside_line() {
    let mut setup = Setup::new("outside-running");
    let read = json!({ "name": "result", "arguments": { "outcome": "passed", "summary": "passed it",
                                                      "feedback": { "u": "trivial" } } });
    setup.calls(&[result("passed"), read]);
    setup.hold("hold-call");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/submitted");
    setup.publish(&issue_commented(801));
    setup.until("inbox", |rows| rows.len() == 2 && rows[1][4] == "kept");

    setup.release("hold-call");

    setup.until("tasks", |rows| rows[0][4] == "done");
    let typed = setup.typed();
    assert!(!typed[0].contains(OUTSIDE), "{typed:?}");
    assert!(
        typed[1].contains(&format!(
            "{OUTSIDE}\ngithub.issues.comment owner/repo#42 {{"
        )) && typed[1].matches(OUTSIDE).count() == 1,
        "{typed:?}"
    );
}

#[test]
fn comments_kept_while_a_person_decides_reach_the_next_run_after_one_outside_line() {
    for count in [1, 5] {
        let setup = at_approve(&format!("outside-kept-{count}"));
        let written = herdr_bus::Timestamp::now() - jiff::SignedDuration::from_mins(10);
        for id in 0..count {
            setup.publish(&issue_commented(810 + id).time(written));
        }
        let revision = (1 + count).to_string();
        setup.until("asks", |rows| rows.len() == 1 && rows[0][2] == revision);
        setup.calls(&[result("passed")]);

        let answered = setup.priory(&["answer", "1", "revise", "--revision", &revision]);

        assert!(answered.status.success(), "{answered:?}");
        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        let prompt = &setup.typed()[1];
        let comments: Vec<_> = prompt
            .match_indices("\ngithub.issues.comment owner/repo#42 {")
            .collect();
        assert_eq!(comments.len(), count as usize, "{prompt}");
        assert_eq!(prompt.matches(OUTSIDE).count(), 1, "{prompt}");
        assert!(prompt.find(OUTSIDE) < Some(comments[0].0), "{prompt}");
        eprintln!(
            "a first prompt with {count} kept comments: {} chars, {} of them the outside line",
            prompt.len(),
            OUTSIDE.len() + 1
        );
    }
}
