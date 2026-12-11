use super::*;

/// Reads the issue of picked `task` again before its next step starts, and ends the task as a
/// duplicate when someone else took the issue: a person moved it to a started state, or a pull
/// request the task did not open is linked to it. True when it ended the task. A failed read lets
/// the step start.
pub(crate) fn recheck(db: &mut Connection, task: i64) -> rusqlite::Result<bool> {
    let key: Option<String> = db
        .query_row(
            "SELECT key FROM tasks WHERE id = ?1 AND key GLOB 'linear:*'
               AND json_extract(labels, '$.pool') IS NOT NULL",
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
    let own: Vec<String> = db
        .prepare("SELECT lower(resource) FROM pull_requests WHERE task = ?1")?
        .query_map([task], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let foreign = claims
        .pull_requests
        .iter()
        .find(|pull| !own.contains(&pull.to_lowercase()));
    let started = match claims.started {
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
