use super::*;

/// Reads the issue of `task` again before its step starts: a keep-busy pick before each step, and a
/// task that a tracker trigger started before its first run. True when it ended the task. A failed
/// read lets the step start.
pub(crate) fn recheck(db: &mut Connection, task: i64) -> rusqlite::Result<bool> {
    let picked: Option<String> = db
        .query_row(
            "SELECT key FROM tasks WHERE id = ?1 AND key GLOB 'linear:*'
               AND EXISTS (SELECT 1 FROM picked_tasks WHERE picked_tasks.task = tasks.id)",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    match picked {
        Some(key) => duplicate(db, task, &key),
        None => prestart(db, task),
    }
}

/// Ends the picked `task` as a duplicate when someone else took its issue: an open pull request
/// that is no work of a task of its `key` is linked to it, or, before the task holds a pull
/// request, a person moved it to a started state. A pull request a task of its key opened, from
/// the branch of such a task or a branch stacked on it, or based on one, is that task's own even
/// before its GitHub event arrives. A pull request the task only waits on is not its own.
fn duplicate(db: &mut Connection, task: i64, key: &str) -> rusqlite::Result<bool> {
    let Some(issue) = key.strip_prefix("linear:") else {
        return Ok(false);
    };
    let Some(claims) = read(issue, task) else {
        return Ok(false);
    };
    let (own, branches) = own_work(db, key)?;
    let holds_one: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM pull_requests WHERE task = ?1)",
        [task],
        |row| row.get(0),
    )?;
    let foreign = foreign(db, &claims.pull_requests, &own, &branches)?;
    // A person moves the issue to review once the task's own pull request is up.
    let started = match claims.started {
        Some(_) if holds_one => None,
        Some(started) if !during_a_run(db, key, &started)? => Some(started.state),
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
    end(db, task, &reason, false)
}

/// Skips the task that a tracker trigger started on a Linear issue, before its first run, when the
/// issue is closed or a pull request that is no work of a task of its key, open or merged, is linked
/// to it. A close or comment trigger's task is never skipped: its event is about a closed issue.
fn prestart(db: &mut Connection, task: i64) -> rusqlite::Result<bool> {
    let key: Option<String> = db
        .query_row(
            "SELECT tasks.key FROM tasks JOIN inbox ON inbox.id = tasks.source
             WHERE tasks.id = ?1 AND tasks.key GLOB 'linear:*' AND tasks.trigger != ?2
               AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)
               AND (inbox.type IN ('linear.issue.created', 'linear.issue.entered',
                   'linear.issue.blockers')
                 OR inbox.type = 'linear.issue.state_changed'
                   AND coalesce(json_extract(inbox.data, '$.to_type'), '')
                     NOT IN ('completed', 'canceled'))",
            params![task, priory_intake::request::TRIGGER],
            |row| row.get(0),
        )
        .optional()?;
    let Some(issue) = key.as_deref().and_then(|key| key.strip_prefix("linear:")) else {
        return Ok(false);
    };
    let Some(claims) = read(issue, task) else {
        return Ok(false);
    };
    let reason = match claims.state.filter(|state| state.closes()) {
        Some(state) => format!("skipped: its issue {issue} is already {}", state.name),
        None => {
            let (own, branches) = own_work(db, key.as_deref().unwrap_or_default())?;
            let mut linked = claims.pull_requests;
            linked.extend(claims.merged);
            match foreign(db, &linked, &own, &branches)? {
                Some(pull) => format!(
                    "skipped: pull request {} is linked to {issue}",
                    pull.resource
                ),
                None => return Ok(false),
            }
        }
    };
    end(db, task, &reason, true)
}

/// What Linear says of `issue`, the issue of `task`: none without a key, or when the read failed.
fn read(issue: &str, task: i64) -> Option<priory_intake::intake::LinearClaims> {
    match priory_intake::intake::linear_claims(issue)? {
        Ok(claims) => Some(claims),
        Err(error) => {
            eprintln!("priory daemon: re-reading {issue} for task {task}: {error}");
            None
        }
    }
}

/// The pull requests that tasks with `key` opened, and those tasks' branches.
fn own_work(db: &Connection, key: &str) -> rusqlite::Result<(Vec<String>, Vec<String>)> {
    let own = db
        .prepare(
            "SELECT lower(pull_requests.resource) FROM pull_requests
             JOIN tasks ON tasks.id = pull_requests.task WHERE tasks.key = ?1",
        )?
        .query_map([key], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let branches = db
        .prepare("SELECT branch FROM tasks WHERE key = ?1 AND branch IS NOT NULL")?
        .query_map([key], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok((own, branches))
}

/// Drops `task` with `reason`, marked as skipped when its agent never ran. Always true.
fn end(db: &mut Connection, task: i64, reason: &str, skipped: bool) -> rusqlite::Result<bool> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let tmux = crate::tools::cancel(&tx, task, reason)?;
    if skipped {
        tx.execute(
            "INSERT OR IGNORE INTO skipped_tasks (task) VALUES (?1)",
            [task],
        )?;
    }
    tx.commit()?;
    if let Some(tmux) = tmux {
        priory_runtime::runtime::kill(&tmux);
    }
    Ok(true)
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
