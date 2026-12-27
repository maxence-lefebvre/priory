use super::*;

#[test]
fn a_runner_away_for_an_hour_keeps_its_asked_task_and_its_answer_and_loses_only_a_task_it_never_started()
 {
    let mut a = runner("away", "a", None);
    let mut b = runner("away", "b", Some(&a));
    let mut asked = requested(1);
    asked.data["workflow"] = json!("approve");
    a.publish(&asked);
    a.publish(&requested(2));
    // No room on `a`, so task 2 never starts there.
    a.memory(0);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));

    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    let asks = a.until("asks", |rows| rows.len() == 1);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": "github:owner/repo#1", "runner": "a", "hold": "kept" }),
    );
    logged(
        &a,
        "priory.task.held",
        json!({ "key": "github:owner/repo#2", "runner": "a", "hold": "waiting" }),
    );
    a.crash();

    b.start_with(exe, &[("PRIORY_NOW", AN_HOUR_LATER)]);
    let ask = format!("a:{}", asks[0][0]);
    let factory = b.dir.join("factory");
    for answer in ["approved", "rejected"] {
        let dir = factory.to_str().unwrap();
        let sent = b.priory(&["answer", dir, &ask, answer, "--revision", "1"]);
        assert!(
            sent.status.success(),
            "{}",
            String::from_utf8_lossy(&sent.stderr)
        );
    }
    b.publish(&requested(3));
    let tasks =
        b.until_own_tasks(|rows| rows.iter().filter(|row| row[4] == "running").count() == 2);
    let mut keys: Vec<&str> = tasks.iter().map(|row| row[1].as_str()).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["github:owner/repo#2", "github:owner/repo#3"],
        "{tasks:?}"
    );

    a.memory(60);
    a.start_with(exe, &[("PRIORY_NOW", AN_HOUR_LATER)]);
    let tasks = a.until_own_tasks(|rows| {
        rows.iter()
            .all(|row| ["done", "dropped"].contains(&row[4].as_str()))
    });
    let states: Vec<[&str; 2]> = tasks
        .iter()
        .map(|row| [row[1].as_str(), row[4].as_str()])
        .collect();
    assert_eq!(
        states,
        [
            ["github:owner/repo#1", "done"],
            ["github:owner/repo#2", "dropped"]
        ],
        "the first answer stands, and the task that moved is not a's any more"
    );
    assert!(a.rows("runs").is_empty(), "a never ran task 2");
    let runs = b.rows("runs");
    assert_eq!(runs.len(), 2, "{runs:?}");
}

/// The trace TLC finds for `NoLostSay` in `docs/daemon/claims.tla`. The say stays on the runner
/// that took it, so the run that the takeover starts never reads it.
#[test]
fn a_say_kept_for_a_first_run_stays_behind_when_another_runner_takes_the_task_over() {
    let mut a = runner("say-takeover", "a", None);
    let mut b = runner("say-takeover", "b", Some(&a));
    a.publish(&requested(1));
    a.memory(0);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": "github:owner/repo#1", "runner": "a", "hold": "waiting" }),
    );
    let said = a.priory(&["say", "1", "Read the design note first."]);
    let out = String::from_utf8_lossy(&said.stdout);
    assert!(
        out.starts_with("task 1 has not started: its first run reads it"),
        "{said:?}"
    );
    a.crash();

    b.start_with(exe, &[("PRIORY_NOW", AN_HOUR_LATER)]);
    b.until_own_tasks(|rows| rows.iter().any(|row| row[4] == "running"));
    b.until("outbox", |_| !b.typed().is_empty());

    let first = b.typed().remove(0);
    assert!(
        !first.contains("Read the design note first."),
        "a takeover does not carry the say yet: {first}"
    );
}

#[test]
fn a_takeover_waits_the_whole_lease_after_an_alive_message_sent_partway_through_a_second() {
    let mut a = runner("lease-second", "a", None);
    let mut b = runner("lease-second", "b", Some(&a));
    a.publish(&requested(1));
    a.memory(0);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", "2026-11-21T10:00:00.900Z")]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": "github:owner/repo#1", "runner": "a", "hold": "waiting" }),
    );
    a.crash();

    // 29 minutes 59.6 seconds after a's last alive message: its lease still runs.
    b.start_with(exe, &[("PRIORY_NOW", "2026-11-21T10:30:00.500Z")]);
    b.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "priory.runner.alive" && row[2] == "b")
    });
    b.crash();
    b.start_with(exe, &[("PRIORY_NOW", "2026-11-21T10:31:00Z")]);
    logged(
        &b,
        "priory.task.claimed",
        json!({ "key": "github:owner/repo#1", "runner": "b", "from": "a" }),
    );

    let takeovers: Vec<String> = b
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 1000,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .filter(|stored| {
            stored.message.kind == "priory.task.claimed" && stored.message.data["from"] == "a"
        })
        .map(|stored| stored.message.time.to_string())
        .collect();
    assert_eq!(takeovers, ["2026-11-21T10:31:00Z"]);
}

#[test]
fn a_person_gives_a_started_task_to_another_runner_which_starts_it_over_and_its_old_runner_drops_it()
 {
    let mut a = runner("give", "a", None);
    let mut b = runner("give", "b", Some(&a));
    let mut asked = requested(1);
    asked.data["workflow"] = json!("approve");
    a.publish(&asked);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until("asks", |rows| rows.len() == 1);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": "github:owner/repo#1", "runner": "a", "hold": "kept" }),
    );
    a.crash();

    b.start_with(exe, &[("PRIORY_NOW", AN_HOUR_LATER)]);
    b.until("inbox", |rows| {
        rows.iter().any(|row| {
            row.contains(&"priory.runner.alive".to_owned()) && row.contains(&"b".to_owned())
        })
    });
    let factory = b.dir.join("factory");
    let give = |runner: &str, flags: &[&str]| {
        let dir = factory.to_str().unwrap();
        b.command(exe.to_str().unwrap())
            .env("PRIORY_NOW", AN_HOUR_LATER)
            .args(["give", dir, "github:owner/repo#1", runner])
            .args(flags)
            .output()
            .unwrap()
    };
    let given = give("b", &[]);
    assert_eq!(
        String::from_utf8_lossy(&given.stdout),
        "github:owner/repo#1 given to runner b: b takes it and a drops it as each reads the log\n",
        "{}",
        String::from_utf8_lossy(&given.stderr)
    );
    // b lists a's ask too, as `a:<ask>`, so it waits for an ask of its own.
    b.until("asks", |rows| rows.iter().any(|row| !row[0].contains(':')));

    a.start_with(exe, &[("PRIORY_NOW", AN_HOUR_LATER)]);
    let tasks = a.until_own_tasks(|rows| rows[0][4] == "dropped");
    assert_eq!(tasks.len(), 1);
    let refused = give("b", &[]);
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory give: runner b holds github:owner/repo#1 already\n"
    );
    let unknown = give("c", &[]);
    assert_eq!(
        String::from_utf8_lossy(&unknown.stderr),
        "priory give: runner c has no runner file in runners/\n"
    );

    // b, alive at this hour, holds a live lease.
    let back = give("a", &["--force"]);
    assert!(
        back.status.success(),
        "{}",
        String::from_utf8_lossy(&back.stderr)
    );
    let tasks = a.until_own_tasks(|rows| rows.len() == 2 && rows[1][4] == "asleep");
    assert_eq!(tasks[0][4], "dropped", "{tasks:?}");
    b.until_own_tasks(|rows| rows[0][4] == "dropped");
}

#[test]
fn a_person_gives_a_task_whose_owner_may_still_run_it_only_with_force() {
    let mut a = runner("give-live", "a", None);
    let mut b = runner("give-live", "b", Some(&a));
    let mut asked = requested(1);
    asked.data["workflow"] = json!("approve");
    a.publish(&asked);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until("asks", |rows| rows.len() == 1);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": "github:owner/repo#1", "runner": "a", "hold": "kept" }),
    );

    b.start_with(exe, &[("PRIORY_NOW", "2026-11-21T10:10:00Z")]);
    b.until("inbox", |rows| {
        rows.iter().any(|row| {
            row.contains(&"priory.runner.alive".to_owned()) && row.contains(&"b".to_owned())
        })
    });
    let factory = b.dir.join("factory");
    let give = |now: &str, flags: &[&str]| {
        let dir = factory.to_str().unwrap();
        b.command(exe.to_str().unwrap())
            .env("PRIORY_NOW", now)
            .args(["give", dir, "github:owner/repo#1", "b"])
            .args(flags)
            .output()
            .unwrap()
    };
    let refused = give("2026-11-21T10:29:59Z", &[]);
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr),
        "priory give: runner a's lease lasts until 2026-11-21T10:30:00Z, and a may still run \
         github:owner/repo#1: give it then, or pass --force\n"
    );
    std::thread::sleep(Duration::from_secs(2));
    assert!(b.own_tasks().is_empty(), "nothing moved");
    assert_eq!(a.own_tasks()[0][4], "asleep");

    let forced = give("2026-11-21T10:10:00Z", &["--force"]);
    assert!(
        forced.status.success(),
        "{}",
        String::from_utf8_lossy(&forced.stderr)
    );
    b.until("asks", |rows| rows.len() == 1);
    a.until_own_tasks(|rows| rows[0][4] == "dropped");
}

#[test]
fn a_runner_that_joins_late_reads_a_finished_task_without_running_it_again() {
    let mut a = runner("late", "a", None);
    let mut b = runner("late", "b", Some(&a));
    let mut asked = requested(1);
    asked.data["workflow"] = json!("approve");
    a.publish(&asked);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    let asks = a.until("asks", |rows| rows.len() == 1);
    let answered = a.priory(&["answer", &asks[0][0], "approved", "--revision", "1"]);
    assert!(
        answered.status.success(),
        "{}",
        String::from_utf8_lossy(&answered.stderr)
    );
    logged(
        &a,
        "priory.task.held",
        json!({ "key": "github:owner/repo#1", "runner": "a", "hold": "ended" }),
    );

    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    until_alive(&b, "b");
    assert!(b.own_tasks().is_empty());
    assert_eq!(claimants(&b, "github:owner/repo#1"), ["a"]);
}

#[test]
fn a_runner_several_ticks_behind_claims_and_runs_nothing_before_it_read_the_whole_log() {
    let mut a = runner("behind", "a", None);
    let key = "github:owner/repo#1";
    let request = requested(1);
    a.publish(&request);
    // Over one tick's 100 messages, so the claim comes in a later tick than the request.
    for at in 0..250 {
        a.publish(&Message::new("t.event", json!({ "at": at })));
    }
    for (kind, data) in [
        (
            "priory.task.claimed",
            json!({ "key": key, "runner": "b", "request": request.id.to_string() }),
        ),
        (
            "priory.task.held",
            json!({ "key": key, "runner": "b", "hold": "kept", "generation": 1 }),
        ),
    ] {
        a.publish(&Message::new(kind, data).subject(key));
    }
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));

    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    until_alive(&a, "a");

    assert_eq!(claimants(&a, key), ["b"]);
    assert!(a.own_tasks().is_empty());
    assert!(a.rows("runs").is_empty());
    a.crash();
}

#[test]
fn a_runner_several_ticks_behind_holds_and_runs_no_task_that_the_rest_of_the_log_gives_away() {
    let mut a = runner("behind-given", "a", None);
    let key = "github:owner/repo#1";
    let request = requested(1);
    let id = request.id.to_string();
    a.publish(&request);
    let mine = json!({ "key": key, "runner": "a", "request": id });
    let kept = json!({ "key": key, "runner": "a", "hold": "kept", "generation": 1 });
    a.publish(&Message::new("priory.task.claimed", mine).subject(key));
    a.publish(&Message::new("priory.task.held", kept).subject(key));
    for at in 0..150 {
        a.publish(&Message::new("t.event", json!({ "at": at })));
    }
    let gift = json!({ "key": key, "runner": "b", "request": id, "from": "a", "given": true });
    a.publish(&Message::new("priory.task.claimed", gift).subject(key));

    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    until_alive(&a, "a");

    assert_eq!(a.own_tasks()[0][4], "dropped");
    assert!(a.rows("runs").is_empty());
    let held = a
        .rows("inbox")
        .into_iter()
        .filter(|row| row[1] == "priory.task.held")
        .count();
    assert_eq!(held, 1, "a says nothing from a log it read in part");
    a.crash();
}

#[test]
fn a_runner_several_ticks_behind_applies_no_line_before_it_read_the_whole_log() {
    let mut a = runner("behind-line", "a", None);
    let bus = a.bus();
    for at in 0..1500 {
        let event = Message::new("t.event", json!({ "at": at }));
        bus.publish(OUTPUT, &event).unwrap();
    }

    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut socket = loop {
        if let Ok(socket) = std::os::unix::net::UnixStream::connect(a.socket()) {
            break socket;
        }
        assert!(Instant::now() < deadline, "the daemon does not listen");
        std::thread::sleep(Duration::from_millis(10));
    };
    std::io::Write::write_all(&mut socket, b"{\"version\":true}\n").unwrap();
    let mut reply = String::new();
    std::io::Read::read_to_string(&mut socket, &mut reply).unwrap();

    assert!(reply.contains("Ok"), "{reply}");
    assert!(a.rows("inbox").len() >= 1500);
    a.crash();
}

#[test]
fn a_runners_wait_reaches_the_intake_through_the_log_and_its_reply_wakes_only_that_runner() {
    let on = json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD });
    let a = runner_asleep_on("watch-route", on);
    let mut b = runner("watch-route", "b", Some(&a));
    b.start();
    let thread = format!("slack:C0123:{THREAD}");
    posted(&a, "a", |resources| resources.contains(&thread));
    posted(&a, "b", |_| true);
    a.answer_slack(&[slack_message(&ts(after_wait_stored(&a)), "U0PERSON")]);

    a.intake_from_log();

    a.until_own_tasks(|rows| rows.first().is_some_and(|row| row[4] == "running"));
    b.until("inbox", |rows| {
        rows.iter()
            .any(|row| row.contains(&"slack.thread.replied".to_owned()))
    });
    assert!(b.own_tasks().is_empty(), "{:?}", b.rows("tasks"));
    assert!(b.rows("runs").is_empty());
}

#[test]
fn a_runner_added_to_a_factory_that_had_one_does_not_run_its_finished_requests_again() {
    let mut a = runner("joined", "a", None);
    let mut b = runner("joined", "b", Some(&a));
    let runners = a.dir.join("factory/runners");
    let later = a.dir.join("runners-later");
    fs::rename(&runners, &later).unwrap();
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[result("passed")]);
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until_own_tasks(|rows| rows.first().is_some_and(|row| row[4] == "done"));
    a.crash();

    fs::rename(&later, &runners).unwrap();
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    logged(&a, "priory.runner.alive", json!({ "runner": "a" }));
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    b.until("inbox", |rows| {
        rows.iter().any(|row| {
            row.contains(&"priory.runner.alive".to_owned()) && row.contains(&"b".to_owned())
        })
    });

    assert!(
        b.own_tasks().is_empty(),
        "b does not run the request a finished before it had runners"
    );
}

#[test]
fn a_malformed_answer_for_this_runner_is_refused_and_the_daemon_goes_on() {
    let mut a = runner("answer-malformed", "a", None);
    a.publish(&Message::new(
        "priory.ask.answered",
        json!({ "runner": "a", "ask": "one" }),
    ));
    a.publish(&requested(1));

    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );

    let inbox = a.until("inbox", |rows| {
        rows.iter().any(|row| row[1] == "factory.task.requested")
    });
    let answered: Vec<&str> = inbox
        .iter()
        .filter(|row| row[1] == "priory.ask.answered")
        .map(|row| row[4].as_str())
        .collect();
    assert_eq!(answered, ["refused"], "{inbox:?}");
}

#[test]
fn a_message_from_a_runner_without_a_runner_file_is_refused_and_listed_nowhere() {
    let mut a = runner("unknown-runner", "a", None);
    let ask = json!({ "id": 1, "question": "Ship it?", "options": ["yes", "no"] });
    for (kind, data) in [
        ("priory.runner.alive", json!({ "runner": "c" })),
        (
            "priory.task.held",
            json!({ "runner": "c", "key": "github:owner/repo#1", "hold": "kept" }),
        ),
        (
            "priory.ask.posted",
            json!({ "runner": "c", "ask": 1, "version": 1, "kind": "task", "listed": ask }),
        ),
        (
            "priory.ask.answered",
            json!({ "runner": "c", "ask": 1, "revision": 1, "text": "yes", "submission": "s1" }),
        ),
    ] {
        a.publish(&Message::new(kind, data));
    }
    a.publish(&requested(1));

    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );

    let inbox = a.until("inbox", |rows| {
        rows.iter().any(|row| row[1] == "factory.task.requested")
    });
    let outcomes: Vec<(&str, &str)> = inbox
        .iter()
        .filter(|row| row[1].starts_with("priory."))
        .map(|row| (row[1].as_str(), row[4].as_str()))
        .collect();
    assert_eq!(
        outcomes,
        [
            ("priory.runner.alive", "refused"),
            ("priory.task.held", "refused"),
            ("priory.ask.posted", "refused"),
            ("priory.ask.answered", "refused"),
        ],
        "{inbox:?}"
    );
    let db = rusqlite::Connection::open(a.dir.join("priory.db")).unwrap();
    for table in ["remote_asks", "remote_submissions", "leases"] {
        let count: i64 = db
            .query_row(
                &format!("SELECT count(*) FROM {table} WHERE runner = 'c'"),
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
}

#[test]
fn a_task_action_or_its_outcome_from_a_runner_without_a_runner_file_is_refused_and_listed_nowhere()
{
    let mut a = runner("unknown-runner-task", "a", None);
    let key = "github:owner/repo#1";
    for (kind, data) in [
        (
            "priory.task.acted",
            json!({ "runner": "c", "key": key, "generation": 1, "act": "cancel", "submission": "s1" }),
        ),
        (
            "priory.task.applied",
            json!({ "runner": "c", "key": key, "generation": 1, "submission": "s1", "outcome": "applied" }),
        ),
    ] {
        a.publish(&Message::new(kind, data));
    }
    a.publish(&requested(1));

    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );

    let inbox = a.until("inbox", |rows| {
        rows.iter().any(|row| row[1] == "factory.task.requested")
    });
    let outcomes: Vec<(&str, &str)> = inbox
        .iter()
        .filter(|row| row[1].starts_with("priory."))
        .map(|row| (row[1].as_str(), row[4].as_str()))
        .collect();
    assert_eq!(
        outcomes,
        [
            ("priory.task.acted", "refused"),
            ("priory.task.applied", "refused"),
        ],
        "{inbox:?}"
    );
    let db = rusqlite::Connection::open(a.dir.join("priory.db")).unwrap();
    let count: i64 = db
        .query_row("SELECT count(*) FROM remote_task_submissions", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn an_answer_to_the_ask_of_a_runner_without_a_runner_file_is_refused() {
    let b = runner("answer-unknown", "b", None);
    let factory = b.dir.join("factory");

    let sent = b.priory(&[
        "answer",
        factory.to_str().unwrap(),
        "c:1",
        "approved",
        "--revision",
        "1",
    ]);

    assert_eq!(
        String::from_utf8_lossy(&sent.stderr),
        "priory answer: runner c has no runner file in runners/\n"
    );
    assert!(!sent.status.success());
}

#[test]
fn a_runners_task_branch_names_the_runner_since_task_ids_overlap_across_runners() {
    let mut a = runner("branch", "a", None);
    a.publish(&requested(1));
    a.start_with(
        Path::new(env!("CARGO_BIN_EXE_priory")),
        &[("PRIORY_NOW", T0)],
    );
    a.until_own_tasks(|rows| rows.first().is_some_and(|row| row[4] == "running"));

    let task = task_json(&a, "1");
    assert_eq!(task["branch"], "priory/a-1", "{task}");
    let worktree = a.dir.join("home/worktrees/owner/repo/a-1");
    assert!(worktree.is_dir(), "{}", worktree.display());
}

#[test]
fn a_copy_reopened_on_a_runner_whose_key_another_runner_owns_drops_with_the_owner_named() {
    let mut a = runner("reopen-elsewhere", "a", None);
    let mut b = runner("reopen-elsewhere", "b", Some(&a));
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[result("passed")]);
    a.publish(&requested(1));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    a.until_own_tasks(|rows| rows.first().is_some_and(|row| row[4] == "done"));
    logged(
        &a,
        "priory.task.held",
        json!({ "key": "github:owner/repo#1", "runner": "a", "hold": "ended" }),
    );
    a.crash();

    // A new request for the key goes to b, which a hears only once it is back.
    b.publish(&requested(1));
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    b.until_own_tasks(|rows| rows.len() == 1);
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    until_outcome(
        &a,
        "factory.task.requested",
        "github:owner/repo#1",
        "elsewhere",
    );
    // The comment comes after the task was done, to the second.
    std::thread::sleep(Duration::from_millis(1100));

    a.publish(
        &Message::new(
            "github.issues.comment",
            json!({ "repo": "owner/repo", "issue": 1, "actor": "ana", "body": "Still broken.",
                "url": "u", "github_id": 901 }),
        )
        .subject("owner/repo#1")
        .time(herdr_bus::Timestamp::now()),
    );

    let tasks = a.until_own_tasks(|rows| rows[0][4] == "dropped");
    assert_eq!(tasks.len(), 1, "{tasks:?}");
    let task = a.priory(&["task", &tasks[0][0], "--json"]);
    let task: serde_json::Value = serde_json::from_slice(&task.stdout).unwrap();
    assert_eq!(task["reason"], "owned by runner b", "{task}");
    // b starts its task on its own clock, so wait for it rather than read it once.
    b.until_own_tasks(|rows| rows[0][4] == "running");
}

#[test]
fn a_task_moved_twice_to_other_linear_teams_keeps_its_claim_starts_and_is_not_claimed_again() {
    let mut a = runner("team-moves", "a", None);
    let mut b = runner("team-moves", "b", Some(&a));
    a.publish(&linear_requested("ENG-7", "first"));
    a.memory(0);
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);
    logged(
        &a,
        "priory.task.held",
        json!({ "key": "linear:ENG-7", "runner": "a", "hold": "waiting" }),
    );
    b.start_with(exe, &[("PRIORY_NOW", T0)]);
    // b reads that a holds the key, so it never publishes the claim it queued at the request.
    until_outcome(&b, "priory.task.held", "linear:ENG-7", "noted");

    a.publish(&team_moved("ENG-7", "OPS-3"));
    a.publish(&team_moved("OPS-3", "SUP-9"));
    a.publish(&linear_requested("SUP-9", "later"));
    b.until("inbox", |rows| {
        rows.iter()
            .any(|row| row[1] == "factory.task.requested" && row[2] == "linear:SUP-9")
    });
    a.memory(60);

    let tasks = a.until_own_tasks(|rows| rows.first().is_some_and(|row| row[4] == "running"));
    assert_eq!(tasks[0][1], "linear:SUP-9", "{tasks:?}");
    for side in [&a, &b] {
        let db = rusqlite::Connection::open(side.dir.join("priory.db")).unwrap();
        let claims: Vec<(String, String)> = db
            .prepare("SELECT key, runner FROM claims ORDER BY key")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(claims, [("linear:SUP-9".to_owned(), "a".to_owned())]);
    }
    assert!(b.own_tasks().is_empty(), "{:?}", b.own_tasks());
}

#[test]
fn a_lead_task_runs_on_the_runner_of_the_ask_it_answers_without_a_claim_and_cannot_be_given() {
    let mut a = hands_off("lead-runner", WORKFLOW);
    for (path, content) in [
        ("factory/runners/a.toml", "platform = { os = \"linux\" }\n"),
        ("factory/runners/b.toml", "platform = { os = \"linux\" }\n"),
        ("proc/sys/kernel/hostname", "a\n"),
    ] {
        let file = a.dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.calls(&[ask()]);
    a.publish(&requested(42));
    a.start_with(exe, &[("PRIORY_NOW", T0)]);

    let lead = "priory:ask:1:1";
    a.until_own_tasks(|rows| rows.iter().any(|row| row[1] == lead && row[4] == "running"));
    let claims: Vec<serde_json::Value> = a
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 1000,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .filter(|stored| stored.message.kind == "priory.task.claimed")
        .map(|stored| stored.message.data["key"].clone())
        .collect();
    assert_eq!(
        claims,
        [json!("github:owner/repo#42")],
        "no other runner has the lead task's source, so its key stays off the log"
    );

    let factory = a.dir.join("factory");
    let given = a.priory(&["give", factory.to_str().unwrap(), lead, "b", "--force"]);
    assert_eq!(
        String::from_utf8_lossy(&given.stderr),
        "priory give: priory:ask:1:1 is a lead task, which stays on the runner of the ask it answers\n"
    );
    assert!(!given.status.success());
}
