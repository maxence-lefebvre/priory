//! Git's output for a diff, read into files, hunks and lines. Git prints what a branch holds, so
//! every reader here returns or refuses without panicking on any bytes.

/// The most bytes of one line's text a read returns. A longer line is cut and marked.
pub(crate) const LINE_BYTES: usize = 4096;

/// One file a diff changes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct File {
    /// Its path's bytes, as git names it: a path need not be UTF-8.
    pub(crate) path: Vec<u8>,
    /// The path before a rename or a copy.
    pub(crate) old_path: Option<Vec<u8>>,
    pub(crate) status: &'static str,
    /// How alike the two sides of a rename or a copy are, in percent.
    pub(crate) score: Option<u8>,
    pub(crate) old_mode: String,
    pub(crate) new_mode: String,
    /// Lines added and deleted; none for a binary file.
    pub(crate) counts: Option<(u64, u64)>,
    pub(crate) old_blob: String,
    pub(crate) new_blob: String,
}

impl File {
    /// Its path as text, or none when a path of it is not UTF-8: such a file can be listed but not
    /// named by a read, since two such paths can read the same.
    pub(crate) fn name(&self) -> Option<&str> {
        let old = self.old_path.as_deref().map(std::str::from_utf8);
        match old {
            Some(Err(_)) => None,
            _ => std::str::from_utf8(&self.path).ok(),
        }
    }

    /// About the bytes it holds in memory.
    pub(crate) fn weight(&self) -> usize {
        let old = self.old_path.as_ref().map_or(0, Vec::len);
        self.path.len() + old + self.old_blob.len() + self.new_blob.len() + 96
    }

    /// The blob pairs of its sections in a patch: one, or two for a type change, which git prints
    /// as a deletion and an addition.
    pub(crate) fn sections(&self) -> Vec<(String, String)> {
        let (old, new) = (self.old_blob.clone(), self.new_blob.clone());
        let zero = "0".repeat(old.len());
        match self.status {
            "type_changed" => vec![(old, zero.clone()), (zero, new)],
            _ => vec![(old, new)],
        }
    }
}

/// The files of `git diff --raw --numstat -z --no-abbrev`, in git's order.
pub(crate) fn files(output: &[u8]) -> Result<Vec<File>, String> {
    let mut fields = output.split(|byte| *byte == 0);
    let mut raw = Vec::new();
    let mut counts = Vec::new();
    while let Some(field) = fields.next() {
        if field.is_empty() {
            continue;
        }
        if let Some(header) = field.strip_prefix(b":") {
            let header = String::from_utf8_lossy(header);
            let parts: Vec<&str> = header.split(' ').collect();
            let [old_mode, new_mode, old_blob, new_blob, status] = parts[..] else {
                return Err(format!(
                    "a raw line git printed is not five fields: {header:?}"
                ));
            };
            let letter = status.chars().next().unwrap_or('M');
            let mut path = || fields.next().map(<[u8]>::to_vec);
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
                score: status.get(1..).and_then(|score| score.parse().ok()),
                old_mode: old_mode.to_owned(),
                new_mode: new_mode.to_owned(),
                counts: None,
                old_blob: old_blob.to_owned(),
                new_blob: new_blob.to_owned(),
            });
            continue;
        }
        let mut parts = field.splitn(3, |byte| *byte == b'\t');
        let (Some(added), Some(deleted), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err("a count line git printed is not three fields".to_owned());
        };
        // A rename or a copy names its two paths in the next two fields.
        if path.is_empty() {
            fields.next();
            fields.next();
        }
        let number = |bytes: &[u8]| std::str::from_utf8(bytes).ok()?.parse().ok();
        counts.push(number(added).zip(number(deleted)));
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
    /// Its lines on the page; a hunk the page starts in the middle of lacks the first ones.
    pub(crate) lines: Vec<Line>,
}

/// Which lines a read keeps: from line `from`, counted over the file's hunks from 0, at most
/// `lines` lines and `bytes` bytes of their text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Window {
    pub(crate) from: usize,
    pub(crate) lines: usize,
    pub(crate) bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Page {
    pub(crate) binary: bool,
    /// The hunks with a line on the page.
    pub(crate) hunks: Vec<Hunk>,
    /// The line the next read starts at, when the file goes on past the page.
    pub(crate) next: Option<usize>,
}

/// The page `window` of the unified patch `output`, from its sections whose `index` line names
/// one of the blob pairs `wanted`, each read once and in git's order. Lines outside the page are
/// counted and never kept, so a read holds one page whatever the patch's length.
pub(crate) fn page(
    output: &[u8],
    wanted: &[(String, String)],
    window: Window,
) -> Result<Page, String> {
    let mut page = Page::default();
    let mut used = vec![false; wanted.len()];
    let mut taken = false;
    let (mut at, mut kept_lines, mut kept_bytes) = (0usize, 0usize, 0usize);
    // Whether the last line read was kept, so a `\` note after it marks it.
    let mut kept_last = false;
    let (mut old, mut new) = (0u64, 0u64);
    let (mut old_left, mut new_left) = (0u64, 0u64);
    for line in output.split(|byte| *byte == b'\n') {
        if old_left > 0 || new_left > 0 {
            let (kind, rest) = match line.split_first() {
                Some((b' ', rest)) => (Kind::Context, rest),
                Some((b'+', rest)) => (Kind::Add, rest),
                Some((b'-', rest)) => (Kind::Delete, rest),
                // Git's note that the line before ends the file with no newline.
                Some((b'\\', _)) => {
                    if kept_last && let Some(last) = last_line(&mut page) {
                        last.no_newline = true;
                    }
                    continue;
                }
                // An empty line inside a hunk is an empty context line.
                None => (Kind::Context, line),
                Some(_) => return Err("a hunk ends before its counts".to_owned()),
            };
            let (at_old, at_new) = match kind {
                Kind::Context if old_left == 0 || new_left == 0 => {
                    return Err("a hunk has more lines than its counts".to_owned());
                }
                Kind::Add if new_left == 0 => {
                    return Err("a hunk adds more lines than its counts".to_owned());
                }
                Kind::Delete if old_left == 0 => {
                    return Err("a hunk deletes more lines than its counts".to_owned());
                }
                Kind::Context => (Some(old), Some(new)),
                Kind::Add => (None, Some(new)),
                Kind::Delete => (Some(old), None),
            };
            if at_old.is_some() {
                old += 1;
                old_left -= 1;
            }
            if at_new.is_some() {
                new += 1;
                new_left -= 1;
            }
            kept_last = false;
            if !taken {
                continue;
            }
            at += 1;
            if at <= window.from {
                continue;
            }
            let size = rest.len().min(LINE_BYTES);
            if kept_lines >= window.lines || kept_lines > 0 && kept_bytes + size > window.bytes {
                page.next = Some(at - 1);
                break;
            }
            let (text, clipped) = clip(rest);
            kept_bytes += text.len();
            kept_lines += 1;
            if let Some(hunk) = page.hunks.last_mut() {
                hunk.lines.push(Line {
                    kind,
                    old: at_old,
                    new: at_new,
                    text,
                    clipped,
                    no_newline: false,
                });
            }
            kept_last = true;
            continue;
        }
        // The note after a hunk's last line comes once its counts are spent.
        if line.starts_with(b"\\") {
            if kept_last && let Some(last) = last_line(&mut page) {
                last.no_newline = true;
            }
            continue;
        }
        kept_last = false;
        if line.starts_with(b"diff --git ") {
            taken = false;
        } else if let Some(ids) = line.strip_prefix(b"index ") {
            let ids = String::from_utf8_lossy(ids);
            let ids = ids.split(' ').next().unwrap_or_default();
            if let Some((from, to)) = ids.split_once("..") {
                let found = wanted
                    .iter()
                    .enumerate()
                    .find(|(index, (old, new))| !used[*index] && old == from && new == to);
                if let Some((index, _)) = found {
                    used[index] = true;
                    taken = true;
                }
            }
        } else if line.starts_with(b"Binary files ") || line == b"GIT binary patch" {
            page.binary |= taken;
        } else if let Some(rest) = line.strip_prefix(b"@@ -") {
            let hunk = header(rest)?;
            (old, new) = (hunk.old_start, hunk.new_start);
            (old_left, new_left) = (hunk.old_lines, hunk.new_lines);
            if taken {
                // A hunk with no line on the page is not kept.
                if page.hunks.last().is_some_and(|last| last.lines.is_empty()) {
                    page.hunks.pop();
                }
                page.hunks.push(hunk);
            }
        }
    }
    if page.next.is_none() && (old_left > 0 || new_left > 0) {
        return Err("the patch ends inside a hunk".to_owned());
    }
    page.hunks.retain(|hunk| !hunk.lines.is_empty());
    Ok(page)
}

fn last_line(page: &mut Page) -> Option<&mut Line> {
    page.hunks.last_mut()?.lines.last_mut()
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
    let cut = bytes.len() > LINE_BYTES;
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(LINE_BYTES + 4)]);
    if text.len() <= LINE_BYTES && !cut {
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

    const ALL: Window = Window {
        from: 0,
        lines: usize::MAX,
        bytes: usize::MAX,
    };

    fn one(old: &str, new: &str) -> Vec<(String, String)> {
        vec![(old.to_owned(), new.to_owned())]
    }

    #[test]
    fn the_raw_and_count_lines_make_one_file_each() {
        let files = files(RAW).unwrap();
        let shown: Vec<_> = files
            .iter()
            .map(|file| {
                (
                    file.name(),
                    file.old_path.as_deref(),
                    file.status,
                    file.counts,
                    file.score,
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (Some("a.txt"), None, "modified", Some((2, 0)), None),
                (Some("added.txt"), None, "added", Some((1, 0)), None),
                (Some("bin.dat"), None, "modified", None, None),
                (
                    Some("new.txt"),
                    Some(&b"old.txt"[..]),
                    "renamed",
                    Some((0, 0)),
                    Some(100)
                ),
            ]
        );
        assert_eq!(
            (files[0].new_blob.as_str(), files[1].old_mode.as_str()),
            ("367befa", "000000")
        );
    }

    #[test]
    fn a_path_that_is_not_utf8_is_kept_as_bytes_and_has_no_name() {
        let files = files(b":000000 100644 0000000 8ba3a16 A\0caf\xe9\x001\t0\tcaf\xe9\0").unwrap();
        assert_eq!(
            (files[0].path.as_slice(), files[0].name()),
            (&b"caf\xe9"[..], None)
        );
    }

    #[test]
    fn a_patch_gives_each_line_its_old_and_new_number() {
        let page = page(PATCH, &one("1", "2"), ALL).unwrap();
        assert!(!page.binary);
        let first: Vec<_> = page.hunks[0]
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
        assert_eq!(page.hunks[0].header, "fn top() {");
        let last = &page.hunks[1];
        assert_eq!(
            (last.old_start, last.new_start, last.new_lines),
            (10, 12, 0)
        );
        assert!(last.lines[0].no_newline, "{last:?}");
    }

    #[test]
    fn only_the_sections_of_the_wanted_blobs_are_read_and_a_type_change_joins_both() {
        let two = b"diff --git a/lib/other b/lib/other\nnew file mode 100644\nindex 000..aaa\n--- /dev/null\n+++ b/lib/other\n@@ -0,0 +1 @@\n+other\ndiff --git a/lib b/src/lib\nsimilarity index 90%\nrename from lib\nrename to src/lib\nindex bbb..ccc 100644\n--- a/lib\n+++ b/src/lib\n@@ -1 +1 @@\n-old\n+new\n";
        let page_of = |wanted: Vec<(String, String)>| page(two, &wanted, ALL).unwrap();
        let texts = |page: Page| -> Vec<String> {
            page.hunks
                .into_iter()
                .flat_map(|hunk| hunk.lines)
                .map(|line| line.text)
                .collect()
        };
        assert_eq!(texts(page_of(one("bbb", "ccc"))), ["old", "new"]);
        let changed = b"diff --git a/f b/f\ndeleted file mode 100644\nindex aaa..000\n--- a/f\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\ndiff --git a/f b/f\nnew file mode 120000\nindex 000..bbb\n--- /dev/null\n+++ b/f\n@@ -0,0 +1 @@\n+c\n\\ No newline at end of file\n";
        let file = File {
            path: b"f".to_vec(),
            old_path: None,
            status: "type_changed",
            score: None,
            old_mode: "100644".to_owned(),
            new_mode: "120000".to_owned(),
            counts: Some((1, 1)),
            old_blob: "aaa".to_owned(),
            new_blob: "bbb".to_owned(),
        };
        let joined = page(changed, &file.sections(), ALL).unwrap();
        assert_eq!(texts(joined.clone()), ["x", "c"]);
        assert!(joined.hunks[1].lines[0].no_newline);
    }

    #[test]
    fn a_page_keeps_its_window_and_names_where_the_next_starts() {
        let mut long = b"diff --git a/x b/x\nindex 1..2 100644\n@@ -0,0 +1,10 @@\n".to_vec();
        for line in 0..10 {
            long.extend_from_slice(format!("+{line}\n").as_bytes());
        }
        let window = Window {
            from: 3,
            lines: 4,
            bytes: usize::MAX,
        };
        let read = page(&long, &one("1", "2"), window).unwrap();
        let shown: Vec<_> = read.hunks[0]
            .lines
            .iter()
            .map(|line| (line.new, line.text.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                (Some(4), "3"),
                (Some(5), "4"),
                (Some(6), "5"),
                (Some(7), "6")
            ]
        );
        assert_eq!(read.next, Some(7));
        let rest = page(&long, &one("1", "2"), Window { from: 7, ..window }).unwrap();
        assert_eq!((rest.hunks[0].lines.len(), rest.next), (3, None));
    }

    #[test]
    fn a_binary_patch_has_no_hunks_and_a_long_line_is_cut() {
        let binary = page(
            b"diff --git a/x b/x\nindex 1..2 100644\nBinary files a/x and b/x differ\n",
            &one("1", "2"),
            ALL,
        )
        .unwrap();
        assert!(binary.binary && binary.hunks.is_empty());
        let long = format!(
            "index 1..2\n@@ -1 +1 @@\n-{}\n+short\n",
            "é".repeat(LINE_BYTES)
        );
        let cut = page(long.as_bytes(), &one("1", "2"), ALL).unwrap();
        let line = &cut.hunks[0].lines[0];
        assert!(
            line.clipped && line.text.len() <= LINE_BYTES,
            "{}",
            line.text.len()
        );
    }

    #[test]
    fn a_hunk_longer_than_its_counts_is_refused() {
        let wanted = one("1", "2");
        let read = page(b"index 1..2\n@@ -1 +1 @@\n-a\n+b\n+c\n", &wanted, ALL);
        assert!(read.is_ok_and(|page| page.hunks[0].lines.len() == 2));
        assert!(page(b"index 1..2\n@@ -1,2 +1,2 @@\n-a\n", &wanted, ALL).is_err());
        assert!(files(b":100644 100644 a b M\0x\0").is_err());
    }

    proptest! {
        #[test]
        fn the_readers_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _ = files(&bytes);
            let _ = page(&bytes, &one("1", "2"), ALL);
        }

        #[test]
        fn a_mutated_patch_or_listing_is_read_or_refused(at in 0usize..400, byte in any::<u8>(), cut in 0usize..400, from in 0usize..8, lines in 1usize..8) {
            for sample in [PATCH, RAW] {
                let mut bytes = sample.to_vec();
                let at = at % bytes.len();
                bytes[at] = byte;
                bytes.truncate(cut.max(1).min(bytes.len()));
                let _ = files(&bytes);
                let _ = page(&bytes, &one("1", "2"), Window { from, lines, bytes: 64 });
            }
        }
    }
}
