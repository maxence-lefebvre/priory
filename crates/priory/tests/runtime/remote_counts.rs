//! A view-only machine counts every runner's task states, ended tasks, runs, merges and attention,
//! and each runner counts its own once.

use super::*;

/// `args` on `setup` as JSON, which must succeed.
fn json_of(setup: &Setup, args: &[&str]) -> serde_json::Value {
    let output = setup.priory(args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

/// The rows of `list` whose key is `key`.
fn keyed<'a>(list: &'a serde_json::Value, key: &str) -> Vec<&'a serde_json::Value> {
    list.as_array()
        .unwrap()
        .iter()
        .filter(|row| row["key"] == key)
        .collect()
}

/// Waits until `done` holds for `GET path` on `address`, and returns its body.
fn until_get(
    address: &str,
    path: &str,
    done: impl Fn(&serde_json::Value) -> bool,
) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (status, body) = runner_http(address, "GET", path, "");
        assert_eq!(status, 200, "{body}");
        if done(&body) {
            return body;
        }
        assert!(Instant::now() < deadline, "{path} never as wanted: {body}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Answers the ask `asked_on_a` gives runner `a`.
fn approve(a: &Setup, ask: &str) {
    let answered = a.priory(&["answer", ask, "approved", "--revision", "1"]);
    assert!(
        answered.status.success(),
        "{}",
        String::from_utf8_lossy(&answered.stderr)
    );
}

#[test]
fn a_view_only_machine_shows_another_runners_task_in_its_state_and_ended_in_the_queues_last_day() {
    let (a, _laptop, ask, address) = asked_on_a_viewed("view-only-states");
    let own = json_of(&a, &["tasks", "--json"]);
    let state = keyed(&own["tasks"], ASKED_KEY)[0]["state"]
        .as_str()
        .unwrap()
        .to_owned();

    let task = until_task(&address, ASKED_KEY, "a", |task| {
        task.is_some_and(|task| task["state"] == state.as_str())
    })
    .unwrap();
    assert_eq!(task["id"], json!(null), "{task}");
    // The view lists the task where its runner's own queue lists it.
    let theirs = json_of(&a, &["queue", "--json"]);
    let (_, ours) = runner_http(&address, "GET", "/api/queue", "");
    for part in ["waiting", "asleep"] {
        assert_eq!(
            keyed(&ours[part], ASKED_KEY).len(),
            keyed(&theirs[part], ASKED_KEY).len(),
            "{part}: {ours} against {theirs}"
        );
    }
    let (_, desk) = runner_http(&address, "GET", "/api/desk", "");
    assert_eq!(
        desk["counts"]["asleep"],
        json!(keyed(&theirs["asleep"], ASKED_KEY).len()),
        "{desk}"
    );

    approve(&a, &ask);

    let task = until_task(&address, ASKED_KEY, "a", |task| {
        task.is_some_and(|task| task["state"] == "done")
    })
    .unwrap();
    assert_eq!(task["hold"], "ended", "{task}");
    let queue = until_get(&address, "/api/queue", |queue| {
        !keyed(&queue["ended"], ASKED_KEY).is_empty()
    });
    let ended = keyed(&queue["ended"], ASKED_KEY);
    assert_eq!(ended.len(), 1, "{queue}");
    assert_eq!(ended[0]["runner"], "a", "{queue}");
    assert_eq!(ended[0]["state"], "done", "{queue}");
    assert!(ended[0]["ended"].is_string(), "{queue}");
    // Its runner lists its own ended task once, not again from its own held message.
    let theirs = json_of(&a, &["queue", "--json"]);
    assert_eq!(keyed(&theirs["ended"], ASKED_KEY).len(), 1, "{theirs}");
}

#[test]
fn a_view_only_machine_lists_another_runners_runs_recent_and_live() {
    let (a, _laptop, _ask, address) = asked_on_a_viewed("view-only-runs");
    // A runner posts the runs of the last 8 days by the database's clock.
    let (run, ended): (i64, String) = rusqlite::Connection::open(a.dir.join("priory.db"))
        .unwrap()
        .query_row(
            "INSERT INTO runs (task, step, tmux, session, started, ended, ended_as, agent)
             VALUES (1, 'approve', 'gone', 'gone',
               strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-2 hours'),
               strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 hour'), 'exited', 'implementer')
             RETURNING id, ended",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    logged(
        &a,
        "priory.run.posted",
        json!({ "runner": "a", "run": run, "end": "exited" }),
    );
    // A live run, as runner `a` posts one when it starts.
    a.publish(&Message::new(
        "priory.run.posted",
        json!({
            "runner": "a", "run": run + 1, "key": ASKED_KEY, "title": null, "step": "approve",
            "agent": "implementer", "started": ended, "ended": null, "end": null,
            "outcome": null, "model": null, "tokens": null,
        }),
    ));

    let runs = until_get(&address, "/api/runs", |runs| {
        keyed(&runs["runs"], ASKED_KEY).len() == 2
    });
    let listed = keyed(&runs["runs"], ASKED_KEY);
    assert_eq!(
        listed
            .iter()
            .map(|run| (&run["run"], &run["runner"], &run["ended"]))
            .collect::<Vec<_>>(),
        [
            (&json!(run + 1), &json!("a"), &json!(null)),
            (&json!(run), &json!("a"), &json!(ended)),
        ],
        "{runs}"
    );
    let (_, queue) = runner_http(&address, "GET", "/api/queue", "");
    let live = keyed(&queue["running"], ASKED_KEY);
    assert_eq!(live.len(), 1, "{queue}");
    assert_eq!(live[0]["run"], json!(run + 1), "{queue}");
    // Running now's read lists the live run alone, with its runner and key and no task here.
    let (_, live) = runner_http(&address, "GET", "/api/runs?live=1", "");
    let live = keyed(&live["runs"], ASKED_KEY);
    assert_eq!(
        live.iter()
            .map(|run| (&run["run"], &run["runner"], &run["task"]))
            .collect::<Vec<_>>(),
        [(&json!(run + 1), &json!("a"), &json!(null))],
    );
    // Its runner lists its own run once, from its runs table only.
    let theirs = json_of(&a, &["runs", "--json"]);
    assert_eq!(keyed(&theirs["runs"], ASKED_KEY).len(), 1, "{theirs}");
}

#[test]
fn a_view_only_machine_counts_the_merges_of_another_runners_tasks_once() {
    let (a, laptop, _ask, _address) = asked_on_a_viewed("view-only-merges");
    rusqlite::Connection::open(a.dir.join("priory.db"))
        .unwrap()
        .execute_batch(
            "INSERT INTO owns (task, resource) VALUES (1, 'github:owner/repo#9');
             INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES
               ('merged-9', 'github.pull_request.closed', 'owner/repo#9', '2026-11-21T09:00:00Z',
                '{\"merged\":true}', '[]', 'stored');",
        )
        .unwrap();
    logged(
        &a,
        "priory.pr.merged",
        json!({ "runner": "a", "pull_request": "owner/repo#9", "key": ASKED_KEY }),
    );
    let costs = |setup: &Setup| {
        let factory = setup.dir.join("factory");
        let args = [
            "costs",
            factory.to_str().unwrap(),
            "--since",
            "2026-11-01T00:00:00Z",
            "--json",
        ];
        json_of(setup, &args)["current"]["merges"].clone()
    };

    let deadline = Instant::now() + Duration::from_secs(60);
    while costs(&laptop) != json!(1) {
        assert!(Instant::now() < deadline, "{}", costs(&laptop));
        std::thread::sleep(Duration::from_millis(100));
    }
    // Its runner counts the merge once, though it reads its own message back.
    assert_eq!(costs(&a), json!(1));
}

#[test]
fn a_view_only_machine_counts_the_persons_answer_to_another_runners_ask() {
    let (a, laptop, ask, address) = asked_on_a_viewed("view-only-attention");
    approve(&a, &ask);
    until_ask(&address, &format!("a:{ask}"), |ask| {
        ask["state"] == "answered"
    });
    let attention = |setup: &Setup| {
        let report = json_of(
            setup,
            &[
                "report",
                "attention",
                "--since",
                "2026-11-01T00:00:00Z",
                "--json",
            ],
        );
        (
            report["acts"].clone(),
            report["split"][0]["waits"]["acted"].clone(),
        )
    };

    let theirs = attention(&a);
    assert_eq!(theirs.0, json!(1), "{theirs:?}");
    assert_eq!(attention(&laptop), theirs);
}

#[test]
fn a_runner_posts_the_end_of_a_run_it_started_9_days_ago_and_the_model_its_trace_names_later() {
    let (a, _laptop, _ask, address) = asked_on_a_viewed("view-only-old-run");
    let db = rusqlite::Connection::open(a.dir.join("priory.db")).unwrap();
    let run: i64 = db
        .query_row(
            "INSERT INTO runs (task, step, tmux, session, started, ended, ended_as, agent)
             VALUES (1, 'approve', 'gone', 'gone',
               strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-9 days'),
               strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 minute'), 'exited', 'implementer')
             RETURNING id",
            [],
            |row| row.get(0),
        )
        .unwrap();
    logged(
        &a,
        "priory.run.posted",
        json!({ "runner": "a", "run": run, "end": "exited", "model": null }),
    );
    until_get(&address, "/api/runs?all=1", |runs| {
        keyed(&runs["runs"], ASKED_KEY)
            .iter()
            .any(|listed| listed["run"] == run && listed["end"] == "exited")
    });

    let event = json!({ "data": { "run": run.to_string(), "model": "m-late",
        "tokens": { "input": 5, "output": 1, "cache_read": 0, "cache_write": 0 } } });
    db.execute(
        "INSERT INTO trace (id, type, time, event) VALUES ('late-end', 'factory.step.ended',
           strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?1)",
        [event.to_string()],
    )
    .unwrap();

    logged(
        &a,
        "priory.run.posted",
        json!({ "runner": "a", "run": run, "model": "m-late" }),
    );
    let runs = until_get(&address, "/api/runs?all=1", |runs| {
        keyed(&runs["runs"], ASKED_KEY)
            .iter()
            .any(|listed| listed["run"] == run && listed["model"] == "m-late")
    });
    let listed = keyed(&runs["runs"], ASKED_KEY);
    assert_eq!(listed[0]["tokens"]["input"], json!(5), "{runs}");
}

#[test]
fn a_view_only_machine_drops_the_live_run_of_a_runner_retired_or_lapsed() {
    let (a, mut laptop, _ask, address) = asked_on_a_viewed("view-only-gone-runs");
    a.publish(&Message::new(
        "priory.run.posted",
        json!({
            "runner": "a", "run": 9999, "key": ASKED_KEY, "title": null, "step": "approve",
            "agent": "implementer", "started": T0, "ended": null, "end": null,
            "outcome": null, "model": null, "tokens": null,
        }),
    ));
    let live = |queue: &serde_json::Value| keyed(&queue["running"], ASKED_KEY).len();
    until_get(&address, "/api/queue", |queue| live(queue) == 1);

    // Runner `a` leaves the factory: it can post no end any more.
    let file = laptop.dir.join("factory/runners/a.toml");
    let settings = fs::read_to_string(&file).unwrap();
    fs::remove_file(&file).unwrap();
    until_get(&address, "/api/queue", |queue| live(queue) == 0);
    fs::write(&file, settings).unwrap();
    until_get(&address, "/api/queue", |queue| live(queue) == 1);

    // Years on, runner `a`'s lease is over.
    laptop.crash();
    let address = laptop.start_viewing("2030-01-01T00:00:00Z");
    let queue = until_get(&address, "/api/queue", |queue| live(queue) == 0);
    let (_, runs) = runner_http(&address, "GET", "/api/runs?all=1", "");
    assert!(keyed(&runs["runs"], ASKED_KEY).is_empty(), "{runs} {queue}");
}
