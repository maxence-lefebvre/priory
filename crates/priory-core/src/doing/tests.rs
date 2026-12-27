use super::*;
use priory_factory::factory::Factory;
use proptest::prelude::*;
use std::io::Write;

const TOKEN: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";

fn shell(command: &str) -> Option<String> {
    words::tool(&Act::Shell(command.to_owned()), None).and_then(|said| text::tool(&said, &[]))
}

#[test]
fn a_shell_call_names_only_its_program_and_subcommand() {
    for (command, said) in [
        ("cargo test --lib doing", "Running `cargo test`"),
        ("cd crates/x && git push origin HEAD", "Running `git push`"),
        ("ls -la /etc", "Running `ls`"),
        ("cargo +nightly build", "Running `cargo`"),
        ("bash -c 'echo hunter2'", "Running `echo`"),
        ("$(printf rm) -rf x", "Running `printf`"),
        ("TOKEN=x", "Running a command"),
    ] {
        assert_eq!(shell(command).as_deref(), Some(said), "{command}");
    }
}

#[test]
fn no_secret_form_in_a_shell_call_leaves_the_machine() {
    for (command, secret) in [
        (format!("gh pr create --body {TOKEN}"), TOKEN),
        (
            "git push https://me:hunter2pass@github.com/o/r".to_owned(),
            "hunter2pass",
        ),
        (
            "curl -H 'Authorization: Bearer s3cr3tvalue' https://api.example.com".to_owned(),
            "s3cr3tvalue",
        ),
        ("API_TOKEN=s3cr3tvalue cargo run".to_owned(), "s3cr3tvalue"),
        (
            "export API_TOKEN=s3cr3tvalue; make deploy".to_owned(),
            "s3cr3tvalue",
        ),
        (
            "env PASSWORD=s3cr3tvalue ./run.sh".to_owned(),
            "s3cr3tvalue",
        ),
        ("docker login -p s3cr3tvalue".to_owned(), "s3cr3tvalue"),
        ("echo s3cr3tvalue".to_owned(), "s3cr3tvalue"),
    ] {
        let said = shell(&command).unwrap();
        assert!(!said.contains(secret), "{command} said {said}");
    }
}

#[test]
fn no_secret_form_in_a_message_leaves_the_machine() {
    let exact = vec!["exact-value-of-a-secret".to_owned()];
    for (message, secret) in [
        (format!("I set the token to {TOKEN} now."), TOKEN),
        (
            "Pushed to https://me:hunter2pass@github.com/o/r for you.".to_owned(),
            "hunter2pass",
        ),
        (
            "Sent Authorization: Bearer s3cr3tvalue to the API.".to_owned(),
            "s3cr3tvalue",
        ),
        (
            "Sent authorization=token s3cr3tvalue to the API.".to_owned(),
            "s3cr3tvalue",
        ),
        (
            "Called it with a bearer s3cr3tvalue123 header.".to_owned(),
            "s3cr3tvalue123",
        ),
        (
            "Ran GITHUB_TOKEN=s3cr3tvalue cargo test.".to_owned(),
            "s3cr3tvalue",
        ),
        (
            "Ran it with --password s3cr3tvalue twice.".to_owned(),
            "s3cr3tvalue",
        ),
        (
            "The key is exact-value-of-a-secret here.".to_owned(),
            "exact-value-of-a-secret",
        ),
    ] {
        let said = text::message(&message, &exact).unwrap();
        assert!(!said.contains(secret), "{message} said {said}");
        assert!(said.contains("[redacted]"), "{said}");
    }
}

#[test]
fn a_secret_across_the_cut_is_hidden_before_the_cut() {
    let message = format!("{}{TOKEN} and the rest.", "word ".repeat(26));
    let said = text::message(&message, &[]).unwrap();
    assert!(!said.contains("ghp_"), "{said}");
    assert!(said.chars().count() <= text::LONGEST, "{said}");
}

#[test]
fn a_message_reads_as_its_first_sentence_on_one_line_with_no_control_character() {
    let message = "\x1b[31mFixed\x1b[0m the \u{202E}parser\u{2066}\x00\nfor real\x07. Then tests.";
    assert_eq!(
        text::message(message, &[]).as_deref(),
        Some("Fixed the parser for real.")
    );
    let osc = "See \x1b]8;;https://x.test\x07the link\x1b]8;;\x07 now";
    assert_eq!(text::message(osc, &[]).as_deref(), Some("See the link now"));
    assert_eq!(text::message(" \n\t\u{200B} ", &[]), None);
    let long = "a".repeat(400);
    assert_eq!(
        text::message(&long, &[]).unwrap().chars().count(),
        text::LONGEST
    );
}

#[test]
fn a_file_shows_inside_the_worktree_and_only_its_name_outside() {
    let worktree = Some(Path::new("/w/task"));
    let file = |path: &str| words::tool(&Act::File("edit", path.to_owned()), worktree).unwrap();
    assert_eq!(file("/w/task/src/serve.rs"), "Editing `src/serve.rs`");
    assert_eq!(file("/home/me/.ssh/config"), "Editing `config`");
    assert_eq!(file("src/lib.rs"), "Editing `src/lib.rs`");
    assert_eq!(file("../other/secret.txt"), "Editing `secret.txt`");
    let read = words::tool(&Act::File("read", "/w/task/docs/prd.md".into()), worktree);
    assert_eq!(read.as_deref(), Some("Reading `docs/prd.md`"));
    let tool = |name: &str| words::tool(&Act::Tool(name.to_owned()), None).unwrap();
    assert_eq!(
        tool("mcp__priory__progress"),
        "Calling `progress` on `priory`"
    );
    assert_eq!(tool("Grep"), "Searching the files");
    assert_eq!(tool("weird name\x1b[2J"), "Using a tool");
}

#[test]
fn another_machines_doing_is_cleaned_and_a_strange_one_dropped() {
    let doing = json!({ "text": "Hi\x1b[2J\u{202E} there\nnow", "source": "message",
        "time": "2026-12-27T10:00:00.5Z" });
    assert_eq!(
        received(&doing),
        Some(
            json!({ "text": "Hi there now", "source": "message", "time": "2026-12-27T10:00:00Z" })
        )
    );
    assert_eq!(
        received(&json!({ "text": "x", "source": "screen", "time": "2026-12-27T10:00:00Z" })),
        None
    );
    assert_eq!(
        received(&json!({ "text": "x", "source": "tool", "time": "yesterday" })),
        None
    );
    assert_eq!(received(&json!("text")), None);
}

/// A task with a live run whose transcript is `path`.
fn live(path: &Path) -> Connection {
    let db = crate::state::memory();
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, worktree)
         VALUES (1, 'cli:a', 'build', 'code', 'running', 'cli', 'e1', '/w/task')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO runs (id, task, step, tmux, session, transcript) VALUES (1, 1, 'code', 't', 's', ?1)",
        [path.to_string_lossy()],
    )
    .unwrap();
    db
}

fn line(path: &Path, entry: &str) {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{entry}").unwrap();
}

fn bash(command: &str, time: &str) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"{time}","message":{{"content":[{{"type":"tool_use","name":"Bash","input":{{"command":"{command}"}}}}]}}}}"#
    )
}

fn said(text: &str, time: &str) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"{time}","message":{{"content":[{{"type":"text","text":"{text}"}}]}}}}"#
    )
}

#[test]
fn the_newest_source_wins_and_a_read_waits_10_seconds() {
    let dir = std::env::temp_dir().join(format!("priory-doing-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.jsonl");
    let _ = std::fs::remove_file(&path);
    let db = live(&path);
    let factory = Factory::default();
    let trace = Trace {
        factory: &factory,
        revision: None,
        machine: None,
        runner: None,
        usage: transcript::usage,
    };
    let now: Timestamp = "2026-12-27T10:10:00Z".parse().unwrap();
    let at = Instant::now();
    let mut reading = Reading::default();
    // A missing transcript gives no source and makes up no line.
    read(&db, &trace, &mut reading, now, at).unwrap();
    assert_eq!(json(&db, 1).unwrap(), None);

    line(&path, &bash("cargo test --lib x", "2026-12-27T10:00:00Z"));
    read(&db, &trace, &mut reading, now, at).unwrap();
    assert_eq!(
        json(&db, 1).unwrap(),
        Some(
            json!({ "text": "Running `cargo test`", "source": "tool", "time": "2026-12-27T10:00:00Z" })
        )
    );

    line(
        &path,
        &said("Tests pass. Next the docs.", "2026-12-27T10:01:00Z"),
    );
    read(&db, &trace, &mut reading, now, at + Duration::from_secs(5)).unwrap();
    assert_eq!(json(&db, 1).unwrap().unwrap()["source"], "tool", "too soon");
    read(&db, &trace, &mut reading, now, at + Duration::from_secs(11)).unwrap();
    assert_eq!(
        json(&db, 1).unwrap(),
        Some(json!({ "text": "Tests pass.", "source": "message", "time": "2026-12-27T10:01:00Z" }))
    );

    let progress_at: Timestamp = "2026-12-27T10:02:00Z".parse().unwrap();
    progressed(&db, &trace, 1, "Rewrote the intro.\nMore.", progress_at).unwrap();
    assert_eq!(json(&db, 1).unwrap().unwrap()["source"], "progress");
    // An older entry read later loses to the newer progress.
    line(&path, &bash("git push", "2026-12-27T10:01:30Z"));
    read(&db, &trace, &mut reading, now, at + Duration::from_secs(30)).unwrap();
    assert_eq!(
        json(&db, 1).unwrap(),
        Some(
            json!({ "text": "Rewrote the intro.", "source": "progress", "time": "2026-12-27T10:02:00Z" })
        )
    );
    // A transcript that is gone keeps the task's last `doing`.
    std::fs::remove_dir_all(&dir).unwrap();
    read(&db, &trace, &mut reading, now, at + Duration::from_secs(60)).unwrap();
    assert_eq!(json(&db, 1).unwrap().unwrap()["source"], "progress");
}

proptest! {
    #[test]
    fn any_command_or_message_reads_without_a_panic_and_shows_no_token(
        input in any::<String>(),
        at in 0usize..200,
    ) {
        let at = input.char_indices().map(|(at, _)| at).find(|start| *start >= at).unwrap_or(input.len());
        let planted = format!("{} {TOKEN} {}", &input[..at], &input[at..]);
        if let Some(said) = shell(&planted) {
            prop_assert!(!said.contains("ghp_abc"), "{said}");
        }
        if let Some(said) = text::message(&planted, &[]) {
            prop_assert!(!said.contains("ghp_abc"), "{said}");
            prop_assert!(said.chars().count() <= text::LONGEST);
            prop_assert!(!said.chars().any(|c| c.is_control()));
        }
    }
}
