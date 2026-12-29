use super::*;

/// A comment trigger on alice's pull requests, which `priory adopt` names.
const MY_PRS: &str = r#"
source = "github"
repo = "owner/repo"
on = "pull_request.comment"
filter = { author = "alice" }
workflow = "implement"
"#;

/// A running daemon whose factory has the `my-prs` trigger, and a fake GitHub where alice has
/// `open` pull requests open.
fn adopting(name: &str, open: &[u64]) -> Setup {
    let mut setup = Setup::new(name);
    fs::write(setup.dir.join("factory/triggers/my-prs.toml"), MY_PRS).unwrap();
    let prs: Vec<_> = open
        .iter()
        .map(|number| {
            json!({
                "number": number,
                "title": format!("Rename flag {number}"),
                "url": format!("https://github.com/owner/repo/pull/{number}")
            })
        })
        .collect();
    fs::write(setup.dir.join("fake/prs"), json!(prs).to_string()).unwrap();
    setup.start();
    setup
}

/// Waits until `done` holds for the rows of `priory tasks --all`, which lists parked tasks too.
fn all_tasks_until(setup: &Setup, done: impl Fn(&[Vec<String>]) -> bool) -> Vec<Vec<String>> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let rows = setup.listed(&["tasks", "--all"]);
        if done(&rows) {
            return rows;
        }
        assert!(
            Instant::now() < deadline,
            "timed out on `priory tasks --all`: {rows:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// What `priory adopt` prints for `args`, which must succeed.
fn adopt(setup: &Setup, args: &[&str]) -> String {
    let factory = setup.dir.join("factory");
    person(
        setup,
        "adopt",
        &[&[factory.to_str().unwrap()], args].concat(),
    )
}

/// An event `kind` on alice's pull request 7, from a branch no task made.
fn on_alice_pull(kind: &str, extra: serde_json::Value) -> Message {
    let mut message = on_pull(kind, extra);
    message.data["head_branch"] = json!("feature");
    message.data["author"] = json!("alice");
    message
}

/// The task request the `my-prs` trigger publishes for `comment`.
fn my_prs_requested(comment: &Message) -> Message {
    Message::new(
        "factory.task.requested",
        json!({
            "workflow": "implement",
            "key": "github:owner/repo#7",
            "band": null,
            "lane": null,
            "trigger": "my-prs",
            "source": comment.id.to_string()
        }),
    )
    .subject("github:owner/repo#7")
}

#[test]
fn adopt_parks_a_task_on_each_open_pull_request_no_task_owns_and_leaves_the_desk_alone() {
    let mut setup = Setup::new("adopt-parks");
    setup.memory(0);
    fs::write(setup.dir.join("factory/triggers/my-prs.toml"), MY_PRS).unwrap();
    fs::write(
        setup.dir.join("fake/prs"),
        r#"[{"number":7,"title":"Rename the flag","url":"https://github.com/owner/repo/pull/7"},
            {"number":8,"title":"Other","url":"https://github.com/owner/repo/pull/8"}]"#,
    )
    .unwrap();
    setup.publish(&requested(8));
    setup.start();
    all_tasks_until(&setup, |rows| rows.len() == 1);

    let first = adopt(&setup, &["my-prs"]);

    assert_eq!(
        first,
        "adopted github:owner/repo#7\ngithub:owner/repo#8: task 1 owns it\n"
    );
    all_tasks_until(&setup, |rows| rows.len() == 2);
    assert_eq!(
        held_as(&setup, "2"),
        [
            "held".to_owned(),
            "held: adopted for trigger my-prs, until a comment or review trigger fires on github:owner/repo#7"
                .to_owned()
        ]
    );
    assert_eq!(
        adopt(&setup, &["my-prs"]),
        "github:owner/repo#7: task 2 owns it\ngithub:owner/repo#8: task 1 owns it\n"
    );
    assert_eq!(setup.listed(&["tasks", "--all"]).len(), 2);
    let desk = desk_json(&setup);
    let parked: Vec<_> = desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["task"] == 2)
        .collect();
    assert!(parked.is_empty(), "{desk}");
}

#[test]
fn adopt_refuses_a_trigger_that_is_not_a_comment_trigger_and_a_pull_request_that_is_not_open() {
    let setup = adopting("adopt-refuses", &[7]);
    let factory = setup.dir.join("factory");
    let factory = factory.to_str().unwrap();

    let label = setup.priory(&["adopt", factory, "agent-label"]);
    let closed = setup.priory(&["adopt", factory, "my-prs", "owner/repo#9"]);

    assert!(!label.status.success());
    assert_eq!(
        String::from_utf8_lossy(&label.stderr),
        "priory adopt: trigger agent-label is not a pull request comment or review trigger\n"
    );
    assert!(!closed.status.success());
    assert_eq!(
        String::from_utf8_lossy(&closed.stderr),
        "priory adopt: owner/repo#9 is not an open pull request by alice\n"
    );
    assert!(setup.listed(&["tasks", "--all"]).is_empty());
}

#[test]
fn a_parked_task_keeps_checks_and_comments_and_wakes_on_its_trigger_s_request() {
    let setup = adopting("adopt-wakes", &[7]);
    adopt(&setup, &["my-prs", "https://github.com/owner/repo/pull/7"]);
    all_tasks_until(&setup, |rows| rows.len() == 1 && rows[0][4] == "held");
    let check = on_alice_pull(
        "github.check_run.completed",
        json!({ "name": "test", "conclusion": "success", "github_id": 900 }),
    );
    let comment = on_alice_pull(
        "github.pull_request.comment",
        json!({
            "actor": "alice", "body": "Why this name?", "github_id": 701, "open": true,
            "url": "https://github.com/owner/repo/pull/7#issuecomment-701"
        }),
    );

    setup.publish(&check);
    setup.publish(&comment);

    let inbox = setup.until("inbox", |rows| rows.len() == 4);
    assert_eq!([&inbox[2][3], &inbox[2][4]], ["1", "kept"]);
    assert_eq!([&inbox[3][3], &inbox[3][4]], ["1", "kept"]);
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(setup.listed(&["tasks", "--all"])[0][4], "held");
    assert!(setup.rows("runs").is_empty());
    let task = person(&setup, "task", &["1"]);
    assert!(task.contains("github.check_run.completed"), "{task}");
    assert!(task.contains("github.pull_request.comment"), "{task}");

    setup.publish(&my_prs_requested(&comment));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let inbox = setup.rows("inbox");
    assert_eq!([&inbox[4][3], &inbox[4][4]], ["1", "released"]);
    let first = &setup.typed()[0];
    assert!(
        first.contains("Adopted owner/repo#7: Rename flag 7"),
        "{first}"
    );
    assert!(first.contains("Why this name?"), "{first}");
}

#[test]
fn a_parked_task_is_done_when_its_pull_request_merges_and_dropped_when_it_closes() {
    for (merged, state, reason) in [
        (true, "done", "github:owner/repo#7 merged while parked"),
        (false, "dropped", "github:owner/repo#7 closed while parked"),
    ] {
        let setup = adopting(&format!("adopt-ends-{state}"), &[7]);
        adopt(&setup, &["my-prs", "7"]);
        all_tasks_until(&setup, |rows| rows.len() == 1 && rows[0][4] == "held");

        setup.publish(&on_alice_pull(
            "github.pull_request.closed",
            json!({ "merged": merged, "github_id": 400 }),
        ));

        all_tasks_until(&setup, |rows| rows[0][4] == state);
        assert_eq!(held_as(&setup, "1")[1], reason);
        assert!(setup.rows("runs").is_empty());
    }
}

#[test]
fn adopt_skips_a_pull_request_a_done_task_owns_and_its_next_comment_reopens_that_task() {
    let setup = gated("adopt-done-owner");
    setup.publish(&check(1, 0));
    all_tasks_until(&setup, |rows| rows[0][4] == "done");
    fs::write(setup.dir.join("factory/triggers/my-prs.toml"), MY_PRS).unwrap();
    fs::write(
        setup.dir.join("fake/prs"),
        r#"[{"number":7,"title":"Rename the flag","url":"https://github.com/owner/repo/pull/7"}]"#,
    )
    .unwrap();

    let adopted = adopt(&setup, &["my-prs"]);

    assert_eq!(adopted, "github:owner/repo#7: task 1 owns it\n");
    assert_eq!(setup.listed(&["tasks", "--all"]).len(), 1);
    std::thread::sleep(Duration::from_millis(1100));
    setup.publish(&commented());
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert!(
        unmarked(&setup.typed()[2]).starts_with("Feedback reopened this done task as generation 2"),
        "{:?}",
        setup.typed()
    );
    assert_eq!(setup.listed(&["tasks", "--all"]).len(), 1);
}

#[test]
fn adopt_skips_a_pull_request_whose_newest_task_was_dropped() {
    let setup = adopting("adopt-dropped-owner", &[7]);
    adopt(&setup, &["my-prs", "7"]);
    all_tasks_until(&setup, |rows| rows.len() == 1 && rows[0][4] == "held");
    person(&setup, "cancel", &["1"]);
    all_tasks_until(&setup, |rows| rows[0][4] == "dropped");

    let again = adopt(&setup, &["my-prs"]);

    assert_eq!(again, "github:owner/repo#7: task 1 owns it\n");
    assert_eq!(setup.listed(&["tasks", "--all"]).len(), 1);
}

#[test]
fn a_parked_task_ends_on_a_close_that_arrived_before_its_adopt_request() {
    for (merged, state) in [(true, "done"), (false, "dropped")] {
        let setup = adopting(&format!("adopt-closed-before-{state}"), &[7]);
        setup.publish(&on_alice_pull(
            "github.pull_request.closed",
            json!({ "merged": merged, "open": false, "github_id": 400 }),
        ));
        setup.until("inbox", |rows| rows.len() == 1);

        adopt(&setup, &["my-prs", "7"]);

        all_tasks_until(&setup, |rows| rows.len() == 1 && rows[0][4] == state);
        assert!(setup.rows("runs").is_empty());
    }
}

/// A review on alice's pull request 7 that saw it `open` at its poll.
fn polled_review(open: bool, id: u64) -> Message {
    on_alice_pull(
        "github.pull_request_review.submitted",
        json!({
            "actor": "bob", "state": "commented", "body": "Late note", "github_id": id,
            "open": open,
            "url": format!("https://github.com/owner/repo/pull/7#pullrequestreview-{id}")
        }),
    )
}

#[test]
fn a_parked_task_waits_for_the_close_after_a_review_that_saw_its_pull_request_closed() {
    let setup = adopting("adopt-review-before-close", &[7]);
    adopt(&setup, &["my-prs", "7"]);
    all_tasks_until(&setup, |rows| rows.len() == 1 && rows[0][4] == "held");

    setup.publish(&polled_review(false, 801));

    routed_review(&setup);
    assert_eq!(setup.listed(&["tasks", "--all"])[0][4], "held");

    setup.publish(&on_alice_pull(
        "github.pull_request.closed",
        json!({ "merged": true, "github_id": 400 }),
    ));

    all_tasks_until(&setup, |rows| rows[0][4] == "done");
    assert!(setup.rows("runs").is_empty());
}

#[test]
fn a_parked_task_stays_parked_when_its_pull_request_reopened_before_its_adopt_request() {
    let setup = adopting("adopt-reopened", &[7]);
    setup.publish(&on_alice_pull(
        "github.pull_request.closed",
        json!({ "merged": false, "open": false, "github_id": 400 }),
    ));
    setup.publish(&polled_review(true, 801));
    setup.until("inbox", |rows| rows.len() == 2);

    adopt(&setup, &["my-prs", "7"]);

    all_tasks_until(&setup, |rows| rows.len() == 1 && rows[0][4] == "held");

    setup.publish(&polled_review(false, 802));

    routed_review(&setup);
    assert_eq!(setup.listed(&["tasks", "--all"])[0][4], "held");
}

/// Waits until a review reached task 1. The adopt request's own rows are in the inbox already, so
/// a count of rows can pass before the review is read.
fn routed_review(setup: &Setup) {
    setup.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "github.pull_request_review.submitted" && row[3] == "1")
    });
}

#[test]
fn a_parked_task_is_done_when_a_late_open_review_follows_the_merge_before_its_adopt_request() {
    let setup = adopting("adopt-merged-then-open", &[7]);
    setup.publish(&on_alice_pull(
        "github.pull_request.closed",
        json!({ "merged": true, "open": false, "github_id": 400 }),
    ));
    setup.publish(&polled_review(true, 801));
    setup.until("inbox", |rows| rows.len() == 2);

    adopt(&setup, &["my-prs", "7"]);

    all_tasks_until(&setup, |rows| rows.len() == 1 && rows[0][4] == "done");
    assert!(setup.rows("runs").is_empty());
}

#[test]
fn adopt_skips_a_pull_request_whose_head_branch_an_active_task_owns() {
    let mut setup = Setup::new("adopt-branch-owner");
    fs::write(setup.dir.join("factory/triggers/my-prs.toml"), MY_PRS).unwrap();
    fs::write(
        setup.dir.join("fake/prs"),
        r#"[{"number":7,"title":"Own","url":"https://github.com/owner/repo/pull/7",
             "headRefName":"priory/1","isCrossRepository":false},
            {"number":8,"title":"Fork","url":"https://github.com/owner/repo/pull/8",
             "headRefName":"priory/1","isCrossRepository":true}]"#,
    )
    .unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    let adopted = adopt(&setup, &["my-prs"]);

    assert_eq!(
        adopted,
        "github:owner/repo#7: task 1 owns it\nadopted github:owner/repo#8\n"
    );
}

#[test]
fn a_parked_task_is_left_out_of_the_queue_and_the_task_list() {
    let setup = adopting("adopt-hidden", &[7]);
    adopt(&setup, &["my-prs", "7"]);
    all_tasks_until(&setup, |rows| rows.len() == 1 && rows[0][4] == "held");
    let factory = setup.dir.join("factory");

    let queue = setup.priory(&["queue", factory.to_str().unwrap(), "--json"]);
    let tasks = setup.priory(&["tasks", "--json"]);

    assert!(queue.status.success(), "{queue:?}");
    let queue: serde_json::Value = serde_json::from_slice(&queue.stdout).unwrap();
    assert_eq!(queue["waiting"], json!([]), "{queue}");
    assert!(tasks.status.success(), "{tasks:?}");
    let tasks: serde_json::Value = serde_json::from_slice(&tasks.stdout).unwrap();
    assert_eq!(tasks["tasks"], json!([]), "{tasks}");
    assert_eq!(setup.listed(&["tasks", "--all"]).len(), 1);
    let task = person(&setup, "task", &["1"]);
    assert!(task.contains("step implement, held"), "{task}");
    let found = person(&setup, "search", &["Adopted", "--state", "held"]);
    assert!(found.contains("owner/repo#7"), "{found}");
}

#[test]
fn an_adopted_pull_request_from_a_branch_of_another_name_is_the_tasks_own_until_its_merge() {
    let mut setup = Setup::with_workflow("adopt-own-branch", super::adopted_heads::PUSHES);
    fs::write(setup.dir.join("factory/triggers/my-prs.toml"), MY_PRS).unwrap();
    let pull = json!([{ "number": 7, "title": "Rename flag 7", "headRefName": "feature",
        "isCrossRepository": false, "url": "https://github.com/owner/repo/pull/7" }]);
    fs::write(setup.dir.join("fake/prs"), pull.to_string()).unwrap();
    setup.hold("hold-submit");
    setup.start();
    adopt(&setup, &["my-prs", "7"]);
    all_tasks_until(&setup, |rows| rows.len() == 1 && rows[0][4] == "held");
    let comment = on_alice_pull(
        "github.pull_request.comment",
        json!({
            "actor": "alice", "body": "Why this name?", "github_id": 701, "open": true,
            "url": "https://github.com/owner/repo/pull/7#issuecomment-701"
        }),
    );
    setup.publish(&comment);
    setup.publish(&my_prs_requested(&comment));

    // The first run pushes to the pull request's branch, and its result names that head.
    setup.written("fake/pending");
    let commit = setup.commit(1, "flag.txt");
    setup.made(&["feature"]);
    fs::write(setup.dir.join("fake/pr-head-7"), &commit).unwrap();
    let mut passed = passed_at(&commit);
    passed["arguments"]["feedback"] =
        json!({ "https://github.com/owner/repo/pull/7#issuecomment-701": "nothing-to-do" });
    setup.calls(&[passed]);
    let mut green = on_alice_pull(
        "github.check_run.completed",
        json!({ "name": "test", "conclusion": "success", "github_id": 900, "pending": 0, "failing": 0 }),
    );
    green.data["head_sha"] = json!(commit);
    super::red_ci::publish_routed(&setup, &[green]);
    setup.release("hold-submit");

    let deadline = Instant::now() + Duration::from_secs(60);
    let task = loop {
        let task = task_json(&setup, "1");
        if task["own_pull_request"]["number"] == 7 {
            break task;
        }
        assert!(Instant::now() < deadline, "{task}");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(task["pull_request"]["number"], 7, "{task}");
    let mut merged = on_alice_pull(
        "github.pull_request.closed",
        json!({ "merged": true, "github_id": 400 }),
    );
    merged.data["head_sha"] = json!(commit);
    setup.publish(&merged);
    all_tasks_until(&setup, |rows| rows[0][4] == "done");
}
