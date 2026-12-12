use super::triage::{ANSWERS, asleep_with_decisions, pull_comment, wakes_as_today};
use super::*;

const QUESTION_URL: &str = "https://github.com/owner/repo/pull/7#issuecomment-701";
const SECOND_URL: &str = "https://github.com/owner/repo/pull/7#issuecomment-702";

/// A second question from ana on pull request 7, which the model also sorts `persons-call`.
fn second_question() -> Message {
    on_pull(
        "github.pull_request.comment",
        json!({ "actor": "ana", "body": "Should we keep the index?", "github_id": 702, "url": SECOND_URL }),
    )
}

/// The asks `asks --json` lists.
fn asks(setup: &Setup) -> Vec<serde_json::Value> {
    let listed: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["asks", "--json"]).stdout).unwrap();
    listed["asks"].as_array().unwrap().clone()
}

/// Task 1, asleep, after a question its calibrated model sorts `persons-call` at 0.9, the
/// threshold. Returns the daemon's ask about it, as `asks --json` lists it.
fn asked_about_a_persons_call(name: &str) -> (Setup, serde_json::Value) {
    let setup = asleep_with_decisions(name, ANSWERS, true);

    setup.publish(&pull_comment("Should we drop the cache?"));

    setup.until_decided(1);
    stays_asleep(&setup);
    let asks = asks(&setup);
    assert_eq!(asks.len(), 1, "{asks:?}");
    (setup, asks[0].clone())
}

/// Queues a result with no `feedback` as the fake agent's next turn, so its next run calls it.
fn queue_result(setup: &Setup) {
    setup.calls(&[passed_at("abc0000000000000000000000000000000000000")]);
}

/// Asserts the next run's prompt carries `line` and the question, and that its queued result with
/// no `feedback` records the question as a persons-call.
fn goes_on_with(setup: &Setup, line: &str) {
    let woken = setup.typed_with(line);
    assert!(woken.contains("Should we drop the cache?"), "{woken}");
    assert!(!woken.contains("sort each item by its URL"), "{woken}");
    setup.calls_left(0);
    setup.until("runs", |_| setup.replies().len() == 2);
    let (text, error) = reply(&setup.replies()[1]);
    assert!(!error, "{text}");
    let triage = &task_json(setup, "1")["triage"];
    assert_eq!(triage[0]["item"], QUESTION_URL, "{triage}");
    assert_eq!(triage[0]["class"], "persons-call", "{triage}");
}

#[test]
fn a_persons_call_at_the_threshold_asks_the_person_and_starts_no_run() {
    let (setup, ask) = asked_about_a_persons_call("decision-persons-call");

    let decided = setup.decided();
    assert_eq!(decided[0]["choice"], "persons-call");
    assert_eq!(decided[0]["acted"], true, "{decided:?}");
    assert_eq!(
        decided[0]["asks"].as_array().unwrap().len(),
        1,
        "{decided:?}"
    );
    let question = ask["question"].as_str().unwrap();
    assert!(question.contains(QUESTION_URL), "{question}");
    assert!(question.contains("Should we drop the cache?"), "{question}");
    assert!(
        question.contains("at 0.9, at or above the threshold 0.9"),
        "{question}"
    );
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn answering_the_persons_call_ask_wakes_the_task_with_the_answer_and_the_item() {
    let (setup, ask) = asked_about_a_persons_call("decision-persons-call-answered");
    queue_result(&setup);

    let id = ask["id"].as_str().unwrap();
    let answered = setup.priory(&["answer", id, "Keep the cache", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    goes_on_with(&setup, "(revision 1): Keep the cache");
}

#[test]
fn dismissing_the_persons_call_ask_wakes_the_task_with_the_item() {
    let (setup, ask) = asked_about_a_persons_call("decision-persons-call-dismissed");
    queue_result(&setup);

    let dismissed = setup.priory(&["dismiss", ask["id"].as_str().unwrap()]);

    assert!(dismissed.status.success(), "{dismissed:?}");
    goes_on_with(&setup, "without an answer. Continue your task.");
}

#[test]
fn a_persons_call_under_the_threshold_wakes_the_task_as_today() {
    let answers = "Thanks\tpersons-call\t0.6\tjev-1.14.0\n";
    let setup = asleep_with_decisions("decision-persons-call-under", answers, true);
    wakes_as_today(&setup, "under the threshold 0.9");
    assert!(setup.rows("asks").is_empty());
}

#[test]
fn a_wake_for_another_reason_leaves_the_pending_item_out_and_says_it_is_pending() {
    let (setup, _) = asked_about_a_persons_call("decision-persons-call-pending");

    setup.publish(&thread_comment());

    let woken = setup.typed_with("is pending");
    assert!(!woken.contains("Should we drop the cache?"), "{woken}");
    assert!(woken.contains(QUESTION_URL), "{woken}");
    let asks = asks(&setup);
    assert_eq!(asks.len(), 1, "{asks:?}");
}

#[test]
fn answering_the_first_of_two_persons_calls_leaves_the_second_out() {
    let (setup, first) = asked_about_a_persons_call("decision-persons-call-two");
    setup.publish(&second_question());
    setup.until_decided(2);
    stays_asleep(&setup);

    let id = first["id"].as_str().unwrap();
    let answered = setup.priory(&["answer", id, "Keep the cache", "--revision", "1"]);

    assert!(answered.status.success(), "{answered:?}");
    let woken = setup.typed_with("Keep the cache");
    assert!(woken.contains("Should we drop the cache?"), "{woken}");
    assert!(!woken.contains("Should we keep the index?"), "{woken}");
    assert!(woken.contains(SECOND_URL), "{woken}");
}

#[test]
fn a_persons_call_two_tasks_hear_asks_once_on_each() {
    let mut setup = Setup::with_workflow("decision-persons-call-two-tasks", IMPLEMENT_THEN_APPROVE);
    setup.decides(ANSWERS);
    let calibrated = setup.calibrate();
    assert!(calibrated.status.success(), "{calibrated:?}");
    setup.calls(&[result("passed"), result("passed")]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &[KEY]);
    setup.until("tasks", |rows| {
        rows.len() == 2
            && rows
                .iter()
                .all(|row| row[3] == "approve" && row[4] == "asleep")
    });
    let subscribed = setup.priory(&["subscribe", "2", "github:owner/repo#7"]);
    assert!(subscribed.status.success(), "{subscribed:?}");

    // Task 1 owns the pull request's branch, and task 2 subscribes to the pull request.
    setup.publish(&pull_comment("Should we drop the cache?"));

    let decided = setup.until_decided(1);
    assert_eq!(decided[0]["acted"], true, "{decided:?}");
    let mut tasks: Vec<_> = asks(&setup)
        .iter()
        .filter(|ask| {
            ask["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("triage-"))
        })
        .map(|ask| ask["task"].clone())
        .collect();
    tasks.sort_by_key(|task| task.as_i64());
    assert_eq!(tasks, [json!(1), json!(2)]);
    let states: Vec<_> = setup
        .rows("tasks")
        .into_iter()
        .map(|row| row[4].clone())
        .collect();
    assert_eq!(states, ["asleep", "asleep"]);
}
