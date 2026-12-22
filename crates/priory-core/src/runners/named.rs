//! A task named by its key or by `<runner>:<key>`, as `priory task` reads it.

use super::{me, remote_task};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

/// A task of this machine by its number, or another runner's task as its page shows it.
pub enum Named {
    Local(i64),
    Remote(Value),
}

/// The task `name` names: its number, a key another runner claims, a key of this machine's task,
/// or `<runner>:<key>`, which reads as its current owner's once another runner claimed the key.
/// None when no task, claim or post names it.
pub fn named(db: &Connection, name: &str) -> rusqlite::Result<Option<Named>> {
    if let Ok(id) = name.parse() {
        return Ok(Some(Named::Local(id)));
    }
    let me = me(db)?;
    let owner = |key: &str| {
        db.query_row("SELECT runner FROM claims WHERE key = ?1", [key], |row| {
            row.get::<_, String>(0)
        })
        .optional()
    };
    let local = |key: &str| {
        db.query_row("SELECT max(id) FROM tasks WHERE key = ?1", [key], |row| {
            row.get::<_, Option<i64>>(0)
        })
        .map(|id| id.map(Named::Local))
    };
    if let Some(owner) = owner(name)?.filter(|owner| Some(owner) != me.as_ref()) {
        return Ok(remote_task(db, &owner, name)?.map(Named::Remote));
    }
    if let Some(task) = local(name)? {
        return Ok(Some(task));
    }
    let Some((runner, key)) = name.split_once(':') else {
        return Ok(None);
    };
    let runner = owner(key)?.unwrap_or_else(|| runner.to_owned());
    if Some(&runner) == me.as_ref() {
        return local(key);
    }
    Ok(remote_task(db, &runner, key)?.map(Named::Remote))
}
