//! A task owns the pull request it opened on a branch of any name: the result of a step that may
//! push names the pull request's head, and the task's worktree made that commit. Whichever of the
//! result and the pull request's event comes second records the row
//! (docs/daemon/waits.md#red-checks-with-no-wait).

use priory_factory::factory::{Effect, Factory};
use priory_intake::intake::PR_CLOSED;
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;
use std::path::Path;

/// A pull request at its head, as an inbox event names it.
pub(crate) struct Pull<'a> {
    pub(crate) repo: &'a str,
    pub(crate) number: u64,
    pub(crate) branch: &'a str,
    pub(crate) base: &'a str,
    pub(crate) head: &'a str,
}

impl<'a> Pull<'a> {
    /// The open pull request of one repository that `data` names, unless it comes from a fork.
    pub(crate) fn of(data: &'a Value) -> Option<Self> {
        let repo = data["repo"].as_str()?;
        let forked = data["head_repo"].as_str().is_some_and(|head| head != repo);
        (!forked && data["open"] != false).then_some(())?;
        Some(Pull {
            repo,
            number: data["pull_request"].as_u64()?,
            branch: data["head_branch"].as_str()?,
            base: data["base_branch"].as_str().unwrap_or_default(),
            head: data["head_sha"].as_str()?,
        })
    }
}

/// Whether step `step` of `workflow` may push: its effect is irreversible.
pub(crate) fn pushes(factory: &Factory, workflow: &str, step: &str) -> bool {
    pushes_in(&factory.workflows, workflow, step)
}

/// As `pushes`, from the factory's workflows alone.
pub(crate) fn pushes_in(
    workflows: &crate::handover::Workflows,
    workflow: &str,
    step: &str,
) -> bool {
    workflows
        .get(workflow)
        .and_then(|workflow| workflow.value.step(step))
        .is_some_and(|step| step.effect == Effect::Irreversible)
}

/// The newest event, other than a close, of a pull request at the head `?1`; `inbox_by_head`
/// indexes the head.
pub(crate) const AT_HEAD: &str =
    "SELECT data FROM inbox WHERE json_extract(data, '$.head_sha') = ?1
  AND json_extract(data, '$.pull_request') IS NOT NULL AND type != ?2 ORDER BY seq DESC LIMIT 1";

/// The tasks, active first, whose results named the commit `?1`; `results_by_commit` indexes it.
pub(crate) const NAMED: &str = "SELECT DISTINCT tasks.id, tasks.workflow, results.step FROM results
  JOIN tasks ON tasks.id = results.task
  WHERE results.commit_sha = ?1 AND tasks.state NOT IN ('failed', 'dropped')
  ORDER BY tasks.state != 'done' DESC, tasks.id DESC";

/// Records for `task` the open pull request whose head the intake last saw at `commit`, which a
/// result of a pushing step of the task names.
pub(crate) fn at_result(tx: &Transaction, task: i64, commit: &str) -> rusqlite::Result<()> {
    let seen: Option<String> = tx
        .query_row(AT_HEAD, params![commit, PR_CLOSED], |row| row.get(0))
        .optional()?;
    let Some(data) = seen.and_then(|data| serde_json::from_str::<Value>(&data).ok()) else {
        return Ok(());
    };
    let Some(pull) = Pull::of(&data) else {
        return Ok(());
    };
    if newest_head(tx, &pull)?.as_deref() != Some(commit) {
        return Ok(());
    }
    adopt(tx, task, &pull).map(drop)
}

/// Records the pull request of an event at its head for the newest task, active first, whose
/// result of a pushing step named that head, when no task has a row for it yet.
pub(crate) fn at_event(tx: &Transaction, factory: &Factory, pull: &Pull) -> rusqlite::Result<()> {
    if owned(tx, pull)? {
        return Ok(());
    }
    let named = tx
        .prepare(NAMED)?
        .query_map([pull.head], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (task, workflow, step) in named {
        if pushes(factory, &workflow, &step) && adopt(tx, task, pull)? {
            return Ok(());
        }
    }
    Ok(())
}

/// Whether a task already has a row for the pull request: that task keeps it.
fn owned(tx: &Transaction, pull: &Pull) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM pull_requests WHERE resource = ?1)",
        [crate::route::pull_request(pull.repo, pull.number)],
        |row| row.get(0),
    )
}

/// The head of the newest event of the pull request, unless that event closed it.
fn newest_head(tx: &Transaction, pull: &Pull) -> rusqlite::Result<Option<String>> {
    // `inbox_by_pull` indexes this expression.
    tx.query_row(
        "SELECT iif(type = ?2, NULL, json_extract(data, '$.head_sha')) FROM inbox
         WHERE 'github:' || json_extract(data, '$.repo') || '#'
           || coalesce(json_extract(data, '$.pull_request'), json_extract(data, '$.issue')) = ?1
         AND json_extract(data, '$.pull_request') IS NOT NULL
         ORDER BY seq DESC LIMIT 1",
        params![
            crate::route::pull_request(pull.repo, pull.number),
            PR_CLOSED
        ],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}

/// Records `pull` for `task` when no task has a row for it, the task checked out its repository,
/// and the task's worktree holds the head as the tip of the pull request's branch or of its own:
/// a head a person pushed is not the task's.
fn adopt(tx: &Transaction, task: i64, pull: &Pull) -> rusqlite::Result<bool> {
    if owned(tx, pull)? {
        return Ok(false);
    }
    let checkout: Option<(Option<String>, Option<String>)> = tx
        .query_row(
            "SELECT worktree, branch FROM tasks WHERE id = ?1 AND state NOT IN ('failed', 'dropped')
             AND EXISTS (SELECT 1 FROM owns WHERE task = ?1 AND resource = 'github:' || ?2 || '@' || tasks.branch)",
            params![task, pull.repo],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((Some(worktree), own)) = checkout else {
        return Ok(false);
    };
    let worktree = Path::new(&worktree);
    let made = [Some(pull.branch), own.as_deref()]
        .into_iter()
        .flatten()
        .any(|branch| {
            priory_runtime::runtime::head(worktree, branch).as_deref() == Some(pull.head)
        });
    if !made {
        return Ok(false);
    }
    let resource = crate::route::pull_request(pull.repo, pull.number);
    tx.execute(
        "INSERT OR IGNORE INTO subscriptions (task, resource) VALUES (?1, ?2)",
        params![task, resource],
    )?;
    crate::stack::record(tx, task, &resource, pull.branch, pull.base)?;
    Ok(true)
}
