//! The intake decision point: before a trigger's task request starts a task, a calibrated model
//! may drop it as noise or set its band. docs/daemon/decisions.md says what the daemon does.

use super::{Answer, Asked, Point, STATE_LIMIT, answer, calibrated, command, parse, point, store};
use crate::route::TASK_REQUESTED;
use crate::trace::{self, Trace};
use herdr_bus::Message;
use priory_factory::factory::{Decision, Factory, Point as Named, Trigger};
use priory_factory::labels::{self, IntakeCase};
use priory_intake::pre::{DROPPED, TEXT_FIELDS};
use priory_intake::request;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::{Value, json};
use std::thread::JoinHandle;
use std::time::Instant;

type Error = Box<dyn std::error::Error>;

const INTAKE: &str = "intake";
const NOISE: &str = "noise";
const BAND: &str = "band";
const NOUL: [&str; 2] = ["yes", "no"];

/// The outcome the deciding runner publishes for a request it did not drop.
pub const DECIDED: &str = "priory.intake.decided";

macro_rules! deciding {
    () => {
        "deciding"
    };
}

/// A request's inbox outcome while the intake model decides it, on the runner that decides.
pub(crate) const DECIDING: &str = deciding!();

/// The requests the intake model decides, oldest first.
// A literal, so the plan that reads `inbox_deciding` is fixed when the statement is prepared.
const HELD: &str = concat!(
    "SELECT id FROM inbox WHERE outcome = '",
    deciding!(),
    "' ORDER BY seq"
);

/// A request's inbox outcome once its answer is stored, until its outcome comes back from the log.
const ANSWERED: &str = "decided";

/// How many intake calls run at once. The other held requests wait in the inbox.
const AT_ONCE: usize = 4;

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

fn intake_point(factory: &Factory) -> Result<(Point<'_>, &Decision), String> {
    let blank = question(Value::Null, &factory.bands());
    point(factory, INTAKE, factory.intake(), &blank)
}

/// Reads both answers from what one model printed.
fn answers(stdout: &[u8], bands: &[&str]) -> Result<Answers, String> {
    let noise = parse(stdout, NOISE, &NOUL)?;
    let band = parse(stdout, BAND, bands)?;
    Ok(Answers { noise, band })
}

/// Runs the intake model on `question`, and reads both answers from one model.
fn call(factory: &Factory, decision: &Decision, question: &Value) -> Result<Answers, String> {
    answers(&answer(factory, decision, question)?, &factory.bands())
}

/// Whether the routing of `message` waits for the intake model: a task request of a trigger that
/// names the intake point, in a factory with `[decisions.intake]`. A request a person typed, one an
/// outsider's event raised, and one whose `pre` script decided never wait. Code decides what code
/// can decide, so the model never overrides a script.
pub(crate) fn holds(
    tx: &Connection,
    message: &Message,
    factory: &Factory,
) -> rusqlite::Result<bool> {
    let data = &message.data;
    if message.kind != TASK_REQUESTED || !data[INTAKE].is_null() || factory.intake().is_none() {
        return Ok(false);
    }
    let Some(trigger) = data["trigger"]
        .as_str()
        .filter(|name| *name != request::TRIGGER)
        .and_then(|name| factory.triggers.get(name))
    else {
        return Ok(false);
    };
    let pre = &data["pre"];
    if trigger.value.decision != Some(Named::Intake)
        || ["asked", "failed", BAND]
            .iter()
            .any(|field| !pre[*field].is_null())
    {
        return Ok(false);
    }
    let source: Option<(String, String)> = tx
        .query_row(
            "SELECT type, data FROM inbox WHERE id = ?1",
            [data["source"].as_str().unwrap_or_default()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(!source.is_some_and(|(kind, event)| {
        crate::route::outsider(&Message::new(
            kind,
            serde_json::from_str(&event).unwrap_or_default(),
        ))
    }))
}

/// Marks a request a move brought from another runner as decided: its old runner's routing kept
/// it already, so its new runner asks the model nothing.
pub(crate) fn moved(data: &mut Value) {
    if data[INTAKE].is_null() {
        data[INTAKE] = json!(ANSWERED);
    }
}

/// Folds the outcome the deciding runner published for a held request. Every runner marks a
/// dropped request `dropped`, and the runner that holds a kept one routes it, in the band the
/// model set. Returns the tmux sessions to kill, or none when `message` is no intake outcome
/// to route here: the drop itself then routes as a `pre` script's drop does.
pub(crate) fn fold(
    tx: &Transaction,
    message: &Message,
    trace: &Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Option<Vec<String>>, Error> {
    let Some(request) = message.data["request"].as_str() else {
        return Ok(None);
    };
    match message.kind.as_str() {
        DROPPED => {
            dropped(tx, request)?;
            Ok(None)
        }
        DECIDED => {
            crate::state::record(tx, message, None, "noted", None)?;
            let held: Option<String> = tx
                .query_row(
                    "SELECT outcome FROM inbox WHERE id = ?1",
                    [request],
                    |row| row.get(0),
                )
                .optional()?;
            if !matches!(held.as_deref(), Some(DECIDING | ANSWERED)) {
                return Ok(Some(Vec::new()));
            }
            let Some(mut stored) = crate::runners::stored(tx, request)? else {
                return Ok(Some(Vec::new()));
            };
            stored.data[INTAKE] = json!(ANSWERED);
            if let Some(band) = message.data[BAND].as_str() {
                stored.data[BAND] = json!(band);
                stored.data[super::DECIDED] = message.data[super::DECIDED].clone();
            }
            Ok(Some(crate::state::route_in(tx, &stored, trace, counter)?))
        }
        _ => Ok(None),
    }
}

/// Marks the request `request` that the model called noise `dropped`, and ends the claim it won,
/// unless a later request of its key is live. Every runner reads the log in one order, so each
/// frees the key alike.
fn dropped(tx: &Transaction, request: &str) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE claims SET hold = 'ended' WHERE request = ?1 AND hold = 'waiting'
           AND NOT EXISTS (SELECT 1 FROM inbox AS later
             WHERE later.subject = claims.key AND later.type = ?2 AND later.outcome != 'dropped'
               AND later.seq > (SELECT seq FROM inbox WHERE id = ?1))",
        [request, TASK_REQUESTED],
    )?;
    crate::subjects::reoffer(tx)?;
    tx.execute(
        "UPDATE inbox SET outcome = 'dropped' WHERE id = ?1 AND type = ?2
           AND outcome IN ('deciding', 'decided', 'claiming', 'elsewhere', 'unaccepted')",
        [request, TASK_REQUESTED],
    )?;
    Ok(())
}

/// The intake calls that run on threads of their own, so a slow model never holds the daemon's
/// loop, a hook line or an ask's answer.
#[derive(Default)]
pub(crate) struct Deciding {
    calls: Vec<Call>,
}

struct Call {
    request: Message,
    started: Instant,
    calibrated: String,
    threshold: f64,
    done: JoinHandle<Result<Answers, String>>,
}

/// Decides the requests this runner holds: stores the answer of each call that finished, then
/// starts a call for each held request, `AT_ONCE` at most. The daemon runs it only once it read
/// the log to its end, so a replay of the log folds the outcomes it holds and calls nothing.
pub(crate) fn tick(
    db: &mut Connection,
    trace: &Trace,
    deciding: &mut Deciding,
) -> Result<(), Error> {
    let (finished, running): (Vec<_>, Vec<_>) = std::mem::take(&mut deciding.calls)
        .into_iter()
        .partition(|call| call.done.is_finished());
    deciding.calls = running;
    for call in finished {
        let millis = call.started.elapsed().as_millis() as u64;
        let asked = match call.done.join() {
            Ok(Ok(answers)) => Ok((answers, call.calibrated)),
            Ok(Err(why)) => Err(Asked::Failed(why)),
            Err(_) => Err(Asked::Failed("the call panicked".to_owned())),
        };
        decide(db, trace, &call.request, asked, call.threshold, millis)?;
    }
    let held: Vec<String> = db
        .prepare(HELD)?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let factory = trace.factory;
    for id in held {
        if deciding.calls.len() >= AT_ONCE {
            break;
        }
        if deciding
            .calls
            .iter()
            .any(|call| call.request.id.to_string() == id)
        {
            continue;
        }
        let Some(request) = crate::runners::stored(db, &id)? else {
            continue;
        };
        let started = priory_runtime::clock::stopwatch();
        let prepared = prepare(db, factory, &request, deciding.calls.len())?;
        let (decision, question, calibrated) = match prepared {
            Ok(prepared) => prepared,
            Err(why) => {
                let threshold = factory.intake().map_or(1.0, Decision::threshold);
                let millis = started.elapsed().as_millis() as u64;
                decide(
                    db,
                    trace,
                    &request,
                    Err(Asked::Skipped(why)),
                    threshold,
                    millis,
                )?;
                continue;
            }
        };
        let command = command(factory, decision);
        let (key_env, timeout) = (decision.key_env.clone(), decision.timeout());
        let bands: Vec<String> = factory
            .bands()
            .iter()
            .map(|band| band.to_string())
            .collect();
        let done = priory_runtime::clock::spawn(move || {
            let stdout = super::run(command, Some(&key_env), &question, timeout)?;
            let bands: Vec<&str> = bands.iter().map(String::as_str).collect();
            answers(&stdout, &bands)
        });
        deciding.calls.push(Call {
            request,
            started,
            calibrated,
            threshold: decision.threshold(),
            done,
        });
    }
    Ok(())
}

/// The point's model, the question about `request` and the model the point is calibrated on, or
/// why Priory makes no call. `running` calls have not answered yet, and count against the day's.
#[allow(clippy::type_complexity)]
fn prepare<'f>(
    db: &Connection,
    factory: &'f Factory,
    request: &Message,
    running: usize,
) -> rusqlite::Result<Result<(&'f Decision, Value, String), String>> {
    let Some(decision) = factory.intake() else {
        return Ok(Err("the factory names no [decisions.intake]".to_owned()));
    };
    let name = request.data["trigger"].as_str().unwrap_or_default();
    let Some(trigger) = factory.triggers.get(name) else {
        return Ok(Err(format!("the factory has no trigger {name}")));
    };
    let calibrated = match calibrated(db, intake_point(factory)) {
        Ok(model) => model,
        Err(why) => return Ok(Err(why)),
    };
    if let Some(spent) = spent(db, decision, running)? {
        return Ok(Err(spent));
    }
    let state = state(db, request, &trigger.value)?;
    if state.to_string().len() > STATE_LIMIT {
        return Ok(Err(format!("the request is over {STATE_LIMIT} bytes")));
    }
    let question = question(state, &factory.bands());
    Ok(Ok((decision, question, calibrated)))
}

/// Why Priory makes no intake call today, when its `daily_calls` are spent. It counts the calls
/// every runner published today, its own not read back yet, and its `running` ones. Failed calls
/// count.
fn spent(db: &Connection, decision: &Decision, running: usize) -> rusqlite::Result<Option<String>> {
    let logged: i64 = db.query_row(
        "SELECT (SELECT count(*) FROM inbox WHERE type IN (?1, ?2)
                   AND json_extract(data, '$.decision.called') = 1
                   AND date(time, 'localtime') = date('now', 'localtime'))
              + (SELECT count(*) FROM sends WHERE json_extract(message, '$.type') IN (?1, ?2)
                   AND json_extract(message, '$.data.decision.called') = 1)",
        [DROPPED, DECIDED],
        |row| row.get(0),
    )?;
    let daily = decision.daily_calls();
    Ok((logged as usize + running >= daily as usize)
        .then(|| format!("the day's {daily} calls are spent")))
}

/// Stores what the intake model said of the held `request`, or why it said nothing: the
/// `factory.decision.answered` record and the outcome for the log, in one transaction with the
/// request's move to `decided`. So a restart or a redelivered request never asks twice once the
/// answer is stored. Leaves a request this runner no longer holds alone.
fn decide(
    db: &mut Connection,
    trace: &Trace,
    request: &Message,
    asked: Result<(Answers, String), Asked>,
    threshold: f64,
    millis: u64,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let id = request.id.to_string();
    let held: Option<String> = tx
        .query_row("SELECT outcome FROM inbox WHERE id = ?1", [&id], |row| {
            row.get(0)
        })
        .optional()?;
    if held.as_deref() != Some(DECIDING) {
        return Ok(());
    }
    let called = matches!(&asked, Ok(_) | Err(Asked::Failed(_)));
    let mut record = json!({
        "point": INTAKE, "item": id, "acted": false, "called": called, "millis": millis,
    });
    let mut action = None;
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
            match act(&answers, &calibrated, threshold, &request.data[BAND]) {
                Ok(acted) => {
                    record["acted"] = json!(true);
                    record["action"] = json!(acted.name());
                    action = Some(acted);
                }
                Err(why) => record["why"] = json!(why),
            }
        }
    }
    if let Value::Object(fields) = &mut record {
        fields.retain(|_, value| !value.is_null());
    }
    crate::runners::send(&tx, &outcome(request, &record, action.as_ref()))?;
    trace::record(&tx, trace, "factory.decision.answered", record)?;
    tx.execute(
        "UPDATE inbox SET outcome = ?2 WHERE id = ?1",
        [id.as_str(), ANSWERED],
    )?;
    tx.commit()
}

/// What Priory does on a sure answer of the calibrated model.
#[derive(Debug, PartialEq)]
enum Action {
    /// The request is noise: it starts no task.
    Dropped(Answer),
    /// The request moves from its band to the model's.
    Banded { from: Value, to: Answer },
}

impl Action {
    fn name(&self) -> &'static str {
        match self {
            Action::Dropped(_) => "dropped",
            Action::Banded { .. } => "banded",
        }
    }
}

/// What Priory does with a request in `band` that the model answered, when both answers came from
/// the calibrated model and it is sure, or why it does nothing.
fn act(
    answers: &Answers,
    calibrated: &str,
    threshold: f64,
    band: &Value,
) -> Result<Action, String> {
    let Answers { noise, band: to } = answers;
    if let Some(other) = [noise, to]
        .into_iter()
        .find(|answer| answer.model != calibrated)
    {
        return Err(format!(
            "answered by {}, calibrated on {calibrated}",
            other.model
        ));
    }
    if noise.choice == "yes" && noise.probability >= threshold {
        return Ok(Action::Dropped(noise.clone()));
    }
    if to.probability < threshold {
        return Err(format!("under the threshold {threshold}"));
    }
    if band == to.choice.as_str() {
        return Err(format!("the request is in {} already", to.choice));
    }
    Ok(Action::Banded {
        from: band.clone(),
        to: to.clone(),
    })
}

/// The outcome of the held `request` for the log, with the answer `record`: a drop, read as a
/// `pre` script's drop, or the band Priory set, none when it set none. Its id comes from the
/// request's, so a second publish of it adds nothing to the log.
fn outcome(request: &Message, record: &Value, action: Option<&Action>) -> Message {
    let data = &request.data;
    let (kind, mut fields) = match action {
        Some(Action::Dropped(noise)) => (
            DROPPED,
            json!({
                "script": format!("decision model {}", noise.model),
                "exit": null,
                "reason": format!("noise at {}", noise.probability),
                "seconds": 0,
                "source": data["source"],
            }),
        ),
        Some(Action::Banded { from, to }) => (
            DECIDED,
            json!({
                BAND: to.choice,
                super::DECIDED: {
                    BAND: { "from": from, "to": to.choice },
                    "probability": to.probability,
                    "model": to.model,
                },
            }),
        ),
        None => (DECIDED, json!({})),
    };
    fields["trigger"] = data["trigger"].clone();
    fields["key"] = data["key"].clone();
    fields["request"] = json!(request.id.to_string());
    fields["decision"] = record.clone();
    let mut message = crate::runners::stamped(kind, fields, &format!("intake/{}", request.id));
    message.subject = request.subject.clone();
    message
}

/// What the model reads about `message`: its source event's type, and the title and text the task
/// would read, with the trigger's intent and no-op cases.
fn state(db: &Connection, message: &Message, trigger: &Trigger) -> rusqlite::Result<Value> {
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
    let (point, decision) = intake_point(factory)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_held_requests_are_read_by_the_deciding_index_and_are_those_a_bound_outcome_finds() {
        let mut db = crate::state::memory();
        db.execute_batch(
            "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
             INSERT INTO inbox (id, type, subject, time, data, links, outcome)
               SELECT 'm' || i, 'factory.task.requested', 'cli:t' || i, '2026-12-01T00:00:00Z',
                 '{}', '[]', iif(i % 1000 = 0, 'deciding', 'ignored') FROM n;",
        )
        .unwrap();
        let ids = |db: &Connection, sql: &str, bound: &[&str]| -> Vec<String> {
            db.prepare(sql)
                .unwrap()
                .query_map(rusqlite::params_from_iter(bound), |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let bound = "SELECT id FROM inbox WHERE outcome = ?1 ORDER BY seq";

        let (held, scanned) = crate::state::full_scans(&mut db, |db| ids(db, HELD, &[]));
        let by_value = ids(&db, bound, &[DECIDING]);
        let plan = crate::state::query_plan(&db, HELD);
        db.execute_batch("DROP INDEX inbox_deciding").unwrap();
        let (_, unindexed) = crate::state::full_scans(&mut db, |db| ids(db, HELD, &[]));

        assert_eq!(held, ["m1000", "m2000", "m3000", "m4000", "m5000"]);
        assert_eq!(held, by_value);
        assert!(plan.contains("INDEX inbox_deciding"), "{plan}");
        assert!(scanned < 10, "{scanned} full scan steps");
        assert!(unindexed > 4_000, "{unindexed} full scan steps");
    }

    fn answer(choice: &str, probability: f64, model: &str) -> Answer {
        Answer {
            model: model.to_owned(),
            choice: choice.to_owned(),
            probability,
            input_tokens: None,
        }
    }

    #[test]
    fn a_band_from_another_model_than_the_calibrated_one_is_not_acted_on() {
        let answers = Answers {
            noise: answer("no", 0.95, "jev-1.14.0"),
            band: answer("now", 0.95, "jev-1.15.0"),
        };

        let acted = act(&answers, "jev-1.14.0", 0.9, &json!("today"));

        assert_eq!(
            acted,
            Err("answered by jev-1.15.0, calibrated on jev-1.14.0".to_owned())
        );
    }

    #[test]
    fn a_sure_band_from_the_calibrated_model_moves_the_request() {
        let answers = Answers {
            noise: answer("no", 0.95, "jev-1.14.0"),
            band: answer("now", 0.95, "jev-1.14.0"),
        };

        let acted = act(&answers, "jev-1.14.0", 0.9, &json!("today"));

        assert_eq!(
            acted,
            Ok(Action::Banded {
                from: json!("today"),
                to: answers.band.clone()
            })
        );
    }
}
