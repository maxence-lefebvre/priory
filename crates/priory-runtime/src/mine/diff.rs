//! A `git diff -U0` of Rust files, read into hunks, and the hunks applied to the old text.

/// One file's changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// True when the commit adds the file.
    pub added: bool,
    /// True when the commit deletes the file.
    pub deleted: bool,
    pub hunks: Vec<Hunk>,
}

/// One hunk of a diff without context: line numbers count from 1, and a length of 0 means the
/// lines sit after line `start` of that side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: usize,
    pub old_len: usize,
    pub new_start: usize,
    pub new_len: usize,
    pub added: Vec<String>,
}

impl Hunk {
    /// The new side's lines, as numbers from 1.
    pub fn new_lines(&self) -> std::ops::Range<usize> {
        self.new_start..self.new_start + self.new_len
    }
}

fn range(text: &str) -> Option<(usize, usize)> {
    match text.split_once(',') {
        Some((start, len)) => Some((start.parse().ok()?, len.parse().ok()?)),
        None => Some((text.parse().ok()?, 1)),
    }
}

/// Reads `git diff -U0 --no-renames` output. A binary file has no hunks.
pub fn parse(diff: &str) -> Vec<File> {
    let mut files: Vec<File> = Vec::new();
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            files.push(File {
                path: String::new(),
                added: false,
                deleted: false,
                hunks: Vec::new(),
            });
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        // Git ends a name that holds a space with a tab.
        if let Some(path) = line
            .strip_prefix("--- ")
            .map(|path| path.trim_end_matches('\t'))
        {
            file.added = path == "/dev/null";
            if let Some(path) = path.strip_prefix("a/") {
                file.path = path.to_owned();
            }
        } else if let Some(path) = line
            .strip_prefix("+++ ")
            .map(|path| path.trim_end_matches('\t'))
        {
            file.deleted = path == "/dev/null";
            if let Some(path) = path.strip_prefix("b/") {
                file.path = path.to_owned();
            }
        } else if let Some(head) = line.strip_prefix("@@ -") {
            let mut parts = head.split(' ');
            let old = parts.next().and_then(range);
            let new = parts
                .next()
                .and_then(|new| new.strip_prefix('+'))
                .and_then(range);
            if let (Some((old_start, old_len)), Some((new_start, new_len))) = (old, new) {
                file.hunks.push(Hunk {
                    old_start,
                    old_len,
                    new_start,
                    new_len,
                    added: Vec::new(),
                });
            }
        } else if let (Some(added), Some(hunk)) = (line.strip_prefix('+'), file.hunks.last_mut()) {
            hunk.added.push(added.to_owned());
        }
    }
    files.retain(|file| !file.path.is_empty());
    files
}

/// `old` with only `hunks` applied, each placed by its old line numbers.
pub fn splice(old: &str, hunks: &[&Hunk]) -> String {
    let lines: Vec<&str> = old.lines().collect();
    let mut hunks = hunks.to_vec();
    hunks.sort_by_key(|hunk| hunk.old_start);
    let mut out: Vec<&str> = Vec::new();
    let mut cursor = 0;
    for hunk in hunks {
        let begin = match hunk.old_len {
            0 => hunk.old_start,
            _ => hunk.old_start - 1,
        }
        .min(lines.len());
        out.extend(&lines[cursor.min(begin)..begin]);
        out.extend(hunk.added.iter().map(String::as_str));
        cursor = (begin + hunk.old_len).min(lines.len());
    }
    out.extend(&lines[cursor..]);
    let mut text = out.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "diff --git a/src/lib.rs b/src/lib.rs
index 1..2 100644
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -2 +2 @@
-    1
+    2
@@ -5,0 +6,3 @@
+#[test]
+fn two() {
+}
diff --git a/tests/new.rs b/tests/new.rs
new file mode 100644
--- /dev/null
+++ b/tests/new.rs
@@ -0,0 +1 @@
+#[test] fn new() {}
";

    #[test]
    fn a_diff_reads_into_files_and_hunks() {
        let files = parse(DIFF);

        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, "src/lib.rs");
        assert_eq!(files[0].hunks[1].new_lines(), 6..9);
        assert_eq!(files[0].hunks[1].added[0], "#[test]");
        assert!(files[1].added && !files[1].deleted);
        assert_eq!(files[1].path, "tests/new.rs");
    }

    #[test]
    fn splice_applies_only_the_hunks_it_is_given() {
        let old = "fn one() {\n    1\n}\n\n#[cfg(test)]\n";
        let files = parse(DIFF);
        let hunks = &files[0].hunks;

        assert_eq!(
            splice(old, &[&hunks[1]]),
            "fn one() {\n    1\n}\n\n#[cfg(test)]\n#[test]\nfn two() {\n}\n"
        );
        assert_eq!(
            splice(old, &[&hunks[0], &hunks[1]]),
            "fn one() {\n    2\n}\n\n#[cfg(test)]\n#[test]\nfn two() {\n}\n"
        );
        assert_eq!(splice("", &[&files[1].hunks[0]]), "#[test] fn new() {}\n");
    }
}
