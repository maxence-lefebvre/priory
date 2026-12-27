use crate::handler::{self, INTERRUPTED};
use crate::search;
use crate::stall::Group;
use crate::trace::{self, Trace};
use priory_factory::factory::Factory;
use rusqlite::{Connection, TransactionBehavior, params};

/// The most summarizer calls in flight at once.
pub(crate) const CALLS: usize = 2;

/// The most tasks a pass marks skipped without a summarizer, so a backlog spreads over passes.
pub(crate) const SKIPPED_A_PASS: usize = 500;

/// The model the summarizer calls: the `[search] tldr` agent's, else `haiku`. A factory with no
/// summarizer calls none.
pub(crate) fn model(factory: &Factory) -> Option<&str> {
    let agent = factory.agents.get(factory.search().tldr.as_ref()?)?;
    Some(agent.value.model.as_deref().unwrap_or(handler::MODEL))
}

/// The tasks that have no TL;DR and were never summarized, oldest first, with their request's title
/// and text: at most `room` of them.
pub(crate) fn due(db: &Connection, room: usize) -> rusqlite::Result<Vec<(i64, String, String)>> {
    // NOT IN reads `summaries` once; a correlated NOT EXISTS scanned it once per task.
    let mut statement = db.prepare(
        "SELECT task, title, request FROM task_text JOIN tasks ON tasks.id = task_text.task
         WHERE tasks.tldr IS NULL AND tasks.id NOT IN (SELECT task FROM summaries)
         ORDER BY task LIMIT ?1",
    )?;
    statement
        .query_map([room as i64], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect()
}

pub(crate) fn skipped(db: &Connection, task: i64, why: &str) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO summaries (task, answered, status)
         VALUES (?1, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?2)",
        params![task, why],
    )
    .map(drop)
}

pub(crate) fn called(db: &Connection, task: i64) -> rusqlite::Result<i64> {
    db.query_row(
        "INSERT INTO summaries (task) VALUES (?1) RETURNING id",
        [task],
        |row| row.get(0),
    )
}

pub(crate) fn spawned(
    db: &Connection,
    id: i64,
    pid: u32,
    started: Option<i64>,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE summaries SET pid = ?2, pid_started = ?3 WHERE id = ?1",
        params![id, pid, started],
    )
    .map(drop)
}

/// The summarizer calls a stopped daemon left unanswered, with their process group.
pub(crate) fn orphans(db: &Connection) -> rusqlite::Result<Vec<(i64, Option<Group>)>> {
    let mut statement =
        db.prepare("SELECT id, pid, pid_started FROM summaries WHERE answered IS NULL")?;
    statement
        .query_map([], |row| {
            let pid: Option<u32> = row.get(1)?;
            Ok((row.get(0)?, pid.zip(row.get(2)?)))
        })?
        .collect()
}

/// What the summarizer reads: the request alone.
pub(crate) fn prompt(title: &str, request: &str) -> String {
    format!(
        "You write the TL;DR of a task for Priory, which runs coding agents. People and agents search \
         tasks by it. Read the request below and answer with the TL;DR alone: what the task is about, \
         in plain words, in at most {} words, with no preamble.\n\nThe request:\n{title}\n{request}\n",
        search::WORDS
    )
}

/// Records summarizer call `id`'s answer, from its JSON `output` and process `status`. A successful
/// answer, cut at the limit, becomes the task's TL;DR unless another writer set one meanwhile.
pub(crate) fn answered(
    db: &mut Connection,
    trace: &Trace,
    id: i64,
    output: Option<&str>,
    status: &str,
    counter: Option<&crate::embed::Counter>,
) -> rusqlite::Result<()> {
    let (parsed, usage) = handler::parse(output);
    let text = parsed["result"]
        .as_str()
        .map(|text| search::fit(text, counter))
        .unwrap_or_default();
    let status = match (handler::succeeded(&parsed, status), text.is_empty()) {
        (true, false) => "written".to_owned(),
        (true, true) => "the summarizer gave no text".to_owned(),
        (false, _) if status == INTERRUPTED => status.to_owned(),
        (false, _) => format!("the summarizer call failed: {status}"),
    };
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let task: i64 = tx.query_row("SELECT task FROM summaries WHERE id = ?1", [id], |row| {
        row.get(0)
    })?;
    if status == "written" {
        tx.execute(
            "UPDATE tasks SET tldr = ?2 WHERE id = ?1 AND tldr IS NULL",
            params![task, text],
        )?;
    }
    tx.execute(
        "UPDATE summaries SET answered = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), status = ?2
         WHERE id = ?1",
        params![id, status],
    )?;
    let model = model(trace.factory).unwrap_or(handler::MODEL);
    trace::summarized(&tx, trace, task, &status, model, usage)?;
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The query before it read `summaries` once.
    const PER_TASK: &str = "SELECT task, title, request FROM task_text JOIN tasks ON tasks.id = task_text.task
         WHERE tasks.tldr IS NULL AND NOT EXISTS (SELECT 1 FROM summaries WHERE summaries.task = tasks.id)
         ORDER BY task LIMIT ?1";

    #[test]
    fn the_due_tasks_read_the_summaries_once_and_are_those_a_per_task_lookup_finds() {
        let mut db = crate::state::memory();
        db.execute_batch(
            "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 600)
             INSERT INTO tasks (id, key, workflow, step, state, trigger, source, pre_title, tldr)
               SELECT i, 'cli:t' || i, 'w', 's', 'done', 'cli', 'e' || i, 'title ' || i,
                 iif(i % 7 = 0, 'tl;dr', NULL) FROM n;
             INSERT INTO summaries (task, answered, status)
               SELECT id, '2026-12-01T00:00:00Z', 'exit 0' FROM tasks WHERE id % 3 != 0;",
        )
        .unwrap();
        let per_task: Vec<(i64, String, String)> = db
            .prepare(PER_TASK)
            .unwrap()
            .query_map([1_000], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        let (due, scanned) = crate::state::full_scans(&mut db, |db| due(db, 1_000).unwrap());
        let (_, scanned_per_task) = crate::state::full_scans(&mut db, |db| {
            let mut statement = db.prepare(PER_TASK).unwrap();
            statement.query_map([1_000], |_| Ok(())).unwrap().count()
        });

        assert_eq!(
            due.len(),
            172,
            "every third task, less the ones with a TL;DR"
        );
        assert_eq!(due, per_task);
        assert!(scanned < 2_000, "{scanned} full scan steps");
        assert!(
            scanned_per_task > 20_000,
            "{scanned_per_task} full scan steps"
        );
    }
}
