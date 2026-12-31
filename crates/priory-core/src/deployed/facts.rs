//! A deploy hold's facts: what its reason says and what a runner needs to judge it, as its owner
//! reads them from its row and another runner from the hold's held message.

use super::{Spec, checked, delay, seconds, short, unknown};
use priory_factory::factory::{Deployed, Named, Span, Then};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

/// A deploy hold's condition and its phase.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Facts {
    pub(crate) spec: Spec,
    give_up: String,
    deployed: Option<String>,
    pub(crate) until: Option<String>,
    rolled_back: Option<String>,
    unreadable: Option<String>,
    /// Whether the intake's newest read says GitHub does not know the commit.
    unknown: bool,
}

impl Facts {
    /// The facts of the deploy hold `hold`, or `None` when it has no deploy row.
    pub(crate) fn of(tx: &Transaction, hold: i64) -> rusqlite::Result<Option<Facts>> {
        let facts = tx
            .query_row(
                "SELECT d.repo, d.environment, d.pull_request, d.sha, d.then_minutes,
                   d.give_up_days, d.give_up, d.deployed, holds.until, d.rolled_back, d.unreadable
                 FROM holds JOIN deploy_holds AS d ON d.hold = holds.id WHERE holds.id = ?1",
                [hold],
                |row| {
                    Ok(Facts {
                        spec: Spec {
                            repo: row.get(0)?,
                            environment: row.get(1)?,
                            pull_request: row.get(2)?,
                            sha: row.get(3)?,
                            then_minutes: row.get(4)?,
                            give_up_days: row.get(5)?,
                        },
                        give_up: row.get(6)?,
                        deployed: row.get(7)?,
                        until: row.get(8)?,
                        rolled_back: row.get(9)?,
                        unreadable: row.get(10)?,
                        unknown: false,
                    })
                },
            )
            .optional()?;
        let Some(mut facts) = facts else {
            return Ok(None);
        };
        if let (None, Some(sha)) = (&facts.deployed, &facts.spec.sha) {
            facts.unknown = unknown(tx, &facts.spec.repo, &facts.spec.environment, sha)?;
        }
        Ok(Some(facts))
    }

    /// What the hold waits for, as its task's reason says it.
    pub(crate) fn text(&self) -> String {
        let spec = &self.spec;
        let delay = delay(spec.then_minutes);
        let mut text = match (&self.deployed, &self.until, &spec.sha) {
            (Some(deployed), Some(until), _) => format!(
                "waits until {}, deployed at {}",
                seconds(until),
                seconds(deployed)
            ),
            (_, _, Some(sha)) => format!(
                "waits for {} {} in {}{delay}",
                spec.repo,
                short(sha),
                spec.environment
            ),
            (_, _, None) => format!(
                "waits for {}#{} to merge, then for its merge commit in {}{delay}",
                spec.repo,
                spec.pull_request.unwrap_or_default(),
                spec.environment
            ),
        };
        if let (None, Some(at)) = (&self.deployed, &self.rolled_back) {
            text.push_str(&format!(" (rolled back at {})", seconds(at)));
        }
        if let (None, Some(sha), true) = (&self.deployed, &spec.sha, self.unknown) {
            text.push_str(&format!(
                " (GitHub does not know commit {} in {}: a commit lost in a squash merge never deploys, so hold on its pull request)",
                short(sha),
                spec.repo
            ));
        }
        if let Some(why) = &self.unreadable {
            text.push_str(&format!(
                " (cannot read deployments of {} in {}: {why})",
                spec.environment, spec.repo
            ));
        }
        text
    }

    /// The facts as a held message carries them.
    pub(crate) fn json(&self) -> Value {
        let spec = &self.spec;
        json!({
            "repo": spec.repo, "environment": spec.environment,
            "pull_request": spec.pull_request, "sha": spec.sha,
            "then": spec.then_minutes.map_or_else(|| json!("full_utc_day"), |minutes| json!(minutes)),
            "give_up_days": spec.give_up_days, "give_up": self.give_up,
            "deployed": self.deployed, "until": self.until, "rolled_back": self.rolled_back,
            "unreadable": self.unreadable, "unknown": self.unknown,
        })
    }

    /// The facts a held message's `value` carries, checked as a new hold's condition is, or
    /// `None` when a field is missing or wrong.
    pub(crate) fn read(value: &Value) -> Option<Facts> {
        let text = |field: &str| value[field].as_str().map(str::to_owned);
        let time = |field: &str| match &value[field] {
            Value::Null => Some(None),
            Value::String(time) if time.parse::<jiff::Timestamp>().is_ok() => {
                Some(Some(time.clone()))
            }
            _ => None,
        };
        let sha = match &value["sha"] {
            Value::Null => None,
            sha => Some(sha.as_str()?.to_owned()),
        };
        let pull_request = match &value["pull_request"] {
            Value::Null => None,
            number => Some(number.as_u64()?),
        };
        let then = match &value["then"] {
            Value::String(named) if named == "full_utc_day" => Then::Named(Named::FullUtcDay),
            minutes => Then::Span(Span {
                minutes: Some(u32::try_from(minutes.as_u64()?).ok()?),
                ..Span::default()
            }),
        };
        let deployed = Deployed {
            repo: Some(text("repo")?),
            commit: sha.clone(),
            pull_request: pull_request.filter(|_| sha.is_none()),
            environment: text("environment")?,
            then: Some(then),
            give_up_days: Some(u32::try_from(value["give_up_days"].as_u64()?).ok()?),
        };
        let mut spec = checked(&deployed, None).ok()?;
        if spec.sha.is_some() {
            spec.pull_request = match pull_request {
                Some(number) => Some(i64::try_from(number).ok().filter(|number| *number > 0)?),
                None => None,
            };
        }
        Some(Facts {
            spec,
            give_up: time("give_up")??,
            deployed: time("deployed")?,
            until: time("until")?,
            rolled_back: time("rolled_back")?,
            unreadable: match &value["unreadable"] {
                Value::Null => None,
                why => Some(why.as_str()?.to_owned()),
            },
            unknown: value["unknown"].as_bool()?,
        })
    }

    /// Records the facts for the new `holds` row `hold` of a task given held. It keeps the give-up
    /// time, so a move never lengthens the wait. The phase is left to the next judgment, which
    /// reads this runner's own deployment events.
    pub(crate) fn carry(&self, tx: &Transaction, hold: i64) -> rusqlite::Result<()> {
        let spec = &self.spec;
        tx.execute(
            "INSERT OR REPLACE INTO deploy_holds
               (hold, repo, environment, pull_request, sha, then_minutes, give_up_days, give_up)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                hold,
                spec.repo,
                spec.environment,
                spec.pull_request,
                spec.sha,
                spec.then_minutes,
                spec.give_up_days,
                self.give_up
            ],
        )
        .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{READ, STATUS, insert};
    use super::*;
    use rusqlite::Connection;

    const SHA: &str = "18e5f79";

    /// A state where task 1 is held on a deploy of acme/shop `SHA` in production, then 1 h, and
    /// task 2 is queued.
    fn held() -> Connection {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source, changed, lane, reason)
               VALUES ('cli:1', 'w', 'build', 'held', 't', 'e', '2026-12-25T10:00:00Z', 'core', 'held'),
                      ('cli:2', 'w', 'build', 'queued', 't', 'e', '2026-12-25T10:00:00Z', 'core', NULL);
             INSERT INTO holds (task, reason, kind, resource, resume)
               VALUES (1, 'r', 'time', 'github:acme/shop@deploy:production', 'queued');",
        )
        .unwrap();
        let spec = Spec {
            repo: "acme/shop".to_owned(),
            environment: "production".to_owned(),
            pull_request: None,
            sha: Some(SHA.to_owned()),
            then_minutes: Some(60),
            give_up_days: 14,
        };
        let tx = db.unchecked_transaction().unwrap();
        insert(&tx, 1, &spec).unwrap();
        tx.commit().unwrap();
        db
    }

    fn event(db: &Connection, kind: &str, data: Value) {
        db.execute(
            "INSERT INTO inbox (id, type, time, data, links, outcome)
             VALUES (hex(randomblob(8)), ?1, '2026-12-25T10:00:00Z', ?2, '[]', 'done')",
            params![kind, data.to_string()],
        )
        .unwrap();
    }

    /// Task 1's reason on its runner, and as another runner shows it from its held message.
    fn owner_and_remote(tx: &Transaction) -> (String, Value) {
        let owner = format!("held: r, {}", super::super::text(tx, 1).unwrap());
        let spec = crate::hold::spec(tx, 1).unwrap().unwrap();
        let mut task = json!({ "state": "held" });
        crate::hold::remote::show(&mut task, Some(&spec.to_string()));
        assert_eq!(task["reason"], owner, "{spec}");
        (owner, task)
    }

    #[test]
    fn another_runner_shows_each_phase_of_a_deploy_hold_as_its_owner_does() {
        let db = held();
        let tx = db.unchecked_transaction().unwrap();
        let phases = [
            "UPDATE deploy_holds SET sha = NULL, pull_request = 42",
            "UPDATE deploy_holds SET sha = '18e5f79', pull_request = NULL",
            "UPDATE deploy_holds SET deployed = '2026-12-24T10:02:41.000Z';
             UPDATE holds SET until = '2026-12-24T11:02:41.000Z'",
            "UPDATE deploy_holds SET deployed = NULL, rolled_back = '2026-12-24T12:00:00.000Z';
             UPDATE holds SET until = NULL",
            "UPDATE deploy_holds SET unreadable = 'Resource not accessible (HTTP 403)'",
        ];
        let mut reasons = vec![];
        for phase in phases {
            tx.execute_batch(phase).unwrap();
            let (owner, task) = owner_and_remote(&tx);
            assert_eq!(task["conditions"][0]["kind"], "deploy", "{task}");
            assert_eq!(
                task["conditions"][0]["resource"], "github:acme/shop@deploy:production",
                "{task}"
            );
            reasons.push(owner);
        }
        event(
            &db,
            READ,
            json!({ "repo": "acme/shop", "environment": "production", "unknown": [SHA] }),
        );
        let (owner, _) = owner_and_remote(&tx);
        reasons.push(owner);
        assert_eq!(
            reasons,
            [
                "held: r, waits for acme/shop#42 to merge, then for its merge commit in production, then 1 h",
                "held: r, waits for acme/shop 18e5f79 in production, then 1 h",
                "held: r, waits until 2026-12-24T11:02:41Z, deployed at 2026-12-24T10:02:41Z",
                "held: r, waits for acme/shop 18e5f79 in production, then 1 h (rolled back at 2026-12-24T12:00:00Z)",
                "held: r, waits for acme/shop 18e5f79 in production, then 1 h (rolled back at 2026-12-24T12:00:00Z) (cannot read deployments of production in acme/shop: Resource not accessible (HTTP 403))",
                "held: r, waits for acme/shop 18e5f79 in production, then 1 h (rolled back at 2026-12-24T12:00:00Z) (GitHub does not know commit 18e5f79 in acme/shop: a commit lost in a squash merge never deploys, so hold on its pull request) (cannot read deployments of production in acme/shop: Resource not accessible (HTTP 403))",
            ]
        );
    }

    #[test]
    fn a_deploy_holds_spec_changes_with_its_phase_only() {
        let db = held();
        let tx = db.unchecked_transaction().unwrap();
        let spec = || crate::hold::spec(&tx, 1).unwrap().unwrap().to_string();
        let before = spec();
        assert_eq!(spec(), before);
        tx.execute_batch("UPDATE deploy_holds SET deployed = '2026-12-24T10:02:41.000Z'")
            .unwrap();
        assert_ne!(spec(), before);
    }

    #[test]
    fn a_given_task_keeps_its_deploy_hold_and_its_give_up_time() {
        let db = held();
        let tx = db.unchecked_transaction().unwrap();
        tx.execute_batch("UPDATE deploy_holds SET give_up = '2026-12-30T00:00:00.000Z'")
            .unwrap();
        let spec = crate::hold::spec(&tx, 1).unwrap().unwrap();
        crate::hold::carried(&tx, 2, &spec).unwrap();
        let (state, reason, give_up, kind): (String, String, String, String) = tx
            .query_row(
                &format!(
                    "SELECT tasks.state, tasks.reason, d.give_up, {} FROM tasks
                     JOIN holds ON holds.task = tasks.id JOIN deploy_holds AS d ON d.hold = holds.id
                     WHERE tasks.id = 2",
                    super::super::KIND
                ),
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(state, "held");
        assert_eq!(
            reason,
            "held: r, waits for acme/shop 18e5f79 in production, then 1 h"
        );
        assert_eq!(give_up, "2026-12-30T00:00:00.000Z");
        assert_eq!(kind, "deploy");
    }

    #[test]
    fn a_given_task_whose_deploy_and_delay_passed_is_released_on_its_new_runner() {
        let db = held();
        event(
            &db,
            STATUS,
            json!({ "repo": "acme/shop", "environment": "production", "deployment": 5,
                "state": "success", "time": "2026-12-01T00:00:00Z",
                "succeeded": "2026-12-01T00:00:00Z", "contains": [SHA] }),
        );
        let tx = db.unchecked_transaction().unwrap();
        let spec = crate::hold::spec(&tx, 1).unwrap().unwrap();
        crate::hold::carried(&tx, 2, &spec).unwrap();
        let state: String = tx
            .query_row("SELECT state FROM tasks WHERE id = 2", [], |row| row.get(0))
            .unwrap();
        assert_eq!(state, "queued");
    }

    #[test]
    fn a_published_deploy_condition_with_a_wrong_field_is_not_read() {
        let db = held();
        let tx = db.unchecked_transaction().unwrap();
        let good = Facts::of(&tx, 1).unwrap().unwrap().json();
        assert!(Facts::read(&good).is_some(), "{good}");
        for (field, wrong) in [
            ("repo", json!("not a repo")),
            ("environment", json!("")),
            ("sha", json!("xyz")),
            ("then", json!("tomorrow")),
            ("give_up_days", json!(0)),
            ("give_up", Value::Null),
            ("deployed", json!("yesterday")),
            ("unknown", Value::Null),
        ] {
            let mut published = good.clone();
            published[field] = wrong;
            assert_eq!(Facts::read(&published), None, "{published}");
        }
    }

    proptest::proptest! {
        #[test]
        fn any_published_deploy_condition_is_read_without_panicking(
            value in proptest::arbitrary::any::<String>()
        ) {
            if let Ok(value) = serde_json::from_str::<Value>(&value) {
                let _ = Facts::read(&value);
            }
            let _ = Facts::read(&json!({ "repo": value, "environment": "e", "then": 0,
                "give_up_days": 1, "give_up": "2026-12-30T00:00:00Z", "unknown": false }));
        }
    }
}
