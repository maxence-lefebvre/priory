//! The runner that runs an abbot's wakes posts what its panel shows of them on the log, and every
//! other machine keeps the newest post, so a view-only machine shows the abbot's state, spend,
//! workers and wakes too (docs/daemon/runners.md).

use super::{send, stamped};
use crate::abbots::Abbots;
use jiff::Timestamp;
use priory_factory::factory::Factory;
use priory_intake::intake::ABBOT_STATUS;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// How often, in seconds, a runner reads an abbot again to see whether its status changed.
const EVERY: i64 = 30;
/// How long, in seconds, a runner goes without posting an abbot, so a post never reads stale.
const HEARTBEAT: i64 = 5 * 60;
/// How far, in seconds, a post's times may run ahead of this machine's clock.
const AHEAD: i64 = 5 * 60;
/// The highest epoch or version a post may carry, the largest integer JavaScript holds exactly.
const MOST: i64 = (1 << 53) - 1;
/// The most workers a post carries.
const WORKERS: usize = 20;
/// The most wakes a post carries.
const WAKES: usize = 10;
/// The most bytes of post a machine keeps, as the log's other posts.
const POST: usize = 64 * 1024;
/// What a post carries of the panel, which every other machine serves as it came.
const FIELDS: [&str; 7] = [
    "state",
    "state_since",
    "state_until",
    "breaker",
    "spend",
    "workers",
    "wakes",
];

/// Posts the status of each abbot with a task on runner `me` that changed since it last posted
/// it, or that it last posted 5 minutes ago, reading each abbot at most once every 30 seconds.
/// `start` posts each one even unchanged.
pub(super) fn post(
    tx: &Transaction,
    me: &str,
    factory: &Factory,
    now: Timestamp,
    start: bool,
) -> rusqlite::Result<()> {
    if tx.execute("DELETE FROM abbot_status_replay", [])? > 0 {
        replay(tx, Some(me), factory)?;
    }
    let due = due(tx, factory, start)?;
    if due.is_empty() {
        return Ok(());
    }
    for (abbot, status) in Abbots::of(factory).statuses(tx, &due, now)? {
        let status = for_others(tx, me, status)?;
        let said = status.to_string();
        let last: Option<(i64, i64, i64, String)> = tx
            .query_row(
                "SELECT epoch, version, posted, said FROM abbot_status_posts WHERE abbot = ?1",
                [&abbot],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let fresh = last.as_ref().is_some_and(|(_, _, posted, last)| {
            *last == said && now.as_second() - posted < HEARTBEAT
        });
        if !start && fresh {
            tx.execute(
                "UPDATE abbot_status_posts SET checked = unixepoch('now') WHERE abbot = ?1",
                [&abbot],
            )?;
            continue;
        }
        let (epoch, version) = last.map_or((now.as_second(), 1), |(epoch, version, ..)| {
            (epoch, version + 1)
        });
        let mut data = status;
        data["runner"] = json!(me);
        data["abbot"] = json!(abbot);
        data["epoch"] = json!(epoch);
        data["version"] = json!(version);
        data["at"] = json!(now.to_string());
        let message = stamped(ABBOT_STATUS, data, &format!("abbot/{me}/{abbot}/{version}"));
        send(tx, &message.subject(format!("abbot:{abbot}")))?;
        tx.execute(
            "INSERT INTO abbot_status_posts (abbot, epoch, version, posted, checked, said)
             VALUES (?1, ?2, ?3, ?4, unixepoch('now'), ?5)
             ON CONFLICT (abbot) DO UPDATE SET version = excluded.version,
               posted = excluded.posted, checked = excluded.checked, said = excluded.said",
            params![abbot, epoch, version, now.as_second(), said],
        )?;
    }
    Ok(())
}

/// The factory's abbots that have a task here and that this runner last read 30 seconds ago or
/// more, or every one of them at `start`.
fn due(tx: &Transaction, factory: &Factory, start: bool) -> rusqlite::Result<Vec<String>> {
    if factory.abbots.is_empty() {
        return Ok(Vec::new());
    }
    let ids = tx
        .prepare(
            "SELECT abbot FROM (SELECT DISTINCT json_extract(labels, '$.abbot') AS abbot FROM tasks)
             WHERE abbot IS NOT NULL AND (?1 OR abbot NOT IN
               (SELECT abbot FROM abbot_status_posts WHERE checked > unixepoch('now') - ?2))
             ORDER BY abbot",
        )?
        .query_map(params![start, EVERY], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids
        .into_iter()
        .filter(|id| factory.abbots.contains_key(id))
        .collect())
}

/// `status` as another machine reads it: each task as `<me>:<key>`, the report a wake wrote as
/// `<me>:<number>`, as the other machine lists it, and the breaker's ask as `<me>:<ask>`.
fn for_others(tx: &Transaction, me: &str, mut status: Value) -> rusqlite::Result<Value> {
    for (list, most) in [("workers", WORKERS), ("wakes", WAKES)] {
        let Some(rows) = status[list].as_array_mut() else {
            continue;
        };
        rows.truncate(most);
        for row in rows {
            row["id"] = json!(format!("{me}:{}", row["key"].as_str().unwrap_or_default()));
            if let Some(report) = row["report"].as_i64() {
                row["report"] = json!(format!("{me}:{report}"));
            }
        }
    }
    if let (Some(ask), Some(task)) = (
        status["breaker"]["ask"].as_i64(),
        status["breaker"]["task"].as_i64(),
    ) {
        let key: Option<String> = tx
            .query_row("SELECT key FROM tasks WHERE id = ?1", [task], |row| {
                row.get(0)
            })
            .optional()?;
        status["breaker"] = json!({
            "ask": format!("{me}:{ask}"),
            "task": key.map(|key| format!("{me}:{key}")),
        });
    }
    Ok(status)
}

/// Keeps another runner's status post of an abbot, its highest epoch and version over the lower.
/// The inbox keeps none, so a post read again changes nothing. A post `valid` refuses is dropped.
pub(crate) fn mirror(
    tx: &Transaction,
    data: &Value,
    me: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let runner = data["runner"]
        .as_str()
        .filter(|runner| me != Some(*runner) && factory.runners.contains_key(*runner));
    let abbot = data["abbot"]
        .as_str()
        .filter(|abbot| factory.abbots.contains_key(*abbot));
    let (Some(runner), Some(abbot)) = (runner, abbot) else {
        return Ok(());
    };
    // The wall clock, as the tasks' times a post carries come from SQLite's, never `PRIORY_NOW`.
    if let Err(why) = valid(data, priory_runtime::clock::wall()) {
        eprintln!("abbot status of {abbot} from {runner}: dropped, {why}");
        return Ok(());
    }
    let (Some(version), Some(at)) = (data["version"].as_i64(), data["at"].as_str()) else {
        return Ok(());
    };
    // A post of a build before epochs carries none, and orders below every later one.
    let epoch = data["epoch"].as_i64().unwrap_or(0);
    let status: serde_json::Map<String, Value> = FIELDS
        .iter()
        .map(|field| (field.to_string(), data[*field].clone()))
        .collect();
    tx.execute(
        "INSERT INTO remote_abbot_status (runner, abbot, epoch, version, at, newest, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (runner, abbot) DO UPDATE SET epoch = excluded.epoch,
           version = excluded.version, at = excluded.at, newest = excluded.newest,
           status = excluded.status
         WHERE (excluded.epoch, excluded.version)
           > (remote_abbot_status.epoch, remote_abbot_status.version)",
        params![
            runner,
            abbot,
            epoch,
            version,
            at,
            data["wakes"][0]["at"].as_str(),
            Value::Object(status).to_string()
        ],
    )?;
    Ok(())
}

/// Whether `data` has the shape a status post's readers depend on, with every time readable and
/// none more than 5 minutes after `now`, or why not.
fn valid(data: &Value, now: Timestamp) -> Result<(), &'static str> {
    if data.to_string().len() > POST {
        return Err("larger than 64 KiB");
    }
    if !data["version"]
        .as_i64()
        .is_some_and(|version| (1..=MOST).contains(&version))
    {
        return Err("`version` is not an integer from 1 to 2^53");
    }
    if !(data["epoch"].is_null()
        || data["epoch"]
            .as_i64()
            .is_some_and(|e| (0..=MOST).contains(&e)))
    {
        return Err("`epoch` is not an integer from 0 to 2^53");
    }
    let latest = now
        .checked_add(jiff::SignedDuration::from_secs(AHEAD))
        .unwrap_or(now);
    let time = |value: &Value, ahead: bool| match value {
        Value::Null => true,
        Value::String(text) => text
            .parse::<Timestamp>()
            .is_ok_and(|at| ahead || at <= latest),
        _ => false,
    };
    if !data["at"].is_string() || !time(&data["at"], false) || !time(&data["state_since"], false) {
        return Err("`at` or `state_since` is not a time up to 5 minutes ahead");
    }
    if !time(&data["state_until"], true) {
        return Err("`state_until` is not a time");
    }
    if !data["state"].is_null() && !data["state"].is_string() {
        return Err("`state` is not a string");
    }
    for field in ["spend", "breaker"] {
        if !(data[field].is_null() || data[field].is_object()) {
            return Err("`spend` or `breaker` is not an object");
        }
    }
    for (list, field) in [("workers", "since"), ("wakes", "at")] {
        let rows = match &data[list] {
            Value::Null => continue,
            Value::Array(rows) => rows,
            _ => return Err("`workers` or `wakes` is not an array"),
        };
        if !rows
            .iter()
            .all(|row| row.is_object() && time(&row[field], false))
        {
            return Err("a worker or wake is not an object with a time up to 5 minutes ahead");
        }
    }
    if !finite(data) {
        return Err("a number is not finite");
    }
    Ok(())
}

fn finite(value: &Value) -> bool {
    match value {
        Value::Number(number) => number.as_f64().is_some_and(f64::is_finite),
        Value::Array(rows) => rows.iter().all(finite),
        Value::Object(fields) => fields.values().all(finite),
        _ => true,
    }
}

/// Mirrors every status post that a build before them recorded as `ignored`, in log order, and
/// removes it from the inbox, which keeps none.
pub(crate) fn replay(
    tx: &Transaction,
    me: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let read = tx
        .prepare(
            "SELECT seq, data FROM inbox WHERE type = ?1 AND outcome = 'ignored' ORDER BY seq",
        )?
        .query_map([ABBOT_STATUS], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    for (seq, data) in read {
        let data = serde_json::from_str(&data).unwrap_or_default();
        mirror(tx, &data, me, factory)?;
        tx.execute("DELETE FROM inbox WHERE seq = ?1", [seq])?;
    }
    Ok(())
}

/// What the abbot `abbot`'s panel serves of its wakes: `local`, this machine's own, unless a
/// runner posted newer wakes, then that runner's post with `from` naming it and when it read it.
/// A runner that posts the abbot itself always serves `local`. With neither, every field is null,
/// as on a view-only machine no runner posted to yet.
pub(crate) fn chosen(
    db: &Connection,
    abbot: &str,
    local: Option<Value>,
) -> rusqlite::Result<Value> {
    let posted: Option<(String, String, Option<String>, String)> = db
        .query_row(
            "SELECT runner, at, newest, status FROM remote_abbot_status WHERE abbot = ?1
             ORDER BY newest IS NULL, newest DESC, at DESC, runner LIMIT 1",
            [abbot],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let runs = db
        .query_row(
            "SELECT 1 FROM abbot_status_posts WHERE abbot = ?1",
            [abbot],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    let newest = |status: &Value| status["wakes"][0]["at"].as_str().map(str::to_owned);
    match (local, posted) {
        (Some(mut local), posted)
            if runs
                || posted
                    .as_ref()
                    .is_none_or(|(_, _, theirs, _)| newest(&local) >= *theirs) =>
        {
            local["from"] = Value::Null;
            Ok(local)
        }
        (_, Some((runner, at, _, status))) => {
            let mut status: Value = serde_json::from_str(&status).unwrap_or_else(|_| json!({}));
            status["from"] = json!({ "runner": runner, "at": at });
            Ok(status)
        }
        _ => Ok(json!({
            "state": null, "state_since": null, "state_until": null, "breaker": null,
            "spend": null, "workers": null, "wakes": null, "from": null,
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use priory_factory::abbots::Abbot;
    use priory_factory::factory::Loaded;
    use proptest::prelude::*;

    const NOW: &str = "2026-12-19T12:00:00Z";

    fn factory() -> Factory {
        let abbot: Abbot = serde_json::from_value(json!({
            "name": "Lookout", "agent": "a", "lane": "me/lookout",
        }))
        .unwrap();
        let mut factory = Factory::default();
        let loaded = Loaded {
            file: "abbots/lookout.toml".into(),
            value: abbot,
            lines: Default::default(),
        };
        factory.abbots.insert("lookout".into(), loaded);
        let runner = serde_json::from_value(json!({ "platform": { "os": "linux" } })).unwrap();
        let loaded = Loaded {
            file: "runners/b.toml".into(),
            value: runner,
            lines: Default::default(),
        };
        factory.runners.insert("b".into(), loaded);
        factory
    }

    /// Each status post queued for the log, as `(version, state of its newest wake)`.
    fn posted(tx: &Transaction) -> Vec<(i64, String)> {
        tx.prepare(
            "SELECT json_extract(message, '$.data.version'),
               json_extract(message, '$.data.wakes[0].state')
             FROM sends WHERE json_extract(message, '$.type') = ?1 ORDER BY rowid",
        )
        .unwrap()
        .query_map([ABBOT_STATUS], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    fn tick(tx: &Transaction, start: bool) {
        post(tx, "a", &factory(), NOW.parse().unwrap(), start).unwrap();
    }

    fn lookout_task(tx: &Transaction) {
        tx.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
             VALUES (1, 'k1', 'w', 's', 'queued', 'now', 'me/lookout', 0, 'watch', 's', 'now', '{\"abbot\":\"lookout\"}')",
            [],
        )
        .unwrap();
    }

    /// A status post of Lookout by runner `b` at `epoch` and `version`, read a minute ago.
    fn remote(epoch: i64, version: i64) -> Value {
        let at = (priory_runtime::clock::wall() - jiff::SignedDuration::from_mins(1)).to_string();
        json!({
            "runner": "b", "abbot": "lookout", "epoch": epoch, "version": version, "at": at,
            "state": "asleep", "state_since": null, "state_until": null, "breaker": null,
            "spend": { "today": 0.5 }, "workers": [],
            "wakes": [{ "id": "b:k", "key": "k", "at": at, "state": "done", "cost": 0.1 }],
        })
    }

    /// The `(epoch, version)` this machine keeps of runner `b`'s posts of Lookout.
    fn kept(tx: &Transaction) -> Option<(i64, i64)> {
        tx.query_row(
            "SELECT epoch, version FROM remote_abbot_status WHERE runner = 'b'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .unwrap()
    }

    #[test]
    fn a_burst_of_changes_posts_once_then_once_more_30_seconds_later_and_a_start_posts_unchanged() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        tx.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
             VALUES (1, 'k1', 'w', 's', 'queued', 'now', 'me/lookout', 0, 'watch', 's', 'now', '{\"abbot\":\"lookout\"}')",
            [],
        )
        .unwrap();

        tick(&tx, false);
        for state in ["running", "waiting", "running", "waiting", "running"] {
            tx.execute("UPDATE tasks SET state = ?1 WHERE id = 1", [state])
                .unwrap();
            tick(&tx, false);
        }
        let burst = posted(&tx);
        tx.execute("UPDATE abbot_status_posts SET checked = checked - 30", [])
            .unwrap();
        tick(&tx, false);
        tick(&tx, false);
        let later = posted(&tx);
        tick(&tx, true);

        assert_eq!(burst, [(1, "queued".to_owned())]);
        assert_eq!(later[1..], [(2, "running".to_owned())]);
        assert_eq!(posted(&tx)[2..], [(3, "running".to_owned())]);
    }

    #[test]
    fn a_post_carries_each_task_as_its_runner_and_key_and_a_report_as_the_task_other_machines_list()
    {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        tx.execute_batch(
            "INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, labels)
             VALUES (7, 'linear:ENG-7', 'w', 's', 'done', 'now', 'me/lookout', 0, 'watch', 's', '2026-12-19T09:00:00Z', '{\"abbot\":\"lookout\"}'),
               (8, 'schedule:brief', 'w', 's', 'done', 'now', 'me/lookout', 0, 'watch', 's', '2026-12-19T10:00:00Z', '{\"abbot\":\"lookout\"}');
             INSERT INTO reports (task, revision, report, put) VALUES (8, 1, '{}', '2026-12-19T10:01:00Z');",
        )
        .unwrap();

        tick(&tx, true);

        let wakes: Value = tx
            .query_row(
                "SELECT json_extract(message, '$.data.wakes') FROM sends",
                [],
                |row| row.get::<_, String>(0),
            )
            .map(|text| serde_json::from_str(&text).unwrap())
            .unwrap();
        let shown: Vec<[&Value; 3]> = wakes
            .as_array()
            .unwrap()
            .iter()
            .map(|wake| [&wake["id"], &wake["key"], &wake["report"]])
            .collect();
        assert_eq!(
            shown,
            [
                [
                    &json!("a:schedule:brief"),
                    &json!("schedule:brief"),
                    &json!("a:8")
                ],
                [
                    &json!("a:linear:ENG-7"),
                    &json!("linear:ENG-7"),
                    &Value::Null
                ],
            ]
        );
    }

    #[test]
    fn an_unchanged_abbot_posts_again_5_minutes_after_its_last_post_so_it_never_reads_stale() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        lookout_task(&tx);
        let start: Timestamp = NOW.parse().unwrap();
        let mut posts = Vec::new();
        for tick in 0..=120 {
            let now = start + jiff::SignedDuration::from_secs(30 * tick);
            tx.execute("UPDATE abbot_status_posts SET checked = checked - 30", [])
                .unwrap();
            post(&tx, "a", &factory(), now, false).unwrap();
            if posted(&tx).len() > posts.len() {
                posts.push(now);
            }
        }

        let gaps: Vec<i64> = posts
            .windows(2)
            .map(|pair| pair[1].as_second() - pair[0].as_second())
            .collect();
        assert_eq!(posts.len(), 13, "{posts:?}");
        assert!(gaps.iter().all(|gap| *gap == HEARTBEAT), "{gaps:?}");
    }

    #[test]
    fn a_post_of_a_newer_epoch_replaces_a_higher_version_and_an_older_one_does_not() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();

        mirror(&tx, &remote(100, 50), Some("a"), &factory()).unwrap();
        mirror(&tx, &remote(200, 1), Some("a"), &factory()).unwrap();
        let reset = kept(&tx);
        mirror(&tx, &remote(100, 51), Some("a"), &factory()).unwrap();

        assert_eq!(reset, Some((200, 1)));
        assert_eq!(kept(&tx), Some((200, 1)));
    }

    #[test]
    fn a_post_whose_workers_are_no_array_or_whose_wake_is_ahead_is_dropped_and_the_panel_still_reads()
     {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        mirror(&tx, &remote(1, 1), None, &factory()).unwrap();
        let mut workers = remote(1, 2);
        workers["workers"] = json!({ "oops": true });
        let mut ahead = remote(1, 3);
        ahead["wakes"][0]["at"] =
            json!((priory_runtime::clock::wall() + jiff::SignedDuration::from_mins(6)).to_string());

        mirror(&tx, &workers, None, &factory()).unwrap();
        mirror(&tx, &ahead, None, &factory()).unwrap();

        assert_eq!(kept(&tx), Some((1, 1)));
        let shown = chosen(&tx, "lookout", None).unwrap();
        assert_eq!(
            [&shown["from"]["runner"], &shown["workers"]],
            [&json!("b"), &json!([])]
        );
    }

    #[test]
    fn a_runner_serves_its_own_view_of_an_abbot_it_posts_over_a_post_with_newer_wakes() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        lookout_task(&tx);
        tick(&tx, true);
        mirror(&tx, &remote(1, 1), Some("a"), &factory()).unwrap();
        let local = json!({ "state": "asleep", "wakes": [{ "at": "2026-01-01T00:00:00Z" }] });

        let shown = chosen(&tx, "lookout", Some(local)).unwrap();

        assert_eq!(
            [&shown["from"], &shown["state"]],
            [&Value::Null, &json!("asleep")]
        );
    }

    #[test]
    fn mirror_refuses_or_keeps_random_and_mutated_posts_without_panicking() {
        let mut db = crate::state::memory();
        let tx = db.transaction().unwrap();
        let factory = factory();
        let fields = [
            "epoch",
            "version",
            "at",
            "state",
            "state_since",
            "state_until",
            "breaker",
            "spend",
            "workers",
            "wakes",
        ];
        let values = prop_oneof![
            Just(Value::Null),
            any::<i64>().prop_map(Value::from),
            any::<f64>().prop_map(Value::from),
            ".{0,30}".prop_map(Value::from),
            Just(json!([{}, 1, "x"])),
            Just(json!({ "at": "2999-01-01T00:00:00Z" })),
        ];
        proptest!(|(field in 0..fields.len(), value in values, text in ".{0,200}")| {
            let mut data = remote(1, 1);
            data[fields[field]] = value;
            mirror(&tx, &data, None, &factory).unwrap();
            let random = serde_json::from_str(&text).unwrap_or(Value::Null);
            mirror(&tx, &random, None, &factory).unwrap();
            chosen(&tx, "lookout", None).unwrap();
        });
    }
}
