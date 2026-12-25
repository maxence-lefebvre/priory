use super::*;

/// An idle run of task 1, whose tmux calls time out after `timeout`, and a say for it, typed while
/// tmux hangs on `hang`.
fn say_while_tmux_hangs(name: &str, timeout: &str, hang: &str) -> Setup {
    let mut setup = Setup::new(name);
    let settings = format!("name = \"demo\"\ncommand_timeout = \"{timeout}\"\n");
    setup.cloned();
    fs::write(setup.dir.join("factory/factory.toml"), settings).unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.hold(hang);
    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);
    assert!(said.status.success(), "{said:?}");
    setup
}

/// Waits until the desk lists the say as held back because tmux cannot read the agent's pane.
fn unread_on_the_desk(setup: &Setup) {
    let deadline = Instant::now() + Duration::from_secs(90);
    while !desk(setup, &[]).iter().any(|row| {
        row[1] == "prompt"
            && row.iter().any(|cell| {
                cell.contains("tmux cannot read the agent's pane") && cell.contains("README")
            })
    }) {
        assert!(
            Instant::now() < deadline,
            "the desk never named the wait: {:?}",
            desk(setup, &[])
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn captures(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("fake/tmux-calls.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(" capture-pane "))
        .count()
}

#[test]
fn a_capture_that_hangs_holds_the_loop_for_the_loop_timeout_once_and_the_desk_names_the_wait() {
    let setup = say_while_tmux_hangs("hung-capture", "20m", "tmux-hang-capture");

    setup.logged("tmux cannot read its pane");
    let hung = captures(&setup);
    unread_on_the_desk(&setup);

    assert_eq!(
        captures(&setup),
        hung,
        "a later tick read the hung pane again"
    );
    let outbox = setup.rows("outbox");
    let say = outbox.iter().find(|row| row[4].contains("README")).unwrap();
    assert_eq!(say[3], "queued", "{outbox:?}");
}

#[test]
fn a_listing_that_hangs_holds_the_say_back_and_the_desk_names_the_wait() {
    let setup = say_while_tmux_hangs("hung-listing", "5s", "tmux-hang-panes");

    unread_on_the_desk(&setup);

    let outbox = setup.rows("outbox");
    let say = outbox.iter().find(|row| row[4].contains("README")).unwrap();
    assert_eq!(say[3], "queued", "{outbox:?}");
}

#[test]
fn a_listing_that_hangs_holds_the_tick_for_the_loop_timeout_not_the_command_timeout() {
    let setup = say_while_tmux_hangs("hung-listing-long", "20m", "tmux-hang-panes");

    // The loop timeout is 30 s; the command timeout of 20 minutes would outlast the wait.
    unread_on_the_desk(&setup);
}

/// How many `paste-buffer` calls the fake tmux logged.
fn pastes(setup: &Setup) -> usize {
    fs::read_to_string(setup.dir.join("fake/tmux-calls.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(" paste-buffer "))
        .count()
}

/// The say's row of `priory outbox`.
fn say(setup: &Setup) -> Vec<String> {
    let outbox = setup.rows("outbox");
    outbox
        .into_iter()
        .find(|row| row[4].contains("README"))
        .expect("the say is in the outbox")
}

#[test]
fn a_paste_tmux_refused_goes_back_to_the_queue_and_is_typed_once() {
    let setup = say_while_tmux_hangs("refused-paste", "5s", "tmux-fail-paste");

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);

    setup.logged("goes back to the queue, as typing into priory-1 failed");
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert_eq!(log.matches("goes back to the queue").count(), 1, "{log}");
    let typed = setup.typed();
    assert_eq!(typed.len(), 3, "{typed:?}");
    assert!(typed[2].starts_with("A person says: Also fix the typo in the README.\n"));
}

#[test]
fn a_paste_that_timed_out_after_tmux_took_it_is_uncertain_and_never_typed_again() {
    let mut setup = Setup::new("hung-paste");
    setup.bound_commands();
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let before = pastes(&setup);
    setup.hold("tmux-hang-paste");

    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);

    assert!(said.status.success(), "{said:?}");
    setup.logged("is uncertain, as typing into priory-1 failed");
    assert_eq!(say(&setup)[3], "uncertain");
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(pastes(&setup), before + 1, "the say was pasted again");
    assert_eq!(say(&setup)[3], "uncertain");
}

/// Stops the test's tmux server, as a loaded machine stalls it, until dropped.
struct Stalled(String);

impl Stalled {
    fn new(setup: &Setup) -> Self {
        let pid = setup.tmux_out(&["display-message", "-p", "#{pid}"]);
        let stalled = Stalled(pid.trim().to_owned());
        assert!(stalled.signal("-STOP"));
        stalled
    }

    fn signal(&self, signal: &str) -> bool {
        let sent = harness::command("kill").args([signal, &self.0]).status();
        sent.unwrap().success()
    }
}

impl Drop for Stalled {
    fn drop(&mut self) {
        self.signal("-CONT");
    }
}

/// A say to task 1's run, pasted and pressed with its submit held, and then a stalled tmux server.
/// `bounded` sets a command timeout of 5 s, else the default.
fn pasted_then_stalled(name: &str, bounded: bool) -> (Setup, Stalled) {
    let mut setup = Setup::new(name);
    if bounded {
        setup.bound_commands();
    }
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    setup.hold("hold-submit");
    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);
    assert!(said.status.success(), "{said:?}");
    // The fake holds the submit once Enter came, so the say is pasted and pressed.
    let pending = || fs::read_to_string(setup.dir.join("fake/pending")).unwrap_or_default();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !pending().contains("README") {
        assert!(Instant::now() < deadline, "the say was never pasted");
        std::thread::sleep(Duration::from_millis(50));
    }
    let stalled = Stalled::new(&setup);
    (setup, stalled)
}

#[test]
fn a_tmux_that_stalls_past_the_failing_minute_leaves_a_pasted_prompt_waiting_for_its_submit() {
    let (setup, stalled) = pasted_then_stalled("stalled-enter", false);

    std::thread::sleep(Duration::from_secs(150));
    assert_eq!(say(&setup)[3], "attempted", "the stall gave the say up");
    drop(stalled);

    setup.release("hold-submit");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    assert!(!log.contains("is uncertain"), "{log}");
}

#[test]
fn a_tmux_that_stays_silent_past_the_command_timeout_and_a_minute_makes_the_prompt_uncertain() {
    let (setup, _stalled) = pasted_then_stalled("silent-enter", true);

    setup.within(150, "outbox", |rows| {
        rows.iter()
            .any(|row| row[4].contains("README") && row[3] == "uncertain")
    });

    setup.logged("tmux gave no answer for 60s while it waited to be submitted");
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap();
    let uncertain: Vec<_> = log
        .lines()
        .filter(|line| line.contains("is uncertain"))
        .collect();
    let say = &say(&setup)[0];
    assert!(
        uncertain
            .iter()
            .all(|line| line.contains(&format!("prompt {say} "))),
        "a confirmed prompt was logged as uncertain: {uncertain:?}"
    );
    let desk = desk(&setup, &[]);
    assert!(
        desk.iter()
            .any(|row| row[1] == "prompt" && row.iter().any(|cell| cell.contains("README"))),
        "{desk:?}"
    );
}
