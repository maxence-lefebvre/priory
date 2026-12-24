use super::*;

/// Whether an answer, dismissal or fired wait of `run` waits in a queued prompt: a new ask or wait
/// would put the task to sleep over it.
pub(super) fn woken(tx: &Transaction, run: &Run) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT (EXISTS (SELECT 1 FROM waits WHERE run = ?1 AND fired IS NOT NULL)
           OR EXISTS (SELECT 1 FROM asks WHERE run = ?1
             AND (answer IS NOT NULL OR withdrawn_reason = 'dismissed')))
         AND EXISTS (SELECT 1 FROM outbox WHERE task = ?2 AND state = 'queued')
         OR EXISTS (SELECT 1 FROM actions WHERE task = ?2 AND action = 'answer' AND ended IS NULL)",
        params![run.id, run.task],
        |row| row.get(0),
    )
}

/// Whether a person's feedback the task kept, itself or through a subscription, waits in a queued
/// prompt.
pub(super) fn kept(tx: &Transaction, task: i64) -> rusqlite::Result<bool> {
    let mut statement = tx.prepare(
        "SELECT inbox.type, inbox.data FROM inbox JOIN outbox ON outbox.id = inbox.outbox
         WHERE inbox.task = ?1 AND inbox.outcome = 'kept' AND outbox.state = 'queued'
         UNION ALL
         SELECT inbox.type, inbox.data FROM subscription_deliveries AS heard
         JOIN inbox ON inbox.seq = heard.seq JOIN outbox ON outbox.id = heard.outbox
         WHERE heard.task = ?1 AND heard.outcome = 'kept' AND outbox.state = 'queued'",
    )?;
    let mut rows = statement.query([task])?;
    while let Some(row) = rows.next()? {
        let kind: String = row.get(0)?;
        let data: Value = serde_json::from_str(&row.get::<_, String>(1)?).unwrap_or_default();
        if feedback_on(&kind, &data).is_some() && !settles(&kind, &data) && data["own"] != true {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether a prompt that wakes the task, such as a person's `say`, is queued.
pub(super) fn said(tx: &Transaction, task: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM outbox WHERE task = ?1 AND state = 'queued' AND wakes)",
        [task],
        |row| row.get(0),
    )
}

/// The prompt that wakes an asleep task for `priory attach`.
pub(crate) const WOKEN: &str =
    "A person attached to your session to talk with you. Wait for what they type.";

/// How long a run `priory attach` woke stays live, idle and unwatched, before it sleeps again.
const WATCH_GRACE: &str = "-60 seconds";

/// Whether `run` took the prompt `priory attach` woke its task with.
fn attach_woke(tx: &Transaction, run: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM outbox JOIN attach_prompts ON attach_prompts.outbox = outbox.id
           WHERE outbox.run = ?1)",
        [run],
        |row| row.get(0),
    )
}

/// Whether the turn of `run`, which `priory attach` woke, ends with the run kept live for the
/// person: it sent no result, takes over the task's open ask, wait or consult, which `unwatched`
/// sleeps it on, and has no `say` or answer's command to wait for.
pub(super) fn kept_for_attach(tx: &Transaction, run: i64, task: i64) -> rusqlite::Result<bool> {
    if !attach_woke(tx, run)? || sent(tx, run)? || said(tx, task)? || commanding(tx, task)? {
        return Ok(false);
    }
    take_over(tx, run, task)?;
    let asked: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM asks WHERE run = ?1 AND answer IS NULL AND withdrawn IS NULL)",
        [run],
        |row| row.get(0),
    )?;
    Ok(asked || open_wait(tx, run)?.is_some() || crate::consult::open(tx, task)?.is_some())
}

/// Moves the task's open asks, waits and consults to `run`, which sleeps on them at its end.
pub(super) fn take_over(tx: &Transaction, run: i64, task: i64) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE asks SET run = ?2 WHERE task = ?1 AND run IS NOT NULL AND answer IS NULL AND withdrawn IS NULL",
        params![task, run],
    )?;
    tx.execute(
        "UPDATE waits SET run = ?2 WHERE task = ?1 AND fired IS NULL AND withdrawn IS NULL AND NOT daemon",
        params![task, run],
    )?;
    tx.execute(
        "UPDATE consults SET run = ?2 WHERE task = ?1 AND outcome IS NULL",
        params![task, run],
    )?;
    Ok(())
}

/// Records a watch of each live run `priory attach` woke that a client that can type watches, and
/// puts back to sleep each one that sits idle on its open ask, wait or consult, has no prompt to
/// type, and that no such client watched for a minute. Returns the tmux sessions to kill.
pub(crate) fn unwatched(
    db: &mut Connection,
    factory: &Factory,
    watched: &dyn Fn(&str) -> bool,
) -> rusqlite::Result<Vec<String>> {
    crate::state::read_first(db, |tx| {
        let woken: Vec<(i64, String, bool)> = tx
        .prepare(&format!(
            "SELECT id, tmux, idle = 1 AND ready = 1
               AND julianday(signaled) < julianday('now', '{WATCH_GRACE}')
               AND coalesce(julianday(watched) < julianday('now', '{WATCH_GRACE}'), 1)
               AND (EXISTS (SELECT 1 FROM asks WHERE asks.run = runs.id
                      AND answer IS NULL AND withdrawn IS NULL)
                 OR EXISTS (SELECT 1 FROM waits WHERE waits.run = runs.id
                      AND fired IS NULL AND withdrawn IS NULL AND NOT daemon)
                 OR EXISTS (SELECT 1 FROM consults WHERE consults.task = runs.task
                      AND outcome IS NULL))
               AND NOT EXISTS (SELECT 1 FROM outbox WHERE outbox.task = runs.task
                 AND outbox.state IN ('queued', 'attempted', 'uncertain')
                 AND outbox.id NOT IN {RESENT})
               AND NOT EXISTS (SELECT 1 FROM results WHERE results.run = runs.id)
             FROM runs LEFT JOIN run_watches ON run_watches.run = runs.id
             WHERE ended IS NULL
               AND EXISTS (SELECT 1 FROM outbox JOIN attach_prompts ON attach_prompts.outbox = outbox.id
                 WHERE outbox.run = runs.id)
             ORDER BY id",
            RESENT = crate::state::RESENT
        ))?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
        let mut kill = Vec::new();
        for (run, tmux, due) in woken {
            if watched(&tmux) {
                tx.execute(
                    &format!(
                        "INSERT INTO run_watches (run, watched) VALUES (?1, {NOW})
                     ON CONFLICT (run) DO UPDATE SET watched = excluded.watched"
                    ),
                    [run],
                )?;
            } else if due {
                kill.extend(sleep(tx, run, factory)?);
            }
        }
        Ok(kill)
    })
}

pub(super) fn commanding(tx: &Transaction, task: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM actions WHERE task = ?1 AND action = 'answer' AND ended IS NULL)",
        [task],
        |row| row.get(0),
    )
}
