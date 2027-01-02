//! A published count, tasks here and on another runner, and pull requests, read back as
//! `GET /api/runbooks` serves the runbook's groups.

use crate::state;
use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::COUNT_TAKEN;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

const REPO: &str = "acme/api";
const RUNBOOK: &str = "runbook:framework-move";

fn event(db: &Connection, kind: &str, number: i64, data: Value) {
    let mut data = data;
    data["repo"] = json!(REPO);
    data["pull_request"] = json!(number);
    db.execute(
        "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
         VALUES (?1, ?2, ?3, '2027-01-21T14:00:00Z', ?4, '[]', 'routed')",
        params![
            uuid::Uuid::new_v4().to_string(),
            kind,
            format!("{REPO}#{number}"),
            data.to_string()
        ],
    )
    .unwrap();
}

/// Open pull request `number` from branch `head` onto `base`, with one check of `conclusion`.
fn opened(db: &Connection, number: i64, base: &str, head: &str, conclusion: Option<&str>) {
    let sha = format!("{number:040}");
    event(
        db,
        "github.pull_request.opened",
        number,
        json!({ "base_branch": base, "head_branch": head, "head_sha": sha, "title": head }),
    );
    if let Some(conclusion) = conclusion {
        event(
            db,
            "github.check_run.completed",
            number,
            json!({ "head_sha": sha, "name": "test", "conclusion": conclusion,
                    "app": "github-actions", "origin": "o", "github_id": number,
                    "pending": 0, "failing": 0, "cancelled": 0 }),
        );
    }
}

fn task(db: &Connection, key: &str, state: &str, pull: Option<i64>) {
    db.execute(
        "INSERT INTO tasks (key, workflow, step, state, trigger, source)
         VALUES (?1, 'code', 'build', ?2, 't', ?1)",
        params![key, state],
    )
    .unwrap();
    let id = db.last_insert_rowid();
    db.execute(
        "INSERT INTO owns (task, resource) VALUES (?1, ?2)",
        params![id, key],
    )
    .unwrap();
    if let Some(number) = pull {
        db.execute(
            "INSERT INTO pull_requests (task, resource, branch, base) VALUES (?1, ?2, 'b', 'main')",
            params![id, format!("github:{REPO}#{number}")],
        )
        .unwrap();
    }
}

fn group(key: &str, issue: Option<&str>, parts: [u64; 3], pulls: &[i64]) -> Value {
    let [merged, in_pull_request, left] = parts;
    let mut group = json!({
        "key": key, "title": key, "total": merged + in_pull_request + left, "merged": merged,
        "in_pull_request": in_pull_request, "left": left, "set_aside": [],
        "pull_requests": pulls.iter()
            .map(|number| json!({ "pull_request": format!("github:{REPO}#{number}"), "count": 1 }))
            .collect::<Vec<_>>(),
    });
    if let Some(issue) = issue {
        group["issue"] = json!(issue);
    }
    group
}

/// Runner `a`'s state after it noted the count and read the pull requests and tasks.
fn migration() -> Connection {
    let mut db = state::memory();
    db.execute_batch(&format!(
        "INSERT INTO runner (id, name) VALUES (1, 'a');
         INSERT INTO runbooks (key, title, by, opened)
           VALUES ('{RUNBOOK}', 'Framework move', 'ana', '2027-01-04T09:00:00Z');"
    ))
    .unwrap();
    // Billing: a stack of 3, whose lowest a failed task owns.
    opened(&db, 531, "main", "billing-1", Some("success"));
    opened(&db, 532, "billing-1", "billing-2", Some("success"));
    opened(&db, 533, "billing-2", "billing-3", Some("success"));
    task(&db, "cli:billing-2", "failed", Some(531));
    // Orders, on a Linear issue: a draft with green checks, and the task of the issue's key.
    opened(&db, 552, "main", "orders-4", Some("success"));
    event(
        &db,
        "github.pull_request.draft_state",
        552,
        json!({ "draft": true }),
    );
    task(&db, "linear:ENG-412", "running", None);
    // Search: a pull request ready to review, and no task.
    opened(&db, 548, "main", "search-3", None);
    // Inventory: runner b's task, which its post joins through its pull request.
    opened(&db, 559, "main", "inventory-1", None);
    event(
        &db,
        "github.pull_request.draft_state",
        559,
        json!({ "draft": true }),
    );
    db.execute_batch(&format!(
        "INSERT INTO claims (key, runner, request) VALUES ('cli:inventory-1', 'b', 'r1');
         INSERT INTO held_states (key, runner, state, step, changed)
           VALUES ('cli:inventory-1', 'b', 'running', 'build', '2027-01-21T13:00:00Z');
         INSERT INTO remote_task_posts (runner, key, version, data) VALUES ('b', 'cli:inventory-1', 1,
           json_object('key', 'cli:inventory-1', 'pull_request',
             json_object('repo', '{REPO}', 'number', 559)));"
    ))
    .unwrap();
    // A task of another group's issue stays out of these.
    task(&db, "github:acme/api#999", "running", None);

    let groups = [
        group(
            "billing",
            Some("github:acme/api#401"),
            [22, 12, 6],
            &[531, 532, 533],
        ),
        group("orders", Some("linear:ENG-412"), [20, 6, 7], &[552]),
        group("search", Some("github:acme/api#402"), [14, 9, 8], &[548]),
        group(
            "inventory",
            Some("github:acme/api#403"),
            [10, 4, 12],
            &[559],
        ),
        group("accounts", Some("github:acme/api#404"), [28, 0, 0], &[]),
        group("unknown", None, [0, 0, 0], &[]),
    ];
    let total: u64 = groups
        .iter()
        .map(|group| group["total"].as_u64().unwrap())
        .sum();
    let message = Message::new(
        COUNT_TAKEN,
        json!({ "runbook": RUNBOOK, "started": "2027-01-21T14:05:00Z",
                "commit": "3f2a1c9e8d7b6a5f4e3d2c1b0a9f8e7d6c5b4a39", "branch": "main",
                "unit": "operation", "units": "operations", "repo": REPO, "runner": null,
                "count": { "version": 1, "total": total, "groups": groups } }),
    )
    .subject(RUNBOOK);
    let tx = db.transaction().unwrap();
    super::handle(&tx, &Factory::default(), &message).unwrap();
    tx.commit().unwrap();
    db
}

fn groups(db: &Connection) -> Vec<Value> {
    let listed = crate::runbook::list(db).unwrap();
    let count = &listed["runbooks"][0]["count"];
    assert!(count["failed"].is_null(), "{count}");
    count["groups"].as_array().unwrap().clone()
}

fn keys(tasks: &Value) -> Vec<(&str, Option<&str>)> {
    tasks
        .as_array()
        .unwrap()
        .iter()
        .map(|task| (task["key"].as_str().unwrap(), task["runner"].as_str()))
        .collect()
}

#[test]
fn a_published_count_s_groups_join_their_tasks_and_stacks_and_list_stuck_and_your_turn_first() {
    let db = migration();
    let groups = groups(&db);
    let by = |key: &str| groups.iter().find(|group| group["key"] == key).unwrap();

    let order: Vec<(&str, &str)> = groups
        .iter()
        .map(|group| {
            (
                group["key"].as_str().unwrap(),
                group["state"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        order,
        [
            ("billing", "stopped"),
            ("search", "yours"),
            ("orders", "running"),
            ("inventory", "running"),
            ("accounts", "done"),
            ("unknown", "unknown"),
        ]
    );

    let billing = by("billing");
    assert_eq!(keys(&billing["tasks"]), [("cli:billing-2", None)]);
    assert_eq!(
        billing["stacks"],
        json!([{
            "pull_requests": ["acme/api#531", "acme/api#532", "acme/api#533"],
            "top": "acme/api#533", "url": "https://github.com/acme/api/pull/533",
            "status": "ready to review", "draft": false,
        }]),
        "a stack of 3 links to its top, and takes its lowest one's status"
    );

    let orders = by("orders");
    assert_eq!(
        keys(&orders["tasks"]),
        [("linear:ENG-412", None)],
        "a Linear issue's task"
    );
    assert_eq!(orders["stacks"][0]["status"], "draft");
    assert_eq!(
        orders["stacks"][0]["draft"], true,
        "a draft is never ready to review"
    );

    let inventory = by("inventory");
    assert_eq!(keys(&inventory["tasks"]), [("cli:inventory-1", Some("b"))]);
    assert_eq!(inventory["tasks"][0]["step"], "build");
    assert_eq!(inventory["tasks"][0]["pull_request"], "acme/api#559");

    assert_eq!(by("search")["tasks"], json!([]));
    assert_eq!(by("accounts")["stacks"], json!([]));
    assert!(
        groups
            .iter()
            .flat_map(|group| group["tasks"].as_array().unwrap())
            .all(|task| task["key"] != "github:acme/api#999"),
        "a task of no group's issue joins none"
    );
}

#[test]
fn a_group_s_state_stays_live_when_its_newest_count_failed() {
    let mut db = migration();
    let message = Message::new(
        priory_intake::intake::COUNT_FAILED,
        json!({ "runbook": RUNBOOK, "started": "2027-01-21T16:05:00Z", "commit": null,
                "branch": null, "reason": "It timed out after 120 s.", "runner": null }),
    )
    .subject(RUNBOOK);
    let tx = db.transaction().unwrap();
    super::handle(&tx, &Factory::default(), &message).unwrap();
    tx.commit().unwrap();
    db.execute(
        "UPDATE tasks SET state = 'done' WHERE key = 'cli:billing-2'",
        [],
    )
    .unwrap();

    let listed = crate::runbook::list(&db).unwrap();
    let count = &listed["runbooks"][0]["count"];
    assert_eq!(count["failed"]["reason"], "It timed out after 120 s.");
    let billing = count["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["key"] == "billing")
        .unwrap();
    assert_eq!(
        billing["state"], "yours",
        "its task is done now, and its stack ready to review"
    );
}

/// Runner `a`'s state after it noted a count of one group per entry of `tasks`, keyed by that
/// group's issue, each task as `(state, changed)`, with no pull request.
/// A group's name and its tasks, each as `(state, changed)`, oldest first.
type Tasks<'a> = (&'a str, &'a [(&'a str, &'a str)]);

fn one_group_each(tasks: &[Tasks]) -> Connection {
    let mut db = state::memory();
    db.execute_batch(&format!(
        "INSERT INTO runner (id, name) VALUES (1, 'a');
         INSERT INTO runbooks (key, title, by, opened)
           VALUES ('{RUNBOOK}', 'Framework move', 'ana', '2027-01-04T09:00:00Z');"
    ))
    .unwrap();
    let mut groups = Vec::new();
    for (at, (name, states)) in tasks.iter().enumerate() {
        let issue = format!("github:{REPO}#{}", 400 + at);
        for (part, (state, changed)) in states.iter().enumerate() {
            // A newer task of the issue is its next part: the key a failed task leaves free.
            let key = format!("{issue}.{part}");
            task(&db, &key, state, None);
            let id: i64 = db
                .query_row("SELECT id FROM tasks WHERE key = ?1", [&key], |row| {
                    row.get(0)
                })
                .unwrap();
            db.execute(
                "UPDATE tasks SET changed = ?2 WHERE id = ?1",
                params![id, changed],
            )
            .unwrap();
            db.execute(
                "INSERT INTO owns (task, resource) VALUES (?1, ?2)",
                params![id, issue],
            )
            .unwrap();
            // An asleep task waits on a time, and the asking one on its ask alone.
            if *state == "asleep" && *name != "an open ask" {
                db.execute(
                    "INSERT INTO runs (task, step, tmux, session) VALUES (?1, 'build', 't', ?2)",
                    params![id, format!("s{id}")],
                )
                .unwrap();
                let run = db.last_insert_rowid();
                db.execute(
                    "INSERT INTO waits (task, run, kind, until)
                     VALUES (?1, ?2, 'time', '2099-01-01T00:00:00Z')",
                    params![id, run],
                )
                .unwrap();
            }
            if *name == "an open ask" {
                db.execute(
                    "INSERT INTO asks (task, step, kind, question, options)
                     VALUES (?1, 'build', 'agent', 'Which framework?', '[]')",
                    [id],
                )
                .unwrap();
            }
        }
        groups.push(group(name, Some(&issue), [1, 0, 1], &[]));
    }
    let total: u64 = groups
        .iter()
        .map(|group| group["total"].as_u64().unwrap())
        .sum();
    let message = Message::new(
        COUNT_TAKEN,
        json!({ "runbook": RUNBOOK, "started": "2027-01-21T14:05:00Z",
                "commit": "3f2a1c9e8d7b6a5f4e3d2c1b0a9f8e7d6c5b4a39", "branch": "main",
                "unit": "operation", "units": "operations", "repo": REPO, "runner": null,
                "count": { "version": 1, "total": total, "groups": groups } }),
    )
    .subject(RUNBOOK);
    let tx = db.transaction().unwrap();
    super::handle(&tx, &Factory::default(), &message).unwrap();
    tx.commit().unwrap();
    db
}

#[test]
fn each_task_state_gives_its_group_the_state_the_ladder_gives_it() {
    const EARLY: &str = "2027-01-20T10:00:00Z";
    const LATE: &str = "2027-01-21T10:00:00Z";
    let cases: &[(Tasks, &str)] = &[
        (("blocked", &[("blocked", EARLY)]), "stopped"),
        (("held", &[("held", EARLY)]), "next"),
        (("queued", &[("queued", EARLY)]), "next"),
        (("asleep", &[("asleep", EARLY)]), "next"),
        (("running", &[("running", EARLY)]), "running"),
        (("an open ask", &[("asleep", EARLY)]), "yours"),
        (("failed", &[("failed", EARLY)]), "stopped"),
        (("done", &[("done", EARLY)]), "next"),
        (("dropped", &[("dropped", EARLY)]), "next"),
        (
            (
                "failed, then running",
                &[("failed", EARLY), ("running", LATE)],
            ),
            "running",
        ),
        (
            ("failed, then done", &[("failed", EARLY), ("done", LATE)]),
            "next",
        ),
        (
            ("done, then failed", &[("done", EARLY), ("failed", LATE)]),
            "stopped",
        ),
    ];
    let tasks: Vec<Tasks> = cases.iter().map(|(tasks, _)| *tasks).collect();
    let db = one_group_each(&tasks);
    let shown = groups(&db);

    for ((name, _), expected) in cases {
        let group = shown.iter().find(|group| group["key"] == *name).unwrap();
        assert_eq!(group["state"], *expected, "{name}: {group}");
    }
    let blocked = shown
        .iter()
        .find(|group| group["key"] == "blocked")
        .unwrap();
    assert_eq!(blocked["tasks"][0]["stops"], true);
    let replaced = shown
        .iter()
        .find(|group| group["key"] == "failed, then done")
        .unwrap();
    assert!(
        replaced["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|task| task["stops"] == false),
        "{replaced}"
    );
}

#[test]
fn red_checks_on_a_stack_s_lowest_pull_request_stop_its_group_whatever_its_tasks_say() {
    let db = migration();
    opened(&db, 570, "main", "red-1", Some("failure"));
    db.execute(
        "UPDATE inbox SET data = json_set(data, '$.count.groups[2].pull_requests',
           json('[{\"pull_request\": \"github:acme/api#570\", \"count\": 1}]'))
         WHERE type = ?1",
        [COUNT_TAKEN],
    )
    .unwrap();
    task(&db, "github:acme/api#402", "running", None);

    let search = groups(&db)
        .into_iter()
        .find(|group| group["key"] == "search")
        .unwrap();
    assert_eq!(search["stacks"][0]["status"], "test failing");
    assert_eq!(search["state"], "stopped", "{search}");
}
