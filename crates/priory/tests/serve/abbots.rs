use super::*;

const SPEAKER: &str = "+++\ndescription = \"Speaks for Bonjour.\"\nharness = \"claude-code\"\n+++\nYou keep the person's day.\n";

const TRIAGER: &str = "+++\ndescription = \"Sorts Bonjour's wakes.\"\nharness = \"claude-code\"\nmodel = \"haiku\"\n+++\nSort the wake.\n";

const WAKE: &str = "start = \"triage\"\n\n[[steps]]\nid = \"triage\"\ndecides = \"model\"\nagent = \"triager\"\nprompt = \"Sort it.\"\neffect = \"read\"\nnext = { ignore = \"done\", note = \"done\", act = \"done\", ask = \"done\" }\n";

const STANDUP: &str = "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"07:00\"\ndays = [\"mon\", \"tue\", \"wed\", \"thu\", \"fri\"]\ntimezone = \"Europe/Paris\"\nworkflow = \"wake\"\n";

const BONJOUR: &str = "name = \"Bonjour\"\navatar = \"abbots/bonjour.svg\"\nagent = \"bonjour\"\nlane = \"me/standup\"\ntriggers = [\"standup\"]\n";

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><script>alert(1)</script></svg>\n";

/// The serve factory with the abbot Bonjour, which owns the `standup` schedule.
pub(super) fn with_abbot(name: &str) -> Setup {
    let setup = Setup::new(name, SERVE);
    let factory = setup.dir.join("factory");
    for (path, content) in [
        ("agents/bonjour/agent.md", SPEAKER),
        ("agents/triager/agent.md", TRIAGER),
        ("workflows/wake.toml", WAKE),
        ("abbots/bonjour.toml", BONJOUR),
        ("abbots/bonjour.svg", SVG),
    ] {
        fs::create_dir_all(factory.join(path).parent().unwrap()).unwrap();
        fs::write(factory.join(path), content).unwrap();
    }
    setup.schedule("standup", STANDUP);
    setup
}

#[test]
fn an_abbot_lists_its_open_ask_its_recent_closed_items_and_its_schedules_next_firing() {
    let setup = with_abbot("abbots-json");
    setup.seed();
    for key in ["docs-3", "docs-4"] {
        succeeded(&setup.priory(&[
            "request",
            &setup.factory(),
            "--repo",
            "owner/repo",
            "--workflow",
            "implement",
            "--key",
            key,
            "Fix it",
        ]));
    }
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    let db = setup.db();
    db.execute_batch(
        "UPDATE tasks SET labels = '{\"abbot\":\"bonjour\"}' WHERE id IN (1, 3, 4);
         UPDATE tasks SET state = 'done' WHERE id IN (3, 4);
         UPDATE tasks SET changed = '2026-11-18T09:00:00Z' WHERE id = 3;
         UPDATE tasks SET changed = '2026-11-12T09:00:00Z' WHERE id = 4;
         INSERT INTO asks (task, step, kind, revision, question, options)
           VALUES (2, 'implement', 'agent', 2, 'Not Bonjour''s?', '[\"yes\"]');",
    )
    .unwrap();
    let factory = setup.factory();
    let now = "2026-11-20T09:00:00Z";

    let abbots = setup.json_at(now, &["abbots", &factory, "--json"]);
    let schedules = setup.json_at(now, &["schedules", &factory, "--json"]);

    let bonjour = &abbots["abbots"][0];
    assert_eq!(bonjour["id"], "bonjour");
    assert_eq!(bonjour["lane"], "me/standup");
    assert_eq!(bonjour["avatar"], "/api/abbots/bonjour/avatar");
    assert_eq!(bonjour["needs"], 1, "{bonjour}");
    let closed: Vec<&Value> = bonjour["closed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| &task["id"])
        .collect();
    assert_eq!(closed, [&json!(3)]);
    assert_eq!(bonjour["automations"][0]["trigger"], "standup");
    assert_eq!(bonjour["automations"][0]["when"], "Weekdays at 07:00");
    let standup = schedules["schedules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|schedule| schedule["trigger"] == "standup")
        .unwrap();
    assert_eq!(bonjour["automations"][0]["next"], standup["next"]);
    assert_eq!(
        bonjour["automations"][1]["trigger"],
        "abbot-bonjour-compact"
    );
    assert_eq!(bonjour["automations"][0]["next"], "2026-11-23T06:00:00Z");
}

#[test]
fn an_abbots_panel_lists_only_its_labelled_items_and_its_svg_avatar_runs_no_script() {
    let mut setup = with_abbot("abbots-api");
    setup.seed();
    setup
        .db()
        .execute(
            "UPDATE tasks SET labels = '{\"abbot\":\"bonjour\"}' WHERE id = 1",
            [],
        )
        .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let panel = api(&address, "/api/abbots/bonjour");
    let listed = api(&address, "/api/abbots");
    let desk = api(&address, "/api/desk");
    let unknown = get(&address, "/api/abbots/wren", Some(TOKEN));
    let avatar = head_and_body(&address, "/api/abbots/bonjour/avatar");

    let needs: Vec<&Value> = panel["needs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| &item["task"])
        .collect();
    assert_eq!(needs, [&json!(1)], "{panel}");
    assert_eq!(panel["name"], "Bonjour");
    assert_eq!(panel["state"], "asleep");
    assert_eq!(
        panel["spend"],
        json!({ "today": 0.0, "day": null, "hour": 0.0, "burn": null, "rate": null, "workers": 0, "unpriced": false })
    );
    let mut listed_panel = listed["abbots"][0].clone();
    listed_panel["revision"] = panel["revision"].clone();
    assert_eq!(listed["abbots"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed_panel, panel, "the list holds each abbot's panel");
    assert_eq!(
        desk["abbots"],
        json!({ "bonjour": 1 }),
        "the desk counts what waits on the person for each abbot, as its panel's needs: {desk}"
    );
    assert_eq!(unknown.0, 404, "{}", unknown.1);
    let (head, body) = avatar;
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("Content-Type: image/svg+xml\r\n"), "{head}");
    let policy = head
        .lines()
        .find_map(|line| line.strip_prefix("Content-Security-Policy: "))
        .unwrap_or_else(|| panic!("no policy in {head}"));
    assert!(policy.contains("default-src 'none'"), "{policy}");
    assert!(!policy.contains("script-src"), "{policy}");
    assert!(policy.contains("sandbox"), "{policy}");
    assert_eq!(body, SVG);
}

/// The response head and body of `GET path` with the token.
fn head_and_body(address: &str, path: &str) -> (String, String) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (head, body) = response.split_once("\r\n\r\n").unwrap();
    (head.to_owned(), body.to_owned())
}

#[test]
fn an_avatar_swapped_after_load_is_checked_again_on_each_read() {
    let mut setup = with_abbot("abbots-avatar-swap");
    setup.seed();
    let avatar = setup.dir.join("factory/abbots/bonjour.svg");
    let secret = setup.dir.join("secret.svg");
    fs::write(&secret, SVG).unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let path = "/api/abbots/bonjour/avatar";

    let served = get(&address, path, Some(TOKEN));
    fs::remove_file(&avatar).unwrap();
    std::os::unix::fs::symlink(&secret, &avatar).unwrap();
    let linked = get(&address, path, Some(TOKEN));
    fs::remove_file(&avatar).unwrap();
    let made = harness::command("mkfifo").arg(&avatar).status().unwrap();
    assert!(made.success());
    let fifo = get(&address, path, Some(TOKEN));
    fs::remove_file(&avatar).unwrap();
    fs::write(&avatar, format!("<svg>{}</svg>", " ".repeat(65 * 1024))).unwrap();
    let big = get(&address, path, Some(TOKEN));
    let elsewhere = setup.dir.join("elsewhere");
    fs::rename(setup.dir.join("factory/abbots"), &elsewhere).unwrap();
    fs::write(elsewhere.join("bonjour.svg"), SVG).unwrap();
    std::os::unix::fs::symlink(&elsewhere, setup.dir.join("factory/abbots")).unwrap();
    let parent = get(&address, path, Some(TOKEN));

    assert_eq!(served.0, 200, "{}", served.1);
    assert_eq!(linked.0, 404, "{}", linked.1);
    assert!(
        linked.1.contains("outside the factory folder"),
        "{}",
        linked.1
    );
    assert_eq!(fifo.0, 404, "{}", fifo.1);
    assert!(fifo.1.contains("not a regular file"), "{}", fifo.1);
    assert_eq!(big.0, 404, "{}", big.1);
    assert!(big.1.contains("over the 64 KB limit"), "{}", big.1);
    assert_eq!(parent.0, 404, "{}", parent.1);
    assert!(!parent.1.contains("<svg"), "{}", parent.1);
}

#[test]
fn a_message_posted_or_said_to_an_abbot_starts_one_wake_that_hears_each_one() {
    let mut setup = with_abbot("abbot-say");
    let address = setup.start(&["serve", &setup.factory()]);
    let say = |abbot: &str| setup.priory(&["abbot", &setup.factory(), "say", abbot, "Ready?"]);

    let posted = post(
        &address,
        "/api/abbots/bonjour/say",
        "",
        r#"{"text":"Ready?"}"#,
    );
    let unknown = post(&address, "/api/abbots/wren/say", "", r#"{"text":"Ready?"}"#);
    let blank = post(&address, "/api/abbots/bonjour/say", "", r#"{"text":" "}"#);
    let again = say("bonjour");
    let usage = setup.priory(&["abbot", &setup.factory(), "say", "bonjour"]);
    let nobody = say("wren");
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));

    assert_eq!(posted.0, 200, "{}", posted.1);
    assert_eq!(
        serde_json::from_str::<Value>(&posted.1).unwrap()["ok"],
        "said to abbot bonjour, on task key abbot:bonjour"
    );
    assert_eq!(unknown.0, 404, "{}", unknown.1);
    assert_eq!(
        (blank.0, blank.1.contains("the message is empty")),
        (400, true)
    );
    succeeded(&again);
    assert!(!usage.status.success());
    assert!(
        String::from_utf8_lossy(&nobody.stderr).contains("no abbot wren"),
        "{nobody:?}"
    );
    let db = setup.db();
    let wakes: Vec<(String, String)> = db
        .prepare("SELECT key, trigger FROM tasks")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        wakes,
        [("abbot:bonjour".to_owned(), "abbot-bonjour".to_owned())]
    );
    let heard: i64 = db
        .query_row(
            "SELECT count(*) FROM journal_entries WHERE trigger = 'abbot-bonjour' AND kind = 'heard'
               AND body = '\"Ready?\"'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(heard, 2);
}

#[test]
fn the_abbots_order_keeps_known_ids_once_and_outlives_the_daemon() {
    let mut setup = with_abbot("abbots-order");
    let wren =
        "name = \"Wren\"\nagent = \"bonjour\"\nlane = \"me/standup\"\ntriggers = [\"evening\"]\n";
    fs::write(setup.dir.join("factory/abbots/wren.toml"), wren).unwrap();
    setup.schedule("evening", &STANDUP.replace("07:00", "19:00"));
    let address = setup.start(&["daemon", &setup.factory()]);
    let order = |address: &str| api(address, "/api/abbots/order")["order"].clone();

    let before = order(&address);
    let saved = post(
        &address,
        "/api/abbots/order",
        "",
        r#"{"order": ["wren", "ghost", "bonjour", "wren"]}"#,
    );
    let bad = post(&address, "/api/abbots/order", "", r#"{"order": "wren"}"#);
    let extra = post(
        &address,
        "/api/abbots/order",
        "",
        r#"{"order": [], "person": "Ana"}"#,
    );

    assert_eq!(before, json!([]));
    assert_eq!(saved.0, 200, "{}", saved.1);
    assert_eq!(bad.0, 400, "{}", bad.1);
    assert_eq!(extra.0, 400, "{}", extra.1);
    assert_eq!(order(&address), json!(["wren", "bonjour"]));
    let address = setup.start(&["daemon", &setup.factory()]);
    assert_eq!(order(&address), json!(["wren", "bonjour"]));
}

/// A priced step of task `task` at `time` that spent `dollars`, at $1 per million input tokens.
fn spent(db: &rusqlite::Connection, task: i64, time: &str, dollars: f64) {
    let data = json!({ "task": task.to_string(), "decider": "model", "model": "m1",
        "tokens": { "input": (dollars * 1_000_000.0) as i64 } });
    db.execute(
        "INSERT INTO trace (id, type, time, event)
         VALUES (lower(hex(randomblob(16))), 'factory.step.ended', ?1, json_object('data', json(?2)))",
        rusqlite::params![time, data.to_string()],
    )
    .unwrap();
}

#[test]
fn an_abbots_panel_prices_its_workers_and_wakes_and_names_the_report_each_wake_wrote() {
    let mut setup = with_abbot("abbots-activity");
    let factory = setup.dir.join("factory");
    fs::write(
        factory.join("prices.toml"),
        "[m1]\ninput = 1.0\noutput = 1.0\ncache_read = 0.0\ncache_write = 0.0\n",
    )
    .unwrap();
    fs::write(
        factory.join("abbots/bonjour.toml"),
        format!("{BONJOUR}workflows = [\"implement\"]\n\n[caps]\nday = 1.0\nburn = 5.0\n"),
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);
    let db = setup.db();
    // PRIORY_NOW is 12:00Z: two wakes, then a worker that ended an hour ago and one that runs.
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, changed, labels) VALUES
           (1, 'schedule:standup@2026-11-17T11:30:00Z', 'wake', 'triage', 'done', 'now', 'me/standup', 0, 'standup', 's', '2026-11-17T11:30:00Z', '2026-11-17T11:36:00Z', '{\"abbot\":\"bonjour\"}'),
           (2, 'abbot:bonjour', 'wake', 'triage', 'done', 'now', 'me/standup', 0, 'abbot-bonjour', 's', '2026-11-17T11:40:00Z', '2026-11-17T11:45:00Z', '{\"abbot\":\"bonjour\"}'),
           (3, 'cli:fix-1', 'implement', 'implement', 'done', 'now', 'me/standup', 0, 'cli', 's', '2026-11-17T10:00:00Z', '2026-11-17T11:00:00Z', '{\"abbot\":\"bonjour\"}'),
           (4, 'cli:fix-2', 'implement', 'implement', 'running', 'now', 'me/standup', 0, 'cli', 's', '2026-11-17T11:50:00Z', '2026-11-17T11:50:00Z', '{\"abbot\":\"bonjour\"}');
         INSERT INTO runs (task, step, tmux, session, started, ended) VALUES
           (1, 'triage', 'priory-1', 's1', '2026-11-17T11:30:00Z', '2026-11-17T11:36:00Z'),
           (2, 'triage', 'priory-2', 's2', '2026-11-17T11:40:00Z', '2026-11-17T11:45:00Z');
         INSERT INTO journal_entries (id, trigger, kind, body, task, written, at) VALUES
           ('j1', 'abbot-bonjour', 'triage', '{\"outcome\":\"act\",\"wake\":1}', 'schedule:standup@2026-11-17T11:30:00Z', '2026-11-17T11:31:00Z', 1);
         INSERT INTO reports (task, revision, report, put) VALUES
           (1, 1, '{\"date\":\"2026-11-17\",\"sections\":[]}', '2026-11-17T11:35:00Z'),
           (3, 1, '{\"date\":\"2026-11-17\",\"sections\":[]}', '2026-11-17T10:30:00Z');",
    )
    .unwrap();
    for (task, time, dollars) in [
        (1, "2026-11-17T11:32:00.000Z", 0.25),
        (1, "2026-11-17T11:34:00.000Z", 0.15),
        (2, "2026-11-17T11:42:00.000Z", 0.5),
        (3, "2026-11-17T11:30:00.000Z", 0.05),
        (4, "2026-11-17T11:55:00.000Z", 0.2),
    ] {
        spent(&db, task, time, dollars);
    }

    let panel = api(&address, "/api/abbots/bonjour");

    assert_eq!(panel["spend"]["today"], 1.15, "{panel}");
    assert_eq!(panel["spend"]["hour"], 1.15);
    assert_eq!(panel["spend"]["day"], 1.0);
    assert_eq!(panel["spend"]["burn"], 5.0);
    assert_eq!(panel["state"], "capped");
    let until = panel["state_until"].as_str().unwrap();
    assert!(until > "2026-11-17T12:00:00", "{until}");
    let workers: Vec<(&Value, &Value)> = panel["workers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|worker| (&worker["id"], &worker["cost"]))
        .collect();
    assert_eq!(
        workers,
        [(&json!(4), &json!(0.2)), (&json!(3), &json!(0.05))]
    );
    let wakes: Vec<Value> = panel["wakes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|wake| {
            json!([
                wake["id"],
                wake["at"],
                wake["source"],
                wake["verdict"],
                wake["report"],
                wake["cost"]
            ])
        })
        .collect();
    assert_eq!(
        wakes,
        [
            json!([2, "2026-11-17T11:40:00Z", "message", null, null, 0.5]),
            json!([1, "2026-11-17T11:30:00Z", "schedule", "act", 1, 0.4]),
        ]
    );
    assert_eq!(panel["journal"], "abbot-bonjour");
}

#[test]
fn a_said_message_answers_the_id_of_the_heard_entry_its_journal_then_lists() {
    let mut setup = with_abbot("abbot-heard");
    let address = setup.start(&["serve", &setup.factory()]);

    let posted = post(
        &address,
        "/api/abbots/bonjour/say",
        "",
        r#"{"text":"Ready?"}"#,
    );
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    let listed = get(
        &address,
        "/api/journals/abbot-bonjour?kind=heard",
        Some(TOKEN),
    );

    assert_eq!(posted.0, 200, "{}", posted.1);
    let heard = serde_json::from_str::<Value>(&posted.1).unwrap()["heard"].clone();
    assert!(heard.as_str().is_some_and(|id| !id.is_empty()), "{heard}");
    let entries = serde_json::from_str::<Value>(&listed.1).unwrap()["entries"].clone();
    assert_eq!(
        entries
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| (entry["id"].clone(), entry["body"].clone()))
            .collect::<Vec<_>>(),
        [(heard, json!("Ready?"))]
    );
}

#[test]
fn a_message_sent_twice_with_one_key_is_heard_once_and_wakes_once() {
    let mut setup = with_abbot("abbot-key");
    let address = setup.start(&["serve", &setup.factory()]);
    let body = r#"{"text":"Ready?","key":"0b5b8a52-3e8c-4b39-9a59-0d1e6c2f7a11"}"#;

    let first = post(&address, "/api/abbots/bonjour/say", "", body);
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));
    let again = post(&address, "/api/abbots/bonjour/say", "", body);
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));

    let heard = |reply: &(u16, String)| {
        assert_eq!(reply.0, 200, "{}", reply.1);
        serde_json::from_str::<Value>(&reply.1).unwrap()["heard"].clone()
    };
    assert_eq!(heard(&first), "0b5b8a52-3e8c-4b39-9a59-0d1e6c2f7a11");
    assert_eq!(heard(&again), heard(&first));
    let db = setup.db();
    let count = |sql: &str| -> i64 { db.query_row(sql, [], |row| row.get(0)).unwrap() };
    assert_eq!(
        count("SELECT count(*) FROM journal_entries WHERE kind = 'heard'"),
        1
    );
    assert_eq!(
        count(
            "SELECT count(*) FROM inbox WHERE type LIKE '%task.requested'
               AND json_extract(data, '$.key') = 'abbot:bonjour'"
        ),
        1
    );
}

#[test]
fn a_key_that_is_not_a_v4_uuid_is_refused_and_publishes_nothing() {
    let mut setup = with_abbot("abbot-key-version");
    let address = setup.start(&["serve", &setup.factory()]);
    // A v5 id, as a schedule firing's, a v1 id and the nil UUID.
    let keys = [
        "886313e1-3b8a-5372-9b90-0c9aee199e5d",
        "6ba7b810-9dad-11d1-80b4-00c04fd430c8",
        "00000000-0000-0000-0000-000000000000",
    ];

    let replies: Vec<(u16, String)> = keys
        .iter()
        .map(|key| {
            let body = format!(r#"{{"text":"Ready?","key":"{key}"}}"#);
            post(&address, "/api/abbots/bonjour/say", "", &body)
        })
        .collect();
    succeeded(&setup.priory(&["daemon", &setup.factory(), "--once"]));

    for reply in &replies {
        assert_eq!(reply.0, 400, "{}", reply.1);
        assert!(reply.1.contains("version 4"), "{}", reply.1);
    }
    let db = setup.db();
    let heard: i64 = db
        .query_row(
            "SELECT count(*) FROM inbox WHERE type = 'priory.journal.appended'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(heard, 0);
}

#[test]
fn a_view_only_machine_gives_no_abbot_state_spend_workers_or_wakes() {
    let mut setup = with_abbot("abbot-viewing");
    let address = setup.start(&["serve", &setup.factory()]);
    let db = setup.db();
    // The viewer copied a wake and a worker of the runner, and a part of their trace.
    db.execute_batch(
        "INSERT INTO runner (id, name) VALUES (1, 'viewer');
         INSERT INTO view_only (id) VALUES (1);
         INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, changed, labels) VALUES
           (1, 'schedule:standup@2026-11-17T11:30:00Z', 'wake', 'triage', 'done', 'now', 'me/standup', 0, 'standup', 's', '2026-11-17T11:30:00Z', '2026-11-17T11:36:00Z', '{\"abbot\":\"bonjour\"}'),
           (2, 'cli:fix-1', 'implement', 'implement', 'running', 'now', 'me/standup', 0, 'cli', 's', '2026-11-17T11:50:00Z', '2026-11-17T11:50:00Z', '{\"abbot\":\"bonjour\"}');",
    )
    .unwrap();
    spent(&db, 1, "2026-11-17T11:32:00.000Z", 0.25);

    let panel = api(&address, "/api/abbots/bonjour");

    for key in ["state", "spend", "workers", "wakes"] {
        assert_eq!(panel[key], Value::Null, "{key}: {panel}");
    }
}

#[test]
fn an_abbots_read_lists_each_project_with_its_plans_progress_and_next_issues() {
    let setup = with_abbot("abbots-projects");
    let project = "\n[caps]\nworkers = 2\n\n[projects.admin]\nname = \"Admin redesign\"\nsource = { label = \"team=admin\" }\ngoal = \"The new admin shell.\"\nworkers = 1\nwake_at = \"08:30\"\n";
    fs::write(
        setup.dir.join("factory/abbots/bonjour.toml"),
        format!("{BONJOUR}{project}"),
    )
    .unwrap();
    setup.seed();
    let plan = json!({ "issues": [
        { "id": "ENG-1", "title": "Shell", "done": true },
        { "id": "ENG-2", "title": "Users table", "waits": "ENG-1 merges" },
    ]})
    .to_string();
    let db = setup.db();
    db.execute(
        "INSERT INTO journal_documents (trigger, name, id, body, task, runner, written, seq)
         VALUES ('abbot-bonjour.admin', 'plan', 'd1', ?1, 'schedule:abbot-bonjour.admin', 'a', '2026-11-20T08:31:00Z', 1)",
        [plan],
    )
    .unwrap();
    db.execute(
        "UPDATE tasks SET labels = '{\"abbot\":\"bonjour\",\"project\":\"admin\"}', state = 'running', trigger = 'cli' WHERE id = 1",
        [],
    )
    .unwrap();

    let abbots = setup.json_at(
        "2026-11-20T09:00:00Z",
        &["abbots", &setup.factory(), "--json"],
    );

    let admin = &abbots["abbots"][0]["projects"][0];
    assert_eq!(admin["key"], "admin", "{admin}");
    assert_eq!(admin["goal"], "The new admin shell.");
    assert_eq!(admin["source"], json!({ "label": "team=admin" }));
    assert_eq!(admin["progress"], json!({ "done": 1, "planned": 2 }));
    assert_eq!(
        admin["next"],
        json!([{ "id": "ENG-2", "title": "Users table", "waits": "ENG-1 merges" }])
    );
    assert_eq!(admin["workers"], json!({ "running": 1, "max": 1 }));
    assert_eq!(admin["journal"], "abbot-bonjour.admin");
    assert!(admin["next_wake"].is_string(), "{admin}");
}

#[test]
fn an_abbots_page_serves_each_plan_issue_with_its_state_and_its_tasks() {
    let mut setup = with_abbot("abbots-plan-issues");
    let projects = "\n[projects.admin]\nname = \"Admin\"\nsource = { label = \"team=admin\" }\ngoal = \"Ship it.\"\n\n[projects.ops]\nname = \"Ops\"\nsource = { label = \"team=ops\" }\ngoal = \"Keep it up.\"\n";
    fs::write(
        setup.dir.join("factory/abbots/bonjour.toml"),
        format!("{BONJOUR}{projects}"),
    )
    .unwrap();
    setup.seed();
    let plan = json!({ "issues": [
        { "id": "ENG-1", "title": "Shell", "done": true },
        { "id": "docs-1", "title": "Docs", "waits": "ENG-1" },
        { "id": "docs-2", "title": "Readme" },
        { "id": "ENG-4", "title": "Users table", "waits": "docs-2 merges" },
        { "id": "ENG-5", "title": "Settings", "waits": "ENG-1 merges" },
    ]})
    .to_string();
    let db = setup.db();
    for (journal, body) in [
        ("abbot-bonjour.admin", plan.as_str()),
        ("abbot-bonjour.ops", "# Ops\n\n- Rotate the keys"),
    ] {
        db.execute(
            "INSERT INTO journal_documents (trigger, name, id, body, task, runner, written, seq)
             VALUES (?1, 'plan', ?1, ?2, 's', 'a', '2026-11-17T08:00:00Z', 1)",
            [journal, body],
        )
        .unwrap();
    }
    db.execute_batch(
        "UPDATE tasks SET labels = '{\"abbot\":\"bonjour\",\"project\":\"admin\"}', trigger = 'cli';
         UPDATE tasks SET state = 'blocked', reason = 'tests fail' WHERE id = 2;",
    )
    .unwrap();
    let address = setup.start(&["serve", &setup.factory()]);

    let panel = api(&address, "/api/abbots/bonjour");
    let listed = api(&address, "/api/abbots");

    let admin = &panel["projects"][0];
    let states: Vec<(&str, &str)> = admin["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| {
            (
                issue["id"].as_str().unwrap(),
                issue["state"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        states,
        [
            ("ENG-1", "done"),
            ("docs-1", "your_turn"),
            ("docs-2", "stopped"),
            ("ENG-4", "waiting"),
            ("ENG-5", "next"),
        ],
        "{admin}"
    );
    assert_eq!(admin["issues"][3]["on"], json!(["docs-2"]));
    assert_eq!(admin["issues"][1]["tasks"][0]["id"], 1);
    assert_eq!(admin["issues"][1]["tasks"][0]["key"], "cli:docs-1");
    assert_eq!(admin["issues_left_out"], 0);
    let ops = &panel["projects"][1];
    assert_eq!(ops["issues"], json!([]), "{ops}");
    assert_eq!(ops["plan_text"], "# Ops\n\n- Rotate the keys");
    assert_eq!(listed["abbots"][0]["projects"][0].get("issues"), None);
}
