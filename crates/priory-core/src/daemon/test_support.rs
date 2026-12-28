use super::*;
use std::fs;

/// A workflow of human steps, each one going to the next.
pub(super) fn workflow(steps: &[&str]) -> String {
    let mut text = format!("start = \"{}\"\n", steps[0]);
    for (at, step) in steps.iter().enumerate() {
        let next = steps.get(at + 1).unwrap_or(&"done");
        text.push_str(&format!(
            "\n[[steps]]\nid = \"{step}\"\ndecides = \"human\"\neffect = \"none\"\n\
             options = [\"go\"]\nnext = {{ go = \"{next}\" }}\n"
        ));
    }
    text
}

/// A log of `count` messages the consumer `c` has yet to read, in the folder `name`.
pub(super) fn backlog(name: &str, count: usize) -> herdr_bus::Bus {
    let home = std::env::temp_dir().join(format!("priory-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let bus = herdr_bus::Bus::open(&home.join("bus.db")).unwrap();
    Log::declare(&bus, &herdr_bus::Output::new(OUTPUT)).unwrap();
    for at in 0..count {
        let message = herdr_bus::Message::new("t.event", serde_json::json!({ "at": at }));
        Log::publish(&bus, OUTPUT, &message).unwrap();
    }
    bus
}

/// The rows `seed` writes. `LOAD_SCALE` multiplies each count, as in the load test.
pub(super) struct Counts {
    pub tasks: i64,
    pub runs: i64,
    pub actions: i64,
    pub waits: i64,
    pub inbox: i64,
    pub outbox: i64,
    /// Runs that have not ended, as a busy machine has.
    pub live: i64,
    /// Done tasks that ended in the last 10 minutes, whose branch no event named yet.
    pub done_lately: i64,
}

impl Counts {
    pub(super) fn scaled() -> Counts {
        let scale: i64 = std::env::var("LOAD_SCALE").map_or(1, |scale| scale.parse().unwrap());
        Counts {
            tasks: 2_000 * scale,
            runs: 5_000 * scale,
            actions: 20_000 * scale,
            waits: 5_000 * scale,
            inbox: 300_000 * scale,
            outbox: 6_000 * scale,
            live: 8,
            done_lately: 2,
        }
    }
}

/// Fills `db` with a state of `counts`: most tasks ended, one in 40 asleep on an open wait, one
/// result per run, `live` runs not ended, 3 KB outbox messages, and an inbox over 30 days of which
/// one row in 30 is a heartbeat. Every 15th inbox row is an action's, every 50th a wait's, so some
/// heartbeats stay referenced. Each task owns its branch, which its check runs name, and
/// `done_lately` tasks ended in the last 10 minutes on a branch no event names.
pub(super) fn seed(db: &Connection, counts: &Counts) {
    let Counts {
        tasks,
        runs,
        actions,
        waits,
        inbox,
        outbox,
        live,
        done_lately,
    } = counts;
    db.execute_batch(&format!(
        "BEGIN;
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {tasks})
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source, repo)
           SELECT i, 'github:acme/shop#' || i, 'w', 'a',
             CASE WHEN i % 40 = 0 THEN 'asleep' WHEN i % 100 = 1 THEN 'blocked'
               WHEN i % 3 = 0 THEN 'done' ELSE 'dropped' END,
             'cli', 'seed-' || i, 'acme/shop'
           FROM n;
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {inbox})
         INSERT INTO inbox (seq, id, type, subject, time, data, links, task, outcome)
           SELECT i, 'seed-' || i,
             CASE WHEN i % 60 = 0 THEN 'priory.runner.alive' WHEN i % 60 = 1 THEN 'priory.diocese.alive'
               WHEN i % 60 < 50 THEN 'github.check_run.completed' ELSE 'priory.task.held' END,
             'github:acme/shop#' || (i % 3000),
             strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-' || (({inbox} - i) * 2592000 / {inbox}) || ' seconds'),
             json_object('repo', 'acme/shop', 'pull_request', i % 3000, 'head_sha', hex(i),
               'head_branch', 'branch-' || (i % 3000),
               'name', 'test (' || (i % 12) || ')', 'conclusion', 'success'),
             '[]', iif(i % 60 >= 50, 1 + i % {tasks}, NULL),
             CASE WHEN i % 60 < 2 OR i % 60 >= 50 THEN 'noted' ELSE 'ignored' END
           FROM n;
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {runs})
         INSERT INTO runs (id, task, step, tmux, session, started, ended, ended_as)
           SELECT i, 1 + (i - 1) % {tasks}, 'a', 'priory-' || i, 'session-' || i,
             strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-' || i || ' minutes'),
             strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-' || i || ' minutes', '+10 minutes'), 'result'
           FROM n;
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {runs})
         INSERT INTO results (run, task, step, outcome, summary, inbox)
           SELECT i, 1 + (i - 1) % {tasks}, 'a', 'passed', 'Seeded result ' || i, i * 7 % {inbox} + 1
           FROM n;
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {actions})
         INSERT INTO actions (task, step, action, status, pull_request, commit_sha, result, inbox)
           SELECT 1 + (i - 1) % {tasks}, 'a', iif(i % 2, 'open_pr', 'comment'),
             iif(i % 5, 'done', 'failed'), 'github:acme/shop#' || (i % 3000), hex(i),
             iif(i % 2, 1 + (i - 1) % {runs}, NULL), iif(i % 2 = 0, i * 15 % {inbox} + 1, NULL)
           FROM n;
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {waits})
         INSERT INTO waits (task, run, kind, resource, head_sha, fired, inbox)
           SELECT 1 + (i - 1) % {tasks}, 1 + (i - 1) % {runs},
             CASE i % 4 WHEN 0 THEN 'pull_request' WHEN 1 THEN 'review' ELSE 'checks' END,
             'github:acme/shop#' || (1 + (i - 1) % {tasks}), hex(i),
             iif((1 + (i - 1) % {tasks}) % 40 = 0, NULL, strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
             iif(i % 2 = 0, i * 50 % {inbox} + 1, NULL)
           FROM n;
         WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {outbox})
         INSERT INTO outbox (task, run, text, state, confirmed)
           SELECT 1 + (i - 1) % {tasks}, 1 + (i - 1) % {runs}, replace(hex(zeroblob(1500)), '00', 'ab'),
             iif(i % 5 = 0, 'queued', 'confirmed'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
           FROM n;
         UPDATE tasks SET entered = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE entered IS NULL;
         INSERT INTO owns (task, resource) SELECT id, 'github:acme/shop@branch-' || id FROM tasks;
         UPDATE tasks SET changed = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 days');
         UPDATE tasks SET state = 'done'
           WHERE id IN (SELECT id FROM tasks WHERE state = 'dropped' ORDER BY id DESC LIMIT {done_lately});
         UPDATE owns SET resource = 'github:acme/shop@unnamed-' || task
           WHERE task IN (SELECT id FROM tasks WHERE state = 'done'
             AND changed >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-10 minutes'));
         UPDATE runs SET ended = NULL, ended_as = NULL
           WHERE id IN (SELECT min(id) FROM runs WHERE task % 40 = 0 GROUP BY task LIMIT {live});
         INSERT INTO leases (runner, alive) VALUES ('desk', unixepoch());
         INSERT INTO diocese (id, last, back) VALUES (1, unixepoch(), unixepoch());
         COMMIT;"
    ))
    .unwrap();
}
