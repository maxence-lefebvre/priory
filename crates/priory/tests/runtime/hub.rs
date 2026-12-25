use super::*;

#[test]
fn another_runners_open_ask_is_listed_with_its_runner_on_the_asks_and_desk_endpoints() {
    let (_a, b, ask, address) = asked_on_a("remote-listed");
    let id = format!("a:{ask}");

    let listed = until_ask(&address, &id, |ask| ask["state"] == "open");

    assert_eq!(listed["runner"], "a", "{listed}");
    assert_eq!(listed["revision"], 1, "{listed}");
    assert!(listed["last_seen"].is_string(), "{listed}");
    let (_, desk) = runner_http(&address, "GET", "/api/desk", "");
    let item = desk["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("{desk}"));
    assert_eq!(item["runner"], "a");
    assert_eq!(item["priority"], "warning");
    assert!(
        desk["ranked"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == id),
        "{desk}"
    );
    let cli = b.priory(&["asks", "--json"]);
    let cli: serde_json::Value = serde_json::from_slice(&cli.stdout).unwrap();
    assert!(
        cli["asks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|ask| ask["id"] == id),
        "{cli}"
    );
}

#[test]
fn an_answer_to_another_runners_ask_whose_id_the_web_view_encoded_is_accepted() {
    let (_a, _b, ask, address) = asked_on_a("remote-answer-encoded");
    until_ask(&address, &format!("a:{ask}"), |ask| ask["state"] == "open");

    // The web view sends `encodeURIComponent("a:<ask>")`, so the `:` arrives as `%3A`.
    let (status, sent) = runner_http(
        &address,
        "POST",
        &format!("/api/asks/a%3A{ask}/answer"),
        r#"{"option": "approved", "revision": 1}"#,
    );

    assert_eq!(status, 202, "{sent}");
    assert_eq!(sent["sent"], "a");
}

#[test]
fn an_answer_sent_to_another_runners_ask_is_accepted_applied_by_its_runner_and_its_outcome_listed()
{
    let (a, _b, ask, address) = asked_on_a("remote-answer");
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");

    let (status, sent) = runner_http(
        &address,
        "POST",
        &format!("/api/asks/{id}/answer"),
        r#"{"option": "approved", "revision": 1}"#,
    );

    assert_eq!(status, 202, "{sent}");
    assert_eq!(sent["sent"], "a");
    let submission = sent["submission"].as_str().unwrap().to_owned();
    let closed = until_ask(&address, &id, |ask| {
        ask["state"] == "answered" && ask["submissions"][0]["outcome"] == "answered"
    });
    assert_eq!(closed["answer"], "approved", "{closed}");
    assert_eq!(closed["submissions"][0]["submission"], submission.as_str());
    a.until("tasks", |rows| rows[0][4] == "done");
}

#[test]
fn a_resent_answer_to_another_runners_ask_gets_its_first_reply_after_the_runner_applied_it() {
    let (a, _b, ask, address) = asked_on_a("remote-resend");
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");
    let body =
        r#"{"option": "approved", "revision": 1, "call": "0a1b2c3d-0000-4000-8000-000000000002"}"#;
    let path = format!("/api/asks/{id}/answer");

    let (status, first) = runner_http(&address, "POST", &path, body);
    assert_eq!(status, 202, "{first}");
    until_ask(&address, &id, |ask| {
        ask["state"] == "answered" && ask["submissions"][0]["outcome"] == "answered"
    });
    let (status, again) = runner_http(&address, "POST", &path, body);

    assert_eq!(status, 202, "{again}");
    assert_eq!(again["submission"], first["submission"]);
    assert_eq!(on_log(&a, "priory.ask.answered").len(), 1);
}

#[test]
fn a_stale_answer_to_another_runners_ask_gets_409_and_nothing_is_published() {
    let (a, _b, ask, address) = asked_on_a("remote-stale");
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");

    let (status, refused) = runner_http(
        &address,
        "POST",
        &format!("/api/asks/{id}/answer"),
        r#"{"option": "approved", "revision": 2}"#,
    );

    assert_eq!(status, 409, "{refused}");
    assert_eq!(refused["ask"]["id"], id.as_str(), "{refused}");
    assert_eq!(
        refused["error"],
        format!("ask {id} is at revision 1, not 2"),
        "{refused}"
    );
    assert!(on_log(&a, "priory.ask.answered").is_empty());
}

#[test]
fn a_remote_write_whose_publish_fails_says_the_log_may_hold_it_not_that_nothing_was_sent() {
    let (_a, b, ask, address) = asked_on_a("remote-unconfirmed");
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");
    until_task(&address, ASKED_KEY, "a", |task| {
        task.is_some_and(|task| task["generation"] == 1)
    });
    // b's own first publishes must land first: one the trigger refuses ends its daemon.
    logged(&b, "priory.runner.wanted", json!({ "runner": "b" }));
    let bus = rusqlite::Connection::open(&b.bus).unwrap();
    bus.execute_batch(
        "CREATE TRIGGER lost BEFORE INSERT ON messages BEGIN SELECT RAISE(ABORT, 'disk gone'); END",
    )
    .unwrap();

    let answered = runner_http(
        &address,
        "POST",
        &format!("/api/asks/{id}/answer"),
        r#"{"option": "approved", "revision": 1}"#,
    );
    let cancelled = runner_http(
        &address,
        "POST",
        &remote_act("a", ASKED_KEY, "cancel"),
        r#"{"generation": 1}"#,
    );
    bus.execute_batch("DROP TRIGGER lost").unwrap();

    for ((status, body), what) in [(answered, "ask"), (cancelled, "task")] {
        assert_eq!(status, 504, "{body}");
        let error = body["error"].as_str().unwrap_or_default();
        assert!(
            error.ends_with(&format!(
                ". The log may hold it: read the {what} before you retry"
            )),
            "{error}"
        );
    }
}

#[test]
fn of_two_answers_to_one_revision_the_first_stands_and_the_other_shows_refused_without_a_new_revision()
 {
    let (a, _b, ask, address) = asked_on_a("remote-twice");
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");
    let path = format!("/api/asks/{id}/answer");

    let mut submissions = Vec::new();
    for option in ["approved", "rejected"] {
        let body = json!({ "option": option, "revision": 1 }).to_string();
        let (status, sent) = runner_http(&address, "POST", &path, &body);
        assert_eq!(status, 202, "{sent}");
        submissions.push(sent["submission"].as_str().unwrap().to_owned());
    }

    let closed = until_ask(&address, &id, |ask| {
        ask["submissions"]
            .as_array()
            .is_some_and(|sent| sent.iter().all(|sent| !sent["outcome"].is_null()))
            && ask["refused"]
                .as_array()
                .is_some_and(|refused| !refused.is_empty())
    });
    let outcomes: Vec<(&str, &str)> = closed["submissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sent| {
            (
                sent["text"].as_str().unwrap(),
                sent["outcome"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(outcomes.contains(&("approved", "answered")), "{closed}");
    assert!(outcomes.contains(&("rejected", "refused")), "{closed}");
    assert_eq!(closed["answer"], "approved", "{closed}");
    assert_eq!(
        closed["revision"], 1,
        "a refusal does not revise the question"
    );
    let versions: Vec<i64> = on_log(&a, "priory.ask.posted")
        .iter()
        .map(|post| post.data["version"].as_i64().unwrap())
        .collect();
    // Asked, answered, then refused: one post can cover changes read in one pass.
    assert_eq!(versions.last(), Some(&3), "{versions:?}");
    assert!(versions.is_sorted(), "{versions:?}");
}

#[test]
fn an_answer_sent_while_its_runner_is_away_is_applied_once_when_it_starts_again() {
    let (mut a, _b, ask, address) = asked_on_a("remote-away");
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");
    a.crash();

    let (status, sent) = runner_http(
        &address,
        "POST",
        &format!("/api/asks/{id}/answer"),
        r#"{"option": "approved", "revision": 1}"#,
    );
    assert_eq!(status, 202, "{sent}");
    let pending = until_ask(&address, &id, |ask| {
        ask["submissions"]
            .as_array()
            .is_some_and(|sent| !sent.is_empty())
    });
    assert!(pending["submissions"][0]["outcome"].is_null(), "{pending}");
    assert_eq!(pending["state"], "open", "{pending}");

    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );

    until_ask(&address, &id, |ask| {
        ask["state"] == "answered" && ask["submissions"][0]["outcome"] == "answered"
    });
    assert_eq!(on_log(&a, "priory.ask.applied").len(), 1);
}

#[test]
fn a_refused_dismiss_of_another_runners_ask_comes_back_with_the_owners_reason() {
    let (a, b, ask, address) = asked_on_a("remote-dismiss");
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");
    let factory = b.dir.join("factory");

    let sent = b.priory(&["dismiss", "--revision", "1", factory.to_str().unwrap(), &id]);

    assert!(
        sent.status.success(),
        "{}",
        String::from_utf8_lossy(&sent.stderr)
    );
    let refused = until_ask(&address, &id, |ask| {
        ask["submissions"][0]["outcome"] == "refused"
    });
    assert_eq!(refused["submissions"][0]["verb"], "dismiss");
    assert_eq!(
        refused["submissions"][0]["why"],
        format!("ask {ask} moves its task on by its options: answer it instead"),
        "{refused}"
    );
    assert_eq!(a.rows("asks").len(), 1, "the ask stays open on a");
}

#[test]
fn a_mirror_keeps_the_highest_version_of_a_post_whatever_order_it_reads_them_in() {
    let mut b = runner("remote-versions", "b", None);
    let post = |version: i64, question: &str| {
        Message::new(
            "priory.ask.posted",
            json!({
                "runner": "a", "ask": 7, "version": version, "kind": "step",
                "listed": { "id": 7, "state": "open", "revision": version, "question": question },
            }),
        )
    };
    b.publish(&post(2, "newer"));
    b.publish(&post(1, "older"));
    b.publish(&requested(1));

    b.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    b.until("inbox", |rows| {
        rows.iter().any(|row| row[1] == "factory.task.requested")
    });

    let asks = b.priory(&["asks", "--json"]);
    let asks: serde_json::Value = serde_json::from_slice(&asks.stdout).unwrap();
    let mirrored: Vec<&serde_json::Value> = asks["asks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|ask| ask["id"] == "a:7")
        .collect();
    assert_eq!(mirrored.len(), 1, "{asks}");
    assert_eq!(mirrored[0]["question"], "newer");
}

#[test]
fn a_mirror_lists_the_plan_of_the_latest_post_and_none_from_an_older_runner() {
    let mut b = runner("remote-plan", "b", None);
    let post = |ask: i64, version: i64, plan: Option<&str>| {
        let mut data = json!({
            "runner": "a", "ask": ask, "version": version, "kind": "step",
            "listed": { "id": ask, "state": "open", "revision": version, "question": "approve?",
              "approves_plan": true },
        });
        if let Some(text) = plan {
            data["plan_file"] = json!({ "ask": ask, "revision": version, "step": "plan", "run": 1,
              "files": [{ "path": "/w/.priory/plan.md", "text": text, "truncated": false }] });
        }
        Message::new("priory.ask.posted", data)
    };
    b.publish(&post(7, 1, Some("first plan")));
    b.publish(&post(7, 2, Some("second plan")));
    b.publish(&post(8, 1, None));
    b.publish(&requested(1));

    b.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    b.until("inbox", |rows| {
        rows.iter().any(|row| row[1] == "factory.task.requested")
    });

    let asks = b.priory(&["asks", "--json"]);
    let asks: serde_json::Value = serde_json::from_slice(&asks.stdout).unwrap();
    let listed = |id: &str| {
        asks["asks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|ask| ask["id"] == id)
            .unwrap_or_else(|| panic!("{asks}"))
            .clone()
    };
    let current = listed("a:7");
    assert_eq!(
        (
            &current["plan_file"]["revision"],
            &current["plan_file"]["files"][0]["text"]
        ),
        (&json!(2), &json!("second plan")),
        "{current}"
    );
    let older = listed("a:8");
    assert_eq!(older["approves_plan"], true, "{older}");
    assert!(older.get("plan_file").is_none(), "{older}");
}

const OLD_PLAN: &str = r#"[{"path":"/w/.priory/plan.md","text":"the plan","truncated":false}]"#;

/// Sets `setup`'s state file back to schema 141, as the release before the plan's post wrote it.
fn back_to_141(setup: &Setup, sql: &str) {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(&format!("{sql} PRAGMA user_version = 141;"))
        .unwrap();
}

#[test]
fn an_approval_ask_posted_before_the_upgrade_shows_its_plan_on_the_hub_once_both_upgrade() {
    let (mut a, mut b, ask, address) = asked_on_a("upgrade-owner");
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");
    a.crash();
    b.crash();
    let posted = on_log(&a, "priory.ask.posted").len();
    back_to_141(
        &a,
        &format!(
            "INSERT INTO ask_plans (ask, step, run, files, contents)
               SELECT id, 'plan', 1, '{OLD_PLAN}', '{{}}' FROM asks WHERE id = {ask};"
        ),
    );
    back_to_141(
        &b,
        "UPDATE remote_asks SET data = json_remove(data, '$.plan_file');
         UPDATE inbox SET data = json_remove(data, '$.plan_file') WHERE type = 'priory.ask.posted';",
    );

    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    let address = start_serving(&mut b, T0);

    let shown = until_ask(&address, &id, |ask| !ask["plan_file"].is_null());
    assert_eq!(
        shown["plan_file"]["files"][0]["text"], "the plan",
        "{shown}"
    );
    assert_eq!(
        on_log(&a, "priory.ask.posted").len(),
        posted + 1,
        "one catch-up post"
    );
}

#[test]
fn a_plan_posted_to_the_hub_before_it_upgrades_shows_once_it_does() {
    let (mut a, mut b, ask, address) = asked_on_a("upgrade-hub");
    let id = format!("a:{ask}");
    until_ask(&address, &id, |ask| ask["state"] == "open");
    a.crash();
    b.crash();
    back_to_141(
        &b,
        &format!(
            "UPDATE remote_asks SET data = json_remove(data, '$.plan_file');
             UPDATE inbox SET data = json_set(data, '$.plan_file', json_object('ask', {ask},
               'revision', 1, 'step', 'plan', 'run', 1, 'files', json('{OLD_PLAN}')))
             WHERE type = 'priory.ask.posted';"
        ),
    );

    let address = start_serving(&mut b, T0);

    let shown = until_ask(&address, &id, |ask| !ask["plan_file"].is_null());
    assert_eq!(
        shown["plan_file"]["files"][0]["text"], "the plan",
        "{shown}"
    );
}

#[test]
fn a_command_answer_to_another_runners_ask_says_where_it_runs_and_needs_run() {
    let mut b = runner("remote-command", "b", None);
    b.publish(&Message::new(
        "priory.ask.posted",
        json!({
            "runner": "a", "ask": 7, "version": 1, "kind": "step",
            "listed": {
                "id": 7, "state": "open", "revision": 1, "question": "Deploy?",
                "command": { "argv": ["deploy"], "dir": ".", "runs": ["approved"] },
            },
        }),
    ));
    b.publish(&requested(1));
    b.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    b.until("inbox", |rows| {
        rows.iter().any(|row| row[1] == "factory.task.requested")
    });
    let factory = b.dir.join("factory");
    let dir = factory.to_str().unwrap();

    let unconfirmed = b.priory(&["answer", "--revision", "1", dir, "a:7", "approved"]);
    let confirmed = b.priory(&["answer", "--revision", "1", "--run", dir, "a:7", "approved"]);

    assert_eq!(
        String::from_utf8_lossy(&unconfirmed.stderr),
        "priory answer: ask a:7 runs its command when answered \"approved\". Runs on a: answer again with --run to run it\n"
    );
    assert!(
        confirmed.status.success(),
        "{}",
        String::from_utf8_lossy(&confirmed.stderr)
    );
    assert!(
        String::from_utf8_lossy(&confirmed.stdout).ends_with("Runs on a.\n"),
        "{}",
        String::from_utf8_lossy(&confirmed.stdout)
    );
    let sent = on_log(&b, "priory.ask.answered");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].data["run"], true);
}

#[test]
fn a_factory_with_one_runner_posts_no_ask() {
    let mut setup = Setup::new("remote-one-runner");
    fs::write(setup.dir.join("factory/workflows/approve.toml"), APPROVE).unwrap();
    let mut asked = requested(1);
    asked.data["workflow"] = json!("approve");
    setup.publish(&asked);

    setup.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    setup.until("asks", |rows| rows.len() == 1);
    // Two more ticks, so a post queued with the ask would be on the log by now.
    std::thread::sleep(Duration::from_secs(2));

    assert!(on_log(&setup, "priory.ask.posted").is_empty());
}
