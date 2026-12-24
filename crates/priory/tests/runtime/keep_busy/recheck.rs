//! The daemon reads a task's Linear issue again before it starts: a picked task ends as a
//! duplicate when someone else took its issue (docs/daemon/runs.md#keep-busy), and a tracker
//! trigger's task settles when its issue is already closed (docs/intake/linear.md#closed-issues).

use super::*;

/// The state and reason of each task, in task order.
fn ends(setup: &Setup) -> Vec<(String, String)> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.prepare("SELECT state, coalesce(reason, '-') FROM tasks ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// The tasks' states and reasons, once the first task ended.
fn until_ended(setup: &Setup) -> Vec<(String, String)> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let ends = ends(setup);
        if ends
            .first()
            .is_some_and(|(state, _)| ["done", "failed", "dropped"].contains(&state.as_str()))
        {
            return ends;
        }
        assert!(Instant::now() < deadline, "{ends:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// When each run started, in run order, once `count` runs started.
fn until_runs(setup: &Setup, count: usize) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let starts = run_starts(setup);
        if starts.len() >= count {
            return starts;
        }
        assert!(Instant::now() < deadline, "{:?}", ends(setup));
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether the daemon read an issue's claims from Linear.
fn read_claims(setup: &Setup) -> bool {
    fs::read_to_string(setup.dir.join("fake/linear.log"))
        .unwrap_or_default()
        .contains("query Claims")
}

/// When each run started, in run order.
fn run_starts(setup: &Setup) -> Vec<String> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.prepare("SELECT started FROM runs ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// Linear's answer to the re-check of an issue: its state, the history entry that moved it there,
/// and the URLs of the open pull requests linked to it.
fn claims(setup: &Setup, state: &str, moved: serde_json::Value, links: &[&str]) {
    let links = links
        .iter()
        .map(|url| json!({ "url": url, "metadata": { "status": "open" } }))
        .collect();
    claims_linking(setup, state, moved, links);
}

/// [`claims`], with each linked attachment given whole, as `{url, metadata}`.
fn claims_linking(
    setup: &Setup,
    state: &str,
    moved: serde_json::Value,
    links: Vec<serde_json::Value>,
) {
    let answer = json!({ "data": {
        "viewer": { "id": "factory" },
        "issue": {
            "createdAt": "2026-01-01T00:00:00Z",
            "creator": { "id": "person" },
            "state": { "name": "In Progress", "type": state },
            "history": { "nodes": [moved] },
            "attachments": { "nodes": links },
        },
    } });
    fs::write(setup.dir.join("fake/linear"), answer.to_string()).unwrap();
}

fn moved_by(actor: &str, at: &str) -> serde_json::Value {
    json!({ "createdAt": at, "actor": { "id": actor }, "toState": { "type": "started" } })
}

#[test]
fn a_picked_task_whose_issue_a_person_started_ends_as_a_duplicate_without_an_ask() {
    let mut setup = Setup::pooled("pool-person-started");
    claims(
        &setup,
        "started",
        moved_by("person", "2026-01-02T00:00:00Z"),
        &[],
    );
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    assert_eq!(
        until_ended(&setup),
        [(
            "dropped".to_owned(),
            "duplicate: a person moved ENG-5 to In Progress".to_owned()
        )]
    );
    assert!(run_starts(&setup).is_empty());
    assert!(setup.rows("asks").is_empty());
}

#[test]
fn a_picked_task_whose_issue_links_a_pull_request_it_did_not_open_ends_as_a_duplicate() {
    let mut setup = Setup::pooled("pool-foreign-pull");
    claims(
        &setup,
        "unstarted",
        json!(null),
        &["https://github.com/acme/app/pull/12"],
    );
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    assert_eq!(
        until_ended(&setup),
        [(
            "dropped".to_owned(),
            "duplicate: pull request github:acme/app#12 is linked to ENG-5".to_owned()
        )]
    );
    assert!(run_starts(&setup).is_empty());
    assert!(setup.rows("asks").is_empty());
}

const OPEN_THEN_REVIEW: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "open-pr", failed = "stop" }

[[steps]]
id = "open-pr"
decides = "code"
action = "open-pr"
effect = "irreversible"
autonomous = "a draft for review, which a person merges"
next = { opened = "check", failed = "stop" }

[[steps]]
id = "check"
decides = "human"
effect = "none"
options = ["go"]
next = { go = "review" }

[[steps]]
id = "review"
decides = "model"
agent = "implementer"
prompt = "Review the change."
effect = "none"
next = { passed = "done", failed = "stop" }
"#;

#[test]
fn the_tasks_own_move_and_own_pull_request_leave_its_next_step_to_start() {
    let mut setup = Setup::pooled("pool-own-claims");
    fs::write(
        setup.dir.join("factory/workflows/implement.toml"),
        OPEN_THEN_REVIEW,
    )
    .unwrap();
    setup.calls(&[passed_with_evidence()]);
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());
    setup.until("asks", |rows| rows.len() == 1);

    // As the agent would, as the person's own login, during its run; and the pull request open-pr
    // opened, which Linear links.
    let started = run_starts(&setup)[0].clone();
    claims(
        &setup,
        "started",
        moved_by("person", &started),
        &["https://github.com/owner/repo/pull/7"],
    );
    let answered = setup.priory(&["answer", "1", "go", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");

    let deadline = Instant::now() + Duration::from_secs(60);
    while run_starts(&setup).len() < 2 {
        assert!(Instant::now() < deadline, "{:?}", ends(&setup));
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(
        fs::read_to_string(setup.dir.join("fake/linear.log"))
            .unwrap()
            .contains("query Claims")
    );
}

const WORK_THEN_REVIEW: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "check", failed = "stop" }

[[steps]]
id = "check"
decides = "human"
effect = "none"
options = ["go"]
next = { go = "review" }

[[steps]]
id = "review"
decides = "model"
agent = "implementer"
prompt = "Review the change."
effect = "none"
next = { passed = "done", failed = "stop" }
"#;

#[test]
fn an_open_pull_request_from_the_tasks_own_branch_leaves_its_next_step_to_start() {
    let mut setup = Setup::pooled("pool-own-branch");
    fs::write(
        setup.dir.join("factory/workflows/implement.toml"),
        WORK_THEN_REVIEW,
    )
    .unwrap();
    setup.calls(&[passed_with_evidence()]);
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());
    setup.until("asks", |rows| rows.len() == 1);

    // The agent opened its own pull request in its run: Linear links it from the branch at once,
    // and its GitHub event has not arrived.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let branch: String = db
        .query_row("SELECT branch FROM tasks WHERE id = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    let pulls: i64 = db
        .query_row("SELECT count(*) FROM pull_requests", [], |row| row.get(0))
        .unwrap();
    assert_eq!(pulls, 0);
    claims_linking(
        &setup,
        "unstarted",
        json!(null),
        vec![json!({
            "url": "https://github.com/acme/app/pull/12",
            "metadata": { "status": "open", "branch": branch },
        })],
    );
    let answered = setup.priory(&["answer", "1", "go", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");

    until_runs(&setup, 2);
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(read_claims(&setup));
}

#[test]
fn a_persons_own_request_with_a_pool_label_is_not_read_again() {
    let mut setup = Setup::pooled("pool-hand-label");
    claims(
        &setup,
        "started",
        moved_by("person", "2026-01-02T00:00:00Z"),
        &["https://github.com/acme/app/pull/12"],
    );
    let requested = setup.priory(&[
        "request",
        setup.dir.join("factory").to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        "linear:ENG-5",
        "--label",
        "pool=backlog",
        "--repo",
        "owner/repo",
        "Implement ENG-5.",
    ]);
    assert!(requested.status.success(), "{requested:?}");
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    until_runs(&setup, 1);
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(!read_claims(&setup));
}

#[test]
fn a_closed_or_merged_pull_request_linked_to_the_issue_leaves_the_step_to_start() {
    let mut setup = Setup::pooled("pool-closed-pull");
    claims_linking(
        &setup,
        "unstarted",
        json!(null),
        vec![
            json!({ "url": "https://github.com/acme/app/pull/12", "metadata": { "status": "closed" } }),
            json!({ "url": "https://github.com/acme/app/pull/13", "metadata": { "status": "merged" } }),
        ],
    );
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    until_runs(&setup, 1);
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(read_claims(&setup));
}

#[test]
fn a_move_to_in_review_after_the_task_opened_its_pull_request_leaves_its_next_step_to_start() {
    let mut setup = Setup::pooled("pool-in-review");
    fs::write(
        setup.dir.join("factory/workflows/implement.toml"),
        OPEN_THEN_REVIEW,
    )
    .unwrap();
    setup.calls(&[passed_with_evidence()]);
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());
    setup.until("asks", |rows| rows.len() == 1);

    // A person reviews the pull request and moves the issue, long after any run of the task.
    claims(
        &setup,
        "started",
        moved_by("person", "2099-01-01T00:00:00Z"),
        &["https://github.com/owner/repo/pull/7"],
    );
    let answered = setup.priory(&["answer", "1", "go", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");

    until_runs(&setup, 2);
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(read_claims(&setup));
}

#[test]
fn a_failed_read_leaves_the_step_to_start() {
    let mut setup = Setup::pooled("pool-failed-read");
    fs::write(
        setup.dir.join("fake/linear"),
        json!({ "errors": [{ "message": "rate limited" }] }).to_string(),
    )
    .unwrap();
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    until_runs(&setup, 1);
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(read_claims(&setup));
}

#[test]
fn without_a_linear_key_the_step_starts_unread() {
    let mut setup = Setup::pooled("pool-no-key");
    claims(
        &setup,
        "started",
        moved_by("person", "2026-01-02T00:00:00Z"),
        &[],
    );
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("LINEAR_API_KEY", "")],
    );

    until_runs(&setup, 1);
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(!read_claims(&setup));
}

/// A picked task of ENG-5 waiting on its human step after its first run, and its branch.
fn waiting_after_its_run(name: &str) -> (Setup, String) {
    let mut setup = Setup::pooled(name);
    fs::write(
        setup.dir.join("factory/workflows/implement.toml"),
        WORK_THEN_REVIEW,
    )
    .unwrap();
    setup.calls(&[passed_with_evidence()]);
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());
    setup.until("asks", |rows| rows.len() == 1);
    let branch = task_db(&setup)
        .query_row("SELECT branch FROM tasks WHERE id = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    (setup, branch)
}

fn task_db(setup: &Setup) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db
}

/// Links pull request #12, open from `head`, to ENG-5 and answers the task's ask.
fn link_and_answer(setup: &Setup, head: &str) {
    claims_linking(
        setup,
        "unstarted",
        json!(null),
        vec![json!({
            "url": "https://github.com/acme/app/pull/12",
            "metadata": { "status": "open", "branch": head },
        })],
    );
    let answered = setup.priory(&["answer", "1", "go", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
}

#[test]
fn a_persons_pull_request_the_task_waited_on_still_ends_the_task() {
    let mut setup = Setup::pooled("pool-waited-pull");
    fs::write(
        setup.dir.join("factory/workflows/implement.toml"),
        WORK_THEN_REVIEW,
    )
    .unwrap();
    let review = json!({ "type": "review", "repo": "acme/app", "pull_request": 12 });
    setup.calls(&[wait(review), passed_with_evidence()]);
    setup.enter("ENG-5", &["zone:yellow"], json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());
    setup.until("waits", |rows| rows.len() == 1);
    // A review read before the first turn ends reaches that live run, which would start no second.
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    // A person reviews their own competing pull request, which wakes the agent's wait.
    let reviewed = json!({ "repo": "acme/app", "pull_request": 12, "head_branch": "someone-else",
        "base_branch": "main", "state": "approved" });
    setup.publish(
        &Message::new("github.pull_request_review.submitted", reviewed).subject("acme/app#12"),
    );
    setup.until("asks", |rows| rows.len() == 1);
    let owned: i64 = task_db(&setup)
        .query_row(
            "SELECT count(*) FROM owns WHERE task = 1 AND resource = 'github:acme/app#12'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(owned, 1);
    link_and_answer(&setup, "someone-else");

    assert_eq!(
        until_ended(&setup),
        [(
            "dropped".to_owned(),
            "duplicate: pull request github:acme/app#12 is linked to ENG-5".to_owned()
        )]
    );
    assert_eq!(run_starts(&setup).len(), 2);
}

#[test]
fn a_pull_request_based_on_the_tasks_branch_leaves_its_next_step_to_start() {
    let (setup, branch) = waiting_after_its_run("pool-stacked-pull");
    fs::write(setup.dir.join("fake/pr-base"), format!("{branch}\n")).unwrap();
    link_and_answer(&setup, "eng-5-bridge");

    until_runs(&setup, 2);
    assert_eq!(ends(&setup)[0].0, "running");
    let calls = fs::read_to_string(setup.dir.join("fake/gh.log")).unwrap();
    assert!(calls.contains("baseRefName"), "{calls}");
}

#[test]
fn a_pull_request_from_an_unrelated_branch_on_an_unrelated_base_ends_the_task() {
    let (setup, _) = waiting_after_its_run("pool-unrelated-pull");
    fs::write(setup.dir.join("fake/pr-base"), "main\n").unwrap();
    link_and_answer(&setup, "someone-else");

    assert_eq!(
        until_ended(&setup),
        [(
            "dropped".to_owned(),
            "duplicate: pull request github:acme/app#12 is linked to ENG-5".to_owned()
        )]
    );
    assert_eq!(run_starts(&setup).len(), 1);
}

#[test]
fn a_failed_read_of_a_linked_pull_requests_base_ends_the_task() {
    let (setup, _) = waiting_after_its_run("pool-base-fails");
    fs::write(setup.dir.join("fake/pr-view-fail"), "").unwrap();
    link_and_answer(&setup, "someone-else");

    assert_eq!(
        until_ended(&setup),
        [(
            "dropped".to_owned(),
            "duplicate: pull request github:acme/app#12 is linked to ENG-5".to_owned()
        )]
    );
    let calls = fs::read_to_string(setup.dir.join("fake/gh.log")).unwrap();
    assert!(calls.contains("baseRefName"), "{calls}");
    assert_eq!(run_starts(&setup).len(), 1);
}

#[test]
fn a_read_of_a_linked_pull_requests_base_that_hangs_ends_the_task() {
    let (setup, _) = waiting_after_its_run("pool-base-hangs");
    fs::write(setup.dir.join("fake/pr-view-hang"), "").unwrap();
    link_and_answer(&setup, "someone-else");

    assert_eq!(
        until_ended(&setup),
        [(
            "dropped".to_owned(),
            "duplicate: pull request github:acme/app#12 is linked to ENG-5".to_owned()
        )]
    );
    let calls = fs::read_to_string(setup.dir.join("fake/gh.log")).unwrap();
    assert!(calls.contains("baseRefName"), "{calls}");
    assert_eq!(run_starts(&setup).len(), 1);
}

#[test]
fn a_base_from_the_pull_requests_github_event_leaves_its_next_step_to_start() {
    let (setup, branch) = waiting_after_its_run("pool-inbox-base");
    let opened = json!({ "repo": "Acme/App", "pull_request": 12, "head_branch": "eng-5-bridge",
        "base_branch": branch, "open": true });
    setup.publish(&Message::new("github.pull_request.opened", opened).subject("Acme/App#12"));
    setup.until("inbox", |rows| {
        rows.iter()
            .any(|row| row.iter().any(|cell| cell == "github.pull_request.opened"))
    });
    link_and_answer(&setup, "eng-5-bridge");

    until_runs(&setup, 2);
    assert_eq!(ends(&setup)[0].0, "running");
    let calls = fs::read_to_string(setup.dir.join("fake/gh.log")).unwrap_or_default();
    assert!(!calls.contains("baseRefName"), "{calls}");
}

/// Tracker triggers that start a task when an issue is created, with a label, or with
/// `closed_issues = "run"`, when an issue enters a view, and on a state change.
const START_TRIGGERS: [(&str, &str); 5] = [
    (
        "factory/triggers/created.toml",
        "source = \"linear\"\non = \"issue.created\"\nrepo = \"owner/repo\"\nworkflow = \"implement\"\n",
    ),
    (
        "factory/triggers/labeled.toml",
        "source = \"linear\"\non = \"issue.created\"\nfilter = { label = \"agent\" }\nrepo = \"owner/repo\"\nworkflow = \"implement\"\n",
    ),
    (
        "factory/triggers/reviewed.toml",
        "source = \"linear\"\non = \"issue.created\"\nclosed_issues = \"run\"\nrepo = \"owner/repo\"\nworkflow = \"implement\"\n",
    ),
    (
        "factory/triggers/watch.toml",
        "source = \"linear.view\"\nview = \"6b3c2f9a1d4e\"\non = \"issue.entered\"\nrepo = \"owner/repo\"\nworkflow = \"implement\"\nkey = \"issue.identifier\"\n",
    ),
    (
        "factory/triggers/moved.toml",
        "source = \"linear\"\non = \"issue.state_changed\"\nrepo = \"owner/repo\"\nworkflow = \"implement\"\n",
    ),
];

/// A factory with [`START_TRIGGERS`], whose Linear issue ENG-5 is in state `name` of type `kind`,
/// with the attachments `links`.
fn tracked(test: &str, name: &str, kind: &str, links: Vec<serde_json::Value>) -> Setup {
    let setup = Setup::new(test);
    for (path, content) in START_TRIGGERS {
        fs::write(setup.dir.join(path), content).unwrap();
    }
    claims_linking(&setup, kind, json!(null), links);
    let path = setup.dir.join("fake/linear");
    let mut answer: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    answer["data"]["issue"]["state"]["name"] = json!(name);
    fs::write(path, answer.to_string()).unwrap();
    setup
}

/// Publishes Linear event `kind` about ENG-5 with `fields`, and the request `trigger` makes of it.
fn triggered(setup: &Setup, trigger: &str, kind: &str, fields: serde_json::Value) {
    let source = linear_event(kind, "ENG-5", fields);
    let request = Message::new(
        "factory.task.requested",
        json!({
            "workflow": "implement",
            "key": "linear:ENG-5",
            "band": null,
            "lane": null,
            "trigger": trigger,
            "source": source.id.to_string(),
            "subjects": ["linear:ENG-5"],
        }),
    )
    .subject("linear:ENG-5");
    setup.publish(&source);
    setup.publish(&request);
}

#[test]
fn a_created_or_labeled_issue_that_is_already_done_settles_with_no_run() {
    for (trigger, labels) in [("created", json!([])), ("labeled", json!(["agent"]))] {
        let mut setup = tracked(&format!("tracked-{trigger}"), "Done", "completed", vec![]);
        triggered(
            &setup,
            trigger,
            "linear.issue.created",
            json!({ "labels": labels }),
        );
        setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

        assert_eq!(
            until_ended(&setup),
            [(
                "done".to_owned(),
                "settled: its issue ENG-5 is already Done".to_owned()
            )],
            "{trigger}"
        );
        assert!(run_starts(&setup).is_empty(), "{trigger}");
        assert!(read_claims(&setup), "{trigger}");
    }
}

#[test]
fn a_start_trigger_on_an_open_issue_runs() {
    let mut setup = tracked("tracked-open", "Todo", "unstarted", vec![]);
    triggered(&setup, "created", "linear.issue.created", json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    until_runs(&setup, 1);
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(read_claims(&setup));
}

#[test]
fn a_trigger_that_admits_closed_issues_runs_on_a_done_issue() {
    for (trigger, kind, fields) in [
        (
            "watch",
            "linear.issue.entered",
            json!({ "view": "Done this week" }),
        ),
        ("reviewed", "linear.issue.created", json!({})),
    ] {
        let mut setup = tracked(
            &format!("tracked-admits-{trigger}"),
            "Done",
            "completed",
            vec![],
        );
        triggered(&setup, trigger, kind, fields);
        setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

        until_runs(&setup, 1);
        assert_eq!(ends(&setup)[0].0, "running", "{trigger}");
    }
}

#[test]
fn a_task_past_a_run_action_runs_on_when_its_issue_then_closes() {
    let mut setup = tracked("tracked-past-action", "Todo", "unstarted", vec![]);
    let open = setup.dir.join("fake/linear");
    let done = setup.dir.join("fake/linear-done");
    let answer = fs::read_to_string(&open).unwrap();
    let mut closed: serde_json::Value = serde_json::from_str(&answer).unwrap();
    closed["data"]["issue"]["state"] = json!({ "name": "Done", "type": "completed" });
    fs::write(&done, closed.to_string()).unwrap();
    let workflow = format!(
        "start = \"prepare\"\n\n[[steps]]\nid = \"prepare\"\ndecides = \"code\"\naction = \"run\"\nrun = \"cp {} {} && echo ok\"\neffect = \"reversible\"\nnext = {{ ok = \"implement\", failed = \"stop\" }}\n{}",
        done.display(),
        open.display(),
        WORKFLOW.replace("start = \"implement\"\n", ""),
    );
    fs::write(setup.dir.join("factory/workflows/implement.toml"), workflow).unwrap();
    triggered(&setup, "created", "linear.issue.created", json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    until_runs(&setup, 1);
    assert_eq!(ends(&setup)[0].0, "running");
    assert_eq!(fs::read_to_string(&open).unwrap(), closed.to_string());
}

#[test]
fn a_failed_linear_read_lets_the_first_step_start() {
    let mut setup = tracked("tracked-failed-read", "Done", "completed", vec![]);
    fs::write(
        setup.dir.join("fake/linear"),
        json!({ "errors": [{ "message": "rate limited" }] }).to_string(),
    )
    .unwrap();
    triggered(&setup, "created", "linear.issue.created", json!({}));
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    until_runs(&setup, 1);
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(read_claims(&setup));
}

#[test]
fn a_reopened_issue_with_a_merged_pull_request_linked_runs() {
    let merged = json!({
        "url": "https://github.com/owner/repo/pull/12",
        "metadata": { "status": "merged", "mergedAt": "2026-01-02T00:00:00Z" },
    });
    let mut setup = tracked("tracked-reopened", "Todo", "unstarted", vec![merged]);
    triggered(
        &setup,
        "moved",
        "linear.issue.state_changed",
        json!({ "from": "Done", "to": "Todo", "to_type": "unstarted" }),
    );
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    until_runs(&setup, 1);
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(read_claims(&setup));
}

#[test]
fn a_close_triggers_task_on_its_completed_issue_runs_unread() {
    let mut setup = tracked("tracked-close", "Done", "completed", vec![]);
    triggered(
        &setup,
        "moved",
        "linear.issue.state_changed",
        json!({ "from": "In Progress", "to": "Done", "to_type": "completed" }),
    );
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    until_runs(&setup, 1);
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(!read_claims(&setup));
}

#[test]
fn a_cli_request_about_a_completed_issue_runs_unread() {
    let mut setup = tracked("tracked-cli", "Done", "completed", vec![]);
    let requested = setup.priory(&[
        "request",
        setup.dir.join("factory").to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        "linear:ENG-5",
        "--repo",
        "owner/repo",
        "Implement ENG-5.",
    ]);
    assert!(requested.status.success(), "{requested:?}");
    setup.start_with(Path::new(env!("CARGO_BIN_EXE_priory")), &linear_key());

    until_runs(&setup, 1);
    assert_eq!(ends(&setup)[0].0, "running");
    assert!(!read_claims(&setup));
}
