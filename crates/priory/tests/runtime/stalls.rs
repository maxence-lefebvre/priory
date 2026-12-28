use super::*;

const SWEEP_SCRIPTS: &str = r#"name = "demo"

[sweep]
scripts = [
  { run = "echo once >> \"$FAKE_DIR/swept\"; echo freed 3 GB", when = "disk" },
  { run = "echo nope; exit 3", when = "disk" },
  { run = "sleep 30", when = "disk", timeout = "1s" },
  { run = "echo memory >> \"$FAKE_DIR/swept\"", when = "memory" },
]
"#;

#[test]
fn a_disk_stall_runs_the_disk_scripts_once_with_a_timeout_and_the_desk_shows_their_output() {
    let mut setup = Setup::new("stall-scripts");
    fs::write(setup.dir.join("factory/factory.toml"), SWEEP_SCRIPTS).unwrap();
    setup.disk(10);
    setup.publish(&requested(42));

    setup.start();

    let desk = setup.until("desk", |rows| {
        rows.iter()
            .filter(|row| row[1] == "sweep" && !row[5].ends_with(": running"))
            .count()
            == 3
    });
    let sweeps: Vec<_> = desk
        .iter()
        .filter(|row| row[1] == "sweep")
        .map(|row| [row[3].as_str(), row[5].as_str()])
        .collect();
    assert_eq!(
        sweeps,
        [
            [
                "1",
                "echo once >> \"$FAKE_DIR/swept\"; echo freed 3 GB: exit 0: freed 3 GB"
            ],
            ["1", "echo nope; exit 3: exit 3: nope"],
            ["1", "sleep 30: timed out after 1s"],
        ]
    );
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/swept")).unwrap(),
        "once\n"
    );
    setup.disk(100);
    setup.until("tasks", |rows| rows[0][4] == "running");
    setup.until("desk", |rows| !rows.iter().any(|row| row[1] == "sweep"));
}

/// Polls the lines of `fake/<name>` until `done` holds for them, and returns them.
fn until_fake_lines(setup: &Setup, name: &str, done: impl Fn(&[String]) -> bool) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let text = fs::read_to_string(setup.dir.join("fake").join(name)).unwrap_or_default();
        let lines: Vec<String> = text.lines().map(str::to_owned).collect();
        if done(&lines) {
            return lines;
        }
        assert!(
            Instant::now() < deadline,
            "timed out on fake/{name}: {lines:?}\ndaemon: {}",
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_scheduled_script_runs_on_its_every_and_never_overlaps_itself() {
    let mut setup = Setup::new("scheduled-cadence");
    let factory = r#"name = "demo"

[sweep]
scripts = [
  { run = "echo start >> \"$FAKE_DIR/log\"; sleep 12; echo end >> \"$FAKE_DIR/log\"", every = "10s" },
]
"#;
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();

    setup.start();

    let log = until_fake_lines(&setup, "log", |lines| lines.len() >= 4);
    assert_eq!(log[..4], ["start", "end", "start", "end"]);
}

#[test]
fn a_failed_scheduled_script_whose_text_changes_leaves_the_desk() {
    let mut setup = Setup::new("scheduled-fixed");
    let failing = r#"name = "demo"

[sweep]
scripts = [{ run = "echo nope; exit 3", every = "1h" }]
"#;
    let config = setup.dir.join("factory/factory.toml");
    fs::write(&config, failing).unwrap();
    setup.start();
    setup.until("desk", |rows| {
        rows.iter()
            .any(|row| row[1] == "sweep" && row[5] == "echo nope; exit 3: exit 3: nope")
    });

    // The added script starts right after the first prune under the reloaded factory.
    let added = failing.replace(
        "every = \"1h\" }]",
        "every = \"1h\" }, { run = \"echo ran >> \\\"$FAKE_DIR/ran\\\"\", every = \"1h\" }]",
    );
    write_atomic(&config, &added);
    until_fake_lines(&setup, "ran", |lines| lines.len() == 1);
    assert!(
        setup
            .rows("desk")
            .iter()
            .any(|row| row[1] == "sweep" && row[5] == "echo nope; exit 3: exit 3: nope")
    );

    write_atomic(&config, &failing.replace("exit 3", "exit 0"));

    setup.until("desk", |rows| !rows.iter().any(|row| row[1] == "sweep"));
}

#[test]
fn pruning_scheduled_runs_keeps_a_running_one() {
    let mut setup = Setup::new("scheduled-running");
    let factory = r#"name = "demo"

[sweep]
scripts = [{ run = "echo start >> \"$FAKE_DIR/log\"; sleep 60", every = "1h" }]
"#;
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
    setup.start();
    until_fake_lines(&setup, "log", |lines| lines == ["start"]);
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "INSERT INTO sweeps (stall, script, ended, status, output)
         SELECT NULL, value, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), 'exit 0', ''
         FROM (SELECT script AS value FROM sweeps
               UNION ALL SELECT 'other' UNION ALL SELECT 'other');",
    )
    .unwrap();

    let kept = || -> Vec<(String, bool)> {
        db.prepare("SELECT script, ended IS NULL FROM sweeps ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    while kept().len() > 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let script = "echo start >> \"$FAKE_DIR/log\"; sleep 60".to_owned();
    assert_eq!(
        kept(),
        [
            (script.clone(), true),
            (script, false),
            ("other".to_owned(), false),
        ]
    );
}

#[test]
fn a_state_file_at_111_keeps_its_stall_runs_and_takes_scheduled_ones() {
    let mut setup = Setup::new("scheduled-upgrade");
    setup.start();
    setup.crash();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(concat!(
        undo_labels!(),
        undo_scheduled_sweeps!(),
        "DROP TRIGGER push_a_landed_wrong; DROP TRIGGER push_a_stall;
         ALTER TABLE push_subscriptions DROP COLUMN kinds;
         PRAGMA foreign_keys = OFF;
         INSERT INTO stalls (id, resource, missing, task, ended)
           VALUES (7, 'disk', '1 GB', 1, '2026-01-01T00:00:00Z');
         INSERT INTO sweeps VALUES (5, 7, 'old', '2026-01-01T00:00:00Z', '2026-01-01T00:00:01Z',
           'exit 3', 'nope', 42, 43);
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'k', 'w', 's', 'done', 't', 'e');
         DROP TABLE messages; DROP TABLE pairs; DROP TABLE news; ALTER TABLE outbox DROP COLUMN pair;
         PRAGMA user_version = 111;"
    ))
    .unwrap();
    let refused = db.execute("INSERT INTO sweeps (script) VALUES ('x')", []);
    assert!(refused.is_err(), "schema 111 takes a run with no stall");
    let factory = r#"name = "demo"

[sweep]
scripts = [{ run = "echo ran >> \"$FAKE_DIR/ran\"", every = "1h" }]
"#;
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();

    setup.start();

    until_fake_lines(&setup, "ran", |lines| lines.len() == 1);
    let mut rows: Vec<String> = db
        .prepare(
            "SELECT concat_ws('|', id, coalesce(stall, '-'), script, started, ended, status, output,
               pid, pid_started) FROM sweeps WHERE stall IS NOT NULL
             UNION ALL SELECT 'scheduled ' || id FROM sweeps WHERE stall IS NULL
             UNION ALL SELECT name FROM sqlite_master
               WHERE name LIKE 'revision_sweeps_%' OR name = 'sweeps_by_script'",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    rows.sort();
    assert_eq!(
        rows,
        [
            "5|7|old|2026-01-01T00:00:00Z|2026-01-01T00:00:01Z|exit 3|nope|42|43",
            "revision_sweeps_delete",
            "revision_sweeps_insert",
            "revision_sweeps_update",
            "scheduled 6",
            "sweeps_by_script",
        ]
    );
}

#[test]
fn the_daemon_keeps_only_the_latest_ended_scheduled_run_of_each_script() {
    let mut setup = Setup::new("scheduled-pruned");
    let factory = r#"name = "demo"

[sweep]
scripts = [{ run = "echo ran >> \"$FAKE_DIR/ran\"", every = "1h" }]
"#;
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
    setup.start();
    until_fake_lines(&setup, "ran", |lines| lines.len() == 1);
    setup.crash();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DELETE FROM sweeps;
         INSERT INTO stalls (id, resource, missing, task, ended)
           VALUES (7, 'disk', '1 GB', 1, '2026-01-01T00:00:00Z');",
    )
    .unwrap();
    let script = "echo ran >> \"$FAKE_DIR/ran\"";
    for (stall, script, status) in [
        (Some(7), script, "exit 0"),
        (None, script, "exit 3"),
        (None, script, "exit 0"),
        (None, "gone", "exit 0"),
        (None, "gone", "exit 0"),
        (None, "broken", "exit 3"),
        (None, script, "exit 0"),
    ] {
        db.execute(
            "INSERT INTO sweeps (stall, script, ended, status, output)
             VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?3, '')",
            rusqlite::params![stall, script, status],
        )
        .unwrap();
    }

    setup.start();

    let kept = || -> Vec<(Option<i64>, String)> {
        db.prepare("SELECT stall, script FROM sweeps ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while kept().len() > 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        kept(),
        [
            (Some(7), script.to_owned()),
            (None, "gone".to_owned()),
            (None, script.to_owned()),
        ]
    );
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/ran")).unwrap(),
        "ran\n"
    );
}

#[test]
fn a_restarted_daemon_keeps_each_scheduled_scripts_last_run_and_the_desk_shows_only_a_failed_one() {
    let mut setup = Setup::new("scheduled-restart");
    let factory = r#"name = "demo"

[sweep]
scripts = [
  { run = "echo ran >> \"$FAKE_DIR/ran\"", every = "1h" },
  { run = "echo nope; exit 3", every = "1h" },
]
"#;
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
    setup.start();
    until_fake_lines(&setup, "ran", |lines| lines.len() == 1);
    let desk = setup.until("desk", |rows| {
        rows.iter()
            .any(|row| row[1] == "sweep" && !row[5].ends_with(": running"))
    });
    let sweeps: Vec<_> = desk
        .iter()
        .filter(|row| row[1] == "sweep")
        .map(|row| row[5].as_str())
        .collect();
    assert_eq!(sweeps, ["echo nope; exit 3: exit 3: nope"]);

    setup.crash();
    setup.start();
    setup.until("desk", |rows| rows.iter().any(|row| row[1] == "sweep"));
    std::thread::sleep(Duration::from_secs(3));

    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/ran")).unwrap(),
        "ran\n"
    );
    let sweeps: Vec<_> = setup
        .rows("desk")
        .into_iter()
        .filter(|row| row[1] == "sweep")
        .map(|row| row[5].clone())
        .collect();
    assert_eq!(sweeps, ["echo nope; exit 3: exit 3: nope"]);
}

#[test]
fn a_disk_stall_adopts_the_running_scheduled_run_of_its_script_instead_of_starting_another() {
    let mut setup = Setup::new("scheduled-stall");
    let factory = r#"name = "demo"

[sweep]
scripts = [
  { run = "echo start >> \"$FAKE_DIR/log\"; sleep 3; echo end >> \"$FAKE_DIR/log\"", when = "disk", every = "1h" },
]
"#;
    fs::write(setup.dir.join("factory/factory.toml"), factory).unwrap();
    setup.start();
    until_fake_lines(&setup, "log", |lines| lines == ["start"]);

    setup.disk(10);
    setup.publish(&requested(42));

    let desk = setup.until("desk", |rows| {
        rows.iter()
            .any(|row| row[1] == "sweep" && row[5].ends_with(": exit 0"))
    });
    let sweeps: Vec<_> = desk
        .iter()
        .filter(|row| row[1] == "sweep")
        .map(|row| row[3].as_str())
        .collect();
    assert_eq!(sweeps, ["1"]);
    assert_eq!(
        fs::read_to_string(setup.dir.join("fake/log")).unwrap(),
        "start\nend\n"
    );
}

#[test]
fn a_head_that_waits_only_for_live_runs_to_end_opens_no_stall() {
    let mut setup = Setup::new("backpressure");
    fs::write(setup.dir.join("factory/factory.toml"), SWEEP_SCRIPTS).unwrap();
    setup.memory(12);
    setup.hold("hold-stop");
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.publish(&requested(43));

    setup.start();

    let reason = "waits for room: 8.0 GB of memory free, needs 4.0 GB and keeps 6.4 GB free";
    setup.until("tasks", |rows| rows.len() == 2 && rows[1][7] == reason);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(setup.banner(), None);
    assert!(!setup.dir.join("fake/swept").exists());
    setup.release("hold-stop");
    setup.until("tasks", |rows| rows[1][4] == "running");
}

#[test]
fn a_stall_past_its_threshold_starts_one_sweeper_task_that_skips_the_room_check() {
    let mut setup = stalled_with_sweeper("sweeper-once");
    setup.hold("hold-stop");

    setup.start();

    // The sweeper takes the highest band, so it lists first.
    let tasks = setup.until("tasks", |rows| rows.len() == 2 && rows[0][4] == "running");
    assert_eq!(
        [&tasks[1][4], &tasks[0][1], &tasks[0][2], &tasks[0][6]],
        ["queued", "priory:sweep", "sweep", "priory/sweep"]
    );
    setup.until("outbox", |rows| with(rows, 3, "confirmed") == 1);
    setup.written("fake/typed.log");
    let prompt = &setup.typed()[0];
    for part in [
        "priory.queue.stalled",
        r#""resource":"disk""#,
        r#""missing":"10.0 GB""#,
        r#""script":"echo nothing to free","status":"exit 0","output":"nothing to free""#,
    ] {
        assert!(prompt.contains(part), "{part} not in {prompt}");
    }
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(setup.rows("tasks").len(), 2);
}

#[test]
fn a_sweeper_that_cleaned_opens_an_issue_on_the_sweep_repository_once_a_person_approves() {
    let mut setup = stalled_with_sweeper("sweeper-issue");
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "cleaned",
        "summary": "Sweep the Docker build cache\nRemoved 30 GB of build cache with docker builder prune.",
    } })]);

    setup.start();

    let asks = setup.until("asks", |rows| rows.len() == 1);
    assert_eq!(asks[0][1], "2");
    assert!(asks[0][3].starts_with("approve-issue"), "{asks:?}");
    assert!(setup.gh().is_empty());
    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("tasks", |rows| rows[0][4] == "done");
    let gh = setup.gh();
    assert_eq!(gh.len(), 2, "{gh:?}");
    assert_eq!(
        gh[0][..6],
        ["issue", "list", "-R", "owner/repo", "--state", "all"]
    );
    let (body, mark) = gh[1][7].rsplit_once("\n\n").unwrap();
    assert_eq!(
        gh[1][..7],
        [
            "issue",
            "create",
            "-R",
            "owner/repo",
            "--title",
            "Sweep the Docker build cache",
            "--body",
        ]
    );
    assert_eq!(
        body,
        "Sweep the Docker build cache\nRemoved 30 GB of build cache with docker builder prune."
    );
    assert!(
        mark.starts_with("Filed by Priory for event ") && gh[0][7].contains(mark),
        "{gh:?}"
    );
}

#[test]
fn a_sweeper_asleep_on_its_approval_while_disk_stays_short_still_opens_its_issue() {
    let mut setup = stalled_with_sweeper("sweeper-short");
    setup.calls(&[json!({ "name": "result", "arguments": {
        "outcome": "cleaned",
        "summary": "Nothing freed\nThe disk is still short.",
    } })]);
    setup.start();
    setup.until("asks", |rows| rows.len() == 1);

    // A daemon start sweeps and retires asleep tasks while the disk is short.
    setup.crash();
    setup.start();
    std::thread::sleep(Duration::from_millis(1500));
    let answered = setup.priory(&["answer", "1", "open", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");

    setup.until("tasks", |rows| rows[0][4] == "done");
    assert_eq!(setup.gh()[1][..2], ["issue", "create"]);
}

/// Two tasks on a disk with 30 GB free, which keeps 20 GB, for an implementer declaring `disk`.
fn two_on_disk(name: &str, disk: Option<&str>) -> Setup {
    let mut setup = Setup::new(name);
    if let Some(disk) = disk {
        let agent = AGENT.replace("effort", &format!("disk = \"{disk}\"\neffort"));
        fs::write(setup.dir.join("factory/agents/implementer/agent.md"), agent).unwrap();
    }
    setup.disk(30);
    setup.publish(&requested(42));
    setup.publish(&requested(43));
    setup.start();
    setup
}

#[test]
fn two_agents_declaring_disk_cannot_both_start_when_only_one_fits() {
    let setup = two_on_disk("disk-one-fits", Some("8GB"));

    let reason = "waits for room: 22.0 GB of disk free, needs 8.0 GB and keeps 20.0 GB free";
    // Task 1's worktree is made on a thread, and its start counts meanwhile.
    let tasks = setup.until("tasks", |rows| {
        rows.len() == 2 && rows[1][7] == reason && rows[0][4] == "running"
    });
    assert_eq!([&tasks[0][4], &tasks[1][4]], ["running", "queued"]);
    // Task 2 waits only for task 1's promise to end, which is no stall.
    assert_eq!(setup.banner(), None);
}

#[test]
fn a_head_that_declares_more_disk_than_the_runner_has_holds_back_no_one() {
    let mut setup = Setup::new("disk-never-fits");
    with_review(&setup, "4GB");
    // The disk is 1000 GB, so 2000 GB never fits.
    fs::write(
        setup.dir.join("factory/agents/implementer/agent.md"),
        AGENT.replace("effort", "disk = \"2000GB\"\neffort"),
    )
    .unwrap();
    setup.disk(500);
    setup.publish(&requested_in(42, Some("now")));
    setup.publish(&review_requested(43));

    setup.start();

    let tasks = setup.until("tasks", |rows| rows.len() == 2 && rows[1][4] == "running");
    assert_eq!(tasks[0][4], "queued");
    assert_eq!(setup.banner(), None);
}

#[test]
fn an_agent_without_disk_reserves_none() {
    let setup = two_on_disk("disk-none", None);

    setup.until("tasks", |rows| with(rows, 4, "running") == 2);
}
