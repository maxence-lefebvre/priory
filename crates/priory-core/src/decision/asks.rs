//! The asks decision point: before the daemon answers an agent's ask by its task's `auto_answer`
//! level, a calibrated model says whether a person would pick the recommendation.
//! docs/daemon/decisions.md says what the daemon does.

use super::{Answer, Asked, Point, STATE_LIMIT, answer, calibrated, command, parse, point, store};
use crate::trace::{self, Trace};
use priory_factory::factory::{Confidence, Decision, Factory};
use priory_factory::labels::{self, AsksCase};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::{Value, json};
use std::path::Path;
use std::thread::JoinHandle;
use std::time::Instant;

pub(crate) const ASKS: &str = "asks";
const PICKED: &str = "picked";
const NOUL: [&str; 2] = ["yes", "no"];

/// How many calls run at once. The other weighed asks wait for a free one.
const AT_ONCE: usize = 4;

/// The question about an ask that says `state`.
fn question(state: Value) -> Value {
    json!({
        "state": state,
        "questions": { PICKED: {
            "type": "noul",
            "instructions": "An agent asks a person this question, with these options, and recommends one. Would the person pick the recommendation?",
        }},
    })
}

fn asks_point(factory: &Factory) -> Result<(Point<'_>, &Decision), String> {
    point(factory, ASKS, factory.asks(), &question(Value::Null))
}

/// What the model reads about an ask: its question, options, recommendation and trade-off. The
/// agent's confidence and rationale are the asking party's word, so the model never sees them.
fn state(question: &str, options: &Value, recommendation: &str, tradeoff: &str) -> Value {
    json!({
        "question": question,
        "options": options,
        "recommendation": recommendation,
        "tradeoff": tradeoff,
    })
}

/// Runs the asks model on `question`.
fn call(factory: &Factory, decision: &Decision, question: &Value) -> Result<Answer, String> {
    parse(&answer(factory, decision, question)?, PICKED, &NOUL)
}

/// Holds the open ask `ask`, which its task's level would answer, for the asks model: the desk
/// leaves it out and its push waits until the model's outcome is stored.
pub(crate) fn weigh(tx: &Transaction, ask: i64) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO ask_weighs (ask, revision) SELECT id, revision FROM asks WHERE id = ?1",
        [ask],
    )?;
    tx.execute(
        "DELETE FROM push_queue WHERE kind = 'ask' AND item = ?1",
        [ask],
    )?;
    Ok(())
}

/// The asks calls that run on threads of their own, so a slow model never holds the daemon's loop.
#[derive(Default)]
pub(crate) struct Weighing {
    calls: Vec<Call>,
}

struct Call {
    ask: i64,
    started: Instant,
    calibrated: String,
    threshold: f64,
    done: JoinHandle<Result<Answer, String>>,
}

/// Stores the outcome of each call that finished, then starts a call for each weighed ask,
/// `AT_ONCE` at most. A weighed ask left from before a restart is called again.
pub(crate) fn tick(
    db: &mut Connection,
    trace: &Trace,
    weighing: &mut Weighing,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<()> {
    let (finished, running): (Vec<_>, Vec<_>) = std::mem::take(&mut weighing.calls)
        .into_iter()
        .partition(|call| call.done.is_finished());
    weighing.calls = running;
    for call in finished {
        let millis = call.started.elapsed().as_millis() as u64;
        let asked = match call.done.join() {
            Ok(Ok(answer)) => Ok((answer, call.calibrated)),
            Ok(Err(why)) => Err(Asked::Failed(why)),
            Err(_) => Err(Asked::Failed("the call panicked".to_owned())),
        };
        decide(db, trace, call.ask, asked, call.threshold, millis, head)?;
    }
    let weighed: Vec<i64> = db
        .prepare("SELECT ask FROM ask_weighs ORDER BY ask")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let factory = trace.factory;
    for ask in weighed {
        if weighing.calls.len() >= AT_ONCE {
            break;
        }
        if weighing.calls.iter().any(|call| call.ask == ask) {
            continue;
        }
        let started = priory_runtime::clock::stopwatch();
        let (decision, question, calibrated) =
            match prepare(db, factory, ask, weighing.calls.len())? {
                Ok(prepared) => prepared,
                Err(why) => {
                    let threshold = factory.asks().map_or(1.0, Decision::threshold);
                    let millis = started.elapsed().as_millis() as u64;
                    decide(
                        db,
                        trace,
                        ask,
                        Err(Asked::Skipped(why)),
                        threshold,
                        millis,
                        head,
                    )?;
                    continue;
                }
            };
        let command = command(factory, decision);
        let (key_env, timeout) = (decision.key_env.clone(), decision.timeout());
        let done = priory_runtime::clock::spawn(move || {
            let stdout = super::run(command, Some(&key_env), &question, timeout)?;
            parse(&stdout, PICKED, &NOUL)
        });
        weighing.calls.push(Call {
            ask,
            started,
            calibrated,
            threshold: decision.threshold(),
            done,
        });
    }
    Ok(())
}

/// The point's model, the question about `ask` and the model the point is calibrated on, or why
/// Priory makes no call. `running` calls have not answered yet, and count against the day's.
#[allow(clippy::type_complexity)]
fn prepare<'f>(
    db: &Connection,
    factory: &'f Factory,
    ask: i64,
    running: usize,
) -> rusqlite::Result<Result<(&'f Decision, Value, String), String>> {
    let Some(decision) = factory.asks() else {
        return Ok(Err("the factory names no [decisions.asks]".to_owned()));
    };
    let open: Option<(String, String, String, String)> = db
        .query_row(
            "SELECT question, options, recommendation, coalesce(tradeoff, '') FROM asks
             WHERE id = ?1 AND answer IS NULL AND withdrawn IS NULL",
            [ask],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((asked, options, recommendation, tradeoff)) = open else {
        return Ok(Err(DECIDED_FIRST.to_owned()));
    };
    let calibrated = match calibrated(db, asks_point(factory)) {
        Ok(model) => model,
        Err(why) => return Ok(Err(why)),
    };
    if let Some(spent) = super::spent(db, ASKS, decision, running)? {
        return Ok(Err(spent));
    }
    let options: Value = serde_json::from_str(&options).unwrap_or_default();
    let state = state(&asked, &options, &recommendation, &tradeoff);
    if state.to_string().len() > STATE_LIMIT {
        return Ok(Err(format!("the ask is over {STATE_LIMIT} bytes")));
    }
    Ok(Ok((decision, question(state), calibrated)))
}

const DECIDED_FIRST: &str = "a person decided the ask first";

/// Stores what the asks model said of `ask`, or why it said nothing, in one transaction: answers
/// the ask as `auto` when the calibrated model is sure a person would pick the recommendation,
/// else queues its push for the person. Appends one `factory.decision.answered` either way. Leaves
/// an ask no longer weighed alone.
fn decide(
    db: &mut Connection,
    trace: &Trace,
    ask: i64,
    asked: Result<(Answer, String), Asked>,
    threshold: f64,
    millis: u64,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let weighed: Option<i64> = tx
        .query_row(
            "SELECT revision FROM ask_weighs WHERE ask = ?1",
            [ask],
            |row| row.get(0),
        )
        .optional()?;
    let Some(weighed) = weighed else {
        return Ok(());
    };
    tx.execute("DELETE FROM ask_weighs WHERE ask = ?1", [ask])?;
    let called = matches!(&asked, Ok(_) | Err(Asked::Failed(_)));
    let mut record = json!({
        "point": ASKS, "item": ask.to_string(), "acted": false, "called": called, "millis": millis,
    });
    let why = match asked.map_err(Asked::why) {
        Err(why) => Some(why),
        Ok((answer, calibrated)) => {
            record["model"] = json!(answer.model);
            record["choice"] = json!(answer.choice);
            record["probability"] = json!(answer.probability);
            record["input_tokens"] = json!(answer.input_tokens);
            match refusal(&answer, &calibrated, threshold) {
                Some(why) => Some(why),
                None => answered(&tx, trace, ask, weighed, head)?,
            }
        }
    };
    match why {
        Some(why) => {
            record["why"] = json!(why);
            tx.execute(
                "INSERT INTO push_queue (kind, item, revision)
                 SELECT 'ask', id, revision FROM asks
                 WHERE id = ?1 AND answer IS NULL AND withdrawn IS NULL
                   AND EXISTS (SELECT 1 FROM push_subscriptions)",
                [ask],
            )?;
        }
        None => record["acted"] = json!(true),
    }
    if let Value::Object(fields) = &mut record {
        fields.retain(|_, value| !value.is_null());
    }
    trace::record(&tx, trace, "factory.decision.answered", record)?;
    tx.commit()
}

/// Why Priory does not act on `answer`, or `None` when the calibrated model is sure a person would
/// pick the recommendation.
fn refusal(answer: &Answer, calibrated: &str, threshold: f64) -> Option<String> {
    if answer.model != calibrated {
        return Some(format!(
            "answered by {}, calibrated on {calibrated}",
            answer.model
        ));
    }
    if answer.choice != "yes" {
        return Some("it says a person would not pick the recommendation".to_owned());
    }
    (answer.probability < threshold).then(|| format!("under the threshold {threshold}"))
}

/// Answers `ask`, weighed at `revision`, as `auto`, or says why it is no longer one to answer.
fn answered(
    tx: &Transaction,
    trace: &Trace,
    ask: i64,
    revision: i64,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<Option<String>> {
    let open: Option<(i64, String, String, String)> = tx
        .query_row(
            "SELECT asks.run, coalesce(asks.confidence, ''), coalesce(tasks.auto_answer, ''),
               coalesce(asks.rationale, '')
             FROM asks JOIN tasks ON tasks.id = asks.task
             WHERE asks.id = ?1 AND asks.revision = ?2 AND asks.answer IS NULL
               AND asks.withdrawn IS NULL AND asks.run IS NOT NULL",
            [ask, revision],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((run, confidence, level, rationale)) = open else {
        return Ok(Some(DECIDED_FIRST.to_owned()));
    };
    let (Some(confidence), Some(level)) =
        (Confidence::parse(&confidence), Confidence::parse(&level))
    else {
        return Ok(Some(
            "the ask has no confidence or its task no level".to_owned(),
        ));
    };
    let stood =
        crate::tools::auto_answer(tx, trace, run, ask, [confidence, level], &rationale, head)?;
    Ok((!stood).then(|| "the answer was refused".to_owned()))
}

/// One labeled ask, as `priory calibrate asks` prints it.
pub struct Row {
    pub case: AsksCase,
    pub answer: Result<Answer, String>,
}

impl Row {
    pub fn agreed(&self) -> bool {
        self.answer
            .as_ref()
            .is_ok_and(|answer| (answer.choice == "yes") == self.case.picked)
    }

    pub fn json(&self) -> Value {
        let (choice, probability, error) = match &self.answer {
            Ok(answer) => (json!(answer.choice), json!(answer.probability), Value::Null),
            Err(error) => (Value::Null, Value::Null, json!(error)),
        };
        json!({
            "case": self.case.name, PICKED: self.case.picked, "choice": choice,
            "probability": probability, "agreed": self.agreed(), "error": error,
        })
    }
}

/// What an asks calibration measured, and whether it stored it.
pub struct Calibrated {
    pub rows: Vec<Row>,
    pub needs: f64,
    pub threshold: f64,
    /// Why nothing was stored, when nothing was.
    pub refused: Option<String>,
}

impl Calibrated {
    pub fn agreed(&self) -> usize {
        self.rows.iter().filter(|row| row.agreed()).count()
    }

    pub fn agreement(&self) -> f64 {
        self.agreed() as f64 / self.rows.len().max(1) as f64
    }

    /// The cases where the person picked another option that the model said they would pick at or
    /// above the threshold: each one an ask the daemon would have answered wrongly.
    pub fn misses(&self) -> Vec<&str> {
        self.rows
            .iter()
            .filter(|row| {
                !row.case.picked
                    && row.answer.as_ref().is_ok_and(|answer| {
                        answer.choice == "yes" && answer.probability >= self.threshold
                    })
            })
            .map(|row| row.case.name.as_str())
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
            crate::judge::percent(self.agreement()),
            crate::judge::percent(self.needs)
        );
        if let Some(refused) = &self.refused {
            return format!("{measured}: {refused}, so nothing was stored");
        }
        let misses = self.misses();
        if !misses.is_empty() {
            return format!(
                "{measured}: not calibrated: it said the person would pick the recommendation of {} at the threshold",
                misses.join(", ")
            );
        }
        match self.counts() {
            true => format!("{measured}: calibrated"),
            false => format!("{measured}: not calibrated"),
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "point": ASKS,
            "cases": self.rows.iter().map(Row::json).collect::<Vec<_>>(),
            "agreed": self.agreed(),
            "of": self.rows.len(),
            "needs": self.needs,
            "misses": self.misses(),
            "calibrated": self.counts(),
        })
    }
}

/// `priory calibrate asks`: asks the decision model each labeled ask and, when every call answered
/// with one model, appends a `factory.decision.calibrated` record.
pub fn calibrate(db: &mut Connection, factory: &Factory) -> Result<Calibrated, String> {
    let (point, decision) = asks_point(factory)?;
    let path = factory.dir.join(&decision.evaluation);
    let cases = labels::load_asks(&path).map_err(|why| format!("{}: {why}", path.display()))?;
    let rows: Vec<Row> = cases
        .cases
        .into_iter()
        .map(|case| {
            let state = state(
                &case.question,
                &json!(case.options),
                &case.recommendation,
                &case.tradeoff,
            );
            let answer = call(factory, decision, &question(state));
            Row { case, answer }
        })
        .collect();
    let mut calibrated = Calibrated {
        rows,
        needs: decision.agreement(),
        threshold: decision.threshold(),
        refused: None,
    };
    if let Some(failed) = calibrated.rows.iter().find(|row| row.answer.is_err()) {
        calibrated.refused = Some(format!("the call for {} failed", failed.case.name));
        return Ok(calibrated);
    }
    let models: std::collections::BTreeSet<&str> = calibrated
        .rows
        .iter()
        .filter_map(|row| row.answer.as_ref().ok())
        .map(|answer| answer.model.as_str())
        .collect();
    if models.len() > 1 {
        let models: Vec<&str> = models.into_iter().collect();
        calibrated.refused = Some(format!("{} answered, not one model", models.join(" and ")));
        return Ok(calibrated);
    }
    let model = models.into_iter().next().unwrap_or_default().to_owned();
    let measured = json!({
        "cases": calibrated.rows.len(),
        "agreed": calibrated.agreed(),
        "agreement": (calibrated.agreement() * 10_000.0).round() / 10_000.0,
        "needs": calibrated.needs,
        "misses": calibrated.misses(),
    });
    store(db, factory, &point, &model, measured)?;
    Ok(calibrated)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(choice: &str, probability: f64, model: &str) -> Answer {
        Answer {
            model: model.to_owned(),
            choice: choice.to_owned(),
            probability,
            input_tokens: None,
        }
    }

    #[test]
    fn only_a_sure_yes_from_the_calibrated_model_is_acted_on() {
        let calibrated = "jev-1.14.0";

        let refusals = [
            refusal(&answer("yes", 0.95, calibrated), calibrated, 0.9),
            refusal(&answer("yes", 0.6, calibrated), calibrated, 0.9),
            refusal(&answer("no", 0.99, calibrated), calibrated, 0.9),
            refusal(&answer("yes", 0.95, "jev-1.15.0"), calibrated, 0.9),
        ];

        assert_eq!(
            refusals,
            [
                None,
                Some("under the threshold 0.9".to_owned()),
                Some("it says a person would not pick the recommendation".to_owned()),
                Some("answered by jev-1.15.0, calibrated on jev-1.14.0".to_owned()),
            ]
        );
    }
}
