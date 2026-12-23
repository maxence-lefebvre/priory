//! `priory score`: grades the latest finished run of each step of a task with the factory's
//! scorers, and appends one `factory.run.scored` trace record per score.

use crate::judge::{self, Calibration};
use crate::trace::{self, Trace};
use priory_factory::factory::{Factory, ScoreKind, Scorer};
use priory_runtime::runtime::git;
use priory_runtime::{eval, room, runtime, script, transcript};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// What a scorer answered for one run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    NotApplicable,
    Error,
}

impl Verdict {
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Fail => "fail",
            Verdict::NotApplicable => "not applicable",
            Verdict::Error => "error",
        }
    }
}

/// One scorer's verdict on one run, with its line of why.
pub struct Score {
    pub run: i64,
    pub step: String,
    pub scorer: String,
    pub kind: ScoreKind,
    pub verdict: Verdict,
    pub reason: String,
    /// What a judge's call cost, in dollars; 0 for a scorer that calls no model.
    pub cost: f64,
    /// For a calibrated judge, its model and the calibration its verdict rests on.
    pub judged: Option<Judged>,
    /// For an intent scorer that called its decision model, what the trace record keeps.
    pub intent: Option<Value>,
    /// For a decision scorer, its `factory.decision.answered` record: the call, or why it made none.
    pub decision: Option<Value>,
    /// For a decision scorer that gave no score, why, which names what a person can do.
    pub held: Option<crate::decision::scorer::Fallback>,
}

/// The model and calibration behind a judge's verdict.
pub struct Judged {
    pub model: String,
    pub calibration: Calibration,
}

impl Score {
    pub fn json(&self) -> Value {
        let mut value = json!({
            "run": self.run,
            "step": self.step,
            "scorer": self.scorer,
            "verdict": self.verdict.name(),
            "reason": self.reason,
        });
        if let Some(judged) = &self.judged {
            value["agreement"] = json!(judged.calibration.shown());
        }
        value
    }
}

/// What the judges of one scoring may use: each judge's calibration or why it does not count, the
/// budget in dollars, if one was given, what they spent of it, and the environment a judge starts with.
pub struct Judging {
    pub calibrations: BTreeMap<String, Result<Calibration, String>>,
    /// Each intent scorer's calibration, or why its verdicts do not count in the report.
    pub intents: BTreeMap<String, crate::intent::Calibrated>,
    /// Each decision scorer's calibration, or why its answers give no score.
    pub decisions: BTreeMap<String, crate::decision::scorer::Calibrated>,
    /// The calls each decision scorer made today, failed ones too.
    pub calls: BTreeMap<String, u32>,
    pub budget: Option<f64>,
    pub spent: f64,
    pub env: script::Env,
}

impl Judging {
    /// Reads the calibration of each judge scorer of `factory` from `db`, this machine's state.
    pub fn new(db: &Connection, factory: &Factory, budget: Option<f64>) -> Judging {
        let calibrations = factory
            .scorers
            .iter()
            .filter(|(_, scorer)| scorer.value.kind == ScoreKind::Judge)
            .map(|(name, _)| (name.clone(), judge::calibrated(db, factory, name)))
            .collect();
        let intents = factory
            .scorers
            .iter()
            .filter(|(_, scorer)| scorer.value.kind == ScoreKind::Intent)
            .map(|(name, _)| (name.clone(), crate::intent::calibrated(db, factory, name)))
            .collect();
        let deciding = || {
            factory
                .scorers
                .iter()
                .filter(|(_, scorer)| scorer.value.kind == ScoreKind::Decision)
                .map(|(name, _)| name)
        };
        let decisions = deciding()
            .map(|name| {
                let calibrated = crate::decision::scorer::calibrated(db, factory, name);
                (name.clone(), calibrated)
            })
            .collect();
        let calls = deciding()
            .map(|name| {
                let today = crate::decision::scorer::calls_today(db, name).unwrap_or(u32::MAX);
                (name.clone(), today)
            })
            .collect();
        Judging {
            calibrations,
            intents,
            decisions,
            calls,
            budget,
            spent: 0.0,
            env: crate::secrets::daemon_env(factory),
        }
    }
}

/// The task as a scorer reads it: its repository, start commit and request.
pub struct Task {
    pub repo: Option<String>,
    pub base: Option<String>,
    /// The data of the message that asked for it, as JSON, which a judge reads.
    pub request: String,
    /// The intent and no-op cases it kept from its trigger, which an intent scorer reads.
    pub intent: Option<String>,
    pub noop: Vec<String>,
    /// Whether it raised an ask, and whether it wrote: a result that names a commit, or a pull
    /// request.
    pub asked: bool,
    pub wrote: bool,
}

/// A finished run: one whose turn ended with a result or an ask.
pub struct Run {
    pub id: i64,
    pub step: String,
    pub result: Option<Value>,
    /// The asks it made, as an `ask-shape` scorer reads them: each id and shape. `None` when they
    /// were not read, as for a result a gate holds.
    pub asks: Option<Vec<(i64, String)>>,
    /// The lessons a judge reads with the run, as a pre-review gives them; none otherwise.
    pub lessons: Vec<String>,
    /// Whether it is the task's latest finished run, the only one an intent scorer grades.
    pub latest: bool,
    /// Whether a gate holds its result: there a scorer that cannot grade it refuses it.
    pub gated: bool,
}

/// Scores the latest finished run of each step of `task` with every scorer, or only `only`, then
/// appends their records to the trace. `home` holds Priory's clones.
pub fn score(
    db: &mut Connection,
    factory: &Factory,
    home: &Path,
    task: i64,
    only: Option<&str>,
    budget: Option<f64>,
) -> Result<Vec<Score>, String> {
    let names = chosen(factory, only)?;
    let mut judging = Judging::new(db, factory, budget);
    let scores = grade(db, factory, home, task, &names, &mut judging)?;
    record(db, factory, task, &scores)?;
    Ok(scores)
}

/// What `priory score --trigger` graded, and how many tasks it left for a later run.
pub struct Bulk {
    pub scored: Vec<(i64, Vec<Score>)>,
    /// The tasks left to grade once `limit` tasks called a model or the judges spent the budget.
    pub left: usize,
}

/// Scores each task of `trigger` whose current generation ended, in id order, as [`score`] does,
/// with one `budget` for them all. It grades only the runs and scorers left to grade, so running
/// it again calls no model whose verdict stands. It stops once `limit` tasks called a model, or
/// once the judges spent the budget.
pub fn score_trigger(
    db: &mut Connection,
    factory: &Factory,
    home: &Path,
    trigger: &str,
    only: Option<&str>,
    budget: Option<f64>,
    limit: usize,
) -> Result<Bulk, String> {
    let names = chosen(factory, only)?;
    let mut judging = Judging::new(db, factory, budget);
    let gauges = gauges(factory, &names, &judging)?;
    let error = |error: rusqlite::Error| error.to_string();
    let tasks = unscored(db, trigger, &names).map_err(error)?;
    let (mut scored, mut called) = (Vec::new(), 0);
    for (at, (task, runs)) in tasks.iter().enumerate() {
        let spent = judging.budget.is_some_and(|budget| judging.spent >= budget);
        if called >= limit || spent {
            return Ok(Bulk {
                scored,
                left: tasks.len() - at,
            });
        }
        let Some(found) = task_of(db, *task).map_err(error)? else {
            continue;
        };
        let mut scores = Vec::new();
        for (run, missing) in runs {
            for gauge in gauges.iter().filter(|gauge| missing.contains(&gauge.name)) {
                scores.push(measure(
                    &factory.dir,
                    home,
                    &found,
                    gauge,
                    run,
                    &mut judging,
                ));
            }
        }
        let asked = |score: &Score| {
            score
                .decision
                .as_ref()
                .is_some_and(|answered| answered["called"] == true)
        };
        if scores
            .iter()
            .any(|score| score.judged.is_some() || score.intent.is_some() || asked(score))
        {
            called += 1;
        }
        record(db, factory, *task, &scores)?;
        scored.push((*task, scores));
    }
    Ok(Bulk { scored, left: 0 })
}

/// A task's runs left to grade, each with the scorers that have not graded it.
type Left = Vec<(Run, Vec<String>)>;

/// The ended tasks of `trigger`, each with its latest finished run of each step that some scorer
/// of `names` has not graded, and those scorers. An error, or a call that was not evaluated, grades
/// nothing.
fn unscored(db: &Connection, trigger: &str, names: &[&str]) -> rusqlite::Result<Vec<(i64, Left)>> {
    let mut statement = db.prepare(
        "SELECT id FROM tasks WHERE trigger = ?1 AND state IN ('done', 'failed', 'dropped')
         ORDER BY id",
    )?;
    let ended = statement
        .query_map([trigger], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    let mut left = Vec::new();
    for task in ended {
        let mut runs = Vec::new();
        for run in finished(db, task)? {
            let mut missing = Vec::new();
            for name in names {
                let graded: bool = db.query_row(
                    "SELECT EXISTS (SELECT 1 FROM trace WHERE type = 'factory.run.scored'
                       AND json_extract(event, '$.data.task') = ?1
                       AND json_extract(event, '$.data.run') = ?2
                       AND json_extract(event, '$.data.scorer') = ?3
                       AND json_extract(event, '$.data.verdict') != 'error'
                       AND coalesce(json_extract(event, '$.data.evaluated'), 1) != 0)",
                    params![task.to_string(), run.id.to_string(), name],
                    |row| row.get(0),
                )?;
                if !graded {
                    missing.push((*name).to_owned());
                }
            }
            if !missing.is_empty() {
                runs.push((run, missing));
            }
        }
        if !runs.is_empty() {
            left.push((task, runs));
        }
    }
    Ok(left)
}

/// The scorers `priory score` runs: `only`, or every scorer but a `held` one, which grades a task
/// once its moment comes, never on demand.
fn chosen<'a>(factory: &'a Factory, only: Option<&'a str>) -> Result<Vec<&'a str>, String> {
    let names: Vec<&str> = match (only, only.and_then(|name| factory.scorers.get(name))) {
        (Some(name), Some(scorer)) if scorer.value.kind == ScoreKind::Held => {
            return Err(format!(
                "{name} is a held scorer: the daemon grades a task with it at {}",
                scorer
                    .value
                    .after
                    .as_ref()
                    .map_or("its after", |after| &after.text)
            ));
        }
        (Some(name), Some(_)) => vec![name],
        (Some(name), None) => return Err(format!("no scorer {name} in scorers/")),
        (None, _) => factory
            .scorers
            .iter()
            .filter(|(_, scorer)| scorer.value.kind != ScoreKind::Held)
            .map(|(name, _)| name.as_str())
            .collect(),
    };
    if names.is_empty() {
        return Err("the factory has no scorers: add one to scorers/".to_owned());
    }
    Ok(names)
}

/// Appends one `factory.run.scored` record per score of `task`.
fn record(
    db: &mut Connection,
    factory: &Factory,
    task: i64,
    scores: &[Score],
) -> Result<(), String> {
    let error = |error: rusqlite::Error| error.to_string();
    let trace = Trace {
        factory,
        revision: runtime::revision(&factory.dir),
        runner: None,
        machine: room::hostname(),
        usage: transcript::usage,
    };
    // A deferred transaction that reads first cannot wait for the daemon's write: it fails at once.
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    for score in scores {
        trace::scored(&tx, &trace, task, score, None).map_err(error)?;
        if let Some(answered) = &score.decision {
            trace::record(&tx, &trace, "factory.decision.answered", answered.clone())
                .map_err(error)?;
        }
    }
    tx.commit().map_err(error)
}

/// Scores the latest finished run of each step of `task` with each scorer `names` holds, and
/// records nothing. Each name must be one of the factory's scorers.
pub fn grade(
    db: &Connection,
    factory: &Factory,
    home: &Path,
    task: i64,
    names: &[&str],
    judging: &mut Judging,
) -> Result<Vec<Score>, String> {
    let error = |error: rusqlite::Error| error.to_string();
    let gauges = gauges(factory, names, judging)?;
    let Some(found) = task_of(db, task).map_err(error)? else {
        return Err(format!("no task {task}"));
    };
    let runs = finished(db, task).map_err(error)?;
    if runs.is_empty() {
        return Err(format!("task {task} has no finished run"));
    }
    let mut scores = Vec::new();
    for run in &runs {
        for gauge in &gauges {
            scores.push(measure(&factory.dir, home, &found, gauge, run, judging));
        }
    }
    Ok(scores)
}

/// One scorer, owned, as a grading on a thread of its own needs it.
#[derive(Clone)]
pub struct Gauge {
    pub name: String,
    pub scorer: Scorer,
    /// For a judge: its call and the calibration its verdict rests on, or why it does not count.
    pub judge: Option<Result<(judge::Called, Calibration), String>>,
    /// For an intent scorer: the calibration its verdicts rest on, or why they do not count.
    pub intent: Option<crate::intent::Calibrated>,
    /// For a decision scorer: the calibration its verdicts rest on, or why it gives no score.
    pub decision: Option<crate::decision::scorer::Calibrated>,
}

/// The scorers `names` of `factory`, with each judge's call and each judge's and intent scorer's
/// calibration from `judging`. Each name must be one of the factory's scorers.
pub fn gauges(factory: &Factory, names: &[&str], judging: &Judging) -> Result<Vec<Gauge>, String> {
    names
        .iter()
        .map(|name| {
            let Some(scorer) = factory.scorers.get(*name) else {
                return Err(format!("no scorer {name} in scorers/"));
            };
            let judge = (scorer.value.kind == ScoreKind::Judge).then(|| {
                let calibration = judging
                    .calibrations
                    .get(*name)
                    .cloned()
                    .unwrap_or_else(|| Err("not calibrated".to_owned()))?;
                let opened = judge::open(factory, name)?;
                Ok((opened.called(), calibration))
            });
            let intent = (scorer.value.kind == ScoreKind::Intent).then(|| {
                judging
                    .intents
                    .get(*name)
                    .cloned()
                    .unwrap_or_else(|| Err("not calibrated".to_owned()))
            });
            let decision = (scorer.value.kind == ScoreKind::Decision).then(|| {
                judging
                    .decisions
                    .get(*name)
                    .cloned()
                    .unwrap_or_else(|| Err("not calibrated".to_owned()))
            });
            Ok(Gauge {
                name: (*name).to_owned(),
                scorer: scorer.value.clone(),
                judge,
                intent,
                decision,
            })
        })
        .collect()
}

/// The task as a scorer reads it, from `db`.
pub fn task_of(db: &Connection, task: i64) -> rusqlite::Result<Option<Task>> {
    let found: Option<(_, _, _, Option<String>)> = db
        .query_row(
            "SELECT repo, base_sha, intent, noop FROM tasks WHERE id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((repo, base, intent, noop)) = found else {
        return Ok(None);
    };
    let (asked, wrote) = crate::intent::attention(db, task)?;
    Ok(Some(Task {
        repo,
        base,
        request: request(db, task)?,
        intent,
        noop: noop
            .and_then(|noop| serde_json::from_str(&noop).ok())
            .unwrap_or_default(),
        asked,
        wrote,
    }))
}

/// Grades `run` with `gauge`. `dir` is the factory folder, and `home` holds Priory's clones.
pub fn measure(
    dir: &Path,
    home: &Path,
    task: &Task,
    gauge: &Gauge,
    run: &Run,
    judging: &mut Judging,
) -> Score {
    let (mut cost, mut judged, mut intent, mut decision, mut held) = (0.0, None, None, None, None);
    let (verdict, reason) = match gauge.scorer.kind {
        ScoreKind::Outcome => outcome(&gauge.scorer, run),
        ScoreKind::AskShape => run.asks.clone().map_or_else(
            || (Verdict::Error, "the run's asks were not read".to_owned()),
            |asks| ask_shape(&gauge.scorer, &asks),
        ),
        ScoreKind::Command => command(dir, home, task, &gauge.scorer, run),
        ScoreKind::Held => (Verdict::Error, HELD_ON_A_RUN.to_owned()),
        ScoreKind::Judge => {
            let graded = judge(home, task, gauge, run, judging);
            cost = graded.cost;
            judged = graded.judged;
            (graded.verdict, graded.reason)
        }
        ScoreKind::Intent => {
            let graded = crate::intent::grade(dir, &gauge.scorer, task, run, gauge.intent.as_ref());
            intent = graded.record;
            judged = graded.judged;
            (graded.verdict, graded.reason)
        }
        ScoreKind::Decision => {
            let graded = crate::decision::scorer::grade(dir, home, task, gauge, run, judging);
            decision = graded.answered;
            held = graded.held;
            judged = graded.judged;
            (graded.verdict, graded.reason)
        }
    };
    Score {
        run: run.id,
        step: run.step.clone(),
        scorer: gauge.name.clone(),
        kind: gauge.scorer.kind,
        verdict,
        reason,
        cost,
        judged,
        intent,
        decision,
        held,
    }
}

/// The latest finished run of each step of `task`, oldest first.
fn finished(db: &Connection, task: i64) -> rusqlite::Result<Vec<Run>> {
    let mut statement = db.prepare(
        "WITH done AS (
           SELECT id, step FROM runs WHERE task = ?1
             AND (EXISTS (SELECT 1 FROM results WHERE results.run = runs.id)
               OR EXISTS (SELECT 1 FROM asks WHERE asks.run = runs.id)))
         SELECT done.id, done.step,
           (SELECT json_object('run', run, 'step', step, 'outcome', outcome, 'summary', summary,
              'evidence', evidence, 'commit', commit_sha, 'reason', reason)
            FROM results WHERE results.run = done.id)
         FROM done WHERE done.id = (SELECT max(id) FROM done AS later WHERE later.step = done.step)
         ORDER BY done.id",
    )?;
    let runs = statement
        .query_map([task], |row| {
            let result: Option<String> = row.get(2)?;
            Ok(Run {
                id: row.get(0)?,
                step: row.get(1)?,
                result: result.and_then(|text| serde_json::from_str(&text).ok()),
                asks: None,
                lessons: Vec::new(),
                latest: false,
                gated: false,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut runs = runs;
    if let Some(last) = runs.last_mut() {
        last.latest = true;
    }
    runs.into_iter()
        .map(|mut run| {
            run.asks = Some(asks_of(db, run.id)?);
            Ok(run)
        })
        .collect()
}

/// The asks `run` made, each with its id and shape, as `priory eval` reads it.
fn asks_of(db: &Connection, run: i64) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut statement = db.prepare(
        "SELECT id, question, what_waits, next_action FROM asks WHERE run = ?1 ORDER BY id",
    )?;
    statement
        .query_map([run], |row| {
            let ask = json!({
                "question": row.get::<_, Option<String>>(1)?,
                "whatWaits": row.get::<_, Option<String>>(2)?,
                "nextAction": row.get::<_, Option<String>>(3)?,
            });
            Ok((row.get::<_, i64>(0)?, eval::shape_of(&ask)))
        })?
        .collect()
}

pub(crate) const NO_RESULT: &str = "the run asked and sent no result";

const HELD_ON_A_RUN: &str = "a held scorer grades a merged task, not a run";

fn outcome(scorer: &Scorer, run: &Run) -> (Verdict, String) {
    let Some(outcome) = run
        .result
        .as_ref()
        .and_then(|result| result["outcome"].as_str())
    else {
        return (Verdict::Fail, NO_RESULT.to_owned());
    };
    if scorer.expect.iter().any(|expected| expected == outcome) {
        (Verdict::Pass, format!("outcome {outcome}"))
    } else {
        let expected = scorer.expect.join(" or ");
        (Verdict::Fail, format!("outcome {outcome}, not {expected}"))
    }
}

fn ask_shape(scorer: &Scorer, asks: &[(i64, String)]) -> (Verdict, String) {
    if asks.is_empty() {
        return (Verdict::NotApplicable, "the run asked nothing".to_owned());
    }
    let lacking: Vec<String> = asks
        .iter()
        .filter_map(|(id, shape)| {
            let shape: Vec<&str> = shape.split_whitespace().collect();
            let missing: Vec<&str> = scorer
                .expect
                .iter()
                .map(String::as_str)
                .filter(|part| !shape.contains(part))
                .collect();
            (!missing.is_empty()).then(|| format!("ask {id} lacks {}", missing.join(", ")))
        })
        .collect();
    match lacking.is_empty() {
        true => (
            Verdict::Pass,
            format!("{} ask(s) show {}", asks.len(), scorer.expect.join(", ")),
        ),
        false => (Verdict::Fail, lacking.join("; ")),
    }
}

/// What a `diff` scorer reads of a run: its repository, start commit, result commit and result.
pub struct Target<'a> {
    pub repo: &'a str,
    pub base: &'a str,
    pub head: &'a str,
    pub result: &'a Value,
}

/// The change a `diff` scorer reads, or the verdict when there is none to read.
pub(crate) fn target<'a>(task: &'a Task, run: &'a Run) -> Result<Target<'a>, (Verdict, String)> {
    let error = |reason: String| (Verdict::Error, reason);
    let Some(result) = &run.result else {
        return Err((Verdict::Fail, NO_RESULT.to_owned()));
    };
    let Some(head) = result["commit"].as_str() else {
        let verdict = unless_gated(run.gated);
        return Err((verdict, "the result names no commit".to_owned()));
    };
    // The agent wrote it, and git would read a value starting with `-` as an option.
    if !(7..=64).contains(&head.len()) || !head.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(error(format!(
            "the result's commit {head:?} is not a commit hash"
        )));
    }
    let Some(base) = &task.base else {
        return Err(error("no start commit".to_owned()));
    };
    let Some(repo) = &task.repo else {
        return Err(error("the task names no repository".to_owned()));
    };
    Ok(Target {
        repo,
        base,
        head,
        result,
    })
}

fn command(dir: &Path, home: &Path, task: &Task, scorer: &Scorer, run: &Run) -> (Verdict, String) {
    match target(task, run) {
        Err(answer) => answer,
        Ok(at) => on_commit(dir, home, &at, scorer, run.gated),
    }
}

/// What a scorer that cannot grade a run answers: `not applicable`, or `error` in a gate, which
/// lets a `not applicable` result through.
fn unless_gated(gated: bool) -> Verdict {
    match gated {
        true => Verdict::Error,
        false => Verdict::NotApplicable,
    }
}

/// A judge's verdict on one run, with what it cost.
struct Graded {
    verdict: Verdict,
    reason: String,
    cost: f64,
    judged: Option<Judged>,
}

/// Asks the judge `gauge` about `run`, once its calibration counts and within the budget
/// `judging` holds. A judge on `result` reads the result alone, and needs no commit.
fn judge(home: &Path, task: &Task, gauge: &Gauge, run: &Run, judging: &mut Judging) -> Graded {
    let answer = |verdict, reason: String| Graded {
        verdict,
        reason,
        cost: 0.0,
        judged: None,
    };
    let (called, calibration) = match &gauge.judge {
        Some(Ok(judge)) => judge.clone(),
        Some(Err(why)) => return answer(Verdict::Error, why.clone()),
        None => return answer(Verdict::Error, "not calibrated".to_owned()),
    };
    let (result, at) = if called.diff {
        match target(task, run) {
            Ok(at) => (at.result, Some(at)),
            Err((verdict, reason)) => return answer(verdict, reason),
        }
    } else {
        match &run.result {
            Some(result) => (result, None),
            None => return answer(Verdict::Fail, NO_RESULT.to_owned()),
        }
    };
    let Some(budget) = judging.budget else {
        return answer(
            Verdict::Error,
            "a judge costs money: give --budget USD".to_owned(),
        );
    };
    if judging.spent >= budget {
        return answer(
            Verdict::Error,
            "over budget: the judges spent the budget".to_owned(),
        );
    }
    let diff = match at
        .map(|at| diff(home, at.repo, at.base, at.head))
        .transpose()
    {
        Ok(diff) => diff,
        Err(why) => return answer(Verdict::Error, why),
    };
    let read = judge::Read {
        request: &task.request,
        result,
        diff: diff.as_deref(),
        lessons: &run.lessons,
    };
    let asked = judge::ask(
        &called,
        &home.join("scores"),
        &read,
        budget - judging.spent,
        &judging.env,
    );
    judging.spent += asked.cost;
    Graded {
        verdict: asked.verdict,
        reason: asked.reason,
        cost: asked.cost,
        judged: Some(Judged {
            model: called.model,
            calibration,
        }),
    }
}

/// What `head` changed since `base`, from Priory's clone of `repo` under `home`.
pub(crate) fn diff(home: &Path, repo: &str, base: &str, head: &str) -> Result<String, String> {
    let clone = home.join("repos").join(repo);
    let output = git(&clone)
        .args(["diff", "--no-color", "--no-ext-diff", base, head, "--"])
        .output()
        .map_err(|why| format!("cannot run git: {why}"))?;
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(format!("cannot read the diff of {head}: {why}"));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The data of the message that asked for task `id`, as JSON, or a line that says it is gone.
pub(crate) fn request(db: &Connection, id: i64) -> rusqlite::Result<String> {
    let data: Option<String> = db
        .query_row(
            "SELECT data FROM inbox WHERE task = ?1 ORDER BY seq LIMIT 1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(data
        .and_then(|data| serde_json::from_str::<Value>(&data).ok())
        .map(|data| serde_json::to_string_pretty(&data).unwrap_or_default())
        .unwrap_or_else(|| "(the request is not in the inbox)".to_owned()))
}

/// Runs the `command` scorer `scorer` of the factory folder `dir` on the commit `at.head` of
/// `at.repo`, from Priory's clone under `home`, against the start commit `at.base`, with
/// `at.result` as the result it reads. `gated` says whether a gate holds the result.
pub fn on_commit(
    dir: &Path,
    home: &Path,
    at: &Target,
    scorer: &Scorer,
    gated: bool,
) -> (Verdict, String) {
    let Target {
        repo,
        base,
        head,
        result,
    } = *at;
    let error = |reason: String| (Verdict::Error, reason);
    let Some(program) = &scorer.run else {
        return error("the scorer names no `run`".to_owned());
    };
    let program = match inside(dir, program) {
        Ok(program) => program,
        Err(why) => return error(why),
    };
    let clone = home.join("repos").join(repo);
    if !clone.is_dir() {
        return error(format!("no clone at {}", clone.display()));
    }
    let scratch = home.join("scores").join(uuid::Uuid::new_v4().to_string());
    let added = git(&clone)
        .args(["worktree", "add", "--quiet", "--detach"])
        .arg(&scratch)
        .arg(head)
        .output();
    match added {
        Ok(output) if output.status.success() => {}
        Ok(output) => {
            let why = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return error(format!("cannot check out {head}: {why}"));
        }
        Err(why) => return error(format!("cannot run git: {why}")),
    }
    let answer = run_command(&program, &scratch, at, scorer.timeout(), gated);
    if let Err(why) = priory_runtime::worktrees::remove_checkout(&clone, &scratch) {
        eprintln!("priory: the scorer's checkout: {why}");
    }
    answer
}

/// Runs `program` in `dir` with a cleared environment, and reads its exit code as the verdict.
fn run_command(
    program: &Path,
    dir: &Path,
    at: &Target,
    timeout: Duration,
    gated: bool,
) -> (Verdict, String) {
    let Target {
        base, head, result, ..
    } = *at;
    let error = |reason: String| (Verdict::Error, reason);
    let file = dir.with_extension("result.json");
    let log = dir.with_extension("log");
    if let Err(why) = std::fs::write(&file, result.to_string()) {
        return error(format!("{}: {why}", file.display()));
    }
    let mut command = script::Env::cleared().command(program);
    // Without PATH and HOME, a scorer could not find the toolchain the gate needs.
    for name in ["PATH", "HOME"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .env("PRIORY_SCORE_BASE", base)
        .env("PRIORY_SCORE_HEAD", head)
        .env("PRIORY_SCORE_RESULT", &file);
    let answer = match script::spawn_command(command, dir, &log, timeout) {
        Err(why) => error(why),
        Ok(mut running) => loop {
            if let Some((status, output)) = running.poll() {
                let last = output.lines().last().unwrap_or_default().trim().to_owned();
                let reason = |fallback: &str| match last.is_empty() {
                    true => fallback.to_owned(),
                    false => last.clone(),
                };
                break match status.as_str() {
                    "exit 0" => (Verdict::Pass, reason("exit 0")),
                    "exit 1" => (Verdict::Fail, reason("exit 1")),
                    "exit 3" => (unless_gated(gated), reason("exit 3")),
                    _ if last.is_empty() => error(status),
                    _ => error(format!("{status}: {last}")),
                };
            }
            std::thread::sleep(Duration::from_millis(50));
        },
    };
    let _ = std::fs::remove_file(&file);
    answer
}

/// `run` resolved in the factory folder `dir`, refused when it leads outside it, as through `..`
/// or a symbolic link.
pub(crate) fn inside(dir: &Path, run: &Path) -> Result<std::path::PathBuf, String> {
    let shown = run.display();
    let folder = dir
        .canonicalize()
        .map_err(|why| format!("cannot read the factory folder: {why}"))?;
    let program = dir
        .join(run)
        .canonicalize()
        .map_err(|why| format!("`run` names {shown}, which cannot be read: {why}"))?;
    if !program.starts_with(&folder) {
        return Err(format!(
            "`run` names {shown}, which leads outside the factory folder"
        ));
    }
    Ok(program)
}
