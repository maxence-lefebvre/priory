//! What a daemon's passes cost while tasks start on a repository with many files. Run it with:
//!
//! ```sh
//! cargo test -p priory --release --test runtime -- --ignored --nocapture --exact start_speed::starts_on_a_large_repository
//! ```
//!
//! `START_FILES` sets the repository's files, 50,000 by default, and `START_TASKS` the tasks that
//! start together, 5 by default. The daemon sends its metrics every 10 s to a collector on
//! 127.0.0.1: the longest pass of each interval and the time of each worktree phase. The last line,
//! `speed {...}`, is the JSON that `scripts/bench/speed.py` reads. It sets no budget.

use super::metrics::{Collector, points};
use super::*;
use serde_json::Value;

fn count(name: &str, default: u64) -> u64 {
    std::env::var(name).map_or(default, |count| count.parse().expect("a number"))
}

/// Puts a bare `owner/repo` of `files` files, in folders of 200, where the setup's origin was.
fn large_origin(setup: &Setup, files: u64) {
    let work = setup.dir.join("large");
    for file in 0..files {
        let folder = work.join(format!("d{}", file / 200));
        if file % 200 == 0 {
            fs::create_dir_all(&folder).unwrap();
        }
        fs::write(
            folder.join(format!("f{file}.txt")),
            format!("file {file}\n"),
        )
        .unwrap();
    }
    run_git(&work, &["init", "-q", "-b", "main"]);
    run_git(&work, &["add", "-A"]);
    run_git(
        &work,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "large",
        ],
    );
    let bare = setup.dir.join("origin/owner/repo.git");
    fs::remove_dir_all(&bare).unwrap();
    let cloned = git(&setup.dir)
        .args(["clone", "-q", "--bare"])
        .arg(&work)
        .arg(&bare)
        .status()
        .unwrap();
    assert!(cloned.success());
    fs::remove_dir_all(&work).unwrap();
}

/// The sum and count of histogram `name`'s points in `request`, by the attribute `by`.
fn sums(request: &Value, name: &str, by: &str) -> Vec<(String, f64, u64)> {
    let metrics = request["body"]["resourceMetrics"][0]["scopeMetrics"][0]["metrics"]
        .as_array()
        .unwrap();
    metrics
        .iter()
        .filter(|metric| metric["name"] == name)
        .flat_map(|metric| {
            metric["histogram"]["dataPoints"]
                .as_array()
                .unwrap()
                .clone()
        })
        .map(|point| {
            let label = point["attributes"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|item| item["key"] == by)
                .map_or(String::new(), |item| {
                    item["value"]["stringValue"].as_str().unwrap().to_owned()
                });
            let count = point["count"].as_str().unwrap().parse().unwrap();
            (label, point["sum"].as_f64().unwrap_or(0.0), count)
        })
        .collect()
}

#[test]
#[ignore = "a measurement: run it with --ignored, on a release build"]
fn starts_on_a_large_repository() {
    let files = count("START_FILES", 50_000);
    let tasks = count("START_TASKS", 5);
    let collector = Collector::start();
    let mut setup = Setup::new("start-speed");
    let made = Instant::now();
    large_origin(&setup, files);
    println!("made {files} files in {:.1?}", made.elapsed());
    fs::write(
        setup.dir.join("factory/factory.toml"),
        format!(
            "name = \"demo\"\n\n[telemetry]\notlp = \"{}\"\nmetrics = [\"process\", \"runs\"]\nmetrics_every = \"10s\"\n",
            collector.url
        ),
    )
    .unwrap();
    // The clone is made once a repository: the measure is each start's worktree.
    setup.cloned();
    setup.start();
    let quiet = collector
        .until(&setup, |requests| !requests.is_empty())
        .len();
    let published = Instant::now();
    for issue in 1..=tasks {
        setup.publish(&requested(issue));
    }
    let db = rusqlite::Connection::open(setup.dir.join("priory.db")).unwrap();
    let deadline = published + Duration::from_secs(600);
    while db
        .query_row("SELECT count(*) FROM runs", [], |row| row.get::<_, i64>(0))
        .unwrap()
        < tasks as i64
    {
        assert!(
            Instant::now() < deadline,
            "the runs never all started: {}",
            fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let started = published.elapsed();
    let seen = collector
        .until(&setup, |requests| requests.len() > quiet)
        .len();
    // The interval in which the last run started ends in the next request.
    let requests = collector.until(&setup, |requests| requests.len() > seen);
    let during = &requests[quiet..];
    let longest = during
        .iter()
        .flat_map(|request| points(request, "priory.process.tick.duration"))
        .filter(|(attributes, _)| attributes["stat"] == "max")
        .map(|(_, seconds)| seconds)
        .fold(0.0, f64::max);
    // A histogram is cumulative, so the last request holds every phase since the daemon started.
    let last = requests.last().expect("a request after the starts");
    let mut phases = std::collections::BTreeMap::<String, (f64, u64)>::new();
    for (phase, sum, count) in sums(last, "priory.worktree.phase.duration", "priory.phase") {
        let entry = phases.entry(phase).or_default();
        entry.0 += sum;
        entry.1 += count;
    }
    let log = fs::read_to_string(setup.dir.join("daemon.log")).unwrap_or_default();
    for line in log.lines().filter(|line| line.contains("a tick")) {
        println!("{line}");
    }
    println!(
        "\n{tasks} starts on {files} files: all started in {started:.1?}, longest pass {longest:.2} s"
    );
    for (phase, (sum, count)) in &phases {
        println!("  worktree {phase:<14}{count:>3} times, {sum:>7.2} s in all");
    }
    println!(
        "speed {}",
        json!({
            "bench": "starts",
            "files": files,
            "tasks": tasks,
            "all_started_s": started.as_secs_f64(),
            "longest_pass_s": longest,
            "phases": phases.iter().map(|(phase, (sum, count))| json!({
                "phase": phase, "seconds": sum, "count": count,
            })).collect::<Vec<_>>(),
        })
    );
    let dir = setup.dir.clone();
    drop(db);
    drop(setup);
    fs::remove_dir_all(dir).unwrap();
}
