//! A person's instruction in place of a plan approval or a gate's ask: the task goes back to the
//! step whose result waits on it.

use super::{
    Answer, NOW, SESSION, by_person, decider, drop_lead, enter, plan_changed, queue_first,
    void_approvals,
};
use crate::trace::{self, Trace};
use rusqlite::{Transaction, params};

/// Applies `answer`, text that is no option of the plan approval ask of `task` at grading step
/// `at`: only a person or their own session redirects.
#[allow(clippy::too_many_arguments)]
pub(super) fn redirect(
    tx: &Transaction,
    trace: &Trace,
    answer: &Answer,
    task: i64,
    label: &str,
    workflow: &str,
    at: &str,
    options: &[String],
) -> rusqlite::Result<Result<String, String>> {
    if !may_redirect(&answer.by) {
        return Ok(Err(format!(
            "ask {label} takes one of: {}",
            options.join(", ")
        )));
    }
    if let Some(refused) = plan_changed(tx, answer, label)? {
        return Ok(Err(refused));
    }
    tx.execute(
        &format!("UPDATE asks SET answer = ?2, answered = {NOW}, answered_by = ?3 WHERE id = ?1"),
        params![answer.ask, answer.text, answer.by],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO redirects (ask) VALUES (?1)",
        [answer.ask],
    )?;
    drop_lead(tx, answer.ask, &format!("ask {label} was answered first"))?;
    void_approvals(tx, task)?;
    rerun(
        tx,
        trace,
        task,
        workflow,
        at,
        &format!(
            "{} answered your plan with an instruction instead of approving it: {}. \
             Revise your plan or your result to follow it, then end the step again.",
            decider(&answer.by),
            answer.text.trim_end().trim_end_matches('.')
        ),
    )?;
    Ok(Ok(format!("ask {label} answered: back to step {at}")))
}

/// Whether `by` may answer an ask with an instruction: a person or their own session.
pub(crate) fn may_redirect(by: &str) -> bool {
    by_person(by) || by.starts_with(SESSION)
}

/// Sends `task` back to step `at` of `workflow` with `instruction` ahead of the step's own prompt.
pub(crate) fn rerun(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    workflow: &str,
    at: &str,
    instruction: &str,
) -> rusqlite::Result<()> {
    trace::ended_with(tx, trace, task, "redirected", None, Some("human"), None)?;
    // Queued after the step's own prompt, the instruction leads the prompt the agent reads.
    enter(tx, task, workflow, at, None, "", trace.factory)?;
    queue_first(tx, task, instruction).map(drop)
}

#[cfg(test)]
mod tests {
    use super::super::{AUTOPILOT, answer_in};
    use super::*;
    use std::path::Path;

    #[test]
    fn only_a_person_or_their_session_redirects_a_plan_approval() {
        let groom = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/groom");
        let factory = priory_factory::factory::load(&groom).0;
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: priory_runtime::transcript::usage,
        };
        let mut db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, band, lane, lane_derived, trigger,
               source, entered, intervention)
             VALUES ('cli:7', 'groom', 'groom', 'asleep', 'now', 'cli', 0, 'cli', '7',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'plan');
             INSERT INTO asks (task, step, kind, question, options)
             VALUES (1, 'groom', 'step', 'groom: approve the plan graded green?',
               '[\"approved\",\"rejected\"]');",
        )
        .unwrap();
        let tx = db.transaction().unwrap();

        for by in ["agent:lead", AUTOPILOT] {
            let answer = Answer {
                ask: 1,
                text: "film a way to reproduce first".to_owned(),
                revision: 1,
                run: false,
                by: by.to_owned(),
                comments: Vec::new(),
            };
            assert_eq!(
                answer_in(&tx, &answer, &trace, &|_, _| None).unwrap(),
                Err("ask 1 takes one of: approved, rejected".to_owned()),
                "{by}"
            );
        }
        let open: bool = tx
            .query_row(
                "SELECT answer IS NULL AND NOT EXISTS (SELECT 1 FROM redirects) FROM asks",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(open, "the ask stays open");
    }
}
