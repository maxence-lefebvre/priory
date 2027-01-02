//! The start checks a new task waits on, which a queued task and a task the picker would request
//! share: the pause, the runner's filters, spend caps, usage caps, the review limit and
//! `max_running`.

use crate::plan_usage::pick::{Usage, Wanted};
use crate::spend::{Book, Scope};
use priory_factory::factory::{Agent, Checkout, Factory, Harness, OnChange, Session, Step};
use priory_factory::filters::Labels;
use rusqlite::Connection;

/// The factory-wide state the checks read once per pass.
pub(crate) struct Checks<'f> {
    factory: &'f Factory,
    runner: Option<&'f str>,
    paused: Option<String>,
    book: Book,
    usage: Usage,
    abbots: crate::abbots::caps::Ledger,
}

/// Which task a check is for.
pub(crate) enum Who<'a> {
    /// A queued or ready task.
    Queued(i64),
    /// A task the picker would request, with its labels.
    Picked(&'a Labels),
}

/// Why a task waits, and whether the reason holds every new task or only this one's lane, trigger
/// or batch.
pub(crate) struct Wait {
    pub reason: String,
    pub own: bool,
}

impl Wait {
    fn factory(reason: String) -> Wait {
        Wait { reason, own: false }
    }

    fn own(reason: String) -> Wait {
        Wait { reason, own: true }
    }
}

/// A task about to start.
pub(crate) struct Start<'a> {
    pub who: Who<'a>,
    pub trigger: &'a str,
    pub lane: Option<&'a str>,
    pub band: Option<&'a str>,
    pub batch: Option<i64>,
    pub harness: Option<&'a Harness>,
    /// Its agent, whose `accounts` and connectors say which Claude accounts its run may use.
    pub agent: Option<&'a Agent>,
    /// The account of the Claude session its run resumes, which it stays on; none for a new
    /// session, which takes the first account its agent may use with room.
    pub session: Option<&'a str>,
    /// Its first run: the pause and the review limit hold only that one.
    pub new_work: bool,
    /// Ready again after a lifted hold or a revive, which the pause holds too.
    pub restarted: bool,
    /// A lead's or an investigator's task, which no lane or trigger cap holds.
    pub helper: bool,
}

impl<'f> Checks<'f> {
    pub(crate) fn new(
        db: &Connection,
        factory: &'f Factory,
        runner: Option<&'f str>,
    ) -> rusqlite::Result<Self> {
        let now = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
        let plan = crate::abbots::caps::Plan::of(factory);
        Ok(Checks {
            factory,
            runner,
            paused: crate::state::paused(db)?,
            abbots: crate::abbots::caps::Ledger::read(db, &plan, now)?,
            book: Book::new(factory),
            usage: Usage::of(factory),
        })
    }

    /// Why `start` waits, if it does. The queue's own probes, such as a fetch the sweep holds, are
    /// not here: the queue asks them after these, so one that passes by itself never hides the
    /// lane or trigger cap that holds the task.
    pub(crate) fn waits(&self, db: &Connection, start: &Start) -> rusqlite::Result<Option<Wait>> {
        let factory = self.factory;
        if let Some(paused) = self
            .paused
            .clone()
            .filter(|_| start.new_work || start.restarted)
        {
            return Ok(Some(Wait::factory(paused)));
        }
        let filtered = match start.who {
            Who::Queued(task) => crate::state::filtered(db, factory, self.runner, task)?,
            Who::Picked(labels) => crate::state::refused(factory, self.runner, labels),
        };
        // A runner's filter may hold by the hour, so it counts as holding every task.
        if let Some(filtered) = filtered {
            return Ok(Some(Wait::factory(filtered)));
        }
        let task = match start.who {
            Who::Queued(task) => Some(task),
            Who::Picked(_) => None,
        };
        if let Some(task) = task
            && let Some(claimed) = crate::person_claims::waits(db, task)?
        {
            return Ok(Some(Wait::own(claimed)));
        }
        if let Some((reason, scope)) =
            crate::spend::waits(db, &self.book, task, (start.trigger, start.lane))?
        {
            return Ok(Some(match scope {
                Scope::Factory => Wait::factory(reason),
                Scope::Trigger(_) | Scope::Lane(_) => Wait::own(reason),
            }));
        }
        if let Some(reason) = self.abbot_waits(db, start)? {
            return Ok(Some(Wait::own(reason)));
        }
        match start.session {
            Some(account) => {
                if let Err(reason) = self.usage.choose(Wanted::Session(account)) {
                    let fresh = match (task, start.agent) {
                        (Some(task), Some(agent)) if reason.starts_with("usage cap: ") => {
                            self.fresh(task, account, agent)
                        }
                        _ => String::new(),
                    };
                    let reason = format!("{reason}{fresh}");
                    return Ok(Some(Wait::own(format!("waits: {reason}"))));
                }
            }
            None => {
                if let Some(reason) = self.usage.waits(start.harness, start.agent) {
                    return Ok(Some(Wait::factory(format!("waits: {reason}"))));
                }
            }
        }
        if start.new_work {
            let scope = (start.lane, start.batch, start.band);
            if let Some(reason) = crate::review::waits(db, factory, scope)? {
                return Ok(Some(Wait::own(reason)));
            }
        }
        if !start.helper
            && let Some(reason) = crate::state::crowded(db, factory, start.trigger, start.lane)?
        {
            return Ok(Some(Wait::own(reason)));
        }
        Ok(None)
    }

    /// How `priory fresh` would start `task` now, when its session's `account` is full and another
    /// account its `agent` may use has room. The person decides, since the conversation is lost.
    fn fresh(&self, task: i64, account: &str, agent: &Agent) -> String {
        if matches!(agent.session, Session::Shared) || matches!(agent.harness, Harness::ClaudeCloud)
        {
            return String::new();
        }
        match self.usage.fresh_room(agent) {
            Some(other) if other != account => format!(
                "; `priory fresh {task}` starts a new session on {other}, which has room, and loses the conversation"
            ),
            _ => String::new(),
        }
    }

    /// Why a task of an abbot waits for its abbot's caps, when it is new work, or for another of
    /// its wakes that works.
    fn abbot_waits(&self, db: &Connection, start: &Start) -> rusqlite::Result<Option<String>> {
        use priory_factory::abbots::{LABEL, projects};
        let (abbot, project): (Option<String>, Option<String>) = match start.who {
            Who::Picked(labels) => (
                labels.get(LABEL).cloned(),
                labels.get(projects::LABEL).cloned(),
            ),
            Who::Queued(task) => db.query_row(
                "SELECT json_extract(labels, '$.abbot'), json_extract(labels, '$.project')
                 FROM tasks WHERE id = ?1",
                [task],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?,
        };
        use crate::abbots::caps::Task;
        let task = |abbot: &str| match start.trigger {
            "cli" => Task::Worker,
            trigger if trigger == priory_factory::abbots::messages(abbot) => Task::Message,
            _ => Task::Wake,
        };
        Ok(abbot.and_then(|abbot| match start.new_work {
            true => self.abbots.waits(&abbot, task(&abbot)).or_else(|| {
                let project = project.as_deref()?;
                self.abbots.project_waits(&abbot, project, start.trigger)
            }),
            false => self.abbots.overlaps(&abbot, task(&abbot)),
        }))
    }

    /// Why a wake of `task` into its kept process waits, if it does: a spend cap, a usage cap of
    /// the account its `session` runs on for `harness`, then `checking`, as `waits` checks them. A
    /// wake needs no room and holds no lane.
    pub(crate) fn wake(
        &self,
        db: &Connection,
        task: i64,
        (trigger, lane): (&str, Option<&str>),
        (harness, session): (Option<&Harness>, &str),
        checking: impl FnOnce() -> Option<String>,
    ) -> rusqlite::Result<Option<String>> {
        if let Some((reason, _)) = crate::spend::waits(db, &self.book, Some(task), (trigger, lane))?
        {
            return Ok(Some(reason));
        }
        if !matches!(harness, Some(Harness::ClaudeCode | Harness::ClaudeCloud)) {
            return Ok(checking());
        }
        let account = crate::state::session_account(db, session)?;
        let waits = self.usage.choose(Wanted::Session(&account)).err();
        Ok(waits
            .map(|reason| format!("waits: {reason}"))
            .or_else(checking))
    }

    /// Why a usage cap holds any new run now, whatever its agent: the picker reads a stale or
    /// missing reading as no headroom.
    pub(crate) fn usage_holds(&self) -> Option<String> {
        self.usage
            .holds_every_run()
            .map(|reason| format!("waits: {reason}"))
    }
}

/// The session a run of agent `name` at `step` of `task` resumes, before its harness is asked,
/// and what changed in a shared agent since that session started. `turn` is the open debate's
/// session for its speaker when the step debates. `changed` says what changed since a shared
/// session started. The start and the queue both ask it, so the queue gates a resume on the
/// account its session runs on.
pub(crate) fn resumed(
    db: &Connection,
    task: i64,
    step: &Step,
    (name, agent): (&str, &Agent),
    turn: Option<Option<String>>,
    changed: impl FnOnce(&str) -> rusqlite::Result<Option<String>>,
) -> rusqlite::Result<(Option<String>, Option<String>)> {
    use crate::state;
    let detached = step.checkout == Checkout::Detached;
    // A run in a detached checkout reads the change afresh, never another run's conversation.
    let shared = matches!(agent.session, Session::Shared) && !detached;
    // With `freshAfterIdle`, another task may have started a newer shared session while this one slept.
    let own = match (&turn, agent.fresh_after_idle) {
        (None, Some(_)) if shared => state::own_shared(db, task, name)?,
        _ => None,
    };
    // A session of another harness cannot be resumed, so the task takes the shared path instead.
    let codex = matches!(agent.harness, Harness::Codex);
    let own = match own {
        Some(session) if state::thread(db, &session)?.is_some() == codex => Some(session),
        _ => None,
    };
    let resumed = match turn {
        Some(resume) => resume,
        None if detached => None,
        None if own.is_some() => own.clone(),
        None if shared => state::shared(db, name)?,
        None => state::resumable(db, task, name)?,
    };
    let changed = match &resumed {
        Some(session) if shared => changed(session)?,
        _ => None,
    };
    let idle = match (&resumed, agent.fresh_after_idle) {
        (Some(session), Some(after)) if shared && own.is_none() => {
            state::idle_past(db, session, after)?
        }
        _ => false,
    };
    let fresh = idle || (changed.is_some() && agent.on_change == OnChange::Fresh);
    Ok((resumed.filter(|_| !fresh), changed))
}

/// What `harness` resumes for the `resumed` session: a Codex thread or a Claude session, none when
/// the session belongs to the other harness.
pub(crate) fn resume_of(
    db: &Connection,
    resumed: Option<&str>,
    harness: &Harness,
) -> rusqlite::Result<Option<String>> {
    Ok(match (resumed, harness) {
        (Some(session), Harness::Codex) => crate::state::thread(db, session)?,
        (Some(session), Harness::ClaudeCode | Harness::ClaudeCloud) => {
            crate::state::thread(db, session)?
                .is_none()
                .then(|| session.to_owned())
        }
        (None, _) => None,
    })
}

/// The account of the Claude session a run of agent `name` at `step` resumes, when it resumes one,
/// or of the cloud session a feedback round reuses: the queue gates its start on that account
/// alone. A changed definition is taken as unchanged, so a run that starts afresh for it finds out
/// at its start, which checks its account again.
pub(crate) fn session_account(
    db: &Connection,
    task: i64,
    step: &Step,
    (name, agent): (&str, &Agent),
) -> rusqlite::Result<Option<String>> {
    if matches!(agent.harness, Harness::ClaudeCloud) {
        return match crate::cloud::reused(db, task, &step.id, name)? {
            Some(thread) => crate::state::thread_account(db, &thread).map(Some),
            None => Ok(None),
        };
    }
    if !matches!(agent.harness, Harness::ClaudeCode) {
        return Ok(None);
    }
    let turn = match &step.debate {
        Some(_) => Some(crate::debate::resumes(db, task, step, name)?),
        None => None,
    };
    let (resumed, _) = resumed(db, task, step, (name, agent), turn, |_| Ok(None))?;
    match resume_of(db, resumed.as_deref(), &agent.harness)? {
        Some(session) => crate::state::session_account(db, &session).map(Some),
        None => Ok(None),
    }
}

/// The desk's lines for each lane and trigger whose `max_running` holds a waiting task now.
pub(crate) fn desk_lines(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut lines = Vec::new();
    for kind in ["lane", "trigger"] {
        let prefix = format!("waits for its {kind}: ");
        let mut statement = db.prepare(&format!(
            // SQLite takes the bare `reason` from the row whose running count is largest, so
            // `10 of 10` wins over `9 of 9`.
            "SELECT {kind}, substr(reason, length(?1) + 1), count(*),
               max(CAST(substr(reason, length(?1) + 1) AS INTEGER)) FROM tasks
             WHERE state IN ('queued', 'ready') AND substr(reason, 1, length(?1)) = ?1
             GROUP BY {kind} ORDER BY {kind}"
        ))?;
        let rows = statement.query_map([&prefix], |row| {
            let (name, running, count) = (
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            );
            let waiting = if count == 1 {
                "1 task waits".to_owned()
            } else {
                format!("{count} tasks wait")
            };
            Ok(format!(
                "{kind} {name} at max_running: {running}; {waiting}"
            ))
        })?;
        lines.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    #[test]
    fn a_desk_line_shows_the_largest_running_count_by_number() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE tasks (lane TEXT, trigger TEXT, state TEXT, reason TEXT);
             INSERT INTO tasks VALUES
               ('a/x', 'cli', 'queued', 'waits for its lane: 9 of 9 running'),
               ('a/x', 'cli', 'ready', 'waits for its lane: 10 of 10 running');",
        )
        .unwrap();

        assert_eq!(
            super::desk_lines(&db).unwrap(),
            ["lane a/x at max_running: 10 of 10 running; 2 tasks wait"]
        );
    }
}
