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
    // The ticks check the live run's pane into the hang too.
    std::thread::sleep(Duration::from_secs(12));
    setup.release("tmux-hang-panes");
    std::thread::sleep(Duration::from_secs(3));

    eprintln!("the start took {took:?}");
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    let runs = setup.rows("runs");
    assert_eq!(
        [&runs[0][7], &runs[1][7]],
        ["asleep", "-"],
        "{runs:?}\n{log}"
    );
    assert_eq!(kept_stops(&setup, "1"), json!([]), "{log}");
    assert!(alive(&setup, "priory-1") && alive(&setup, "priory-2"));
    // One listing of 5 seconds, where each pane check cost its own 5 seconds.
    assert!(took < Duration::from_secs(10), "{took:?}");

    setup.tmux_out(&["kill-session", "-t", "=priory-2"]);

    setup.until("runs", |rows| rows[1][7] != "-");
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
