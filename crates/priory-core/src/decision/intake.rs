//! The intake decision point: before a trigger's task request starts a task, a calibrated model
//! may drop it as noise or set its band. docs/daemon/decisions.md says what the daemon does.

use super::{
    Answer, Asked, Point, STATE_LIMIT, answer, calibrated, parse, point, record, seen, spent, store,
};
use crate::route::TASK_REQUESTED;
use crate::trace::Trace;
use herdr_bus::Message;
use priory_factory::factory::{Decision, Factory, Point as Named};
use priory_factory::labels::{self, IntakeCase};
use priory_intake::pre::{DROPPED, TEXT_FIELDS};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::time::Instant;

const INTAKE: &str = "intake";
const NOISE: &str = "noise";
const BAND: &str = "band";
const NOUL: [&str; 2] = ["yes", "no"];

/// What a decision model answered both intake questions.
#[derive(Debug, Clone, PartialEq)]
pub struct Answers {
    pub noise: Answer,
    pub band: Answer,
}

impl Answers {
    fn json(&self) -> Value {
        json!({
            NOISE: { "choice": self.noise.choice, "probability": self.noise.probability },
            BAND: { "choice": self.band.choice, "probability": self.band.probability },
        })
    }
}

/// The intake questions about a request that says `state`, in a factory with `bands`.
fn question(state: Value, bands: &[&str]) -> Value {
    let criteria: serde_json::Map<String, Value> = bands
        .iter()
        .enumerate()
        .map(|(rank, band)| {
            let meaning = format!("Rank {} of {}, 1 the most urgent", rank + 1, bands.len());
            (band.to_string(), json!(meaning))
        })
        .collect();
    json!({
        "state": state,
        "questions": {
            NOISE: {
                "type": "noul",
                "instructions": "Is this request noise: an event that should start no task?",
            },
            BAND: {
                "type": "choice",
                "instructions": "How urgent is the work this request asks for?",
                "criteria": criteria,
            },
        },
    })
}

fn intake_point(factory: &Factory) -> Result<Point<'_>, String> {
    let blank = question(Value::Null, &factory.bands());
    point(factory, INTAKE, factory.intake(), &blank)
}

/// Runs the intake model on `question`, and reads both answers from one model.
fn call(factory: &Factory, decision: &Decision, question: &Value) -> Result<Answers, String> {
    let stdout = answer(factory, decision, question)?;
    let noise = parse(&stdout, NOISE, &NOUL)?;
    let band = parse(&stdout, BAND, &factory.bands())?;
    Ok(Answers { noise, band })
}

/// Before the daemon routes `message`: when it is a task request of a trigger that names the
/// intake point, asks the calibrated model, then drops the request as noise or sets its band when
/// the model is sure. Every outcome for such a request appends a `factory.decision.answered`.
pub(crate) fn intake(
    db: &mut Connection,
    trace: &Trace,
    message: &mut Message,
) -> rusqlite::Result<()> {
    if message.kind != TASK_REQUESTED {
        return Ok(());
    }
    let factory = trace.factory;
    let Some(trigger) = message.data["trigger"]
        .as_str()
        .and_then(|name| factory.triggers.get(name))
    else {
        return Ok(());
    };
    if trigger.value.decision != Some(Named::Intake) {
        return Ok(());
    }
    let Some(decision) = factory.intake() else {
        return Ok(());
    };
    if seen(db, message)? {
        return Ok(());
    }
    let item = message.id.to_string();
    let mut record = json!({ "point": INTAKE, "item": item, "acted": false, "called": false });
    let started = Instant::now();
    let asked = asked(db, factory, decision, message, &trigger.value)?;
    record["millis"] = json!(started.elapsed().as_millis() as u64);
    record["called"] = json!(matches!(&asked, Ok(_) | Err(Asked::Failed(_))));
    match asked.map_err(Asked::why) {
        Err(why) => record["why"] = json!(why),
        Ok((answers, calibrated)) => {
            record["model"] = json!(answers.noise.model);
            record["input_tokens"] = json!(answers.noise.input_tokens);
            if let Value::Object(fields) = &mut record
                && let Value::Object(given) = answers.json()
            {
                fields.extend(given);
            }
            match act(message, &answers, &calibrated, decision.threshold()) {
                Ok(action) => {
                    record["acted"] = json!(true);
                    record["action"] = json!(action);
                }
                Err(why) => record["why"] = json!(why),
            }
        }
    }
    self::record(db, trace, record)
}

/// The model's answers and the model the point is calibrated on, or why there are none.
fn asked(
    db: &Connection,
    factory: &Factory,
    decision: &Decision,
    message: &Message,
    trigger: &priory_factory::factory::Trigger,
) -> rusqlite::Result<Result<(Answers, String), Asked>> {
    let pre = &message.data["pre"];
    let script = pre["script"].as_str().unwrap_or("its pre script");
    let decided = [
        ("asked", "asked a person"),
        ("failed", "failed"),
        (BAND, "set the band"),
    ]
    .into_iter()
    .find(|(field, _)| !pre[*field].is_null());
    if let Some((_, what)) = decided {
        return Ok(Err(Asked::Skipped(format!("{script} {what}"))));
    }
    let calibrated = match calibrated(db, intake_point(factory)) {
        Ok(model) => model,
        Err(why) => return Ok(Err(Asked::Skipped(why))),
    };
    if let Some(spent) = spent(db, INTAKE, decision)? {
        return Ok(Err(Asked::Skipped(spent)));
    }
    let state = state(db, message, trigger)?;
    if state.to_string().len() > STATE_LIMIT {
        return Ok(Err(Asked::Skipped(format!(
            "the request is over {STATE_LIMIT} bytes"
        ))));
    }
    let question = question(state, &factory.bands());
    Ok(call(factory, decision, &question)
        .map(|answers| (answers, calibrated))
        .map_err(Asked::Failed))
}

/// What the model reads about `message`: its source event's type, and the title and text the task
/// would read, with the trigger's intent and no-op cases.
fn state(
    db: &Connection,
    message: &Message,
    trigger: &priory_factory::factory::Trigger,
) -> rusqlite::Result<Value> {
    let data = &message.data;
    let source: Option<(String, String)> = db
        .query_row(
            "SELECT type, data FROM inbox WHERE id = ?1",
            [data["source"].as_str().unwrap_or_default()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (kind, event) = match source {
        Some((kind, event)) => (Some(kind), serde_json::from_str(&event).unwrap_or_default()),
        None => (None, Value::Null),
    };
    let title = data["title"].as_str().or(event["title"].as_str());
    let text = data["text"]
        .as_str()
        .or_else(|| TEXT_FIELDS.iter().find_map(|field| event[*field].as_str()));
    let state = json!({
        "kind": kind,
        "trigger": data["trigger"],
        "workflow": data["workflow"],
        "title": title,
        "text": text,
        "intent": trigger.intent,
        "noop": (!trigger.noop.is_empty()).then_some(&trigger.noop),
    });
    Ok(match state {
        Value::Object(mut fields) => {
            fields.retain(|_, value| !value.is_null());
            Value::Object(fields)
        }
        state => state,
    })
}

/// Drops `message` as noise or sets its band, when the model is the calibrated one and sure, and
/// returns what it did, or why it did nothing.
fn act(
    message: &mut Message,
    answers: &Answers,
    calibrated: &str,
    threshold: f64,
) -> Result<&'static str, String> {
    let Answers { noise, band } = answers;
    if noise.model != calibrated {
        return Err(format!(
            "answered by {}, calibrated on {calibrated}",
            noise.model
        ));
    }
    if noise.choice == "yes" && noise.probability >= threshold {
        *message = dropped(message, noise);
        return Ok("dropped");
    }
    if band.probability < threshold {
        return Err(format!("under the threshold {threshold}"));
    }
    let from = message.data[BAND].clone();
    if from == band.choice.as_str() {
        return Err(format!("the request is in {} already", band.choice));
    }
    message.data[BAND] = json!(band.choice);
    message.data[super::DECIDED] = json!({
        BAND: { "from": from, "to": band.choice },
        "probability": band.probability,
        "model": band.model,
    });
    Ok("banded")
}

/// The drop of `request` that the model called noise, as a `pre` script's drop reads.
fn dropped(request: &Message, noise: &Answer) -> Message {
    let data = json!({
        "trigger": request.data["trigger"],
        "source": request.data["source"],
        "key": request.data["key"],
        "script": format!("decision model {}", noise.model),
        "exit": null,
        "reason": format!("noise at {}", noise.probability),
        "seconds": 0,
    });
    let mut message = Message::new(DROPPED, data)
        .id(request.id)
        .time(request.time);
    message.subject = request.subject.clone();
    message
}

/// One labeled request, as `priory calibrate intake` prints it.
pub struct Row {
    pub case: IntakeCase,
    pub answers: Result<Answers, String>,
}

impl Row {
    /// Whether the model decided as the person did: noise for noise, else not noise and the band.
    pub fn agreed(&self) -> bool {
        self.answers.as_ref().is_ok_and(|answers| {
            let noise = answers.noise.choice == "yes";
            noise == self.case.noise
                && (noise || Some(&answers.band.choice) == self.case.band.as_ref())
        })
    }

    pub fn json(&self) -> Value {
        let label = match self.case.noise {
            true => json!(NOISE),
            false => json!(self.case.band),
        };
        let (noise, band, error) = match &self.answers {
            Ok(answers) => (
                json!(format!(
                    "{} {}",
                    answers.noise.choice, answers.noise.probability
                )),
                json!(format!(
                    "{} {}",
                    answers.band.choice, answers.band.probability
                )),
                Value::Null,
            ),
            Err(error) => (Value::Null, Value::Null, json!(error)),
        };
        json!({
            "case": self.case.name, "label": label, NOISE: noise, BAND: band,
            "agreed": self.agreed(), "error": error,
        })
    }
}

/// What an intake calibration measured, and whether it stored it.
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

    /// The cases labeled not noise that the model called noise at or above the threshold: each one
    /// a request that would have started no task.
    pub fn misses(&self) -> Vec<&str> {
        self.rows
            .iter()
            .filter(|row| {
                !row.case.noise
                    && row.answers.as_ref().is_ok_and(|answers| {
                        answers.noise.choice == "yes" && answers.noise.probability >= self.threshold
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
                "{measured}: not calibrated: it called {} noise at the threshold",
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
            "point": INTAKE,
            "cases": self.rows.iter().map(Row::json).collect::<Vec<_>>(),
            "agreed": self.agreed(),
            "of": self.rows.len(),
            "needs": self.needs,
            "misses": self.misses(),
            "calibrated": self.counts(),
        })
    }
}

/// `priory calibrate intake`: asks the decision model each labeled request and, when every call
/// answered with one model, appends a `factory.decision.calibrated` record.
pub fn calibrate(db: &mut Connection, factory: &Factory) -> Result<Calibrated, String> {
    let point = intake_point(factory)?;
    let decision = point.decision;
    let path = factory.dir.join(&decision.evaluation);
    let cases = labels::load_intake(&path, &factory.bands())
        .map_err(|why| format!("{}: {why}", path.display()))?;
    let rows: Vec<Row> = cases
        .cases
        .into_iter()
        .map(|case| {
            let state = json!({ "kind": case.kind, "title": case.title, "text": case.text });
            let answers = call(factory, decision, &question(state, &factory.bands()));
            Row { case, answers }
        })
        .collect();
    let mut calibrated = Calibrated {
        rows,
        needs: decision.agreement(),
        threshold: decision.threshold(),
        refused: None,
    };
    if let Some(failed) = calibrated.rows.iter().find(|row| row.answers.is_err()) {
        calibrated.refused = Some(format!("the call for {} failed", failed.case.name));
        return Ok(calibrated);
    }
    let models: std::collections::BTreeSet<&str> = calibrated
        .rows
        .iter()
        .filter_map(|row| row.answers.as_ref().ok())
        .flat_map(|answers| [answers.noise.model.as_str(), answers.band.model.as_str()])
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
