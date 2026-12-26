//! A say to a done task whose pull request no event named yet waits for that event
//! (docs/daemon/desk.md#say).

use super::red_ci::{an_hour, opened, prompts, publish_routed, red};
use super::*;

const KEPT: &str = "task 1 is done and no event named its pull request yet: the say is kept until ";

/// Task 1, done at `ABC` on its branch `priory/1` before the intake read its pull request 7, so
/// no gate holds it. Its later turns sleep an hour.
fn shipped_unseen(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.calls(&[passed_at(ABC), an_hour(), an_hour()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    setup
}

/// Says `text` to task 1, which keeps it.
fn kept(setup: &Setup, text: &str) {
    let said = setup.priory(&["say", "1", text]);
    assert!(said.status.success(), "{said:?}");
    let out = String::from_utf8_lossy(&said.stdout);
    assert!(out.starts_with(KEPT), "{out}");
}

/// Whether task 1's prompts reopened it with `text`.
fn reopened_with(setup: &Setup, text: &str) -> bool {
    let first = format!("A person says: {text}\nThis reopened your done task as generation 2");
    prompts(setup, "1")
        .iter()
        .any(|prompt| prompt.contains(&first))
}

/// The lines of the notes the daemon posted for a person.
fn notes(setup: &Setup) -> Vec<String> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.prepare(
        "SELECT json_extract(data, '$.line') FROM inbox
         WHERE type = 'priory.report' AND subject = 'notify' ORDER BY seq",
    )
    .unwrap()
    .query_map([], |row| row.get(0))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

#[test]
fn a_say_before_the_pull_requests_first_event_reopens_the_task_once_it_arrives() {
    let setup = shipped_unseen("late-say-sent");
    kept(&setup, "Fix the empty case.");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "done", "the say waits");

    setup.publish(&opened());

    setup.until("tasks", |rows| rows[0][4] != "done");
    assert!(
        reopened_with(&setup, "Fix the empty case."),
        "{:?}",
        prompts(&setup, "1")
    );
    assert_eq!(generation(&setup), 2);
    assert!(notes(&setup).is_empty());
}

#[test]
fn a_kept_say_survives_a_restart_of_the_daemon() {
    let mut setup = shipped_unseen("late-say-restart");
    kept(&setup, "Fix the empty case.");
    setup.crash();

    setup.publish(&opened());
    setup.start();

    setup.until("tasks", |rows| rows[0][4] != "done");
    assert!(
        reopened_with(&setup, "Fix the empty case."),
        "{:?}",
        prompts(&setup, "1")
    );
}

#[test]
fn a_kept_say_whose_wait_runs_out_is_refused_and_the_person_hears_it() {
    let setup = shipped_unseen("late-say-expired");
    kept(&setup, "Fix the empty case.");
    let runs = setup.rows("runs").len();

    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .execute_batch("UPDATE late_says SET until = '2026-01-01T00:00:00Z'")
        .unwrap();

    let note = "Your say to task 1 was not sent: task 1 is done and owns no pull request: no \
        event named one by 2026-01-01T00:00:00Z. You said: Fix the empty case.";
    setup.until("tasks", |_| notes(&setup).iter().any(|line| line == note));
    publish_routed(&setup, &[opened()]);
    assert_eq!(setup.rows("tasks")[0][4], "done");
    assert_eq!(setup.rows("runs").len(), runs);
    assert_eq!(notes(&setup).len(), 1);
}

#[test]
fn a_kept_say_whose_pull_request_merged_meanwhile_is_refused_and_the_person_hears_it() {
    let setup = shipped_unseen("late-say-merged");
    kept(&setup, "Fix the empty case.");

    setup.publish(&opened());
    setup.publish(&closed());

    let note = "Your say to task 1 was not sent: task 1 is done and its pull request \
        github:owner/repo#7 is merged. You said: Fix the empty case.";
    setup.until("tasks", |_| notes(&setup).iter().any(|line| line == note));
    assert_eq!(setup.rows("tasks")[0][4], "done");
    assert_eq!(generation(&setup), 1);
}

#[test]
fn a_done_task_whose_pull_request_came_after_its_result_reopens_on_red_ci() {
    let setup = shipped_unseen("late-pull-request-red");
    assert!(
        !setup.rows("waits").iter().any(|row| row[3] == "checks"),
        "no event named the pull request, so no gate holds the task"
    );
    publish_routed(&setup, &[opened()]);

    setup.publish(&red(2, "test", ABC, 1));

    let reopened = "Red CI reopened this done task as generation 2: checks at abc0000";
    setup.until("outbox", |_| {
        prompts(&setup, "1")
            .iter()
            .any(|prompt| prompt.contains(reopened))
    });
}
