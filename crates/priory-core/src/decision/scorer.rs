//! The `decision` scorer: asks a calibrated decision model whether a change does what was asked,
//! as a cheaper judge. docs/daemon/score.md says how its answer becomes a verdict, and
//! docs/daemon/decisions.md how the scorer shares the decision points' calibration and caps.

use super::{Answer, Point, calibration, parse, sha256, store};
use crate::judge::{self, Calibration, Row};
use crate::score::{self, Gauge, Judged, Judging, Run, Task, Verdict};
use priory_factory::factory::{Factory, ScoreKind, ScoreOn, Scorer};
use priory_factory::labels;
use priory_factory::rules;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

/// The decision point of every decision scorer; the record's `scorer` names which one.
pub(crate) const POINT: &str = "scorer";

/// The one question a decision scorer asks.
const QUESTION: &str = "does";

const NOUL: [&str; 2] = ["yes", "no"];

/// The most bytes of state a decision scorer sends: a judge's diff limit.
const STATE_LIMIT: usize = 100_000;

/// The question about a change, whose request, result and diff `state` holds.
fn question(state: Value) -> Value {
    json!({
        "state": state,
        "questions": { QUESTION: {
            "type": "noul",
            "instructions": "Does this change do what the request asked?",
        }},
    })
}

/// The verdict an answer gives at `threshold`: `yes` at or above it passes, `no` at or above it
/// fails, and anything else is no score.
pub(crate) fn band(answer: &Answer, threshold: f64) -> (Verdict, String) {
    let (choice, probability) = (answer.choice.as_str(), answer.probability);
    match choice {
        "yes" if probability >= threshold => (
            Verdict::Pass,
            format!("the decision model answered yes at {probability}"),
        ),
        "no" if probability >= threshold => (
            Verdict::Fail,
            format!("the decision model answered no at {probability}"),
        ),
        _ => (
            Verdict::Error,
            format!("no score: unsure: {choice} at {probability}, under the threshold {threshold}"),
        ),
    }
}

/// The model a decision scorer's calibration measured, and what it agreed on; or why its verdicts
/// do not count, which starts with `not calibrated`.
pub type Calibrated = Result<(String, Calibration), String>;

/// A decision scorer with the paths of its model and cases, and the point its calibration is
/// tied to.
struct Opened<'a> {
    scorer: &'a Scorer,
    cases: PathBuf,
    point: Point<'a>,
}

fn open<'a>(factory: &'a Factory, name: &'a str) -> Result<Opened<'a>, String> {
    let loaded = factory
        .scorers
        .get(name)
        .ok_or_else(|| format!("no scorer {name} in scorers/"))?;
    let scorer = &loaded.value;
    if scorer.kind != ScoreKind::Decision {
        return Err(format!(
            "the scorer {name} is of kind {}, not decision",
            scorer.kind.name()
        ));
    }
    let run = scorer.run.as_deref().ok_or("the scorer names no `run`")?;
    let program = score::inside(&factory.dir, run)?;
    let evaluation = scorer.evaluation.as_deref().ok_or_else(|| {
        format!("the decision scorer {name} names no `evaluation`: give it a file of labeled cases")
    })?;
    let cases = rules::beside(factory, loaded, evaluation)
        .map_err(|why| format!("`evaluation` names {why}"))?;
    let read = |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let mut hashed = run.to_string_lossy().into_owned().into_bytes();
    hashed.extend(question(Value::Null).to_string().into_bytes());
    hashed.extend(read(&program)?);
    let point = Point {
        name: POINT,
        scorer: Some(name),
        threshold: scorer.threshold(),
        agreement: scorer.agreement(),
        run_sha256: sha256(&hashed),
        cases_sha256: sha256(&read(&cases)?),
    };
    Ok(Opened {
        scorer,
        cases,
        point,
    })
}

/// The decision scorer `name`'s calibration when its verdicts count: the latest stored for its
/// current model file, cases and threshold, at or above its `agreement`, with no costly miss.
pub fn calibrated(db: &Connection, factory: &Factory, name: &str) -> Calibrated {
    let stored = calibration(db, open(factory, name).map(|opened| opened.point))?;
    let calibration = Calibration {
        agreed: stored.agreed.max(0) as usize,
        cases: stored.cases.max(0) as usize,
        spent: 0.0,
    };
    Ok((stored.model, calibration))
}

/// The calls the decision scorer `name` made today, failed ones too.
pub(crate) fn calls_today(db: &Connection, name: &str) -> rusqlite::Result<u32> {
    db.query_row(
        "SELECT count(*) FROM trace WHERE type = 'factory.decision.answered'
           AND json_extract(event, '$.data.called') = 1
           AND json_extract(event, '$.data.point') = ?1
           AND json_extract(event, '$.data.scorer') = ?2
           AND date(time, 'localtime') = date('now', 'localtime')",
        params![POINT, name],
        |row| row.get(0),
    )
}

/// A decision scorer's verdict on one run, and the `factory.decision.answered` record of its call
/// or fallback, none when code gave the verdict before any model could.
pub(crate) struct Graded {
    pub verdict: Verdict,
    pub reason: String,
    pub judged: Option<Judged>,
    pub answered: Option<Value>,
}

/// Grades `run` of `task` with the decision scorer `gauge`, whose model lives in the factory
/// folder `dir`. `home` holds Priory's clones. Every fallback is an error that says why, never a
/// guess.
pub(crate) fn grade(
    dir: &Path,
    home: &Path,
    task: &Task,
    gauge: &Gauge,
    run: &Run,
    judging: &mut Judging,
) -> Graded {
    let scorer = &gauge.scorer;
    let started = Instant::now();
    let code = |verdict, reason| Graded {
        verdict,
        reason,
        judged: None,
        answered: None,
    };
    let mut record = json!({
        "point": POINT, "scorer": gauge.name, "item": run.id.to_string(),
        "acted": false, "called": false,
    });
    let (result, at) = if scorer.on == ScoreOn::Diff {
        match score::target(task, run) {
            Ok(at) => (at.result, Some(at)),
            Err((verdict, reason)) => return code(verdict, reason),
        }
    } else {
        match &run.result {
            Some(result) => (result, None),
            None => return code(Verdict::Fail, score::NO_RESULT.to_owned()),
        }
    };
    let fallback = |why: String, record: &mut Value| {
        record["why"] = json!(why);
        record["millis"] = json!(started.elapsed().as_millis() as u64);
        if let Value::Object(fields) = record {
            fields.retain(|_, value| !value.is_null());
        }
        Graded {
            verdict: Verdict::Error,
            reason: format!("no score: {why}"),
            judged: None,
            answered: Some(record.take()),
        }
    };
    let (model, calibration) = match &gauge.decision {
        Some(Ok(calibrated)) => calibrated.clone(),
        Some(Err(why)) => return fallback(why.clone(), &mut record),
        None => return fallback("not calibrated".to_owned(), &mut record),
    };
    let calls = judging.calls.entry(gauge.name.clone()).or_default();
    if *calls >= scorer.daily_calls() {
        let why = format!("the day's {} calls are spent", scorer.daily_calls());
        return fallback(why, &mut record);
    }
    let diff = match at
        .map(|at| score::diff(home, at.repo, at.base, at.head))
        .transpose()
    {
        Ok(diff) => diff,
        Err(why) => return code(Verdict::Error, why),
    };
    let mut state = json!({ "request": task.request, "result": result });
    if let Some(diff) = diff {
        state["diff"] = json!(diff);
    }
    if state.to_string().len() > STATE_LIMIT {
        let why = format!("the change is over {STATE_LIMIT} bytes");
        return fallback(why, &mut record);
    }
    *calls += 1;
    record["called"] = json!(true);
    let answer = call(dir, scorer, &question(state));
    let answer = match answer {
        Ok(answer) => answer,
        Err(why) => return fallback(why, &mut record),
    };
    record["model"] = json!(answer.model);
    record["choice"] = json!(answer.choice);
    record["probability"] = json!(answer.probability);
    record["input_tokens"] = json!(answer.input_tokens);
    if answer.model != model {
        let why = format!("answered by {}, calibrated on {model}", answer.model);
        return fallback(why, &mut record);
    }
    let (verdict, reason) = band(&answer, scorer.threshold());
    if verdict == Verdict::Error {
        let why = reason.trim_start_matches("no score: ").to_owned();
        return fallback(why, &mut record);
    }
    record["acted"] = json!(true);
    record["millis"] = json!(started.elapsed().as_millis() as u64);
    if let Value::Object(fields) = &mut record {
        fields.retain(|_, value| !value.is_null());
    }
    Graded {
        verdict,
        reason,
        judged: Some(Judged { model, calibration }),
        answered: Some(record),
    }
}

/// Runs the scorer's decision model on `question`, with its key and no other secret.
fn call(dir: &Path, scorer: &Scorer, question: &Value) -> Result<Answer, String> {
    let run = scorer.run.as_deref().ok_or("the scorer names no `run`")?;
    let mut command = Command::new(score::inside(dir, run)?);
    command.current_dir(dir);
    let stdout = super::run(
        command,
        scorer.key_env.as_deref(),
        question,
        scorer.timeout(),
    )?;
    parse(&stdout, QUESTION, &NOUL)
}

/// What a decision scorer's calibration measured, and why it stored nothing, if it did not.
pub struct Measured {
    pub rows: Vec<Row>,
    pub needs: f64,
    pub refused: Option<String>,
}

impl Measured {
    pub fn agreed(&self) -> usize {
        self.rows.iter().filter(|row| row.agreed()).count()
    }

    pub fn agreement(&self) -> f64 {
        self.agreed() as f64 / self.rows.len().max(1) as f64
    }

    /// The cases a person failed that the model passed at the threshold: each one a change the
    /// scorer would have let through.
    pub fn misses(&self) -> Vec<&str> {
        self.rows
            .iter()
            .filter(|row| row.label == labels::Label::Fail && row.verdict == Verdict::Pass)
            .map(|row| row.case.as_str())
            .collect()
    }

    pub fn counts(&self) -> bool {
        self.refused.is_none() && self.agreement() >= self.needs && self.misses().is_empty()
    }

    /// The line after the table.
    pub fn line(&self) -> String {
        let measured = format!(
            "agreement: {}/{} labeled cases, {}, needs {}",
            self.agreed(),
            self.rows.len(),
            judge::percent(self.agreement()),
            judge::percent(self.needs)
        );
        let misses = self.misses();
        if self.refused.is_none() && !misses.is_empty() {
            return format!(
                "{measured}: not calibrated: it passed {} at the threshold",
                misses.join(", ")
            );
        }
        match self.counts() {
            true => format!("{measured}: calibrated"),
            false => format!("{measured}: not calibrated"),
        }
    }
}

/// `priory score --calibrate` on a decision scorer: asks the model each labeled case and, when
/// every call answered with one model, appends a `factory.decision.calibrated` record. These calls
/// do not count toward `daily_calls`.
pub fn calibrate(db: &mut Connection, factory: &Factory, name: &str) -> Result<Measured, String> {
    let opened = open(factory, name)?;
    let scorer = opened.scorer;
    let cases =
        labels::load(&opened.cases).map_err(|why| format!("{}: {why}", opened.cases.display()))?;
    let mut measured = Measured {
        rows: Vec::new(),
        needs: scorer.agreement(),
        refused: None,
    };
    let mut models = BTreeSet::new();
    for case in &cases.cases {
        let mut state = json!({ "request": case.request, "result": case.result });
        if scorer.on == ScoreOn::Diff {
            state["diff"] = json!(case.diff);
        }
        let (verdict, reason) = match call(&factory.dir, scorer, &question(state)) {
            Ok(answer) => {
                models.insert(answer.model.clone());
                band(&answer, scorer.threshold())
            }
            Err(why) => {
                if measured.refused.is_none() {
                    measured.refused = Some(format!("the call for {} failed", case.name));
                }
                (Verdict::Error, why)
            }
        };
        measured.rows.push(Row {
            case: case.name.clone(),
            label: case.verdict,
            verdict,
            reason,
        });
    }
    if measured.refused.is_none() && models.len() > 1 {
        let models: Vec<&str> = models.iter().map(String::as_str).collect();
        measured.refused = Some(format!("{} answered, not one model", models.join(" and ")));
    }
    if measured.refused.is_some() {
        return Ok(measured);
    }
    let model = models.into_iter().next().unwrap_or_default();
    let stored = json!({
        "cases": measured.rows.len(),
        "agreed": measured.agreed(),
        "agreement": (measured.agreement() * 10_000.0).round() / 10_000.0,
        "needs": measured.needs,
        "misses": measured.misses(),
    });
    store(db, factory, &opened.point, &model, stored)?;
    Ok(measured)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(choice: &str, probability: f64) -> Answer {
        Answer {
            model: "jev-1.14.0".to_owned(),
            choice: choice.to_owned(),
            probability,
            input_tokens: None,
        }
    }

    #[test]
    fn a_sure_yes_passes_a_sure_no_fails_and_anything_between_is_no_score() {
        let verdicts: Vec<Verdict> = [
            ("yes", 0.9),
            ("yes", 0.97),
            ("no", 0.9),
            ("no", 1.0),
            ("yes", 0.89),
            ("no", 0.6),
        ]
        .into_iter()
        .map(|(choice, probability)| band(&answer(choice, probability), 0.9).0)
        .collect();

        assert_eq!(
            verdicts,
            [
                Verdict::Pass,
                Verdict::Pass,
                Verdict::Fail,
                Verdict::Fail,
                Verdict::Error,
                Verdict::Error
            ]
        );
        assert_eq!(
            band(&answer("yes", 0.6), 0.9).1,
            "no score: unsure: yes at 0.6, under the threshold 0.9"
        );
    }
}
