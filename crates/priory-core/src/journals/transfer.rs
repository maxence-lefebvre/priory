//! `priory journal import` and `priory journal export`: a journal's entries and documents in and
//! out as a person's writes.

use super::limits::{full, refused, used};
use super::{JOURNAL_LIMIT, documents};
use herdr_bus::Message;
use priory_factory::factory::{Factory, Keep};
use priory_intake::intake::{JOURNAL_APPENDED, JOURNAL_PUT};
use rusqlite::Connection;
use serde_json::{Value, json};

/// `priory journal import`: publishes `entries`, each of kind `kind`, in their order, and each of
/// `puts`, to trigger `trigger`'s journal as `person`'s writes. It checks every write before it
/// publishes the first, and refuses a journal that already holds entries, or one of the documents,
/// unless `again`.
#[allow(clippy::too_many_arguments)]
pub fn import(
    factory: &Factory,
    db: &Connection,
    trigger: &str,
    person: &str,
    entries: &[(String, Value)],
    puts: &[(String, Value)],
    again: bool,
) -> Result<String, String> {
    let fail = |error: rusqlite::Error| error.to_string();
    if !factory.triggers.contains_key(trigger) {
        return Err(format!("the factory has no trigger {trigger}"));
    }
    if !again {
        let held: i64 = db
            .query_row(
                "SELECT count(*) FROM journal_entries WHERE trigger = ?1",
                [trigger],
                |row| row.get(0),
            )
            .map_err(fail)?;
        if !entries.is_empty() && held > 0 {
            return Err(format!(
                "the journal of {trigger} already holds {held} entries: pass --again to append these after them"
            ));
        }
        for (name, _) in puts {
            if documents(db, trigger, Some(name)).map_err(fail)?.is_ok() {
                return Err(format!(
                    "the journal of {trigger} already holds document {name}: pass --again to replace it"
                ));
            }
        }
    }
    let keep = factory.triggers[trigger].value.keep();
    let messages = imports(db, trigger, person, keep, entries, puts)?;
    crate::runners::publish_all(factory.log(), &messages).map_err(|(sent, unsent)| {
        // An unconfirmed publish may have reached the log before it failed.
        let (reached, why) = match unsent {
            crate::runners::Unsent::Nothing(why) => (sent.to_string(), why),
            crate::runners::Unsent::Unconfirmed(why) => {
                (format!("between {sent} and {}", sent + 1), why)
            }
        };
        let next = if sent < entries.len() {
            format!(
                "Once `priory journal read --trigger {trigger}` shows the last entry that arrived, rerun with --again and --skip set to how many of the file's entries the journal holds"
            )
        } else {
            "Every entry reached it: rerun with only the --document options and --again".to_owned()
        };
        format!(
            "{why}: {reached} of the {} writes reached the log, entries first. {next}",
            messages.len()
        )
    })?;
    let mut said = format!(
        "imported {} entries into the journal of {trigger}",
        entries.len()
    );
    for (name, body) in puts {
        said += &format!("\nput document {name}, {} bytes", body.to_string().len());
    }
    Ok(said)
}

/// The messages that import `entries`, each a kind and a body, then `puts` into trigger
/// `trigger`'s journal as person `person`, refused whole when one write breaks a limit.
fn imports(
    db: &Connection,
    trigger: &str,
    person: &str,
    keep: Keep,
    entries: &[(String, Value)],
    puts: &[(String, Value)],
) -> Result<Vec<Message>, String> {
    let keep = keep.to_value();
    let writes = entries
        .iter()
        .map(|(kind, body)| (true, kind.as_str(), body))
        .chain(puts.iter().map(|(name, body)| (false, name.as_str(), body)));
    // shortcut: a document that --again replaces counts twice here, which only refuses early near 8 MB.
    let mut bytes = used(db, trigger, None, false).map_err(|error| error.to_string())?;
    let mut messages = Vec::new();
    for (n, (entry, label, body)) in writes.enumerate() {
        let text = body.to_string();
        let what = if entry {
            format!("entry {}", n + 1)
        } else {
            format!("document {label}")
        };
        if let Some(why) = refused(entry, label, text.len()) {
            return Err(format!("{what}: {why}"));
        }
        if crate::screen::holds_secret(&text) || crate::screen::holds_secret(label) {
            return Err(format!(
                "{what} looks like it holds a credential: keep secrets out of a journal"
            ));
        }
        bytes += text.len();
        let mut data = json!({
            "trigger": trigger, "body": body, "person": person, "runner": null, "keep": keep,
        });
        data[if entry { "kind" } else { "name" }] = json!(label);
        let kind = if entry { JOURNAL_APPENDED } else { JOURNAL_PUT };
        messages.push(Message::new(kind, data).subject(trigger.to_owned()));
    }
    if bytes > JOURNAL_LIMIT {
        return Err(full(trigger, bytes));
    }
    Ok(messages)
}

/// Each entry's kind or each document's name, and its body.
pub type Labelled = Vec<(String, Value)>;

/// Trigger `trigger`'s applied entries, oldest first, each `{"kind", "body"}` as `import` reads a
/// line without `--kind`, and its documents by name.
pub fn export(db: &Connection, trigger: &str) -> rusqlite::Result<(Labelled, Labelled)> {
    let read = |sql: &str| -> rusqlite::Result<Labelled> {
        db.prepare(sql)?
            .query_map([trigger], |row| {
                let body: String = row.get(1)?;
                Ok((
                    row.get(0)?,
                    serde_json::from_str(&body).unwrap_or(Value::Null),
                ))
            })?
            .collect()
    };
    Ok((
        read(
            "SELECT kind, body FROM journal_entries WHERE trigger = ?1 AND seq IS NOT NULL ORDER BY seq",
        )?,
        read("SELECT name, body FROM journal_documents WHERE trigger = ?1 ORDER BY name")?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journals::fixtures::*;
    use crate::journals::listed;

    #[test]
    fn an_export_imported_into_an_empty_factory_gives_the_same_journal() {
        let mut a = runner("daily");
        fold(
            &mut a,
            &[
                written(JOURNAL_APPENDED, "run", json!({ "run": 1 })),
                written(JOURNAL_APPENDED, "pick", json!({ "row": "ci" })),
                written(
                    JOURNAL_APPENDED,
                    "run",
                    json!({ "run": 2, "summary": "<b>x</b>" }),
                ),
                written(JOURNAL_PUT, "history", json!({ "seen": [1, 2] })),
                written(JOURNAL_PUT, "notes", json!("# Notes\nkept as text")),
            ],
        );
        let (entries, documents) = export(&a, "daily").unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|(kind, _)| kind.as_str())
                .collect::<Vec<_>>(),
            ["run", "pick", "run"]
        );
        let mut empty = crate::state::memory();
        let log = imports(
            &empty,
            "daily",
            "a-person",
            Keep::DEFAULT,
            &entries,
            &documents,
        )
        .unwrap();
        fold(&mut empty, &log);
        assert_eq!(export(&empty, "daily").unwrap(), (entries, documents));
        let (one, other) = (&listed(&a).unwrap()[0], &listed(&empty).unwrap()[0]);
        for field in ["entries", "documents", "bytes", "summary"] {
            assert_eq!(one[field], other[field], "{field}");
        }
    }
}
