use super::*;

#[test]
fn another_runners_task_is_listed_with_its_runner_hold_and_last_alive_time() {
    let (a, b, _ask, address) = asked_on_a("remote-tasks");
    let key = "github:owner/repo#1";

    let task = until_task(&address, key, "a", |task| {
        task.is_some_and(|task| task["hold"] == "kept")
    })
    .unwrap();

    assert_eq!(task["id"], json!(null), "{task}");
    // Its runner says its state on the log with its hold.
    assert!(task["state"].is_string(), "{task}");
    assert_eq!(task["workflow"], "approve", "{task}");
    assert!(task["last_seen"].is_string(), "{task}");
    assert!(task["since"].is_string(), "{task}");
    let cli = b.priory(&["tasks", "--json"]);
    let cli: serde_json::Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert!(
        cli["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|task| task["key"] == key && task["runner"] == "a"),
        "{cli}"
    );
    let rows = b.rows("tasks");
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0][0], "-");
    assert_eq!(rows[0][1], key);
    assert!(
        rows[0].ends_with(&[
            "a".into(),
            "kept".into(),
            task["last_seen"].as_str().unwrap().into()
        ]),
        "{rows:?}"
    );
    // a names itself and its hold on its own tasks.
    let own = a.priory(&["tasks", "--json"]);
    let own: serde_json::Value = serde_json::from_slice(&own.stdout).unwrap();
    assert_eq!(own["tasks"][0]["runner"], "a", "{own}");
    assert_eq!(own["tasks"][0]["hold"], "kept", "{own}");
}

#[test]
fn another_runners_task_and_ask_carry_a_null_changed_mark_after_a_visit() {
    let (_a, _b, ask, address) = asked_on_a("remote-changed");
    let (status, seen) = runner_http(
        &address,
        "POST",
        "/api/seen",
        r#"{"at": "2000-01-01T00:00:00Z"}"#,
    );
    assert_eq!(status, 200, "{seen}");

    let task = until_task(&address, "github:owner/repo#1", "a", |task| task.is_some()).unwrap();
    let listed = until_ask(&address, &format!("a:{ask}"), |_| true);

    // Present and null: the owner keeps the task's changes, so this runner draws no dot.
    assert_eq!(task.get("changed"), Some(&json!(null)), "{task}");
    assert_eq!(listed.get("changed"), Some(&json!(null)), "{listed}");
}

#[test]
fn another_runners_task_shows_as_ended_once_it_ends() {
    let (a, _b, ask, address) = asked_on_a("remote-task-ends");
    let key = "github:owner/repo#1";
    until_task(&address, key, "a", |task| task.is_some());

    let answered = a.priory(&["answer", &ask, "approved", "--revision", "1"]);
    assert!(
        answered.status.success(),
        "{}",
        String::from_utf8_lossy(&answered.stderr)
    );

    until_task(&address, key, "a", |task| {
        task.is_some_and(|task| task["state"] == "done" && task["hold"] == "ended")
    });
}

/// Whether another runner's listed task ended as dropped.
fn dropped(task: Option<&serde_json::Value>) -> bool {
    task.is_some_and(|task| task["state"] == "dropped" && task["hold"] == "ended")
}

/// The writes sent to a listed task, from any machine.
fn submissions_of(task: &serde_json::Value) -> Vec<serde_json::Value> {
    task["submissions"].as_array().cloned().unwrap_or_default()
}

#[test]
fn a_cancel_sent_to_another_runners_task_is_applied_by_its_runner_and_a_revive_brings_it_back_at_its_next_generation()
 {
    let (a, b, _ask, address) = asked_on_a("remote-cancel");
    let listed = until_task(&address, ASKED_KEY, "a", |task| {
        task.is_some_and(|task| task["generation"] == 1)
    })
    .unwrap();
    assert_eq!(listed["submissions"], json!([]), "{listed}");

    let (status, sent) = runner_http(
        &address,
        "POST",
        &remote_act("a", ASKED_KEY, "cancel"),
        r#"{"generation": 1}"#,
    );

    assert_eq!(status, 202, "{sent}");
    assert_eq!(sent["sent"], "a");
    let submission = sent["submission"].as_str().unwrap().to_owned();
    a.until("tasks", |rows| rows[0][4] == "dropped");
    logged(
        &a,
        "priory.task.applied",
        json!({ "submission": submission, "outcome": "applied", "key": ASKED_KEY }),
    );
    // A cancel that applies ends the task, so its row shows it dropped.
    until_task(&address, ASKED_KEY, "a", dropped);

    let factory = b.dir.join("factory");
    let revived = b.priory(&[
        "revive",
        factory.to_str().unwrap(),
        &format!("a:{ASKED_KEY}"),
    ]);

    assert!(
        revived.status.success(),
        "{}",
        String::from_utf8_lossy(&revived.stderr)
    );
    let said = String::from_utf8_lossy(&revived.stdout);
    assert!(
        said.starts_with(&format!(
            "revive of task a:{ASKED_KEY} sent to a as submission "
        )),
        "{said}"
    );
    let back = until_task(&address, ASKED_KEY, "a", |task| {
        task.is_some_and(|task| {
            task["generation"] == 2
                && submissions_of(task)
                    .iter()
                    .all(|sent| sent["outcome"] == "applied")
        })
    })
    .unwrap();
    let sent: Vec<(String, i64)> = submissions_of(&back)
        .iter()
        .map(|sent| {
            (
                sent["act"].as_str().unwrap().to_owned(),
                sent["generation"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        sent,
        [("cancel".to_owned(), 1), ("revive".to_owned(), 1)],
        "{back}"
    );
    a.until("tasks", |rows| rows[0][4] == "asleep");
}

#[test]
fn a_say_to_another_runners_task_that_has_not_started_is_kept_there_for_its_first_run() {
    let mut a = runner("remote-say", "a", None);
    let mut b = runner("remote-say", "b", Some(&a));
    with_serve(&b);
    // No room on `a`, so its agent never starts and the say has no run to reach.
    a.memory(1);
    a.publish(&requested(1));
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    a.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "queued");
    let address = start_serving(&mut b, T0);
    until_task(&address, ASKED_KEY, "a", |task| {
        task.is_some_and(|task| task["generation"] == 1)
    });
    let factory = b.dir.join("factory");

    let sent = say_at(
        &b,
        T0,
        &[
            factory.to_str().unwrap(),
            &format!("a:{ASKED_KEY}"),
            "look at the tests",
        ],
    );

    assert!(sent.status.success(), "{sent:?}");
    assert_eq!(
        String::from_utf8_lossy(&sent.stdout),
        format!("say of task a:{ASKED_KEY} applied by a\n")
    );
    let kept: Vec<(String, String)> = rusqlite::Connection::open(a.dir.join("priory.db"))
        .unwrap()
        .prepare("SELECT outbox.state, said FROM outbox JOIN says ON says.outbox = outbox.id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].0, "held");
    assert!(kept[0].1.ends_with("look at the tests"), "{kept:?}");
    assert_eq!(a.rows("tasks")[0][4], "queued");
    assert!(a.rows("runs").is_empty());
}

#[test]
fn a_write_to_another_runners_task_at_a_stale_generation_is_refused_here_and_nothing_is_published()
{
    let (a, b, _ask, address) = asked_on_a("remote-stale-task");
    until_task(&address, ASKED_KEY, "a", |task| {
        task.is_some_and(|task| task["generation"] == 1)
    });
    let factory = b.dir.join("factory");

    let (status, refused) = runner_http(
        &address,
        "POST",
        &remote_act("a", ASKED_KEY, "cancel"),
        r#"{"generation": 2}"#,
    );
    let cli = b.priory(&[
        "cancel",
        factory.to_str().unwrap(),
        &format!("a:{ASKED_KEY}"),
        "--generation",
        "2",
    ]);
    let (other, elsewhere) = runner_http(
        &address,
        "POST",
        &remote_act("b", ASKED_KEY, "resume"),
        r#"{"generation": 1}"#,
    );

    assert_eq!(status, 409, "{refused}");
    assert_eq!(
        refused["error"],
        format!("task a:{ASKED_KEY} is at generation 1, not 2"),
        "{refused}"
    );
    assert_eq!(
        String::from_utf8_lossy(&cli.stderr),
        format!("priory cancel: task a:{ASKED_KEY} is at generation 1, not 2\n")
    );
    assert_eq!(other, 409, "{elsewhere}");
    assert_eq!(
        elsewhere["error"],
        format!("runner a holds {ASKED_KEY}, not b"),
        "{elsewhere}"
    );
    assert!(on_log(&a, "priory.task.acted").is_empty());
}

#[test]
fn the_owner_refuses_a_write_whose_generation_moved_and_a_runner_refuses_one_for_a_key_it_does_not_hold()
 {
    let (a, b, _ask, address) = asked_on_a("remote-moved");
    until_task(&address, ASKED_KEY, "a", |task| {
        task.is_some_and(|task| task["generation"] == 1)
    });
    let acted = |runner: &str, generation: i64| {
        Message::new(
            "priory.task.acted",
            json!({ "runner": runner, "key": ASKED_KEY, "generation": generation, "act": "cancel" }),
        )
        .subject(format!("{runner}:{ASKED_KEY}"))
    };
    let (moved, elsewhere) = (acted("a", 2), acted("b", 1));

    b.publish(&moved);
    b.publish(&elsewhere);

    logged(
        &a,
        "priory.task.applied",
        json!({
            "submission": moved.id.to_string(), "outcome": "refused",
            "why": format!("task {ASKED_KEY} is at generation 1, not 2"),
        }),
    );
    logged(
        &b,
        "priory.task.applied",
        json!({
            "submission": elsewhere.id.to_string(), "outcome": "refused", "runner": "b",
            "why": format!("runner a holds {ASKED_KEY}, not b"),
        }),
    );
    assert_eq!(a.rows("tasks")[0][4], "asleep");
}

#[test]
fn a_write_sent_while_the_tasks_runner_is_away_is_applied_once_when_it_starts_again() {
    let (mut a, _b, _ask, address) = asked_on_a("remote-task-away");
    until_task(&address, ASKED_KEY, "a", |task| {
        task.is_some_and(|task| task["generation"] == 1)
    });
    a.crash();

    let (status, sent) = runner_http(
        &address,
        "POST",
        &remote_act("a", ASKED_KEY, "cancel"),
        r#"{"generation": 1}"#,
    );
    assert_eq!(status, 202, "{sent}");
    let pending = until_task(&address, ASKED_KEY, "a", |task| {
        task.is_some_and(|task| !submissions_of(task).is_empty())
    })
    .unwrap();
    assert!(pending["submissions"][0]["outcome"].is_null(), "{pending}");

    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );

    a.until("tasks", |rows| rows[0][4] == "dropped");
    until_task(&address, ASKED_KEY, "a", dropped);
    assert_eq!(on_log(&a, "priory.task.applied").len(), 1);
}

#[test]
fn a_view_only_machine_lists_every_runners_asks_and_tasks_and_publishes_nothing() {
    let (a, laptop, ask, address) = asked_on_a_viewed("view-only-lists");
    let id = format!("a:{ask}");
    let key = "github:owner/repo#1";

    let listed = until_ask(&address, &id, |ask| ask["state"] == "open");
    let task = until_task(&address, key, "a", |task| {
        task.is_some_and(|task| task["hold"] == "kept")
    })
    .unwrap();

    assert_eq!(listed["runner"], "a", "{listed}");
    assert!(task["last_seen"].is_string(), "{task}");
    let (_, desk) = runner_http(&address, "GET", "/api/desk", "");
    assert!(
        desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == id && item["runner"] == "a"),
        "{desk}"
    );
    // The view reads the request as a runner does, and claims it for no one.
    let inbox = laptop.rows("inbox");
    let request = inbox
        .iter()
        .find(|row| row[1] == "factory.task.requested")
        .unwrap();
    assert_eq!(request[4], "elsewhere", "{inbox:?}");
    let claims = on_log(&a, "priory.task.claimed");
    assert!(
        claims.iter().all(|claim| claim.data["runner"] == "a"),
        "{claims:?}"
    );
    for kind in [
        "priory.runner.alive",
        "priory.task.held",
        "priory.ask.posted",
    ] {
        assert!(
            on_log(&a, kind)
                .iter()
                .all(|message| message.data["runner"] == "a"),
            "{kind}"
        );
    }
    assert!(laptop.own_tasks().is_empty());
}

#[test]
fn an_answer_sent_from_a_view_only_machine_is_applied_by_its_runner() {
    let (a, _laptop, ask, address) = asked_on_a_viewed("view-only-answer");
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");

    let (status, sent) = runner_http(
        &address,
        "POST",
        &format!("/api/asks/{id}/answer"),
        r#"{"option": "approved", "revision": 1}"#,
    );

    assert_eq!(status, 202, "{sent}");
    let closed = until_ask(&address, &id, |ask| {
        ask["state"] == "answered" && ask["submissions"][0]["outcome"] == "answered"
    });
    assert_eq!(closed["answer"], "approved", "{closed}");
    a.until("tasks", |rows| rows[0][4] == "done");
}

#[test]
fn a_dismiss_from_a_view_only_machines_command_line_reaches_its_runner() {
    let (a, laptop, ask, address) = asked_on_a_viewed("view-only-dismiss");
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");
    let factory = laptop.dir.join("factory");

    let sent = laptop.priory(&["dismiss", "--revision", "1", factory.to_str().unwrap(), &id]);

    assert!(
        sent.status.success(),
        "{}",
        String::from_utf8_lossy(&sent.stderr)
    );
    // The approve step moves its task on by its options, so a refuses the dismiss and says why.
    let refused = until_ask(&address, &id, |ask| {
        ask["submissions"][0]["outcome"] == "refused"
    });
    assert_eq!(
        refused["submissions"][0]["why"],
        format!("ask {ask} moves its task on by its options: answer it instead"),
        "{refused}"
    );
    assert_eq!(a.rows("asks").len(), 1);
}

#[test]
fn a_view_only_machine_refuses_a_write_of_its_own() {
    let (_a, laptop, ask, address) = asked_on_a_viewed("view-only-local");
    until_ask(&address, &format!("a:{ask}"), |ask| ask["state"] == "open");

    let resumed = laptop.priory(&["resume", "1"]);
    let (status, seen) = runner_http(
        &address,
        "POST",
        "/api/seen",
        r#"{"at": "2026-11-21T10:00:00Z"}"#,
    );

    assert!(!resumed.status.success());
    assert_eq!(
        String::from_utf8_lossy(&resumed.stderr),
        format!("priory resume: {VIEW_ONLY}\n")
    );
    // Since you looked is this machine's own, so the view records it.
    assert_eq!(status, 200, "{seen}");
}

#[test]
fn a_view_only_machine_notifies_its_subscriber_for_another_runners_ask() {
    use base64ct::{Base64UrlUnpadded, Encoding};
    let test = "view-only-push";
    let mut a = runner(test, "a", None);
    let mut laptop = runner(test, "laptop", Some(&a));
    with_serve(&laptop);
    let address = laptop.start_viewing(T0);
    let browser = p256::SecretKey::from_slice(&[9; 32]).unwrap().public_key();
    let subscription = json!({
        "endpoint": "https://fcm.googleapis.com/fcm/send/laptop",
        "keys": {
            "p256dh": Base64UrlUnpadded::encode_string(&browser.to_sec1_bytes()),
            "auth": Base64UrlUnpadded::encode_string(&[7; 16]),
        },
    });

    let (key, served) = runner_http(&address, "GET", "/api/push/key", "");
    let (subscribed, reply) = runner_http(
        &address,
        "POST",
        "/api/push/subscribe",
        &subscription.to_string(),
    );
    assert_eq!(key, 200, "{served}");
    assert_eq!(subscribed, 200, "{reply}");
    assert_eq!(reply["ok"], "subscribed", "{reply}");

    let mut asked = requested(1);
    asked.data["workflow"] = json!("approve");
    a.publish(&asked);
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    let ask = a.until("asks", |rows| rows.len() == 1)[0][0].clone();
    until_ask(&address, &format!("a:{ask}"), |ask| ask["state"] == "open");

    let pushes = laptop.dir.join("fake/push.jsonl");
    let deadline = Instant::now() + Duration::from_secs(60);
    let sent = loop {
        let sent = fs::read_to_string(&pushes).unwrap_or_default();
        if !sent.is_empty() {
            break sent;
        }
        assert!(Instant::now() < deadline, "the view sent no notification");
        std::thread::sleep(Duration::from_millis(100));
    };
    let lines: Vec<serde_json::Value> = sent
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 1, "{sent}");
    assert_eq!(lines[0]["url"], subscription["endpoint"], "{sent}");
}

const VIEW_ONLY: &str = "this machine is view-only: it runs no task and changes none here. Answer \
     or dismiss an ask as <runner>:<ask>, or act on a task as <runner>:<key>, which goes to its \
     runner through the log. An added task goes there too, for a runner to claim";

#[test]
fn a_task_added_on_a_view_only_machine_is_claimed_and_run_by_a_runner() {
    let test = "view-only-add";
    let mut a = runner(test, "a", None);
    let mut laptop = runner(test, "laptop", Some(&a));
    with_serve(&laptop);
    let address = laptop.start_viewing(T0);
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );

    let (status, added) = runner_http(
        &address,
        "POST",
        "/api/request",
        r#"{"text": "Fix the flaky test", "workflow": "approve", "repo": "owner/repo"}"#,
    );

    assert_eq!(status, 200, "{added}");
    assert_eq!(added["outcome"], "published", "{added}");
    assert_eq!(added["id"], json!(null), "{added}");
    let key = added["key"].as_str().unwrap().to_owned();
    logged(
        &a,
        "priory.task.claimed",
        json!({ "key": key, "runner": "a" }),
    );
    a.until("tasks", |rows| rows.iter().any(|row| row[1] == key));
    until_task(&address, &key, "a", |task| task.is_some());
}

#[test]
fn a_task_added_with_the_outside_add_tool_on_a_view_only_machine_is_claimed_by_a_runner() {
    let test = "view-only-outside-add";
    let mut a = runner(test, "a", None);
    let mut laptop = runner(test, "laptop", Some(&a));
    with_serve(&laptop);
    let address = laptop.start_viewing(T0);
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );

    let (text, failed) = laptop.outside_call(
        &[],
        "add",
        json!({"text": "Fix the flaky test", "workflow": "approve", "repo": "owner/repo"}),
    );

    assert!(!failed, "{text}");
    let added: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(added["outcome"], "published", "{added}");
    assert_eq!(added["id"], json!(null), "{added}");
    let key = added["key"].as_str().unwrap().to_owned();
    logged(
        &a,
        "priory.task.claimed",
        json!({ "key": key, "runner": "a" }),
    );
    a.until("tasks", |rows| rows.iter().any(|row| row[1] == key));
    until_task(&address, &key, "a", |task| task.is_some());
}

#[test]
fn a_view_only_machine_refuses_a_task_no_runner_accepts_and_publishes_nothing() {
    let test = "view-only-add-refused";
    let a = runner(test, "a", None);
    let mut laptop = runner(test, "laptop", Some(&a));
    with_serve(&laptop);
    for name in ["a", "b"] {
        fs::write(
            laptop.dir.join(format!("factory/runners/{name}.toml")),
            "platform = { os = \"linux\" }\n\n[[filters]]\nmatch = \"!project=oss\"\n",
        )
        .unwrap();
    }
    let address = laptop.start_viewing(T0);

    let (status, refused) = runner_http(
        &address,
        "POST",
        "/api/request",
        r#"{"text": "Fix it", "workflow": "approve", "repo": "owner/repo", "labels": ["project=oss"]}"#,
    );

    assert_eq!(status, 422, "{refused}");
    assert_eq!(
        refused["error"], "no runner's filters accept this request, so nothing was added",
        "{refused}"
    );
    let published = laptop
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 1000,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap();
    assert!(
        published
            .iter()
            .all(|stored| !stored.message.kind.starts_with("priory.task.requested")),
        "{:?}",
        published
            .iter()
            .map(|stored| &stored.message.kind)
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_cancel_sent_from_a_view_only_machine_is_applied_by_its_runner() {
    let (a, _laptop, _ask, address) = asked_on_a_viewed("view-only-cancel");
    until_task(&address, ASKED_KEY, "a", |task| {
        task.is_some_and(|task| task["generation"] == 1)
    });

    let (status, sent) = runner_http(
        &address,
        "POST",
        &remote_act("a", ASKED_KEY, "cancel"),
        r#"{"generation": 1}"#,
    );

    assert_eq!(status, 202, "{sent}");
    let submission = sent["submission"].as_str().unwrap().to_owned();
    a.until("tasks", |rows| rows[0][4] == "dropped");
    logged(
        &a,
        "priory.task.applied",
        json!({ "submission": submission, "outcome": "applied", "key": ASKED_KEY }),
    );
    until_task(&address, ASKED_KEY, "a", dropped);
}

#[test]
fn a_view_only_machine_records_memory_candidates_and_its_accept_reaches_every_runner() {
    let (a, laptop, ask, address) = asked_on_a_viewed("view-only-memory");
    until_ask(&address, &format!("a:{ask}"), |ask| ask["state"] == "open");
    a.publish(&Message::new(
        "priory.memory.written",
        json!({
            "name": "release-day", "description": "When releases go out.",
            "text": "Releases go out on Tuesdays.", "task": "github:owner/repo#1", "runner": "a",
        }),
    ));
    let written = laptop.until_candidates(|candidates| {
        candidates
            .iter()
            .any(|candidate| candidate["state"] == "pending")
    });
    let id = candidate(
        &written,
        "release-day",
        Some("Releases go out on Tuesdays."),
    );

    laptop.decide("accept", &id);

    a.until_candidates(|candidates| {
        candidates
            .iter()
            .any(|candidate| candidate["id"] == id && candidate["state"] == "accepted")
    });
    // Only the person's accept came from the laptop; it wrote no candidate.
    assert_eq!(on_log(&a, "priory.memory.written").len(), 1);
}

#[test]
fn view_only_refuses_a_machine_with_a_runner_file_and_a_factory_of_one_runner() {
    let a = runner("view-only-runner", "a", None);
    let one = Setup::new("view-only-one");

    let on_a = a.priory(&[
        "daemon",
        "--view-only",
        a.dir.join("factory").to_str().unwrap(),
    ]);
    let on_one = one.priory(&[
        "daemon",
        "--view-only",
        one.dir.join("factory").to_str().unwrap(),
    ]);

    assert_eq!(
        String::from_utf8_lossy(&on_a.stderr),
        "priory daemon: this machine, `a`, has a runner file in runners/: run `priory daemon` \
         without --view-only\n"
    );
    assert_eq!(
        String::from_utf8_lossy(&on_one.stderr),
        "priory daemon: --view-only needs a factory of several runners: with one, its daemon \
         serves every task and posts no ask\n"
    );
}

/// Runner `a` running task 1 of `ASKED_KEY` through `calls` until `ready` returns, and runner `b`
/// on the same log once its copy of the claims holds the task's generation and whether it ended.
fn ran_on_a(test: &str, calls: &[serde_json::Value], ready: impl FnOnce(&Setup)) -> (Setup, Setup) {
    let mut a = runner(test, "a", None);
    let mut b = runner(test, "b", Some(&a));
    a.calls(calls);
    a.publish(&requested(1));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    // `a` claims the key first, so `b` never runs it.
    a.until("tasks", |rows| rows.len() == 1);
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    ready(&a);
    let ended = a.rows("tasks")[0][4] == "done";
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let claim = rusqlite::Connection::open(b.dir.join("priory.db")).and_then(|db| {
            db.query_row(
                "SELECT hold, generation FROM claims WHERE key = ?1 AND runner = 'a'",
                [ASKED_KEY],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?)),
            )
        });
        if let Ok((hold, Some(_))) = &claim
            && (hold == "ended") == ended
        {
            return (a, b);
        }
        assert!(
            Instant::now() < deadline,
            "b's claim of {ASKED_KEY}: {claim:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `priory say <args>` from `b`'s command line at `now`, the clock that reads runner leases.
fn say_at(b: &Setup, now: &str, args: &[&str]) -> Exit {
    b.command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_NOW", now)
        .arg("say")
        .args(args)
        .output()
        .unwrap()
}

/// `priory say` from `b`'s command line at the runners' clock, naming the task by `named` alone.
fn say_from(b: &Setup, named: &str, text: &str) -> Exit {
    let factory = b.dir.join("factory");
    say_at(b, T0, &[factory.to_str().unwrap(), named, text])
}

#[test]
fn a_say_by_key_reaches_another_runners_sleeping_task_and_wakes_it() {
    let (a, b) = ran_on_a("say-key-asleep", &[wait(on_pull_7("review"))], |a| {
        a.until("runs", |rows| {
            rows.first().is_some_and(|run| run[7] == "asleep")
        });
    });

    let said = say_from(&b, ASKED_KEY, "look at the tests");

    assert!(said.status.success(), "{said:?}");
    assert_eq!(
        String::from_utf8_lossy(&said.stdout),
        format!("say of task a:{ASKED_KEY} applied by a\n")
    );
    a.until("runs", |rows| rows.len() == 2);
}

#[test]
fn a_say_by_key_to_a_runner_that_is_not_alive_answers_at_once_that_it_waits_on_the_log() {
    let (mut a, b) = ran_on_a("say-key-away", &[wait(on_pull_7("review"))], |a| {
        a.until("runs", |rows| {
            rows.first().is_some_and(|run| run[7] == "asleep")
        });
    });
    a.crash();
    let factory = b.dir.join("factory");
    let started = Instant::now();

    let said = say_at(
        &b,
        AN_HOUR_LATER,
        &[factory.to_str().unwrap(), ASKED_KEY, "look at the tests"],
    );

    assert!(started.elapsed() < Duration::from_secs(5), "{said:?}");
    assert!(said.status.success(), "{said:?}");
    let line = String::from_utf8_lossy(&said.stdout);
    assert!(
        line.starts_with(&format!(
            "say of task a:{ASKED_KEY} sent to a as submission "
        )),
        "{line}"
    );
    assert!(
        line.contains(": runner a is not alive (last seen ")
            && line.ends_with("); the say applies when it starts again\n"),
        "{line}"
    );
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    a.until("runs", |rows| rows.len() == 2);
    assert_eq!(on_log(&a, "priory.task.applied").len(), 1);
}

#[test]
fn a_say_by_key_reopens_another_runners_done_task_whose_pull_request_is_open() {
    let (a, b) = ran_on_a(
        "say-key-reopen",
        &[
            wait(on_pull_7("review")),
            passed_at("abc0000000000000000000000000000000000000"),
        ],
        |a| {
            a.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
            a.publish(&reviewed());
            a.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
            a.gone("priory-1");
            a.publish(&check(1, 0));
            a.until("tasks", |rows| rows[0][4] == "done");
        },
    );
    std::thread::sleep(Duration::from_millis(1100));

    let said = say_from(&b, ASKED_KEY, "fix the empty case");

    assert!(said.status.success(), "{said:?}");
    assert_eq!(
        String::from_utf8_lossy(&said.stdout),
        format!("say of task a:{ASKED_KEY} applied by a\n")
    );
    a.until("runs", |rows| rows.len() == 3);
    assert_ne!(a.rows("tasks")[0][4], "done");
}

#[test]
fn a_say_by_key_to_another_runners_done_task_without_a_pull_request_fails_with_its_reason() {
    let (a, b) = ran_on_a("say-key-done", &[result("passed")], |a| {
        a.until("tasks", |rows| {
            rows.first().is_some_and(|task| task[4] == "done")
        });
    });

    let said = say_from(&b, ASKED_KEY, "one more thing");

    assert!(!said.status.success(), "{said:?}");
    assert_eq!(
        String::from_utf8_lossy(&said.stderr),
        "priory say: runner a refused it: task 1 is done and owns no pull request\n"
    );
    assert_eq!(a.rows("runs").len(), 1);
}

#[test]
fn a_say_by_key_that_no_runner_holds_names_the_key() {
    let mut b = runner("say-key-unknown", "b", None);
    b.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );

    let said = say_from(&b, "github:owner/repo#9", "hello");

    assert!(!said.status.success(), "{said:?}");
    assert_eq!(
        String::from_utf8_lossy(&said.stderr),
        "priory say: no task has key github:owner/repo#9 on any runner, and no runner is named github\n"
    );
}

#[test]
fn a_view_only_machine_refuses_to_retire_its_own_consumer() {
    let (_a, laptop, ask, address) = asked_on_a_viewed("view-only-retire");
    until_ask(&address, &format!("a:{ask}"), |ask| ask["state"] == "open");
    let consumer = "priory.view.laptop";
    assert_eq!(cursors_of(&laptop, consumer), 1);

    let factory = laptop.dir.join("factory");
    let retired = laptop.priory(&["log", "retire", factory.to_str().unwrap(), consumer]);

    assert!(!retired.status.success(), "{retired:?}");
    assert_eq!(
        String::from_utf8_lossy(&retired.stderr),
        format!(
            "priory log retire: the view-only daemon of this PRIORY_HOME reads the log as \
             {consumer}: stop it first\n"
        )
    );
    assert_eq!(cursors_of(&laptop, consumer), 1);
}

/// How many cursors `consumer` has on `setup`'s log.
fn cursors_of(setup: &Setup, consumer: &str) -> usize {
    setup
        .bus()
        .connections()
        .unwrap()
        .into_iter()
        .filter(|connection| connection.consumer.starts_with(&format!("{consumer}@")))
        .count()
}

#[test]
fn a_running_daemon_refuses_to_retire_its_own_consumer() {
    let (a, _laptop, _ask, _address) = asked_on_a_viewed("daemon-retire");
    // A copy of the factory without `a`'s runner file, so only the running daemon claims `priory.a`.
    let factory = a.dir.join("without-a");
    let copied = harness::command("cp")
        .arg("-r")
        .arg(a.dir.join("factory"))
        .arg(&factory)
        .status()
        .unwrap();
    assert!(copied.success());
    fs::remove_file(factory.join("runners/a.toml")).unwrap();
    assert_eq!(cursors_of(&a, "priory.a"), 1);

    let retired = a.priory(&["log", "retire", factory.to_str().unwrap(), "priory.a"]);

    assert!(!retired.status.success(), "{retired:?}");
    assert_eq!(
        String::from_utf8_lossy(&retired.stderr),
        "priory log retire: the daemon of this PRIORY_HOME reads the log as priory.a: stop it \
         first\n"
    );
    assert_eq!(cursors_of(&a, "priory.a"), 1);
}

#[test]
fn a_stopped_view_only_daemons_consumer_can_be_retired() {
    let (_a, mut laptop, ask, address) = asked_on_a_viewed("stopped-view-retire");
    until_ask(&address, &format!("a:{ask}"), |ask| ask["state"] == "open");
    laptop.crash();
    assert_eq!(cursors_of(&laptop, "priory.view.laptop"), 1);

    let factory = laptop.dir.join("factory");
    let retired = laptop.priory(&[
        "log",
        "retire",
        factory.to_str().unwrap(),
        "priory.view.laptop",
    ]);

    assert!(retired.status.success(), "{retired:?}");
    assert!(
        String::from_utf8_lossy(&retired.stdout).starts_with("retired priory.view.laptop on"),
        "{retired:?}"
    );
    assert_eq!(cursors_of(&laptop, "priory.view.laptop"), 0);
}
