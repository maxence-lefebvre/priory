//! The lines each merged pull request added and deleted on its repository's default branch, which
//! the sweep counts in Priory's clone and `priory costs` reads per day.

use priory_runtime::runtime::git;
use rusqlite::{Connection, params};
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// The most merges one sweep counts, newest first, so a first sweep after the upgrade stays short.
const CHUNK: i64 = 200;

/// How long one sweep counts for. It stores what it counted, and the next sweep goes on from there.
pub(crate) const BUDGET: Duration = Duration::from_secs(120);

/// A merged pull request of `MERGED` the sweep has not counted, with the commit its merge made.
pub(crate) struct Merge {
    pull_request: String,
    repo: String,
    commit: String,
    base: Option<String>,
}

/// What a count found: `None` lines when the clone lacks the merge commit, or the event names a
/// repository or a commit Priory refuses.
pub(crate) struct Counted {
    pull_request: String,
    lines: Option<Lines>,
}

#[derive(Debug, Default, PartialEq)]
struct Lines {
    added: i64,
    deleted: i64,
    /// The files left out because `.gitattributes` marks them `linguist-generated`.
    generated: i64,
}

/// The merges to count: never counted, or whose commit was missing over a day ago.
fn pending(db: &Connection) -> rusqlite::Result<Vec<Merge>> {
    let mut statement = db.prepare(&format!(
        "{MERGED} SELECT merged.subject, json_extract(closed.data, '$.repo'),
           json_extract(closed.data, '$.merge_commit'), json_extract(closed.data, '$.base_branch')
         FROM merged JOIN inbox AS closed ON closed.type = 'github.pull_request.closed'
           AND 'github:' || json_extract(closed.data, '$.repo') || '#'
             || json_extract(closed.data, '$.pull_request') = 'github:' || merged.subject
           AND json_extract(closed.data, '$.merge_commit') IS NOT NULL
         WHERE NOT EXISTS (SELECT 1 FROM merge_lines WHERE pull_request = merged.subject
           AND (added IS NOT NULL OR julianday(tried) > julianday('now', '-1 day')))
         GROUP BY merged.subject ORDER BY max(merged.time) DESC LIMIT {CHUNK}"
    ))?;
    let merges = statement.query_map([], |row| {
        Ok(Merge {
            pull_request: row.get(0)?,
            repo: row.get(1)?,
            commit: row.get(2)?,
            base: row.get(3)?,
        })
    })?;
    merges.collect()
}

/// Counts the merges `pending` reads from the state file `state`, each in the clone of its
/// repository under `home`, for at most `budget` after the first. Off the tick: it reads the inbox
/// and runs git. A merge into another branch than the default one, such as a stack's upper pull
/// request into its parent's branch, counts no lines: they reach the default branch with the
/// parent's merge.
pub(crate) fn count(home: &Path, state: &Path, budget: Duration) -> Vec<Counted> {
    let read = Connection::open_with_flags(state, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|db| pending(&db));
    let merges = match read {
        Ok(merges) => merges,
        Err(error) => {
            eprintln!("priory daemon: reading the merges to count: {error}");
            return Vec::new();
        }
    };
    let until = Instant::now() + budget;
    let mut counted = Vec::new();
    for merge in merges {
        if !counted.is_empty() && Instant::now() >= until {
            break;
        }
        let lines = match () {
            _ if priory_runtime::runtime::check_repo(&merge.repo).is_err() => None,
            // git reads a value that starts with `-` as an option.
            _ if !is_commit(&merge.commit) => None,
            _ => {
                let clone = home.join("repos").join(&merge.repo);
                match trunk(&clone) {
                    Some(trunk) if merge.base.as_ref().is_some_and(|base| *base != trunk) => {
                        Some(Lines::default())
                    }
                    _ => lines(&clone, &merge.commit),
                }
            }
        };
        counted.push(Counted {
            pull_request: merge.pull_request,
            lines,
        });
    }
    counted
}

/// Whether `commit` is a commit id: 7 to 64 hex digits.
fn is_commit(commit: &str) -> bool {
    (7..=64).contains(&commit.len()) && commit.chars().all(|c| c.is_ascii_hexdigit())
}

/// Stores what `count` found in one write, whether or not the caller holds a transaction.
pub(crate) fn store(db: &Connection, counted: &[Counted]) -> rusqlite::Result<()> {
    if counted.is_empty() {
        return Ok(());
    }
    db.execute_batch("SAVEPOINT merge_lines")?;
    let written = counted.iter().try_for_each(|counted| {
        let lines = counted.lines.as_ref();
        db.execute(
            "INSERT OR REPLACE INTO merge_lines (pull_request, added, deleted, generated, tried)
             VALUES (?1, ?2, ?3, ?4, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
            params![
                counted.pull_request,
                lines.map(|lines| lines.added),
                lines.map(|lines| lines.deleted),
                lines.map(|lines| lines.generated),
            ],
        )
        .map(drop)
    });
    match written {
        Ok(()) => db.execute_batch("RELEASE merge_lines"),
        Err(error) => {
            db.execute_batch("ROLLBACK TO merge_lines; RELEASE merge_lines")?;
            Err(error)
        }
    }
}

/// The default branch the clone's last fetch read, such as `main`.
fn trunk(clone: &Path) -> Option<String> {
    let output = git(clone)
        .args(["symbolic-ref", "--short", "refs/remotes/origin/HEAD"])
        .output()
        .ok()?;
    let head = String::from_utf8(output.stdout).ok()?;
    output
        .status
        .success()
        .then(|| head.trim().strip_prefix("origin/").map(str::to_owned))
        .flatten()
}

/// The lines `commit` changed against its first parent, without generated files, or `None` when
/// the clone lacks either.
fn lines(clone: &Path, commit: &str) -> Option<Lines> {
    let diff = git(clone)
        .args(["diff", "--numstat", "-z", "--no-renames", "--no-ext-diff"])
        .arg(format!("{commit}^1"))
        .arg(commit)
        .arg("--")
        .output()
        .ok()?;
    if !diff.status.success() {
        return None;
    }
    let files = numstat(&diff.stdout);
    let generated = generated(clone, commit, &files)?;
    let mut lines = Lines::default();
    for (counts, path) in &files {
        if generated.contains(path) {
            lines.generated += 1;
        } else if let Some((added, deleted)) = counts {
            lines.added += added;
            lines.deleted += deleted;
        }
    }
    Some(lines)
}

/// The files of `files` the `.gitattributes` of `commit` marks `linguist-generated`.
fn generated(
    clone: &Path,
    commit: &str,
    files: &[(Option<(i64, i64)>, String)],
) -> Option<HashSet<String>> {
    if files.is_empty() {
        return Some(HashSet::new());
    }
    let mut child = git(clone)
        .args(["check-attr", "-z", "--stdin"])
        .arg(format!("--source={commit}"))
        .arg("linguist-generated")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut paths = Vec::new();
    for (_, path) in files {
        paths.extend_from_slice(path.as_bytes());
        paths.push(0);
    }
    let mut stdin = child.stdin.take()?;
    let written = std::thread::spawn(move || stdin.write_all(&paths));
    let output = child.wait_with_output().ok()?;
    written.join().ok()?.ok()?;
    output.status.success().then(|| marked(&output.stdout))
}

/// The files of `git diff --numstat -z` output, each with its added and deleted lines, or `None`
/// for a binary file.
fn numstat(output: &[u8]) -> Vec<(Option<(i64, i64)>, String)> {
    let mut files = Vec::new();
    for record in output.split(|byte| *byte == 0) {
        let Ok(record) = std::str::from_utf8(record) else {
            continue;
        };
        let mut fields = record.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let counts = added.parse().ok().zip(deleted.parse().ok());
        files.push((counts, path.to_owned()));
    }
    files
}

/// The paths of `git check-attr -z` output whose attribute is set or true.
fn marked(output: &[u8]) -> HashSet<String> {
    let fields: Vec<&[u8]> = output.split(|byte| *byte == 0).collect();
    fields
        .chunks_exact(3)
        .filter(|record| matches!(record[2], b"set" | b"true"))
        .filter_map(|record| String::from_utf8(record[0].to_vec()).ok())
        .collect()
}

/// The merges of pull requests a task of this machine or, as their runners said, of another runner
/// owns or owned the head branch of, each once at its first merged close, as the `merged` table of a
/// `WITH` clause.
pub(crate) const MERGED: &str = "WITH merged AS (
  SELECT subject, min(time) AS time FROM (
    SELECT subject, strftime('%Y-%m-%dT%H:%M:%fZ', time) AS time FROM inbox
    WHERE type = 'github.pull_request.closed' AND json_extract(data, '$.merged') = 1
    AND EXISTS (SELECT 1 FROM owns WHERE owns.resource IN ('github:' || inbox.subject,
      'github:' || json_extract(inbox.data, '$.repo') || '@'
        || json_extract(inbox.data, '$.head_branch')))
    UNION ALL SELECT pull_request, strftime('%Y-%m-%dT%H:%M:%fZ', time) FROM remote_merges)
  GROUP BY subject)";

/// Whether the merged close `close`, an alias of `inbox`, is of a pull request this machine's task
/// or, as its runner said, another runner's task owns or owned the head branch of.
pub(crate) fn owned_close(close: &str) -> String {
    format!(
        "{close}.type = 'github.pull_request.closed' AND json_extract({close}.data, '$.merged') = 1
         AND EXISTS (SELECT 1 FROM owns WHERE owns.resource IN ('github:' || {close}.subject,
           'github:' || json_extract({close}.data, '$.repo') || '@'
             || json_extract({close}.data, '$.head_branch')))"
    )
}

/// Whether the owned merged close `close` is its pull request's first: no owned close of the same
/// subject is earlier, or as early with a lower `seq`, and no other runner posted an earlier merge.
pub(crate) fn first_close(close: &str) -> String {
    format!(
        "NOT EXISTS (SELECT 1 FROM inbox AS earlier WHERE earlier.subject = {close}.subject
           AND (julianday(earlier.time) < julianday({close}.time)
             OR (julianday(earlier.time) = julianday({close}.time) AND earlier.seq < {close}.seq))
           AND {owned})
         AND NOT EXISTS (SELECT 1 FROM remote_merges WHERE pull_request = {close}.subject
           AND julianday(remote_merges.time) < julianday({close}.time))",
        owned = owned_close("earlier"),
    )
}

/// Whether the merge another runner posted, `remote`, an alias of `remote_merges`, is its pull
/// request's first: no owned close of this machine is as early.
pub(crate) fn first_remote_merge(remote: &str) -> String {
    format!(
        "NOT EXISTS (SELECT 1 FROM inbox AS earlier WHERE earlier.subject = {remote}.pull_request
           AND julianday(earlier.time) <= julianday({remote}.time) AND {owned})",
        owned = owned_close("earlier"),
    )
}

/// `MERGED` with only the merges whose first merged close falls between the SQL expressions
/// `from` and `until`, both included, so it reads the inbox through `inbox_by_day` in that range
/// and looks up each candidate's earlier closes by subject.
pub(crate) fn merged_between(from: &str, until: &str) -> String {
    format!(
        "WITH merged AS (
  SELECT subject, strftime('%Y-%m-%dT%H:%M:%fZ', time) AS time FROM inbox
  WHERE julianday(time) >= julianday({from}) AND julianday(time) <= julianday({until})
    AND {owned} AND {first}
  UNION ALL SELECT pull_request, strftime('%Y-%m-%dT%H:%M:%fZ', time) FROM remote_merges
  WHERE julianday(time) >= julianday({from}) AND julianday(time) <= julianday({until})
    AND {remote})",
        owned = owned_close("inbox"),
        first = first_close("inbox"),
        remote = first_remote_merge("remote_merges"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn numstat_reads_text_and_binary_files_and_paths_with_tabs() {
        let output = b"3\t1\tsrc/a.rs\x00-\t-\tlogo.png\x0010\t0\tdocs/a\tb.md\x00";
        assert_eq!(
            numstat(output),
            [
                (Some((3, 1)), "src/a.rs".to_owned()),
                (None, "logo.png".to_owned()),
                (Some((10, 0)), "docs/a\tb.md".to_owned()),
            ]
        );
    }

    #[test]
    fn marked_keeps_only_set_and_true_attributes() {
        let output = b"a.js\x00linguist-generated\x00set\x00b.rs\x00linguist-generated\x00unspecified\x00c.json\x00linguist-generated\x00true\x00d.txt\x00linguist-generated\x00false\x00";
        let mut paths: Vec<_> = marked(output).into_iter().collect();
        paths.sort();
        assert_eq!(paths, ["a.js", "c.json"]);
    }

    fn run(dir: &Path, args: &[&str]) -> String {
        let output = git(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn commit(dir: &Path, files: &[(&str, &str)]) -> String {
        for (path, content) in files {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, content).unwrap();
        }
        run(dir, &["add", "-A"]);
        run(dir, &["commit", "-q", "-m", "c"]);
        run(dir, &["rev-parse", "HEAD"])
    }

    /// The merged close of pull request `pull` of `repo` at minute `minute`, which task 1 owns.
    fn closed(db: &Connection, repo: &str, pull: u64, minute: u32, commit: &str, base: &str) {
        let data = serde_json::json!({
            "repo": repo, "pull_request": pull, "merged": true, "merge_commit": commit,
            "base_branch": base,
        });
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES (?1, 'github.pull_request.closed', ?2, ?3, ?4, '[]', 'stored')",
            params![
                format!("c{pull}"),
                format!("{repo}#{pull}"),
                format!("2026-11-16T09:{minute:02}:00Z"),
                data.to_string()
            ],
        )
        .unwrap();
        db.execute(
            "INSERT INTO owns (task, resource) VALUES (1, ?1)",
            [format!("github:{repo}#{pull}")],
        )
        .unwrap();
    }

    fn rows(db: &Connection) -> Vec<(String, [Option<i64>; 3])> {
        db.prepare("SELECT pull_request, added, deleted, generated FROM merge_lines ORDER BY 1")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get(0)?, [row.get(1)?, row.get(2)?, row.get(3)?]))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn a_sweep_counts_newest_first_in_its_budget_and_marks_a_bad_event_unknown() {
        let home = std::env::temp_dir().join(format!("priory-merge-lines-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let origin = home.join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        run(&origin, &["init", "-q"]);
        commit(
            &origin,
            &[
                (".gitattributes", "dist/** linguist-generated\n"),
                ("a.txt", "one\n"),
            ],
        );
        let merge = commit(
            &origin,
            &[
                ("a.txt", "two\n"),
                ("src.rs", "1\n2\n3\n"),
                ("dist/app.js", "x\ny\n"),
            ],
        );
        run(&home, &["clone", "-q", "origin", "repos/o/r"]);
        let state = home.join("state.db");
        let db = crate::state::open_at(&state).unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'cli:a', 'w', 's', 'done', 'cli', 'a');",
        )
        .unwrap();
        closed(&db, "o/r", 1, 5, &merge, "main");
        // A stack's upper pull request merged into its parent's branch, and a commit the clone lacks.
        closed(&db, "o/r", 2, 4, &merge, "priory/1-api");
        closed(&db, "o/r", 3, 3, &"f".repeat(40), "main");
        // An event git would read as an option, and a repository outside Priory's home.
        closed(&db, "o/r", 4, 2, "--output=/tmp/x", "main");
        closed(&db, "o/..", 5, 1, &merge, "main");

        // With no time left, a sweep still counts one merge, the newest, and the next goes on.
        store(&db, &count(&home, &state, Duration::ZERO)).unwrap();
        assert_eq!(
            rows(&db),
            [("o/r#1".to_owned(), [Some(4), Some(1), Some(1)])]
        );
        store(&db, &count(&home, &state, BUDGET)).unwrap();

        assert_eq!(
            rows(&db),
            [
                ("o/..#5".to_owned(), [None; 3]),
                ("o/r#1".to_owned(), [Some(4), Some(1), Some(1)]),
                ("o/r#2".to_owned(), [Some(0); 3]),
                ("o/r#3".to_owned(), [None; 3]),
                ("o/r#4".to_owned(), [None; 3]),
            ]
        );
        // The unknown ones wait a day before the next try.
        assert!(count(&home, &state, BUDGET).is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_bounded_merged_counts_what_merged_counts_in_each_window() {
        let db = crate::state::memory();
        db.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        closed(&db, "o/r", 1, 5, "a", "main");
        // Merged again later, merged twice in one second, posted by another runner too or only.
        closed(&db, "o/r", 2, 1, "b", "main");
        db.execute(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             SELECT id || 'again', type, subject, ?1, data, links, outcome FROM inbox
             WHERE subject IN ('o/r#2', 'o/r#1')",
            ["2026-11-16T09:40:00Z"],
        )
        .unwrap();
        db.execute_batch(
            "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
               SELECT 'twin', type, subject, time, data, links, outcome FROM inbox WHERE id = 'c1';
             INSERT INTO remote_merges VALUES ('o/r#1', 'laptop', NULL, '2026-11-16T09:05:00Z'),
               ('o/r#7', 'laptop', NULL, '2026-11-16T09:20:00Z'),
               ('o/r#2', 'laptop', NULL, '2026-11-16T08:00:00Z');",
        )
        .unwrap();
        let count = |sql: &str, from: &str, until: &str| -> i64 {
            db.query_row(
                &format!(
                    "{sql} SELECT count(*) FROM merged
                     WHERE julianday(time) >= julianday(?1) AND julianday(time) < julianday(?2)"
                ),
                [from, until],
                |row| row.get(0),
            )
            .unwrap()
        };
        let bounded = merged_between("?1", "?2");
        for (from, until) in [
            ("2026-11-16T00:00:00Z", "2026-11-17T00:00:00Z"),
            ("2026-11-16T08:30:00Z", "2026-11-17T00:00:00Z"),
            ("2026-11-16T09:05:00Z", "2026-11-16T09:20:00Z"),
            ("2026-11-16T09:30:00Z", "2026-11-16T10:00:00Z"),
        ] {
            assert_eq!(
                count(&bounded, from, until),
                count(MERGED, from, until),
                "{from} to {until}"
            );
        }
        assert_eq!(
            count(&bounded, "2026-11-16T00:00:00Z", "2026-11-17T00:00:00Z"),
            3
        );
    }

    proptest! {
        #[test]
        fn the_parsers_never_panic(output in proptest::collection::vec(any::<u8>(), 0..512)) {
            let _ = numstat(&output);
            let _ = marked(&output);
        }
    }
}
