//! A jailed run's refused connections: its proxy on the host sends each refused host once, and
//! the daemon records it on the run's task, where a person can read it and add the host.

use rusqlite::{Connection, TransactionBehavior};
use serde::Deserialize;

/// `{"sandbox_refused": {...}}`, which a jailed run's proxy sends.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Line {
    pub(crate) sandbox_refused: Refused,
}

/// One refused connection of the run `session`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Refused {
    pub(crate) session: String,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) reason: String,
    #[serde(default)]
    pub(crate) asker: Option<String>,
}

/// The most bytes of a field the record keeps, since the run chooses the host it asks for.
const MOST: usize = 300;

/// The most refusals a run records. The next one records that more came, and later ones nothing.
pub(crate) const RECORDED: i64 = 100;

/// The reason of the record past `RECORDED`.
pub(crate) const MORE: &str = "more refused: Priory records no more of this run's refusals";

/// Records `refused` on the task of its live run, and nothing for a session with no live run. A
/// run records `RECORDED` refusals, then one that says more came.
pub(crate) fn record(
    db: &mut Connection,
    refused: &Refused,
    trace: &crate::trace::Trace,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let Some(run) = crate::tools::live_run(&tx, &refused.session)? else {
        return Ok(Ok(String::new()));
    };
    let recorded: i64 = tx.query_row(
        "SELECT count(*) FROM trace WHERE type = 'factory.sandbox.refused'
           AND json_extract(event, '$.data.run') = CAST(?1 AS TEXT)",
        [run.id],
        |row| row.get(0),
    )?;
    if recorded > RECORDED {
        return Ok(Ok(String::new()));
    }
    let cut = |text: &str| text.chars().take(MOST).collect::<String>();
    let reason = if recorded == RECORDED {
        MORE.to_owned()
    } else {
        cut(&refused.reason)
    };
    let kept = Refused {
        session: refused.session.clone(),
        host: cut(&refused.host),
        port: refused.port,
        reason,
        asker: refused.asker.as_deref().map(cut),
    };
    crate::trace::sandbox_refused(&tx, trace, run.id, &kept)?;
    tx.commit()?;
    Ok(Ok(String::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_records_a_hundred_refusals_then_one_that_says_more_came() {
        let factory = priory_factory::factory::Factory::default();
        let trace = crate::trace::Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let mut db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, branch)
             VALUES ('cli:a', 'w', 'a', 'running', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'priory/1');
             INSERT INTO runs (task, step, agent, tmux, session, idle)
             VALUES (1, 'a', 'a', 'priory-1', 's', 0);",
        )
        .unwrap();
        for port in 1..=RECORDED as u16 + 5 {
            let refused = Refused {
                session: "s".to_owned(),
                host: "a.com".to_owned(),
                port,
                reason: "not listed".to_owned(),
                asker: None,
            };
            record(&mut db, &refused, &trace).unwrap().unwrap();
        }
        let reasons: Vec<String> = db
            .prepare(
                "SELECT json_extract(event, '$.data.reason') FROM trace
                 WHERE type = 'factory.sandbox.refused' ORDER BY seq",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(reasons.len() as i64, RECORDED + 1);
        assert_eq!(reasons[RECORDED as usize - 1], "not listed");
        assert_eq!(reasons[RECORDED as usize], MORE);
    }
}
