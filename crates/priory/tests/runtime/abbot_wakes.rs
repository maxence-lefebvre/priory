//! An abbot's wakes: each reads its journal's digest and the entries after it, a small model's
//! triage sorts it first, and an alert the journal already holds starts no second triage.

use super::*;

const WAKE: &str = r#"
start = "triage"

[[steps]]
id = "triage"
decides = "model"
agent = "triager"
prompt = "Sort the wake."
effect = "read"
next = { ignore = "done", note = "done", act = "act", ask = "decide" }

[[steps]]
id = "decide"
decides = "human"
effect = "none"
options = ["act", "ignore"]
next = { act = "act", ignore = "done" }

[[steps]]
id = "act"
decides = "model"
agent = "implementer"
prompt = "Act on the wake."
effect = "reversible"
next = { acted = "done", failed = "stop" }
"#;

const TRIAGER: &str = "+++\ndescription = \"Sorts Lookout's wakes.\"\nharness = \"claude-code\"\nmodel = \"haiku\"\n+++\nYou sort one wake.\n";

const LOOKOUT: &str = "name = \"Lookout\"\nagent = \"implementer\"\nlane = \"me/lookout\"\ntriggers = [\"agent-label\"]\nworkflows = [\"implement\"]\n";

/// The abbot Lookout, which owns the setup's trigger, with a triage step first in its workflow and
/// a second workflow, `other`, that it may not start workers with.
fn lookout(name: &str) -> Setup {
    let setup = Setup::with_workflow(name, WAKE);
    let files = [
        ("factory/agents/triager/agent.md", TRIAGER),
        ("factory/abbots/lookout.toml", LOOKOUT),
        ("factory/workflows/other.toml", WORKFLOW),
    ];
    for (path, content) in files {
        let file = setup.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    setup
}

/// The request of issue `issue` by Lookout's trigger, with the lane and label the trigger gives.
fn woken(issue: u64) -> Message {
    let mut request = requested(issue);
    request.data["lane"] = json!("me/lookout");
    request.data["labels"] = json!({ "abbot": "lookout" });
    request
}

fn sorted(outcome: &str) -> serde_json::Value {
    json!({ "name": "result", "arguments": { "outcome": outcome, "summary": format!("sorted {outcome}") } })
}

/// The entries of Lookout's journal that every runner applied, oldest first: kind, body and count.
fn entries(setup: &Setup) -> Vec<(String, serde_json::Value, i64)> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.prepare(
        "SELECT kind, body, 1 + coalesce((SELECT again FROM journal_counts WHERE entry = id), 0) FROM journal_entries
         WHERE trigger = 'abbot-lookout' AND seq IS NOT NULL ORDER BY seq",
    )
    .unwrap()
    .query_map([], |row| {
        let body: String = row.get(1)?;
        Ok((
            row.get(0)?,
            serde_json::from_str(&body).unwrap(),
            row.get(2)?,
        ))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// Waits until Lookout's journal holds `done`, with no write of this runner on its way.
#[track_caller]
fn settled(
    setup: &Setup,
    done: impl Fn(&[(String, serde_json::Value, i64)]) -> bool,
) -> Vec<(String, serde_json::Value, i64)> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
        let waiting: i64 = db
            .query_row(
                "SELECT (SELECT count(*) FROM journal_entries WHERE seq IS NULL)
                      + (SELECT count(*) FROM journal_pending)",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let found = entries(setup);
        if waiting == 0 && done(&found) {
            return found;
        }
        assert!(Instant::now() < deadline, "the journal holds {found:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The steps of every run, in order.
fn run_steps(setup: &Setup) -> Vec<String> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.prepare("SELECT step FROM runs ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Lookout's wake of issue 1, whose triage answers `outcome`, then the fake's `then` calls.
fn triaged(name: &str, outcome: &str, then: &[serde_json::Value]) -> Setup {
    let mut setup = lookout(name);
    let mut calls = vec![sorted(outcome)];
    calls.extend_from_slice(then);
    setup.calls(&calls);
    setup.publish(&woken(1));
    setup.start();
    setup
}

/// The one triage entry a wake of issue 1 leaves for `outcome`.
fn triage_entry(outcome: &str) -> (String, serde_json::Value, i64) {
    let body = json!({
        "outcome": outcome,
        "summary": format!("sorted {outcome}"),
        "alert": "github:owner/repo#1",
        "trigger": "agent-label",
    });
    ("triage".to_owned(), body, 1)
}

#[test]
fn an_ignored_wake_ends_after_one_journal_entry_and_never_runs_the_abbots_step() {
    let setup = triaged("abbot-ignore", "ignore", &[]);

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|task| task[4] == "done")
    });
    let journal = settled(&setup, |entries| !entries.is_empty());

    assert_eq!(journal, [triage_entry("ignore")]);
    assert_eq!(run_steps(&setup), ["triage"]);
}

#[test]
fn a_noted_wake_ends_after_one_journal_entry_and_never_runs_the_abbots_step() {
    let setup = triaged("abbot-note", "note", &[]);

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|task| task[4] == "done")
    });
    let journal = settled(&setup, |entries| !entries.is_empty());

    assert_eq!(journal, [triage_entry("note")]);
    assert_eq!(run_steps(&setup), ["triage"]);
}

#[test]
fn an_acted_wake_runs_the_abbots_own_step_after_its_triage_entry() {
    let note = json!({ "name": "note", "arguments": { "text": "Looked into it." } });
    let setup = triaged("abbot-act", "act", &[note, sorted("acted")]);

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|task| task[4] == "done")
    });
    let journal = settled(&setup, |entries| entries.len() == 2);

    assert_eq!(journal[0], triage_entry("act"));
    assert_eq!(journal[1], ("said".to_owned(), json!("Looked into it."), 1));
    assert_eq!(run_steps(&setup), ["triage", "act"]);
}

#[test]
fn a_wake_its_triage_is_unsure_of_asks_the_person() {
    let setup = triaged("abbot-ask", "ask", &[]);

    setup.until("tasks", |rows| {
        rows.first()
            .is_some_and(|task| task[4] == "asleep" && task.contains(&"decide".to_owned()))
    });
    let journal = settled(&setup, |entries| !entries.is_empty());

    assert_eq!(journal, [triage_entry("ask")]);
    assert_eq!(run_steps(&setup), ["triage"]);
}

#[test]
fn an_alert_already_in_the_journal_starts_no_second_triage() {
    let setup = triaged("abbot-repeat", "ignore", &[]);
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|task| task[4] == "done")
    });
    settled(&setup, |entries| !entries.is_empty());

    setup.publish(&woken(1));

    let journal = settled(&setup, |entries| {
        entries.first().is_some_and(|entry| entry.2 == 2)
    });
    assert_eq!(journal.len(), 1, "{journal:?}");
    assert_eq!(run_steps(&setup), ["triage"]);
}

#[test]
fn a_wake_reads_the_digest_and_only_the_entries_after_it() {
    let mut setup = lookout("abbot-digest");
    setup.calls(&[ask()]);
    setup.publish(&woken(1));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|run| run[7] == "asleep")
    });
    let session = setup.rows("runs")[0][4].clone();
    let writes = [
        json!({ "name": "journal_append", "arguments": { "kind": "seen", "body": "the old alert" } }),
        json!({ "name": "journal_put", "arguments": { "name": "digest", "body": "Open: the checkout alert." } }),
        json!({ "name": "journal_append", "arguments": { "kind": "seen", "body": "the new alert" } }),
    ];
    for write in writes {
        let reply = &setup.mcp(&session, &[mcp_call(write)])[0];
        assert!(reply["result"]["isError"] != true, "{reply}");
    }
    settled(&setup, |entries| entries.len() == 2);

    setup.calls(&[ask()]);
    setup.publish(&woken(2));
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");

    let typed = setup.typed();
    let first = &typed[0];
    assert!(first.contains("It has no digest yet."), "{first}");
    let wake = typed
        .iter()
        .find(|text| text.contains("Open: the checkout alert."))
        .unwrap();
    assert!(!wake.contains("the old alert"), "{wake}");
    let digest = wake.find("Open: the checkout alert.").unwrap();
    let after = wake.find("seen: the new alert").expect(wake);
    assert!(
        wake.find("Sort the wake.").unwrap() < digest && digest < after,
        "{wake}"
    );
}

#[test]
fn two_triggers_of_one_abbot_write_one_journal() {
    let mut setup = lookout("abbot-two-triggers");
    let nightly =
        "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"08:00\"\nworkflow = \"implement\"\n";
    fs::write(setup.dir.join("factory/triggers/nightly.toml"), nightly).unwrap();
    fs::write(
        setup.dir.join("factory/abbots/lookout.toml"),
        LOOKOUT.replace("[\"agent-label\"]", "[\"agent-label\", \"nightly\"]"),
    )
    .unwrap();
    setup.calls(&[sorted("note"), sorted("note")]);
    setup.publish(&woken(1));
    let mut other = woken(2);
    other.data["trigger"] = json!("nightly");
    setup.publish(&other);
    setup.start();

    let journal = settled(&setup, |entries| entries.len() == 2);

    let triggers: BTreeSet<&str> = journal
        .iter()
        .map(|(_, body, _)| body["trigger"].as_str().unwrap())
        .collect();
    assert_eq!(triggers, BTreeSet::from(["agent-label", "nightly"]));
}

#[test]
fn a_worker_a_wake_adds_carries_the_abbots_label_and_only_its_workflows() {
    let mut setup = lookout("abbot-worker");
    setup.calls(&[ask()]);
    setup.publish(&woken(1));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|run| run[7] == "asleep")
    });
    let session = setup.rows("runs")[0][4].clone();
    let add = |workflow: &str| {
        setup
            .command(env!("CARGO_BIN_EXE_priory"))
            .env("PRIORY_SESSION", &session)
            .args(["add", "--workflow", workflow, "--repo", "owner/repo"])
            .arg(setup.dir.join("factory"))
            .arg("Find out why checkout fails.")
            .output()
            .unwrap()
    };

    let refused = add("other");
    let added = add("implement");

    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains(
            "the abbot lookout starts workers only with its `workflows` (implement), not other"
        ),
        "{refused:?}"
    );
    assert!(added.status.success(), "{added:?}");
    let key = String::from_utf8_lossy(&added.stdout).trim().to_owned();
    setup.until("tasks", |rows| rows.iter().any(|row| row.contains(&key)));
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let abbot: Option<String> = db
        .query_row(
            "SELECT json_extract(labels, '$.abbot') FROM tasks WHERE key = ?1",
            [&key],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(abbot.as_deref(), Some("lookout"));
}

#[test]
fn the_daily_compaction_writes_the_digest_the_next_wake_reads() {
    let mut setup = lookout("abbot-compaction");
    let put = json!({ "name": "journal_put", "arguments": { "name": "digest", "body": "Open: the slow checkout." } });
    setup.calls(&[put, sorted("compacted")]);
    let key = "schedule:abbot-lookout-compact@2026-12-19T05:00:00Z";
    let mut compaction = woken(1);
    compaction.data["key"] = json!(key);
    compaction.data["trigger"] = json!("abbot-lookout-compact");
    compaction.data["workflow"] = json!("abbot-lookout-compact");
    compaction.subject = Some(key.to_owned());
    setup.publish(&compaction);
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|task| task[4] == "done")
    });
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let digest = || -> Option<String> {
        db.query_row(
            "SELECT body FROM journal_documents WHERE trigger = 'abbot-lookout' AND name = 'digest'",
            [],
            |row| row.get(0),
        )
        .ok()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while digest().is_none() {
        assert!(Instant::now() < deadline, "no digest was put");
        std::thread::sleep(Duration::from_millis(100));
    }

    setup.calls(&[ask()]);
    setup.publish(&woken(2));
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");

    let typed = setup.typed();
    assert!(typed[0].contains("Compact your journal."), "{}", typed[0]);
    let wake = typed
        .iter()
        .find(|text| text.contains("Sort the wake."))
        .unwrap();
    assert!(wake.contains("Open: the slow checkout."), "{wake}");
}
