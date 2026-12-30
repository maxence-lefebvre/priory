//! A person's says a task keeps for its next run, carried in `priory.task.held` so that the runner
//! that takes the task over keeps them (docs/daemon/runners.md#a-say-moves-with-its-task).

use super::HOLDER;
use crate::tools::{ANSWER, SAYS};
use crate::trace::Trace;
use priory_intake::intake::TASK_ACTED as ACTED;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use std::collections::HashMap;

/// The feature an alive message names when its runner carries the says of a task it takes.
pub(crate) const FEATURE: &str = "carried-says";

/// The most says one held message carries: the newest ones.
const MOST: i64 = 20;

/// The states of a task that ended: its held prompts stay for a revive and never move.
const ENDED: &str = "('done', 'failed', 'dropped')";

/// Where a kept say lives on this runner.
enum Kept {
    /// A held prompt of the task's outbox.
    Prompt(i64),
    /// A say to a done task, kept in `late_says` until its pull request is known.
    Late(i64),
}

/// Who spoke a kept prompt.
enum Spoken {
    Person,
    /// The agent of this task, through the `message` or `hand_over` tool.
    Agent(i64),
    /// A release before `say_speakers` kept it.
    Unknown,
}

/// A say the task keeps: its id across runners, its words, who spoke it and where it lives here.
struct Say {
    id: String,
    said: String,
    spoken: Spoken,
    kept: Kept,
}

/// Every say `task` keeps for its next run, oldest first: its held prompts unless it ended, the
/// queued ones a revive left, and its open late says.
fn says(tx: &Connection, me: &str, task: i64) -> rusqlite::Result<Vec<Say>> {
    tx.prepare(&format!(
        "SELECT coalesce(say_origins.origin, ?1 || ':' || outbox.id), says.said, 0, outbox.id,
           say_speakers.outbox IS NOT NULL, say_speakers.task
         FROM outbox JOIN says ON says.outbox = outbox.id
           LEFT JOIN say_origins ON say_origins.outbox = outbox.id
           LEFT JOIN say_speakers ON say_speakers.outbox = outbox.id
         WHERE outbox.task = ?2 AND outbox.state IN ('held', 'queued')
           AND (SELECT state FROM tasks WHERE id = ?2) NOT IN {ENDED}
         UNION ALL
         SELECT ?1 || ':late/' || id, text, 1, id, 1, NULL FROM late_says
         WHERE task = ?2 AND ended IS NULL
         ORDER BY 3, 4"
    ))?
    .query_map(params![me, task], |row| {
        let said: String = row.get(1)?;
        let at: i64 = row.get(3)?;
        Ok(Say {
            id: row.get(0)?,
            said: said.strip_prefix(SAYS).unwrap_or(&said).to_owned(),
            spoken: match (row.get::<_, bool>(4)?, row.get::<_, Option<i64>>(5)?) {
                (false, _) => Spoken::Unknown,
                (true, None) => Spoken::Person,
                (true, Some(sender)) => Spoken::Agent(sender),
            },
            kept: match row.get::<_, bool>(2)? {
                true => Kept::Late(at),
                false => Kept::Prompt(at),
            },
        })
    })?
    .collect()
}

/// The `says` of the held message of each task whose key this runner owns, in one read: a person's
/// own says it keeps for its next run, at most the newest `MOST`, oldest first. A task that ended
/// keeps only its late says.
pub(super) fn published(tx: &Connection, me: &str) -> rusqlite::Result<HashMap<i64, Value>> {
    let mut published: HashMap<i64, Value> = HashMap::new();
    let rows = tx
        .prepare(&format!(
            "WITH owned AS (
               SELECT tasks.id, tasks.state FROM claims JOIN tasks ON tasks.id = {HOLDER}
               WHERE claims.runner = ?1),
             kept AS (
               SELECT owned.id AS task, coalesce(say_origins.origin, ?1 || ':' || outbox.id) AS id,
                 says.said AS said, 0 AS late, outbox.id AS at
               FROM owned JOIN outbox ON outbox.task = owned.id AND outbox.state = 'held'
                 JOIN says ON says.outbox = outbox.id
                 JOIN say_speakers ON say_speakers.outbox = outbox.id AND say_speakers.task IS NULL
                 LEFT JOIN say_origins ON say_origins.outbox = outbox.id
               WHERE owned.state NOT IN {ENDED} AND substr(says.said, 1, length(?3)) != ?3
               UNION ALL
               SELECT owned.id, ?1 || ':late/' || late_says.id, late_says.text, 1, late_says.id
               FROM owned JOIN late_says ON late_says.task = owned.id AND late_says.ended IS NULL)
             SELECT task, id, said FROM (SELECT *, row_number() OVER
               (PARTITION BY task ORDER BY late DESC, at DESC) AS newest FROM kept)
             WHERE newest <= ?2 ORDER BY task, late, at"
        ))?
        .query_map(params![me, MOST, ANSWER], |row| {
            let said: String = row.get(2)?;
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                said.strip_prefix(SAYS).unwrap_or(&said).to_owned(),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (task, id, said) in rows {
        let says = published.entry(task).or_insert_with(|| json!([]));
        if let Value::Array(says) = says {
            says.push(json!({ "id": id, "said": said }));
        }
    }
    Ok(published)
}

/// Keeps the `says` of a held message, only from the runner that owns its key here, at the
/// generation it names. A held without `says`, from a release before them, clears the ones before
/// it: that release may have run them since. The `kept` that `outbox::cleared` sends before a first
/// run has neither `says` nor `spec`, as every tick's held has `spec`, so it changes nothing.
pub(super) fn heard(tx: &Transaction, data: &Value) -> rusqlite::Result<()> {
    if data.get("says").is_none() && data.get("spec").is_none() && data["hold"] == "kept" {
        return Ok(());
    }
    let says = data
        .get("says")
        .filter(|says| says.is_array())
        .map(Value::to_string);
    tx.execute(
        "INSERT INTO claim_says (key, runner, says, generation)
         SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM claims WHERE key = ?1 AND runner = ?2)
         ON CONFLICT (key) DO UPDATE SET runner = excluded.runner, says = excluded.says,
           generation = excluded.generation",
        params![
            data["key"].as_str(),
            data["runner"].as_str(),
            says,
            data["generation"].as_i64()
        ],
    )
    .map(drop)
}

/// The says that runner `from` last published for `key`, less each that an unsay sent to it took
/// back before the claim at `seq`: its id and the person's words. An unsay counts only at the
/// generation of that held, as `from` itself refuses one at another.
pub(super) fn carry(
    tx: &Transaction,
    key: &str,
    from: &str,
    seq: i64,
) -> rusqlite::Result<Vec<(String, String)>> {
    let published: Option<(Option<String>, Option<i64>)> = tx
        .query_row(
            "SELECT says, generation FROM claim_says WHERE key = ?1 AND runner = ?2",
            [key, from],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (says, generation) = published.unwrap_or_default();
    let says: Vec<Value> = says
        .and_then(|says| serde_json::from_str(&says).ok())
        .unwrap_or_default();
    let taken: Vec<String> = tx
        .prepare(
            "SELECT json_extract(data, '$.say') FROM inbox
             WHERE subject = ?1 || ':' || ?2 AND type = ?3 AND seq < ?4
               AND json_extract(data, '$.act') = 'unsay' AND json_extract(data, '$.say') IS NOT NULL
               AND json_extract(data, '$.generation') IS ?5",
        )?
        .query_map(params![from, key, ACTED, seq, generation], |row| row.get(0))?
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
        tx.execute(
            "INSERT INTO say_speakers (outbox, task) VALUES (?1, NULL)",
            [prompt],
        )?;
    }
    Ok(())
}

/// When runner `taker`'s claim at `seq` takes the key of this runner's `task`: takes back each say
/// the task keeps, and tells the person of each the log does not carry to `taker`, and the sender's
/// task of each agent's message, which never moves. An ended task keeps its held prompts. A
/// consent to a move names the says it carries in `moving`.
#[allow(clippy::too_many_arguments)]
pub(super) fn left(
    tx: &Transaction,
    trace: &Trace,
    me: &str,
    key: &str,
    taker: &str,
    task: i64,
    seq: i64,
    moving: Option<&[String]>,
) -> rusqlite::Result<()> {
    let says = says(tx, me, task)?;
    if says.is_empty() {
        return Ok(());
    }
    let carries = moving.is_some() || super::wants::has(tx, taker, FEATURE)?;
    let carried: Vec<String> = match (moving, carries) {
        (Some(moving), _) => moving.to_vec(),
        (None, true) => carry(tx, key, me, seq)?
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
        (None, false) => Vec::new(),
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
        // An answer belongs to the ask it names, which stays on this runner: it never moves.
        let answer = say.said.starts_with(ANSWER);
        let text = match answer {
            true => say.said.clone(),
            false => format!("{SAYS}{}", say.said),
        };
        let why = match answer {
            true => format!(
                "runner {taker} took the task over, and the ask this answers stays on this runner"
            ),
            false => why.clone(),
        };
        match (say.kept, say.spoken) {
            (Kept::Late(id), _) => {
                let reply = match moved {
                    true => Ok(format!(
                        "moved to runner {taker}, whose task of {key} reads it"
                    )),
                    false => Err(why.clone()),
                };
                crate::late_says::end(tx, trace, id, task, &text, reply)?;
            }
            (Kept::Prompt(id), spoken) => {
                tx.execute(
                    "UPDATE outbox SET state = 'withdrawn' WHERE id = ?1 AND state IN ('held', 'queued')",
                    [id],
                )?;
                match spoken {
                    Spoken::Agent(sender) => {
                        let (said, persons) = crate::tools::agents_and_persons(&say.said, sender);
                        // A person's words that a merge put beside the message never move either.
                        for person in persons {
                            let why = match person.starts_with(ANSWER) {
                                true => format!(
                                    "runner {taker} took the task over, and the ask this answers stays on this runner"
                                ),
                                false => format!(
                                    "runner {taker} took the task over, and the say shared a prompt with a task's message, which stays on its runner"
                                ),
                            };
                            crate::late_says::unsent(tx, trace, task, &why, &person, &now)?;
                        }
                        let here: bool = tx.query_row(
                            "SELECT EXISTS (SELECT 1 FROM tasks WHERE id = ?1)",
                            [sender],
                            |row| row.get(0),
                        )?;
                        // A sender of another runner gets the note on the task it wrote to.
                        let (on, title) = match here {
                            true => (
                                sender,
                                format!("Task {sender}'s message to task {task} was not sent"),
                            ),
                            false => (
                                task,
                                format!("A task's message to task {task} was not sent"),
                            ),
                        };
                        let body = format!(
                            "runner {taker} took task {task} over before its first run, and a \
                             task's message stays on its runner. It said: {said}"
                        );
                        let runner = trace.runner.as_deref();
                        crate::notes::post(tx, on, &title, Some(&body), runner, &now)?;
                    }
                    _ if moved => {}
                    _ => crate::late_says::unsent(tx, trace, task, &why, &text, &now)?,
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
