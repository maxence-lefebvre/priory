use super::*;

#[test]
fn a_slack_reply_wait_fires_on_a_new_reply_in_its_thread_only() {
    let setup = asleep_on(
        "slack-reply",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    );
    assert_eq!(
        setup.rows("waits")[0][3..5],
        ["slack_reply", format!("slack:C0123:{THREAD}").as_str()]
    );
    let now = herdr_bus::Timestamp::now();
    let hour_ago = now.checked_sub(Duration::from_secs(3600)).unwrap();

    setup.publish(&replied("1763500000.000200", "1763500001.000001", now));
    setup.publish(&replied(THREAD, "1763500001.000002", hour_ago));
    stays_asleep(&setup);
    setup.publish(&replied(THREAD, "1763500001.000003", now));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[1]).starts_with(&format!("slack.thread.replied C0123:{THREAD} {{"))
            && typed[1].contains("reply 1763500001.000003"),
        "{typed:?}"
    );
}

/// The instant the first wait counts events from: its task's last confirmed prompt.
fn wait_since(setup: &Setup) -> herdr_bus::Timestamp {
    rusqlite::Connection::open(setup.dir.join("priory.db"))
        .unwrap()
        .query_row("SELECT since FROM waits ORDER BY id LIMIT 1", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn a_reply_posted_before_the_wait_wakes_the_task_and_the_bots_own_reply_never_does() {
    let setup = asleep_on(
        "slack-intake",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    );
    // The instant the wait counts replies from: the agent's last prompt, before the intake polls.
    let stored = wait_since(&setup);
    let before_prompt = stored.checked_sub(Duration::from_secs(3600)).unwrap();
    let old = slack_message(&ts(before_prompt), "U0PERSON");
    let mine = slack_message(&ts(herdr_bus::Timestamp::now()), "U0BOT");
    setup.answer_slack(&[old.clone(), mine.clone()]);

    setup.intake();
    stays_asleep(&setup);
    // A reply counts once the wait is stored.
    let person = after_wait_stored(&setup);
    setup.answer_slack(&[old, slack_message(&ts(person), "U0PERSON"), mine]);
    setup.intake();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[1]).starts_with(&format!("slack.thread.replied C0123:{THREAD} {{"))
            && typed[1].contains(&format!("said {}", ts(person))),
        "{typed:?}"
    );
    let stdin = fs::read_to_string(setup.dir.join("curl-stdin")).unwrap();
    assert!(stdin.contains(SLACK_TOKEN));
    let args = fs::read_to_string(setup.dir.join("curl-args")).unwrap();
    assert!(!args.contains(SLACK_TOKEN), "{args}");
}

#[test]
fn a_slack_reply_names_its_author_by_display_name_asking_slack_once_per_user() {
    let setup = asleep_on(
        "slack-actor",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    );
    let stored = wait_since(&setup);
    let later = after_wait_stored(&setup);
    let mut messages =
        vec![json!({ "ts": THREAD, "thread_ts": THREAD, "user": "U0PERSON", "text": "first" })];
    messages.extend([
        slack_message(&ts(stored), "U0PERSON"),
        slack_message(&ts(later), "U0PERSON"),
    ]);
    setup.answer_curl(&[
        (
            "auth.test",
            json!({ "ok": true, "user_id": "U0BOT", "bot_id": "B0BOT" }),
        ),
        (
            "users.info",
            json!({ "ok": true, "user": { "id": "U0PERSON", "name": "ana.l",
                "profile": { "display_name": "Ana", "real_name": "Ana Lima" } } }),
        ),
        (
            "conversations.replies",
            json!({ "ok": true, "messages": messages, "has_more": false }),
        ),
    ]);

    setup.intake();

    let actors: Vec<serde_json::Value> = replies(&setup)
        .iter()
        .map(|reply| reply["actor"].clone())
        .collect();
    assert_eq!(actors, [json!("Ana"), json!("Ana")]);
    let args = fs::read_to_string(setup.dir.join("curl-args")).unwrap();
    assert_eq!(args.matches("users.info").count(), 1, "{args}");
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        setup.typed()[1].contains(r#""actor":"Ana""#),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_slack_reply_names_its_author_by_id_without_the_users_read_scope() {
    let setup = asleep_on(
        "slack-actor-scope",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    );
    let stored = wait_since(&setup);
    let mut messages =
        vec![json!({ "ts": THREAD, "thread_ts": THREAD, "user": "U0PERSON", "text": "first" })];
    messages.push(slack_message(&ts(stored), "U0PERSON"));
    setup.answer_curl(&[
        (
            "auth.test",
            json!({ "ok": true, "user_id": "U0BOT", "bot_id": "B0BOT" }),
        ),
        (
            "users.info",
            json!({ "ok": false, "error": "missing_scope", "needed": "users:read" }),
        ),
        (
            "conversations.replies",
            json!({ "ok": true, "messages": messages, "has_more": false }),
        ),
    ]);

    setup.intake();

    let actors: Vec<serde_json::Value> = replies(&setup)
        .iter()
        .map(|reply| reply["actor"].clone())
        .collect();
    assert_eq!(actors, [json!("U0PERSON")]);
}

#[test]
fn a_reply_in_the_thread_of_a_slack_tasks_key_wakes_the_task_with_no_wait_on_it() {
    let mut setup = Setup::new("slack-key-thread");
    setup.calls(&[wait(json!({ "type": "time", "until": "1 hour" }))]);
    let key = format!("slack:C0123:{THREAD}");
    let mut request = requested(42);
    request.data["key"] = json!(key);
    // The request carries its trigger message's time; the reply came before the task existed.
    let posted = herdr_bus::Timestamp::now()
        .checked_sub(Duration::from_secs(60))
        .unwrap();
    setup.publish(&request.subject(&key).time(posted));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    let before_task = posted.checked_add(Duration::from_secs(10)).unwrap();
    setup.answer_slack(&[slack_message(&ts(before_task), "U0PERSON")]);

    setup.intake();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        unmarked(&setup.typed()[1]).starts_with(&format!("slack.thread.replied C0123:{THREAD} {{")),
        "{:?}",
        setup.typed()
    );
}

#[test]
fn a_wait_on_a_slack_tasks_own_thread_reads_the_thread_once_a_poll() {
    let mut setup = Setup::new("slack-key-wait");
    setup.calls(&[wait(
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    )]);
    let key = format!("slack:C0123:{THREAD}");
    let mut request = requested(42);
    request.data["key"] = json!(key);
    setup.publish(&request.subject(&key));
    setup.start();
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    setup.answer_slack(&[]);

    setup.intake();

    let args = fs::read_to_string(setup.dir.join("curl-args")).unwrap();
    assert_eq!(args.matches("conversations.replies").count(), 1, "{args}");
}

#[test]
fn a_reply_with_a_file_or_also_sent_to_the_channel_wakes_the_task_with_its_file_names() {
    let setup = asleep_on(
        "slack-subtypes",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    );
    let now = herdr_bus::Timestamp::now();
    let mut shared = slack_message(&ts(now), "U0PERSON");
    shared["subtype"] = json!("file_share");
    shared["files"] = json!([{ "id": "F01", "name": "screenshot.png" }]);
    let mut broadcast = slack_message(
        &ts(now.checked_add(Duration::from_secs(1)).unwrap()),
        "U0ANA",
    );
    broadcast["subtype"] = json!("thread_broadcast");
    let mut joined = slack_message(&ts(now), "U0JOIN");
    joined["subtype"] = json!("channel_join");
    setup.answer_slack(&[shared, broadcast, joined]);

    setup.intake();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    let typed = setup.typed();
    assert!(
        typed[1].contains(r#""files":["screenshot.png"]"#),
        "{typed:?}"
    );
    let replies: Vec<String> = setup
        .rows("inbox")
        .into_iter()
        .filter(|row| row[1] == "slack.thread.replied")
        .map(|row| row.join(" "))
        .collect();
    // The upload and the broadcast; the join is no reply.
    assert_eq!(replies.len(), 2, "{replies:?}");
}

#[test]
fn a_wait_on_a_replys_ts_fails_the_poll_as_not_a_threads_first_message() {
    let reply = "1763500001.000001";
    let setup = asleep_on(
        "slack-thread-reply-ts",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": reply }),
    );
    setup.answer_curl(&[
        (
            "auth.test",
            json!({ "ok": true, "user_id": "U0BOT", "bot_id": "B0BOT" }),
        ),
        (
            "conversations.replies",
            json!({ "ok": true, "has_more": false,
                    "messages": [slack_message(reply, "U0PERSON")] }),
        ),
    ]);

    let output = setup.poll(&[]);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains(&format!(
            "thread C0123:{reply}: not a thread's first message"
        )),
        "{stderr}"
    );
}

#[test]
fn a_thread_the_intake_cannot_read_fails_the_poll_and_reaches_the_desk_banner() {
    let setup = asleep_on(
        "slack-thread-fails",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    );
    setup.answer_curl(&[
        (
            "auth.test",
            json!({ "ok": true, "user_id": "U0BOT", "bot_id": "B0BOT" }),
        ),
        (
            "conversations.replies",
            json!({ "ok": false, "error": "not_in_channel" }),
        ),
    ]);

    let output = setup.poll(&[]);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains(&format!("C0123:{THREAD}")) && stderr.contains("not_in_channel"),
        "{stderr}"
    );
    let desk: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["desk", "--json"]).stdout).unwrap();
    let banner = desk["intake"].as_str().unwrap_or_default();
    assert!(
        banner.contains(" retries slack since ") && banner.contains("not_in_channel"),
        "{desk}"
    );
}

#[test]
fn a_thread_read_slack_refuses_with_http_429_waits_for_the_next_poll_without_failing() {
    let setup = asleep_on(
        "slack-thread-429",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    );
    let bin = setup.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let auth = json!({ "ok": true, "user_id": "U0BOT", "bot_id": "B0BOT" });
    // As Slack and `curl --fail-with-body` do: the body on stdout, the status on stderr, exit 22.
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\ncase \"$*\" in\n  *auth.test*) echo '{auth}' ;;\n  \
         *conversations.replies*) echo '{{\"ok\":false,\"error\":\"ratelimited\"}}'\n    \
         echo 'curl: (22) The requested URL returned error: 429' >&2; exit 22 ;;\nesac\n"
    );
    fs::write(bin.join("curl"), script).unwrap();
    fs::set_permissions(bin.join("curl"), fs::Permissions::from_mode(0o755)).unwrap();

    let output = setup.poll(&[]);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("Slack conversations.replies failed: ratelimited\n"),
        "{stderr}"
    );
    let desk: serde_json::Value =
        serde_json::from_slice(&setup.priory(&["desk", "--json"]).stdout).unwrap();
    assert!(
        desk["intake"].as_str().unwrap_or_default().is_empty(),
        "{desk}"
    );

    let now = herdr_bus::Timestamp::now();
    setup.answer_slack(&[slack_message(&ts(now), "U0PERSON")]);
    setup.intake();

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
}

#[test]
fn the_intake_still_polls_a_dropped_slack_tasks_own_thread() {
    let mut setup = Setup::new("slack-key-dropped");
    setup.calls(&[result("failed")]);
    let key = format!("slack:C0123:{THREAD}");
    let mut request = requested(42);
    request.data["key"] = json!(key);
    setup.publish(&request.subject(&key));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "dropped")
    });
    setup.answer_slack(&[]);

    setup.intake();

    let args = fs::read_to_string(setup.dir.join("curl-args")).unwrap_or_default();
    assert!(args.contains("conversations.replies"), "{args}");
}

#[test]
fn the_intake_stops_polling_a_done_slack_tasks_thread_a_week_after_it_was_done() {
    let mut setup = Setup::new("slack-key-done");
    setup.calls(&[result("passed")]);
    let key = format!("slack:C0123:{THREAD}");
    let mut request = requested(42);
    request.data["key"] = json!(key);
    setup.publish(&request.subject(&key));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    setup.answer_slack(&[]);
    setup.intake();
    let args = fs::read_to_string(setup.dir.join("curl-args")).unwrap();
    assert!(args.contains("conversations.replies"), "{args}");
    fs::remove_file(setup.dir.join("curl-args")).unwrap();
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    db.execute(
        "UPDATE tasks SET changed = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-7 days')",
        [],
    )
    .unwrap();

    setup.intake();

    let args = fs::read_to_string(setup.dir.join("curl-args")).unwrap_or_default();
    assert!(!args.contains("conversations.replies"), "{args}");
}

#[test]
fn a_failing_slack_channel_still_lets_a_watched_thread_publish_its_reply() {
    let setup = asleep_on(
        "slack-channel-fails",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    );
    let trigger = setup.dir.join("intake-factory/triggers/left.toml");
    fs::create_dir_all(trigger.parent().unwrap()).unwrap();
    fs::write(
        trigger,
        "source = \"slack\"\nchannel = \"C0999\"\non = \"message.posted\"\nworkflow = \"implement\"\n",
    )
    .unwrap();
    // The fake answers no `conversations.history`, so the trigger's channel fails.
    setup.answer_slack(&[slack_message(&ts(after_wait_stored(&setup)), "U0PERSON")]);

    let output = setup.poll(&[]);

    assert_eq!(output.status.code(), Some(1));
    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 2);
    assert!(
        unmarked(&setup.typed()[1]).starts_with(&format!("slack.thread.replied C0123:{THREAD} {{"))
    );
}

#[test]
fn the_intake_stops_polling_the_thread_of_a_cancelled_tasks_wait() {
    let setup = asleep_on(
        "slack-cancelled",
        json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD }),
    );
    assert!(setup.priory(&["cancel", "1"]).status.success());
    setup.answer_slack(&[]);

    setup.intake();

    let args = fs::read_to_string(setup.dir.join("curl-args")).unwrap_or_default();
    assert!(!args.contains("conversations.replies"), "{args}");
}

#[test]
fn a_rate_limited_poll_starts_with_a_different_thread_each_minute() {
    let mut setup = Setup::new("slack-starve");
    let other = "1763500009.000100";
    setup.calls(&[
        wait(json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": THREAD })),
        wait(json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": other })),
    ]);
    setup.publish(&requested(42));
    setup.start();
    // One run at a time, so each takes its own call from the fake's queue.
    setup.until("runs", |rows| {
        rows.first().is_some_and(|row| row[7] == "asleep")
    });
    setup.publish(&requested(43));
    setup.until("runs", |rows| {
        rows.len() == 2 && rows.iter().all(|row| row[7] == "asleep")
    });
    let later = |seconds| {
        ts(herdr_bus::Timestamp::now()
            .checked_add(Duration::from_secs(seconds))
            .unwrap())
    };
    let (first, second) = (later(3600), later(3601));
    let bin = setup.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let auth = json!({ "ok": true, "user_id": "U0BOT", "bot_id": "B0BOT" });
    // Slack lets a new app read one thread a minute: every later call in a poll is refused.
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\ncase \"$*\" in\n  *auth.test*) echo '{auth}' ;;\n  *conversations.replies*)\n    \
         if [ -e '{dir}/called' ]; then echo '{{\"ok\":false,\"error\":\"ratelimited\"}}'; exit 0; fi\n    \
         touch '{dir}/called'\n    thread=$(echo \"$*\" | sed 's/.*ts=\\([0-9.]*\\).*oldest.*/\\1/')\n    \
         reply={first}; [ \"$thread\" = {other} ] && reply={second}\n    \
         echo \"{{\\\"ok\\\":true,\\\"has_more\\\":false,\\\"messages\\\":[{{\\\"ts\\\":\\\"$reply\\\",\\\"thread_ts\\\":\\\"$thread\\\",\\\"user\\\":\\\"U0PERSON\\\",\\\"text\\\":\\\"done\\\"}}]}}\" ;;\nesac\n",
        dir = setup.dir.display(),
    );
    fs::write(bin.join("curl"), script).unwrap();
    fs::set_permissions(bin.join("curl"), fs::Permissions::from_mode(0o755)).unwrap();

    for now in ["2026-11-19T10:00:00Z", "2026-11-19T10:01:00Z"] {
        let _ = fs::remove_file(setup.dir.join("called"));
        setup.intake_with(&[("PRIORY_NOW", now)]);
    }

    let replied: Vec<String> = setup
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 100,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .into_iter()
        .filter(|stored| stored.message.kind == "slack.thread.replied")
        .inspect(|stored| conform::conforms(&serde_json::to_value(&stored.message).unwrap()))
        .map(|stored| {
            stored.message.data["thread_ts"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert!(
        replied.contains(&THREAD.to_owned()) && replied.contains(&other.to_owned()),
        "{replied:?}"
    );
}

#[test]
fn a_rate_limited_poll_reads_the_thread_of_an_open_wait_before_a_done_tasks_thread() {
    let mut setup = Setup::new("slack-wait-first");
    let waited = "1763500009.000100";
    setup.calls(&[
        result("passed"),
        wait(json!({ "type": "slack_reply", "channel": "C0123", "thread_ts": waited })),
    ]);
    let key = format!("slack:C0123:{THREAD}");
    let mut request = requested(42);
    request.data["key"] = json!(key);
    setup.publish(&request.subject(&key));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
    setup.publish(&requested(43));
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] == "asleep");
    let bin = setup.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let auth = json!({ "ok": true, "user_id": "U0BOT", "bot_id": "B0BOT" });
    // One read a poll: each later call is refused, and every call's thread is logged.
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\ncase \"$*\" in\n  *auth.test*) echo '{auth}' ;;\n  *conversations.replies*)\n    \
         thread=$(echo \"$*\" | sed 's/.*ts=\\([0-9.]*\\).*oldest.*/\\1/')\n    \
         echo \"$thread\" >> '{dir}/threads'\n    \
         if [ -e '{dir}/called' ]; then echo '{{\"ok\":false,\"error\":\"ratelimited\"}}'; exit 0; fi\n    \
         touch '{dir}/called'\n    \
         echo '{{\"ok\":true,\"has_more\":false,\"messages\":[]}}' ;;\nesac\n",
        dir = setup.dir.display(),
    );
    fs::write(bin.join("curl"), script).unwrap();
    fs::set_permissions(bin.join("curl"), fs::Permissions::from_mode(0o755)).unwrap();

    for now in ["2026-11-19T10:00:00Z", "2026-11-19T10:01:00Z"] {
        let _ = fs::remove_file(setup.dir.join("called"));
        let _ = fs::remove_file(setup.dir.join("threads"));
        setup.intake_with(&[("PRIORY_NOW", now)]);
        let threads = fs::read_to_string(setup.dir.join("threads")).unwrap();
        assert_eq!(threads.lines().next(), Some(waited), "{now}: {threads}");
    }
}
