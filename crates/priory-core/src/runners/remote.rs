//! Other runners' asks and tasks, as this runner shows them.

use super::{Refused, WAITING, diocese, lapsed, me, posts, stories};
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_intake::intake::{self};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The columns of a write sent to a mirrored ask, as its listing shows them, oldest first.
const SUBMISSIONS: &str = "submission, verb, revision, text, sent, outcome, why, applied
     FROM remote_submissions";
/// The same for a comment sent to a mirrored ask's plan.
const COMMENT_SUBMISSIONS: &str =
    "submission, verb, revision, comment, file, first, last, body, sent, outcome, why, applied
     FROM remote_comment_submissions";

/// What a mirrored ask's listing adds to the ask: when its runner was last alive, and the writes
/// and comments sent to it from any machine, each with its outcome.
#[derive(Default)]
struct Sent {
    last_seen: Option<String>,
    submissions: Vec<Value>,
    comment_submissions: Vec<Value>,
}

impl Sent {
    fn of(db: &Connection, runner: &str, ask: i64) -> rusqlite::Result<Sent> {
        let of_ask = |columns: &str| {
            crate::listing::rows(
                db,
                &format!(
                    "SELECT {columns} WHERE runner = ?1 AND ask = ?2 ORDER BY sent, submission"
                ),
                params![runner, ask],
            )
        };
        Ok(Sent {
            last_seen: last_seen(db, runner)?,
            submissions: array(of_ask(SUBMISSIONS)?),
            comment_submissions: array(of_ask(COMMENT_SUBMISSIONS)?),
        })
    }

    /// The writes of each mirrored ask of `asks`, by runner and ask, from one read of each table.
    fn of_asks(
        db: &Connection,
        asks: &[(String, i64)],
    ) -> rusqlite::Result<BTreeMap<(String, i64), Sent>> {
        let mut sent: BTreeMap<(String, i64), Sent> = BTreeMap::new();
        let asks = json!(asks).to_string();
        let by_ask = |columns: &str| -> rusqlite::Result<Vec<((String, i64), Value)>> {
            let rows = crate::listing::rows(
                db,
                &format!(
                    "SELECT runner AS sent_to, ask AS sent_ask, {columns}
                     WHERE (runner, ask) IN (SELECT value ->> 0, value ->> 1 FROM json_each(?1))
                     ORDER BY runner, ask, sent, submission"
                ),
                [&asks],
            )?;
            Ok(array(rows)
                .into_iter()
                .filter_map(|mut row| {
                    let fields = row.as_object_mut()?;
                    let runner = fields.remove("sent_to")?.as_str()?.to_owned();
                    let ask = fields.remove("sent_ask")?.as_i64()?;
                    Some(((runner, ask), row))
                })
                .collect())
        };
        for (key, row) in by_ask(SUBMISSIONS)? {
            sent.entry(key).or_default().submissions.push(row);
        }
        for (key, row) in by_ask(COMMENT_SUBMISSIONS)? {
            sent.entry(key).or_default().comment_submissions.push(row);
        }
        Ok(sent)
    }
}

/// The rows of a `rows` read.
fn array(rows: Value) -> Vec<Value> {
    match rows {
        Value::Array(rows) => rows,
        _ => Vec::new(),
    }
}

/// A mirrored ask as the listings show it: `<runner>:<ask>` as its id, its runner, when that
/// runner was last seen alive, and the writes sent to it from any machine with their outcome.
/// Its `task` stays the task's id on its own runner.
pub(super) fn remote_row(
    db: &Connection,
    runner: &str,
    ask: i64,
    listed: Value,
) -> rusqlite::Result<Value> {
    Ok(shown(runner, ask, listed, Sent::of(db, runner, ask)?))
}

fn shown(runner: &str, ask: i64, mut listed: Value, sent: Sent) -> Value {
    let posted = listed
        .as_object_mut()
        .and_then(|fields| fields.remove(super::pictures::POSTED));
    if let Some(posted) = posted {
        let shown = super::pictures::shown(runner, ask, &posted);
        if listed["plan_file"].is_object() {
            listed["plan_file"]["pictures"] = shown.clone();
        }
        listed["pictures"] = shown;
    }
    listed["id"] = json!(format!("{runner}:{ask}"));
    listed["runner"] = json!(runner);
    listed["last_seen"] = json!(sent.last_seen);
    listed["submissions"] = Value::Array(sent.submissions);
    listed["comment_submissions"] = Value::Array(sent.comment_submissions);
    listed
}

/// Every mirrored ask, open or closed since `since` when given, oldest first.
pub(crate) fn remote_rows(db: &Connection, since: Option<&str>) -> rusqlite::Result<Vec<Value>> {
    mirrored_where(db, |listed| {
        let closed = ["answered_at", "withdrawn_at", "since"]
            .into_iter()
            .find_map(|field| listed[field].as_str());
        listed["state"] == "open"
            || since.is_none_or(|since| closed.is_some_and(|closed| closed >= since))
    })
}

/// The mirrored asks that `shows` keeps, oldest first, with their writes read once for all.
fn mirrored_where(db: &Connection, shows: impl Fn(&Value) -> bool) -> rusqlite::Result<Vec<Value>> {
    let mirrored = db
        .prepare("SELECT runner, ask, data FROM remote_asks ORDER BY runner, ask")?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let listed: Vec<(String, i64, Value)> = mirrored
        .into_iter()
        .filter_map(|(runner, ask, data)| {
            let listed = serde_json::from_str::<Value>(&data).ok()?;
            shows(&listed).then_some((runner, ask, listed))
        })
        .collect();
    if listed.is_empty() {
        return Ok(Vec::new());
    }
    let asks: Vec<(String, i64)> = listed
        .iter()
        .map(|(runner, ask, _)| (runner.clone(), *ask))
        .collect();
    let mut sent = Sent::of_asks(db, &asks)?;
    let mut seen: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut rows = Vec::new();
    for (runner, ask, listed) in listed {
        let last_seen = match seen.get(&runner) {
            Some(last_seen) => last_seen.clone(),
            None => {
                let last_seen = last_seen(db, &runner)?;
                seen.insert(runner.clone(), last_seen.clone());
                last_seen
            }
        };
        let sent = Sent {
            last_seen,
            ..sent.remove(&(runner.clone(), ask)).unwrap_or_default()
        };
        rows.push(shown(&runner, ask, listed, sent));
    }
    rows.sort_by(|a, b| a["since"].as_str().cmp(&b["since"].as_str()));
    Ok(rows)
}

/// In a factory of several runners, names this runner on each of `asks` and adds the asks other
/// runners posted, open or closed since `since`.
pub(crate) fn with_remote_asks(
    db: &Connection,
    asks: &mut Value,
    since: Option<&str>,
) -> rusqlite::Result<()> {
    let (Some(me), Some(list)) = (me(db)?, asks.as_array_mut()) else {
        return Ok(());
    };
    for ask in list.iter_mut() {
        ask["runner"] = json!(me);
    }
    list.extend(remote_rows(db, since)?);
    Ok(())
}

/// When runner `runner` was last alive, from its last alive or held message. A claim renews no
/// lease, so it does not count.
pub(crate) fn last_seen(db: &Connection, runner: &str) -> rusqlite::Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [runner],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .and_then(|second| Timestamp::from_second(second).ok())
        .map(|at| at.to_string()))
}

/// When runner `runner` was last seen, if its lease is over now: a write sent to it waits until it
/// reads the log again.
pub fn away(db: &Connection, runner: &str) -> Result<Option<String>, String> {
    let alive = db
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [runner],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|error| error.to_string())?
        .and_then(|second| Timestamp::from_second(second).ok());
    let diocese = diocese(db).map_err(|error| error.to_string())?;
    if !lapsed(alive, diocese, intake::now()?) {
        return Ok(None);
    }
    Ok(Some(
        alive.map_or_else(|| "never".to_owned(), |at| at.to_string()),
    ))
}

/// Whether runner `runner` is gone at `now`: retired from the factory, or lost, its lease over as
/// `away` judges it.
pub(crate) fn gone(
    db: &Connection,
    factory: &Factory,
    runner: &str,
    now: Timestamp,
) -> rusqlite::Result<bool> {
    Ok(!factory.runners.contains_key(runner) || lost(db, runner, now)?)
}

/// Whether runner `runner`'s lease is over at `now`, as `away` judges it.
pub(crate) fn lost(db: &Connection, runner: &str, now: Timestamp) -> rusqlite::Result<bool> {
    let alive = db
        .query_row(
            "SELECT alive FROM leases WHERE runner = ?1",
            [runner],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .and_then(|second| Timestamp::from_second(second).ok());
    Ok(lapsed(alive, diocese(db)?, now))
}

/// What runner `runner` made of the action sent as `submission`, once this machine read it:
/// `Ok(())` when it applied it, else its reason.
pub fn act_outcome(
    db: &Connection,
    runner: &str,
    submission: &str,
) -> rusqlite::Result<Option<Result<(), String>>> {
    Ok(db
        .query_row(
            "SELECT outcome, why FROM remote_task_submissions
             WHERE submission = ?1 AND runner = ?2 AND outcome IS NOT NULL",
            params![submission, runner],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()?
        .map(|(outcome, why)| match outcome.as_str() {
            "applied" => Ok(()),
            _ => Err(why.unwrap_or(outcome)),
        }))
}

/// The title of the task request in the inbox row `request`, as a local task's: its TL;DR, else
/// its source event's title, else that event's first line of text with no heading mark, cut to
/// 120 characters, else null.
pub(crate) fn request_title(request: &str) -> String {
    format!(
        "coalesce(nullif(json_extract({request}.data, '$.tldr'), ''),
           (SELECT nullif(substr(coalesce(nullif(json_extract(source.data, '$.title'), ''),
               {line}), 1, 120), '')
            FROM (SELECT data, coalesce(json_extract(data, '$.text'), json_extract(data, '$.body'),
                    json_extract(data, '$.description'), json_extract(data, '$.prompt'), '') AS text
                  FROM inbox AS event WHERE event.id = json_extract({request}.data, '$.source'))
              AS source))",
        line = crate::listing::first_line!("source.text")
    )
}

/// In a factory of several runners, names this runner and each task's hold on `tasks`, and adds
/// each task another runner holds, from its claim: its key, runner, hold, generation, the state and
/// step its held message said, and the request's workflow, band, lane and TL;DR. Their owner keeps
/// their runs, so `id` is null, and `state` is null from a build that sends none. A task that ended
/// shows when its runner said so and it ended since `since`, or with no `since`.
/// Every row lists the actions sent to it from any machine, with what became of each.
/// Task `key` of `runner` as its page shows it: its newest post, else its claim alone, with its
/// runner, hold, `last_seen` and submissions, the runs it posted, oldest first, and its asks named
/// `<runner>:<ask>`. This runner's own task is its detail. None when no post or claim names it.
pub fn remote_task(db: &Connection, runner: &str, key: &str) -> rusqlite::Result<Option<Value>> {
    if me(db)?.as_deref() == Some(runner) {
        let id = super::claims::holder(db, key)?;
        return id.map_or(Ok(None), |id| crate::listing::task(db, id));
    }
    let mut listed = json!([]);
    with_remote_tasks(db, &mut listed, None)?;
    let claim = listed.as_array().and_then(|rows| {
        rows.iter()
            .find(|row| row["runner"] == runner && row["key"] == key && row["id"].is_null())
            .cloned()
    });
    let post = stories::posted(db, runner, key)?;
    let (mut task, claim) = match (post, claim) {
        (None, None) => return Ok(None),
        (Some(post), claim) => (post, claim.unwrap_or_else(|| json!({}))),
        (None, Some(claim)) => (claim.clone(), claim),
    };
    for field in [
        "runner",
        "hold",
        "last_seen",
        "generation",
        "submissions",
        "title",
        "conditions",
    ] {
        if !claim[field].is_null() {
            task[field] = claim[field].clone();
        }
    }
    // The post carries the owner's own words; the claim's are rebuilt from its hold.
    if task["reason"].is_null() || posted_before_claim(db, runner, key, &task["posted"])? {
        task["reason"] = claim["reason"].clone();
    }
    task["id"] = Value::Null;
    task["runner"] = json!(runner);
    // Only an owner of this release says it, so an older one's task keeps Say.
    let refusal: Option<String> = db
        .query_row(
            "SELECT refusal FROM claim_say_refusals WHERE key = ?1 AND runner = ?2",
            [key, runner],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    if let Some(refusal) = refusal {
        task["say_refusal"] = json!(refusal);
    }
    let mut runs = posts::remote_runs(db, None, None)?
        .into_iter()
        .filter(|run| run["runner"] == runner && run["key"] == key)
        .map(|mut run| {
            run["id"] = run["run"].clone();
            run
        })
        .collect::<Vec<_>>();
    runs.reverse();
    task["runs"] = json!(runs);
    crate::turn::attach(db, std::slice::from_mut(&mut task), "id", None)?;
    if let Some(asks) = task["asks"].as_array_mut() {
        for ask in asks {
            if let Some(id) = ask["id"].as_i64() {
                let pictures = super::pictures::mirrored(db, runner, id)?;
                if !pictures.is_null() {
                    ask["pictures"] = pictures;
                }
            }
            ask["id"] = json!(format!("{runner}:{}", ask["id"]));
            // Its task's number is the owner's: on this page the task has none.
            ask["task"] = Value::Null;
        }
    }
    Ok(Some(task))
}

/// Whether `posted`, the time of `runner`'s post of task `key`, is older than the claim that gave
/// `runner` the key.
fn posted_before_claim(
    db: &Connection,
    runner: &str,
    key: &str,
    posted: &Value,
) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT coalesce(julianday(?3) < julianday(claim.time), 0)
         FROM claims JOIN inbox AS claim ON claim.seq = claims.won
         WHERE claims.key = ?1 AND claims.runner = ?2",
        params![key, runner, posted.as_str()],
        |row| row.get(0),
    )
    .optional()
    .map(Option::unwrap_or_default)
}

pub(crate) fn with_remote_tasks(
    db: &Connection,
    tasks: &mut Value,
    since: Option<&str>,
) -> rusqlite::Result<()> {
    let (Some(me), Some(list)) = (me(db)?, tasks.as_array_mut()) else {
        return Ok(());
    };
    // Each read once for every task: one per task costs a lookup each on thousands of tasks.
    let holds: BTreeMap<String, String> = db
        // What the owner last published, before it reads it back from the log.
        .prepare("SELECT key, coalesce(published, hold) FROM claims WHERE runner = ?1")?
        .query_map([&me], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut sent: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let rows = crate::listing::rows(
        db,
        "SELECT key AS sent_key, submission, act, generation, text, step, sent, outcome, why, applied
         FROM remote_task_submissions WHERE runner = ?1 ORDER BY key, sent, submission",
        [&me],
    )?;
    for mut row in array(rows) {
        let key = row
            .as_object_mut()
            .and_then(|fields| fields.remove("sent_key"));
        if let Some(key) = key.as_ref().and_then(Value::as_str) {
            sent.entry(key.to_owned()).or_default().push(row);
        }
    }
    for task in list.iter_mut() {
        let key = task["key"].as_str().unwrap_or_default().to_owned();
        let generation = task["generation"].as_i64();
        let submissions = sent.get(&key).into_iter().flatten().filter(|row| {
            generation.is_none_or(|generation| row["generation"].as_i64() == Some(generation))
        });
        task["submissions"] = Value::Array(submissions.cloned().collect());
        task["runner"] = json!(me);
        task["hold"] = json!(holds.get(&key));
    }
    let mut remote = db
        .prepare(&format!(
            "SELECT claims.key, claims.runner, claims.hold, coalesce(said.changed, claim.time),
               json_extract(request.data, '$.workflow'), json_extract(request.data, '$.band'),
               json_extract(request.data, '$.lane'), {title},
               claims.generation, coalesce(json_extract(request.data, '$.labels'), '{{}}'),
               said.state, said.step, holds.spec,
               CASE WHEN json_extract(posts.data, '$.step') = said.step
                 THEN json_extract(posts.data, '$.stage') END,
               json_extract(posts.data, '$.doing')
             FROM claims LEFT JOIN inbox AS claim ON claim.seq = claims.won
               LEFT JOIN inbox AS request ON request.id = claims.request
               LEFT JOIN held_states AS said ON said.key = claims.key
                 AND said.runner = claims.runner
               LEFT JOIN claim_holds AS holds ON holds.key = claims.key
                 AND holds.runner = claims.runner
               LEFT JOIN remote_task_posts AS posts ON posts.runner = claims.runner
                 AND posts.key = claims.key
             WHERE claims.runner != ?1 AND (claims.hold != 'ended' OR (said.state IS NOT NULL
               AND (?2 IS NULL OR julianday(said.changed) >= julianday(?2))))
             ORDER BY claim.seq, claims.key",
            title = request_title("request")
        ))?
        .query_map(params![&me, since], |row| {
            let mut task = json!({
                "id": null, "key": row.get::<_, String>(0)?, "runner": row.get::<_, String>(1)?,
                "hold": row.get::<_, String>(2)?, "since": row.get::<_, Option<String>>(3)?,
                "workflow": row.get::<_, Option<String>>(4)?,
                "band": row.get::<_, Option<String>>(5)?,
                "lane": row.get::<_, Option<String>>(6)?,
                "title": row.get::<_, Option<String>>(7)?,
                "generation": row.get::<_, Option<i64>>(8)?,
                "labels": serde_json::from_str::<Value>(&row.get::<_, String>(9)?)
                    .unwrap_or_default(),
                "state": row.get::<_, Option<String>>(10)?,
                "step": row.get::<_, Option<String>>(11)?,
            });
            crate::hold::remote::show(&mut task, row.get::<_, Option<String>>(12)?.as_deref());
            // Only the post names the stage: an older runner's has none, and none is worked out.
            if let Some(stage) = row.get::<_, Option<String>>(13)? {
                task["stage"] = json!(stage);
            }
            if let Some(doing) = row
                .get::<_, Option<String>>(14)?
                .and_then(|doing| serde_json::from_str::<Value>(&doing).ok())
            {
                task["doing"] = doing;
            }
            Ok((row.get::<_, String>(1)?, task))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (runner, task) in &mut remote {
        task["last_seen"] = json!(last_seen(db, runner)?);
        let key = task["key"].as_str().unwrap_or_default().to_owned();
        task["submissions"] = task_submissions(db, runner, &key, None)?;
    }
    list.extend(remote.into_iter().map(|(_, task)| task));
    list.extend(unaccepted_rows(db)?);
    Ok(())
}

/// The first request of each key that no runner's filters let it claim yet, as a task row with no
/// runner and the reason it waits.
pub(super) fn unaccepted_rows(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    db.prepare(&format!(
        "SELECT subject, time, reason, json_extract(data, '$.workflow'), json_extract(data, '$.band'),
           json_extract(data, '$.lane'), {title}, coalesce(json_extract(data, '$.labels'), '{{}}')
         FROM inbox WHERE {WAITING} ORDER BY +seq",
        title = request_title("inbox")
    ))?
    .query_map([], |row| {
        Ok(json!({
            "id": null, "key": row.get::<_, String>(0)?, "runner": null, "hold": null,
            "since": row.get::<_, String>(1)?, "reason": row.get::<_, Option<String>>(2)?,
            "workflow": row.get::<_, Option<String>>(3)?,
            "band": row.get::<_, Option<String>>(4)?,
            "lane": row.get::<_, Option<String>>(5)?,
            "title": row.get::<_, Option<String>>(6)?,
            "labels": serde_json::from_str::<Value>(&row.get::<_, String>(7)?).unwrap_or_default(),
            "generation": null, "state": null, "step": null, "submissions": [],
        }))
    })?
    .collect()
}

/// The desk's queue items of the requests no runner's filters let it claim yet.
pub(crate) fn unaccepted_desk_items(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    Ok(unaccepted_rows(db)?
        .into_iter()
        .map(|row| {
            let band = row["band"].as_str().unwrap_or("-");
            let reason = row["reason"].as_str().unwrap_or_default();
            json!({
                "since": row["since"], "priority": "info", "kind": "queue", "id": row["key"], "task": null, "key": row["key"],
                "step": null, "lane": row["lane"], "what": format!("{band}: {reason}"),
                "generation": null, "snoozed_until": null, "snoozed_at": null, "back_early": null,
                "acknowledged_by": null, "acknowledged_at": null,
            })
        })
        .collect())
}

/// The actions sent to runner `runner`'s task of `key`, of `generation` when given, oldest first.
fn task_submissions(
    db: &Connection,
    runner: &str,
    key: &str,
    generation: Option<i64>,
) -> rusqlite::Result<Value> {
    crate::listing::rows(
        db,
        "SELECT submission, act, generation, text, step, sent, outcome, why, applied
         FROM remote_task_submissions WHERE runner = ?1 AND key = ?2
           AND (?3 IS NULL OR generation = ?3)
         ORDER BY sent, submission",
        params![runner, key, generation],
    )
}

/// Why this runner's copy of the claims refuses an action on runner `runner`'s task of `key` at
/// `generation`, or the generation to send when the person named none. Only the owner's check
/// decides; this one catches most stale actions while the person still sees the task.
pub fn task_generation(
    db: &Connection,
    runner: &str,
    key: &str,
    generation: Option<i64>,
) -> rusqlite::Result<Result<i64, Refused>> {
    let claim = db
        .query_row(
            "SELECT runner, generation FROM claims WHERE key = ?1",
            [key],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?)),
        )
        .optional()?;
    let Some((owner, known)) = claim else {
        return Ok(Err(Refused::Unknown(format!("no runner holds {key}"))));
    };
    if owner != runner {
        return Ok(Err(Refused::Stale(format!(
            "runner {owner} holds {key}, not {runner}"
        ))));
    }
    Ok(match (generation, known) {
        (Some(sent), Some(known)) if sent != known => Err(Refused::Stale(format!(
            "task {runner}:{key} is at generation {known}, not {sent}"
        ))),
        (Some(sent), _) => Ok(sent),
        (None, Some(known)) => Ok(known),
        (None, None) => Err(Refused::Unknown(format!(
            "runner {runner} has not said which generation task {key} is at: pass --generation N"
        ))),
    })
}

/// The desk items of other runners' open asks, ranked as a local ask of the same kind would be.
pub(crate) fn remote_desk_items(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    if me(db)?.is_none() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    for ask in mirrored_where(db, |listed| listed["state"] == "open")? {
        let risk = ask["risk"].as_array().cloned().unwrap_or_default();
        let key = ask["key"].as_str();
        let order = if risk.contains(&json!("irreversible")) {
            "irreversible"
        } else if key.is_some_and(|key| key.contains(":review:")) {
            "review"
        } else if ask["kind"] == "step" {
            "plan"
        } else {
            "ask"
        };
        let routed = ask["routed_to"]
            .as_str()
            .map(|to| format!("routed to {to}: "))
            .unwrap_or_default();
        let left = ask["autopilot_left"]
            .as_str()
            .map(|why| format!("autopilot left this ({why}): "))
            .unwrap_or_default();
        let what = format!(
            "{left}{routed}{} {}",
            ask["question"].as_str().unwrap_or_default(),
            ask["options"]
        );
        let title = ask["title"].as_str().map(str::to_owned).unwrap_or_else(|| {
            match (key, ask["step"].as_str()) {
                (Some(key), Some(step)) => format!("task {key} asks at {step}"),
                _ => format!("ask {}", ask["id"].as_str().unwrap_or_default()),
            }
        });
        items.push(json!({
            "since": ask["since"], "priority": "warning", "kind": "ask", "id": ask["id"], "task": null, "key": key,
            "step": ask["step"], "lane": ask["lane"], "what": what, "question": ask["question"],
            "routed_to": ask["routed_to"],
            "autopilot_left": ask["autopilot_left"], "generation": null,
            "snoozed_until": null, "snoozed_at": null, "back_early": null, "title": title,
            "acknowledged_by": null, "acknowledged_at": null,
            "ask_order": order, "runner": ask["runner"], "last_seen": ask["last_seen"],
        }));
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    use rusqlite::params;
    use serde_json::{Value, json};

    use crate::runners::tests::T0;

    #[test]
    fn another_runners_task_is_titled_by_its_tldr_else_its_source_else_not_at_all() {
        let db = crate::state::memory();
        db.execute("INSERT INTO runner (id, name) VALUES (1, 'b')", [])
            .unwrap();
        let event = |id: &str, subject: &str, data: Value| {
            db.execute(
                "INSERT INTO inbox (id, type, subject, time, data, links, outcome)
                 VALUES (?1, 't', ?2, ?3, ?4, '[]', 'elsewhere')",
                params![id, subject, T0, data.to_string()],
            )
            .unwrap();
        };
        let held = |key: &str, request: Value| {
            event(&format!("r-{key}"), key, request);
            db.execute(
                "INSERT INTO claims (key, runner, request, hold) VALUES (?1, 'a', ?2, 'kept')",
                params![key, format!("r-{key}")],
            )
            .unwrap();
        };
        event(
            "s-issue",
            "k",
            json!({ "title": "Fix the login", "body": "Steps" }),
        );
        event(
            "s-brief",
            "k",
            json!({ "text": "## Make search work\nThen ship it" }),
        );
        event(
            "s-blank",
            "k",
            json!({ "title": "", "text": "Meaningful brief" }),
        );
        held("cli:issue", json!({ "source": "s-issue" }));
        held("cli:blank", json!({ "source": "s-blank" }));
        held("cli:brief", json!({ "source": "s-brief", "tldr": "" }));
        held(
            "cli:tldr",
            json!({ "source": "s-brief", "tldr": "Said so" }),
        );
        held("cli:bare", json!({}));

        let mut tasks = json!([]);
        with_remote_tasks(&db, &mut tasks, None).unwrap();

        let titles: Vec<_> = tasks
            .as_array()
            .unwrap()
            .iter()
            .map(|task| (task["key"].as_str().unwrap(), task["title"].clone()))
            .collect();
        assert_eq!(
            titles,
            [
                ("cli:bare", json!(null)),
                ("cli:blank", json!("Meaningful brief")),
                ("cli:brief", json!("Make search work")),
                ("cli:issue", json!("Fix the login")),
                ("cli:tldr", json!("Said so")),
            ]
        );
    }

    #[test]
    fn the_asks_of_many_runners_read_at_once_list_as_each_read_alone_does() {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO runner (id, name) VALUES (1, 'here');
             INSERT INTO leases (runner, alive) VALUES ('a', 1790000000), ('b', 1790000100);",
        )
        .unwrap();
        let ask = |runner: &str, ask: i64, state: &str, since: &str| {
            let data = json!({ "id": ask, "state": state, "since": since, "question": "Q?",
                "options": ["yes"], "answered_at": (state == "answered").then_some(since) });
            db.execute(
                "INSERT INTO remote_asks (runner, ask, version, data) VALUES (?1, ?2, 1, ?3)",
                params![runner, ask, data.to_string()],
            )
            .unwrap();
        };
        ask("a", 1, "open", "2026-11-21T10:03:00Z");
        ask("a", 2, "answered", "2026-11-21T10:01:00Z");
        ask("b", 1, "open", "2026-11-21T10:02:00Z");
        ask("c", 4, "open", "2026-11-21T10:00:00Z");
        let sent = |submission: &str, runner: &str, ask: i64, at: &str| {
            db.execute(
                "INSERT INTO remote_submissions (submission, runner, ask, revision, verb, text, sent, outcome)
                 VALUES (?1, ?2, ?3, 1, 'answer', 'yes', ?4, 'answered')",
                params![submission, runner, ask, at],
            )
            .unwrap();
            db.execute(
                "INSERT INTO remote_comment_submissions
                   (submission, runner, ask, revision, verb, file, first, last, body, sent)
                 VALUES (?1 || '-c', ?2, ?3, 1, 'comment', 'plan.md', 1, 2, 'Why?', ?4)",
                params![submission, runner, ask, at],
            )
            .unwrap();
        };
        sent("s3", "a", 1, "2026-11-21T10:05:00Z");
        sent("s1", "a", 1, "2026-11-21T10:04:00Z");
        sent("s2", "a", 2, "2026-11-21T10:04:00Z");
        sent("s4", "b", 1, "2026-11-21T10:04:00Z");

        let alone = |listed: &Value| {
            let id = listed["id"].as_str().unwrap();
            let (runner, ask) = id.split_once(':').unwrap();
            let ask: i64 = ask.parse().unwrap();
            let data: String = db
                .query_row(
                    "SELECT data FROM remote_asks WHERE runner = ?1 AND ask = ?2",
                    params![runner, ask],
                    |row| row.get(0),
                )
                .unwrap();
            remote_row(&db, runner, ask, serde_json::from_str(&data).unwrap()).unwrap()
        };
        let all = remote_rows(&db, None).unwrap();
        let ids: Vec<_> = all.iter().map(|ask| ask["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["c:4", "a:2", "b:1", "a:1"]);
        for listed in &all {
            assert_eq!(*listed, alone(listed));
        }
        let a1 = &all[3];
        assert_eq!(a1["last_seen"], "2026-09-21T14:13:20Z");
        assert_eq!(a1["submissions"].as_array().unwrap().len(), 2);
        assert_eq!(a1["submissions"][0]["submission"], "s1");
        assert_eq!(a1["comment_submissions"][1]["submission"], "s3-c");
        assert_eq!(all[0]["last_seen"], Value::Null);
        assert_eq!(all[0]["submissions"], json!([]));

        let open: Vec<_> = remote_desk_items(&db).unwrap();
        let open: Vec<_> = open
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        assert_eq!(open, ["c:4", "b:1", "a:1"]);
    }

    #[test]
    fn this_runners_tasks_carry_their_hold_and_the_actions_sent_at_their_generation() {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO runner (id, name) VALUES (1, 'here');
             INSERT INTO claims (key, runner, request, hold, published)
               VALUES ('k1', 'here', 'r1', 'waiting', 'kept'), ('k2', 'here', 'r2', 'waiting', NULL),
                      ('k1x', 'there', 'r3', 'kept', NULL);
             INSERT INTO remote_task_submissions (submission, runner, key, generation, act, sent)
               VALUES ('s2', 'here', 'k1', 2, 'resume', '2026-11-21T10:02:00Z'),
                      ('s1', 'here', 'k1', 2, 'say', '2026-11-21T10:01:00Z'),
                      ('s0', 'here', 'k1', 1, 'cancel', '2026-11-21T10:00:00Z'),
                      ('s3', 'there', 'k2', 1, 'cancel', '2026-11-21T10:00:00Z'),
                      ('s4', 'here', 'k2', 1, 'release', '2026-11-21T10:00:00Z');",
        )
        .unwrap();
        let mut tasks = json!([
            { "key": "k1", "generation": 2 },
            { "key": "k2", "generation": null },
            { "key": "k3", "generation": 1 },
        ]);
        let local = |tasks: &Value| -> Vec<(Value, Vec<String>)> {
            tasks.as_array().unwrap()[..3]
                .iter()
                .map(|task| {
                    let sent = task["submissions"].as_array().unwrap();
                    let sent = sent
                        .iter()
                        .map(|row| row["submission"].as_str().unwrap().to_owned());
                    (task["hold"].clone(), sent.collect())
                })
                .collect()
        };

        with_remote_tasks(&db, &mut tasks, None).unwrap();

        assert_eq!(
            local(&tasks),
            [
                (json!("kept"), vec!["s1".to_owned(), "s2".to_owned()]),
                (json!("waiting"), vec!["s4".to_owned()]),
                (Value::Null, vec![]),
            ]
        );
        assert_eq!(
            tasks[0]["submissions"][0],
            json!({ "submission": "s1", "act": "say",
            "generation": 2, "text": null, "step": null, "sent": "2026-11-21T10:01:00Z",
            "outcome": null, "why": null, "applied": null })
        );
        assert_eq!(tasks[0]["runner"], "here");
    }
}
