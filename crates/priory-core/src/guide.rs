//! Review guides: one per pull request head, written lazily by a read-only run of their own, or
//! taken from the description's block (docs/daemon/guides.md).

pub(crate) mod format;
pub(crate) mod prompt;

use crate::room::{Need, Share};
use crate::trace::{self, Trace};
use format::{Pull, Shown};
use priory_factory::factory::{Factory, Harness};
use priory_runtime::runtime;
use priory_runtime::script::{self, Script};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// The folder under Priory home that holds each run's files and its empty working folder.
pub(crate) const DIR: &str = "guides";
/// The model of a guide when `[review] guide` names no agent.
pub(crate) const MODEL: &str = "haiku";
const TIMEOUT: Duration = Duration::from_secs(600);
/// What a guide's run needs: one headless `claude -p`, with no worktree.
const NEED: Need = Need {
    memory: 1 << 30,
    disk: 0,
};
/// The variables gh and GitHub's tools read a token from, which a guide's run never gets.
const GITHUB_TOKENS: [&str; 4] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
];
const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// A guide endpoint's socket line.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub guide: Verb,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Verb {
    /// Queues a run, or stores a description's guide, unless the head has one that is not failed
    /// or stopped.
    Start(Start),
    /// Stops guide `id` of `task`'s pull request, or of `pull` when `task` is 0. With a task,
    /// `pull` is the task's own pull request, whose guides started from its pull page it holds too.
    Stop {
        id: i64,
        task: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pull: Option<crate::reviews::Pull>,
    },
    /// Keeps an answer to a question of guide `id` of `task`'s pull request, or of `pull`.
    Answer {
        id: i64,
        task: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pull: Option<crate::reviews::Pull>,
        question: String,
        option: usize,
    },
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub repo: String,
    pub pr: i64,
    pub head: String,
    pub task: Option<i64>,
    /// What the run reads: its prompt and the lines the diff shows.
    pub input: Option<Input>,
    /// A checked guide from the description, stored as it is.
    pub described: Option<Value>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub prompt: String,
    pub(crate) shown: Shown,
}

/// The model and effort of the guide's run: the `[review] guide` agent's, else `haiku` with the
/// harness's default effort.
pub(crate) fn model(factory: &Factory) -> (&str, Option<&str>) {
    let agent = factory
        .review()
        .guide
        .as_ref()
        .and_then(|name| factory.agents.get(name));
    match agent {
        Some(agent) => (
            agent.value.model.as_deref().unwrap_or(MODEL),
            agent.value.effort.as_deref(),
        ),
        None => (MODEL, None),
    }
}

/// Applies a guide's socket line, with the reply its endpoint gives.
pub(crate) fn apply(db: &mut Connection, line: &Line) -> rusqlite::Result<Result<String, String>> {
    match &line.guide {
        Verb::Start(start) => started(db, start).map(Ok),
        Verb::Stop { id, task, pull } => stop(db, *id, &Of::new(*task, pull.as_ref())),
        Verb::Answer {
            id,
            task,
            pull,
            question,
            option,
        } => answer(db, *id, &Of::new(*task, pull.as_ref()), question, *option),
    }
}

/// Whose guide a stop or an answer names: a task, with its own pull request if it has one, or a
/// pull request no task holds.
enum Of<'a> {
    Task(i64, Option<&'a crate::reviews::Pull>),
    Pull(&'a crate::reviews::Pull),
}

impl<'a> Of<'a> {
    fn new(task: i64, pull: Option<&'a crate::reviews::Pull>) -> Self {
        match pull {
            Some(pull) if task == 0 => Of::Pull(pull),
            pull => Of::Task(task, pull),
        }
    }

    /// Whether guide `id` is a guide of this pull request, or the refusal that says whose it is not.
    fn check(&self, db: &Connection, id: i64) -> rusqlite::Result<Result<(), String>> {
        let found: i64 = match self {
            // A guide started before the task took the pull request over, or from its pull page
            // since, has no task or another one: it is still a guide of the task's pull request.
            Of::Task(task, pull) => db.query_row(
                "SELECT count(*) FROM guides WHERE id = ?1
                   AND (task = ?2 OR (repo = ?3 COLLATE NOCASE AND pr = ?4))",
                params![
                    id,
                    task,
                    pull.map(|pull| pull.repo.as_str()),
                    pull.map(|pull| pull.number as i64)
                ],
                |row| row.get(0),
            )?,
            Of::Pull(pull) => db.query_row(
                "SELECT count(*) FROM guides WHERE id = ?1 AND repo = ?2 COLLATE NOCASE AND pr = ?3",
                params![id, pull.repo, pull.number as i64],
                |row| row.get(0),
            )?,
        };
        Ok(match (found, self) {
            (1, _) => Ok(()),
            (_, Of::Task(..)) => Err(format!("guide {id} is not a guide of this task")),
            (_, Of::Pull(pull)) => Err(format!(
                "guide {id} is not a guide of {}#{}",
                pull.repo, pull.number
            )),
        })
    }
}

fn started(db: &mut Connection, start: &Start) -> rusqlite::Result<String> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let found: Option<(i64, String, Option<String>)> = tx
        .query_row(
            "SELECT id, state, guide FROM guides WHERE repo = ?1 AND pr = ?2 AND head = ?3",
            params![start.repo, start.pr, start.head],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let pull = Pull {
        repo: &start.repo,
        number: start.pr,
    };
    // A ready guide that no longer reads shows as failed, so a start replaces it.
    if let Some((id, state, stored)) = &found
        && !matches!(state.as_str(), "failed" | "stopped")
        && (state != "ready" || readable(&parsed(stored.as_deref()), &pull, &start.head).is_ok())
    {
        return Ok(json!({ "id": id, "started": false }).to_string());
    }
    let (source, state, input, guide) = match (&start.described, &start.input) {
        (Some(guide), _) => ("description", "ready", None, Some(guide.to_string())),
        (None, input) => (
            "run",
            "queued",
            input
                .as_ref()
                .map(|input| serde_json::to_string(input).expect("an input serializes")),
            None,
        ),
    };
    let ended = (state == "ready").then_some(());
    let id: i64 = tx.query_row(
        &format!(
            "INSERT INTO guides (repo, pr, head, task, source, state, input, guide, ended)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, iif(?9, {NOW}, NULL))
             ON CONFLICT (repo, pr, head) DO UPDATE SET task = excluded.task,
               source = excluded.source, state = excluded.state, reason = NULL,
               input = excluded.input, guide = excluded.guide, model = NULL, pid = NULL,
               pid_started = NULL, asked = {NOW}, started = NULL, ended = excluded.ended
             RETURNING id"
        ),
        params![
            start.repo,
            start.pr,
            start.head,
            start.task,
            source,
            state,
            input,
            guide,
            ended.is_some()
        ],
        |row| row.get(0),
    )?;
    tx.execute("DELETE FROM guide_answers WHERE guide = ?1", [id])?;
    // A newer head makes a guide of an older one that has not started yet moot. One that runs
    // keeps running, and a person can stop it.
    tx.execute(
        &format!(
            "UPDATE guides SET state = 'stopped', reason = 'stopped: a newer head was asked for',
               input = NULL, ended = {NOW}
             WHERE repo = ?1 AND pr = ?2 AND head != ?3 AND state = 'queued'"
        ),
        params![start.repo, start.pr, start.head],
    )?;
    tx.commit()?;
    Ok(json!({ "id": id, "started": true }).to_string())
}

fn stop(db: &mut Connection, id: i64, of: &Of) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Err(refused) = of.check(&tx, id)? {
        return Ok(Err(refused));
    }
    let found: Option<(String, Option<u32>, Option<i64>)> = tx
        .query_row(
            "SELECT state, pid, pid_started FROM guides WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((state, pid, pid_started)) = found else {
        return Ok(Err(format!("there is no guide {id}")));
    };
    if !matches!(state.as_str(), "queued" | "running") {
        return Ok(Err(format!("guide {id} is {state}, not queued or running")));
    }
    if let (Some(pid), Some(started)) = (pid, pid_started)
        && crate::memory::started(pid) == Ok(Some(started))
    {
        script::kill(pid);
    }
    tx.execute(
        &format!(
            "UPDATE guides SET state = 'stopped', reason = 'stopped by a person', input = NULL,
               ended = {NOW} WHERE id = ?1"
        ),
        [id],
    )?;
    tx.commit()?;
    Ok(Ok(json!({ "id": id, "state": "stopped" }).to_string()))
}

fn answer(
    db: &mut Connection,
    id: i64,
    of: &Of,
    question: &str,
    option: usize,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Err(refused) = of.check(&tx, id)? {
        return Ok(Err(refused));
    }
    let found: Option<(String, i64, String)> = tx
        .query_row(
            "SELECT repo, pr, guide FROM guides WHERE id = ?1 AND state = 'ready'",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((repo, pr, guide)) = found else {
        return Ok(Err(format!("there is no ready guide {id}")));
    };
    let guide: Value = serde_json::from_str(&guide).unwrap_or_default();
    let questions = guide["guide"]["quiz"]["questions"].as_array();
    let Some(asked) = questions
        .into_iter()
        .flatten()
        .find(|asked| asked["id"] == question)
    else {
        return Ok(Err(format!("guide {id} has no question {question}")));
    };
    let options = asked["options"].as_array().map_or(0, Vec::len);
    if option >= options {
        return Ok(Err(format!(
            "question {question} has {options} options, counted from 0"
        )));
    }
    let pull = Pull {
        repo: &repo,
        number: pr,
    };
    let right = format::right_option(&pull, asked);
    tx.execute(
        &format!(
            "INSERT INTO guide_answers (guide, question, option, right) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (guide, question) DO UPDATE SET option = excluded.option,
               right = excluded.right, answered = {NOW}"
        ),
        params![id, question, option as i64, right == Some(option)],
    )?;
    tx.commit()?;
    Ok(Ok(json!({
        "right": right == Some(option),
        "answer": right,
        "why": asked["why"],
    })
    .to_string()))
}

/// The guide run that is in flight, at most one.
pub(crate) type Running = Option<(i64, Script)>;

/// Records the guide run that ended, then starts the oldest queued guide when the usage caps and
/// the room let a run start. While they do not, the guide's reason says why it waits.
pub(crate) fn tick(
    db: &mut Connection,
    trace: &Trace,
    home: &Path,
    share: &Share,
    running: &mut Running,
) -> rusqlite::Result<()> {
    let dir = home.join(DIR);
    if let Some((id, mut script)) = running.take() {
        let Some((status, log)) = script.poll() else {
            *running = Some((id, script));
            return behind(db, id);
        };
        let status = match status == "exit 0" || log.is_empty() {
            true => status,
            false => format!("{status}: {}", log.trim()),
        };
        let output = runtime::answer(&dir, id);
        ended(db, trace, id, script.pid(), output.as_deref(), &status)?;
        runtime::forget(&dir, id);
    }
    let queued: Option<(i64, String)> = db
        .query_row(
            "SELECT id, input FROM guides WHERE state = 'queued' ORDER BY id LIMIT 1",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                ))
            },
        )
        .optional()?;
    let Some((id, input)) = queued else {
        return Ok(());
    };
    behind(db, id)?;
    let usage = crate::plan_usage::verdicts(trace.factory);
    let short = || -> rusqlite::Result<Option<String>> {
        let promised = crate::state::promised(db, trace.factory)?;
        Ok(match priory_runtime::room::measure(home) {
            Ok(room) => crate::room::wait(&room, share, promised, NEED).map(|short| short.reason),
            Err(error) => Some(format!("waits for room: {error}")),
        })
    };
    let waits = match crate::plan_usage::waits(&usage, Some(&Harness::ClaudeCode)) {
        Some(reason) => Some(reason),
        None => short()?,
    };
    if let Some(reason) = waits {
        db.execute(
            "UPDATE guides SET reason = ?2 WHERE id = ?1 AND reason IS NOT ?2",
            params![id, reason],
        )?;
        return Ok(());
    }
    let input: Input = match serde_json::from_str(&input) {
        Ok(input) => input,
        Err(error) => return failed(db, id, &format!("its input does not read: {error}")),
    };
    let (model, effort) = model(trace.factory);
    let guided = runtime::Guided {
        model,
        effort,
        system: prompt::SYSTEM,
        prompt: &input.prompt,
    };
    // No secret at all: the factory's own, every declared one, since the run names none, and gh's.
    let mut unset = trace.factory.scrub(Some(&[]), None).unset;
    unset.extend(GITHUB_TOKENS.map(str::to_owned));
    let env = script::Env::scrubbed(unset);
    match runtime::guide_claude(&dir, id, &guided, &env, TIMEOUT) {
        Ok(script) => {
            let pid = script.pid();
            db.execute(
                &format!(
                    "UPDATE guides SET state = 'running', reason = NULL, model = ?2, pid = ?3,
                       pid_started = ?4, started = {NOW} WHERE id = ?1"
                ),
                params![id, model, pid, crate::memory::start_time(pid)],
            )?;
            *running = Some((id, script));
            Ok(())
        }
        Err(error) => {
            runtime::forget(&dir, id);
            failed(db, id, &format!("the run could not start: {error}"))
        }
    }
}

/// Says on each queued guide but `first`, the one that runs or starts next, that it waits behind
/// it: one guide runs at a time on a machine.
fn behind(db: &Connection, first: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE guides SET reason = 'waits behind guide ' || ?1
         WHERE state = 'queued' AND id != ?1 AND reason IS NOT 'waits behind guide ' || ?1",
        [first],
    )
    .map(drop)
}

fn failed(db: &Connection, id: i64, reason: &str) -> rusqlite::Result<()> {
    db.execute(
        &format!(
            "UPDATE guides SET state = 'failed', reason = ?2, input = NULL, ended = {NOW}
             WHERE id = ?1 AND state IN ('queued', 'running')"
        ),
        params![id, reason],
    )
    .map(drop)
}

/// Checks and stores what guide run `id`, of process `pid`, wrote, from its JSON `output` and
/// process `status`. Its tokens count as any run's do, even when a person stopped it.
fn ended(
    db: &mut Connection,
    trace: &Trace,
    id: i64,
    pid: u32,
    output: Option<&str>,
    status: &str,
) -> rusqlite::Result<()> {
    let (parsed, usage) = crate::handler::parse(output);
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    type Row = (
        String,
        i64,
        String,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<i64>,
    );
    let (repo, pr, head, task, input, model, row_pid): Row = tx.query_row(
        "SELECT repo, pr, head, task, input, model, pid FROM guides WHERE id = ?1",
        [id],
        |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        },
    )?;
    // A person stopped this run and asked again before it was reaped: the row is a new attempt
    // now, which this run's end must not fail. Only its tokens still count.
    if row_pid != Some(i64::from(pid)) {
        let model = model.as_deref().unwrap_or(MODEL);
        let of = trace::Guided {
            task,
            repo: &repo,
            pr,
        };
        trace::guided(&tx, trace, &of, "failed", model, usage)?;
        return tx.commit();
    }
    let shown = input
        .and_then(|input| serde_json::from_str::<Input>(&input).ok())
        .map(|input| input.shown);
    let pull = Pull {
        repo: &repo,
        number: pr,
    };
    let checked = match (crate::handler::succeeded(&parsed, status), shown) {
        (false, _) => Err(format!("the run failed: {status}")),
        (true, None) => Err("its input does not read".to_owned()),
        (true, Some(shown)) => format::check(
            parsed["result"].as_str().unwrap_or_default(),
            &pull,
            &head,
            Some(&shown),
            format::Writer::Run,
        ),
    };
    // The trace keeps a fixed status: the reason holds the run's text, so it stays on the row.
    let recorded = match (&checked, crate::handler::succeeded(&parsed, status)) {
        (Ok(_), _) => "written",
        (Err(_), true) => "refused",
        (Err(_), false) => "failed",
    };
    match checked {
        Ok(checked) => {
            let stored = stored(&checked);
            tx.execute(
                &format!(
                    "UPDATE guides SET state = 'ready', guide = ?2, input = NULL, ended = {NOW}
                     WHERE id = ?1 AND state = 'running'"
                ),
                params![id, stored.to_string()],
            )?;
        }
        Err(why) => failed(&tx, id, &why)?,
    }
    let model = model.as_deref().unwrap_or(MODEL);
    let of = trace::Guided {
        task,
        repo: &repo,
        pr,
    };
    trace::guided(&tx, trace, &of, recorded, model, usage)?;
    tx.commit()
}

/// A checked guide as its row stores it.
pub(crate) fn stored(checked: &format::Checked) -> Value {
    json!({
        "guide": checked.guide,
        "outside": checked.outside,
        "unread": checked.unread,
        "unlisted": checked.unlisted,
        "dropped": checked.dropped,
    })
}

/// Fails each guide a stopped daemon left running, after it kills its process, so a person can
/// ask for it again.
pub(crate) fn adopt(db: &Connection, home: &Path) -> rusqlite::Result<()> {
    let mut statement =
        db.prepare("SELECT id, pid, pid_started FROM guides WHERE state = 'running'")?;
    let left: Vec<(i64, Option<u32>, Option<i64>)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, pid, started) in left {
        if let (Some(pid), Some(started)) = (pid, started)
            && crate::memory::started(pid) == Ok(Some(started))
        {
            script::kill(pid);
        }
        failed(db, id, "the daemon stopped while it ran: ask for it again")?;
        runtime::forget(&home.join(DIR), id);
    }
    Ok(())
}

/// The read of the guide at `head` of pull request `pr`, or of its newest guide, marked stale,
/// when that head has none.
pub(crate) fn read(db: &Connection, repo: &str, pr: i64, head: &str) -> rusqlite::Result<Value> {
    type Row = (
        i64,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
    );
    let row: Option<Row> = db
        .query_row(
            "SELECT id, head, source, state, reason, guide, model, asked, started, ended
             FROM guides WHERE repo = ?1 AND pr = ?2 ORDER BY head = ?3 DESC, id DESC LIMIT 1",
            params![repo, pr, head],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                ))
            },
        )
        .optional()?;
    let video = json!({ "state": "none", "reason": "no factory names a video tool" });
    let Some((id, at, source, state, reason, stored, model, asked, started, ended)) = row else {
        return Ok(json!({
            "state": "none", "head": head, "reason": "no guide was asked for at this head",
            "video": video,
        }));
    };
    let pull = Pull { repo, number: pr };
    let stored = parsed(stored.as_deref());
    let (state, reason, guide) = match readable(&stored, &pull, &at) {
        Ok(guide) => (state, reason, guide),
        Err(why) => (
            "failed".to_owned(),
            Some(format!("the stored guide does not read: {why}")),
            Value::Null,
        ),
    };
    let mut answers = serde_json::Map::new();
    let mut picked = db.prepare_cached(
        "SELECT question, option, right FROM guide_answers WHERE guide = ?1 ORDER BY question",
    )?;
    for row in picked.query_map([id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, bool>(2)?,
        ))
    })? {
        let (question, option, right) = row?;
        answers.insert(question, json!({ "option": option, "right": right }));
    }
    Ok(json!({
        "id": id,
        "state": state,
        "source": source,
        "head": at,
        "stale": at != head,
        "current_head": head,
        "reason": reason,
        "model": model,
        "asked": asked,
        "started": started,
        "ended": ended,
        "guide": guide,
        "outside": stored["outside"].as_array().cloned().unwrap_or_default(),
        "unread": stored["unread"].as_array().cloned().unwrap_or_default(),
        "unlisted": stored["unlisted"].as_u64().unwrap_or(0),
        "dropped": stored["dropped"].as_array().cloned().unwrap_or_default(),
        "answers": answers,
        "others": others(db, repo, pr, id)?,
        "video": video,
    }))
}

/// The guides of the pull request but `id` that wait or run, which a person can stop.
/// A row's stored JSON, or null.
fn parsed(stored: Option<&str>) -> Value {
    stored
        .and_then(|stored| serde_json::from_str(stored).ok())
        .unwrap_or_default()
}

/// The guide of a row's stored JSON, read back through the checks it was stored with, or why it
/// does not read. A row with no guide reads as null.
fn readable(stored: &Value, pull: &Pull, head: &str) -> Result<Value, String> {
    // The text is a model's or a description's: it reads back through the same check.
    match &stored["guide"] {
        Value::Null => Ok(Value::Null),
        guide => format::check(&guide.to_string(), pull, head, None, format::Writer::Block)
            .map(|checked| checked.guide),
    }
}

fn others(db: &Connection, repo: &str, pr: i64, id: i64) -> rusqlite::Result<Vec<Value>> {
    let mut statement = db.prepare_cached(
        "SELECT id, head, state, reason FROM guides
         WHERE repo = ?1 AND pr = ?2 AND id != ?3 AND state IN ('queued', 'running') ORDER BY id",
    )?;
    statement
        .query_map(params![repo, pr, id], |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?,
                "head": row.get::<_, String>(1)?,
                "state": row.get::<_, String>(2)?,
                "reason": row.get::<_, Option<String>>(3)?,
            }))
        })?
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_runs_late_end_leaves_the_attempt_asked_for_after_it() {
        let factory = Factory::default();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: priory_runtime::transcript::usage,
        };
        let mut db = crate::state::memory();
        let state = |db: &Connection| -> (String, Option<String>) {
            db.query_row("SELECT state, reason FROM guides WHERE id = 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap()
        };
        // Stopped while process 4242 ran, then asked for again before the daemon reaped it.
        db.execute(
            "INSERT INTO guides (repo, pr, head, source, state, input) VALUES
             ('owner/repo', 7, 'abc', 'run', 'queued', '{}')",
            [],
        )
        .unwrap();

        ended(&mut db, &trace, 1, 4242, None, "killed by a signal").unwrap();
        let after_late_end = state(&db);
        db.execute(
            "UPDATE guides SET state = 'running', pid = 4343 WHERE id = 1",
            [],
        )
        .unwrap();
        ended(&mut db, &trace, 1, 4343, None, "exit 1").unwrap();

        assert_eq!(after_late_end, ("queued".to_owned(), None));
        assert_eq!(
            state(&db),
            (
                "failed".to_owned(),
                Some("the run failed: exit 1".to_owned())
            )
        );
    }
}
