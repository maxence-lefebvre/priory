//! What a quiet daemon costs a minute, by phase and step of its pass. Run it alone, with:
//!
//! ```sh
//! env -u TMUX TMUX_TMPDIR=$(mktemp -d) cargo test -p priory-core --release --lib quiet_costs -- --ignored --nocapture
//! ```
//!
//! It seeds the state that `test_support::seed` describes, scaled by `LOAD_SCALE`, and runs the
//! daemon's own loop on it in this process. After `QUIET_WARM` seconds, 30 by default, the start's
//! catch-ups are done, and it counts `QUIET_FOR` seconds, 60 by default: the passes, the CPU time
//! of the process, the bytes it read, and each part's time, statements and bytes. `QUIET_SKIP=1`
//! gives the factory `[daemon] skip_quiet`, and `QUIET_SLOW=1` prints each statement of 2 ms or more.
//! `QUIET_RUNS=N` makes N of the live runs report progress, one each second in turn, as
//! `priory progress` does. The last line, `speed {...}`, holds the same numbers as JSON. It sets the process's own `PRIORY_*` and `HERDR_*` variables, so it runs by itself.

use super::test_support::{Counts, seed, workflow};
use super::*;
use priory_runtime::ticks;
use serde_json::json;
use std::fs;

/// The CPU time of this process, all its threads, and of the commands it waited for, from
/// `/proc/self/stat`. Linux only.
fn cpu() -> (Duration, Duration) {
    let stat = fs::read_to_string("/proc/self/stat").unwrap();
    let fields: Vec<u64> = (stat.rsplit_once(") ").unwrap().1.split(' '))
        .skip(11)
        .take(4)
        .map(|field| field.parse().unwrap())
        .collect();
    // The kernel's USER_HZ is 100 on every Linux Priory runs on.
    let time = |ticks: u64| Duration::from_millis(ticks * 10);
    (time(fields[0] + fields[1]), time(fields[2] + fields[3]))
}

/// The bytes this process read through system calls, page cache hits included.
fn read() -> u64 {
    let io = fs::read_to_string("/proc/self/io").unwrap();
    io.lines()
        .find_map(|line| line.strip_prefix("rchar: "))
        .unwrap()
        .parse()
        .unwrap()
}

fn seconds(name: &str, default: u64) -> Duration {
    Duration::from_secs(std::env::var(name).map_or(default, |value| value.parse().unwrap()))
}

#[test]
#[ignore = "runs the daemon for a minute and a half on a seeded state: run it by name, alone"]
fn quiet_costs() {
    assert!(
        std::env::var_os("TMUX_TMPDIR").is_some() && std::env::var_os("TMUX").is_none(),
        "unset TMUX and set TMUX_TMPDIR to an empty folder, so the daemon asks no tmux server of this machine"
    );
    let dir = std::env::temp_dir().join(format!("priory-quiet-costs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for folder in ["workflows", "home", "gh", "bin"] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    // The seed's waits are on a repository that is not there: a read finds each open, offline.
    let gh = dir.join("bin/gh");
    let stub = "#!/bin/sh\ncase \"$1 $2\" in \"pr view\") echo OPEN ;; *) echo offline >&2; exit 1 ;; esac\n";
    fs::write(&gh, stub).unwrap();
    fs::set_permissions(&gh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let skip = std::env::var_os("QUIET_SKIP").is_some();
    let settings = if skip {
        "\n[daemon]\nskip_quiet = true\n"
    } else {
        ""
    };
    fs::write(
        dir.join("factory.toml"),
        format!("name = \"t\"\n{settings}"),
    )
    .unwrap();
    fs::write(dir.join("workflows/w.toml"), workflow(&["a"])).unwrap();
    let factory = priory_factory::rules::validated(&dir).unwrap();
    let path = dir.join("state.db");
    let counts = Counts::scaled();
    {
        let db = state::open_at(&path).unwrap();
        seed(&db, &counts);
        db.execute_batch("ANALYZE").unwrap();
    }
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy().into_owned();
        // The user's systemd manager too, so no agents slice of this machine changes.
        if name.starts_with("PRIORY_")
            || name.starts_with("HERDR_")
            || [
                "DBUS_SESSION_BUS_ADDRESS",
                "XDG_RUNTIME_DIR",
                "GH_TOKEN",
                "GITHUB_TOKEN",
            ]
            .contains(&name.as_str())
        {
            // SAFETY: the test runs alone, before the daemon starts any thread.
            unsafe { std::env::remove_var(&name) };
        }
    }
    // SAFETY: as above.
    unsafe {
        std::env::set_var("PRIORY_HOME", dir.join("home"));
        std::env::set_var("PRIORY_DB", &path);
        std::env::set_var("HERDR_BUS_DB", dir.join("bus.db"));
        std::env::set_var("GH_CONFIG_DIR", dir.join("gh"));
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![dir.join("bin")];
        paths.extend(std::env::split_paths(&path));
        std::env::set_var("PATH", std::env::join_paths(paths).unwrap());
    }
    let (warm, window) = (seconds("QUIET_WARM", 30), seconds("QUIET_FOR", 60));
    ticks::keep();
    ticks::profile();
    if std::env::var_os("QUIET_SLOW").is_some() {
        state::SLOW.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let runs: i64 = std::env::var("QUIET_RUNS").map_or(0, |runs| runs.parse().unwrap());
    if runs > 0 {
        report_progress(&path, runs);
    }
    let tasks = counts.tasks;
    let measured = dir.clone();
    priory_runtime::clock::spawn(move || {
        std::thread::sleep(warm);
        ticks::take();
        ticks::take_profile();
        let (cpu_before, read_before) = (cpu(), read());
        std::thread::sleep(window);
        let passes = ticks::take().len();
        let profile = ticks::take_profile();
        let ((own, children), read) = (cpu(), read() - read_before);
        let (own, children) = (own - cpu_before.0, children - cpu_before.1);
        report(
            tasks, skip, runs, window, passes, own, children, read, profile,
        );
        // The daemon's stop ends the process, so the report and the cleanup come first.
        fs::remove_dir_all(&measured).unwrap();
        std::process::exit(0);
    });
    serve(&factory, false, metrics::Pending::default()).unwrap();
}

/// Makes `runs` of the seed's live runs report progress through the daemon's socket, one each
/// second in turn, from the start on.
fn report_progress(path: &Path, runs: i64) {
    let db = state::open_at(path).unwrap();
    let live: Vec<i64> = db
        .prepare("SELECT DISTINCT task FROM runs WHERE ended IS NULL ORDER BY task LIMIT ?1")
        .unwrap()
        .query_map([runs], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(live.len() as i64, runs, "the seed has {runs} live runs");
    let home = runtime::home();
    priory_runtime::clock::spawn(move || {
        for said in 0.. {
            std::thread::sleep(Duration::from_secs(1));
            let task = live[said % live.len()];
            let progress = json!({ "latestChange": format!("change {said}") });
            let line = serde_json::to_string(&crate::progress::Put { task, progress }).unwrap();
            // The daemon may still be starting: a refused line is retried with the next one.
            let _ = runtime::call_through_restart(&home, &line, runtime::REPLY);
        }
    });
}

/// Prints a minute of a quiet daemon: its passes, CPU time, bytes read and parts.
#[allow(clippy::too_many_arguments)]
fn report(
    tasks: i64,
    skip: bool,
    runs: i64,
    window: Duration,
    passes: usize,
    own: Duration,
    children: Duration,
    read: u64,
    profile: std::collections::BTreeMap<ticks::Profiled, ticks::Cost>,
) {
    let minute = 60.0 / window.as_secs_f64();
    let share = own.as_secs_f64() / window.as_secs_f64() * 100.0;
    let theirs = children.as_secs_f64() / window.as_secs_f64() * 100.0;
    println!(
        "{tasks} tasks, {runs} runs reporting, skip_quiet {skip}: {:.0} passes, {:.2} s of CPU ({share:.2} % of a core, \
         and {theirs:.2} % in the commands it ran), {:.1} MB read a minute",
        passes as f64 * minute,
        own.as_secs_f64() * minute,
        read as f64 / 1e6 * minute,
    );
    let mut parts: Vec<_> = profile.into_iter().collect();
    parts.sort_by_key(|(_, cost)| std::cmp::Reverse(cost.time));
    let mut rows = Vec::new();
    for ((phase, part), cost) in parts {
        let name = part.map_or(phase.to_owned(), |part| format!("{phase}: {part}"));
        println!(
            "== {name}: {:.1} ms, {:.0} runs, {:.0} statements, {:.2} MB read a minute",
            cost.time.as_secs_f64() * 1e3 * minute,
            cost.runs as f64 * minute,
            cost.statements as f64 * minute,
            cost.read as f64 / 1e6 * minute,
        );
        rows.push(json!({
            "part": name, "ms": cost.time.as_secs_f64() * 1e3 * minute,
            "runs": cost.runs as f64 * minute, "statements": cost.statements as f64 * minute,
            "read_bytes": cost.read as f64 * minute,
        }));
    }
    println!(
        "speed {}",
        json!({
            "bench": "quiet", "tasks": tasks, "runs": runs, "skip_quiet": skip,
            "passes": passes as f64 * minute, "cpu_s": own.as_secs_f64() * minute,
            "core_percent": share, "commands_core_percent": theirs,
            "read_bytes": read as f64 * minute, "parts": rows,
        })
    );
}
