//! An abbot's page, its avatar and what a person says to it.

use super::{Remote, Served, line};
use crate::listing;
use priory_intake::intake::{self};
use priory_runtime::http::Reply;
use rusqlite::Connection;
use std::borrow::Cow;
use std::path::Path;

/// An avatar is an image, never a page: it runs no script, even opened alone.
const AVATAR: &str = "X-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; sandbox\r\n";

/// `GET /api/abbots`: every abbot's panel, by id.
pub(super) fn abbots(db: &Connection, home: &Path, served: &Served) -> Reply {
    let now = match intake::now() {
        Ok(now) => now,
        Err(error) => return Reply::error(500, &error),
    };
    let read = listing::revised(db, "abbots", |db| {
        let abbots = served.abbots.panels(db, home, now)?;
        Ok(Some(serde_json::json!({ "abbots": abbots })))
    });
    match read {
        Ok(Some(body)) => crate::shared::tagged(body),
        Ok(None) => Reply::error(404, "no abbots"),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// `GET /api/abbots/{id}`, the abbot's panel, and `GET /api/abbots/{id}/avatar`, its image.
pub(super) fn abbot(db: &Connection, home: &Path, served: &Served, rest: &str) -> Reply {
    if let Some(id) = rest.strip_suffix("/avatar") {
        return match served.abbots.avatar(id) {
            None => Reply::error(404, "no such avatar"),
            Some(Ok((body, kind))) => Reply {
                status: 200,
                kind,
                headers: Cow::Borrowed(AVATAR),
                body: body.into(),
            },
            Some(Err(why)) => Reply::error(404, &why),
        };
    }
    let now = match intake::now() {
        Ok(now) => now,
        Err(error) => return Reply::error(500, &error),
    };
    let read = listing::revised(db, "abbot", |db| served.abbots.show(db, home, rest, now));
    match read {
        Ok(Some(body)) => crate::shared::tagged(body),
        Ok(None) => Reply::error(404, "no such abbot"),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SayBody {
    text: String,
    #[serde(default)]
    key: Option<uuid::Uuid>,
}

/// `POST /api/abbots/{id}/say`: publishes a person's message to the abbot `id`, as
/// `priory abbot say` does. A `key` this machine already holds publishes nothing again.
pub(super) fn abbot_say(
    db: &Connection,
    served: &Served,
    remote: &Remote,
    id: &str,
    body: &[u8],
) -> Reply {
    let Some(trigger) = served.messages.get(id) else {
        return Reply::error(404, "no such abbot");
    };
    let body: SayBody = match serde_json::from_slice(body) {
        Ok(body) => body,
        Err(error) => return Reply::error(400, &error.to_string()),
    };
    // Other messages derive their ids by name (v5), so a key of another version could take one.
    if body
        .key
        .is_some_and(|key| key.get_version() != Some(uuid::Version::Random))
    {
        return Reply::error(400, "the key must be a random (version 4) UUID");
    }
    if let Some(key) = body.key {
        match heard_before(db, &key.to_string()) {
            Ok(false) => {}
            Ok(true) => {
                let line = format!(
                    "said to abbot {id}, on task key {}",
                    priory_factory::abbots::message_key(id)
                );
                return Reply::json(
                    200,
                    serde_json::json!({ "ok": line, "heard": key.to_string() }).to_string(),
                );
            }
            Err(error) => return Reply::error(500, &error.to_string()),
        }
    }
    match priory_intake::abbot::say_on(&remote.log, id, trigger.as_ref(), &body.text, body.key) {
        Ok(said) => Reply::json(
            200,
            serde_json::json!({ "ok": said.line, "heard": said.heard }).to_string(),
        ),
        Err(why) if body.text.trim().is_empty() || trigger.is_none() => Reply::error(400, &why),
        Err(why) => Reply::error(500, &why),
    }
}

/// Whether the message `id` reached this machine: in the inbox, or applied to a journal.
fn heard_before(db: &Connection, id: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM inbox WHERE id = ?1)
           OR EXISTS (SELECT 1 FROM journal_entries WHERE id = ?1)",
        [id],
        |row| row.get(0),
    )
}

/// `POST /api/abbots/order`'s body: the abbot ids in the order the person keeps them.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OrderBody {
    order: Vec<String>,
}

/// The line that saves `me`'s abbots in `body`'s order, with the ids the factory lacks and the
/// repeats dropped.
pub(super) fn abbot_order(served: &Served, body: &[u8]) -> Result<String, Reply> {
    let body: OrderBody =
        serde_json::from_slice(body).map_err(|error| Reply::error(400, &error.to_string()))?;
    let order = crate::abbots::order::Order {
        person: listing::ME.to_owned(),
        ids: crate::abbots::order::known(body.order, |id| served.abbots.knows(id)),
    };
    Ok(line(&crate::abbots::order::Line { abbot_order: order }))
}

/// `GET /api/abbots/order`: the ids `me` saved that the factory still has, `[]` for none.
pub(super) fn abbots_order(db: &Connection, served: &Served) -> Reply {
    match crate::abbots::order::get(db, listing::ME) {
        Ok(ids) => {
            let order = crate::abbots::order::known(ids, |id| served.abbots.knows(id));
            Reply::json(200, serde_json::json!({ "order": order }).to_string())
        }
        Err(error) => Reply::error(500, &error.to_string()),
    }
}
