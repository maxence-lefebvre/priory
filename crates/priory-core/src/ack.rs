use crate::listing;
use crate::trace::{self, Trace};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};

/// `priory ack`: `person` acknowledges the desk's `kind` item `id`, the id the desk lists.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Ack {
    pub ack: Item,
    pub person: String,
}

/// A desk item by its kind and the id the desk lists: a number, or a name such as an outside
/// ask's or `memories`.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Item {
    pub kind: String,
    pub id: Value,
    /// The occurrence the person saw, as the desk's `mark`: a newer one is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
}

/// Records that a person saw an alarm or a warning, without resolving it, and traces it. A second
/// acknowledgement of the same occurrence changes nothing.
pub(crate) fn ack(
    db: &mut Connection,
    ack: &Ack,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let acked = ack_in(&tx, ack, trace)?.map(|acked| acked.reply);
    tx.commit()?;
    Ok(acked)
}

/// What an acknowledgement did: its reply, the item's kind and id as the desk lists them, and
/// whether someone acknowledged the item first.
pub(crate) struct Acked {
    pub(crate) reply: String,
    pub(crate) kind: String,
    pub(crate) item: String,
    pub(crate) before: bool,
    /// The occurrence it acknowledges, as the desk's `mark`.
    pub(crate) mark: Option<String>,
}

/// As `ack`, in `tx`, which the caller commits.
pub(crate) fn ack_in(
    tx: &Transaction,
    ack: &Ack,
    trace: &Trace,
) -> rusqlite::Result<Result<Acked, String>> {
    let Item { kind, id, mark } = &ack.ack;
    let shown = text(id);
    let id = listed_id(tx, kind, id)?;
    let mut items = listing::rows(tx, &listing::desk_items(), [])?;
    let items = items.as_array_mut().expect("rows are an array");
    // The trace names the priority the person saw, a stall's alarm included.
    crate::stall::escalate(items, crate::stall::clock());
    let Some(item) = items
        .iter()
        .find(|item| item["kind"] == *kind && item["id"] == id)
    else {
        let remote = crate::runners::remote_desk_items(tx)?
            .iter()
            .any(|item| item["kind"] == *kind && item["id"] == id);
        return Ok(Err(if remote {
            format!("{kind} {shown} is another runner's: remote asks cannot be acknowledged yet")
        } else {
            format!("{kind} {shown} is not on the desk")
        }));
    };
    let priority = item["priority"].as_str().unwrap_or_default();
    if !matches!(priority, "alarm" | "warning") {
        return Ok(Err(format!(
            "{kind} {shown} is {} {priority}: it needs no acknowledgement",
            if priority == "info" { "an" } else { "a" }
        )));
    }
    let now = item["mark"].as_str();
    if mark.is_some() && mark.as_deref() != now {
        return Ok(Err(format!(
            "{kind} {shown} is a new {priority} since it was seen: look at it, then press Seen again"
        )));
    }
    let item_text = text(&id);
    let acked = |reply: String, before: bool| {
        Ok(Ok(Acked {
            reply,
            kind: kind.clone(),
            item: item_text.clone(),
            before,
            mark: now.map(str::to_owned),
        }))
    };
    if let (Some(by), Some(at)) = (
        item["acknowledged_by"].as_str(),
        item["acknowledged_at"].as_str(),
    ) {
        return acked(
            format!("{kind} {shown} was acknowledged by {by} at {at}"),
            true,
        );
    }
    let at: String = tx.query_row(
        "INSERT OR REPLACE INTO acks (kind, item, mark, by, at)
         VALUES (?1, ?2, ?3, ?4, strftime('%Y-%m-%dT%H:%M:%SZ', 'now')) RETURNING at",
        params![kind, item_text, item["mark"].as_str(), ack.person],
        |row| row.get(0),
    )?;
    let mut data = json!({
        "factory": trace.factory.name,
        "factory_revision": trace.revision,
        "machine": trace.machine,
        "item": { "kind": kind, "id": item_text },
        "priority": priority,
        "by": ack.person,
        "task": item["task"].as_i64().map(|task| task.to_string()),
        "key": item["key"],
    });
    if let Value::Object(fields) = &mut data {
        fields.retain(|_, value| !value.is_null());
    }
    trace::record(tx, trace, "factory.desk.acknowledged", data)?;
    acked(
        format!("{kind} {shown} is acknowledged by {} at {at}", ack.person),
        false,
    )
}

/// The id the desk lists for `id`: an ask with a name lists its name, which its number also finds.
fn listed_id(tx: &Transaction, kind: &str, id: &Value) -> rusqlite::Result<Value> {
    let Some(number) = id.as_i64().filter(|_| kind == "ask") else {
        return Ok(id.clone());
    };
    let name = tx
        .query_row("SELECT name FROM asks WHERE id = ?1", [number], |row| {
            row.get::<_, Option<String>>(0)
        })
        .optional()?
        .flatten();
    Ok(name.map_or_else(|| id.clone(), Value::String))
}

/// An id as `acks` stores it and a message shows it: a name without quotes.
fn text(id: &Value) -> String {
    id.as_str().map_or_else(|| id.to_string(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A factory with only its `factory.toml`, which is all a trace record reads.
    fn factory() -> priory_factory::factory::Factory {
        let dir = std::env::temp_dir().join(format!("priory-ack-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("factory.toml"), "name = \"demo\"\n").unwrap();
        let factory = priory_factory::factory::load(&dir).0;
        std::fs::remove_dir_all(&dir).unwrap();
        factory
    }

    #[test]
    fn acknowledging_a_stall_older_than_5_minutes_traces_it_as_an_alarm() {
        let factory = factory();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
               VALUES (1, 'cli:a', 'build', 'code', 'queued', 'cli', 'a');
             INSERT INTO stalls (id, resource, missing, task, since)
               VALUES (1, 'disk', '3 GB', 1, '2026-01-01T00:00:00Z');",
        )
        .unwrap();
        let ack_of = Ack {
            ack: Item {
                kind: "stall".to_owned(),
                id: json!(1),
                mark: None,
            },
            person: "ana".to_owned(),
        };

        ack(&mut db, &ack_of, &trace).unwrap().unwrap();

        let priority: String = db
            .query_row(
                "SELECT json_extract(event, '$.data.priority') FROM trace
                 WHERE type = 'factory.desk.acknowledged'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(priority, "alarm");
    }
}
