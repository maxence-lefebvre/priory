use super::*;

const KEY: &str = "github:owner/repo#1";

/// Runners `a` and `b` on one log, `a` asleep on an approve ask since `T0` and `b` serving at
/// `now`, with runner files for `c`, which `filters` limit, `d` and `old`. Returns both and `b`'s
/// address once `b` reads `a`'s claim.
fn given_on_a(test: &str, filters: &str, crashed: bool, now: &str) -> (Setup, Setup, String) {
    let mut a = runner(test, "a", None);
    let mut b = runner(test, "b", Some(&a));
    for (name, extra) in [("c", filters), ("d", ""), ("old", "")] {
        let file = b.dir.join(format!("factory/runners/{name}.toml"));
        fs::write(file, format!("platform = {{ os = \"linux\" }}\n{extra}")).unwrap();
    }
    with_serve(&b);
    let mut asked = requested(1);
    asked.data["workflow"] = json!("approve");
    a.publish(&asked);
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    a.until("asks", |rows| rows.len() == 1);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": KEY, "runner": "a", "hold": "kept" }),
    );
    if crashed {
        a.crash();
    }
    let address = start_serving(&mut b, now);
    until_task(&address, KEY, "a", |task| task.is_some());
    (a, b, address)
}

fn give(address: &str, owner: &str, body: serde_json::Value) -> (u16, serde_json::Value) {
    runner_http(
        address,
        "POST",
        &remote_act(owner, KEY, "give"),
        &body.to_string(),
    )
}

#[test]
fn give_http_refuses_a_live_lease_force_an_unknown_retired_or_filtered_runner_and_a_wrong_owner() {
    let filtered = "[[filters]]\nmatch = \"project=oss\"\n";
    let (_a, mut b, _) = given_on_a("give-http-refused", filtered, false, T0);
    // A runner is retired once its file goes after this machine saw it alive.
    b.publish(&Message::new("priory.runner.alive", json!({ "runner": "old" })).subject("old"));
    let deadline = Instant::now() + Duration::from_secs(60);
    while !leased(&b, "old") {
        assert!(
            Instant::now() < deadline,
            "b never read old's alive message"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    b.crash();
    fs::remove_file(b.dir.join("factory/runners/old.toml")).unwrap();
    let address = start_serving(&mut b, T0);
    until_task(&address, KEY, "a", |task| task.is_some());

    let (status, live) = give(&address, "a", json!({ "to": "b" }));
    assert_eq!(status, 409, "{live}");
    let live = live["error"].as_str().unwrap();
    assert!(live.starts_with("runner a's lease lasts until "), "{live}");
    assert!(
        live.ends_with(&format!(
            ", and a may still run {KEY}: give it then, or pass --force"
        )),
        "{live}"
    );
    let refusals = [
        (
            "a",
            json!({ "to": "b", "force": true }),
            400,
            "a give over HTTP takes no force: run priory give --force on a runner".to_owned(),
        ),
        (
            "a",
            json!({ "to": "zed" }),
            404,
            "runner zed has no runner file in runners/".to_owned(),
        ),
        (
            "a",
            json!({ "to": "old" }),
            422,
            "runner old left the factory: its runner file is gone".to_owned(),
        ),
        (
            "a",
            json!({ "to": "c" }),
            422,
            "runner c's filter project=oss holds it".to_owned(),
        ),
        (
            "b",
            json!({ "to": "d" }),
            409,
            format!("runner a holds {KEY} now, not runner b"),
        ),
    ];
    for (owner, body, want, error) in refusals {
        let (status, reply) = give(&address, owner, body.clone());
        assert_eq!(
            (status, reply["error"].as_str()),
            (want, Some(error.as_str())),
            "{body}: {reply}"
        );
    }
    let given = on_log(&b, "priory.task.claimed");
    assert!(
        given.iter().all(|claim| claim.data["given"] != true),
        "{given:?}"
    );
}

#[test]
fn give_http_gives_a_lapsed_task_once_per_call_and_one_of_two_gives_at_once_wins() {
    let (_a, b, address) = given_on_a("give-http-lapsed", "", true, AN_HOUR_LATER);
    let first = json!({ "to": "b", "call": "0b5d6c4e-8f0a-4f43-9b1e-1f0c2d3e4a5b" });
    let gives = [
        first.clone(),
        json!({ "to": "d", "call": "7c1e2f3a-4b5c-4d6e-8f70-819203a4b5c6" }),
    ]
    .map(|body| {
        let address = address.clone();
        std::thread::spawn(move || give(&address, "a", body))
    })
    .map(|give| give.join().unwrap());
    for (status, reply) in &gives {
        assert_eq!(*status, 200, "{reply}");
    }
    assert_eq!(
        gives[0].1["ok"],
        format!("{KEY} given to runner b: b takes it and a drops it as each reads the log")
    );
    let again = give(&address, "a", first);
    assert_eq!(again, gives[0], "a resend gets the first reply");

    let claims: Vec<_> = on_log(&b, "priory.task.claimed")
        .into_iter()
        .filter(|claim| claim.data["given"] == true)
        .collect();
    assert_eq!(claims.len(), 2, "one claim per call: {claims:?}");
    assert!(
        claims
            .iter()
            .all(|claim| claim.data["by"] == "serve" && claim.data["from"] == "a")
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    let outcomes = loop {
        let db = rusqlite::Connection::open(b.dir.join("priory.db")).unwrap();
        db.busy_timeout(Duration::from_secs(10)).unwrap();
        let outcomes: Vec<String> = db
            .prepare(
                "SELECT outcome FROM inbox WHERE type = 'priory.task.claimed'
                   AND json_extract(data, '$.given') = 1 ORDER BY outcome",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        if outcomes.len() == 2 || Instant::now() > deadline {
            break outcomes;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(
        outcomes,
        ["claimed", "refused"],
        "the first claim on the log wins"
    );
}

fn leased(setup: &Setup, runner: &str) -> bool {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db.query_row("SELECT 1 FROM leases WHERE runner = ?1", [runner], |_| {
        Ok(())
    })
    .is_ok()
}

#[test]
fn give_http_reads_the_runner_files_a_reload_changed_while_the_server_runs() {
    let (_a, b, address) = given_on_a("give-http-reload", "", true, AN_HOUR_LATER);
    let (status, unknown) = give(&address, "a", json!({ "to": "e" }));
    assert_eq!(status, 404, "{unknown}");

    let runners = b.dir.join("factory/runners");
    let filtered = "platform = { os = \"linux\" }\n[[filters]]\nmatch = \"project=oss\"\n";
    write_atomic(&runners.join("d.toml"), filtered);
    write_atomic(&runners.join("e.toml"), "platform = { os = \"linux\" }\n");
    until_record(&b, "factory.config.reloaded");

    let (status, refused) = give(&address, "a", json!({ "to": "d" }));
    assert_eq!(
        (status, refused["error"].as_str()),
        (422, Some("runner d's filter project=oss holds it")),
        "{refused}"
    );
    let (status, given) = give(&address, "a", json!({ "to": "e" }));
    assert_eq!(status, 200, "{given}");
}
