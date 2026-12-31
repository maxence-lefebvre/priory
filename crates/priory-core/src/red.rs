//! A red check at the head of an open pull request reaches the task that owns it with no wait,
//! once per head and failure, judged by the checks gate's rules (docs/daemon/waits.md#red-checks-with-no-wait).

use crate::red_base::Base;
use crate::route;
use crate::tools::{cancelled_at, earlier_commits, red_at, red_names, seen_on, signature};
use crate::trace::Trace;
use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{CHECK_RUNS, CHECKED, CONFLICT_ENDED, CONFLICTED, PR_CLOSED};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::Value;
use std::collections::BTreeSet;

/// Records that `task` was told of each failure of `failures` at `head` of `resource`, through
/// the prompt of the inbox entry `seq`: by a gate, which the breaker finds among the waits, or
/// with none, which it counts as a firing.
pub(crate) fn record(
    tx: &Transaction,
    task: i64,
    at: (&str, &str),
    failures: &[String],
    seq: i64,
    gate: bool,
) -> rusqlite::Result<()> {
    let (resource, head) = at;
    for failure in failures {
        tx.execute(
            "INSERT OR IGNORE INTO red_heads (task, resource, head_sha, failure, seq, counted)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![task, resource, head, failure, seq, !gate],
        )?;
    }
    Ok(())
}

/// Tells the task that owns the pull request of the check run `message`, the inbox entry `seq`,
/// of the red checks at its head once every check there completed: a wake for an asleep or ready
/// task, a reopen for a done one. A running one hears it as its turn ends (`settled`). A wait or
/// gate on the pull request decides instead. Returns the task it reopened.
pub(crate) fn heard(
    tx: &Transaction,
    trace: &Trace,
    seq: i64,
    message: &Message,
    factory: &Factory,
) -> rusqlite::Result<Option<i64>> {
    if message.kind != CHECKED {
        return Ok(None);
    }
    judge(tx, trace, seq, &message.data, factory)
}

/// Tells `task`, whose run just went to sleep, of the red heads of its pull requests that came
/// during its turn.
pub(crate) fn settled(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let made = tx
        .prepare(
            "SELECT resource FROM pull_requests WHERE task = ?1 AND state = 'open'
             UNION SELECT key FROM tasks WHERE id = ?1",
        )?
        .query_map([task], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for resource in made {
        let newest: Option<(i64, String)> = tx
            .query_row(NEWEST_CHECK, params![resource, CHECKED], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        if let Some((seq, data)) = newest {
            let data: Value = serde_json::from_str(&data).expect("inbox data is JSON");
            judge(tx, trace, seq, &data, factory)?;
        }
    }
    Ok(())
}

/// Judges the check run of the inbox entry `seq`, with `data`, again once its pull request's head
/// was read, and tells its owner as `heard` says. Returns the task it reopened.
pub(crate) fn again(
    tx: &Transaction,
    trace: &Trace,
    seq: i64,
    data: &Value,
) -> rusqlite::Result<Option<i64>> {
    judge(tx, trace, seq, data, trace.factory)
}

/// The newest check run of a pull request, by the expression of the index `inbox_by_pull`.
const NEWEST_CHECK: &str = "SELECT seq, data FROM inbox
   WHERE 'github:' || json_extract(data, '$.repo') || '#'
     || coalesce(json_extract(data, '$.pull_request'), json_extract(data, '$.issue')) = ?1
   AND type = ?2 ORDER BY seq DESC LIMIT 1";

/// A check's `field` on one line, without control characters and cut as news cuts it.
pub(crate) fn field<'a>(data: &'a Value, name: &str, none: &'a str) -> String {
    crate::news::plain(data[name].as_str().unwrap_or(none))
}

/// Judges the head of the check run `data`, the inbox entry `seq`, for the task that owns its
/// pull request, and tells it as `heard` says.
fn judge(
    tx: &Transaction,
    trace: &Trace,
    seq: i64,
    data: &Value,
    factory: &Factory,
) -> rusqlite::Result<Option<i64>> {
    let (Some(repo), Some(number), Some(head)) = (
        data["repo"].as_str(),
        data["pull_request"].as_u64(),
        data["head_sha"].as_str(),
    ) else {
        return Ok(None);
    };
    let failing = data["failing"].as_u64().unwrap_or_default() as usize;
    let cancelled = data["cancelled"].as_u64().unwrap_or_default();
    let pending = data["pending"].as_u64();
    let stalled = stalled(data);
    if !(stalled || pending == Some(0) && failing > 0) || data["open"] == false {
        return Ok(None);
    }
    let resource = route::pull_request(repo, number);
    let Some((task, state, pushed)) = owner(tx, &resource, head, factory)? else {
        return Ok(None);
    };
    // A head pushed from a fork is someone else's work, unless the task opened it from there or
    // pushed it.
    if data["head_repo"].as_str().is_some_and(|fork| fork != repo)
        && !pushed
        && !opened(tx, task, &resource)?
    {
        return Ok(None);
    }
    // A wait or gate that this event fired or a daemon's ask on a person took it, and an active
    // agent that subscribed hears every check already. A review or pull request wait hears no
    // check, so the owner still hears its red CI.
    let heard: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM waits WHERE task = ?1 AND inbox = ?3)
         OR EXISTS (SELECT 1 FROM subscriptions JOIN tasks ON tasks.id = subscriptions.task
           WHERE task = ?1 AND resource = ?2 AND chosen AND tasks.state != 'done')
         OR EXISTS (SELECT 1 FROM asks WHERE task = ?1 AND run IS NULL AND answer IS NULL
           AND withdrawn IS NULL)",
        params![task, resource, seq],
        |row| row.get(0),
    )?;
    if heard {
        return Ok(None);
    }
    let seen = seen_on(tx, &resource)?;
    // An open gate on the pull request decides, and so does a checks wait that can still fire on
    // this head: one pinned to no head, to this one, or to a push the intake has not seen yet.
    let pins = tx
        .prepare(
            "SELECT iif(daemon, NULL, head_sha) FROM waits WHERE task = ?1 AND resource = ?2
               AND kind = 'checks' AND fired IS NULL AND withdrawn IS NULL",
        )?
        .query_map(params![task, resource], |row| {
            row.get::<_, Option<String>>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if pins.iter().any(|pin| {
        pin.as_deref()
            .is_none_or(|pin| pin == head || !seen.iter().any(|event| event.head == pin))
    }) {
        return Ok(None);
    }
    if seen
        .iter()
        .any(|event| event.kind == PR_CLOSED && event.data["merged"] == true)
    {
        return Ok(None);
    }
    let latest: Option<String> = tx
        .query_row(
            "SELECT commit_sha FROM results WHERE task = ?1 AND commit_sha IS NOT NULL
             ORDER BY run DESC LIMIT 1",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    let earlier = match &latest {
        Some(commit) => earlier_commits(tx, task, commit, i64::MAX)?,
        None => BTreeSet::new(),
    };
    let late = |kind: &str, head: &str| {
        [CHECKED, CHECK_RUNS, CONFLICTED, CONFLICT_ENDED].contains(&kind) && earlier.contains(head)
    };
    // A read of the head can answer after the log learned a newer one, so the newest event other
    // than a read decides too.
    let moved = |event: Option<&crate::tools::Seen>| {
        event.is_none_or(|event| event.kind == PR_CLOSED || event.head != head)
    };
    let newest = seen.iter().find(|event| !late(&event.kind, &event.head));
    let logged = seen.iter().find(|event| {
        event.kind != crate::head_reads::HEAD_READ && !late(&event.kind, &event.head)
    });
    if moved(newest) || moved(logged) {
        return Ok(None);
    }
    // A later check event at the head that counts otherwise, such as a run that timed out once
    // its annotations were read, decides instead.
    if stalled
        && seen.iter().any(|event| {
            event.kind == CHECKED
                && event.head == head
                && event.seq > seq
                && !self::stalled(&event.data)
        })
    {
        return Ok(None);
    }
    let (red, failures) = match stalled {
        true => {
            let lone = cancelled_at(&seen, head);
            let names = cancel_names(&lone);
            (lone, names)
        }
        false => (
            red_at(&seen, head, i64::MAX),
            signature(&seen, head, i64::MAX),
        ),
    };
    // The other red or cancelled checks of the same poll follow this one.
    let counted = if stalled { cancelled as usize } else { failing };
    if red.is_empty() || red.len() < counted {
        return Ok(None);
    }
    if told(tx, task, &resource, head, &failures)? {
        return Ok(None);
    }
    let base = data["base_branch"].as_str().unwrap_or_default();
    if !stalled
        && let Base::Red { .. } = crate::red_base::judge(
            tx,
            factory,
            0,
            repo,
            base,
            &red_names(&seen, head, i64::MAX),
        )?
    {
        return Ok(None);
    }
    // A task that never ran reads its own instructions first: its first run carries the events.
    let ran: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM runs WHERE task = ?1)",
        [task],
        |row| row.get(0),
    )?;
    if !ran {
        record(tx, task, (&resource, head), &failures, seq, false)?;
        return Ok(None);
    }
    let wakes = match state.as_str() {
        "done" => reopenable(tx, task)?,
        "failed" | "dropped" | "running" => false,
        // A gate on another pull request of the task gives way to this one's red CI.
        "asleep" => crate::state::wakes_past_gates(tx, task, factory)?,
        _ => true,
    };
    if !wakes {
        return Ok(None);
    }
    // The pull request's head, read just now, decides whether this head is still the one to fix.
    let Some(read) = crate::head_reads::read(tx, &resource, (head, seq, 0), stalled)? else {
        return Ok(None);
    };
    // A check that still runs at the head is a new run, such as one a label started: the cancelled
    // checks are its old run's, and a rerun of them would cancel it.
    if stalled && read["running"].as_u64().is_some_and(|running| running > 0) {
        return Ok(None);
    }
    // A cancel is no fix that failed, so it never counts toward the breaker's streak.
    if stalled {
        let said = tell(
            tx,
            trace,
            task,
            (&resource, head),
            seq,
            &red,
            &state,
            Told::Cancelled,
        )?;
        record(tx, task, (&resource, head), &failures, seq, true)?;
        return Ok(said);
    }
    if let Some(before) = repeated(tx, task, &resource, head, &failures)? {
        if state == "done" {
            crate::tools::reopen_red(tx, trace, task, seq, &resource, None)?;
        }
        stop(tx, factory, task, &resource, (&before, head), &failures)?;
        record(tx, task, (&resource, head), &failures, seq, true)?;
        return Ok((state == "done").then_some(task));
    }
    let reopened = tell(
        tx,
        trace,
        task,
        (&resource, head),
        seq,
        &red,
        &state,
        Told::Red,
    )?;
    record(tx, task, (&resource, head), &failures, seq, false)?;
    Ok(reopened)
}

/// What the owner hears of a head: red checks, or cancelled ones that need a rerun.
#[derive(Clone, Copy, PartialEq)]
enum Told {
    Red,
    Cancelled,
}

/// `message`, a check run published as cancelled that an earlier event already published as timed
/// out, as when a restarted intake could not read its annotations: the run as timed out, failing
/// with that event's line, and its head's counts with it. Else none.
pub(crate) fn kept_timed_out(
    tx: &Transaction,
    message: &Message,
) -> rusqlite::Result<Option<Message>> {
    let data = &message.data;
    if message.kind != CHECKED || data["conclusion"] != "cancelled" {
        return Ok(None);
    }
    let Some(error) = tx
        .query_row(
            "SELECT json_extract(data, '$.error') FROM inbox
             WHERE type = ?1 AND json_extract(data, '$.github_id') = ?2
               AND json_extract(data, '$.head_sha') = ?3
               AND json_extract(data, '$.conclusion') = 'timed_out'
             ORDER BY seq DESC LIMIT 1",
            params![
                CHECKED,
                data["github_id"].as_i64(),
                data["head_sha"].as_str()
            ],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let count = |field: &str| data[field].as_u64().unwrap_or_default();
    let (pending, failing, cancelled) = (count("pending"), count("failing"), count("cancelled"));
    let mut kept = message.clone();
    kept.data["conclusion"] = serde_json::json!("timed_out");
    kept.data["error"] = serde_json::json!(error);
    kept.data["failing"] = serde_json::json!(failing + 1);
    kept.data["cancelled"] = serde_json::json!(cancelled.saturating_sub(1));
    // Lone cancels keep a head pending only while no check fails.
    let lone = if failing == 0 { cancelled } else { 0 };
    kept.data["pending"] = serde_json::json!(pending.saturating_sub(lone));
    Ok(Some(kept))
}

/// Whether only cancelled runs that no run replaced keep the head of the check event `data`
/// pending, with nothing failed: they need a rerun, not a fix.
pub(crate) fn stalled(data: &Value) -> bool {
    let cancelled = data["cancelled"].as_u64().unwrap_or_default();
    data["failing"].as_u64().unwrap_or_default() == 0
        && cancelled > 0
        && data["pending"].as_u64() == Some(cancelled)
}

/// The failures `red_heads` records for cancelled `checks`: one name per check, since two workflow
/// events can each run it.
pub(crate) fn cancel_names(checks: &[&crate::tools::Seen]) -> Vec<String> {
    let names: BTreeSet<String> = checks
        .iter()
        .map(|check| format!("{} (cancelled)", field(&check.data, "name", "-")))
        .collect();
    names.into_iter().collect()
}

/// What the owner hears of `checks` at `short` of `at`, cancelled with no run after them. A cancel
/// GitHub gave its reason for needs a rerun. One with no reason read may have run out of time, so
/// it is never told as no code failed.
pub(crate) fn cancelled_line(short: &str, at: &str, checks: &[&crate::tools::Seen]) -> String {
    let start = format!("checks at {short} of {at} were cancelled, and no run replaced them.");
    match checks.iter().all(|check| check.data["error"].is_string()) {
        true => format!(
            "{start} No code failed: unless a check still runs at {short}, as when a new run \
             started, rerun them at {short}, and change no code for them."
        ),
        false => format!(
            "{start} GitHub did not say why, and a job that runs out of time is cancelled too: \
             read their logs at {short} first, fix one that ran out of time, and rerun the others \
             unless a check still runs at {short}."
        ),
    }
}

/// The lines of `checks` that follow what the owner hears: each one's conclusion and link, and
/// the error line its CI wrote.
pub(crate) fn listed(checks: &[&crate::tools::Seen]) -> String {
    let mut lines = String::new();
    if checks.iter().any(|check| check.data["error"].is_string()) {
        lines = format!("\n{}", crate::tools::CHECK_LINES);
    }
    for check in checks {
        let line = format!(
            "- {} concluded {} {}",
            field(&check.data, "name", "-"),
            field(&check.data, "conclusion", "none"),
            field(&check.data, "url", ""),
        );
        lines = format!("{lines}\n{}", line.trim_end());
        if check.data["error"].is_string() {
            lines = format!("{lines}\n  {}", field(&check.data, "error", ""));
        }
    }
    lines
}

/// The line that tells an agent to check that `short`, the head it hears of, is still the head,
/// and to wait on the repair of red checks its pull request did not cause.
pub(crate) fn compare(short: &str, resource: &str) -> String {
    let (repo, number) = resource
        .trim_start_matches("github:")
        .rsplit_once('#')
        .unwrap_or_default();
    format!(
        "First compare {short} with the pull request's head (`gh pr view {number} -R {repo} \
         --json headRefOid`): when it moved, that head's checks decide, so rerun nothing at {short}. \
         {OUTSIDE}"
    )
}

/// What an agent does when its red checks come from outside its pull request.
const OUTSIDE: &str = "When code outside your pull request breaks these checks, such as a broken \
     base branch, send no result for it: call `wait` with `{\"type\": \"pull_request\", \"repo\": \
     ..., \"pull_request\": ...}` on the pull request that repairs it, and fix nothing here.";

/// Wakes or reopens `task`, in `state`, with the checks `checks` at `at`, the inbox entry `seq`.
/// Returns the task it reopened.
#[allow(clippy::too_many_arguments)]
fn tell(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    at: (&str, &str),
    seq: i64,
    checks: &[&crate::tools::Seen],
    state: &str,
    told: Told,
) -> rusqlite::Result<Option<i64>> {
    let (resource, head) = at;
    let place = crate::stack::place(tx, task, resource)?
        .map(|place| format!(" ({place})"))
        .unwrap_or_default();
    let short: String = head.chars().take(7).collect();
    let at = format!("{resource}{place}");
    let said = match told {
        Told::Red => format!("checks at {short} of {at} are red."),
        Told::Cancelled => cancelled_line(&short, &at, checks),
    };
    let said = format!("{said} {}{}", compare(&short, resource), listed(checks));
    let reopened = match state {
        "done" => {
            crate::tools::reopen_red(tx, trace, task, seq, resource, Some(&said))?;
            Some(task)
        }
        _ => {
            tx.execute(
                "UPDATE waits SET withdrawn = 1, withdrawn_reason = 'sibling-fired' WHERE task = ?1
                 AND daemon AND kind = 'checks' AND fired IS NULL AND withdrawn IS NULL",
                [task],
            )?;
            crate::tools::wake_on(tx, task, &format!("Red CI: {said}"), Some(seq))?;
            None
        }
    };
    Ok(reopened)
}

/// Whether `task` was told of every failure of `failures` at `head` of `resource`.
pub(crate) fn told(
    tx: &Transaction,
    task: i64,
    resource: &str,
    head: &str,
    failures: &[String],
) -> rusqlite::Result<bool> {
    let told: i64 = tx.query_row(
        "SELECT count(*) FROM red_heads WHERE task = ?1 AND resource = ?2 AND head_sha = ?3
           AND failure IN (SELECT value FROM json_each(?4))",
        params![
            task,
            resource,
            head,
            serde_json::to_string(failures).expect("failures serialize")
        ],
        |row| row.get(0),
    )?;
    Ok(told as usize == failures.len())
}

/// A head other than `head` that `task` was told of with no gate, in the streak a breaker's ask
/// has not ended, that failed exactly as `failures` do: the newest one.
fn repeated(
    tx: &Transaction,
    task: i64,
    resource: &str,
    head: &str,
    failures: &[String],
) -> rusqlite::Result<Option<String>> {
    let told = tx
        .prepare(
            "SELECT head_sha, failure FROM red_heads WHERE task = ?1 AND resource = ?2 AND counted
               AND head_sha != ?3 ORDER BY seq DESC, failure",
        )?
        .query_map(params![task, resource, head], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut heads: Vec<(String, Vec<String>)> = Vec::new();
    for (sha, failure) in told {
        match heads.iter_mut().find(|(seen, _)| *seen == sha) {
            Some((_, failed)) => failed.push(failure),
            None => heads.push((sha, vec![failure])),
        }
    }
    Ok(heads.into_iter().find_map(|(sha, mut failed)| {
        failed.sort();
        (failed == failures).then_some(sha)
    }))
}

/// Asks a person instead of telling `task` again of `failures`, which failed on `resource` at
/// `at.1` as at the head `at.0` before it.
fn stop(
    tx: &Transaction,
    factory: &Factory,
    task: i64,
    resource: &str,
    at: (&str, &str),
    failures: &[String],
) -> rusqlite::Result<()> {
    let short = |sha: &str| sha.chars().take(7).collect::<String>();
    let (before, head) = at;
    let failed = crate::judge::cut(&failures.join("\n"), 2_000);
    let question = format!(
        "The worker's fix at {} failed the same checks as {} before it. What should the worker \
         do?",
        short(head),
        short(before),
    );
    let question = crate::tools::ci_question(tx, task, head, &question, &failed)?;
    let name = format!("ci-fix-exhausted-{task}-{}", short(head));
    let title = crate::judge::cut(&format!("ci-fix-exhausted: {}", failures.join(", ")), 120);
    let ask = crate::breaker::Ask {
        task,
        run: None,
        resource: Some(resource),
        name: &name,
        question: &question,
        title: &title,
    };
    let stopped = crate::breaker::Loop::Repeated {
        reason: "ci-fix-exhausted",
        signature: failures,
        attempts: [before, head],
    };
    crate::breaker::stop(tx, factory, &ask, stopped)
}

/// The task a red check at `head` of `resource` reaches, with its state and whether it pushed
/// `head`: the newest that made or took over the pull request, by its row in `pull_requests`,
/// active first, while that row reads it open. A task that handed its work over is replaced by
/// the task that took it up, active first. With no such row, it is the newest task, active first,
/// that holds the pull request by its key or a checks or review wait and named `head` in a result
/// of a step that may push: one whose effect is irreversible in the task's workflow.
fn owner(
    tx: &Transaction,
    resource: &str,
    head: &str,
    factory: &Factory,
) -> rusqlite::Result<Option<(i64, String, bool)>> {
    let owner: Option<(i64, String)> = tx
        .query_row(
            "SELECT tasks.id, tasks.state FROM pull_requests JOIN tasks ON tasks.id = pull_requests.task
             WHERE pull_requests.resource = ?1 AND pull_requests.state = 'open'
             ORDER BY tasks.state NOT IN ('done', 'failed', 'dropped') DESC, tasks.id DESC LIMIT 1",
            [resource],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((task, state)) = owner else {
        let named = tx
            .prepare(
                "SELECT tasks.id, tasks.state, tasks.workflow, results.step FROM tasks
                 JOIN results ON results.task = tasks.id
                 WHERE results.commit_sha = ?2 AND (tasks.key = ?1 OR EXISTS (SELECT 1 FROM waits
                   WHERE waits.task = tasks.id AND waits.resource = ?1 AND waits.kind IN ('checks', 'review')))
                 ORDER BY tasks.state NOT IN ('done', 'failed', 'dropped') DESC, tasks.id DESC",
            )?
            .query_map(params![resource, head], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // A step that reads or reviews may name the commit it read: only one that may push did.
        return Ok(named.into_iter().find_map(|(task, state, workflow, step)| {
            crate::adopt::pushes(factory, &workflow, &step).then_some((task, state, true))
        }));
    };
    if state != "dropped" {
        return Ok(Some((task, state, false)));
    }
    let taker = tx
        .query_row(
            "SELECT tasks.id, tasks.state FROM relations JOIN tasks ON tasks.id = relations.task
             WHERE relations.kind = 'takes-up' AND relations.other = ?1
             AND tasks.state NOT IN ('failed', 'dropped')
             ORDER BY tasks.state != 'done' DESC, tasks.id DESC LIMIT 1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(taker
        .or(Some((task, state)))
        .map(|(task, state)| (task, state, false)))
}

/// Whether `task` opened `resource` itself, with `open-pr`.
fn opened(tx: &Transaction, task: i64, resource: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM actions WHERE task = ?1 AND pull_request = ?2
           AND status = 'opened')",
        params![task, resource],
        |row| row.get(0),
    )
}

/// Whether the done `task` may reopen: no active task shares its key and none of its pull
/// requests merged, as for feedback.
fn reopenable(tx: &Transaction, task: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM tasks AS other JOIN tasks ON tasks.id = ?1
           WHERE other.key = tasks.key AND other.state NOT IN ('done', 'failed', 'dropped'))
         AND NOT EXISTS (SELECT 1 FROM pull_requests WHERE task = ?1 AND state = 'merged')",
        [task],
        |row| row.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn factory() -> Factory {
        let dir = std::env::temp_dir().join(format!("priory-red-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("agents")).unwrap();
        std::fs::write(
            dir.join("agents/implementer.md"),
            "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\nWork.\n",
        )
        .unwrap();
        std::fs::write(dir.join("factory.toml"), "name = \"demo\"\n").unwrap();
        std::fs::create_dir_all(dir.join("workflows")).unwrap();
        std::fs::write(
            dir.join("workflows/build.toml"),
            "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\nagent = \"implementer\"\nprompt = \"Do it.\"\neffect = \"reversible\"\nnext = { passed = \"done\", failed = \"stop\" }\n",
        )
        .unwrap();
        let factory = priory_factory::factory::load(&dir).0;
        std::fs::remove_dir_all(&dir).unwrap();
        factory
    }

    #[test]
    fn a_conflict_about_an_earlier_commit_after_a_red_check_still_wakes_the_owner() {
        let factory = factory();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let pull = |kind: &str, head: &str, extra: &str| {
            format!(
                "('{kind}-{head}', '{kind}', 'o/n#7', '2026-12-23T10:00:00Z', '{{\"repo\":\"o/n\",\"pull_request\":7,\
                 \"head_sha\":\"{head}\",\"base_branch\":\"main\"{extra}}}', '[]', 'kept')"
            )
        };
        let mut db = crate::state::memory();
        db.execute_batch(&format!(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, branch)
             VALUES ('cli:a', 'build', 'implement', 'asleep', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'priory/1');
             INSERT INTO runs (task, step, agent, tmux, session, transcript, ended) VALUES
               (1, 'implement', 'implementer', 'priory-1', 's1', '/t/s1.jsonl', '2026-12-23T09:00:00Z'),
               (1, 'implement', 'implementer', 'priory-1', 's2', '/t/s2.jsonl', '2026-12-23T09:30:00Z');
             INSERT INTO results (run, task, step, outcome, summary, commit_sha) VALUES
               (1, 1, 'implement', 'passed', 'first', 'aaa'),
               (2, 1, 'implement', 'passed', 'fix', 'bbb');
             INSERT INTO pull_requests (task, resource, branch, base)
               VALUES (1, 'github:o/n#7', 'priory/1', 'main');
             INSERT INTO inbox (id, type, subject, time, data, links, outcome) VALUES {}, {}, {};",
            pull(
                CHECKED,
                "bbb",
                ",\"name\":\"test\",\"conclusion\":\"failure\",\"github_id\":1,\
                 \"pending\":0,\"failing\":1"
            ),
            pull(CONFLICTED, "aaa", ",\"base_sha\":\"ccc\""),
            // GitHub read `bbb` as the pull request's head after the red check.
            pull(crate::head_reads::HEAD_READ, "bbb", ",\"red_head\":\"bbb\""),
        ))
        .unwrap();
        let tx = db.transaction().unwrap();

        settled(&tx, &trace, 1, &factory).unwrap();

        let woke: String = tx
            .query_row("SELECT text FROM outbox WHERE task = 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert!(
            crate::state::unmarked(&woke)
                .starts_with("Red CI: checks at bbb of github:o/n#7 are red."),
            "{woke}"
        );
    }

    #[test]
    fn the_newest_check_of_a_pull_request_seeks_the_pull_request_index() {
        let db = crate::state::memory();
        let plan: Vec<String> = db
            .prepare(&format!("EXPLAIN QUERY PLAN {NEWEST_CHECK}"))
            .unwrap()
            .query_map(params!["github:owner/repo#7", CHECKED], |row| row.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|step| step.contains("USING INDEX inbox_by_pull ")),
            "{plan:?}"
        );
    }
}
