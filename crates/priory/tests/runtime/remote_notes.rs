//! A note read on any machine leaves the desk of its runner and of every view-only machine.

use super::*;

/// Stores a note of runner `a` as its `notify` tool does, and posts it on the log. Returns its seq.
fn noted(a: &Setup, title: &str) -> i64 {
    let seq: i64 = rusqlite::Connection::open(a.dir.join("priory.db"))
        .unwrap()
        .query_row(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES (lower(hex(randomblob(16))), 'priory.report', 'notify',
               strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
               json_object('line', ?1, 'title', ?1, 'text', NULL), '[]', 'report')
             RETURNING seq",
            [title],
            |row| row.get(0),
        )
        .unwrap();
    a.publish(&Message::new(
        "priory.notify.posted",
        json!({ "runner": "a", "key": ASKED_KEY, "title": title, "text": null, "seq": seq }),
    ));
    seq
}

/// The seq of the report the view's desk lists with `title`, once its presence is `listed`.
fn on_desk(address: &str, title: &str, listed: bool) -> Option<i64> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (status, desk) = runner_http(address, "GET", "/api/desk", "");
        assert_eq!(status, 200, "{desk}");
        let seq = desk["ranked"].as_array().unwrap().iter().find_map(|item| {
            (item["kind"] == "report" && item["title"] == title).then(|| item["id"].as_i64())?
        });
        if seq.is_some() == listed {
            return seq;
        }
        assert!(
            Instant::now() < deadline,
            "{title} listed: {listed}: {desk}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until runner `a` reads its note `seq` as read.
fn read_on_a(a: &Setup, seq: i64) {
    let deadline = Instant::now() + Duration::from_secs(60);
    let db = rusqlite::Connection::open(a.dir.join("priory.db")).unwrap();
    loop {
        let read: Option<String> = db
            .query_row("SELECT read FROM inbox WHERE seq = ?1", [seq], |row| {
                row.get(0)
            })
            .unwrap();
        if read.is_some() {
            return;
        }
        assert!(Instant::now() < deadline, "runner a never read note {seq}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_note_read_on_a_view_only_machine_by_web_or_cli_or_on_its_runner_leaves_both_desks() {
    let (a, laptop, _ask, address) = asked_on_a_viewed("view-only-notes");
    let first = noted(&a, "PR 7 is green");
    let mirrored = on_desk(&address, "PR 7 is green", true).unwrap();

    let (status, body) = runner_http(
        &address,
        "POST",
        &format!("/api/inbox/{mirrored}/read"),
        "{}",
    );

    assert_eq!(status, 200, "{body}");
    on_desk(&address, "PR 7 is green", false);
    read_on_a(&a, first);
    let second = noted(&a, "PR 8 is green");
    on_desk(&address, "PR 8 is green", true).unwrap();
    let read = a.priory(&["inbox", "read", &second.to_string()]);
    assert!(
        read.status.success(),
        "{}",
        String::from_utf8_lossy(&read.stderr)
    );
    on_desk(&address, "PR 8 is green", false);
    let third = noted(&a, "PR 9 is green");
    let mirrored = on_desk(&address, "PR 9 is green", true).unwrap();
    let read = laptop.priory(&["inbox", "read", &mirrored.to_string()]);
    assert!(
        read.status.success(),
        "{}",
        String::from_utf8_lossy(&read.stderr)
    );
    on_desk(&address, "PR 9 is green", false);
    read_on_a(&a, third);
}
