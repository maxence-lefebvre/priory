//! A person's claim of a task key, from `priory claim` or a session's `claim` tool. While it holds,
//! keep-busy passes over the key and no task of it starts its first step. It lapses at its time.

use herdr_bus::Message;
use jiff::{SignedDuration, Timestamp};
use priory_factory::factory::Factory;
use priory_intake::intake::{KEY_CLAIMED, KEY_RELEASED};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// How long a claim holds when the person names no time.
pub const DEFAULT: SignedDuration = SignedDuration::from_hours(4);
/// The longest a claim holds from the time it is made, so a forgotten one cannot hold a key for good.
pub const LONGEST: SignedDuration = SignedDuration::from_hours(7 * 24);

/// What a claim or release message on the log says.
#[derive(Debug, PartialEq)]
enum Said {
    Claimed {
        key: String,
        by: String,
        until: Timestamp,
        session: Option<String>,
    },
    Released {
        key: String,
        session: Option<String>,
    },
}

/// Whether `key` names a source and an item, such as `linear:ENG-7` or `github:owner/name#42`.
pub fn well_formed(key: &str) -> bool {
    key.len() <= 200
        && !key.chars().any(char::is_whitespace)
        && key
            .split_once(':')
            .is_some_and(|(source, item)| !source.is_empty() && !item.is_empty())
}

/// Reads a claim or release message. Anyone can publish on the log, so a malformed one is refused.
fn parse(kind: &str, data: &Value, time: Timestamp) -> Result<Said, String> {
    let text = |field: &str| data[field].as_str().filter(|text| !text.is_empty());
    let key = text("key")
        .filter(|key| well_formed(key))
        .ok_or("no well-formed key")?
        .to_owned();
    let session = match &data["session"] {
        Value::Null => None,
        Value::String(session) if !session.is_empty() => Some(session.clone()),
        _ => return Err("session must be a string".to_owned()),
    };
    if kind == KEY_RELEASED {
        return Ok(Said::Released { key, session });
    }
    let by = text("by").ok_or("no by")?.to_owned();
    let until: Timestamp = text("until")
        .and_then(|until| until.parse().ok())
        .ok_or("no until time")?;
    if time.duration_until(until) > LONGEST {
        return Err(format!("until is more than {LONGEST:#} after the message"));
    }
    Ok(Said::Claimed {
        key,
        by,
        until,
        session,
    })
}

/// Applies a claim or release read from the log, the newest of a key winning. `None` for any other
/// message.
pub(crate) fn handle(tx: &Transaction, message: &Message) -> rusqlite::Result<Option<()>> {
    if ![KEY_CLAIMED, KEY_RELEASED].contains(&message.kind.as_str()) {
        return Ok(None);
    }
    let now = now();
    tx.execute("DELETE FROM person_claims WHERE until <= ?1", [stamp(now)])?;
    let outcome = match parse(&message.kind, &message.data, message.time) {
        Err(_) => "refused",
        Ok(Said::Claimed {
            key,
            by,
            until,
            session,
        }) => {
            // The message's time is the publisher's clock, so the cap also holds against ours.
            let until = until.min(now + LONGEST);
            tx.execute(
                "INSERT INTO person_claims (key, by, until, session) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (key) DO UPDATE SET by = excluded.by, until = excluded.until,
                   session = excluded.session",
                params![key, by, stamp(until), session],
            )?;
            "noted"
        }
        // A session's release lets go only of its own claim, not one a person renewed since.
        Ok(Said::Released { key, session }) => {
            tx.execute(
                "DELETE FROM person_claims WHERE key = ?1 AND (?2 IS NULL OR session IS ?2)",
                params![key, session],
            )?;
            "noted"
        }
    };
    crate::state::record(tx, message, None, outcome, None)?;
    Ok(Some(()))
}

fn stamp(at: Timestamp) -> String {
    at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn now() -> Timestamp {
    priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall())
}

/// Who holds `key` and until when, while the claim has not lapsed.
fn holder(db: &Connection, key: &str) -> rusqlite::Result<Option<(String, String)>> {
    let row: Option<(String, String)> = db
        .query_row(
            "SELECT by, until FROM person_claims WHERE key = ?1",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(row.filter(|(_, until)| live(until)))
}

fn live(until: &str) -> bool {
    until.parse::<Timestamp>().is_ok_and(|until| until > now())
}

/// Why a task of `key` does not start: `a person holds KEY until TIME`.
fn reason(key: &str, until: &str) -> String {
    format!("a person holds {key} until {until}")
}

/// Why a person's claim holds `key` now, if one does.
pub(crate) fn holds(db: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    Ok(holder(db, key)?.map(|(_, until)| reason(key, &until)))
}

/// Why a person's claim keeps `task` from starting, if it does. A task that ran any step goes on.
pub(crate) fn waits(db: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    let key: Option<String> = db
        .query_row(
            "SELECT key FROM tasks WHERE id = ?1
               AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)
               AND NOT EXISTS (SELECT 1 FROM actions WHERE actions.task = tasks.id)",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    match key {
        Some(key) => holds(db, &key),
        None => Ok(None),
    }
}

/// The live claims, oldest time first, as `(key, by, until)`.
fn claims(db: &Connection) -> rusqlite::Result<Vec<(String, String, String)>> {
    let rows = db
        .prepare("SELECT key, by, until FROM person_claims ORDER BY until, key")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;
    Ok(rows
        .into_iter()
        .filter(|(_, _, until)| live(until))
        .collect())
}

/// The desk's queue items of the live claims.
pub(crate) fn desk_items(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    Ok(claims(db)?
        .into_iter()
        .map(|(key, by, until)| {
            json!({
                "since": null, "priority": "info", "kind": "queue", "id": key, "task": null,
                "key": key, "step": null, "lane": null,
                "what": format!("claimed by {by}: {}", reason(&key, &until)),
                "generation": null, "snoozed_until": null, "snoozed_at": null, "back_early": null,
                "acknowledged_by": null, "acknowledged_at": null,
            })
        })
        .collect())
}

/// The live claims as rows of `priory tasks`: no task, the state `claimed` and who holds the key.
pub(crate) fn task_rows(db: &Connection) -> rusqlite::Result<Vec<Value>> {
    Ok(claims(db)?
        .into_iter()
        .map(|(key, by, until)| {
            json!({
                "id": null, "key": key, "state": "claimed", "runner": null, "hold": null,
                "reason": format!("{}, by {by}", reason(&key, &until)), "since": null,
                "workflow": null, "band": null, "lane": null, "title": null, "labels": {},
                "generation": null, "step": null, "submissions": [], "claimed_by": by,
                "claimed_until": until,
            })
        })
        .collect())
}

/// The message that claims `key` for `by` until `until`, from `session` when a session claims it.
fn claim_message(key: &str, by: &str, until: Timestamp, session: Option<&str>) -> Message {
    let mut data = json!({ "key": key, "by": by, "until": stamp(until) });
    if let Some(session) = session {
        data["session"] = json!(session);
    }
    Message::new(KEY_CLAIMED, data).subject(key)
}

/// The message that releases `key`, only `session`'s claim of it when given.
fn release_message(key: &str, by: &str, session: Option<&str>) -> Message {
    let mut data = json!({ "key": key, "by": by });
    if let Some(session) = session {
        data["session"] = json!(session);
    }
    Message::new(KEY_RELEASED, data).subject(key)
}

/// The end of a claim made now for `span`, such as `4h` or `2d`, rounded up to the second.
pub fn until(span: Option<&str>) -> Result<Timestamp, String> {
    let now = now();
    let end = match span {
        None => now
            .checked_add(DEFAULT)
            .map_err(|error| error.to_string())?,
        Some(span) => {
            let parsed = span
                .parse::<jiff::Span>()
                .map_err(|error| format!("--for {span}: {error}"))?;
            now.to_zoned(jiff::tz::TimeZone::UTC)
                .checked_add(parsed)
                .map_err(|error| format!("--for {span}: {error}"))?
                .timestamp()
        }
    };
    if end <= now {
        return Err(format!(
            "--for {}: the time must be ahead",
            span.unwrap_or("")
        ));
    }
    if now.duration_until(end) > LONGEST {
        return Err(format!(
            "--for {}: a claim holds at most {LONGEST:#}; renew it before it lapses",
            span.unwrap_or("")
        ));
    }
    let second = jiff::TimestampRound::new()
        .smallest(jiff::Unit::Second)
        .mode(jiff::RoundMode::Ceil);
    end.round(second).map_err(|error| error.to_string())
}

/// What a claim of `key` leaves alone: each task of it that ran a step, here or on another runner.
fn started(db: &Connection, key: &str) -> rusqlite::Result<Vec<String>> {
    let mut lines: Vec<String> = db
        .prepare(
            "SELECT id FROM tasks WHERE key = ?1 AND state NOT IN ('done', 'failed', 'dropped')
               AND (EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)
                 OR EXISTS (SELECT 1 FROM actions WHERE actions.task = tasks.id))
             ORDER BY id",
        )?
        .query_map([key], |row| row.get::<_, i64>(0))?
        .map(|task| {
            task.map(|task| {
                format!(
                    "task {task} of {key} started already and keeps running: a claim never stops a task. Run `priory cancel {task}` if you mean to stop it"
                )
            })
        })
        .collect::<rusqlite::Result<_>>()?;
    let me = crate::runners::me(db)?;
    let remote = db
        .prepare("SELECT runner FROM claims WHERE key = ?1 AND hold = 'kept' AND runner IS NOT ?2")?
        .query_map(params![key, me], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    lines.extend(remote.into_iter().map(|runner| {
        format!(
            "runner {runner}'s task of {key} started already and keeps running: a claim never stops a task. Run `priory cancel {runner}:{key}` if you mean to stop it"
        )
    }));
    Ok(lines)
}

/// The reply to a claim of `key` until `until`, with each started task it leaves running.
fn claimed_reply(db: &Connection, key: &str, by: &str, until: Timestamp) -> Result<String, String> {
    let mut reply = format!(
        "{key} claimed by {by} until {}: keep-busy passes over it and no task of it starts. \
         Claim it again to renew it; `priory claim --release {key}` lets it go",
        stamp(until)
    );
    for line in started(db, key).map_err(|error| error.to_string())? {
        reply.push_str(".\n");
        reply.push_str(&line);
    }
    Ok(reply)
}

/// `priory claim KEY`: publishes a person's claim of `key` until `until`.
pub fn claim(
    factory: &Factory,
    db: &Connection,
    key: &str,
    by: &str,
    until: Timestamp,
) -> Result<String, String> {
    if !well_formed(key) {
        return Err(format!(
            "{key} is not a task key such as linear:ENG-7 or github:owner/name#42"
        ));
    }
    crate::link::refuse_while_unreachable(db)?;
    crate::runners::publish(factory.log(), &claim_message(key, by, until, None))
        .map_err(|why| why.said("claim"))?;
    claimed_reply(db, key, by, until)
}

/// `priory claim --release KEY`: publishes a person's release of `key`.
pub fn release(factory: &Factory, db: &Connection, key: &str, by: &str) -> Result<String, String> {
    if !well_formed(key) {
        return Err(format!(
            "{key} is not a task key such as linear:ENG-7 or github:owner/name#42"
        ));
    }
    crate::link::refuse_while_unreachable(db)?;
    crate::runners::publish(factory.log(), &release_message(key, by, None))
        .map_err(|why| why.said("release"))?;
    Ok(format!(
        "release of {key} sent: its tasks may start once every runner reads it"
    ))
}

/// The `claim` tool's arguments.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolArguments {
    key: String,
    #[serde(default, rename = "for")]
    span: Option<String>,
    #[serde(default)]
    release: bool,
}

/// What a session's claim names as who holds the key.
fn session_by(session: Option<&str>) -> String {
    format!("session:{}", session.unwrap_or(crate::outside::ANONYMOUS))
}

/// The `claim` tool of `priory mcp --outside`: claims, renews or releases a key for `session`,
/// queued for the log with this state's other messages.
pub(crate) fn tool(
    db: &mut Connection,
    session: Option<&str>,
    arguments: &Value,
) -> rusqlite::Result<Result<String, String>> {
    let arguments: ToolArguments = match serde_json::from_value(arguments.clone()) {
        Ok(arguments) => arguments,
        Err(error) => {
            return Ok(Err(format!(
                "claim takes key, and optionally for, a time such as 4h, and release, true or false: {error}"
            )));
        }
    };
    let key = arguments.key.as_str();
    if !well_formed(key) {
        return Ok(Err(format!(
            "{key} is not a task key such as linear:ENG-7 or github:owner/name#42"
        )));
    }
    let by = session_by(session);
    if arguments.release {
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        crate::runners::send(&tx, &release_message(key, &by, session))?;
        tx.commit()?;
        return Ok(Ok(format!(
            "release of {key} queued: its tasks may start once every runner reads it"
        )));
    }
    let until = match until(arguments.span.as_deref()) {
        Ok(until) => until,
        Err(error) => return Ok(Err(error)),
    };
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    crate::runners::send(&tx, &claim_message(key, &by, until, session))?;
    tx.commit()?;
    Ok(claimed_reply(db, key, &by, until))
}

/// Releases each claim `session` made, as its session ends: `released N claims`.
pub(crate) fn session_ended(
    db: &mut Connection,
    session: Option<&str>,
) -> rusqlite::Result<Result<String, String>> {
    let Some(session) = session else {
        return Ok(Ok("released 0 claims: the session has no name".to_owned()));
    };
    let keys = db
        .prepare("SELECT key FROM person_claims WHERE session = ?1 ORDER BY key")?
        .query_map([session], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let by = session_by(Some(session));
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    for key in &keys {
        crate::runners::send(&tx, &release_message(key, &by, Some(session)))?;
    }
    tx.commit()?;
    Ok(Ok(format!(
        "released {} {}",
        keys.len(),
        if keys.len() == 1 { "claim" } else { "claims" }
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            "(linear:ENG-[0-9]|2026-12-1[0-9]T10:00:00Z|session:t[0-9]|[a-z: #/-]{0,10})"
                .prop_map(Value::from),
        ];
        leaf.prop_recursive(3, 32, 5, |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
                proptest::collection::btree_map("(key|by|until|session|for)", inner, 0..5)
                    .prop_map(|map| Value::Object(map.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn a_message_of_any_shape_is_read_or_refused_without_panicking(data in value()) {
            let time: Timestamp = "2026-12-12T10:00:00Z".parse().unwrap();
            let _ = parse(KEY_CLAIMED, &data, time);
            let _ = parse(KEY_RELEASED, &data, time);
        }
    }

    #[test]
    fn a_claim_past_the_longest_time_or_with_a_bare_key_is_refused() {
        let time: Timestamp = "2026-12-12T10:00:00Z".parse().unwrap();
        let claim = |key: &str, until: &str| {
            parse(
                KEY_CLAIMED,
                &json!({ "key": key, "by": "a-person", "until": until }),
                time,
            )
        };
        assert!(claim("linear:ENG-7", "2026-12-12T14:00:00Z").is_ok());
        assert!(claim("linear:ENG-7", "2026-12-20T10:00:00Z").is_err());
        assert!(claim("ENG-7", "2026-12-12T14:00:00Z").is_err());
        assert!(claim("linear:ENG 7", "2026-12-12T14:00:00Z").is_err());
    }

    fn apply(db: &mut Connection, message: &Message) {
        let tx = db.transaction().unwrap();
        handle(&tx, message).unwrap().unwrap();
        tx.commit().unwrap();
    }

    fn rows(db: &Connection) -> Vec<(String, String)> {
        db.prepare("SELECT key, until FROM person_claims ORDER BY key")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn a_claim_from_a_clock_years_ahead_holds_at_most_the_longest_time_from_the_runners_now() {
        let mut db = crate::state::memory();
        let ahead = priory_runtime::clock::wall() + SignedDuration::from_hours(3 * 365 * 24);
        let mut message = claim_message("linear:ENG-7", "a-person", ahead, None);
        message.time = ahead - SignedDuration::from_hours(24);
        let before = priory_runtime::clock::wall();
        apply(&mut db, &message);
        let after = priory_runtime::clock::wall();

        let [(key, until)] = &rows(&db)[..] else {
            panic!("one claim row");
        };
        let until: Timestamp = until.parse().unwrap();
        assert_eq!(key, "linear:ENG-7");
        assert!(until <= after + LONGEST, "{until}");
        assert!(
            until >= before + LONGEST - SignedDuration::from_secs(1),
            "{until}"
        );
        assert!(holds(&db, "linear:ENG-7").unwrap().is_some());
    }

    #[test]
    fn applying_a_claim_drops_the_rows_that_lapsed() {
        let mut db = crate::state::memory();
        db.execute(
            "INSERT INTO person_claims (key, by, until) VALUES
               ('linear:ENG-1', 'a-person', '2020-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        apply(
            &mut db,
            &claim_message(
                "linear:ENG-2",
                "a-person",
                priory_runtime::clock::wall() + SignedDuration::from_hours(1),
                None,
            ),
        );
        let keys: Vec<String> = rows(&db).into_iter().map(|(key, _)| key).collect();
        assert_eq!(keys, ["linear:ENG-2"]);
    }
}
