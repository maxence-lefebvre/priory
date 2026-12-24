use super::*;

/// The state of the task listed `at`, or empty before it is listed.
fn state_of(rows: &[Vec<String>], at: usize) -> &str {
    rows.get(at).map_or("", |row| row[4].as_str())
}

/// `message` as the intake reads it on pull request 7 once it is `merged` or `closed`, written now.
fn after(state: &str, message: Message) -> Message {
    let mut message = off_branch(message);
    message.data["open"] = json!(false);
    message.data["pull_state"] = json!(state);
    message.time(herdr_bus::Timestamp::now())
}

/// The close of pull request 7, merged or not, from a branch other than the task's.
fn close(merged: bool) -> Message {
    let mut close = off_branch(closed());
    close.data["merged"] = json!(merged);
    close.data["open"] = json!(false);
    close.time(herdr_bus::Timestamp::now())
}

/// A review by ana in `state` with no comment of its own.
fn body_only(state: &str) -> Message {
    on_pull(
        "github.pull_request_review.submitted",
        json!({
            "state": state, "actor": "ana", "body": "", "github_id": 320,
            "url": "https://github.com/owner/repo/pull/7#pullrequestreview-320"
        }),
    )
}

/// The line the reopen prompt puts after the feedback on pull request 7 once it is `state`.
fn note(state: &str) -> String {
    format!(
        "github:owner/repo#7 is {state}: reply on it, and make any change in a new pull request from `main`, not by pushing to `feature`."
    )
}

/// Task 1 subscribed to pull request 7 and was done before its close, merged or not, arrived.
fn done_then_closed(name: &str, merged: bool) -> Setup {
    let mut setup = Setup::new(name);
    setup.calls(&[json!([subscribe("subscribe"), result("passed")])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| state_of(rows, 0) == "done");
    setup.publish(&close(merged));
    setup.until("inbox", |rows| rows.len() == 2);
    // Feedback reopens a task done before it was written, to the second.
    std::thread::sleep(Duration::from_millis(1100));
    setup
}

/// Each kind of feedback, and how the reopen prompt names who said what.
fn feedback_kinds() -> [(Message, &'static str); 3] {
    [
        (
            thread_comment(),
            "ana commented on src/lib.rs:12 of github:owner/repo#7: Rename this. https://github.com/owner/repo/pull/7#discussion_r802",
        ),
        (
            commented(),
            "ana commented on github:owner/repo#7: One more thing. u",
        ),
        (
            body_only("commented"),
            "ana reviewed github:owner/repo#7: commented https://github.com/owner/repo/pull/7#pullrequestreview-320",
        ),
    ]
}

fn reopens_with_each_kind(state: &str, merged: bool) {
    for (feedback, said) in feedback_kinds() {
        let name = format!(
            "closed-{state}-{}",
            feedback.kind.rsplit('.').next().unwrap()
        );
        let setup = done_then_closed(&name, merged);

        setup.publish(&after(state, feedback));

        setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
        let typed = setup.typed();
        let lines: Vec<_> = unmarked(&typed[1]).lines().collect();
        assert_eq!(
            lines[..2],
            [
                format!("Feedback reopened this done task as generation 2: {said}"),
                note(state)
            ],
            "{typed:?}"
        );
    }
}

#[test]
fn feedback_of_each_kind_on_a_merged_pull_request_reopens_its_done_owner_naming_the_merge() {
    reopens_with_each_kind("merged", true);
}

#[test]
fn feedback_of_each_kind_on_a_closed_pull_request_reopens_its_done_owner_naming_the_close() {
    reopens_with_each_kind("closed", false);
}

#[test]
fn a_comment_on_a_merged_pull_request_queues_a_prompt_for_its_running_owner() {
    let mut setup = Setup::new("closed-running");
    setup.calls(&[subscribe("subscribe")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");
    setup.publish(&close(true));
    setup.until("inbox", |rows| rows.len() == 2);

    setup.publish(&after("merged", commented()));

    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| unmarked(&row[4]).starts_with("github.pull_request.comment"))
    });
    let queued = outbox
        .iter()
        .find(|row| unmarked(&row[4]).starts_with("github.pull_request.comment"))
        .unwrap();
    assert_eq!(queued[3], "queued");
    assert!(queued[4].contains(&note("merged")), "{queued:?}");
    setup.release("hold-stop");
}

#[test]
fn a_comment_on_a_merged_pull_request_leaves_its_held_owner_held() {
    let mut setup = Setup::new("closed-held");
    setup.calls(&[subscribe("subscribe")]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");
    person(&setup, "hold", &["1", "--reason", "later"]);
    let state = setup.rows("tasks")[0][4].clone();
    setup.publish(&close(true));
    setup.until("inbox", |rows| rows.len() == 2);

    setup.publish(&after("merged", commented()));

    let inbox = setup.until("inbox", |rows| rows.len() == 3);
    assert_eq!(inbox[2][3], "1", "{inbox:?}");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], state);
    assert_eq!(setup.rows("runs").len(), 1);
    setup.release("hold-stop");
}

/// The workflow's `stop` drops the task: failed and dropped tasks share the rule.
#[test]
fn a_comment_on_a_merged_pull_request_leaves_its_dropped_owner_dropped() {
    let mut setup = Setup::new("closed-dropped");
    setup.calls(&[json!([subscribe("subscribe"), result("failed")])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| state_of(rows, 0) == "dropped");
    // The drop's report joins the inbox at no fixed point, so count rows of a kind, not rows.
    let read = |setup: &Setup, kind: &str| {
        setup.until("inbox", |rows| rows.iter().any(|row| row[1] == kind));
    };
    setup.publish(&close(true));
    read(&setup, "github.pull_request.closed");
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&after("merged", commented()));

    read(&setup, "github.pull_request.comment");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "dropped");
    assert_eq!(setup.rows("runs").len(), 1);
}

#[test]
fn a_comment_on_a_merged_pull_request_reopens_only_the_newest_of_its_done_owners() {
    let mut setup = Setup::new("closed-owners");
    let done = json!([subscribe("subscribe"), result("passed")]);
    setup.calls(&[done.clone(), done]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| state_of(rows, 0) == "done");
    setup.publish(&requested(43));
    setup.until("tasks", |rows| state_of(rows, 1) == "done");
    setup.publish(&close(true));
    setup.until("inbox", |rows| rows.len() == 3);
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&after("merged", commented()));

    let outbox = setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| unmarked(&row[4]).starts_with("Feedback reopened"))
    });
    let reopened: Vec<_> = outbox
        .iter()
        .filter(|row| unmarked(&row[4]).starts_with("Feedback reopened"))
        .map(|row| row[1].as_str())
        .collect();
    assert_eq!(reopened, ["2"], "{outbox:?}");
    assert_eq!(setup.rows("tasks")[0][4], "done");
}

#[test]
fn a_comment_on_a_merged_pull_request_reopens_nothing_while_a_task_on_the_owners_key_is_active() {
    let mut setup = Setup::new("closed-key-active");
    setup.calls(&[
        json!([subscribe("subscribe"), result("passed")]),
        wait(json!({ "type": "time", "until": "1 hour" })),
    ]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| state_of(rows, 0) == "done");
    setup.publish(&requested(42));
    setup.until("tasks", |rows| state_of(rows, 1) == "asleep");
    setup.publish(&close(true));
    std::thread::sleep(Duration::from_millis(1100));

    setup.publish(&after("merged", commented()));

    setup.until("inbox", |rows| rows.len() == 4);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "done");
    assert_eq!(setup.rows("runs").len(), 2);
}

#[test]
fn feedback_read_closed_before_its_close_arrives_reopens_once_and_its_copy_and_the_close_change_nothing()
 {
    let mut setup = Setup::new("closed-before");
    setup.calls(&[json!([subscribe("subscribe"), result("passed")])]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| state_of(rows, 0) == "done");
    std::thread::sleep(Duration::from_millis(1100));
    let comment = after("closed", commented());

    setup.publish(&comment);
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    // The webhook and the poll publish the same comment under one id.
    setup.publish(&comment);
    setup.publish(&close(false));

    setup.until("inbox", |rows| rows.len() == 3);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(generation(&setup), 2);
    let reopened = setup
        .typed()
        .iter()
        .filter(|text| unmarked(text).starts_with("Feedback reopened"))
        .count();
    assert_eq!(reopened, 1, "{:?}", setup.typed());
}

/// The `closed_subscriptions` rows, as task and resource, and each task pull request's state.
type ClosedRows = (Vec<(i64, String)>, Vec<(String, String)>);

fn closed_rows(setup: &Setup) -> ClosedRows {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let subscriptions = db
        .prepare("SELECT task, resource FROM closed_subscriptions ORDER BY task, resource")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let pulls = db
        .prepare("SELECT resource, state FROM pull_requests ORDER BY resource")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    (subscriptions, pulls)
}

#[test]
fn a_comment_on_a_merged_pull_request_reaches_its_owner_and_keeps_its_state_and_closed_subscriptions()
 {
    let setup = subscribed("closed-rows");
    setup.publish(&check(1, 1));
    setup.until("inbox", |rows| rows.len() == 2);
    setup.publish(&close(true));
    setup.until("inbox", |rows| rows.len() == 3);
    let before = closed_rows(&setup);
    assert_eq!(before.0, [(1, "github:owner/repo#7".to_owned())]);

    setup.publish(&after("merged", commented()));

    setup.until("outbox", |rows| {
        rows.iter().any(|row| row[4].contains(&note("merged")))
    });
    assert_eq!(closed_rows(&setup), before);
    assert_eq!(subscriptions(&setup, "1"), ["github:owner/repo#42"]);
}

#[test]
fn on_a_merged_pull_request_only_a_persons_comment_written_after_done_reopens_its_owner() {
    let setup = done_then_closed("closed-filters", true);
    // The agent's marked reply reaches the intake later, stamped after done by a clock ahead of ours.
    let mut reply = after("merged", commented());
    reply.data["own"] = json!(true);
    reply.data["agent"] = json!(true);
    let written = herdr_bus::Timestamp::now().as_second() + 5;
    let reply = reply.time(herdr_bus::Timestamp::from_second(written).unwrap());
    let mut outsider = after("merged", commented());
    outsider.data["association"] = json!("NONE");
    outsider.data["github_id"] = json!(702);
    let mut approved = after("merged", body_only("approved"));
    approved.data["github_id"] = json!(321);
    let mut dismissed = after("merged", body_only("dismissed"));
    dismissed.data["github_id"] = json!(322);

    for message in [&reply, &outsider, &approved, &dismissed] {
        setup.publish(message);
    }
    setup.until("inbox", |rows| rows.len() == 6);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "done");

    // A person who comments as the agents' login, without the marker, still counts.
    let mut person = after("merged", commented());
    person.data["own"] = json!(true);
    person.data["agent"] = json!(false);
    person.data["github_id"] = json!(703);
    setup.publish(&person);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        unmarked(&setup.typed()[1]).starts_with("Feedback reopened this done task as generation 2"),
        "{:?}",
        setup.typed()
    );
}

/// How many events `priory inbox --unrouted` lists as reaching no task.
fn unrouted(setup: &Setup) -> u64 {
    let output = setup.priory(&["inbox", "--unrouted", "--json"]);
    assert!(output.status.success(), "{output:?}");
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let owned: usize = listed["unrouted"]["owned"]
        .as_array()
        .unwrap()
        .iter()
        .map(|owned| owned["events"].as_array().unwrap().len())
        .sum();
    let other: u64 = listed["unrouted"]["other"]
        .as_array()
        .unwrap()
        .iter()
        .map(|other| other["events"].as_u64().unwrap())
        .sum();
    owned as u64 + other
}

/// A comment on merged pull request 7, written `days` after now.
fn comment_days_later(days: i64) -> Message {
    let written = herdr_bus::Timestamp::now().as_second() + days * 86_400;
    after("merged", commented()).time(herdr_bus::Timestamp::from_second(written).unwrap())
}

#[test]
fn a_comment_8_days_after_its_owner_ended_reopens_nothing_and_stays_unrouted() {
    let setup = done_then_closed("closed-too-late", true);
    let before = unrouted(&setup);

    setup.publish(&comment_days_later(8));

    setup.until("inbox", |rows| rows.len() == 3);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.rows("tasks")[0][4], "done");
    assert_eq!(unrouted(&setup), before + 1);
}

#[test]
fn a_comment_1_day_after_its_owner_ended_reopens_it() {
    let setup = done_then_closed("closed-in-time", true);

    setup.publish(&comment_days_later(1));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        unmarked(&setup.typed()[1]).starts_with("Feedback reopened this done task as generation 2"),
        "{:?}",
        setup.typed()
    );
}

/// Task 1 on `OPEN_PR`, which opened pull request 7 from `priory/1` at the commit it returns, saw it
/// merge and is done, reopened by a comment on the merged pull request. Its next turn calls `then`,
/// and it returns that commit and the ask to open the pull request again.
fn reopened_after_its_merge(name: &str, then: serde_json::Value) -> (Setup, String, String) {
    let mut setup = Setup::with_workflow(name, OPEN_PR);
    setup.calls(&[passed_with_evidence(), then]);
    setup.publish(&requested(42));
    setup.start();
    let asks = setup.until("asks", |rows| rows.len() == 1);
    setup.gone("priory-1");
    let opened = setup.commit(1, "a.txt");
    person(&setup, "answer", &[&asks[0][0], "open", "--revision", "1"]);
    setup.until("tasks", |rows| state_of(rows, 0) == "asleep");
    let mut merge = merged(7);
    merge.data["head_branch"] = json!("priory/1");
    setup.publish(&merge.time(herdr_bus::Timestamp::now()));
    setup.until("tasks", |rows| state_of(rows, 0) == "done");
    std::thread::sleep(Duration::from_millis(1100));
    let mut comment = commented();
    comment.data["open"] = json!(false);
    comment.data["pull_state"] = json!("merged");
    setup.publish(&comment.time(herdr_bus::Timestamp::now()));
    let again = setup.until("asks", |rows| rows.iter().any(|row| row[0] != asks[0][0]));
    setup.gone("priory-1");
    (setup, opened, again[0][0].clone())
}

/// The reopened task's result: it replied on the merged pull request.
fn replied() -> serde_json::Value {
    let mut call = passed_with_evidence();
    call["arguments"]["feedback"] = json!({ "u": "trivial" });
    call
}

fn pull_requests_created(setup: &Setup) -> usize {
    setup
        .gh()
        .iter()
        .filter(|call| call[..2] == ["pr", "create"])
        .count()
}

#[test]
fn a_reply_after_a_merged_reopen_opens_no_second_pull_request() {
    let (setup, opened, ask) = reopened_after_its_merge("closed-merged-reply", replied());

    person(&setup, "answer", &[&ask, "open", "--revision", "1"]);

    setup.until("tasks", |rows| state_of(rows, 0) == "done");
    assert_eq!(pull_requests_created(&setup), 1);
    assert_eq!(setup.pushed("priory/1"), opened);
}

#[test]
fn a_commit_on_a_merged_branch_after_a_reopen_stops_the_task_and_opens_nothing() {
    let (setup, opened, ask) = reopened_after_its_merge("closed-merged-commit", replied());
    setup.commit(1, "b.txt");

    person(&setup, "answer", &[&ask, "open", "--revision", "1"]);

    let actions = setup.until("actions", |rows| rows.len() == 2);
    assert_eq!(pull_requests_created(&setup), 1);
    assert_eq!(setup.pushed("priory/1"), opened);
    assert!(
        actions[1].iter().any(|field| field.contains(
            "github:owner/repo#7 from priory/1 merged: make the change in a new pull request from the default branch"
        )),
        "{actions:?}"
    );
}
