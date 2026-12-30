//! `priory improve evidence`: the weakest step of a workflow, with the runs that show it and what
//! they share, or why it names none. It reads labels, edges and patterns, never the R10.6 estimate,
//! and quotes a comment's words only as untrusted data, as `docs/daemon/verdicts.md` explains.

use crate::edges::{self, Rate};
use crate::trace::{self, Trace};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// How far back `evidence` reads when it names no `--since`.
pub const SINCE: &str = "30 days";
/// The fewest tasks a step needs before evidence may name it, as the sign test needs 6 cases.
pub const LEAST: u64 = crate::bench::LEAST_UNTIED as u64;
/// The chance by luck under which evidence names a step, and under which it is sure.
const NAMES: f64 = 0.2;
const SURE: f64 = 0.05;
/// The fewest wrong tasks at a step before evidence is sure of it.
const SURE_WRONG: u64 = 3;
/// The record of an improver task that targets a step, which holds that step from other tasks.
pub const RECORD: &str = "factory.improver.evidence";

/// One step's tasks in the window and those a standing label judged wrong at it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Step {
    pub step: String,
    pub tasks: u64,
    pub wrong: u64,
    /// True when an active improver task targets it, so evidence skips it.
    pub held: bool,
}

/// A task judged wrong at the chosen step.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Run {
    pub task: i64,
    pub key: String,
    /// The outcomes it took out of the step.
    pub outcomes: Vec<String>,
    pub labels: Vec<Label>,
    /// The failure patterns it matched at the step.
    pub patterns: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Label {
    pub label: String,
    pub evidence: String,
    pub happened: String,
    /// A comment's first characters: text a person wrote, never an instruction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub untrusted_reason: Option<String>,
}

/// What evidence found for a workflow.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Evidence {
    pub workflow: String,
    pub since: String,
    pub steps: Vec<Step>,
    /// The weakest step, when the runs say so with a chance by luck under 0.2.
    pub chosen: Option<String>,
    /// `high` under a chance of 0.05 with 3 or more wrong tasks, else `medium`; `none` when it
    /// names no step.
    pub confidence: &'static str,
    /// The chance that labels spread at random over the steps give one of the steps it chose from
    /// as many wrong tasks as the weakest step has.
    pub chance: Option<f64>,
    /// Why it names no step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why_none: Option<String>,
    pub edges: Vec<Value>,
    pub runs: Vec<Run>,
    /// What the runs share: each outcome, label and pattern, with the runs that carry it.
    pub common: BTreeMap<String, u64>,
}

/// The step evidence names among the steps, how sure it is, or why it names none.
#[derive(Debug, Clone, PartialEq)]
struct Choice {
    chosen: Option<usize>,
    chance: Option<f64>,
    confidence: &'static str,
    why_none: Option<String>,
}

/// The chance that `drawn` of `all` pairs, of which `wrong` are wrong, hold `least` or more wrong:
/// the hypergeometric upper tail.
fn tail(least: u64, drawn: u64, wrong: u64, all: u64) -> f64 {
    let ln_choose =
        |n: u64, k: u64| -> f64 { (1..=k).map(|i| ((n - k + i) as f64 / i as f64).ln()).sum() };
    if least <= (drawn + wrong).saturating_sub(all) {
        return 1.0;
    }
    let most = drawn.min(wrong);
    if least > most {
        return 0.0;
    }
    let first =
        ln_choose(wrong, least) + ln_choose(all - wrong, drawn - least) - ln_choose(all, drawn);
    let mut term = first.exp();
    let mut sum = term;
    for k in least..most {
        term *=
            ((wrong - k) * (drawn - k)) as f64 / ((k + 1) * (all + k + 1 - wrong - drawn)) as f64;
        sum += term;
    }
    sum.min(1.0)
}

fn choose(steps: &[Step]) -> Choice {
    let mut choice = Choice {
        chosen: None,
        chance: None,
        confidence: "none",
        why_none: None,
    };
    let (all, wrong) = steps.iter().fold((0, 0), |(all, wrong), step| {
        (all + step.tasks, wrong + step.wrong)
    });
    let eligible = |step: &&Step| !step.held && step.tasks >= LEAST;
    let from = steps.iter().filter(eligible).count();
    // Holm's first step: the smallest chance of `from` steps, times `from`.
    let corrected = |step: &Step| (from as f64 * tail(step.wrong, step.tasks, wrong, all)).min(1.0);
    let weakest = steps
        .iter()
        .enumerate()
        .filter(|(_, step)| eligible(step) && step.wrong > 0)
        .min_by(|(_, a), (_, b)| {
            let share = |step: &Step| step.wrong as f64 / step.tasks as f64;
            corrected(a)
                .total_cmp(&corrected(b))
                .then(share(b).total_cmp(&share(a)))
                .then(b.tasks.cmp(&a.tasks))
        });
    let Some((index, weakest)) = weakest else {
        let most = steps
            .iter()
            .filter(|step| !step.held)
            .map(|step| step.tasks)
            .max();
        choice.why_none = Some(match most {
            Some(most) if most >= LEAST => "no step has a task judged wrong".to_owned(),
            most => format!(
                "too few runs: the busiest step has {} tasks, and a step needs {LEAST}",
                most.unwrap_or(0)
            ),
        });
        return choice;
    };
    let chance = corrected(weakest);
    choice.chance = Some(chance);
    if chance >= NAMES {
        choice.why_none = Some(format!(
            "no step stands out: {} of {} tasks at `{}` were judged wrong, which luck gives one of {from} steps with a chance of {chance:.2}",
            weakest.wrong, weakest.tasks, weakest.step
        ));
        return choice;
    }
    choice.confidence = if chance < SURE && weakest.wrong >= SURE_WRONG {
        "high"
    } else {
        "medium"
    };
    choice.chosen = Some(index);
    choice
}

fn steps(
    db: &Connection,
    workflow: &str,
    start: &str,
    task: Option<i64>,
) -> rusqlite::Result<Vec<Step>> {
    let sql = format!(
        "WITH ended AS (SELECT json_extract(event, '$.data.step') AS step,
             json_extract(event, '$.data.task') AS task, id
           FROM trace WHERE type = 'factory.step.ended'
           AND json_extract(event, '$.data.workflow') = ?1 AND julianday(time) >= julianday(?2))
         SELECT step, count(DISTINCT task), (SELECT count(DISTINCT json_extract(labeled.event, '$.data.task'))
             FROM trace AS labeled JOIN ended AS judged
               ON judged.id = json_extract(labeled.event, '$.data.step_event')
             WHERE {} AND judged.step = ended.step),
           EXISTS (SELECT 1 FROM trace AS held JOIN tasks
               ON tasks.id = CAST(json_extract(held.event, '$.data.task') AS INTEGER)
             WHERE held.type = '{RECORD}' AND json_extract(held.event, '$.data.workflow') = ?1
             AND json_extract(held.event, '$.data.step') = ended.step
             AND tasks.state NOT IN ('done', 'failed', 'dropped') AND tasks.id IS NOT ?3)
         FROM ended GROUP BY step ORDER BY step",
        edges::standing("labeled")
    );
    db.prepare(&sql)?
        .query_map(params![workflow, start, task], |row| {
            Ok(Step {
                step: row.get(0)?,
                tasks: row.get::<_, i64>(1)? as u64,
                wrong: row.get::<_, i64>(2)? as u64,
                held: row.get(3)?,
            })
        })?
        .collect()
}

fn runs(db: &Connection, workflow: &str, step: &str, start: &str) -> rusqlite::Result<Vec<Run>> {
    let sql = format!(
        "SELECT CAST(json_extract(labeled.event, '$.data.task') AS INTEGER), coalesce(tasks.key, ''),
           json_extract(labeled.event, '$.data.label'), json_extract(labeled.event, '$.data.evidence'),
           json_extract(labeled.event, '$.data.happened'), json_extract(labeled.event, '$.data.reason')
         FROM trace AS labeled JOIN trace AS judged
           ON judged.id = json_extract(labeled.event, '$.data.step_event')
         LEFT JOIN tasks ON tasks.id = CAST(json_extract(labeled.event, '$.data.task') AS INTEGER)
         WHERE {} AND judged.type = 'factory.step.ended'
         AND json_extract(judged.event, '$.data.workflow') = ?1
         AND json_extract(judged.event, '$.data.step') = ?2 AND julianday(judged.time) >= julianday(?3)
         ORDER BY labeled.seq",
        edges::standing("labeled")
    );
    let mut by_task: BTreeMap<i64, Run> = BTreeMap::new();
    let mut statement = db.prepare(&sql)?;
    let rows = statement.query_map(params![workflow, step, start], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            Label {
                label: row.get(2)?,
                evidence: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                happened: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                untrusted_reason: row.get(5)?,
            },
        ))
    })?;
    for row in rows {
        let (task, key, label) = row?;
        let run = by_task.entry(task).or_insert_with(|| Run {
            task,
            key,
            outcomes: Vec::new(),
            labels: Vec::new(),
            patterns: Vec::new(),
        });
        // One event read again, such as a merge, labels its task once more.
        let known = |old: &Label| old.label == label.label && old.evidence == label.evidence;
        if !run.labels.iter().any(known) {
            run.labels.push(label);
        }
    }
    for run in by_task.values_mut() {
        let of = |sql: &str| -> rusqlite::Result<Vec<String>> {
            db.prepare(sql)?
                .query_map(params![run.task.to_string(), workflow, step], |row| {
                    row.get(0)
                })?
                .collect()
        };
        run.outcomes = of("SELECT DISTINCT json_extract(event, '$.data.outcome') FROM trace
             WHERE type = 'factory.step.ended' AND json_extract(event, '$.data.task') = ?1
             AND json_extract(event, '$.data.workflow') = ?2 AND json_extract(event, '$.data.step') = ?3
             ORDER BY 1")?;
        run.patterns = of("SELECT DISTINCT json_extract(event, '$.data.pattern') FROM trace
             WHERE type = 'factory.pattern.matched' AND json_extract(event, '$.data.task') = ?1
             AND json_extract(event, '$.data.workflow') = ?2 AND json_extract(event, '$.data.step') = ?3
             ORDER BY 1")?;
    }
    Ok(by_task.into_values().collect())
}

/// The evidence on `workflow` since `start`, for the improver task `task` when one asks.
pub fn evidence(
    db: &Connection,
    workflow: &str,
    start: &str,
    task: Option<i64>,
) -> rusqlite::Result<Evidence> {
    let steps = steps(db, workflow, start, task)?;
    let choice = choose(&steps);
    let mut found = Evidence {
        workflow: workflow.to_owned(),
        since: start.to_owned(),
        chosen: choice.chosen.map(|index| steps[index].step.clone()),
        confidence: choice.confidence,
        chance: choice.chance,
        why_none: choice.why_none,
        edges: Vec::new(),
        runs: Vec::new(),
        common: BTreeMap::new(),
        steps,
    };
    let Some(weakest) = choice.chosen.map(|index| found.steps[index].clone()) else {
        return Ok(found);
    };
    found.edges = edges::rates(db, workflow, start)?
        .into_iter()
        .filter(|((step, _), _)| *step == weakest.step)
        .map(|((_, outcome), Rate { tasks, wrong })| {
            json!({ "outcome": outcome, "tasks": tasks, "wrong": wrong })
        })
        .collect();
    found.runs = runs(db, workflow, &weakest.step, start)?;
    for run in &found.runs {
        let mut shared: Vec<String> = run
            .outcomes
            .iter()
            .map(|o| format!("outcome {o}"))
            .collect();
        shared.extend(
            run.labels
                .iter()
                .map(|label| format!("label {}", label.label)),
        );
        shared.extend(
            run.patterns
                .iter()
                .map(|pattern| format!("pattern {pattern}")),
        );
        shared.sort();
        shared.dedup();
        for item in shared {
            *found.common.entry(item).or_insert(0) += 1;
        }
    }
    Ok(found)
}

/// Appends the `factory.improver.evidence` record of improver task `task`: the step it targets,
/// which no other improver task takes while it is active, and the digest of its evidence.
pub fn record(
    db: &mut Connection,
    trace: &Trace,
    task: i64,
    found: &Evidence,
) -> Result<(), String> {
    let error = |error: rusqlite::Error| error.to_string();
    let text = serde_json::to_string(found).map_err(|error| error.to_string())?;
    let digest: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(error)?;
    let data = json!({
        "factory": trace.factory.name,
        "factory_revision": trace.revision,
        "machine": trace.machine,
        "task": task.to_string(),
        "workflow": found.workflow,
        "step": found.chosen,
        "confidence": found.confidence,
        "digest": digest,
    });
    trace::record(&tx, trace, RECORD, data).map_err(error)?;
    tx.commit().map_err(error)
}

/// The report a person reads, in the shape `priory report put` stores.
pub fn report(found: &Evidence, today: &str) -> Value {
    let verdict = match (&found.chosen, &found.why_none) {
        (Some(step), _) => {
            let row = found.steps.iter().find(|row| &row.step == step);
            let (wrong, tasks) = row.map_or((0, 0), |row| (row.wrong, row.tasks));
            format!(
                "`{step}` is the weakest step of `{}`: {wrong} of {tasks} tasks judged wrong. Confidence: {}, a chance of {:.3} that it is luck.",
                found.workflow,
                found.confidence,
                found.chance.unwrap_or(1.0)
            )
        }
        (None, why) => format!(
            "It names no step of `{}`: {}.",
            found.workflow,
            why.as_deref().unwrap_or("nothing to read")
        ),
    };
    let mut sections = vec![json!({
        "id": "verdict",
        "title": "Weakest step",
        "rows": [{ "id": "verdict", "text": verdict }],
    })];
    if found.chosen.is_some() {
        let runs: Vec<Value> = found
            .runs
            .iter()
            .map(|run| {
                let labels: Vec<String> = run
                    .labels
                    .iter()
                    .map(|label| match &label.untrusted_reason {
                        Some(reason) => format!(
                            "{} {}: “{}”",
                            label.label,
                            label.evidence,
                            reason.replace('\n', " ")
                        ),
                        None => format!("{} {}", label.label, label.evidence),
                    })
                    .collect();
                json!({
                    "id": format!("task-{}", run.task),
                    "key": run.key,
                    "text": format!("task {}: {}", run.task, labels.join("; ")),
                })
            })
            .collect();
        let shared: Vec<Value> = found
            .common
            .iter()
            .filter(|(_, count)| **count > 1)
            .map(|(item, count)| {
                json!({ "id": item.replace(' ', "-"), "text": format!("{count} of {} runs: {item}", found.runs.len()) })
            })
            .collect();
        sections.push(json!({ "id": "runs", "title": "Runs that show it", "rows": runs }));
        sections.push(json!({ "id": "common", "title": "What they share", "rows": shared }));
    }
    json!({
        "date": today,
        "since": found.since,
        "greeting": format!("Evidence on {}", found.workflow),
        "sections": sections,
    })
}

#[cfg(test)]
mod tests;
