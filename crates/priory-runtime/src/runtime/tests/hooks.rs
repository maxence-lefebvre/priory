use super::*;

#[test]
fn an_id_is_named_only_where_it_stands_alone() {
    for (text, named) in [
        ("abc-1", true),
        ("max/abc-1-fix", true),
        ("ABC-1_x", true),
        ("Fix Abc-1 login", true),
        ("abc-12", false),
        ("max/abc-123-fix", false),
        ("xabc-1", false),
        ("abc-12 then abc-1", true),
        ("abc-1-2", true),
        ("abc-1é", false),
        ("éabc-1", false),
        ("abc-1٣", false),
        ("", false),
    ] {
        assert_eq!(names_id(text, "ABC-1"), named, "{text:?}");
    }
    assert!(!names_id("abc-1", ""));
}

#[test]
fn a_pull_request_covers_an_issue_by_title_branch_or_a_closing_line() {
    assert!(covers("Fix ENG-6 login", "", "", "ENG-6"));
    assert!(covers("Login", "", "max/eng-6-login", "ENG-6"));
    let link = "https://linear.app/t/issue/ENG-6/login";
    for body in [
        format!("Fixes [ENG-6]({link})"),
        format!("Fixes [ENG-6: login]({link})"),
        format!("Linear: [ENG-6]({link})"),
        format!("Issue: [ENG-6]({link})"),
        "Fixes ENG-5,ENG-6".into(),
        "Fixes ENG-5/ENG-6".into(),
        "Fixes [ENG-5](url), [ENG-6](url) and ENG-7".into(),
        "Fixes ENG-5, DES-5, and ENG-6.".into(),
        "Fixes ENG-5 & ENG-6".into(),
        "Fixes ENG-6: login".into(),
        "Fixes: ENG-6".into(),
        "Fixes:ENG-6".into(),
        "- **Closes** ENG-6.".into(),
        "(Fixes ENG-6)".into(),
        "Fixes \"ENG-6\"".into(),
        "`Fixes ENG-6`".into(),
        format!("Fixes <{link}>"),
        format!("Resolves {link}"),
        "Fixes https://linear.app/t/issue/ENG-6?x=1".into(),
        "Fixes https://linear.app/t/issue/ENG-6#comment-1".into(),
        "Closes issue ENG-6".into(),
        "Linear issue ENG-6".into(),
        "- Linear: ENG-6".into(),
        "* **Linear:** ENG-6".into(),
        "## Issue: ENG-6".into(),
        "> Linear: ENG-6".into(),
        "Linear:ENG-6".into(),
        "Fixes:\n- ENG-5\n- ENG-6".into(),
        "Fixes:\n\nENG-5 and ENG-6".into(),
    ] {
        assert!(covers("Login", &body, "login", "ENG-6"), "{body:?}");
    }
    for body in [
        "Not working yet: opening a model (ENG-6)",
        "Fixes ENG-5.\n\nFollow-ups:\n- ENG-6: opening a model",
        "The login is fixed. ENG-6 is still open.",
        "## Not fixed\n\nENG-6 is still open.",
        "Fixes https://linear.app/t/issue/ENG-5/follow-up-of-eng-6",
        "Fixes [ENG-5](https://linear.app/t/issue/ENG-5/follow-up-of-eng-6)",
        "Fixes ENG-5 and the ENG-6 page",
        "Part of ENG-6",
        "See ENG-6",
        "Follow-up of ENG-6",
        "Refs ENG-6",
        "See Linear: ENG-6",
        "Fixes ENG-66",
        "Fixes ENG-60",
        "prefixes ENG-6",
    ] {
        assert!(!covers("Login", body, "login", "ENG-6"), "{body:?}");
    }
    for keyword in [
        "close",
        "closes",
        "closed",
        "closing",
        "fix",
        "fixes",
        "fixed",
        "fixing",
        "resolve",
        "resolves",
        "resolved",
        "resolving",
        "complete",
        "completes",
        "completed",
        "completing",
        "implement",
        "implements",
        "implemented",
        "implementing",
    ] {
        let body = format!("Some work.\n\n{keyword} eng-6");
        assert!(covers("Login", &body, "login", "ENG-6"), "{keyword}");
    }
}

proptest::proptest! {
    #[test]
    fn covers_returns_for_any_body(body in "(\\PC|[ :,.*_\\[\\]()<>\\n]|fixes|linear|issue|eng-6|https://linear.app/t/issue/)*") {
        let _ = covers("", &body, "", "ENG-6");
    }
}

#[test]
fn a_line_over_the_cap_is_dropped_and_the_socket_still_answers() {
    let home = std::env::temp_dir().join(format!("priory-line-cap-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let listening = listen(&home, lock(&home).unwrap()).unwrap();
    let answered = crate::clock::spawn(move || {
        let mut sizes = Vec::new();
        for line in listening.lines.iter() {
            sizes.push(line.text.len());
            line.applied
                .send(r#"{"Ok":"answered"}"#.to_owned())
                .unwrap();
            if line.text.contains("next") {
                return sizes;
            }
        }
        sizes
    });
    let mut stream = UnixStream::connect(socket_path(&home)).unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut oversized = vec![b'x'; 2 << 20];
    oversized.push(b'\n');
    // The daemon closes once it read the cap, so the rest of the write may fail.
    let _ = stream.write_all(&oversized);
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reply = Vec::new();
    let _ = stream.read_to_end(&mut reply);
    assert!(reply.is_empty(), "no reply to an oversized line");
    let reply = call(&home, "next", Duration::from_secs(5)).unwrap();
    assert_eq!(reply, r#"{"Ok":"answered"}"#);
    let sizes = answered.join().unwrap();
    assert_eq!(sizes.len(), 1, "only the second line arrived: {sizes:?}");
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_line_of_the_cap_comes_back_whole_and_one_byte_more_does_not() {
    for (size, whole) in [(LINE_CAP, true), (LINE_CAP + 1, false)] {
        let (mut client, daemon) = UnixStream::pair().unwrap();
        let mut sent = vec![b'x'; size - 1];
        sent.push(b'\n');
        let writer = crate::clock::spawn(move || {
            let _ = client.write_all(&sent);
        });
        let line = line_within(&daemon, Duration::from_secs(5));
        drop(daemon);
        writer.join().unwrap();
        assert_eq!(line.map(|line| line.len()), whole.then_some(size), "{size}");
    }
}

#[test]
fn a_hook_an_old_daemon_stopped_before_applying_goes_to_the_spool_as_a_plain_line() {
    let dir = std::env::temp_dir().join(format!("priory-old-stop-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("old.sock");
    let not_applied: &'static str =
        Box::leak(format!(r#"{{"Err":"{NOT_APPLIED}"}}"#).into_boxed_str());
    let daemon = answering(
        &path,
        Duration::ZERO,
        Box::leak(Box::new([UNREAD, not_applied])),
    );
    listening(&path);

    send_to(&path, &dir.join("signals.spool"), r#"{"signal":"Stop"}"#).unwrap();

    assert_eq!(daemon.join().unwrap()[1].trim_end(), r#"{"signal":"Stop"}"#);
    assert_eq!(
        fs::read_to_string(dir.join("signals.spool")).unwrap(),
        "{\"signal\":\"Stop\"}\n"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_plain_line_an_old_daemon_stopped_before_applying_goes_again_once_it_restarts() {
    let dir = std::env::temp_dir().join(format!("priory-old-restart-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("old.sock");
    fs::write(stopping_path(&path), "").unwrap();
    let not_applied: &'static str =
        Box::leak(format!(r#"{{"Err":"{NOT_APPLIED}"}}"#).into_boxed_str());
    let daemon = answering(
        &path,
        Duration::ZERO,
        Box::leak(Box::new([UNREAD, not_applied, r#"{"Ok":"done"}"#])),
    );
    listening(&path);

    let reply = call_at(&path, r#"{"todo":1}"#, REPLY, RESTART, false);

    assert_eq!(reply, Ok(r#"{"Ok":"done"}"#.to_owned()));
    let got: Vec<_> = daemon.join().unwrap();
    let got: Vec<_> = got.iter().map(|line| line.trim_end()).collect();
    assert_eq!(got[1..], [r#"{"todo":1}"#, r#"{"todo":1}"#]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_daemon_before_call_ids_gets_the_plain_line_once() {
    let dir = std::env::temp_dir().join(format!("priory-plain-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("old.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let daemon = crate::clock::spawn(move || {
        let mut got = Vec::new();
        for reply in [
            r#"{"Err":"unreadable line: unknown field `call`"}"#,
            r#"{"Ok":"done"}"#,
        ] {
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            got.push(line.trim_end().to_owned());
            (&stream)
                .write_all(format!("{reply}\n").as_bytes())
                .unwrap();
        }
        got
    });

    let reply = call_at(&path, r#"{"todo":1}"#, REPLY, Duration::ZERO, false).unwrap();

    assert_eq!(reply, r#"{"Ok":"done"}"#);
    let got = daemon.join().unwrap();
    assert!(got[0].starts_with(r#"{"call":"#), "{got:?}");
    assert_eq!(got[1], r#"{"todo":1}"#);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_hook_that_opened_the_spool_the_daemon_takes_writes_to_the_next_one() {
    let dir = std::env::temp_dir().join(format!("priory-spool-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = spool(&dir);
    fs::write(&path, "first\n").unwrap();
    // As `drain` takes it, held from before the hook opens it.
    let taking = File::open(&path).unwrap();
    taking.lock().unwrap();
    let hook = crate::clock::spawn({
        let path = path.clone();
        move || append(&path, "second\n")
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(!hook.is_finished());
    let taken = dir.join("signals.spool.taken");
    fs::rename(&path, &taken).unwrap();
    assert_eq!(fs::read_to_string(&taken).unwrap(), "first\n");
    fs::remove_file(&taken).unwrap();
    drop(taking);

    hook.join().unwrap().unwrap();

    assert_eq!(fs::read_to_string(&path).unwrap(), "second\n");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_drain_waits_for_a_hook_that_holds_the_spool_to_finish_its_line() {
    let dir = std::env::temp_dir().join(format!("priory-drain-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(spool(&dir), "first\n").unwrap();
    // A hook between its lock and its write.
    let mut hook = OpenOptions::new().append(true).open(spool(&dir)).unwrap();
    hook.lock().unwrap();
    let drained = crate::clock::spawn({
        let dir = dir.clone();
        move || {
            let mut lines = Vec::new();
            drain(&dir, &mut |line: &str| {
                lines.push(line.to_owned());
                Ok(())
            })
            .map(|()| lines)
        }
    });
    std::thread::sleep(Duration::from_millis(300));
    hook.write_all(b"second\n").unwrap();
    drop(hook);

    assert_eq!(drained.join().unwrap().unwrap(), ["first", "second"]);
    fs::remove_dir_all(&dir).unwrap();
}

/// A socket at `path` that answers each connection's line with the next of `replies`, and
/// returns the lines it read.
fn answering(
    path: &Path,
    after: Duration,
    replies: &'static [&'static str],
) -> std::thread::JoinHandle<Vec<String>> {
    let path = path.to_owned();
    crate::clock::spawn(move || {
        std::thread::sleep(after);
        let bound = path.with_extension("new");
        let listener = UnixListener::bind(&bound).unwrap();
        fs::rename(&bound, &path).unwrap();
        let mut lines = Vec::new();
        for reply in replies {
            let (mut stream, _) = listener.accept().unwrap();
            lines.extend(line_within(&stream, Duration::from_secs(5)));
            stream.write_all(format!("{reply}\n").as_bytes()).unwrap();
        }
        lines
    })
}

#[test]
fn a_verb_fails_at_once_on_a_socket_whose_daemon_did_not_stop() {
    let path = refusing("crashed");
    let started = crate::clock::stopwatch();

    let reply = call_at(&path, "hello", Duration::from_secs(2), RESTART, false);

    assert!(reply.is_err_and(|error| error.starts_with(NO_DAEMON)));
    assert!(started.elapsed() < Duration::from_secs(1));
    fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn a_verb_waits_for_a_missing_socket_while_its_stopped_daemon_restarts() {
    let path = refusing("restarting");
    fs::remove_file(&path).unwrap();
    fs::write(stopping_path(&path), "").unwrap();
    let daemon = answering(&path, Duration::from_secs(1), &["done"]);

    let reply = call_at(&path, "hello", Duration::from_secs(2), RESTART, false);

    assert_eq!(reply, Ok("done".to_owned()));
    let sent: Vec<serde_json::Value> = daemon
        .join()
        .unwrap()
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["line"], "hello");
    fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn a_line_a_stop_did_not_apply_goes_to_the_next_daemon() {
    let path = refusing("not-applied");
    fs::write(stopping_path(&path), "").unwrap();
    let refused: &'static str =
        Box::leak(format!("{{\"Err\":\"{NOT_APPLIED}\"}}").into_boxed_str());
    let daemon = answering(
        &path,
        Duration::ZERO,
        Box::leak(Box::new([refused, "done"])),
    );

    let reply = call_at(&path, "hello", Duration::from_secs(2), RESTART, false);

    assert_eq!(reply, Ok("done".to_owned()));
    let sent: Vec<serde_json::Value> = daemon
        .join()
        .unwrap()
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0]["line"], "hello");
    // The same call, which the next daemon applies once.
    assert_eq!(sent[0], sent[1]);
    fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn a_command_that_answers_more_than_a_pipe_holds_while_it_reads_still_ends() {
    let input = vec![b'x'; 4 << 20];

    let output = fed_within(
        &mut Command::new("cat"),
        Some(input.clone()),
        Duration::from_secs(20),
    )
    .unwrap()
    .expect("cat ended in time");

    assert!(output.status.success());
    assert!(output.stdout == input);
}

#[test]
fn a_daemon_that_never_replies_is_named_by_the_wait() {
    let dir = std::env::temp_dir().join(format!("priory-silent-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("silent.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let daemon = crate::clock::spawn(move || listener.accept().unwrap());

    let reply = call_at(
        &path,
        "hello",
        Duration::from_millis(200),
        Duration::ZERO,
        false,
    );

    assert_eq!(
        reply,
        Err("the daemon did not reply within 200ms, and it may still apply this call".to_owned())
    );
    assert!(may_have_applied(&reply.unwrap_err()));
    drop(daemon.join().unwrap());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_call_whose_retries_get_no_reply_names_its_whole_wait() {
    let dir = std::env::temp_dir().join(format!("priory-silent-retries-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("silent.sock");
    let listener = UnixListener::bind(&path).unwrap();
    // Holds every connection open, so each try waits out its 200 ms.
    let daemon = crate::clock::spawn(move || listener.incoming().take(2).collect::<Vec<_>>());

    let reply = call_at(
        &path,
        "hello",
        Duration::from_millis(200),
        Duration::from_millis(300),
        false,
    );

    // The second try starts after 400 ms, past the 300 ms of retries, so it is the last.
    let error = reply.unwrap_err();
    assert!(
        error.starts_with("the daemon did not reply within 200ms (the last of 2 tries, "),
        "{error}"
    );
    assert!(
        error.ends_with("s in all), and it may still apply this call"),
        "{error}"
    );
    assert!(may_have_applied(&error), "{error}");
    drop(daemon.join().unwrap());
    fs::remove_dir_all(&dir).unwrap();
}

/// A daemon on a fresh socket that reads one line, runs `then`, and closes without a reply.
fn losing(name: &str, then: fn(&Path)) -> (PathBuf, std::thread::JoinHandle<()>) {
    let path = refusing(name);
    fs::remove_file(&path).unwrap();
    let listener = UnixListener::bind(&path).unwrap();
    let daemon = crate::clock::spawn({
        let path = path.clone();
        move || {
            let (stream, _) = listener.accept().unwrap();
            line_within(&stream, Duration::from_secs(5));
            drop(listener);
            then(&path);
        }
    });
    (path, daemon)
}

#[test]
fn a_lost_reply_then_a_failing_connect_is_not_named_as_no_daemon() {
    // Each next connect fails with ENOTDIR: neither refused nor missing, as a reset is.
    let (path, daemon) = losing("lost-then-reset", |path| {
        let dir = path.parent().unwrap();
        fs::remove_dir_all(dir).unwrap();
        fs::write(dir, "").unwrap();
    });

    let reply = call_at(
        &path,
        "hello",
        Duration::from_secs(2),
        Duration::from_secs(1),
        false,
    );

    daemon.join().unwrap();
    let error = reply.unwrap_err();
    assert!(!error.starts_with(NO_DAEMON), "{error}");
    assert!(error.contains("may have applied"), "{error}");
    fs::remove_file(path.parent().unwrap()).unwrap();
}

#[test]
fn a_lost_reply_then_a_missing_socket_is_not_named_as_no_daemon() {
    let (path, daemon) = losing("lost-then-missing", |path| fs::remove_file(path).unwrap());

    let reply = call_at(
        &path,
        "hello",
        Duration::from_secs(2),
        Duration::from_secs(1),
        false,
    );

    daemon.join().unwrap();
    let error = reply.unwrap_err();
    assert!(!error.starts_with(NO_DAEMON), "{error}");
    assert!(error.contains("may have applied"), "{error}");
    fs::remove_dir_all(path.parent().unwrap()).unwrap();
}
