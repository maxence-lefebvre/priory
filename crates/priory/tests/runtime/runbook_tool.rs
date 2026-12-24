//! The agents' `runbook` tool: a run opens a standalone runbook for its task, and closes only a
//! runbook its own task opened (docs/reference/tools.md#runbook).

use super::*;
use serde_json::Value;

/// Runner `a` with one task, `cli:review`, that ana requested, in a turn that stays live. Returns
/// the setup and the run's harness session.
fn asked_by_ana(name: &str) -> (Setup, String) {
    let mut setup = runner(name, "a", None);
    setup.calls(&[Value::Null]);
    let source = Message::new(
        "priory.task.requested.cli",
        json!({ "text": "Review the invoice API", "person": "ana", "time": "2026-11-21T09:00:00Z", "repo": "owner/repo" }),
    )
    .subject("cli:review");
    let task = Message::new(
        "factory.task.requested",
        json!({
            "workflow": "implement", "key": "cli:review", "band": null, "lane": null,
            "trigger": "cli", "source": source.id.to_string(), "repo": "owner/repo"
        }),
    )
    .subject("cli:review");
    setup.publish(&source);
    setup.publish(&task);
    setup.start();
    let runs = setup.until("runs", |rows| rows.len() == 1);
    (setup, runs[0][4].clone())
}

/// Polls `priory runbook show KEY --json` until `done` holds for it.
#[track_caller]
fn shown(setup: &Setup, key: &str, done: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let read = setup.priory(&["runbook", "show", key, "--json"]);
        if let Ok(shown) = serde_json::from_slice::<Value>(&read.stdout)
            && read.status.success()
            && done(&shown)
        {
            return shown;
        }
        assert!(
            Instant::now() < deadline,
            "timed out on {key}: {read:?}\ndaemon: {}",
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn runbook(arguments: Value) -> Value {
    tool_call("runbook", arguments)
}

#[test]
fn a_run_opens_a_runbook_from_lines_for_its_task_and_closes_only_one_its_task_opened() {
    let (setup, session) = asked_by_ana("runbook-tool-own");
    let factory = setup.dir.join("factory");
    let factory = factory.to_str().unwrap();
    let person = setup.priory(&[
        "runbook", "new", factory, "--title", "Backfill", "--by", "bo",
    ]);
    assert!(person.status.success(), "{person:?}");

    let replies = setup.mcp(
        &session,
        &[
            runbook(json!({
                "title": "Review the invoice API",
                "repo": "acme/shop",
                "lines": ["#304 Split totals\n$ make backfill", "Tell the team"],
            })),
            runbook(json!({ "title": "Second pass", "issue": "github:acme/shop#90" })),
        ],
    );

    assert_eq!(
        reply(&replies[0]),
        (
            "opened runbook:review-the-invoice-api: every runner applies it as it reads the log. It does not end your turn.".to_owned(),
            false
        )
    );
    assert!(!reply(&replies[1]).1, "{:?}", reply(&replies[1]));
    let opened = shown(&setup, "runbook:review-the-invoice-api", |shown| {
        shown["total"] == 3
    });
    assert_eq!(
        (&opened["runbook"]["by"], &opened["runbook"]["task"]),
        (&json!("ana"), &json!("cli:review"))
    );
    assert_eq!(
        opened["runbook"]["talk"],
        json!({ "id": 1, "active": true })
    );
    let steps: Vec<_> = opened["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            (
                step["title"].clone(),
                step["pull_request"].clone(),
                step["command"].clone(),
            )
        })
        .collect();
    assert_eq!(
        steps,
        [
            (
                json!("Split totals"),
                json!("github:acme/shop#304"),
                json!(null)
            ),
            (json!("make backfill"), json!(null), json!("make backfill")),
            (json!("Tell the team"), json!(null), json!(null)),
        ]
    );
    shown(&setup, "runbook:backfill", |shown| {
        shown["runbook"]["talk"].is_null()
    });
    shown(&setup, "runbook:second-pass", |_| true);

    let replies = setup.mcp(
        &session,
        &[
            runbook(json!({ "key": "backfill", "close": true })),
            runbook(json!({ "key": "backfill", "title": "Mine now" })),
            runbook(json!({ "key": "batch:1", "close": true })),
            runbook(
                json!({ "key": "review-the-invoice-api", "close": true, "reason": "All reviewed" }),
            ),
        ],
    );

    assert_eq!(
        reply(&replies[0]),
        (
            "runbook:backfill was opened by bo, not this task: a person closes or reopens it"
                .to_owned(),
            true
        )
    );
    assert_eq!(reply(&replies[1]), reply(&replies[0]));
    assert_eq!(
        reply(&replies[2]),
        (
            "batch:1 is no standalone runbook: an agent writes only to a runbook its own task opened".to_owned(),
            true
        )
    );
    assert_eq!(
        reply(&replies[3]),
        (
            "runbook:review-the-invoice-api closed: every runner applies it as it reads the log. It does not end your turn.".to_owned(),
            false
        )
    );
    let closed = shown(&setup, "runbook:review-the-invoice-api", |shown| {
        !shown["runbook"]["closed"].is_null()
    });
    assert_eq!(
        (
            &closed["runbook"]["closed_by"],
            &closed["runbook"]["reason"]
        ),
        (&json!("ana"), &json!("All reviewed"))
    );
    assert!(shown(&setup, "runbook:backfill", |_| true)["runbook"]["closed"].is_null());

    // A person closes a runbook an agent opened.
    let by_person = setup.priory(&[
        "runbook",
        "close",
        factory,
        "runbook:second-pass",
        "--by",
        "bo",
    ]);
    assert!(by_person.status.success(), "{by_person:?}");
    shown(&setup, "runbook:second-pass", |shown| {
        shown["runbook"]["closed_by"] == "bo"
    });
}

#[test]
fn the_tool_refuses_what_post_api_runbooks_refuses() {
    let (setup, session) = asked_by_ana("runbook-tool-limits");
    let replies = setup.mcp(
        &session,
        &[runbook(
            json!({ "title": "Review", "key": "review", "lines": ["one"] }),
        )],
    );
    assert!(!reply(&replies[0]).1, "{:?}", reply(&replies[0]));
    shown(&setup, "runbook:review", |shown| shown["total"] == 1);
    let many: Vec<String> = (1..=501).map(|n| format!("Step {n}")).collect();

    let replies = setup.mcp(
        &session,
        &[
            runbook(json!({ "title": "Review", "color": "red" })),
            runbook(json!({ "title": "x".repeat(201) })),
            runbook(json!({ "title": "Review", "key": "Bad_Slug" })),
            runbook(json!({ "title": "Review", "lines": many })),
            runbook(
                json!({ "title": "Review", "lines": ["acme/shop#304", "acme/shop#304 again"] }),
            ),
            runbook(json!({ "title": "Review", "key": "review", "lines": ["two"] })),
            runbook(json!({ "key": "review", "close": false })),
        ],
    );

    let said: Vec<(String, bool)> = replies.iter().map(reply).collect();
    assert!(said.iter().all(|(_, error)| *error), "{said:?}");
    assert!(said[0].0.starts_with("unknown field `color`"), "{said:?}");
    assert_eq!(said[1].0, "title must be text of at most 200 bytes");
    assert_eq!(
        said[2].0,
        "runbook:Bad_Slug is no runbook key: a slug of lowercase letters, digits and hyphens that starts with a letter, at most 64 bytes"
    );
    assert_eq!(
        said[3].0,
        "The list has 501 steps, and a runbook holds at most 500."
    );
    assert_eq!(said[4].0, "Line 2 names acme/shop#304 again, after line 1.");
    assert_eq!(
        said[5].0,
        "runbook:review exists, and a reopen keeps its steps: `priory runbook add` adds one"
    );
    assert_eq!(
        said[6].0,
        "close takes true: leave it out to open a runbook"
    );
    assert_eq!(
        shown(&setup, "runbook:review", |_| true)["total"],
        1,
        "nothing refused reached the runbook"
    );
}
