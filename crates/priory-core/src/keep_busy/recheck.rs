use super::*;

/// Reads the issue of `task`, when keep-busy picked it, again before its next step starts, and ends
/// the task as a duplicate when someone else took the issue: an open pull request that is no work
/// of a task of its key is linked to it, or, before the task holds a pull request, a person moved
/// it to a started state. A pull request a task of its key opened, from the branch of such a task
/// or a branch stacked on it, or based on one, is that task's own even before its GitHub event
/// arrives. A pull request the task only waits on is not its own. Any other task goes to
/// [`prestart`]. True when it ended the task. A failed read lets the step start.
pub(crate) fn recheck(db: &mut Connection, factory: &Factory, task: i64) -> rusqlite::Result<bool> {
    let key: Option<String> = db
        .query_row(
            "SELECT key FROM tasks WHERE id = ?1 AND key GLOB 'linear:*'
               AND EXISTS (SELECT 1 FROM picked_tasks WHERE picked_tasks.task = tasks.id)",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    let Some(issue) = key.as_deref().and_then(|key| key.strip_prefix("linear:")) else {
        return prestart(db, factory, task);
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
        .prepare(
            "SELECT lower(pull_requests.resource) FROM pull_requests
             JOIN tasks ON tasks.id = pull_requests.task WHERE tasks.key = ?1",
        )?
        .query_map([key.as_deref()], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let branches: Vec<String> = db
        .prepare("SELECT branch FROM tasks WHERE key = ?1 AND branch IS NOT NULL")?
        .query_map([key.as_deref()], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let holds_one: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM pull_requests WHERE task = ?1)",
        [task],
        |row| row.get(0),
    )?;
    let foreign = foreign(db, &claims.pull_requests, &own, &branches)?;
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
        (None, Some(pull)) => {
            format!(
                "duplicate: pull request {} is linked to {issue}",
                pull.resource
            )
        }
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

/// Settles `task` before its first step starts when a Linear tracker trigger's start event made it
/// and its issue is already completed or canceled. A close or comment event's task, a CLI request,
/// a reopened issue and a trigger that admits closed issues run: a merged pull request linked to
/// the issue settles nothing, since a person may reopen an issue whose merged fix fell short. The
/// issue is the task's `linear:` subject, so the check holds under any key.
fn prestart(db: &mut Connection, factory: &Factory, task: i64) -> rusqlite::Result<bool> {
    let first: Option<(String, String, String, String)> = db
        .query_row(
            "SELECT task_subjects.subject, tasks.trigger, tasks.workflow, tasks.step FROM tasks
             JOIN inbox ON inbox.id = tasks.source
             JOIN task_subjects ON task_subjects.task = tasks.id
             WHERE tasks.id = ?1 AND tasks.trigger != ?2 AND task_subjects.subject GLOB 'linear:*'
               AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)
               AND NOT EXISTS (SELECT 1 FROM actions WHERE actions.task = tasks.id)
               AND (inbox.type IN ('linear.issue.created', 'linear.issue.entered',
                   'linear.issue.blockers')
                 OR inbox.type = 'linear.issue.state_changed'
                   AND coalesce(json_extract(inbox.data, '$.to_type'), '')
                     NOT IN ('completed', 'canceled'))
             ORDER BY task_subjects.subject LIMIT 1",
            params![task, priory_intake::request::TRIGGER],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((subject, trigger, workflow, step)) = first else {
        return Ok(false);
    };
    let at_start = factory
        .workflows
        .get(&workflow)
        .is_some_and(|workflow| workflow.value.start == step);
    let Some(issue) = subject.strip_prefix("linear:").filter(|_| at_start) else {
        return Ok(false);
    };
    let trigger = factory.triggers.get(&trigger).map(|trigger| &trigger.value);
    let state = match priory_intake::intake::linear_claims(issue) {
        Some(Ok(claims)) => claims.state,
        Some(Err(error)) => {
            eprintln!("priory daemon: re-reading {issue} for task {task}: {error}");
            None
        }
        None => None,
    };
    let Some(state) = state.filter(|state| {
        state.closes() && !trigger.is_some_and(|trigger| trigger.admits_closed(&state.name))
    }) else {
        return Ok(false);
    };
    let reason = format!("settled: its issue {issue} is already {}", state.name);
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    crate::hold::close_asks(&tx, task)?;
    let reason = crate::tools::ending_reason(&tx, task, "done", Some(&reason))?;
    let settled = tx.execute(
        "UPDATE tasks SET state = 'done', reason = ?2 WHERE id = ?1
           AND state NOT IN ('done', 'failed', 'dropped')",
        params![task, reason],
    )?;
    tx.commit()?;
    Ok(settled > 0)
}

/// The first of `linked` that is no work of a task with the key: not in `own`, the pull requests
/// those tasks opened, with a head on none of their `branches`, and based on none of
/// them nor on the head of a linked pull request that is theirs. A base the daemon cannot read
/// counts as no one's.
fn foreign<'a>(
    db: &Connection,
    linked: &'a [priory_intake::intake::LinearLinked],
    own: &[String],
    branches: &[String],
) -> rusqlite::Result<Option<&'a priory_intake::intake::LinearLinked>> {
    let on_a_branch = |name: &str| branches.iter().any(|own| ours(own, name));
    let (mut theirs, mut left): (Vec<_>, Vec<_>) = linked.iter().partition(|pull| {
        own.contains(&pull.resource.to_lowercase())
            || pull.branch.as_deref().is_some_and(on_a_branch)
    });
    let mut bases = std::collections::HashMap::new();
    'stacks: while !left.is_empty() {
        let heads: Vec<&str> = theirs
            .iter()
            .filter_map(|pull| pull.branch.as_deref())
            .collect();
        for at in 0..left.len() {
            let pull: &'a priory_intake::intake::LinearLinked = left[at];
            let resource = pull.resource.as_str();
            if !bases.contains_key(resource) {
                bases.insert(resource, base(db, resource)?);
            }
            if bases[resource]
                .as_deref()
                .is_some_and(|base| on_a_branch(base) || heads.contains(&base))
            {
                theirs.push(left.remove(at));
                continue 'stacks;
            }
        }
        break;
    }
    Ok(left.first().copied())
}

/// The base branch of pull request `resource`, `github:owner/name#number`: from its pull request
/// row, else from its newest GitHub event, else read on GitHub within a few seconds.
fn base(db: &Connection, resource: &str) -> rusqlite::Result<Option<String>> {
    let Some((repo, number)) = resource
        .strip_prefix("github:")
        .and_then(|rest| rest.rsplit_once('#'))
        .and_then(|(repo, number)| Some((repo, number.parse::<u64>().ok()?)))
    else {
        return Ok(None);
    };
    let known: Option<String> = db
        .query_row(KNOWN_BASE, [resource], |row| row.get(0))
        .optional()?;
    if known.is_some() {
        return Ok(known);
    }
    match priory_runtime::runtime::pull_request_base(repo, number, BASE_READ) {
        Ok(base) => Ok(Some(base)),
        Err(error) => {
            eprintln!("priory daemon: keep busy: reading the base of {resource}: {error}");
            Ok(None)
        }
    }
}

/// The base of pull request `?1` the daemon already knows. The inbox half repeats the expression
/// of the `inbox_by_pull_nocase` index, so it seeks the index instead of scanning the inbox.
const KNOWN_BASE: &str = "SELECT base FROM pull_requests WHERE lower(resource) = lower(?1)
     UNION ALL SELECT * FROM (SELECT json_extract(data, '$.base_branch') FROM inbox
       WHERE ('github:' || json_extract(data, '$.repo') || '#' || json_extract(data, '$.pull_request'))
           COLLATE NOCASE = ?1
         AND json_extract(data, '$.pull_request') IS NOT NULL
         AND type LIKE 'github.pull_request%' AND json_extract(data, '$.base_branch') IS NOT NULL
       ORDER BY seq DESC LIMIT 1)
     LIMIT 1";

/// How long the read of a linked pull request's base may take: it runs on the daemon's tick.
const BASE_READ: std::time::Duration = std::time::Duration::from_secs(5);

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_base_is_read_from_the_inbox_by_a_seek_in_any_case() {
        let db = crate::state::memory();
        db.execute(
            "INSERT INTO inbox (id, type, time, data, links, outcome)
             VALUES ('e1', 'github.pull_request.opened', '2026-01-01T00:00:00Z', ?1, '[]', 'noted')",
            [json!({ "repo": "Acme/App", "pull_request": 12, "base_branch": "priory/1-fix" })
                .to_string()],
        )
        .unwrap();

        assert_eq!(
            base(&db, "github:acme/app#12").unwrap().as_deref(),
            Some("priory/1-fix")
        );
        let plan = crate::state::query_plan(&db, KNOWN_BASE);
        assert!(
            plan.contains("SEARCH inbox USING INDEX inbox_by_pull_nocase (<expr>=?)")
                && !plan.contains("SCAN inbox"),
            "{plan}"
        );
        db.execute_batch("DROP INDEX inbox_by_pull_nocase").unwrap();
        let plan = crate::state::query_plan(&db, KNOWN_BASE);
        assert!(plan.contains("SCAN inbox"), "{plan}");
    }
}
