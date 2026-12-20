//! The runner that runs an abbot's wakes posts its state, spend, workers and wakes, and a
//! view-only machine serves them from the newest post.

use super::*;

const LOOKOUT: &str = "name = \"Lookout\"\nagent = \"implementer\"\nlane = \"me/lookout\"\ntriggers = [\"watch\"]\nworkflows = [\"approve\"]\n";

const WATCH: &str = "source = \"github\"\nrepo = \"owner/repo\"\non = \"issues.labeled\"\nfilter = { label = \"watch\" }\nworkflow = \"wake\"\nkey = \"issue.number\"\n";

const WAKE: &str = "start = \"triage\"\n\n[[steps]]\nid = \"triage\"\ndecides = \"model\"\nagent = \"triager\"\nprompt = \"Sort the wake.\"\neffect = \"read\"\nnext = { ignore = \"done\", note = \"done\", act = \"done\", ask = \"done\" }\n";

const TRIAGER: &str = "+++\ndescription = \"Sorts Lookout's wakes.\"\nharness = \"claude-code\"\nmodel = \"haiku\"\n+++\nYou sort one wake.\n";

/// Gives `setup`'s factory the abbot Lookout, which owns a trigger that no test fires.
fn with_lookout(setup: &Setup) {
    for (path, content) in [
        ("factory/abbots/lookout.toml", LOOKOUT),
        ("factory/triggers/watch.toml", WATCH),
        ("factory/workflows/wake.toml", WAKE),
        ("factory/agents/triager/agent.md", TRIAGER),
    ] {
        let file = setup.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
}

/// The view's panel of Lookout once `done` holds for it.
fn panel(address: &str, done: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let (status, body) = runner_http(address, "GET", "/api/abbots/lookout", "");
        if status == 200 && done(&body) {
            return body;
        }
        assert!(Instant::now() < deadline, "{status} {body}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Lookout as `priory abbots --json` prints it on `setup`.
fn own(setup: &Setup) -> serde_json::Value {
    let factory = setup.dir.join("factory");
    let listed = setup.priory(&["abbots", factory.to_str().unwrap(), "--json"]);
    assert!(listed.status.success(), "{listed:?}");
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    listed["abbots"][0].clone()
}

/// `wakes` with each `id` left out, which another machine reads as `<runner>:<key>`.
fn without_ids(wakes: &serde_json::Value) -> serde_json::Value {
    let mut wakes = wakes.clone();
    for wake in wakes.as_array_mut().into_iter().flatten() {
        wake.as_object_mut().unwrap().remove("id");
    }
    wakes
}

#[test]
fn a_view_only_machine_serves_the_state_spend_and_wakes_its_runner_posted() {
    let mut a = runner("abbot-status", "a", None);
    let mut laptop = runner("abbot-status", "laptop", Some(&a));
    with_serve(&laptop);
    with_lookout(&a);
    with_lookout(&laptop);
    let mut woken = requested(1);
    woken.data["workflow"] = json!("approve");
    woken.data["lane"] = json!("me/lookout");
    woken.data["labels"] = json!({ "abbot": "lookout" });
    a.publish(&woken);
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    a.until("asks", |rows| rows.len() == 1);
    let address = laptop.start_viewing(T0);

    let mine = own(&a);
    let shown = panel(&address, |panel| {
        panel["from"]["runner"] == "a"
            && without_ids(&panel["wakes"]) == without_ids(&mine["wakes"])
    });

    assert_eq!(mine["from"], serde_json::Value::Null);
    assert_eq!(
        [&shown["state"], &shown["spend"], &shown["state_since"]],
        [&mine["state"], &mine["spend"], &mine["state_since"]]
    );
    assert_eq!(shown["wakes"][0]["id"], "a:github:owner/repo#1", "{shown}");
    assert_eq!(shown["from"]["at"], T0);
}

/// A status post of Lookout by `runner`, read at `at`, whose newest wake started at `woke`.
fn status(runner: &str, at: &str, woke: &str) -> serde_json::Value {
    json!({
        "runner": runner, "abbot": "lookout", "version": 1, "at": at,
        "state": "asleep", "state_since": woke, "state_until": null, "breaker": null,
        "spend": { "today": 0.5, "day": 2.0, "hour": 0.0, "burn": null, "rate": null,
                   "workers": 0, "unpriced": false },
        "workers": [],
        "wakes": [{ "id": format!("{runner}:schedule:lookout"), "key": "schedule:lookout",
                    "at": woke, "state": "done", "trigger": "agent-label", "source": "github",
                    "what": format!("Woken on {runner}"), "verdict": "note", "cost": 0.1 }],
    })
}

#[test]
fn of_two_runners_posts_the_view_serves_the_newest_valid_wakes_even_from_posts_an_older_build_ignored()
 {
    let mut laptop = runner("abbot-status-two", "laptop", None);
    with_serve(&laptop);
    with_lookout(&laptop);
    laptop.start_viewing(T0);
    laptop.crash();
    let db = rusqlite::Connection::open(laptop.dir.join("priory.db")).unwrap();
    // Newest of all, were it kept: its workers are no list and its wake starts in years.
    let mut malformed = status("a", "2026-11-21T09:59:30Z", "2999-01-01T00:00:00Z");
    malformed["version"] = json!(2);
    malformed["workers"] = json!({ "oops": true });
    // As a build before status posts records them: ignored, in its inbox.
    for post in [
        status("a", "2026-11-21T09:59:00Z", "2026-11-21T08:00:00Z"),
        status("b", "2026-11-21T09:45:00Z", "2026-11-21T09:00:00Z"),
        malformed,
    ] {
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES (lower(hex(randomblob(16))), 'priory.abbot.status', 'abbot:lookout',
               ?1, ?2, '[]', 'ignored')",
            rusqlite::params![post["at"].as_str(), post.to_string()],
        )
        .unwrap();
    }

    let address = laptop.start_viewing(T0);

    let shown = panel(&address, |panel| !panel["from"].is_null());
    assert_eq!(
        [&shown["from"]["runner"], &shown["from"]["at"]],
        ["b", "2026-11-21T09:45:00Z"],
        "{shown}"
    );
    assert_eq!(shown["wakes"][0]["what"], "Woken on b");
    assert_eq!(shown["spend"]["today"], 0.5);
    let left: i64 = db
        .query_row(
            "SELECT count(*) FROM inbox WHERE type = 'priory.abbot.status'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}
