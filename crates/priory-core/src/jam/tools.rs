//! The jam agent's own tools: `queue_move` moves a queued task as `priory move` does, and
//! `ask_release` asks a run that holds a memory grant to finish or release it. Only a run of a jam
//! agent's task may call them, from a process of that run, and each action posts a note a person
//! sees.

use crate::state::Place;
use crate::tools::Call;
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_runtime::peer::{self, Peer};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::Value;

/// The jam agent's task of the live run of `session`, or why the run may not call `tool`.
fn agent(tx: &Transaction, session: &str, tool: &str) -> rusqlite::Result<Result<i64, String>> {
    let run: Option<(i64, String)> = tx
        .query_row(
            "SELECT tasks.id, tasks.trigger FROM runs JOIN tasks ON tasks.id = runs.task
             WHERE runs.session = ?1 AND runs.ended IS NULL ORDER BY runs.id DESC LIMIT 1",
            [session],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(match run {
        None => Err(format!("no live run has session {session}")),
        Some((task, trigger)) if trigger == super::TRIGGER => Ok(task),
        Some(_) => Err(format!(
            "unknown tool {tool}: only a jam agent's run has it"
        )),
    })
}

/// Why `peer` may not call `tool` as the run of `session`: its process is in no run's pane, or in
/// another run's. Off Linux, where the daemon cannot read the sender, the session the call names.
fn sender(peer: Peer, session: &str, tool: &str) -> Option<String> {
    if peer == Peer::Unread && !cfg!(target_os = "linux") {
        return None;
    }
    let why = match peer::session_of(peer) {
        Ok(Some(own)) if own == session => return None,
        Ok(Some(_)) => "it runs in another run's pane".to_owned(),
        Ok(None) => peer::refusal(peer).unwrap_or_else(|| "it runs in no run's pane".to_owned()),
        Err(why) => why,
    };
    Some(format!(
        "{tool}: the process that sent it is not session {session}'s run ({why}). Priory changed nothing."
    ))
}

/// The non-empty string field `name` of `arguments`, trimmed.
fn text<'a>(arguments: &'a Value, name: &str) -> Result<&'a str, String> {
    arguments[name]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("{name} must be a non-empty string"))
}

/// Refuses a field outside `known`.
fn only(arguments: &Value, tool: &str, known: &[&str]) -> Result<(), String> {
    match arguments
        .as_object()
        .and_then(|fields| fields.keys().find(|name| !known.contains(&name.as_str())))
    {
        Some(name) => Err(format!("{tool} takes {}, not {name}", known.join(", "))),
        None => Ok(()),
    }
}

/// The task, band, place and reason of a `queue_move` call.
fn read_move(arguments: &Value) -> Result<(i64, Option<String>, Option<Place>, String), String> {
    only(
        arguments,
        "queue_move",
        &["task", "band", "top", "before", "after", "why"],
    )?;
    let task = arguments["task"]
        .as_i64()
        .ok_or("task must be a task id, an integer")?;
    let band = match &arguments["band"] {
        Value::Null => None,
        Value::String(band) if !band.trim().is_empty() => Some(band.trim().to_owned()),
        _ => return Err("band must be a non-empty string".into()),
    };
    let id = |name: &str| match &arguments[name] {
        Value::Null => Ok(None),
        value => value
            .as_i64()
            .map(Some)
            .ok_or_else(|| format!("{name} must be a task id, an integer")),
    };
    let places = [
        (arguments["top"] == true).then_some(Place::Top),
        id("before")?.map(Place::Before),
        id("after")?.map(Place::After),
    ];
    let mut places = places.into_iter().flatten();
    let place = places.next();
    if places.next().is_some() {
        return Err("give at most one of top, before and after".into());
    }
    if band.is_none() && place.is_none() {
        return Err("queue_move takes a band, a place or both".into());
    }
    Ok((task, band, place, text(arguments, "why")?.to_owned()))
}

/// Where a move put a task, as its note says it.
fn moved_to(band: Option<&str>, place: Option<&Place>) -> String {
    let band = band.map(|band| format!("band {band}"));
    let place = match place {
        Some(Place::Top) => Some("the top".to_owned()),
        Some(Place::Before(other)) => Some(format!("before task {other}")),
        Some(Place::After(other)) => Some(format!("after task {other}")),
        None => None,
    };
    match (band, place) {
        (Some(band), Some(place)) => format!("{band}, at {place}"),
        (Some(only), None) | (None, Some(only)) => only,
        (None, None) => unreachable!("a move has a band or a place"),
    }
}

/// The `queue_move` tool: moves a queued task to a band, a place in its band's order, or both,
/// with the rules of `priory move`, and posts a note that says so.
pub(crate) fn queue_move(
    db: &mut Connection,
    call: &Call,
    peer: Peer,
    runner: Option<&str>,
    now: Timestamp,
) -> rusqlite::Result<Result<String, String>> {
    if let Some(refused) = sender(peer, &call.session, "queue_move") {
        return Ok(Err(refused));
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let me = match agent(&tx, &call.session, "queue_move")? {
        Ok(me) => me,
        Err(refused) => return Ok(Err(refused)),
    };
    let (task, band, place, why) = match read_move(&call.arguments) {
        Ok(read) => read,
        Err(refused) => return Ok(Err(refused)),
    };
    let state: Option<String> = tx
        .query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })
        .optional()?;
    match state.as_deref() {
        Some("queued") => {}
        Some(state) => {
            return Ok(Err(format!(
                "task {task} is {state}: only a queued task moves"
            )));
        }
        None => return Ok(Err(format!("no task {task}"))),
    }
    let to = moved_to(band.as_deref(), place.as_ref());
    if let Err(refused) = crate::state::moved(&tx, task, band.as_deref(), place) {
        return Ok(Err(refused));
    }
    let title = format!("The jam agent moved task {task} to {to}");
    note(&tx, me, &title, &why, runner, now)?;
    tx.commit()?;
    Ok(Ok(format!(
        "task {task} moved to {to}; a person gets a note"
    )))
}

/// The `ask_release` tool: asks the live run of a task that holds a memory grant to finish or
/// release it, as a person's `say` does, and posts a note that says so.
pub(crate) fn ask_release(
    db: &mut Connection,
    call: &Call,
    peer: Peer,
    factory: &Factory,
    runner: Option<&str>,
    now: Timestamp,
) -> rusqlite::Result<Result<String, String>> {
    if let Some(refused) = sender(peer, &call.session, "ask_release") {
        return Ok(Err(refused));
    }
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let me = match agent(&tx, &call.session, "ask_release")? {
        Ok(me) => me,
        Err(refused) => return Ok(Err(refused)),
    };
    if let Err(refused) = only(&call.arguments, "ask_release", &["task", "text"]) {
        return Ok(Err(refused));
    }
    let Some(task) = call.arguments["task"].as_i64() else {
        return Ok(Err("task must be a task id, an integer".into()));
    };
    let text = match text(&call.arguments, "text") {
        Ok(text) => text,
        Err(refused) => return Ok(Err(refused)),
    };
    let length = text.chars().count();
    if length > crate::talk::TEXT_LIMIT {
        return Ok(Err(format!(
            "text is {length} characters; it is at most {}",
            crate::talk::TEXT_LIMIT
        )));
    }
    if task == me {
        return Ok(Err("task is your own task".into()));
    }
    let holder: Option<(String, i64)> = tx
        .query_row(
            "SELECT tasks.state, (SELECT sum(bytes) FROM grants
               WHERE grants.task = tasks.id AND grants.state = 'held')
             FROM tasks WHERE tasks.id = ?1
               AND EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id AND runs.ended IS NULL)
               AND EXISTS (SELECT 1 FROM grants WHERE grants.task = tasks.id
                 AND grants.state = 'held')",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((state, bytes)) = holder else {
        return Ok(Err(format!(
            "task {task} has no live run that holds a memory grant"
        )));
    };
    let sent: i64 = tx.query_row(
        "SELECT count(*) FROM messages WHERE task = ?1 AND other = ?2
         AND julianday(at) > julianday('now', '-1 hour')",
        params![me, task],
        |row| row.get(0),
    )?;
    if sent >= crate::talk::MESSAGES_AN_HOUR {
        return Ok(Err(format!(
            "you asked task {task} {sent} times in the last hour: wait, or tell a person with notify"
        )));
    }
    let message = format!(
        "Task {me}, the jam agent, asks you to finish or release your memory grant: the queue is \
         jammed and its next task waits for room. Its reason follows.\n{}\n{}",
        crate::consult::DATA,
        crate::consult::quoted(text)
    );
    if let Err(refused) = crate::talk::deliver(&tx, task, &state, &message, factory)? {
        return Ok(Err(refused));
    }
    tx.execute(
        "INSERT INTO messages (task, other, at) VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        params![me, task],
    )?;
    let memory = bytes as f64 / (1u64 << 30) as f64;
    let title = format!("The jam agent asked task {task} to release its {memory:.1} GB grant");
    note(&tx, me, &title, text, runner, now)?;
    tx.commit()?;
    Ok(Ok(format!(
        "task {task} has your message; a person gets a note"
    )))
}

/// Posts the note of one action, outside the 10 minute gap of the `notify` tool.
fn note(
    tx: &Transaction,
    task: i64,
    title: &str,
    why: &str,
    runner: Option<&str>,
    now: Timestamp,
) -> rusqlite::Result<()> {
    let title: String = title.chars().take(120).collect();
    let at = now.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    crate::notes::post(tx, task, &title, Some(why), runner, &at)?;
    Ok(())
}
