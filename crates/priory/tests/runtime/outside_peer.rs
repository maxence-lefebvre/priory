//! The daemon refuses a person's outside tool, written raw to its socket, from a run's process, and
//! still serves it to a person's process and a run's read tools (docs/daemon/tools.md#who-calls-a-persons-tool).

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
    let exe = std::env::current_exe().unwrap();
    let mut client = setup.command(exe.to_str().unwrap());
    client
        .args(["--exact", "outside_peer::raw_socket_client", "--nocapture"])
        .args(["--test-threads", "1"])
        .env("RAW_SOCKET", setup.socket())
        .env("RAW_LINE", line.to_string());
    if in_run {
        client.env("PRIORY_SESSION", "run-session");
    }
    let output = client.output().unwrap();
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
