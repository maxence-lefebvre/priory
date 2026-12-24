use crate::tools::Call;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

/// Subscribes `task` to `resource`: the task owns it until it closes, the task retires, or
/// `unsubscribe`. Refused while another active task owns it; a done task's subscription yields.
/// With `expected`, refused once the state moved past that revision, as `--expected`.
pub fn subscribe(
    db: &mut Connection,
    task: i64,
    resource: &str,
    expected: Option<i64>,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Err(stale) = crate::state::expect_revision(&tx, expected) {
        return Ok(Err(stale));
    }
    let state: Option<String> = tx
        .query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })
        .optional()?;
    let refused = match state.as_deref() {
        None => Some(format!("no task {task}")),
        Some(state @ ("failed" | "dropped")) => Some(format!(
            "task {task} is {state}: a retired task subscribes to nothing"
        )),
        Some(_) => crate::state::taken(&tx, task, resource, false)?,
    };
    if let Some(refused) = refused {
        return Ok(Err(refused));
    }
    // Chosen, the task's own key carries every event, as the automatic subscription to it does not.
    tx.execute(
        "INSERT INTO subscriptions (task, resource, chosen) VALUES (?1, ?2, 1)
         ON CONFLICT (task, resource) DO UPDATE SET chosen = 1",
        params![task, resource],
    )?;
    if state.as_deref() != Some("done") {
        tx.execute(
            "DELETE FROM subscriptions WHERE resource = ?2 AND task != ?1
             AND task IN (SELECT id FROM tasks WHERE state = 'done')",
            params![task, resource],
        )?;
    }
    tx.commit()?;
    Ok(Ok(format!("task {task} subscribes to {resource}")))
}

/// `POST /api/subscribe` on the daemon's socket: `{"subscribe": {"task", "resource", "expected"}}`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub subscribe: Request,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub task: i64,
    pub resource: String,
    /// The state's revision the client showed, as `--expected`: a newer state refuses it.
    pub expected: Option<i64>,
}

/// Subscribes as `priory subscribe` does, once the state is still at the revision the client showed.
pub fn apply(db: &mut Connection, request: &Request) -> rusqlite::Result<Result<String, String>> {
    subscribe(db, request.task, &request.resource, request.expected)
}

/// `POST /api/unsubscribe` on the daemon's socket: `{"unsubscribe": {"task", "resource"}}`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndLine {
    pub unsubscribe: End,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct End {
    pub task: i64,
    pub resource: String,
}

/// Ends `task`'s subscription to `resource`. What it owns otherwise, such as its key, a pull
/// request it opened or one it waited on, it still owns.
pub fn unsubscribe(
    db: &mut Connection,
    task: i64,
    resource: &str,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut ended = 0;
    for table in ["subscriptions", "closed_subscriptions"] {
        ended += tx.execute(
            &format!("DELETE FROM {table} WHERE task = ?1 AND resource = ?2"),
            params![task, resource],
        )?;
    }
    if ended == 0 {
        return Ok(Err(format!("task {task} does not subscribe to {resource}")));
    }
    tx.commit()?;
    Ok(Ok(format!("task {task} unsubscribed from {resource}")))
}

/// The `subscribe` and `unsubscribe` tools. They skip `tools::call`, since they do not end the
/// turn: they stay open after an ask, a wait or a result, and withdraw nothing.
pub(crate) fn tool(db: &mut Connection, call: &Call) -> rusqlite::Result<Result<String, String>> {
    let task = db
        .query_row(
            "SELECT task FROM runs WHERE ended IS NULL AND session = ?1",
            [&call.session],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    let Some(task) = task else {
        return Ok(Err(format!("no live run has session {}", call.session)));
    };
    let resource = match crate::tools::resource(&call.arguments["on"]) {
        Ok(resource) => resource,
        Err(error) => return Ok(Err(error)),
    };
    match call.tool.as_str() {
        "subscribe" => subscribe(db, task, &resource, None),
        _ => unsubscribe(db, task, &resource),
    }
}

/// `resource`, as `priory subscribe` takes it, in the form events name it: a pull request or
/// issue, a Linear issue or a Slack thread. `None` for anything else.
pub fn resource(resource: &str) -> Option<String> {
    if let Some(pull) = resource.strip_prefix("github:") {
        let (repo, number) = pull.rsplit_once('#')?;
        let number = number.parse().ok()?;
        return repo
            .contains('/')
            .then(|| crate::route::pull_request(repo, number));
    }
    let named = match resource.split_once(':')? {
        ("linear", issue) => !issue.is_empty(),
        ("slack", thread) => thread
            .split_once(':')
            .is_some_and(|(channel, ts)| !channel.is_empty() && !ts.is_empty()),
        _ => false,
    };
    named.then(|| resource.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsubscribe_ends_a_subscription_a_close_ended_so_its_feedback_reaches_the_task_no_more() {
        let mut db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source, changed)
             VALUES ('github:o/n#1', 'w', 'done', 'done', 't', 's',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 day'));
             INSERT INTO closed_subscriptions (task, resource, created)
             VALUES (1, 'github:o/n#11', '2026-11-26T10:00:00Z');
             INSERT INTO inbox (id, type, subject, time, data, links, outcome)
             VALUES ('close-11', 'github.pull_request.closed', 'o/n#11', '2026-11-26T10:00:00Z',
               '{\"repo\":\"o/n\",\"pull_request\":11,\"merged\":true}', '[]', 'kept');",
        )
        .unwrap();
        let closed = |db: &Connection| {
            crate::state::watched(db)
                .unwrap()
                .into_iter()
                .filter(|(_, _, rank)| *rank == 3)
                .count()
        };
        assert_eq!(closed(&db), 1);

        let unsubscribed = unsubscribe(&mut db, 1, "github:o/n#11").unwrap();

        assert_eq!(
            unsubscribed,
            Ok("task 1 unsubscribed from github:o/n#11".to_owned())
        );
        assert_eq!(closed(&db), 0);
    }
}
