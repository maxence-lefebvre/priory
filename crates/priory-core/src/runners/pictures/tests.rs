use super::*;
use priory_factory::factory::Loaded;
use sha2::{Digest, Sha256};

const CONSUMER: &str = "priory.b";

/// A factory whose runners are `a`, the owner, and `b`, the machine that wants.
fn factory() -> Factory {
    let mut factory = Factory::default();
    for name in ["a", "b"] {
        let runner = serde_json::from_value(json!({ "platform": { "os": "linux" } })).unwrap();
        let loaded = Loaded {
            file: format!("runners/{name}.toml").into(),
            value: runner,
            lines: Default::default(),
        };
        factory.runners.insert(name.into(), loaded);
    }
    factory
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A PNG of `len` bytes whose last byte is `mark`, so two of them differ.
fn png(len: usize, mark: u8) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(len - 1, 0);
    bytes.push(mark);
    bytes
}

/// Runner `a`'s ask 4 as runner `b` mirrors it: outside a task unless `task`, with a picture per
/// hash, each `image/png`.
fn mirror(tx: &Transaction, state: &str, times: Value, hashes: &[String]) {
    mirror_in(tx, 4, None, state, times, hashes);
}

/// Runner `a`'s ask `ask`, of task `task` or outside one, as runner `b` mirrors it.
fn mirror_in(
    tx: &Transaction,
    ask: i64,
    task: Option<i64>,
    state: &str,
    times: Value,
    hashes: &[String],
) {
    let posted: Vec<Value> = hashes
        .iter()
        .enumerate()
        .map(|(n, sha256)| {
            json!({ "n": n, "path": format!(".priory/{n}.png"), "alt": "", "kind": "image",
                    "media": "image/png", "sha256": sha256, "reason": null })
        })
        .collect();
    let mut listed = json!({ "state": state, "task": task, POSTED: posted });
    for (field, value) in times.as_object().into_iter().flatten() {
        listed[field] = value.clone();
    }
    tx.execute(
        "INSERT OR REPLACE INTO remote_asks (runner, ask, version, data) VALUES ('a', ?1, 1, ?2)",
        params![ask, listed.to_string()],
    )
    .unwrap();
}

fn want(tx: &Transaction, sha256: &str) {
    want_of(tx, 4, sha256);
}

fn want_of(tx: &Transaction, ask: i64, sha256: &str) {
    let data = json!({ "runner": "a", "ask": ask, "n": 0, "sha256": sha256, "from": CONSUMER });
    wanted(tx, &data, Some("b"), CONSUMER, &factory()).unwrap();
}

/// Picture `n` of the mirrored ask, as `b`'s page reads it.
fn read(tx: &Transaction, sha256: &str, n: i64) -> Option<Copy> {
    read_of(tx, 4, sha256, n)
}

fn read_of(tx: &Transaction, ask: i64, sha256: &str, n: i64) -> Option<Copy> {
    tx.execute(
        "INSERT OR REPLACE INTO leases (runner, alive) VALUES ('a', unixepoch('now'))",
        [],
    )
    .unwrap();
    copy(tx, "a", ask, n, sha256, priory_runtime::clock::wall()).unwrap()
}

/// Nothing yet, with no part held.
const NONE: Copy = Copy::Missing { held: 0, parts: 0 };

/// Runner `a`'s state, keeping `bytes` as picture 0 of its ask 4.
fn owner(bytes: &[u8]) -> Connection {
    let db = crate::state::memory();
    let sha256 = hex(bytes);
    db.execute(
        "INSERT INTO picture_bytes (sha256, bytes) VALUES (?1, ?2)",
        params![sha256, bytes],
    )
    .unwrap();
    db.execute(
        "INSERT INTO ask_pictures (ask, n, path, alt, sha256, kind, media)
         VALUES (4, 0, '.priory/0.png', '', ?1, 'image', 'image/png')",
        [&sha256],
    )
    .unwrap();
    db
}

/// Desk `from` wants picture 0 of runner `a`'s ask 4, as `a` reads it.
fn wanted_by(tx: &Transaction, sha256: &str, from: &str) {
    let data = json!({ "runner": "a", "ask": 4, "n": 0, "sha256": sha256, "from": from });
    wanted(tx, &data, Some("a"), "priory.a", &factory()).unwrap();
}

/// The data of the parts runner `a` queued, which the flush then publishes and drops.
fn flushed(tx: &Transaction) -> Vec<Value> {
    let sent = tx
        .prepare("SELECT message FROM sends ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|message| serde_json::from_str::<Value>(&message.unwrap()).unwrap()["data"].clone())
        .collect();
    tx.execute("DELETE FROM sends", []).unwrap();
    sent
}

/// Runner `a`'s next second: what it queued last second has gone.
/// The tick's time `seconds` after a fixed instant.
fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

/// The parts runner `a` sends of `bytes` for picture `n`, as `sent` cuts them.
fn parts(bytes: &[u8], sha256: &str, n: i64) -> Vec<Value> {
    let encoded = Base64::encode_string(bytes);
    let pieces: Vec<_> = encoded.as_bytes().chunks(PART).collect();
    pieces
        .iter()
        .enumerate()
        .map(|(part, body)| {
            json!({ "runner": "a", "ask": 4, "n": n, "sha256": sha256, "part": part,
                    "parts": pieces.len(), "body": std::str::from_utf8(body).unwrap() })
        })
        .collect()
}

fn receive(tx: &Transaction, parts: &[Value]) {
    for part in parts {
        received(tx, part, Some("b"), &factory()).unwrap();
    }
}

#[test]
fn a_post_names_each_pictures_place_and_hash_and_another_machine_serves_its_own_copy() {
    let listed = json!({ "pictures": [
        { "path": ".priory/a.png", "url": "/api/asks/4/pictures/0?v=abc", "reason": null },
        { "path": ".priory/b.svg", "url": null, "reason": "an SVG or HTML file is refused" },
    ] });

    let post = posted(&listed).unwrap();
    let shown = shown("a", 4, &post);

    assert_eq!(post[0]["n"], 0);
    assert_eq!(post[0]["sha256"], "abc");
    assert!(post[0].get("url").is_none());
    assert_eq!(
        (&post[1]["n"], &post[1]["sha256"]),
        (&json!(1), &Value::Null)
    );
    assert_eq!(shown[0]["url"], "/api/asks/a:4/pictures/0?v=abc");
    assert_eq!(shown[1]["url"], Value::Null);
    assert!(shown[0].get("sha256").is_none());
    assert_eq!(posted(&json!({})), None);
}

#[test]
fn the_owner_queues_8_parts_a_second_and_the_wanting_machine_joins_them_in_any_order() {
    let bytes = png(150 * 1024, 1);
    let sha256 = hex(&bytes);
    let mut owner = owner(&bytes);
    let tx = owner.transaction().unwrap();
    wanted_by(&tx, &sha256, CONSUMER);
    wanted_by(&tx, &sha256, CONSUMER);
    assert_eq!(flushed(&tx).len(), 0, "a want queues no part itself");
    pace(&tx, "a", at(0)).unwrap();
    pace(&tx, "a", at(0)).unwrap();
    let mut sent = flushed(&tx);
    assert_eq!(
        sent.len(),
        8,
        "8 parts a second, however often the loop passes"
    );
    pace(&tx, "a", at(0)).unwrap();
    assert_eq!(flushed(&tx).len(), 0, "the same second queues no more");
    pace(&tx, "a", at(1)).unwrap();
    sent.extend(flushed(&tx));
    assert_eq!(
        sent.len(),
        13,
        "150 KB is 200 KB of base64, in 13 parts of 16 KB"
    );
    wanted_by(&tx, &sha256, CONSUMER);
    pace(&tx, "a", at(2)).unwrap();
    assert_eq!(
        flushed(&tx).len(),
        0,
        "a desk that just got it gets it once"
    );

    let mut wanting = crate::state::memory();
    let tx = wanting.transaction().unwrap();
    mirror(&tx, "open", json!({}), std::slice::from_ref(&sha256));
    receive(&tx, &sent[..1]);
    assert_eq!(
        read(&tx, &sha256, 0),
        Some(NONE),
        "a machine that wanted nothing keeps nothing"
    );
    want(&tx, &sha256);
    let mut shuffled = sent.clone();
    shuffled.reverse();
    receive(&tx, &shuffled[..12]);
    assert_eq!(
        read(&tx, &sha256, 0),
        Some(Copy::Missing {
            held: 12,
            parts: 13
        })
    );
    receive(&tx, &shuffled[12..]);

    assert_eq!(
        read(&tx, &sha256, 0),
        Some(Copy::Kept("image/png".into(), bytes))
    );
    assert_eq!(read(&tx, "other", 0), None, "the post names other bytes");
}

#[test]
fn parts_read_again_after_a_crash_before_their_acknowledgement_keep_one_copy() {
    let bytes = png(100 * 1024, 2);
    let sha256 = hex(&bytes);
    let sent = parts(&bytes, &sha256, 0);
    let mut db = crate::state::memory();
    let tx = db.transaction().unwrap();
    mirror(&tx, "open", json!({}), std::slice::from_ref(&sha256));
    want(&tx, &sha256);

    receive(&tx, &sent[..3]);
    // The crash: the cursor stayed before the parts, so they all come again.
    receive(&tx, &sent);
    let kept = read(&tx, &sha256, 0);
    receive(&tx, &sent);

    assert_eq!(kept, Some(Copy::Kept("image/png".into(), bytes.clone())));
    assert_eq!(
        read(&tx, &sha256, 0),
        kept,
        "a third reading changes nothing"
    );
    let left: i64 = tx
        .query_row("SELECT count(*) FROM remote_picture_parts", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(left, 0, "no part waits once the copy is kept");
}

#[test]
fn a_second_desk_gets_its_own_send_and_a_consumer_of_no_runner_none() {
    let bytes = png(100, 1);
    let sha256 = hex(&bytes);
    let mut owner = owner(&bytes);
    let tx = owner.transaction().unwrap();
    for from in [
        CONSUMER,
        "priory.view.laptop",
        "priory.c",
        "priory.a",
        "priory.view.",
        "b",
    ] {
        wanted_by(&tx, &sha256, from);
    }
    pace(&tx, "a", at(0)).unwrap();

    let desks: Vec<String> = tx
        .prepare("SELECT desk FROM picture_sends ORDER BY desk")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(desks, [CONSUMER, "priory.view.laptop"]);
    assert_eq!(flushed(&tx).len(), 2, "one part to each desk");
}

#[test]
fn an_owner_that_no_longer_keeps_the_bytes_says_so() {
    let sha256 = hex(&png(100, 1));
    let mut owner = crate::state::memory();
    let tx = owner.transaction().unwrap();
    wanted_by(&tx, &sha256, CONSUMER);
    let said = flushed(&tx);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0]["reason"], "a no longer keeps this picture");

    let mut wanting = crate::state::memory();
    let tx = wanting.transaction().unwrap();
    mirror(&tx, "open", json!({}), std::slice::from_ref(&sha256));
    want(&tx, &sha256);
    receive(&tx, &said);
    assert_eq!(
        read(&tx, &sha256, 0),
        Some(Copy::Refused("a no longer keeps this picture".into()))
    );
}

#[test]
fn bytes_that_do_not_match_the_post_show_why() {
    let picture = png(100, 1);
    let svg = b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec();
    let html = b"<!DOCTYPE html><script>alert(1)</script>".to_vec();
    let cases = [
        (
            hex(b"other"),
            picture.clone(),
            "is not the picture this ask named",
        ),
        (hex(&svg), svg, "an SVG"),
        (hex(&html), html, "an SVG or HTML file is refused"),
    ];
    for (sha256, bytes, why) in cases {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        mirror(&tx, "open", json!({}), std::slice::from_ref(&sha256));
        want(&tx, &sha256);
        receive(&tx, &parts(&bytes, &sha256, 0));
        let Some(Copy::Refused(reason)) = read(&tx, &sha256, 0) else {
            panic!("{why}: no reason");
        };
        assert!(reason.contains(why), "{reason}");
        tx.execute("UPDATE remote_pictures SET fetched = fetched - 601", [])
            .unwrap();
        assert_eq!(
            read(&tx, &sha256, 0),
            Some(NONE),
            "{why}: after 10 minutes, a page fetches it again"
        );
    }

    let mut db = crate::state::memory();
    let tx = db.transaction().unwrap();
    mirror(&tx, "open", json!({}), &["big".to_owned()]);
    want(&tx, "big");
    let mut over = parts(&picture, "big", 0).remove(0);
    over["parts"] = json!(PARTS + 1);
    receive(&tx, &[over]);
    let Some(Copy::Refused(reason)) = read(&tx, "big", 0) else {
        panic!("no reason past 10 MB");
    };
    assert!(reason.contains("over the limit of 10 MB"), "{reason}");
}

#[test]
fn a_post_names_at_most_20_pictures_and_the_21st_of_a_task_is_past_its_limit() {
    let pictures: Vec<Vec<u8>> = (0..21).map(|mark| png(100, mark)).collect();
    let hashes: Vec<String> = pictures.iter().map(|bytes| hex(bytes)).collect();
    let mut db = crate::state::memory();
    let tx = db.transaction().unwrap();
    mirror(&tx, "open", json!({}), &hashes);
    want(&tx, &hashes[20]);
    receive(&tx, &parts(&pictures[20], &hashes[20], 20));
    assert_eq!(read(&tx, &hashes[20], 20), None, "a post names at most 20");
    assert_eq!(
        shown(
            "a",
            4,
            &json!(
                hashes
                    .iter()
                    .map(|sha256| json!({ "n": 0, "sha256": sha256 }))
                    .collect::<Vec<_>>()
            )
        )
        .as_array()
        .unwrap()
        .len(),
        20
    );

    mirror_in(&tx, 4, Some(1), "open", json!({}), &hashes[..20]);
    mirror_in(&tx, 5, Some(1), "open", json!({}), &hashes[20..]);
    for (n, (bytes, sha256)) in pictures.iter().zip(&hashes).take(20).enumerate() {
        want(&tx, sha256);
        receive(&tx, &parts(bytes, sha256, n as i64));
    }
    want_of(&tx, 5, &hashes[20]);
    let mut fifth = parts(&pictures[20], &hashes[20], 0);
    fifth[0]["ask"] = json!(5);
    receive(&tx, &fifth);

    assert!(matches!(read(&tx, &hashes[19], 19), Some(Copy::Kept(..))));
    let Some(Copy::Refused(reason)) = read_of(&tx, 5, &hashes[20], 0) else {
        panic!("the 21st shows");
    };
    assert_eq!(reason, "it takes the task's pictures past 20");
}

#[test]
fn parts_that_waited_an_hour_go_and_the_owner_away_says_when_it_was_seen() {
    let bytes = png(100 * 1024, 1);
    let sha256 = hex(&bytes);
    let mut db = crate::state::memory();
    let tx = db.transaction().unwrap();
    mirror(&tx, "open", json!({}), std::slice::from_ref(&sha256));
    want(&tx, &sha256);
    let sent = parts(&bytes, &sha256, 0);
    receive(&tx, &sent[..1]);
    tx.execute(
        "UPDATE remote_picture_parts SET received = received - 3601",
        [],
    )
    .unwrap();
    receive(&tx, &sent[1..]);
    let parts = sent.len() as i64;
    assert_eq!(
        read(&tx, &sha256, 0),
        Some(Copy::Missing {
            held: parts - 1,
            parts
        }),
        "the first part went, so the copy waits"
    );

    let now = priory_runtime::clock::wall();
    let seen = now - jiff::SignedDuration::from_mins(4);
    tx.execute(
        "UPDATE leases SET alive = ?1 WHERE runner = 'a'",
        [seen.as_second()],
    )
    .unwrap();
    let away = copy(&tx, "a", 4, 0, &sha256, now).unwrap();
    assert_eq!(
        away,
        Some(Copy::Away(
            Timestamp::from_second(seen.as_second())
                .unwrap()
                .to_string()
        ))
    );
    tx.execute("DELETE FROM leases", []).unwrap();
    assert_eq!(
        copy(&tx, "a", 4, 0, &sha256, now).unwrap(),
        Some(Copy::Away("never".into()))
    );
}

#[test]
fn the_sweep_drops_a_copy_30_days_after_its_ask_closed_and_an_open_outside_ask_after_90() {
    let now = priory_runtime::clock::wall();
    let ago = |days: i64| (now - jiff::SignedDuration::from_hours(24 * days)).to_string();
    let cases = [
        ("answered", json!({ "answered_at": ago(31) }), false),
        ("answered", json!({ "answered_at": ago(1) }), true),
        ("withdrawn", json!({ "withdrawn_at": ago(31) }), false),
        ("open", json!({ "since": ago(91) }), false),
        ("open", json!({ "since": ago(31) }), true),
    ];
    for (state, times, kept) in cases {
        let bytes = png(100, 1);
        let sha256 = hex(&bytes);
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        mirror(&tx, state, times.clone(), std::slice::from_ref(&sha256));
        want(&tx, &sha256);
        receive(&tx, &parts(&bytes, &sha256, 0));

        sweep(&tx, now).unwrap();

        let copies: i64 = tx
            .query_row("SELECT count(*) FROM remote_pictures", [], |row| row.get(0))
            .unwrap();
        assert_eq!(copies, i64::from(kept), "{state} {times}");
    }
}

#[test]
fn a_5_mb_video_gets_a_part_every_second_while_small_pictures_keep_coming() {
    let video = png(5_000_000, 0);
    let sha256 = hex(&video);
    let mut owner = owner(&video);
    let tx = owner.transaction().unwrap();
    wanted_by(&tx, &sha256, CONSUMER);
    tx.execute("UPDATE picture_sends SET started = started - 60", [])
        .unwrap();
    for n in 1..=20 {
        let small = png(64 * 1024, n as u8);
        let small_sha256 = hex(&small);
        tx.execute(
            "INSERT INTO picture_bytes (sha256, bytes) VALUES (?1, ?2)",
            params![small_sha256, small],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO ask_pictures (ask, n, path, alt, sha256, kind, media)
             VALUES (4, ?1, '.priory/n.png', '', ?2, 'image', 'image/png')",
            params![n, small_sha256],
        )
        .unwrap();
        let data =
            json!({ "runner": "a", "ask": 4, "n": n, "sha256": small_sha256, "from": CONSUMER });
        wanted(&tx, &data, Some("a"), "priory.a", &factory()).unwrap();
        // Two new 6-part pictures a second would take all 8 parts, smallest first.
        let data = json!({ "runner": "a", "ask": 4, "n": n, "sha256": small_sha256,
                           "from": "priory.view.c" });
        wanted(&tx, &data, Some("a"), "priory.a", &factory()).unwrap();
        pace(&tx, "a", at(n)).unwrap();
        let sent = flushed(&tx);
        let video_parts = sent.iter().filter(|part| part["sha256"] == sha256).count();
        assert_eq!(video_parts, 1, "second {n}: {} parts in all", sent.len());
        assert_eq!(sent.len(), 8, "second {n}: the small ones take the rest");
    }
}
