//! Who a report comment or a memory gate line on the daemon's socket comes from, read from its process.

use super::*;
use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

/// A `sleep` that a shell started, the shell with `PRIORY_SESSION` set to `pane` when given. The
/// shell is a pane of the test process, which stands in for the tmux server.
struct Sender {
    shell: Child,
    sleep: u32,
}

impl Sender {
    fn start(pane: Option<&str>, script: &str) -> Sender {
        let mut command = Command::new("sh");
        command
            .args(["-c", &format!("{script} & echo $!; wait")])
            .stdout(Stdio::piped());
        match pane {
            Some(session) => command.env("PRIORY_SESSION", session),
            None => command.env_remove("PRIORY_SESSION"),
        };
        let mut shell = command.spawn().unwrap();
        let mut pid = String::new();
        BufReader::new(shell.stdout.take().unwrap())
            .read_line(&mut pid)
            .unwrap();
        let sleep: u32 = pid.trim().parse().unwrap();
        // Until it execs, the child holds the shell's environment.
        let comm = format!("/proc/{sleep}/comm");
        for _ in 0..500 {
            if fs::read_to_string(&comm).is_ok_and(|name| name.trim() == "sleep") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Sender { shell, sleep }
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        let _ = Command::new("kill").arg(self.sleep.to_string()).status();
        let _ = self.shell.wait();
    }
}

#[test]
#[cfg(target_os = "linux")]
fn a_comment_is_stored_as_the_run_whose_pane_sent_it_or_as_the_person() {
    let dir = std::env::temp_dir().join(format!("priory-senders-{}", std::process::id()));
    let files = [
        ("factory.toml", "name = \"t\"\n"),
        (
            "agents/implementer/agent.md",
            "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\nWork.\n",
        ),
        (
            "workflows/w.toml",
            "start = \"a\"\n\n[[steps]]\nid = \"a\"\ndecides = \"model\"\nagent = \"implementer\"\n\
             prompt = \"Do it.\"\neffect = \"reversible\"\nnext = { passed = \"done\", failed = \"stop\" }\n",
        ),
    ];
    for (path, text) in files {
        let file = dir.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    let factory = priory_factory::rules::validated(&dir).unwrap();
    let trace = Trace {
        factory: &factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };
    let mut db = state::memory();
    db.execute_batch(
        r#"INSERT INTO tasks (id, key, workflow, step, state, trigger, source) VALUES
             (1, 'cli:a', 'w', 'a', 'running', 'cli', 'a'),
             (2, 'cli:b', 'w', 'a', 'running', 'cli', 'b');
           INSERT INTO runs (task, step, tmux, session) VALUES
             (1, 'a', 'priory-1', 'a'), (2, 'a', 'priory-2', 'b');
           INSERT INTO reports (task, revision, report, put) VALUES
             (1, 1, '{"sections":[{"id":"s","title":"t","rows":[{"id":"ra","text":"x"}]}]}', 'now'),
             (2, 1, '{"sections":[{"id":"s","title":"t","rows":[{"id":"rb","text":"x"}]}]}', 'now');"#,
    )
    .unwrap();
    let spoof = Sender::start(Some("a"), "PRIORY_SESSION=b sleep 30");
    let own = Sender::start(Some("a"), "sleep 30");
    let person = Sender::start(None, "sleep 30");
    let (socket_in, socket) = std::sync::mpsc::channel();
    let (applied, reply) = std::sync::mpsc::channel();
    let send = |sender: &Sender, line: &str| {
        socket_in
            .send(Line {
                text: line.to_owned(),
                peer: Peer::Process(sender.sleep),
                applied: applied.clone(),
            })
            .unwrap();
    };
    send(
        &spoof,
        r#"{"comment":"comment","on":"rb","text":"spoof","session":"b"}"#,
    );
    send(
        &own,
        r#"{"comment":"comment","on":"ra","text":"own","session":"a"}"#,
    );
    send(&person, r#"{"comment":"comment","on":"rb","text":"mine"}"#);
    let mut lines = Lines {
        socket: &socket,
        waiting: VecDeque::new(),
        again: None,
    };

    // This test process stands in for the tmux server, so each sender's shell is a pane.
    peer::with_server(std::process::id(), || lines.people(&mut db, &trace)).unwrap();

    let refused = reply.try_recv().unwrap();
    assert!(
        refused.contains("Err")
            && refused.contains(&format!(
                "process {} sets PRIORY_SESSION to another session than its run's pane",
                spoof.sleep
            )),
        "{refused}"
    );
    let own_reply = reply.try_recv().unwrap();
    assert!(own_reply.contains("Ok"), "{own_reply}");
    let person_reply = reply.try_recv().unwrap();
    assert!(person_reply.contains("Ok"), "{person_reply}");
    let mut stored = db
        .prepare("SELECT task, author, text FROM row_comments ORDER BY id")
        .unwrap();
    let stored: Vec<(i64, String, String)> = stored
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        stored,
        [
            (1, "agent".to_owned(), "own".to_owned()),
            (2, "person".to_owned(), "mine".to_owned()),
        ]
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
#[cfg(target_os = "linux")]
fn a_child_that_sets_another_runs_session_cannot_release_its_grant() {
    let factory = priory_factory::factory::Factory::default();
    let trace = Trace {
        factory: &factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };
    let mut db = state::memory();
    db.execute_batch(
        "INSERT INTO grants (bytes, pid, started, command, state) VALUES (1, 1, 1, 'make', 'held');
         INSERT INTO grant_owners (grant_id, session) VALUES (1, 'b');",
    )
    .unwrap();
    let spoof = Sender::start(Some("a"), "PRIORY_SESSION=b sleep 30");

    let (reply, _) = peer::with_server(std::process::id(), || {
        take(
            &mut db,
            r#"{"memory":"release","grant":1}"#,
            Peer::Process(spoof.sleep),
            &trace,
            None,
            Default::default(),
        )
    })
    .unwrap();

    assert_eq!(
        reply,
        format!(
            r#"{{"Err":"grant 1 is not yours: process {} sets PRIORY_SESSION to another session than its run's pane, process {}"}}"#,
            spoof.sleep,
            spoof.shell.id()
        )
    );
    let left: i64 = db
        .query_row("SELECT count(*) FROM grants", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, 1);
}

#[test]
#[cfg(target_os = "linux")]
fn a_tick_asks_tmux_for_its_server_once_and_the_next_tick_finds_a_restarted_one() {
    use std::cell::Cell;
    use std::rc::Rc;
    let factory = priory_factory::factory::Factory::default();
    let trace = Trace {
        factory: &factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };
    let mut db = state::memory();
    for grant in 1..=11 {
        let owner = if grant == 11 { "b" } else { "a" };
        db.execute(
            "INSERT INTO grants (id, bytes, pid, started, command, state) VALUES (?1, 1, 1, 1, 'make', 'held')",
            [grant],
        )
        .unwrap();
        db.execute(
            "INSERT INTO grant_owners (grant_id, session) VALUES (?1, ?2)",
            rusqlite::params![grant, owner],
        )
        .unwrap();
    }
    // A pane of this test process, and a pane of `restarted`'s shell, which stands in for a new server.
    let first = Sender::start(Some("a"), "sleep 30");
    let restarted = Sender::start(None, "PRIORY_SESSION=b sleep 30");
    let asked = Rc::new(Cell::new(0));
    let server = Rc::new(Cell::new(std::process::id()));
    let lookup = {
        let (asked, server) = (asked.clone(), server.clone());
        move || {
            asked.set(asked.get() + 1);
            Some(server.get())
        }
    };
    let mut release = |grant: i64, sender: &Sender| {
        let line = format!(r#"{{"memory":"release","grant":{grant}}}"#);
        let peer = Peer::Process(sender.sleep);
        let (reply, _) = take(&mut db, &line, peer, &trace, None, Default::default()).unwrap();
        reply
    };

    let replies = peer::with_lookup(lookup, || {
        peer::new_tick();
        let mut replies: Vec<String> = (1..=10).map(|grant| release(grant, &first)).collect();
        assert_eq!(asked.get(), 1, "ten gate lines in one tick ask tmux once");
        server.set(restarted.shell.id());
        peer::new_tick();
        replies.push(release(11, &restarted));
        replies
    });

    assert_eq!(asked.get(), 2, "the next tick asks tmux again");
    let expected: Vec<String> = (1..=11)
        .map(|grant| format!(r#"{{"Ok":"{grant} released"}}"#))
        .collect();
    assert_eq!(replies, expected);
}
