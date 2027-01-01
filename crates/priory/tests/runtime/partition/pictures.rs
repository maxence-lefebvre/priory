//! A video under way to another runner on a slow, distant link: asks posted meanwhile reach it
//! within seconds, and none later than the one before, since the owner sends a few
//! parts a second, after every other message, and a reader acknowledges parts together
//! (docs/daemon/asks.md#another-runners-pictures).

use super::super::ask_media::{SERVE, ask_in, get, mp4, png, work};
use super::*;

/// 20 Mbit/s each way, 120 ms away: a runner across an ocean from its log.
const SLOW: u64 = 20_000_000 / 8;
const DISTANT: Duration = Duration::from_millis(120);
/// The slowest an ask may reach `b` while the video is under way.
const SLOWEST: Duration = Duration::from_secs(10);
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
    // Fixed, as the pass's pace moves the quiet asks. Beside a video they took at most 7.2 s in 80
    // runs, and 39 to 48 s when the owner sent the parts before its other messages.
    let slowest = busy.iter().max().unwrap();
    assert!(
        *slowest < SLOWEST,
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

/// The sizes of the five images of an ask a person opened on a phone.
const FIVE: [usize; 5] = [106_327, 125_121, 109_010, 116_324, 39_771];

/// Ask `name` of `a` with five images of `FIVE`'s sizes, distinct for each `seed`.
fn five(a: &Setup, folder: &Path, name: &str, seed: u32) {
    let shown: Vec<String> = FIVE
        .iter()
        .enumerate()
        .map(|(n, size)| {
            let path = format!(".priory/{name}-{n}.png");
            let mut bytes = png(seed * 10 + n as u32 + 1, 100);
            bytes.resize(*size, 0);
            fs::write(folder.join(&path), bytes).unwrap();
            format!("![{n}]({path})")
        })
        .collect();
    assert!(ask_in(a, folder, name, &shown.join(" ")).status.success());
}

/// The addresses of the pictures of each ask of `a` that the view at `address` lists, oldest first.
fn viewed(address: &str) -> Vec<Vec<String>> {
    let (status, asks) = runner_http(address, "GET", "/api/asks?all=1", "");
    assert_eq!(status, 200, "{asks}");
    let mut asks: Vec<&serde_json::Value> = asks["asks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|ask| ask["runner"] == "a")
        .collect();
    let number = |ask: &serde_json::Value| {
        let id = ask["id"].as_str().unwrap();
        id.strip_prefix("a:").unwrap().parse::<i64>().unwrap()
    };
    asks.sort_by_key(|ask| number(ask));
    asks.iter()
        .map(|ask| {
            let pictures = ask["pictures"].as_array().unwrap();
            let urls = pictures
                .iter()
                .filter_map(|picture| picture["url"].as_str());
            urls.map(str::to_owned).collect()
        })
        .collect()
}

/// How many of the pictures at `urls` `laptop` keeps a copy of, read from its state.
fn kept(laptop: &Setup, urls: &[String]) -> usize {
    let db = rusqlite::Connection::open(laptop.dir.join("priory.db")).unwrap();
    let held = |url: &String| {
        let sha256 = url.split_once("?v=").unwrap().1;
        db.query_row(
            "SELECT 1 FROM remote_pictures WHERE sha256 = ?1 AND bytes IS NOT NULL",
            [sha256],
            |_| Ok(()),
        )
        .is_ok()
    };
    urls.iter().filter(|url| held(url)).count()
}

/// How many of `urls` the view at `address` serves now, as a page that opens the ask reads them.
fn served(address: &str, urls: &[String]) -> usize {
    let statuses = urls.iter().map(|url| get(address, url, true).0);
    statuses.filter(|status| *status == 200).count()
}

/// Waits until `done` holds, and returns how long it took.
fn until(what: &str, done: impl Fn() -> bool) -> Duration {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(120), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
    start.elapsed()
}

#[test]
fn a_view_on_a_slow_link_holds_an_asks_images_before_a_page_opens_it() {
    let Some(database) = Database::new("early") else {
        return;
    };
    let (mut a, a_link) = runner_on(&database, "early", "a");
    let (mut laptop, laptop_link) = runner_on(&database, "early", "laptop");
    with_serve(&laptop);
    a.start_as(Path::new(env!("CARGO_BIN_EXE_priory")));
    listening(&a);
    let address = laptop.start_viewing(T0);
    let folder = work(&a);
    a_link.slow(SLOW, DISTANT);
    laptop_link.slow(SLOW, DISTANT);

    let asked = Instant::now();
    five(&a, &folder, "page.one", 0);
    until("the ask never reached the view", || {
        viewed(&address).len() == 1
    });
    let urls = viewed(&address).remove(0);
    until("the view never held the images", || {
        kept(&laptop, &urls) == 5
    });
    let held = asked.elapsed();
    let opened = Instant::now();
    let first = served(&address, &urls);
    let drawn = opened.elapsed();
    laptop.crash();

    eprintln!("an ask's five images: held {held:?} after its post, drawn {drawn:?} after the open");
    assert_eq!(first, 5, "the first read of each picture finds it");
    // 27 s at the pace of 8 parts a second, against 22 s from the open when a page fetched them.
    assert!(held < Duration::from_secs(60), "the images took {held:?}");
}
