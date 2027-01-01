//! What the web view shows of journals: each trigger's journal, a page of its entries, and its
//! documents.

use super::limits::used;
use super::{COUNT, JOURNAL_LIMIT};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// How many entries a page of the web view's journal holds.
const PAGE: i64 = 50;

/// Each trigger whose journal holds an entry or a document: its counts, the bytes it uses of
/// `JOURNAL_LIMIT`, its last write and its newest entry's body, newest write first.
pub fn listed(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    let triggers: Vec<String> = db
        .prepare(
            "SELECT trigger FROM (SELECT trigger, written FROM journal_entries
                                  UNION ALL SELECT trigger, written FROM journal_documents)
             GROUP BY trigger ORDER BY max(written) DESC, trigger",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    triggers
        .into_iter()
        .map(|trigger| {
            let (entries, documents, written, last): (i64, i64, String, Option<String>) = db
                .query_row(
                    "SELECT (SELECT count(*) FROM journal_entries WHERE trigger = ?1),
                            (SELECT count(*) FROM journal_documents WHERE trigger = ?1),
                            (SELECT max(written) FROM (SELECT written FROM journal_entries WHERE trigger = ?1
                              UNION ALL SELECT written FROM journal_documents WHERE trigger = ?1)),
                            (SELECT body FROM journal_entries WHERE trigger = ?1
                             ORDER BY seq IS NULL DESC, seq DESC, rowid DESC LIMIT 1)",
                    [&trigger],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )?;
            Ok(json!({
                "trigger": trigger,
                "entries": entries,
                "documents": documents,
                "bytes": used(db, &trigger, None, false)?,
                "limit": JOURNAL_LIMIT,
                "written": written,
                "summary": last.and_then(|body| serde_json::from_str::<Value>(&body).ok()).map(|body| summary(&body)),
            }))
        })
        .collect()
}

/// An entry's one-line summary: its body's `summary` string when it has one, else the first
/// non-blank line of its body as text, or of its JSON.
pub fn summary(body: &Value) -> String {
    let text = match body {
        Value::Object(fields) => match fields.get("summary") {
            Some(Value::String(summary)) if !summary.trim().is_empty() => summary.clone(),
            _ => body.to_string(),
        },
        Value::String(text) => text.clone(),
        body => body.to_string(),
    };
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .to_owned()
}

/// The newest task of this runner that has key `?`, for a journal row's link: none for a person's
/// import, or a task another runner holds.
const TASK_ID: &str = "(SELECT max(id) FROM tasks WHERE key = task AND task != '')";

/// A page of trigger `trigger`'s entries, newest first, this runner's own on their way before the
/// applied ones: those of kind `kind` when given, after cursor `before` when given. A cursor of 0 or
/// more is a log position, before which applied entries follow. A negative cursor is minus the row
/// of an own entry, after which the older own entries and then every applied one follow. `next` is
/// the `before` of the page after, null at the end.
pub fn page(
    db: &Connection,
    trigger: &str,
    before: Option<i64>,
    kind: Option<&str>,
) -> rusqlite::Result<Value> {
    let me = crate::runners::me(db)?;
    let rows: Vec<(Value, i64)> = db
        .prepare(&format!(
            "SELECT id, kind, body, task, runner, written, seq, {TASK_ID}, rowid, {COUNT},
               (SELECT about FROM journal_abouts WHERE journal_abouts.id = journal_entries.id)
             FROM journal_entries
             WHERE trigger = ?1 AND (?2 IS NULL OR kind = ?2)
               AND (?3 IS NULL OR (?3 >= 0 AND seq < ?3)
                    OR (?3 < 0 AND (seq IS NOT NULL OR rowid < -?3)))
             ORDER BY seq IS NULL DESC, seq DESC, rowid DESC LIMIT ?4"
        ))?
        .query_map(params![trigger, kind, before, PAGE + 1], |row| {
            let body: String = row.get(2)?;
            let seq = row
                .get::<_, Option<i64>>(6)?
                .unwrap_or(-row.get::<_, i64>(8)?);
            let mut entry = json!({
                "id": row.get::<_, String>(0)?,
                "kind": row.get::<_, String>(1)?,
                "body": serde_json::from_str::<Value>(&body).unwrap_or(Value::Null),
                "task": row.get::<_, String>(3)?,
                "runner": row.get::<_, Option<String>>(4)?,
                "written": row.get::<_, String>(5)?,
                "seq": row.get::<_, Option<i64>>(6)?,
                "task_id": row.get::<_, Option<i64>>(7)?,
                "count": row.get::<_, i64>(9)?,
            });
            if let Some(about) = row.get::<_, Option<String>>(10)? {
                entry["about"] = named(&about, me.as_deref());
            }
            Ok((entry, seq))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let more = rows.len() > PAGE as usize;
    let rows = &rows[..rows.len().min(PAGE as usize)];
    let next = rows.last().map(|(_, cursor)| *cursor).filter(|_| more);
    let kinds: Vec<String> = db
        .prepare("SELECT DISTINCT kind FROM journal_entries WHERE trigger = ?1 ORDER BY kind")?
        .query_map([trigger], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let entries: Vec<&Value> = rows.iter().map(|(entry, _)| entry).collect();
    Ok(json!({ "trigger": trigger, "kinds": kinds, "entries": entries, "next": next }))
}

/// A message's report as the journal keeps it, with `report`, its task as this machine names it:
/// its number when it is this machine's, else `RUNNER:TASK`.
fn named(about: &str, me: Option<&str>) -> Value {
    let mut about: Value = serde_json::from_str(about).unwrap_or(Value::Null);
    let (Some(task), runner) = (about["task"].as_i64(), about["runner"].as_str()) else {
        return Value::Null;
    };
    about["report"] = match runner.filter(|runner| Some(*runner) != me) {
        Some(runner) => format!("{runner}:{task}"),
        None => task.to_string(),
    }
    .into();
    about
}

/// Trigger `trigger`'s documents by name, each without its body: its size, time and the task
/// that put it.
pub fn listed_documents(db: &Connection, trigger: &str) -> rusqlite::Result<Value> {
    let documents: Vec<Value> = db
        .prepare(&format!(
            "SELECT name, length(CAST(body AS BLOB)), task, runner, written, {TASK_ID}
             FROM journal_documents WHERE trigger = ?1 ORDER BY name"
        ))?
        .query_map([trigger], |row| {
            Ok(json!({
                "name": row.get::<_, String>(0)?,
                "bytes": row.get::<_, i64>(1)?,
                "task": row.get::<_, String>(2)?,
                "runner": row.get::<_, Option<String>>(3)?,
                "written": row.get::<_, String>(4)?,
                "task_id": row.get::<_, Option<i64>>(5)?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(json!({ "trigger": trigger, "documents": documents }))
}

/// Trigger `trigger`'s document `name` with its body, or none.
pub fn opened_document(
    db: &Connection,
    trigger: &str,
    name: &str,
) -> rusqlite::Result<Option<Value>> {
    db.query_row(
        "SELECT body FROM journal_documents WHERE trigger = ?1 AND name = ?2",
        [trigger, name],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map(|body| {
        body.map(|body| {
            let body = serde_json::from_str::<Value>(&body).unwrap_or(Value::Null);
            json!({ "trigger": trigger, "name": name, "body": body })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journals::fixtures::*;
    use herdr_bus::Message;
    use priory_intake::intake::JOURNAL_APPENDED;

    #[test]
    fn a_page_lists_entries_newest_first_by_kind_and_ends_with_no_next() {
        let mut db = runner("daily");
        let log: Vec<Message> = (0..PAGE + 5)
            .map(|n| {
                written(
                    JOURNAL_APPENDED,
                    if n % 2 == 0 { "run" } else { "note" },
                    json!({ "n": n }),
                )
            })
            .collect();
        fold(&mut db, &log);
        let first = page(&db, "daily", None, None).unwrap();
        assert_eq!(first["entries"].as_array().unwrap().len(), PAGE as usize);
        assert_eq!(first["entries"][0]["body"]["n"], PAGE + 4);
        assert_eq!(first["kinds"], json!(["note", "run"]));
        let rest = page(&db, "daily", first["next"].as_i64(), None).unwrap();
        assert_eq!(rest["entries"].as_array().unwrap().len(), 5);
        assert_eq!(rest["next"], Value::Null);
        let notes = page(&db, "daily", None, Some("note")).unwrap();
        assert!(
            notes["entries"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["kind"] == "note")
        );
        assert_eq!(
            notes["entries"][0]["task_id"], 1,
            "a run's entry links its task"
        );
        db.execute(
            "INSERT INTO tasks (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES (?1, 'w', 'work', 'done', 'now', 'l', 0, 'daily', 's2', 'now')",
            [KEY],
        )
        .unwrap();
        let again = page(&db, "daily", None, None).unwrap();
        assert_eq!(
            again["entries"][0]["task_id"], 2,
            "the newest task of a key gets the link"
        );
        assert_eq!(
            again["entries"].as_array().unwrap().len(),
            PAGE as usize,
            "no row repeats"
        );
    }

    #[test]
    fn pages_list_every_own_entry_on_its_way_then_the_applied_ones() {
        let factory = factory();
        let mut db = runner("daily");
        let applied: Vec<Message> = (0..3)
            .map(|n| written(JOURNAL_APPENDED, "run", json!({ "n": n })))
            .collect();
        fold(&mut db, &applied);
        for n in 0..=PAGE {
            own(
                &mut db,
                &factory,
                "journal_append",
                json!({ "kind": "run", "body": { "own": n } }),
            );
        }
        let mut seen = Vec::new();
        let mut before = None;
        loop {
            let read = page(&db, "daily", before, None).unwrap();
            seen.extend(
                read["entries"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|entry| entry["body"].clone()),
            );
            match read["next"].as_i64() {
                Some(next) => before = Some(next),
                None => break,
            }
        }
        let mut expected: Vec<Value> = (0..=PAGE).rev().map(|n| json!({ "own": n })).collect();
        expected.extend((0..3).rev().map(|n| json!({ "n": n })));
        assert_eq!(seen, expected);
    }

    #[test]
    fn a_messages_report_is_named_as_the_machine_that_reads_it_names_it() {
        let about = r#"{"task":7,"runner":"desk","series":null,"date":null}"#;
        assert_eq!(named(about, Some("desk"))["report"], "7");
        assert_eq!(named(about, Some("lab"))["report"], "desk:7");
        assert_eq!(named(about, None)["report"], "desk:7");
        assert_eq!(
            named(r#"{"task":7,"runner":null}"#, Some("lab"))["report"],
            "7"
        );
    }

    #[test]
    fn a_summary_is_the_bodys_summary_string_else_its_first_line() {
        assert_eq!(summary(&json!({ "summary": "Sent\nit", "n": 1 })), "Sent");
        assert_eq!(summary(&json!({ "summary": 7 })), r#"{"summary":7}"#);
        assert_eq!(summary(&json!("\n# Notes\nkept")), "# Notes");
        assert_eq!(summary(&json!([1, 2])), "[1,2]");
    }
}
