//! What a run and a person read: `journal_read` and `journal_get`, a trigger's entries and
//! documents, and the inbox's journal messages in log order.

use super::{COUNT, PENDING, caller};
use crate::tools::Call;
use priory_factory::factory::Factory;
use rusqlite::{Connection, Transaction, params};
use serde_json::{Value, json};

/// How many entries `journal_read` returns without `last`, and at most.
const READ_DEFAULT: i64 = 20;
const READ_MAX: i64 = 200;

/// An inbox row's `seq`, `id`, `type`, `time` and `data`.
type Row = (i64, String, String, String, String);

/// The inbox's journal messages in log order, only those that applied with `noted`.
pub(super) fn journal_rows(tx: &Transaction, noted: bool) -> rusqlite::Result<Vec<Row>> {
    tx.prepare(
        "SELECT seq, id, type, time, data FROM inbox
         WHERE type IN ('priory.journal.appended', 'priory.journal.put', 'priory.journal.pruned')
           AND (NOT ?1 OR outcome = 'noted')
         ORDER BY seq",
    )?
    .query_map([noted], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
        ))
    })?
    .collect()
}

/// `journal_read` and `journal_get`: the entries or documents of the caller's trigger, or of the
/// trigger `trigger` when the caller's lists it in `[journal] reads`, as JSON.
pub(crate) fn read(
    db: &Connection,
    call: &Call,
    factory: &Factory,
) -> rusqlite::Result<Result<String, String>> {
    let (own, journal) = match caller(db, &call.session, factory)? {
        Ok(caller) => (caller.trigger, caller.journal),
        Err(why) => return Ok(Err(why)),
    };
    let arguments = &call.arguments;
    let text = |name: &str| arguments[name].as_str();
    let trigger = match text("trigger") {
        None => journal,
        Some(other) if other == own || other == journal => other.to_owned(),
        Some(other)
            if factory.triggers[&own]
                .value
                .reads()
                .iter()
                .any(|read| read == other) =>
        {
            other.to_owned()
        }
        Some(other) => {
            return Ok(Err(format!(
                "trigger {own} does not list {other} in [journal] reads, so its runs cannot read the journal of {other}"
            )));
        }
    };
    let read = if call.tool == "journal_read" {
        entries(
            db,
            &trigger,
            arguments["last"].as_i64(),
            text("since"),
            text("kind"),
        )?
    } else {
        documents(db, &trigger, text("name"))?
    };
    Ok(read.map(|value| value.to_string()))
}

/// Trigger `trigger`'s entries, oldest first: the last `last` (20 by default, at most 200), of kind
/// `kind` when given, written at or after the RFC 3339 time `since` when given.
pub fn entries(
    db: &Connection,
    trigger: &str,
    last: Option<i64>,
    since: Option<&str>,
    kind: Option<&str>,
) -> rusqlite::Result<Result<Value, String>> {
    let since = match since.map(str::parse::<jiff::Timestamp>) {
        Some(Err(error)) => return Ok(Err(format!("since is no RFC 3339 time: {error}"))),
        Some(Ok(time)) => Some(time.as_millisecond()),
        None => None,
    };
    let last = last.unwrap_or(READ_DEFAULT).clamp(1, READ_MAX);
    let mut found = db
        .prepare(&format!(
            "SELECT id, kind, body, task, runner, written, {COUNT} FROM journal_entries
             WHERE trigger = ?1 AND (?2 IS NULL OR kind = ?2) AND (?3 IS NULL OR at >= ?3)
             ORDER BY seq IS NULL DESC, seq DESC, rowid DESC LIMIT ?4"
        ))?
        .query_map(params![trigger, kind, since, last], |row| {
            let body: String = row.get(2)?;
            Ok(json!({
                "id": row.get::<_, String>(0)?,
                "kind": row.get::<_, String>(1)?,
                "body": serde_json::from_str::<Value>(&body).unwrap_or(Value::Null),
                "task": row.get::<_, String>(3)?,
                "runner": row.get::<_, Option<String>>(4)?,
                "written": row.get::<_, String>(5)?,
                "count": row.get::<_, i64>(6)?,
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    found.reverse();
    Ok(Ok(json!({ "trigger": trigger, "entries": found })))
}

/// Trigger `trigger`'s document `name`, or the name, size and time of each of its documents. This
/// runner's own put of a name, until it reads it back, stands in for the document it replaces.
pub fn documents(
    db: &Connection,
    trigger: &str,
    name: Option<&str>,
) -> rusqlite::Result<Result<Value, String>> {
    let current = format!(
        "WITH pending AS ({PENDING})
         SELECT name, body, written FROM pending
         UNION ALL
         SELECT name, body, written FROM journal_documents
         WHERE trigger = ?1 AND name NOT IN (SELECT name FROM pending)"
    );
    let rows: Vec<(String, String, String)> = db
        .prepare(&format!(
            "SELECT * FROM ({current}) WHERE ?2 IS NULL OR name = ?2 ORDER BY name"
        ))?
        .query_map(params![trigger, name], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let Some(name) = name else {
        let listed: Vec<Value> = rows
            .iter()
            .map(|(name, body, written)| json!({ "name": name, "bytes": body.len(), "written": written }))
            .collect();
        return Ok(Ok(json!({ "trigger": trigger, "documents": listed })));
    };
    Ok(match rows.into_iter().next() {
        Some((_, body, written)) => Ok(json!({
            "trigger": trigger,
            "name": name,
            "body": serde_json::from_str::<Value>(&body).unwrap_or(Value::Null),
            "written": written,
        })),
        None => Err(format!("the journal of {trigger} holds no document {name}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journals::fixtures::*;
    use priory_intake::intake::{JOURNAL_APPENDED, JOURNAL_PUT};

    #[test]
    fn since_compares_times_not_their_text() {
        let mut a = crate::state::memory();
        let at = |text: &str| text.parse::<jiff::Timestamp>().unwrap();
        let early =
            written(JOURNAL_APPENDED, "run", json!("early")).time(at("2026-11-26T10:00:00.5Z"));
        let late = written(JOURNAL_APPENDED, "run", json!("late")).time(at("2026-11-26T10:00:01Z"));
        fold(&mut a, &[request("daily"), early, late]);
        let read = |since: &str| {
            entries(&a, "daily", None, Some(since), None)
                .unwrap()
                .unwrap()["entries"]
                .as_array()
                .unwrap()
                .len()
        };
        assert_eq!(read("2026-11-26T10:00:00.9Z"), 1);
        assert_eq!(read("2026-11-26T11:00:00+01:00"), 2);
    }

    #[test]
    fn a_run_reads_a_journal_its_trigger_lists_and_is_refused_one_it_does_not() {
        let factory = factory();
        let daily = [
            request("daily"),
            written(JOURNAL_APPENDED, "run", json!(1)),
            written(JOURNAL_PUT, "history", json!("v1")),
        ];
        let reply = |db: &Connection, tool: &str, arguments: Value| {
            let call = Call {
                tool: tool.to_owned(),
                session: "s".to_owned(),
                arguments,
            };
            read(db, &call, &factory).unwrap()
        };
        let mut weekly = runner("weekly");
        fold(&mut weekly, &daily);
        let mut other = runner("other");
        fold(&mut other, &daily);

        let read: Value = serde_json::from_str(
            &reply(&weekly, "journal_read", json!({ "trigger": "daily" })).unwrap(),
        )
        .unwrap();
        assert_eq!(read["trigger"], "daily");
        assert_eq!(read["entries"][0]["body"], 1);
        let got: Value = serde_json::from_str(
            &reply(
                &weekly,
                "journal_get",
                json!({ "trigger": "daily", "name": "history" }),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(got["body"], "v1");
        let own: Value =
            serde_json::from_str(&reply(&weekly, "journal_read", json!({})).unwrap()).unwrap();
        assert_eq!(own["trigger"], "weekly");
        assert_eq!(
            reply(&other, "journal_read", json!({ "trigger": "daily" })),
            Err("trigger other does not list daily in [journal] reads, so its runs cannot read the journal of daily".to_owned())
        );
        assert!(
            reply(&weekly, "journal_get", json!({ "trigger": "other" }))
                .is_err_and(|why| why.starts_with("trigger weekly does not list other"))
        );
    }
}
