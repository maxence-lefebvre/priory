//! A report asked again: the same question about the same subject to the same investigator within
//! an hour gets the stored report, marked with its age, and spends no run
//! (docs/daemon/tools.md#a-report-asked-again).

use super::{Asker, DATA, deliver, quoted, record_asked};
use crate::trace::Trace;
use priory_factory::factory::Consult;
use rusqlite::{Transaction, params};

/// How old a report may be and still be reused, in seconds.
const WINDOW: i64 = 3600;

/// A fresh report another consult may reuse.
pub(super) struct Source {
    pub id: i64,
    pub report: String,
    /// Seconds since the report ended its consult.
    pub age: f64,
}

/// `question` trimmed, each run of whitespace made one space, and case folded.
fn normalized(question: &str) -> String {
    question
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The newest fresh report `investigator` gave, within the hour, to `question` asked about the
/// subject of `task`: a consult of a task with the same key and repository, a null repository
/// matching only a null one. A reuse is never a source, so a report is never passed on past its
/// hour.
pub(super) fn source(
    tx: &Transaction,
    task: i64,
    investigator: &str,
    question: &str,
) -> rusqlite::Result<Option<Source>> {
    let wanted = normalized(question);
    let mut statement = tx.prepare(
        "SELECT consults.id, consults.question, consults.report,
           (julianday('now') - julianday(consults.reported)) * 86400
         FROM consults JOIN tasks ON tasks.id = consults.task
         WHERE tasks.key = (SELECT key FROM tasks WHERE id = ?1)
           AND tasks.repo IS (SELECT repo FROM tasks WHERE id = ?1)
           AND consults.investigator = ?2 AND consults.outcome = 'reported'
           AND consults.id NOT IN (SELECT consult FROM consult_reuses)
           AND consults.report IS NOT NULL
           AND julianday(consults.reported) >= julianday('now', '-' || ?3 || ' seconds')
         ORDER BY consults.reported DESC, consults.id DESC",
    )?;
    let candidates = statement.query_map(params![task, investigator, WINDOW], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, f64>(3)?,
        ))
    })?;
    for candidate in candidates {
        let (id, asked, report, age) = candidate?;
        if normalized(&asked) == wanted {
            return Ok(Some(Source { id, report, age }));
        }
    }
    Ok(None)
}

/// How long ago a report of `seconds` age was made: `less than a minute ago`, `1 minute ago` or
/// `12 minutes ago`.
pub(super) fn age(seconds: f64) -> String {
    match (seconds.max(0.0) / 60.0).floor() as i64 {
        0 => "less than a minute ago".to_owned(),
        1 => "1 minute ago".to_owned(),
        minutes => format!("{minutes} minutes ago"),
    }
}

/// Stores a consult of `asker` that reuses `source`'s report, queues no investigator's task, and
/// wakes the asking task with the report and its age, in the shape of a fresh report. Returns the
/// consult's id.
pub(super) fn store(
    tx: &Transaction,
    trace: &Trace,
    asker: &Asker,
    investigator: &str,
    question: &str,
    consult: &Consult,
    source: &Source,
) -> rusqlite::Result<i64> {
    tx.execute(
        "INSERT INTO consults (task, run, generation, step, agent, investigator, question, asked,
           deadline, cap)
         VALUES (?1, ?2, (SELECT generation FROM tasks WHERE id = ?1), ?3, ?4, ?5, ?6,
           strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?7)",
        params![
            asker.task,
            asker.run,
            asker.step,
            asker.agent.unwrap_or_default(),
            investigator,
            question,
            consult.cap()
        ],
    )?;
    let id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO consult_reuses (consult, source) VALUES (?1, ?2)",
        [id, source.id],
    )?;
    record_asked(
        tx,
        trace,
        Some(asker),
        asker.agent.unwrap_or_default(),
        investigator,
        id,
        question,
    )?;
    let text = format!(
        "consult {id} reported by {investigator}, a report from {}:\n{}\n{}",
        age(source.age),
        DATA,
        quoted(&source.report)
    );
    deliver(tx, trace, id, "reported", &source.report, &text)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{asking, factory};
    use super::*;
    use rusqlite::Connection;
    use serde_json::json;

    const QUESTION: &str = "Which release introduced WEB-41?";

    /// Adds a done task with `key` on `repo` whose consult of sentry asked `question` and ended as
    /// `outcome` `minutes` ago, or a person's consult when `key` is none.
    fn asked_before(
        db: &Connection,
        key: Option<&str>,
        repo: Option<&str>,
        question: &str,
        outcome: &str,
        minutes: i64,
    ) {
        let task = key.map(|key| {
            db.execute(
                "INSERT INTO tasks
                   (key, workflow, step, state, band, lane, lane_derived, trigger, source, repo,
                    entered)
                 VALUES (?1, 'build', 'implement', 'done', 'now', 'cli', 0, 'cli', ?1, ?2,
                   strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                params![key, repo],
            )
            .unwrap();
            db.last_insert_rowid()
        });
        db.execute(
            "INSERT INTO consults (task, generation, step, agent, investigator, question, asked,
               deadline, cap, outcome, report, reported)
             VALUES (?1, 1, 'implement', 'implementer', 'sentry', ?2,
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-' || (?4 + 1) || ' minutes'),
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 0.5, ?3, 'Release 4.2 introduced it.',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-' || ?4 || ' minutes', '-5 seconds'))",
            params![task, question, outcome, minutes],
        )
        .unwrap();
    }

    /// Task 1 consults sentry with `question`: the tool's reply, the new consult's `reused`, the
    /// investigators' tasks queued, and task 1's queued prompts.
    fn consult(db: &mut Connection, question: &str) -> (String, Option<i64>, i64, Vec<String>) {
        let factory = factory();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let asker = Asker {
            task: 1,
            run: 1,
            step: "implement",
            agent: Some("implementer"),
        };
        let tx = db.transaction().unwrap();
        let reply = super::super::ask(
            &tx,
            &asker,
            &json!({ "agent": "sentry", "question": question }),
            &trace,
        )
        .unwrap()
        .unwrap();
        tx.commit().unwrap();
        let reused = db
            .query_row(
                "SELECT source FROM consults LEFT JOIN consult_reuses ON consult = consults.id
                 WHERE task = 1 ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let investigations = db
            .query_row(
                "SELECT count(*) FROM tasks WHERE key LIKE 'priory:consult:%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let prompts = db
            .prepare("SELECT text FROM outbox WHERE task = 1 AND state = 'queued'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        (reply, reused, investigations, prompts)
    }

    #[test]
    fn the_same_question_about_the_same_subject_within_the_hour_reuses_the_report() {
        let mut db = asking();
        asked_before(&db, Some("cli:a"), None, QUESTION, "reported", 12);

        let (reply, reused, investigations, prompts) =
            consult(&mut db, "  which release\nintroduced   web-41? ");

        assert_eq!(
            reply,
            "consult 2 reuses consult 1's report from 12 minutes ago: end your turn now; it arrives as your next prompt"
        );
        assert_eq!(reused, Some(1));
        assert_eq!(investigations, 0);
        assert_eq!(prompts.len(), 1, "{prompts:?}");
        assert!(
            prompts[0].starts_with(&format!(
                "consult 2 reported by sentry, a report from 12 minutes ago:\n{DATA}\n> Release 4.2 introduced it."
            )),
            "{prompts:?}"
        );
        let (outcome, cost): (String, Option<f64>) = db
            .query_row(
                "SELECT outcome, cost FROM consults WHERE id = 2",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((outcome.as_str(), cost), ("reported", None));
    }

    #[test]
    fn a_report_older_than_an_hour_gets_a_fresh_run() {
        let mut db = asking();
        asked_before(&db, Some("cli:a"), None, QUESTION, "reported", 61);

        let (reply, reused, investigations, prompts) = consult(&mut db, QUESTION);

        assert!(reply.starts_with("consult 2 stored"), "{reply}");
        assert_eq!((reused, investigations), (None, 1));
        assert!(prompts.is_empty(), "{prompts:?}");
    }

    #[test]
    fn a_different_question_gets_a_fresh_run() {
        let mut db = asking();
        asked_before(&db, Some("cli:a"), None, QUESTION, "reported", 5);

        let (_, reused, investigations, _) = consult(&mut db, "Which commit introduced WEB-41?");

        assert_eq!((reused, investigations), (None, 1));
    }

    #[test]
    fn a_different_subject_gets_a_fresh_run() {
        let mut db = asking();
        asked_before(&db, Some("cli:b"), None, QUESTION, "reported", 5);

        let (_, reused, investigations, _) = consult(&mut db, QUESTION);

        assert_eq!((reused, investigations), (None, 1));
    }

    #[test]
    fn the_same_key_in_another_repository_or_none_gets_a_fresh_run() {
        let mut db = asking();
        db.execute("UPDATE tasks SET repo = 'owner/a' WHERE id = 1", [])
            .unwrap();
        asked_before(&db, Some("cli:a"), Some("owner/b"), QUESTION, "reported", 5);
        asked_before(&db, Some("cli:a"), None, QUESTION, "reported", 5);

        let (_, reused, investigations, _) = consult(&mut db, QUESTION);

        assert_eq!((reused, investigations), (None, 1));
    }

    #[test]
    fn the_same_key_in_the_same_repository_reuses_the_report() {
        let mut db = asking();
        db.execute("UPDATE tasks SET repo = 'owner/a' WHERE id = 1", [])
            .unwrap();
        asked_before(&db, Some("cli:a"), Some("owner/b"), QUESTION, "reported", 5);
        asked_before(&db, Some("cli:a"), Some("owner/a"), QUESTION, "reported", 5);

        let (_, reused, investigations, _) = consult(&mut db, QUESTION);

        assert_eq!((reused, investigations), (Some(2), 0));
    }

    #[test]
    fn a_persons_consult_is_never_reused() {
        let mut db = asking();
        asked_before(&db, None, None, QUESTION, "reported", 5);

        let (_, reused, investigations, _) = consult(&mut db, QUESTION);

        assert_eq!((reused, investigations), (None, 1));
    }

    #[test]
    fn a_consult_the_investigator_could_not_answer_is_never_reused() {
        let mut db = asking();
        asked_before(&db, Some("cli:a"), None, QUESTION, "unknown", 5);

        let (_, reused, investigations, _) = consult(&mut db, QUESTION);

        assert_eq!((reused, investigations), (None, 1));
    }

    #[test]
    fn a_reuse_is_never_reused_in_turn() {
        let mut db = asking();
        asked_before(&db, Some("cli:a"), None, QUESTION, "reported", 5);
        db.execute(
            "INSERT INTO consult_reuses (consult, source) VALUES (1, 1)",
            [],
        )
        .unwrap();

        let (_, reused, investigations, _) = consult(&mut db, QUESTION);

        assert_eq!((reused, investigations), (None, 1));
    }

    #[test]
    fn the_age_reads_in_whole_minutes() {
        assert_eq!(age(0.0), "less than a minute ago");
        assert_eq!(age(59.9), "less than a minute ago");
        assert_eq!(age(60.0), "1 minute ago");
        assert_eq!(age(119.0), "1 minute ago");
        assert_eq!(age(12.0 * 60.0 + 30.0), "12 minutes ago");
        assert_eq!(age(-3.0), "less than a minute ago");
    }

    #[test]
    fn a_question_matches_with_other_spacing_and_case_only() {
        assert_eq!(
            normalized("  Which release\n introduced  WEB-41? "),
            normalized("which release introduced web-41?")
        );
        assert_ne!(
            normalized("Which release introduced WEB-41?"),
            normalized("Which commit introduced WEB-41?")
        );
    }
}
