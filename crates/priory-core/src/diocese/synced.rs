//! The gateway records a read in one transaction and acknowledges it once.

use super::tests::gate;
use super::*;
use herdr_bus::{Output, Seq, Stored};
use priory_intake::log::{Delivery, Result as LogResult};
use std::cell::Cell;

/// A log on a file that counts its acknowledgements, and refuses them while `cut` holds.
struct Cut {
    bus: herdr_bus::Bus,
    acks: Mutex<u32>,
    cut: Cell<bool>,
}

impl Log for Cut {
    fn declare(&self, output: &Output) -> LogResult<()> {
        Log::declare(&self.bus, output)
    }
    fn publish(&self, output: &str, message: &Message) -> LogResult<Seq> {
        Log::publish(&self.bus, output, message)
    }
    fn message(&self, seq: Seq) -> LogResult<Stored> {
        Log::message(&self.bus, seq)
    }
    fn messages(&self, output: &str, before: Option<Seq>, limit: usize) -> LogResult<Vec<Stored>> {
        Log::messages(&self.bus, output, before, limit)
    }
    fn read(&self, consumer: &str, output: &str, limit: usize) -> LogResult<Vec<Delivery>> {
        Log::read(&self.bus, consumer, output, limit)
    }
    fn ack(&self, consumer: &str, delivery: &Delivery) -> LogResult<()> {
        if self.cut.get() {
            return Err(Box::new(priory_intake::log::Unreachable("cut".to_owned())));
        }
        *self.acks.lock().unwrap() += 1;
        Log::ack(&self.bus, consumer, delivery)
    }
    fn backlog(&self, output: &str) -> LogResult<Vec<(String, u64)>> {
        Log::backlog(&self.bus, output)
    }
}

/// A log in the folder `name` holding a grant, its revocation, a takeover of its session and a
/// grant of another runner, and a gateway state that has read none of them.
fn logged(name: &str) -> (Cut, Connection) {
    let dir = std::env::temp_dir().join(format!("priory-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bus = herdr_bus::Bus::open(&dir.join("bus.db")).unwrap();
    Log::declare(&bus, &Output::new(OUTPUT)).unwrap();
    let grant = |id: &str, run: i64, runner: &str| {
        Message::new(
            GRANTED,
            json!({ "grant": id, "session": "session_01", "seconds": 60, "task": "cli:a",
                "run": run, "runner": runner }),
        )
    };
    for message in [
        grant("g1", 1, "desk"),
        Message::new(REVOKED, json!({ "grant": "g1" })),
        grant("g2", 2, "desk"),
        grant("g3", 3, "other"),
    ] {
        Log::publish(&bus, OUTPUT, &message).unwrap();
    }
    let log = Cut {
        bus,
        acks: Mutex::new(0),
        cut: Cell::new(false),
    };
    (log, open(Path::new(":memory:")).unwrap())
}

/// Each grant as a line: id, session, run and revoked. Each log stamps its grants with its own
/// clock, so two logs' deadlines differ by a second when one ticks between them: the line leaves
/// the deadline out, and each one must be set and in the future.
fn grants(db: &Connection) -> Vec<String> {
    let now = priory_runtime::clock::wall().as_second();
    db.prepare("SELECT id, session, run, revoked, deadline FROM grants ORDER BY id")
        .unwrap()
        .query_map([], |row| {
            let (id, session, run): (String, Option<String>, Option<i64>) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            let (revoked, deadline): (bool, Option<i64>) = (row.get(3)?, row.get(4)?);
            assert!(
                deadline.is_some_and(|deadline| deadline > now),
                "grant {id} has deadline {deadline:?}, not after {now}"
            );
            Ok(format!("{id} {session:?} {run:?} {revoked}"))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn a_read_is_acknowledged_once_and_a_read_handed_again_after_a_crash_ends_alike() {
    let (log, db) = logged("gateway-clean");
    gate().sync(&log, &db).unwrap();
    let clean = grants(&db);
    assert_eq!(
        *log.acks.lock().unwrap(),
        1,
        "one acknowledgement for 4 messages"
    );
    assert!(clean[0].starts_with("g2 "), "{clean:?}");

    let (log, db) = logged("gateway-crash");
    log.cut.set(true);
    assert!(gate().sync(&log, &db).is_err());
    assert_eq!(
        grants(&db),
        clean,
        "the read committed before its acknowledgement"
    );
    log.cut.set(false);
    gate().sync(&log, &db).unwrap();

    assert_eq!(grants(&db), clean);
    assert_eq!(*log.acks.lock().unwrap(), 1);
}
