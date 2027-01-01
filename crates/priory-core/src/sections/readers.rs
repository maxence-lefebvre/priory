//! Who reads a person's new comments on a report: its task while it has not ended, else the abbot
//! that wrote it, when that abbot takes messages, else nobody. And which runs write in its threads.

use priory_factory::factory::Factory;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// The runner feature that says a runner sends comments on its ended tasks' reports to their
/// abbot, so another machine's read can say so.
pub const FEATURE: &str = "report-abbot-comments";

const ENDED: [&str; 3] = ["done", "failed", "dropped"];

/// Who reads a new comment on a report.
#[derive(Debug, PartialEq)]
pub(crate) enum Reader {
    /// The report's task, which has not ended.
    Task,
    /// The abbot with this id, which wrote the report of a task that ended.
    Abbot(String),
    /// Nobody, and why.
    Nobody(String),
}

/// Whether an abbot takes a message: `None` for an abbot the factory lacks.
pub(crate) type Takes<'a> = &'a dyn Fn(&str) -> Option<bool>;

/// Who reads a comment on task `task`'s report, in `state`, whose writer is abbot `abbot`.
pub(crate) fn reader(task: &str, state: &str, abbot: Option<&str>, takes: Takes) -> Reader {
    if !ENDED.contains(&state) {
        return Reader::Task;
    }
    let Some(abbot) = abbot else {
        return Reader::Nobody(format!(
            "task {task} is {state}, and no abbot wrote its report"
        ));
    };
    match takes(abbot) {
        Some(true) => Reader::Abbot(abbot.to_owned()),
        Some(false) => Reader::Nobody(format!(
            "task {task} is {state}, and its abbot {abbot} owns no message trigger"
        )),
        None => Reader::Nobody(format!(
            "task {task} is {state}, and its abbot {abbot} is no longer in the factory"
        )),
    }
}

/// Whether `factory`'s abbot `id` takes a message: it has a message trigger.
pub(crate) fn takes(factory: &Factory, id: &str) -> Option<bool> {
    factory.abbots.contains_key(id).then(|| {
        let trigger = priory_factory::abbots::messages(id);
        factory.triggers.contains_key(&trigger)
    })
}

/// Who reads a comment on task `task`'s report of this machine, whose task is in `state`.
pub(crate) fn local(
    db: &Connection,
    factory: &Factory,
    task: i64,
    state: &str,
) -> rusqlite::Result<Reader> {
    let abbot: Option<String> = db
        .query_row(
            "SELECT abbot FROM report_heads WHERE task = ?1",
            [task],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let takes = |id: &str| takes(factory, id);
    Ok(reader(&task.to_string(), state, abbot.as_deref(), &takes))
}

/// `report`, as `show` gives it, with `reader`: who reads a new comment on it, as its `kind`, `task`,
/// `abbot` or `nobody`, and as `task` the task's state once it ended. An abbot has its `id`, `name` and what
/// `abbot` gives of it. Left out for another runner's report when this machine knows no state of
/// its task, or when that runner does not say it sends comments to abbots.
pub fn attach(
    db: &Connection,
    mut report: Value,
    takes: Takes,
    abbot: &dyn Fn(&str) -> rusqlite::Result<Value>,
) -> rusqlite::Result<Value> {
    let state = match report["runner"].as_str() {
        None => db
            .query_row(
                "SELECT state FROM tasks WHERE id = ?1",
                [report["task"].as_i64()],
                |row| row.get::<_, String>(0),
            )
            .optional()?,
        Some(runner) => {
            let state = db
                .query_row(
                    "SELECT state FROM held_states WHERE key = ?1 AND runner = ?2",
                    params![report["key"].as_str(), runner],
                    |row| row.get::<_, String>(0),
                )
                .optional()?;
            let sends = crate::runners::wants::has(db, runner, FEATURE)?;
            state.filter(|state| sends || !ENDED.contains(&state.as_str()))
        }
    };
    let Some(state) = state else {
        return Ok(report);
    };
    let task = match &report["task"] {
        Value::String(task) => task.clone(),
        task => task.to_string(),
    };
    let writer = report["writer"]["abbot"]["id"].as_str().map(str::to_owned);
    report["reader"] = match reader(&task, &state, writer.as_deref(), takes) {
        Reader::Task => json!({ "kind": "task" }),
        Reader::Abbot(id) => {
            let mut shown = abbot(&id)?;
            shown["id"] = json!(id);
            if shown["name"].is_null() {
                shown["name"] = report["writer"]["abbot"]["name"].clone();
            }
            json!({ "kind": "abbot", "task": state, "abbot": shown })
        }
        Reader::Nobody(why) => json!({ "kind": "nobody", "task": state, "why": why }),
    };
    Ok(report)
}

/// Why the live run with session `session` may not make `remark` on task `task`'s report, if it may
/// not. A run comments or replies on its own task's report. A run of an abbot's task also replies in
/// the threads of every report that abbot wrote.
pub(super) fn run_refused(
    tx: &Transaction,
    factory: &priory_factory::factory::Factory,
    remark: super::Remark,
    session: &str,
    task: i64,
) -> rusqlite::Result<Option<String>> {
    let run: Option<(i64, String, Option<String>)> = tx
        .query_row(
            "SELECT runs.task, tasks.trigger, json_extract(tasks.labels, '$.abbot')
             FROM runs JOIN tasks ON tasks.id = runs.task
             WHERE runs.session = ?1 AND runs.ended IS NULL",
            [session],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let writes = matches!(remark, super::Remark::Comment | super::Remark::Reply);
    if run.as_ref().is_some_and(|(own, ..)| *own == task) && writes {
        return Ok(None);
    }
    let abbot = run.and_then(|(_, trigger, label)| {
        label.or_else(|| priory_factory::abbots::owner(factory, &trigger).map(str::to_owned))
    });
    let Some(abbot) = abbot else {
        return Ok(Some(format!(
            "comment: a run comments or replies only on its own task's report, and run {session} \
             is no live run of task {task}. Priory changed nothing."
        )));
    };
    let wrote: Option<String> = tx
        .query_row(
            "SELECT abbot FROM report_heads WHERE task = ?1",
            [task],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    if remark == super::Remark::Reply && wrote.as_deref() == Some(abbot.as_str()) {
        return Ok(None);
    }
    let verb = serde_json::to_value(remark).expect("a remark serializes");
    Ok(Some(format!(
        "comment: a run of abbot {abbot} comments or replies on its own task's report, and only \
         replies in the threads of the other reports {abbot} wrote, so run {session} may not {} \
         on task {task}'s report. Priory changed nothing.",
        verb.as_str().unwrap_or_default()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_goes_to_the_task_until_it_ends_then_to_an_abbot_that_takes_messages() {
        let takes = |id: &str| match id {
            "lark" => Some(true),
            "mute" => Some(false),
            _ => None,
        };
        assert_eq!(reader("7", "running", None, &takes), Reader::Task);
        assert_eq!(reader("7", "asleep", Some("gone"), &takes), Reader::Task);
        for state in ENDED {
            assert_eq!(
                reader("7", state, Some("lark"), &takes),
                Reader::Abbot("lark".into())
            );
        }
        let cases = [
            (None, "task 7 is done, and no abbot wrote its report"),
            (
                Some("mute"),
                "task 7 is done, and its abbot mute owns no message trigger",
            ),
            (
                Some("gone"),
                "task 7 is done, and its abbot gone is no longer in the factory",
            ),
        ];
        for (abbot, why) in cases {
            assert_eq!(
                reader("7", "done", abbot, &takes),
                Reader::Nobody(why.into())
            );
        }
    }
}
