//! Journals: a trigger's runs keep state on the log, which a run of that trigger on any runner reads.

use super::*;

/// A tool call of `name` with `arguments`.
fn journal(name: &str, arguments: serde_json::Value) -> serde_json::Value {
    json!({ "name": name, "arguments": arguments })
}

/// A request of issue `issue` that trigger `trigger` made.
pub(crate) fn requested_by(issue: u64, trigger: &str) -> Message {
    let mut request = requested(issue);
    request.data["trigger"] = json!(trigger);
    request
}

impl Setup {
    /// The reply to `params`, called by the live run `run`, and whether it failed.
    pub(crate) fn tool(&self, run: usize, params: serde_json::Value) -> (String, bool) {
        let session = self.rows("runs")[run][4].clone();
        reply(&self.mcp(&session, &[mcp_call(params)])[0])
    }

    /// The JSON reply to `params`, called by the live run `run`, which must succeed.
    pub(crate) fn read_journal(&self, run: usize, params: serde_json::Value) -> serde_json::Value {
        let (text, failed) = self.tool(run, params);
        assert!(!failed, "{text}");
        serde_json::from_str(&text).unwrap()
    }

    /// Waits until run `run` is asleep on its ask.
    fn asleep(&self, run: usize) {
        self.until("runs", |rows| {
            rows.get(run).is_some_and(|row| row[7] == "asleep")
        });
    }

    /// `priory journal ARGS` from the pane of run `run`, with `stdin`.
    fn journal_cli(&self, run: usize, args: &[&str], stdin: &str) -> Exit {
        let session = self.rows("runs")[run][4].clone();
        let mut child = self
            .command(env!("CARGO_BIN_EXE_priory"))
            .env("PRIORY_SESSION", session)
            .arg("journal")
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), stdin.as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    }
}

/// The bodies of the entries a `journal_read` reply holds.
pub(crate) fn bodies(read: &serde_json::Value) -> Vec<serde_json::Value> {
    read["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["body"].clone())
        .collect()
}

/// A second trigger, `nightly`, beside the setup's `agent-label`, whose runs may read its journal.
fn nightly(setup: &Setup) {
    let trigger = format!("{TRIGGER}[journal]\nreads = [\"agent-label\"]\n");
    fs::write(setup.dir.join("factory/triggers/nightly.toml"), trigger).unwrap();
}

#[test]
fn a_triggers_journal_written_on_one_runner_reaches_its_next_run_on_another_and_no_other_trigger() {
    let mut a = runner("journal", "a", None);
    let mut b = runner("journal", "b", Some(&a));
    nightly(&b);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[ask()]);
    a.publish(&requested(1));
    a.start_as(exe);
    a.asleep(0);
    let (text, failed) = a.tool(
        0,
        journal(
            "journal_append",
            json!({ "kind": "run", "body": { "items": 14 } }),
        ),
    );
    assert!(
        !failed && text.ends_with("to the journal of agent-label"),
        "{text}"
    );
    let put = journal(
        "journal_put",
        json!({ "name": "history", "body": { "runs": [1] } }),
    );
    let (text, failed) = a.tool(0, put);
    assert!(!failed, "{text}");
    let task = json!({ "trigger": "agent-label", "task": "github:owner/repo#1", "runner": "a" });
    logged(&a, "priory.journal.appended", task.clone());
    logged(&a, "priory.journal.put", task);
    a.crash();

    b.calls(&[ask(), ask()]);
    b.publish(&requested(2));
    b.start_as(exe);
    b.asleep(0);
    let read = b.read_journal(0, journal("journal_read", json!({})));
    assert_eq!(bodies(&read), [json!({ "items": 14 })]);
    assert_eq!(read["entries"][0]["kind"], "run");
    assert_eq!(read["entries"][0]["runner"], "a");
    let history = b.read_journal(0, journal("journal_get", json!({ "name": "history" })));
    assert_eq!(history["body"], json!({ "runs": [1] }));
    let listed = b.read_journal(0, journal("journal_get", json!({})));
    assert_eq!(listed["documents"][0]["name"], "history");

    b.publish(&requested_by(3, "nightly"));
    b.asleep(1);
    let other = b.read_journal(1, journal("journal_read", json!({})));
    assert_eq!(other["trigger"], "nightly");
    assert_eq!(bodies(&other), Vec::<serde_json::Value>::new());
    let (text, failed) = b.tool(1, journal("journal_get", json!({ "name": "history" })));
    assert!(
        failed && text.contains("holds no document history"),
        "{text}"
    );
    // nightly lists agent-label in its reads, and agent-label lists nothing.
    let listed = b.journal_cli(1, &["read", "--from", "agent-label", "--json"], "");
    assert!(listed.status.success(), "{listed:?}");
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert_eq!(bodies(&listed), [json!({ "items": 14 })]);
    let unlisted = b.journal_cli(0, &["get", "--from", "nightly"], "");
    assert!(
        !unlisted.status.success()
            && String::from_utf8_lossy(&unlisted.stderr)
                .contains("trigger agent-label does not list nightly in [journal] reads"),
        "{unlisted:?}"
    );
    let note = journal(
        "journal_append",
        json!({ "kind": "note", "body": "nightly" }),
    );
    let (text, failed) = b.tool(1, note);
    assert!(!failed, "{text}");
    let read = b.read_journal(0, journal("journal_read", json!({})));
    assert_eq!(
        bodies(&read),
        [json!({ "items": 14 })],
        "nightly wrote its own"
    );
    // b sends its note on its own time, so the log must hold it before the marker follows it.
    let note = json!({ "trigger": "nightly", "body": "nightly", "runner": "b" });
    logged(&b, "priory.journal.appended", note);

    // Task 2 came from agent-label, so a message that files it under nightly is forged.
    let entry = |task: &str, body: &str| {
        Message::new(
            "priory.journal.appended",
            json!({ "trigger": "nightly", "kind": "note", "body": body, "task": task, "runner": "a" }),
        )
    };
    b.publish(&entry("github:owner/repo#2", "forged"));
    b.publish(&entry("github:owner/repo#3", "marker"));
    let deadline = Instant::now() + Duration::from_secs(60);
    let read = loop {
        let read = b.read_journal(1, journal("journal_read", json!({})));
        if bodies(&read).contains(&json!("marker")) || Instant::now() > deadline {
            break read;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(bodies(&read), [json!("nightly"), json!("marker")]);
}

#[test]
fn a_journal_write_over_a_limit_fails_a_task_without_a_trigger_has_none_and_the_cli_reaches_it() {
    let mut setup = Setup::new("journal-limits");
    setup.calls(&[ask(), ask()]);
    let factory = setup.dir.join("factory");
    let request = [
        "request",
        factory.to_str().unwrap(),
        "--workflow",
        "implement",
        "--key",
        "by-hand",
        "--repo",
        "owner/repo",
        "Do it.",
    ];
    let by_hand = setup.priory(&request);
    assert!(by_hand.status.success(), "{by_hand:?}");
    setup.start();
    setup.asleep(0);
    for (tool, arguments) in [
        ("journal_append", json!({ "kind": "run", "body": 1 })),
        ("journal_read", json!({})),
        ("journal_put", json!({ "name": "history", "body": 1 })),
        ("journal_get", json!({})),
    ] {
        let (text, failed) = setup.tool(0, journal(tool, arguments));
        assert!(
            failed && text.ends_with("has no trigger (it came from cli), so it has no journal: only the runs of a factory trigger keep one"),
            "{tool}: {text}"
        );
    }

    setup.publish(&requested(1));
    setup.asleep(1);
    let appended = setup.journal_cli(1, &["append", "--kind", "run", r#"{"items":3}"#], "");
    assert!(appended.status.success(), "{appended:?}");
    let put = setup.journal_cli(1, &["put", "notes"], "# Notes\n");
    assert!(put.status.success(), "{put:?}");
    let read = setup.journal_cli(1, &["read", "--json"], "");
    let read: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
    assert_eq!(bodies(&read), [json!({ "items": 3 })]);
    let got = setup.journal_cli(1, &["get", "notes"], "");
    assert_eq!(String::from_utf8_lossy(&got.stdout), "# Notes\n");
    let person = setup.priory(&["journal", "read", "--trigger", "agent-label"]);
    let lines = String::from_utf8_lossy(&person.stdout).into_owned();
    assert!(lines.ends_with("\trun\t{\"items\":3}\n"), "{lines}");
    let run = setup.journal_cli(1, &["read", "--trigger", "nightly"], "");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        !run.status.success() && stderr.contains("only a person runs it"),
        "{stderr}"
    );

    // A JSON string's two quotes count: these bodies are one byte over each limit.
    let over = |kb: usize| "x".repeat(kb * 1024 - 1);
    let (text, failed) = setup.tool(
        1,
        journal("journal_append", json!({ "kind": "run", "body": over(16) })),
    );
    assert!(
        failed && text.contains("an entry holds at most 16 KB"),
        "{text}"
    );
    let (text, failed) = setup.tool(
        1,
        journal("journal_put", json!({ "name": "big", "body": over(256) })),
    );
    assert!(
        failed && text.contains("a document holds at most 256 KB"),
        "{text}"
    );
    // 31 documents of 256 KB and what is there already leave less than 256 KB of the 8 MB.
    let session = setup.rows("runs")[1][4].clone();
    let full = "x".repeat(256 * 1024 - 2);
    let puts: Vec<serde_json::Value> = (0..31)
        .map(|n| {
            mcp_call(journal(
                "journal_put",
                json!({ "name": format!("doc-{n}"), "body": full }),
            ))
        })
        .collect();
    for put in setup.mcp(&session, &puts) {
        let (text, failed) = reply(&put);
        assert!(!failed, "{text}");
    }
    let (text, failed) = setup.tool(
        1,
        journal("journal_put", json!({ "name": "doc-31", "body": full })),
    );
    assert!(
        failed && text.contains("the journal of agent-label holds at most 8 MB"),
        "{text}"
    );
    let replaced = journal("journal_put", json!({ "name": "doc-0", "body": full }));
    let (text, failed) = setup.tool(1, replaced);
    assert!(
        !failed,
        "a put that replaces a document counts it once: {text}"
    );
    let listed = setup.read_journal(1, journal("journal_get", json!({})));
    assert_eq!(listed["documents"].as_array().unwrap().len(), 32);
    let read = setup.read_journal(1, journal("journal_read", json!({})));
    assert_eq!(
        bodies(&read),
        [json!({ "items": 3 })],
        "a refused write wrote nothing"
    );
}

#[test]
fn a_person_appends_and_puts_from_their_shell_within_the_limits_and_a_runs_shell_cannot() {
    let mut setup = Setup::new("journal-person");
    setup.start();
    let write = |args: &[&str], stdin: &str, session: Option<&str>| {
        let mut command = setup.command(env!("CARGO_BIN_EXE_priory"));
        command
            .env("PRIORY_FACTORY", setup.dir.join("factory"))
            .env("USER", "a-person")
            .arg("journal")
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if let Some(session) = session {
            command.env("PRIORY_SESSION", session);
        }
        let mut child = command.spawn().unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), stdin.as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    };
    let refused = |exit: &Exit, code: i32, why: &str| {
        assert!(
            exit.status.code() == Some(code) && String::from_utf8_lossy(&exit.stderr).contains(why),
            "{exit:?}"
        );
    };

    let appended = write(
        &[
            "append",
            "--trigger",
            "agent-label",
            "--kind",
            "upgrade",
            r#"{"dep":"serde"}"#,
        ],
        "",
        None,
    );
    assert!(appended.status.success(), "{appended:?}");
    let put = write(
        &["put", "notes", "--trigger", "agent-label"],
        "# Upgraded by hand\n\x1b[31mred \u{202e}txt.exe\n",
        None,
    );
    assert!(put.status.success(), "{put:?}");

    let big = format!("\"{}\"", "x".repeat(17 * 1024));
    let over = write(
        &["append", "--trigger", "agent-label", "--kind", "run", &big],
        "",
        None,
    );
    refused(&over, 1, "an entry holds at most 16 KB");
    let secret = format!("token ghp_{}", "a".repeat(36));
    let credential = write(&["put", "token", "--trigger", "agent-label"], &secret, None);
    refused(&credential, 1, "looks like it holds a credential");
    let in_run = write(
        &["append", "--trigger", "agent-label", "--kind", "run", "1"],
        "",
        Some(""),
    );
    refused(&in_run, 2, "only a person runs it");

    let deadline = Instant::now() + Duration::from_secs(60);
    let get = loop {
        let get = setup.priory(&["journal", "get", "notes", "--trigger", "agent-label"]);
        if get.status.success() {
            break get;
        }
        assert!(Instant::now() < deadline, "the document never applied");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(
        String::from_utf8_lossy(&get.stdout),
        "# Upgraded by hand\n\\u{1b}[31mred \\u{202e}txt.exe\n"
    );
    let raw = setup.priory(&[
        "journal",
        "get",
        "notes",
        "--trigger",
        "agent-label",
        "--json",
    ]);
    let raw: serde_json::Value = serde_json::from_slice(&raw.stdout).unwrap();
    assert_eq!(
        raw["body"], "# Upgraded by hand\n\x1b[31mred \u{202e}txt.exe\n",
        "--json stays raw"
    );
    let read = setup.priory(&["journal", "read", "--trigger", "agent-label", "--json"]);
    let read: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
    assert_eq!(
        bodies(&read),
        [json!({ "dep": "serde" })],
        "only the person's entry"
    );
    assert_eq!(read["entries"][0]["kind"], "upgrade");
    let documents = setup.priory(&["journal", "get", "--trigger", "agent-label", "--json"]);
    let documents: serde_json::Value = serde_json::from_slice(&documents.stdout).unwrap();
    assert_eq!(
        documents["documents"].as_array().unwrap().len(),
        1,
        "no token document"
    );
}

#[test]
fn an_import_appends_a_files_lines_in_order_and_a_second_one_needs_again() {
    let mut setup = Setup::new("journal-import");
    setup.start();
    let factory = setup.dir.join("factory");
    let factory = factory.to_str().unwrap();
    let runs = setup.dir.join("runs.jsonl");
    fs::write(&runs, "{\"run\":1}\n\n{\"run\":2}\n{\"run\":3}\n").unwrap();
    let history = setup.dir.join("history.json");
    fs::write(&history, r#"{"seen":[1,2,3]}"#).unwrap();
    let runs = runs.to_str().unwrap();
    let import = |extra: &[&str]| {
        let mut args = vec!["journal", "import", factory, "agent-label"];
        args.extend(extra);
        setup.priory(&args)
    };
    let entries = |want: usize| {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let read = setup.priory(&["journal", "read", "--trigger", "agent-label", "--json"]);
            let read: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap_or_default();
            if read["entries"].as_array().is_some_and(|e| e.len() >= want)
                || Instant::now() > deadline
            {
                break read;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    let first = import(&["--entries", runs, "--kind", "run"]);
    assert!(first.status.success(), "{first:?}");
    let read = entries(3);
    assert_eq!(
        bodies(&read),
        [
            json!({ "run": 1 }),
            json!({ "run": 2 }),
            json!({ "run": 3 })
        ]
    );
    assert_eq!(read["entries"][0]["kind"], "run");

    let again = import(&["--entries", runs, "--kind", "run"]);
    let stderr = String::from_utf8_lossy(&again.stderr);
    assert!(
        again.status.code() == Some(1) && stderr.contains("pass --again"),
        "{again:?}"
    );
    // A run's shell, even with PRIORY_SESSION emptied, cannot import.
    let in_run = setup
        .command(env!("CARGO_BIN_EXE_priory"))
        .env("PRIORY_SESSION", "")
        .args([
            "journal",
            "import",
            factory,
            "agent-label",
            "--entries",
            runs,
            "--kind",
            "run",
            "--again",
        ])
        .output()
        .unwrap();
    assert!(
        in_run.status.code() == Some(2)
            && String::from_utf8_lossy(&in_run.stderr).contains("only a person runs it"),
        "{in_run:?}"
    );
    // --skip 1 publishes the file's last two lines, after the refused imports.
    let appended = import(&["--entries", runs, "--kind", "run", "--again", "--skip", "1"]);
    assert!(appended.status.success(), "{appended:?}");
    assert_eq!(
        bodies(&entries(5)),
        [1, 2, 3, 2, 3].map(|run| json!({ "run": run })),
        "the refused imports wrote nothing"
    );

    let document = ["--document", "history", history.to_str().unwrap()];
    let put = import(&document);
    assert!(put.status.success(), "{put:?}");
    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup
        .priory(&["journal", "get", "history", "--trigger", "agent-label"])
        .status
        .success()
    {
        assert!(Instant::now() < deadline, "the document never applied");
        std::thread::sleep(Duration::from_millis(50));
    }
    let twice = import(&document);
    assert!(
        twice.status.code() == Some(1)
            && String::from_utf8_lossy(&twice.stderr).contains("already holds document history"),
        "{twice:?}"
    );

    // An export writes what `import` reads back without --kind, and a document's file by number.
    let out = setup.dir.join("export");
    let export = setup.priory(&[
        "journal",
        "export",
        "agent-label",
        "--into",
        out.to_str().unwrap(),
    ]);
    let said = String::from_utf8_lossy(&export.stdout);
    assert!(
        export.status.success() && said.contains("priory journal import 'agent-label' --entries"),
        "{export:?}"
    );
    let lines = fs::read_to_string(out.join("entries.jsonl")).unwrap();
    let lines: Vec<serde_json::Value> = lines
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines[0], json!({ "kind": "run", "body": { "run": 1 } }));
    assert_eq!(lines.len(), 5);
    assert_eq!(
        fs::read_to_string(out.join("documents/1")).unwrap(),
        r#"{"seen":[1,2,3]}"#
    );
    let twice = setup.priory(&[
        "journal",
        "export",
        "agent-label",
        "--into",
        out.to_str().unwrap(),
    ]);
    assert_eq!(
        twice.status.code(),
        Some(1),
        "an export never overwrites a file"
    );
    // The exported files, imported into a trigger with an empty journal, give the same journal.
    let copy = setup.dir.join("factory/triggers/copy.toml");
    fs::copy(setup.dir.join("factory/triggers/agent-label.toml"), &copy).unwrap();
    let entries = out.join("entries.jsonl");
    let document = out.join("documents/1");
    let imported = setup.priory(&[
        "journal",
        "import",
        factory,
        "copy",
        "--entries",
        entries.to_str().unwrap(),
        "--document",
        "history",
        document.to_str().unwrap(),
    ]);
    assert!(imported.status.success(), "{imported:?}");
    let read = |trigger: &str| {
        let read = setup.priory(&[
            "journal",
            "read",
            "--trigger",
            trigger,
            "--last",
            "200",
            "--json",
        ]);
        let read: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap_or_default();
        let entries = read["entries"].as_array().cloned().unwrap_or_default();
        let kinds: Vec<(serde_json::Value, serde_json::Value)> = entries
            .iter()
            .map(|entry| (entry["kind"].clone(), entry["body"].clone()))
            .collect();
        let get = setup.priory(&["journal", "get", "history", "--trigger", trigger, "--json"]);
        let get: serde_json::Value = serde_json::from_slice(&get.stdout).unwrap_or_default();
        (kinds, get["body"].clone())
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    let original = read("agent-label");
    while read("copy") != original {
        assert!(
            Instant::now() < deadline,
            "the copy never matched: {:?}",
            read("copy")
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    fs::remove_file(copy).unwrap();

    // A person shortens the keep, and `prune` applies it on every runner before the next write.
    let file = setup.dir.join("factory/triggers/agent-label.toml");
    let trigger = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{trigger}\n[journal]\nkeep = 2\n")).unwrap();
    let pruned = setup.priory(&["journal", "prune", factory, "--trigger", "agent-label"]);
    assert!(
        pruned.status.success()
            && String::from_utf8_lossy(&pruned.stdout).contains("keeps its newest 2 entries"),
        "{pruned:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    let read = loop {
        let read = setup.priory(&["journal", "read", "--trigger", "agent-label", "--json"]);
        let read: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap_or_default();
        if read["entries"].as_array().is_some_and(|e| e.len() <= 2) || Instant::now() > deadline {
            break read;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(bodies(&read), [2, 3].map(|run| json!({ "run": run })));
}

/// What every runner must agree on, read from `setup`'s state file: the journal entries and
/// documents but their local inbox position, each trigger's carried keep, and the journal clock.
fn journal_tables(setup: &Setup) -> Vec<String> {
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let mut rows = Vec::new();
    for sql in [
        "SELECT json_array(id, trigger, kind, body, task, runner, written, at)
         FROM journal_entries WHERE seq IS NOT NULL ORDER BY id",
        "SELECT json_array(trigger, name, id, body, task, runner, written)
         FROM journal_documents ORDER BY trigger, name",
        "SELECT json_array(trigger, keep) FROM journal_keeps ORDER BY trigger",
        "SELECT json_array(at) FROM journal_clock",
    ] {
        let mut statement = db.prepare(sql).unwrap();
        let found = statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap();
        rows.extend(found.map(Result::unwrap));
    }
    rows
}

/// Waits until runner `b`'s journal tables are runner `a`'s, and returns them. `after` names the
/// start of b that the failure message is about.
fn same_journals(a: &Setup, b: &Setup, after: &str) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (old, new) = (journal_tables(a), journal_tables(b));
        if old == new {
            return old;
        }
        if Instant::now() >= deadline {
            let cursors: Vec<(String, i64)> = (b.bus().connections().unwrap().into_iter())
                .map(|connection| (connection.consumer, connection.cursor.0))
                .collect();
            panic!(
                "b never matched a after {after}\na: {old:#?}\nb: {new:#?}\ncursors: {cursors:?}\nb's daemon: {}",
                fs::read_to_string(b.dir.join("daemon.log")).unwrap_or_default()
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until runner `b`'s cursor on the log covers the log's last journal message. A daemon
/// acknowledges a read once it has handled all of it, so its tables can match before its cursor
/// moves, and compact deletes nothing past the lowest cursor.
fn acked_journals(b: &Setup) {
    let bus = b.bus();
    let last = (bus.messages(&herdr_bus::MessageQuery {
        output: Some(OUTPUT.into()),
        limit: 1000,
        ..herdr_bus::MessageQuery::default()
    }))
    .unwrap()
    .into_iter()
    .filter(|stored| stored.message.kind.starts_with("priory.journal."))
    .map(|stored| stored.seq.0)
    .max()
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let connections = bus.connections().unwrap();
        let cursor = (connections.iter())
            .filter(|connection| {
                connection.consumer.starts_with("priory.b@") && connection.output == OUTPUT
            })
            .map(|connection| connection.cursor.0)
            .max();
        if cursor.is_some_and(|cursor| cursor >= last) {
            return;
        }
        let cursors: Vec<(&str, i64)> = (connections.iter())
            .map(|connection| (connection.consumer.as_str(), connection.cursor.0))
            .collect();
        assert!(
            Instant::now() < deadline,
            "b never acknowledged seq {last}\ncursors: {cursors:?}\nb's daemon: {}",
            fs::read_to_string(b.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_new_runner_replays_a_compacted_log_into_the_journals_of_runs_a_prune_and_a_team_move() {
    let mut a = runner("compact", "a", None);
    let mut b = runner("compact", "b", Some(&a));
    nightly(&a);
    nightly(&b);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[ask(), ask()]);
    a.publish(&requested(1));
    a.start_as(exe);
    a.asleep(0);
    let write = |setup: &Setup, run: usize, tool: &str, arguments: serde_json::Value| {
        let (text, failed) = setup.tool(run, journal(tool, arguments));
        assert!(!failed, "{text}");
    };
    for n in 0..4 {
        write(&a, 0, "journal_append", json!({ "kind": "run", "body": n }));
    }
    for runs in [json!([1]), json!([1, 2])] {
        write(
            &a,
            0,
            "journal_put",
            json!({ "name": "history", "body": runs }),
        );
    }
    // A person shortens the keep and prunes at once; the next write carries the new keep.
    for setup in [&a, &b] {
        let file = setup.dir.join("factory/triggers/agent-label.toml");
        let trigger = fs::read_to_string(&file).unwrap();
        fs::write(&file, format!("{trigger}\n[journal]\nkeep = 2\n")).unwrap();
    }
    let factory = a.dir.join("factory");
    let factory = factory.to_str().unwrap();
    let pruned = a.priory(&["journal", "prune", factory, "--trigger", "agent-label"]);
    assert!(pruned.status.success(), "{pruned:?}");
    write(&a, 0, "journal_append", json!({ "kind": "run", "body": 4 }));
    // A task of another trigger writes, then its Linear issue moves to another team.
    // compact leaves that trigger's journal whole and still compacts agent-label's.
    let mut moving = linear_requested("ENG-7", "source");
    moving.data["trigger"] = json!("nightly");
    a.publish(&moving);
    a.asleep(1);
    // Runners may disagree on a write after the move, so the run writes before it.
    write(
        &a,
        1,
        "journal_append",
        json!({ "kind": "run", "body": "moved" }),
    );
    // Until the log hands a's write back, both runners agree on the journals without it.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !journal_tables(&a)
        .iter()
        .any(|row| row.contains(r#""nightly","run","\"moved\"""#))
    {
        assert!(Instant::now() < deadline, "{:#?}", journal_tables(&a));
        std::thread::sleep(Duration::from_millis(100));
    }
    a.publish(&team_moved("ENG-7", "OPS-3"));
    a.until("tasks", |rows| {
        rows.iter().flatten().any(|cell| cell == "linear:OPS-3")
    });

    b.start_as(exe);
    let before = same_journals(&a, &b, "its first start");
    acked_journals(&b);
    let compact = a.priory(&["log", "compact", factory]);
    let said = String::from_utf8_lossy(&compact.stdout);
    assert!(
        compact.status.success() && said.starts_with("deleted ") && !said.starts_with("deleted 0"),
        "{compact:?}"
    );

    // Runner b starts over: no state file and no cursor, so it reads the compacted log from the start.
    b.crash();
    for file in ["priory.db", "priory.db-wal", "priory.db-shm"] {
        let _ = fs::remove_file(b.dir.join(file));
    }
    let bus = b.bus();
    for connection in bus.connections().unwrap() {
        if connection.consumer.starts_with("priory.b@") {
            bus.disconnect(connection.id).unwrap();
        }
    }
    b.start_as(exe);
    b.rows("tasks");
    assert_eq!(
        same_journals(&a, &b, "its start on a deleted state file"),
        before
    );
}
