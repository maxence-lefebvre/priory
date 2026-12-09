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
            "steps": [{
                "position": 1,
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
