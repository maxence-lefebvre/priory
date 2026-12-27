//! A video under way to another runner on a slow, distant link: asks posted meanwhile reach it as
//! soon as with nothing under way, and none later than the one before, since the owner sends a few
//! parts a second, after every other message, and a reader acknowledges parts together
//! (docs/daemon/asks.md#another-runners-pictures).

use super::super::ask_media::{SERVE, ask_in, get, mp4, work};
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
    a.start_as(exe);
    b.start_as(exe);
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
    let quiet = asks(&a, &b, &folder, "quiet", 3);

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
    let busy = asks(&a, &b, &folder, "busy", 5);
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

/// How long each of `count` asks of `a`, one every 3 seconds, takes to reach `b`.
fn asks(a: &Setup, b: &Setup, folder: &Path, name: &str, count: usize) -> Vec<Duration> {
    (0..count)
        .map(|at| {
            std::thread::sleep(Duration::from_secs(3));
            reached(a, b, folder, &format!("page.{name}{at}"))
        })
        .collect()
}
