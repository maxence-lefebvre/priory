use super::*;

/// The open time waits whose instant passed and task waits whose task ended.
pub(crate) const DUE: &str =
    "SELECT waits.id, waits.task, waits.until, waits.target, target.state FROM waits
     JOIN tasks ON tasks.id = waits.task LEFT JOIN tasks AS target ON target.id = waits.target
     WHERE waits.kind IN ('time', 'task') AND waits.fired IS NULL AND waits.withdrawn IS NULL
     AND tasks.state NOT IN ('done', 'failed', 'dropped')
     AND ((waits.kind = 'time' AND waits.until <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
       OR (waits.kind = 'task' AND target.state IN ('done', 'failed', 'dropped')))
     ORDER BY waits.id";

/// Fires every open time wait whose instant passed and task wait whose task ended.
pub(crate) fn due(tx: &Transaction) -> rusqlite::Result<()> {
    let mut fired = Vec::new();
    {
        let mut statement = tx.prepare(DUE)?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let text = match row.get::<_, Option<String>>(2)? {
                Some(until) => format!("wait {id} fired: {until} passed"),
                None => format!(
                    "wait {id} fired: task {} is {}",
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?
                ),
            };
            fired.push((id, row.get::<_, i64>(1)?, text));
        }
    }
    for (id, task, text) in &fired {
        fire(tx, *id, *task, text, None)?;
    }
    Ok(())
}

/// Readies each queued or ready task's step before a run or action takes it: a task requested
/// before its workflow existed starts at the workflow's start once it does, a step its workflow
/// lost blocks it, and a human step gets its ask. A breaker's ask's task, at a step no workflow
/// has, is left as it is.
pub(crate) fn enter_queued(db: &mut Connection, factory: &Factory) -> rusqlite::Result<()> {
    let workflows = &factory.workflows;
    crate::state::read_first(db, |tx| {
        let tasks = tx
        .prepare(
            "SELECT id, workflow, step, state,
               EXISTS (SELECT 1 FROM asks WHERE task = tasks.id AND answer IS NULL AND withdrawn IS NULL)
             FROM tasks WHERE state IN ('queued', 'ready') AND source IS NOT ?1",
        )?
        .query_map([crate::abbots::caps::HOST], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, bool>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
        for (task, workflow, at, state, asked) in tasks {
            let Some(flow) = workflows.get(&workflow) else {
                let reason = format!("waits for workflow {workflow}, which the factory lacks");
                crate::state::set_reason(tx, task, &reason)?;
                continue;
            };
            let at = if at.is_empty() {
                set(tx, task, &state, Some(&flow.value.start), None)?;
                flow.value.start.clone()
            } else {
                at
            };
            match flow.value.step(&at) {
                None => {
                    let reason = format!("step {at} is not in workflow {workflow}");
                    set(tx, task, "blocked", None, Some(&reason))?;
                }
                Some(step)
                    if step.effect == Effect::Irreversible && crate::state::replaying(tx)? =>
                {
                    enter(tx, task, &workflow, &at, None, "", factory)?;
                }
                Some(step) if step.decides == Decider::Human && !asked => {
                    enter(tx, task, &workflow, &at, None, "", factory)?;
                }
                Some(_) => {}
            }
        }
        Ok(())
    })
}

pub(super) const GB: f64 = (1u64 << 30) as f64;

/// Fires every open disk wait that `free` bytes of free disk satisfy.
pub(crate) fn disk_due(tx: &Transaction, free: u64) -> rusqlite::Result<()> {
    let fired = tx
        .prepare(
            "SELECT waits.id, waits.task FROM waits JOIN tasks ON tasks.id = waits.task
             WHERE waits.fired IS NULL AND waits.withdrawn IS NULL AND waits.kind = 'disk'
             AND tasks.state NOT IN ('done', 'failed', 'dropped') AND waits.bytes <= ?1 ORDER BY waits.id",
        )?
        .query_map([free as i64], |row| {
            Ok((row.get::<_, i64>(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let text = format!("{:.1} GB of disk free", free as f64 / GB);
    for (id, task) in fired {
        fire(tx, id, task, &format!("wait {id} fired: {text}"), None)?;
    }
    Ok(())
}

/// Fires `wait` and wakes its task with `text`.
pub(super) fn fire(
    tx: &Transaction,
    wait: i64,
    task: i64,
    text: &str,
    seq: Option<i64>,
) -> rusqlite::Result<()> {
    if mark_fired(tx, wait, seq)? {
        // The other gates of a stack end with this wake: the next `done` stores fresh ones.
        tx.execute(
            "UPDATE waits SET withdrawn = 1, withdrawn_reason = 'sibling-fired' WHERE task = ?2
             AND daemon AND fired IS NULL AND withdrawn IS NULL
             AND (SELECT daemon FROM waits WHERE id = ?1)",
            params![wait, task],
        )?;
        wake_noting(tx, task, text, seq, open_asks(tx, wait)?.as_deref())?;
    }
    Ok(())
}

/// A line for each ask of the run of `wait` that is still open, if any.
pub(super) fn open_asks(tx: &Transaction, wait: i64) -> rusqlite::Result<Option<String>> {
    let open = tx
        .prepare(
            "SELECT coalesce(name, CAST(id AS TEXT)) FROM asks WHERE answer IS NULL
             AND withdrawn IS NULL AND run = (SELECT run FROM waits WHERE id = ?1 AND NOT daemon)
             ORDER BY id",
        )?
        .query_map([wait], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let lines: Vec<_> = open
        .iter()
        .map(|label| format!("ask {label} is still open: a person's answer comes as a later prompt; call ask again to replace it"))
        .collect();
    Ok((!lines.is_empty()).then(|| lines.join("\n")))
}

/// Marks `wait` fired on the event `seq`, unless it fired or was withdrawn already, and withdraws
/// the other open waits of its run. Its run's open ask stays open. Says whether it fired now.
pub(super) fn mark_fired(tx: &Transaction, wait: i64, seq: Option<i64>) -> rusqlite::Result<bool> {
    let fired = tx.execute(
        &format!(
            "UPDATE waits SET fired = {NOW}, inbox = ?2 WHERE id = ?1 AND fired IS NULL AND withdrawn IS NULL"
        ),
        params![wait, seq],
    )?;
    if fired == 0 {
        return Ok(false);
    }
    tx.execute(
        "UPDATE waits SET withdrawn = 1, withdrawn_reason = 'sibling-fired' WHERE id != ?1
         AND fired IS NULL AND withdrawn IS NULL AND NOT daemon
         AND run = (SELECT run FROM waits WHERE id = ?1 AND NOT daemon)",
        [wait],
    )?;
    Ok(true)
}

/// Withdraws the open waits of the run that stored the ask `ask`, now that a person settled it as
/// `reason` says.
pub(super) fn withdraw_waits(tx: &Transaction, ask: i64, reason: &str) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE waits SET withdrawn = 1, withdrawn_reason = ?2 WHERE fired IS NULL
         AND withdrawn IS NULL AND NOT daemon AND run = (SELECT run FROM asks WHERE id = ?1)",
        params![ask, reason],
    )
    .map(drop)
}

/// Queues `text`, then the event `seq` unless `text` is its line or another prompt carries it, then
/// the kept events no prompt carries, as the task's next prompt, and makes an asleep task ready.
pub(crate) fn wake_on(
    tx: &Transaction,
    task: i64,
    text: &str,
    seq: Option<i64>,
) -> rusqlite::Result<()> {
    wake_noting(tx, task, text, seq, None)
}

/// Wakes `task` as `wake_on` does, with `note` after the event's line.
pub(super) fn wake_noting(
    tx: &Transaction,
    task: i64,
    text: &str,
    seq: Option<i64>,
    note: Option<&str>,
) -> rusqlite::Result<()> {
    let mut carried = Vec::new();
    let mut outside = crate::state::unmarked(text) != text;
    let mut text = crate::state::unmarked(text).to_owned();
    if let Some(seq) = seq {
        let (prompt, queued, kind, subject, data): (
            Option<i64>,
            Option<String>,
            String,
            Option<String>,
            String,
        ) = tx.query_row(
            "SELECT inbox.outbox, iif(outbox.state = 'queued', outbox.text, NULL),
             inbox.type, inbox.subject, inbox.data
             FROM inbox LEFT JOIN outbox ON outbox.id = inbox.outbox WHERE inbox.seq = ?1",
            [seq],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )?;
        let line = crate::state::line(&kind, subject.as_deref(), &data);
        // A prompt that carries other events too stays whole: the wake comes ahead of it.
        let alone = || -> rusqlite::Result<bool> {
            tx.query_row(
                "SELECT NOT EXISTS (SELECT 1 FROM inbox WHERE outbox = ?1 AND seq != ?2)",
                params![prompt, seq],
                |row| row.get(0),
            )
        };
        let own = queued.is_some_and(|queued| crate::state::unmarked(&queued).starts_with(&line))
            && alone()?;
        outside |= crate::state::outside(&kind, &data);
        match (prompt, own) {
            // A running task's event has a queued prompt of its own: take it out so it comes first.
            (Some(prompt), true) => {
                tx.execute("UPDATE inbox SET outbox = NULL WHERE seq = ?1", [seq])?;
                tx.execute("DELETE FROM outbox WHERE id = ?1", [prompt])?;
                carried.push(seq);
            }
            // Another prompt carries the event already: only a wake reason of the daemon adds to it.
            (Some(_), false) if text == line && note.is_none() => return set_ready(tx, task),
            (Some(_), false) if text == line => {
                text.clear();
                outside = false;
            }
            (Some(_), false) => {}
            (None, _) => carried.push(seq),
        }
        if carried.contains(&seq) && text != line {
            text = format!("{text}\n{line}");
        }
    }
    if let Some(note) = note {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(note);
    }
    let unread = crate::state::unread(tx, task, false, seq)?;
    for (seq, _, line) in &unread {
        carried.push(*seq);
        text.push('\n');
        text.push_str(line);
    }
    if crate::triage::any(tx, &carried)? {
        text = format!("{text}\n{}", crate::triage::RULE);
    }
    if let Some(pending) = crate::decision::pending(tx, task)? {
        text = format!("{text}\n{pending}");
    }
    let text = crate::state::marked(&text, outside && !text.is_empty());
    let id = wake(tx, task, &text)?;
    if let Some(seq) = seq.filter(|seq| carried.contains(seq)) {
        tx.execute("UPDATE inbox SET outbox = ?1 WHERE seq = ?2", [id, seq])?;
    }
    crate::state::carry(tx, task, id, &unread)?;
    set_ready(tx, task)
}
