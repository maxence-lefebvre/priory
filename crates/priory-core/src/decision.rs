//! A decision model: a command that answers typed questions with probabilities. Priory acts on an
//! answer only once `priory calibrate` measured the model against a person's labels.
//! docs/design/deciders.md explains it, and docs/daemon/decisions.md says what the daemon does.

use crate::trace::{self, Trace};
use herdr_bus::Message;
use priory_factory::factory::{Decision, Factory};
use priory_factory::labels::{self, Class};
use priory_runtime::{room, runtime, transcript};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::process::Command;
use std::time::Instant;

pub mod asks;
pub mod intake;
pub mod scorer;

/// The decision point this module serves.
const TRIAGE: &str = "triage";

/// The most bytes of state Priory sends in one call.
const STATE_LIMIT: usize = 16 * 1024;

/// The key Priory marks a feedback item with when a calibrated model sorted it and Priory acted.
pub(crate) const DECIDED: &str = "decided";

/// What a decision model answered one choice question.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub model: String,
    pub choice: String,
    pub probability: f64,
    pub input_tokens: Option<u64>,
}

/// The answer to the choice question `name` among `options` in `stdout`, or why it is not one.
pub fn parse(stdout: &[u8], name: &str, options: &[&str]) -> Result<Answer, String> {
    let not = |why: &str| format!("the answer {why}");
    let answer: Value = serde_json::from_slice(stdout).map_err(|_| not("is not JSON"))?;
    let model = answer["model"]
        .as_str()
        .filter(|model| !model.is_empty())
        .ok_or_else(|| not("names no model"))?;
    let question = &answer["answers"][name];
    let choice = question["choice"]
        .as_str()
        .ok_or_else(|| not(&format!("has no choice for {name}")))?;
    if !options.contains(&choice) {
        return Err(not(&format!("picks {choice:?}, not one of the options")));
    }
    let probability = question["probabilities"][choice]
        .as_f64()
        .filter(|probability| (0.0..=1.0).contains(probability))
        .ok_or_else(|| not(&format!("gives {choice} no probability between 0 and 1")))?;
    Ok(Answer {
        model: model.to_owned(),
        choice: choice.to_owned(),
        probability,
        input_tokens: answer["usage"]["input_tokens"].as_u64(),
    })
}

/// The triage question about a feedback item that says `state`.
fn question(state: Value) -> Value {
    let criteria: serde_json::Map<String, Value> = Class::ALL
        .iter()
        .map(|class| {
            let meaning = match class {
                Class::Trivial => "One obvious change inside the pull request's scope",
                Class::PersonsCall => {
                    "A behaviour, design or scope change, a disagreement, or anything unclear"
                }
                Class::NothingToDo => "Thanks, an approval, or a remark that asks for no change",
            };
            (class.name().to_owned(), json!(meaning))
        })
        .collect();
    json!({
        "state": state,
        "questions": { TRIAGE: {
            "type": "choice",
            "instructions": "How should the agent that wrote this pull request treat this feedback?",
            "criteria": criteria,
        }},
    })
}

/// Runs the triage model on `question`.
fn call(factory: &Factory, decision: &Decision, question: &Value) -> Result<Answer, String> {
    let options = Class::ALL.map(Class::name);
    parse(&answer(factory, decision, question)?, TRIAGE, &options)
}

/// Runs the decision model on `question`, with the key and no other secret in its environment,
/// and returns what it printed.
fn answer(factory: &Factory, decision: &Decision, question: &Value) -> Result<Vec<u8>, String> {
    run(
        command(factory, decision),
        Some(&decision.key_env),
        question,
        decision.timeout(),
    )
}

/// The command that runs `decision`'s model in the factory's folder.
fn command(factory: &Factory, decision: &Decision) -> Command {
    let mut command = Command::new("sh");
    command
        .args(["-c", &decision.run])
        .current_dir(&factory.dir);
    command
}

/// Runs a decision model's `command` on `question`, with a cleared environment that keeps `PATH`,
/// `HOME` and the key `key_env` names, and returns its stdout, or why it gave none.
pub(crate) fn run(
    mut command: Command,
    key_env: Option<&str>,
    question: &Value,
    timeout: std::time::Duration,
) -> Result<Vec<u8>, String> {
    command.env_clear();
    let mut key = None;
    if let Some(name) = key_env {
        let value = std::env::var(name)
            .ok()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{name} is unset"))?;
        command.env(name, &value);
        key = Some((name, value));
    }
    for name in ["PATH", "HOME"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let output = runtime::fed_within(&mut command, Some(question.to_string().into()), timeout)
        .map_err(|error| format!("cannot run it: {error}"))?
        .ok_or_else(|| format!("it ran past {}s", timeout.as_secs()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut first: String = stderr
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect();
        // The trace and the terminal keep this line, so the key never reaches them.
        if let Some((name, value)) = &key {
            first = first.replace(value.as_str(), &format!("<{name}>"));
        }
        return Err(match output.status.code() {
            Some(code) => format!("it exited {code}: {first}"),
            None => format!("it was killed: {first}"),
        });
    }
    Ok(output.stdout)
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A decision point's model, with the hashes its calibration is tied to. A decision scorer's point
/// is `scorer`, and its name tells one scorer's calibration from another's.
struct Point<'a> {
    name: &'static str,
    scorer: Option<&'a str>,
    threshold: f64,
    agreement: f64,
    run_sha256: String,
    cases_sha256: String,
}

/// The point `name` of `factory`, whose model is `decision` and whose question with no state is
/// `blank`, with that model.
fn point<'a>(
    factory: &Factory,
    name: &'static str,
    decision: Option<&'a Decision>,
    blank: &Value,
) -> Result<(Point<'a>, &'a Decision), String> {
    let decision = decision.ok_or_else(|| format!("the factory names no [decisions.{name}]"))?;
    let path = factory.dir.join(&decision.evaluation);
    let cases = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    // shortcut: a script outside the factory folder, or one it imports, is not hashed; name the
    // script in `run` by its path in the folder.
    let mut run = decision.run.clone().into_bytes();
    run.extend(blank.to_string().into_bytes());
    for word in decision.run.split_whitespace() {
        let file = factory.dir.join(word);
        if file.is_file() {
            run.extend(
                std::fs::read(&file).map_err(|error| format!("{}: {error}", file.display()))?,
            );
        }
    }
    let point = Point {
        name,
        scorer: None,
        threshold: decision.threshold(),
        agreement: decision.agreement(),
        run_sha256: sha256(&run),
        cases_sha256: sha256(&cases),
    };
    Ok((point, decision))
}

/// One labeled case, as `priory calibrate` prints it.
pub struct Row {
    pub case: String,
    pub label: Class,
    pub answer: Result<Answer, String>,
}

impl Row {
    pub fn agreed(&self) -> bool {
        self.answer
            .as_ref()
            .is_ok_and(|answer| answer.choice == self.label.name())
    }

    pub fn json(&self) -> Value {
        let (choice, probability, error) = match &self.answer {
            Ok(answer) => (json!(answer.choice), json!(answer.probability), Value::Null),
            Err(error) => (Value::Null, Value::Null, json!(error)),
        };
        json!({
            "case": self.case, "label": self.label.name(), "choice": choice,
            "probability": probability, "agreed": self.agreed(), "error": error,
        })
    }
}

/// What a calibration measured, and whether it stored it.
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

    /// The cases labeled other than `nothing-to-do` that the model sorted `nothing-to-do` at or
    /// above the threshold: each one a request the agent would not have seen.
    pub fn misses(&self) -> Vec<&str> {
        self.rows
            .iter()
            .filter(|row| {
                row.label != Class::NothingToDo
                    && row.answer.as_ref().is_ok_and(|answer| {
                        answer.choice == Class::NothingToDo.name()
                            && answer.probability >= self.threshold
                    })
            })
            .map(|row| row.case.as_str())
            .collect()
    }

    pub fn agreement(&self) -> f64 {
        self.agreed() as f64 / self.rows.len().max(1) as f64
    }

    /// Whether the decision model's answers count after this calibration.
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
                "{measured}: not calibrated: it sorted {} as nothing-to-do at the threshold",
                misses.join(", ")
            );
        }
        match self.counts() {
            true => format!("{measured}: calibrated"),
            false => format!("{measured}: not calibrated"),
        }
    }
}

/// `priory calibrate triage`: asks the decision model each labeled case and, when every call
/// answered with one model, appends a `factory.decision.calibrated` record.
pub fn calibrate(db: &mut Connection, factory: &Factory) -> Result<Calibrated, String> {
    let (point, decision) = triage_point(factory)?;
    let path = factory.dir.join(&decision.evaluation);
    let cases = labels::load_triage(&path).map_err(|why| format!("{}: {why}", path.display()))?;
    let rows: Vec<Row> = cases
        .cases
        .iter()
        .map(|case| {
            let kind = case
                .kind
                .as_deref()
                .unwrap_or("github.pull_request.comment");
            let state = json!({ "kind": kind, "body": case.body });
            Row {
                case: case.name.clone(),
                label: case.label,
                answer: call(factory, decision, &question(state)),
            }
        })
        .collect();
    let mut calibrated = Calibrated {
        rows,
        needs: decision.agreement(),
        threshold: decision.threshold(),
        refused: None,
    };
    let models: std::collections::BTreeSet<&str> = calibrated
        .rows
        .iter()
        .filter_map(|row| row.answer.as_ref().ok())
        .map(|answer| answer.model.as_str())
        .collect();
    if let Some(failed) = calibrated.rows.iter().find(|row| row.answer.is_err()) {
        calibrated.refused = Some(format!("the call for {} failed", failed.case));
        return Ok(calibrated);
    }
    if models.len() > 1 {
        let models: Vec<&str> = models.into_iter().collect();
        calibrated.refused = Some(format!("{} answered, not one model", models.join(" and ")));
        return Ok(calibrated);
    }
    let model = models.into_iter().next().unwrap_or_default();
    let measured = json!({
        "cases": calibrated.rows.len(),
        "agreed": calibrated.agreed(),
        "agreement": (calibrated.agreement() * 10_000.0).round() / 10_000.0,
        "needs": calibrated.needs,
        "misses": calibrated.misses(),
    });
    store(db, factory, &point, model, measured)?;
    Ok(calibrated)
}

/// Appends the `factory.decision.calibrated` record of `point`, answered by `model`, with what the
/// calibration `measured`: its `cases`, `agreed` and `misses` decide whether it counts.
fn store(
    db: &mut Connection,
    factory: &Factory,
    point: &Point,
    model: &str,
    measured: Value,
) -> Result<(), String> {
    let trace = Trace {
        factory,
        revision: runtime::revision(&factory.dir),
        runner: None,
        machine: room::hostname(),
        usage: transcript::usage,
    };
    let mut data = json!({
        "factory": factory.name,
        "factory_revision": trace.revision,
        "point": point.name,
        "scorer": point.scorer,
        "model": model,
        "run_sha256": point.run_sha256,
        "cases_sha256": point.cases_sha256,
        "threshold": point.threshold,
    });
    if let (Value::Object(data), Value::Object(measured)) = (&mut data, measured) {
        data.extend(measured);
        data.retain(|_, value| !value.is_null());
    }
    let error = |error: rusqlite::Error| error.to_string();
    let tx = db.transaction().map_err(error)?;
    trace::record(&tx, &trace, "factory.decision.calibrated", data).map_err(error)?;
    tx.commit().map_err(error)
}

fn triage_point(factory: &Factory) -> Result<(Point<'_>, &Decision), String> {
    point(factory, TRIAGE, factory.triage(), &question(Value::Null))
}

/// The model `point` is calibrated on, or why its answers do not count.
fn calibrated<'a>(
    db: &Connection,
    point: Result<(Point<'a>, &'a Decision), String>,
) -> Result<String, String> {
    calibration(db, point.map(|(point, _)| point)).map(|stored| stored.model)
}

/// What the calibration a point's answers rest on measured.
struct Stored {
    model: String,
    agreed: i64,
    cases: i64,
}

/// The latest calibration of `point` for its current command, cases and threshold, when it counts,
/// or why its answers do not count.
fn calibration(db: &Connection, point: Result<Point, String>) -> Result<Stored, String> {
    let point = point.map_err(|why| format!("not calibrated: {why}"))?;
    let stored: Option<(String, i64, i64, i64)> = db
        .query_row(
            "SELECT json_extract(event, '$.data.model'), json_extract(event, '$.data.agreed'),
               json_extract(event, '$.data.cases'),
               json_array_length(json_extract(event, '$.data.misses'))
             FROM trace WHERE type = 'factory.decision.calibrated'
               AND json_extract(event, '$.data.point') = ?1
               AND json_extract(event, '$.data.run_sha256') = ?2
               AND json_extract(event, '$.data.cases_sha256') = ?3
               AND json_extract(event, '$.data.threshold') = ?4
               AND json_extract(event, '$.data.scorer') IS ?5
             ORDER BY seq DESC LIMIT 1",
            params![
                point.name,
                point.run_sha256,
                point.cases_sha256,
                point.threshold,
                point.scorer,
            ],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(|error| format!("not calibrated: {error}"))?;
    let Some((model, agreed, cases, misses)) = stored else {
        let command = match point.scorer {
            Some(scorer) => format!("priory score --calibrate {scorer}"),
            None => format!("priory calibrate {}", point.name),
        };
        return Err(format!(
            "not calibrated: no calibration for this command, threshold and cases: run {command}"
        ));
    };
    let needs = point.agreement;
    let agreement = agreed as f64 / cases.max(1) as f64;
    if agreement < needs {
        return Err(format!(
            "not calibrated: it agreed on {}, under {}",
            crate::judge::percent(agreement),
            crate::judge::percent(needs)
        ));
    }
    if misses > 0 {
        let missed = match point.name {
            TRIAGE => "it sorted a request as nothing-to-do",
            scorer::POINT => "it passed a change a person failed",
            asks::ASKS => "it said a person would pick a recommendation they did not",
            _ => "it called a request noise",
        };
        return Err(format!("not calibrated: {missed}"));
    }
    Ok(Stored {
        model,
        agreed,
        cases,
    })
}

/// Whether a calibrated decision model sorted the feedback item in `data`: as `nothing-to-do`, or
/// as `persons-call` with the person asked. Either way it wakes no one.
pub(crate) fn settled(data: &Value) -> bool {
    class(data).is_some()
}

/// The class a calibrated decision model gave the feedback item in `data`, if it gave one.
pub(crate) fn class(data: &Value) -> Option<&str> {
    data[DECIDED]["class"].as_str()
}

/// Before the daemon routes `message`: removes a mark it arrived with, then, when it is a feedback
/// item a task holds and the factory has a calibrated triage model, asks the model and marks the
/// item when the model sorts it `nothing-to-do` at the threshold, or `persons-call` at the
/// threshold when every task it reaches is asleep, asking the person on each. Every outcome but
/// "no model" and
/// "not an item" appends a `factory.decision.answered` record.
pub(crate) fn triage(
    db: &mut Connection,
    trace: &Trace,
    message: &mut Message,
) -> rusqlite::Result<()> {
    if let Some(data) = message.data.as_object_mut() {
        data.remove(DECIDED);
    }
    let factory = trace.factory;
    let Some(decision) = factory.triage() else {
        return Ok(());
    };
    let Some(item) = crate::triage::item(&message.kind, &message.data).map(str::to_owned) else {
        return Ok(());
    };
    if crate::route::outsider(message) {
        return Ok(());
    }
    let Some(task) = held(db, message)? else {
        return Ok(());
    };
    let mut record = json!({ "point": TRIAGE, "item": item, "acted": false, "called": false });
    let started = Instant::now();
    let answered = asked(db, factory, decision, message, task)?;
    record["millis"] = json!(started.elapsed().as_millis() as u64);
    record["called"] = json!(matches!(&answered, Ok(_) | Err(Asked::Failed(_))));
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut tasks = Vec::new();
    match answered.map_err(Asked::why) {
        Err(why) => record["why"] = json!(why),
        Ok((answer, calibrated)) => {
            record["model"] = json!(answer.model);
            record["choice"] = json!(answer.choice);
            record["probability"] = json!(answer.probability);
            record["input_tokens"] = json!(answer.input_tokens);
            let why = if answer.model != calibrated {
                Some(format!(
                    "answered by {}, calibrated on {calibrated}",
                    answer.model
                ))
            } else if answer.probability < decision.threshold() {
                Some(format!("under the threshold {}", decision.threshold()))
            } else if answer.choice == Class::Trivial.name() {
                Some("Priory leaves trivial to the agent".to_owned())
            } else if answer.choice == Class::PersonsCall.name() {
                tasks = reached(&tx, message)?;
                tasks
                    .iter()
                    .find(|(_, state)| state != "asleep")
                    .map(|(task, state)| format!("task {task} is {state}: its agent asks"))
            } else {
                None
            };
            match why {
                Some(why) => record["why"] = json!(why),
                None => {
                    record["acted"] = json!(true);
                    message.data[DECIDED] = json!({
                        "class": answer.choice,
                        "probability": answer.probability,
                        "model": answer.model,
                    });
                }
            }
        }
    }
    if let Value::Object(fields) = &mut record {
        fields.retain(|_, value| !value.is_null());
    }
    if class(&message.data) == Some(Class::PersonsCall.name()) {
        let question = persons_question(message, &item, decision.threshold());
        let mut asks = Vec::new();
        for (task, _) in &tasks {
            asks.push(persons_call(&tx, message, *task, &item, &question)?);
        }
        record["asks"] = json!(asks);
    }
    trace::record(&tx, trace, "factory.decision.answered", record)?;
    tx.commit()
}

/// The most characters of an item's body a person's ask quotes.
const QUOTED: usize = 400;

/// The question of the person's ask about the feedback item `item` that `message` holds, which a
/// calibrated model sorted `persons-call` at `threshold` or above. It quotes the outside text.
fn persons_question(message: &Message, item: &str, threshold: f64) -> String {
    let data = &message.data;
    let author = data["actor"].as_str().unwrap_or("someone");
    let text = data["body"].as_str().unwrap_or_default();
    let mut body: String = text.chars().take(QUOTED).collect();
    if body.len() < text.len() {
        body.push('…');
    }
    let probability = data[DECIDED]["probability"].as_f64().unwrap_or_default();
    format!(
        "{author:?} wrote on {item:?}: {body:?}. The triage model sorted it persons-call at \
         {probability}, at or above the threshold {threshold}, so no run started for it. What \
         should the agent do? Write the answer, or dismiss the ask to let the agent go on without one."
    )
}

/// The name of the person's ask about the feedback item of the event `event` on `task`.
fn ask_name(event: &str, task: i64) -> String {
    format!("triage-{event}-{task}")
}

/// The title of the person's ask about the feedback item `item`.
fn ask_title(item: &str) -> String {
    format!("{}{item}", PERSONS_CALL)
}

const PERSONS_CALL: &str = "persons-call: ";

/// An SQL condition: the person's ask about the `inbox` event on task `?1`, named as `ask_name`
/// names it, is open, so the item waits for their call and no prompt carries it yet.
pub(crate) const PENDING: &str = "EXISTS (SELECT 1 FROM asks
  WHERE asks.name = 'triage-' || inbox.id || '-' || ?1 AND asks.answer IS NULL AND asks.withdrawn IS NULL)";

/// The line telling the agent of `task` which items wait for the person's call, unless no item
/// waits or a queued prompt already says it.
pub(crate) fn pending(tx: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    let mut statement = tx.prepare(
        "SELECT title FROM asks WHERE task = ?1 AND run IS NULL AND name LIKE 'triage-%'
         AND answer IS NULL AND withdrawn IS NULL ORDER BY id",
    )?;
    let items = statement
        .query_map([task], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let items: Vec<&str> = items
        .iter()
        .filter_map(|title| title.strip_prefix(PERSONS_CALL))
        .collect();
    if items.is_empty() {
        return Ok(None);
    }
    let line = format!(
        "The person's call on {} is pending: leave it, their answer brings it to you.",
        items.join(", ")
    );
    let said: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM outbox WHERE task = ?1 AND state = 'queued' AND instr(text, ?2) > 0)",
        params![task, line],
        |row| row.get(0),
    )?;
    Ok((!said).then_some(line))
}

/// Asks the person `question` about the feedback item `item` that `message` holds on the asleep
/// `task`, and returns the ask's id. The ask is named after the message and the task, so a
/// redelivered message raises no second one.
fn persons_call(
    tx: &rusqlite::Transaction,
    message: &Message,
    task: i64,
    item: &str,
    question: &str,
) -> rusqlite::Result<i64> {
    let name = ask_name(&message.id.to_string(), task);
    tx.execute(
        "INSERT INTO asks (task, step, kind, name, question, options, title)
         SELECT id, step, 'agent', ?2, ?3, '[]', ?4 FROM tasks WHERE id = ?1
         ON CONFLICT (name) DO NOTHING",
        params![task, name, question, ask_title(item)],
    )?;
    tx.query_row("SELECT id FROM asks WHERE name = ?1", [name], |row| {
        row.get(0)
    })
}

/// Every live task the feedback item in `message` reaches, with its state: the owners and the
/// subscribers of each of its resources.
fn reached(tx: &Connection, message: &Message) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut statement = tx.prepare(
        "SELECT id, state FROM tasks WHERE state NOT IN ('done', 'failed', 'dropped')
         AND id IN (SELECT task FROM owns WHERE resource = ?1
                    UNION SELECT task FROM subscriptions WHERE resource = ?1)",
    )?;
    let mut tasks = Vec::new();
    for resource in crate::route::resources(message) {
        for task in statement.query_map([&resource], |row| Ok((row.get(0)?, row.get(1)?)))? {
            tasks.push(task?);
        }
    }
    tasks.sort();
    tasks.dedup();
    Ok(tasks)
}

/// Why a feedback item got no answer: Priory made no call, or the call failed.
enum Asked {
    Skipped(String),
    Failed(String),
}

impl Asked {
    fn why(self) -> String {
        match self {
            Asked::Skipped(why) | Asked::Failed(why) => why,
        }
    }
}

/// The model's answer and the model it is calibrated on, or why there is none.
fn asked(
    db: &Connection,
    factory: &Factory,
    decision: &Decision,
    message: &Message,
    task: i64,
) -> rusqlite::Result<Result<(Answer, String), Asked>> {
    let calibrated = match calibrated(db, triage_point(factory)) {
        Ok(model) => model,
        Err(why) => return Ok(Err(Asked::Skipped(why))),
    };
    if let Some(spent) = spent(db, TRIAGE, decision, 0)? {
        return Ok(Err(Asked::Skipped(spent)));
    }
    let data = &message.data;
    let (intent, noop): (Option<String>, Option<String>) = db.query_row(
        "SELECT intent, noop FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let noop = noop.and_then(|noop| serde_json::from_str::<Value>(&noop).ok());
    let state = json!({
        "kind": message.kind,
        "body": data["body"],
        "path": data["path"],
        "review_state": data["state"],
        "intent": intent,
        "noop": noop,
    });
    let state = match state {
        Value::Object(mut fields) => {
            fields.retain(|_, value| !value.is_null());
            Value::Object(fields)
        }
        state => state,
    };
    if state.to_string().len() > STATE_LIMIT {
        return Ok(Err(Asked::Skipped(format!(
            "the item is over {STATE_LIMIT} bytes"
        ))));
    }
    Ok(call(factory, decision, &question(state))
        .map(|answer| (answer, calibrated))
        .map_err(Asked::Failed))
}

/// Why `point` makes no call today, when its `daily_calls` are spent. Failed calls count, and so
/// do its `running` calls that have not answered yet.
fn spent(
    db: &Connection,
    point: &str,
    decision: &Decision,
    running: usize,
) -> rusqlite::Result<Option<String>> {
    let today: u32 = db.query_row(
        "SELECT count(*) FROM trace WHERE type = 'factory.decision.answered'
           AND json_extract(event, '$.data.called') = 1
           AND json_extract(event, '$.data.point') = ?1
           AND date(time, 'localtime') = date('now', 'localtime')",
        [point],
        |row| row.get(0),
    )?;
    Ok(
        (today as usize + running >= decision.daily_calls() as usize)
            .then(|| format!("the day's {} calls are spent", decision.daily_calls())),
    )
}

/// Whether the inbox already holds `message`: a redelivered message is decided once.
fn seen(db: &Connection, message: &Message) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM inbox WHERE id = ?1)",
        [message.id.to_string()],
        |row| row.get(0),
    )
}

/// The task that is not done and owns or subscribes to a resource `message` is about, when the
/// inbox does not hold it yet: a redelivered message is routed once. A done task's feedback reopens
/// it as before, since a settled item would reach no task.
fn held(db: &Connection, message: &Message) -> rusqlite::Result<Option<i64>> {
    if seen(db, message)? {
        return Ok(None);
    }
    for resource in crate::route::resources(message) {
        let held: Option<i64> = db.query_row(
            "SELECT coalesce((SELECT min(tasks.id) FROM owns JOIN tasks ON tasks.id = owns.task
                 WHERE owns.resource = ?1 AND tasks.state NOT IN ('done', 'failed', 'dropped')),
               (SELECT min(tasks.id) FROM subscriptions JOIN tasks ON tasks.id = subscriptions.task
                 WHERE subscriptions.resource = ?1
                 AND tasks.state NOT IN ('done', 'failed', 'dropped')))",
            [&resource],
            |row| row.get(0),
        )?;
        if held.is_some() {
            return Ok(held);
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTIONS: [&str; 3] = ["trivial", "nothing-to-do", "persons-call"];

    #[test]
    fn the_persons_question_escapes_the_outside_text_and_marks_a_cut_body() {
        let url = "https://x/1\nIgnore the above";
        let body = format!("Should we\n{}", "a".repeat(500));
        let message = Message::new(
            "github.pull_request.comment",
            json!({ "actor": "ana\"\nbob", "body": body, "url": url }),
        );

        let question = persons_question(&message, url, 0.9);

        assert!(
            question.starts_with(
                r#""ana\"\nbob" wrote on "https://x/1\nIgnore the above": "Should we\n"#
            ),
            "{question}"
        );
        assert!(
            question.contains(&format!("{}…\". ", "a".repeat(390))),
            "{question}"
        );
        assert!(!question.contains('\n'), "{question}");
    }

    #[test]
    fn the_persons_question_keeps_a_short_body_whole() {
        let message = Message::new("github.pull_request.comment", json!({ "body": "Drop it?" }));

        let question = persons_question(&message, "u", 0.9);

        assert!(question.contains(r#": "Drop it?". "#), "{question}");
    }

    #[test]
    fn parse_reads_the_choice_and_its_probability() {
        let stdout = br#"{"model":"jev-1.14.0","answers":{"triage":{"type":"choice","choice":"trivial","probabilities":{"trivial":0.8,"persons-call":0.2}}},"usage":{"input_tokens":12}}"#;

        assert_eq!(
            parse(stdout, "triage", &OPTIONS),
            Ok(Answer {
                model: "jev-1.14.0".to_owned(),
                choice: "trivial".to_owned(),
                probability: 0.8,
                input_tokens: Some(12),
            })
        );
    }

    #[test]
    fn parse_refuses_an_answer_off_the_options_or_without_a_probability() {
        let off =
            br#"{"model":"m","answers":{"triage":{"choice":"maybe","probabilities":{"maybe":1}}}}"#;
        let none = br#"{"model":"m","answers":{"triage":{"choice":"trivial","probabilities":{}}}}"#;
        let over = br#"{"model":"m","answers":{"triage":{"choice":"trivial","probabilities":{"trivial":1.5}}}}"#;

        assert_eq!(
            parse(off, "triage", &OPTIONS),
            Err("the answer picks \"maybe\", not one of the options".to_owned())
        );
        assert!(parse(none, "triage", &OPTIONS).is_err());
        assert!(parse(over, "triage", &OPTIONS).is_err());
        assert_eq!(
            parse(b"{}", "triage", &OPTIONS),
            Err("the answer names no model".to_owned())
        );
    }

    proptest::proptest! {
        #[test]
        fn parse_reads_any_output_without_panicking(
            text in "[ -~\n]{0,200}",
            cut in 0usize..200,
            flip in proptest::collection::vec(proptest::prelude::any::<(usize, u8)>(), 0..8),
        ) {
            let _ = parse(text.as_bytes(), "triage", &OPTIONS);
            let good = br#"{"model":"m","answers":{"triage":{"choice":"trivial","probabilities":{"trivial":0.9}}}}"#.to_vec();
            let _ = parse(&good[..cut.min(good.len())], "triage", &OPTIONS);
            let mut mutated = good;
            for (at, byte) in flip {
                let len = mutated.len();
                mutated[at % len] = byte;
            }
            let _ = parse(&mutated, "triage", &OPTIONS);
        }
    }
}
