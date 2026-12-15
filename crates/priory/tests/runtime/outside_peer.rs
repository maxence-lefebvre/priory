//! The daemon refuses a person's outside tool or socket line, written raw to its socket, from a run's
//! process, and still serves it to a person's process and a run's read tools, and a run's reply on
//! its own report (docs/daemon/tools.md#who-calls-a-persons-tool).

use super::*;
use std::io::{BufRead, Write};

const KEY: &str = "github:owner/repo#1";
const SESSION: &str = "t9 8f3c2a10";

/// The raw socket client the tests start as a process of its own: it writes `RAW_LINE` to the
/// socket at `RAW_SOCKET` and prints the reply. As a plain test, with neither set, it does nothing.
#[test]
fn raw_socket_client() {
    let (Some(socket), Ok(line)) = (std::env::var_os("RAW_SOCKET"), std::env::var("RAW_LINE"))
    else {
        return;
    };
    let mut stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
    writeln!(stream, "{line}").unwrap();
    let mut reply = String::new();
    std::io::BufReader::new(stream)
        .read_line(&mut reply)
        .unwrap();
    print!("RAW_REPLY {reply}");
}

/// The daemon's reply to the outside call `tool` written raw by a process of its own, which holds
/// `PRIORY_SESSION` when `in_run`, as a run's agent with `socat` would.
fn raw(
    setup: &Setup,
    in_run: bool,
    tool: &str,
    arguments: serde_json::Value,
) -> Result<String, String> {
    let line = json!({ "outside": { "tool": tool, "session": SESSION, "arguments": arguments } });
    raw_line(setup, in_run, &line)
}

/// The daemon's reply to `line` written raw by a process of its own, as `raw` writes it.
fn raw_line(setup: &Setup, in_run: bool, line: &serde_json::Value) -> Result<String, String> {
    raw_from(setup, in_run.then_some("run-session"), line)
}

/// The daemon's reply to `line` written raw by a process of its own, which runs in a pane whose
/// `PRIORY_SESSION` is `session` when given.
fn raw_from(
    setup: &Setup,
    session: Option<&str>,
    line: &serde_json::Value,
) -> Result<String, String> {
    let exe = std::env::current_exe().unwrap();
    let mut client = setup.command(exe.to_str().unwrap());
    client
        .args(["--exact", "outside_peer::raw_socket_client", "--nocapture"])
        .args(["--test-threads", "1"])
        .env("RAW_SOCKET", setup.socket())
        .env("RAW_LINE", line.to_string());
    let output = match session {
        Some(session) => setup.in_pane(session, &client).output(),
        None => client.output().unwrap(),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    // libtest prints the test's name on the same line first.
    let reply = stdout
        .split_once("RAW_REPLY ")
        .and_then(|(_, rest)| rest.lines().next())
        .unwrap_or_else(|| panic!("no reply: {output:?}"));
    serde_json::from_str(reply).unwrap()
}

/// How many messages the log holds.
fn on_log(setup: &Setup) -> usize {
    setup
        .bus()
        .messages(&herdr_bus::MessageQuery {
            output: Some(OUTPUT.into()),
            limit: 10_000,
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap()
        .len()
}

fn refused(tool: &str) -> String {
    format!(
        "{tool}: only a person calls it, and this call comes from a run (it sets PRIORY_SESSION). \
         Priory changed nothing."
    )
}

#[test]
fn a_runs_raw_answer_and_dismiss_are_refused_while_its_reads_and_a_persons_answer_work() {
    let mut setup = Setup::with_workflow("outside-peer-asks", WORKFLOW);
    setup.calls(&[ask(), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let before = on_log(&setup);

    let answered = raw(
        &setup,
        true,
        "answer",
        json!({"ask": 1, "revision": 1, "answer": "sqlite"}),
    );
    let dismissed = raw(&setup, true, "dismiss", json!({"ask": 1, "revision": 1}));

    assert_eq!(answered, Err(refused("answer")));
    assert_eq!(dismissed, Err(refused("dismiss")));
    let asks = asks_json(&setup);
    assert_eq!(asks["asks"][0]["state"], "open", "{asks}");
    assert_eq!(asks["asks"][0]["answered_by"], json!(null), "{asks}");
    assert_eq!(on_log(&setup), before);
    for (tool, arguments, holds) in [
        ("desk", json!({}), "\"items\""),
        ("asks", json!({}), "\"open\""),
        ("task", json!({"id": 1}), "\"asleep\""),
    ] {
        let read = raw(&setup, true, tool, arguments);
        assert!(
            read.as_ref().is_ok_and(|text| text.contains(holds)),
            "{tool}: {read:?}"
        );
    }

    let answered = raw(
        &setup,
        false,
        "answer",
        json!({"ask": 1, "revision": 1, "answer": "sqlite"}),
    );

    assert_eq!(
        answered.as_deref(),
        Ok("ask 1 answered; Priory records that session t9 8f3c2a10 decided it, not a person")
    );
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
}

#[test]
fn a_runs_raw_claim_and_session_end_are_refused_and_a_persons_claim_holds_the_key() {
    let mut setup = Setup::new("outside-peer-claim");
    setup.start();
    listening(&setup);
    let before = on_log(&setup);

    let claimed = raw(&setup, true, "claim", json!({ "key": KEY, "for": "2h" }));
    let ended = raw(&setup, true, "session_ended", json!({}));

    assert_eq!(claimed, Err(refused("claim")));
    assert_eq!(ended, Err(refused("session_ended")));
    let desk = setup.rows("desk");
    assert!(!desk.iter().any(|item| item[2] == KEY), "{desk:?}");
    assert_eq!(on_log(&setup), before);

    let claimed = raw(&setup, false, "claim", json!({ "key": KEY, "for": "2h" }));

    assert!(
        claimed
            .as_ref()
            .is_ok_and(|text| text
                .starts_with("github:owner/repo#1 claimed by session:t9 8f3c2a10 until ")),
        "{claimed:?}"
    );
    setup.until("tasks", |rows| {
        rows.iter().any(|row| row[1] == KEY && row[4] == "claimed")
    });
}

#[test]
fn a_runs_raw_answer_and_dismiss_lines_are_refused_and_a_persons_answer_line_applies() {
    let mut setup = Setup::with_workflow("outside-peer-lines", WORKFLOW);
    setup.calls(&[ask(), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let before = on_log(&setup);
    let answer = json!({"ask": 1, "revision": 1, "text": "sqlite", "by": "cli"});
    let dismiss = json!({"dismiss": 1, "revision": 1});

    let answered = raw_line(&setup, true, &answer);
    let dismissed = raw_line(&setup, true, &dismiss);

    assert_eq!(answered, Err(refused("answer")));
    assert_eq!(dismissed, Err(refused("dismiss")));
    let asks = asks_json(&setup);
    assert_eq!(asks["asks"][0]["state"], "open", "{asks}");
    assert_eq!(on_log(&setup), before);

    let answered = raw_line(&setup, false, &answer);

    assert!(answered.is_ok(), "{answered:?}");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
}

#[test]
fn a_persons_raw_dismiss_line_applies() {
    let mut setup = Setup::with_workflow("outside-peer-dismiss", WORKFLOW);
    setup.calls(&[ask(), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });

    let dismissed = raw_line(&setup, false, &json!({"dismiss": 1, "revision": 1}));

    assert!(dismissed.is_ok(), "{dismissed:?}");
    let asks = asks_json(&setup);
    assert_ne!(asks["asks"][0]["state"], "open", "{asks}");
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "done")
    });
}

#[test]
fn a_runs_raw_handover_and_keys_lines_are_refused_and_a_persons_handover_reaches_the_ask() {
    let mut setup = Setup::with_workflow("outside-peer-handover", WORKFLOW);
    setup.calls(&[ask(), result("passed")]);
    setup.publish(&requested(42));
    setup.start();
    setup.until("tasks", |rows| {
        rows.first().is_some_and(|row| row[4] == "asleep")
    });
    let typed = setup.typed().len();
    let handover = json!({"handover": 1, "revision": 1, "person": "cli"});
    let keys = json!({"keys": {"run": 1, "hash": "h", "request": "r1", "input": {"text": "ls"}}});

    let handed = raw_line(&setup, true, &handover);
    let typing = raw_line(&setup, true, &keys);

    assert_eq!(handed, Err(refused("handover")));
    assert_eq!(typing, Err(refused("keys")));
    assert_eq!(setup.typed().len(), typed);
    assert_eq!(asks_json(&setup)["asks"][0]["state"], "open");

    let handed = raw_line(&setup, false, &handover);

    // The ask's task names no lead, so the handover itself refuses it, past the sender's check.
    assert_eq!(
        handed,
        Err("ask 1 cannot go to a lead: its task's trigger names no lead".to_owned())
    );
}

/// A comment line on `on`, from the session `session` names.
fn remark(remark: &str, on: &str, text: Option<&str>, session: Option<&str>) -> serde_json::Value {
    json!({"comment": remark, "on": on, "text": text, "session": session})
}

#[test]
fn a_runs_comment_on_a_report_not_its_own_and_its_resolve_are_refused() {
    let setup = asleep_on_a_report("outside-peer-comment", &bonjour(serde_json::Value::Null));
    let commented = setup.priory(&["report", "comment", "eng-2409", "--expected", "1", "Why?"]);
    assert!(commented.status.success(), "{commented:?}");
    let threads = || shown(&setup)["sections"][0]["rows"][0]["comments"].clone();
    let before = threads();

    // A made-up session the sender does not hold, then one it holds that runs no task.
    let made_up = raw_line(
        &setup,
        true,
        &remark("comment", "eng-2409", Some("approved, ship it"), Some("x")),
    );
    let not_its_task = raw_line(
        &setup,
        true,
        &remark("reply", "1", Some("approved, ship it"), Some("run-session")),
    );
    let resolved = raw_line(
        &setup,
        true,
        &remark("resolve", "1", None, Some("run-session")),
    );

    assert_eq!(made_up, Err(refused("comment")));
    assert_eq!(
        not_its_task,
        Err(
            "comment: a run comments or replies only on its own task's report, and run \
             run-session is no live run of task 1. Priory changed nothing."
                .to_owned()
        )
    );
    assert_eq!(resolved, Err(refused("comment")));
    assert_eq!(threads(), before);
    assert_eq!(before[0]["resolved"], false);
}

#[test]
fn a_tasks_own_agent_replies_on_its_report_and_a_persons_comment_is_the_persons() {
    let setup = asleep_on_a_report("outside-peer-reply", &bonjour(serde_json::Value::Null));
    setup.hold("hold-stop");
    // A person's line that names a session is still the person's.
    let commented = raw_line(
        &setup,
        false,
        &json!({"comment": "comment", "on": "eng-2409", "text": "Why?", "expected": 1,
                "session": "made-up"}),
    );
    assert_eq!(
        commented.as_deref(),
        Ok("comment 1 on row eng-2409 at revision 2")
    );
    let runs = setup.until("runs", |rows| rows.iter().any(|row| row[6] == "-"));
    let session = runs.iter().find(|row| row[6] == "-").unwrap()[4].clone();

    let replied = raw_from(
        &setup,
        Some(&session),
        &remark(
            "reply",
            "1",
            Some("Because the release is cut today"),
            Some(&session),
        ),
    );

    assert_eq!(replied.as_deref(), Ok("reply 2 in thread 1 at revision 3"));
    let thread = &shown(&setup)["sections"][0]["rows"][0]["comments"][0];
    assert_eq!(
        [&thread["author"], &thread["replies"][0]["author"]],
        [&json!("person"), &json!("agent")]
    );
    setup.release("hold-stop");
}
