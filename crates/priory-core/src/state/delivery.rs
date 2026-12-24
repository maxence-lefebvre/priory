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
        "Stop" => {
            tx.execute("UPDATE runs SET idle = 1, turn = NULL WHERE id = ?1", [run])?;
            let context = crate::trace::account(&tx, trace, run, signal.transcript.as_deref())?;
            crate::gauge::after(&tx, trace, run, context.0)?;
            // A run marked for a hold or an urgent wake ends here; its resumed session compacts instead.
            if crate::hold::stops(&tx, run, trace.factory)? {
                kill = crate::tools::stop_marked(
                    &tx,
                    &signal.session,
                    trace,
                    crate::tools::Stopped::Held,
                )?;
            } else if let Some(head) = crate::preempt::due(&tx, run, watched)? {
                kill = crate::tools::stop_marked(
                    &tx,
                    &signal.session,
                    trace,
                    crate::tools::Stopped::For(head),
                )?;
            // The run settles its ask or wait once its compact is typed, so it never sleeps past it.
            // A result carried into the next step on this process compacts there. A run whose gate
            // grades waits, idle, for the verdict, which settles it and compacts from its reading.
            } else if crate::gates::grading(&tx, run)?.is_some() {
                crate::gauge::keep(&tx, &signal.session, &context)?;
                kill = crate::tools::held_stop(&tx, &signal.session, trace)?;
            } else if !crate::tools::overflow(&tx, &signal.session, &context, trace)? {
                kill = crate::tools::stop(&tx, &signal.session, trace)?;
                crate::tools::overflow(&tx, &signal.session, &context, trace)?;
            }
            tx.execute("UPDATE runs SET nudgeable = 0 WHERE id = ?1", [run])?;
        }
        "UserPromptSubmit" => {
            tx.execute(
                &format!("UPDATE runs SET idle = 0, turn = {NOW}, nudgeable = 0 WHERE id = ?1"),
                [run],
            )?;
            // A `/compact` fires no UserPromptSubmit, so this turn started after one still typed.
            tx.execute(
                "UPDATE gauge_compactions SET interrupted = 1 WHERE outbox IN (SELECT id FROM outbox
                 WHERE run = ?1 AND compact = 1 AND state IN ('attempted', 'uncertain'))",
                [run],
            )?;
            let attempted = tx
                .query_row(
                    "SELECT id, text, nudge FROM outbox WHERE run = ?1 AND state IN ('attempted', 'uncertain')
                     AND compact = 0",
                    [run],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, bool>(2)?,
                        ))
                    },
                )
                .optional()?;
            if let Some((id, text, nudge)) = attempted
                && signal.prompt.as_deref().is_some_and(|prompt| {
                    pasted(prompt)
                        .split_whitespace()
                        .eq(priory_runtime::runtime::typable(&text).split_whitespace())
                })
            {
                tx.execute(
                    &format!(
                        "UPDATE outbox SET state = 'confirmed', confirmed = {CONFIRMED} WHERE id = ?1"
                    ),
                    [id],
                )?;
                tx.execute(
                    "UPDATE runs SET nudgeable = ?2 WHERE id = ?1",
                    params![run, !nudge],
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
/// gets none while a person's picks on its report may still come (`sections::PICKS`).
pub(crate) fn next_attempt(db: &Connection) -> rusqlite::Result<Option<Attempt>> {
    db
    .query_row(
        &format!("SELECT outbox.id, runs.id, runs.tmux, runs.session, outbox.text, outbox.compact FROM runs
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
           AND typed.ended IS NULL)
         AND NOT EXISTS (SELECT 1 FROM keyboard_grants AS held WHERE held.run = runs.id
           AND held.ended IS NULL AND julianday(held.ends) > julianday('now'))
         ORDER BY EXISTS (SELECT 1 FROM gauge_compactions AS gauge
           WHERE gauge.outbox = outbox.id) AND (runs.session_started IS NULL
           OR EXISTS (SELECT 1 FROM outbox AS typed
             WHERE typed.run = runs.id AND typed.state = 'confirmed')) DESC, outbox.id LIMIT 1"),
        [],
        |row| {
            Ok(Attempt {
                outbox: row.get(0)?,
                run: row.get(1)?,
                tmux: row.get(2)?,
                session: row.get(3)?,
                text: row.get(4)?,
                compact: row.get(5)?,
            })
        },
    )
    .optional()
}

/// Marks `attempt` `attempted` and its run busy, in one transaction, before anything is typed, or
/// returns false when the prompt is no longer queued or its run no longer idle.
pub(crate) fn attempt(db: &mut Connection, attempt: &Attempt) -> rusqlite::Result<bool> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let marked = tx.execute(
        &format!(
            "UPDATE outbox SET state = 'attempted', run = ?2, attempted = {NOW}
             WHERE id = ?1 AND state = 'queued'
             AND EXISTS (SELECT 1 FROM runs WHERE id = ?2 AND ended IS NULL AND idle = 1)"
        ),
        params![attempt.outbox, attempt.run],
    )?;
    if marked == 0 {
        return Ok(false);
    }
    // No UserPromptSubmit may stamp a compaction's turn, so its step timeout starts here.
    tx.execute(
        &format!(
            "UPDATE runs SET idle = 0,
             turn = CASE WHEN (SELECT compact FROM outbox WHERE id = ?2) THEN {NOW} ELSE turn END
             WHERE id = ?1"
        ),
        [attempt.run, attempt.outbox],
    )?;
    tx.commit()?;
    Ok(true)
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
/// `UserPromptSubmit` came, so its text may still sit in the agent's input.
pub(crate) fn unconfirmed(db: &Connection, outbox: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE outbox SET state = 'uncertain' WHERE id = ?1 AND state = 'attempted'",
        [outbox],
    )?;
    Ok(())
}

/// Marks the task's oldest queued prompt `attempted` by `run`, which takes it as its first prompt
/// at launch, and returns its text.
pub(crate) fn claim(db: &mut Connection, run: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        &format!(
            "UPDATE outbox SET state = 'attempted', run = ?1, attempted = {NOW} WHERE id =
             (SELECT min(outbox.id) FROM outbox JOIN runs ON runs.task = outbox.task
              WHERE runs.id = ?1 AND outbox.state = 'queued' AND outbox.compact = 0)
             RETURNING text"
        ),
        [run],
        |row| row.get(0),
    )
    .optional()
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
