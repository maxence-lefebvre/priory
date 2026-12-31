//! An agent's ask whose picture will not show because of its own file is refused and stores
//! nothing; one that only the shared limits, or the lack of a folder, keep from showing is stored.

use super::*;
use crate::tools::{self, Call};
use crate::trace::Trace;
use priory_factory::factory::Factory;
use std::fs;
use std::os::unix::fs::symlink;

/// A PNG of one by one pixel, with `pad` bytes after its header.
fn png(pad: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(1u32.to_be_bytes());
    bytes.extend(1u32.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    bytes.resize(bytes.len() + pad, 0);
    bytes
}

/// A groom task with a live run, whose earlier run left an open ask.
struct Home {
    dir: PathBuf,
    factory: Factory,
    db: Connection,
}

/// What a refused call must leave as it was: asks, open asks, queued pushes and tasks.
type Counts = (i64, i64, i64, i64);

impl Home {
    fn new(name: &str, worktree: bool) -> Self {
        let dir =
            std::env::temp_dir().join(format!("priory-refusals-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("work/.priory")).unwrap();
        let groom = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/groom");
        let factory = priory_factory::factory::load(&groom).0;
        let mut db = crate::state::memory();
        crate::state::written_steps(&mut db, &factory.workflows).unwrap();
        let work = worktree.then(|| dir.join("work").to_string_lossy().into_owned());
        db.execute(
            "INSERT INTO tasks (key, workflow, step, state, band, lane, lane_derived, trigger,
               source, entered, repo, branch, worktree)
             VALUES ('cli:7', 'groom', 'groom', 'running', 'now', 'cli', 0, 'cli', '7',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'acme/shop', 'priory/7', ?1)",
            [work],
        )
        .unwrap();
        db.execute_batch(
            "INSERT INTO runs (task, step, tmux, session, started, ended)
               VALUES (1, 'groom', 't', 'old', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), 'x');
             INSERT INTO asks (task, run, step, kind, question, options)
               VALUES (1, 1, 'groom', 'agent', 'Earlier?', '[]');
             INSERT INTO runs (task, step, tmux, session, started)
               VALUES (1, 'groom', 't', 's', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'));",
        )
        .unwrap();
        Home { dir, factory, db }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.join("work/.priory").join(name)
    }

    fn ask(&mut self, text: &str) -> Result<String, String> {
        let trace = Trace {
            factory: &self.factory,
            revision: None,
            machine: None,
            runner: None,
            usage: priory_runtime::transcript::usage,
        };
        let call = Call {
            session: "s".to_owned(),
            tool: "ask".to_owned(),
            arguments: json!({
                "question": "Ship it?", "options": [], "recommendation": "ship",
                "tradeoff": "none", "text": text,
            }),
        };
        let kit = crate::kit::Current {
            kit: None,
            memories: None,
        };
        tools::call(&mut self.db, &call, &trace, kit, &|_, _| None)
            .unwrap()
            .0
    }

    fn counts(&self) -> Counts {
        self.db
            .query_row(
                "SELECT (SELECT count(*) FROM asks),
                   (SELECT count(*) FROM asks WHERE withdrawn IS NULL),
                   (SELECT count(*) FROM push_queue), (SELECT count(*) FROM tasks)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap()
    }

    /// The hash and reason of each picture the newest ask shows.
    fn shown(&self) -> Vec<(Option<String>, Option<String>)> {
        self.db
            .prepare(
                "SELECT sha256, reason FROM ask_pictures
                 WHERE ask = (SELECT max(id) FROM asks) ORDER BY n",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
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
fn an_ask_whose_own_file_keeps_a_picture_from_showing_stores_nothing_and_says_why() {
    let mut home = Home::new("own", true);
    fs::write(home.file("good.png"), png(0)).unwrap();
    symlink(home.file("good.png"), home.file("link.png")).unwrap();
    fs::write(home.dir.join("work/root.png"), png(0)).unwrap();
    fs::write(home.file("env.png"), "API_KEY=1\n").unwrap();
    fs::write(
        home.file("draw.png"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
    )
    .unwrap();
    let big = fs::File::create(home.file("big.png")).unwrap();
    big.set_len(11 * 1024 * 1024).unwrap();
    let outside = "put the file itself in .priory/, not a symlink or a file outside .priory/";
    let refused = [
        ("gone.png", "there is no file gone.png in .priory/"),
        (".priory/link.png", outside),
        ("root.png", outside),
        (
            ".priory/env.png",
            "it is not a PNG, JPEG, WebP, GIF, MP4 or WebM file",
        ),
        (
            ".priory/draw.png",
            "an SVG or HTML file is refused: it can carry script",
        ),
        (
            ".priory/big.png",
            "the file is 11.5 MB, over the limit of 10 MB",
        ),
    ];
    let before = home.counts();
    for (path, why) in refused {
        let said = home.ask(&format!("![Good](good.png) ![Shot]({path})"));

        assert_eq!(
            said,
            Err(format!(
                "ask not stored, since a picture it names will not show: {path} shows no picture: {why}. Put each file in place, or take the picture out of the text, then ask again. An image inside a fenced code block names no file"
            ))
        );
        assert_eq!(home.counts(), before, "{path}");
    }
}

#[test]
fn the_same_ask_after_its_file_is_put_in_place_is_stored_with_the_picture() {
    let mut home = Home::new("repair", true);
    let text = "![After](after.png)\n\n```md\n![Quoted](.priory/never.png)\n```";
    let refused = home.ask(text).unwrap_err();
    assert!(refused.contains("after.png shows no picture"), "{refused}");
    assert!(!refused.contains("never.png"), "{refused}");
    assert_eq!(home.ask(text), Err(refused));

    let bytes = png(0);
    fs::write(home.file("after.png"), &bytes).unwrap();
    let stored = home.ask(text).unwrap();

    assert!(stored.starts_with("ask 2 stored"), "{stored}");
    assert_eq!(home.shown(), [(Some(hex(&bytes)), None)]);
}

#[test]
fn a_picture_only_the_limits_or_no_folder_refuse_leaves_the_ask_stored() {
    let mut home = Home::new("limits", true);
    let many: String = (0..=MOST)
        .map(|n| format!("![{n}](one{n}.png)\n"))
        .collect();
    for n in 0..=MOST {
        fs::write(home.file(&format!("one{n}.png")), png(n)).unwrap();
    }
    assert!(home.ask(&many).is_ok());
    let past = &home.shown()[MOST];
    assert!(
        past.1
            .as_deref()
            .unwrap()
            .starts_with("an ask shows at most ")
    );

    let mut home = Home::new("bytes", true);
    home.db
        .execute_batch(
            "INSERT INTO picture_bytes (sha256, bytes) VALUES ('held', x'00');
             INSERT INTO ask_pictures (ask, n, path, alt, sha256, kind, media, bytes)
               VALUES (1, 0, 'held.png', 'held', 'held', 'image', 'image/png', 52428800);",
        )
        .unwrap();
    fs::write(home.file("one.png"), png(0)).unwrap();
    let stored = home.ask("![One](one.png)").unwrap();
    assert!(stored.contains("one.png shows no picture: it takes the task's pictures past 50 MB"));

    let mut home = Home::new("nowhere", false);
    let stored = home.ask("![Gone](gone.png)").unwrap();
    assert!(stored.contains("gone.png shows no picture: this ask has no folder"));
    assert_eq!(home.shown().len(), 1);
}
