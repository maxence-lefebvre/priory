use super::*;

#[test]
fn the_asks_endpoint_leaves_out_asks_closed_over_a_week_ago_unless_asked_for_all() {
    let mut setup = Setup::new("asks-week", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "INSERT INTO asks (task, step, kind, question, options, answer, answered, created)
           VALUES (1, 'implement', 'agent', 'Old?', '[]', 'yes', '2026-11-01T09:00:00Z',
             '2026-11-01T08:00:00Z'),
           (1, 'implement', 'agent', 'Recent?', '[]', 'no', '2026-11-15T09:00:00Z',
             '2026-11-01T08:00:00Z');
         INSERT INTO asks (task, step, kind, question, options, withdrawn, withdrawn_reason, created)
           VALUES (1, 'implement', 'agent', 'Gone?', '[]', 1, 'dismissed', '2026-11-02T08:00:00Z');
         INSERT INTO asks (task, step, kind, question, options, created)
           VALUES (1, 'implement', 'agent', 'Lately gone?', '[]', '2026-11-02T08:00:00Z');
         UPDATE asks SET withdrawn = 1, withdrawn_reason = 'dismissed' WHERE id = 5;",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let ids = |asks: &Value| {
        asks["asks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|ask| ask["id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };

    let recent = api(&address, "/api/asks");
    let all = api(&address, "/api/asks?all=1");

    // An ask withdrawn now ages from its withdrawal, however old it is.
    assert_eq!(ids(&recent), [1, 3, 5]);
    assert!(recent["asks"][2]["withdrawn_at"].is_string(), "{recent}");
    assert_eq!(recent["older"], json!({ "answered": 1, "withdrawn": 1 }));
    assert_eq!(ids(&all), [1, 2, 3, 4, 5]);
    assert_eq!(all["older"], json!({ "answered": 0, "withdrawn": 0 }));
    assert_eq!(all["asks"], json_of(&setup, "asks")["asks"]);
    assert_eq!(get(&address, "/api/asks?all=yes", Some(TOKEN)).0, 400);
}

#[test]
fn the_tasks_endpoint_leaves_out_tasks_ended_over_a_week_ago_unless_asked_for_all() {
    let mut setup = Setup::new("tasks-week", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "UPDATE tasks SET state = 'done' WHERE id = 1;
         UPDATE tasks SET changed = '2026-11-01T09:00:00Z' WHERE id = 1;",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let ids = |tasks: &Value| {
        tasks["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };

    let recent = api(&address, "/api/tasks");
    let all = api(&address, "/api/tasks?all=1");

    assert_eq!(ids(&recent), [2]);
    assert_eq!(recent["older"], 1);
    assert_eq!(ids(&all), [1, 2]);
    assert_eq!(all["older"], 0);
    assert_eq!(all["tasks"], json_of(&setup, "tasks")["tasks"]);
    assert_eq!(get(&address, "/api/tasks?lane=x", Some(TOKEN)).0, 400);
}

#[test]
fn the_tasks_endpoint_gives_each_task_its_title_and_batch() {
    let mut setup = Setup::new("tasks-title", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("UPDATE tasks SET batch = 4 WHERE id = 2", [])
        .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let tasks = api(&address, "/api/tasks");
    let shown = tasks["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| (task["title"].clone(), task["batch"].clone()))
        .collect::<Vec<_>>();

    assert_eq!(
        shown,
        [
            (json!("Fix the docs"), Value::Null),
            (json!("Fix the"), json!(4))
        ]
    );
}

#[test]
fn a_task_endpoint_names_the_batch_of_a_batch_entry() {
    let mut setup = Setup::new("task-batch", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("UPDATE tasks SET batch = 4 WHERE id = 2", [])
        .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    assert_eq!(api(&address, "/api/tasks/2")["batch"], 4);
    assert_eq!(api(&address, "/api/tasks/1")["batch"], Value::Null);
}

const STAGED: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "approve", failed = "stop" }

[[steps]]
id = "approve"
decides = "human"
effect = "none"
options = ["open", "stop"]
approves = ["open"]
next = { open = "open", stop = "stop" }

[[steps]]
id = "open"
decides = "code"
action = "open-pr"
effect = "irreversible"
next = { opened = "done", failed = "stop" }
"#;

#[test]
fn a_task_endpoint_names_the_stage_of_the_step_a_task_runs_or_waits_at() {
    let mut setup = Setup::new("task-stage", SERVE);
    fs::write(setup.dir.join("factory/workflows/implement.toml"), STAGED).unwrap();
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let stage = |state: &str, step: &str| {
        db.execute(
            "UPDATE tasks SET state = ?1, step = ?2 WHERE id = 1",
            [state, step],
        )
        .unwrap();
        let listed = |path: &str| {
            let tasks = api(&address, path)["tasks"].clone();
            let one = tasks
                .as_array()
                .unwrap()
                .iter()
                .find(|task| task["id"] == 1);
            one.map(|task| task["stage"].clone())
        };
        let refusal = api(&address, "/api/tasks/1")["say_refusal"].clone();
        let refused = format!("task 1 is at step {step}, which no agent runs");
        let expected = match (state, step) {
            ("asleep", "approve") | ("queued", "open") => json!(refused),
            _ => Value::Null,
        };
        assert_eq!(refusal, expected, "{state} at {step}");
        let shown = api(&address, "/api/tasks/1")["stage"].clone();
        assert_eq!(listed("/api/tasks?all=1"), Some(shown.clone()), "{state}");
        if state != "done" {
            assert_eq!(listed("/api/tasks"), Some(shown.clone()), "{state}");
        }
        shown
    };

    assert_eq!(stage("running", "implement"), "build");
    assert_eq!(stage("asleep", "approve"), "review");
    assert_eq!(stage("queued", "open"), "land");
    assert_eq!(stage("done", "done"), Value::Null);
}

#[test]
fn the_runs_endpoint_lists_the_runs_of_the_last_week_newest_first_with_outcome_model_and_tokens_and_the_live_ones_alone()
 {
    let mut setup = Setup::new("runs", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "DELETE FROM runs WHERE NOT EXISTS (SELECT 1 FROM results WHERE results.run = runs.id);
         INSERT INTO runs (id, task, step, tmux, session, agent, started, ended, ended_as) VALUES
           (91, 1, 'implement', 't', 's91', 'implementer', '2026-11-01T09:00:00Z', '2026-11-01T09:30:00Z', 'moved'),
           (92, 1, 'implement', 't', 's92', 'implementer', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-2 hours'),
             strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 hours'), 'done'),
           (93, 2, 'implement', 't', 's93', 'implementer', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-10 minutes'), NULL, NULL);
         INSERT INTO results (run, task, step, outcome, summary) VALUES (92, 1, 'implement', 'passed', 'Fixed');
         INSERT INTO trace (id, type, time, event) VALUES ('e92', 'factory.step.ended', strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 hours'),
           json_object('data', json_object('run', '92', 'model', 'claude-opus-5-5',
             'tokens', json_object('input', 1200, 'output', 300))));",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let runs = api(&address, "/api/runs");
    let shown = runs["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| {
            json!([
                run["run"],
                run["key"],
                run["agent"],
                run["end"],
                run["outcome"],
                run["model"],
                run["tokens"]
            ])
        })
        .collect::<Vec<_>>();

    assert_eq!(
        shown,
        [
            json!([93, "cli:docs-2", "implementer", null, null, null, null]),
            json!([92, "cli:docs-1", "implementer", "done", "passed", "claude-opus-5-5", { "input": 1200, "output": 300 }]),
        ]
    );
    assert_eq!(runs["older"], 1);
    assert!(runs["revision"].is_i64());
    // Running now's read: the live runs alone, with no trace read and no count of older runs.
    let live = api(&address, "/api/runs?live=1");
    assert_eq!(
        live["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|run| json!([
                run["run"],
                run["task"],
                run["key"],
                run["step"],
                run["model"]
            ]))
            .collect::<Vec<_>>(),
        [json!([93, 2, "cli:docs-2", "implement", null])]
    );
    assert_eq!(live["older"], Value::Null);
    assert!(live["revision"].is_i64());
    let all = api(&address, "/api/runs?all=1");
    assert_eq!(all["runs"].as_array().unwrap().len(), 3);
    let output = setup.priory(&["runs", "--json"]);
    succeeded(&output);
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        all
    );
}

#[test]
fn the_tasks_endpoint_finds_each_active_task_holding_a_pull_request_and_how_it_holds_it() {
    let mut setup = Setup::new("tasks-pr", SERVE);
    let db = setup.db();
    let task = |id: i64, key: &str, state: &str| {
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source)
             VALUES (?1, ?2, 'implement', 'implement', ?3, 'none/misc', 'cli', 'cli-' || ?1)",
            rusqlite::params![id, key, state],
        )
        .unwrap();
    };
    task(1, "github:owner/repo#7", "asleep");
    task(9, "cli:docs-9", "running");
    task(3, "cli:docs-3", "asleep");
    task(4, "cli:docs-4", "ready");
    task(5, "github:owner/repo:pulls/7:review:ana", "asleep");
    task(6, "cli:docs-6", "done");
    task(7, "github:owner/repo#70", "asleep");
    task(8, "github:owner/repo:pulls/70:review:ana", "asleep");
    task(10, "cli:docs-10", "asleep");
    db.execute_batch(
        "INSERT INTO owns (task, resource) VALUES (1, 'github:owner/repo#7'),
           (9, 'github:owner/repo#7'), (3, 'github:owner/repo#7'), (7, 'github:owner/repo#70'),
           (10, 'github:owner/repo#7');
         INSERT INTO pull_requests (task, resource, branch, base)
           VALUES (9, 'github:owner/repo#7', 'priory/9', 'main');
         INSERT INTO runs (task, step, tmux, session) VALUES (3, 'implement', 'priory-3', 's3');
         INSERT INTO waits (task, run, kind, resource) VALUES
           (3, (SELECT max(id) FROM runs), 'review', 'github:owner/repo#7');
         INSERT INTO subscriptions (task, resource) VALUES (1, 'github:owner/repo#7'),
           (4, 'github:owner/repo#7'), (6, 'github:owner/repo#7'), (7, 'github:owner/repo#70');",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let found = api(&address, "/api/tasks?pr=github%3Aowner%2Frepo%237");

    let holds: Vec<(i64, Value, Value)> = found["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| {
            (
                task["id"].as_i64().unwrap(),
                task["state"].clone(),
                task["holds"].clone(),
            )
        })
        .collect();
    assert_eq!(
        holds,
        [
            (1, json!("asleep"), json!(["key", "subscription"])),
            (9, json!("running"), json!(["stack"])),
            (3, json!("asleep"), json!(["wait"])),
            (4, json!("ready"), json!(["subscription"])),
            (5, json!("asleep"), json!(["review"])),
            (10, json!("asleep"), json!(["owns"])),
        ]
    );
    assert!(found["revision"].is_i64(), "{found}");
    assert_eq!(
        api(&address, "/api/tasks?pr=github%3Aowner%2Frepo%23999")["tasks"],
        json!([])
    );
    for bad in [
        "linear:ENG-7",
        "github%3Aowner%237",
        "github%3Aowner%2Frepo%23x",
    ] {
        let (status, body) = get(&address, &format!("/api/tasks?pr={bad}"), Some(TOKEN));
        assert_eq!(status, 400, "{bad}: {body}");
    }
}

#[test]
fn the_tasks_endpoint_finds_the_done_tasks_say_reopens_once_no_active_task_holds_the_pull_request()
{
    let mut setup = Setup::new("tasks-pr-done", SERVE);
    let db = setup.db();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source, repo) VALUES
           (1, 'cli:docs-1', 'implement', 'implement', 'done', 'none/misc', 'cli', 'cli-1', 'owner/repo'),
           (2, 'cli:docs-2', 'implement', 'implement', 'done', 'none/misc', 'cli', 'cli-2', 'owner/repo'),
           (3, 'cli:docs-3', 'implement', 'implement', 'dropped', 'none/misc', 'cli', 'cli-3', 'owner/repo'),
           (4, 'github:owner/repo:pulls/7:review:ana', 'implement', 'implement', 'done', 'none/misc', 'cli', 'cli-4', 'owner/repo'),
           (5, 'cli:docs-5', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 'cli-5', 'owner/repo'),
           (6, 'github:owner/repo:pulls/7:review:bob', 'implement', 'implement', 'done', 'none/misc', 'cli', 'cli-6', 'owner/repo');
         INSERT INTO subscriptions (task, resource) VALUES (1, 'github:owner/repo#7'),
           (2, 'github:owner/repo#7'), (3, 'github:owner/repo#7'),
           (5, 'github:owner/repo#8'), (6, 'github:owner/repo#7');
         INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
           ('seen', 'github.pull_request.opened', 'owner/repo#7', '2026-11-17T10:00:00Z',
            '{\"repo\":\"owner/repo\",\"pull_request\":7,\"open\":true}', '[]', 'ignored');",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let ids = |number: u64| -> Vec<i64> {
        api(
            &address,
            &format!("/api/tasks?pr=github%3Aowner%2Frepo%23{number}"),
        )["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["id"].as_i64().unwrap())
            .collect()
    };

    assert_eq!(
        ids(7),
        [2, 1],
        "done, newest first, and no done reviewer, even one that subscribes"
    );
    assert_eq!(ids(8), [5], "an active holder hides the done ones");
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
           ('closed', 'github.pull_request.closed', 'owner/repo#7', '2026-11-17T11:00:00Z',
            '{\"repo\":\"owner/repo\",\"pull_request\":7,\"merged\":true}', '[]', 'ignored')",
        [],
    )
    .unwrap();
    assert_eq!(
        ids(7),
        Vec::<i64>::new(),
        "say reopens nothing once it merged"
    );
    let upper = api(&address, "/api/tasks?pr=github%3AOwner%2FRepo%237");
    assert_eq!(upper["tasks"], json!([]), "a close counts in any case");
}

#[test]
fn the_tasks_endpoint_finds_the_holders_of_a_pull_request_in_any_case_of_its_repository() {
    let mut setup = Setup::new("tasks-pr-case", SERVE);
    let db = setup.db();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, lane, trigger, source) VALUES
           (1, 'github:owner/repo#7', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 'cli-1'),
           (2, 'cli:docs-2', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 'cli-2'),
           (3, 'github:owner/repo:pulls/7:review:ana', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 'cli-3'),
           (4, 'cli:docs-4', 'implement', 'implement', 'asleep', 'none/misc', 'cli', 'cli-4');
         INSERT INTO pull_requests (task, resource, branch, base)
           VALUES (2, 'github:owner/repo#7', 'priory/2', 'main');
         INSERT INTO owns (task, resource) VALUES (4, 'github:owner/repo#7');",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let found = api(&address, "/api/tasks?pr=github%3AOwner%2FRepo%237");

    let holds: Vec<(Value, Value)> = found["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| (task["id"].clone(), task["holds"].clone()))
        .collect();
    assert_eq!(
        holds,
        [
            (json!(1), json!(["key"])),
            (json!(2), json!(["stack"])),
            (json!(3), json!(["review"])),
            (json!(4), json!(["owns"])),
        ]
    );
}

#[test]
fn a_task_endpoint_returns_its_runs_steps_asks_waits_results_and_tldr() {
    let mut setup = Setup::new("task", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["tldr", "1", "Fixes the docs."]));
    let address = setup.start(&["serve", &setup.factory()]);

    let task = api(&address, "/api/tasks/1");

    assert_eq!(task["id"], 1);
    assert_eq!(task["key"], "cli:docs-1");
    assert_eq!(task["tldr"], "Fixes the docs.");
    assert_eq!(task["asks"][0]["revision"], 2);
    for list in ["runs", "steps", "waits", "results"] {
        assert_eq!(task[list], json!([]), "{list}");
    }
    assert_eq!(get(&address, "/api/tasks/9", Some(TOKEN)).0, 404);
    assert_eq!(get(&address, "/api/tasks/x", Some(TOKEN)).0, 404);
}

#[test]
fn task_json_prints_the_task_endpoints_body() {
    let mut setup = Setup::new("task-json", SERVE);
    setup.seed();
    let address = setup.start(&["serve", &setup.factory()]);

    let output = setup.priory(&["task", "1", "--json"]);
    succeeded(&output);
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();

    assert_eq!(printed, api(&address, "/api/tasks/1"));
    assert_eq!(printed["stage"], "build");
    assert_eq!(printed["id"], 1);
    let missing = setup.priory(&["task", "9", "--json"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no task 9"));
}

#[test]
fn a_task_endpoint_shows_its_brief_plan_pull_request_and_each_runs_model_and_tokens() {
    let mut setup = Setup::new("task-detail", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let tokens = r#"{"input":120,"output":30,"cache_read":0,"cache_write":0}"#;
    for (run, step, summary) in [
        (1, "groom", "Brief: fix the docs."),
        (2, "plan", "1. Old plan."),
        (3, "plan", "1. Edit the README.\n2. Test."),
        (4, "implement", "Implemented."),
    ] {
        db.execute(
            "INSERT INTO runs (id, task, step, tmux, session, started, ended, ended_as)
             VALUES (?1, 1, ?2, 'tmux', 's', '2026-11-17T10:00:00Z', '2026-11-17T10:30:00Z', 'moved')",
            rusqlite::params![run, step],
        )
        .unwrap();
        db.execute(
            "INSERT INTO results (run, task, step, outcome, summary) VALUES (?1, 1, ?2, 'passed', ?3)",
            rusqlite::params![run, step, summary],
        )
        .unwrap();
    }
    let ended = json!({ "type": "factory.step.ended",
        "data": { "task": "1", "run": "3", "step": "plan", "model": "claude-opus-5-5", "tokens": serde_json::from_str::<Value>(tokens).unwrap() } });
    db.execute(
        "INSERT INTO trace (id, type, time, event) VALUES ('e1', 'factory.step.ended', '2026-11-17T10:30:00Z', ?1)",
        [ended.to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO owns (task, resource) VALUES (1, 'github:owner/repo#43')",
        [],
    )
    .unwrap();
    let pr = |name: &str, conclusion: &str| {
        json!({ "repo": "owner/repo", "pull_request": 43, "head_sha": "abc", "head_branch": "docs-1",
            "base_branch": "main", "url": "https://github.com/owner/repo/pull/43",
            "title": "Fix the docs", "name": name, "conclusion": conclusion, "state": "approved" })
    };
    for (seq, kind, data) in [
        (1, "github.pull_request.opened", pr("", "")),
        (2, "github.check_run.completed", pr("test", "failure")),
        (3, "github.check_run.completed", pr("test", "success")),
        (4, "github.check_run.completed", pr("lint", "success")),
        // A job of the same name in another workflow.
        (7, "github.check_run.completed", {
            let mut other = pr("docs", "failure");
            other["origin"] = json!("workflow:1:push");
            other
        }),
        (8, "github.check_run.completed", {
            let mut other = pr("docs", "success");
            other["origin"] = json!("workflow:2:push");
            other
        }),
        // A review the intake read without the pull request's branches and head.
        (5, "github.pull_request_review.submitted", {
            let mut review = pr("", "");
            review["head_branch"] = Value::Null;
            review["base_branch"] = Value::Null;
            review["head_sha"] = Value::Null;
            review
        }),
        // A check run on the commit before the head, completing late.
        (6, "github.check_run.completed", {
            let mut late = pr("test", "failure");
            late["head_sha"] = json!("old");
            late
        }),
    ] {
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES (?1, ?2, 'owner/repo#43', ?3, ?4, '[]', 'ignored')",
            rusqlite::params![
                format!("pr-{seq}"),
                kind,
                format!("2026-11-17T11:0{seq}:00Z"),
                data.to_string()
            ],
        )
        .unwrap();
    }
    let address = setup.start(&["serve", &setup.factory()]);

    let task = api(&address, "/api/tasks/1");

    assert_eq!(task["brief"]["request"], "Fix the docs");
    assert_eq!(task["brief"]["result"]["summary"], "Brief: fix the docs.");
    assert_eq!(task["brief"]["result"]["run"], 1);
    assert_eq!(task["plan"]["summary"], "1. Edit the README.\n2. Test.");
    assert_eq!(task["plan"]["run"], 3);
    let pull = &task["pull_request"];
    assert_eq!(pull["number"], 43);
    assert_eq!(pull["repo"], "owner/repo");
    assert_eq!(pull["title"], "Fix the docs");
    assert_eq!(pull["state"], "open");
    assert_eq!(pull["head_sha"], "abc");
    assert_eq!(pull["branch"], "docs-1");
    assert_eq!(pull["base"], "main");
    assert_eq!(pull["review"], "approved");
    assert_eq!(
        pull["checks"],
        json!([
            { "name": "docs", "conclusion": "failure", "at": "2026-11-17T11:07:00Z", "explained": false },
            { "name": "docs", "conclusion": "success", "at": "2026-11-17T11:08:00Z", "explained": false },
            { "name": "lint", "conclusion": "success", "at": "2026-11-17T11:04:00Z", "explained": false },
            { "name": "test", "conclusion": "success", "at": "2026-11-17T11:03:00Z", "explained": false }
        ])
    );
    let run = &task["runs"][2];
    assert_eq!(run["step"], "plan");
    assert_eq!(run["outcome"], "passed");
    assert_eq!(
        run["tokens"],
        serde_json::from_str::<Value>(tokens).unwrap()
    );
    assert_eq!(run["model"], "claude-opus-5-5");
    assert_eq!(task["runs"][0]["tokens"], Value::Null);
    assert_eq!(task["runs"][0]["model"], Value::Null);
}

/// The plan a task endpoint returns once task 1 has a passed result for each of `steps`, in order.
fn plan_after(name: &str, steps: &[&str]) -> Value {
    let mut setup = Setup::new(name, SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    for (run, step) in (1..).zip(steps) {
        db.execute(
            "INSERT INTO runs (id, task, step, tmux, session, started, ended, ended_as)
             VALUES (?1, 1, ?2, 'tmux', 's', '2026-11-17T10:00:00Z', '2026-11-17T10:30:00Z', 'moved')",
            rusqlite::params![run, step],
        )
        .unwrap();
        db.execute(
            "INSERT INTO results (run, task, step, outcome, summary) VALUES (?1, 1, ?2, 'passed', ?3)",
            rusqlite::params![run, step, format!("Result of {step}.")],
        )
        .unwrap();
    }
    let address = setup.start(&["serve", &setup.factory()]);
    api(&address, "/api/tasks/1")["plan"].clone()
}

#[test]
fn a_plan_implementation_result_is_the_tasks_plan() {
    let plan = plan_after(
        "task-plan-prefix",
        &["groom", "plan-implementation", "approve-implementation"],
    );

    assert_eq!(plan["step"], "plan-implementation");
    assert_eq!(plan["summary"], "Result of plan-implementation.");
    assert_eq!(plan["run"], 2);
}

#[test]
fn a_plan_step_result_wins_over_a_later_plan_prefixed_one() {
    let plan = plan_after("task-plan-exact", &["groom", "plan", "plan-review"]);

    assert_eq!(plan["step"], "plan");
    assert_eq!(plan["run"], 2);
}

#[test]
fn a_step_whose_name_only_contains_plan_is_no_plan() {
    let plan = plan_after("task-plan-none", &["groom", "planner", "replan"]);

    assert_eq!(plan, Value::Null);
}

#[test]
fn a_task_without_a_groom_or_plan_step_or_pull_request_shows_none() {
    let mut setup = Setup::new("task-detail-empty", SERVE);
    setup.seed();
    let address = setup.start(&["serve", &setup.factory()]);

    let task = api(&address, "/api/tasks/2");

    assert_eq!(task["brief"]["request"], "Fix the\nreadme");
    assert_eq!(task["brief"]["result"], Value::Null);
    assert_eq!(task["plan"], Value::Null);
    assert_eq!(task["pull_request"], Value::Null);
}

#[test]
fn a_task_endpoint_shows_the_output_its_run_step_kept() {
    let mut setup = Setup::new("task-run-step", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "INSERT INTO actions (task, step, action, status, error, stdout, stderr)
         VALUES (1, 'poll', 'run', 'failed', 'exit 2', 'checking', 'no network')",
        [],
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let step = &api(&address, "/api/tasks/1")["steps"][0];

    assert_eq!(step["action"], "run");
    assert_eq!(step["error"], "exit 2");
    assert_eq!(step["stdout"], "checking");
    assert_eq!(step["stderr"], "no network");
}

#[test]
fn the_task_endpoint_and_the_tasks_listing_carry_the_tasks_relations() {
    let mut setup = Setup::new("relations", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["relate", "2", "builds-on", "1"]));
    let address = setup.start(&["serve", &setup.factory()]);

    let relations = api(&address, "/api/tasks/1")["relations"].clone();

    assert_eq!(relations.as_array().map(Vec::len), Some(1), "{relations}");
    assert_eq!(relations[0]["task"], 2);
    assert_eq!(relations[0]["kind"], "builds-on");
    assert_eq!(relations[0]["other"], 1);
    assert_eq!(relations, json_of(&setup, "tasks")["tasks"][0]["relations"]);
    assert_eq!(relations, api(&address, "/api/tasks/2")["relations"]);
}

#[test]
fn progress_stores_the_four_fields_that_the_task_endpoint_and_the_tasks_listing_show() {
    let mut setup = Setup::new("progress", SERVE);
    setup.seed();
    let address = setup.start(&["daemon", &setup.factory()]);
    let progress = json!({
        "goal": "Fix the docs",
        "acceptanceCriteria": [
            { "id": "PF1", "description": "cargo test passes", "required": true },
            { "id": "PF2", "description": "a screenshot", "required": false }
        ],
        "latestChange": "Rewrote the intro",
        "nextAction": "Open the PR"
    });

    assert!(
        api(&address, "/api/tasks/1").get("doing").is_none(),
        "no source, no doing"
    );

    succeeded(&setup.priory(&["progress", "1", &progress.to_string()]));

    let task = api(&address, "/api/tasks/1");
    assert_eq!(task["progress"], progress);
    assert_eq!(task["doing"]["text"], "Rewrote the intro");
    assert_eq!(task["doing"]["source"], "progress");
    let listed = &api(&address, "/api/tasks")["tasks"][0];
    assert_eq!(listed["doing"], task["doing"], "the list carries it too");
    assert_eq!(
        api(&address, "/api/tasks")["tasks"][0]["progress"],
        progress
    );
    assert_eq!(json_of(&setup, "tasks")["tasks"][0]["progress"], progress);
}

#[test]
fn a_second_progress_call_with_one_field_keeps_the_others_and_the_trace_records_each_change() {
    let mut setup = Setup::new("progress-merge", SERVE);
    setup.seed();
    let address = setup.start(&["daemon", &setup.factory()]);
    let first = json!({
        "goal": "Fix the docs",
        "acceptanceCriteria": [{ "id": "PF1", "description": "tests pass", "required": true }],
        "latestChange": "Rewrote the intro",
        "nextAction": "Open the PR"
    });
    succeeded(&setup.priory(&["progress", "1", &first.to_string()]));

    succeeded(&setup.priory(&["progress", "1", r#"{"nextAction": "Wait for CI"}"#]));

    let mut merged = first.clone();
    merged["nextAction"] = json!("Wait for CI");
    assert_eq!(api(&address, "/api/tasks/1")["progress"], merged);
    let trace = String::from_utf8(setup.priory(&["trace"]).stdout).unwrap();
    let recorded: Vec<Value> = trace
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|event| event["type"] == "factory.task.progressed")
        .map(|event| {
            assert_eq!(event["data"]["task"], "1");
            event["data"]["progress"].clone()
        })
        .collect();
    assert_eq!(recorded, [first, merged]);
}

#[test]
fn progress_refuses_a_bad_acceptance_criteria_shape_and_stores_nothing() {
    let mut setup = Setup::new("progress-shape", SERVE);
    setup.seed();
    let address = setup.start(&["daemon", &setup.factory()]);

    let refused = setup.priory(&[
        "progress",
        "1",
        r#"{"goal": "Fix the docs", "acceptanceCriteria": [{"id": "PF1", "description": "tests pass"}]}"#,
    ]);

    assert!(!refused.status.success(), "{refused:?}");
    let error = String::from_utf8_lossy(&refused.stderr);
    assert!(error.contains("missing field `required`"), "{error}");
    for positional in [
        r#"{"acceptanceCriteria": [["PF1", "tests pass", true]]}"#,
        r#"["Fix the docs"]"#,
    ] {
        let refused = setup.priory(&["progress", "1", positional]);
        assert!(!refused.status.success(), "{positional}: {refused:?}");
    }
    assert_eq!(api(&address, "/api/tasks/1")["progress"], Value::Null);
}

#[test]
fn a_task_from_an_issue_shows_its_title_description_and_link_and_its_ask_the_title() {
    let mut setup = Setup::new("task-issue", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let issue = json!({ "issue": "ENG-7", "title": "Fix the login",
        "url": "https://linear.app/acme/issue/ENG-7", "issue_description": "Steps\n<b>bold</b>" });
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES ('issue-7', 'linear.issue.entered', 'ENG-7', '2026-11-17T11:00:00Z', ?1, '[]', 'task')",
        [issue.to_string()],
    )
    .unwrap();
    db.execute("UPDATE tasks SET source = 'issue-7' WHERE id = 1", [])
        .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let task = api(&address, "/api/tasks/1");
    let other = api(&address, "/api/tasks/2");
    let asks = api(&address, "/api/asks");

    assert_eq!(task["brief"]["title"], "Fix the login");
    assert_eq!(task["brief"]["description"], "Steps\n<b>bold</b>");
    assert_eq!(task["brief"]["url"], "https://linear.app/acme/issue/ENG-7");
    assert_eq!(task["asks"][0]["task_title"], "Fix the login");
    assert_eq!(asks["asks"][0]["task_title"], "Fix the login");
    let brief = &other["brief"];
    assert_eq!(
        (&brief["title"], &brief["description"], &brief["url"]),
        (&Value::Null, &Value::Null, &Value::Null)
    );
}

#[test]
fn a_task_endpoint_says_what_the_task_spent_so_far() {
    let mut setup = Setup::new("task-spent", SERVE);
    fs::write(
        setup.dir.join("factory/prices.toml"),
        "[\"claude-fake-5\"]\ninput = 1.0\noutput = 0.0\ncache_read = 0.0\ncache_write = 0.0\n",
    )
    .unwrap();
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    // Two steps of 1.5 million input tokens at a dollar per million, and one of another task.
    for (id, task) in [("s1", "1"), ("s2", "1"), ("s3", "2")] {
        let ended = json!({ "type": "factory.step.ended",
            "data": { "task": task, "decider": "model", "model": "claude-fake-5", "tokens": { "input": 1_500_000 } } });
        db.execute(
            "INSERT INTO trace (id, type, time, event) VALUES (?1, 'factory.step.ended', '2026-11-17T10:30:00Z', ?2)",
            [id, &ended.to_string()],
        )
        .unwrap();
    }
    let address = setup.start(&["serve", &setup.factory()]);

    assert_eq!(api(&address, "/api/tasks/1")["spent_usd"], json!(3.0));
}
