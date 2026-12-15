use herdr_bus::Message;
use rusqlite::{OptionalExtension, Transaction, params};

const STATE_CHANGED: &str = "linear.issue.state_changed";

/// The Linear state types that close an issue.
const CLOSING: [&str; 2] = ["completed", "canceled"];

/// Ties the new task `id` to the Linear issue its key or its request's `issue` names, and drops it
/// when the newest state change the inbox holds for that issue closed it. The change that requested
/// the task, as a trigger on Done does, drops nothing.
pub(crate) fn created(
    tx: &Transaction,
    id: i64,
    key: &str,
    issue: Option<&str>,
    source: &str,
    time: i64,
) -> rusqlite::Result<()> {
    let resource = match issue {
        Some(issue) => format!("linear:{issue}"),
        None if key.starts_with("linear:") => key.to_owned(),
        None => return Ok(()),
    };
    if issue.is_some() {
        tx.execute(
            "INSERT INTO issue_links (task, resource) VALUES (?1, ?2)",
            params![id, resource],
        )?;
        // Its issue's comments and state changes reach it, as they reach a task keyed on it.
        tx.execute(
            "INSERT OR IGNORE INTO subscriptions (task, resource, created) VALUES (?1, ?2,
               min(strftime('%Y-%m-%dT%H:%M:%SZ', ?3, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now')))",
            params![id, resource, time],
        )?;
    }
    let newest: Option<(String, Option<String>, Option<String>)> = tx
        .query_row(
            "SELECT id, json_extract(data, '$.to'), json_extract(data, '$.to_type') FROM inbox
             WHERE 'linear:' || json_extract(data, '$.issue') = ?1 AND type = ?2
             ORDER BY seq DESC LIMIT 1",
            params![resource, STATE_CHANGED],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((event, Some(to), Some(to_type))) = newest else {
        return Ok(());
    };
    if event == source || !CLOSING.contains(&to_type.as_str()) {
        return Ok(());
    }
    let issue = resource.trim_start_matches("linear:");
    let why = format!("dropped: its issue {issue} was already {to}");
    crate::tools::cancel(tx, id, &why).map(drop)
}

/// Drops each active task tied to the Linear issue of `message`, a state change to a completed or
/// canceled state, as `priory cancel` does. A running task hears it as news during its turn instead
/// (see `news`). A task that opened or waits on a pull request stays: a merge moves its issue to
/// Done, and a cancel fires its checks gate, so its agent closes what it opened. Returns the tmux
/// session of each run it ended.
pub(crate) fn closed(tx: &Transaction, message: &Message) -> rusqlite::Result<Vec<String>> {
    let data = &message.data;
    let to_type = data["to_type"].as_str().unwrap_or_default();
    let (Some(issue), Some(to)) = (data["issue"].as_str(), data["to"].as_str()) else {
        return Ok(Vec::new());
    };
    if message.kind != STATE_CHANGED || !CLOSING.contains(&to_type) {
        return Ok(Vec::new());
    }
    let tied: Vec<i64> = tx
        .prepare(
            "SELECT id FROM tasks WHERE state NOT IN ('done', 'failed', 'dropped', 'running')
             AND (key = ?1 OR id IN (SELECT task FROM issue_links WHERE resource = ?1))
             AND NOT EXISTS (SELECT 1 FROM pull_requests WHERE task = tasks.id)
             AND NOT EXISTS (SELECT 1 FROM owns WHERE task = tasks.id
               AND resource GLOB 'github:*#*' AND resource != tasks.key)
             ORDER BY id",
        )?
        .query_map([format!("linear:{issue}")], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let why = format!("dropped: its issue {issue} moved to {to}");
    let mut kill = Vec::new();
    for task in tied {
        kill.extend(crate::tools::cancel(tx, task, &why)?);
    }
    Ok(kill)
}
