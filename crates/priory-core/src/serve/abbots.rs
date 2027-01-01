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
    /// The report the person reads, as `/api/reports/{task}` names it.
    #[serde(default)]
    about: Option<Named>,
}

/// A report's task as the page has it: a number here, or `RUNNER:TASK` for another runner's.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Named {
    Here(i64),
    Named(String),
}

impl Named {
    fn text(&self) -> String {
        match self {
            Named::Here(task) => task.to_string(),
            Named::Named(task) => task.clone(),
        }
    }
}

/// `POST /api/abbots/{id}/say`: publishes a person's message to the abbot `id`, as
/// `priory abbot say` does, about the report `about` names when it names one. A `key` this machine
/// already holds publishes nothing again.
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
    let about = match &body.about {
        None => None,
        Some(named) => {
            let owned = served.abbots.owned(id);
            let me = crate::runners::me(db);
            match me.and_then(|me| {
                crate::sections::about::resolve(db, me.as_deref(), (id, &owned), &named.text())
            }) {
                Ok(Ok(about)) => Some(about),
                Ok(Err(why)) => return Reply::error(400, &why),
                Err(error) => return Reply::error(500, &error.to_string()),
            }
        }
    };
    let said = priory_intake::abbot::say_on(
        &remote.log,
        id,
        trigger.as_ref(),
        &body.text,
        body.key,
        about.as_ref(),
    );
    match said {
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

#[cfg(test)]
mod tests {
    use super::super::shared_key;
    use crate::abbots::Abbots;
    use crate::shared::Shared;
    use jiff::{SignedDuration, Timestamp};
    use priory_factory::factory::{Factory, Loaded, Price};
    use priory_runtime::http::Request;
    use serde_json::{Value, json};
    use std::sync::Arc;

    fn loaded<T>(file: &str, value: T) -> Loaded<T> {
        Loaded {
            file: file.into(),
            value,
            lines: Default::default(),
        }
    }

    /// The abbot Lookout with a day cap and a 07:00 UTC schedule, at $1 per million tokens.
    fn factory() -> Factory {
        let abbot = json!({ "name": "Lookout", "agent": "a", "lane": "me/lookout",
            "triggers": ["standup"], "caps": { "day": 5.0 } });
        let standup = json!({ "source": "schedule", "repo": "o/r", "at": "07:00",
            "timezone": "UTC", "workflow": "wake" });
        let mut factory = Factory::default();
        let abbot = serde_json::from_value(abbot).unwrap();
        factory
            .abbots
            .insert("lookout".into(), loaded("abbots/lookout.toml", abbot));
        let standup = serde_json::from_value(standup).unwrap();
        factory
            .triggers
            .insert("standup".into(), loaded("triggers/standup.toml", standup));
        let price = Price {
            input: 1.0,
            output: 1.0,
            cache_read: 0.0,
            cache_write: 0.0,
            cache_write_1h: None,
        };
        factory.prices.insert("m1".into(), price);
        factory
    }

    #[test]
    fn an_abbots_page_is_read_again_once_its_day_ends_or_its_schedule_fires() {
        let db = crate::state::memory();
        let factory = Arc::new(factory());
        let abbots = Abbots::of(&factory);
        let zone = jiff::tz::TimeZone::system();
        let midnight = jiff::civil::date(2026, 12, 20)
            .to_zoned(zone)
            .unwrap()
            .timestamp();
        db.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
             VALUES (1, 'k1', 'w', 's', 'done', 'now', 'me/lookout', 0, 'standup', 's', 'now', '{\"abbot\":\"lookout\"}')",
        )
        .unwrap();
        let data = json!({ "task": "1", "decider": "model", "model": "m1",
            "tokens": { "input": 500_000 } });
        db.execute(
            "INSERT INTO trace (id, type, time, event)
             VALUES ('t1', 'factory.step.ended', ?1, json_object('data', json(?2)))",
            rusqlite::params![
                (midnight - SignedDuration::from_mins(5)).to_string(),
                data.to_string()
            ],
        )
        .unwrap();
        let shared = Shared::default();
        let read = |now: Timestamp| -> Value {
            let request = Request::get("/api/abbots/lookout", priory_runtime::clock::stopwatch());
            let key = shared_key(&request, now).unwrap();
            let reply = shared.read(&db, &factory, (&key.0, key.1), &request, || {
                let body = abbots.show(&db, std::path::Path::new("/nonexistent"), "lookout", now);
                crate::shared::tagged(body.unwrap().unwrap())
            });
            serde_json::from_slice(&reply.body).unwrap()
        };
        let revision = crate::state::revision(&db).unwrap();

        let late = read(midnight - SignedDuration::from_secs(30));
        let early = read(midnight + SignedDuration::from_secs(30));
        let firing: Timestamp = "2026-12-21T07:00:00Z".parse().unwrap();
        let before = read(firing - SignedDuration::from_secs(30));
        let after = read(firing + SignedDuration::from_secs(30));

        assert_eq!(crate::state::revision(&db).unwrap(), revision);
        assert_eq!(late["spend"]["today"], 0.5, "{late}");
        assert_eq!(early["spend"]["today"], 0.0, "{early}");
        assert_eq!(before["automations"][0]["next"], "2026-12-21T07:00:00Z");
        assert_eq!(after["automations"][0]["next"], "2026-12-22T07:00:00Z");
    }
}
