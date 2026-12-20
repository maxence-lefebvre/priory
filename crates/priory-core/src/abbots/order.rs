//! The order a person keeps the abbots in, which `POST /api/abbots/order` saves and
//! `GET /api/abbots/order` reads, so every device draws the rail the same way.

use rusqlite::{Connection, OptionalExtension};

/// The socket line of `POST /api/abbots/order`: `{"abbot_order": {"person": ..., "ids": [...]}}`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub abbot_order: Order,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub person: String,
    pub ids: Vec<String>,
}

/// Replaces `order.person`'s order with `order.ids`.
pub fn put(db: &Connection, order: &Order) -> rusqlite::Result<String> {
    let ids = serde_json::to_string(&order.ids).expect("a list of ids serializes");
    db.execute(
        "INSERT INTO abbot_orders (person, ids) VALUES (?1, ?2)
         ON CONFLICT (person) DO UPDATE SET ids = excluded.ids",
        [&order.person, &ids],
    )?;
    Ok(format!("{} saved the abbots' order", order.person))
}

/// The ids `person` last saved, first in the rail first, or none.
pub fn get(db: &Connection, person: &str) -> rusqlite::Result<Vec<String>> {
    let ids: Option<String> = db
        .query_row(
            "SELECT ids FROM abbot_orders WHERE person = ?1",
            [person],
            |row| row.get(0),
        )
        .optional()?;
    // The daemon wrote the text, so only a hand-edited file holds another shape.
    Ok(ids
        .and_then(|ids| serde_json::from_str(&ids).ok())
        .unwrap_or_default())
}

/// The ids of `ids` that `known` holds, each once, in the order `ids` gives.
pub fn known(ids: impl IntoIterator<Item = String>, known: impl Fn(&str) -> bool) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for id in ids {
        if known(&id) && !kept.contains(&id) {
            kept.push(id);
        }
    }
    kept
}
