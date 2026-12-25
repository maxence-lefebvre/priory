//! The browsers' subscriptions, the kinds each one takes, and the endpoints the daemon posts to.

use base64ct::{Base64UrlUnpadded, Encoding};
use p256::PublicKey;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeMap;

/// The subscriptions kept at most; one per browser a person turned notifications on in.
const SUBSCRIPTIONS: i64 = 20;

/// A browser's `PushSubscription.toJSON()`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    pub endpoint: String,
    #[serde(rename = "expirationTime", default, skip_serializing)]
    _expiration: Option<serde_json::Value>,
    pub keys: Keys,
    /// The kinds a person turned on or off. They join the stored choice, so an untouched kind keeps its default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Choice>,
}

type Choice = BTreeMap<Kind, bool>;

/// A kind of notification a subscription takes or leaves.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Ask,
    Stopped,
    Intake,
    Uncertain,
    Cap,
    Landed,
    Stall,
    Jam,
}

impl Kind {
    const ALL: [Kind; 8] = [
        Kind::Ask,
        Kind::Stopped,
        Kind::Intake,
        Kind::Uncertain,
        Kind::Cap,
        Kind::Landed,
        Kind::Stall,
        Kind::Jam,
    ];

    /// The kind of a `push_queue` row, from its `kind` and `state`.
    pub(super) fn queued(kind: &str, state: Option<&str>) -> Option<Kind> {
        let state = state.unwrap_or_default();
        if let Some(again) = state.strip_prefix("again:") {
            return serde_json::from_value(serde_json::Value::from(again)).ok();
        }
        match (kind, state) {
            ("ask", _) => Some(Kind::Ask),
            (_, "blocked" | "failed" | "delivery") => Some(Kind::Stopped),
            (_, "report") => Some(Kind::Intake),
            // A worker's note is news a person reads as an ask's, so asks' choice covers it.
            (_, "notify") => Some(Kind::Ask),
            (_, "prompt" | "command") => Some(Kind::Uncertain),
            (_, "cap") => Some(Kind::Cap),
            (_, "landed") => Some(Kind::Landed),
            (_, "stall") => Some(Kind::Stall),
            (_, "jam") => Some(Kind::Jam),
            _ => None,
        }
    }

    /// Whether a subscription gets the kind before a person turns it on or off.
    fn by_default(self) -> bool {
        !matches!(self, Kind::Landed | Kind::Stall)
    }

    fn chosen(self, choice: &Choice) -> bool {
        choice
            .get(&self)
            .copied()
            .unwrap_or_else(|| self.by_default())
    }
}

/// A stored choice. One this build cannot read, such as a newer build's, reads as no choice.
fn choice(stored: Option<&str>) -> Choice {
    stored
        .and_then(|stored| serde_json::from_str(stored).ok())
        .unwrap_or_default()
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keys {
    pub p256dh: String,
    pub auth: String,
}

/// The socket line of `POST /api/push/subscribe` and `/unsubscribe`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub push: Change,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Change {
    Subscribe(Subscription),
    Unsubscribe { endpoint: String },
}

/// Stores or drops a subscription. Refuses an endpoint the daemon should not post to, and keys
/// that are not a P-256 point and a 16 byte secret.
pub(crate) fn change(db: &Connection, line: &Line) -> rusqlite::Result<Result<String, String>> {
    let subscription = match &line.push {
        Change::Unsubscribe { endpoint } => {
            db.execute(
                "DELETE FROM push_subscriptions WHERE endpoint = ?1",
                [endpoint],
            )?;
            return Ok(Ok("unsubscribed".to_owned()));
        }
        Change::Subscribe(subscription) => subscription,
    };
    if let Err(refused) = check(subscription) {
        return Ok(Err(refused));
    }
    let count: i64 = db.query_row(
        "SELECT count(*) FROM push_subscriptions WHERE endpoint != ?1",
        [&subscription.endpoint],
        |row| row.get(0),
    )?;
    if count >= SUBSCRIPTIONS {
        return Ok(Err(format!(
            "{SUBSCRIPTIONS} browsers already get notifications: turn them off in one first"
        )));
    }
    let kinds = subscription
        .kinds
        .as_ref()
        .map(|kinds| serde_json::json!(kinds).to_string());
    db.execute(
        "INSERT INTO push_subscriptions (endpoint, p256dh, auth, kinds) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (endpoint) DO UPDATE SET p256dh = excluded.p256dh, auth = excluded.auth,
           kinds = coalesce(json_patch(coalesce(push_subscriptions.kinds, '{}'), excluded.kinds),
             push_subscriptions.kinds)",
        params![
            subscription.endpoint,
            subscription.keys.p256dh,
            subscription.keys.auth,
            kinds
        ],
    )?;
    let stored: Option<String> = db.query_row(
        "SELECT kinds FROM push_subscriptions WHERE endpoint = ?1",
        [&subscription.endpoint],
        |row| row.get(0),
    )?;
    let choice = choice(stored.as_deref());
    let kinds: Choice = Kind::ALL.map(|kind| (kind, kind.chosen(&choice))).into();
    Ok(Ok(
        serde_json::json!({ "ok": "subscribed", "kinds": kinds }).to_string(),
    ))
}

fn check(subscription: &Subscription) -> Result<(), String> {
    host(&subscription.endpoint)?;
    Base64UrlUnpadded::decode_vec(&subscription.keys.p256dh)
        .ok()
        .and_then(|point| PublicKey::from_sec1_bytes(&point).ok())
        .ok_or("keys.p256dh is not a base64url P-256 public key")?;
    Base64UrlUnpadded::decode_vec(&subscription.keys.auth)
        .ok()
        .filter(|auth| auth.len() == 16)
        .ok_or("keys.auth is not a base64url 16 byte secret")?;
    Ok(())
}

/// The push services browsers subscribe through: Apple, Google (Chrome, Edge on Android),
/// Mozilla and Microsoft. The daemon posts nowhere else, so a subscription cannot aim it at this
/// machine or its network.
const SERVICES: &[&str] = &[
    "push.apple.com",
    "fcm.googleapis.com",
    "push.services.mozilla.com",
    "notify.windows.com",
];

/// The `https://host` origin of a push service's `endpoint`, which is the JWT's audience. Refuses
/// any other scheme, a port, user info, and a host that is not one of `SERVICES` or under it.
pub(super) fn host(endpoint: &str) -> Result<String, String> {
    let refused = || format!("{endpoint:?} is not an https URL of a known push service");
    let rest = endpoint.strip_prefix("https://").ok_or_else(refused)?;
    let name = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let valid = endpoint.len() <= 2048
        && !endpoint
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-.".contains(&byte))
        && SERVICES.iter().any(|service| {
            let name = name.to_ascii_lowercase();
            name == *service || name.ends_with(&format!(".{service}"))
        });
    if !valid {
        return Err(refused());
    }
    Ok(format!("https://{}", name.to_ascii_lowercase()))
}

/// The endpoint, `p256dh` and `auth` of each subscription that takes row `row`'s kind.
pub(super) fn targets(
    db: &Connection,
    row: i64,
) -> rusqlite::Result<Vec<(String, String, String)>> {
    let Some(kind) = db
        .query_row(
            "SELECT kind, state FROM push_queue WHERE id = ?1",
            [row],
            |row| {
                let state: Option<String> = row.get(1)?;
                Ok(Kind::queued(&row.get::<_, String>(0)?, state.as_deref()))
            },
        )
        .optional()?
    else {
        return Ok(Vec::new());
    };
    let mut statement =
        db.prepare("SELECT endpoint, p256dh, auth, kinds FROM push_subscriptions")?;
    let rows = statement
        .query_map([], |row| {
            let stored: Option<String> = row.get(3)?;
            let to = (row.get(0)?, row.get(1)?, row.get(2)?);
            Ok((choice(stored.as_deref()), to))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter(|(choice, _)| kind.is_none_or(|kind| kind.chosen(choice)))
        .map(|(_, to)| to)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The alarm states the state's triggers, the spend caps, deliveries and notes queue.
    fn states() -> Vec<String> {
        let db = crate::state::memory();
        let mut statement = db
            .prepare("SELECT sql FROM sqlite_master WHERE type = 'trigger' AND sql LIKE '%INTO push_queue%'")
            .unwrap();
        let mut sources: Vec<String> = statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        sources.push(include_str!("../spend.rs").to_owned());
        sources.push(include_str!("../deliver.rs").to_owned());
        sources.push(include_str!("../notes.rs").to_owned());
        sources.push(include_str!("../jam.rs").to_owned());
        let mut states = Vec::new();
        for source in sources {
            for queued in source.split("'alarm', ").skip(1) {
                let state = queued
                    .split([')', '\n'])
                    .next()
                    .unwrap()
                    .split(", ")
                    .nth(1)
                    .unwrap();
                let state = state.split(' ').next().unwrap().trim_matches('\'');
                match state {
                    "NEW.state" => states.extend(["blocked".to_owned(), "failed".to_owned()]),
                    state => states.push(state.to_owned()),
                }
            }
        }
        states.sort();
        states.dedup();
        states
    }

    #[test]
    fn every_state_queued_has_a_kind() {
        let states = states();
        assert_eq!(
            states,
            [
                "blocked", "cap", "command", "delivery", "failed", "jam", "landed", "notify",
                "prompt", "report", "stall"
            ]
        );
        for state in &states {
            assert!(Kind::queued("alarm", Some(state)).is_some(), "{state}");
        }
        assert_eq!(Kind::queued("ask", None), Some(Kind::Ask));
    }

    /// What one subscription with `kinds` stored gets, of one queued row per kind and state.
    fn gets(kinds: Option<&str>) -> Vec<String> {
        let db = crate::state::memory();
        db.execute(
            "INSERT INTO push_subscriptions (endpoint, p256dh, auth, kinds) VALUES ('e', '', '', ?1)",
            [kinds],
        )
        .unwrap();
        let mut rows = vec![("ask", None)];
        let states = states();
        rows.extend(states.iter().map(|state| ("alarm", Some(state.as_str()))));
        rows.into_iter()
            .filter(|(kind, state)| {
                db.execute(
                    "INSERT INTO push_queue (kind, item, state) VALUES (?1, 1, ?2)",
                    params![kind, state],
                )
                .unwrap();
                !targets(&db, db.last_insert_rowid()).unwrap().is_empty()
            })
            .map(|(_, state)| state.unwrap_or("ask").to_owned())
            .collect()
    }

    #[test]
    fn each_kind_takes_its_own_rows_and_a_kind_not_chosen_takes_its_default() {
        let today = [
            "ask", "blocked", "cap", "command", "delivery", "failed", "jam", "notify", "prompt",
            "report",
        ];
        assert_eq!(gets(None), today);
        assert_eq!(gets(Some("{}")), today);
        assert_eq!(
            gets(Some(r#"{"ask":false}"#)),
            [
                "blocked", "cap", "command", "delivery", "failed", "jam", "prompt", "report"
            ]
        );
        for (only, rows) in [
            (Kind::Ask, &["ask", "notify"][..]),
            (Kind::Stopped, &["blocked", "delivery", "failed"]),
            (Kind::Intake, &["report"]),
            (Kind::Uncertain, &["command", "prompt"]),
            (Kind::Cap, &["cap"]),
            (Kind::Landed, &["landed"]),
            (Kind::Stall, &["stall"]),
            (Kind::Jam, &["jam"]),
        ] {
            let choice: Choice = Kind::ALL.map(|kind| (kind, kind == only)).into();
            assert_eq!(
                gets(Some(&serde_json::json!(choice).to_string())),
                rows,
                "{only:?}"
            );
        }
        let none: Choice = Kind::ALL.map(|kind| (kind, false)).into();
        assert!(gets(Some(&serde_json::json!(none).to_string())).is_empty());
    }

    #[test]
    fn a_subscription_that_never_chose_is_a_target_of_a_jam_push() {
        for stored in [None, Some("{}"), Some(r#"{"stall":false,"landed":false}"#)] {
            let db = crate::state::memory();
            db.execute(
                "INSERT INTO push_subscriptions (endpoint, p256dh, auth, kinds)
                 VALUES ('e', 'k', 'a', ?1)",
                [stored],
            )
            .unwrap();
            db.execute(
                "INSERT INTO push_queue (kind, item, state) VALUES ('alarm', 1, 'jam')",
                [],
            )
            .unwrap();
            let row = db.last_insert_rowid();
            assert_eq!(
                targets(&db, row).unwrap(),
                [("e".to_owned(), "k".to_owned(), "a".to_owned())],
                "{stored:?}"
            );
        }
    }
}
