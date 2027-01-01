use super::*;

pub(crate) struct LiveRun {
    pub id: i64,
    pub task: i64,
    pub step: String,
    pub agent: String,
    pub workflow: String,
    pub tmux: String,
    pub session: String,
    pub worktree: Option<String>,
    /// Its `SessionStart` arrived.
    pub ready: bool,
    /// The seconds since it started, while no `SessionStart` arrived.
    pub waited: Option<i64>,
    /// The name of the harness it started in, whatever its agent's is now.
    pub harness: Option<String>,
    /// 1 when it started under `direnv exec`, 2 once direnv failed and it started without, else 0.
    pub direnv: i64,
    /// It resumed a session rather than starting one.
    pub resumes: bool,
    /// How long its current turn has run, in seconds.
    pub turn: Option<i64>,
    /// Claude's message for the permission prompt it shows, if any.
    pub prompted: Option<String>,
}

/// How many seconds a harness gets to reach `SessionStart`.
pub(crate) const READY_WITHIN: i64 = 60;

/// `READY_WITHIN` for a harness with recorded trust, which is slow, not stuck on the trust dialog.
const TRUSTED_READY_WITHIN: i64 = 180;

/// How many seconds direnv gets to load an `.envrc`, which may build a cold nix shell first.
const DIRENV_READY_WITHIN: i64 = 600;

/// The window that a run started `waited` seconds ago, without `SessionStart`, ran past, if any.
/// Under direnv its harness's window counts from `handed`, the seconds since direnv handed over.
pub(crate) fn late(waited: i64, direnv: bool, handed: Option<i64>, trusted: bool) -> Option<i64> {
    let harness = if trusted {
        TRUSTED_READY_WITHIN
    } else {
        READY_WITHIN
    };
    let (past, within) = match (direnv, handed) {
        (false, _) => (waited >= harness, harness),
        (true, None) => (waited >= DIRENV_READY_WITHIN, DIRENV_READY_WITHIN),
        // The run can write the marker's time, so the whole start has a limit of its own.
        (true, Some(handed)) => (
            handed >= harness || waited >= DIRENV_READY_WITHIN + harness,
            harness,
        ),
    };
    past.then_some(within)
}

/// How the reason of a task whose run started without its `.envrc` begins.
pub(super) const WITHOUT_ENVRC: &str = "started without its .envrc: ";

/// Says on `task` that its run started without its `.envrc`, and why.
pub(crate) fn without_envrc(db: &Connection, task: i64, why: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE tasks SET reason = ?2 WHERE id = ?1",
        params![task, format!("{WITHOUT_ENVRC}{why}")],
    )?;
    Ok(())
}

/// Marks run `run` as started under direnv (1), or as started without its `.envrc` after direnv
/// failed (2).
pub(crate) fn direnv(db: &Connection, run: i64, state: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE runs SET direnv = ?2 WHERE id = ?1",
        params![run, state],
    )?;
    Ok(())
}

pub(crate) fn live(db: &Connection) -> rusqlite::Result<Vec<LiveRun>> {
    let mut statement = db.prepare(
        "SELECT runs.id, runs.task, runs.step, tasks.workflow, runs.tmux, runs.session, tasks.worktree,
         CASE WHEN NOT runs.ready THEN unixepoch('now') - unixepoch(runs.started) END,
         unixepoch('now') - unixepoch(runs.turn), runs.prompted, coalesce(runs.agent, ''), runs.ready,
         coalesce(runs.direnv, 0), runs.harness, coalesce(runs.resumes, 0)
         FROM runs JOIN tasks ON tasks.id = runs.task WHERE runs.ended IS NULL ORDER BY runs.id",
    )?;
    statement
        .query_map([], |row| {
            Ok(LiveRun {
                id: row.get(0)?,
                task: row.get(1)?,
                step: row.get(2)?,
                workflow: row.get(3)?,
                tmux: row.get(4)?,
                session: row.get(5)?,
                worktree: row.get(6)?,
                waited: row.get(7)?,
                turn: row.get(8)?,
                prompted: row.get(9)?,
                agent: row.get(10)?,
                ready: row.get(11)?,
                direnv: row.get(12)?,
                harness: row.get(13)?,
                resumes: row.get(14)?,
            })
        })?
        .collect()
}

/// A signal from a run's harness, as `priory hook` sends it on the socket.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Signal {
    pub event: String,
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The session transcript Claude names in every hook.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<String>,
    /// The harness's own session id, when it chose one apart from `session`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// Why `SessionStart` fired, such as `startup` or `compact`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The API error that ended the turn of a `StopFailure`, such as `server_error`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// After a turn that ended well: forgets its API errors, then ends a run marked for a hold or an
/// urgent wake, leaves a graded run idle, or moves the task by the run's result, ask or wait.
/// Returns a tmux session to kill.
fn turn_ended(
    tx: &Transaction,
    trace: &Trace,
    run: i64,
    session: &str,
    context: &crate::trace::Context,
    watched: &dyn Fn(&str) -> bool,
) -> rusqlite::Result<Option<String>> {
    crate::api_errors::cleared(tx, run)?;
    // A run marked for a hold or an urgent wake ends here; its resumed session compacts instead.
    // A timed hold whose time passed during the turn stops nothing.
    let task: i64 = tx.query_row("SELECT task FROM runs WHERE id = ?1", [run], |row| {
        row.get(0)
    })?;
    if crate::hold::is_marked(tx, task)? {
        crate::hold::lapse_passed(tx, task)?;
    }
    if crate::hold::stops(tx, run, trace.factory)? {
        return crate::tools::stop_marked(tx, session, trace, crate::tools::Stopped::Held);
    }
    if let Some(head) = crate::preempt::due(tx, run, watched)? {
        return crate::tools::stop_marked(tx, session, trace, crate::tools::Stopped::For(head));
    }
    // The run settles its ask or wait once its compact is typed, so it never sleeps past it.
    // A result carried into the next step on this process compacts there. A run whose gate
    // grades waits, idle, for the verdict, which settles it and compacts from its reading.
    if crate::gates::grading(tx, run)?.is_some() {
        crate::gauge::keep(tx, session, context)?;
        return crate::tools::held_stop(tx, session, trace);
    }
    if crate::tools::overflow(tx, session, context, trace)? {
        return Ok(None);
    }
    let kill = crate::tools::stop(tx, session, trace)?;
    crate::tools::overflow(tx, session, context, trace)?;
    Ok(kill)
}

/// Applies a hook signal: the run is idle after `SessionStart` or `Stop`, and busy after
/// `UserPromptSubmit`, which also confirms its attempted prompt when the submitted text matches.
/// After `Stop`, the task moves on by the run's result or ask. The hook's call id `call` is taken
/// in the same transaction, so a daemon killed before it commits leaves the spooled signal to the
/// next daemon. Returns a tmux session to kill.
pub(crate) fn signal(
    db: &mut Connection,
    signal: &Signal,
    call: Option<&str>,
    trace: &Trace,
    watched: &dyn Fn(&str) -> bool,
) -> rusqlite::Result<Option<String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(call) = call {
        crate::calls::take(&tx, call)?;
    }
    let Some(run) = tx
        .query_row(
            "SELECT id FROM runs WHERE session = ?1 AND ended IS NULL",
            [&signal.session],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
    else {
        let kill = crate::idle::signal(&tx, signal)?;
        tx.commit()?;
        return Ok(kill);
    };
    tx.execute(
        &format!("UPDATE runs SET signaled = {NOW} WHERE id = ?1"),
        [run],
    )?;
    let mut kill = None;
    match signal.event.as_str() {
        // Claude also fires it for its own compaction mid-turn; Codex 0.170 only with the next turn.
        "SessionStart" | "PostCompact"
            if signal.event == "PostCompact" || signal.source.as_deref() == Some("compact") =>
        {
            crate::tools::compacted(&tx, trace, run, false)?;
        }
        "SessionStart" => {
            tx.execute(
                "UPDATE runs SET idle = 1, ready = 1, turn = NULL, nudgeable = 0, thread = coalesce(?2, thread),
                   session_started = coalesce(session_started, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
                 WHERE id = ?1",
                params![run, signal.thread],
            )?;
            let context = crate::trace::begin(&tx, trace, run, signal.transcript.as_deref())?;
            // A resumed session may already be past `compactAt`, as when every task ends in one result.
            crate::tools::overflow(&tx, &signal.session, &context, trace)?;
        }
        "Stop" | "StopFailure" => {
            tx.execute("UPDATE runs SET idle = 1, turn = NULL WHERE id = ?1", [run])?;
            // A say the turn read is no longer queued, so the turn's end never waits for it.
            crate::heard::settle(&tx, run)?;
            let context = crate::trace::account(&tx, trace, run, signal.transcript.as_deref())?;
            crate::gauge::after(&tx, trace, run, context.0)?;
            let failed = match signal.event.as_str() {
                "StopFailure" => {
                    let error = signal.error.as_deref().unwrap_or("unknown");
                    crate::api_errors::ended(&tx, trace, &signal.session, error)?
                }
                _ => None,
            };
            kill = match failed {
                Some(kill) => kill,
                None => turn_ended(&tx, trace, run, &signal.session, &context, watched)?,
            };
            tx.execute("UPDATE runs SET nudgeable = 0 WHERE id = ?1", [run])?;
        }
        "UserPromptSubmit" => {
            tx.execute(
                &format!("UPDATE runs SET idle = 0, turn = {NOW}, nudgeable = 0 WHERE id = ?1"),
                [run],
            )?;
            // The agent may have taken any prompt still open, under other words, so none gets a copy.
            tx.execute(
                "UPDATE outbox_typed SET submitted = 1 WHERE outbox IN (SELECT id FROM outbox
                 WHERE run = ?1 AND state IN ('attempted', 'uncertain'))",
                [run],
            )?;
            // A turn started, so no dialog holds this run's prompts any more.
            tx.execute("DELETE FROM run_dialogs WHERE run = ?1", [run])?;
            // A `/compact` fires no UserPromptSubmit, so this turn started after one still typed.
            tx.execute(
                "UPDATE gauge_compactions SET interrupted = 1 WHERE outbox IN (SELECT id FROM outbox
                 WHERE run = ?1 AND compact = 1 AND state IN ('attempted', 'uncertain'))",
                [run],
            )?;
            // The prompt just typed goes first, since an older one with its words can still wait.
            // An original whose copy the agent took is settled.
            let attempted = tx
                .prepare(
                    "SELECT id, text, nudge FROM outbox WHERE run = ?1 AND state IN ('attempted', 'uncertain')
                     AND compact = 0 AND id NOT IN (SELECT outbox FROM outbox_resent
                       JOIN outbox AS copy ON copy.id = outbox_resent.copy WHERE copy.state = 'confirmed')
                     ORDER BY state = 'attempted' DESC, id DESC",
                )?
                .query_map([run], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, bool>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let submitted = signal.prompt.as_deref().map(pasted);
            if let Some((id, _, nudge)) = attempted.into_iter().find(|(_, text, _)| {
                submitted.is_some_and(|prompt| {
                    prompt
                        .split_whitespace()
                        .eq(priory_runtime::runtime::typable(text).split_whitespace())
                })
            }) {
                tx.execute(
                    &format!(
                        "UPDATE outbox SET state = 'confirmed', confirmed = {CONFIRMED} WHERE id = ?1"
                    ),
                    [id],
                )?;
                // The original arrived after all, so its copy is not typed, unless other prompts
                // joined the copy: they still wait for the agent.
                tx.execute(
                    "UPDATE outbox SET state = 'withdrawn' WHERE state = 'queued'
                     AND id = (SELECT copy FROM outbox_resent WHERE outbox = ?1 AND merged = 0)",
                    [id],
                )?;
                // A prompt typed at an earlier step starts no nudgeable turn: the step's own prompt follows.
                tx.execute(
                    "UPDATE runs SET nudgeable = ?2 AND NOT EXISTS (SELECT 1 FROM outbox_typed
                       WHERE outbox = ?3 AND step <> runs.step) WHERE id = ?1",
                    params![run, !nudge, id],
                )?;
            }
        }
        "PermissionPrompt" => {
            tx.execute(
                "UPDATE runs SET prompted = coalesce(?2, 'a permission prompt') WHERE id = ?1",
                params![run, signal.message],
            )?;
        }
        _ => {}
    }
    tx.commit()?;
    Ok(kill)
}

/// The prompt inside the `pasted_content` tag that Claude Code 2.1.328 wraps a paste in, before its
/// hook sees it; `prompt` itself when it has no such tag.
fn pasted(prompt: &str) -> &str {
    prompt
        .trim()
        .strip_prefix("<pasted_content")
        .and_then(|rest| rest.split_once('>'))
        .and_then(|(attributes, body)| body.strip_suffix(&format!("</pasted_content{attributes}>")))
        .unwrap_or(prompt)
}

/// A queued prompt to type into its run's tmux session, once `attempt` marks it `attempted`.
pub(crate) struct Attempt {
    pub outbox: i64,
    pub run: i64,
    pub tmux: String,
    pub session: String,
    pub text: String,
    pub compact: bool,
    /// Whether its run is Claude Code's, whose dialogs Priory can read.
    pub claude: bool,
    /// Its run's turn before the attempt, which `unattempted` puts back.
    pub turn: Option<String>,
}

/// How long after its `SessionStart` a run first gets a prompt. Claude fires the hook before its
/// input reads keys, and takes keys that wait for it, an Enter among them, as one paste.
const SETTLE: &str = "1 seconds";

/// The oldest queued prompt of an idle live run, which nothing marked yet. A gauge `/compact` goes
/// ahead once the run's process took a prompt: in this run, or in the run it carries on from, which
/// has no `SessionStart` of its own. So a new process's first prompt is never one. A task with an
/// attempted or uncertain prompt gets none while the process it went to may still hold its text: its run is live, as a run carried into the
/// next step takes over the prompts of the run it continues. A run whose keyboard a person holds
/// gets none until the grant ends, a run gets none within `SETTLE` of its `SessionStart`, and a task
/// gets none while a person's picks on its report may still come (`sections::PICKS`). A prompt
/// resent as a copy blocks nothing, and the copy goes ahead of the prompts queued after its
/// original. The runs in `waiting`, as one whose pane shows a dialog, are passed over.
pub(crate) fn next_attempt(db: &Connection, waiting: &[i64]) -> rusqlite::Result<Option<Attempt>> {
    db.query_row(
        &format!(
            "{} AND runs.id NOT IN (SELECT value FROM json_each(?1))
             ORDER BY EXISTS (SELECT 1 FROM gauge_compactions AS gauge
               WHERE gauge.outbox = outbox.id) AND (runs.session_started IS NULL
               OR EXISTS (SELECT 1 FROM outbox AS typed
                 WHERE typed.run = runs.id AND typed.state = 'confirmed')) DESC,
               outbox.id IN (SELECT copy FROM outbox_resent) DESC, outbox.id LIMIT 1",
            candidates()
        ),
        [serde_json::to_string(waiting).expect("ids serialize")],
        candidate,
    )
    .optional()
}

/// The queued prompts that idle live runs may take, as `next_attempt` and `attempt` read them.
pub(super) fn candidates() -> String {
    format!(
        "SELECT outbox.id, runs.id, runs.tmux, runs.session, outbox.text, outbox.compact,
       runs.harness IS 'claude-code', runs.turn FROM runs
     JOIN outbox ON outbox.task = runs.task AND outbox.state = 'queued'
     WHERE runs.ended IS NULL AND runs.idle = 1 AND runs.harness IS NOT 'claude-cloud'
     AND (runs.session_started IS NULL
       OR julianday(runs.session_started) <= julianday('now', '-{SETTLE}'))
     AND NOT EXISTS (SELECT 1 FROM gates WHERE gates.run = runs.id AND gates.state = 'grading')
     AND NOT EXISTS (SELECT 1 FROM pick_windows WHERE pick_windows.task = runs.task
       AND julianday(pick_windows.until) > julianday('now'))
     AND NOT EXISTS (
       SELECT 1 FROM outbox AS open JOIN runs AS typed ON typed.id = open.run
       WHERE open.task = runs.task AND open.state IN ('attempted', 'uncertain')
       AND open.id NOT IN {RESENT} AND typed.ended IS NULL)
     AND NOT EXISTS (SELECT 1 FROM keyboard_grants AS held WHERE held.run = runs.id
       AND held.ended IS NULL AND julianday(held.ends) > julianday('now'))"
    )
}

fn candidate(row: &rusqlite::Row) -> rusqlite::Result<Attempt> {
    Ok(Attempt {
        outbox: row.get(0)?,
        run: row.get(1)?,
        tmux: row.get(2)?,
        session: row.get(3)?,
        text: row.get(4)?,
        compact: row.get(5)?,
        claude: row.get(6)?,
        turn: row.get(7)?,
    })
}

/// Marks `attempt` `attempted` and its run busy, in one transaction, before anything is typed, and
/// returns it as it reads now. Returns none when `next_attempt` would no longer pick it for its run,
/// as when a person took the keyboard since.
pub(crate) fn attempt(db: &mut Connection, attempt: &Attempt) -> rusqlite::Result<Option<Attempt>> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let Some(now) = tx
        .query_row(
            &format!("{} AND outbox.id = ?1 AND runs.id = ?2", candidates()),
            [attempt.outbox, attempt.run],
            candidate,
        )
        .optional()?
    else {
        return Ok(None);
    };
    tx.execute(
        &format!(
            "UPDATE outbox SET state = 'attempted', run = ?2, attempted = {NOW} WHERE id = ?1"
        ),
        params![now.outbox, now.run],
    )?;
    typed(&tx, now.outbox, now.run)?;
    // No UserPromptSubmit may stamp a compaction's turn, so its step timeout starts here.
    tx.execute(
        &format!(
            "UPDATE runs SET idle = 0,
             turn = CASE WHEN (SELECT compact FROM outbox WHERE id = ?2) THEN {NOW} ELSE turn END
             WHERE id = ?1"
        ),
        [now.run, now.outbox],
    )?;
    tx.commit()?;
    Ok(Some(now))
}

/// Notes that the prompt `outbox` is typed into `run`, at the step `run` is at.
fn typed(db: &Connection, outbox: i64, run: i64) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO outbox_typed (outbox, step) SELECT ?1, step FROM runs WHERE id = ?2
         ON CONFLICT (outbox) DO UPDATE SET step = excluded.step, submitted = 0",
        [outbox, run],
    )?;
    crate::heard::typed(db, outbox)
}

/// Where a pasted prompt stands while the daemon waits for its `UserPromptSubmit`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Delivery {
    /// No longer `attempted`: confirmed, withdrawn or already `uncertain`.
    Settled,
    /// Its run ended before a submit confirmed it.
    Ended,
    /// Its run is in a turn the prompt did not start, such as one Claude starts for a finished
    /// background task. An Enter there would not submit the paste.
    Busy,
    /// Its run is between turns, so an Enter submits the paste.
    Idle,
}

/// Where the attempted prompt `outbox` stands. A `/compact` stamps its turn when attempted and
/// fires no `UserPromptSubmit`, so it reads `Busy` until it settles.
pub(crate) fn delivery(db: &Connection, outbox: i64) -> rusqlite::Result<Delivery> {
    Ok(db
        .query_row(
            "SELECT outbox.state = 'attempted', runs.ended IS NOT NULL, runs.turn IS NOT NULL
             FROM outbox JOIN runs ON runs.id = outbox.run WHERE outbox.id = ?1",
            [outbox],
            |row| match (row.get(0)?, row.get(1)?, row.get(2)?) {
                (false, _, _) => Ok(Delivery::Settled),
                (true, true, _) => Ok(Delivery::Ended),
                (true, false, true) => Ok(Delivery::Busy),
                (true, false, false) => Ok(Delivery::Idle),
            },
        )
        .optional()?
        .unwrap_or(Delivery::Settled))
}

/// Whether a person holds the keyboard of the run the prompt `outbox` was pasted into.
pub(crate) fn keyboard_held(db: &Connection, outbox: i64) -> rusqlite::Result<bool> {
    db.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM outbox JOIN runs ON runs.id = outbox.run
               WHERE outbox.id = ?1 AND {})",
            crate::preempt::KEYBOARD_HELD
        ),
        [outbox],
        |row| row.get(0),
    )
}

/// Marks the attempted prompt `outbox` `uncertain`: Enter was pressed twice and no
/// `UserPromptSubmit` came, so its text may still sit in the agent's input. Returns whether it was
/// still `attempted`.
pub(crate) fn unconfirmed(db: &Connection, outbox: i64) -> rusqlite::Result<bool> {
    let changed = db.execute(
        "UPDATE outbox SET state = 'uncertain' WHERE id = ?1 AND state = 'attempted'",
        [outbox],
    )?;
    Ok(changed > 0)
}

/// The prompts whose copy was queued again: none still sits in its run's input.
pub(crate) const RESENT: &str = "(SELECT outbox FROM outbox_resent)";

/// What a copy of a prompt whose paste was lost opens with.
pub(crate) const RESENT_PREFACE: &str = "Priory typed the prompt below once already, but no submit came and your input then read empty, so it may never have reached you. If you already acted on it, skip it.\n\n";

/// Marks the attempted prompt `outbox` `uncertain` and queues a copy of it that says so, since its
/// run's input row read empty between turns with no `UserPromptSubmit`: a dialog may have taken
/// the paste. The run takes prompts again. A prompt gets no copy when any `UserPromptSubmit` came on
/// its run since it was typed, as one under other words, since the agent may have taken it. Nor
/// does a `/compact` or a copy, so a task loses at most one more paste. Returns the copy.
pub(crate) fn resend(db: &Connection, outbox: i64) -> rusqlite::Result<Option<i64>> {
    let tx = db.unchecked_transaction()?;
    let copy = tx
        .query_row(
            "INSERT INTO outbox (task, text, nudge, wakes, pair)
             SELECT task, ?2 || text, nudge, wakes, pair FROM outbox
             WHERE id = ?1 AND state = 'attempted' AND compact = 0
               AND id NOT IN (SELECT copy FROM outbox_resent)
               AND EXISTS (SELECT 1 FROM outbox_typed AS typed
                 WHERE typed.outbox = outbox.id AND typed.submitted = 0)
             RETURNING id",
            params![outbox, RESENT_PREFACE],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    if let Some(copy) = copy {
        tx.execute(
            "INSERT INTO outbox_resent (outbox, copy) VALUES (?1, ?2)",
            [outbox, copy],
        )?;
        tx.execute(
            "INSERT INTO says (outbox, said) SELECT ?2, said FROM says WHERE outbox = ?1",
            [outbox, copy],
        )?;
        tx.execute(
            "INSERT INTO say_speakers (outbox, task) SELECT ?2, task FROM say_speakers
             WHERE outbox = ?1",
            [outbox, copy],
        )?;
        tx.execute(
            "UPDATE runs SET idle = 1 WHERE id = (SELECT run FROM outbox WHERE id = ?1)
             AND ended IS NULL AND turn IS NULL",
            [outbox],
        )?;
    }
    tx.execute(
        "UPDATE outbox SET state = 'uncertain' WHERE id = ?1 AND state = 'attempted'",
        [outbox],
    )?;
    tx.commit()?;
    Ok(copy)
}

/// Marks the task's oldest queued prompt `attempted` by `run`, which takes it as its first prompt
/// at launch, and returns its text.
pub(crate) fn claim(db: &mut Connection, run: i64) -> rusqlite::Result<Option<String>> {
    let tx = db.unchecked_transaction()?;
    let claimed: Option<(i64, String)> = tx
        .query_row(
            &format!(
                "UPDATE outbox SET state = 'attempted', run = ?1, attempted = {NOW} WHERE id =
                 (SELECT min(outbox.id) FROM outbox JOIN runs ON runs.task = outbox.task
                  WHERE runs.id = ?1 AND outbox.state = 'queued' AND outbox.compact = 0)
                 RETURNING id, text"
            ),
            [run],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((outbox, _)) = &claimed {
        typed(&tx, *outbox, run)?;
    }
    tx.commit()?;
    Ok(claimed.map(|(_, text)| text))
}

/// The tmux sessions and harness sessions of ended runs and idle compactions that no live run,
/// kept run or idle compaction carries on in that tmux session. A shared harness session lives on
/// in another task's tmux session.
pub(crate) fn ended_sessions(
    db: &Connection,
) -> rusqlite::Result<std::collections::BTreeSet<(String, String)>> {
    let mut statement = db.prepare(
        "SELECT tmux, session FROM runs WHERE ended IS NOT NULL
         UNION SELECT tmux, session FROM idle_compactions WHERE ended IS NOT NULL
         EXCEPT SELECT tmux, session FROM idle_compactions WHERE ended IS NULL
         EXCEPT SELECT tmux, session FROM runs WHERE ended IS NULL
         EXCEPT SELECT runs.tmux, runs.session FROM kept_runs JOIN runs ON runs.id = kept_runs.run",
    )?;
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// After a restart, a prompt attempted but never confirmed may or may not have been typed.
pub(crate) fn uncertain(db: &Connection) -> rusqlite::Result<usize> {
    db.execute(
        "UPDATE outbox SET state = 'uncertain' WHERE state = 'attempted'",
        [],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Task 1 with the idle live run 1 in session `s`, its say 1 pasted and its say 2 queued.
    fn pasted() -> Connection {
        let mut db = memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, branch)
             VALUES ('cli:a', 'build', 'implement', 'running', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'priory/1');
             INSERT INTO runs (task, step, agent, tmux, session, idle, ready)
               VALUES (1, 'implement', 'i', 't', 's', 1, 1);
             INSERT INTO outbox (task, text) VALUES (1, 'A person says: push.'), (1, 'A person says: rebase.');
             INSERT INTO says (outbox, said) VALUES (1, 'push.');",
        )
        .unwrap();
        assert_eq!(next(&mut db), Some(1));
        db
    }

    /// Marks the next prompt attempted, as the daemon does before it pastes it.
    fn next(db: &mut Connection) -> Option<i64> {
        let next = next_attempt(db, &[]).unwrap()?;
        Some(
            attempt(db, &next)
                .unwrap()
                .expect("still its run's next prompt")
                .outbox,
        )
    }

    fn state(db: &Connection, outbox: i64) -> String {
        db.query_row("SELECT state FROM outbox WHERE id = ?1", [outbox], |row| {
            row.get(0)
        })
        .unwrap()
    }

    fn hook(db: &mut Connection, event: &str, prompt: Option<&str>) {
        let factory = Factory::default();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let signal = Signal {
            event: event.into(),
            session: "s".into(),
            prompt: prompt.map(Into::into),
            message: None,
            transcript: None,
            thread: None,
            source: None,
            error: None,
        };
        super::signal(db, &signal, None, &trace, &|_| false).unwrap();
    }

    /// Ends the run's turn as its `Stop` does, without the nudge a turn in text only gets.
    fn end_turn(db: &Connection) {
        db.execute("UPDATE runs SET idle = 1, turn = NULL", [])
            .unwrap();
    }

    #[test]
    fn a_lost_prompt_is_typed_again_with_a_note_before_the_prompts_behind_it() {
        let mut db = pasted();
        assert_eq!(next(&mut db), None, "an unconfirmed prompt blocks its task");

        assert_eq!(resend(&db, 1).unwrap(), Some(3));

        assert_eq!(state(&db, 1), "uncertain");
        let (text, said): (String, String) = db
            .query_row(
                "SELECT text, said FROM outbox JOIN says ON says.outbox = outbox.id WHERE id = 3",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(text, format!("{RESENT_PREFACE}A person says: push."));
        assert_eq!(said, "push.");
        assert_eq!(next(&mut db), Some(3));
    }

    #[test]
    fn a_copy_lost_again_gets_no_copy_and_blocks_its_task() {
        let mut db = pasted();
        resend(&db, 1).unwrap();
        assert_eq!(next(&mut db), Some(3));

        assert_eq!(resend(&db, 3).unwrap(), None);

        assert_eq!(state(&db, 3), "uncertain");
        assert_eq!(next(&mut db), None);
    }

    #[test]
    fn a_prompt_the_agent_took_under_other_words_gets_no_copy() {
        let mut db = pasted();
        hook(
            &mut db,
            "UserPromptSubmit",
            Some("A person says: push. And be quick."),
        );
        hook(&mut db, "Stop", None);

        assert_eq!(resend(&db, 1).unwrap(), None);

        assert_eq!(state(&db, 1), "uncertain");
        assert_eq!(next(&mut db), None, "it stays for a person to judge");
    }

    #[test]
    fn the_submit_of_the_prompt_before_it_leaves_a_lost_prompt_its_copy() {
        let mut db = pasted();
        hook(&mut db, "UserPromptSubmit", Some("A person says: push."));
        end_turn(&db);
        assert_eq!(next(&mut db), Some(2), "in the same second as that submit");

        assert_eq!(resend(&db, 2).unwrap(), Some(3));
    }

    #[test]
    fn a_waiting_run_is_passed_over_and_its_prompt_stays_queued() {
        let db = pasted();
        resend(&db, 1).unwrap();

        assert!(next_attempt(&db, &[1]).unwrap().is_none());

        assert_eq!(
            next_attempt(&db, &[]).unwrap().map(|next| next.outbox),
            Some(3)
        );
    }

    #[test]
    fn a_late_submit_of_a_lost_prompt_confirms_it_and_withdraws_its_copy() {
        let mut db = pasted();
        resend(&db, 1).unwrap();

        hook(&mut db, "UserPromptSubmit", Some("A person says: push."));

        assert_eq!(state(&db, 1), "confirmed");
        assert_eq!(state(&db, 3), "withdrawn");
    }

    #[test]
    fn a_later_prompt_with_a_lost_ones_words_confirms_itself() {
        let mut db = pasted();
        resend(&db, 1).unwrap();
        assert_eq!(next(&mut db), Some(3));
        hook(
            &mut db,
            "UserPromptSubmit",
            Some(&format!("{RESENT_PREFACE}A person says: push.")),
        );
        end_turn(&db);
        assert_eq!(next(&mut db), Some(2));
        hook(&mut db, "UserPromptSubmit", Some("A person says: rebase."));
        end_turn(&db);
        db.execute(
            "INSERT INTO outbox (task, text) VALUES (1, 'A person says: push.')",
            [],
        )
        .unwrap();
        assert_eq!(next(&mut db), Some(4));

        hook(&mut db, "UserPromptSubmit", Some("A person says: push."));

        assert_eq!(state(&db, 4), "confirmed");
        assert_eq!(state(&db, 1), "uncertain");
    }

    #[test]
    fn a_prompt_lost_in_a_turn_leaves_its_run_busy() {
        let mut db = pasted();
        db.execute(
            "UPDATE runs SET turn = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')",
            [],
        )
        .unwrap();

        resend(&db, 1).unwrap();

        assert_eq!(next(&mut db), None, "the turn's Stop frees the run");
    }

    #[test]
    fn a_resent_prompt_blocks_no_hold_preemption_nudge_or_requeue() {
        let mut db = pasted();
        resend(&db, 1).unwrap();
        let factory = Factory::default();
        db.execute_batch(
            "INSERT INTO holds (task, reason, kind, resume) VALUES (1, 'room', 'person', 'ready');
             UPDATE runs SET preempted_for = 2;",
        )
        .unwrap();

        assert!(
            crate::hold::stops(&db, 1, &factory).unwrap(),
            "a hold stops it"
        );
        assert_eq!(
            crate::preempt::idle(&db).unwrap(),
            ["s"],
            "a preemption stops it"
        );
        let handed = crate::handler::prompt(&db, &factory, 1, 0, &[]).unwrap();
        assert!(!handed.contains("may still sit in its input"), "{handed}");
        db.execute_batch("UPDATE runs SET ready = 0").unwrap();
        let tx = db.transaction().unwrap();
        requeue_unready(&tx, 1).unwrap();
        tx.commit().unwrap();
        assert_eq!(state(&db, 1), "uncertain", "its copy carries it");
    }

    fn rows(db: &Connection) -> Vec<(i64, String, String)> {
        db.prepare("SELECT id, state, text FROM outbox ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn a_prompt_taken_under_other_words_gets_no_copy_once_a_next_step_carries_it() {
        let mut db = pasted();
        hook(
            &mut db,
            "UserPromptSubmit",
            Some("A person says: push. And be quick."),
        );
        // As `steps.rs` carries a run into its next step on the same process.
        db.execute_batch(
            "UPDATE runs SET ended = '2026-01-01T00:00:00Z', ended_as = 'moved', idle = 1, turn = NULL;
             INSERT INTO runs (task, step, agent, tmux, session, idle, ready)
               VALUES (1, 'review', 'i', 't', 's', 1, 1);
             UPDATE outbox SET run = 2 WHERE run = 1 AND state IN ('attempted', 'uncertain');",
        )
        .unwrap();

        assert_eq!(resend(&db, 1).unwrap(), None);
        let step: String = db
            .query_row(
                "SELECT step FROM outbox_typed WHERE outbox = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(step, "implement", "the step it was typed at");
    }

    #[test]
    fn a_prompt_lost_after_its_copy_was_taken_gets_its_own_copy() {
        let mut db = pasted();
        assert_eq!(resend(&db, 1).unwrap(), Some(3));
        assert_eq!(next(&mut db), Some(3), "the copy goes first");
        hook(
            &mut db,
            "UserPromptSubmit",
            Some(&format!("{RESENT_PREFACE}A person says: push.")),
        );
        end_turn(&db);
        assert_eq!(
            next(&mut db),
            Some(2),
            "typed after the copy, with a lower id"
        );

        assert_eq!(resend(&db, 2).unwrap(), Some(4));
        assert_eq!(next(&mut db), Some(4));
    }

    #[test]
    fn a_late_submit_of_a_lost_prompt_leaves_a_copy_other_prompts_joined() {
        let mut db = pasted();
        resend(&db, 1).unwrap();
        let tx = db.transaction().unwrap();
        crate::tools::queue_first(&tx, 1, "The person answered: merge it.").unwrap();
        tx.commit().unwrap();

        hook(&mut db, "UserPromptSubmit", Some("A person says: push."));

        assert_eq!(state(&db, 1), "confirmed");
        let queued: Vec<_> = rows(&db)
            .into_iter()
            .filter(|row| row.1 == "queued")
            .collect();
        assert_eq!(queued.len(), 1, "{queued:?}");
        assert!(
            queued[0].2.starts_with("The person answered: merge it.\n"),
            "{queued:?}"
        );
        assert!(queued[0].2.contains("A person says: rebase."), "{queued:?}");
    }

    #[test]
    fn two_copies_merged_into_one_row_keep_both_originals_settled() {
        let mut db = pasted();
        db.execute_batch(
            "UPDATE outbox SET state = 'confirmed' WHERE id = 1; UPDATE runs SET idle = 1",
        )
        .unwrap();
        assert_eq!(next(&mut db), Some(2));
        db.execute_batch(
            "INSERT INTO outbox (task, text, state, run, attempted)
               VALUES (1, 'A person says: tag.', 'attempted', 1, '2026-01-01T00:00:00Z');
             INSERT INTO outbox_typed (outbox, step) VALUES (3, 'implement');",
        )
        .unwrap();
        assert_eq!(resend(&db, 2).unwrap(), Some(4));
        assert_eq!(resend(&db, 3).unwrap(), Some(5));
        let tx = db.transaction().unwrap();
        crate::tools::queue_first(&tx, 1, "The person answered: merge it.").unwrap();
        tx.commit().unwrap();

        let linked: i64 = db
            .query_row(
                "SELECT count(DISTINCT outbox) FROM outbox_resent
                 JOIN outbox ON outbox.id = outbox_resent.copy WHERE outbox.state = 'queued'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(linked, 2, "{:?}", rows(&db));
        assert_eq!(next(&mut db), Some(6), "neither original blocks the task");
    }

    #[test]
    fn a_prompt_a_person_took_the_keyboard_from_is_not_typed_and_a_changed_one_is_typed_as_it_reads()
     {
        let mut db = pasted();
        db.execute_batch(
            "UPDATE outbox SET state = 'confirmed' WHERE id = 1; UPDATE runs SET idle = 1",
        )
        .unwrap();
        let found = next_attempt(&db, &[]).unwrap().unwrap();
        db.execute_batch(
            "UPDATE outbox SET text = 'A person says: rebase onto main.' WHERE id = 2;
             INSERT INTO keyboard_grants (run, hash, label, started, ends)
               VALUES (1, 'h', 'l', '2026-01-01T00:00:00Z', '2099-01-01T00:00:00Z');",
        )
        .unwrap();

        assert!(attempt(&mut db, &found).unwrap().is_none());
        assert_eq!(state(&db, 2), "queued");

        db.execute_batch("UPDATE keyboard_grants SET ended = '2026-01-01T00:00:01Z'")
            .unwrap();
        let typed = attempt(&mut db, &found)
            .unwrap()
            .expect("its run's next prompt again");
        assert_eq!(typed.text, "A person says: rebase onto main.");
    }

    #[test]
    fn a_wait_on_a_silent_tmux_counts_from_the_silence_or_from_a_later_queued_prompt() {
        let db = pasted();
        db.execute_batch(
            "UPDATE outbox SET state = 'confirmed' WHERE id = 1;
             UPDATE outbox SET created = '2026-12-26T10:00:30Z' WHERE id = 2;",
        )
        .unwrap();
        let since = |silent: Option<&str>| -> String {
            db.execute_batch("DELETE FROM run_dialogs").unwrap();
            held_back(&db, 1, Hold::Unread, silent.map(|at| at.parse().unwrap())).unwrap();
            db.query_row("SELECT since FROM run_dialogs", [], |row| row.get(0))
                .unwrap()
        };

        assert_eq!(since(Some("2026-12-26T10:00:00Z")), "2026-12-26T10:00:30Z");
        assert_eq!(
            since(Some("2026-12-26T10:01:00.5Z")),
            "2026-12-26T10:01:00Z"
        );
        assert!(*since(None) > *"2026-12-26T10:01:00Z", "from now");
    }

    fn dialog(question: &str, shown: &str) -> priory_runtime::runtime::Dialog {
        priory_runtime::runtime::Dialog {
            question: question.to_owned(),
            shown: shown.to_owned(),
            resume: None,
        }
    }

    fn alarms(db: &Connection) -> Vec<(i64, String)> {
        db.prepare("SELECT item, state FROM push_queue WHERE kind = 'alarm'")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    /// A run whose second prompt waits, with a push subscription.
    fn waiting() -> Connection {
        let db = pasted();
        db.execute_batch(
            "INSERT INTO push_subscriptions (endpoint, p256dh, auth) VALUES ('e', '', '');
             UPDATE outbox SET state = 'confirmed' WHERE id = 1; UPDATE runs SET idle = 1;",
        )
        .unwrap();
        db
    }

    #[test]
    fn a_wait_on_a_dialog_pushes_after_it_held_a_prompt_back_and_a_turn_clears_it() {
        let mut db = waiting();
        let lsp = dialog("Install this LSP plugin?", "❯ 1. Not now");
        assert!(held_back(&db, 1, Hold::Dialog(&lsp), None).unwrap(), "new");
        assert!(!held_back(&db, 1, Hold::Dialog(&lsp), None).unwrap());
        assert!(
            held_back(&db, 1, Hold::Unread, None).unwrap(),
            "now for another reason"
        );
        assert_eq!(alarms(&db), [], "not yet {HELD_BACK} old");

        db.execute_batch(&format!(
            "UPDATE run_dialogs SET since = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{HELD_BACK}')"
        ))
        .unwrap();
        held_back(&db, 1, Hold::Dialog(&lsp), None).unwrap();
        held_back(&db, 1, Hold::Dialog(&lsp), None).unwrap();
        assert_eq!(
            alarms(&db),
            [(2, "prompt".to_owned())],
            "once, for the prompt held back"
        );

        db.execute_batch(&format!(
            "UPDATE run_dialogs SET since = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{HELD_BACK}', '-{PUSHED_AGAIN}')"
        ))
        .unwrap();
        held_back(&db, 1, Hold::Dialog(&lsp), None).unwrap();
        db.execute_batch("UPDATE run_dialogs SET since = '2026-01-01T00:00:00Z'")
            .unwrap();
        held_back(&db, 1, Hold::Dialog(&lsp), None).unwrap();
        assert_eq!(
            alarms(&db),
            [(2, "prompt".to_owned()), (2, "prompt".to_owned())],
            "once more {PUSHED_AGAIN} later, and no more"
        );

        hook(&mut db, "UserPromptSubmit", Some("A person says: hello."));
        let left: i64 = db
            .query_row("SELECT count(*) FROM run_dialogs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0, "a turn started");
        let screens: i64 = db
            .query_row("SELECT count(*) FROM run_dialog_screens", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(screens, 0, "its screen went with it");
    }

    #[test]
    fn a_dialog_runs_out_only_once_its_screen_stood_unchanged_for_the_timeout() {
        let db = waiting();
        let hour = Duration::from_secs(3600);
        let lsp = dialog("Install this LSP plugin?", "❯ 1. Not now\n  2. Install");
        held_back(&db, 1, Hold::Dialog(&lsp), None).unwrap();
        assert_eq!(dialog_ran_out(&db, 1, hour).unwrap(), None, "just shown");

        let aged = "UPDATE run_dialog_screens SET moved = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-61 minutes')";
        db.execute_batch(aged).unwrap();
        held_back(&db, 1, Hold::Dialog(&lsp), None).unwrap();
        assert_eq!(
            dialog_ran_out(&db, 1, hour).unwrap(),
            Some((1, "Install this LSP plugin?".to_owned()))
        );

        let moved = dialog("Install this LSP plugin?", "  1. Not now\n❯ 2. Install");
        held_back(&db, 1, Hold::Dialog(&moved), None).unwrap();
        assert_eq!(
            dialog_ran_out(&db, 1, hour).unwrap(),
            None,
            "a person moved its selection"
        );

        db.execute_batch(aged).unwrap();
        dialog_watched(&db, 1).unwrap();
        assert_eq!(
            dialog_ran_out(&db, 1, hour).unwrap(),
            None,
            "a person watched it"
        );

        db.execute_batch(aged).unwrap();
        held_back(&db, 1, Hold::Unread, None).unwrap();
        assert_eq!(
            dialog_ran_out(&db, 1, hour).unwrap(),
            None,
            "a pane tmux cannot read never runs out"
        );
    }
}
