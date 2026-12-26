//! The inbox and the events that reached no task.

use super::rows;
use crate::{post, state};
use jiff::Timestamp;
use priory_intake::intake::CHECKED;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// Every inbox message and report after sequence number `since`, oldest first.
pub fn inbox(db: &Connection, since: i64) -> rusqlite::Result<Value> {
    rows(
        db,
        "SELECT seq, type, subject, task, outcome, time,
           CASE type WHEN ?2 THEN json_extract(data, '$.line')
             WHEN ?3 THEN 'dropped by ' || json_extract(data, '$.script')
               || coalesce(': ' || coalesce(json_extract(data, '$.reason'),
                 json_extract(data, '$.failed')), '') END AS line, read
         FROM inbox WHERE seq > ?1 ORDER BY seq",
        params![since, post::REPORT, priory_intake::pre::DROPPED],
    )
}

/// The events after sequence number `since` that reached no task and changed nothing. `owned`
/// groups them by the resource each names first, newest first, when a task owned or subscribed to
/// it: with that task and the command that routes the next event. `other` counts the rest per
/// source, since no task ever owned them.
/// `unheard` groups by task what a task kept and no agent read: see `unheard_events`.
/// `outsider` lists the comments and reviews from outside the repository, newest first.
pub fn unrouted(db: &Connection, since: i64, now: Timestamp) -> rusqlite::Result<Value> {
    within(db, since, None, now)
}

/// [`unrouted`] over the 24 hours the desk counts its Unrouted, Unheard and Dropped rows from, so
/// the web's Unrouted filter lists what its chip and the desk count.
pub fn unrouted_today(db: &Connection, now: Timestamp) -> rusqlite::Result<Value> {
    let from = (now - jiff::SignedDuration::from_hours(24)).to_string();
    let to = now.to_string();
    within(db, before_day(db, &from)?, Some((&from, &to)), now)
}

fn within(
    db: &Connection,
    since: i64,
    window: Option<(&str, &str)>,
    now: Timestamp,
) -> rusqlite::Result<Value> {
    let mut owned: Vec<(String, Value, Vec<Value>)> = Vec::new();
    let mut other: Vec<(String, usize)> = Vec::new();
    let mut dropped = dropped_requests(db, since)?;
    if let Some((from, _)) = window {
        dropped.retain(|drop| drop["time"].as_str() >= Some(from));
    }
    let sources: Vec<&Value> = dropped.iter().map(|drop| &drop["event"]["seq"]).collect();
    for (resource, event) in unrouted_events(db, since, window)? {
        if let Some((_, _, events)) = owned.iter_mut().find(|(named, ..)| *named == resource) {
            events.push(event);
            continue;
        }
        if let Some(task) = owner(db, &resource)? {
            owned.push((resource, task, vec![event]));
            continue;
        }
        // A trigger wanted it: `dropped` lists it with the script's reason.
        if sources.contains(&&event["seq"]) {
            continue;
        }
        let source = resource.split(':').next().unwrap_or_default().to_owned();
        match other.iter_mut().find(|(named, _)| *named == source) {
            Some((_, count)) => *count += 1,
            None => other.push((source, 1)),
        }
    }
    other.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let owned: Vec<Value> = owned
        .into_iter()
        .map(|(resource, task, events)| {
            let request_text = request_text(&resource, &events);
            let follow_up = follow_up(&task, &resource, request_text.as_deref());
            json!({
                "resource": resource, "task": task, "events": events,
                "follow_up": follow_up, "request_text": request_text,
            })
        })
        .collect();
    let other: Vec<Value> = other
        .into_iter()
        .map(|(source, events)| json!({ "source": source, "events": events }))
        .collect();
    let mut unheard: Vec<(Value, bool, Vec<Value>)> = Vec::new();
    for (task, asking, event) in unheard_events(db, since, window, now)? {
        match unheard
            .iter_mut()
            .find(|(named, _, _)| named["id"] == task["id"])
        {
            Some((_, _, events)) => events.push(event),
            None => unheard.push((task, asking, vec![event])),
        }
    }
    let unheard: Vec<Value> = unheard
        .into_iter()
        .map(|(task, asking, events)| {
            let state = task["state"].as_str().unwrap_or_default();
            // A task at a step a person decides shows its events on that step's ask.
            let say_text =
                (["asleep", "blocked"].contains(&state) && !asking).then_some(UNHEARD_SAY);
            let request_text = (state == "done")
                .then(|| request_text(task["key"].as_str().unwrap_or_default(), &events))
                .flatten();
            let follow_up = unheard_follow_up(&task, say_text, request_text.as_deref());
            json!({
                "task": task, "events": events, "follow_up": follow_up,
                "say_text": say_text, "request_text": request_text,
            })
        })
        .collect();
    Ok(json!({
        "unrouted": { "owned": owned, "dropped": dropped, "other": other, "unheard": unheard },
        "outsider": outsider_events(db, since, window)?,
    }))
}

/// How long a kept event waits for an agent before `unheard_events` lists it: a few polls, so a
/// task about to start or wake is not listed.
const UNHEARD_AFTER: jiff::SignedDuration = jiff::SignedDuration::from_mins(5);

/// Each event after `since`, and within `window` (from, to) when given, newest first, that a task
/// that is not running kept, itself or through a subscription, that no prompt carries and no wait took, written more than
/// `UNHEARD_AFTER` before `now` by someone other than the agent, with its task. Only what people
/// say, edit and close counts: checks and pushes stay with the checks gate, and an item a decision
/// model settled waits for the task's next prompt by design. Each comes with whether
/// its task waits on a step's ask.
pub(super) fn unheard_events(
    db: &Connection,
    since: i64,
    window: Option<(&str, &str)>,
    now: Timestamp,
) -> rusqlite::Result<Vec<(Value, bool, Value)>> {
    let kinds = state::OWN_KEY
        .iter()
        .chain([&priory_intake::request::REQUESTED])
        .collect::<Vec<_>>();
    let kinds = serde_json::to_string(&kinds).expect("kinds serialize");
    let before = (now - UNHEARD_AFTER).to_string();
    let (from, to) = window.unzip();
    let mut statement = db.prepare(
        "WITH kept (seq, task) AS (
           SELECT seq, task FROM inbox WHERE outcome = 'kept' AND outbox IS NULL AND seq > ?1
           UNION ALL SELECT seq, task FROM subscription_deliveries
             WHERE outcome = 'kept' AND outbox IS NULL AND seq > ?1)
         SELECT inbox.seq, inbox.type, inbox.subject, inbox.time, inbox.data,
           tasks.id, tasks.key, tasks.state, tasks.workflow,
           EXISTS (SELECT 1 FROM asks WHERE asks.task = tasks.id AND kind = 'step'
             AND answer IS NULL AND withdrawn IS NULL)
         FROM kept JOIN inbox ON inbox.seq = kept.seq JOIN tasks ON tasks.id = kept.task
         WHERE tasks.state != 'running'
           AND inbox.seq > ?1
           AND (?2 IS NULL OR julianday(inbox.time) BETWEEN julianday(?2) AND julianday(?3))
           AND inbox.type IN (SELECT value FROM json_each(?4))
           AND julianday(inbox.time) <= julianday(?5)
           AND coalesce(json_extract(inbox.data, '$.agent'), 0) != 1
           AND coalesce(json_extract(inbox.data, '$.decided.class'), '') != 'nothing-to-do'
           AND inbox.seq NOT IN (SELECT inbox FROM waits WHERE task = kept.task
             AND inbox IS NOT NULL)
         ORDER BY inbox.seq DESC",
    )?;
    let mut rows = statement.query(params![since, from, to, kinds, before])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        let (_, event) = event_json(
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            &row.get::<_, String>(4)?,
        );
        let task = json!({
            "id": row.get::<_, i64>(5)?, "key": row.get::<_, String>(6)?,
            "state": row.get::<_, String>(7)?, "workflow": row.get::<_, String>(8)?,
        });
        events.push((task, row.get(9)?, event));
    }
    Ok(events)
}

/// What `priory say` tells an asleep or blocked task that kept unheard events.
const UNHEARD_SAY: &str = "Read the events that came while you slept.";

/// The command that gets a task's unheard events to an agent: `say` with `say_text`, which wakes an
/// asleep task and reaches a blocked one when it resumes; for an ended task, what an unrouted event
/// of it would get. None for a task whose next run reads them anyway.
fn unheard_follow_up(
    task: &Value,
    say_text: Option<&str>,
    request_text: Option<&str>,
) -> Option<String> {
    if let Some(text) = say_text {
        return Some(format!("priory say {} {}", task["id"], quoted(text)));
    }
    match task["state"].as_str().unwrap_or_default() {
        "done" | "failed" | "dropped" => {
            follow_up(task, task["key"].as_str().unwrap_or_default(), request_text)
        }
        _ => None,
    }
}

/// Each comment or review after `since`, and within `window` (from, to) when given, from someone
/// outside the repository, newest first, with who wrote it.
pub(super) fn outsider_events(
    db: &Connection,
    since: i64,
    window: Option<(&str, &str)>,
) -> rusqlite::Result<Value> {
    let (from, to) = window.unzip();
    rows(
        db,
        "SELECT seq, type, subject, time, json_extract(data, '$.actor') AS actor FROM inbox
         WHERE outcome = 'outsider' AND seq > ?1
           AND (?2 IS NULL OR julianday(time) BETWEEN julianday(?2) AND julianday(?3))
         ORDER BY seq DESC",
        params![since, from, to],
    )
}

/// The sequence number before the first inbox row dated from an hour before `from`, found through
/// `inbox_by_day`, so a count of the rows since `from` reads only the end of the inbox. Rows are not
/// in time order. The hour covers a time whose text sorts apart from its instant, as the dropped
/// count compares text.
pub(super) fn before_day(db: &Connection, from: &str) -> rusqlite::Result<i64> {
    db.query_row(BEFORE_DAY, [from], |row| row.get(0))
}

/// [`before_day`]'s query. Without the hint, `min(seq)` walks the rows in seq order from the oldest.
pub(crate) const BEFORE_DAY: &str =
    "SELECT coalesce(min(seq), (SELECT coalesce(max(seq), 0) FROM inbox) + 1) - 1
     FROM inbox INDEXED BY inbox_by_day WHERE julianday(time) >= julianday(?1) - 1.0 / 24";

/// The newest task that owned or subscribed to `resource`, in any state.
pub(super) fn owner(db: &Connection, resource: &str) -> rusqlite::Result<Option<Value>> {
    db.query_row(
        "SELECT id, key, state, workflow FROM tasks
         WHERE id = (SELECT max(task) FROM owned WHERE resource = ?1)",
        [resource],
        |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?, "key": row.get::<_, String>(1)?,
                "state": row.get::<_, String>(2)?, "workflow": row.get::<_, String>(3)?,
            }))
        },
    )
    .optional()
}

/// The command that routes `resource`'s next event, given its owner: revive a failed or dropped
/// one, add a task of the same workflow whose text keys it by `resource` after a done one, else
/// subscribe the active one. None after a done task when no URL can key a new task by it.
fn follow_up(task: &Value, resource: &str, request_text: Option<&str>) -> Option<String> {
    let id = &task["id"];
    match task["state"].as_str().unwrap_or_default() {
        "failed" | "dropped" => Some(format!("priory revive {id}")),
        "done" => request_text.map(|text| {
            let workflow = task["workflow"].as_str().unwrap_or_default();
            format!(
                "priory add --workflow {} {}",
                quoted(workflow),
                quoted(text)
            )
        }),
        _ => Some(format!("priory subscribe {id} {}", quoted(resource))),
    }
}

/// The text of a new task whose key is `resource`: a GitHub or Linear URL, which `priory add`
/// turns into that key, and the newest event's number, so each follow-up is a new request.
fn request_text(resource: &str, events: &[Value]) -> Option<String> {
    let url = match resource.split_once(':')? {
        ("github", pull) => {
            let (repo, number) = pull.rsplit_once('#')?;
            format!("https://github.com/{repo}/issues/{number}")
        }
        ("linear", _) => events
            .iter()
            .find_map(|event| {
                event["url"]
                    .as_str()
                    .filter(|url| url.starts_with("https://linear.app/"))
            })?
            .to_owned(),
        _ => return None,
    };
    Some(format!(
        "Follow up on {url} after event {}",
        events.first()?["seq"]
    ))
}

/// `text` as one shell word: as it is when it holds only safe characters, else single-quoted.
fn quoted(text: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "-_./:#@,+=%".contains(c);
    if !text.is_empty() && !text.starts_with('#') && text.chars().all(safe) {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

const UNROUTED: &str = "SELECT seq, type, subject, time, data FROM inbox
     WHERE task IS NULL AND outcome = 'ignored' AND seq > ?1
       AND (?2 IS NULL OR julianday(time) BETWEEN julianday(?2) AND julianday(?3))
       AND NOT EXISTS (SELECT 1 FROM tasks WHERE tasks.source = inbox.id)
     ORDER BY seq DESC";

/// Each unrouted event after `since`, and within `window` (from, to) when given, newest first,
/// with the first resource it names. An event that names no resource is left out: no task could
/// own it.
fn unrouted_events(
    db: &Connection,
    since: i64,
    window: Option<(&str, &str)>,
) -> rusqlite::Result<Vec<(String, Value)>> {
    let mut statement = db.prepare(UNROUTED)?;
    let (from, to) = window.unzip();
    let mut rows = statement.query(params![since, from, to])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        let data: String = row.get(4)?;
        let (resource, event) =
            event_json(row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, &data);
        let Some(resource) = resource else {
            continue;
        };
        events.push((resource, event));
    }
    Ok(events)
}

/// The first resource of each event [`unrouted_events`] lists, without the rest of the event.
pub(super) fn unrouted_resources(
    db: &Connection,
    since: i64,
    window: (&str, &str),
) -> rusqlite::Result<Vec<String>> {
    let mut statement = db.prepare(UNROUTED)?;
    let mut rows = statement.query(params![since, window.0, window.1])?;
    let mut resources = Vec::new();
    while let Some(row) = rows.next()? {
        let message = message(
            &row.get::<_, String>(1)?,
            row.get(2)?,
            &row.get::<_, String>(4)?,
        );
        resources.extend(crate::route::resources(&message).into_iter().next());
    }
    Ok(resources)
}

/// Each request a trigger's `pre` script dropped after `since`, newest first, with its source event,
/// unless a task has its key since. A view entry is judged once, so nothing else lists it.
pub(super) fn dropped_requests(db: &Connection, since: i64) -> rusqlite::Result<Vec<Value>> {
    let mut statement = db.prepare(
        "SELECT dropped.seq, dropped.time, dropped.data,
           source.seq, source.type, source.subject, source.time, source.data
         FROM inbox AS dropped
         LEFT JOIN inbox AS source ON source.id = json_extract(dropped.data, '$.source')
         WHERE dropped.type = ?1 AND dropped.seq > ?2
           AND NOT EXISTS (SELECT 1 FROM tasks WHERE tasks.key = json_extract(dropped.data, '$.key'))
         ORDER BY dropped.seq DESC",
    )?;
    let mut rows = statement.query(params![priory_intake::pre::DROPPED, since])?;
    let mut dropped = Vec::new();
    while let Some(row) = rows.next()? {
        let data: Value = serde_json::from_str(&row.get::<_, String>(2)?).unwrap_or(Value::Null);
        let event = match row.get::<_, Option<i64>>(3)? {
            Some(seq) => {
                let data: String = row.get(7)?;
                event_json(seq, row.get(4)?, row.get(5)?, row.get(6)?, &data).1
            }
            None => Value::Null,
        };
        dropped.push(json!({
            "seq": row.get::<_, i64>(0)?, "time": row.get::<_, String>(1)?,
            "trigger": data["trigger"], "script": data["script"], "reason": data["reason"],
            "failed": data["failed"], "key": data["key"], "event": event,
        }));
    }
    Ok(dropped)
}

/// An inbox entry as the unrouted listing shows it, with the first resource it names.
fn event_json(
    seq: i64,
    kind: String,
    subject: Option<String>,
    time: String,
    data: &str,
) -> (Option<String>, Value) {
    let message = message(&kind, subject.clone(), data);
    let resource = crate::route::resources(&message).into_iter().next();
    let said = ["body", "text", "title"]
        .iter()
        .find_map(|field| message.data[field].as_str())
        .and_then(|text| text.lines().find(|line| !line.trim().is_empty()))
        .map(str::to_owned)
        .or_else(|| checked(&kind, &message.data));
    let event = json!({
        "seq": seq, "type": kind, "subject": subject,
        "time": time, "line": said, "url": message.data["url"].as_str(),
    });
    (resource, event)
}

/// An inbox entry as routing reads it.
fn message(kind: &str, subject: Option<String>, data: &str) -> herdr_bus::Message {
    let mut message =
        herdr_bus::Message::new(kind, serde_json::from_str(data).unwrap_or(Value::Null));
    message.subject = subject;
    message
}

/// A check run's name and conclusion, `test (ubuntu) failure`, as the line of its event.
fn checked(kind: &str, data: &Value) -> Option<String> {
    let name = data["name"].as_str().filter(|_| kind == CHECKED)?;
    Some(format!("{name} {}", data["conclusion"].as_str()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrouted_events_look_up_the_tasks_by_source() {
        let db = state::memory();
        db.execute_batch(
            r#"INSERT INTO inbox (id, type, time, data, links, outcome) VALUES
               ('taken', 'github.issue.labeled', '2026-01-01T00:00:00Z',
                 '{"repo":"owner/repo","issue":1}', '[]', 'ignored'),
               ('free', 'github.issue.labeled', '2026-01-02T00:00:00Z',
                 '{"repo":"owner/repo","issue":2}', '[]', 'ignored'),
               ('routed', 'github.issue.labeled', '2026-01-03T00:00:00Z',
                 '{"repo":"owner/repo","issue":3}', '[]', 'created');
             INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 's', 'done', 't', 'taken');"#,
        )
        .unwrap();
        let resources = || -> Vec<(String, Value)> {
            unrouted_events(&db, 0, None)
                .unwrap()
                .into_iter()
                .map(|(resource, event)| (resource, event["seq"].clone()))
                .collect()
        };

        let indexed = resources();

        let plan = state::query_plan(&db, UNROUTED);
        assert!(plan.contains("tasks_by_source (source=?)"), "{plan}");
        assert_eq!(indexed, [("github:owner/repo#2".to_owned(), json!(2))]);
        db.execute_batch("DROP INDEX tasks_by_source").unwrap();
        assert_eq!(resources(), indexed);
    }
}
