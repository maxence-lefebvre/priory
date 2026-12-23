use super::*;

/// A going batch whose second entry stacks on the first, which has an approved pull request with
/// green checks.
const STACK: &str = r#"
INSERT INTO batches (id, key, task, title, repo, issues, entries_workflow, state, plan, plan_revision, went, went_by)
VALUES (1, 'batch:1', 3, 'Daily quotas', 'owner/repo', '["docs-1","docs-2"]', 'implement', 'going',
  '{"title":"Daily quotas","entries":[
    {"id":"e1","issue":"docs-1","title":"Add the quota model","brief":"b","after":[]},
    {"id":"e2","issue":"docs-2","title":"Enforce the quota","brief":"b","after":[{"entry":"e1","moment":"waiting"}]}]}',
  1, '2026-11-17T10:00:00Z', 'cli');
UPDATE tasks SET batch = 1, batch_entry = 'e1', state = 'asleep' WHERE id = 1;
UPDATE tasks SET batch = 1, batch_entry = 'e2', state = 'queued' WHERE id = 2;
INSERT INTO pull_requests (task, resource, branch, base, state) VALUES (1, 'github:owner/repo#7', 'docs-1', 'main', 'open');
INSERT INTO inbox (id, time, type, subject, data, links, outcome) VALUES
  ('p1', '2026-11-17T10:10:00Z', 'github.pull_request.opened', 'owner/repo#7',
   '{"repo":"owner/repo","pull_request":7,"head_sha":"abc1","head_branch":"docs-1","base_branch":"main","title":"Add the quota model"}', '[]', 'routed'),
  ('p2', '2026-11-17T10:20:00Z', 'github.check_run.completed', 'owner/repo#7',
   '{"repo":"owner/repo","pull_request":7,"head_sha":"abc1","name":"test","conclusion":"success"}', '[]', 'routed'),
  ('p3', '2026-11-17T10:30:00Z', 'github.pull_request_review.submitted', 'owner/repo#7',
   '{"repo":"owner/repo","pull_request":7,"state":"approved"}', '[]', 'routed');
UPDATE revision SET value = value + 1;
"#;

#[test]
fn the_runbooks_endpoint_lists_each_going_batch_with_its_stack_and_pull_request_states() {
    let mut setup = Setup::new("runbooks", SERVE);
    setup.seed();
    let factory = setup.factory();
    succeeded(&setup.priory(&[
        "request",
        &factory,
        "--repo",
        "owner/repo",
        "--workflow",
        "implement",
        "--key",
        "plan-1",
        "Plan the quotas",
    ]));
    succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    let address = setup.start(&["serve", &setup.factory()]);

    let before = api(&address, "/api/runbooks");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(STACK).unwrap();
    let mut after = api(&address, "/api/runbooks");

    assert_eq!(before["runbooks"], json!([]));
    assert!(before["revision"].is_i64(), "{before}");
    let runbook = &mut after["runbooks"][0];
    assert!(runbook["updated"].is_string(), "{runbook}");
    runbook.as_object_mut().unwrap().remove("updated");
    assert_eq!(
        after["runbooks"],
        json!([{
            "batch": {
                "id": 1, "key": "batch:1", "title": "Daily quotas", "repo": "owner/repo",
                "lane": null, "went": "2026-11-17T10:00:00Z",
            },
            "done": 0,
            "total": 1,
            "notes": [],
            "steps": [{
                "position": 1,
                "id": "e1",
                "gates": [],
                "kind": "stack",
                "title": "Add the quota model",
                "status": "ready to merge",
                "entries": [
                    { "entry": "e1", "issue": "docs-1", "title": "Add the quota model", "task": 1, "key": "cli:docs-1", "stage": "started" },
                    { "entry": "e2", "issue": "docs-2", "title": "Enforce the quota", "task": 2, "key": "cli:docs-2", "stage": "queued" },
                ],
                "pull_requests": [{
                    "entry": "e1",
                    "pull_request": "github:owner/repo#7",
                    "number": 7,
                    "url": "https://github.com/owner/repo/pull/7",
                    "title": "Add the quota model",
                    "state": "open",
                    "review": "approved",
                    "checks": [{ "name": "test", "conclusion": "success", "at": "2026-11-17T10:20:00Z" }],
                }],
            }],
        }])
    );
}

#[test]
fn a_runbook_lists_the_operational_step_and_gate_a_person_wrote_among_its_stacks() {
    let mut setup = Setup::new("runbooks-steps", SERVE);
    setup.seed();
    let factory = setup.factory();
    succeeded(&setup.priory(&[
        "request",
        &factory,
        "--repo",
        "owner/repo",
        "--workflow",
        "implement",
        "--key",
        "plan-1",
        "Plan the quotas",
    ]));
    succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(STACK).unwrap();
    let runbook = |args: &[&str]| {
        let mut all = vec!["runbook", args[0], &factory, "batch:1"];
        all.extend_from_slice(&args[1..]);
        all.extend(["--by", "ana"]);
        succeeded(&setup.priory(&all));
        succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    };

    runbook(&[
        "add",
        "--title",
        "Migrate the quotas",
        "--kind",
        "migration",
        "--env",
        "prod",
        "--command",
        "priory-migrate up",
        "--top",
    ]);
    let shown = setup.priory(&["runbook", "show", "batch:1", "--json"]);
    succeeded(&shown);
    let shown: serde_json::Value = serde_json::from_slice(&shown.stdout).unwrap();
    let id = shown["steps"][0]["id"].as_str().unwrap().to_owned();
    runbook(&["gate", "e1", "--after", &id, "--merge"]);
    runbook(&["done", &id]);
    let address = setup.start(&["serve", &setup.factory()]);
    let read = api(&address, "/api/runbooks");

    let runbook = &read["runbooks"][0];
    assert_eq!(
        (&runbook["done"], &runbook["total"]),
        (&json!(1), &json!(2))
    );
    let steps = runbook["steps"].as_array().unwrap();
    assert_eq!(
        (&steps[1]["id"], &steps[1]["position"], &steps[1]["gates"]),
        (
            &json!("e1"),
            &json!(2),
            &json!([{ "after": id, "after_position": 1, "moment": "merge", "met": true }])
        )
    );
    let mut first = steps[0].clone();
    assert!(first["done_at"].is_string(), "{first}");
    first.as_object_mut().unwrap().remove("done_at");
    assert_eq!(
        first,
        json!({
            "position": 1,
            "id": id,
            "kind": "operational",
            "operation": "migration",
            "title": "Migrate the quotas",
            "status": "done",
            "environment": "prod",
            "command": "priory-migrate up",
            "by": "ana",
            "done_by": "ana",
            "version": null,
            "entries": [],
            "pull_requests": [],
            "gates": [],
        })
    );
}

/// Going batch 2: a merged entry, a dropped one whose pull request closed unmerged, and a queued
/// one with no pull request. Batch 3 went, but its only entry dropped, so it ended.
const ENDED: &str = r#"
CREATE TEMP TABLE copied AS SELECT * FROM tasks WHERE id = 1;
UPDATE copied SET id = 10, key = 'cli:plan-2', batch = NULL, batch_entry = NULL, state = 'asleep';
INSERT INTO tasks SELECT * FROM copied;
UPDATE copied SET id = 11, key = 'cli:docs-11', batch = 2, batch_entry = 'e1', state = 'done';
INSERT INTO tasks SELECT * FROM copied;
UPDATE copied SET id = 12, key = 'cli:docs-12', batch = 2, batch_entry = 'e2', state = 'dropped';
INSERT INTO tasks SELECT * FROM copied;
UPDATE copied SET id = 13, key = 'cli:docs-13', batch = 2, batch_entry = 'e3', state = 'queued';
INSERT INTO tasks SELECT * FROM copied;
UPDATE copied SET id = 14, key = 'cli:plan-3', batch = NULL, batch_entry = NULL, state = 'done';
INSERT INTO tasks SELECT * FROM copied;
UPDATE copied SET id = 15, key = 'cli:docs-15', batch = 3, batch_entry = 'e1', state = 'dropped';
INSERT INTO tasks SELECT * FROM copied;
INSERT INTO batches (id, key, task, title, repo, issues, entries_workflow, state, plan, plan_revision, went, went_by)
VALUES
  (2, 'batch:2', 10, 'Cleanup', 'owner/repo', '["docs-11","docs-12","docs-13"]', 'implement', 'going',
  '{"title":"Cleanup","entries":[
    {"id":"e1","issue":"docs-11","title":"Merged","brief":"b","after":[]},
    {"id":"e2","issue":"docs-12","title":"Dropped","brief":"b","after":[]},
    {"id":"e3","issue":"docs-13","title":"Queued","brief":"b","after":[]}]}',
  1, '2026-11-17T10:00:00Z', 'cli'),
  (3, 'batch:3', 14, 'Ended', 'owner/repo', '["docs-15"]', 'implement', 'going',
  '{"title":"Ended","entries":[{"id":"e1","issue":"docs-15","title":"Gone","brief":"b","after":[]}]}',
  1, '2026-11-17T10:00:00Z', 'cli');
INSERT INTO pull_requests (task, resource, branch, base, state) VALUES
  (11, 'github:owner/repo#8', 'docs-11', 'main', 'merged'),
  (12, 'github:owner/repo#9', 'docs-12', 'main', 'closed');
INSERT INTO inbox (id, time, type, subject, data, links, outcome) VALUES
  ('m1', '2026-11-17T11:00:00Z', 'github.pull_request.closed', 'owner/repo#8',
   '{"repo":"owner/repo","pull_request":8,"merged":true,"title":"Merged"}', '[]', 'routed'),
  ('c1', '2026-11-17T11:00:00Z', 'github.pull_request.closed', 'owner/repo#9',
   '{"repo":"owner/repo","pull_request":9,"merged":false,"title":"Dropped"}', '[]', 'routed');
UPDATE revision SET value = value + 1;
"#;

#[test]
fn a_runbook_shows_a_dropped_step_apart_from_merged_ones_and_leaves_out_an_ended_batch() {
    let mut setup = Setup::new("runbooks-ended", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(ENDED).unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let read = api(&address, "/api/runbooks");

    let runbooks = read["runbooks"].as_array().unwrap();
    let ids: Vec<&Value> = runbooks
        .iter()
        .map(|runbook| &runbook["batch"]["id"])
        .collect();
    assert_eq!(ids, [&json!(2)], "{read}");
    let steps: Vec<Value> = runbooks[0]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            let pulls: Vec<&Value> = step["pull_requests"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pull| &pull["state"])
                .collect();
            json!([step["title"], step["status"], pulls])
        })
        .collect();
    assert_eq!(
        steps,
        [
            json!(["Merged", "merged", ["merged"]]),
            json!(["Dropped", "dropped", ["closed"]]),
            json!(["Queued", "to do", []]),
        ]
    );
    assert_eq!(
        (&runbooks[0]["done"], &runbooks[0]["total"]),
        (&json!(1), &json!(3))
    );
}

#[test]
fn the_runbooks_endpoint_lists_an_open_standalone_runbook_after_the_batch_that_went_before_it() {
    let mut setup = Setup::new("runbooks-standalone", SERVE);
    setup.seed();
    let factory = setup.factory();
    succeeded(&setup.priory(&[
        "request",
        &factory,
        "--repo",
        "owner/repo",
        "--workflow",
        "implement",
        "--key",
        "plan-1",
        "Plan the quotas",
    ]));
    succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(STACK).unwrap();
    let runbook = |args: &[&str]| {
        let mut all = vec!["runbook", args[0], &factory];
        all.extend_from_slice(&args[1..]);
        all.extend(["--by", "ana"]);
        let said = setup.priory(&all);
        succeeded(&said);
        succeeded(&setup.priory(&["daemon", &factory, "--once"]));
        String::from_utf8_lossy(&said.stdout).trim().to_owned()
    };

    let first = runbook(&[
        "new",
        "--title",
        "Review the invoice API",
        "--issue",
        "github:owner/repo#90",
    ]);
    let second = runbook(&["new", "--title", "Review the invoice API"]);
    runbook(&[
        "add",
        &first,
        "--title",
        "Run the backfill",
        "--command",
        "make backfill",
    ]);
    runbook(&[
        "close",
        "review-the-invoice-api-2",
        "--reason",
        "a duplicate",
    ]);
    let address = setup.start(&["serve", &setup.factory()]);
    let read = api(&address, "/api/runbooks");

    assert_eq!(
        (first.as_str(), second.as_str()),
        (
            "runbook:review-the-invoice-api",
            "runbook:review-the-invoice-api-2"
        )
    );
    let listed = read["runbooks"].as_array().unwrap();
    assert_eq!(listed.len(), 2, "{read}");
    assert_eq!(listed[0]["batch"]["key"], "batch:1");
    let standalone = &listed[1];
    let head = &standalone["runbook"];
    assert_eq!(
        [
            &head["key"],
            &head["title"],
            &head["issue"],
            &head["by"],
            &head["closed"]
        ],
        [
            &json!(first),
            &json!("Review the invoice API"),
            &json!("github:owner/repo#90"),
            &json!("ana"),
            &Value::Null
        ]
    );
    assert_eq!(
        (
            &standalone["total"],
            &standalone["steps"][0]["title"],
            &standalone["steps"][0]["command"]
        ),
        (
            &json!(1),
            &json!("Run the backfill"),
            &json!("make backfill")
        )
    );
}
