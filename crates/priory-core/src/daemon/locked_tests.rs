//! A locked state file in the middle of a line: what the daemon keeps, and what the next pass does.

use super::test_support::workflow;
use super::*;
use std::fs;
use std::sync::mpsc::channel;

struct Locked {
    dir: std::path::PathBuf,
    factory: Factory,
    db: Connection,
    other: Connection,
}

impl Locked {
    fn new(name: &str) -> Locked {
        let dir = std::env::temp_dir().join(format!("priory-locked-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("workflows")).unwrap();
        fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
        fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
        let factory = priory_factory::rules::validated(&dir).unwrap();
        let db = state::open_at(&dir.join("state.db")).unwrap();
        db.busy_timeout(Duration::from_millis(20)).unwrap();
        let other = state::open_at(&dir.join("state.db")).unwrap();
        Locked {
            dir,
            factory,
            db,
            other,
        }
    }

    fn lock(&self) {
        self.other.execute_batch("BEGIN IMMEDIATE").unwrap();
    }

    fn free(&self) {
        self.other.execute_batch("COMMIT").unwrap();
    }

    fn replies(&self) -> Vec<Option<String>> {
        self.db
            .prepare("SELECT reply FROM replies")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn trace(factory: &Factory) -> Trace<'_> {
    Trace {
        factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    }
}

fn line(call: &str, text: &str) -> (Line, Receiver<String>) {
    let (applied, reply) = channel();
    let text = serde_json::json!({ "call": call, "line": text }).to_string();
    let peer = Peer::Process(std::process::id());
    (
        Line {
            text,
            peer,
            applied,
        },
        reply,
    )
}

#[test]
fn an_applied_call_whose_reply_meets_the_lock_still_kills_the_run_it_ended() {
    let mut setup = Locked::new("answered");
    let other = &setup.other;

    let replied = once(&mut setup.db, Some("c1"), |db| {
        db.execute(
            "INSERT INTO pause (id, reason, since) VALUES (1, 'ended', 'now')",
            [],
        )?;
        other.execute_batch("BEGIN IMMEDIATE")?;
        Ok(("ok".to_owned(), Some("priory-1".to_owned())))
    })
    .unwrap();
    setup.free();

    assert_eq!(replied, ("ok".to_owned(), Some("priory-1".to_owned())));
    assert_eq!(
        setup.replies(),
        [None],
        "the call id is taken, its reply unstored"
    );
}

#[test]
fn a_persons_write_that_meets_the_lock_applies_once_on_the_next_pass() {
    let mut setup = Locked::new("person");
    let (sender, socket) = channel();
    let mut lines = Lines {
        socket: &socket,
        waiting: VecDeque::new(),
        again: None,
    };
    let (off, reply) = line("o1", r#"{"autopilot":"off"}"#);
    sender.send(off).unwrap();

    setup.lock();
    let trace = trace(&setup.factory);
    let met = lines.people(&mut setup.db, &trace);
    setup.free();
    let unreplied = reply.try_recv();
    lines.people(&mut setup.db, &trace).unwrap();

    assert!(met.unwrap_err().to_string().contains("database is locked"));
    assert!(unreplied.is_err(), "no reply before the line applies");
    let replied: Result<String, String> = serde_json::from_str(&reply.recv().unwrap()).unwrap();
    assert!(replied.unwrap().contains("autopilot was not on"));
    assert!(reply.try_recv().is_err(), "one reply");
    assert_eq!(setup.replies().len(), 1);
    assert!(setup.replies()[0].is_some());
}

#[test]
fn a_signal_phase_line_that_meets_the_lock_goes_back_to_the_front_and_applies_once() {
    let mut setup = Locked::new("signal");
    let (searching, _searched) = channel();
    let mut adds = Adds::default();
    let mut waiting = VecDeque::new();
    let (asked, reply) = line("v1", r#"{"version":true}"#);
    let kit = crate::kit::Current::default();

    setup.lock();
    let trace = trace(&setup.factory);
    let met = apply(
        &mut setup.db,
        asked,
        &trace,
        None,
        kit,
        &searching,
        &mut adds,
        &mut waiting,
    );
    setup.free();
    let again = waiting
        .pop_front()
        .expect("the line went back to the queue");
    apply(
        &mut setup.db,
        again,
        &trace,
        None,
        kit,
        &searching,
        &mut adds,
        &mut waiting,
    )
    .unwrap();

    assert!(met.unwrap_err().to_string().contains("database is locked"));
    let replied: Result<String, String> = serde_json::from_str(&reply.recv().unwrap()).unwrap();
    assert_eq!(replied.as_deref(), Ok(env!("CARGO_PKG_VERSION")));
    assert!(reply.try_recv().is_err(), "one reply");
    assert!(waiting.is_empty());
}

#[test]
fn an_add_whose_call_id_meets_the_lock_goes_back_to_the_front_and_takes_its_id_once() {
    let mut setup = Locked::new("add");
    let (searching, _searched) = channel();
    let mut adds = Adds::default();
    let mut waiting = VecDeque::new();
    let (added, reply) = line("a1", r#"{"add":{"text":"Fix it","workflow":"w"}}"#);
    let kit = crate::kit::Current::default();

    setup.lock();
    let trace = trace(&setup.factory);
    let met = apply(
        &mut setup.db,
        added,
        &trace,
        None,
        kit,
        &searching,
        &mut adds,
        &mut waiting,
    );
    setup.free();
    let unreplied = reply.try_recv();
    let taken_before = setup.replies().len();
    let again = waiting.pop_front().expect("the add went back to the queue");
    let _ = apply(
        &mut setup.db,
        again,
        &trace,
        None,
        kit,
        &searching,
        &mut adds,
        &mut waiting,
    );

    assert!(met.unwrap_err().to_string().contains("database is locked"));
    assert!(
        unreplied.is_err(),
        "no reply while the add waits for the lock"
    );
    assert_eq!(taken_before, 0, "the lock kept the call id untaken");
    assert_eq!(setup.replies().len(), 1, "the retry took the call id once");
    assert!(waiting.is_empty());
}

#[test]
fn a_persons_write_that_meets_the_lock_in_the_runs_phase_waits_for_the_next_pass() {
    let mut setup = Locked::new("tend");
    let (sender, socket) = channel();
    let mut lines = Lines {
        socket: &socket,
        waiting: VecDeque::new(),
        again: None,
    };
    let (off, reply) = line("t1", r#"{"autopilot":"off"}"#);
    sender.send(off).unwrap();
    let trace = trace(&setup.factory);
    let share = Share::of(&setup.factory, None);
    let kit = crate::kit::Fetchers::new(&setup.db, &setup.factory, &setup.dir).unwrap();

    setup.lock();
    let tended = tend(
        &mut setup.db,
        &trace,
        &share,
        &setup.dir,
        &[],
        &super::starts::Jailing::default(),
        &mut Vec::new(),
        &mut crate::recipe::Running::default(),
        &mut super::making::Making::default(),
        &mut crate::connectors::Probes::default(),
        kit.current(),
        &mut Entering::default(),
        &mut Vec::new(),
        &mut HashMap::new(),
        &mut Vanishing::default(),
        &mut sweep::Sweeping::default(),
        &mut runners::wants::Wanting::default(),
        &mut lines,
        true,
    );
    setup.free();
    let unreplied = reply.try_recv();
    lines.people(&mut setup.db, &trace).unwrap();

    assert!(tended.is_ok(), "the lock ends no daemon: {tended:?}");
    assert!(unreplied.is_err(), "no reply before the line applies");
    let replied: Result<String, String> = serde_json::from_str(&reply.recv().unwrap()).unwrap();
    assert!(replied.unwrap().contains("autopilot was not on"));
    assert!(reply.try_recv().is_err(), "one reply");
    assert_eq!(setup.replies().len(), 1);
}
