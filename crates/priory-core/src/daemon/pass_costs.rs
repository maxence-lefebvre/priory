//! What each part of a daemon pass costs on a large state, statement by statement. Run it with:
//!
//! ```sh
//! env -u TMUX TMUX_TMPDIR=$(mktemp -d) cargo test -p priory-core --release --lib pass_costs -- --ignored --nocapture
//! ```
//!
//! It seeds the state that `test_support::seed` describes, runs the pass's database steps once
//! with SQLite's profile hook on, and prints each statement that took at least a millisecond in
//! all, with its query plan. `LOAD_SCALE` multiplies the seeded counts. `PASS_DB` names a state
//! file to run on instead of the seed: give it a copy, since the steps write to it. Unset `TMUX`
//! and set `TMUX_TMPDIR` to an empty folder: the runs phase asks tmux about the live runs.
//!
//! The messages phase drains a log of `3 * DRAIN` check runs and flushes 20 queued held
//! messages, and counts each call on the log. The writes phase stores and changes 1,000 rows of
//! each table the pass's indexes cover, and the JSON gives each one's size on disk. The last line, `speed {...}`, is the JSON that
//! `scripts/bench/speed.py` reads.

use super::test_support::{Counts, seed, workflow};
use super::*;
use herdr_bus::{Message, Seq, Stored, Timestamp, Uuid};
use priory_intake::log::{Delivery, Recent};
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use serde_json::json;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::channel;

thread_local! {
    /// Each statement's SQL, with how often it ran, its time and the bytes it read, in all.
    static PROFILED: RefCell<BTreeMap<String, (u32, Duration, u64)>> = RefCell::default();
    /// The bytes read when the last statement started.
    static READ: RefCell<Option<u64>> = const { RefCell::new(None) };
    /// Every statement's SQL since the last `ran`.
    static RAN: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

/// Every statement's SQL that a phase ran since the last call.
pub(super) fn ran() -> BTreeSet<String> {
    RAN.take()
}

fn profiled(event: TraceEvent<'_>) {
    if let TraceEvent::Stmt(..) = event {
        let now = read_bytes();
        READ.set(now);
    }
    if let TraceEvent::Profile(statement, took) = event {
        let sql = statement.sql().to_string();
        RAN.with_borrow_mut(|ran| ran.insert(sql.clone()));
        let now = read_bytes();
        let read =
            READ.with_borrow(|started| now.zip(*started).map_or(0, |(now, started)| now - started));
        PROFILED.with_borrow_mut(|profiled| {
            let entry = profiled.entry(sql).or_default();
            entry.0 += 1;
            entry.1 += took;
            entry.2 += read;
        });
    }
}

/// The bytes this process read through system calls, page cache hits included. Linux only.
fn read_bytes() -> Option<u64> {
    let io = fs::read_to_string("/proc/self/io").ok()?;
    io.lines()
        .find_map(|line| line.strip_prefix("rchar: "))?
        .parse()
        .ok()
}

/// A log that counts each call, by its name, before it passes it on.
struct Counted<'a> {
    log: &'a dyn Log,
    calls: RefCell<BTreeMap<&'static str, u32>>,
}

impl Counted<'_> {
    fn count(&self, call: &'static str) {
        *self.calls.borrow_mut().entry(call).or_default() += 1;
    }

    fn take(&self) -> BTreeMap<&'static str, u32> {
        std::mem::take(&mut self.calls.borrow_mut())
    }
}

impl Log for Counted<'_> {
    fn declare(&self, output: &herdr_bus::Output) -> log::Result<()> {
        self.count("declare");
        self.log.declare(output)
    }
    fn publish(&self, output: &str, message: &Message) -> log::Result<Seq> {
        self.count("publish");
        self.log.publish(output, message)
    }
    fn publish_all(&self, output: &str, messages: &[Message]) -> log::Result<()> {
        self.count("publish_all");
        self.log.publish_all(output, messages)
    }
    fn message(&self, seq: Seq) -> log::Result<Stored> {
        self.count("message");
        self.log.message(seq)
    }
    fn messages(
        &self,
        output: &str,
        before: Option<Seq>,
        limit: usize,
    ) -> log::Result<Vec<Stored>> {
        self.count("messages");
        self.log.messages(output, before, limit)
    }
    fn read(&self, consumer: &str, output: &str, limit: usize) -> log::Result<Vec<Delivery>> {
        self.count("read");
        self.log.read(consumer, output, limit)
    }
    fn ack(&self, consumer: &str, delivery: &Delivery) -> log::Result<()> {
        self.count("ack");
        self.log.ack(consumer, delivery)
    }
    fn backlog(&self, output: &str) -> log::Result<Vec<(String, u64)>> {
        self.count("backlog");
        self.log.backlog(output)
    }
    fn recent(
        &self,
        output: &str,
        kind: &str,
        after: Option<Seq>,
        depth: usize,
        since: Timestamp,
    ) -> log::Result<Recent> {
        self.count("recent");
        self.log.recent(output, kind, after, depth, since)
    }
    fn holds(&self, output: &str, ids: &[Uuid], after: Seq) -> log::Result<HashSet<Uuid>> {
        self.count("holds");
        self.log.holds(output, ids, after)
    }
}

/// What one step of the pass cost.
pub(super) struct Phase {
    name: String,
    took: Duration,
    statements: u32,
    read: Option<u64>,
    /// The bytes of `read` that no statement read.
    outside: Option<u64>,
    log: BTreeMap<&'static str, u32>,
}

impl Phase {
    fn json(&self) -> serde_json::Value {
        json!({
            "phase": self.name,
            "ms": self.took.as_secs_f64() * 1e3,
            "statements": self.statements,
            "read_bytes": self.read,
            "read_outside_sql_bytes": self.outside,
            "log_calls": self.log,
        })
    }
}

/// Runs `step` with the profile hook on, prints its time and its statements over 1 ms, and
/// returns what it cost.
fn timed(db: &mut Connection, name: &str, step: impl FnOnce(&mut Connection)) -> Phase {
    PROFILED.with_borrow_mut(BTreeMap::clear);
    db.trace_v2(
        TraceEventCodes::SQLITE_TRACE_STMT | TraceEventCodes::SQLITE_TRACE_PROFILE,
        Some(profiled),
    );
    let before = read_bytes();
    let started = priory_runtime::clock::stopwatch();
    step(db);
    let took = started.elapsed();
    let after = read_bytes();
    let read = after.zip(before).map(|(after, before)| after - before);
    db.trace_v2(TraceEventCodes::empty(), None);
    let inside: u64 =
        PROFILED.with_borrow(|profiled| profiled.values().map(|(.., read)| read).sum());
    // The bytes no statement read: the Rust code around them, such as a transcript's.
    let outside = read.map_or(0, |read| read.saturating_sub(inside));
    let statements =
        PROFILED.with_borrow(|profiled| profiled.values().map(|(count, ..)| count).sum());
    let megabytes = read.map_or("?".to_owned(), |read| format!("{:.1}", read as f64 / 1e6));
    let outside_mb = outside as f64 / 1e6;
    println!(
        "== {name}: {took:.1?}, {statements} statements, {megabytes} MB read, {outside_mb:.1} MB of it outside SQL"
    );
    let mut slow: Vec<_> = PROFILED.with_borrow(|profiled| {
        profiled
            .iter()
            .filter(|(_, (_, took, read))| *took >= Duration::from_millis(1) || *read >= 1 << 20)
            .map(|(sql, (count, took, read))| (sql.clone(), *count, *took, *read))
            .collect()
    });
    slow.sort_by_key(|(_, _, took, _)| std::cmp::Reverse(*took));
    for (sql, count, took, read) in slow {
        let short: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
        let read = read as f64 / 1e6;
        println!("-- {took:.1?} and {read:.1} MB in {count} runs: {short}");
        let plan = db
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .and_then(|mut plan| {
                // Bound as nulls: the plan depends on the SQL, not on the values.
                let nulls = vec![rusqlite::types::Null; plan.parameter_count()];
                plan.query_map(rusqlite::params_from_iter(nulls), |row| {
                    row.get::<_, String>(3)
                })?
                .collect::<Result<Vec<_>, _>>()
            })
            .unwrap_or_else(|error| vec![format!("(no plan: {error})")]);
        for line in plan {
            println!("     {line}");
        }
    }
    Phase {
        name: name.to_owned(),
        took,
        statements,
        read,
        outside: read.map(|_| outside),
        log: BTreeMap::new(),
    }
}

/// The state to measure, and its path: a copy that `PASS_DB` names, or the seed in `dir`.
fn state(dir: &Path) -> (Connection, PathBuf, serde_json::Value) {
    if let Ok(path) = std::env::var("PASS_DB") {
        let db = state::migrate_at(Path::new(&path)).unwrap();
        let tasks: i64 = db
            .query_row("SELECT count(*) FROM tasks", [], |row| row.get(0))
            .unwrap();
        return (db, path.into(), json!({ "state": "file", "tasks": tasks }));
    }
    let path = dir.join("state.db");
    let db = state::open_at(&path).unwrap();
    let counts = Counts::scaled();
    let started = priory_runtime::clock::stopwatch();
    seed(&db, &counts);
    println!(
        "seeded {} tasks, {} runs of which {} live, {} actions, {} waits, {} outbox and {} inbox rows in {:.1?}",
        counts.tasks,
        counts.runs,
        counts.live,
        counts.actions,
        counts.waits,
        counts.outbox,
        counts.inbox,
        started.elapsed()
    );
    db.execute_batch("ANALYZE").unwrap();
    let seeded = json!({
        "state": "seed", "tasks": counts.tasks, "runs": counts.runs, "actions": counts.actions,
        "waits": counts.waits, "inbox": counts.inbox, "outbox": counts.outbox, "live": counts.live,
    });
    (db, path, seeded)
}

#[test]
#[ignore = "seeds 300,000 inbox rows: run it by name, in a release build"]
fn pass_costs() {
    // The runs phase asks tmux about the live runs, and kills the ones it finds dead.
    assert!(
        std::env::var_os("TMUX_TMPDIR").is_some() && std::env::var_os("TMUX").is_none(),
        "unset TMUX and set TMUX_TMPDIR to an empty folder, so the pass asks no tmux server of this machine"
    );
    let dir = std::env::temp_dir().join(format!("priory-pass-costs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("workflows")).unwrap();
    fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
    fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
    let factory = priory_factory::rules::validated(&dir).unwrap();
    let (mut db, path, seeded) = state(&dir);
    let mut phases = pass(&mut db, &path, &dir, &factory);
    phases.extend(writes(&mut db));
    println!(
        "speed {}",
        json!({
            "bench": "pass",
            "seeded": seeded,
            "phases": phases.iter().map(Phase::json).collect::<Vec<_>>(),
            "sizes": sizes(&db),
        })
    );
    drop(db);
    fs::remove_dir_all(&dir).unwrap();
}

/// How many builds wait for memory in `gate_costs`, each in a task with a live run.
const WAITING: i64 = 20;

/// The signals phase of a pass in which `WAITING` commands each poll their waiting grant once, on
/// the seeded state with `WAITING` more live runs. Run it as `pass_costs`, with `gate_costs`.
#[test]
#[ignore = "seeds 300,000 inbox rows: run it by name, in a release build"]
fn gate_costs() {
    assert!(
        std::env::var_os("TMUX_TMPDIR").is_some() && std::env::var_os("TMUX").is_none(),
        "unset TMUX and set TMUX_TMPDIR to an empty folder, so the pass asks no tmux server of this machine"
    );
    let dir = std::env::temp_dir().join(format!("priory-gate-costs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("workflows")).unwrap();
    fs::write(dir.join("factory.toml"), "name = \"t\"\n").unwrap();
    fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
    let factory = priory_factory::rules::validated(&dir).unwrap();
    let (mut db, _, seeded) = state(&dir);
    let pid = std::process::id();
    let first: i64 = db
        .query_row("SELECT max(id) + 1 FROM tasks", [], |row| row.get(0))
        .unwrap();
    // Each grant asks for more than the machine has, so it waits, and this process holds it.
    db.execute_batch(&format!(
        "WITH RECURSIVE n (i) AS (SELECT {first} UNION ALL SELECT i + 1 FROM n
           WHERE i < {first} + {WAITING} - 1)
         INSERT INTO tasks (id, key, workflow, step, state, trigger, source, repo)
           SELECT i, 'cli:gate-' || i, 'w', 'a', 'running', 'cli', 'gate-' || i, 'acme/shop' FROM n;
         INSERT INTO runs (task, step, agent, tmux, session)
           SELECT id, 'a', 'implementer', 'priory-gate', 'gate-' || id FROM tasks WHERE id >= {first};
         INSERT INTO grants (bytes, pid, started, task, command, created)
           SELECT 1 << 50, {pid}, {started}, id, 'cargo build',
             strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-600 seconds')
           FROM tasks WHERE id >= {first};",
        started = memory::start_time(pid).unwrap(),
    ))
    .unwrap();
    let grants: Vec<i64> = db
        .prepare("SELECT id FROM grants ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let trace = Trace {
        factory: &factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };
    let kit = crate::kit::Fetchers::new(&db, &factory, &dir).unwrap();
    // This process is the daemon, so its lines come from a person.
    let peer = Peer::Process(pid);
    let polls = |db: &mut Connection| {
        for grant in &grants {
            let line = json!({ "memory": "poll", "grant": grant }).to_string();
            let line = runtime::envelope(&line);
            take(db, &line, peer, &trace, None, kit.current()).unwrap();
        }
    };
    let phases = [
        timed(
            &mut db,
            "signals: the first poll of each waiting build",
            polls,
        ),
        timed(&mut db, "signals: the next poll of each", polls),
    ];
    println!(
        "speed {}",
        json!({
            "bench": "gate",
            "seeded": seeded,
            "waiting": WAITING,
            "phases": phases.iter().map(Phase::json).collect::<Vec<_>>(),
        })
    );
    drop(db);
    fs::remove_dir_all(&dir).unwrap();
}

/// The pass's database steps on `db`, the state at `path`, with the factory of `dir`, each timed
/// as a phase.
pub(super) fn pass(db: &mut Connection, path: &Path, dir: &Path, factory: &Factory) -> Vec<Phase> {
    let trace = Trace {
        factory,
        revision: None,
        machine: None,
        runner: None,
        usage: |_, _| None,
    };
    let share = Share::of(factory, None);
    let kit = crate::kit::Fetchers::new(db, factory, dir).unwrap();
    let (_sender, socket) = channel();
    let mut lines = Lines {
        socket: &socket,
        waiting: VecDeque::new(),
        again: None,
    };
    let head = |_: &Path, _: &str| None;
    let now = intake::now().unwrap();
    let mut phases = Vec::new();

    phases.push(timed(db, "runners::prune", |db| {
        runners::prune(db, PRUNED_A_PASS).unwrap();
    }));
    let mut tend_once = |db: &mut Connection| {
        tend(
            db,
            &trace,
            &share,
            dir,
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
        )
        .unwrap();
    };
    phases.push(timed(db, "tend (the runs phase)", &mut tend_once));
    phases.push(timed(db, "tend again", &mut tend_once));
    // As the web server, a hook or a command does between two passes of the live daemon.
    state::open_at(path)
        .unwrap()
        .execute(
            "UPDATE tasks SET changed = changed WHERE id = (SELECT max(id) FROM tasks)",
            [],
        )
        .unwrap();
    phases.push(timed(
        db,
        "tend after another process wrote",
        &mut tend_once,
    ));
    phases.push(timed(db, "autopilot::tick", |db| {
        crate::autopilot::tick(db, &trace, &head).unwrap();
    }));
    phases.push(timed(db, "tools::heard_all", |db| {
        tools::heard_all(db, &trace).unwrap();
    }));
    phases.push(timed(db, "gauge::time_out", |db| {
        crate::gauge::time_out(db, &trace).unwrap();
    }));
    phases.push(timed(db, "snooze::tick", |db| {
        snooze::tick(db, &trace).unwrap();
    }));
    phases.push(timed(db, "held::tick", |db| {
        crate::held::tick(db, &trace, now).unwrap();
    }));
    phases.push(timed(db, "report::attention::notice", |db| {
        crate::report::attention::notice(db, factory, &now.to_string()).unwrap();
    }));
    let runners = BTreeSet::new();
    let mut posted = crate::watches::Posted::default();
    phases.push(timed(db, "watches::post", |db| {
        crate::watches::post(db, "desk", &runners, now, &mut posted).unwrap();
    }));
    posted.settled();
    phases.push(timed(db, "watches::post, unchanged", |db| {
        crate::watches::post(db, "desk", &runners, now, &mut posted).unwrap();
    }));
    phases.push(timed(db, "routing a check run", |db| {
        let message = check_run(0);
        let tx = db.transaction().unwrap();
        state::handle_in(&tx, &message, &trace, None).unwrap();
        tx.commit().unwrap();
    }));
    phases.extend(messages(db, &trace, dir));
    phases
}

/// The rows written per transaction in each phase of `writes`, so the indexes' cost shows over the
/// commit's.
const WRITES: usize = 1000;

/// Each kind of row the pass's indexes cover, written as the daemon writes it, `WRITES` times.
fn writes(db: &mut Connection) -> Vec<Phase> {
    let steps = [
        (
            "writes: 1,000 prompts sent",
            "INSERT INTO outbox (task, run, text) SELECT min(id), (SELECT min(id) FROM runs), 'x'
               FROM tasks;
             UPDATE outbox SET state = 'attempted' WHERE id = last_insert_rowid();
             UPDATE outbox SET state = 'confirmed' WHERE id = last_insert_rowid();",
        ),
        (
            "writes: 1,000 waits fired",
            "INSERT INTO waits (task, run, kind, until) SELECT min(id), (SELECT min(id) FROM runs),
               'time', '2026-01-01T00:00:00Z' FROM tasks;
             UPDATE waits SET fired = 'x' WHERE id = last_insert_rowid();",
        ),
        (
            "writes: 1,000 asks answered",
            "INSERT INTO asks (task, run, step, kind, question, options)
               SELECT min(id), (SELECT min(id) FROM runs), 's', 'agent', 'q', '[]' FROM tasks;
             UPDATE asks SET answer = 'a' WHERE id = last_insert_rowid();",
        ),
    ];
    steps
        .iter()
        .map(|(name, sql)| {
            timed(db, name, |db| {
                let tx = db.transaction().unwrap();
                for _ in 0..WRITES {
                    tx.execute_batch(sql).unwrap();
                }
                tx.commit().unwrap();
            })
        })
        .collect()
}

/// The bytes on disk of each table the pass's indexes cover, and of its indexes.
fn sizes(db: &Connection) -> serde_json::Value {
    let mut statement = db
        .prepare(
            "SELECT schema.tbl_name, sum(stat.pgsize) FILTER (WHERE schema.type = 'table'),
               coalesce(sum(stat.pgsize) FILTER (WHERE schema.type = 'index'), 0)
             FROM dbstat AS stat JOIN sqlite_schema AS schema ON schema.name = stat.name
             WHERE schema.tbl_name IN ('outbox', 'waits', 'asks', 'actions')
             GROUP BY schema.tbl_name ORDER BY schema.tbl_name",
        )
        .unwrap();
    let rows = statement
        .query_map([], |row| {
            Ok(
                json!({ "table": row.get::<_, String>(0)?, "bytes": row.get::<_, i64>(1)?,
                "index_bytes": row.get::<_, i64>(2)? }),
            )
        })
        .unwrap();
    serde_json::Value::Array(rows.collect::<Result<_, _>>().unwrap())
}

fn check_run(at: usize) -> Message {
    Message::new(
        "github.check_run.completed",
        json!({"repo": "acme/shop", "pull_request": 40 + at % 50, "head_sha": format!("{at:x}"),
            "name": format!("test ({})", at % 12), "conclusion": "success", "status": "completed"}),
    )
}

/// The messages phase: one quiet drain, the drains of a backlog of `3 * DRAIN` check runs until
/// none is left, and the flush of 20 queued held messages, each with its calls on the log.
fn messages(db: &mut Connection, trace: &Trace, dir: &Path) -> Vec<Phase> {
    let bus = herdr_bus::Bus::open(&dir.join("bus.db")).unwrap();
    Log::declare(&bus, &herdr_bus::Output::new(OUTPUT)).unwrap();
    let log = Counted {
        log: &bus,
        calls: RefCell::default(),
    };
    let consumer = runners::consumer(None);
    let drain = |db: &mut Connection, name: &str| {
        let mut caught_up = false;
        let mut phase = timed(db, name, |db| {
            caught_up =
                drain_some(&log, &consumer, db, trace, None, true, &mut |_| Ok(())).unwrap();
        });
        phase.log = log.take();
        (phase, caught_up)
    };
    let mut phases = vec![drain(db, "messages: a quiet drain").0];
    for at in 0..3 * DRAIN {
        Log::publish(&bus, OUTPUT, &check_run(at)).unwrap();
    }
    for pass in 1.. {
        let (phase, caught_up) = drain(db, &format!("messages: drain {pass} of a backlog"));
        phases.push(phase);
        if caught_up {
            break;
        }
    }
    for at in 0..20 {
        let held = Message::new(
            intake::TASK_HELD,
            json!({ "key": format!("github:acme/shop#{at}"), "runner": "desk", "state": "done" }),
        );
        db.execute(
            "INSERT INTO sends (message) VALUES (?1)",
            [serde_json::to_string(&held).unwrap()],
        )
        .unwrap();
    }
    let mut flush = timed(db, "messages: flush 20 held messages", |db| {
        runners::flush(db, &log).unwrap();
    });
    flush.log = log.take();
    phases.push(flush);
    phases
}
