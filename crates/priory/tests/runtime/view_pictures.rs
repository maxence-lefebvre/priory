//! A view wants an open ask's images as soon as it reads the ask's post, so a person who opens it
//! finds them there (docs/daemon/asks.md#another-runners-pictures).

use super::ask_media::{SHOWN, ask_in, get, png, work};
use super::*;

/// The asks and places of the pictures view `laptop` wanted, oldest first.
fn wanted(a: &Setup) -> Vec<(i64, i64)> {
    on_log(a, "priory.ask.picture.wanted")
        .iter()
        .filter(|message| message.data["from"] == "priory.view.laptop")
        .map(|message| {
            let (ask, n) = (&message.data["ask"], &message.data["n"]);
            (ask.as_i64().unwrap(), n.as_i64().unwrap())
        })
        .collect()
}

/// Waits until `laptop` keeps `count` copies or refusals of another runner's pictures.
fn until_kept(laptop: &Setup, count: i64) {
    let db = rusqlite::Connection::open(laptop.dir.join("priory.db")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let kept = || {
        db.query_row("SELECT count(*) FROM remote_pictures", [], |row| row.get(0))
            .unwrap_or(0)
    };
    while kept() < count {
        assert!(
            Instant::now() < deadline,
            "laptop keeps {} of {count} pictures\n{}",
            kept(),
            fs::read_to_string(laptop.dir.join("daemon.log")).unwrap_or_default()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until `a`'s log holds a post of `ask` that is no longer open.
fn until_closed(a: &Setup, ask: i64) {
    let deadline = Instant::now() + Duration::from_secs(60);
    let closed = || {
        on_log(a, "priory.ask.posted")
            .iter()
            .any(|message| message.data["ask"] == ask && message.data["listed"]["state"] != "open")
    };
    while !closed() {
        assert!(
            Instant::now() < deadline,
            "ask {ask} was never posted closed"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The number of `a`'s outside ask `name`, which its pictures' addresses carry.
fn ask_id(a: &Setup, name: &str) -> i64 {
    let output = a.priory(&["asks", "--json"]);
    let asks: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let url = asks["asks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ask| ask["id"] == name)
        .and_then(|ask| ask["pictures"][0]["url"].as_str())
        .unwrap_or_else(|| panic!("no ask {name} in {asks}"));
    let number = url.strip_prefix("/api/asks/").unwrap().split('/').next();
    number.unwrap().parse().unwrap()
}

#[test]
fn a_view_keeps_an_open_asks_images_before_a_page_reads_them_and_leaves_its_video() {
    let mut a = runner("view-pictures", "a", None);
    let mut laptop = runner("view-pictures", "laptop", Some(&a));
    with_serve(&laptop);
    a.start();
    listening(&a);
    let folder = work(&a);
    assert!(ask_in(&a, &folder, "page.ship", SHOWN).status.success());
    let address = laptop.start_viewing(T0);

    until_kept(&laptop, 2);
    let ask = ask_id(&a, "page.ship");
    let listed = until_ask(&address, &format!("a:{ask}"), |_| true);
    let pictures = listed["pictures"].as_array().unwrap();
    let (status, head, bytes) = get(&address, pictures[0]["url"].as_str().unwrap(), true);
    laptop.crash();

    assert_eq!(
        (status, bytes),
        (200, png(640, 400)),
        "the first read: {head}"
    );
    assert_eq!(pictures[2]["kind"], "video");
    assert_eq!(wanted(&a), [(ask, 0), (ask, 1)], "the video waits for Play");
}

#[test]
fn a_view_back_wants_only_open_asks_and_not_a_refused_picture_inside_10_minutes() {
    let mut a = runner("view-pictures-back", "a", None);
    let mut laptop = runner("view-pictures-back", "laptop", Some(&a));
    with_serve(&laptop);
    a.start();
    listening(&a);
    let folder = work(&a);
    for (name, width) in [("one", 1), ("two", 2), ("three", 3)] {
        fs::write(folder.join(format!(".priory/{name}.png")), png(width, 1)).unwrap();
    }
    let ask = |name: &str| {
        let text = format!("![{name}](.priory/{name}.png)");
        assert!(
            ask_in(&a, &folder, &format!("page.{name}"), &text)
                .status
                .success()
        );
        ask_id(&a, &format!("page.{name}"))
    };
    let one = ask("one");
    laptop.start_viewing(T0);
    until_kept(&laptop, 1);
    laptop.crash();

    let two = ask("two");
    let three = ask("three");
    let answered = a.priory(&["answer", "--revision", "1", "page.three", "ship"]);
    assert!(answered.status.success(), "{answered:?}");
    // The answer reaches the log in a later post, and a view that reads three open wants it.
    until_closed(&a, three);
    // Runner `a` no longer keeps two's bytes, so it refuses to send them.
    let gone =
        "DELETE FROM picture_bytes WHERE sha256 = (SELECT sha256 FROM ask_pictures WHERE ask = ?1)";
    let db = rusqlite::Connection::open(a.dir.join("priory.db")).unwrap();
    assert_eq!(db.execute(gone, [two]).unwrap(), 1);
    laptop.start_viewing("2026-11-21T10:02:00Z");
    until_kept(&laptop, 2);
    laptop.crash();
    laptop.start_viewing("2026-11-21T10:04:00Z");
    std::thread::sleep(Duration::from_secs(3));
    laptop.crash();
    let held = wanted(&a);
    // Ten minutes pass by both the view's clock and the sweep's.
    let refused = "UPDATE remote_pictures SET fetched = unixepoch('2026-11-21T10:02:00Z')
                   WHERE reason IS NOT NULL";
    let laptop_db = rusqlite::Connection::open(laptop.dir.join("priory.db")).unwrap();
    assert_eq!(laptop_db.execute(refused, []).unwrap(), 1);
    laptop.start_viewing("2026-11-21T10:13:00Z");
    let deadline = Instant::now() + Duration::from_secs(60);
    while wanted(&a).len() == held.len() {
        assert!(Instant::now() < deadline, "two was never wanted again");
        std::thread::sleep(Duration::from_millis(100));
    }
    laptop.crash();

    assert_eq!(
        held,
        [(one, 0), (two, 0)],
        "three was answered while it was away, and two stays refused"
    );
    assert_eq!(wanted(&a)[2], (two, 0), "a refusal holds for 10 minutes");
}
