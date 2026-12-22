//! Pruning: each journal's entries past its `keep`, on every tick and when a person asks.

use herdr_bus::Message;
use priory_factory::factory::{Factory, Keep};
use priory_intake::intake::JOURNAL_PRUNED;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// Deletes the applied entries of trigger `trigger` past the `keep` its last write on the log
/// carried, or the default: all but the newest `Count` in log order, or those written more than `For`
/// before the journal clock. This runner's own entries on their way stay until it reads them back.
pub(super) fn prune_one(db: &Connection, trigger: &str) -> rusqlite::Result<usize> {
    let carried: Option<String> = db
        .query_row(
            "SELECT keep FROM journal_keeps WHERE trigger = ?1",
            [trigger],
            |row| row.get(0),
        )
        .optional()?;
    let keep = carried
        .and_then(|text| serde_json::from_str(&text).ok())
        .and_then(|value: Value| Keep::parse(&value))
        .unwrap_or(Keep::DEFAULT);
    match keep {
        Keep::Count(count) => db.execute(
            "DELETE FROM journal_entries WHERE trigger = ?1 AND seq IS NOT NULL
               AND seq NOT IN (SELECT seq FROM journal_entries
                               WHERE trigger = ?1 AND seq IS NOT NULL ORDER BY seq DESC LIMIT ?2)",
            params![trigger, count],
        ),
        Keep::For(kept) => db.execute(
            "DELETE FROM journal_entries WHERE trigger = ?1 AND seq IS NOT NULL
               AND at < (SELECT at FROM journal_clock) - ?2",
            params![trigger, i64::try_from(kept.as_millis()).unwrap_or(i64::MAX)],
        ),
    }
}

/// On each tick: deletes every journal's entries past its `keep`, as of the journal clock. Both
/// come from the log, so this deletes only what the next write of each trigger would.
pub(crate) fn prune(db: &Connection) -> rusqlite::Result<()> {
    let triggers: Vec<String> = db
        .prepare("SELECT DISTINCT trigger FROM journal_entries WHERE seq IS NOT NULL")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for trigger in triggers {
        prune_one(db, &trigger)?;
    }
    Ok(())
}

/// `priory journal prune`: publishes `priory.journal.pruned` as `person`'s, with trigger
/// `trigger`'s `keep` from `factory`, so every runner applies that keep at once. A duration's message
/// also drops the entries written before `now` minus the keep.
pub fn prune_now(
    factory: &Factory,
    trigger: &str,
    person: &str,
    now: jiff::Timestamp,
) -> Result<String, String> {
    let Some(found) = factory.triggers.get(trigger) else {
        return Err(format!("the factory has no trigger {trigger}"));
    };
    let keep = found.value.keep();
    let mut data = json!({ "trigger": trigger, "person": person, "keep": keep.to_value() });
    let said = match keep {
        Keep::For(kept) => {
            let before = jiff::SignedDuration::try_from(kept)
                .ok()
                .and_then(|kept| now.checked_sub(kept).ok())
                .unwrap_or(jiff::Timestamp::MIN);
            data["before"] = json!(before.to_string());
            format!("every runner drops its entries written before {before}")
        }
        Keep::Count(count) => format!("every runner keeps its newest {count} entries"),
    };
    let message = Message::new(JOURNAL_PRUNED, data)
        .subject(trigger.to_owned())
        .time(now);
    crate::runners::publish_all(factory.log(), &[message]).map_err(|(_, unsent)| match unsent {
        crate::runners::Unsent::Nothing(why) | crate::runners::Unsent::Unconfirmed(why) => why,
    })?;
    Ok(format!("pruned the journal of {trigger}: {said}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journals::fixtures::*;
    use priory_intake::intake::JOURNAL_APPENDED;

    #[test]
    fn entries_past_a_count_keep_leave_every_runners_tables() {
        let factory = factory_with("count", "[journal]\nkeep = 2\n");
        let (mut a, mut b) = (runner("daily"), runner("daily"));
        let from_a = own(
            &mut a,
            &factory,
            "journal_append",
            json!({ "kind": "run", "body": 0 }),
        );
        assert_eq!(from_a.data["keep"], 2, "a write carries its factory's keep");
        let mut log = vec![request("daily"), from_a];
        log.extend((1..=3).map(|n| keeping(written(JOURNAL_APPENDED, "run", json!(n)), json!(2))));
        fold(&mut a, &log[1..]);
        // b ticks between its reads; a reads every message at once.
        fold(&mut b, &log[1..3]);
        prune(&b).unwrap();
        fold(&mut b, &log[3..]);
        let mut later = crate::state::memory();
        fold(&mut later, &log);

        assert_eq!(bodies(&a, "daily"), [json!(2), json!(3)]);
        assert_eq!(tables(&a), tables(&b));
        assert_eq!(tables(&a), tables(&later));
    }

    #[test]
    fn entries_older_than_a_duration_keep_leave_every_runners_tables() {
        let entry = |body: i64, time: &str| {
            keeping(written(JOURNAL_APPENDED, "run", json!(body)), json!("1d")).time(at(time))
        };
        let log = vec![
            request("daily"),
            entry(1, "2026-11-20T07:00:00Z"),
            entry(2, "2026-11-20T08:00:00Z"),
            entry(3, "2026-11-21T07:30:00Z"),
            entry(4, "2026-11-22T07:00:00Z"),
        ];
        let (mut a, mut b) = (crate::state::memory(), crate::state::memory());
        fold(&mut a, &log);
        for message in &log {
            fold(&mut b, std::slice::from_ref(message));
            prune(&b).unwrap();
        }
        // A runner's own clock is days later, and moves nothing.
        prune(&a).unwrap();
        let mut later = crate::state::memory();
        fold(&mut later, &log);

        assert_eq!(bodies(&a, "daily"), [json!(3), json!(4)]);
        assert_eq!(tables(&a), tables(&b));
        assert_eq!(tables(&a), tables(&later));
    }

    #[test]
    fn a_persons_prune_applies_and_one_that_names_no_person_does_not() {
        let entry =
            |body: i64, time: &str| written(JOURNAL_APPENDED, "run", json!(body)).time(at(time));
        let prune = |before: &str, person: Option<&str>| {
            let mut data = json!({ "trigger": "daily", "before": before });
            if let Some(person) = person {
                data["person"] = json!(person);
            }
            Message::new(JOURNAL_PRUNED, data).subject("daily")
        };
        let mut a = crate::state::memory();
        fold(
            &mut a,
            &[
                request("daily"),
                entry(1, "2026-11-20T07:00:00Z"),
                entry(2, "2026-11-20T09:00:00Z"),
                entry(3, "2026-11-20T11:00:00Z"),
                prune("2026-11-20T12:00:00Z", None),
                prune("2026-11-20T08:00:00Z", Some("a-person")),
            ],
        );
        assert_eq!(bodies(&a, "daily"), [json!(2), json!(3)]);
        // A count carries no time: the keep it carries prunes, and later entries keep to it.
        let count = |keep: Value| {
            Message::new(
                JOURNAL_PRUNED,
                json!({ "trigger": "daily", "person": "a-person", "keep": keep }),
            )
        };
        fold(&mut a, &[count(json!(0)), count(json!(1))]);
        assert_eq!(bodies(&a, "daily"), [json!(3)]);
        fold(&mut a, &[entry(4, "2026-11-20T13:00:00Z")]);
        assert_eq!(bodies(&a, "daily"), [json!(4)]);

        let outcomes: Vec<String> = a
            .prepare("SELECT outcome FROM inbox WHERE type = ?1 ORDER BY seq")
            .unwrap()
            .query_map([JOURNAL_PRUNED], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(outcomes, ["refused", "noted", "refused", "noted"]);
    }
}
