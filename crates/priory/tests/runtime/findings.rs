use super::*;

#[test]
fn a_finding_opens_one_fix_task_that_relates_to_the_scan() {
    let mut setup = scan("finding-opens");
    setup.calls(&[json!([finding("disk-full"), ask()])]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();

    let tasks = setup.until("tasks", |rows| rows.len() == 2);

    let fix = tasks.iter().find(|row| row[1] == "finding:1:1:disk-full");
    assert!(
        fix.is_some_and(|row| row[2] == "fix" && row[5] == "today"),
        "{tasks:?}"
    );
    let source = source_of(&setup, "finding:1:1:disk-full");
    assert_eq!(
        [&source["by"], &source["task"], &source["person"]],
        [&json!("daemon"), &json!(1), &serde_json::Value::Null],
        "{source}"
    );
}

#[test]
fn the_same_finding_next_run_opens_no_task_and_the_next_prompt_remembers_it() {
    let mut setup = scan("finding-repeats");
    setup.calls(&[json!([finding("disk-full"), ask()]), finding("disk-full")]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 2);
    setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[1].starts_with("schedule") && row[4] == "asleep")
    });

    setup.publish(&tick("2026-11-19T09:00:00Z"));

    setup.until("outbox", |_| wakes(&setup).len() == 1);
    let woken = &wakes(&setup)[0];
    assert!(
        woken.contains("disk-full: The disk is full (reported in the last 1 runs in a row; fix task finding:1:1:disk-full)"),
        "{woken}"
    );
    setup.calls_left(0);
    setup.until("runs", |_| setup.replies().len() == 3);
    assert_eq!(setup.rows("tasks").len(), 2);
    let replies: Vec<_> = setup.replies().iter().map(reply).collect();
    assert!(replies.iter().all(|(_, error)| !error), "{replies:?}");
    assert!(replies[2].0.contains("already open"), "{replies:?}");
}

#[test]
fn a_finding_reported_three_runs_in_a_row_moves_its_fix_task_up_a_band() {
    let mut setup = scan("finding-streak");
    setup.calls(&[
        json!([finding("disk-full"), ask()]),
        finding("disk-full"),
        finding("disk-full"),
    ]);
    setup.publish(&tick("2026-11-19T08:00:00Z"));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 2);
    for (n, hour) in ["09", "10"].into_iter().enumerate() {
        setup.until("runs", |rows| rows.len() == n + 1 && rows[n][7] == "asleep");
        setup.publish(&tick(&format!("2026-11-19T{hour}:00:00Z")));
    }

    let tasks = setup.until("tasks", |rows| {
        rows.iter()
            .any(|row| row[1] == "finding:1:1:disk-full" && row[5] == "now")
    });

    assert_eq!(tasks.len(), 2, "{tasks:?}");
}
