//! How long `GET /api/runbooks` takes on a migration's scale: 10 groups, 60 open pull requests and
//! 200 tasks. It prints the time and asserts nothing on it, since a loaded machine stretches it.

use crate::state;
use rusqlite::{Connection, params};
use serde_json::json;
use std::time::Instant;

const REPO: &str = "acme/api";
const RUNBOOK: &str = "runbook:framework-move";

/// A state of runner `a` with the runbook, its count of 10 groups, 60 open pull requests with a
/// check each, three of each group's six in one stack, and 200 tasks, one in ten on runner `b`.
pub(super) fn migration() -> Connection {
    let db = state::memory();
    db.execute_batch(&format!(
        "INSERT INTO runner (id, name) VALUES (1, 'a');
         INSERT INTO runbooks (key, title, by, opened)
           VALUES ('{RUNBOOK}', 'Framework move', 'ana', '2027-01-04T09:00:00Z');"
    ))
    .unwrap();
    let mut groups = Vec::new();
    let mut seq = 0;
    let mut event = |db: &Connection, kind: &str, subject: &str, data: serde_json::Value| {
        seq += 1;
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES (?1, ?2, ?3, '2027-01-21T14:00:00Z', ?4, '[]', 'routed')",
            params![format!("e{seq}"), kind, subject, data.to_string()],
        )
        .unwrap();
    };
    let mut task = 0;
    for group in 0..10 {
        let issue = match group % 2 {
            0 => format!("github:{REPO}#{}", 400 + group),
            _ => format!("linear:ENG-{}", 410 + group),
        };
        let mut pulls = Vec::new();
        for at in 0..6 {
            let number = 500 + group * 6 + at;
            let head = format!("g{group}-{at}");
            let base = match at {
                1 | 2 => format!("g{group}-{}", at - 1),
                _ => "main".to_owned(),
            };
            let subject = format!("{REPO}#{number}");
            let sha = format!("{number:040}");
            event(
                &db,
                "github.pull_request.opened",
                &subject,
                json!({ "repo": REPO, "pull_request": number, "base_branch": base,
                        "head_branch": head, "head_sha": sha, "title": format!("Port {head}") }),
            );
            event(
                &db,
                "github.check_run.completed",
                &subject,
                json!({ "repo": REPO, "pull_request": number, "head_sha": sha, "name": "test",
                        "conclusion": "success", "app": "github-actions", "origin": "o",
                        "github_id": number, "pending": 0, "failing": 0, "cancelled": 0 }),
            );
            pulls.push(json!({ "pull_request": format!("github:{subject}"), "count": 1 }));
        }
        for at in 0..20 {
            task += 1;
            let key = match at {
                0 => issue.clone(),
                _ => format!("cli:g{group}-{at}"),
            };
            let state = if at < 6 { "running" } else { "done" };
            if at % 10 == 9 {
                db.execute_batch(&format!(
                    "INSERT INTO claims (key, runner, request) VALUES ('{key}', 'b', 'r{task}');
                     INSERT INTO held_states (key, runner, state, step, changed)
                       VALUES ('{key}', 'b', '{state}', 'build', '2027-01-21T13:00:00Z');
                     INSERT INTO remote_task_posts (runner, key, version, data) VALUES ('b', '{key}', 1,
                       json_object('key', '{key}', 'state', '{state}', 'step', 'build',
                         'pull_request', json_object('repo', '{REPO}', 'number', {})));",
                    500 + group * 6 + 5
                ))
                .unwrap();
                continue;
            }
            db.execute(
                "INSERT INTO tasks (key, workflow, step, state, trigger, source)
                 VALUES (?1, 'code', 'build', ?2, 't', ?3)",
                params![key, state, format!("s{task}")],
            )
            .unwrap();
            let id = db.last_insert_rowid();
            db.execute(
                "INSERT INTO owns (task, resource) VALUES (?1, ?2)",
                params![id, key],
            )
            .unwrap();
            if at < 6 {
                let number = 500 + group * 6 + at;
                db.execute(
                    "INSERT INTO pull_requests (task, resource, branch, base)
                     VALUES (?1, ?2, ?3, 'main')",
                    params![
                        id,
                        format!("github:{REPO}#{number}"),
                        format!("g{group}-{at}")
                    ],
                )
                .unwrap();
            }
        }
        groups.push(json!({
            "key": format!("g{group}"), "title": format!("Group {group}"), "issue": issue,
            "total": 20, "merged": 8, "in_pull_request": 6, "left": 6, "set_aside": [],
            "pull_requests": pulls,
        }));
    }
    groups.push(
        json!({ "key": "unknown", "title": "No group", "total": 0, "merged": 0,
                        "in_pull_request": 0, "left": 0, "set_aside": [] }),
    );
    event(
        &db,
        "priory.count.taken",
        RUNBOOK,
        json!({ "runbook": RUNBOOK, "started": "2027-01-21T14:05:00Z",
                "commit": "3f2a1c9e8d7b6a5f4e3d2c1b0a9f8e7d6c5b4a39", "branch": "main",
                "unit": "operation", "units": "operations", "repo": REPO, "runner": null,
                "count": { "version": 1, "total": 200, "groups": groups } }),
    );
    db.execute(
        "UPDATE inbox SET outcome = 'noted' WHERE type = 'priory.count.taken'",
        [],
    )
    .unwrap();
    db
}

#[test]
fn the_runbooks_read_of_a_migration_of_10_groups_60_pull_requests_and_200_tasks_is_timed() {
    let db = migration();
    let mut best = u128::MAX;
    let mut bytes = 0;
    for _ in 0..5 {
        let began = Instant::now();
        let shown = crate::runbook::list(&db).unwrap();
        best = best.min(began.elapsed().as_micros());
        bytes = shown.to_string().len();
    }
    assert!(
        bytes < 256 * 1024,
        "{bytes} bytes is over the endpoint's cap"
    );
    println!("GET /api/runbooks: best of 5 {best} us, {bytes} bytes");
}
