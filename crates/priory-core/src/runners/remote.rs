//! Other runners' asks and tasks, as this runner shows them.

use super::{Refused, WAITING, diocese, lapsed, me, posts, stories};
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_intake::intake::{self};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// A mirrored ask as the listings show it: `<runner>:<ask>` as its id, its runner, when that
/// runner was last seen alive, and the writes sent to it from any machine with their outcome.
/// Its `task` stays the task's id on its own runner.
pub(super) fn remote_row(
    db: &Connection,
    runner: &str,
    ask: i64,
    mut listed: Value,
) -> rusqlite::Result<Value> {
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
    listed["last_seen"] = json!(last_seen(db, runner)?);
    listed["submissions"] = crate::listing::rows(
        db,
        "SELECT submission, verb, revision, text, sent, outcome, why, applied
         FROM remote_submissions WHERE runner = ?1 AND ask = ?2 ORDER BY sent, submission",
        params![runner, ask],
    )?;
    listed["comment_submissions"] = crate::listing::rows(
        db,
        "SELECT submission, verb, revision, comment, file, first, last, body, sent, outcome, why,
                applied
         FROM remote_comment_submissions WHERE runner = ?1 AND ask = ?2
         ORDER BY sent, submission",
        params![runner, ask],
    )?;
    Ok(listed)
}

/// Every mirrored ask, open or closed since `since` when given, oldest first.
pub(crate) fn remote_rows(db: &Connection, since: Option<&str>) -> rusqlite::Result<Vec<Value>> {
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
    let mut rows = Vec::new();
    for (runner, ask, data) in mirrored {
        let Ok(listed) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        let closed = ["answered_at", "withdrawn_at", "since"]
            .into_iter()
            .find_map(|field| listed[field].as_str());
        let shown = listed["state"] == "open"
            || since.is_none_or(|since| closed.is_some_and(|closed| closed >= since));
        if shown {
            rows.push(remote_row(db, &runner, ask, listed)?);
        }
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
        let id = db.query_row("SELECT max(id) FROM tasks WHERE key = ?1", [key], |row| {
            row.get::<_, Option<i64>>(0)
        })?;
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
    for task in list.iter_mut() {
        task["submissions"] = task_submissions(
            db,
            &me,
            task["key"].as_str().unwrap_or_default(),
            task["generation"].as_i64(),
        )?;
        let hold = db
            .query_row(
                // What the owner last published, before it reads it back from the log.
                "SELECT coalesce(published, hold) FROM claims WHERE key = ?1 AND runner = ?2",
                params![task["key"].as_str(), me],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        task["runner"] = json!(me);
        task["hold"] = json!(hold);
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
    for ask in remote_rows(db, None)? {
        if ask["state"] != "open" {
            continue;
        }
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
}
