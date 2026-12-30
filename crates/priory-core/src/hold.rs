use crate::tools::Pick;
use priory_factory::factory::{After, Factory, Hold};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};

pub(crate) mod remote;

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// Holds the queued or ready `task` with `hold`, and returns its new reason. A running task is
/// marked instead, by the hold's rows, and held once its turn, or its step's command, ends. Any
/// other is refused.
pub(crate) fn hold(
    tx: &Transaction,
    task: i64,
    hold: &Hold,
    factory: &Factory,
) -> rusqlite::Result<Result<String, String>> {
    let Some(state) = tx
        .query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
            row.get::<_, String>(0)
        })
        .optional()?
    else {
        return Ok(Err(format!("there is no task {task}")));
    };
    if !["queued", "ready", "running"].contains(&state.as_str()) {
        return Ok(Err(format!(
            "task {task} is {state}: only a queued, ready or running task can be held"
        )));
    }
    let conditions = match conditions(tx, task, hold, factory)? {
        Ok(conditions) => conditions,
        Err(error) => return Ok(Err(error)),
    };
    if state == "running" && hold.parked {
        return Ok(Err(format!("task {task} is running: it cannot be parked")));
    }
    if conditions.is_empty() {
        return Ok(Ok(format!(
            "task {task} is not held: the task it stacks on merged, so it starts from the default branch"
        )));
    }
    close(tx, task, "replaced by another hold")?;
    for condition in &conditions {
        tx.execute(
            "INSERT INTO holds (task, reason, kind, until, target, resource, if_closed, resume)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                task,
                hold.reason,
                // The table's kinds are fixed: a deploy hold is a time hold with its own row.
                match condition.deploy {
                    Some(_) => "time",
                    None => condition.kind.as_str(),
                },
                condition.until,
                condition.target,
                condition.resource,
                condition.if_closed,
                if state == "queued" { "queued" } else { "ready" }
            ],
        )?;
        if let Some(spec) = &condition.deploy {
            crate::deployed::insert(tx, tx.last_insert_rowid(), spec)?;
        }
        if let ("waiting", Some(other)) = (condition.kind.as_str(), condition.target) {
            tx.execute(
                "UPDATE tasks SET base_task = ?2 WHERE id = ?1",
                params![task, other],
            )?;
            crate::relate::insert(tx, task, "builds-on", other, "priory")?;
        }
    }
    if state == "running" {
        show_mark(tx, task)?;
        let reason: String =
            tx.query_row("SELECT reason FROM tasks WHERE id = ?1", [task], |row| {
                row.get(0)
            })?;
        return Ok(Ok(format!("task {task} {reason}")));
    }
    park(tx, task).map(Ok)
}

/// What a marked task's reason starts with while a run of it is live.
const AFTER_TURN: &str = "holds after this turn: ";

/// What a marked task's reason starts with while it has no live run, so no turn to end.
const ONCE_READY: &str = "holds once it is ready: ";

/// Whether the task in scope is marked: it has an open hold and is not held yet.
const MARKED: &str = "tasks.state != 'held' AND EXISTS (SELECT 1 FROM holds AS marks
  WHERE marks.task = tasks.id AND marks.released IS NULL)";

/// Whether `task` is marked and has not ended.
pub(crate) fn is_marked(tx: &Transaction, task: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        &format!(
            "SELECT count(*) > 0 FROM tasks
             WHERE id = ?1 AND state NOT IN ('done', 'failed', 'dropped') AND {MARKED}"
        ),
        [task],
        |row| row.get(0),
    )
}

/// Gives the running or asleep `task` its mark's reason, if it is marked.
pub(crate) fn show_mark(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    let prefix = tx
        .query_row(
            &format!(
                "SELECT iif(state = 'running' AND EXISTS (SELECT 1 FROM runs
                   WHERE runs.task = tasks.id AND runs.ended IS NULL), ?2, ?3)
                 FROM tasks WHERE id = ?1 AND state IN ('running', 'asleep') AND {MARKED}"
            ),
            params![task, AFTER_TURN, ONCE_READY],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let Some(prefix) = prefix else {
        return Ok(());
    };
    let (_, why) = open(tx, task)?;
    tx.execute(
        "UPDATE tasks SET reason = ?2 WHERE id = ?1",
        params![task, format!("{prefix}{why}")],
    )
    .map(drop)
}

/// The ids of the open hold of `task`, and why it is held and until what.
fn open(tx: &Transaction, task: i64) -> rusqlite::Result<(Vec<i64>, String)> {
    let mut ids = vec![];
    let mut texts = vec![];
    let mut reason = String::new();
    let mut statement = tx.prepare(&format!(
        "SELECT id, reason, {} AS kind, until, target, resource, if_closed FROM holds
         WHERE task = ?1 AND released IS NULL ORDER BY id",
        crate::deployed::KIND
    ))?;
    let mut rows = statement.query([task])?;
    while let Some(row) = rows.next()? {
        if ids.is_empty() {
            reason = row.get("reason")?;
        }
        ids.push(row.get("id")?);
        let condition = Condition::read(row)?;
        let mut text = match condition.kind.as_str() {
            "deploy" => crate::deployed::text(tx, row.get("id")?)?,
            _ => condition.text(),
        };
        if condition.kind == "blockers" {
            let resource = condition.resource.as_deref().unwrap_or_default();
            text.push_str(&release_note(tx, resource)?);
        }
        texts.push(text);
    }
    Ok((ids, format!("{reason}, {}", texts.join(" and "))))
}

/// Gives the held `task` the reason its open hold now says, as a deploy hold's phase moves.
pub(crate) fn renew(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    let (ids, why) = open(tx, task)?;
    if ids.is_empty() {
        return Ok(());
    }
    tx.execute(
        "UPDATE tasks SET reason = ?2 WHERE id = ?1 AND state = 'held' AND reason IS NOT ?2",
        params![task, format!("held: {why}")],
    )?;
    show_mark(tx, task)
}

/// Holds the queued or ready `task` with its open hold, and returns its new reason.
pub(crate) fn park(tx: &Transaction, task: i64) -> rusqlite::Result<String> {
    let (ids, why) = open(tx, task)?;
    let reason = format!("held: {why}");
    tx.execute(
        &format!(
            "UPDATE holds SET created = {NOW}, resume = (SELECT state FROM tasks WHERE id = ?1)
             WHERE task = ?1 AND released IS NULL"
        ),
        [task],
    )?;
    tx.execute(
        "UPDATE tasks SET state = 'held', reason = ?2 WHERE id = ?1",
        params![task, reason],
    )?;
    judge_open(tx, task)?;
    let released: Option<String> = tx.query_row(
        "SELECT released_as FROM holds WHERE id = ?1",
        [ids[0]],
        |row| row.get(0),
    )?;
    Ok(match released {
        Some(how) => format!("task {task} {reason}; released at once: {how}"),
        None => format!("task {task} {reason}"),
    })
}

/// Judges every condition of the open hold of the held `task`, which may have been met while the
/// task was marked.
pub(crate) fn judge_open(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    due_conditions(tx)?;
    for id in open(tx, task)?.0 {
        judge(tx, id)?;
    }
    Ok(())
}

/// Closes the open hold of `task`, as `how`.
fn close(tx: &Transaction, task: i64, how: &str) -> rusqlite::Result<()> {
    tx.execute(
        &format!(
            "UPDATE holds SET released = {NOW}, released_as = ?2 WHERE task = ?1 AND released IS NULL"
        ),
        params![task, how],
    )
    .map(drop)
}

/// Whether the live run in scope had a prompt confirmed. A run carried from another step has no
/// `SessionStart` of its own, and its process already took one.
const PROMPTED: &str = "(runs.session_started IS NULL AND runs.ready = 1 OR EXISTS (
  SELECT 1 FROM outbox AS took WHERE took.run = runs.id AND took.state = 'confirmed'))";

/// Why the task of `run` is held, as its next run's prompt: inside a turn, after one, or before any.
pub(crate) fn prompt(tx: &Transaction, run: &crate::tools::Run) -> rusqlite::Result<String> {
    let (_, why) = open(tx, run.task)?;
    let (inside, prompted): (bool, bool) = tx.query_row(
        // A typed `/compact` stamps the run's turn too.
        &format!(
            "SELECT turn IS NOT NULL AND NOT EXISTS (SELECT 1 FROM outbox WHERE outbox.run = runs.id
               AND compact = 1 AND outbox.state IN ('attempted', 'uncertain')), {PROMPTED}
             FROM runs WHERE id = ?1"
        ),
        [run.id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(if inside {
        format!(
            "A person interrupted your last turn to hold this task: {why}. The hold is released. Your last call may not have finished.\nYour session and worktree are as you left them. Check the worktree, then continue."
        )
    } else if prompted {
        format!(
            "A person held this task at the end of your turn: {why}. The hold is released.\nYour session and worktree are as you left them. Continue."
        )
    } else {
        format!("A person held this task before your turn started: {why}. The hold is released.")
    })
}

/// Gives back the launch prompt of `run` when no turn of it started, and marks the run not ready
/// when its session never took a prompt: Claude keeps no such session, so the next run starts a new
/// one. A prompt typed into a run that is idle again had its turn. A resumed run that read its
/// transcript keeps its launch prompt, since its session may have taken it.
pub(crate) fn forget_unprompted(tx: &Transaction, run: i64) -> rusqlite::Result<()> {
    const LAUNCHED: &str = "outbox.run = runs.id AND outbox.state IN ('attempted', 'uncertain')
      AND julianday(outbox.attempted) <= julianday(runs.session_started)";
    tx.execute(
        &format!(
            "UPDATE runs SET ready = 0 WHERE id = ?1 AND resumes IS NOT 1 AND turn IS NULL
             AND NOT EXISTS (SELECT 1 FROM outbox JOIN runs AS own ON own.id = outbox.run
               WHERE own.session = runs.session AND outbox.state = 'confirmed')
             AND (EXISTS (SELECT 1 FROM outbox WHERE {LAUNCHED})
               OR read = 0 AND NOT (idle = 1 AND EXISTS (SELECT 1 FROM outbox
                 WHERE outbox.run = runs.id AND outbox.state IN ('attempted', 'uncertain')
                 AND outbox.id NOT IN {})))",
            crate::state::RESENT
        ),
        [run],
    )?;
    tx.execute(
        &format!(
            "UPDATE outbox SET state = 'queued', run = NULL, attempted = NULL
             WHERE id IN (SELECT outbox.id FROM outbox JOIN runs ON {LAUNCHED}
               WHERE runs.id = ?1 AND runs.turn IS NULL
                 AND NOT (runs.resumes IS 1 AND runs.read > 0))"
        ),
        [run],
    )
    .map(drop)
}

/// Closes the met hold `id` of a task that another hold still holds, gives the task that hold's
/// reason and judges it.
pub(crate) fn leave(tx: &Transaction, id: i64) -> rusqlite::Result<()> {
    let task: Option<i64> = tx
        .query_row(
            "SELECT tasks.id FROM holds JOIN tasks ON tasks.id = holds.task
             WHERE holds.id = ?1 AND holds.released IS NULL AND tasks.state = 'held'",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(task) = task else {
        return Ok(());
    };
    tx.execute(
        &format!("UPDATE holds SET released = {NOW}, released_as = met_as WHERE id = ?1"),
        [id],
    )?;
    let (_, why) = open(tx, task)?;
    tx.execute(
        "UPDATE tasks SET reason = ?2 WHERE id = ?1",
        params![task, format!("held: {why}")],
    )?;
    judge_open(tx, task)
}

/// Why no hold may stop the live run `run` now, as `preempt::guarded` says. A debate turn settles
/// itself and its task is ready between turns, so a hold waits for that.
pub(crate) fn guarded(
    tx: &Connection,
    run: i64,
    factory: &Factory,
) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        &format!(
            "SELECT runs.task, tasks.workflow, runs.step, coalesce(runs.agent, ''), {},
               runs.debate IS NOT NULL, runs.harness IS 'claude-cloud'
             FROM runs JOIN tasks ON tasks.id = runs.task WHERE runs.id = ?1",
            crate::preempt::KEYBOARD_HELD
        ),
        [run],
        |row| {
            let (workflow, step, agent): (String, String, String) =
                (row.get(1)?, row.get(2)?, row.get(3)?);
            let task: i64 = row.get(0)?;
            if row.get(5)? {
                return Ok(Some(format!("task {task} is in a debate turn")));
            }
            if row.get(6)? {
                return Ok(Some(format!(
                    "task {task} runs in a cloud session, which Priory cannot stop"
                )));
            }
            Ok(crate::preempt::guarded(
                factory,
                task,
                &workflow,
                &step,
                &agent,
                row.get(4)?,
            ))
        },
    )
}

/// Whether the live run `run` stops for its task's hold at this turn end. A guarded run, one whose
/// gate grades, one with an unconfirmed prompt and one with no prompt yet keep the mark for a later
/// turn end.
pub(crate) fn stops(tx: &Connection, run: i64, factory: &Factory) -> rusqlite::Result<bool> {
    Ok(may_stop(tx, run)? && guarded(tx, run, factory)?.is_none())
}

/// Whether the idle live run `run` stops for its task's hold now.
pub(crate) enum Idle {
    Stops,
    /// It keeps its mark for a later turn end or pass.
    Waits,
    /// Its irreversible step protects it, as its task's reason says.
    Protected(String),
}

/// Whether the idle live run `run` stops for its task's hold now, as `stops` says at a turn end.
/// An idle run at an irreversible step keeps its mark until its result moves the task on: a
/// subagent, a background shell or a tool's task can still run once the turn ended, with no
/// sign of it in the agent's processes, and its push would lose its pull request. Its task's
/// reason says so, and why: a memory grant its task holds names a command that still runs.
pub(crate) fn stops_idle(tx: &Connection, run: i64, factory: &Factory) -> rusqlite::Result<Idle> {
    if !may_stop(tx, run)? {
        return Ok(Idle::Waits);
    }
    let (quiet, granted, task, workflow, step): (bool, bool, i64, String, String) = tx.query_row(
        "SELECT runs.idle = 1
           AND NOT EXISTS (SELECT 1 FROM outbox WHERE outbox.task = runs.task
             AND outbox.state = 'queued')
           AND NOT EXISTS (SELECT 1 FROM recipes WHERE recipes.task = runs.task
             AND recipes.started IS NOT NULL AND recipes.ended IS NULL),
           EXISTS (SELECT 1 FROM grants WHERE grants.task = runs.task AND grants.state = 'held'),
           runs.task, tasks.workflow, runs.step
         FROM runs JOIN tasks ON tasks.id = runs.task WHERE runs.id = ?1",
        [run],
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
    let irreversible = factory
        .workflows
        .get(&workflow)
        .and_then(|flow| flow.value.step(&step))
        .is_some_and(|at| at.effect == priory_factory::factory::Effect::Irreversible);
    if quiet && irreversible {
        let why = match granted {
            true => "its agent's command still holds a memory grant",
            false => "Priory cannot tell whether its agent's work still runs",
        };
        return Ok(Idle::Protected(format!(
            "task {task} is at irreversible step {step} and {why}, so the hold waits for its result"
        )));
    }
    Ok(match guarded(tx, run, factory)? {
        None => Idle::Stops,
        Some(_) => Idle::Waits,
    })
}

/// Shows on the marked `task` why its idle run still runs: `why` its irreversible step protects it.
pub(crate) fn show_protected(tx: &Transaction, task: i64, why: &str) -> rusqlite::Result<()> {
    let (_, held) = open(tx, task)?;
    tx.execute(
        "UPDATE tasks SET reason = ?2 WHERE id = ?1 AND reason IS NOT ?2",
        params![task, format!("{AFTER_TURN}{held}; {why}")],
    )
    .map(drop)
}

/// Meets each open time condition of the marked `task` whose time passed, as `due` does for a held
/// task, and gives the task its mark's new reason. Returns whether its hold is still open, so a
/// hold whose time passed during the turn stops nothing.
pub(crate) fn lapse_passed(tx: &Transaction, task: i64) -> rusqlite::Result<bool> {
    let passed: Vec<(i64, String)> = tx
        .prepare_cached(
            "SELECT id, until || ' passed' FROM holds
             WHERE task = ?1 AND released IS NULL AND met IS NULL AND kind = 'time'
               AND until <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
               AND NOT EXISTS (SELECT 1 FROM deploy_holds WHERE deploy_holds.hold = holds.id)",
        )?
        .query_map([task], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, how) in &passed {
        meet(tx, *id, how)?;
    }
    let open: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM holds WHERE task = ?1 AND released IS NULL)",
        [task],
        |row| row.get(0),
    )?;
    if passed.is_empty() {
        return Ok(open);
    }
    if open {
        show_mark(tx, task)?;
    } else {
        tx.execute(
            "UPDATE tasks SET reason = NULL WHERE id = ?1 AND state != 'held'
               AND (reason LIKE ?2 || '%' OR reason LIKE ?3 || '%')",
            params![task, AFTER_TURN, ONCE_READY],
        )?;
    }
    Ok(open)
}

/// Whether the live run `run` is marked, prompted, and has no gate grading and no prompt in flight.
fn may_stop(tx: &Connection, run: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        &format!(
            "SELECT count(*) > 0 FROM runs JOIN tasks ON tasks.id = runs.task
             WHERE runs.id = ?1 AND runs.ended IS NULL AND {MARKED} AND {PROMPTED}
             AND NOT EXISTS (SELECT 1 FROM gates WHERE gates.run = runs.id AND gates.state = 'grading')
             AND NOT EXISTS (SELECT 1 FROM outbox WHERE outbox.run = runs.id
               AND outbox.state IN ('attempted', 'uncertain') AND outbox.id NOT IN {})",
            crate::state::RESENT
        ),
        [run],
        |row| row.get(0),
    )
}

/// The sessions of the marked live runs that sit idle between turns.
pub(crate) fn idle(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare(&format!(
        "SELECT runs.session FROM runs JOIN tasks ON tasks.id = runs.task
         WHERE runs.ended IS NULL AND runs.idle = 1 AND runs.ready = 1 AND {MARKED} AND {PROMPTED}
         ORDER BY runs.id"
    ))?
    .query_map([], |row| row.get(0))?
    .collect()
}

/// Holds each marked task back in the queue, and closes the hold of each marked task that ended.
fn marked(tx: &Transaction) -> rusqlite::Result<()> {
    let found: Vec<(i64, bool)> = tx
        .prepare(&format!(
            "SELECT id, state IN ('queued', 'ready') FROM tasks
             WHERE state IN ('queued', 'ready', 'done', 'failed', 'dropped') AND {MARKED} ORDER BY id"
        ))?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (task, waits) in found {
        if waits {
            park(tx, task)?;
        } else {
            close_asks(tx, task)?;
            close(tx, task, "its task ended")?;
        }
    }
    Ok(())
}

/// Holds a task its request files held. A condition that fails leaves the hold to a person, so the
/// task still waits.
pub(crate) fn filed(
    tx: &Transaction,
    task: i64,
    held: &Hold,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let Err(error) = hold(tx, task, held, factory)? else {
        return Ok(());
    };
    let by_person = Hold {
        reason: held.reason.clone(),
        ..Hold::default()
    };
    hold(tx, task, &by_person, factory)?.expect("a new task is queued, so a person can hold it");
    tx.execute(
        "UPDATE tasks SET reason = reason || ', since its condition failed: ' || ?2 WHERE id = ?1",
        params![task, error],
    )
    .map(drop)
}

/// The open hold of `task` as the log carries it to another runner: its reason and unmet
/// conditions, each task it waits on named by its key. A batch entry's edge on another task stays
/// with its runner, and a hold with no condition left to carry waits for a person. A deploy
/// condition goes as a person's with its facts under `deploy`, so a build that knows no `deploy`
/// still holds the task for a person.
pub(crate) fn spec(tx: &Transaction, task: i64) -> rusqlite::Result<Option<serde_json::Value>> {
    let mut statement = tx.prepare(&format!(
        "SELECT holds.reason, {}, holds.until, holds.resource, holds.if_closed,
           holds.met IS NOT NULL, target.key, holds.id
         FROM holds LEFT JOIN tasks AS target ON target.id = holds.target
         WHERE holds.task = ?1 AND holds.released IS NULL ORDER BY holds.id",
        crate::deployed::KIND
    ))?;
    let rows = statement
        .query_map([task], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, bool>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, i64>(7)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let Some(reason) = rows.first().map(|row| row.0.clone()) else {
        return Ok(None);
    };
    let mut conditions: Vec<serde_json::Value> = vec![];
    for (_, kind, until, resource, if_closed, met, target, id) in rows {
        if met {
            continue;
        }
        conditions.push(match kind.as_str() {
            "person" => serde_json::json!({ "kind": kind }),
            "deploy" => match crate::deployed::Facts::of(tx, id)? {
                Some(facts) => serde_json::json!({ "kind": "person", "deploy": facts.json() }),
                None => serde_json::json!({ "kind": "person" }),
            },
            "time" => serde_json::json!({ "kind": kind, "until": until }),
            "task" => match target.or(resource) {
                Some(key) => serde_json::json!({ "kind": kind, "key": key }),
                None => continue,
            },
            "merge" => {
                serde_json::json!({ "kind": kind, "resource": resource, "if_closed": if_closed })
            }
            "blockers" | "issue" | "parked" => {
                serde_json::json!({ "kind": kind, "resource": resource })
            }
            _ => continue,
        });
    }
    if conditions.is_empty() {
        conditions.push(serde_json::json!({ "kind": "person" }));
    }
    Ok(Some(
        serde_json::json!({ "reason": reason, "conditions": conditions }),
    ))
}

/// Holds the new `task` as `spec`, another runner's hold read from the log, says. A condition it
/// does not know or that lacks its field leaves the hold to a person, so the task still waits.
pub(crate) fn carried(
    tx: &Transaction,
    task: i64,
    spec: &serde_json::Value,
) -> rusqlite::Result<()> {
    let state: String = tx.query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
        row.get(0)
    })?;
    if !["queued", "ready"].contains(&state.as_str()) {
        return Ok(());
    }
    let (reason, conditions) = remote::conditions(spec);
    close(tx, task, "replaced by the hold it was given with")?;
    for condition in &conditions {
        // A deploy hold is a time hold with its own row, whose `until` its first judgment writes.
        let (kind, until) = match condition.facts {
            Some(_) => ("time", None),
            None => (condition.kind.as_str(), condition.until.as_deref()),
        };
        tx.execute(
            "INSERT INTO holds (task, reason, kind, until, resource, if_closed, resume)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                task,
                reason,
                kind,
                until,
                condition.resource,
                condition.if_closed,
                state
            ],
        )?;
        if let Some(facts) = &condition.facts {
            facts.carry(tx, tx.last_insert_rowid())?;
        }
    }
    park(tx, task).map(drop)
}

/// What releases a hold, as the holds table stores it, and how a person reads it.
#[derive(Default)]
struct Condition {
    kind: String,
    until: Option<String>,
    target: Option<i64>,
    resource: Option<String>,
    if_closed: Option<String>,
    /// A `deployed` condition's spec, which `deploy_holds` records beside its row.
    deploy: Option<crate::deployed::Spec>,
    /// Another runner's deploy condition, as its held message gives it.
    facts: Option<crate::deployed::Facts>,
}

impl Condition {
    fn read(row: &Row) -> rusqlite::Result<Condition> {
        Ok(Condition {
            kind: row.get("kind")?,
            until: row.get("until")?,
            target: row.get("target")?,
            resource: row.get("resource")?,
            if_closed: row.get("if_closed")?,
            deploy: None,
            facts: None,
        })
    }

    /// What an unmerged close does, as a person reads it.
    fn closed_does(&self) -> &'static str {
        match self.if_closed.as_deref() {
            Some("release") => "releases it",
            Some("drop") => "drops it",
            _ => "asks",
        }
    }

    fn text(&self) -> String {
        let resource = self.resource.as_deref().unwrap_or_default();
        let target = self.target.unwrap_or_default();
        match self.kind.as_str() {
            "time" => format!("until {}", self.until.as_deref().unwrap_or_default()),
            "blockers" => format!("until {resource} has no open blocker"),
            "parked" => format!("until a comment or review trigger fires on {resource}"),
            "issue" => format!(
                "until {} is Done or Canceled",
                resource.trim_start_matches("linear:")
            ),
            "task" if self.target.is_none() => format!("until {resource} ends"),
            "task" => format!("until task {target} ends"),
            "merged" if self.if_closed.is_some() => format!(
                "until the pull requests of task {target} merge, and {} if one closes unmerged",
                self.closed_does()
            ),
            "merged" => format!("until task {target} merges"),
            "waiting" => format!("until task {target} waits on its pull request"),
            "deploy" => match &self.facts {
                Some(facts) => facts.text(),
                None => format!("until its commit is live in {resource}"),
            },
            "merge" => format!(
                "until {resource} merges, and {} if it closes unmerged",
                self.closed_does()
            ),
            _ => "until a person releases it".to_owned(),
        }
    }
}

/// The conditions `hold` names, checked; a person's when it names none.
fn conditions(
    tx: &Transaction,
    task: i64,
    hold: &Hold,
    factory: &Factory,
) -> rusqlite::Result<Result<Vec<Condition>, String>> {
    if hold.if_closed.is_some() && hold.merge.is_empty() && hold.after_merge.is_empty() {
        return Ok(Err(
            "if_closed goes with merge or after_merge only".to_owned()
        ));
    }
    if hold.parked {
        return parked_condition(tx, task, hold);
    }
    let mut conditions = vec![];
    if let Some(until) = &hold.until {
        match crate::tools::instant(tx, until)? {
            Ok(at) => conditions.push(Condition {
                kind: "time".to_owned(),
                until: Some(at),
                ..Condition::default()
            }),
            Err(error) => return Ok(Err(error)),
        }
    }
    for after in &hold.after {
        match after_condition(tx, task, after)? {
            Ok(condition) => conditions.push(condition),
            Err(error) => return Ok(Err(error)),
        }
    }
    for other in &hold.after_merge {
        match after_merge_condition(tx, task, *other, hold.if_closed.as_deref())? {
            Ok(condition) => conditions.push(condition),
            Err(error) => return Ok(Err(error)),
        }
    }
    for merge in &hold.merge {
        match merge_condition(tx, task, merge, hold.if_closed.as_deref(), factory)? {
            Ok(condition) => conditions.push(condition),
            Err(error) => return Ok(Err(error)),
        }
    }
    // A stack on a task that already merged waits for nothing: the task starts from the default branch.
    let mut stacked_on_merged = false;
    if let Some(stack_on) = &hold.stack_on {
        match stack_condition(tx, task, stack_on)? {
            Ok(Some(condition)) => conditions.push(condition),
            Ok(None) => stacked_on_merged = true,
            Err(error) => return Ok(Err(error)),
        }
    }
    if let Some(deployed) = &hold.deployed {
        let (trigger, repo): (String, Option<String>) = tx.query_row(
            "SELECT trigger, repo FROM tasks WHERE id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let repo = crate::daemon::repo_of(factory, &trigger, repo.as_deref());
        match crate::deployed::spec(tx, deployed, repo)? {
            Ok(spec) => conditions.push(Condition {
                kind: "deploy".to_owned(),
                resource: Some(spec.resource()),
                deploy: Some(spec),
                ..Condition::default()
            }),
            Err(error) => return Ok(Err(error)),
        }
    }
    if hold.blockers {
        let issue = tx.query_row(
            "SELECT json_extract(inbox.data, '$.issue') FROM tasks JOIN inbox ON inbox.id = tasks.source
             WHERE tasks.id = ?1 AND inbox.type LIKE 'linear.%'",
            [task],
            |row| row.get::<_, Option<String>>(0),
        );
        let Some(issue) = issue.optional()?.flatten() else {
            return Ok(Err(format!(
                "task {task} comes from no Linear issue, so Priory cannot see its blockers"
            )));
        };
        let resource = format!("linear:{issue}");
        conditions.push(Condition {
            kind: "blockers".to_owned(),
            resource: Some(resource),
            ..Condition::default()
        });
    }
    if conditions.is_empty() && !stacked_on_merged {
        conditions.push(Condition {
            kind: "person".to_owned(),
            ..Condition::default()
        });
    }
    Ok(Ok(conditions))
}

/// The one condition of a parked hold: the pull request that keys `task`, which a trigger's
/// request releases and whose merge or close ends the task.
fn parked_condition(
    tx: &Transaction,
    task: i64,
    hold: &Hold,
) -> rusqlite::Result<Result<Vec<Condition>, String>> {
    let others = Hold {
        reason: hold.reason.clone(),
        parked: true,
        ..Hold::default()
    };
    if *hold != others {
        return Ok(Err("parked takes no other condition".to_owned()));
    }
    let key: String = tx.query_row("SELECT key FROM tasks WHERE id = ?1", [task], |row| {
        row.get(0)
    })?;
    let pull_request = key
        .strip_prefix("github:")
        .and_then(|rest| rest.split_once('#'))
        .is_some_and(|(repo, number)| repo.contains('/') && number.parse::<u64>().is_ok());
    if !pull_request {
        return Ok(Err(format!(
            "parked needs a task keyed by a pull request, not {key}"
        )));
    }
    Ok(Ok(vec![Condition {
        kind: "parked".to_owned(),
        resource: Some(key),
        ..Condition::default()
    }]))
}

/// Releases `task` when it is parked, as the trigger request `trigger` for its pull request
/// arrived, and returns whether it was. A request whose `pre` script asked, as `ask`'s script and
/// question, holds it on that ask instead.
pub(crate) fn unpark(
    tx: &Transaction,
    task: i64,
    trigger: &str,
    ask: Option<(&str, &str)>,
) -> rusqlite::Result<bool> {
    let parked: Option<i64> = tx
        .query_row(
            "SELECT holds.id FROM holds JOIN tasks ON tasks.id = holds.task
             WHERE holds.task = ?1 AND holds.kind = 'parked' AND holds.released IS NULL
             AND holds.met IS NULL AND tasks.state = 'held'",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    let Some(id) = parked else {
        return Ok(false);
    };
    // Filed before the park is met, so the task never leaves `held` unanswered.
    if let Some((script, question)) = ask {
        asked(tx, task, script, question)?;
    }
    meet(tx, id, &format!("trigger {trigger} fired"))?;
    Ok(true)
}

/// The condition `after` names: another task that ends, or a Linear issue that closes.
fn after_condition(
    tx: &Transaction,
    task: i64,
    after: &After,
) -> rusqlite::Result<Result<Condition, String>> {
    let after = match after {
        After::Issue(text) | After::Key(text) => match text.parse() {
            Ok(after) => after,
            Err(error) => return Ok(Err(error)),
        },
        After::Task(other) => After::Task(*other),
    };
    if let After::Issue(issue) = after {
        return Ok(Ok(Condition {
            kind: "issue".to_owned(),
            resource: Some(format!("linear:{issue}")),
            ..Condition::default()
        }));
    }
    let other = match (task_named(tx, &after)?, &after) {
        (Ok(other), _) if other != task => other,
        (Ok(other), _) | (Err(_), &After::Task(other)) => {
            return Ok(Err(format!("after must name another task, not {other}")));
        }
        (Err(error), _) => return Ok(Err(format!("after must name another task: {error}"))),
    };
    Ok(Ok(Condition {
        kind: "task".to_owned(),
        target: Some(other),
        ..Condition::default()
    }))
}

/// The task an `after` or `stack_on` names: its id, or the newest task of its key on this runner,
/// an active one first.
fn task_named(tx: &Transaction, named: &After) -> rusqlite::Result<Result<i64, String>> {
    let found = match named {
        After::Task(id) => tx
            .query_row("SELECT id FROM tasks WHERE id = ?1", [id], |row| row.get(0))
            .optional()?,
        After::Key(key) | After::Issue(key) => tx
            .query_row(
                "SELECT id FROM tasks WHERE key = ?1
                 ORDER BY state IN ('done', 'failed', 'dropped'), id DESC LIMIT 1",
                [key],
                |row| row.get(0),
            )
            .optional()?,
    };
    Ok(found.ok_or_else(|| match named {
        After::Task(id) => format!("there is no task {id}"),
        After::Key(key) | After::Issue(key) => format!("no task of this runner has key {key}"),
    }))
}

/// The condition that the task `stack_on` names waits on its open pull request, which `task` then
/// starts from: none once that task merged, since `task` starts from the default branch then.
fn stack_condition(
    tx: &Transaction,
    task: i64,
    stack_on: &After,
) -> rusqlite::Result<Result<Option<Condition>, String>> {
    let named = match stack_on {
        After::Issue(text) | After::Key(text) => match text.parse() {
            Ok(After::Issue(issue)) => {
                return Ok(Err(format!("stack_on takes a task, not the issue {issue}")));
            }
            Ok(named) => named,
            Err(error) => return Ok(Err(error)),
        },
        After::Task(id) => After::Task(*id),
    };
    let other = match task_named(tx, &named)? {
        Ok(other) => other,
        Err(error) => return Ok(Err(format!("stack_on must name another task: {error}"))),
    };
    let (ran, below, repos): (bool, bool, bool) = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM runs WHERE task = ?1),
           ?1 IN (WITH RECURSIVE below (id) AS (
               SELECT ?2 UNION SELECT tasks.base_task FROM tasks JOIN below ON tasks.id = below.id
             ) SELECT id FROM below WHERE id IS NOT NULL),
           (SELECT repo FROM tasks WHERE id = ?1) IS (SELECT repo FROM tasks WHERE id = ?2)",
        [task, other],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    if ran {
        return Ok(Err(format!(
            "task {task} already ran from its own base: only a task that has not started can stack on task {other}"
        )));
    }
    if below {
        return Ok(Err(format!(
            "task {other} is task {task} or stacks on it: a stack cannot loop"
        )));
    }
    if !repos {
        return Ok(Err(format!(
            "task {other} works in another repository than task {task}"
        )));
    }
    if crate::tools::all_merged(tx, other)? {
        return Ok(Ok(None));
    }
    Ok(Ok(Some(Condition {
        kind: "waiting".to_owned(),
        target: Some(other),
        ..Condition::default()
    })))
}

/// What a pull request closed without a merge does, `ask` unless `if_closed` names another.
fn if_closed(if_closed: Option<&str>) -> Result<&str, String> {
    match if_closed {
        None => Ok("ask"),
        Some(known @ ("release" | "drop" | "ask")) => Ok(known),
        Some(other) => Err(format!(
            "if_closed takes release, drop or ask, not {other:?}"
        )),
    }
}

/// The condition that every pull request of task `other` merges, or that it ends with none, doing
/// `if_closed` if one closes unmerged. A `merged` row with `if_closed` set is a person's, never a
/// batch edge.
fn after_merge_condition(
    tx: &Transaction,
    task: i64,
    other: i64,
    closed: Option<&str>,
) -> rusqlite::Result<Result<Condition, String>> {
    let closed = match if_closed(closed) {
        Ok(closed) => closed,
        Err(error) => return Ok(Err(error)),
    };
    let known = tx
        .query_row("SELECT 1 FROM tasks WHERE id = ?1", [other], |_| Ok(()))
        .optional()?;
    if known.is_none() || other == task {
        return Ok(Err(format!(
            "after_merge must name another task, not {other}"
        )));
    }
    Ok(Ok(Condition {
        kind: "merged".to_owned(),
        target: Some(other),
        if_closed: Some(closed.to_owned()),
        ..Condition::default()
    }))
}

/// The condition that the pull request `merge` merges, doing `if_closed` if it closes unmerged.
fn merge_condition(
    tx: &Transaction,
    task: i64,
    merge: &str,
    if_closed: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<Result<Condition, String>> {
    let if_closed = match self::if_closed(if_closed) {
        Ok(if_closed) => if_closed,
        Err(error) => return Ok(Err(error)),
    };
    let (trigger, repo): (String, Option<String>) = tx.query_row(
        "SELECT trigger, repo FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let repo = crate::daemon::repo_of(factory, &trigger, repo.as_deref());
    let Some(resource) = pull_request(merge, repo) else {
        return Ok(Err(format!(
            "merge takes owner/name#number, or a number in the task's repository, not {merge:?}"
        )));
    };
    Ok(Ok(Condition {
        kind: "merge".to_owned(),
        resource: Some(resource),
        if_closed: Some(if_closed.to_owned()),
        ..Condition::default()
    }))
}

/// Settles the marked tasks that left their run, drops the held later checks of a dropped task,
/// then meets every condition that is due.
pub(crate) fn due(tx: &Transaction) -> rusqlite::Result<()> {
    marked(tx)?;
    crate::later::orphaned(tx)?;
    due_conditions(tx)?;
    crate::deployed::due(tx)
}

/// Meets every open condition whose time passed or whose other task ended.
fn due_conditions(tx: &Transaction) -> rusqlite::Result<()> {
    let due: Vec<(i64, String)> = tx
        .prepare(
            "SELECT holds.id, CASE
               WHEN holds.kind = 'time' THEN holds.until || ' passed'
               WHEN holds.target IS NULL THEN holds.resource || ' ended'
               ELSE 'task ' || target.id || ' is ' || target.state END
             FROM holds JOIN tasks ON tasks.id = holds.task
             LEFT JOIN tasks AS target ON target.id = holds.target
             WHERE holds.released IS NULL AND holds.met IS NULL AND tasks.state = 'held'
             -- A deploy hold is judged again before it is met: see deployed::due.
             AND ((holds.kind = 'time' AND holds.until <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 AND NOT EXISTS (SELECT 1 FROM deploy_holds WHERE deploy_holds.hold = holds.id))
               OR (holds.kind = 'task' AND target.state IN ('done', 'failed', 'dropped')
                 -- A task given to another runner goes on there, so its key decides.
                 AND NOT (target.state = 'dropped' AND EXISTS (SELECT 1 FROM claims
                   WHERE claims.key = target.key AND claims.hold != 'ended'
                   AND NOT EXISTS (SELECT 1 FROM tasks AS mine WHERE mine.key = claims.key
                     AND mine.state NOT IN ('done', 'failed', 'dropped')))))
               -- A task another runner held after one of its own names that task by its key: met
               -- once the log says that key ended, never on a key it knows nothing of.
               OR (holds.kind = 'task' AND holds.target IS NULL
                 AND NOT EXISTS (SELECT 1 FROM tasks AS other WHERE other.key = holds.resource
                   AND other.state NOT IN ('done', 'failed', 'dropped'))
                 AND EXISTS (SELECT 1 FROM claims WHERE claims.key = holds.resource
                   AND claims.hold = 'ended')))
             ORDER BY holds.id",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, how) in due {
        meet(tx, id, &how)?;
    }
    Ok(())
}

/// An open `merged` or `waiting` condition of the held `task` on task `other`.
struct Edge {
    id: i64,
    task: i64,
    kind: String,
    other: i64,
    ask: Option<i64>,
    if_closed: Option<String>,
}

/// Judges every open `merged` or `waiting` condition, a batch entry's edge on another task.
/// `merged` is met once every pull request of the other task's stack merged, once that task
/// entered a step that waits for its merge, or once it is done owning no pull request. `waiting`
/// is met by those too, and once the other task waits on its open pull request. When a condition
/// can no longer be met, as the other task failed, was dropped or saw a pull request close
/// unmerged, it asks a person. A `waiting` condition met records the other task's pull request,
/// branch and head on the entry, as `head` reads it from a worktree and branch.
pub(crate) fn merged(
    tx: &Transaction,
    factory: &Factory,
    head: &dyn Fn(&str, &str) -> Option<String>,
) -> rusqlite::Result<()> {
    let open: Vec<Edge> = tx
        .prepare(
            "SELECT holds.id, holds.task, holds.kind, holds.target, holds.ask, holds.if_closed
             FROM holds JOIN tasks ON tasks.id = holds.task
             WHERE holds.kind IN ('merged', 'waiting') AND holds.released IS NULL
             AND holds.met IS NULL AND tasks.state = 'held' ORDER BY holds.id",
        )?
        .query_map([], |row| {
            Ok(Edge {
                id: row.get(0)?,
                task: row.get(1)?,
                kind: row.get(2)?,
                other: row.get(3)?,
                ask: row.get(4)?,
                if_closed: row.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    for Edge {
        id,
        task,
        kind,
        other,
        ask,
        if_closed,
    } in open
    {
        let (key, state, workflow, step, batch): (String, String, String, String, i64) = tx
            .query_row(
                "SELECT key, state, workflow, step, coalesce(batch, 0) FROM tasks WHERE id = ?1",
                [other],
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
        if let Some(how) = merged_as(tx, factory, other, &state, &workflow, &step)? {
            meet(tx, id, &how)?;
            continue;
        }
        if let Some(if_closed) = if_closed {
            after_merge(tx, (id, task, other, ask), &key, &state, &if_closed)?;
            continue;
        }
        if kind == "waiting" && waits_on_pull_request(tx, other, &state)? {
            record_parent(tx, task, other, head)?;
            meet(tx, id, &format!("task {other} waits on its pull request"))?;
            continue;
        }
        let of_batch = match batch {
            0 => String::new(),
            batch => format!(" of batch {batch}"),
        };
        let lost = match state.as_str() {
            "failed" | "dropped" => format!("Task {other} ({key}){of_batch} {state}"),
            _ if crate::tools::closed_unmerged(tx, other)? => {
                format!("A pull request of task {other} ({key}){of_batch} closed without a merge")
            }
            _ => continue,
        };
        if ask.is_some() {
            continue;
        }
        let question =
            format!("{lost}, and task {task} waits on it. Release the task, or drop it?");
        ask_person(tx, id, task, &question)?;
    }
    Ok(())
}

/// Judges the unmet `merged` condition `id` of a person's hold of `task` on task `other`, keyed
/// `key`, in `state`: met when `other` ended with no pull request, as `after` is, and `if_closed`
/// on an unmerged close. A person is asked when `other` failed or was dropped with one still open.
fn after_merge(
    tx: &Transaction,
    (id, task, other, ask): (i64, i64, i64, Option<i64>),
    key: &str,
    state: &str,
    if_closed: &str,
) -> rusqlite::Result<()> {
    let ended = ["failed", "dropped"].contains(&state);
    if ended && crate::tools::pull_request(tx, other)?.is_none() {
        return meet(tx, id, &format!("task {other} is {state}"));
    }
    let lost = if crate::tools::closed_unmerged(tx, other)? {
        let unmerged = format!("a pull request of task {other} closed without a merge");
        match if_closed {
            "release" => return meet(tx, id, &unmerged),
            "drop" => return drop_task(tx, task, &unmerged),
            _ => format!("A pull request of task {other} ({key}) closed without a merge"),
        }
    } else if ended {
        format!("Task {other} ({key}) {state} before its pull request merged")
    } else {
        return Ok(());
    };
    if ask.is_some() {
        return Ok(());
    }
    let question =
        format!("{lost}, and task {task} was held until it merged. Release the task, or drop it?");
    ask_person(tx, id, task, &question)
}

/// Records on the entry `task` the own pull request of `parent`, the task it stacks on, while it is
/// open, and its branch and head, so that its start can tell whether that branch moved since.
fn record_parent(
    tx: &Transaction,
    task: i64,
    parent: i64,
    head: &dyn Fn(&str, &str) -> Option<String>,
) -> rusqlite::Result<()> {
    let open: Option<(String, String, Option<String>)> = tx
        .query_row(
            &format!(
                "SELECT pr.resource, pr.branch, tasks.worktree FROM tasks
                 JOIN pull_requests AS pr ON pr.rowid = {} AND pr.state = 'open'
                 WHERE tasks.id = ?1",
                crate::listing::own_pull_of("tasks.id")
            ),
            [parent],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((pull_request, branch, worktree)) = open else {
        return Ok(());
    };
    let at = worktree.and_then(|worktree| head(&worktree, &branch));
    tx.execute(
        "UPDATE tasks SET parent_pull_request = ?2, parent_branch = ?3, parent_head = ?4
         WHERE id = ?1 AND base_task = ?5",
        params![task, pull_request, branch, at, parent],
    )
    .map(drop)
}

/// Holds the queued entry `task`, whose stacking parent `parent` moved `branch` from `was` to
/// `now` since the `waiting` moment, until a person answers whether to start it from `now`. The
/// entry forgets `was`, so the start after that answer, or after a release, takes the branch as
/// it is.
pub(crate) fn parent_moved(
    tx: &Transaction,
    task: i64,
    parent: i64,
    branch: &str,
    was: &str,
    now: &str,
) -> rusqlite::Result<()> {
    let reason = format!("task {parent} moved {branch}");
    tx.execute(
        "INSERT INTO holds (task, reason, kind, resume)
         SELECT id, ?2, 'person', state FROM tasks WHERE id = ?1",
        params![task, reason],
    )?;
    let id = tx.last_insert_rowid();
    let (was, now) = (short(was), short(now));
    tx.execute(
        "UPDATE tasks SET state = 'held', parent_head = NULL, reason = ?2 WHERE id = ?1",
        params![
            task,
            format!("held: {reason} from {was} to {now} before it started, until a person answers")
        ],
    )?;
    let question = format!(
        "Task {parent} moved {branch} from {was} to {now} before task {task} started on it. \
         Release the task to start from {now}, or drop it?"
    );
    ask_person(tx, id, task, &question)
}

/// The first 7 characters of the commit `sha`, as git abbreviates it.
fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}

/// Makes each unmet condition on the revived task `task` wait again, withdrawing the ask it put
/// to a person when `task` was lost.
pub(crate) fn revived(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE asks SET withdrawn = 1, withdrawn_reason = 'predecessor-revived'
         WHERE id IN (SELECT ask FROM holds WHERE target = ?1 AND released IS NULL AND met IS NULL)
         AND answer IS NULL AND withdrawn IS NULL",
        [task],
    )?;
    tx.execute(
        "UPDATE holds SET ask = NULL WHERE target = ?1 AND released IS NULL AND met IS NULL",
        [task],
    )
    .map(drop)
}

/// Why a hold's ask to release or drop its task recommends neither.
const RELEASE_OR_DROP: &str =
    "Release starts work that waited and drop ends the task: only a person knows which it needs";

/// Why an ask to drop or keep a task whose issue closed recommends neither.
const DROP_OR_KEEP: &str = "Keep goes on with work its issue no longer asks for and drop ends the task: only a person knows which it needs";

/// Asks a person whether to release or drop `task`, held on the condition `id` that can no
/// longer be met.
pub(crate) fn ask_person(
    tx: &Transaction,
    id: i64,
    task: i64,
    question: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO asks (task, step, kind, question, options, rationale)
         SELECT id, step, 'agent', ?2, '[\"release\",\"drop\"]', ?3 FROM tasks WHERE id = ?1",
        params![task, question, RELEASE_OR_DROP],
    )?;
    tx.execute(
        "UPDATE holds SET ask = ?2 WHERE id = ?1",
        params![id, tx.last_insert_rowid()],
    )
    .map(drop)
}

/// Whether task `task`, in `state`, finished its work and waits on its open pull request: done, or
/// asleep on the gates that `done` or a step after the merge stores.
pub(crate) fn waits_on_pull_request(
    db: &Connection,
    task: i64,
    state: &str,
) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM pull_requests WHERE task = ?1 AND state = 'open')
           AND (?2 = 'done' OR ?2 = 'asleep' AND EXISTS (SELECT 1 FROM waits WHERE task = ?1
             AND daemon AND fired IS NULL AND withdrawn IS NULL))",
        params![task, state],
        |row| row.get(0),
    )
}

/// How task `other`, in `state` at `step` of `workflow`, has its code merged, if it does.
fn merged_as(
    tx: &Transaction,
    factory: &Factory,
    other: i64,
    state: &str,
    workflow: &str,
    step: &str,
) -> rusqlite::Result<Option<String>> {
    let owned = crate::tools::pull_request(tx, other)?;
    if owned.is_some() && crate::tools::all_merged(tx, other)? {
        return Ok(Some(format!("task {other} merged")));
    }
    let after_merge = factory
        .workflows
        .get(workflow)
        .and_then(|flow| flow.value.step(step))
        .is_some_and(|step| step.after == Some(priory_factory::factory::StepAfter::Merged));
    if after_merge && !["failed", "dropped"].contains(&state) {
        return Ok(Some(format!("task {other} entered {step} after its merge")));
    }
    if owned.is_none() && state == "done" {
        return Ok(Some(format!("task {other} is done with no pull request")));
    }
    Ok(None)
}

/// A person's release of the held `task`, back to the state it was held from, whatever its
/// conditions.
pub(crate) fn release_task(
    tx: &Transaction,
    task: i64,
) -> rusqlite::Result<Result<String, String>> {
    let resume = tx
        .query_row(
            "SELECT holds.resume FROM holds JOIN tasks ON tasks.id = holds.task
             WHERE holds.task = ?1 AND holds.released IS NULL AND tasks.state = 'held' LIMIT 1",
            [task],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let Some(resume) = resume else {
        if !is_marked(tx, task)? {
            return Ok(Err(format!("task {task} is not held")));
        }
        close(tx, task, "withdrawn by a person")?;
        tx.execute(
            "UPDATE tasks SET reason = NULL WHERE id = ?1
             AND (substr(reason, 1, length(?2)) = ?2 OR substr(reason, 1, length(?3)) = ?3)",
            params![task, AFTER_TURN, ONCE_READY],
        )?;
        return Ok(Ok(format!("task {task} is no longer to be held")));
    };
    let unmet: Vec<i64> = tx
        .prepare("SELECT id FROM holds WHERE task = ?1 AND released IS NULL AND met IS NULL")?
        .query_map([task], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in unmet {
        meet(tx, id, "released by a person")?;
    }
    Ok(Ok(format!("task {task} is {resume}")))
}

/// Meets the condition `id` as `how`, answering its ask, and releases its task once every
/// condition of its hold is met.
pub(crate) fn meet(tx: &Transaction, id: i64, how: &str) -> rusqlite::Result<()> {
    crate::deployed::leave(tx, id)?;
    tx.execute(
        &format!("UPDATE holds SET met = {NOW}, met_as = ?2 WHERE id = ?1 AND met IS NULL"),
        params![id, how],
    )?;
    tx.execute(
        &format!(
            "UPDATE asks SET answer = ?2, answered = {NOW}
             WHERE id = (SELECT ask FROM holds WHERE id = ?1) AND answer IS NULL AND withdrawn IS NULL"
        ),
        params![id, how],
    )?;
    let task: i64 = tx.query_row("SELECT task FROM holds WHERE id = ?1", [id], |row| {
        row.get(0)
    })?;
    let unmet: bool = tx.query_row(
        "SELECT count(*) > 0 FROM holds WHERE task = ?1 AND released IS NULL AND met IS NULL",
        [task],
        |row| row.get(0),
    )?;
    if unmet {
        return Ok(());
    }
    tx.execute(
        &format!(
            "UPDATE holds SET released = {NOW}, released_as = (SELECT group_concat(met_as, ' and ')
               FROM (SELECT met_as FROM holds WHERE task = ?1 AND released IS NULL ORDER BY id))
             WHERE task = ?1 AND released IS NULL"
        ),
        [task],
    )?;
    let lifted = tx.execute(
        "UPDATE tasks SET state = (SELECT resume FROM holds WHERE id = ?2), reason = NULL
         WHERE id = ?1 AND state = 'held'",
        [task, id],
    )?;
    if lifted > 0 {
        crate::state::restart(tx, task)?;
    }
    Ok(())
}

/// The pull request `merge` names, `owner/name#42` or `42` in `repo`, as a resource.
fn pull_request(merge: &str, repo: Option<&str>) -> Option<String> {
    let (repo, number) = match merge.split_once('#') {
        Some((repo, number)) if repo.contains('/') => (repo, number),
        Some(_) => return None,
        None => (repo?, merge),
    };
    Some(crate::route::pull_request(repo, number.parse().ok()?))
}

/// Judges every condition of an open hold on a resource that the message just stored in the inbox
/// names: an issue or blockers condition met earlier is met no more once its issue reopens or gets
/// a blocker back, and every unmet one is judged.
pub(crate) fn event(tx: &Transaction, resources: &[String]) -> rusqlite::Result<()> {
    let listed = serde_json::to_string(resources).expect("resources serialize");
    let met: Vec<(i64, String, String)> = tx
        .prepare(
            "SELECT id, kind, resource FROM holds WHERE released IS NULL AND met IS NOT NULL
             AND kind IN ('issue', 'blockers') AND resource IN (SELECT value FROM json_each(?1))",
        )?
        .query_map([&listed], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, kind, resource) in met {
        let reopened = match kind.as_str() {
            "issue" => issue_state(tx, &resource)?.is_some_and(|state| !closes(&state)),
            _ => unblocked(tx, &resource)? == Some(false),
        };
        if reopened {
            tx.execute(
                "UPDATE holds SET met = NULL, met_as = NULL WHERE id = ?1",
                [id],
            )?;
        }
    }
    let open: Vec<i64> = tx
        .prepare(
            "SELECT id FROM holds WHERE released IS NULL AND met IS NULL
             AND resource IN (SELECT value FROM json_each(?1)) ORDER BY id",
        )?
        .query_map([&listed], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in open {
        judge(tx, id)?;
    }
    crate::deployed::event(tx, resources)?;
    for resource in resources {
        if let Some(state) = issue_state(tx, resource)?.filter(|state| closes(state)) {
            closed_outside(tx, resource, &state)?;
        }
    }
    Ok(())
}

/// Asks a person whether to drop or keep each batch entry on the Linear issue `resource`, which
/// went `state` before the entry started, holding the entry until they answer. The issue's state
/// is no proof of merged code, so it meets no condition of the entry's successors.
fn closed_outside(tx: &Transaction, resource: &str, state: &str) -> rusqlite::Result<()> {
    let entries: Vec<(i64, i64, String)> = tx
        .prepare(
            "SELECT id, batch, state FROM tasks WHERE batch_entry IS NOT NULL
             AND (key = ?1 OR substr(key, 1, length(?1) + 1) = ?1 || '.')
             AND state IN ('queued', 'ready', 'held')
             AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)
             AND NOT EXISTS (SELECT 1 FROM holds WHERE holds.task = tasks.id
               AND holds.kind = 'person' AND holds.ask IS NOT NULL AND holds.reason LIKE 'batch %')
             ORDER BY id",
        )?
        .query_map([resource], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let issue = resource.trim_start_matches("linear:");
    for (task, batch, held) in entries {
        let reason = format!("batch {batch}");
        tx.execute(
            "INSERT INTO holds (task, reason, kind, resume)
             VALUES (?1, ?2, 'person', coalesce((SELECT resume FROM holds
               WHERE task = ?1 AND released IS NULL LIMIT 1),
               (SELECT state FROM tasks WHERE id = ?1)))",
            params![task, reason],
        )?;
        let id = tx.last_insert_rowid();
        let waits = format!("until a person answers whether to keep it, since {issue} is {state}");
        let reason = match held.as_str() {
            "held" => format!(" and {waits}"),
            _ => format!("held: {reason}, {waits}"),
        };
        tx.execute(
            "UPDATE tasks SET state = 'held',
               reason = iif(state = 'held', coalesce(reason, '') || ?2, ?2) WHERE id = ?1",
            params![task, reason],
        )?;
        tx.execute(
            "INSERT INTO asks (task, step, kind, question, options, rationale)
             SELECT id, step, 'agent', ?2, '[\"drop\",\"keep\"]', ?3 FROM tasks WHERE id = ?1",
            params![
                task,
                format!("{issue} is {state} outside batch {batch}. Drop the entry?"),
                DROP_OR_KEEP
            ],
        )?;
        tx.execute(
            "UPDATE holds SET ask = ?2 WHERE id = ?1",
            params![id, tx.last_insert_rowid()],
        )?;
    }
    Ok(())
}

/// Asks a person whether to drop or keep each task keyed by the Linear issue `resource`, which left
/// `view` before the task's first run, holding the task until they answer. A task that ran hears
/// the leave as an event of its own key instead.
pub(crate) fn left(tx: &Transaction, resource: &str, origin: &str) -> rusqlite::Result<()> {
    let tasks: Vec<(i64, String)> = tx
        .prepare(
            "SELECT id, state FROM tasks
             WHERE (key = ?1 OR substr(key, 1, length(?1) + 1) = ?1 || '.')
             AND state IN ('queued', 'ready', 'held')
             AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.task = tasks.id)
             AND NOT EXISTS (SELECT 1 FROM holds WHERE holds.task = tasks.id
               AND holds.kind = 'person' AND holds.released IS NULL AND holds.met IS NULL
               AND holds.ask IS NOT NULL
               AND (holds.reason = 'left ' || ?2
                 OR ?2 LIKE 'the view%' AND holds.reason LIKE 'left the view%'))
             ORDER BY id",
        )?
        .query_map([resource, origin], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let issue = resource.trim_start_matches("linear:");
    for (task, held) in tasks {
        held_on_ask(
            tx,
            task,
            &held,
            &format!("left {origin}"),
            "until a person answers whether to keep it",
            &format!("{issue} left {origin}. Drop the task?"),
            (r#"["drop","keep"]"#, Pick::Safe("keep")),
        )?;
    }
    Ok(())
}

/// What the reason of a hold on a `pre` script's ask starts with.
const ASKED_BY: &str = "asked by ";

/// Holds the new `task` until a person answers the question its request's `pre` script asked:
/// `release` starts it and `drop` drops it. Any hold its request filed stays beside it.
pub(crate) fn asked(
    tx: &Transaction,
    task: i64,
    script: &str,
    question: &str,
) -> rusqlite::Result<()> {
    let state: String = tx.query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
        row.get(0)
    })?;
    held_on_ask(
        tx,
        task,
        &state,
        &format!("{ASKED_BY}{script}: {question}"),
        "until a person answers whether to start it",
        question,
        (r#"["release","drop"]"#, Pick::Unsafe(RELEASE_OR_DROP)),
    )
}

/// Holds `task`, now in `state`, on a person condition with `reason` and an ask of `question` with
/// `options` and what it says of them, beside any open hold, and adds `waits` to its reason.
fn held_on_ask(
    tx: &Transaction,
    task: i64,
    state: &str,
    reason: &str,
    waits: &str,
    question: &str,
    (options, pick): (&str, Pick),
) -> rusqlite::Result<()> {
    let [recommendation, rationale] = pick.columns();
    tx.execute(
        "INSERT INTO holds (task, reason, kind, resume)
         VALUES (?1, ?2, 'person', coalesce((SELECT resume FROM holds
           WHERE task = ?1 AND released IS NULL LIMIT 1),
           (SELECT state FROM tasks WHERE id = ?1)))",
        params![task, reason],
    )?;
    let id = tx.last_insert_rowid();
    let reason = match state {
        "held" => format!(" and {waits}"),
        _ => format!("held: {reason}, {waits}"),
    };
    tx.execute(
        "UPDATE tasks SET state = 'held',
           reason = iif(state = 'held', coalesce(reason, '') || ?2, ?2) WHERE id = ?1",
        params![task, reason],
    )?;
    tx.execute(
        "INSERT INTO asks (task, step, kind, question, options, recommendation, rationale)
         SELECT id, step, 'agent', ?2, ?3, ?4, ?5 FROM tasks WHERE id = ?1",
        params![task, question, options, recommendation, rationale],
    )?;
    tx.execute(
        "UPDATE holds SET ask = ?2 WHERE id = ?1",
        params![id, tx.last_insert_rowid()],
    )
    .map(drop)
}

/// The view or the project a membership event is from, as a hold names it.
pub(crate) fn origin(data: &serde_json::Value) -> String {
    if let Some(view) = data["view"].as_str() {
        return format!("the view {view}");
    }
    let stream = data["stream"].as_str().unwrap_or_default();
    let Some(named) = stream.strip_prefix("linear.project:") else {
        return "the view".to_owned();
    };
    match named.split_once(':') {
        Some((project, filter)) => format!("the project {project} filtered by {filter}"),
        None => format!("the project {named}"),
    }
}

/// Answers `keep` for each open "left" hold of a task keyed by the Linear issue `resource`
/// that left `origin`, which it entered again, so the person need not also answer the ask.
/// Entering another view or project answers nothing.
pub(crate) fn entered(tx: &Transaction, resource: &str, origin: &str) -> rusqlite::Result<()> {
    let holds: Vec<i64> = tx
        .prepare(
            "SELECT holds.id FROM holds JOIN tasks ON tasks.id = holds.task
             WHERE (tasks.key = ?1 OR substr(tasks.key, 1, length(?1) + 1) = ?1 || '.')
             AND holds.kind = 'person' AND holds.released IS NULL AND holds.met IS NULL
             AND holds.ask IS NOT NULL AND holds.reason = 'left ' || ?2
             ORDER BY holds.id",
        )?
        .query_map(params![resource, origin], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let issue = resource.trim_start_matches("linear:");
    for id in holds {
        tx.execute(
            &format!(
                "UPDATE asks SET answer = 'keep', answered = {NOW}
                 WHERE id = (SELECT ask FROM holds WHERE id = ?1)
                 AND answer IS NULL AND withdrawn IS NULL"
            ),
            [id],
        )?;
        meet(tx, id, &format!("{issue} entered {origin} again"))?;
    }
    Ok(())
}

/// Judges the condition `id` on the newest event in the inbox about its resource: a merge meets it,
/// and a close without one does what the hold says; an issue with no open blocker, or one Done or
/// Canceled, meets it.
fn judge(tx: &Transaction, id: i64) -> rusqlite::Result<()> {
    let open = tx
        .query_row(
            &format!(
                "SELECT holds.task, {}, holds.reason, holds.resource, holds.if_closed, holds.ask
                 FROM holds JOIN tasks ON tasks.id = holds.task
                 WHERE holds.id = ?1 AND holds.released IS NULL AND holds.met IS NULL
                 AND tasks.state = 'held' AND holds.resource IS NOT NULL",
                crate::deployed::KIND
            ),
            [id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<i64>>(5)?,
                ))
            },
        )
        .optional()?;
    let Some((task, kind, reason, resource, if_closed, ask)) = open else {
        return Ok(());
    };
    if kind == "deploy" {
        return crate::deployed::judge(tx, id);
    }
    if kind == "blockers" {
        if unblocked(tx, &resource)? == Some(true) {
            meet(tx, id, &format!("{resource} has no open blocker"))?;
        } else {
            renote(tx, task, &resource)?;
        }
        return Ok(());
    }
    if kind == "issue" {
        let state = issue_state(tx, &resource)?;
        return closed(tx, id, &resource, state.as_deref());
    }
    if kind == "parked" {
        return parked_closed(tx, task, &resource);
    }
    if kind == "task" {
        return Ok(());
    }
    let merged = tx
        .query_row(
            "SELECT json_extract(data, '$.merged') FROM inbox
             WHERE type = 'github.pull_request.closed'
             AND 'github:' || json_extract(data, '$.repo') || '#' || json_extract(data, '$.pull_request') = ?1
             ORDER BY seq DESC LIMIT 1",
            [&resource],
            |row| row.get::<_, Option<bool>>(0),
        )
        .optional()?;
    let unmerged = format!("{resource} closed without a merge");
    match (merged, if_closed.as_deref()) {
        (None, _) => Ok(()),
        (Some(Some(true)), _) => meet(tx, id, &format!("{resource} merged")),
        (Some(Some(false)), Some("release")) => meet(tx, id, &unmerged),
        (Some(Some(false)), Some("drop")) => drop_task(tx, task, &unmerged),
        (Some(merged), _) if ask.is_none() => {
            let closed = match merged {
                Some(_) => unmerged,
                None => format!("{resource} closed, and GitHub no longer says whether it merged"),
            };
            let question = format!(
                "Pull request {closed}, and task {task} was held until it merged: {reason}. Release the task, or drop it?"
            );
            ask_person(tx, id, task, &question)
        }
        _ => Ok(()),
    }
}

/// Ends the parked `task` on its pull request `resource`'s newest closed event that no event seeing
/// it open follows: `done` when it merged, else `dropped`. Without one, it waits. A merge stands
/// whatever came after it.
fn parked_closed(tx: &Transaction, task: i64, resource: &str) -> rusqlite::Result<()> {
    let merged = tx
        .query_row(
            // A poll can see `open: false` before the closed event, which alone says `merged`, arrives.
            "WITH pull AS (SELECT seq, type, data FROM inbox
               WHERE 'github:' || json_extract(data, '$.repo') || '#'
                 || coalesce(json_extract(data, '$.pull_request'), json_extract(data, '$.issue')) = ?1
               AND json_extract(data, '$.pull_request') IS NOT NULL)
             SELECT json_extract(data, '$.merged') FROM pull AS closed
             WHERE type = 'github.pull_request.closed'
             AND (json_extract(data, '$.merged') = 1
               OR NOT EXISTS (SELECT 1 FROM pull WHERE pull.seq > closed.seq
                 AND type != 'github.pull_request.closed' AND json_extract(data, '$.open') = 1))
             ORDER BY json_extract(data, '$.merged') IS 1 DESC, seq DESC LIMIT 1",
            [resource],
            |row| row.get::<_, Option<bool>>(0),
        )
        .optional()?;
    match merged {
        None => Ok(()),
        Some(Some(true)) => {
            let why = format!("{resource} merged while parked");
            let why = crate::tools::ending_reason(tx, task, "done", Some(&why))?;
            tx.execute(
                &format!(
                    "UPDATE holds SET released = {NOW}, released_as = 'merged'
                     WHERE task = ?1 AND released IS NULL"
                ),
                [task],
            )?;
            tx.execute(
                "UPDATE tasks SET state = 'done', reason = ?2 WHERE id = ?1",
                params![task, why],
            )
            .map(drop)
        }
        Some(_) => drop_task(tx, task, &format!("{resource} closed while parked")),
    }
}

/// Whether the newest blockers the inbox holds for the Linear issue `resource` are none; `None`
/// when no event said.
fn unblocked(tx: &Transaction, resource: &str) -> rusqlite::Result<Option<bool>> {
    tx.query_row(
        // A null snapshot is unknown, and hides the older ones behind it.
        "SELECT json_type(data, '$.blockers') = 'array'
           AND json_array_length(data, '$.blockers') = 0 FROM inbox
         WHERE 'linear:' || json_extract(data, '$.issue') = ?1
         AND json_type(data, '$.blockers') IS NOT NULL ORDER BY seq DESC LIMIT 1",
        [resource],
        |row| row.get(0),
    )
    .optional()
}

/// What the reason of a blockers hold on `resource` adds after its condition: the completed
/// blockers that wait for a release, as the newest blockers the inbox holds name them.
fn release_note(tx: &Transaction, resource: &str) -> rusqlite::Result<String> {
    let waiting: Option<String> = tx
        .query_row(
            "SELECT json_extract(data, '$.unreleased') FROM inbox
             WHERE 'linear:' || json_extract(data, '$.issue') = ?1
             AND json_type(data, '$.blockers') IS NOT NULL ORDER BY seq DESC LIMIT 1",
            [resource],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let waiting: Vec<String> = waiting
        .and_then(|waiting| serde_json::from_str(&waiting).ok())
        .unwrap_or_default();
    Ok(match waiting.as_slice() {
        [] => String::new(),
        [one] => format!(" ({one} is done, waits for a release)"),
        more => format!(" ({} are done, wait for a release)", more.join(" and ")),
    })
}

/// Replaces the release note in the reason of `task`, held on the blockers of `resource`.
fn renote(tx: &Transaction, task: i64, resource: &str) -> rusqlite::Result<()> {
    let reason: Option<String> =
        tx.query_row("SELECT reason FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    let Some(reason) = reason else {
        return Ok(());
    };
    let condition = format!("until {resource} has no open blocker");
    let Some(start) = reason.find(&condition) else {
        return Ok(());
    };
    let end = start + condition.len();
    let mut rest = &reason[end..];
    if rest.starts_with(" (") {
        rest = &rest[rest.find(')').map_or(rest.len(), |close| close + 1)..];
    }
    let renoted = format!("{}{}{rest}", &reason[..end], release_note(tx, resource)?);
    if renoted != reason {
        tx.execute(
            "UPDATE tasks SET reason = ?2 WHERE id = ?1",
            params![task, renoted],
        )?;
    }
    Ok(())
}

/// The newest state the inbox holds for the Linear issue `resource`: a state change's `to`, else
/// the state another issue event saw at its poll. A leaving view event can carry an earlier
/// poll's fields.
fn issue_state(tx: &Transaction, resource: &str) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT coalesce(json_extract(data, '$.to'), json_extract(data, '$.state')) AS state
         FROM inbox WHERE type LIKE 'linear.issue.%' AND type != 'linear.issue.left'
         AND 'linear:' || json_extract(data, '$.issue') = ?1 AND state IS NOT NULL
         ORDER BY seq DESC LIMIT 1",
        [resource],
        |row| row.get(0),
    )
    .optional()
}

// shortcut: matches Linear's default state names; a team that renames them needs the state's type.
fn closes(state: &str) -> bool {
    matches!(state, "Done" | "Canceled")
}

/// Meets the issue condition `id` when `state`, its Linear issue's newest, closes the issue.
fn closed(tx: &Transaction, id: i64, resource: &str, state: Option<&str>) -> rusqlite::Result<()> {
    let Some(state) = state.filter(|state| closes(state)) else {
        return Ok(());
    };
    let issue = resource.trim_start_matches("linear:");
    meet(tx, id, &format!("{issue} is {state}"))
}

/// The issue conditions of held tasks, met or not, with the `linear:<issue>` each waits on, whose
/// current state the daemon reads: a met one is met no more if its issue reopens.
pub(crate) fn readable(db: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    db.prepare(
        "SELECT holds.id, holds.resource FROM holds JOIN tasks ON tasks.id = holds.task
         WHERE holds.kind = 'issue' AND holds.released IS NULL
         AND tasks.state = 'held' ORDER BY holds.id",
    )?
    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// Meets the issue condition `id` if `current`, the state the daemon read for its issue, closes
/// it, and makes a met one unmet if `current` no longer does.
pub(crate) fn read(db: &mut Connection, id: i64, current: &str) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let found = tx
        .query_row(
            "SELECT holds.resource, holds.met IS NOT NULL
             FROM holds JOIN tasks ON tasks.id = holds.task WHERE holds.id = ?1 AND holds.released IS NULL AND tasks.state = 'held'",
            [id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
        )
        .optional()?;
    match found {
        Some((_, true)) if !closes(current) => {
            tx.execute(
                "UPDATE holds SET met = NULL, met_as = NULL WHERE id = ?1",
                [id],
            )?;
        }
        Some((resource, false)) => closed(&tx, id, &resource, Some(current))?,
        _ => {}
    }
    tx.commit()
}

/// Ends the open hold of `task` by dropping it, with `why` as its reason, and closes the hold's
/// open asks.
pub(crate) fn drop_task(tx: &Transaction, task: i64, why: &str) -> rusqlite::Result<()> {
    close_asks(tx, task)?;
    tx.execute(
        &format!(
            "UPDATE holds SET released = {NOW}, released_as = 'dropped'
             WHERE task = ?1 AND released IS NULL"
        ),
        [task],
    )?;
    let why = crate::tools::ending_reason(tx, task, "dropped", Some(why))?;
    tx.execute(
        "UPDATE tasks SET state = 'dropped', reason = ?2 WHERE id = ?1",
        params![task, why],
    )
    .map(drop)
}

/// Answers `drop` to the open asks of `task`'s open hold, as the task is dropped. An ask it shares
/// with the open holds of other tasks stays open for them.
pub(crate) fn close_asks(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    let open: Vec<i64> = tx
        .prepare("SELECT id FROM holds WHERE task = ?1 AND released IS NULL AND ask IS NOT NULL")?
        .query_map([task], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for hold in open {
        crate::deployed::leave(tx, hold)?;
    }
    tx.execute(
        &format!(
            "UPDATE asks SET answer = 'drop', answered = {NOW}
             WHERE id IN (SELECT ask FROM holds WHERE task = ?1 AND released IS NULL)
             AND answer IS NULL AND withdrawn IS NULL"
        ),
        [task],
    )
    .map(drop)
}

/// The open hold whose ask is `ask`, which a person's answer releases or drops.
pub(crate) fn of_ask(tx: &Transaction, ask: i64) -> rusqlite::Result<Option<i64>> {
    tx.query_row(
        "SELECT id FROM holds WHERE ask = ?1 AND released IS NULL",
        [ask],
        |row| row.get(0),
    )
    .optional()
}

/// Applies a person's answer to a hold's ask: `release` or `drop`, or `wait on <environment>`
/// for the ask of an environment the intake cannot read.
pub(crate) fn answered(tx: &Transaction, id: i64, answer: &str) -> rusqlite::Result<()> {
    if crate::spend::answered(tx, id, answer)? || crate::deployed::answered(tx, id, answer)? {
        return Ok(());
    }
    match answer {
        "release" => return meet(tx, id, "released by a person"),
        "keep" => return meet(tx, id, "kept by a person"),
        _ => {}
    }
    let (task, kind, reason): (i64, String, String) = tx.query_row(
        "SELECT task, kind, reason FROM holds WHERE id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let why = match kind.as_str() {
        "merged" => "dropped by a person after the task it waited on could not merge",
        "person" if reason.starts_with("left the view") => {
            "dropped by a person after its issue left the view"
        }
        "person" if reason.starts_with("left the project") => {
            "dropped by a person after its issue left the project"
        }
        "person" if reason.starts_with(ASKED_BY) => {
            "dropped by a person after its pre script asked"
        }
        "person" if reason.starts_with("task ") => {
            "dropped by a person after the branch it stacks on moved"
        }
        "person" => "dropped by a person after its issue closed outside its batch",
        _ => "dropped by a person after its pull request closed",
    };
    drop_task(tx, task, why)
}
