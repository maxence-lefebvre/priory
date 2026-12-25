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
