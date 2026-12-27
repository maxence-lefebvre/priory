//! An abbot's wakes: each step reads its journal's digest and the entries after it, a small
//! model's triage sorts it first, and an alert whose worker is still on it starts no second triage.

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
pub(super) fn lookout(name: &str) -> Setup {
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
pub(super) fn woken(issue: u64) -> Message {
    let mut request = requested(issue);
    request.data["lane"] = json!("me/lookout");
    request.data["labels"] = json!({ "abbot": "lookout" });
    request
}

pub(super) fn sorted(outcome: &str) -> serde_json::Value {
    json!({ "name": "result", "arguments": { "outcome": outcome, "summary": format!("sorted {outcome}") } })
}

/// The entries of Lookout's journal that every runner applied, oldest first: kind, body and count.
/// A body leaves out `wake`, the id of the task that wrote it, which `wakes_of` reads.
pub(super) fn entries(setup: &Setup) -> Vec<(String, serde_json::Value, i64)> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.prepare(
        "SELECT kind, body, 1 + coalesce((SELECT again FROM journal_counts WHERE entry = id), 0) FROM journal_entries
         WHERE trigger = 'abbot-lookout' AND seq IS NOT NULL ORDER BY seq",
    )
    .unwrap()
    .query_map([], |row| {
        let body: String = row.get(1)?;
        let mut body: serde_json::Value = serde_json::from_str(&body).unwrap();
        if let Some(body) = body.as_object_mut() {
            body.remove("wake");
        }
        Ok((row.get(0)?, body, row.get(2)?))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// Waits until Lookout's journal holds `done`, with no write of this runner on its way.
#[track_caller]
pub(super) fn settled(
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
pub(super) fn run_steps(setup: &Setup) -> Vec<String> {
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
    let mut setup = lookout("abbot-act");
    setup.calls(&[sorted("act"), note, sorted("acted")]);
    let source = labeled(1);
    let mut wake = woken(1);
    wake.data["source"] = json!(source.id.to_string());
    setup.publish(&source);
    setup.publish(&wake);
    setup.start();

    setup.until("tasks", |rows| {
        rows.first().is_some_and(|task| task[4] == "done")
    });
    let journal = settled(&setup, |entries| entries.len() == 2);

    assert_eq!(journal[0], triage_entry("act"));
    assert_eq!(journal[1], ("said".to_owned(), json!("Looked into it."), 1));
    assert_eq!(run_steps(&setup), ["triage", "act"]);
    let typed = setup.typed();
    let act = typed
        .iter()
        .find(|text| text.contains("Act on the wake."))
        .unwrap();
    let order = [
        "Act on the wake.",
        "Your journal, abbot-lookout:",
        "It has no digest yet.",
        "triage: {",
        "The event that woke you:",
    ]
    .map(|part| {
        act.find(part)
            .unwrap_or_else(|| panic!("no {part:?} in {act}"))
    });
    assert!(order.is_sorted(), "{act}");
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

/// Lookout's wake of issue 1, acted on by a worker its act step adds from its pane, which is still
/// asleep on an ask once the act step ends `acted`. `abbot` is the abbot's file.
fn acted_with_a_worker(name: &str, abbot: &str) -> Setup {
    let mut setup = lookout(name);
    fs::write(setup.dir.join("factory/abbots/lookout.toml"), abbot).unwrap();
    setup.calls(&[sorted("act"), ask(), ask(), sorted("acted")]);
    setup.publish(&woken(1));
    setup.start();
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    let session = setup.rows("runs")[1][4].clone();
    let mut add = setup.command(env!("CARGO_BIN_EXE_priory"));
    add.args(["add", "--workflow", "implement", "--repo", "owner/repo"])
        .arg(setup.dir.join("factory"))
        .arg("Find out why checkout fails.");
    let added = setup.in_pane(&session, &add).output();
    assert!(added.status.success(), "{added:?}");
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");
    // Ask 1 is the act step's, and ask 2 the worker's.
    let answered = setup.priory(&["answer", "--run", "1", "sqlite", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|task| task[4] == "done")
    });
    settled(&setup, |entries| !entries.is_empty());
    setup.calls(&[sorted("note")]);
    setup
}

#[test]
fn an_alert_whose_worker_is_still_on_it_starts_no_second_triage() {
    let setup = acted_with_a_worker("abbot-repeat-open", LOOKOUT);

    setup.publish(&woken(1));

    let journal = settled(&setup, |entries| {
        entries.first().is_some_and(|entry| entry.2 == 2)
    });
    assert_eq!(journal[0].0, "triage", "{journal:?}");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let (state, runs): (String, i64) = db
        .query_row(
            "SELECT state, (SELECT count(*) FROM runs WHERE task = tasks.id) FROM tasks
             WHERE key = 'github:owner/repo#1' ORDER BY id DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((state.as_str(), runs), ("done", 0));
}

#[test]
fn three_repeats_of_an_alert_whose_worker_is_still_on_it_start_no_second_triage() {
    let setup = acted_with_a_worker("abbot-repeat-thrice", LOOKOUT);

    for count in 2..=4 {
        setup.publish(&woken(1));
        settled(&setup, |entries| {
            entries.first().is_some_and(|entry| entry.2 == count)
        });
    }

    let journal = entries(&setup);
    let triages = journal.iter().filter(|entry| entry.0 == "triage").count();
    assert_eq!((triages, journal[0].2), (1, 4), "{journal:?}");
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let wakes: Vec<(String, i64)> = db
        .prepare(
            "SELECT state, (SELECT count(*) FROM runs WHERE task = tasks.id) FROM tasks
             WHERE key = 'github:owner/repo#1' ORDER BY id",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(wakes.len(), 4, "{wakes:?}");
    assert!(
        wakes[1..]
            .iter()
            .all(|wake| *wake == ("done".to_owned(), 0)),
        "{wakes:?}"
    );
    let wrote: i64 = db
        .query_row(
            "SELECT json_extract(body, '$.wake') FROM journal_entries WHERE kind = 'triage'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let first: i64 = db
        .query_row(
            "SELECT min(id) FROM tasks WHERE key = 'github:owner/repo#1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(wrote, first);
}

#[test]
fn an_open_alert_older_than_dedupe_for_starts_a_second_triage() {
    let lookout = format!("{LOOKOUT}dedupe_for = \"1s\"\n");
    let setup = acted_with_a_worker("abbot-repeat-expired", &lookout);
    std::thread::sleep(Duration::from_millis(1500));

    setup.publish(&woken(1));

    let journal = settled(&setup, |entries| entries.len() == 2);
    assert_eq!(journal[1], triage_entry("note"));
}

#[test]
fn an_alert_whose_wake_ignored_it_ended_or_failed_starts_a_second_triage() {
    let cases: [(&str, &str, &[serde_json::Value]); 3] = [
        ("abbot-repeat-ignored", "ignore", &[]),
        ("abbot-repeat-acted", "act", &[sorted("acted")]),
        ("abbot-repeat-failed", "act", &[sorted("failed")]),
    ];
    for (name, outcome, then) in cases {
        let setup = triaged(name, outcome, then);
        setup.until("tasks", |rows| {
            rows.first()
                .is_some_and(|task| task[4] == "done" || task[4] == "dropped")
        });
        settled(&setup, |entries| !entries.is_empty());
        setup.calls(&[sorted("note")]);

        setup.publish(&woken(1));

        let journal = settled(&setup, |entries| {
            entries.iter().any(|entry| *entry == triage_entry("note"))
        });
        assert!(
            journal.iter().all(|entry| entry.2 == 1),
            "{name}: {journal:?}"
        );
    }
}

#[test]
fn a_wake_reads_the_digest_and_only_the_entries_its_writer_had_not_read() {
    let mut setup = lookout("abbot-digest");
    setup.calls(&[ask()]);
    setup.publish(&woken(1));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|run| run[7] == "asleep")
    });
    let write = |session: &str, write: serde_json::Value| {
        let reply = &setup.mcp(session, &[mcp_call(write)])[0];
        assert!(reply["result"]["isError"] != true, "{reply}");
    };
    let append = |kind: &str, body: &str| json!({ "name": "journal_append", "arguments": { "kind": kind, "body": body } });
    let first = setup.rows("runs")[0][4].clone();
    write(&first, append("seen", "the old alert"));
    settled(&setup, |entries| entries.len() == 1);
    // The second wake's prompt reads the old alert, so the digest it writes covers it.
    setup.calls(&[ask()]);
    setup.publish(&woken(2));
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    let second = setup.rows("runs")[1][4].clone();
    write(&first, append("seen", "the late alert"));
    let digest = json!({ "name": "journal_put", "arguments": { "name": "digest", "body": "Open: the checkout alert." } });
    write(&second, digest);
    settled(&setup, |entries| entries.len() == 2);

    setup.calls(&[ask()]);
    setup.publish(&woken(3));
    setup.until("runs", |rows| rows.len() == 3 && rows[2][7] == "asleep");

    let typed = setup.typed();
    assert!(typed[0].contains("It has no digest yet."), "{}", typed[0]);
    let wake = typed
        .iter()
        .find(|text| text.contains("Open: the checkout alert."))
        .unwrap();
    assert!(!wake.contains("the old alert"), "{wake}");
    let digest = wake.find("Open: the checkout alert.").unwrap();
    let after = wake.find("seen: the late alert").expect(wake);
    assert!(
        wake.find("Sort the wake.").unwrap() < digest && digest < after,
        "{wake}"
    );
}

#[test]
fn a_wake_of_a_project_reads_only_that_projects_journal() {
    let mut setup = lookout("abbot-project-journal");
    let projects = "\n[projects.admin]\nname = \"Admin\"\nsource = { label = \"team=admin\" }\ngoal = \"Ship it.\"\n\n[projects.billing]\nname = \"Billing\"\nsource = { label = \"team=billing\" }\ngoal = \"Bill it.\"\n";
    fs::write(
        setup.dir.join("factory/abbots/lookout.toml"),
        format!("{LOOKOUT}{projects}"),
    )
    .unwrap();
    let of = |issue: u64, project: Option<&str>| {
        let mut request = woken(issue);
        if let Some(project) = project {
            request.data["labels"]["project"] = json!(project);
        }
        request
    };
    let wakes = [(1, Some("admin")), (2, None), (3, Some("billing"))];
    setup.calls(&[ask(), ask(), ask()]);
    for (issue, project) in wakes {
        setup.publish(&of(issue, project));
    }
    setup.start();
    setup.until("runs", |rows| {
        rows.len() == 3 && rows.iter().all(|run| run[7] == "asleep")
    });
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let sessions: Vec<(String, Option<String>)> = db
        .prepare("SELECT runs.session, json_extract(tasks.labels, '$.project') FROM runs JOIN tasks ON tasks.id = runs.task")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for (session, project) in &sessions {
        let body = format!("seen for {}", project.as_deref().unwrap_or("the abbot"));
        let append =
            json!({ "name": "journal_append", "arguments": { "kind": "seen", "body": body } });
        let reply = &setup.mcp(session, &[mcp_call(append)])[0];
        assert!(reply["result"]["isError"] != true, "{reply}");
    }
    let journals = || -> BTreeSet<(String, String)> {
        db.prepare(
            "SELECT trigger, body FROM journal_entries WHERE kind = 'seen' AND seq IS NOT NULL",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while journals().len() < 3 {
        assert!(Instant::now() < deadline, "{:?}", journals());
        std::thread::sleep(Duration::from_millis(100));
    }

    setup.calls(&[ask()]);
    setup.publish(&of(4, Some("admin")));
    setup.until("runs", |rows| rows.len() == 4 && rows[3][7] == "asleep");

    assert_eq!(
        journals(),
        BTreeSet::from([
            (
                "abbot-lookout".to_owned(),
                "\"seen for the abbot\"".to_owned()
            ),
            (
                "abbot-lookout.admin".to_owned(),
                "\"seen for admin\"".to_owned()
            ),
            (
                "abbot-lookout.billing".to_owned(),
                "\"seen for billing\"".to_owned()
            ),
        ])
    );
    let typed = setup.typed();
    let wake = typed.last().unwrap();
    assert!(
        wake.contains("Your journal, abbot-lookout.admin:"),
        "{wake}"
    );
    assert!(wake.contains("seen for admin"), "{wake}");
    assert!(!wake.contains("seen for the abbot"), "{wake}");
    assert!(!wake.contains("seen for billing"), "{wake}");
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
    // `env -u` drops the pane's variable, as an agent can, so only the process tree tells the run.
    let add = |workflow: &str| {
        let mut add = setup.command("env");
        add.args(["-u", "PRIORY_SESSION", env!("CARGO_BIN_EXE_priory")])
            .args(["add", "--workflow", workflow, "--repo", "owner/repo"])
            .arg(setup.dir.join("factory"))
            .arg(format!("Find out why checkout fails, with {workflow}."));
        setup.in_pane(&session, &add).output()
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

/// Gives `triggers/cli.toml` a `pre` script that reads its input, then runs `body`, for at most
/// `timeout`. It reaches the test's daemon.
fn with_pre(setup: &Setup, body: &str, timeout: &str) {
    let env = [
        "PRIORY_HOME",
        "XDG_RUNTIME_DIR",
        "PRIORY_DB",
        "PRIORY_PROC",
        "PRIORY_CGROUP",
        "HERDR_BUS_DB",
    ];
    let cli = format!(
        "source = \"cli\"\nrepo = \"owner/repo\"\nworkflow = \"implement\"\n\n[pre]\nargv = [\"scripts/pre\"]\ntimeout = \"{timeout}\"\nenv = {env:?}\n"
    );
    fs::write(setup.dir.join("factory/triggers/cli.toml"), cli).unwrap();
    let pre = setup.dir.join("factory/scripts/pre");
    fs::create_dir_all(pre.parent().unwrap()).unwrap();
    fs::write(&pre, format!("#!/bin/sh\ncat >/dev/null\n{body}")).unwrap();
    fs::set_permissions(&pre, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Starts the daemon and returns the session of Lookout's act run, asleep on its ask.
pub(super) fn acting(setup: &mut Setup) -> String {
    setup.calls(&[sorted("act"), ask(), ask()]);
    setup.publish(&woken(1));
    setup.start();
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    setup.rows("runs")[1][4].clone()
}

/// `priory add` of a worker that does `text`, as the run's agent types it.
fn adding(setup: &Setup, text: &str) -> Command {
    let mut add = setup.command(env!("CARGO_BIN_EXE_priory"));
    add.args(["add", "--workflow", "implement", "--repo", "owner/repo"])
        .arg(setup.dir.join("factory"))
        .arg(text);
    add
}

#[test]
fn a_runs_add_whose_pre_script_is_slow_and_calls_the_daemon_holds_up_no_tick() {
    let mut setup = lookout("abbot-slow-pre");
    // A loop that ran the script would answer its `todo add` only once the timeout killed it.
    let called = setup.dir.join("pre-called");
    let body = format!(
        "'{}' todo add 'asked from pre' >'{}' 2>&1 || exit 1\nsleep 4\n",
        env!("CARGO_BIN_EXE_priory"),
        called.display(),
    );
    with_pre(&setup, &body, "10s");
    let session = acting(&mut setup);
    let add = adding(&setup, "Find out why checkout fails.");

    let started = Instant::now();
    let pane = setup.in_pane(&session, &add);
    let adding = std::thread::spawn(move || pane.output());
    std::thread::sleep(Duration::from_secs(1));
    let asked = Instant::now();
    let todo = setup.priory(&["todo", "add", "asked from the test"]);
    let answered = asked.elapsed();
    let added = adding.join().unwrap();
    let took = started.elapsed();

    assert!(todo.status.success(), "{todo:?}");
    assert!(answered < Duration::from_secs(2), "{answered:?}");
    let said = fs::read_to_string(&called).unwrap_or_default();
    assert!(
        added.status.success(),
        "{added:?}, and the script's call said {said:?}"
    );
    assert!(
        !String::from_utf8_lossy(&added.stderr).contains("warning"),
        "{added:?}"
    );
    assert!(took < Duration::from_secs(9), "{took:?}");
    let listed = setup.priory(&["todo", "list"]);
    assert!(
        String::from_utf8_lossy(&listed.stdout).contains("asked from pre"),
        "{listed:?}"
    );
}

/// The key a successful `priory add` printed, once a task holds it.
fn worker_key(setup: &Setup, added: &Exit) -> String {
    assert!(added.status.success(), "{added:?}");
    let key = String::from_utf8_lossy(&added.stdout).trim().to_owned();
    setup.until("tasks", |rows| rows.iter().any(|row| row.contains(&key)));
    key
}

#[test]
fn a_runs_add_whose_pre_script_outlasts_the_clients_wait_gets_its_real_reply() {
    let mut setup = lookout("abbot-pre-outlasts");
    // Past the client's 10 s wait, so its call id comes back while the script still runs.
    with_pre(&setup, "sleep 13\n", "20s");
    let session = acting(&mut setup);

    let add = adding(&setup, "Find out why checkout fails.");
    let added = setup.in_pane(&session, &add).output();

    worker_key(&setup, &added);
    assert_eq!(setup.rows("tasks").len(), 2, "{:?}", setup.rows("tasks"));
}

#[test]
fn a_burst_of_50_adds_runs_at_most_4_pre_scripts_and_answers_every_add() {
    let mut setup = lookout("abbot-add-burst");
    let log = setup.dir.join("pre.log");
    let body = format!(
        "echo start >>'{0}'\nsleep 0.5\necho end >>'{0}'\n",
        log.display()
    );
    with_pre(&setup, &body, "10s");
    // The queue takes in 4 adds a daemon pass. A pass that started a run for each new worker
    // took 10 s on a loaded runner, so the last adds outlasted the client's 30 s of retries.
    let lanes = "[lane.\"me/burst\"]\nmax_running = 1\n";
    fs::write(setup.dir.join("factory/lanes.toml"), lanes).unwrap();
    let session = acting(&mut setup);
    let out = setup.dir.join("burst");
    fs::create_dir_all(&out).unwrap();
    let mut burst = setup.command("sh");
    burst
        .arg("-c")
        .arg(
            r#"for i in $(seq 50); do
  ( "$0" add --workflow implement --repo owner/repo --lane me/burst "$1" "Burst add $i." >"$2/out.$i" 2>&1
    echo $? >"$2/code.$i" ) &
done
wait"#,
        )
        .arg(env!("CARGO_BIN_EXE_priory"))
        .arg(setup.dir.join("factory"))
        .arg(&out);

    let pane = setup.in_pane(&session, &burst);
    let bursting = std::thread::spawn(move || pane.output());
    let mut slowest = Duration::ZERO;
    while !bursting.is_finished() {
        let asked = Instant::now();
        let todo = setup.priory(&["todo", "add", "asked during the burst"]);
        assert!(todo.status.success(), "{todo:?}");
        slowest = slowest.max(asked.elapsed());
        std::thread::sleep(Duration::from_millis(200));
    }
    bursting.join().unwrap();

    let failed: Vec<String> = (1..=50)
        .filter(|i| {
            fs::read_to_string(out.join(format!("code.{i}")))
                .unwrap()
                .trim()
                != "0"
        })
        .map(|i| fs::read_to_string(out.join(format!("out.{i}"))).unwrap())
        .collect();
    assert!(failed.is_empty(), "{failed:?}");
    let mut running = 0;
    let mut most = 0;
    for line in fs::read_to_string(&log).unwrap().lines() {
        running += if line == "start" { 1 } else { -1 };
        most = most.max(running);
    }
    assert!(most <= 4, "{most} pre scripts ran at once");
    assert!(slowest < Duration::from_secs(6), "{slowest:?}");
    setup.until("tasks", |rows| rows.len() == 51);
}

#[test]
fn a_burst_of_50_adds_that_start_runs_answers_every_add_at_the_speed_of_its_scripts() {
    let mut setup = lookout("abbot-add-burst-runs");
    with_pre(&setup, "sleep 0.5\n", "10s");
    let session = acting(&mut setup);
    let out = setup.dir.join("burst");
    fs::create_dir_all(&out).unwrap();
    let mut burst = setup.command("sh");
    burst
        .arg("-c")
        .arg(
            r#"date +%s.%N >"$2/at.0"
for i in $(seq 50); do
  ( "$0" add --workflow implement --repo owner/repo "$1" "Burst add $i." >"$2/out.$i" 2>&1
    echo $? >"$2/code.$i"; date +%s.%N >"$2/at.$i" ) &
done
wait"#,
        )
        .arg(env!("CARGO_BIN_EXE_priory"))
        .arg(setup.dir.join("factory"))
        .arg(&out);

    let added = setup.in_pane(&session, &burst).output();

    assert!(added.status.success(), "{added:?}");
    let read = |name: String| fs::read_to_string(out.join(name)).unwrap();
    let failed: Vec<String> = (1..=50)
        .filter(|i| read(format!("code.{i}")).trim() != "0")
        .map(|i| read(format!("out.{i}")))
        .collect();
    assert!(failed.is_empty(), "{failed:?}");
    let at = |i: usize| read(format!("at.{i}")).trim().parse::<f64>().unwrap();
    let mut replies: Vec<f64> = (1..=50).map(|i| at(i) - at(0)).collect();
    replies.sort_by(f64::total_cmp);
    // The 50 scripts take 6.3 s, 4 at a time. A queue that moved once a daemon pass took 27 to 31 s.
    assert!(replies[49] < 15.0, "replies after {replies:.1?} s");
    setup.until("tasks", |rows| rows.len() == 51);
}

#[test]
fn a_stop_during_a_slow_pre_script_ends_within_its_window_and_the_retry_adds_once() {
    let mut setup = lookout("abbot-pre-stop");
    // The first run outlasts the stop; the retry's run on the next daemon passes at once.
    let first = setup.dir.join("pre-first");
    let body = format!(
        "if [ ! -e '{0}' ]; then echo $$ >'{0}'; exec sleep 60; fi\n",
        first.display()
    );
    with_pre(&setup, &body, "60s");
    let session = acting(&mut setup);
    let add = adding(&setup, "Find out why checkout fails.");
    let pane = setup.in_pane(&session, &add);
    let deadline = Instant::now() + Duration::from_secs(30);
    let pid = loop {
        let pid = fs::read_to_string(&first).unwrap_or_default();
        if pid.ends_with('\n') {
            break pid.trim().to_owned();
        }
        assert!(Instant::now() < deadline, "the pre script never started");
        std::thread::sleep(Duration::from_millis(50));
    };

    let mut daemon = setup.daemon.take().unwrap();
    let stopping = Instant::now();
    send_signal(daemon.id(), "TERM");
    daemon.wait().unwrap();
    let stopped = stopping.elapsed();
    let script_alive = alive(&pid);
    setup.start();
    let added = pane.output();

    assert!(stopped < Duration::from_secs(20), "{stopped:?}");
    assert!(!script_alive, "the pre script {pid} outlived the stop");
    let key = worker_key(&setup, &added);
    let tasks = setup.rows("tasks");
    assert_eq!(tasks.len(), 2, "{tasks:?}");
    assert_eq!(tasks.iter().filter(|row| row.contains(&key)).count(), 1);
}

#[test]
fn an_add_that_claims_a_runs_session_outside_its_pane_is_refused() {
    let mut setup = lookout("abbot-worker-claim");
    setup.calls(&[ask()]);
    setup.publish(&woken(1));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|run| run[7] == "asleep")
    });
    let session = setup.rows("runs")[0][4].clone();

    let claimed = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_SESSION", &session)
        .args(["add", "--workflow", "other", "--repo", "owner/repo"])
        .arg(setup.dir.join("factory"))
        .arg("Find out why checkout fails.")
        .output()
        .unwrap();

    assert!(!claimed.status.success(), "{claimed:?}");
    assert!(
        String::from_utf8_lossy(&claimed.stderr).contains("add refused"),
        "{claimed:?}"
    );
    assert_eq!(setup.rows("tasks").len(), 1);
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
