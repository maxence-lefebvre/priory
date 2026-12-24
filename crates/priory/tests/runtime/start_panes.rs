use super::kept::{alive, hour, kept_stops, kept_workflow};
use super::*;

/// Task 1's run asleep in a kept process, in tmux session priory-1, and task 2's run live in
/// priory-2, left by a crashed daemon whose tmux calls time out after 5 seconds.
fn kept_and_live(name: &str) -> Setup {
    let mut setup = Setup::with_workflow(name, &kept_workflow());
    let settings = "name = \"demo\"\ncommand_timeout = \"5s\"\n";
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
fn a_kept_task_whose_pane_gives_no_answer_holds_back_no_other_task() {
    let mut setup = Setup::with_workflow("kept-unanswered", &kept_workflow());
    let settings = "name = \"demo\"\ncommand_timeout = \"5s\"\n";
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.calls(&[hour()]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.hold("tmux-hang-panes");

    let said = setup.priory(&["say", "1", "Wake up."]);
    assert!(said.status.success(), "{said:?}");
    setup.publish(&requested(43));

    let runs = setup.until("runs", |rows| rows.iter().any(|row| row[1] == "2"));
    assert_eq!(runs[0][7], "asleep", "{runs:?}");
    assert_eq!(kept_stops(&setup, "1"), json!([]));
    setup.release("tmux-hang-panes");
}

#[test]
fn a_prompt_taken_while_tmux_hangs_reaches_the_agent_once_tmux_answers() {
    let mut setup = Setup::new("say-while-hung");
    let settings = "name = \"demo\"\ncommand_timeout = \"5s\"\n";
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
    setup.release("tmux-hang-panes");

    let runs = setup.until("runs", |rows| rows[0][7] != "-");
    assert_eq!(runs[0][7], "lost");
}

#[test]
fn a_tick_that_meets_a_hung_tmux_checks_no_other_pane() {
    let setup = live("hung-tick");
    setup.publish(&requested(43));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let calls = setup.dir.join("fake/tmux-calls.log");
    let before = fs::read_to_string(&calls).unwrap().lines().count();
    // The sessions of the pane checks since the hang, in order.
    let checked = || -> Vec<String> {
        let listed = fs::read_to_string(&calls).unwrap();
        listed
            .lines()
            .skip(before)
            .filter(|line| line.contains(" -F #{pane_id} "))
            .filter_map(|line| line.split_once("list-panes -s -t =")?.1.split_once(':'))
            .map(|(session, _)| session.to_owned())
            .collect()
    };
    let runs_1 = |checked: &[String]| checked.iter().filter(|s| *s == "priory-1").count();
    setup.hold("tmux-hang-panes");

    // A tick in flight may meet the hang past run 1, so its next tick is the one to watch.
    let deadline = Instant::now() + Duration::from_secs(60);
    while runs_1(&checked()) < 3 {
        assert!(
            Instant::now() < deadline,
            "the ticks never checked run 1 three times"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    setup.release("tmux-hang-panes");

    let checked = checked();
    let second = checked
        .iter()
        .enumerate()
        .filter(|(_, s)| *s == "priory-1")
        .nth(1);
    let after: Vec<_> = checked[second.unwrap().0 + 1..]
        .iter()
        .take_while(|s| *s != "priory-1")
        .collect();
    assert!(after.is_empty(), "{checked:?}");
}
