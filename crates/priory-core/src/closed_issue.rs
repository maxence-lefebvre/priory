use herdr_bus::Message;
use rusqlite::{OptionalExtension, Transaction, params};

const STATE_CHANGED: &str = "linear.issue.state_changed";

/// The Linear state types that close an issue.
const CLOSING: [&str; 2] = ["completed", "canceled"];

/// Ties the new task `id` to the Linear issue its request's `issue` names. When a person `asked`
/// for it from the CLI, drops it when the issue's newest recorded state change, by Linear time,
/// closed it before `time`, the request's: the person asked about an issue already closed. A close
/// after the request, as a runner that re-creates a moved task sees, is left to `closed`.
pub(crate) fn created(
    tx: &Transaction,
    id: i64,
    issue: Option<&str>,
    asked: bool,
    time: jiff::Timestamp,
) -> rusqlite::Result<()> {
    let Some(issue) = issue else {
        return Ok(());
    };
    let resource = format!("linear:{issue}");
    tx.execute(
        "INSERT INTO issue_links (task, resource) VALUES (?1, ?2)",
        params![id, resource],
    )?;
    // Its issue's comments and state changes reach it, as they reach a task keyed on it.
    tx.execute(
        "INSERT OR IGNORE INTO subscriptions (task, resource, created) VALUES (?1, ?2,
           min(strftime('%Y-%m-%dT%H:%M:%SZ', ?3, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now')))",
        params![id, resource, time.as_second()],
    )?;
    if !asked {
        return Ok(());
    }
    // An unreadable time compares as NULL, which neither drops nor fails the request.
    let newest: Option<(Option<String>, Option<String>, Option<bool>)> = tx
        .query_row(
            "SELECT json_extract(data, '$.to'), json_extract(data, '$.to_type'),
               julianday(json_extract(data, '$.time')) < julianday(?3)
             FROM inbox WHERE json_extract(data, '$.issue') = ?1 AND type = ?2
             ORDER BY julianday(json_extract(data, '$.time')) DESC, seq DESC LIMIT 1",
            params![issue, STATE_CHANGED, time.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((Some(to), Some(to_type), Some(true))) = newest else {
        return Ok(());
    };
    if !CLOSING.contains(&to_type.as_str()) {
        return Ok(());
    }
    let why = format!("dropped: its issue {issue} was already {to}");
    crate::tools::cancel(tx, id, &why).map(drop)
}

/// Drops each parked task tied to the Linear issue of `message`, a state change to a completed or
/// canceled state, as `priory cancel` does. It acts only on a change the intake saw happen, not on
/// a baseline, and only when no recorded change of the issue is newer by Linear time. A running
/// task hears it as news during its turn instead (see `news`); `tied` lists the other tasks that
/// stay. A duplicate of an issue that another active task is tied to drops nothing: the two tasks
/// agree which continues. Returns the tmux session of each run it ended.
pub(crate) fn closed(tx: &Transaction, message: &Message) -> rusqlite::Result<Vec<String>> {
    let data = &message.data;
    let to_type = data["to_type"].as_str().unwrap_or_default();
    let (Some(issue), Some(to)) = (data["issue"].as_str(), data["to"].as_str()) else {
        return Ok(Vec::new());
    };
    if message.kind != STATE_CHANGED || !CLOSING.contains(&to_type) || data["baseline"] == true {
        return Ok(Vec::new());
    }
    // A missing or malformed time cannot show the close is current, so it drops nothing.
    let newer: bool = tx.query_row(
        "SELECT julianday(?4) IS NULL OR EXISTS (SELECT 1 FROM inbox WHERE type = ?1 AND id != ?2
           AND json_extract(data, '$.issue') = ?3 AND json_extract(data, '$.baseline') IS NOT 1
           AND julianday(json_extract(data, '$.time')) > julianday(?4))",
        params![
            STATE_CHANGED,
            message.id.to_string(),
            issue,
            data["time"].as_str().unwrap_or_default()
        ],
        |row| row.get(0),
    )?;
    if newer {
        return Ok(Vec::new());
    }
    if let Some(original) = data["duplicate_of"].as_str()
        && !tied(tx, original, None)?.is_empty()
    {
        return Ok(Vec::new());
    }
    let tied = tied(tx, issue, Some(&message.id.to_string()))?;
    let why = format!("dropped: its issue {issue} moved to {to}");
    let mut kill = Vec::new();
    for task in tied {
        kill.extend(crate::tools::cancel(tx, task, &why)?);
    }
    Ok(kill)
}

/// The active tasks tied to the Linear issue `issue`. With `event`, the id of the change that
/// closed it, only those it may drop: not running, with no wait on the issue open or fired by that
/// event, no claim on the issue beyond their key, and no pull request they opened, wait on or are
/// keyed on. A branch keeps a task only when the inbox saw a pull request from it that it has not
/// seen closed, since every run claims its branch before it pushes. A task that a close of the
/// same issue requested stays too.
fn tied(tx: &Transaction, issue: &str, event: Option<&str>) -> rusqlite::Result<Vec<i64>> {
    tx.prepare(
        "SELECT id FROM tasks WHERE state NOT IN ('done', 'failed', 'dropped')
         AND (key = ?1 OR id IN (SELECT task FROM issue_links WHERE resource = ?1))
         AND (?2 IS NULL OR (state != 'running'
           AND NOT EXISTS (SELECT 1 FROM pull_requests WHERE task = tasks.id)
           AND NOT EXISTS (SELECT 1 FROM waits WHERE task = tasks.id AND resource = ?1
             AND ((fired IS NULL AND withdrawn IS NULL)
               OR inbox = (SELECT seq FROM inbox WHERE id = ?2)))
           AND NOT EXISTS (SELECT 1 FROM owns WHERE task = tasks.id AND (
             (resource = ?1 AND resource != tasks.key)
             OR (resource GLOB 'github:*@*' AND EXISTS (SELECT 1 FROM inbox opened
               WHERE opened.type GLOB 'github.pull_request*'
                 AND 'github:' || json_extract(opened.data, '$.repo') || '@'
                   || json_extract(opened.data, '$.head_branch') = resource
                 AND NOT EXISTS (SELECT 1 FROM inbox shut
                   WHERE shut.type = 'github.pull_request.closed'
                     AND json_extract(shut.data, '$.repo') = json_extract(opened.data, '$.repo')
                     AND json_extract(shut.data, '$.pull_request')
                       = json_extract(opened.data, '$.pull_request'))))
             OR (resource GLOB 'github:*#*' AND (resource != tasks.key
               OR EXISTS (SELECT 1 FROM inbox WHERE type GLOB 'github.pull_request*'
                 AND 'github:' || json_extract(data, '$.repo') || '#'
                   || json_extract(data, '$.pull_request') = tasks.key)))))
           AND NOT EXISTS (SELECT 1 FROM inbox WHERE id = tasks.source AND type = ?3
             AND 'linear:' || json_extract(data, '$.issue') = ?1
             AND json_extract(data, '$.to_type') IN ('completed', 'canceled'))))
         ORDER BY id",
    )?
    .query_map(
        params![format!("linear:{issue}"), event, STATE_CHANGED],
        |row| row.get(0),
    )?
    .collect()
}
