//! The limits a task's pictures share, the sweep that drops their bytes, and the checks of what
//! a file is before Priory reads it.

use super::*;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

/// A PNG of `width` by `height`: its signature and header chunk, then `pad` bytes.
fn png(width: u32, height: u32, pad: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    bytes.resize(bytes.len() + pad, 0);
    bytes
}

/// A worktree with a `.priory/` folder, and a state whose task 1 works in it.
struct Home {
    dir: PathBuf,
    db: Connection,
}

impl Home {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("priory-pictures-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("work/.priory")).unwrap();
        let db = crate::state::open_at(&dir.join("state.db")).unwrap();
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, worktree)
             VALUES (1, 'cli:a', 'build', 'code', 'queued', 'cli', 'a', ?1)",
            [dir.join("work").to_string_lossy()],
        )
        .unwrap();
        Home { dir, db }
    }

    fn work(&self) -> PathBuf {
        self.dir.join("work").canonicalize().unwrap()
    }

    /// Writes `.priory/{name}`, a PNG `n` pixels wide.
    fn shot(&self, name: &str, n: u32) -> String {
        fs::write(self.dir.join("work/.priory").join(name), png(n, 1, 0)).unwrap();
        format!("![{name}](.priory/{name})")
    }

    /// An ask of task 1 with `text`, its pictures taken: the lines of those it shows none of.
    fn ask(&mut self, text: &str) -> (i64, Vec<String>) {
        let work = self.work();
        let tx = self.db.transaction().unwrap();
        tx.execute(
            "INSERT INTO asks (task, step, kind, question, options, text)
             VALUES (1, 'code', 'agent', 'Ship it?', '[]', ?1)",
            [text],
        )
        .unwrap();
        let id = tx.last_insert_rowid();
        let unshown = take(&tx, id, Some(&work)).unwrap();
        tx.commit().unwrap();
        (id, unshown)
    }

    fn changed(&mut self, ask: i64) -> bool {
        let tx = self.db.transaction().unwrap();
        changed(&tx, ask).unwrap()
    }

    fn reasons(&self, ask: i64) -> Vec<Option<String>> {
        self.db
            .prepare("SELECT reason FROM ask_pictures WHERE ask = ?1 ORDER BY n")
            .unwrap()
            .query_map([ask], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_tasks_asks_share_twenty_pictures_and_an_identical_file_counts_once() {
    let mut home = Home::new("items");
    let first: String = (0..15)
        .map(|n| home.shot(&format!("a{n}.png"), n + 1))
        .collect();
    let second: String = (0..10)
        .map(|n| home.shot(&format!("b{n}.png"), n + 100))
        .collect();
    let same = home.shot("same.png", 1);
    let (_, unshown) = home.ask(&first);
    assert_eq!(unshown, Vec::<String>::new());

    let (ask, unshown) = home.ask(&format!("{same}{second}"));

    let past = "it takes the task's pictures past 20";
    assert_eq!(home.reasons(ask)[0], None, "a0.png's bytes count once");
    assert_eq!(
        unshown,
        (5..10)
            .map(|n| format!(".priory/b{n}.png shows no picture: {past}"))
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_tasks_asks_share_50_mb_of_pictures() {
    let mut home = Home::new("bytes");
    let (held, _) = home.ask("held");
    home.db
        .execute(
            "INSERT INTO ask_pictures (ask, n, folder, path, alt, sha256, kind, media, bytes)
             VALUES (?1, 0, NULL, '.priory/held.png', '', ?2, 'image', 'image/png', ?3)",
            params![held, "f".repeat(64), (TASK_BYTES - 10) as i64],
        )
        .unwrap();
    let shot = home.shot("a.png", 9);

    let (_, unshown) = home.ask(&shot);

    assert_eq!(
        unshown,
        [".priory/a.png shows no picture: it takes the task's pictures past 50 MB"]
    );
}

#[test]
fn an_answers_check_ignores_a_limit_that_another_ask_moved() {
    let mut home = Home::new("moved");
    let first: String = (0..20)
        .map(|n| home.shot(&format!("a{n}.png"), n + 1))
        .collect();
    home.ask(&first);
    let later = home.shot("later.png", 500);
    let (ask, unshown) = home.ask(&later);
    assert_eq!(
        unshown,
        [".priory/later.png shows no picture: it takes the task's pictures past 20"]
    );

    home.db
        .execute("DELETE FROM ask_pictures WHERE ask = 1", [])
        .unwrap();

    assert!(
        !home.changed(ask),
        "room freed elsewhere is no change to this ask"
    );
}

#[test]
fn a_file_its_size_takes_past_the_limit_is_refused_before_it_is_read() {
    let home = Home::new("size");
    let mut room = Room::ask();
    room.held.insert("a".repeat(64), TASK_BYTES - 10);
    let file = home.dir.join("work/.priory/big.png");
    fs::write(&file, png(4, 4, 100)).unwrap();
    // A file Priory cannot read: the refusal must come from its size alone.
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();

    let refused = read_one(&home.work(), ".priory/big.png", None, Some(&room)).err();

    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        refused.as_deref(),
        Some("it takes the ask's pictures past 50 MB")
    );
}

#[test]
fn a_priory_folder_whose_canonical_path_is_elsewhere_shows_nothing() {
    let home = Home::new("link");
    home.shot("a.png", 3);
    let linked = home.dir.join("linked");
    symlink(home.dir.join("work"), &linked).unwrap();

    let refused = read_one(&linked, ".priory/a.png", None, None).err();

    assert_eq!(
        refused.as_deref(),
        Some("put the file itself in .priory/, not a symlink or a file outside .priory/")
    );
}

#[test]
fn a_long_text_names_one_picture_past_the_limit_for_the_rest() {
    let text: String = (0..32_000)
        .map(|n| format!("![x](.priory/{n}.png)\n"))
        .collect();
    assert_eq!(named([text.as_str()]).len(), MOST + 1);
    let mut home = Home::new("many");

    let (ask, unshown) = home.ask(&text);

    assert_eq!(home.reasons(ask).len(), MOST + 1);
    assert_eq!(
        unshown.last().map(String::as_str),
        Some(
            ".priory/20.png shows no picture: an ask shows at most 20 pictures, so this one and the rest are not shown"
        )
    );
}

#[test]
fn a_fence_closes_only_on_its_own_marker_and_opens_after_a_list_marker() {
    let text = "```\n~~~\n![in](.priory/in.png)\n```\n![after](.priory/after.png)\n\
                - ```\n  ![listed](.priory/listed.png)\n  ```\n![last](.priory/last.png)";
    let paths: Vec<_> = named([text]).into_iter().map(|named| named.path).collect();
    assert_eq!(paths, [".priory/after.png", ".priory/last.png"]);
}

#[test]
fn the_sweep_drops_the_bytes_and_keeps_each_rows_hash() {
    let mut home = Home::new("sweep");
    let shot = home.shot("a.png", 7);
    let (closed, _) = home.ask(&shot);
    let (open, _) = home.ask(&shot);
    home.db
        .execute(
            "UPDATE asks SET answer = 'ship', answered = '2020-01-01T00:00:00Z' WHERE id = ?1",
            [closed],
        )
        .unwrap();

    sweep(&home.db).unwrap();

    assert_eq!(home.reasons(closed), [Some(NOT_KEPT.to_owned())]);
    assert_eq!(
        home.reasons(open),
        [None],
        "an open ask of a live task keeps its bytes"
    );
    let hashes: i64 = home
        .db
        .query_row(
            "SELECT count(*) FROM ask_pictures WHERE sha256 IS NOT NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hashes, 2);
    assert_eq!(listed(&home.db, closed).unwrap()[0]["url"], Value::Null);
    home.db
        .execute(
            "UPDATE asks SET answer = 'ship', answered = '2020-01-01T00:00:00Z' WHERE id = ?1",
            [open],
        )
        .unwrap();
    sweep(&home.db).unwrap();
    let kept: i64 = home
        .db
        .query_row("SELECT count(*) FROM picture_bytes", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kept, 0);
}

#[test]
fn an_identical_outside_ask_after_the_sweep_keeps_its_answer() {
    let mut home = Home::new("outside");
    let shot = home.shot("a.png", 7);
    let fields = json!({ "question": "Ship it?", "text": shot, "options": ["ship", "wait"] });
    let work = home.work();
    let asked = |home: &mut Home| {
        crate::tools::ask_outside(&mut home.db, "page.ship", &fields, Some(&work), &[])
            .unwrap()
            .unwrap()
    };
    asked(&mut home);
    home.db
        .execute(
            "UPDATE asks SET answer = 'ship', answered = '2020-01-01T00:00:00Z' WHERE name = 'page.ship'",
            [],
        )
        .unwrap();
    sweep(&home.db).unwrap();

    asked(&mut home);

    let (revision, answer): (i64, Option<String>) = home
        .db
        .query_row(
            "SELECT revision, answer FROM asks WHERE name = 'page.ship'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((revision, answer.as_deref()), (1, Some("ship")));
}

#[test]
fn an_outside_ask_nobody_answers_drops_its_bytes_after_90_days() {
    let mut home = Home::new("unanswered");
    let shot = home.shot("a.png", 7);
    let work = home.work();
    for (name, created) in [
        ("old", "2020-01-01T00:00:00Z"),
        ("new", "2100-01-01T00:00:00Z"),
    ] {
        let fields = json!({ "question": name, "text": shot });
        crate::tools::ask_outside(&mut home.db, name, &fields, Some(&work), &[])
            .unwrap()
            .unwrap();
        home.db
            .execute(
                "UPDATE asks SET created = ?1 WHERE name = ?2",
                [created, name],
            )
            .unwrap();
    }

    sweep(&home.db).unwrap();

    let reasons: Vec<(String, Option<String>)> = home
        .db
        .prepare(
            "SELECT asks.name, ask_pictures.reason FROM ask_pictures
             JOIN asks ON asks.id = ask_pictures.ask ORDER BY asks.name",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        reasons,
        [
            ("new".to_owned(), None),
            ("old".to_owned(), Some(NOT_KEPT.to_owned()))
        ]
    );
}

#[test]
fn an_ask_an_older_release_stored_keeps_its_answer_and_a_repaired_picture_asks_again() {
    let mut home = Home::new("older");
    fs::write(home.dir.join("work/a.png"), png(2, 1, 0)).unwrap();
    home.shot("a.png", 3);
    let (ask, unshown) = home.ask("![A](a.png)");
    assert_eq!(unshown, Vec::<String>::new(), "the file in .priory/ wins");
    let older = format!(
        "{OLD_OUTSIDE}{}, such as a symlink or a file elsewhere",
        home.work().display()
    );
    let refused = |home: &Home, reason: &str| {
        home.db
            .execute(
                "UPDATE ask_pictures SET sha256 = NULL, reason = ?2 WHERE ask = ?1",
                params![ask, reason],
            )
            .unwrap();
    };

    refused(&home, &older);
    let kept = home.changed(ask);
    refused(&home, "there is no file a.png in .priory/");

    assert!(
        !kept,
        "the older release read the copy at the root, which it still refuses"
    );
    assert!(
        home.changed(ask),
        "a picture put in place after the ask asks again"
    );
}
