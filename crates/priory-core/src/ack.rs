use crate::listing;
use crate::trace::{self, Trace};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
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
}

/// Records that a person saw an alarm or a warning, without resolving it, and traces it. A second
/// acknowledgement of the same occurrence changes nothing.
pub(crate) fn ack(
    db: &mut Connection,
    ack: &Ack,
    trace: &Trace,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Item { kind, id } = &ack.ack;
    let shown = text(id);
    let id = listed_id(&tx, kind, id)?;
    let items = listing::rows(&tx, &listing::desk_items(), [])?;
    let Some(item) = items
        .as_array()
        .expect("rows are an array")
        .iter()
        .find(|item| item["kind"] == *kind && item["id"] == id)
    else {
        let remote = crate::runners::remote_desk_items(&tx)?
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
    if let (Some(by), Some(at)) = (
        item["acknowledged_by"].as_str(),
        item["acknowledged_at"].as_str(),
    ) {
        return Ok(Ok(format!(
            "{kind} {shown} was acknowledged by {by} at {at}"
        )));
    }
    let item_text = text(&id);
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
    trace::record(&tx, trace, "factory.desk.acknowledged", data)?;
    tx.commit()?;
    Ok(Ok(format!(
        "{kind} {shown} is acknowledged by {} at {at}",
        ack.person
    )))
}

/// The id the desk lists for `id`: an ask with a name lists its name, which its number also finds.
fn listed_id(tx: &rusqlite::Transaction, kind: &str, id: &Value) -> rusqlite::Result<Value> {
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
