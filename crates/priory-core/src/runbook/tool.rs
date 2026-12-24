//! The agents' `runbook` tool: a task's run opens a standalone runbook, or closes one its own task
//! opened (docs/design/standalone-runbooks.md#how-it-starts). Its arguments are untrusted, so it
//! takes the body of `POST /api/runbooks` and every check of that endpoint.

use super::fold;
use super::write::{New, Runbook};
use crate::tools::Call;
use priory_factory::factory::Factory;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

const ON: &str = "It does not end your turn.";

/// The arguments that close a runbook.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Close {
    key: String,
    close: bool,
    reason: Option<String>,
}

/// The task of a live run: its key, and who the runbook names as its owner.
struct Opener {
    task: String,
    by: String,
}

/// What a `runbook` call asks: to open a runbook, or to close one.
enum Act {
    Open(New),
    Close(Close),
}

/// The act `arguments` ask for, or why they ask for none: a `close` field closes, any other call
/// opens, and a field neither takes is refused.
fn parse(arguments: &Value) -> Result<Act, String> {
    if arguments.get("close").is_none() {
        return serde_json::from_value(arguments.clone())
            .map(Act::Open)
            .map_err(|error| error.to_string());
    }
    let close: Close =
        serde_json::from_value(arguments.clone()).map_err(|error| error.to_string())?;
    if !close.close {
        return Err("close takes true: leave it out to open a runbook".to_owned());
    }
    Ok(Act::Close(close))
}

/// Applies the `runbook` call of the run of `call.session`, publishing on `factory`'s log.
pub(crate) fn tool(
    db: &mut Connection,
    call: &Call,
    factory: &Factory,
) -> rusqlite::Result<Result<String, String>> {
    let act = match parse(&call.arguments) {
        Ok(act) => act,
        Err(refused) => return Ok(Err(refused)),
    };
    let Some(opener) = opener(db, &call.session)? else {
        return Ok(Err(format!("no live run has session {}", call.session)));
    };
    let runners: Vec<String> = factory.runners.keys().cloned().collect();
    let log = (factory.log(), &runners[..]);
    match act {
        Act::Close(close) => {
            let key = keyed(&close.key);
            if let Some(refused) = foreign(db, &key, &opener.task)? {
                return Ok(Err(refused));
            }
            let closed = Runbook::of(log.0, log.1, db, &key, &opener.by)
                .and_then(|runbook| runbook.close(close.reason.as_deref()));
            Ok(closed
                .map(|said| format!("{said}. {ON}"))
                .map_err(String::from))
        }
        Act::Open(new) => {
            // A slug that is no runbook key reaches open, which says why.
            if let Some(key) = new.key.as_deref().map(keyed)
                && fold::runbook_key(&key)
                && let Some(refused) = foreign(db, &key, &opener.task)?
            {
                return Ok(Err(refused));
            }
            let opened = new.open(log, db, &opener.by, Some(&opener.task));
            Ok(opened
                .map(|key| {
                    format!("opened {key}: every runner applies it as it reads the log. {ON}")
                })
                .map_err(String::from))
        }
    }
}

/// `key` as a runbook key: a slug gains `runbook:`.
fn keyed(key: &str) -> String {
    if key.contains(':') {
        key.to_owned()
    } else {
        format!("runbook:{key}")
    }
}

/// Why an agent of `task` may not write to runbook `key`: a batch's runbook, or a standalone one
/// another task or a person opened. None for a key this machine does not know, which `open` takes.
fn foreign(db: &Connection, key: &str, task: &str) -> rusqlite::Result<Option<String>> {
    if !fold::runbook_key(key) {
        return Ok(Some(format!(
            "{key} is no standalone runbook: an agent writes only to a runbook its own task opened"
        )));
    }
    let shown = super::show(db, key)?;
    if shown.is_null() || shown["runbook"]["task"] == task {
        return Ok(None);
    }
    Ok(Some(format!(
        "{key} was opened by {}, not this task: a person closes or reopens it",
        shown["runbook"]["task"].as_str().map_or_else(
            || shown["runbook"]["by"]
                .as_str()
                .unwrap_or("a person")
                .to_owned(),
            |other| format!("task {other}"),
        )
    )))
}

/// The task of the live run of `session`: its key, and the person whose request, such as `priory
/// request`'s, created it, or the key when no person asked for it.
fn opener(db: &mut Connection, session: &str) -> rusqlite::Result<Option<Opener>> {
    let tx = db.transaction()?;
    let Some(run) = crate::tools::live_run(&tx, session)? else {
        return Ok(None);
    };
    let task: String = tx.query_row("SELECT key FROM tasks WHERE id = ?1", [run.task], |row| {
        row.get(0)
    })?;
    let person: Option<String> = tx
        .query_row(
            "SELECT asked.data ->> '$.person' FROM inbox AS created
             JOIN inbox AS asked ON asked.id = created.data ->> '$.source'
             WHERE created.task = ?1 AND created.type = 'factory.task.requested'
               AND asked.data ->> '$.person' IS NOT NULL
             ORDER BY created.seq LIMIT 1",
            params![run.task],
            |row| row.get(0),
        )
        .optional()?;
    Ok(Some(Opener {
        by: person.unwrap_or_else(|| task.clone()),
        task,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn said(arguments: Value) -> String {
        match parse(&arguments) {
            Ok(Act::Open(new)) => format!("open {}", new.title),
            Ok(Act::Close(close)) => format!("close {}", close.key),
            Err(refused) => refused,
        }
    }

    #[test]
    fn a_call_opens_closes_or_is_refused_for_a_field_neither_takes() {
        assert_eq!(
            said(json!({ "title": "Review", "lines": ["#1"] })),
            "open Review"
        );
        assert_eq!(
            said(json!({ "key": "review", "close": true })),
            "close review"
        );
        assert_eq!(
            said(json!({ "key": "review", "close": false })),
            "close takes true: leave it out to open a runbook"
        );
        assert!(
            said(json!({ "title": "Review", "color": "red" })).starts_with("unknown field `color`"),
            "{}",
            said(json!({ "title": "Review", "color": "red" }))
        );
        assert!(
            said(json!({ "key": "review", "close": true, "title": "x" }))
                .starts_with("unknown field `title`")
        );
        assert!(said(json!({ "lines": ["#1"] })).starts_with("missing field `title`"));
        assert!(said(json!("review")).starts_with("invalid type"));
    }

    fn value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            "\\PC{0,12}".prop_map(Value::from),
        ];
        leaf.prop_recursive(2, 16, 4, |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
                proptest::collection::btree_map(
                    prop_oneof![
                        Just("title".to_owned()),
                        Just("key".to_owned()),
                        Just("lines".to_owned()),
                        Just("close".to_owned()),
                        Just("reason".to_owned()),
                        "[a-z]{1,6}",
                    ],
                    inner,
                    0..5,
                )
                .prop_map(|map| Value::Object(map.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #[test]
        fn any_arguments_open_close_or_are_refused_without_panicking(arguments in value()) {
            let _ = said(arguments);
        }
    }
}
