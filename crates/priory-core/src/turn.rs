//! Whose turn it is on a task or a desk item: a person, an agent, this factory's room, the world
//! outside Priory, or nobody. See `docs/design/whose-turn.md`.

use jiff::Timestamp;
use rusqlite::{Connection, params};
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

/// The most characters a `why` holds.
pub const WHY_CHARS: usize = 200;

/// The task states the turn has a rule for.
pub const STATES: [&str; 9] = [
    "queued", "ready", "running", "asleep", "held", "blocked", "failed", "done", "dropped",
];

/// The desk item kinds the turn has a rule for.
pub const DESK_KINDS: [&str; 22] = [
    "ask", "delivery", "blocked", "failed", "prompt", "command", "held", "batch", "sweep",
    "memory", "memories", "pattern", "stall", "jam", "report", "retired", "todo", "base",
    "comment", "queue", "worktree", "review",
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
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim();
    if line.chars().count() <= WHY_CHARS {
        return line.to_owned();
    }
    let cut: String = line.chars().take(WHY_CHARS - 1).collect();
    format!("{}\u{2026}", cut.trim_end())
}

/// Why a turn could not be given: a state, a hold or a reason no rule covers.
#[derive(Debug, PartialEq)]
pub struct Unruled(pub String);

/// The party a queued task's reason gives, in the order the start checks run, or none when no
/// rule covers it.
pub fn queue_party(reason: &str) -> Option<Party> {
    const RULES: [(&str, Option<&str>, Party); 31] = [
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
        ("waits in the queue", None, Party::Room),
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
        | "report" | "retired" | "todo" | "comment" | "worktree" | "review" | "ask" => {
            Some(Party::You)
        }
        "base" => Some(Party::World),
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
}

impl Facts {
    /// Reads the open asks, holds and waits, the live runs, and tasks `ids` with the tasks their
    /// holds and waits name. It reads no `inbox`.
    pub fn read(db: &Connection, ids: &[i64], now: Timestamp) -> rusqlite::Result<Facts> {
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
        };
        facts.read_asks(db)?;
        facts.read_holds(db)?;
        facts.read_waits(db)?;
        facts.read_runs(db)?;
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
        let ids = json!(wanted.into_iter().collect::<Vec<_>>()).to_string();
        facts.read_tasks(db, &ids)?;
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
                 AND noted.revision = asks.revision)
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

    fn read_tasks(&mut self, db: &Connection, ids: &str) -> rusqlite::Result<()> {
        let mut statement = db.prepare_cached(
            "SELECT id, key, state, step, reason, changed, lane,
               CASE WHEN state IN ('done', 'failed', 'dropped') THEN
                 (SELECT max(ended) FROM task_ends WHERE task_ends.task = tasks.id) END,
               CASE WHEN state = 'done' THEN (SELECT resource FROM pull_requests
                 WHERE pull_requests.task = tasks.id AND pull_requests.state = 'merged'
                 ORDER BY created DESC LIMIT 1) END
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

    /// Task `id`'s turn. `position` is its place in the start order, when it has one.
    pub fn task(&self, id: i64, position: Option<i64>) -> Result<Turn, Unruled> {
        self.turn(id, position, true)
    }

    fn turn(&self, id: i64, position: Option<i64>, follow: bool) -> Result<Turn, Unruled> {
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
                return Ok(Turn::new(
                    Party::Nobody,
                    ended,
                    "dropped",
                    Source::End,
                    None,
                ));
            }
            "failed" => {
                let reason = task.reason.as_deref().map(first_line).unwrap_or("failed");
                let why = format!("failed at {}: {reason}", task.step);
                return Ok(Turn::new(Party::You, ended, &why, Source::End, None));
            }
            "queued" | "ready" => vec![self.queued(task, position)?],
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
        found
            .into_iter()
            .next()
            .ok_or_else(|| Unruled(format!("task {id} is {} on nothing", task.state)))
    }

    fn queued(&self, task: &Task, position: Option<i64>) -> Result<Turn, Unruled> {
        let since = task.changed.as_deref();
        let reason = match (task.reason.as_deref(), task.state.as_str(), position) {
            (Some(reason), _, _) if !reason.is_empty() => reason.to_owned(),
            (_, "ready", _) => "woken, waits to run".to_owned(),
            (_, _, Some(1)) => "first in the queue".to_owned(),
            (_, _, Some(place)) => format!("queue position {place}"),
            (_, _, None) => "waits in the queue".to_owned(),
        };
        if task.state == "ready" && reason == "woken, waits to run" {
            return Ok(Turn::new(Party::Room, since, &reason, Source::Queue, None));
        }
        let party = queue_party(&reason)
            .ok_or_else(|| Unruled(format!("no rule for the queue reason {reason:?}")))?;
        Ok(Turn::new(party, since, &reason, Source::Queue, None))
    }

    fn ask(&self, ask: &Ask, lane: Option<&str>) -> Turn {
        let question = first_line(&ask.question);
        let covered = self.autopilot.as_ref().is_some_and(|lanes| {
            lanes.is_empty() || lane.is_some_and(|lane| lanes.iter().any(|on| on == lane))
        });
        let (party, why) = match &ask.routed {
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
        if hold.ask.is_some() {
            return made(Party::You, &format!("held: {}", hold.reason));
        }
        if let Some(environment) = &hold.environment {
            return made(
                Party::World,
                &format!("waits for its commit to be live in {environment}"),
            );
        }
        match hold.kind.as_str() {
            "person" => made(Party::You, &format!("held: {}", hold.reason)),
            "time" => made(
                Party::World,
                &format!("held until {}", hold.until.as_deref().unwrap_or_default()),
            ),
            "merge" => made(Party::World, &format!("waits for {named} to merge")),
            "blockers" => made(
                Party::World,
                &format!("waits for {named} to have no open blocker"),
            ),
            "issue" => made(Party::World, &format!("waits for {named} to be Done")),
            "parked" => made(
                Party::World,
                &format!("parked on {named}: a comment or review wakes it"),
            ),
            "task" | "merged" | "waiting" => {
                let why = match hold.kind.as_str() {
                    "task" => format!("waits for task {} to end", key(hold.target)),
                    "merged" => format!("waits for {}'s pull requests to merge", key(hold.target)),
                    _ => format!("waits for {} to wait on its pull request", key(hold.target)),
                };
                let mut turn = Turn::new(Party::World, since, &why, Source::Hold, Some(hold.id));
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
        let Ok(other) = self.turn(target, None, false) else {
            return;
        };
        if other.on.task.is_none() && other.party != Party::Nobody {
            turn.party = other.party;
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
fn span(at: &str, now: Timestamp) -> String {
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

/// Gives each task row of `rows` its `turn`. A row of this runner's names its task in `field`;
/// another runner's row has a null one and its `runner`, `state` and `last_seen`, with `state`
/// taken as `state` when the row has none.
pub fn attach(
    db: &Connection,
    rows: &mut [Value],
    field: &str,
    state: Option<&str>,
) -> rusqlite::Result<()> {
    let ids: Vec<i64> = rows.iter().filter_map(|row| row[field].as_i64()).collect();
    let facts = Facts::read(db, &ids, now())?;
    let mut leases = Leases::new(db, facts.now);
    for row in rows.iter_mut() {
        row["turn"] = match row[field].as_i64() {
            Some(id) => facts
                .task(id, row["position"].as_i64())
                .map_or_else(unruled, |turn| turn.json()),
            None => remote(row, state, &mut leases)?.map_or_else(unruled, |turn| turn.json()),
        };
    }
    Ok(())
}

/// Gives each desk item of `items` that has none its `turn`.
pub fn attach_desk(db: &Connection, items: &mut [Value]) -> rusqlite::Result<()> {
    let ids: Vec<i64> = items
        .iter()
        .filter_map(|item| item["task"].as_i64())
        .collect();
    let facts = Facts::read(db, &ids, now())?;
    for item in items.iter_mut().filter(|item| item.get("turn").is_none()) {
        item["turn"] = desk_turn(&facts, item).map_or_else(unruled, |turn| turn.json());
    }
    Ok(())
}

fn desk_turn(facts: &Facts, item: &Value) -> Result<Turn, Unruled> {
    let kind = item["kind"].as_str().unwrap_or_default();
    let task = item["task"].as_i64();
    let since = item["since"].as_str();
    match (kind, task) {
        ("ask", Some(task)) => {
            return facts
                .task_ask(task, &item["id"])
                .ok_or_else(|| Unruled(format!("ask {} is not open", item["id"])));
        }
        ("ask", None) => {
            if let Some(turn) = facts.outside(&item["id"]) {
                return Ok(turn);
            }
            let runner = item["runner"].as_str().unwrap_or("another runner");
            let question = item["what"].as_str().unwrap_or_default();
            let why = format!("on {runner}: {}", first_line(question));
            return Ok(Turn::new(Party::You, since, &why, Source::Ask, None));
        }
        ("blocked" | "failed" | "held" | "queue" | "batch", Some(task)) => {
            return facts.task(task, item["id"].as_i64().filter(|_| kind == "queue"));
        }
        _ => {}
    }
    let party = desk_party(kind).ok_or_else(|| Unruled(format!("no rule for desk kind {kind}")))?;
    let why = match kind {
        "todo" | "queue" | "stall" | "jam" | "review" | "retired" => item["what"].as_str(),
        _ => item["title"].as_str().or(item["what"].as_str()),
    };
    let source = if kind == "queue" {
        Source::Claim
    } else {
        Source::Item
    };
    Ok(Turn::new(
        party,
        since,
        why.unwrap_or(kind),
        source,
        item["id"].as_i64(),
    ))
}

/// Which runners' leases lapsed, read once per runner.
struct Leases<'d> {
    db: &'d Connection,
    now: Timestamp,
    lost: BTreeMap<String, bool>,
}

impl<'d> Leases<'d> {
    fn new(db: &'d Connection, now: Timestamp) -> Self {
        Leases {
            db,
            now,
            lost: BTreeMap::new(),
        }
    }

    fn lost(&mut self, runner: &str) -> rusqlite::Result<bool> {
        if let Some(lost) = self.lost.get(runner) {
            return Ok(*lost);
        }
        let lost = crate::runners::lost(self.db, runner, self.now)?;
        self.lost.insert(runner.to_owned(), lost);
        Ok(lost)
    }
}

/// The turn of another runner's task, of a request no runner accepts yet, or of a person's claim.
fn remote(
    row: &Value,
    assumed: Option<&str>,
    leases: &mut Leases,
) -> rusqlite::Result<Result<Turn, Unruled>> {
    let since = row["since"].as_str().or(row["started"].as_str());
    let state = row["state"].as_str().or(assumed);
    let Some(runner) = row["runner"].as_str() else {
        if state == Some("claimed") {
            let why = row["reason"].as_str().unwrap_or("a person claimed it");
            return Ok(Ok(Turn::new(Party::You, since, why, Source::Claim, None)));
        }
        let why = row["reason"]
            .as_str()
            .unwrap_or("waits for a runner to claim it");
        let party = queue_party(why).unwrap_or(Party::Room);
        return Ok(Ok(Turn::new(party, since, why, Source::Claim, None)));
    };
    let ended = matches!(state, Some("done" | "dropped"));
    if !ended && leases.lost(runner)? {
        let seen = row["last_seen"].as_str();
        let ago = seen.map_or_else(|| "long".to_owned(), |seen| span(seen, leases.now));
        let why = format!("{runner} was last seen {ago} ago; it may still run this task");
        return Ok(Ok(Turn::new(Party::You, seen, &why, Source::Lease, None)));
    }
    let party = match state {
        None | Some("queued" | "ready") => Party::Room,
        Some("running") => Party::Agent,
        Some("asleep") => Party::World,
        Some("held") => {
            let conditions = row["conditions"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let person =
                conditions.is_empty() || conditions.iter().any(|it| it["kind"] == "person");
            if person { Party::You } else { Party::World }
        }
        Some("blocked" | "failed") => Party::You,
        Some("done" | "dropped") => Party::Nobody,
        Some(state) => {
            return Ok(Err(Unruled(format!(
                "task on {runner} is in state {state}"
            ))));
        }
    };
    let why = match (state, row["reason"].as_str()) {
        (Some("held"), Some(reason)) => format!("{reason} on {runner}"),
        (Some(state), _) => format!("{state} on {runner}"),
        (None, _) => format!("claimed by {runner}"),
    };
    Ok(Ok(Turn::new(party, since, &why, Source::Claim, None)))
}

#[cfg(test)]
mod tests;
