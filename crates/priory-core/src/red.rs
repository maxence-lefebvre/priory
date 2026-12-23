//! A red check at the head of an open pull request reaches the task that owns it with no wait,
//! once per head and failure, judged by the checks gate's rules (docs/daemon/waits.md#red-checks-with-no-wait).

use crate::red_base::Base;
use crate::route;
use crate::tools::{earlier_commits, pull_events, red_at, red_names, signature};
use crate::trace::Trace;
use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{CHECK_RUNS, CHECKED, PR_CLOSED};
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
    let newest = tx
        .prepare(
            "SELECT max(inbox.seq), inbox.data FROM inbox JOIN (
               SELECT resource FROM pull_requests WHERE task = ?1
               UNION SELECT resource FROM subscriptions WHERE task = ?1
               UNION SELECT resource FROM owns WHERE task = ?1) AS held
             ON held.resource = 'github:' || json_extract(inbox.data, '$.repo') || '#'
               || json_extract(inbox.data, '$.pull_request')
             WHERE inbox.type = ?2 GROUP BY held.resource",
        )?
        .query_map(params![task, CHECKED], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (seq, data) in newest {
        let data: Value = serde_json::from_str(&data).expect("inbox data is JSON");
        judge(tx, trace, seq, &data, factory)?;
    }
    Ok(())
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
    if data["pending"].as_u64() != Some(0) || failing == 0 {
        return Ok(None);
    }
    // A check of a merge commit, or of a pull request read as closed, is no work for the task.
    if data["open"] == false {
        return Ok(None);
    }
    let resource = route::pull_request(repo, number);
    let Some((task, state)) = owner(tx, &resource)? else {
        return Ok(None);
    };
    // An open wait or gate decides, a wait or gate that this event fired or a daemon's ask on a
    // person took it, and an agent that subscribed hears every check already.
    let heard: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM waits WHERE task = ?1 AND (resource = ?2
           AND fired IS NULL AND withdrawn IS NULL OR inbox = ?3))
         OR EXISTS (SELECT 1 FROM subscriptions WHERE task = ?1 AND resource = ?2 AND chosen)
         OR EXISTS (SELECT 1 FROM asks WHERE task = ?1 AND run IS NULL AND answer IS NULL
           AND withdrawn IS NULL)",
        params![task, resource, seq],
        |row| row.get(0),
    )?;
    if heard {
        return Ok(None);
    }
    let seen = pull_events(tx, &resource)?;
    let latest: Option<String> = tx
        .query_row(
            "SELECT commit_sha FROM results WHERE task = ?1 AND commit_sha IS NOT NULL
             ORDER BY run DESC LIMIT 1",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    let earlier = match &latest {
        Some(commit) => earlier_commits(tx, task, commit)?,
        None => BTreeSet::new(),
    };
    let late =
        |kind: &str, head: &str| [CHECKED, CHECK_RUNS].contains(&kind) && earlier.contains(head);
    let newest = seen.iter().find(|event| !late(&event.kind, &event.head));
    if newest.is_none_or(|event| event.kind == PR_CLOSED || event.head != head) {
        return Ok(None);
    }
    let red = red_at(&seen, head, i64::MAX);
    // The other red checks of the same poll follow this one.
    if red.is_empty() || red.len() < failing {
        return Ok(None);
    }
    let failures = signature(&seen, head, i64::MAX);
    let told: i64 = tx.query_row(
        "SELECT count(*) FROM red_heads WHERE task = ?1 AND resource = ?2 AND head_sha = ?3
           AND failure IN (SELECT value FROM json_each(?4))",
        params![
            task,
            resource,
            head,
            serde_json::to_string(&failures).expect("failures serialize")
        ],
        |row| row.get(0),
    )?;
    if told as usize == failures.len() {
        return Ok(None);
    }
    let base = data["base_branch"].as_str().unwrap_or_default();
    if let Base::Red(_) =
        crate::red_base::judge(tx, 0, repo, base, &red_names(&seen, head, i64::MAX))?
    {
        return Ok(None);
    }
    let place = crate::stack::place(tx, task, &resource)?
        .map(|place| format!(" ({place})"))
        .unwrap_or_default();
    let short: String = head.chars().take(7).collect();
    let mut said = format!("checks at {short} of {resource}{place} are red:");
    for check in &red {
        let url = check.data["url"].as_str().unwrap_or_default();
        said = format!(
            "{said}\n- {} concluded {} {url}",
            check.data["name"].as_str().unwrap_or("-"),
            check.data["conclusion"].as_str().unwrap_or("none"),
        );
        said = said.trim_end().to_owned();
    }
    let reopened = match state.as_str() {
        "done" if reopenable(tx, task)? => {
            crate::tools::reopen_red(tx, trace, task, seq, &resource, &said)?;
            Some(task)
        }
        "done" | "failed" | "dropped" | "running" => return Ok(None),
        "asleep" if !crate::state::wakes(tx, task, factory)? => return Ok(None),
        _ => {
            crate::tools::wake_on(tx, task, &format!("Red CI: {said}"), Some(seq))?;
            None
        }
    };
    record(tx, task, (&resource, head), &failures, seq, false)?;
    Ok(reopened)
}

/// The task a red check on `resource` reaches, with its state: the newest that owns it as its
/// key, its pull request, a subscription, or a checks or review wait, active first. A task that
/// handed its work over is replaced by the active task that took it up.
fn owner(tx: &Transaction, resource: &str) -> rusqlite::Result<Option<(i64, String)>> {
    let owner: Option<(i64, String)> = tx
        .query_row(
            "SELECT id, state FROM tasks WHERE key = ?1
               OR id IN (SELECT task FROM pull_requests WHERE resource = ?1)
               OR id IN (SELECT task FROM subscriptions WHERE resource = ?1)
               OR id IN (SELECT task FROM waits WHERE resource = ?1 AND kind IN ('checks', 'review'))
             ORDER BY state NOT IN ('done', 'failed', 'dropped') DESC, id DESC LIMIT 1",
            [resource],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((task, state)) = owner else {
        return Ok(None);
    };
    if state != "dropped" {
        return Ok(Some((task, state)));
    }
    let taker = tx
        .query_row(
            "SELECT tasks.id, tasks.state FROM relations JOIN tasks ON tasks.id = relations.task
             WHERE relations.kind = 'takes-up' AND relations.other = ?1
             AND tasks.state NOT IN ('done', 'failed', 'dropped') ORDER BY tasks.id DESC LIMIT 1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(taker.or(Some((task, state))))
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
