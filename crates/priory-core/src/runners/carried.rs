//! A person's says a task keeps for its next run, carried in `priory.task.held` so that the runner
//! that takes the task over keeps them (docs/daemon/runners.md#a-say-moves-with-its-task).

use crate::tools::SAYS;
use crate::trace::Trace;
use priory_intake::intake::TASK_ACTED as ACTED;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// The feature an alive message names when its runner carries the says of a task it takes.
pub(crate) const FEATURE: &str = "carried-says";

/// The most says one held message carries: the newest ones.
const MOST: i64 = 20;

/// Where a kept say lives on this runner.
enum Kept {
    /// A held prompt of the task's outbox.
    Prompt(i64),
    /// A say to a done task, kept in `late_says` until its pull request is known.
    Late(i64),
}

/// A say the task keeps: its id across runners, the person's words and where it lives here.
struct Say {
    id: String,
    said: String,
    kept: Kept,
}

fn says(tx: &Connection, me: &str, task: i64) -> rusqlite::Result<Vec<Say>> {
    let says = tx
        .prepare(
            "SELECT * FROM (
               SELECT coalesce(say_origins.origin, ?1 || ':' || outbox.id), says.said, 0, outbox.id
               FROM outbox JOIN says ON says.outbox = outbox.id
                 LEFT JOIN say_origins ON say_origins.outbox = outbox.id
               WHERE outbox.task = ?2 AND outbox.state = 'held'
               UNION ALL
               SELECT ?1 || ':late/' || id, text, 1, id FROM late_says
               WHERE task = ?2 AND ended IS NULL
               ORDER BY 3 DESC, 4 DESC LIMIT ?3)
             ORDER BY 3, 4",
        )?
        .query_map(params![me, task, MOST], |row| {
            let said: String = row.get(1)?;
            let at: i64 = row.get(3)?;
            Ok(Say {
                id: row.get(0)?,
                said: said.strip_prefix(SAYS).unwrap_or(&said).to_owned(),
                kept: match row.get::<_, bool>(2)? {
                    true => Kept::Late(at),
                    false => Kept::Prompt(at),
                },
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(says)
}

/// The `says` of the held message of `task`: each a person's say it keeps for its next run.
pub(super) fn kept(tx: &Connection, me: &str, task: i64) -> rusqlite::Result<Value> {
    Ok(says(tx, me, task)?
        .into_iter()
        .map(|say| json!({ "id": say.id, "said": say.said }))
        .collect())
}

/// Keeps the `says` of a held message, only from the runner that owns its key here.
pub(super) fn heard(tx: &Transaction, data: &Value) -> rusqlite::Result<()> {
    let Some(says) = data.get("says").filter(|says| says.is_array()) else {
        return Ok(());
    };
    tx.execute(
        "INSERT INTO claim_says (key, runner, says)
         SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM claims WHERE key = ?1 AND runner = ?2)
         ON CONFLICT (key) DO UPDATE SET runner = excluded.runner, says = excluded.says",
        params![
            data["key"].as_str(),
            data["runner"].as_str(),
            says.to_string()
        ],
    )
    .map(drop)
}

/// The says that runner `from` last published for `key`, less each that an unsay sent to it took
/// back before the claim at `seq`: its id and the person's words.
pub(super) fn carry(
    tx: &Transaction,
    key: &str,
    from: &str,
    seq: i64,
) -> rusqlite::Result<Vec<(String, String)>> {
    let says: Option<String> = tx
        .query_row(
            "SELECT says FROM claim_says WHERE key = ?1 AND runner = ?2",
            [key, from],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let says: Vec<Value> = says
        .and_then(|says| serde_json::from_str(&says).ok())
        .unwrap_or_default();
    let taken: Vec<String> = tx
        .prepare(
            "SELECT json_extract(data, '$.say') FROM inbox
             WHERE subject = ?1 || ':' || ?2 AND type = ?3 AND seq < ?4
               AND json_extract(data, '$.act') = 'unsay' AND json_extract(data, '$.say') IS NOT NULL",
        )?
        .query_map(params![from, key, ACTED, seq], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(says
        .iter()
        .filter_map(|say| Some((say["id"].as_str()?, say["said"].as_str()?)))
        .filter(|(id, said)| !taken.iter().any(|taken| taken == id) && !said.trim().is_empty())
        .map(|(id, said)| (id.to_owned(), said.to_owned()))
        .collect())
}

/// Keeps each carried say for the first run of `task`, as a person's own, under its id.
pub(super) fn keep(tx: &Transaction, task: i64, says: &[(String, String)]) -> rusqlite::Result<()> {
    for (id, said) in says {
        let text = format!("{SAYS}{said}");
        tx.execute(
            "INSERT INTO outbox (task, text, state) VALUES (?1, ?2, 'held')",
            params![task, text],
        )?;
        let prompt = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO says (outbox, said) VALUES (?1, ?2)",
            params![prompt, text],
        )?;
        tx.execute(
            "INSERT INTO say_origins (outbox, origin) VALUES (?1, ?2)",
            params![prompt, id],
        )?;
    }
    Ok(())
}

/// When runner `taker`'s claim at `seq` takes the key of this runner's `task`: takes back each say
/// the task keeps, and tells the person of each the log does not carry to `taker`.
pub(super) fn left(
    tx: &Transaction,
    trace: &Trace,
    me: &str,
    key: &str,
    taker: &str,
    task: i64,
    seq: i64,
) -> rusqlite::Result<()> {
    let says = says(tx, me, task)?;
    if says.is_empty() {
        return Ok(());
    }
    let carries = super::wants::has(tx, taker, FEATURE)?;
    let carried: Vec<String> = match carries {
        true => carry(tx, key, me, seq)?
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
        false => Vec::new(),
    };
    let why = match carries {
        true => {
            format!("runner {taker} took the task over before this runner put the say on the log")
        }
        false => format!("runner {taker} took the task over, and its Priory carries no says"),
    };
    let now: String = tx.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')", [], |row| {
        row.get(0)
    })?;
    for say in says {
        let moved = carried.contains(&say.id);
        let text = format!("{SAYS}{}", say.said);
        match say.kept {
            Kept::Late(id) => {
                let reply = match moved {
                    true => Ok(format!(
                        "moved to runner {taker}, whose task of {key} reads it"
                    )),
                    false => Err(why.clone()),
                };
                crate::late_says::end(tx, trace, id, task, &text, reply)?;
            }
            Kept::Prompt(id) => {
                tx.execute(
                    "UPDATE outbox SET state = 'withdrawn' WHERE id = ?1 AND state = 'held'",
                    [id],
                )?;
                if !moved {
                    crate::late_says::unsent(tx, trace, task, &why, &text, &now)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
