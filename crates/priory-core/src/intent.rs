//! The `intent` scorer: asks a decision model yes or no questions drawn from the intent and the
//! no-op cases of the task's trigger, and judges the task's latest finished run by the answers.
//! docs/daemon/score.md says what it asks and how it answers, and how its calibration counts.

use crate::judge::{self, Calibration, Row};
use crate::score::{Judged, Run, Task, Verdict};
use crate::trace::{self, Trace};
use priory_factory::factory::{Factory, ScoreKind, Scorer};
use priory_factory::labels::{self, Labels};
use priory_factory::rules;
use priory_runtime::{room, runtime, transcript};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// What the decision model may answer each question.
const OPTIONS: [&str; 3] = ["YES", "NO", "UNKNOWN"];

/// The question about the intent; each no-op case's is `noop-<n>`, from 1.
const INTENT: &str = "intent";

/// What an intent scorer answered for one run: its verdict, its line of why, what the trace
/// record keeps of the call, and the calibration its verdict rests on when it counts.
pub(crate) struct Graded {
    pub verdict: Verdict,
    pub reason: String,
    pub record: Option<Value>,
    pub judged: Option<Judged>,
}

fn graded(verdict: Verdict, reason: impl Into<String>, record: Option<Value>) -> Graded {
    Graded {
        verdict,
        reason: reason.into(),
        record,
        judged: None,
    }
}

/// The model an intent scorer's calibration measured, and what it agreed on; or why its verdicts
/// do not count, which starts with `not calibrated`.
pub type Calibrated = Result<(String, Calibration), String>;

/// The questions about a task whose trigger has `intent` and `noop`, about `state`.
fn questions(intent: Option<&str>, noop: &[String], state: Value) -> Value {
    let criteria = |yes: &str, no: &str| {
        json!({
            "YES": yes,
            "NO": no,
            "UNKNOWN": "The state does not say",
        })
    };
    let mut asked = Map::new();
    if let Some(intent) = intent {
        asked.insert(
            INTENT.to_owned(),
            json!({
                "type": "choice",
                "instructions": format!("Did the task's work serve this intent? {intent}"),
                "criteria": criteria("It served the intent", "It did not serve the intent"),
            }),
        );
    }
    for (at, case) in noop.iter().enumerate() {
        asked.insert(
            format!("noop-{}", at + 1),
            json!({
                "type": "choice",
                "instructions": format!(
                    "Is the request this case, which must create no ask and no write? {case}"
                ),
                "criteria": criteria("The request is this case", "The request is not this case"),
            }),
        );
    }
    json!({ "state": state, "questions": asked })
}

/// Grades `run` of `task` with the intent scorer `scorer`, whose decision model lives in the
/// factory folder `dir`. A call that fails is `not evaluated`, never `UNKNOWN`. Its record is
/// `calibrated` when `calibration` counts and the model it measured answered.
pub(crate) fn grade(
    dir: &Path,
    scorer: &Scorer,
    task: &Task,
    run: &Run,
    calibration: Option<&Calibrated>,
) -> Graded {
    let mut graded = verdict(dir, scorer, task, run);
    let Some(record) = graded.record.as_mut() else {
        return graded;
    };
    if record["evaluated"] != true {
        return graded;
    }
    let counts = match calibration {
        Some(Ok((model, calibration))) if record["model"] == model.as_str() => Some(Judged {
            model: model.clone(),
            calibration: calibration.clone(),
        }),
        _ => None,
    };
    record["calibrated"] = json!(counts.is_some());
    graded.judged = counts;
    graded
}

/// The verdict of the intent scorer `scorer` on `run` of `task`, before its calibration is read.
fn verdict(dir: &Path, scorer: &Scorer, task: &Task, run: &Run) -> Graded {
    let (intent, noop) = (task.intent.as_deref(), &task.noop);
    if intent.is_none() && noop.is_empty() {
        return graded(
            Verdict::NotApplicable,
            "the task's trigger names no intent and no no-op case",
            None,
        );
    }
    if !run.latest {
        return graded(
            Verdict::NotApplicable,
            "an intent scorer grades the task's latest finished run",
            None,
        );
    }
    // A gate grades a result it has not stored yet, so its commit counts here.
    let named = run
        .result
        .as_ref()
        .is_some_and(|result| result["commit"].is_string());
    let (asked, wrote) = (task.asked, task.wrote || named);
    let state = json!({
        "request": task.request,
        "result": run.result,
        "asked": asked,
        "wrote": wrote,
    });
    let question = questions(intent, noop, state);
    let answers = match call(dir, scorer, &question) {
        Ok(answers) => answers,
        Err(why) => {
            return graded(
                Verdict::Error,
                format!("not evaluated: {why}"),
                Some(json!({ "evaluated": false })),
            );
        }
    };
    let choices: Map<String, Value> = answers
        .names
        .iter()
        .zip(&answers.choices)
        .map(|(name, choice)| (name.clone(), json!(choice)))
        .collect();
    let mut record = json!({
        "evaluated": true,
        "model": answers.model,
        "answers": choices,
        // A model that reports no usage is unavailable, not free.
        "input_tokens": answers.input_tokens.map_or(json!("unavailable"), |tokens| json!(tokens)),
    });
    let choice = |name: &str| {
        answers
            .names
            .iter()
            .position(|asked| asked == name)
            .map(|at| answers.choices[at].as_str())
    };
    let matched = noop
        .iter()
        .enumerate()
        .find(|(at, _)| choice(&format!("noop-{}", at + 1)) == Some("YES"));
    if let Some((_, case)) = matched {
        record["noop_case"] = json!(case);
        let made: Vec<&str> = [(asked, "asked"), (wrote, "wrote")]
            .into_iter()
            .filter_map(|(did, what)| did.then_some(what))
            .collect();
        return match made.as_slice() {
            [] => graded(
                Verdict::Pass,
                format!("no-op case \"{case}\" holds, and the task asked and wrote nothing"),
                Some(record),
            ),
            made => graded(
                Verdict::Fail,
                format!(
                    "no-op case \"{case}\" holds, but the task {}",
                    made.join(" and ")
                ),
                Some(record),
            ),
        };
    }
    let unknown = noop
        .iter()
        .enumerate()
        .find(|(at, _)| choice(&format!("noop-{}", at + 1)) == Some("UNKNOWN"));
    if let Some((_, case)) = unknown {
        return graded(
            Verdict::NotApplicable,
            format!("UNKNOWN whether no-op case \"{case}\" holds"),
            Some(record),
        );
    }
    let (verdict, reason) = match choice(INTENT) {
        None => (Verdict::Pass, "no no-op case holds"),
        Some("YES") => (Verdict::Pass, "the task served its trigger's intent"),
        Some("NO") => (Verdict::Fail, "the task did not serve its trigger's intent"),
        Some(_) => (
            Verdict::NotApplicable,
            "UNKNOWN whether the task served its trigger's intent",
        ),
    };
    graded(verdict, reason, Some(record))
}

/// Whether `task` raised an ask, and whether it wrote: a result that names a commit, or a pull
/// request.
pub(crate) fn attention(db: &Connection, task: i64) -> rusqlite::Result<(bool, bool)> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM asks WHERE task = ?1),
           EXISTS (SELECT 1 FROM results WHERE task = ?1 AND commit_sha IS NOT NULL)
             OR EXISTS (SELECT 1 FROM pull_requests WHERE task = ?1)",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

/// An intent scorer with its labeled cases read, and the hashes its calibration is tied to.
struct Opened<'a> {
    scorer: &'a Scorer,
    labels: Labels,
    run_sha256: String,
    cases_sha256: String,
}

/// Reads the intent scorer `name` of `factory`: its labeled cases, and its decision model's hash.
fn open<'a>(factory: &'a Factory, name: &str) -> Result<Opened<'a>, String> {
    let loaded = factory
        .scorers
        .get(name)
        .ok_or_else(|| format!("no scorer {name} in scorers/"))?;
    let scorer = &loaded.value;
    if scorer.kind != ScoreKind::Intent {
        return Err(format!(
            "the scorer {name} is of kind {}, not judge or intent",
            scorer.kind.name()
        ));
    }
    let run = scorer.run.as_deref().ok_or("the scorer names no `run`")?;
    let program = crate::score::inside(&factory.dir, run)?;
    let evaluation = scorer.evaluation.as_deref().ok_or_else(|| {
        format!("the intent scorer {name} names no `evaluation`: give it a file of labeled cases")
    })?;
    let cases_path = rules::beside(factory, loaded, evaluation)
        .map_err(|why| format!("`evaluation` names {why}"))?;
    let read = |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let labels =
        labels::load(&cases_path).map_err(|why| format!("{}: {why}", cases_path.display()))?;
    Ok(Opened {
        scorer,
        labels,
        run_sha256: judge::sha256(&read(&program)?),
        cases_sha256: judge::sha256(&read(&cases_path)?),
    })
}

/// The intent scorer `name`'s calibration when its verdicts count: the latest stored for its
/// current decision model and cases, at or above its `agreement`.
pub fn calibrated(db: &Connection, factory: &Factory, name: &str) -> Calibrated {
    let opened = open(factory, name).map_err(|why| format!("not calibrated: {why}"))?;
    let stored: Option<(String, i64, i64)> = db
        .query_row(
            "SELECT json_extract(event, '$.data.model'), json_extract(event, '$.data.agreed'),
               json_extract(event, '$.data.cases')
             FROM trace WHERE type = 'factory.scorer.calibrated'
               AND json_extract(event, '$.data.scorer') = ?1
               AND json_extract(event, '$.data.kind') = 'intent'
               AND json_extract(event, '$.data.run_sha256') = ?2
               AND json_extract(event, '$.data.cases_sha256') = ?3
             ORDER BY seq DESC LIMIT 1",
            params![name, opened.run_sha256, opened.cases_sha256],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|error| format!("not calibrated: {error}"))?;
    let Some((model, agreed, cases)) = stored else {
        return Err(format!(
            "not calibrated: no agreement stored for this decision model and cases: run priory score --calibrate {name}"
        ));
    };
    let calibration = Calibration {
        agreed: agreed.max(0) as usize,
        cases: cases.max(0) as usize,
        spent: 0.0,
    };
    let needs = opened.scorer.agreement();
    if calibration.agreement() < needs {
        return Err(format!(
            "not calibrated: it agreed on {}, under {}",
            calibration.shown(),
            judge::percent(needs)
        ));
    }
    Ok((model, calibration))
}

/// What the calibration of an intent scorer measured, and why it stored nothing, if it did not.
pub struct Measured {
    pub rows: Vec<Row>,
    pub needs: f64,
    pub cases: usize,
    pub refused: Option<String>,
}

impl Measured {
    pub fn agreed(&self) -> usize {
        self.rows.iter().filter(|row| row.agreed()).count()
    }

    /// The summary line under the table.
    pub fn line(&self) -> String {
        if let Some(refused) = &self.refused {
            return format!("Nothing stored: {refused}");
        }
        let calibration = Calibration {
            agreed: self.agreed(),
            cases: self.cases,
            spent: 0.0,
        };
        let verdict = match calibration.agreement() >= self.needs {
            true => "calibrated",
            false => "not calibrated",
        };
        format!(
            "agreement: {}, {}, needs {}: {verdict}",
            calibration.shown(),
            judge::percent(calibration.agreement()),
            judge::percent(self.needs),
        )
    }
}

/// Runs the intent scorer `name` once on each of its labeled cases and, when every call answered
/// with one model, appends its agreement to the trace with the hashes of its decision model and
/// cases.
pub fn calibrate(db: &mut Connection, factory: &Factory, name: &str) -> Result<Measured, String> {
    let opened = open(factory, name)?;
    let mut measured = Measured {
        rows: Vec::new(),
        needs: opened.scorer.agreement(),
        cases: opened.labels.cases.len(),
        refused: None,
    };
    let mut models = BTreeSet::new();
    for case in &opened.labels.cases {
        let task = Task {
            repo: None,
            base: None,
            request: case.request.clone(),
            intent: case.intent.clone(),
            noop: case.noop.clone(),
            asked: case.asked,
            wrote: case.wrote,
        };
        let run = Run {
            id: 0,
            step: String::new(),
            result: Some(serde_json::to_value(&case.result).unwrap_or_default()),
            asks: None,
            lessons: Vec::new(),
            latest: true,
            gated: false,
        };
        let graded = verdict(&factory.dir, opened.scorer, &task, &run);
        match graded
            .record
            .as_ref()
            .filter(|record| record["evaluated"] == true)
        {
            Some(record) => {
                models.insert(record["model"].as_str().unwrap_or_default().to_owned());
            }
            None if measured.refused.is_none() => {
                measured.refused = Some(format!("the call for {} failed", case.name));
            }
            None => {}
        }
        measured.rows.push(Row {
            case: case.name.clone(),
            label: case.verdict,
            verdict: graded.verdict,
            reason: graded.reason,
        });
    }
    if measured.refused.is_none() && models.len() > 1 {
        let models: Vec<&str> = models.iter().map(String::as_str).collect();
        measured.refused = Some(format!("{} answered, not one model", models.join(" and ")));
    }
    if measured.refused.is_some() {
        return Ok(measured);
    }
    let agreed = measured.agreed();
    let trace = Trace {
        factory,
        revision: runtime::revision(&factory.dir),
        runner: None,
        machine: room::hostname(),
        usage: transcript::usage,
    };
    let data = json!({
        "factory": factory.name,
        "factory_revision": trace.revision,
        "machine": trace.machine,
        "scorer": name,
        "kind": "intent",
        "model": models.into_iter().next(),
        "run_sha256": opened.run_sha256,
        "cases_sha256": opened.cases_sha256,
        "cases": measured.cases,
        "agreed": agreed,
        "agreement": (agreed as f64 / measured.cases.max(1) as f64 * 10_000.0).round() / 10_000.0,
        "needs": measured.needs,
    });
    let error = |error: rusqlite::Error| error.to_string();
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(error)?;
    trace::calibrated(&tx, &trace, data).map_err(error)?;
    tx.commit().map_err(error)?;
    Ok(measured)
}

/// The decision model's answers, in the order of the questions.
struct Answers {
    model: String,
    names: Vec<String>,
    choices: Vec<String>,
    input_tokens: Option<u64>,
}

/// Runs the scorer's decision model on `question` and reads one answer to each question, all from
/// one model.
fn call(dir: &Path, scorer: &Scorer, question: &Value) -> Result<Answers, String> {
    let run = scorer.run.as_deref().ok_or("the scorer names no `run`")?;
    let program = crate::score::inside(dir, run)?;
    let mut command = Command::new(program);
    command.current_dir(dir);
    let stdout = crate::decision::run(
        command,
        scorer.key_env.as_deref(),
        question,
        scorer.timeout(),
    )?;
    let names: Vec<String> = question["questions"]
        .as_object()
        .map(|questions| questions.keys().cloned().collect())
        .unwrap_or_default();
    let mut answers = Answers {
        model: String::new(),
        names: Vec::new(),
        choices: Vec::new(),
        input_tokens: None,
    };
    for name in names {
        let answer = crate::decision::parse(&stdout, &name, &OPTIONS)?;
        answers.model = answer.model;
        answers.input_tokens = answer.input_tokens;
        answers.choices.push(answer.choice);
        answers.names.push(name);
    }
    Ok(answers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_ask_about_the_intent_then_each_noop_case_with_three_options() {
        let noop = vec!["A question.".to_owned(), "A duplicate.".to_owned()];

        let asked = questions(Some("Fix bugs."), &noop, json!({}));

        let mut names: Vec<_> = asked["questions"].as_object().unwrap().keys().collect();
        names.sort();
        assert_eq!(names, ["intent", "noop-1", "noop-2"]);
        assert_eq!(
            asked["questions"]["noop-2"]["instructions"],
            "Is the request this case, which must create no ask and no write? A duplicate."
        );
        let mut options: Vec<_> = asked["questions"]["intent"]["criteria"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        options.sort();
        assert_eq!(options, ["NO", "UNKNOWN", "YES"]);
    }
}
