//! Keep busy leaves alone an issue a person is still working on: an item settles after its issue
//! changed, and a picked task ends as a duplicate when someone else took its issue
//! (docs/daemon/runs.md#keep-busy).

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
/// and the URLs linked to it.
fn claims(setup: &Setup, state: &str, moved: serde_json::Value, links: &[&str]) {
    let answer = json!({ "data": {
        "viewer": { "id": "factory" },
        "issue": {
            "createdAt": "2026-01-01T00:00:00Z",
            "creator": { "id": "person" },
            "state": { "name": "In Progress", "type": state },
            "history": { "nodes": [moved] },
            "attachments": { "nodes": links.iter().map(|url| json!({ "url": url })).collect::<Vec<_>>() },
        },
    } });
    fs::write(setup.dir.join("fake/linear"), answer.to_string()).unwrap();
}

fn moved_by(actor: &str, at: &str) -> serde_json::Value {
    json!({ "createdAt": at, "actor": { "id": actor }, "toState": { "type": "started" } })
}

#[test]
fn an_issue_changed_within_the_settle_waits_and_is_picked_after_it() {
    let mut setup = Setup::pooled("pool-settles");
    fs::write(
        setup.dir.join("factory/keep-busy.toml"),
        format!("{KEEP_BUSY}settle = \"15s\"\n"),
    )
    .unwrap();
    setup.calls(&[result("passed")]);
    let now = herdr_bus::Timestamp::now().to_string();
    let old = "2026-01-01T00:00:00.000Z";
    setup.enter_with(
        "ENG-5",
        json!({ "labels": ["zone:yellow"], "created": old, "updated": now }),
        json!({}),
    );
    setup.start();

    let items = setup.until_items(|items| items.len() == 1 && items[0].1 != "-");

    assert!(
        items[0]
            .1
            .starts_with("its issue changed within the pool's settle: it waits until "),
        "{items:?}"
    );
    assert!(setup.picked().is_empty());
    setup.until_keys(|keys| keys == ["linear:ENG-5"]);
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
