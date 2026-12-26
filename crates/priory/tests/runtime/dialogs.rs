use super::*;

/// Claude Code 2.1.358's offer to resume an old, large session from a summary, below the rule it
/// draws above a dialog.
const RESUME: &str = "\u{2500}\u{2500}\u{2500}\u{2500}\nThis session is 1h 15m old and 335.2k tokens.\nResuming the full session uses a lot of your usage limits. Resuming from a summary uses less.\n\u{276f} 1. Resume from summary (instant, recommended)\n  2. Resume full session as-is\n  3. Don't ask again\nenter to confirm \u{b7} esc to cancel\n";

/// Claude Code 2.1.357's offer to install an LSP plugin, below its rule, which Priory never answers.
const LSP: &str = "\u{2500}\u{2500}\u{2500}\u{2500}\nInstall this LSP plugin?\n\u{276f} 1. Not now\n  2. Install\nenter to confirm \u{b7} esc to cancel\n";

/// A run of a factory with `settings` whose pane shows `panel` after its second turn, closed by
/// any of its digits, and a say for it.
fn say_into(name: &str, settings: &str, panel: &str) -> Setup {
    let setup = shown(name, settings, panel);
    say(&setup);
    setup
}

/// A run of a factory with `settings` whose pane shows `panel` after its second turn.
fn shown(name: &str, settings: &str, panel: &str) -> Setup {
    let mut setup = Setup::new(name);
    fs::write(
        setup.dir.join("factory/factory.toml"),
        format!("name = \"demo\"\n{settings}"),
    )
    .unwrap();
    fs::write(setup.dir.join("fake/panel-2"), panel).unwrap();
    fs::write(setup.dir.join("fake/panel-2.keys"), "1\n2\n3\n").unwrap();
    setup.publish(&requested(42));
    setup.start();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    std::thread::sleep(Duration::from_secs(2));
    setup
}

fn say(setup: &Setup) {
    let said = setup.priory(&["say", "1", "Also fix the typo in the README."]);
    assert!(said.status.success(), "{said:?}");
}

fn keys(setup: &Setup) -> String {
    fs::read_to_string(setup.dir.join("fake/keys.log")).unwrap_or_default()
}

#[test]
fn the_offer_to_resume_from_a_summary_gets_the_summary_key_and_the_say_lands() {
    let setup = say_into("dialog-resume-summary", "", RESUME);

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);

    assert_eq!(keys(&setup), "key 1\n");
    assert!(setup.typed().iter().any(|typed| typed.contains("README")));
    let resumed = traced(&setup, "factory.context.resumed");
    assert_eq!(resumed.len(), 1, "{resumed:?}");
    assert_eq!(resumed[0]["data"]["choice"], "summary");
}

#[test]
fn a_factory_that_resumes_in_full_gets_the_full_key() {
    let setup = say_into(
        "dialog-resume-full",
        "[sessions]\nresume = \"full\"\n",
        RESUME,
    );

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);

    assert_eq!(keys(&setup), "key 2\n");
}

#[test]
fn another_dialog_gets_no_key_and_past_the_timeout_its_run_ends_and_its_task_blocks() {
    let setup = say_into(
        "dialog-timeout",
        "[sessions]\ndialog_timeout = \"3s\"\n",
        LSP,
    );

    let tasks = setup.until("tasks", |rows| with(rows, 4, "blocked") == 1);

    assert!(
        tasks[0].iter().any(
            |cell| cell.contains("a dialog asked \"Install this LSP plugin?\"")
                && cell.contains("resume the task")
        ),
        "{tasks:?}"
    );
    assert_eq!(keys(&setup), "", "a key went into the dialog");
    let outbox = setup.rows("outbox");
    let say = outbox.iter().find(|row| row[4].contains("README")).unwrap();
    assert_eq!(say[3], "queued", "{outbox:?}");
    setup.gone("priory-1");
}

#[test]
fn a_dialog_a_person_watches_keeps_its_run_past_the_timeout() {
    let setup = shown(
        "dialog-watched",
        "[sessions]\ndialog_timeout = \"3s\"\n",
        RESUME,
    );
    let mut client = setup
        .command("tmux")
        .args(["-C", "attach-session", "-t", "=priory-1"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_secs(1));
    say(&setup);
    setup.logged("its pane shows a dialog");

    std::thread::sleep(Duration::from_secs(8));

    assert_eq!(setup.rows("tasks")[0][4], "running");
    assert_eq!(keys(&setup), "", "a key went in while a person watched");
    client.kill().unwrap();
    client.wait().unwrap();
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    assert_eq!(keys(&setup), "key 1\n");
}
