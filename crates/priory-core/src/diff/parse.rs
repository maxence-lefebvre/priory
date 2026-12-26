//! Git's output for a diff, read into files, hunks and lines. Git prints what a branch holds, so
//! every reader here returns or refuses without panicking on any bytes.

/// The most bytes of one line's text a read returns. A longer line is cut and marked.
pub(crate) const LINE_BYTES: usize = 4096;

/// One file a diff changes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct File {
    pub(crate) path: String,
    /// The path before a rename or a copy.
    pub(crate) old_path: Option<String>,
    pub(crate) status: &'static str,
    /// Lines added and deleted; none for a binary file.
    pub(crate) counts: Option<(u64, u64)>,
    pub(crate) old_blob: String,
    pub(crate) new_blob: String,
}

/// The files of `git diff --raw --numstat -z --no-abbrev`, in git's order.
pub(crate) fn files(output: &[u8]) -> Result<Vec<File>, String> {
    let mut fields = output.split(|byte| *byte == 0).map(String::from_utf8_lossy);
    let mut raw = Vec::new();
    let mut counts = Vec::new();
    while let Some(field) = fields.next() {
        if field.is_empty() {
            continue;
        }
        if let Some(header) = field.strip_prefix(':') {
            let parts: Vec<&str> = header.split(' ').collect();
            let [_, _, old_blob, new_blob, status] = parts[..] else {
                return Err(format!(
                    "a raw line git printed is not five fields: {header:?}"
                ));
            };
            let letter = status.chars().next().unwrap_or('M');
            let mut path = || fields.next().map(|path| path.into_owned());
            let (old_path, path) = match letter {
                'R' | 'C' => (path(), path()),
                _ => (None, path()),
            };
            let Some(path) = path else {
                return Err("a raw line git printed has no path".to_owned());
            };
            raw.push(File {
                path,
                old_path,
                status: status_of(letter),
                counts: None,
                old_blob: old_blob.to_owned(),
                new_blob: new_blob.to_owned(),
            });
            continue;
        }
        let mut parts = field.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(format!(
                "a count line git printed is not three fields: {field:?}"
            ));
        };
        // A rename or a copy names its two paths in the next two fields.
        if path.is_empty() {
            fields.next();
            fields.next();
        }
        counts.push(added.parse().ok().zip(deleted.parse().ok()));
    }
    if raw.len() != counts.len() {
        return Err(format!(
            "git printed {} files but {} counts",
            raw.len(),
            counts.len()
        ));
    }
    for (file, counted) in raw.iter_mut().zip(counts) {
        file.counts = counted;
    }
    Ok(raw)
}

fn status_of(letter: char) -> &'static str {
    match letter {
        'A' => "added",
        'D' => "deleted",
        'R' => "renamed",
        'C' => "copied",
        'T' => "type_changed",
        _ => "modified",
    }
}

/// What a line of a hunk does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Context,
    Add,
    Delete,
}

impl Kind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Context => "context",
            Kind::Add => "add",
            Kind::Delete => "delete",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub(crate) kind: Kind,
    /// Its number in the old file, none for an added line.
    pub(crate) old: Option<u64>,
    /// Its number in the new file, none for a deleted line.
    pub(crate) new: Option<u64>,
    pub(crate) text: String,
    /// Whether `text` was cut at `LINE_BYTES`.
    pub(crate) clipped: bool,
    /// Whether the file ends on this line with no newline.
    pub(crate) no_newline: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hunk {
    pub(crate) old_start: u64,
    pub(crate) old_lines: u64,
    pub(crate) new_start: u64,
    pub(crate) new_lines: u64,
    /// The text after the second `@@`, such as the function the hunk is in.
    pub(crate) header: String,
    pub(crate) lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Patch {
    pub(crate) binary: bool,
    pub(crate) hunks: Vec<Hunk>,
}

/// The first file's hunks in the unified patch `output`.
pub(crate) fn patch(output: &[u8]) -> Result<Patch, String> {
    let mut patch = Patch::default();
    let lines = output.split(|byte| *byte == b'\n');
    let mut files = 0;
    let (mut old, mut new) = (0u64, 0u64);
    let (mut old_left, mut new_left) = (0u64, 0u64);
    for line in lines {
        if old_left > 0 || new_left > 0 {
            let Some(hunk) = patch.hunks.last_mut() else {
                return Err("a hunk line comes before any hunk".to_owned());
            };
            let (kind, rest) = match line.split_first() {
                Some((b' ', rest)) => (Kind::Context, rest),
                Some((b'+', rest)) => (Kind::Add, rest),
                Some((b'-', rest)) => (Kind::Delete, rest),
                // Git's note that the line before ends the file with no newline.
                Some((b'\\', _)) => {
                    if let Some(last) = hunk.lines.last_mut() {
                        last.no_newline = true;
                    }
                    continue;
                }
                // An empty line inside a hunk is an empty context line.
                None => (Kind::Context, line),
                Some(_) => return Err("a hunk ends before its counts".to_owned()),
            };
            let (at_old, at_new) = match kind {
                Kind::Context => (Some(old), Some(new)),
                Kind::Add => (None, Some(new)),
                Kind::Delete => (Some(old), None),
            };
            match kind {
                Kind::Context if old_left == 0 || new_left == 0 => {
                    return Err("a hunk has more lines than its counts".to_owned());
                }
                Kind::Add if new_left == 0 => {
                    return Err("a hunk adds more lines than its counts".to_owned());
                }
                Kind::Delete if old_left == 0 => {
                    return Err("a hunk deletes more lines than its counts".to_owned());
                }
                _ => {}
            }
            if at_old.is_some() {
                old += 1;
                old_left -= 1;
            }
            if at_new.is_some() {
                new += 1;
                new_left -= 1;
            }
            let (text, clipped) = clip(rest);
            hunk.lines.push(Line {
                kind,
                old: at_old,
                new: at_new,
                text,
                clipped,
                no_newline: false,
            });
            continue;
        }
        if line.starts_with(b"diff --git ") {
            files += 1;
            if files > 1 {
                break;
            }
        } else if line.starts_with(b"Binary files ") || line == b"GIT binary patch" {
            patch.binary = true;
        } else if line.starts_with(b"\\ ") {
            if let Some(last) = patch
                .hunks
                .last_mut()
                .and_then(|hunk| hunk.lines.last_mut())
            {
                last.no_newline = true;
            }
        } else if let Some(rest) = line.strip_prefix(b"@@ -") {
            let hunk = header(rest)?;
            (old, new) = (hunk.old_start, hunk.new_start);
            (old_left, new_left) = (hunk.old_lines, hunk.new_lines);
            patch.hunks.push(hunk);
        }
    }
    if old_left > 0 || new_left > 0 {
        return Err("the patch ends inside a hunk".to_owned());
    }
    Ok(patch)
}

/// A hunk header after its `@@ -`: `A[,B] +C[,D] @@ TEXT`.
fn header(rest: &[u8]) -> Result<Hunk, String> {
    let rest = String::from_utf8_lossy(rest);
    let bad = || format!("a hunk header git printed does not parse: {rest:?}");
    let (ranges, text) = rest.split_once(" @@").ok_or_else(bad)?;
    let (old, new) = ranges.split_once(" +").ok_or_else(bad)?;
    let range = |range: &str| -> Option<(u64, u64)> {
        match range.split_once(',') {
            Some((start, lines)) => Some((start.parse().ok()?, lines.parse().ok()?)),
            None => Some((range.parse().ok()?, 1)),
        }
    };
    let ((old_start, old_lines), (new_start, new_lines)) =
        range(old).zip(range(new)).ok_or_else(bad)?;
    // A side of no lines names the line before the hunk, which may be 0.
    let start = |start: u64, lines: u64| if lines == 0 { start + 1 } else { start };
    Ok(Hunk {
        old_start: start(old_start, old_lines),
        old_lines,
        new_start: start(new_start, new_lines),
        new_lines,
        header: text.trim_start().to_owned(),
        lines: Vec::new(),
    })
}

/// `bytes` as text, cut at `LINE_BYTES` on a character's boundary, and whether it was cut.
fn clip(bytes: &[u8]) -> (String, bool) {
    let text = String::from_utf8_lossy(bytes);
    if text.len() <= LINE_BYTES {
        return (text.into_owned(), false);
    }
    let end = text.floor_char_boundary(LINE_BYTES);
    (text[..end].to_owned(), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const RAW: &[u8] = b":100644 100644 96cc558 367befa M\0a.txt\0:000000 100644 0000000 8ba3a16 A\0added.txt\0:100644 100644 d5d0b8b 4a27031 M\0bin.dat\0:100644 100644 e8823e1 e8823e1 R100\0old.txt\0new.txt\0\
2\t0\ta.txt\0\
1\t0\tadded.txt\0\
-\t-\tbin.dat\0\
0\t0\t\0old.txt\0new.txt\0";

    const PATCH: &[u8] = b"diff --git a/a.txt b/a.txt\nindex 1..2 100644\n--- a/a.txt\n+++ b/a.txt\n@@ -2,3 +2,4 @@ fn top() {\n two\n-three\n+3\n+3b\n four\n@@ -10 +11,0 @@\n-ten\n\\ No newline at end of file\n";

    #[test]
    fn the_raw_and_count_lines_make_one_file_each() {
        let files = files(RAW).unwrap();
        let shown: Vec<_> = files
            .iter()
            .map(|file| {
                (
                    file.path.as_str(),
                    file.old_path.as_deref(),
                    file.status,
                    file.counts,
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("a.txt", None, "modified", Some((2, 0))),
                ("added.txt", None, "added", Some((1, 0))),
                ("bin.dat", None, "modified", None),
                ("new.txt", Some("old.txt"), "renamed", Some((0, 0))),
            ]
        );
        assert_eq!(files[0].new_blob, "367befa");
    }

    #[test]
    fn a_patch_gives_each_line_its_old_and_new_number() {
        let patch = patch(PATCH).unwrap();
        assert!(!patch.binary);
        let first: Vec<_> = patch.hunks[0]
            .lines
            .iter()
            .map(|line| (line.kind, line.old, line.new, line.text.as_str()))
            .collect();
        assert_eq!(
            first,
            [
                (Kind::Context, Some(2), Some(2), "two"),
                (Kind::Delete, Some(3), None, "three"),
                (Kind::Add, None, Some(3), "3"),
                (Kind::Add, None, Some(4), "3b"),
                (Kind::Context, Some(4), Some(5), "four"),
            ]
        );
        assert_eq!(patch.hunks[0].header, "fn top() {");
        let last = &patch.hunks[1];
        assert_eq!(
            (last.old_start, last.new_start, last.new_lines),
            (10, 12, 0)
        );
        assert!(last.lines[0].no_newline, "{last:?}");
    }

    #[test]
    fn a_binary_patch_has_no_hunks_and_a_long_line_is_cut() {
        let binary =
            patch(b"diff --git a/x b/x\nindex 1..2 100644\nBinary files a/x and b/x differ\n")
                .unwrap();
        assert!(binary.binary && binary.hunks.is_empty());
        let long = format!("@@ -1 +1 @@\n-{}\n+short\n", "é".repeat(LINE_BYTES));
        let cut = patch(long.as_bytes()).unwrap();
        let line = &cut.hunks[0].lines[0];
        assert!(
            line.clipped && line.text.len() <= LINE_BYTES,
            "{}",
            line.text.len()
        );
    }

    #[test]
    fn a_hunk_longer_than_its_counts_is_refused() {
        assert!(
            patch(b"@@ -1 +1 @@\n-a\n+b\n+c\n").is_ok_and(|patch| patch.hunks[0].lines.len() == 2)
        );
        assert!(patch(b"@@ -1,2 +1,2 @@\n-a\n").is_err());
        assert!(files(b":100644 100644 a b M\0x\0").is_err());
    }

    proptest! {
        #[test]
        fn the_readers_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _ = files(&bytes);
            let _ = patch(&bytes);
        }

        #[test]
        fn a_mutated_patch_or_listing_is_read_or_refused(at in 0usize..400, byte in any::<u8>(), cut in 0usize..400) {
            for sample in [PATCH, RAW] {
                let mut bytes = sample.to_vec();
                let at = at % bytes.len();
                bytes[at] = byte;
                bytes.truncate(cut.max(1).min(bytes.len()));
                let _ = files(&bytes);
                let _ = patch(&bytes);
            }
        }
    }
}
