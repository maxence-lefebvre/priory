use super::*;

/// Reads the issue of `task`, when keep-busy picked it, again before its next step starts, and ends
/// the task as a duplicate when someone else took the issue: an open pull request that no task of
/// its key opened is linked to it, or, before the task holds a pull request, a person moved it to a
/// started state. A pull request from the branch of a task of its key, or a branch stacked on it,
/// is that task's own even before its GitHub event arrives. True when it ended the task. A failed
/// read lets the step start.
pub(crate) fn recheck(db: &mut Connection, task: i64) -> rusqlite::Result<bool> {
    let key: Option<String> = db
        .query_row(
            "SELECT key FROM tasks WHERE id = ?1 AND key GLOB 'linear:*'
               AND EXISTS (SELECT 1 FROM picked_tasks WHERE picked_tasks.task = tasks.id)",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    let Some(issue) = key.as_deref().and_then(|key| key.strip_prefix("linear:")) else {
        return Ok(false);
    };
    let claims = match priory_intake::intake::linear_claims(issue) {
        None => return Ok(false),
        Some(Err(error)) => {
            eprintln!("priory daemon: keep busy: re-reading {issue} for task {task}: {error}");
            return Ok(false);
        }
        Some(Ok(claims)) => claims,
    };
    let own: Vec<(i64, String)> = db
        .prepare(
            "SELECT pull_requests.task, lower(pull_requests.resource) FROM pull_requests
             JOIN tasks ON tasks.id = pull_requests.task WHERE tasks.key = ?1",
        )?
        .query_map([key.as_deref()], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let branches: Vec<String> = db
        .prepare("SELECT branch FROM tasks WHERE key = ?1 AND branch IS NOT NULL")?
        .query_map([key.as_deref()], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let holds_one = own.iter().any(|(of, _)| *of == task);
    let foreign = claims
        .pull_requests
        .iter()
        .filter(|pull| {
            !pull
                .branch
                .as_deref()
                .is_some_and(|head| branches.iter().any(|own| ours(own, head)))
        })
        .map(|pull| &pull.resource)
        .find(|pull| !own.iter().any(|(_, own)| *own == pull.to_lowercase()));
    // A person moves the issue to review once the task's own pull request is up.
    let started = match claims.started {
        Some(_) if holds_one => None,
        Some(started) if !during_a_run(db, key.as_deref().unwrap_or_default(), &started)? => {
            Some(started.state)
        }
        _ => None,
    };
    let reason = match (started, foreign) {
        (Some(state), _) => format!("duplicate: a person moved {issue} to {state}"),
        (None, Some(pull)) => format!("duplicate: pull request {pull} is linked to {issue}"),
        (None, None) => return Ok(false),
    };
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let tmux = crate::tools::cancel(&tx, task, &reason)?;
    tx.commit()?;
    if let Some(tmux) = tmux {
        priory_runtime::runtime::kill(&tmux);
    }
    Ok(true)
}

/// Whether `head` is the branch `own` or a branch of a stack named after it, such as `own-api`.
fn ours(own: &str, head: &str) -> bool {
    head.strip_prefix(own)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}

/// Whether a move happened while a run of a task with `key` lived, or within a minute after it
/// ended: an agent may move its issue as the person's own login, and only does so in a run.
fn during_a_run(
    db: &Connection,
    key: &str,
    started: &priory_intake::intake::LinearStarted,
) -> rusqlite::Result<bool> {
    let Some(at) = &started.at else {
        return Ok(false);
    };
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM runs JOIN tasks ON tasks.id = runs.task
           WHERE tasks.key = ?1 AND runs.started <= strftime('%Y-%m-%dT%H:%M:%SZ', ?2)
             AND strftime('%Y-%m-%dT%H:%M:%SZ', ?2) <= strftime('%Y-%m-%dT%H:%M:%SZ',
               coalesce(runs.ended, 'now'), '+60 seconds'))",
        params![key, at],
        |row| row.get(0),
    )
}
