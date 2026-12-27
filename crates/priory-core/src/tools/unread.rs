//! A person's `say` or answer that waits in a queued prompt, which no run read yet
//! (docs/daemon/runs.md#a-persons-words-before-a-result).

use super::*;

/// What a person said or answered to `task` that waits in a queued prompt, oldest first, if any.
pub(crate) fn unread_words(tx: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT group_concat(said, char(10)) FROM (SELECT said FROM says
           CROSS JOIN outbox ON outbox.id = says.outbox
           WHERE task = ?1 AND state IN ('queued', 'attempted') ORDER BY outbox.id)",
        [task],
        |row| row.get(0),
    )
}

/// The reason `task` keeps as it ends `state`: `reason`, then the first of a person's words that
/// no run read. The words stay queued, so a reopen or a revive still carries them.
pub(crate) fn ending_reason(
    tx: &Connection,
    task: i64,
    state: &str,
    reason: Option<&str>,
) -> rusqlite::Result<Option<String>> {
    if reason.is_some_and(|reason| reason.contains(NO_RUN_READ)) {
        return Ok(reason.map(str::to_owned));
    }
    let Some(words) = unread_words(tx, task)? else {
        return Ok(reason.map(str::to_owned));
    };
    let first = one_line(&words);
    let note = match first.strip_prefix(SAYS) {
        Some(said) => format!("a say {NO_RUN_READ}: {said}"),
        None => format!("an answer {NO_RUN_READ}: {first}"),
    };
    Ok(Some(match reason {
        Some(reason) => format!("{reason}; {note}"),
        None => format!("{state} with {note}"),
    }))
}

const NO_RUN_READ: &str = "no run read";

/// At the daemon's start, marks each queued answer that a person gave an active task before
/// answers were marked as a person's words, then wakes each asleep task at a model step that holds
/// a person's queued words, as a `say` to it would. Ended tasks stay as they are.
pub(crate) fn heard_at_start(db: &mut Connection, workflows: &Workflows) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let answers: Vec<(i64, String)> = tx
        .prepare(
            "SELECT outbox.id, outbox.text FROM outbox JOIN tasks ON tasks.id = outbox.task
             WHERE outbox.state = 'queued' AND tasks.state NOT IN ('done', 'failed', 'dropped')
               AND instr(char(10) || outbox.text, char(10) || ?1) > 0
               AND NOT EXISTS (SELECT 1 FROM says WHERE says.outbox = outbox.id)",
        )?
        .query_map([ANSWER], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (prompt, text) in answers {
        let from = match text.strip_prefix(ANSWER) {
            Some(_) => 0,
            None => text.find(&format!("\n{ANSWER}")).map_or(0, |at| at + 1),
        };
        let words = &text[from..];
        if answered_by_person(&tx, prompt, words)? {
            heard_from_person(&tx, prompt, words)?;
        }
    }
    let asleep: Vec<(i64, String, String)> = tx
        .prepare(
            "SELECT DISTINCT tasks.id, tasks.workflow, tasks.step FROM tasks
             JOIN outbox ON outbox.task = tasks.id JOIN says ON says.outbox = outbox.id
             WHERE tasks.state = 'asleep' AND outbox.state = 'queued'",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (task, workflow, at) in asleep {
        if step(workflows, &workflow, &at).is_some_and(|step| step.decides == Decider::Model) {
            set_ready(&tx, task)?;
        }
    }
    tx.commit()
}

/// Whether the ask that the answer `words` in `prompt` names was answered by a person.
fn answered_by_person(tx: &Transaction, prompt: i64, words: &str) -> rusqlite::Result<bool> {
    let by: Vec<String> = tx
        .prepare(
            "SELECT asks.answered_by FROM asks JOIN outbox ON outbox.task = asks.task
             WHERE outbox.id = ?1 AND asks.answered_by IS NOT NULL AND asks.kind = 'agent'
               AND substr(?2, 1, length(?3 || coalesce(asks.name, CAST(asks.id AS TEXT)) || ' '))
                 = ?3 || coalesce(asks.name, CAST(asks.id AS TEXT)) || ' '",
        )?
        .query_map(params![prompt, words, ANSWER], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(by.iter().any(|by| by_person(by)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_marks_and_delivers_an_active_tasks_queued_answer_and_leaves_an_ended_one() {
        let dir = std::env::temp_dir().join(format!("priory-unread-{}", std::process::id()));
        let files = [
            ("factory.toml", "name = \"demo\"\n"),
            (
                "agents/implementer/agent.md",
                "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\nWork.\n",
            ),
            (
                "workflows/build.toml",
                "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\nagent = \"implementer\"\nprompt = \"Do it.\"\neffect = \"reversible\"\nnext = { passed = \"done\", failed = \"stop\" }\n",
            ),
        ];
        for (path, text) in files {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let factory = priory_factory::factory::load(&dir).0;
        std::fs::remove_dir_all(&dir).unwrap();
        let mut db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:a', 'build', 'implement', 'asleep', 'now', 'cli', 0, 'cli', 'a', 'now'),
                    ('cli:b', 'build', 'implement', 'done', 'now', 'cli', 0, 'cli', 'b', 'now'),
                    ('cli:c', 'build', 'implement', 'asleep', 'now', 'cli', 0, 'cli', 'c', 'now');
             INSERT INTO asks (task, step, kind, question, options, answer, answered_by)
             VALUES (1, 'implement', 'agent', 'Which?', '[]', 'Fix it first.', 'cli'),
                    (2, 'implement', 'agent', 'Which?', '[]', 'Fix it first.', 'cli'),
                    (3, 'implement', 'agent', 'Which?', '[]', 'Go on.', 'autopilot');
             INSERT INTO outbox (task, text) VALUES
               (1, 'Answer to ask 1 (revision 1): Fix it first.'),
               (2, 'Answer to ask 2 (revision 1): Fix it first.'),
               (3, 'Answer to ask 3 (revision 1): Go on.');",
        )
        .unwrap();

        heard_at_start(&mut db, &factory.workflows).unwrap();

        let rows: Vec<(String, Option<String>, bool)> = db
            .prepare(
                "SELECT tasks.state, says.said, outbox.wakes FROM tasks
                 JOIN outbox ON outbox.task = tasks.id LEFT JOIN says ON says.outbox = outbox.id
                 ORDER BY tasks.id",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            rows,
            [
                (
                    "ready".to_owned(),
                    Some("Answer to ask 1 (revision 1): Fix it first.".to_owned()),
                    true
                ),
                ("done".to_owned(), None, false),
                ("asleep".to_owned(), None, false),
            ]
        );
    }
}
