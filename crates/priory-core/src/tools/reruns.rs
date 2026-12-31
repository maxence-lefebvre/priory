//! Red checks at a commit the task already heard of: a rerun there decides, not the old failure
//! (docs/daemon/waits.md#a-rerun-at-the-same-commit).

use super::*;

/// How a red head the task already heard of came back.
#[derive(Clone, Copy, PartialEq)]
enum Again {
    /// A newer attempt of the red checks failed the same way, with no new commit.
    Failed,
    /// The result named the red commit again, and no newer attempt runs on GitHub.
    Unchanged,
}

/// Decides gate `wait` of `task` when its red checks at `commit` are ones the task already heard
/// of at that commit, after its result's inbox entry `mark`: holds while GitHub runs a newer
/// attempt or its read is not known yet, wakes the agent, or asks a person after the third
/// attempt. None leaves the gate to the fix breaker and a wake, as for any red check.
#[allow(clippy::too_many_arguments)]
pub(super) fn same_head(
    tx: &Transaction,
    factory: &Factory,
    wait: i64,
    task: i64,
    resource: &str,
    seen: &[Seen],
    commit: &str,
    mark: i64,
) -> rusqlite::Result<Option<Fired>> {
    let red = red_at(seen, commit, i64::MAX);
    let now = signature(seen, commit, i64::MAX);
    let Some(newest) = red.iter().map(|event| event.seq).max() else {
        return Ok(None);
    };
    let rounds = rounds(tx, wait, task, resource, seen, commit, &now)?;
    let old = newest <= mark && crate::red::told(tx, task, resource, commit, &now)?;
    // The workflows that made the red checks: another run of one of them may still bring its check.
    let workflows: BTreeSet<&str> = red
        .iter()
        .filter_map(|event| event.data["origin"].as_str())
        .filter(|origin| origin.starts_with("workflow:"))
        .collect();
    let hold = || super::clocks::set_green(tx, wait, false, commit).map(|_| Some((false, None)));
    // Only a read made after the result can know of a rerun the agent started.
    let read = |since: i64| -> rusqlite::Result<Option<Value>> {
        let read = crate::head_reads::read(tx, resource, (commit, since, mark), false)?;
        if read.is_none() && !workflows.is_empty() {
            crate::head_reads::list_runs(tx, resource, commit)?;
        }
        Ok(read)
    };
    if !old {
        if rounds.is_empty() {
            return Ok(None);
        }
        // Before the attempt that asks a person, a run of the same workflow still going holds it.
        if rounds.len() + 1 >= ATTEMPTS && !workflows.is_empty() {
            match read(newest)? {
                None => return hold(),
                Some(head) if runs_again(&head, &workflows) => return hold(),
                Some(_) => {}
            }
        }
        return round(
            tx,
            factory,
            wait,
            task,
            (resource, commit),
            &red,
            &now,
            rounds.len(),
            Again::Failed,
        )
        .map(Some);
    }
    let names: BTreeSet<String> = red
        .iter()
        .map(|event| event.data["name"].as_str().unwrap_or("-").to_owned())
        .collect();
    let short: String = commit.chars().take(7).collect();
    // A cancelled rerun decided nothing: the agent hears once that it needs another.
    let cancel = seen.iter().find(|event| {
        event.kind == CHECKED
            && event.head == commit
            && event.seq > newest
            && event.data["conclusion"] == "cancelled"
            && event.data["name"]
                .as_str()
                .is_some_and(|name| names.contains(name))
    });
    if let Some(cancel) = cancel
        && !fired_on(tx, task, resource, cancel.seq)?
    {
        let reason = format!(
            "wait {wait} fired: the rerun of {} at {short} was cancelled, so it decided nothing. \
             Unless a check still runs at {short}, rerun it there, and change no code for it. {}{}",
            crate::red::field(&cancel.data, "name", "-"),
            crate::red::compare(&short, resource),
            crate::red::listed(&[cancel]),
        );
        fire(tx, wait, task, &reason, Some(cancel.seq))?;
        return Ok(Some((true, None)));
    }
    let Some(read) = read(newest)? else {
        return hold();
    };
    // A failed read is not known yet, never red: a new read, the rerun's own event or
    // `ci_timeout` decides.
    let Some(head) = read["head_sha"].as_str() else {
        crate::head_reads::retry(tx, resource, commit, newest)?;
        if !workflows.is_empty() {
            crate::head_reads::list_runs(tx, resource, commit)?;
        }
        return hold();
    };
    if head != commit {
        let reason = format!(
            "wait {wait} fired: the head of {resource} moved to {head}, away from your result's commit {commit}"
        );
        fire(tx, wait, task, &reason, None)?;
        return Ok(Some((true, None)));
    }
    let rerun = match read["running_names"].as_array() {
        Some(running) => running
            .iter()
            .filter_map(Value::as_str)
            .any(|name| names.contains(name)),
        None => read["running"].as_u64().is_some_and(|running| running > 0),
    };
    if rerun || runs_again(&read, &workflows) {
        return hold();
    }
    round(
        tx,
        factory,
        wait,
        task,
        (resource, commit),
        &red,
        &now,
        rounds.len(),
        Again::Unchanged,
    )
    .map(Some)
}

/// The inbox entries of the red checks at `commit` with the failures `now` that reached `task` on
/// `resource` since a person last answered a breaker's ask: a gate's firing, or a red check told
/// with no gate. Each one is an attempt the task already heard of.
fn rounds(
    tx: &Transaction,
    wait: i64,
    task: i64,
    resource: &str,
    seen: &[Seen],
    commit: &str,
    now: &[String],
) -> rusqlite::Result<Vec<i64>> {
    let mut told = tx
        .prepare(
            "SELECT inbox FROM waits WHERE task = ?1 AND resource = ?2 AND daemon AND id != ?3
               AND fired IS NOT NULL AND inbox IS NOT NULL
               AND id > (SELECT coalesce(max(id), 0) FROM waits WHERE task = ?1 AND daemon
                 AND withdrawn_reason = 'asked')
             ORDER BY id",
        )?
        .query_map(params![task, resource, wait], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // A breaker's ask ends the streak of red checks told with no gate.
    let ungated = tx
        .prepare(
            "SELECT DISTINCT seq FROM red_heads WHERE task = ?1 AND resource = ?2
               AND head_sha = ?3 AND counted",
        )?
        .query_map(params![task, resource, commit], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for seq in ungated {
        if !told.contains(&seq) {
            told.push(seq);
        }
    }
    told.retain(|seq| {
        seen.iter().any(|event| {
            event.seq == *seq
                && event.head == commit
                && event.red()
                && signature(seen, commit, *seq) == now
        })
    });
    Ok(told)
}

/// Whether the head read `read` lists a run not completed of one of `workflows`. A read that lists
/// no runs, as an older one, says nothing.
fn runs_again(read: &Value, workflows: &BTreeSet<&str>) -> bool {
    read["running_workflows"].as_array().is_some_and(|running| {
        running
            .iter()
            .filter_map(Value::as_str)
            .any(|workflow| workflows.contains(workflow))
    })
}

/// Whether a gate of `task` on `resource` already fired on the inbox entry `seq`.
fn fired_on(tx: &Transaction, task: i64, resource: &str, seq: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM waits WHERE task = ?1 AND resource = ?2 AND daemon
           AND inbox = ?3 AND fired IS NOT NULL)",
        params![task, resource, seq],
        |row| row.get(0),
    )
}

/// The attempts of one failure at one head that reach the agent before a person decides: the
/// first run and two reruns. A second wake there asks the agent to treat it as a real failure.
const ATTEMPTS: usize = 3;

/// Wakes the agent of gate `wait` about `red` at `at.1` once more, or asks a person when the agent
/// already heard of the same failure there `rounds` times and this is the last attempt.
#[allow(clippy::too_many_arguments)]
fn round(
    tx: &Transaction,
    factory: &Factory,
    wait: i64,
    task: i64,
    at: (&str, &str),
    red: &[&Seen],
    now: &[String],
    rounds: usize,
    again: Again,
) -> rusqlite::Result<Fired> {
    let (resource, commit) = at;
    let short: String = commit.chars().take(7).collect();
    if rounds + 1 >= ATTEMPTS {
        let question = match again {
            Again::Failed => format!(
                "The rerun of the checks at {short} failed again with no new commit, after the \
                 worker was asked to look into the same failure there. What should the worker do?"
            ),
            Again::Unchanged => format!(
                "The worker sent {short} again with the same red checks, and no rerun of them is \
                 queued or running. What should the worker do?"
            ),
        };
        let failed = crate::judge::cut(&now.join("\n"), 2_000);
        let question = super::ci_question(tx, task, commit, &question, &failed)?;
        let name = format!("ci-rerun-exhausted-{task}-{wait}");
        let title = crate::judge::cut(&format!("ci-rerun-exhausted: {}", now.join(", ")), 120);
        let ask = crate::breaker::Ask {
            task,
            run: None,
            resource: Some(resource),
            name: &name,
            question: &question,
            title: &title,
        };
        let stopped = crate::breaker::Loop::Repeated {
            reason: "ci-rerun-exhausted",
            signature: now,
            attempts: [commit, commit],
        };
        crate::breaker::stop(tx, factory, &ask, stopped)?;
        return Ok((true, None));
    }
    let said = match again {
        Again::Failed => format!(
            "checks at {short} failed again after a rerun, with no new commit, as they did \
             before. Treat it as a real failure: read the logs and fix it, or rerun it only if \
             they show your change cannot have caused it."
        ),
        Again::Unchanged => format!(
            "checks at {short} are still red, and no rerun of them is queued or running on \
             GitHub. Fix them, or rerun them if your change cannot have caused them."
        ),
    };
    let reason = format!(
        "wait {wait} fired: {said} {}{}",
        crate::red::compare(&short, resource),
        crate::red::listed(red),
    );
    let seq = red.iter().map(|event| event.seq).max().unwrap_or_default();
    crate::red::record(tx, task, at, now, seq, true)?;
    fire(tx, wait, task, &reason, Some(seq))?;
    Ok((true, None))
}

/// The open `ci-fix-exhausted` and `ci-rerun-exhausted` asks about `?1`. The wait's id ends the
/// ask's name, so the wait is read by its key from the few open asks.
pub(crate) const EXHAUSTED_ASKS: &str = "SELECT asks.id, asks.task, asked.id, asked.withdrawn_at, asked.head_sha
     FROM asks JOIN tasks ON tasks.id = asks.task
     JOIN waits AS asked ON asked.id = CAST(substr(asks.name, length(rtrim(asks.name, '0123456789')) + 1) AS INTEGER)
       AND asks.name IN (
         'ci-fix-exhausted-' || asked.task || '-' || asked.id,
         'ci-rerun-exhausted-' || asked.task || '-' || asked.id)
     WHERE asks.name GLOB 'ci-*' AND asks.answer IS NULL AND asks.withdrawn IS NULL
       AND asked.resource = ?1 AND asked.withdrawn_reason = 'asked' AND asked.fired IS NULL
       AND asked.head_sha IS NOT NULL
       AND tasks.state NOT IN ('done', 'failed', 'dropped')
     ORDER BY asks.id";

/// Withdraws each open `ci-fix-exhausted` or `ci-rerun-exhausted` ask about a commit of `resource`
/// whose checks a rerun turned green, and judges the gates it ended again, so the task goes on
/// with no answer. Returns the tmux sessions their firings end.
pub(crate) fn passed(
    tx: &Transaction,
    factory: &Factory,
    resource: &str,
) -> rusqlite::Result<Vec<String>> {
    let asks = tx
        .prepare(EXHAUSTED_ASKS)?
        .query_map([resource], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut kill = Vec::new();
    if asks.is_empty() {
        return Ok(kill);
    }
    let seen = seen_on(tx, resource)?;
    for (ask, task, asked, ended, commit) in asks {
        let newest = seen
            .iter()
            .find(|event| event.kind == CHECKED && event.head == commit);
        let green = newest.is_some_and(|check| {
            check.data["pending"].as_u64() == Some(0) && check.data["failing"].as_u64() == Some(0)
        }) && red_at(&seen, &commit, i64::MAX).is_empty();
        if !green {
            continue;
        }
        tx.execute(
            "UPDATE asks SET withdrawn = 1, withdrawn_reason = 'sibling-fired'
             WHERE id = ?1 AND answer IS NULL AND withdrawn IS NULL",
            [ask],
        )?;
        // The ask ended every gate of its task in one statement, so they share its time.
        let gates = tx
            .prepare(
                "SELECT id FROM waits WHERE task = ?1 AND daemon AND withdrawn_reason = 'asked'
                   AND withdrawn_at = ?2 AND fired IS NULL ORDER BY id = ?3, id",
            )?
            .query_map(params![task, ended, asked], |row| row.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let ids = json!(gates).to_string();
        tx.execute(
            "UPDATE waits SET withdrawn = NULL, withdrawn_reason = NULL, green = NULL
             WHERE id IN (SELECT value FROM json_each(?1))",
            [&ids],
        )?;
        for gate in gates {
            let judged = judge(tx, gate, factory)?;
            kill.extend(judged.1);
            if judged.0 {
                break;
            }
        }
    }
    Ok(kill)
}
