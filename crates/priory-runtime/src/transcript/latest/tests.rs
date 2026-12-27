use super::*;
use proptest::prelude::*;
use std::io::Write;

fn tool(name: &str, input: &str, time: &str) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"{time}","message":{{"content":[{{"type":"tool_use","id":"t","name":"{name}","input":{input}}}]}}}}"#
    ) + "\n"
}

fn said(text: &str, time: &str) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"{time}","message":{{"content":[{{"type":"text","text":"{text}"}}]}}}}"#
    ) + "\n"
}

fn result_line(size: usize) -> String {
    format!(
        r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"t","content":"{}"}}]}}}}"#,
        "x".repeat(size)
    ) + "\n"
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

fn append(path: &Path, text: &str) {
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

/// The newest act past `cursor`, whatever it is.
fn newest(path: &Path, cursor: Option<&Cursor>) -> io::Result<(Option<Latest>, Cursor)> {
    latest(path, cursor, |latest| Some(latest.clone()))
}

fn act(read: &io::Result<(Option<Latest>, Cursor)>) -> Option<Act> {
    read.as_ref()
        .unwrap()
        .0
        .as_ref()
        .map(|latest| latest.act.clone())
}

#[test]
fn the_newest_entry_wins_and_gives_its_time() {
    let dir = tempfile();
    let path = dir.join("t.jsonl");
    write(
        &path,
        &(tool(
            "Bash",
            r#"{"command":"cargo test"}"#,
            "2026-12-27T10:00:00Z",
        ) + &said("Now the docs.", "2026-12-27T10:01:00Z")
            + &result_line(10)),
    );
    let (found, _) = newest(&path, None).unwrap();
    let latest = found.unwrap();
    assert_eq!(latest.act, Act::Message("Now the docs.".into()));
    assert_eq!(latest.time.as_deref(), Some("2026-12-27T10:01:00Z"));
    append(
        &path,
        &tool(
            "Edit",
            r#"{"file_path":"/w/src/a.rs"}"#,
            "2026-12-27T10:02:00Z",
        ),
    );
    let (_, cursor) = newest(&path, None).unwrap();
    assert_eq!(cursor.end, std::fs::metadata(&path).unwrap().len());
    assert_eq!(
        act(&newest(&path, None)),
        Some(Act::File("edit", "/w/src/a.rs".into()))
    );
}

#[test]
fn a_read_resumes_at_its_cursor_and_waits_for_a_whole_line() {
    let dir = tempfile();
    let path = dir.join("t.jsonl");
    write(&path, &tool("Read", r#"{"file_path":"/w/a.md"}"#, "t1"));
    let first = newest(&path, None).unwrap();
    assert_eq!(first.0.unwrap().act, Act::File("read", "/w/a.md".into()));
    let line = tool("Bash", r#"{"command":"git push"}"#, "t2");
    append(&path, &line[..20]);
    let half = newest(&path, Some(&first.1)).unwrap();
    assert_eq!(half.0, None);
    assert_eq!(half.1, first.1);
    append(&path, &line[20..]);
    let whole = newest(&path, Some(&half.1)).unwrap();
    assert_eq!(whole.0.unwrap().act, Act::Shell("git push".into()));
    let nothing = newest(&path, Some(&whole.1)).unwrap();
    assert_eq!(nothing.0, None);
}

#[test]
fn a_long_transcript_reads_only_its_tail() {
    let dir = tempfile();
    let path = dir.join("t.jsonl");
    let mut text = tool("Bash", r#"{"command":"old"}"#, "t1");
    while (text.len() as u64) < 3 * LATEST_TAIL {
        text += &result_line(4000);
    }
    text += &said("Fresh.", "t2");
    write(&path, &text);
    let (found, cursor) = newest(&path, None).unwrap();
    assert_eq!(found.unwrap().act, Act::Message("Fresh.".into()));
    assert_eq!(cursor.end, text.len() as u64);
    // The old call is past the tail, so a file with nothing newer in reach says nothing.
    let mut stale = tool("Bash", r#"{"command":"old"}"#, "t1");
    while (stale.len() as u64) < 2 * LATEST_TAIL {
        stale += &result_line(4000);
    }
    write(&path, &stale);
    assert_eq!(act(&newest(&path, None)), None);
}

#[test]
fn a_cut_or_replaced_transcript_reads_again_from_its_tail() {
    let dir = tempfile();
    let path = dir.join("t.jsonl");
    write(&path, &(said("Before.", "t1") + &result_line(2000)));
    let (_, cursor) = newest(&path, None).unwrap();
    // Cut: shorter than the cursor.
    write(&path, &said("After the cut.", "t2"));
    let cut = newest(&path, Some(&cursor)).unwrap();
    assert_eq!(cut.0.unwrap().act, Act::Message("After the cut.".into()));
    // Rotated: another file takes the path, longer than the cursor.
    let other = dir.join("new.jsonl");
    write(&other, &(result_line(4000) + &said("Rotated.", "t3")));
    std::fs::rename(&other, &path).unwrap();
    let rotated = newest(&path, Some(&cut.1)).unwrap();
    assert_eq!(rotated.0.unwrap().act, Act::Message("Rotated.".into()));
    // A new path, as a resumed session's, reads from its own tail.
    let moved = dir.join("moved.jsonl");
    write(&moved, &said("Moved.", "t4"));
    assert_eq!(
        act(&newest(&moved, Some(&rotated.1))),
        Some(Act::Message("Moved.".into()))
    );
    // Missing.
    std::fs::remove_file(&moved).unwrap();
    let missing = newest(&moved, None).unwrap_err();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
}

#[test]
fn codex_calls_and_messages_read_as_acts() {
    let dir = tempfile();
    let path = dir.join("rollout.jsonl");
    let lines = [
        r#"{"type":"response_item","timestamp":"t1","payload":{"type":"function_call","name":"shell","arguments":"{\"command\":[\"bash\",\"-lc\",\"cargo clippy --all\"]}"}}"#,
        r#"{"type":"response_item","timestamp":"t2","payload":{"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"git status\"}"}}"#,
        r#"{"type":"response_item","timestamp":"t3","payload":{"type":"custom_tool_call","name":"apply_patch","input":"*** Begin Patch\n*** Update File: src/lib.rs\n@@"}}"#,
        r#"{"type":"response_item","timestamp":"t4","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Done with the lib."}]}}"#,
        r#"{"type":"response_item","timestamp":"t5","payload":{"type":"function_call","name":"view_image","arguments":"{}"}}"#,
        r#"{"type":"response_item","timestamp":"t6","payload":{"type":"function_call","name":"shell","arguments":"{\"command\":[\"env\",\"TOKEN=first s3cr3t\",\"cargo\"]}"}}"#,
    ];
    let expected = [
        Act::Shell("cargo clippy --all".into()),
        Act::Shell("git status".into()),
        Act::File("edit", "src/lib.rs".into()),
        Act::Message("Done with the lib.".into()),
        Act::Tool("view_image".into()),
        Act::Argv(vec![
            "env".into(),
            "TOKEN=first s3cr3t".into(),
            "cargo".into(),
        ]),
    ];
    for (line, expected) in lines.iter().zip(expected) {
        write(&path, &format!("{line}\n"));
        assert_eq!(act(&newest(&path, None)), Some(expected));
    }
}

#[test]
fn a_read_falls_back_to_an_older_act_that_take_takes() {
    let dir = tempfile();
    let path = dir.join("t.jsonl");
    let both = r#"{"type":"assistant","timestamp":"t2","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"ls"}},{"type":"text","text":"Refused."}]}}"#;
    write(&path, &(said("Older.", "t1") + both + "\n"));
    let tools =
        |latest: &Latest| (!matches!(latest.act, Act::Message(_))).then(|| latest.act.clone());
    assert_eq!(
        latest(&path, None, tools).unwrap().0,
        Some(Act::Shell("ls".into()))
    );
    let older = |latest: &Latest| (latest.act == Act::Message("Older.".into())).then_some(1);
    assert_eq!(latest(&path, None, older).unwrap().0, Some(1));
}

#[cfg(unix)]
#[test]
fn a_fifo_or_a_link_out_of_the_folder_is_refused_without_a_wait() {
    let dir = tempfile();
    let fifo = dir.join("fifo.jsonl");
    let name = std::ffi::CString::new(fifo.to_string_lossy().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let refused = newest(&fifo, None).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::InvalidInput);
    assert!(crate::transcript::usage(&fifo, 0).is_none());
    let outside = tempfile();
    let secret = outside.join("secret.jsonl");
    write(&secret, &said("Outside.", "t1"));
    let link = dir.join("link.jsonl");
    std::os::unix::fs::symlink(&secret, &link).unwrap();
    assert_eq!(
        newest(&link, None).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    let inside = dir.join("inside.jsonl");
    write(&inside, &said("Inside.", "t1"));
    let near = dir.join("near.jsonl");
    std::os::unix::fs::symlink(&inside, &near).unwrap();
    assert_eq!(
        act(&newest(&near, None)),
        Some(Act::Message("Inside.".into()))
    );
}

proptest! {
    #[test]
    fn any_transcript_reads_without_a_panic(
        lines in proptest::collection::vec(
            prop_oneof![
                any::<String>(),
                Just(tool("Bash", r#"{"command":"ls"}"#, "t")),
                Just(said("Hi.", "t")),
                "[\\{\\}\":a-z,\\[\\] ]{0,80}",
            ],
            0..20,
        ),
        cut in 0usize..400,
    ) {
        let dir = tempfile();
        let path = dir.join("t.jsonl");
        let text = lines.join("\n");
        let cut = cut.min(text.len());
        std::fs::write(&path, &text.as_bytes()[..cut]).unwrap();
        let (_, cursor) = newest(&path, None).unwrap();
        std::fs::write(&path, text.as_bytes()).unwrap();
        let (_, after) = newest(&path, Some(&cursor)).unwrap();
        prop_assert!(after.end <= text.len() as u64);
    }
}

/// What reading 30 live transcripts of 12 MB costs: the first read of each, a steady read of 70 KB
/// more each, and a whole read for contrast. Run with
/// `cargo test -p priory-runtime --release --lib latest_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn latest_cost() {
    let dir = tempfile();
    let paths: Vec<PathBuf> = (0..30).map(|n| dir.join(&format!("{n}.jsonl"))).collect();
    let mut text = String::new();
    while text.len() < 12_000_000 {
        text += &tool(
            "Bash",
            r#"{"command":"cargo test --lib"}"#,
            "2026-12-27T10:00:00Z",
        );
        text += &result_line(3000);
        text += &said("Checking the next part.", "2026-12-27T10:00:01Z");
    }
    for path in &paths {
        write(path, &text);
    }
    let timed = |name: &str, read: &mut dyn FnMut()| {
        let best = (0..3)
            .map(|_| {
                let started = std::time::Instant::now();
                read();
                started.elapsed()
            })
            .min()
            .unwrap();
        println!("{name}: {best:.1?} for 30 transcripts");
    };
    let mut cursors: Vec<Cursor> = Vec::new();
    timed("first read", &mut || {
        cursors = paths
            .iter()
            .map(|path| newest(path, None).unwrap().1)
            .collect();
    });
    let more = (tool("Read", r#"{"file_path":"/w/a.rs"}"#, "t") + &result_line(3000)).repeat(23);
    println!("steady growth: {} bytes each", more.len());
    for path in &paths {
        append(path, &more);
    }
    let start = cursors.clone();
    timed("steady read", &mut || {
        for (path, cursor) in paths.iter().zip(&start) {
            newest(path, Some(cursor)).unwrap();
        }
    });
    timed("whole read and parse", &mut || {
        for path in &paths {
            let bytes = std::fs::read(path).unwrap();
            let found = bytes
                .split(|&byte| byte == b'\n')
                .flat_map(entry)
                .fold(None, |_, found| Some(found));
            assert!(found.is_some());
        }
    });
}

/// A fresh folder, removed when it drops.
struct Scratch(PathBuf);

impl Scratch {
    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tempfile() -> Scratch {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("priory-latest-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}
