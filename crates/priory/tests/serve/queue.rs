use super::*;

#[test]
fn the_queue_and_tasks_list_each_condition_of_a_hold_and_whether_it_is_met() {
    let mut setup = Setup::new("held", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "UPDATE tasks SET state = 'held', reason = 'held: b, until tomorrow and until task 2 ends'
           WHERE id = 1;
         INSERT INTO holds (task, reason, kind, until, target, resume, met, met_as) VALUES
           (1, 'b', 'time', '2099-01-01T09:00:00Z', NULL, 'queued', NULL, NULL),
           (1, 'b', 'task', NULL, 2, 'queued', '2026-11-20T10:00:00Z', 'task 2 is done');",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let conditions = json!([
        { "id": 1, "kind": "time", "until": "2099-01-01T09:00:00Z", "task": null, "resource": null,
          "met": null, "met_as": null },
        { "id": 2, "kind": "task", "until": null, "task": 2, "resource": null,
          "met": "2026-11-20T10:00:00Z", "met_as": "task 2 is done" },
    ]);

    let waiting = &api(&address, "/api/queue")["waiting"];

    assert_eq!(
        [
            &waiting[0]["id"],
            &waiting[0]["position"],
            &waiting[1]["id"],
            &waiting[1]["position"]
        ],
        [&json!(2), &json!(1), &json!(1), &Value::Null]
    );
    assert_eq!(waiting[1]["conditions"], conditions);
    assert_eq!(waiting[0]["conditions"], Value::Null);
    assert_eq!(api(&address, "/api/tasks/1")["conditions"], conditions);
    let tasks = json_of(&setup, "tasks");
    let held = tasks["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|task| task["id"] == 1);
    assert_eq!(held.unwrap()["conditions"], conditions);
    assert_eq!(api(&address, "/api/tasks/2")["position"], 1);
}

#[test]
fn the_queue_lists_each_asleep_task_with_what_it_waits_on_and_since_when() {
    let mut setup = Setup::new("queue-asleep", SERVE);
    setup.seed();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "UPDATE tasks SET state = 'asleep' WHERE id = 1;
         UPDATE tasks SET changed = '2026-11-17T10:00:00Z' WHERE id = 1;
         INSERT INTO runs (task, step, tmux, session, ended, ended_as)
           VALUES (1, 'implement', 'priory-1', 's1', '2026-11-17T10:00:00Z', 'asleep');
         INSERT INTO waits (task, run, kind, resource, until, created) VALUES
           (1, (SELECT max(id) FROM runs WHERE task = 1), 'review', 'github:owner/repo#7', NULL,
            '2026-11-17T10:00:00Z'),
           (1, (SELECT max(id) FROM runs WHERE task = 1), 'time', NULL, '2026-11-18T09:00:00Z',
            '2026-11-17T10:01:00Z');",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let asleep = api(&address, "/api/queue")["asleep"].clone();

    assert_eq!(asleep, json_of(&setup, "queue")["asleep"]);
    assert_eq!(asleep.as_array().unwrap().len(), 1, "{asleep}");
    let task = &asleep[0];
    assert_eq!(
        [&task["id"], &task["key"], &task["title"], &task["since"]],
        [
            &json!(1),
            &json!("cli:docs-1"),
            &json!("Fix the docs"),
            &json!("2026-11-17T10:00:00Z")
        ]
    );
    assert_eq!(
        task["waits"],
        json!([
            { "kind": "review", "on": "github:owner/repo#7", "since": "2026-11-17T10:00:00Z" },
            { "kind": "time", "on": "2026-11-18T09:00:00Z", "since": "2026-11-17T10:01:00Z" },
        ])
    );
    let text = setup.priory(&["queue"]);
    succeeded(&text);
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.ends_with(
            "\nasleep\tkey\tsince\twaits on\n1\tcli:docs-1\t2026-11-17T10:00:00Z\treview github:owner/repo#7 since 2026-11-17T10:00:00Z; time 2026-11-18T09:00:00Z since 2026-11-17T10:01:00Z\n"
        ),
        "{text}"
    );
}

#[test]
fn each_queue_row_carries_its_tasks_tldr_or_else_the_first_line_of_its_request() {
    let mut setup = Setup::new("queue-titles", SERVE);
    setup.seed();
    let long = "x".repeat(130);
    succeeded(&setup.priory(&[
        "request",
        &setup.factory(),
        "--repo",
        "owner/repo",
        "--workflow",
        "implement",
        "--key",
        "docs-3",
        &long,
    ]));
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    succeeded(&setup.priory(&["tldr", "1", "Docs fixed"]));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "INSERT INTO runs (task, step, tmux, session) VALUES (1, 'implement', 'priory-1', 's1');
         UPDATE tasks SET state = 'done', changed = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
           WHERE id = 3;",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let queue = api(&address, "/api/queue");

    let titles = |list: &str, id: &str| -> Vec<(Value, Value)> {
        queue[list]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row[id].clone(), row["title"].clone()))
            .collect()
    };
    assert_eq!(
        titles("waiting", "id"),
        [
            (json!(1), json!("Docs fixed")),
            (json!(2), json!("Fix the"))
        ]
    );
    assert_eq!(titles("running", "task"), [(json!(1), json!("Docs fixed"))]);
    assert_eq!(titles("ended", "id"), [(json!(3), json!("x".repeat(120)))]);
    assert_eq!(
        titles("up_next", "task"),
        [
            (json!(1), json!("Docs fixed")),
            (json!(2), json!("Fix the"))
        ]
    );
    assert_eq!(json_of(&setup, "queue"), queue);
}

#[test]
fn the_queue_lists_the_factorys_bands_in_order_even_an_empty_one() {
    let settings = SERVE.replacen("\n", "\nbands = [\"urgent\", \"normal\", \"someday\"]\n", 1);
    let mut setup = Setup::new("queue-bands", &settings);
    setup.seed();
    let address = setup.start(&["serve", &setup.factory()]);

    let queue = api(&address, "/api/queue");

    assert_eq!(queue["bands"], json!(["urgent", "normal", "someday"]));
    assert_eq!(json_of(&setup, "queue")["bands"], queue["bands"]);
}

#[test]
fn the_queue_lists_the_factorys_requestable_workflows_so_a_view_can_offer_them() {
    let mut setup = Setup::new("queue-workflows", SERVE);
    fs::write(setup.dir.join("factory/workflows/review.toml"), WORKFLOW).unwrap();
    let scheduled = format!("requestable = false\n{WORKFLOW}");
    fs::write(setup.dir.join("factory/workflows/sweep.toml"), scheduled).unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let queue = api(&address, "/api/queue");

    assert_eq!(queue["workflows"], json!(["implement", "review"]));
    assert_eq!(queue["opted_out"], json!(["sweep"]));
    let cli = json_of(&setup, "queue");
    assert_eq!(cli["workflows"], queue["workflows"]);
    assert_eq!(cli["opted_out"], queue["opted_out"]);
    let output = setup.priory(&["queue", "--json"]);
    succeeded(&output);
    let without_factory: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(without_factory["workflows"], Value::Null);
    assert_eq!(without_factory["opted_out"], Value::Null);
}

#[test]
fn the_queue_names_the_request_tables_workflow_so_a_view_can_show_the_default() {
    let mut setup = Setup::new("queue-default-workflow", DEFAULTS);
    let address = setup.start(&["serve", &setup.factory()]);
    let mut bare = Setup::new("queue-no-default-workflow", SERVE);
    let bare_address = bare.start(&["serve", &bare.factory()]);

    let queue = api(&address, "/api/queue");
    assert_eq!(queue["default_workflow"], "implement");
    assert_eq!(json_of(&setup, "queue")["default_workflow"], "implement");
    let output = setup.priory(&["queue", "--json"]);
    succeeded(&output);
    let without_factory: Value = serde_json::from_slice(&output.stdout).unwrap();
    let bare_queue = api(&bare_address, "/api/queue");
    for queue in [without_factory, bare_queue, json_of(&bare, "queue")] {
        assert_eq!(queue.get("default_workflow"), Some(&Value::Null));
    }
}

#[test]
fn the_views_endpoint_returns_the_default_view_priory_ships() {
    let mut setup = Setup::new("views", SERVE);
    let address = setup.start(&["serve", &setup.factory()]);

    let views = api(&address, "/api/views");

    assert_eq!(views["factory"], "demo");
    assert_eq!(
        views["views"],
        json!({
            "default": {
                "layout": {
                    "tabs": [
                        { "panel": "desk" },
                        { "panel": "asks" },
                        { "panel": "tasks" },
                        { "panel": "runs" },
                        { "panel": "inbox" },
                        { "panel": "queue" },
                        { "panel": "reports" },
                        { "panel": "workflow" },
                        { "panel": "costs" }
                    ]
                }
            }
        })
    );
}

#[test]
fn a_factory_view_replaces_the_shipped_view_of_its_name() {
    let mut setup = Setup::new("view-override", SERVE);
    let views = setup.dir.join("factory/views");
    fs::create_dir_all(&views).unwrap();
    let row = "[layout]\nrow = [{ panel = \"desk\" }, { column = [{ panel = \"queue\" }, { panel = \"runs\" }] }]\n";
    fs::write(views.join("default.toml"), row).unwrap();
    fs::write(views.join("night.yaml"), "layout:\n  panel: terminal\n").unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let views = api(&address, "/api/views");

    assert_eq!(
        views["views"],
        json!({
            "default": {
                "layout": {
                    "row": [
                        { "panel": "desk" },
                        { "column": [{ "panel": "queue" }, { "panel": "runs" }] }
                    ]
                }
            },
            "night": { "layout": { "panel": "terminal" } }
        })
    );
}
