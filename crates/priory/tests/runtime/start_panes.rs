use super::kept::{alive, hour, kept_stops, kept_workflow};
use super::*;

/// Task 1's run asleep in a kept process, in tmux session priory-1, and task 2's run live in
/// priory-2, left by a crashed daemon whose tmux calls time out after 5 seconds.
fn kept_and_live(name: &str) -> Setup {
    let mut setup = Setup::with_workflow(name, &kept_workflow());
    let settings = "name = \"demo\"\ncommand_timeout = \"5s\"\n";
    setup.cloned();
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.calls(&[hour()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.hold("hold-stop");
    setup.publish(&requested(43));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.crash();
    setup
}

/// How long the daemon takes from its start to its reply to a socket line, which it reads once
/// its start is done.
fn started_after(setup: &mut Setup) -> Duration {
    use std::io::BufRead;
    let started = Instant::now();
    setup.start();
    let todo = json!({ "todo": { "add": { "text": "After the start." } } });
    let stream = taken(setup, &todo);
    let mut reply = String::new();
    std::io::BufReader::new(&stream)
        .read_line(&mut reply)
        .unwrap();
    assert!(reply.contains("Ok"), "{reply}");
    started.elapsed()
}

#[test]
fn a_start_while_tmux_hangs_ends_no_run_and_stops_no_kept_process() {
    let mut setup = kept_and_live("hung-start");
    setup.hold("tmux-hang-panes");

    let took = started_after(&mut setup);
    setup.logged("tmux gave no answer to the start's pane checks");

    eprintln!("the start took {took:?}");
    let runs = setup.rows("runs");
    assert_eq!([&runs[0][7], &runs[1][7]], ["asleep", "-"], "{runs:?}");
    assert_eq!(kept_stops(&setup, "1"), json!([]));
    assert!(alive(&setup, "priory-1") && alive(&setup, "priory-2"));
    // One listing of 5 seconds, where each pane check cost its own 5 seconds.
    assert!(took < Duration::from_secs(10), "{took:?}");
    // Once tmux answers, the start's checks run: a pane gone in the meantime was lost with it.
    setup.tmux_out(&["kill-session", "-t", "=priory-2"]);
    setup.release("tmux-hang-panes");

    let runs = setup.until("runs", |rows| rows[1][7] != "-");
    assert_eq!(runs[1][7], "lost");
    assert!(alive(&setup, "priory-1"));
}

#[test]
fn a_start_after_the_tmux_server_died_ends_the_live_run_and_stops_the_kept_process() {
    let mut setup = kept_and_live("dead-server-start");
    setup.tmux.kill();

    setup.start();

    setup.until("runs", |rows| rows[1][7] == "lost");
    let stops = kept_stops(&setup, "1");
    assert_eq!(stops[0]["reason"], json!("pane"), "{stops}");
}

/// Waits until the daemon's log holds `text` `times` times.
fn logged_times(setup: &Setup, text: &str, times: usize) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
        if log.matches(text).count() >= times {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{text:?} not {times} times in: {log}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A daemon whose tmux calls time out after 5 seconds, with task 1's run live in priory-1.
fn live(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    let settings = "name = \"demo\"\ncommand_timeout = \"5s\"\n";
    setup.cloned();
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    setup
}

#[test]
fn a_session_killed_on_a_server_that_outlives_its_sessions_ends_its_run() {
    let setup = live("exit-empty-off");
    setup.tmux_out(&["set-option", "-g", "exit-empty", "off"]);

    setup.tmux_out(&["kill-session", "-t", "=priory-1"]);

    let runs = setup.until("runs", |rows| rows[0][7] != "-");
    assert_eq!(runs[0][7], "exited");
}

#[test]
fn a_server_killed_under_a_started_daemon_loses_its_run_once_then_blocks_it() {
    let setup = live("killed-server");

    setup.tmux(&["kill-server"]);

    let runs = setup.until("runs", |rows| rows.len() == 2);
    assert_eq!(runs[0][7], "lost");
    assert_eq!(runs[1][4], runs[0][4], "the next run resumes the session");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    setup.tmux(&["kill-server"]);

    let tasks = setup.until("tasks", |rows| rows[0][4] == "blocked");
    assert_eq!(
        tasks[0][7],
        "run 2 was lost again before it made progress: tmux session priory-1 is gone"
    );
    assert_eq!(setup.rows("runs")[1][7], "lost");
}

#[test]
fn a_server_killed_under_two_runs_loses_both() {
    let setup = live("killed-server-two");
    setup.publish(&requested(43));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);

    setup.tmux(&["kill-server"]);

    let runs = setup.until("runs", |rows| rows[0][7] != "-" && rows[1][7] != "-");
    assert_eq!([&runs[0][7], &runs[1][7]], ["lost", "lost"]);
}

#[test]
fn a_server_death_loses_every_run_on_it_though_a_restart_makes_a_new_server() {
    let setup = live("killed-server-split");
    setup.publish(&requested(43));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    // Run 1's pane check fails, so only run 2 meets the dead server, and its restart starts another.
    fs::write(setup.dir.join("fake/tmux-deny-pane"), "priory-1").unwrap();

    setup.tmux(&["kill-server"]);
    setup.until("runs", |rows| rows.len() == 3);
    setup.release("tmux-deny-pane");

    let runs = setup.until("runs", |rows| rows[0][7] != "-");
    assert_eq!([&runs[0][7], &runs[1][7]], ["lost", "lost"]);
}

#[test]
fn a_hung_tmux_starts_no_task_until_it_answers() {
    let mut setup = Setup::with_workflow("hung-admission", &kept_workflow());
    let settings = "name = \"demo\"\ncommand_timeout = \"5s\"\n";
    setup.cloned();
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.calls(&[hour()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.hold("tmux-hang-panes");

    let said = setup.priory(&["say", "1", "Wake up."]);
    assert!(said.status.success(), "{said:?}");
    setup.publish(&requested(43));

    let tasks = setup.until("tasks", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[7].starts_with("waits for tmux"))
    });
    let runs = setup.rows("runs");
    assert_eq!(runs.len(), 1, "{runs:?}\n{tasks:?}");
    assert_eq!(kept_stops(&setup, "1"), json!([]));
    setup.release("tmux-hang-panes");

    let runs = setup.until("runs", |rows| rows.len() == 3);
    assert!(runs.iter().any(|row| row[1] == "2"), "{runs:?}");
    assert_eq!(kept_stops(&setup, "1"), json!([]));
}

#[test]
fn a_prompt_taken_while_tmux_hangs_reaches_the_agent_once_tmux_answers() {
    let mut setup = Setup::new("say-while-hung");
    let settings = "name = \"demo\"\ncommand_timeout = \"5s\"\n";
    setup.cloned();
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    // Between turns, so the next pass takes the prompt.
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let idle = || -> i64 {
        db.query_row("SELECT idle FROM runs WHERE id = 1", [], |row| row.get(0))
            .unwrap()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while idle() != 1 {
        assert!(Instant::now() < deadline, "run 1 never went idle");
        std::thread::sleep(Duration::from_millis(50));
    }
    let before = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    setup.hold("tmux-hang-panes");

    let said = setup.priory(&["say", "1", "Also fix the typo."]);
    assert!(said.status.success(), "{said:?}");
    // Two passes that met the hang.
    logged_times(
        &setup,
        "timed out after",
        before.matches("timed out after").count() + 2,
    );
    setup.release("tmux-hang-panes");

    let outbox = setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    let says = typed
        .iter()
        .filter(|text| text.contains("Also fix the typo."))
        .count();
    assert_eq!(says, 1, "{typed:?}\n{outbox:?}");
}

#[test]
fn a_kept_process_with_another_kit_stops_once_tmux_answers_after_a_start_without_answer() {
    let mut setup = Setup::with_workflow("kept-kit-unanswered", &kept_workflow());
    let settings = "name = \"demo\"\ncommand_timeout = \"5s\"\n";
    setup.cloned();
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.calls(&[hour()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.crash();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute("UPDATE runs SET kit_hash = 'stale'", [])
        .unwrap();
    setup.hold("tmux-hang-panes");
    setup.start();
    setup.logged("tmux gave no answer to the start's pane checks");
    setup.release("tmux-hang-panes");

    setup.priory(&["say", "1", "Wake up."]);

    setup.until("runs", |rows| rows.len() >= 2);
    let stops = kept_stops(&setup, "1");
    assert_eq!(stops[0]["reason"], json!("kit"), "{stops}");
}

#[test]
fn a_run_whose_server_died_after_a_start_without_answer_ends_lost() {
    let mut setup = live("dead-after-unanswered");
    setup.crash();
    setup.hold("tmux-hang-panes");
    setup.start();
    setup.logged("tmux gave no answer to the start's pane checks");

    setup.tmux(&["kill-server"]);
    // The start's next check meets the server mid-exit; the tick's own check then finds no server.
    setup.hold("tmux-dying");
    setup.release("tmux-hang-panes");

    let runs = setup.until("runs", |rows| rows[0][7] != "-");
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    assert_eq!(runs[0][7], "lost", "{log}");
}

#[test]
fn a_tick_that_meets_a_hung_tmux_checks_no_other_pane() {
    let setup = live("hung-tick");
    setup.publish(&requested(43));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let calls = setup.dir.join("fake/tmux-calls.log");
    let before = fs::read_to_string(&calls).unwrap().lines().count();
    // Every tmux call since the hang, in order.
    let called = || -> Vec<String> {
        let listed = fs::read_to_string(&calls).unwrap();
        listed.lines().skip(before).map(str::to_owned).collect()
    };
    let run_1 = |call: &String| call.contains("list-panes -s -t =priory-1: -F #{pane_id}");
    setup.hold("tmux-hang-panes");

    // A tick in flight may meet the hang past run 1, so its next tick is the one to watch.
    let deadline = Instant::now() + Duration::from_secs(60);
    while called().iter().filter(|call| run_1(call)).count() < 3 {
        assert!(
            Instant::now() < deadline,
            "the ticks never checked run 1 three times"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.release("tmux-hang-panes");

    let called = called();
    let second = called
        .iter()
        .enumerate()
        .filter(|(_, call)| run_1(call))
        .nth(1);
    let after: Vec<_> = called[second.unwrap().0 + 1..]
        .iter()
        .take_while(|call| !run_1(call))
        .collect();
    assert!(after.is_empty(), "{called:#?}");
}

#[test]
fn a_run_that_works_through_a_hung_tmux_is_not_taken_for_stalled() {
    let mut setup = stalls("hung-stall", WORKFLOW);
    let settings =
        "name = \"demo\"\nhandler = \"implementer\"\nstalled = \"2s\"\ncommand_timeout = \"3s\"\n";
    setup.cloned();
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.answers(&[json!({ "action": "restart", "why": "wedged" })]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    let pane = setup.tmux_out(&["list-panes", "-s", "-t", "=priory-1:", "-F", "#{pane_id}"]);
    let log = || fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    let hung = log().matches("tmux gave no answer").count();
    setup.hold("tmux-hang-panes");

    // The agent keeps drawing through three ticks that meet the hang.
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut drawn = 0;
    while log().matches("tmux gave no answer").count() < hung + 3 {
        assert!(Instant::now() < deadline, "the ticks never met the hang");
        drawn += 1;
        setup.shows(pane.trim(), &format!("working {drawn}"));
        std::thread::sleep(Duration::from_millis(200));
    }
    setup.release("tmux-hang-panes");

    let runs = setup.rows("runs");
    assert_eq!(runs[0][7], "-", "{runs:?}\n{}", log());
    assert!(setup.handled().is_empty(), "{:?}", setup.handled());
}

#[test]
fn a_start_after_a_hung_start_reads_no_pane_until_tmux_answers() {
    let mut setup = live("hung-reads");
    setup.publish(&requested(43));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.crash();
    let calls = setup.dir.join("fake/tmux-calls.log");
    fs::remove_file(&calls).unwrap();
    setup.hold("tmux-hang-panes");
    setup.start();
    let listings = || {
        let listed = fs::read_to_string(&calls).unwrap_or_default();
        listed
            .lines()
            .filter(|line| line.contains("list-panes -a"))
            .count()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while listings() < 3 {
        assert!(
            Instant::now() < deadline,
            "the start's checks were never asked three times"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.release("tmux-hang-panes");

    // Every tmux call from the start's first listing to its third, the ticks' own reads among them.
    let listed = fs::read_to_string(&calls).unwrap();
    let calls: Vec<_> = listed.lines().collect();
    let listing: Vec<_> = (0..calls.len())
        .filter(|at| calls[*at].contains("list-panes -a"))
        .collect();
    let others: Vec<_> = calls[listing[0]..listing[2]]
        .iter()
        .filter(|line| !line.contains("list-panes -a"))
        .collect();
    assert!(others.is_empty(), "{others:#?}");
}

#[test]
fn a_start_whose_session_tmux_makes_late_leaves_no_agent_behind_its_failed_run() {
    let mut setup = Setup::new("late-session");
    let settings = "name = \"demo\"\ncommand_timeout = \"3s\"\n";
    setup.cloned();
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    // Its start's checks ran, so the next tmux call that meets the late session is the task's.
    started_after(&mut setup);
    fs::write(setup.dir.join("fake/tmux-late-session"), "").unwrap();

    setup.publish(&requested(42));
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "blocked");
    late_made(&setup);

    setup.gone("priory-1");
}

/// Waits until the fake tmux made the late session, and checks that it made it.
fn late_made(setup: &Setup) {
    let made = setup.dir.join("fake/late-made.log");
    let deadline = Instant::now() + Duration::from_secs(60);
    while !made.exists() {
        assert!(
            Instant::now() < deadline,
            "tmux never made the late session"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let error = fs::read_to_string(setup.dir.join("fake/late-made.err")).unwrap_or_default();
    assert_eq!(fs::read_to_string(&made).unwrap().trim(), "0", "{error}");
}

/// A daemon whose tmux calls time out after 3 seconds, past its start's checks, with no run yet.
fn answered(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    let settings = "name = \"demo\"\ncommand_timeout = \"3s\"\n";
    setup.cloned();
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    started_after(&mut setup);
    setup
}

#[test]
fn a_start_whose_new_session_client_a_signal_killed_leaves_no_agent_behind_its_failed_run() {
    let setup = answered("late-killed");
    fs::write(setup.dir.join("fake/tmux-late-killed"), "").unwrap();

    setup.publish(&requested(42));
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "blocked");
    late_made(&setup);

    setup.gone("priory-1");
}

#[test]
fn a_late_session_whose_first_kill_got_no_answer_is_killed_on_a_later_tick() {
    let setup = answered("late-kill-hangs");
    fs::write(setup.dir.join("fake/tmux-late-session"), "").unwrap();
    fs::write(setup.dir.join("fake/tmux-hang-kill"), "").unwrap();

    setup.publish(&requested(42));
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "blocked");
    late_made(&setup);

    // A command timeout of 5 s leaves the session alone for a minute after its kill hung.
    setup.gone_within("priory-1", 120);
    assert!(!setup.dir.join("fake/tmux-hang-kill").exists());
}

/// A shared implementer whose task 1 is done, its run's session gone and its context past
/// `idleCompactAt`, under a daemon whose tmux calls time out after 3 seconds.
fn done_and_shared(name: &str) -> Setup {
    let mut setup = idle_compacted(name);
    let settings = "name = \"demo\"\ncommand_timeout = \"3s\"\n";
    setup.cloned();
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.contexts(&[6000]);
    setup.calls(&[result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| rows.len() == 1 && rows[0][4] == "done");
    setup.gone("priory-1");
    setup
}

#[test]
fn an_idle_compaction_whose_session_tmux_makes_late_leaves_no_agent_behind() {
    let setup = done_and_shared("late-compaction");
    fs::write(setup.dir.join("fake/tmux-late-session"), "").unwrap();

    setup.idle_for(56);
    setup.logged("compacting priory-idle-implementer");
    late_made(&setup);

    setup.gone("priory-idle-implementer");
}

#[test]
fn a_tick_that_meets_a_hung_tmux_starts_no_idle_compaction() {
    let mut setup = done_and_shared("hung-compaction");
    setup.crash();
    let calls = setup.dir.join("fake/tmux-calls.log");
    fs::remove_file(&calls).unwrap();
    let log = || fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    let hung = log().matches("so this tick asks it nothing more").count();
    setup.hold("tmux-hang-panes");
    setup.idle_for(56);

    setup.start();
    logged_times(&setup, "so this tick asks it nothing more", hung + 3);
    let calls = fs::read_to_string(&calls).unwrap();
    setup.release("tmux-hang-panes");

    assert!(!calls.contains("new-session"), "{calls}");
    // Once tmux answers, the compaction begins; its worktree may be swept by then.
    let begun = || -> i64 {
        let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
        let count = "SELECT count(*) FROM idle_compactions";
        db.query_row(count, [], |row| row.get(0)).unwrap()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while begun() == 0 {
        assert!(Instant::now() < deadline, "no compaction began");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn a_cloud_task_waits_for_a_hung_tmux_before_it_starts() {
    let mut setup = cloud("hung-cloud", CLOUD);
    setup.settings(&format!("command_timeout = \"3s\"\n{CLOUD_ON}"));
    setup.cloned();
    setup.hold("tmux-hang-panes");
    setup.start();

    setup.request_with_issue();

    setup.until("tasks", |rows| {
        rows.len() == 1 && rows[0][7].starts_with("waits for tmux")
    });
    assert!(setup.rows("runs").is_empty(), "{:?}", setup.rows("runs"));
    assert!(setup.cloud_prompts().is_empty());
    setup.release("tmux-hang-panes");

    setup.until("runs", |rows| rows.len() == 1);
}

#[test]
fn a_run_whose_pane_read_fails_holds_back_no_other_runs_stall() {
    let mut setup = stalls("denied-stall", WORKFLOW);
    let settings = "name = \"demo\"\nhandler = \"implementer\"\nstalled = \"4s\"\n";
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.answers(&[json!({ "action": "nudge", "text": "Go on." })]);
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);
    fs::write(setup.dir.join("fake/tmux-deny-pane"), "priory-1").unwrap();

    setup.publish(&requested(43));

    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup
        .handler_records()
        .iter()
        .any(|record| record["data"]["run"] == "2")
    {
        assert!(
            Instant::now() < deadline,
            "run 2 never got a handler call: {:?}",
            setup.handler_records()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn a_kept_task_tmux_answers_with_an_error_waits_and_holds_back_no_other_task() {
    let mut setup = Setup::with_workflow("denied-kept", &kept_workflow());
    setup.calls(&[hour()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    fs::write(setup.dir.join("fake/tmux-deny-pane"), "priory-1").unwrap();

    let said = setup.priory(&["say", "1", "Wake up."]);
    assert!(said.status.success(), "{said:?}");
    setup.publish(&requested(43));

    // The tick returns, and the task behind the kept one starts.
    let runs = setup.until("runs", |rows| rows.iter().any(|row| row[1] == "2"));
    let reason = "waits for tmux to answer whether its kept process lives";
    setup.until("tasks", |rows| rows[0][7] == reason);
    assert_eq!(runs.len(), 2, "{runs:?}");
    assert_eq!(kept_stops(&setup, "1"), json!([]));
    fs::remove_file(setup.dir.join("fake/tmux-deny-pane")).unwrap();

    let runs = setup.until("runs", |rows| rows.len() == 3);
    assert!(
        runs.iter().filter(|row| row[1] == "1").count() == 2,
        "{runs:?}"
    );
    assert_eq!(kept_stops(&setup, "1"), json!([]));
}

#[test]
fn a_kill_that_got_no_answer_is_made_on_a_later_tick() {
    let setup = live("hung-kill");
    setup.hold("tmux-hang-kill");

    person(&setup, "cancel", &["1"]);

    // A command timeout of 5 s leaves the session alone for a minute after its kill hung.
    setup.gone_within("priory-1", 120);
    assert!(!setup.dir.join("fake/tmux-hang-kill").exists());
}

/// Kills the agent of priory-1, and waits until tmux lists its pane dead, as `remain-on-exit` keeps it.
fn quit_to_a_dead_pane(setup: &Setup) {
    setup.quit("priory-1");
    let dead = || setup.tmux_out(&["display-message", "-p", "-t", "=priory-1:", "#{pane_dead}"]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while dead().trim() != "1" {
        assert!(Instant::now() < deadline, "the agent's pane never died");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn an_agent_that_quit_while_the_daemon_was_down_ends_exited_at_the_start() {
    let mut setup = live("quit-while-down");
    setup.crash();
    quit_to_a_dead_pane(&setup);

    setup.start();

    let runs = setup.until("runs", |rows| rows[0][7] != "-");
    assert_eq!(runs[0][7], "exited", "{runs:?}");
}

#[test]
fn an_agent_that_died_before_its_session_start_while_the_daemon_was_down_is_lost() {
    let mut setup = Setup::new("silent-while-down");
    setup.hold("silent");
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !setup
        .tmux(&["has-session", "-t", "=priory-1"])
        .status
        .success()
    {
        assert!(Instant::now() < deadline, "the run's session never started");
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.crash();
    quit_to_a_dead_pane(&setup);

    setup.start();

    let runs = setup.until("runs", |rows| rows[0][7] != "-");
    assert_eq!(runs[0][7], "lost", "{runs:?}");
}

/// Task 1's run, whose agent made the tool call `call` and quit while the daemon was down.
fn called_then_quit(name: &str, call: serde_json::Value) -> Setup {
    let mut setup = Setup::new(name);
    setup.hold("hold-stop");
    setup.calls(&[call]);
    setup.publish(&requested(42));
    setup.start();
    setup.written("fake/tools.log");
    setup.crash();
    quit_to_a_dead_pane(&setup);
    setup
}

#[test]
fn a_wait_whose_event_came_while_its_agent_and_the_daemon_were_down_settles_and_wakes() {
    let mut setup = called_then_quit("wait-while-down", wait(on_pull_7("review")));
    setup.publish(&on_pull(
        "github.pull_request_review.submitted",
        json!({ "state": "approved", "actor": "ana", "github_id": 300 }),
    ));

    setup.start();

    let runs = setup.until("runs", |rows| rows.len() == 2);
    assert_eq!(runs[0][7], "asleep", "{runs:?}");
}

#[test]
fn an_ask_its_agent_stored_before_it_quit_while_the_daemon_was_down_settles_and_its_answer_wakes() {
    let mut setup = called_then_quit("ask-while-down", ask());

    setup.start();

    let runs = setup.until("runs", |rows| rows[0][7] != "-");
    assert_eq!(runs[0][7], "asleep", "{runs:?}");
    let answered = setup.priory(&["answer", "1", "sqlite", "--revision", "1"]);
    assert!(answered.status.success(), "{answered:?}");
    setup.until("runs", |rows| rows.len() == 2);
}

#[test]
fn a_kill_that_never_answers_holds_back_no_other_task_or_say() {
    let setup = live("kill-never-answers");
    fs::write(setup.dir.join("fake/tmux-hang-kill-of"), "priory-1").unwrap();
    person(&setup, "cancel", &["1"]);

    setup.publish(&requested(43));

    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[2] == "2" && row[3] == "confirmed")
    });
    // Run 2 ends its turn, so the say goes to an idle agent.
    setup.release("hold-stop");
    let said = setup.priory(&["say", "2", "Also fix the typo in the README."]);
    assert!(said.status.success(), "{said:?}");
    setup.until("outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("README") && row[3] == "confirmed")
    });
}

/// Waits until task `task`'s first prompt is confirmed, and checks that the task never blocked on
/// the kill that tmux stalled.
fn started_after_the_stall(setup: &Setup, task: &str) {
    let outbox = setup.within(150, "outbox", |rows| {
        rows.iter()
            .any(|row| row[1] == task && row[3] == "confirmed")
    });
    let tasks = setup.rows("tasks");
    assert!(
        tasks.iter().all(|row| row[4] != "blocked"),
        "{tasks:?}\n{outbox:?}"
    );
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(!log.contains("may still run in tmux session"), "{log}");
}

#[test]
fn a_new_task_whose_first_kill_met_a_stalled_tmux_starts_once_tmux_answers() {
    let mut setup = Setup::new("stall-at-new-kill");
    setup.hold("hold-stop");
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 1);

    fs::write(setup.dir.join("fake/tmux-stop-at-kill"), "").unwrap();
    setup.publish(&requested(43));

    started_after_the_stall(&setup, "2");
}

#[test]
fn a_crashed_run_whose_kill_met_a_stalled_tmux_starts_again_once_tmux_answers() {
    let setup = live("stall-at-crashed-kill");
    // A session of another task keeps the server up once the agent's session is gone.
    setup.tmux_out(&["new-session", "-d", "-s", "other"]);
    // The repair starts the task again, and that start's kill, the first once the session is gone, meets the stall.
    fs::write(setup.dir.join("fake/tmux-stop-at-kill"), "priory-1").unwrap();
    setup.quit("priory-1");
    let runs = setup.until("runs", |rows| rows[0][7] != "-");
    assert_eq!(runs[0][7], "exited", "{runs:?}");
    setup.gone("priory-1");

    setup.within(150, "runs", |rows| rows.len() >= 2);
    assert!(!setup.dir.join("fake/tmux-stop-at-kill").exists());
    started_after_the_stall(&setup, "1");
}
