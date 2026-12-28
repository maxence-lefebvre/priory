//! What a person or an agent waits for on the load test's state: a quiet daemon pass, each read a
//! page makes, the commands a run's hooks and tools call, and a request until the Desk shows it.
//! Run it with:
//!
//! ```sh
//! cargo test -p priory --test speed --release -- --ignored --nocapture
//! ```
//!
//! `LOAD_SCALE` multiplies every count, and `SPEED_RUNS` sets the runs of each measure, 7 by
//! default. It prints a table, then one line `speed {...}` of JSON that
//! `scripts/bench/speed.py` reads. It sets no budget: `load.rs` does.

#[allow(dead_code)]
mod harness;
#[allow(dead_code)]
mod loaded;

use loaded::*;
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

/// A workflow whose one step a person decides, so a request makes a task and an ask, and no run.
const ASK: &str = r#"
start = "decide"

[[steps]]
id = "decide"
decides = "human"
effect = "none"
options = ["go"]
next = { go = "done" }
"#;

/// The reads each page of the web view makes, by page.
const READS: &[(&str, &str)] = &[
    ("Desk", "/api/desk"),
    ("Desk", "/api/asks"),
    ("Desk", "/api/runs?live=1"),
    ("Work", "/api/queue"),
    ("Work", "/api/tasks"),
    ("Work", "/api/runs"),
    ("History", "/api/history"),
    ("History", "/api/attention"),
    ("Abbots", "/api/abbots"),
    ("Abbots", "/api/abbots/a0"),
    ("Abbots", "/api/abbots/order"),
    ("Task", "/api/tasks/1"),
    ("Review", "/api/tasks/1/review"),
    ("Inbox", "/api/inbox?unrouted=1"),
    ("Runbooks", "/api/runbooks"),
    ("Every page", "/api/links"),
    ("Every page", "/api/views"),
];

/// The reads whose body the server keeps until a table they read changes.
const BY_TABLES: [&str; 3] = ["/api/desk", "/api/asks", "/api/tasks"];

/// Another runner's asks, as many as the local ones and one in 100 open, each with an answer
/// sent to it, as a factory of several runners mirrors them. Gone once the reads are timed, so
/// the daemon meets the state the seed made.
fn seed_remote(db: &rusqlite::Connection, asks: i64) {
    db.execute_batch(
        "INSERT INTO runner (id, name) VALUES (1, 'here');
         INSERT INTO leases (runner, alive) VALUES ('there', 1795000000);",
    )
    .unwrap();
    for ask in 1..=asks {
        let state = if ask % 100 == 1 { "open" } else { "answered" };
        let data = json!({ "id": ask, "state": state, "since": NOW, "answered_at": NOW,
            "question": "Which?", "options": ["yes", "no"], "risk": [] });
        db.execute(
            "INSERT INTO remote_asks (runner, ask, version, data) VALUES ('there', ?1, 1, ?2)",
            rusqlite::params![ask, data.to_string()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO remote_submissions (submission, runner, ask, revision, verb, text, sent)
             VALUES ('s' || ?1, 'there', ?1, 1, 'answer', 'yes', ?2)",
            rusqlite::params![ask, NOW],
        )
        .unwrap();
    }
}

fn runs() -> usize {
    std::env::var("SPEED_RUNS").map_or(7, |runs| runs.parse().expect("SPEED_RUNS is a number"))
}

/// What happens before a timed read.
#[derive(Clone, Copy)]
enum Before {
    Related,
    Unrelated,
    None,
    Later,
}

/// One measure: its runs, and what each run returned, in bytes.
struct Measure {
    group: &'static str,
    name: String,
    took: Vec<Duration>,
    bytes: Option<usize>,
}

impl Measure {
    fn ms(&self) -> Vec<f64> {
        let mut ms: Vec<f64> = self
            .took
            .iter()
            .map(|took| took.as_secs_f64() * 1e3)
            .collect();
        ms.sort_by(f64::total_cmp);
        ms
    }

    fn json(&self) -> Value {
        let ms = self.ms();
        let at = |share: f64| ms[((ms.len() - 1) as f64 * share).round() as usize];
        json!({
            "group": self.group, "name": self.name, "runs": ms.len(), "median_ms": at(0.5),
            "p95_ms": at(0.95), "worst_ms": at(1.0), "best_ms": at(0.0), "bytes": self.bytes,
        })
    }
}

/// `path`'s status and body, read as the web view does, with the token.
fn fetch(address: &str, path: &str) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {TOKEN}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let head_end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map_or(response.len(), |at| at + 4);
    let status = String::from_utf8_lossy(&response[..head_end.min(12)])
        .split_whitespace()
        .nth(1)
        .and_then(|status| status.parse().ok())
        .unwrap_or(0);
    (status, response[head_end..].to_vec())
}

/// Times `priory <args>` with `input` on its standard input, `runs` times. Each run must succeed.
fn command(load: &Load, group: &'static str, args: &[&str], input: &str) -> Measure {
    let took = (0..runs())
        .map(|_| {
            let started = Instant::now();
            let mut child = load
                .command()
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            succeeded(&child.wait_with_output().unwrap());
            started.elapsed()
        })
        .collect();
    Measure {
        group,
        name: format!("priory {}", args[..2.min(args.len())].join(" ")),
        took,
        bytes: None,
    }
}

/// A daemon that runs until the test drops it.
struct Daemon(Child);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs `priory request` as a person does, and times each request until its task is in the state
/// and until the Desk's read names it.
fn requests(load: &Load, address: &str) -> [Measure; 3] {
    let (mut sent, mut stored, mut shown) = (Vec::new(), Vec::new(), Vec::new());
    // The first request also waits for the daemon's first pass, which no later one does.
    for at in 0..=runs() {
        let key = format!("cli:speed-{at}");
        let db = load.db();
        let published = Instant::now();
        succeeded(&load.priory(&[
            "request",
            &load.factory(),
            "--workflow",
            "ask",
            "--key",
            &key,
            "--repo",
            "owner/repo",
            "Measure a request.",
        ]));
        let requested = published.elapsed();
        let deadline = published + Duration::from_secs(120);
        while db
            .query_row("SELECT count(*) FROM tasks WHERE key = ?1", [&key], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
            == 0
        {
            assert!(
                Instant::now() < deadline,
                "the daemon never stored {key}: {}",
                fs::read_to_string(load.dir.join("daemon.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let took = published.elapsed();
        while !String::from_utf8_lossy(&fetch(address, "/api/desk").1).contains(&key) {
            assert!(Instant::now() < deadline, "the Desk never showed {key}");
            std::thread::sleep(Duration::from_millis(5));
        }
        if at > 0 {
            sent.push(requested);
            stored.push(took);
            shown.push(published.elapsed());
        }
    }
    [
        Measure {
            group: "waits",
            name: "priory request, the command".into(),
            took: sent,
            bytes: None,
        },
        Measure {
            group: "waits",
            name: "priory request until its task is stored".into(),
            took: stored,
            bytes: None,
        },
        Measure {
            group: "waits",
            name: "priory request until the Desk shows it".into(),
            took: shown,
            bytes: None,
        },
    ]
}

/// Times the daemon's catch-up on the seed, whose tasks have no TL;DR: a factory with no
/// summarizer marks them skipped, a batch a pass. Times a request made once it started, until
/// its task is stored, too.
fn caught_up(load: &Load) -> [Measure; 2] {
    let db = load.db();
    let started = Instant::now();
    let count = |sql: &str| -> i64 { db.query_row(sql, [], |row| row.get(0)).unwrap() };
    while count("SELECT count(*) FROM summaries") == 0 {
        assert!(
            started.elapsed() < Duration::from_secs(300),
            "the catch-up never started"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let key = "cli:speed-during";
    let requested = Instant::now();
    succeeded(&load.priory(&[
        "request",
        &load.factory(),
        "--workflow",
        "ask",
        "--key",
        key,
        "--repo",
        "owner/repo",
        "Measure a request.",
    ]));
    let due = "SELECT count(*) FROM task_text JOIN tasks ON tasks.id = task_text.task
             WHERE tasks.tldr IS NULL AND tasks.id NOT IN (SELECT task FROM summaries)";
    let stored = format!("SELECT count(*) FROM tasks WHERE key = '{key}'");
    let mut request = None;
    while request.is_none() || count(due) > 0 {
        if request.is_none() && count(&stored) > 0 {
            request = Some(requested.elapsed());
        }
        assert!(
            started.elapsed() < Duration::from_secs(300),
            "the daemon never caught up"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    [
        Measure {
            group: "daemon",
            name: "catch-up: the seed's TL;DRs".into(),
            took: vec![started.elapsed()],
            bytes: None,
        },
        Measure {
            group: "waits",
            name: "priory request during the catch-up, until stored".into(),
            took: request.into_iter().collect(),
            bytes: None,
        },
    ]
}

#[test]
#[ignore = "a measurement: run it with --ignored, on a release build"]
fn speed() {
    let mut load = Load::new();
    fs::write(load.dir.join("factory/workflows/ask.toml"), ASK).unwrap();
    let seeded = Instant::now();
    load.seed();
    let counts = counts();
    println!("seeded in {:.1?}", seeded.elapsed());
    let factory = load.factory();
    let mut measures = vec![Measure {
        group: "daemon",
        name: "a quiet pass, daemon --once".into(),
        took: (0..runs())
            .map(|_| load.time(&["daemon", &factory, "--once"]))
            .collect(),
        bytes: None,
    }];

    let address = load.serve();
    let db = load.db();
    seed_remote(&db, counts.asks);
    let mut reported = 0;
    for (page, path) in READS {
        let (status, body) = fetch(&address, path);
        assert_eq!(status, 200, "{path}: {}", String::from_utf8_lossy(&body));
        let mut timed = |before: Before| {
            (0..runs())
                .map(|_| {
                    match before {
                        // A write to a table every listing reads, as most of the daemon's passes
                        // make.
                        Before::Related => {
                            db.execute("UPDATE tasks SET lane = lane WHERE id = 1", [])
                                .unwrap();
                        }
                        // An agent's report, which moves the revision but no row the Desk, the
                        // asks or Work show.
                        Before::Unrelated => {
                            reported += 1;
                            db.execute(
                                "INSERT OR REPLACE INTO reports (task, revision, report, put)
                                 VALUES (1, ?1, '{}', ?2)",
                                rusqlite::params![reported, NOW],
                            )
                            .unwrap();
                        }
                        Before::None => {}
                        // Past the 2 s that a body of the same revision stands for.
                        Before::Later => std::thread::sleep(Duration::from_millis(2100)),
                    }
                    let started = Instant::now();
                    assert_eq!(fetch(&address, path).0, 200);
                    started.elapsed()
                })
                .collect()
        };
        let mut measure = |name: String, before: Before| Measure {
            group: page,
            name,
            took: timed(before),
            bytes: Some(body.len()),
        };
        measures.push(measure(format!("GET {path}"), Before::Related));
        measures.push(measure(
            format!("GET {path}, unrelated write"),
            Before::Unrelated,
        ));
        measures.push(measure(format!("GET {path}, unchanged"), Before::None));
        if BY_TABLES.contains(path) {
            measures.push(measure(
                format!("GET {path}, unchanged 2 s later"),
                Before::Later,
            ));
        }
    }
    db.execute_batch("DELETE FROM remote_submissions; DELETE FROM remote_asks; DELETE FROM leases; DELETE FROM runner;")
        .unwrap();
    drop(db);

    let daemon = Daemon(
        load.command()
            .args(["daemon", &factory])
            .env("XDG_RUNTIME_DIR", &load.dir)
            .stdout(Stdio::null())
            .stderr(fs::File::create(load.dir.join("daemon.log")).unwrap())
            .spawn()
            .unwrap(),
    );
    measures.extend(caught_up(&load));
    measures.extend(requests(&load, &address));
    let outside = json!({ "session_id": "s1", "tool_name": "Bash",
        "tool_input": { "command": "ls" }, "cwd": load.dir })
    .to_string();
    measures.push(command(
        &load,
        "agent",
        &["hook", "PreToolUse", "--outside"],
        &outside,
    ));
    measures.push(command(&load, "agent", &["hook", "StatusLine"], "{}"));
    let fields = r#"{"question": "Ship it?", "options": ["ok", "not yet"]}"#;
    measures.push(command(&load, "agent", &["ask", "speed.1", fields], ""));
    measures.push(command(
        &load,
        "agent",
        &["progress", "1", r#"{"latestChange": "Measured."}"#],
        "",
    ));
    measures.push(command(&load, "agent", &["memory"], ""));
    drop(daemon);
    // The daemon's own word on its slow passes, by phase.
    let log = fs::read_to_string(load.dir.join("daemon.log")).unwrap_or_default();
    for line in log.lines().filter(|line| line.contains("a tick took")) {
        println!("{line}");
    }

    println!(
        "\n{:<12}{:<44}{:>9}{:>9}{:>9}{:>10}",
        "group", "measure", "median", "p95", "worst", "bytes"
    );
    for measure in &measures {
        let row = measure.json();
        println!(
            "{:<12}{:<44}{:>9.1}{:>9.1}{:>9.1}{:>10}",
            measure.group,
            measure.name,
            row["median_ms"].as_f64().unwrap(),
            row["p95_ms"].as_f64().unwrap(),
            row["worst_ms"].as_f64().unwrap(),
            measure
                .bytes
                .map_or(String::new(), |bytes| bytes.to_string())
        );
    }
    println!(
        "speed {}",
        json!({
            "bench": "cli",
            "seeded": { "tasks": counts.tasks, "inbox": counts.inbox_events, "asks": counts.asks,
                "trace": counts.trace_records },
            "measures": measures.iter().map(Measure::json).collect::<Vec<_>>(),
        })
    );
}
