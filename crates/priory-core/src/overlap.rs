use crate::hold;
use priory_factory::factory::{After, Factory, Hold};
use priory_runtime::runtime;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;

/// Records the files each task's branch changed at the end of its latest run, then holds each
/// queued or ready task that changes files an earlier, unfinished task changes, until that task's
/// pull request merges or, with none, the task ends. A task that already has work on an open pull
/// request, or whose workflow sets `overlap = false`, is never held. A person's release of the hold stays final for that earlier task. Tasks in
/// other repositories never overlap, a task never waits on one that waits on it, and a stacked batch
/// entry never waits on a task it is stacked on. A file that matches `[queue] overlap_ignore` never
/// counts. A task whose pull requests all merged is never held and holds no other, and an overlap
/// hold that now names one is released, even with the check off.
pub(crate) fn tick(db: &mut Connection, factory: &Factory, home: &Path) -> rusqlite::Result<()> {
    release_stale(db, home)?;
    if !factory.overlap() {
        return Ok(());
    }
    record(db, home)?;
    forget_closed(db)?;
    let mut fresh = BTreeSet::new();
    for (task, _, _) in overlaps(db, factory)? {
        // Unknown is not a no: a wrong hold is never judged again, so git is asked on the next tick.
        if works_on_open(db, home, task)? == Some(false) {
            fresh.insert(task);
        }
    }
    if fresh.is_empty() {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Read again: the state may have moved while git ran.
    for (task, other, held) in overlaps(&tx, factory)? {
        if fresh.contains(&task) {
            place(&tx, task, other, &held, factory)?;
        }
    }
    tx.commit()
}

/// Holds `task` with `held`, and marks its conditions as the overlap check's, waiting on `other`.
fn place(
    tx: &rusqlite::Transaction,
    task: i64,
    other: i64,
    held: &Hold,
    factory: &Factory,
) -> rusqlite::Result<()> {
    if hold::hold(tx, task, held, factory)?.is_err() {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO overlap_holds (hold, other) SELECT id, ?2 FROM holds
         WHERE task = ?1 AND released IS NULL",
        params![task, other],
    )?;
    Ok(())
}

/// The hold each queued or ready task with no pull request of its own, in a workflow that keeps
/// the check, would get, by task, with the earlier task it waits on. A hold only targets a lower
/// id, so placing one changes no other.
fn overlaps(db: &Connection, factory: &Factory) -> rusqlite::Result<Vec<(i64, i64, Hold)>> {
    let waiting: Vec<(i64, Vec<String>)> = db
        .prepare(
            "SELECT id, files, workflow FROM tasks WHERE state IN ('queued', 'ready')
             AND json_array_length(files) > 0 ORDER BY id",
        )?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .filter(|row| {
            row.as_ref().map_or(true, |(_, _, workflow)| {
                factory
                    .workflows
                    .get(workflow)
                    .is_none_or(|loaded| loaded.value.overlap)
            })
        })
        .map(|row| row.map(|(id, files, _)| (id, files_of(&files))))
        .collect::<rusqlite::Result<_>>()?;
    let mut holds = Vec::new();
    for (task, files) in waiting {
        if open_pull(db, task)?.is_some() || crate::tools::all_merged(db, task)? {
            continue;
        }
        let earlier: Vec<(i64, Vec<String>)> = db
            .prepare(
                "SELECT id, files FROM tasks WHERE id < ?1 AND json_array_length(files) > 0
                 AND state NOT IN ('failed', 'dropped')
                 -- The same repository: the worktrees' folders match up to their last `/`.
                 AND rtrim(worktree, replace(worktree, '/', '')) = (SELECT
                   rtrim(worktree, replace(worktree, '/', '')) FROM tasks WHERE id = ?1)
                 AND NOT EXISTS (SELECT 1 FROM holds WHERE holds.task = tasks.id
                   AND holds.target = ?1 AND holds.released IS NULL)
                 -- A stacked entry's branch starts with the files of every task it is stacked on.
                 AND id NOT IN (WITH RECURSIVE below (id) AS (
                     SELECT base_task FROM tasks WHERE id = ?1
                     UNION SELECT tasks.base_task FROM tasks JOIN below ON tasks.id = below.id
                   ) SELECT id FROM below WHERE id IS NOT NULL)
                 ORDER BY id",
            )?
            .query_map([task], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?
            .map(|row| row.map(|(id, files)| (id, files_of(&files))))
            .collect::<rusqlite::Result<_>>()?;
        for (other, theirs) in earlier {
            let shared: Vec<&str> = files
                .iter()
                .filter(|file| theirs.contains(file))
                .filter(|file| {
                    !factory
                        .overlap_ignore()
                        .iter()
                        .any(|glob| priory_factory::paths::matches(glob, file))
                })
                .map(String::as_str)
                .collect();
            if shared.is_empty() || crate::tools::all_merged(db, other)? {
                continue;
            }
            let said: bool = db.query_row(
                "SELECT count(*) > 0 FROM holds WHERE task = ?1 AND reason LIKE ?2
                 AND (released IS NULL OR met_as = 'released by a person')",
                params![task, format!("overlaps task {other} on %")],
                |row| row.get(0),
            )?;
            if said {
                continue;
            }
            let Some(wait) = wait_for(db, other)? else {
                continue;
            };
            let held = Hold {
                reason: format!("overlaps task {other} on {}", shared.join(", ")),
                if_closed: wait.merge.as_ref().map(|_| "release".to_owned()),
                after: wait.after.into_iter().collect(),
                merge: wait.merge.into_iter().collect(),
                ..Hold::default()
            };
            holds.push((task, other, held));
            break;
        }
    }
    Ok(holds)
}

/// Meets each open condition the overlap check placed whose held task, or the task it names, has every
/// pull request merged, or whose named task changed no file: none of them can conflict at merge. It
/// also meets one whose held task has work on an open pull request, which the check may have
/// learned of only after it placed the hold.
fn release_stale(db: &mut Connection, home: &Path) -> rusqlite::Result<()> {
    let open: Vec<(i64, i64, i64)> = db
        .prepare(
            "SELECT holds.id, holds.task, overlap_holds.other FROM holds
             JOIN overlap_holds ON overlap_holds.hold = holds.id
             JOIN tasks ON tasks.id = holds.task
             WHERE holds.released IS NULL AND holds.met IS NULL AND tasks.state = 'held'
             ORDER BY holds.id",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut stale = Vec::new();
    for (id, task, other) in open {
        let how = if crate::tools::all_merged(db, other)? {
            format!("task {other} merged")
        } else if crate::tools::all_merged(db, task)? {
            format!("task {task} merged")
        } else if changed_nothing(db, other)? {
            format!("task {other} changed no file")
        } else if let Some(open) = open_pull(db, task)? {
            match open {
                Open::Recorded(resource) => {
                    format!("task {task} has its own open pull request {resource}")
                }
                Open::Named(resource) => {
                    format!("task {task} works on open pull request {resource}")
                }
            }
        } else if works_on_open(db, home, task)? == Some(true) {
            format!("task {task} works on an open pull request")
        } else {
            continue;
        };
        stale.push((id, how));
    }
    if stale.is_empty() {
        return Ok(());
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for (id, how) in stale {
        hold::meet(&tx, id, &how)?;
    }
    tx.commit()
}

/// An open pull request a task works on, and how the check knows it is open.
#[derive(Debug, PartialEq)]
enum Open {
    /// A `pull_requests` row says so.
    Recorded(String),
    /// The task's key names it, and its newest event reads it open.
    Named(String),
}

/// The open pull request recorded for the task `?1`.
const RECORDED: &str = "SELECT resource FROM pull_requests WHERE task = ?1 AND state = 'open'
     ORDER BY created, resource LIMIT 1";
/// Whether the pull request `?1` has an `opened` event. It repeats the expression of the
/// `inbox_by_pull_nocase` index, so the lookup seeks it.
const OPENED: &str = "SELECT 'open' FROM inbox
     WHERE 'github:' || json_extract(data, '$.repo') || '#' || json_extract(data, '$.pull_request')
       = ?1 COLLATE NOCASE
     AND json_extract(data, '$.pull_request') IS NOT NULL
     AND type = 'github.pull_request.opened' LIMIT 1";
/// The pull request `?1`, if a row records it open.
const RECORDED_NAMED: &str =
    "SELECT resource FROM pull_requests WHERE resource = ?1 AND state = 'open' LIMIT 1";

/// The open pull request `task` works on: one recorded for it, else the one its key names, with
/// or without `cli:`. The newest event of the named one gives its state, as `pull_state` reads it
/// or an `opened` event alone; with no event, a `pull_requests` row for it decides.
fn open_pull(db: &Connection, task: i64) -> rusqlite::Result<Option<Open>> {
    let own: Option<String> = db
        .query_row(RECORDED, [task], |row| row.get(0))
        .optional()?;
    if let Some(resource) = own {
        return Ok(Some(Open::Recorded(resource)));
    }
    let key: Option<String> = db
        .query_row("SELECT key FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(resource) = key.as_deref().and_then(named_pull) else {
        return Ok(None);
    };
    let state = match crate::tools::pull_state(db, resource)? {
        Some(state) => Some(state),
        None => db
            .query_row(OPENED, [resource], |row| row.get(0))
            .optional()?,
    };
    match state.as_deref() {
        Some("open") => Ok(Some(Open::Named(resource.to_owned()))),
        Some(_) => Ok(None),
        None => db
            .query_row(RECORDED_NAMED, [resource], |row| row.get(0))
            .optional()
            .map(|found| found.map(Open::Recorded)),
    }
}

/// The pull request resource a task key names, `github:owner/name#N`, with or without `cli:`.
fn named_pull(key: &str) -> Option<&str> {
    let resource = key.strip_prefix("cli:").unwrap_or(key);
    let (repo, number) = resource.strip_prefix("github:")?.rsplit_once('#')?;
    (repo.contains('/') && !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .then_some(resource)
}

/// Whether `task` is gone or its latest recorded run left its branch with no changed file.
fn changed_nothing(db: &Connection, task: i64) -> rusqlite::Result<bool> {
    let files: Option<Option<String>> = db
        .query_row("SELECT files FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(files
        .flatten()
        .is_none_or(|files| files_of(&files).is_empty()))
}

struct Wait {
    after: Option<After>,
    merge: Option<String>,
}

/// What `other` ends or merges to get out of the way: its open pull request, else its end; `None`
/// when it is done with no pull request left open.
fn wait_for(db: &Connection, other: i64) -> rusqlite::Result<Option<Wait>> {
    let open: Option<String> = db
        .query_row(
            "SELECT resource FROM pull_requests WHERE task = ?1 AND state = 'open' ORDER BY created LIMIT 1",
            [other],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(resource) = open {
        return Ok(Some(Wait {
            after: None,
            merge: Some(resource.trim_start_matches("github:").to_owned()),
        }));
    }
    let ended: bool = db.query_row(
        "SELECT state = 'done' FROM tasks WHERE id = ?1",
        [other],
        |row| row.get(0),
    )?;
    Ok((!ended).then_some(Wait {
        after: Some(After::Task(other)),
        merge: None,
    }))
}

/// A task, the run whose end recorded its head, and the pull request that head is in line with.
type InLine = (i64, Option<i64>, String);

/// Only a yes is kept: a no places a hold, and a held task is not asked about.
static IN_LINE: Mutex<BTreeSet<InLine>> = Mutex::new(BTreeSet::new());

fn known() -> std::sync::MutexGuard<'static, BTreeSet<InLine>> {
    IN_LINE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Drops what is known about pull requests no longer open, so a reopened one is judged again.
fn forget_closed(db: &Connection) -> rusqlite::Result<()> {
    if known().is_empty() {
        return Ok(());
    }
    let open: BTreeSet<String> = db
        .prepare("SELECT resource FROM pull_requests WHERE state = 'open'")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    known().retain(|(_, _, resource)| open.contains(resource));
    Ok(())
}

/// Whether `task`'s branch is in line with the branch of an open pull request of its repository,
/// other than one a stacked entry is stacked on: that entry is new work on top. `None` when git
/// cannot say.
fn works_on_open(db: &Connection, home: &Path, task: i64) -> rusqlite::Result<Option<bool>> {
    let (worktree, branch, run): (Option<String>, Option<String>, Option<i64>) = db.query_row(
        "SELECT worktree, branch, files_run FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let (Some(worktree), Some(branch)) = (worktree, branch) else {
        return Ok(Some(false));
    };
    let worktree = Path::new(&worktree);
    let Some(repo) = worktree
        .parent()
        .and_then(|repo| repo.strip_prefix(home.join("worktrees")).ok())
    else {
        return Ok(Some(false));
    };
    let open: Vec<(String, String)> = db
        .prepare(
            "SELECT DISTINCT resource, branch FROM pull_requests WHERE state = 'open'
             AND substr(resource, 1, instr(resource, '#') - 1) = ?2
             AND task NOT IN (WITH RECURSIVE below (id) AS (
                 SELECT base_task FROM tasks WHERE id = ?1
                 UNION SELECT tasks.base_task FROM tasks JOIN below ON tasks.id = below.id
               ) SELECT id FROM below WHERE id IS NOT NULL)",
        )?
        .query_map(params![task, format!("github:{}", repo.display())], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let entry = |resource: &str| (task, run, resource.to_owned());
    if open
        .iter()
        .any(|(resource, _)| known().contains(&entry(resource)))
    {
        return Ok(Some(true));
    }
    if open.is_empty() {
        return Ok(Some(false));
    }
    let Some(in_line) = runtime::in_line(home, worktree, &branch) else {
        return Ok(None);
    };
    let found: Vec<InLine> = open
        .iter()
        .filter(|(_, pushed)| in_line.contains(pushed))
        .map(|(resource, _)| entry(resource))
        .collect();
    let works = !found.is_empty();
    let mut known = known();
    known.retain(|(other, at, _)| *other != task || *at == run);
    known.extend(found);
    Ok(Some(works))
}

fn files_of(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}

/// Stores the changed files of each task whose latest ended run is newer than its stored ones.
fn record(db: &Connection, home: &Path) -> rusqlite::Result<()> {
    let stale: Vec<(i64, String, String, i64)> = db
        .prepare(
            "SELECT tasks.id, tasks.worktree, tasks.branch, max(runs.id) FROM tasks
             JOIN runs ON runs.task = tasks.id AND runs.ended IS NOT NULL
             WHERE tasks.worktree IS NOT NULL AND tasks.branch IS NOT NULL
             GROUP BY tasks.id HAVING max(runs.id) > coalesce(tasks.files_run, 0)",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (task, worktree, branch, run) in stale {
        let Some(files) = runtime::changed_files(home, Path::new(&worktree), &branch) else {
            continue;
        };
        db.execute(
            "UPDATE tasks SET files = ?2, files_run = ?3 WHERE id = ?1",
            params![
                task,
                serde_json::to_string(&files).expect("names serialize"),
                run
            ],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(db: &Connection, id: i64, state: &str, worktree: &str) {
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, worktree, files)
             VALUES (?1, 'k' || ?1, 'implement', 'check', ?2, 't', 's', ?3, '[\"shared.txt\"]')",
            params![id, state, worktree],
        )
        .unwrap();
    }

    fn held(worktrees: [&str; 3]) -> Vec<(i64, String)> {
        let db = crate::state::memory();
        task(&db, 1, "running", worktrees[0]);
        task(&db, 2, "running", worktrees[1]);
        task(&db, 3, "ready", worktrees[2]);
        overlaps(&db, &Factory::default())
            .unwrap()
            .into_iter()
            .map(|(task, _, hold)| (task, hold.reason))
            .collect()
    }

    #[test]
    fn a_task_waits_on_the_earlier_task_of_its_repository_wherever_the_worktrees_live() {
        // `/1` and `/2` also appear in the folders above the worktrees.
        let found = held([
            "/srv/1310/2/worktrees/owner/other/1",
            "/srv/1310/2/worktrees/owner/repo/2",
            "/srv/1310/2/worktrees/owner/repo/3",
        ]);

        assert_eq!(found, [(3, "overlaps task 2 on shared.txt".to_owned())]);
    }

    #[test]
    fn a_runners_task_waits_on_the_earlier_task_of_its_repository() {
        let found = held([
            "/home/worktrees/owner/other/a-1",
            "/home/worktrees/owner/repo/a-2",
            "/home/worktrees/owner/repo/a-3",
        ]);

        assert_eq!(found, [(3, "overlaps task 2 on shared.txt".to_owned())]);
    }

    /// The holds of task 2, which changes `second`, beside a running task 1 that changes `first`,
    /// in a factory that ignores `ignore`.
    fn held_ignoring(ignore: &[&str], first: &[&str], second: &[&str]) -> Vec<(i64, String)> {
        let db = crate::state::memory();
        for (id, state, files) in [(1, "running", first), (2, "ready", second)] {
            db.execute(
                "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, worktree, files)
                 VALUES (?1, 'k' || ?1, 'implement', 'check', ?2, 't', 's', '/w/owner/repo/' || ?1, ?3)",
                params![id, state, serde_json::to_string(files).unwrap()],
            )
            .unwrap();
        }
        let settings = serde_json::json!({"name": "f", "queue": {"overlap_ignore": ignore}});
        let factory = Factory {
            settings: Some(priory_factory::factory::Loaded {
                file: Default::default(),
                value: serde_json::from_value(settings).unwrap(),
                lines: Default::default(),
            }),
            ..Factory::default()
        };
        overlaps(&db, &factory)
            .unwrap()
            .into_iter()
            .map(|(task, _, hold)| (task, hold.reason))
            .collect()
    }

    #[test]
    fn an_overlap_on_ignored_files_only_places_no_hold() {
        let found = held_ignoring(
            &["pnpm-lock.yaml", "**/Cargo.lock"],
            &["pnpm-lock.yaml", "crates/a/Cargo.lock", "src/a.rs"],
            &["pnpm-lock.yaml", "crates/a/Cargo.lock", "src/b.rs"],
        );

        assert_eq!(found, []);
    }

    #[test]
    fn a_mixed_overlap_is_held_on_the_files_that_count() {
        let found = held_ignoring(
            &["**/Cargo.lock"],
            &["Cargo.lock", "src/a.rs", "src/b.rs"],
            &["Cargo.lock", "src/a.rs"],
        );

        assert_eq!(found, [(2, "overlaps task 1 on src/a.rs".to_owned())]);
    }

    #[test]
    fn a_pattern_counts_only_where_it_matches() {
        let found = held_ignoring(
            &["pnpm-lock.yaml"],
            &["web/pnpm-lock.yaml"],
            &["web/pnpm-lock.yaml"],
        );

        assert_eq!(
            found,
            [(2, "overlaps task 1 on web/pnpm-lock.yaml".to_owned())]
        );
    }

    /// Tasks 1 to 3 of one repository, each with its state, all changing `shared.txt`.
    fn chain(states: [&str; 3]) -> Connection {
        let db = crate::state::memory();
        for (id, state) in (1..).zip(states) {
            task(&db, id, state, &format!("/w/owner/repo/{id}"));
        }
        db
    }

    fn merged(db: &Connection, task: i64) {
        db.execute(
            "INSERT INTO pull_requests (task, resource, branch, base, state)
             VALUES (?1, 'github:owner/repo#' || ?1, 'priory/' || ?1, 'main', 'merged')",
            [task],
        )
        .unwrap();
    }

    fn reasons(db: &Connection) -> Vec<(i64, String)> {
        overlaps(db, &Factory::default())
            .unwrap()
            .into_iter()
            .map(|(task, _, hold)| (task, hold.reason))
            .collect()
    }

    #[test]
    fn a_task_whose_pull_requests_all_merged_is_not_held() {
        let db = chain(["running", "queued", "done"]);
        merged(&db, 2);

        assert_eq!(reasons(&db), []);
    }

    #[test]
    fn a_merged_task_holds_no_later_task() {
        let db = chain(["held", "ready", "done"]);
        merged(&db, 1);

        assert_eq!(reasons(&db), []);
    }

    #[test]
    fn a_held_task_that_changed_no_file_holds_no_later_task() {
        let db = chain(["held", "ready", "done"]);
        db.execute("UPDATE tasks SET files = '[]' WHERE id = 1", [])
            .unwrap();

        assert_eq!(reasons(&db), []);
    }

    #[test]
    fn overlap_holds_on_a_merged_task_release_on_the_next_tick() {
        // Task 1 merged long ago and sits held; tasks 2 and 3 were held on it.
        let mut db = chain(["held", "queued", "queued"]);
        merged(&db, 1);
        db.execute("UPDATE tasks SET files = '[]' WHERE id = 3", [])
            .unwrap();
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source, worktree, files)
             VALUES (4, 'k4', 'implement', 'check', 'queued', 't', 's', '/w/owner/repo/4', '[\"shared.txt\"]')",
            [],
        )
        .unwrap();
        for (task, target) in [(2, 1), (3, 1), (4, 3)] {
            held_on(&mut db, task, target, true);
        }

        release_stale(&mut db, Path::new("/home")).unwrap();

        assert_eq!(
            states(&db),
            [
                (1, "held".to_owned()),
                (2, "queued".to_owned()),
                (3, "queued".to_owned()),
                (4, "queued".to_owned())
            ]
        );
        assert_eq!(
            met(&db),
            [
                Some("task 1 merged".to_owned()),
                Some("task 1 merged".to_owned()),
                Some("task 3 changed no file".to_owned())
            ]
        );
    }

    /// Holds `task` until `other` ends, with the overlap check's reason, as the check places it
    /// when `by_check`, else as a person or an agent would.
    fn held_on(db: &mut Connection, task: i64, other: i64, by_check: bool) {
        let tx = db.transaction().unwrap();
        let held = Hold {
            reason: format!("overlaps task {other} on shared.txt"),
            after: vec![After::Task(other)],
            ..Hold::default()
        };
        if by_check {
            place(&tx, task, other, &held, &Factory::default()).unwrap();
        } else {
            hold::hold(&tx, task, &held, &Factory::default())
                .unwrap()
                .unwrap();
        }
        tx.commit().unwrap();
    }

    fn states(db: &Connection) -> Vec<(i64, String)> {
        db.prepare("SELECT id, state FROM tasks ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn met(db: &Connection) -> Vec<Option<String>> {
        db.prepare("SELECT met_as FROM holds ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn an_overlap_hold_releases_once_the_held_task_itself_merged() {
        let mut db = chain(["running", "queued", "done"]);
        held_on(&mut db, 2, 1, true);
        merged(&db, 2);

        release_stale(&mut db, Path::new("/home")).unwrap();

        assert_eq!(states(&db)[1], (2, "queued".to_owned()));
        assert_eq!(met(&db), [Some("task 2 merged".to_owned())]);
    }

    #[test]
    fn a_persons_hold_with_an_overlap_reason_survives_the_release() {
        let mut db = chain(["held", "queued", "done"]);
        merged(&db, 1);
        held_on(&mut db, 2, 1, false);

        release_stale(&mut db, Path::new("/home")).unwrap();

        assert_eq!(states(&db)[1], (2, "held".to_owned()));
        assert_eq!(met(&db), [None]);
    }

    #[test]
    fn a_stack_with_a_pull_request_closed_unmerged_still_holds_and_is_held() {
        let db = chain(["running", "ready", "done"]);
        for (task, resource, branch, base, state) in [
            (1, "#11", "priory/1-a", "main", "merged"),
            (1, "#12", "priory/1", "priory/1-a", "closed"),
            (2, "#21", "priory/2-a", "main", "merged"),
            (2, "#22", "priory/2", "priory/2-a", "closed"),
        ] {
            db.execute(
                "INSERT INTO pull_requests (task, resource, branch, base, state)
                 VALUES (?1, 'github:owner/repo' || ?2, ?3, ?4, ?5)",
                params![task, resource, branch, base, state],
            )
            .unwrap();
        }

        assert_eq!(
            reasons(&db),
            [(2, "overlaps task 1 on shared.txt".to_owned())]
        );
    }

    #[test]
    fn a_task_whose_only_pull_request_merged_by_its_close_event_is_not_held() {
        let db = chain(["running", "queued", "done"]);
        db.execute_batch(
            "UPDATE tasks SET branch = 'priory/2' WHERE id = 2;
             INSERT INTO inbox (id, type, time, data, links, task, outcome)
             VALUES ('m1', 'github.pull_request.closed', '2026-01-01T00:00:00Z',
               '{\"repo\": \"owner/repo\", \"pull_request\": 9, \"head_branch\": \"priory/2\", \"merged\": true}',
               '[]', 2, 'kept');",
        )
        .unwrap();

        assert_eq!(reasons(&db), []);
    }

    /// Tasks 1 and 2 of one repository on `shared.txt`, task 2 keyed by pull request 8, which a
    /// task of another runner opened: no `pull_requests` row names it.
    fn keyed(states: [&str; 2]) -> Connection {
        let db = chain([states[0], states[1], "done"]);
        db.execute(
            "UPDATE tasks SET key = 'github:owner/repo#8' WHERE id = 2",
            [],
        )
        .unwrap();
        db
    }

    /// Adds an event of `kind` on pull request 8 with `data` beside its repository and number.
    fn on_eight(db: &Connection, kind: &str, data: serde_json::Value) {
        let mut data = data;
        data["repo"] = "owner/repo".into();
        data["pull_request"] = 8.into();
        db.execute(
            "INSERT INTO inbox (id, type, time, data, links, outcome)
             VALUES ('e' || (SELECT count(*) FROM inbox), ?1, '2026-01-01T00:00:00Z', ?2, '[]', 'kept')",
            params![kind, data.to_string()],
        )
        .unwrap();
    }

    const OPENED_EVENT: &str = "github.pull_request.opened";
    const CLOSED_EVENT: &str = "github.pull_request.closed";

    #[test]
    fn a_task_keyed_by_a_pull_request_another_runner_opened_is_not_held() {
        let db = keyed(["running", "ready"]);
        on_eight(&db, OPENED_EVENT, serde_json::json!({}));

        assert_eq!(reasons(&db), []);
    }

    #[test]
    fn a_keyed_task_held_before_its_pull_request_opened_is_released_and_held_again_once_it_closed()
    {
        let mut db = keyed(["running", "ready"]);
        held_on(&mut db, 2, 1, true);
        on_eight(&db, OPENED_EVENT, serde_json::json!({}));
        on_eight(
            &db,
            "github.pull_request.comment",
            serde_json::json!({"open": true, "pull_state": "open"}),
        );

        release_stale(&mut db, Path::new("/home")).unwrap();

        assert_eq!(states(&db)[1], (2, "ready".to_owned()));
        assert_eq!(
            met(&db),
            [Some(
                "task 2 works on open pull request github:owner/repo#8".to_owned()
            )]
        );
        on_eight(&db, CLOSED_EVENT, serde_json::json!({"merged": false}));
        assert_eq!(
            reasons(&db),
            [(2, "overlaps task 1 on shared.txt".to_owned())]
        );
    }

    #[test]
    fn a_keyed_task_is_spared_again_once_an_event_reads_its_pull_request_open_after_a_close() {
        let db = keyed(["running", "ready"]);
        on_eight(&db, OPENED_EVENT, serde_json::json!({}));
        on_eight(&db, CLOSED_EVENT, serde_json::json!({"merged": false}));
        assert_eq!(
            reasons(&db),
            [(2, "overlaps task 1 on shared.txt".to_owned())]
        );

        on_eight(
            &db,
            "github.pull_request.comment",
            serde_json::json!({"open": true, "pull_state": "open"}),
        );

        assert_eq!(reasons(&db), []);
    }

    #[test]
    fn a_persons_hold_on_a_keyed_task_survives_its_open_pull_request() {
        let mut db = keyed(["running", "queued"]);
        held_on(&mut db, 2, 1, false);
        on_eight(&db, OPENED_EVENT, serde_json::json!({}));

        release_stale(&mut db, Path::new("/home")).unwrap();

        assert_eq!(states(&db)[1], (2, "held".to_owned()));
        assert_eq!(met(&db), [None]);
    }

    #[test]
    fn with_no_event_the_recorded_pull_request_decides() {
        let db = keyed(["running", "ready"]);
        assert_eq!(
            reasons(&db),
            [(2, "overlaps task 1 on shared.txt".to_owned())]
        );

        db.execute(
            "INSERT INTO pull_requests (task, resource, branch, base, state)
             VALUES (1, 'github:owner/repo#8', 'priory/1', 'main', 'open')",
            [],
        )
        .unwrap();

        assert_eq!(reasons(&db), []);
    }

    #[test]
    fn the_open_pull_request_lookups_seek_their_indexes() {
        let db = crate::state::memory();
        for (sql, index) in [
            (RECORDED, "pull_requests_open"),
            (OPENED, "inbox_by_pull_nocase"),
            (RECORDED_NAMED, "pull_requests_by_resource"),
        ] {
            let plan = crate::state::query_plan(&db, sql);
            assert!(
                plan.contains(&format!("USING INDEX {index}")) && !plan.contains("SCAN"),
                "{plan}"
            );
        }
    }

    #[test]
    fn only_a_github_pull_request_key_names_one() {
        assert_eq!(named_pull("cli:github:o/n#8"), Some("github:o/n#8"));
        assert_eq!(named_pull("github:o/n#8"), Some("github:o/n#8"));
        for key in [
            "cli:task-1",
            "github:o/n#8.2",
            "github:o/n#",
            "linear:ENG-8",
            "github:n#8",
        ] {
            assert_eq!(named_pull(key), None, "{key}");
        }
    }

    /// Run it with `cargo test --release -p priory-core --lib overlap::tests::the_overlap_tick -- --ignored --nocapture`.
    #[test]
    #[ignore = "a benchmark: run it with --release --ignored --nocapture"]
    fn the_overlap_tick_on_1000_tasks_and_50000_inbox_rows() {
        let path = std::env::temp_dir().join(format!("priory-overlap-{}.db", std::process::id()));
        let mut db = crate::state::open_at(&path).unwrap();
        // 550 queued or ready tasks, 50 held, the rest done; tasks 1 to 200 are keyed by a pull
        // request. 2,500 pull requests of 20 events each: opened, comments, and a close for a third.
        db.execute_batch(
            "WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 1000)
             INSERT INTO tasks (id, key, workflow, step, state, trigger, source, worktree, files)
             SELECT n, iif(n <= 200, 'github:owner/repo#' || n, 'cli:t' || n), 'implement', 'check',
               CASE WHEN n % 20 = 0 THEN 'held' WHEN n % 10 < 3 THEN 'ready'
                 WHEN n % 10 < 6 THEN 'queued' ELSE 'done' END,
               't', 's' || n, '/w/worktrees/owner/repo/' || n,
               json_array('f' || (n % 40) || '.rs', 'shared.rs') FROM n;
             WITH RECURSIVE n (n) AS (SELECT 600 UNION ALL SELECT n + 1 FROM n WHERE n < 799)
             INSERT INTO pull_requests (task, resource, branch, base, state)
             SELECT n, 'github:owner/repo#' || n, 'priory/' || n, 'main',
               iif(n % 3 = 0, 'merged', 'open') FROM n;
             WITH RECURSIVE n (n) AS (SELECT 0 UNION ALL SELECT n + 1 FROM n WHERE n < 49999)
             INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             SELECT 'e' || n,
               CASE WHEN n % 20 = 0 THEN 'github.pull_request.opened'
                 WHEN n % 20 = 19 AND (n / 20) % 3 = 0 THEN 'github.pull_request.closed'
                 ELSE 'github.pull_request.comment' END,
               'owner/repo#' || (n / 20 + 1), '2026-12-01T00:00:00Z',
               CASE WHEN n % 20 = 19 AND (n / 20) % 3 = 0 THEN json_object('repo', 'owner/repo',
                   'pull_request', n / 20 + 1, 'merged', json('false'))
                 WHEN n % 20 = 0 THEN json_object('repo', 'owner/repo', 'pull_request', n / 20 + 1)
                 ELSE json_object('repo', 'owner/repo', 'pull_request', n / 20 + 1,
                   'open', json('true'), 'pull_state', 'open') END,
               '[]', 'kept' FROM n;
             INSERT INTO holds (task, reason, kind, target, resume)
             SELECT id, 'overlaps task 1 on shared.rs', 'task', 1, 'ready' FROM tasks
             WHERE state = 'held';
             INSERT INTO overlap_holds (hold, other) SELECT id, 1 FROM holds;
             ANALYZE;",
        )
        .unwrap();
        let home = Path::new("/nonexistent");

        let began = priory_runtime::clock::stopwatch();
        tick(&mut db, &Factory::default(), home).unwrap();
        let first = began.elapsed();
        let began = priory_runtime::clock::stopwatch();
        for _ in 0..10 {
            tick(&mut db, &Factory::default(), home).unwrap();
        }
        let later = began.elapsed() / 10;
        let held: i64 = db
            .query_row(
                "SELECT count(*) FROM tasks WHERE state = 'held'",
                [],
                |row| row.get(0),
            )
            .unwrap();

        // The exemption alone: the subquery it replaced, then one lookup per waiting task.
        let waiting = "SELECT id FROM tasks WHERE state IN ('queued', 'ready')
             AND json_array_length(files) > 0";
        let began = priory_runtime::clock::stopwatch();
        let before: Vec<i64> = db
            .prepare(&format!(
                "{waiting} AND NOT EXISTS (SELECT 1 FROM pull_requests WHERE state = 'open'
                   AND (task = tasks.id OR tasks.key IN (resource, 'cli:' || resource)))"
            ))
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let subquery = began.elapsed();
        let began = priory_runtime::clock::stopwatch();
        let all: Vec<i64> = db
            .prepare(waiting)
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let mut spared = 0;
        for task in &all {
            spared += usize::from(open_pull(&db, *task).unwrap().is_some());
        }
        let lookups = began.elapsed();

        eprintln!("the overlap tick: {first:?} first, {later:?} each later; {held} held");
        eprintln!(
            "the exemption: {subquery:?} by the subquery, sparing {}; {lookups:?} by {} lookups, sparing {spared}",
            all.len() - before.len(),
            all.len()
        );
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }
}
