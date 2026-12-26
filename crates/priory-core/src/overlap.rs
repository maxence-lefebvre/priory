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
             AND json_array_length(files) > 0
             AND NOT EXISTS (SELECT 1 FROM pull_requests WHERE state = 'open'
               AND (task = tasks.id OR tasks.key IN (resource, 'cli:' || resource)))
             ORDER BY id",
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
        if crate::tools::all_merged(db, task)? {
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
        } else if let Some(resource) = own_open(db, task)? {
            format!("task {task} has its own open pull request {resource}")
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

/// The open pull request recorded for `task`, or that its key names, with or without `cli:`.
fn own_open(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT resource FROM pull_requests JOIN tasks ON tasks.id = ?1
         WHERE pull_requests.state = 'open'
         AND (pull_requests.task = tasks.id OR tasks.key IN (resource, 'cli:' || resource))
         ORDER BY pull_requests.created, resource LIMIT 1",
        [task],
        |row| row.get(0),
    )
    .optional()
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
}
