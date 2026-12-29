use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// One pull request of a task's stack, as `pull_requests` stores it.
#[derive(Debug, Clone)]
pub(crate) struct Pull {
    pub resource: String,
    pub branch: String,
    pub base: String,
    pub state: String,
}

impl Pull {
    /// `58`, from `github:owner/name#58`.
    pub fn number(&self) -> &str {
        self.resource
            .rsplit_once('#')
            .map_or("", |(_, number)| number)
    }

    pub fn json(&self) -> Value {
        json!({
            "pull_request": self.resource,
            "number": self.number().parse::<u64>().ok(),
            "branch": self.branch,
            "base": self.base,
            "state": self.state,
        })
    }
}

/// The pull requests `task` opened or claimed, bottom first: each one's base is the branch of the
/// one before it. A chain that a retarget broke follows the one below it, in the order they were
/// added.
pub(crate) fn of(db: &Connection, task: i64) -> rusqlite::Result<Vec<Pull>> {
    Ok(of_tasks(db, &[task])?.remove(&task).unwrap_or_default())
}

/// [`of`] for each task of `tasks` that has a pull request, from one read.
pub(crate) fn of_tasks(
    db: &Connection,
    tasks: &[i64],
) -> rusqlite::Result<BTreeMap<i64, Vec<Pull>>> {
    let mut by_task: BTreeMap<i64, Vec<Pull>> = BTreeMap::new();
    let rows = db
        .prepare_cached(
            "SELECT task, resource, branch, base, state FROM pull_requests
             WHERE task IN (SELECT value FROM json_each(?1)) ORDER BY created, rowid",
        )?
        .query_map([json!(tasks).to_string()], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                Pull {
                    resource: row.get(1)?,
                    branch: row.get(2)?,
                    base: row.get(3)?,
                    state: row.get(4)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (task, pull) in rows {
        by_task.entry(task).or_default().push(pull);
    }
    Ok(by_task
        .into_iter()
        .map(|(task, pulls)| (task, stacked(pulls)))
        .collect())
}

/// `left` bottom first, each one's base the branch of the one before it.
fn stacked(mut left: Vec<Pull>) -> Vec<Pull> {
    let mut stack: Vec<Pull> = Vec::with_capacity(left.len());
    while !left.is_empty() {
        // The next one sits on the last one placed, else it starts a chain of its own.
        let next = stack
            .last()
            .and_then(|below| left.iter().position(|pull| pull.base == below.branch))
            .or_else(|| {
                left.iter()
                    .position(|pull| !left.iter().any(|other| other.branch == pull.base))
            })
            .unwrap_or(0);
        stack.push(left.remove(next));
    }
    stack
}

/// The stack of `task` as JSON, bottom first.
pub(crate) fn json(db: &Connection, task: i64) -> rusqlite::Result<Value> {
    Ok(of(db, task)?.iter().map(Pull::json).collect())
}

/// Where `resource` sits in the stack of `task`, as `#58, 2 of 3`; none outside a stack of two or
/// more.
pub(crate) fn place(
    db: &Connection,
    task: i64,
    resource: &str,
) -> rusqlite::Result<Option<String>> {
    let stack = of(db, task)?;
    let at = stack.iter().position(|pull| pull.resource == resource);
    Ok(at
        .filter(|_| stack.len() > 1)
        .map(|at| format!("#{}, {} of {}", stack[at].number(), at + 1, stack.len())))
}

/// Makes `resource` the pull request of `branch` in the stack of `task`: one that replaced a closed
/// pull request of that branch takes its place, and a reopened one is open again.
pub(crate) fn record(
    tx: &rusqlite::Transaction,
    task: i64,
    resource: &str,
    branch: &str,
    base: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM pull_requests WHERE task = ?1 AND branch = ?3 AND resource != ?2",
        params![task, resource, branch],
    )?;
    tx.execute(
        "INSERT INTO pull_requests (task, resource, branch, base) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (task, resource) DO UPDATE SET branch = ?3, base = ?4, state = 'open'",
        params![task, resource, branch, base],
    )?;
    Ok(())
}

/// Whether closing the pull request at `at` of `stack` strands work a person must place: an open
/// one above it is based on it, or no other one is open.
pub(crate) fn strands(stack: &[Pull], at: usize) -> bool {
    let open = |at: usize| stack[at].state == "open";
    (at + 1..stack.len()).any(open) || !(0..stack.len()).any(|other| other != at && open(other))
}

/// The pull request a result's commit pins: the task's link while it is open, else the open top of
/// a stack of two or more, else `resource`.
pub(crate) fn pinned(db: &Connection, task: i64, resource: &str) -> rusqlite::Result<String> {
    let stack = of(db, task)?;
    let open = |resource: &str| {
        stack
            .iter()
            .any(|pull| pull.resource == resource && pull.state == "open")
    };
    if let Some(link) = link(db, task)?.filter(|link| open(link)) {
        return Ok(link);
    }
    let top = stack.iter().rev().find(|pull| pull.state == "open");
    Ok(match top {
        Some(top) if stack.len() > 1 => top.resource.clone(),
        _ => resource.to_owned(),
    })
}

/// The pull request the link of `task` moved to, open or not.
fn link(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT resource FROM pull_request_links WHERE task = ?1",
        [task],
        |row| row.get(0),
    )
    .optional()
}

/// Moves the link of `task` to its own `resource`, or drops it when `resource` is where the link
/// falls without one.
pub(crate) fn relink(
    tx: &rusqlite::Transaction,
    task: i64,
    resource: &str,
) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM pull_request_links WHERE task = ?1", [task])?;
    if pinned(tx, task, resource)? != resource {
        tx.execute(
            "INSERT INTO pull_request_links (task, resource) VALUES (?1, ?2)",
            params![task, resource],
        )?;
    }
    Ok(())
}
