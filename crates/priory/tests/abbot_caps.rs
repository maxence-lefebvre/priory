//! An abbot's `day` and `burn` caps count its wakes and its workers, and past `burn` its breaker
//! holds them with one ask (docs/reference/abbots.md#caps).

#[allow(dead_code)]
mod harness;

mod tmux_dir;

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::time::{Duration, Instant};
use tmux_dir::TmuxDir;

const WAKE: &str = r#"
start = "triage"

[[steps]]
id = "triage"
decides = "model"
agent = "triager"
prompt = "Sort the wake."
effect = "read"
next = { ignore = "done", note = "done", act = "done", ask = "done" }
"#;

const IMPLEMENT: &str = r#"
start = "implement"

[[steps]]
id = "implement"
decides = "model"
agent = "implementer"
prompt = "Implement the issue."
effect = "reversible"
next = { passed = "done", failed = "stop" }
"#;

const TRIGGER: &str = r#"
source = "github"
repo = "owner/repo"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "wake"
key = "issue.number"
band = "today"
"#;

const IMPLEMENTER: &str =
    "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\n+++\n";

const TRIAGER: &str =
    "+++\ndescription = \"Sorts wakes.\"\nharness = \"claude-code\"\nmodel = \"m1\"\n+++\n";

const PRICES: &str = "[m1]\ninput = 1.0\noutput = 1.0\ncache_read = 0.0\ncache_write = 0.0\n";

/// Tuesday 11:00 UTC; the next budget day starts at midnight.
const NOW: &str = "2026-11-17T11:00:00Z";

struct Setup {
    dir: PathBuf,
    tmux: TmuxDir,
    daemon: Option<Child>,
    /// Whether the daemon logs each write of its loop.
    probe: bool,
}

impl Setup {
    /// The abbot Lookout under `caps`, with no room for any run, so a task its caps let through
    /// waits for room instead.
    fn new(name: &str, caps: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("abbot_caps")
            .join(name);
        priory_runtime::runtime::remove_sealed(&dir);
        let lookout = format!(
            "name = \"Lookout\"\nagent = \"implementer\"\nlane = \"me/lookout\"\ntriggers = [\"alerts\"]\nworkflows = [\"implement\"]\n\n[caps]\n{caps}"
        );
        for (path, content) in [
            ("factory/factory.toml", "name = \"demo\"\n".to_owned()),
            ("factory/prices.toml", PRICES.to_owned()),
            ("factory/workflows/wake.toml", WAKE.to_owned()),
            ("factory/workflows/implement.toml", IMPLEMENT.to_owned()),
            ("factory/triggers/alerts.toml", TRIGGER.to_owned()),
            (
                "factory/agents/implementer/agent.md",
                IMPLEMENTER.to_owned(),
            ),
            ("factory/agents/triager/agent.md", TRIAGER.to_owned()),
            ("factory/abbots/lookout.toml", lookout),
            (
                "proc/meminfo",
                "MemTotal: 67108864 kB\nMemFree: 1024 kB\nMemAvailable: 1024 kB\n".to_owned(),
            ),
            ("proc/loadavg", "0.00 0.00 0.00 1/100 12345\n".to_owned()),
            ("proc/sys/kernel/hostname", "runner\n".to_owned()),
        ] {
            let file = dir.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content).unwrap();
        }
        let setup = Setup {
            tmux: TmuxDir::new(&dir),
            dir,
            daemon: None,
            probe: false,
        };
        setup.ok(NOW, &["tasks"]);
        setup
    }

    fn factory(&self) -> String {
        self.dir.join("factory").to_str().unwrap().to_owned()
    }

    fn command(&self, now: &str) -> Command {
        let mut command = harness::priory();
        command
            .env_remove("TMUX")
            .env("TMUX_TMPDIR", self.tmux.path())
            .env("XDG_RUNTIME_DIR", self.tmux.path())
            .env("HERDR_BUS_DB", self.dir.join("bus.db"))
            .env("PRIORY_DB", self.dir.join("priory.db"))
            .env("PRIORY_HOME", self.dir.join("home"))
            .env("PRIORY_PROC", self.dir.join("proc"))
            .env("PRIORY_CGROUP", self.dir.join("cgroup"))
            .env("TZ", "UTC")
            .env("PRIORY_NOW", now);
        if self.probe {
            command.env("PRIORY_PROBE_WRITES", "1");
        }
        command
    }

    fn ok(&self, now: &str, args: &[&str]) -> String {
        let output: Output = self.command(now).args(args).output().unwrap();
        assert!(
            output.status.success(),
            "priory {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.dir.join("priory.db")).unwrap()
    }

    /// Task `id` of Lookout in `state`: a wake, or a worker, which `priory add` starts as `cli`.
    fn task(&self, id: i64, worker: bool, state: &str) {
        queue(&self.db(), id, worker, state);
    }

    /// A model step of task `task`, `ago` minutes before `NOW`, that spent `dollars`.
    fn spent(&self, task: i64, ago: i64, dollars: f64) {
        let data = json!({
            "workflow": "wake", "task": task.to_string(), "step": "triage", "decider": "model",
            "outcome": "act", "model": "m1",
            "tokens": { "input": (dollars * 1_000_000.0) as i64, "output": 0, "cache_read": 0, "cache_write": 0 },
        });
        self.db()
            .execute(
                "INSERT INTO trace (id, type, time, event) VALUES
                 (lower(hex(randomblob(16))), 'factory.step.ended',
                  strftime('%Y-%m-%dT%H:%M:%S.000Z', ?1, ?2), json_object('data', json(?3)))",
                rusqlite::params![NOW, format!("-{ago} minutes"), data.to_string()],
            )
            .unwrap();
    }

    /// Adds `dollars` of tokens to the open step of task `task`, `ago` minutes before `NOW`, as a
    /// read of its run's transcript does.
    fn open(&self, task: i64, ago: i64, dollars: f64) {
        let input = (dollars * 1_000_000.0) as i64;
        self.db()
            .execute(
                "UPDATE tasks SET model = 'm1', tokens = json_object(
                   'input', coalesce(json_extract(tokens, '$.input'), 0) + ?2,
                   'output', 0, 'cache_read', 0, 'cache_write', 0) WHERE id = ?1",
                rusqlite::params![task, input],
            )
            .unwrap();
        self.db()
            .execute(
                "UPDATE step_tokens SET time = strftime('%Y-%m-%dT%H:%M:%S.000Z', ?2, ?3)
                 WHERE rowid = (SELECT max(rowid) FROM step_tokens WHERE task = ?1)",
                rusqlite::params![task, NOW, format!("-{ago} minutes")],
            )
            .unwrap();
    }

    /// Starts the daemon at `now`, after stopping the one before, and waits until it listens.
    fn start(&mut self, now: &str) {
        self.stop();
        let log = fs::File::create(self.dir.join("daemon.log")).unwrap();
        self.daemon = Some(
            self.command(now)
                .args(["daemon", &self.factory()])
                .current_dir(&self.dir)
                .stderr(log)
                .spawn()
                .unwrap(),
        );
        let socket =
            priory_runtime::runtime::socket_in(Some(self.tmux.path()), &self.dir.join("home"));
        let deadline = Instant::now() + Duration::from_secs(30);
        while !socket.exists() {
            assert!(Instant::now() < deadline, "the daemon never listened");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn stop(&mut self) {
        if let Some(mut daemon) = self.daemon.take() {
            let _ = daemon.kill();
            let _ = daemon.wait();
        }
        let socket =
            priory_runtime::runtime::socket_in(Some(self.tmux.path()), &self.dir.join("home"));
        let _ = fs::remove_file(socket);
    }

    /// The reason of `task` once `done` holds for it.
    fn until(&self, task: i64, done: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let reason = self.reason(task);
            if done(&reason) {
                return reason;
            }
            assert!(
                Instant::now() < deadline,
                "task {task} still reads {reason:?}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn reason(&self, task: i64) -> String {
        self.db()
            .query_row(
                "SELECT coalesce(reason, '') FROM tasks WHERE id = ?1",
                [task],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// The open asks: id, question and options.
    fn asks(&self) -> Vec<(i64, String, String)> {
        self.db()
            .prepare("SELECT id, question, options FROM asks WHERE answer IS NULL ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn abbot(&self, now: &str) -> Value {
        let listed: Value =
            serde_json::from_str(&self.ok(now, &["abbots", &self.factory(), "--json"])).unwrap();
        listed["abbots"][0].clone()
    }

    fn running(&mut self) -> bool {
        let daemon = self.daemon.as_mut().expect("a daemon was started");
        daemon.try_wait().unwrap().is_none()
    }

    fn log(&self) -> String {
        fs::read_to_string(self.dir.join("daemon.log")).unwrap()
    }

    /// Waits until the probe has logged no write for 3 s, three passes, so the daemon did the work
    /// its state held.
    fn settle(&mut self) {
        let writes = |log: &str| log.matches("priory probe:").count();
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut seen = writes(&self.log());
        loop {
            std::thread::sleep(Duration::from_secs(3));
            assert!(self.running(), "{}", self.log());
            let now = writes(&self.log());
            if now == seen {
                return;
            }
            assert!(Instant::now() < deadline, "it kept writing: {}", self.log());
            seen = now;
        }
    }

    fn answer(&self, ask: i64, answer: &str) {
        let ask = ask.to_string();
        self.ok(NOW, &["answer", "--revision", "1", &ask, answer]);
    }
}

/// Task `id` of Lookout in `state` in `db`: a wake, or a worker, which `priory add` starts as `cli`.
fn queue(db: &rusqlite::Connection, id: i64, worker: bool, state: &str) {
    let (workflow, step, trigger) = match worker {
        true => ("implement", "implement", "cli"),
        false => ("wake", "triage", "alerts"),
    };
    db.execute(
        "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger,
               source, entered, labels)
             VALUES (?1, 'task-' || ?1, ?2, ?3, ?4, 'today', 'me/lookout', 0, ?5, 's', ?6,
               '{\"abbot\":\"lookout\"}')",
        rusqlite::params![id, workflow, step, state, trigger, NOW],
    )
    .unwrap();
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.stop();
    }
}

const PAUSED: &str = "waits: abbot lookout paused by its breaker, until a person answers its ask";

const QUESTION: &str = "Lookout spent $1.20 in the last hour, over its $1.00 an hour. 1 wake waits. Resume, or stay paused until 00:00? Answer to release; dismiss and cancel do not.";

/// A wake spent $1.20 in the last hour, over `burn = 1.0`, with wake 2 and worker 3 queued, and a
/// running daemon that saw it.
fn burst(name: &str) -> Setup {
    burst_with(name, false)
}

/// `burst`, with the daemon's writes logged when `probe` holds.
fn burst_with(name: &str, probe: bool) -> Setup {
    let mut setup = Setup::new(name, "burn = 1.0\n");
    setup.probe = probe;
    setup.task(1, false, "done");
    setup.spent(1, 10, 1.2);
    setup.task(2, false, "queued");
    setup.task(3, true, "queued");
    setup.start(NOW);
    setup.until(3, |reason| !reason.is_empty());
    setup
}

/// Whether a reason is any other than an abbot cap's.
fn released(reason: &str) -> bool {
    !reason.is_empty() && !reason.contains("abbot lookout")
}

#[test]
fn a_workers_spend_counts_against_its_abbots_day() {
    let mut setup = Setup::new("day", "day = 2.0\n");
    setup.task(1, false, "done");
    setup.task(2, true, "done");
    setup.spent(1, 120, 0.5);
    setup.spent(2, 60, 1.5);
    setup.task(3, false, "queued");

    setup.start(NOW);

    assert_eq!(
        setup.until(3, |reason| !reason.is_empty()),
        "waits: abbot lookout spent $2.00 of its day cap of $2.00; its wakes and workers wait for the next budget day"
    );
    assert!(setup.asks().is_empty());
    let abbot = setup.abbot(NOW);
    assert_eq!(abbot["state"], "capped");
    assert_eq!(abbot["spend"]["today"], 2.0);
    assert_eq!(abbot["spend"]["day"], 2.0);
}

#[test]
fn a_burst_over_burn_holds_the_lane_and_its_workers_with_one_ask() {
    let setup = burst("burst");

    assert_eq!([setup.reason(2), setup.reason(3)], [PAUSED, PAUSED]);
    let asks = setup.asks();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0].1, QUESTION);
    assert_eq!(asks[0].2, r#"["resume","stay paused until 00:00"]"#);
    let picked: [Option<String>; 3] = setup
        .db()
        .query_row(
            "SELECT recommendation, confidence, CAST(run AS TEXT) FROM asks WHERE id = ?1",
            [asks[0].0],
            |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?]),
        )
        .unwrap();
    // No confidence and no run: neither auto_answer nor autopilot takes the recommendation.
    assert_eq!(
        picked,
        [Some("stay paused until 00:00".to_owned()), None, None]
    );
    let abbot = setup.abbot(NOW);
    let task: i64 = setup
        .db()
        .query_row("SELECT task FROM asks WHERE id = ?1", [asks[0].0], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(abbot["state"], "paused");
    assert_eq!(abbot["breaker"], json!({ "ask": asks[0].0, "task": task }));
}

#[test]
fn a_second_burst_while_the_breaker_holds_puts_no_second_ask() {
    let setup = burst("second-burst");
    setup.spent(1, 5, 3.0);
    setup.task(10, false, "queued");

    assert_eq!(setup.until(10, |reason| !reason.is_empty()), PAUSED);
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(setup.asks().len(), 1);
}

#[test]
fn resume_releases_the_lane_for_the_rest_of_the_hour() {
    let setup = burst("resume");
    let ask = setup.asks()[0].0;

    setup.answer(ask, "resume");

    for task in [2, 3] {
        setup.until(task, released);
    }
    assert!(setup.asks().is_empty());
    let abbot = setup.abbot(NOW);
    assert_ne!(abbot["state"], "paused");
    assert_eq!(abbot["breaker"], Value::Null);
}

#[test]
fn stay_paused_holds_until_the_named_time_then_releases_by_itself() {
    let mut setup = burst("stay");
    let ask = setup.asks()[0].0;

    setup.answer(ask, "stay paused until 00:00");
    let held = setup.until(2, |reason| reason != PAUSED);
    setup.start("2026-11-18T00:05:00Z");

    assert_eq!(
        held,
        "waits: abbot lookout paused by its breaker until 00:00"
    );
    setup.until(2, released);
    assert!(setup.asks().is_empty());
}

#[test]
fn a_message_to_a_paused_abbot_waits_for_the_breakers_answer_then_starts() {
    let setup = burst("message");
    setup.ok(
        NOW,
        &[
            "abbot",
            &setup.factory(),
            "say",
            "lookout",
            "Why the pause?",
        ],
    );
    let message = || -> Option<String> {
        setup
            .db()
            .query_row(
                "SELECT coalesce(reason, '') FROM tasks WHERE key = 'abbot:lookout'",
                [],
                |row| row.get(0),
            )
            .ok()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while message().is_none_or(|reason| reason.is_empty()) {
        assert!(Instant::now() < deadline, "no message wake yet");
        std::thread::sleep(Duration::from_millis(100));
    }
    let held = message().unwrap();
    let ask = setup.asks()[0].0;

    setup.answer(ask, "stay paused until 00:00");

    assert_eq!(
        held,
        "waits: abbot lookout paused by its breaker; the message starts a wake once a person answers its ask"
    );
    while message().is_none_or(|reason| !released(&reason)) {
        assert!(
            Instant::now() < deadline,
            "the message reads {:?}",
            message()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        setup.until(2, |reason| reason != PAUSED),
        "waits: abbot lookout paused by its breaker until 00:00"
    );
}

#[test]
fn the_breakers_ask_outlives_the_abbots_tasks_and_a_restart() {
    let mut setup = burst("outlives");
    let listed = setup.ok(NOW, &["abbots", &setup.factory()]);
    assert!(
        listed
            .lines()
            .any(|line| line.contains("\tpaused\t$1.20\t")),
        "{listed}"
    );

    for task in ["2", "3"] {
        setup.ok(NOW, &["cancel", task]);
    }
    setup.start(NOW);
    setup.task(10, false, "queued");
    assert_eq!(setup.until(10, |reason| !reason.is_empty()), PAUSED);
    let asks = setup.asks();
    assert_eq!(asks.len(), 1, "{asks:?}");
    let desk = setup.ok(NOW, &["desk"]);
    assert!(
        desk.contains("Lookout paused by its breaker") || desk.contains(QUESTION),
        "{desk}"
    );

    setup.answer(asks[0].0, "resume");

    setup.until(10, released);
    assert!(setup.asks().is_empty());
}

#[test]
fn priory_abbots_says_when_no_rate_prices_its_percent_caps() {
    let setup = Setup::new("unpriced", "day = \"2%\"\n");
    fs::write(
        setup.dir.join("factory/factory.toml"),
        "name = \"demo\"\n\n[caps.usage.seven_day]\nceiling = 90\n",
    )
    .unwrap();

    let listed = setup.ok(NOW, &["abbots", &setup.factory()]);

    assert!(
        listed
            .lines()
            .any(|line| line.contains("\tasleep\t$0.00\t")),
        "{listed}"
    );
    assert_eq!(
        listed.lines().last(),
        Some("caps: no rate, percent caps hold nothing")
    );
}

const RELEASE: &str = "Answer to release; dismiss and cancel do not.";

impl Setup {
    /// The task that hosts the open breaker ask, and that ask.
    fn host(&self) -> (i64, i64) {
        self.open_host().expect("no open breaker ask")
    }

    fn open_host(&self) -> Option<(i64, i64)> {
        use rusqlite::OptionalExtension;
        self.db()
            .query_row(
                "SELECT asks.task, asks.id FROM asks JOIN tasks ON tasks.id = asks.task
                 WHERE tasks.source = 'abbot-breaker' AND asks.answer IS NULL
                 AND asks.withdrawn IS NULL ORDER BY asks.id DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .unwrap()
    }

    /// The stderr of a priory command that must fail.
    fn refused(&self, args: &[&str]) -> String {
        let output = self.command(NOW).args(args).output().unwrap();
        assert!(!output.status.success(), "priory {args:?} went through");
        String::from_utf8_lossy(&output.stderr).into_owned()
    }

    /// The state and reason of `task`, and its runs, once a queued task added after it has its
    /// reason, so a tick passed since.
    fn after_a_tick(&self, task: i64, marker: i64) -> (String, String, i64) {
        self.task(marker, false, "queued");
        self.until(marker, |reason| !reason.is_empty());
        self.db()
            .query_row(
                "SELECT state, coalesce(reason, ''), (SELECT count(*) FROM runs WHERE task = ?1)
                 FROM tasks WHERE id = ?1",
                [task],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
    }
}

#[test]
fn dismissing_a_breakers_ask_is_refused_and_starts_no_run() {
    let setup = burst("host-dismiss");
    let (host, ask) = setup.host();

    let refused = setup.refused(&["dismiss", &ask.to_string()]);

    assert!(refused.contains(RELEASE), "{refused}");
    assert_eq!(
        setup.after_a_tick(host, 10),
        ("asleep".to_owned(), String::new(), 0)
    );
    assert_eq!(setup.host(), (host, ask));
}

#[test]
fn a_breakers_host_forced_ready_starts_no_run() {
    let setup = burst("host-ready");
    let (host, _) = setup.host();

    setup
        .db()
        .execute("UPDATE tasks SET state = 'ready' WHERE id = ?1", [host])
        .unwrap();

    assert_eq!(
        setup.after_a_tick(host, 10),
        ("ready".to_owned(), String::new(), 0)
    );
}

#[test]
fn saying_to_a_breakers_host_is_refused() {
    let setup = burst("host-say");
    let (host, _) = setup.host();

    let refused = setup.refused(&["say", &host.to_string(), "Continue your task."]);

    assert!(refused.contains(RELEASE), "{refused}");
    assert_eq!(setup.after_a_tick(host, 10).0, "asleep");
}

#[test]
fn a_cancelled_breakers_host_asks_again_and_never_revives() {
    let setup = burst("host-cancel");
    let (host, ask) = setup.host();

    let cancelled = setup.ok(NOW, &["cancel", &host.to_string()]);

    assert!(
        cancelled.contains(&format!(
            "abbot lookout's breaker asks again on the next tick. {RELEASE}"
        )),
        "{cancelled}"
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while setup.open_host().is_none_or(|(_, again)| again == ask) {
        assert!(Instant::now() < deadline, "the breaker never asked again");
        std::thread::sleep(Duration::from_millis(100));
    }
    let task = host.to_string();
    for revive in [
        vec!["revive", &task],
        vec!["revive", &task, "--step", "implement"],
    ] {
        let refused = setup.refused(&revive);
        assert!(refused.contains(RELEASE), "{revive:?}: {refused}");
    }
    let (state, _, runs) = setup.after_a_tick(host, 10);
    assert_eq!((state.as_str(), runs), ("dropped", 0));
}

#[test]
fn a_file_an_early_build_of_schema_201_wrote_migrates_and_trips_the_breaker() {
    let mut setup = Setup::new("early-201", "burn = 1.0\n");
    setup
        .db()
        .execute_batch(
            "DROP TABLE abbot_notices;
             DROP INDEX trace_by_type_time;
             CREATE INDEX trace_by_time ON trace (time);
             PRAGMA user_version = 201;",
        )
        .unwrap();
    setup.task(1, false, "done");
    setup.spent(1, 10, 1.2);
    setup.task(2, false, "queued");

    setup.start(NOW);

    assert_eq!(setup.until(2, |reason| !reason.is_empty()), PAUSED);
    assert_eq!(setup.asks().len(), 1);
    let indexes: Vec<String> = setup
        .db()
        .prepare("SELECT name FROM sqlite_master WHERE name IN ('trace_by_time', 'trace_by_type_time', 'abbot_notices')")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(indexes.len(), 3, "{indexes:?}");
}

/// Holds the state's write lock from another connection for `held`, with wake 10 queued under it.
fn hold(setup: &Setup, held: Duration) -> std::thread::JoinHandle<()> {
    let db = setup.db();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    queue(&db, 10, false, "queued");
    std::thread::spawn(move || {
        std::thread::sleep(held);
        db.execute_batch("COMMIT").unwrap();
    })
}

#[test]
fn a_write_held_within_the_busy_timeout_delays_the_daemon_and_an_answer_and_loses_neither() {
    let mut setup = burst("held-write");
    let asks = setup.asks();

    let holder = hold(&setup, Duration::from_secs(2));
    setup.answer(asks[0].0, "resume");
    holder.join().unwrap();

    setup.until(10, released);
    setup.until(3, released);
    assert!(setup.asks().is_empty());
    assert!(setup.running(), "{}", setup.log());
}

#[test]
fn a_write_held_past_the_busy_timeout_keeps_the_daemon_up_and_it_applies_the_answer_once() {
    let mut setup = burst_with("held-past-timeout", true);
    // A lock that meets a step's real work still ends the daemon, so it waits for idle passes.
    setup.settle();
    let asks = setup.asks();
    let said = |log: &str| {
        log.matches("held the state file past the busy timeout")
            .count()
    };

    let held = setup.db();
    held.execute_batch("BEGIN IMMEDIATE").unwrap();
    queue(&held, 10, false, "queued");
    // An idle pass takes no write lock, so the answer is what meets it.
    let ask = asks[0].0.to_string();
    let answer = setup
        .command(NOW)
        .args(["answer", "--revision", "1", &ask, "resume"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while said(&setup.log()) == 0 {
        assert!(setup.running(), "{}", setup.log());
        assert!(Instant::now() < deadline, "{}", setup.log());
        std::thread::sleep(Duration::from_millis(100));
    }
    // Past a second busy timeout, so a second pass meets the lock too.
    std::thread::sleep(Duration::from_secs(6));
    held.execute_batch("COMMIT").unwrap();
    let answered = answer.wait_with_output().unwrap();
    assert!(
        answered.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&answered.stderr),
        setup.log()
    );

    setup.until(10, released);
    setup.until(3, released);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !setup.log().contains("the state file is free again") {
        assert!(Instant::now() < deadline, "{}", setup.log());
        std::thread::sleep(Duration::from_millis(100));
    }
    let log = setup.log();
    assert!(setup.running(), "{log}");
    assert!(setup.asks().is_empty());
    assert_eq!(said(&log), 1, "{log}");
    let replies: Vec<Option<String>> = setup
        .db()
        .prepare("SELECT reply FROM replies")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(replies.len(), 1, "one call took the answer: {replies:?}");
    assert!(
        replies[0]
            .as_deref()
            .is_some_and(|reply| reply.contains("Ok")),
        "{replies:?}"
    );
}

#[test]
fn an_idle_pass_takes_no_write_lock_on_an_empty_a_settled_a_held_or_a_waiting_state() {
    let probed = |name: &str, caps: &str| {
        let mut setup = Setup::new(name, caps);
        setup.probe = true;
        setup
    };
    let mut empty = probed("idle-empty", "burn = 1.0\n");
    let mut settled = probed("idle-settled", "burn = 1.0\n");
    settled.task(1, false, "done");
    settled.task(2, false, "asleep");
    settled.task(3, true, "done");
    settled.task(4, true, "asleep");
    let mut held = probed("idle-held", "burn = 1.0\n");
    held.task(1, false, "done");
    held.spent(1, 10, 1.2);
    held.task(2, false, "queued");
    held.task(3, true, "queued");
    // Caps that hold nothing, on a machine with no memory free: the head of the queue waits for room.
    let mut waiting = probed("idle-waiting", "burn = 1000.0\n");
    waiting.task(2, false, "queued");
    waiting.task(3, true, "queued");
    for setup in [&mut empty, &mut settled, &mut held, &mut waiting] {
        setup.start(NOW);
    }
    held.until(3, |reason| !reason.is_empty());
    waiting.until(3, |reason| !reason.is_empty());
    // The pass writes each task's reason before it opens the stall, in a later statement.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let stalled: i64 = waiting
            .db()
            .query_row(
                "SELECT count(*) FROM stalls WHERE ended IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        if stalled == 1 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the head waits for room, with {stalled} open stalls: {}",
            waiting.log()
        );
        std::thread::sleep(Duration::from_millis(100));
    }

    // Past the first passes, which do the work each state holds.
    std::thread::sleep(Duration::from_secs(8));
    let settled_at = [&empty, &settled, &held, &waiting].map(|setup| setup.log().len());
    std::thread::sleep(Duration::from_secs(5));

    let mut found = Vec::new();
    for ((setup, at), name) in [&mut empty, &mut settled, &mut held, &mut waiting]
        .into_iter()
        .zip(settled_at)
        .zip(["empty", "settled", "held", "waiting"])
    {
        let log = setup.log();
        assert!(setup.running(), "{log}");
        let mut writes: Vec<&str> = log[at..]
            .lines()
            .filter(|line| line.starts_with("priory probe:"))
            .collect();
        writes.sort_unstable();
        writes.dedup();
        if !writes.is_empty() {
            found.push(format!("{name}:\n{}", writes.join("\n")));
        }
    }
    assert!(
        found.is_empty(),
        "idle passes took the write lock:\n{}",
        found.join("\n")
    );
    // The probe names writes at all, so its silence above means something.
    assert!(
        held.log().contains("priory probe: a write in"),
        "{}",
        held.log()
    );
}

#[test]
fn a_sleeping_steps_tokens_spent_hours_ago_count_today_but_not_in_the_last_hour() {
    let setup = Setup::new("asleep", "burn = 15.0\nday = 25.0\n");
    setup.task(1, false, "asleep");
    setup.open(1, 240, 3.05);

    let spend = &setup.abbot(NOW)["spend"];

    assert_eq!(
        (&spend["hour"], &spend["today"]),
        (&json!(0.0), &json!(3.05))
    );
}

#[test]
fn an_open_steps_tokens_count_in_the_last_hour_only_for_the_part_spent_in_it() {
    let setup = Setup::new("woke", "burn = 15.0\nday = 25.0\n");
    setup.task(1, false, "running");
    setup.open(1, 240, 3.05);
    setup.open(1, 20, 0.1);

    let spend = &setup.abbot(NOW)["spend"];

    assert_eq!(
        (&spend["hour"], &spend["today"]),
        (&json!(0.1), &json!(3.15))
    );
}

#[test]
fn an_open_steps_tokens_spent_before_the_budget_day_count_in_neither_window() {
    let setup = Setup::new("yesterday", "burn = 15.0\nday = 25.0\n");
    setup.task(1, false, "asleep");
    setup.open(1, 12 * 60, 3.05);

    let spend = &setup.abbot(NOW)["spend"];

    assert_eq!(
        (&spend["hour"], &spend["today"]),
        (&json!(0.0), &json!(0.0))
    );
}
