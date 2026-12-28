//! Whose turn it is on a task or a desk item: a person, an agent, this factory's room, the world
//! outside Priory, or nobody. See `docs/design/whose-turn.md`.

use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Who acts next, first wins: `you` over `agent` over `world` over `room`, and `nobody` last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Party {
    You,
    Agent,
    World,
    Room,
    Nobody,
}

/// The kind of row a turn comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Ask,
    Hold,
    Wait,
    Run,
    Queue,
    Claim,
    Lease,
    End,
    Item,
}

/// The row a turn comes from: its kind, its id, and the other task whose party it copied.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct On {
    pub kind: Source,
    pub id: Option<i64>,
    pub task: Option<i64>,
}

/// One task's or desk item's turn.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Turn {
    pub party: Party,
    pub since: Option<String>,
    pub why: String,
    pub on: On,
}

/// How a failed recipe's reason starts the lines of output it ends with, which a `why` leaves out.
const OUTPUT: &str = " Its output ended with:";

/// The most characters a `why` holds.
pub const WHY_CHARS: usize = 200;

/// The task states the turn has a rule for.
pub const STATES: [&str; 9] = [
    "queued", "ready", "running", "asleep", "held", "blocked", "failed", "done", "dropped",
];

/// The desk item kinds the turn has a rule for.
pub const DESK_KINDS: [&str; 24] = [
    "ask", "delivery", "blocked", "failed", "prompt", "command", "held", "batch", "sweep",
    "memory", "memories", "pattern", "stall", "jam", "report", "retired", "todo", "base", "claim",
    "comment", "queue", "worktree", "review", "unrouted",
];

impl Turn {
    fn new(party: Party, since: Option<&str>, why: &str, kind: Source, id: Option<i64>) -> Turn {
        Turn {
            party,
            since: since.map(str::to_owned),
            why: clip(why),
            on: On {
                kind,
                id,
                task: None,
            },
        }
    }

    fn json(&self) -> Value {
        serde_json::to_value(self).expect("a turn serializes")
    }
}

/// `text`'s first line, cut to [`WHY_CHARS`] characters with an ellipsis.
pub fn clip(text: &str) -> String {
    let text = text.split(OUTPUT).next().unwrap_or_default();
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim();
    cut(line, WHY_CHARS)
}

/// `line` cut to `chars` characters, the last an ellipsis when it is cut.
fn cut(line: &str, chars: usize) -> String {
    if line.chars().count() <= chars {
        return line.to_owned();
    }
    let kept: String = line.chars().take(chars.saturating_sub(1)).collect();
    format!("{}\u{2026}", kept.trim_end())
}

/// Why a turn could not be given: a state, a hold or a reason no rule covers.
#[derive(Debug, PartialEq)]
pub struct Unruled(pub String);

/// The party a queued task's reason gives, in the order the start checks run, or none when no
/// rule covers it.
pub fn queue_party(reason: &str) -> Option<Party> {
    const RULES: [(&str, Option<&str>, Party); 36] = [
        ("waits: priory is paused", None, Party::You),
        ("a person holds ", None, Party::You),
        ("waits: spend cap", None, Party::You),
        ("waits: review limit", None, Party::You),
        ("waits: rollout window", None, Party::You),
        ("waits: abbot ", Some("a person answers"), Party::You),
        ("waits: abbot ", None, Party::Room),
        ("waits: project ", None, Party::Room),
        ("waits: usage cap", None, Party::Room),
        ("waits for workflow ", None, Party::You),
        ("no runner accepts it", None, Party::Room),
        ("waits for a runner to claim it", None, Party::Room),
        ("waits for its claim to reach the log", None, Party::World),
        ("waits for agent ", None, Party::Agent),
        ("waits for its lane: ", None, Party::Room),
        ("waits for its trigger: ", None, Party::Room),
        ("waits to start a cloud session again", None, Party::Room),
        ("waits to check its worktree again", None, Party::Room),
        ("waits for a cloud run to end", None, Party::Room),
        (
            "waits for another cloud session to start",
            None,
            Party::Room,
        ),
        ("waits for room", None, Party::Room),
        ("waits behind task ", None, Party::Room),
        ("stopped for task ", None, Party::Room),
        ("waits for tmux to answer", None, Party::Room),
        ("checks its connectors", None, Party::Room),
        ("waits to add its worktree back: ", None, Party::Room),
        ("waits to fetch ", None, Party::World),
        ("waits for ", Some(" to turn green: "), Party::World),
        ("first in the queue", None, Party::Room),
        ("queue position ", None, Party::Room),
        ("starts when a runner has room", None, Party::Room),
        ("behind ", None, Party::Room),
        ("waits in the queue", None, Party::Room),
        ("runs its ", None, Party::Agent),
        ("makes its ", None, Party::Room),
        ("runner ", Some("'s filter "), Party::Room),
    ];
    RULES
        .iter()
        .find(|(prefix, has, _)| {
            reason.starts_with(prefix) && has.is_none_or(|has| reason.contains(has))
        })
        .map(|(_, _, party)| *party)
}

/// The party a desk item of `kind` with no task of its own gives, or none when no rule covers it.
/// Items about a task or an ask take that one's turn instead.
pub fn desk_party(kind: &str) -> Option<Party> {
    match kind {
        "delivery" | "prompt" | "command" | "sweep" | "memory" | "memories" | "pattern"
        | "report" | "retired" | "todo" | "comment" | "worktree" | "review" | "ask"
        | "unrouted" => Some(Party::You),
        "base" | "claim" => Some(Party::World),
        "stall" | "jam" | "queue" => Some(Party::Room),
        "blocked" | "failed" | "held" | "batch" => Some(Party::You),
        _ => None,
    }
}

struct Task {
    key: String,
    state: String,
    step: String,
    reason: Option<String>,
    changed: Option<String>,
    lane: Option<String>,
    band: Option<String>,
    /// Where the start pass reaches it, read only for a queued task with no reason of its own.
    start: Option<Start>,
}

/// A queued task's place in the start pass: first, or behind the task before it, with that task's band.
enum Start {
    First,
    Behind { key: String, band: Option<String> },
}

struct Ask {
    id: i64,
    task: Option<i64>,
    question: String,
    since: String,
    routed: Option<String>,
    only_a_person: bool,
    autopilot_left: bool,
    autopilot_seen: bool,
    weighed: bool,
}

struct Hold {
    id: i64,
    kind: String,
    reason: String,
    until: Option<String>,
    target: Option<i64>,
    resource: Option<String>,
    created: String,
    ask: Option<i64>,
    environment: Option<String>,
    met: bool,
}

struct Wait {
    id: i64,
    kind: String,
    resource: Option<String>,
    until: Option<String>,
    target: Option<i64>,
    created: String,
}

struct Run {
    id: i64,
    step: String,
    started: String,
}

/// What the turns of a set of tasks are read from, in a fixed number of queries.
pub struct Facts {
    now: Timestamp,
    tasks: BTreeMap<i64, Task>,
    asks: BTreeMap<i64, Vec<Ask>>,
    outside: BTreeMap<String, Ask>,
    holds: BTreeMap<i64, Vec<Hold>>,
    waits: BTreeMap<i64, Vec<Wait>>,
    runs: BTreeMap<i64, Run>,
    ends: BTreeMap<i64, String>,
    merged: BTreeMap<i64, String>,
    autopilot: Option<Vec<String>>,
    pause: Option<String>,
    stuck: BTreeMap<i64, Vec<(String, String)>>,
}

/// What holds a run for a person, by task: its since and why.
pub(crate) const STUCK: &str = "SELECT runs.task, run_dialogs.since, CASE WHEN run_dialogs.unread
                 THEN 'tmux cannot read the agent''s pane, so no prompt is typed'
                 ELSE 'a dialog on the agent''s pane holds its prompt back' END
             FROM run_dialogs JOIN runs ON runs.id = run_dialogs.run AND runs.ended IS NULL
             WHERE julianday(run_dialogs.since) <= julianday('now', '-30 seconds')
             UNION ALL
             SELECT outbox.task, outbox.attempted, 'a prompt was typed but never confirmed'
             FROM outbox JOIN tasks ON tasks.id = outbox.task
             LEFT JOIN runs ON runs.id = outbox.run
             WHERE outbox.state = 'uncertain' AND tasks.state NOT IN ('done', 'failed', 'dropped')
               AND outbox.id NOT IN (SELECT outbox FROM outbox_resent)
               AND NOT (runs.ended IS NOT NULL AND (tasks.step IS NOT runs.step
                 OR EXISTS (SELECT 1 FROM outbox AS later WHERE later.task = outbox.task
                   AND later.id > outbox.id AND later.state = 'confirmed')))
             UNION ALL
             SELECT actions.task, actions.ended,
               'Priory stopped while an answer''s command ran: check its target'
             FROM actions JOIN tasks ON tasks.id = actions.task
             WHERE actions.action = 'answer' AND actions.status = 'uncertain'
               AND tasks.state NOT IN ('done', 'failed', 'dropped')";

impl Facts {
    /// Reads the open asks, holds and waits, the live runs, and tasks `ids` with the tasks their
    /// holds and waits name. It reads no `inbox`.
    pub fn read(db: &Connection, ids: &[i64], now: Timestamp) -> rusqlite::Result<Facts> {
        Facts::read_placed(db, ids, now, true)
    }

    /// `read`, where `placed` says whether a queued task with no reason may name the task ahead.
    /// Without it, that task says `waits in the queue`, and no sort of the queue runs.
    fn read_placed(
        db: &Connection,
        ids: &[i64],
        now: Timestamp,
        placed: bool,
    ) -> rusqlite::Result<Facts> {
        let mut facts = Facts {
            now,
            tasks: BTreeMap::new(),
            asks: BTreeMap::new(),
            outside: BTreeMap::new(),
            holds: BTreeMap::new(),
            waits: BTreeMap::new(),
            runs: BTreeMap::new(),
            ends: BTreeMap::new(),
            merged: BTreeMap::new(),
            autopilot: None,
            pause: None,
            stuck: BTreeMap::new(),
        };
        facts.read_asks(db)?;
        facts.read_holds(db)?;
        facts.read_waits(db)?;
        facts.read_runs(db)?;
        facts.read_stuck(db)?;
        facts.pause = db
            .query_row("SELECT since FROM pause", [], |row| row.get(0))
            .optional()?;
        let mut wanted: BTreeSet<i64> = ids.iter().copied().collect();
        let targets = facts
            .holds
            .values()
            .flatten()
            .filter_map(|hold| hold.target);
        let targets = targets.chain(
            facts
                .waits
                .values()
                .flatten()
                .filter_map(|wait| wait.target),
        );
        let named: Vec<i64> = targets.collect();
        wanted.extend(named);
        let ids_json = json!(wanted.into_iter().collect::<Vec<_>>()).to_string();
        facts.read_tasks(db, &ids_json)?;
        // Only a queued task with no reason of its own names the task ahead of it, and sorting the
        // queue costs more than every other read here, so it runs only for one.
        let unplaced = ids.iter().filter_map(|id| facts.tasks.get(id)).any(|task| {
            task.state == "queued" && task.reason.as_deref().unwrap_or_default().is_empty()
        });
        if placed && unplaced {
            facts.read_starts(db)?;
        }
        facts.autopilot = db
            .query_row(
                "SELECT lanes FROM autopilot_windows
                 WHERE ended IS NULL AND until > strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
                 ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .map(|lanes| Some(serde_json::from_str(&lanes).unwrap_or_default()))
            .or_else(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                error => Err(error),
            })?;
        Ok(facts)
    }

    fn read_asks(&mut self, db: &Connection) -> rusqlite::Result<()> {
        let mut statement = db.prepare_cached(&format!(
            "SELECT asks.id, asks.name, asks.task, asks.question, asks.routed,
               coalesce((SELECT created FROM ask_revisions AS revised WHERE revised.ask = asks.id
                 AND revised.revision = asks.revision AND asks.revision > 1), asks.created),
               EXISTS (SELECT 1 FROM ask_reviews WHERE ask_reviews.ask = asks.id) OR {irreversible},
               EXISTS (SELECT 1 FROM autopilot_asks AS noted WHERE noted.ask = asks.id
                 AND noted.revision = asks.revision AND noted.verdict = 'left'),
               EXISTS (SELECT 1 FROM autopilot_asks AS noted WHERE noted.ask = asks.id
                 AND noted.revision = asks.revision),
               EXISTS (SELECT 1 FROM ask_weighs WHERE ask_weighs.ask = asks.id)
             FROM asks LEFT JOIN tasks ON tasks.id = asks.task
             WHERE asks.answer IS NULL AND asks.withdrawn IS NULL ORDER BY asks.id",
            irreversible = crate::listing::IRREVERSIBLE
        ))?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, Option<String>>(1)?,
                Ask {
                    id: row.get(0)?,
                    task: row.get(2)?,
                    question: row.get(3)?,
                    routed: row.get(4)?,
                    since: row.get(5)?,
                    only_a_person: row.get(6)?,
                    autopilot_left: row.get(7)?,
                    autopilot_seen: row.get(8)?,
                    weighed: row.get(9)?,
                },
            ))
        })?;
        for row in rows {
            let (name, ask) = row?;
            match (ask.task, name) {
                (Some(task), _) => self.asks.entry(task).or_default().push(ask),
                (None, name) => {
                    self.outside
                        .insert(name.unwrap_or_else(|| ask.id.to_string()), ask);
                }
            }
        }
        Ok(())
    }

    fn read_holds(&mut self, db: &Connection) -> rusqlite::Result<()> {
        let mut statement = db.prepare_cached(
            "SELECT holds.id, holds.task, holds.kind, holds.reason, holds.until, holds.target,
               holds.resource, holds.created,
               (SELECT asks.id FROM asks WHERE asks.id = holds.ask AND asks.answer IS NULL
                 AND asks.withdrawn IS NULL),
               deploy_holds.environment, holds.met IS NOT NULL
             FROM holds LEFT JOIN deploy_holds ON deploy_holds.hold = holds.id
             WHERE holds.released IS NULL ORDER BY holds.met IS NOT NULL, holds.id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(1)?,
                Hold {
                    id: row.get(0)?,
                    kind: row.get(2)?,
                    reason: row.get(3)?,
                    until: row.get(4)?,
                    target: row.get(5)?,
                    resource: row.get(6)?,
                    created: row.get(7)?,
                    ask: row.get(8)?,
                    environment: row.get(9)?,
                    met: row.get(10)?,
                },
            ))
        })?;
        for row in rows {
            let (task, hold) = row?;
            self.holds.entry(task).or_default().push(hold);
        }
        Ok(())
    }

    fn read_waits(&mut self, db: &Connection) -> rusqlite::Result<()> {
        let mut statement = db.prepare_cached(
            "SELECT id, task, kind, resource, until, target, created FROM waits
             WHERE fired IS NULL AND withdrawn IS NULL ORDER BY id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(1)?,
                Wait {
                    id: row.get(0)?,
                    kind: row.get(2)?,
                    resource: row.get(3)?,
                    until: row.get(4)?,
                    target: row.get(5)?,
                    created: row.get(6)?,
                },
            ))
        })?;
        for row in rows {
            let (task, wait) = row?;
            self.waits.entry(task).or_default().push(wait);
        }
        Ok(())
    }

    fn read_runs(&mut self, db: &Connection) -> rusqlite::Result<()> {
        let mut statement = db.prepare_cached(
            "SELECT task, id, step, started FROM runs WHERE ended IS NULL ORDER BY id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                Run {
                    id: row.get(1)?,
                    step: row.get(2)?,
                    started: row.get(3)?,
                },
            ))
        })?;
        for row in rows {
            let (task, run) = row?;
            self.runs.insert(task, run);
        }
        Ok(())
    }

    /// What holds a run for a person: a dialog on its pane, a prompt typed but never confirmed,
    /// or an answer's command that Priory stopped in, as the desk lists them.
    fn read_stuck(&mut self, db: &Connection) -> rusqlite::Result<()> {
        let mut statement = db.prepare_cached(STUCK)?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (task, since, why) = row?;
            self.stuck.entry(task).or_default().push((since, why));
        }
        Ok(())
    }

    fn read_tasks(&mut self, db: &Connection, ids: &str) -> rusqlite::Result<()> {
        let mut statement = db.prepare_cached(
            "SELECT id, key, state, step, reason, changed, lane,
               CASE WHEN state IN ('done', 'failed', 'dropped') THEN
                 (SELECT max(ended) FROM task_ends WHERE task_ends.task = tasks.id) END,
               CASE WHEN state = 'done' THEN (SELECT resource FROM pull_requests
                 WHERE pull_requests.task = tasks.id AND pull_requests.state = 'merged'
                 ORDER BY created DESC LIMIT 1) END,
               band
             FROM tasks WHERE id IN (SELECT value FROM json_each(?1))",
        )?;
        let rows = statement.query_map(params![ids], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                Task {
                    key: row.get(1)?,
                    state: row.get(2)?,
                    step: row.get(3)?,
                    reason: row.get(4)?,
                    changed: row.get(5)?,
                    lane: row.get(6)?,
                    band: row.get(9)?,
                    start: None,
                },
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
            ))
        })?;
        for row in rows {
            let (id, task, ended, merged) = row?;
            self.tasks.insert(id, task);
            if let Some(ended) = ended {
                self.ends.insert(id, ended);
            }
            if let Some(merged) = merged {
                self.merged.insert(id, merged);
            }
        }
        Ok(())
    }

    /// Where the start pass reaches each queued task it would consider: in start order, past the
    /// tasks it skips, as `state::admission` reads them: a breaker's ask's task, a task with an
    /// unreleased hold, and one whose worktree runs a recipe.
    fn read_starts(&mut self, db: &Connection) -> rusqlite::Result<()> {
        // One sort, walked here: a window function in SQLite evaluates the start order once each.
        let mut statement = db.prepare_cached(&format!(
            "SELECT id, key, band FROM tasks
             WHERE state IN ('queued', 'ready') AND source IS NOT '{host}'
               AND NOT EXISTS (SELECT 1 FROM holds WHERE holds.task = tasks.id
                 AND holds.released IS NULL)
               AND NOT EXISTS (SELECT 1 FROM recipes WHERE recipes.task = tasks.id
                 AND recipes.ended IS NULL
                 AND (recipes.started IS NOT NULL OR recipes.moment = 'teardown'))
             ORDER BY {order}",
            host = crate::abbots::caps::HOST,
            order = crate::state::START_ORDER
        ))?;
        let mut rows = statement.query([])?;
        let mut before: Option<(String, Option<String>)> = None;
        while let Some(row) = rows.next()? {
            let (id, key, band): (i64, String, Option<String>) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            if let Some(task) = self.tasks.get_mut(&id) {
                task.start = Some(match before.take() {
                    Some((key, band)) => Start::Behind { key, band },
                    None => Start::First,
                });
            }
            before = Some((key, band));
        }
        Ok(())
    }

    /// Task `id`'s turn.
    pub fn task(&self, id: i64) -> Result<Turn, Unruled> {
        self.turn(id, true)
    }

    fn turn(&self, id: i64, follow: bool) -> Result<Turn, Unruled> {
        let Some(task) = self.tasks.get(&id) else {
            return Err(Unruled(format!("task {id} is not in the state")));
        };
        let since = task.changed.as_deref();
        let ended = self.ends.get(&id).map(String::as_str).or(since);
        let mut found = match task.state.as_str() {
            "done" => {
                let why = match self.merged.get(&id) {
                    Some(merged) => format!("done: {} merged", resource(merged)),
                    None => "done".to_owned(),
                };
                return Ok(Turn::new(Party::Nobody, ended, &why, Source::End, None));
            }
            "dropped" => {
                let why = match task.reason.as_deref().map(first_line) {
                    Some(reason) if reason.starts_with("dropped") => reason.to_owned(),
                    Some(reason) if !reason.is_empty() => format!("dropped: {reason}"),
                    _ => "dropped".to_owned(),
                };
                return Ok(Turn::new(Party::Nobody, ended, &why, Source::End, None));
            }
            "failed" => {
                let reason = task.reason.as_deref().map(first_line).unwrap_or("failed");
                let why = format!("failed at {}: {reason}", task.step);
                return Ok(Turn::new(Party::You, ended, &why, Source::End, None));
            }
            "queued" | "ready" => vec![self.queued(task)],
            "running" => vec![match self.runs.get(&id) {
                Some(run) => {
                    let elapsed = span(&run.started, self.now);
                    let why = format!("{}, run {}, {elapsed}", run.step, run.id);
                    Turn::new(
                        Party::Agent,
                        Some(&run.started),
                        &why,
                        Source::Run,
                        Some(run.id),
                    )
                }
                None => {
                    let why = format!("runs its {} step", task.step);
                    Turn::new(Party::Agent, since, &why, Source::Run, None)
                }
            }],
            "blocked" => {
                let why = task.reason.as_deref().map(first_line).unwrap_or("blocked");
                vec![Turn::new(Party::You, since, why, Source::End, None)]
            }
            "asleep" | "held" => vec![],
            state => return Err(Unruled(format!("task {id} is in state {state}"))),
        };
        for (at, why) in self.stuck.get(&id).into_iter().flatten() {
            found.push(Turn::new(Party::You, Some(at), why, Source::Run, None));
        }
        for ask in self.asks.get(&id).into_iter().flatten() {
            found.push(self.ask(ask, task.lane.as_deref()));
        }
        if task.state != "running" {
            let holds = self.holds.get(&id).map(Vec::as_slice).unwrap_or_default();
            let unmet = holds.iter().any(|hold| !hold.met);
            for hold in holds.iter().filter(|hold| !unmet || !hold.met) {
                found.push(self.hold(hold, follow)?);
            }
        }
        for wait in self.waits.get(&id).into_iter().flatten() {
            found.push(self.wait(wait, follow)?);
        }
        found.sort_by(|a, b| (a.party, &a.since).cmp(&(b.party, &b.since)));
        // A task asleep or held on nothing open waits on a person to look at it.
        Ok(found.into_iter().next().unwrap_or_else(|| {
            let why = format!("{} with nothing to wake it", task.state);
            Turn::new(Party::You, since, &why, Source::End, None)
        }))
    }

    fn queued(&self, task: &Task) -> Turn {
        let mut since = task.changed.as_deref();
        let reason = match (task.reason.as_deref(), task.state.as_str(), &task.start) {
            (Some(reason), _, _) if !reason.is_empty() => reason.to_owned(),
            (_, "ready", _) => "woken, waits to run".to_owned(),
            (_, _, Some(Start::Behind { key, band })) if *band != task.band => format!(
                "behind {}, band {}",
                label(key),
                band.as_deref().unwrap_or("none")
            ),
            (_, _, Some(Start::Behind { key, .. })) => format!("behind {}", label(key)),
            (_, _, Some(Start::First)) => "starts when a runner has room".to_owned(),
            _ => "waits in the queue".to_owned(),
        };
        if task.state == "ready" && reason == "woken, waits to run" {
            return Turn::new(Party::Room, since, &reason, Source::Queue, None);
        }
        if reason.starts_with("waits: priory is paused") {
            since = self.pause.as_deref().or(since);
        }
        // A reason no rule covers still waits for the queue to move it.
        let party = queue_party(&reason).unwrap_or(Party::Room);
        Turn::new(party, since, &reason, Source::Queue, None)
    }

    fn ask(&self, ask: &Ask, lane: Option<&str>) -> Turn {
        let question = first_line(&ask.question);
        let covered = self.autopilot.as_ref().is_some_and(|lanes| {
            lanes.is_empty() || lane.is_some_and(|lane| lanes.iter().any(|on| on == lane))
        });
        let (party, why) = match &ask.routed {
            _ if ask.weighed => (Party::Agent, format!("a model weighs it: {question}")),
            _ if ask.only_a_person => (Party::You, question.to_owned()),
            Some(lead) => (Party::Agent, format!("with lead {lead}: {question}")),
            None if ask.autopilot_left => (Party::You, question.to_owned()),
            None if covered && !ask.autopilot_seen && ask.task.is_some() => {
                (Party::Agent, format!("autopilot answers it: {question}"))
            }
            None => (Party::You, question.to_owned()),
        };
        Turn::new(party, Some(&ask.since), &why, Source::Ask, Some(ask.id))
    }

    fn hold(&self, hold: &Hold, follow: bool) -> Result<Turn, Unruled> {
        let named = hold.resource.as_deref().map(resource).unwrap_or_default();
        let key = |target: Option<i64>| match target.and_then(|id| self.tasks.get(&id)) {
            Some(task) => task.key.clone(),
            None => hold
                .resource
                .as_deref()
                .map(resource)
                .unwrap_or("another task")
                .to_owned(),
        };
        let since = Some(hold.created.as_str());
        let made = |party, why: &str| Ok(Turn::new(party, since, why, Source::Hold, Some(hold.id)));
        let ask = hold
            .ask
            .and_then(|id| self.asks.values().flatten().find(|ask| ask.id == id));
        if let Some(ask) = ask {
            let since = later(Some(&hold.created), Some(&ask.since));
            let why = first_line(&ask.question);
            return Ok(Turn::new(Party::You, since, why, Source::Ask, Some(ask.id)));
        }
        if hold.ask.is_some() {
            return made(Party::You, &format!("held: {}", hold.reason));
        }
        // A condition hold keeps why a person or a workflow held it beside what it waits for. A
        // reason that only repeats the kind, as a parked hold's does, says nothing more. The reason
        // is cut first, so the condition is never cut away.
        let held = |condition: String| match first_line(&hold.reason) {
            "" => condition,
            reason if reason == hold.kind => condition,
            reason => {
                let room = WHY_CHARS.saturating_sub("held: , ".len() + condition.chars().count());
                format!("held: {}, {condition}", cut(reason, room))
            }
        };
        if let Some(environment) = &hold.environment {
            return made(
                Party::World,
                &held(format!("waits for its commit to be live in {environment}")),
            );
        }
        match hold.kind.as_str() {
            "person" => made(Party::You, &format!("held: {}", hold.reason)),
            "time" => made(
                Party::World,
                &held(format!(
                    "until {}",
                    hold.until.as_deref().unwrap_or_default()
                )),
            ),
            "merge" => made(Party::World, &held(format!("waits for {named} to merge"))),
            "blockers" => made(
                Party::World,
                &held(format!("waits for {named} to have no open blocker")),
            ),
            "issue" => made(Party::World, &held(format!("waits for {named} to be Done"))),
            "parked" => made(
                Party::World,
                &held(format!("parked on {named}: a comment or review wakes it")),
            ),
            "task" | "merged" | "waiting" => {
                let why = match hold.kind.as_str() {
                    "task" => format!("waits for task {} to end", key(hold.target)),
                    "merged" => format!("waits for {}'s pull requests to merge", key(hold.target)),
                    _ => format!("waits for {} to wait on its pull request", key(hold.target)),
                };
                let mut turn =
                    Turn::new(Party::World, since, &held(why), Source::Hold, Some(hold.id));
                self.copy(&mut turn, hold.target, follow);
                Ok(turn)
            }
            kind => Err(Unruled(format!("no rule for the hold kind {kind}"))),
        }
    }

    fn wait(&self, wait: &Wait, follow: bool) -> Result<Turn, Unruled> {
        let on = wait.resource.as_deref().map(resource).unwrap_or_default();
        let since = Some(wait.created.as_str());
        let (party, why) = match wait.kind.as_str() {
            "pull_request" => (Party::World, format!("waits on {on}")),
            "checks" => (Party::World, format!("waits on CI of {on}")),
            "review" => (Party::World, format!("waits for a review on {on}")),
            "time" => (
                Party::World,
                format!("sleeps until {}", wait.until.as_deref().unwrap_or_default()),
            ),
            "linear_comment" | "slack_reply" => {
                (Party::World, format!("waits for a reply on {on}"))
            }
            "linear_state" => (Party::World, format!("waits for {on} to change state")),
            "disk" => (Party::Room, "waits for disk space".to_owned()),
            "task" => {
                let key = wait
                    .target
                    .and_then(|id| self.tasks.get(&id))
                    .map_or_else(|| "another task".to_owned(), |task| task.key.clone());
                let why = format!("waits for task {key}");
                let mut turn = Turn::new(Party::World, since, &why, Source::Wait, Some(wait.id));
                self.copy(&mut turn, wait.target, follow);
                return Ok(turn);
            }
            kind => return Err(Unruled(format!("no rule for the wait kind {kind}"))),
        };
        Ok(Turn::new(party, since, &why, Source::Wait, Some(wait.id)))
    }

    /// Gives `turn` the party of task `target`, one step deep: when that task itself waits on a
    /// task, or it ended, the turn stays `world`, so a cycle of holds cannot loop.
    fn copy(&self, turn: &mut Turn, target: Option<i64>, follow: bool) {
        turn.on.task = target;
        let Some(target) = target.filter(|_| follow) else {
            return;
        };
        let Ok(other) = self.turn(target, false) else {
            return;
        };
        if other.on.task.is_none() && other.party != Party::Nobody {
            turn.party = other.party;
            turn.since = later(turn.since.as_deref(), other.since.as_deref()).map(str::to_owned);
        }
    }

    /// The turn of an open ask with no task, by its `id` or `name`.
    fn outside(&self, id: &Value) -> Option<Turn> {
        let key = match id {
            Value::String(name) => name.clone(),
            id => id.to_string(),
        };
        let ask = self.outside.get(&key)?;
        Some(self.ask(ask, None))
    }

    fn task_ask(&self, task: i64, id: &Value) -> Option<Turn> {
        let lane = self.tasks.get(&task).and_then(|task| task.lane.as_deref());
        self.asks
            .get(&task)?
            .iter()
            .find(|ask| id.as_i64() == Some(ask.id))
            .map(|ask| self.ask(ask, lane))
    }
}

/// The later of two times, either of which may be missing.
fn later<'t>(a: Option<&'t str>, b: Option<&'t str>) -> Option<&'t str> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if b > a { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// A key as a sentence names it: without a tracker's or the CLI's scheme, and a schedule's firing
/// by its trigger, so `schedule:bonjour@2026-12-25T06:00:00Z` reads `bonjour`.
pub(crate) fn label(key: &str) -> &str {
    if let Some(firing) = key.strip_prefix("schedule:") {
        return firing
            .split_once('@')
            .map_or(firing, |(trigger, _)| trigger);
    }
    ["linear:", "github:", "slack:", "cli:"]
        .iter()
        .find_map(|scheme| key.strip_prefix(scheme))
        .unwrap_or(key)
}

/// A resource as a person reads it, without its source: `owner/name#12`, `ENG-7`.
fn resource(text: &str) -> &str {
    text.split_once(':').map_or(text, |(_, rest)| rest)
}

fn first_line(text: &str) -> &str {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim()
}

/// How long ago `at` was at `now`, in its largest whole unit: `45 s`, `3 min`, `2 h`, `4 d`.
pub(crate) fn span(at: &str, now: Timestamp) -> String {
    let seconds = at
        .parse::<Timestamp>()
        .map_or(0, |at| now.duration_since(at).as_secs().max(0));
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3_600 => format!("{} min", seconds / 60),
        3_600..86_400 => format!("{} h", seconds / 3_600),
        _ => format!("{} d", seconds / 86_400),
    }
}

/// The time the listings read `now` at: `PRIORY_NOW` when set.
fn now() -> Timestamp {
    priory_intake::intake::now().unwrap_or_else(|_| Timestamp::now())
}

/// The turn a row with no rule gets in a listing: a person's, saying why, so it shows.
fn unruled(Unruled(why): Unruled) -> Value {
    Turn::new(
        Party::You,
        None,
        &format!("no rule gives its turn: {why}"),
        Source::End,
        None,
    )
    .json()
}

mod desk;
mod remote;

pub use desk::attach_desk;
#[cfg(test)]
use desk::{Reports, desk_turn};
#[cfg(test)]
use remote::{Leases, remote};
pub use remote::{attach, attach_lists, attach_unplaced};

#[cfg(test)]
mod tests;
