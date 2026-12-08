use super::*;

/// The source of the report a refused reload posts for a bad `keep-busy.toml`.
const SOURCE: &str = "keep-busy";

/// Records a reload of the factory's files for the person: with `problems` that name a
/// `keep-busy` file, posts one report from `keep-busy`, unless its unread report already says the
/// same. A reload that loads, or one whose problems do not name the file, marks that report read.
pub(crate) fn reloaded(db: &mut Connection, problems: &[String]) -> Result<(), String> {
    let problem = problems
        .iter()
        .find(|problem| problem.contains("keep-busy."))
        .map(|problem| {
            let line = format!("kept the last good factory: {problem}");
            line.replace(['\n', '\r'], " ")
        });
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|error| error.to_string())?;
    let unread: Option<String> = tx
        .query_row(
            "SELECT json_extract(data, '$.line') FROM inbox
             WHERE type = ?1 AND subject = ?2 AND read IS NULL ORDER BY seq DESC LIMIT 1",
            params![crate::post::REPORT, SOURCE],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| error.to_string())?;
    // A report is cut to its first 500 characters, so compare the stored prefix.
    let said = |line: &String| {
        unread
            .as_ref()
            .is_some_and(|said| line.starts_with(said.as_str()))
    };
    if problem.as_ref().is_some_and(said) {
        return Ok(());
    }
    tx.execute(
        "UPDATE inbox SET read = coalesce(read, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
         WHERE type = ?1 AND subject = ?2 AND read IS NULL",
        params![crate::post::REPORT, SOURCE],
    )
    .map_err(|error| error.to_string())?;
    if let Some(line) = &problem {
        crate::post::report(&tx, SOURCE, line)?;
    }
    tx.commit().map_err(|error| error.to_string())
}

/// `priory pools skip KEY [--until TIME]`: keeps the item of `KEY` out of the picker's walk, for
/// good or until `until`, an RFC 3339 time. Skipping it again replaces the time.
pub fn skip(db: &Connection, key: &str, until: Option<&str>) -> rusqlite::Result<String> {
    db.execute(
        "INSERT INTO pool_skips (key, until) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET until = excluded.until",
        params![key, until],
    )?;
    Ok(match until {
        Some(until) => format!("{key} skipped until {until}"),
        None => format!("{key} skipped: `priory pools unskip {key}` puts it back"),
    })
}

/// `priory pools unskip KEY`: lets the picker take an item a person skipped, or whose task a
/// person dropped.
pub fn unskip(db: &Connection, key: &str) -> rusqlite::Result<String> {
    let skipped = db.execute("DELETE FROM pool_skips WHERE key = ?1", [key])? > 0;
    let task: Option<i64> = db.query_row(
        "SELECT max(id) FROM tasks WHERE key = ?1 AND state = 'dropped'",
        [key],
        |row| row.get(0),
    )?;
    if let Some(task) = task {
        db.execute(
            "INSERT INTO pool_unskips (key, task) VALUES (?1, ?2)",
            params![key, task],
        )?;
    }
    if task.is_none() && !skipped {
        return Ok(format!(
            "no skipped item or dropped task has key {key}: nothing to unskip"
        ));
    }
    Ok(format!(
        "{key} unskipped: the picker may take it again once it is in a pool"
    ))
}

/// `priory pools off NAME` and `on NAME`: stops or restarts the picker's walk of one pool. The
/// pool keeps filling while it is off.
pub fn switch(db: &Connection, factory: &Factory, name: &str, on: bool) -> Result<String, String> {
    let pool = factory
        .keep_busy
        .as_ref()
        .and_then(|keep_busy| keep_busy.value.pools.iter().find(|pool| pool.name == name));
    let Some(pool) = pool else {
        return Err(format!("keep-busy.toml has no pool named {name}"));
    };
    // Each runner keeps its own state, so only a runner that picks the pool can switch it.
    let here = priory_runtime::room::hostname()
        .filter(|me| factory.runners.len() < 2 || factory.runners.contains_key(me));
    if !mine(factory, pool, here.as_deref()) {
        return Err(match &pool.runner {
            Some(runner) => format!("pool {name} is picked on runner {runner}: run this there"),
            None => format!("pool {name} is shared: run this on a runner of the factory"),
        });
    }
    let changed = match on {
        true => db.execute("DELETE FROM pool_off WHERE name = ?1", [name]),
        false => db.execute("INSERT OR IGNORE INTO pool_off (name) VALUES (?1)", [name]),
    }
    .map_err(|error| error.to_string())?;
    // A shared pool is off only on the runner that ran this: the others still pick its items.
    let (scope, others) = match here.as_deref().filter(|_| shared(factory, pool)) {
        Some(me) => (
            format!(" for runner {me}"),
            ", and the other runners still pick them",
        ),
        None => (String::new(), ""),
    };
    Ok(match (on, changed > 0) {
        (true, true) => format!("pool {name} is on{scope}: the picker walks it again"),
        (true, false) => format!("pool {name} was already on{scope}"),
        (false, true) => {
            format!("pool {name} is off{scope}: the picker passes over its items{others}")
        }
        (false, false) => format!("pool {name} was already off{scope}"),
    })
}
