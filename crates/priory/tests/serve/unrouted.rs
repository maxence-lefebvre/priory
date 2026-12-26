use super::*;

/// Publishes a comment on pull request `pull_request` that no active task owns, sent at `time`.
fn unrouted_comment(setup: &Setup, pull_request: u64, time: &str) {
    let message = herdr_bus::Message::new(
        "github.pull_request.comment",
        json!({ "repo": "owner/repo", "pull_request": pull_request, "actor": "ana", "body": "Still broken on mobile.\nSee the log." }),
    )
    .subject(format!("owner/repo#{pull_request}"))
    .time(time.parse().unwrap());
    setup.bus().publish("factory.intake", &message).unwrap();
}

impl Setup {
    /// A task in `state` that owned `resources`, added after the events routed, as a task that ended.
    fn owner(&self, state: &str, resources: &[&str]) -> i64 {
        let db = self.db();
        db.execute(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source) VALUES (?1, 'implement', 'implement', ?2, 'cli', '-')",
            [resources[0], state],
        )
        .unwrap();
        let task = db.last_insert_rowid();
        for resource in resources {
            db.execute(
                "INSERT INTO owns (task, resource) VALUES (?1, ?2)",
                rusqlite::params![task, resource],
            )
            .unwrap();
        }
        task
    }
}

#[test]
fn unrouted_events_split_into_ended_owners_with_their_follow_up_and_a_count_per_source() {
    let mut setup = Setup::new("unrouted", SERVE);
    // An issue id no shell should run, whose owner is still active, so its follow-up names it.
    let hostile = herdr_bus::Message::new(
        "linear.comment.created",
        json!({ "issue": "ENG-7$(id)", "body": "Hm." }),
    )
    .subject("ENG-7")
    .time("2026-11-17T10:00:00Z".parse().unwrap());
    setup.bus().publish("factory.intake", &hostile).unwrap();
    unrouted_comment(&setup, 7, "2026-11-17T11:00:00Z");
    unrouted_comment(&setup, 8, "2026-11-17T11:30:00Z");
    unrouted_comment(&setup, 9, "2026-11-17T11:40:00Z");
    let linear = herdr_bus::Message::new(
        "linear.comment.created",
        json!({ "issue": "ENG-9", "body": "Hm." }),
    )
    .subject("ENG-9")
    .time("2026-11-17T11:50:00Z".parse().unwrap());
    setup.bus().publish("factory.intake", &linear).unwrap();
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    let done = setup.owner("done", &["github:owner/repo#7"]);
    let dropped = setup.owner("dropped", &["github:owner/repo#8"]);
    let active = setup.owner("asleep", &["linear:ENG-7$(id)"]);
    let address = setup.start(&["serve", &setup.factory()]);

    let served = api(&address, "/api/inbox?unrouted=1");
    assert_eq!(
        served["unrouted"]["owned"][2]["follow_up"],
        format!("priory subscribe {active} 'linear:ENG-7$(id)'")
    );

    let output = setup.priory(&["inbox", "--unrouted", "--json"]);
    succeeded(&output);
    assert_eq!(
        served,
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    );
    let owned: Vec<_> = served["unrouted"]["owned"]
        .as_array()
        .unwrap()
        .iter()
        .take(2)
        .map(|group| {
            (
                group["resource"].clone(),
                group["task"]["id"].clone(),
                group["task"]["state"].clone(),
                group["events"][0]["line"].clone(),
                group["follow_up"].clone(),
            )
        })
        .collect();
    assert_eq!(
        owned,
        [
            (
                json!("github:owner/repo#8"),
                json!(dropped),
                json!("dropped"),
                json!("Still broken on mobile."),
                json!(format!("priory revive {dropped}"))
            ),
            (
                json!("github:owner/repo#7"),
                json!(done),
                json!("done"),
                json!("Still broken on mobile."),
                json!(format!(
                    "priory add --workflow implement 'Follow up on https://github.com/owner/repo/issues/7 after event {}'",
                    served["unrouted"]["owned"][1]["events"][0]["seq"]
                ))
            ),
        ]
    );
    let text = served["unrouted"]["owned"][1]["request_text"]
        .as_str()
        .unwrap();

    // The follow-up's task owns the resource, so the next comment on #7 reaches it.
    succeeded(&setup.priory(&["add", &setup.factory(), "--workflow", "implement", text]));
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    unrouted_comment(&setup, 7, "2026-11-17T11:58:00Z");
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    let inbox = json_of(&setup, "inbox");
    let last = inbox["inbox"].as_array().unwrap().last().unwrap().clone();
    let task: Value = serde_json::from_slice(
        &setup
            .priory(&["task", &last["task"].to_string(), "--json"])
            .stdout,
    )
    .unwrap();
    assert_eq!(
        [&last["type"], &task["key"]],
        [
            &json!("github.pull_request.comment"),
            &json!("github:owner/repo#7")
        ],
        "{last}"
    );
    assert_eq!(
        served["unrouted"]["other"],
        json!([{ "source": "github", "events": 1 }, { "source": "linear", "events": 1 }])
    );
    let text = String::from_utf8(setup.priory(&["inbox", "--unrouted"]).stdout).unwrap();
    assert!(!text.contains("TASK"), "{text}");
    assert!(
        text.contains(&format!(
            "github:owner/repo#8: 1 event, task {dropped} dropped\n"
        )),
        "{text}"
    );
    assert!(
        text.ends_with("No task ever owned: 1 github event, 1 linear event.\n"),
        "{text}"
    );
    let (status, _) = get(&address, "/api/inbox?unrouted=2", Some(TOKEN));
    assert_eq!(status, 400);
}

#[test]
fn an_unheard_group_carries_the_text_its_follow_up_sends() {
    let mut setup = Setup::new("unheard-texts", SERVE);
    unrouted_comment(&setup, 7, "2026-11-17T11:00:00Z");
    unrouted_comment(&setup, 8, "2026-11-17T11:30:00Z");
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    let done = setup.owner("done", &["github:owner/repo#7"]);
    let blocked = setup.owner("blocked", &["github:owner/repo#8"]);
    // Each comment as the task that owns its pull request kept it while it was not running.
    setup
        .db()
        .execute(
            "UPDATE inbox SET outcome = 'kept', task = (SELECT task FROM owns
               WHERE resource = 'github:' || inbox.subject)",
            [],
        )
        .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let unheard = &api(&address, "/api/inbox?unrouted=1")["unrouted"]["unheard"];
    let texts: Vec<_> = unheard
        .as_array()
        .unwrap()
        .iter()
        .map(|group| {
            (
                group["task"]["id"].clone(),
                group["say_text"].clone(),
                group["request_text"].clone(),
            )
        })
        .collect();
    let seq = &unheard[1]["events"][0]["seq"];
    assert_eq!(
        texts,
        [
            (
                json!(blocked),
                json!("Read the events that came while you slept."),
                Value::Null
            ),
            (
                json!(done),
                Value::Null,
                json!(format!(
                    "Follow up on https://github.com/owner/repo/issues/7 after event {seq}"
                ))
            ),
        ]
    );
}

#[test]
fn an_outsider_comment_is_counted_on_the_desk_and_listed_as_a_group_of_its_own() {
    let setup = Setup::new("desk-outsider", SERVE);
    let message = herdr_bus::Message::new(
        "github.pull_request.comment",
        json!({
            "repo": "owner/repo", "pull_request": 7, "actor": "stranger",
            "association": "NONE", "body": "Looks wrong.",
        }),
    )
    .subject("owner/repo#7")
    .time("2026-11-17T11:00:00Z".parse().unwrap());
    setup.bus().publish("factory.intake", &message).unwrap();
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));

    let desk = json_of(&setup, "desk");
    let output = setup.priory(&["inbox", "--unrouted", "--json"]);
    succeeded(&output);
    let unrouted: Value = serde_json::from_slice(&output.stdout).unwrap();
    let text = setup.priory(&["desk"]);
    succeeded(&text);
    let text = String::from_utf8(text.stdout).unwrap();
    let listed = setup.priory(&["inbox", "--unrouted"]);
    succeeded(&listed);
    let listed = String::from_utf8(listed.stdout).unwrap();

    assert_eq!(desk["counts"]["outsider"], 1);
    assert_eq!(desk["counts"]["unrouted"], 0);
    assert_eq!(
        unrouted["unrouted"],
        json!({ "owned": [], "dropped": [], "other": [], "unheard": [] })
    );
    assert_eq!(unrouted["outsider"][0]["subject"], "owner/repo#7");
    assert_eq!(unrouted["outsider"][0]["actor"], "stranger");
    assert!(
        text.starts_with(
            "1 comment from outside the repository came in the last 24 hours. See it with `priory inbox --unrouted`.\n"
        ),
        "{text}"
    );
    assert!(
        listed.starts_with("from outside the repository: 1 event\n"),
        "{listed}"
    );
}

#[test]
fn the_desk_counts_the_last_24_hours_unrouted_events_of_ended_tasks_in_a_calm_line() {
    let mut setup = Setup::new("desk-unrouted", SERVE);
    unrouted_comment(&setup, 7, "2026-11-16T11:59:59Z");
    unrouted_comment(&setup, 8, "2026-11-16T12:00:00Z");
    unrouted_comment(&setup, 9, "2026-11-17T11:00:00Z");
    unrouted_comment(&setup, 10, "2026-11-17T12:00:01Z");
    unrouted_comment(&setup, 11, "2026-11-17T11:00:00Z");
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    setup.owner(
        "done",
        &[
            "github:owner/repo#7",
            "github:owner/repo#8",
            "github:owner/repo#9",
            "github:owner/repo#10",
        ],
    );
    let address = setup.start(&["serve", &setup.factory()]);

    assert_eq!(api(&address, "/api/desk")["counts"]["unrouted"], 2);
    assert_eq!(json_of(&setup, "desk")["counts"]["unrouted"], 2);
    // The web's Unrouted filter lists what the desk and its chip count, the same 24 hours.
    let listed = api(&address, "/api/inbox?unrouted=1");
    let owned: Vec<_> = listed["unrouted"]["owned"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| group["resource"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(owned, ["github:owner/repo#9", "github:owner/repo#8"]);
    let output = setup.priory(&["inbox", "--unrouted", "--json"]);
    succeeded(&output);
    let every = serde_json::from_slice::<Value>(&output.stdout).unwrap();
    assert_eq!(
        every["unrouted"]["owned"].as_array().unwrap().len(),
        4,
        "the command lists every one"
    );
    let output = setup.priory(&["desk"]);
    succeeded(&output);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.starts_with(
            "2 events reached no task in the last 24 hours. See them with `priory inbox --unrouted`.\n"
        ),
        "{text}"
    );
}

#[test]
fn the_subscribe_endpoint_subscribes_a_task_as_priory_subscribe_does() {
    let mut setup = Setup::new("web-subscribe", SERVE);
    setup.seed();
    succeeded(&setup.priory(&["pause"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    // The daemon serves before its first turn, which records why each task waits and so moves the
    // revision the desk reads.
    eventually("the daemon's first turn", || {
        let waiting: i64 = setup
            .db()
            .query_row(
                "SELECT count(*) FROM tasks WHERE reason = 'waits: priory is paused'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        waiting == 2
    });
    let subscribe =
        |extra: &str, body: Value| post(&address, "/api/subscribe", extra, &body.to_string());
    let pull = "github:owner/repo#7";

    let foreign = subscribe(
        "Origin: http://evil.example\r\n",
        json!({ "task": 1, "resource": pull }),
    );
    let malformed = subscribe("", json!({ "task": 1, "resource": "owner/repo#7" }));
    let stale = subscribe("", json!({ "task": 1, "resource": pull, "revision": 0 }));
    let missing = subscribe("", json!({ "task": 9, "resource": pull }));
    let revision = json_of(&setup, "desk")["revision"].clone();
    let done = subscribe(
        "",
        json!({ "task": 1, "resource": pull, "revision": revision }),
    );
    let taken = subscribe("", json!({ "task": 2, "resource": pull }));

    assert_eq!(foreign.0, 403, "{}", foreign.1);
    assert_eq!(malformed.0, 400, "{}", malformed.1);
    assert_eq!(stale.0, 409, "{}", stale.1);
    assert_eq!(missing.0, 404, "{}", missing.1);
    assert_eq!(
        done,
        (
            200,
            json!({ "ok": "task 1 subscribes to github:owner/repo#7" }).to_string()
        )
    );
    assert_eq!(taken.0, 422, "{}", taken.1);
    assert!(taken.1.contains("task 1"), "{}", taken.1);
    let output = setup.priory(&["task", "1", "--json"]);
    succeeded(&output);
    let task: Value = serde_json::from_slice(&output.stdout).unwrap();
    let resources: Vec<_> = task["subscriptions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["resource"].clone())
        .collect();
    assert!(resources.contains(&json!(pull)), "{resources:?}");
}
