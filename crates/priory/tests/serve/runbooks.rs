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
                    "draft": false,
                    "checks": [{ "name": "test", "conclusion": "success", "at": "2026-11-17T10:20:00Z", "explained": false }],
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
    assert!(first["written"].is_string(), "{first}");
    first.as_object_mut().unwrap().remove("done_at");
    first.as_object_mut().unwrap().remove("written");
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
            "pull_request": null,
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

/// Pull requests of `owner/repo` as the intake left them: #11 merged, #12 closed unmerged, #13 and
/// #14 open and approved, #15 with a failing check, and #16 open. #17 has no event.
const PULLS: &str = r#"
INSERT INTO inbox (id, time, type, subject, data, links, outcome) VALUES
  ('q11', '2026-11-17T10:00:00Z', 'github.pull_request.opened', 'owner/repo#11',
   '{"repo":"owner/repo","pull_request":11,"head_sha":"h11","title":"Split the model"}', '[]', 'ignored'),
  ('q11c', '2026-11-17T11:00:00Z', 'github.pull_request.closed', 'owner/repo#11',
   '{"repo":"owner/repo","pull_request":11,"merged":true}', '[]', 'ignored'),
  ('q12', '2026-11-17T10:00:00Z', 'github.pull_request.opened', 'owner/repo#12',
   '{"repo":"owner/repo","pull_request":12,"head_sha":"h12","title":"An old try"}', '[]', 'ignored'),
  ('q12c', '2026-11-17T11:00:00Z', 'github.pull_request.closed', 'owner/repo#12',
   '{"repo":"owner/repo","pull_request":12,"merged":false}', '[]', 'ignored'),
  ('q13', '2026-11-17T10:00:00Z', 'github.pull_request.opened', 'owner/repo#13',
   '{"repo":"owner/repo","pull_request":13,"head_sha":"h13","title":"Rename the endpoint"}', '[]', 'ignored'),
  ('q14', '2026-11-17T10:00:00Z', 'github.pull_request.opened', 'owner/repo#14',
   '{"repo":"owner/repo","pull_request":14,"head_sha":"h14","title":"Move the totals"}', '[]', 'ignored'),
  ('q15', '2026-11-17T10:00:00Z', 'github.pull_request.opened', 'owner/repo#15',
   '{"repo":"owner/repo","pull_request":15,"head_sha":"h15","title":"Drop the old route"}', '[]', 'ignored'),
  ('q15l', '2026-11-17T10:05:00Z', 'github.check_run.completed', 'owner/repo#15',
   '{"repo":"owner/repo","pull_request":15,"head_sha":"h15","name":"lint","conclusion":"failure"}', '[]', 'ignored'),
  ('q16', '2026-11-17T10:00:00Z', 'github.pull_request.opened', 'owner/repo#16',
   '{"repo":"owner/repo","pull_request":16,"head_sha":"h16","title":"Read the new totals"}', '[]', 'ignored');
UPDATE revision SET value = value + 1;
"#;

#[test]
fn each_pull_request_step_reads_its_status_from_the_inbox_and_a_merge_overrides_done() {
    let mut setup = Setup::new("runbooks-pulls", SERVE);
    let factory = setup.factory();
    succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(PULLS).unwrap();
    let runbook = |args: &[&str]| {
        let mut all = vec!["runbook", args[0], &factory];
        all.extend_from_slice(&args[1..]);
        all.extend(["--by", "ana"]);
        let said = setup.priory(&all);
        succeeded(&said);
        succeeded(&setup.priory(&["daemon", &factory, "--once"]));
        String::from_utf8_lossy(&said.stdout).trim().to_owned()
    };
    let key = runbook(&[
        "new",
        "--title",
        "Review the totals",
        "--repo",
        "owner/repo",
        "#11",
        "https://github.com/owner/repo/pull/12",
        "owner/repo#13 Review the rename",
        "#14",
        "#15",
        "$ make backfill",
        "#16",
        "#17",
    ]);
    let shown = setup.priory(&["runbook", "show", &key, "--json"]);
    let ids: Vec<String> = serde_json::from_slice::<Value>(&shown.stdout).unwrap()["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["id"].as_str().unwrap().to_owned())
        .collect();
    runbook(&["done", &key, &ids[2]]);
    runbook(&["done", &key, &ids[3]]);
    runbook(&["gate", &key, &ids[6], "--after", &ids[5]]);
    db.execute(
        "INSERT INTO inbox (id, time, type, subject, data, links, outcome) VALUES
          ('q14c', '2026-11-17T12:00:00Z', 'github.pull_request.closed', 'owner/repo#14',
           '{\"repo\":\"owner/repo\",\"pull_request\":14,\"merged\":true}', '[]', 'ignored')",
        [],
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let read = api(&address, "/api/runbooks");

    let shown = &read["runbooks"][0];
    let rows: Vec<(&str, &str)> = shown["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            (
                step["title"].as_str().unwrap(),
                step["status"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("Split the model", "merged"),
            ("An old try", "closed"),
            ("Review the rename", "done"),
            ("Move the totals", "merged"),
            ("Drop the old route", "lint failing"),
            ("make backfill", "to do"),
            ("Read the new totals", "waits on step 6"),
            ("owner/repo#17", "not seen yet"),
        ]
    );
    assert_eq!((&shown["done"], &shown["total"]), (&json!(3), &json!(7)));
    assert_eq!(
        shown["steps"][0]["pull_requests"],
        json!([{
            "pull_request": "github:owner/repo#11", "number": 11,
            "url": "https://github.com/owner/repo/pull/11", "title": "Split the model",
            "state": "merged", "review": null, "draft": false, "checks": [],
        }])
    );

    // An edit keeps the step's own title: the pull request's, here 240 bytes, is shown, not stored.
    db.execute(
        "INSERT INTO inbox (id, time, type, subject, data, links, outcome) VALUES
          ('q16t', '2026-11-17T12:00:00Z', 'github.pull_request.edited', 'owner/repo#16',
           json_object('repo', 'owner/repo', 'pull_request', 16, 'title', ?1), '[]', 'ignored')",
        ["t".repeat(240)],
    )
    .unwrap();
    succeeded(&setup.priory(&[
        "runbook", "edit", &factory, &key, &ids[6], "--env", "prod", "--by", "ana",
    ]));
    succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    let stored: (String, String) = db
        .query_row(
            "SELECT title, environment FROM runbook_steps WHERE id = ?1",
            [&ids[6]],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored, (String::new(), "prod".to_owned()));
}

#[test]
fn runbook_new_reads_its_list_on_stdin_and_names_the_line_it_refuses() {
    let setup = Setup::new("runbooks-stdin", SERVE);
    let factory = setup.factory();
    succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    let piped = |list: &str| {
        let mut child = setup
            .command()
            .args([
                "runbook", "new", &factory, "--title", "Review", "--by", "ana",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(list.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };

    let refused = piped("owner/repo#4\nRun the backfill\nowner/repo#4 again\n");
    let opened = piped("owner/repo#4\n\n$ make backfill\nCheck the totals\n");
    succeeded(&setup.priory(&["daemon", &factory, "--once"]));
    let shown = setup.priory(&["runbook", "show", "review", "--json"]);

    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr)
            .contains("Line 3 names owner/repo#4 again, after line 1."),
        "{refused:?}"
    );
    succeeded(&opened);
    let shown: Value = serde_json::from_slice(&shown.stdout).unwrap();
    let steps: Vec<(&Value, &Value, &Value)> = shown["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| (&step["operation"], &step["pull_request"], &step["command"]))
        .collect();
    assert_eq!(
        steps,
        [
            (
                &json!("pull_request"),
                &json!("github:owner/repo#4"),
                &Value::Null
            ),
            (&json!("command"), &Value::Null, &json!("make backfill")),
            (&json!("command"), &Value::Null, &Value::Null),
        ]
    );
}

/// A served factory with no daemon running, and a way to fold what the server published.
pub(super) struct Served {
    pub(super) setup: Setup,
    pub(super) address: String,
}

impl Served {
    pub(super) fn new(name: &str) -> Served {
        let mut setup = Setup::new(name, SERVE);
        succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
        let address = setup.start(&["serve", &setup.factory()]);
        Served { setup, address }
    }

    /// Posts `body` to `path` with the token, and says the status and the body read.
    pub(super) fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let (status, said) = post(&self.address, path, "", &body.to_string());
        (status, serde_json::from_str(&said).unwrap_or(json!(said)))
    }

    /// Posts a write the server must take, and folds the log.
    pub(super) fn wrote(&self, path: &str, body: Value) -> Value {
        let (status, said) = self.post(path, body);
        assert_eq!(status, 200, "{path}: {said}");
        self.fold();
        said
    }

    pub(super) fn fold(&self) {
        succeeded(
            &self
                .setup
                .priory(&["daemon", &self.setup.factory(), "--once"]),
        );
    }

    pub(super) fn show(&self, runbook: &str) -> Value {
        let shown = self.setup.priory(&["runbook", "show", runbook, "--json"]);
        succeeded(&shown);
        serde_json::from_slice(&shown.stdout).unwrap()
    }

    pub(super) fn ids(&self, runbook: &str) -> Vec<String> {
        self.show(runbook)["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|step| step["id"].as_str().unwrap().to_owned())
            .collect()
    }
}

#[test]
fn each_runbook_write_endpoint_publishes_its_write_while_no_daemon_runs() {
    let served = Served::new("runbook-writes");
    let opened = served.wrote(
        "/api/runbooks",
        json!({ "title": "Review", "repo": "owner/repo", "lines": ["#4", "$ make backfill"] }),
    );
    assert_eq!(opened["ok"], "runbook:review");
    assert_eq!(
        opened["message"].as_str().map(str::len),
        Some(36),
        "{opened}"
    );
    let [pull, backfill] = <[String; 2]>::try_from(served.ids("review")).unwrap();
    let base = "/api/runbooks/review";

    let added = served.wrote(
        &format!("{base}/steps"),
        json!({ "title": "Check the totals", "after": pull }),
    );
    let check = added["id"].as_str().unwrap().to_owned();
    served.wrote(
        &format!("{base}/steps/{check}/edit"),
        json!({ "command": "make check", "environment": "prod" }),
    );
    served.wrote(
        &format!("{base}/steps/{backfill}/move"),
        json!({ "top": true }),
    );
    served.wrote(&format!("{base}/steps/{backfill}/done"), json!({}));
    served.wrote(
        &format!("{base}/gates"),
        json!({ "step": check, "after": backfill, "moment": "start" }),
    );
    let noted = served.wrote(
        &format!("{base}/notes"),
        json!({ "text": "Backfill first" }),
    );
    let shown = served.show("review");

    assert_eq!(
        served.ids("review"),
        [backfill.clone(), pull.clone(), check.clone()]
    );
    let step = |id: &str| {
        shown["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|step| step["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(
        (&step(&backfill)["status"], &step(&backfill)["done_by"]),
        (&json!("done"), &json!("me"))
    );
    let edited = step(&check);
    assert_eq!(
        (&edited["title"], &edited["command"], &edited["environment"]),
        (
            &json!("Check the totals"),
            &json!("make check"),
            &json!("prod")
        )
    );
    assert_eq!(edited["gates"][0]["after"], json!(backfill));
    assert_eq!(shown["notes"][0]["id"], noted["id"]);

    served.wrote(
        &format!("{base}/steps/{backfill}/done"),
        json!({ "undo": true }),
    );
    served.wrote(
        &format!("{base}/gates"),
        json!({ "step": check, "after": backfill, "remove": true }),
    );
    served.wrote(&format!("{base}/notes"), json!({ "remove": noted["id"] }));
    served.wrote(&format!("{base}/steps/{check}/remove"), json!({}));
    let unwound = served.show("review");
    served.wrote(&format!("{base}/close"), json!({ "reason": "reviewed" }));

    assert_eq!(unwound["steps"][0]["status"], "to do");
    assert_eq!(unwound["steps"][0]["done_by"], Value::Null);
    assert_eq!(unwound["notes"], json!([]));
    assert_eq!(unwound["steps"].as_array().unwrap().len(), 2);
    assert_eq!(served.show("review")["runbook"]["reason"], "reviewed");
}

#[test]
fn a_runbook_write_answers_400_for_a_bad_body_404_for_what_is_not_here_and_422_for_a_refusal() {
    let served = Served::new("runbook-refusals");
    served.wrote(
        "/api/runbooks",
        json!({ "title": "Review", "lines": ["A", "B"] }),
    );
    let [a, b] = <[String; 2]>::try_from(served.ids("review")).unwrap();
    let base = "/api/runbooks/review";
    served.wrote(
        &format!("{base}/gates"),
        json!({ "step": b, "after": a, "moment": "start" }),
    );

    let status = |path: &str, body: Value| served.post(path, body).0;
    assert_eq!(status(&format!("{base}/close"), json!({ "why": "x" })), 400);
    assert_eq!(status(&format!("{base}/steps/{a}/move"), json!({})), 400);
    assert_eq!(
        status(
            &format!("{base}/steps/{a}/move"),
            json!({ "top": true, "after": b })
        ),
        400
    );
    assert_eq!(status("/api/runbooks/nothing-here/close", json!({})), 404);
    assert_eq!(
        status(&format!("{base}/steps/s000000/done"), json!({})),
        404
    );
    assert_eq!(
        status(&format!("{base}/notes"), json!({ "remove": "n000000" })),
        404
    );
    assert_eq!(
        status(
            &format!("{base}/gates"),
            json!({ "step": a, "after": b, "moment": "start" })
        ),
        422,
        "a gate that closes a loop"
    );
    assert_eq!(
        status(&format!("{base}/steps/{a}/done"), json!({ "undo": true })),
        422
    );
    assert_eq!(
        status(
            &format!("{base}/steps"),
            json!({ "title": "C", "kind": "dance" })
        ),
        422
    );
    served.fold();
    assert_eq!(served.ids("review"), [a, b]);
}

#[test]
fn a_runbook_write_without_the_token_or_from_a_foreign_origin_is_refused_and_publishes_nothing() {
    let served = Served::new("runbook-guarded");
    let body = r#"{"title": "Review"}"#;
    let address = &served.address;

    let tokenless = raw(
        address,
        &format!(
            "POST /api/runbooks HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    );
    let foreign = post(
        address,
        "/api/runbooks",
        "Origin: http://evil.example\r\n",
        body,
    );
    served.fold();

    assert_eq!(tokenless.0, 401, "{}", tokenless.1);
    assert_eq!(foreign.0, 403, "{}", foreign.1);
    assert_eq!(api(address, "/api/runbooks")["runbooks"], json!([]));
    let shown = served
        .setup
        .priory(&["runbook", "show", "review", "--json"]);
    assert!(!shown.status.success(), "{shown:?}");
}

#[test]
fn two_people_who_move_different_steps_at_once_both_keep_their_move() {
    let served = Served::new("runbook-moves");
    served.wrote(
        "/api/runbooks",
        json!({ "title": "Review", "lines": ["A", "B", "C", "D"] }),
    );
    let [a, b, c, d] = <[String; 4]>::try_from(served.ids("review")).unwrap();

    // Both posts read A B C D: no fold runs between them.
    let first = served.post(
        &format!("/api/runbooks/review/steps/{d}/move"),
        json!({ "top": true }),
    );
    let second = served.post(
        &format!("/api/runbooks/review/steps/{a}/move"),
        json!({ "after": c }),
    );
    served.fold();

    assert_eq!((first.0, second.0), (200, 200), "{first:?} {second:?}");
    assert_eq!(served.ids("review"), [d, b, c, a]);
}

#[test]
fn a_write_names_its_message_and_the_list_says_once_this_machine_folded_it_noted_or_refused() {
    let served = Served::new("runbook-folded");
    served.wrote(
        "/api/runbooks",
        json!({ "title": "Review", "lines": ["A", "B"] }),
    );
    let [a, b] = <[String; 2]>::try_from(served.ids("review")).unwrap();
    // B goes first in the log, so the fold refuses the move after it.
    let gone = served.post(&format!("/api/runbooks/review/steps/{b}/remove"), json!({}));
    let moved = served.post(
        &format!("/api/runbooks/review/steps/{a}/move"),
        json!({ "after": b }),
    );
    let [gone, moved] = [&gone.1["message"], &moved.1["message"]].map(|id| id.as_str().unwrap());
    let asked = format!("/api/runbooks?folded={gone},{moved},{}", uuid(7));
    assert_eq!(api(&served.address, &asked)["folded"], json!({}));
    let before = api(&served.address, "/api/runbooks")["revision"].clone();

    served.fold();

    let read = api(&served.address, &asked);
    assert_eq!(read["folded"], json!({ gone: "noted", moved: "refused" }));
    assert_eq!(
        read["runbooks"][0]["runbook"]["key"], "runbook:review",
        "{read}"
    );
    assert_ne!(read["revision"], before);
    assert_eq!(api(&served.address, "/api/runbooks").get("folded"), None);
    for query in [
        "folded=7",
        "since=1",
        &format!("folded={}", vec![uuid(1); 65].join(",")),
    ] {
        let (status, _) = get(
            &served.address,
            &format!("/api/runbooks?{query}"),
            Some(TOKEN),
        );
        assert_eq!(status, 400, "{query}");
    }
}

fn uuid(n: u8) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

#[test]
fn a_runbook_write_whose_publish_fails_answers_504_and_asks_to_read_the_runbook_first() {
    let served = Served::new("runbook-unconfirmed");
    served.wrote(
        "/api/runbooks",
        json!({ "title": "Review", "lines": ["A"] }),
    );
    let bus = rusqlite::Connection::open(served.setup.dir.join("bus.db")).unwrap();
    bus.execute_batch(
        "CREATE TRIGGER lost BEFORE INSERT ON messages BEGIN SELECT RAISE(ABORT, 'disk I/O error'); END;",
    )
    .unwrap();

    let (status, said) = served.post("/api/runbooks/review/notes", json!({ "text": "n" }));

    assert_eq!(status, 504, "{said}");
    assert_eq!(said["message"].as_str().map(str::len), Some(36), "{said}");
    let said = said.to_string();
    assert!(said.contains("read the runbook before you retry"), "{said}");
    assert!(!said.contains("Nothing was sent"), "{said}");
}

#[test]
fn an_edit_turns_a_pull_request_step_into_a_command_step_and_an_empty_field_clears_it() {
    let served = Served::new("runbook-edit-kind");
    served.wrote(
        "/api/runbooks",
        json!({ "title": "Review", "lines": ["acme/shop#4"] }),
    );
    let [pull] = <[String; 1]>::try_from(served.ids("review")).unwrap();

    served.wrote(
        &format!("/api/runbooks/review/steps/{pull}/edit"),
        json!({ "kind": "command", "title": "Run it", "command": "make it" }),
    );
    served.wrote(
        &format!("/api/runbooks/review/steps/{pull}/edit"),
        json!({ "title": "Run it again", "pull_request": null, "environment": "prod" }),
    );
    let step = &served.show("review")["steps"][0];
    assert_eq!(
        (
            &step["operation"],
            &step["pull_request"],
            &step["command"],
            &step["title"]
        ),
        (
            &json!("command"),
            &Value::Null,
            &json!("make it"),
            &json!("Run it again")
        )
    );

    served.wrote(
        &format!("/api/runbooks/review/steps/{pull}/edit"),
        json!({ "command": "", "environment": " " }),
    );
    let step = &served.show("review")["steps"][0];
    assert_eq!(
        (&step["command"], &step["environment"], &step["title"]),
        (&Value::Null, &Value::Null, &json!("Run it again"))
    );
}

#[test]
fn a_new_runbook_of_500_long_lines_is_taken_and_a_larger_body_elsewhere_is_not() {
    let served = Served::new("runbook-long");
    let lines: Vec<String> = (1..=500)
        .map(|n| format!("https://github.com/acme/shop/pull/{n} {}", "t".repeat(190)))
        .collect();
    let body = json!({ "title": "Review", "lines": lines });
    assert!(body.to_string().len() > 64 * 1024);

    served.wrote("/api/runbooks", body);

    assert_eq!(served.ids("review").len(), 500);
    let note = json!({ "text": "n".repeat(20 * 1024) });
    assert_eq!(served.post("/api/runbooks/review/notes", note).0, 413);
}

#[test]
fn two_new_runbooks_of_one_title_before_a_fold_each_get_a_key_of_their_own() {
    let served = Served::new("runbook-same-title");
    let first = served.post(
        "/api/runbooks",
        json!({ "title": "Review", "lines": ["A"] }),
    );
    let second = served.post(
        "/api/runbooks",
        json!({ "title": "Review", "lines": ["B"] }),
    );
    served.fold();

    assert_eq!(
        [(first.0, &first.1["ok"]), (second.0, &second.1["ok"])],
        [
            (200, &json!("runbook:review")),
            (200, &json!("runbook:review-2"))
        ]
    );
    assert_ne!(first.1["message"], second.1["message"]);
    assert_eq!(served.ids("review").len(), 1);
    assert_eq!(served.ids("review-2").len(), 1);
}

#[test]
fn a_preview_of_a_new_runbook_reads_its_list_with_the_inbox_titles_and_publishes_nothing() {
    let served = Served::new("runbook-preview");
    let db = rusqlite::Connection::open(served.setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        r#"INSERT INTO inbox (id, time, type, subject, data, links, outcome) VALUES
          ('p1', '2026-11-17T10:10:00Z', 'github.pull_request.opened', 'owner/repo#4',
           '{"repo":"owner/repo","pull_request":4,"head_sha":"abc1","title":"Split the invoice model"}', '[]', 'routed');"#,
    )
    .unwrap();
    let preview = |lines: Value| {
        served.post(
            "/api/runbooks",
            json!({ "title": "Review", "repo": "owner/repo", "lines": lines, "preview": true }),
        )
    };

    let (status, read) = preview(json!(["#4", "owner/repo#5 Rename it", "$ make backfill"]));
    let (refused, why) = preview(json!(["#4", "#4"]));
    served.fold();

    assert_eq!(status, 200, "{read}");
    assert_eq!(
        read,
        json!({ "steps": [
            { "kind": "pull_request", "pull_request": "github:owner/repo#4", "title": "Split the invoice model" },
            { "kind": "pull_request", "pull_request": "github:owner/repo#5", "title": "Rename it" },
            { "kind": "command", "title": "make backfill", "command": "make backfill" },
        ] })
    );
    assert_eq!(
        (refused, why),
        (
            422,
            json!({ "error": "Line 2 names owner/repo#4 again, after line 1." })
        )
    );
    assert_eq!(api(&served.address, "/api/runbooks")["runbooks"], json!([]));
}
