//! A video under way to another runner on a slow, distant link: asks posted meanwhile reach it as
//! soon as with nothing under way, and none later than the one before, since the owner sends a few
//! parts a second, after every other message, and a reader acknowledges parts together
//! (docs/daemon/asks.md#another-runners-pictures).

use super::super::ask_media::{SERVE, ask_in, get, mp4, png, work};
use super::*;

/// 20 Mbit/s each way, 120 ms away: a runner across an ocean from its log.
const SLOW: u64 = 20_000_000 / 8;
const DISTANT: Duration = Duration::from_millis(120);
/// How many of runner `a`'s asks runner `b` lists.
fn mirrored(b: &Setup) -> usize {
    let output = b.priory(&["asks", "--json"]);
    let asks: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    asks["asks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|ask| ask["runner"] == "a")
        .count()
}

/// How long a new ask of `a` takes to reach `b`.
fn reached(a: &Setup, b: &Setup, folder: &Path, name: &str) -> Duration {
    let before = mirrored(b);
    let asked = Instant::now();
    assert!(ask_in(a, folder, name, "Is it ready?").status.success());
    while mirrored(b) == before {
        assert!(
            asked.elapsed() < Duration::from_secs(120),
            "{name} never reached b"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    asked.elapsed()
}

#[test]
fn an_ask_reaches_a_slow_runner_as_soon_while_a_5_mb_video_is_under_way_to_it() {
    let Some(database) = Database::new("pictures") else {
        return;
    };
    let (mut a, a_link) = runner_on(&database, "pictures", "a");
    let (mut b, b_link) = runner_on(&database, "pictures", "b");
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    let mut env = vec![("MEASURE_PASSES", "1")];
    if std::env::var_os("MEASURE_NO_WAKE").is_some() {
        env.push(("MEASURE_NO_WAKE", "1"));
    }
    a.start_with(exe, &env);
    b.start_with(exe, &env);
    listening(&a);
    let folder = work(&a);
    let mut video = mp4(126);
    let padding = vec![0; 5_000_000];
    video.extend(((padding.len() + 8) as u32).to_be_bytes());
    video.extend(b"mdat");
    video.extend(padding);
    fs::write(folder.join(".priory/walk.mp4"), video).unwrap();
    assert!(
        ask_in(
            &a,
            &folder,
            "page.ship",
            "![Paging forward](.priory/walk.mp4)"
        )
        .status
        .success()
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while mirrored(&b) == 0 {
        assert!(Instant::now() < deadline, "the ask never reached b");
        std::thread::sleep(Duration::from_millis(100));
    }
    a_link.slow(SLOW, DISTANT);
    b_link.slow(SLOW, DISTANT);
    let at = Instant::now();
    let start = measured(&a, &b, &a_link, &b_link);
    let quiet = asks(&a, &b, &folder, "quiet", 3);
    let after_quiet = measured(&a, &b, &a_link, &b_link);
    let quiet_took = at.elapsed();

    let output = b.priory(&["asks", "--json"]);
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let url = listed["asks"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|ask| ask["pictures"][0]["url"].as_str())
        .unwrap()
        .to_owned();
    let (mut server, address) = serving(&b, SERVE, &[("TEST_TOKEN", SERVE_TOKEN)]);
    assert_eq!(get(&address, &url, true).0, 202);
    let at = Instant::now();
    let before_busy = measured(&a, &b, &a_link, &b_link);
    let busy = asks(&a, &b, &folder, "busy", 5);
    let after_busy = measured(&a, &b, &a_link, &b_link);
    let busy_took = at.elapsed();
    let rate = |from: [u64; 10], to: [u64; 10], took: Duration| -> Vec<f64> {
        (0..10)
            .map(|n| ((to[n] - from[n]) as f64 / took.as_secs_f64() * 10.0).round() / 10.0)
            .collect()
    };
    eprintln!(
        "measure: quiet {:?} busy {:?} | per second [a passes, b passes, a up ex, a up B, a down ex, a down B, b up ex, b up B, b down ex, b down B] quiet {:?} busy {:?}",
        quiet.iter().map(|d| d.as_secs_f64()).collect::<Vec<_>>(),
        busy.iter().map(|d| d.as_secs_f64()).collect::<Vec<_>>(),
        rate(start, after_quiet, quiet_took),
        rate(before_busy, after_busy, busy_took),
    );
    server.kill().unwrap();
    server.wait().unwrap();

    eprintln!("asks reached b in {quiet:?} with nothing under way, {busy:?} with a video");
    // A pass that posts the minute's alive message and reports costs a few round trips more, so
    // one ask in a few takes about 3 seconds longer, with a video or without.
    let (slowest, quiet_slowest) = (busy.iter().max().unwrap(), quiet.iter().max().unwrap());
    assert!(
        *slowest < *quiet_slowest + Duration::from_secs(3),
        "{busy:?} with a video under way, against {quiet:?}"
    );
    assert!(
        busy[4] < busy[0] + Duration::from_secs(5),
        "the asks fall behind as the video goes: {busy:?}"
    );
}

/// Passes of `a` and `b`, then each link's counts.
fn measured(a: &Setup, b: &Setup, a_link: &Proxy, b_link: &Proxy) -> [u64; 10] {
    let passes = |setup: &Setup| {
        fs::read_to_string(setup.dir.join("daemon.log"))
            .unwrap_or_default()
            .matches("measure: pass")
            .count() as u64
    };
    let (x, y) = (a_link.counts(), b_link.counts());
    [
        passes(a),
        passes(b),
        x[0],
        x[1],
        x[2],
        x[3],
        y[0],
        y[1],
        y[2],
        y[3],
    ]
}

/// How long each of `count` asks of `a`, one every 3 seconds, takes to reach `b`.
fn asks(a: &Setup, b: &Setup, folder: &Path, name: &str, count: usize) -> Vec<Duration> {
    (0..count)
        .map(|at| {
            std::thread::sleep(Duration::from_secs(3));
            reached(a, b, folder, &format!("page.{name}{at}"))
        })
        .collect()
}

#[test]
fn the_wants_of_40_pictures_a_page_reads_reach_the_log_from_a_distant_runner_in_seconds() {
    let Some(database) = Database::new("wants") else {
        return;
    };
    let (mut a, a_link) = runner_on(&database, "wants", "a");
    let (mut b, b_link) = runner_on(&database, "wants", "b");
    // The default timeout, as a 2 s one gives up on a publish that waits behind another's.
    for setup in [&a, &b] {
        let factory = setup.dir.join("factory/factory.toml");
        let settings = fs::read_to_string(&factory)
            .unwrap()
            .replace("\"2s\"", "\"10s\"");
        fs::write(factory, settings).unwrap();
    }
    let exe = Path::new(env!("CARGO_BIN_EXE_priory"));
    a.start_as(exe);
    b.start_as(exe);
    listening(&a);
    let folder = work(&a);
    // A post names at most 20 pictures, so two asks hold the 40.
    for half in 0..2 {
        let shown: Vec<String> = (0..20)
            .map(|n| {
                let path = format!(".priory/{half}-{n}.png");
                fs::write(folder.join(&path), png(100 + half * 20 + n, 100)).unwrap();
                format!("![{n}]({path})")
            })
            .collect();
        let name = format!("page.many{half}");
        assert!(
            ask_in(&a, &folder, &name, &shown.join(" "))
                .status
                .success()
        );
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    while mirrored(&b) < 2 {
        assert!(Instant::now() < deadline, "the asks never reached b");
        std::thread::sleep(Duration::from_millis(100));
    }
    let output = b.priory(&["asks", "--json"]);
    let listed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let urls: Vec<String> = listed["asks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|ask| ask["pictures"].as_array().cloned().unwrap_or_default())
        .filter_map(|picture| picture["url"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(urls.len(), 40, "{listed}");
    let (mut server, address) = serving(&b, SERVE, &[("TEST_TOKEN", SERVE_TOKEN)]);
    a_link.slow(SLOW, DISTANT);
    b_link.slow(SLOW, DISTANT);

    let read = Instant::now();
    for url in &urls {
        assert_eq!(get(&address, url, true).0, 202, "{url}");
    }
    let log = database.log();
    let wanted = || {
        let messages = log.messages(OUTPUT, None, 1000).unwrap();
        messages
            .iter()
            .filter(|stored| stored.message.kind == "priory.ask.picture.wanted")
            .count()
    };
    while wanted() < 40 {
        assert!(
            read.elapsed() < Duration::from_secs(120),
            "{} of 40 wants on the log after 2 minutes",
            wanted()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let took = read.elapsed();
    server.kill().unwrap();
    server.wait().unwrap();

    eprintln!("40 wants reached the log {took:?} after the first read");
    assert!(took < Duration::from_secs(30), "40 wants took {took:?}");
}
