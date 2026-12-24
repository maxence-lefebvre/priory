//! Socket lines apply at once, and the daemon's full pass starts at most once a second after them
//! (docs/daemon/overview.md).

use super::*;

const PROBE: &str = "priory.log.probe.duration";

/// The passes the daemon began by `request`, one log probe each, and when it sent it, in seconds.
fn passes(request: &Value) -> (f64, f64) {
    let count = points(request, PROBE).iter().map(|(_, count)| count).sum();
    let metrics = request["body"]["resourceMetrics"][0]["scopeMetrics"][0]["metrics"]
        .as_array()
        .unwrap();
    let probe = metrics
        .iter()
        .find(|metric| metric["name"] == PROBE)
        .unwrap();
    let at = probe["histogram"]["dataPoints"][0]["timeUnixNano"]
        .as_str()
        .unwrap()
        .parse::<f64>()
        .unwrap();
    (count, at / 1e9)
}

/// Sends `line` on the daemon's socket as a client of its own, and returns how long its reply took.
fn send(setup: &Setup, line: &str) -> Duration {
    let sent = Instant::now();
    let mut stream = std::os::unix::net::UnixStream::connect(setup.socket()).unwrap();
    writeln!(stream, "{line}").unwrap();
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).unwrap();
    assert!(reply.contains("Ok"), "{line}: {reply}");
    sent.elapsed()
}

/// The export that follows the ones in `seen`, which holds a probe.
fn next_export(collector: &Collector, setup: &Setup, seen: usize) -> Value {
    let requests = collector.until(setup, |requests| {
        requests.len() > seen && !points(&requests[requests.len() - 1], PROBE).is_empty()
    });
    requests.last().unwrap().clone()
}

#[test]
fn fifty_socket_lines_in_a_second_are_each_answered_at_once_and_start_one_pass_a_second_at_most() {
    let collector = Collector::start();
    let mut setup = Setup::new("metrics-pace");
    setup.metrics(&collector, "metrics = [\"log\"]\nmetrics_every = \"10s\"\n");
    setup.start();
    let first = next_export(&collector, &setup, 0);
    let seen = collector.requests().len();
    let before = next_export(&collector, &setup, seen);
    let seen = collector.requests().len();

    let replies: Vec<Duration> = (0..50)
        .map(|_| {
            let took = send(&setup, r#"{"version":true}"#);
            std::thread::sleep(Duration::from_millis(20).saturating_sub(took));
            took
        })
        .collect();

    let after = next_export(&collector, &setup, seen);
    let (idle, idle_at) = (
        passes(&before).0 - passes(&first).0,
        passes(&before).1 - passes(&first).1,
    );
    let ((from, start), (to, end)) = (passes(&before), passes(&after));
    let slowest = replies.iter().max().unwrap();
    eprintln!(
        "{} passes in {:.1}s with 50 lines, {idle} in {idle_at:.1}s without; slowest reply {slowest:?}",
        to - from,
        end - start
    );
    assert!(
        to - from <= end - start + 2.0,
        "{} passes in {:.1}s",
        to - from,
        end - start
    );
    assert!(*slowest < Duration::from_secs(2), "{replies:?}");
}

/// Daemon CPU over a busy minute: three live runs, and three socket lines a second. Run it on a
/// release build to compare two commits:
/// `cargo test -p priory --test runtime --release -- --ignored a_busy_minute --nocapture`
#[test]
#[ignore = "a measurement: run it with --ignored, on a release build"]
fn a_busy_minute_of_socket_lines_costs_the_daemon_cpu() {
    let collector = Collector::start();
    let mut setup = Setup::new("metrics-busy-minute");
    setup.metrics(&collector, "metrics = [\"log\"]\nmetrics_every = \"10s\"\n");
    for issue in 42..45 {
        setup.publish(&requested(issue));
    }
    setup.start();
    setup.until("tasks", |rows| with(rows, 4, "running") == 3);
    let pid = setup.daemon.as_ref().unwrap().id();
    let cpu = || {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        let fields: Vec<&str> = stat
            .rsplit_once(')')
            .unwrap()
            .1
            .split_whitespace()
            .collect();
        (fields[11].parse::<f64>().unwrap() + fields[12].parse::<f64>().unwrap()) / 100.0
    };
    let seen = collector.requests().len();
    let before = next_export(&collector, &setup, seen);
    let started = (cpu(), Instant::now());

    while started.1.elapsed() < Duration::from_secs(60) {
        for _ in 0..3 {
            send(&setup, r#"{"version":true}"#);
        }
        std::thread::sleep(Duration::from_secs(1));
    }

    let (used, took) = (cpu() - started.0, started.1.elapsed().as_secs_f64());
    let after = next_export(&collector, &setup, collector.requests().len());
    let ((from, start), (to, end)) = (passes(&before), passes(&after));
    eprintln!(
        "daemon CPU {used:.1}s in {took:.0}s, {:.0}% of a core; {:.2} passes a second",
        100.0 * used / took,
        (to - from) / (end - start)
    );
}
