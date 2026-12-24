use super::*;

/// Starts a task on ENG-7 whose turn makes `calls`, and publishes `moved` while the turn runs,
/// before its calls. Returns once the fake logged a reply for each call.
fn moved_during_turn(
    name: &str,
    moved: &Message,
    calls: &[serde_json::Value],
) -> Vec<serde_json::Value> {
    let mut setup = Setup::new(name);
    setup.calls(&[json!(calls)]);
    setup.hold("hold-call");
    setup.publish(&linear_requested("ENG-7", "source"));
    setup.start();
    setup.written("fake/submitted");
    setup.publish(moved);
    setup.until("inbox", |rows| rows.len() == 2 && rows[1][4] == "kept");

    setup.release("hold-call");

    setup.replied(calls.len())
}

#[test]
fn a_duplicate_during_the_turn_holds_the_first_pull_request_and_names_the_issue_it_duplicates() {
    let create = bash("gh pr create --title T --body B");

    let replies = moved_during_turn(
        "news-duplicate",
        &moved_to("Duplicate", "canceled"),
        &[create.clone(), create],
    );

    let reason = guard_denied(&replies[0]).unwrap_or_else(|| panic!("{}", replies[0]));
    assert!(
        reason.contains("Ana moved ENG-7 to Duplicate (canceled), as a duplicate of ENG-9."),
        "{reason}"
    );
    assert!(reason.starts_with("Priory held this call once"), "{reason}");
    assert_eq!(guard_denied(&replies[1]), None, "{}", replies[1]);
}

#[test]
fn a_move_to_in_review_during_the_turn_holds_nothing_and_adds_nothing() {
    let replies = moved_during_turn(
        "news-in-review",
        &moved_to("In Review", "started"),
        &[bash("ls"), bash("gh pr create --title T --body B")],
    );

    for reply in &replies {
        assert_eq!(guard_denied(reply), None, "{reply}");
        assert!(
            reply["hookSpecificOutput"]["additionalContext"].is_null(),
            "{reply}"
        );
    }
}

#[test]
fn a_cancel_during_the_turn_shows_on_the_next_call_once_and_still_holds_the_push() {
    let push = bash("git push origin priory/1");
    let mut first = bash("ls");
    first["until"] = "Ana moved ENG-7 to Canceled".into();
    let replies = moved_during_turn(
        "news-canceled",
        &moved_to("Canceled", "canceled"),
        &[first, bash("ls"), push.clone(), push],
    );

    let context = |reply: &serde_json::Value| {
        reply["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .map(str::to_owned)
    };
    let shown = context(&replies[0]).unwrap_or_else(|| panic!("{}", replies[0]));
    assert!(
        shown.contains("Ana moved ENG-7 to Canceled (canceled)."),
        "{shown}"
    );
    assert_eq!(guard_denied(&replies[0]), None);
    assert_eq!(context(&replies[1]), None, "{}", replies[1]);
    let reason = guard_denied(&replies[2]).unwrap_or_else(|| panic!("{}", replies[2]));
    assert!(
        reason.contains("Ana moved ENG-7 to Canceled (canceled)."),
        "{reason}"
    );
    assert_eq!(guard_denied(&replies[3]), None, "{}", replies[3]);
}

/// What is planted at `news` in a run's spool and at its marker, before a cancel reaches the run.
fn a_planted_path_survives(name: &str, plant: impl Fn(&Path, &Path)) {
    let mut setup = Setup::new(name);
    setup.calls(&[json!([bash("ls")])]);
    setup.hold("hold-call");
    setup.publish(&linear_requested("ENG-7", "source"));
    setup.start();
    setup.written("fake/submitted");
    let session = setup.rows("runs")[0][4].clone();
    let target = setup.dir.join("precious");
    fs::write(&target, "kept").unwrap();
    for folder in ["spools", "news"] {
        let folder = setup.dir.join("home").join(folder).join(&session);
        fs::create_dir_all(&folder).unwrap();
        plant(&folder.join("news"), &target);
    }

    setup.publish(&moved_to("Canceled", "canceled"));
    setup.until("inbox", |rows| rows.len() == 2 && rows[1][4] == "kept");
    setup.release("hold-call");

    let shown = setup.replied(1)[0].to_string();
    assert!(shown.contains("Ana moved ENG-7 to Canceled"), "{shown}");
    assert_eq!(fs::read_to_string(target).unwrap(), "kept");
}

#[test]
fn a_planted_link_where_news_is_marked_leaves_its_target_alone() {
    a_planted_path_survives("news-symlink", |path, target| {
        std::os::unix::fs::symlink(target, path).unwrap();
    });
}

#[test]
fn a_planted_pipe_where_news_is_marked_holds_no_routing() {
    a_planted_path_survives("news-fifo", |path, _| {
        let made = harness::command("mkfifo").arg(path).status().unwrap();
        assert!(made.success());
    });
}

#[test]
fn a_session_that_is_a_path_removes_no_file() {
    let mut setup = Setup::new("news-traversal");
    setup.start();
    let outside = setup.dir.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("news"), "kept").unwrap();
    fs::create_dir_all(setup.dir.join("home/news")).unwrap();

    setup.hook_call("../../outside", "ls", None);

    assert!(outside.join("news").exists());
}

#[test]
fn a_subagents_calls_leave_the_news_to_the_main_agent() {
    let mut setup = Setup::new("news-subagent");
    setup.calls(&[serde_json::Value::Null]);
    setup.hold("hold-stop");
    setup.publish(&linear_requested("ENG-7", "source"));
    setup.start();
    setup.written("fake/submitted");
    let session = setup.rows("runs")[0][4].clone();
    setup.publish(&moved_to("Canceled", "canceled"));
    setup.until("inbox", |rows| rows.len() == 2 && rows[1][4] == "kept");
    let push = "git push origin priory/1";

    assert_eq!(setup.hook_call(&session, "ls", Some("a1")), "");
    let held = setup.hook_call(&session, push, Some("a1"));
    let again = setup.hook_call(&session, push, Some("a1"));
    let shown = setup.hook_until(&session, "ls", "Ana moved ENG-7 to Canceled");
    let main = setup.hook_call(&session, push, None);

    assert!(held.contains("waits for the main agent"), "{held}");
    assert_eq!(held, again);
    assert!(shown.contains("Ana moved ENG-7 to Canceled"), "{shown}");
    assert!(main.contains("Priory held this call once"), "{main}");
    let cleared = setup.hook_call(&session, push, None);
    assert!(!cleared.contains("Priory held"), "{cleared}");
}

#[test]
fn a_cancel_during_the_turn_refuses_the_result_once_with_the_news() {
    let mut setup = Setup::new("news-result");
    setup.calls(&[result("passed"), result("passed")]);
    setup.hold("hold-call");
    setup.publish(&linear_requested("ENG-7", "source"));
    setup.start();
    setup.written("fake/submitted");
    setup.publish(&moved_to("Canceled", "canceled"));
    setup.until("inbox", |rows| rows.len() == 2 && rows[1][4] == "kept");
    let news = setup.dir.join("home/news").join(&setup.rows("runs")[0][4]);
    assert!(news.join("news").exists());

    setup.release("hold-call");

    setup.until("tasks", |rows| rows[0][4] == "done");
    let deadline = Instant::now() + Duration::from_secs(30);
    while news.exists() {
        assert!(Instant::now() < deadline, "the run's news folder stays");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (text, error) = reply(&setup.replies()[0]);
    assert!(error, "{text}");
    assert!(
        text.contains("Ana moved ENG-7 to Canceled (canceled)."),
        "{text}"
    );
    let (text, error) = reply(&setup.replies()[1]);
    assert!(!error, "{text}");
}

#[test]
fn a_cancel_wakes_a_task_asleep_at_its_checks_gate() {
    let mut setup = Setup::new("news-gate");
    setup.calls(&[
        wait(on_pull_7("review")),
        passed_at("abc0000000000000000000000000000000000000"),
    ]);
    setup.publish(&linear_requested("ENG-7", "source"));
    setup.start();
    setup.until("runs", |rows| rows.len() == 1 && rows[0][7] == "asleep");
    setup.publish(&reviewed());
    setup.until("runs", |rows| rows.len() == 2 && rows[1][7] != "-");
    setup.gone("priory-1");
    setup.until("tasks", |rows| rows[0][4] == "asleep");
    setup.publish(&moved_to("In Review", "started"));
    setup.until("inbox", |rows| rows.len() == 3);

    setup.publish(&moved_to("Duplicate", "canceled"));

    setup.until("outbox", |rows| with(rows, 3, "confirmed") >= 3);
    let typed = setup.typed();
    assert!(
        unmarked(&typed[2]).starts_with(
            "wait 2 fired: Ana moved ENG-7 to Duplicate (canceled), as a duplicate of ENG-9."
        ),
        "{typed:?}"
    );
}
