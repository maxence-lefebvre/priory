use super::*;

/// A repair of a pull request that conflicts with its base, once per head.
const CONFLICT: &str = "conflict";

/// A repair of a gate whose head no check ran on, once per pull request.
const NO_CHECKS: &str = "no-checks";

/// The events of a pull request's merge state, which only a checks gate acts on.
pub(crate) const MERGE_STATE: [&str; 2] = [CONFLICTED, CONFLICT_ENDED];

/// The pull request state events that no prompt carries: merge state, which only a checks gate
/// acts on, and draft state, which only a runbook reads.
pub(crate) const UNSPOKEN: [&str; 3] = [
    CONFLICTED,
    CONFLICT_ENDED,
    priory_intake::intake::DRAFT_STATE,
];

/// The conflict with the base the intake saw at `commit`, among `seen`, unless a newer event
/// there said it ended.
pub(super) fn conflict_at<'a>(seen: &'a [Seen], commit: &str) -> Option<&'a Seen> {
    seen.iter()
        .find(|event| MERGE_STATE.contains(&event.kind.as_str()) && event.head == commit)
        .filter(|event| event.kind == CONFLICTED)
}

/// Whether the daemon already woke `task` to repair a conflict of `resource` at `head`.
pub(super) fn repaired(
    tx: &Transaction,
    task: i64,
    resource: &str,
    head: &str,
) -> rusqlite::Result<bool> {
    Ok(tried(tx, task, resource, CONFLICT, head)?.is_some())
}

/// The base tip of the repair of `kind` the daemon already woke `task` for at `head` of
/// `resource`, if it did.
fn tried(
    tx: &Transaction,
    task: i64,
    resource: &str,
    kind: &str,
    head: &str,
) -> rusqlite::Result<Option<Option<String>>> {
    tx.query_row(
        "SELECT base_sha FROM repairs
         WHERE task = ?1 AND resource = ?2 AND kind = ?3 AND head_sha = ?4",
        params![task, resource, kind, head],
        |row| row.get(0),
    )
    .optional()
}

/// One automatic repair: of `kind`, of `task`'s pull request `resource` at `head`.
struct Attempt<'a> {
    task: i64,
    resource: &'a str,
    kind: &'a str,
    head: &'a str,
    base_sha: Option<&'a str>,
}

/// Wakes the task of `attempt` through its gate `wait` with `line`, and records the attempt so
/// the same state asks a person next time.
fn repair(
    tx: &Transaction,
    attempt: &Attempt,
    wait: i64,
    line: &str,
    seq: Option<i64>,
) -> rusqlite::Result<()> {
    tx.execute(
        &format!(
            "INSERT OR IGNORE INTO repairs (task, resource, kind, head_sha, base_sha, wait, created)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, {NOW})"
        ),
        params![
            attempt.task,
            attempt.resource,
            attempt.kind,
            attempt.head,
            attempt.base_sha,
            wait
        ],
    )?;
    fire(tx, wait, attempt.task, line, seq)
}

/// What the worker of gate `wait` does to bring its branch up to date with `base`. A cloud step
/// must push on top of the commit it started from, so it only merges.
fn update(tx: &Transaction, wait: i64, base: &str) -> rusqlite::Result<String> {
    let run: i64 = tx.query_row("SELECT run FROM waits WHERE id = ?1", [wait], |row| {
        row.get(0)
    })?;
    if crate::cloud::is_cloud_run(tx, run)? {
        return Ok(format!(
            "Merge {base} into the branch, with no rebase and no force push: a cloud step pushes \
             on top of the commit it started from."
        ));
    }
    Ok(format!(
        "Update the branch onto {base}: follow the repository's own rule for a rebase or a merge, \
         and without one merge {base} in, with no force push."
    ))
}

/// How recent the last clean poll of a repository must be for no check seen to mean none ran. An
/// intake polls each minute, and a slow one under a rate limit within a few.
const POLLED_WITHIN: &str = "-15 minutes";

/// Whether the intake polled `resource`'s repository cleanly since gate `wait` started, and lately,
/// so that no check seen means none ran, not that the intake could not read them or stopped.
fn polled_since(tx: &Transaction, wait: i64, resource: &str) -> rusqlite::Result<bool> {
    let repo = resource
        .strip_prefix("github:")
        .and_then(|rest| rest.split_once('#'))
        .map_or("", |(repo, _)| repo);
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM intake_repos WHERE repo = ?1 AND error IS NULL
           AND unixepoch(polled) >= (SELECT unixepoch(created) FROM waits WHERE id = ?2)
           AND unixepoch(polled) >= unixepoch('now', ?3))",
        params![repo, wait, POLLED_WITHIN],
        |row| row.get(0),
    )
}

fn short(sha: &str) -> String {
    sha.chars().take(7).collect()
}

/// Wakes `task` once for the `conflict` of the pull request `resource` with its base, at that
/// head. The same head conflicting again asks a person. Returns true, since the gate ends.
pub(super) fn conflicted(
    tx: &Transaction,
    factory: &Factory,
    wait: i64,
    task: i64,
    resource: &str,
    conflict: &Seen,
) -> rusqlite::Result<bool> {
    let base = conflict.data["base_branch"].as_str().unwrap_or("its base");
    let tip = conflict.data["base_sha"].as_str().unwrap_or_default();
    let head = conflict.head.as_str();
    let Some(before) = tried(tx, task, resource, CONFLICT, head)? else {
        let line = format!(
            "wait {wait} fired: {resource} at {} conflicts with its base {base} at {}. {} \
             Resolve the conflicts, run the checks they touch, push, and send your result again \
             with the new commit.",
            short(head),
            short(tip),
            update(tx, wait, base)?
        );
        let attempt = Attempt {
            task,
            resource,
            kind: CONFLICT,
            head,
            base_sha: Some(tip),
        };
        repair(tx, &attempt, wait, &line, Some(conflict.seq))?;
        return Ok(true);
    };
    let question = format!(
        "{resource} at {} still conflicts with {base}, which was at {} when the conflict started. \
         The worker was woken once to update this commit, and pushed none. What should the worker \
         do?",
        short(head),
        short(tip)
    );
    let name = format!("ci-conflict-{task}-{wait}");
    let title = format!("ci-conflict: {resource} at {}", short(head));
    let ask = crate::breaker::Ask {
        task,
        run: None,
        resource: Some(resource),
        name: &name,
        question: &question,
        title: &title,
    };
    let signature = [format!("conflicts with {base}")];
    let before = before.unwrap_or_default();
    let stopped = crate::breaker::Loop::Repeated {
        reason: "ci-conflict",
        signature: &signature,
        attempts: [&before, tip],
    };
    crate::breaker::stop(tx, factory, &ask, stopped)?;
    Ok(true)
}

/// The question to ask about the gate `wait` of `task` on `resource`, pending for `after`, or none
/// when the state the intake last read needs no person yet. A conflict wakes the worker, and so
/// does a head no check ran on, once per pull request. Checks that ran and still run ask
/// `pending`, since a push would only start them again.
pub(super) fn timed_out_repair(
    tx: &Transaction,
    factory: &Factory,
    gate: (i64, i64),
    resource: &str,
    commit: Option<&str>,
    after: &str,
    pending: String,
) -> rusqlite::Result<Option<String>> {
    let (wait, task) = gate;
    let seen = seen_on(tx, resource)?;
    let Some(head) = commit
        .map(str::to_owned)
        .or_else(|| seen.first().map(|event| event.head.clone()))
    else {
        return Ok(Some(pending));
    };
    if let Some(conflict) = conflict_at(&seen, &head) {
        conflicted(tx, factory, wait, task, resource, conflict)?;
        return Ok(None);
    }
    let ran = seen.iter().any(|event| {
        event.head == head
            && (event.kind == CHECKED
                || (event.kind == CHECK_RUNS && event.data["runs"].as_u64() > Some(0)))
    });
    if ran || !polled_since(tx, wait, resource)? {
        return Ok(Some(pending));
    }
    let at = format!("{resource} at {}", short(&head));
    if tried(tx, task, resource, NO_CHECKS, "")?.is_some() {
        return Ok(Some(format!(
            "No check ran on {at} in {after}, and the worker already had one wake to find out \
             why. What should the worker do?"
        )));
    }
    let base = seen
        .iter()
        .find_map(|event| event.data["base_branch"].as_str())
        .unwrap_or("its base");
    let line = format!(
        "wait {wait} fired: no check ran on {at} in {after}. Find out why, and as a first \
         attempt: {} Push, and send your result again with the new commit.",
        update(tx, wait, base)?
    );
    let attempt = Attempt {
        task,
        resource,
        kind: NO_CHECKS,
        head: "",
        base_sha: None,
    };
    repair(tx, &attempt, wait, &line, None)?;
    Ok(None)
}
