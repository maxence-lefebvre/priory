use crate::trace::Trace;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use uuid::Uuid;

/// How many trace records one request carries at most.
const BATCH: i64 = 200;

/// Namespaces the ids derived from a record's source and task, run or record id.
const IDS: Uuid = Uuid::from_u128(0x5d0c_7a1e_3b8f_4e2a_9c61_0f4d_2b7e_8a93);

/// How many sends of one batch may start without the daemon seeing them end, as when it stops
/// while `curl` runs, before the batch is skipped.
pub(crate) const UNSEEN: i64 = 3;

/// How far an endpoint has received: the last `trace.seq` and the last `task_ends.seq` it accepted.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Cursor {
    seq: i64,
    ended: i64,
}

/// What `pending` found past an endpoint's cursor.
#[derive(Debug, PartialEq)]
pub(crate) enum Pending {
    /// Records that make no span: the cursor moves past them without a send.
    Empty(Cursor),
    /// An OTLP/HTTP JSON request, and the cursor after its records.
    Batch(Cursor, Value),
    /// A batch whose sends started `UNSEEN` times with no end seen: it is skipped.
    Unseen(Cursor),
}

/// What is pending past `endpoint`'s cursor: at most a batch of trace records and a batch of task
/// ends, or exactly the batch `sending` recorded when one is in flight. `None` when nothing is.
pub(crate) fn pending(
    db: &Connection,
    endpoint: &str,
    trace: &Trace,
) -> rusqlite::Result<Option<Pending>> {
    let mut cursor = db
        .query_row(
            "SELECT seq, ended FROM exports WHERE endpoint = ?1",
            [endpoint],
            |row| {
                Ok(Cursor {
                    seq: row.get(0)?,
                    ended: row.get(1)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default();
    let in_flight = db
        .query_row(
            "SELECT seq, ended, attempts FROM export_sends WHERE endpoint = ?1",
            [endpoint],
            |row| {
                let recorded = Cursor {
                    seq: row.get(0)?,
                    ended: row.get(1)?,
                };
                Ok((recorded, row.get::<_, i64>(2)?))
            },
        )
        .optional()?;
    if let Some((recorded, attempts)) = in_flight
        && attempts >= UNSEEN
    {
        return Ok(Some(Pending::Unseen(recorded)));
    }
    let recorded = in_flight.map(|(recorded, _)| recorded);
    let bound = recorded.unwrap_or(Cursor {
        seq: i64::MAX,
        ended: i64::MAX,
    });
    let mut statement = db.prepare(
        "SELECT trace.seq, trace.event, runs.agent,
         CAST(round(unixepoch(runs.started, 'subsec') * 1000) AS INTEGER),
         CAST(round(unixepoch(json_extract(trace.event, '$.data.started'), 'subsec') * 1000) AS INTEGER),
         CAST(round(unixepoch(trace.time, 'subsec') * 1000) AS INTEGER)
         FROM trace LEFT JOIN runs
           ON runs.id = CAST(json_extract(trace.event, '$.data.run') AS INTEGER)
         WHERE trace.seq > ?1 AND trace.seq <= ?3
         ORDER BY trace.seq LIMIT ?2",
    )?;
    let rows = statement.query_map(params![cursor.seq, BATCH, bound.seq], |row| {
        Ok(Row {
            seq: row.get(0)?,
            event: serde_json::from_str(&row.get::<_, String>(1)?).unwrap_or(Value::Null),
            agent: row.get(2)?,
            run_started: row.get(3)?,
            started: row.get(4)?,
            time: row.get(5)?,
        })
    })?;
    let mut pending = false;
    let mut spans = Vec::new();
    for row in rows {
        let row = row?;
        pending = true;
        cursor.seq = row.seq;
        match row.event["type"].as_str() {
            Some("factory.step.ended") => {
                let step = step_spans(&row);
                if let Some(parent) = step.last() {
                    spans.extend(consult_spans(db, &row, parent)?);
                }
                spans.extend(step);
            }
            Some(crate::reload::RELOADED | crate::reload::REFUSED) => {
                spans.extend(reload_span(&row))
            }
            _ => {}
        }
    }
    let source = crate::trace::source(trace);
    let mut ends = db.prepare(
        "SELECT task_ends.seq, task_ends.task, task_ends.generation, task_ends.state,
         CAST(round(unixepoch(task_ends.created, 'subsec') * 1000) AS INTEGER),
         CAST(round(unixepoch(task_ends.ended, 'subsec') * 1000) AS INTEGER),
         tasks.key, tasks.workflow, tasks.lane, tasks.band, tasks.grade,
         task_ends.run,
         coalesce((SELECT max(earlier.run) FROM task_ends earlier
           WHERE earlier.task = task_ends.task AND earlier.seq < task_ends.seq), 0)
         FROM task_ends JOIN tasks ON tasks.id = task_ends.task
         WHERE task_ends.seq > ?1 AND task_ends.seq <= ?3 ORDER BY task_ends.seq LIMIT ?2",
    )?;
    let ends = ends.query_map(params![cursor.ended, BATCH, bound.ended], |row| {
        Ok(End {
            seq: row.get(0)?,
            task: row.get(1)?,
            generation: row.get(2)?,
            state: row.get(3)?,
            created: row.get(4)?,
            ended: row.get(5)?,
            key: row.get(6)?,
            workflow: row.get(7)?,
            lane: row.get(8)?,
            band: row.get(9)?,
            grade: row.get(10)?,
            last_run: row.get(11)?,
            first_run: row.get(12)?,
        })
    })?;
    for end in ends {
        let end = end?;
        pending = true;
        cursor.ended = end.seq;
        spans.extend(end_spans(db, &source, &end)?);
    }
    // A batch recorded by a release before the cursor passed it holds nothing: `sent` clears it.
    if !pending {
        return Ok(recorded.map(Pending::Empty));
    }
    let cursor = recorded.unwrap_or(cursor);
    if spans.is_empty() {
        return Ok(Some(Pending::Empty(cursor)));
    }
    let resource: Vec<Value> = [
        attribute("service.name", &json!("priory")),
        attribute("priory.factory", &json!(trace.factory.name)),
        attribute("host.name", &json!(trace.machine)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let request = json!({ "resourceSpans": [{
        "resource": { "attributes": resource },
        "scopeSpans": [{ "scope": { "name": "priory" }, "spans": spans }],
    }] });
    Ok(Some(Pending::Batch(cursor, request)))
}

/// Records, before its send starts, the batch up to `cursor` and one more send of it. The cursor
/// stays, so a daemon that stops before `curl` starts sends the batch at its next start.
pub(crate) fn sending(db: &Connection, endpoint: &str, cursor: Cursor) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO export_sends (endpoint, seq, ended, attempts) VALUES (?1, ?2, ?3, 1)
         ON CONFLICT (endpoint) DO UPDATE SET seq = excluded.seq, ended = excluded.ended,
           attempts = attempts + 1",
        params![endpoint, cursor.seq, cursor.ended],
    )?;
    Ok(())
}

/// Records that a send to `endpoint` failed and the daemon saw it, so it does not count towards
/// `UNSEEN`. The batch stays, to be sent again.
pub(crate) fn failed(db: &Connection, endpoint: &str) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE export_sends SET attempts = max(attempts - 1, 0) WHERE endpoint = ?1",
        [endpoint],
    )?;
    Ok(())
}

/// Records that `endpoint` accepted, or will never accept, every record up to `cursor`. The
/// endpoint's unread skip report leaves the desk.
pub(crate) fn sent(db: &Connection, endpoint: &str, cursor: Cursor) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    moved(&tx, endpoint, cursor)?;
    tx.execute(
        &format!(
            "UPDATE inbox SET read = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
             WHERE seq IN ({UNREAD_SKIP})"
        ),
        params![crate::post::REPORT, skip_prefix(endpoint)],
    )?;
    tx.commit()
}

/// Skips the batch up to `cursor` whose sends started `UNSEEN` times with no end seen. Unless the
/// endpoint's last skip report is still unread, it posts one on the desk, in the same transaction.
pub(crate) fn skipped(db: &Connection, endpoint: &str, cursor: Cursor) -> Result<(), String> {
    let tx = db.unchecked_transaction().map_err(|e| e.to_string())?;
    moved(&tx, endpoint, cursor).map_err(|e| e.to_string())?;
    let prefix = skip_prefix(endpoint);
    let unread = tx
        .query_row(
            &format!("SELECT seq FROM ({UNREAD_SKIP}) LIMIT 1"),
            params![crate::post::REPORT, prefix],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if unread.is_none() {
        let line = format!(
            "{prefix}{UNSEEN} sends with no end seen: trace records up to {} are missing there",
            cursor.seq
        );
        crate::post::report(&tx, "priory", &line)?;
    }
    tx.commit().map_err(|e| e.to_string())
}

/// The unread skip reports whose line starts with `?2`, of inbox type `?1`.
const UNREAD_SKIP: &str = "SELECT seq FROM inbox
    WHERE subject = 'priory' AND type = ?1 AND read IS NULL
      AND substr(json_extract(data, '$.line'), 1, length(?2)) = ?2";

fn skip_prefix(endpoint: &str) -> String {
    format!("skipped spans to {endpoint} after ")
}

fn moved(tx: &rusqlite::Transaction, endpoint: &str, cursor: Cursor) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO exports (endpoint, seq, ended) VALUES (?1, ?2, ?3)
         ON CONFLICT (endpoint) DO UPDATE SET seq = max(seq, excluded.seq),
           ended = max(ended, excluded.ended)",
        params![endpoint, cursor.seq, cursor.ended],
    )?;
    tx.execute("DELETE FROM export_sends WHERE endpoint = ?1", [endpoint])?;
    Ok(())
}

/// A task's end: when its generation began and ended, and what it was by then.
struct End {
    seq: i64,
    task: i64,
    generation: i64,
    state: String,
    created: Option<i64>,
    ended: Option<i64>,
    key: String,
    workflow: String,
    lane: Option<String>,
    band: Option<String>,
    grade: Option<String>,
    first_run: i64,
    last_run: i64,
}

/// The task's root span, and a span for each of its runs that ended with no step, under it.
fn end_spans(db: &Connection, source: &str, end: &End) -> rusqlite::Result<Vec<Value>> {
    let (Some(created), Some(ended)) = (end.created, end.ended) else {
        return Ok(Vec::new());
    };
    let task = json!(end.task.to_string());
    let trace = derive(source, "task", &task).simple().to_string();
    let root = root_id(source, &task, end.generation);
    let attributes = [
        ("priory.task.id", &task),
        ("priory.key", &json!(end.key)),
        ("priory.workflow", &json!(end.workflow)),
        ("priory.lane", &json!(end.lane)),
        ("priory.band", &json!(end.band)),
        ("priory.grade", &json!(end.grade)),
        ("priory.state", &json!(end.state)),
        ("priory.generation", &json!(end.generation)),
    ];
    let mut spans = vec![span(
        &trace,
        &root,
        &format!("task {}", end.key),
        created * 1_000_000,
        ended * 1_000_000,
        &attributes,
    )];
    let mut runs = db.prepare(
        "SELECT runs.id, runs.step, runs.agent, runs.ended_as,
         CAST(round(unixepoch(runs.started, 'subsec') * 1000) AS INTEGER),
         CAST(round(unixepoch(runs.ended, 'subsec') * 1000) AS INTEGER)
         FROM runs
         WHERE runs.task = ?1 AND runs.ended IS NOT NULL
           AND runs.id > ?2 AND runs.id <= ?3
           AND NOT EXISTS (SELECT 1 FROM trace WHERE trace.type = 'factory.step.ended'
             AND json_extract(trace.event, '$.data.run') = CAST(runs.id AS TEXT))
         ORDER BY runs.id",
    )?;
    let runs = runs.query_map(params![end.task, end.first_run, end.last_run], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<i64>>(4)?,
            row.get::<_, Option<i64>>(5)?,
        ))
    })?;
    for run in runs {
        let (id, step, agent, ended_as, started, run_ended) = run?;
        let (Some(started), Some(run_ended)) = (started, run_ended) else {
            continue;
        };
        let id = json!(id.to_string());
        let attributes = [
            ("priory.task.id", &task),
            ("priory.run.id", &id),
            ("priory.step", &json!(step)),
            ("priory.lane", &json!(end.lane)),
            ("priory.run.ended_as", &json!(ended_as)),
            ("gen_ai.operation.name", &json!("invoke_agent")),
            ("gen_ai.agent.name", &json!(agent)),
        ];
        let name = match &agent {
            Some(agent) => format!("invoke_agent {agent}"),
            None => "invoke_agent".to_owned(),
        };
        let mut run = span(
            &trace,
            &derive(source, "run", &id),
            &name,
            started * 1_000_000,
            run_ended * 1_000_000,
            &attributes,
        );
        run["parentSpanId"] = json!(span_id(&root));
        spans.push(run);
    }
    Ok(spans)
}

/// The id of the root span of `task`'s `generation`, which each run span of the generation names.
fn root_id(source: &str, task: &Value, generation: i64) -> Uuid {
    derive(
        source,
        "root",
        &json!(format!(
            "{}/{generation}",
            task.as_str().unwrap_or_default()
        )),
    )
}

/// A trace record with what the spans need from its run.
struct Row {
    seq: i64,
    event: Value,
    agent: Option<String>,
    run_started: Option<i64>,
    started: Option<i64>,
    time: Option<i64>,
}

/// A reload's span: an instant in a trace of its own, named after its record.
fn reload_span(row: &Row) -> Option<Value> {
    let data = &row.event["data"];
    let source = row.event["source"].as_str().unwrap_or_default();
    let time = row.time? * 1_000_000;
    let id = derive(source, "reload", &row.event["id"]);
    let lines = |key: &str| {
        data[key]
            .as_array()
            .filter(|lines| !lines.is_empty())
            .map(|lines| {
                let lines: Vec<_> = lines.iter().filter_map(Value::as_str).collect();
                json!(lines.join("\n"))
            })
            .unwrap_or(Value::Null)
    };
    let attributes = [
        ("priory.factory.revision", &data["factory_revision"]),
        ("priory.reload.restart_only", &lines("restart_only")),
        ("priory.reload.problems", &lines("problems")),
    ];
    let name = row.event["type"].as_str().unwrap_or_default();
    Some(span(
        &id.simple().to_string(),
        &id,
        name,
        time,
        time,
        &attributes,
    ))
}

/// The step's span and, for a model step, its run's span, which is the step span's parent.
fn step_spans(row: &Row) -> Vec<Value> {
    let data = &row.event["data"];
    let source = row.event["source"].as_str().unwrap_or_default();
    let trace = derive(source, "task", &data["task"]).simple().to_string();
    let (Some(started), Some(time)) = (row.started, row.time) else {
        return Vec::new();
    };
    let start = started * 1_000_000;
    let end = start + data["duration_ms"].as_i64().unwrap_or(0) * 1_000_000;
    let tokens = &data["tokens"];
    // GenAI conventions count cached input in input_tokens, and break it out separately.
    let input = tokens["input"].as_i64().map(|input| {
        json!(
            input
                + tokens["cache_read"].as_i64().unwrap_or(0)
                + tokens["cache_write"].as_i64().unwrap_or(0)
        )
    });
    let input = input.unwrap_or(Value::Null);
    let step_attributes = [
        ("priory.task.id", &data["task"]),
        ("priory.run.id", &data["run"]),
        ("priory.step", &data["step"]),
        ("priory.outcome", &data["outcome"]),
        ("priory.grade", &data["grade"]),
        ("priory.lane", &data["lane"]),
        ("priory.workflow", &data["workflow"]),
        ("priory.key", &data["key"]),
        ("priory.generation", &data["generation"]),
        ("priory.decider", &data["decider"]),
        ("priory.effect", &data["effect"]),
        ("priory.harness", &data["harness"]),
        ("gen_ai.request.model", &data["model"]),
        ("gen_ai.usage.input_tokens", &input),
        ("gen_ai.usage.output_tokens", &tokens["output"]),
        (
            "gen_ai.usage.cache_read.input_tokens",
            &tokens["cache_read"],
        ),
        (
            "gen_ai.usage.cache_creation.input_tokens",
            &tokens["cache_write"],
        ),
    ];
    let mut step = span(
        &trace,
        &derive(source, "step", &row.event["id"]),
        data["step"].as_str().unwrap_or_default(),
        start,
        end,
        &step_attributes,
    );
    let root = root_id(
        source,
        &data["task"],
        data["generation"].as_i64().unwrap_or(1),
    );
    if data["run"].is_null() {
        step["parentSpanId"] = json!(span_id(&root));
        return vec![step];
    }
    let run_id = derive(source, "run", &data["run"]);
    step["parentSpanId"] = json!(span_id(&run_id));
    let root = root_id(
        source,
        &data["task"],
        data["generation"].as_i64().unwrap_or(1),
    );
    let agent = json!(row.agent);
    let run_attributes = [
        ("priory.task.id", &data["task"]),
        ("priory.run.id", &data["run"]),
        ("priory.step", &data["step"]),
        ("priory.lane", &data["lane"]),
        ("gen_ai.operation.name", &json!("invoke_agent")),
        ("gen_ai.agent.name", &agent),
        ("gen_ai.request.model", &data["model"]),
    ];
    let name = match &row.agent {
        Some(agent) => format!("invoke_agent {agent}"),
        None => "invoke_agent".to_owned(),
    };
    let run_start = row.run_started.map_or(start, |started| started * 1_000_000);
    let mut run = span(
        &trace,
        &run_id,
        &name,
        run_start,
        time * 1_000_000,
        &run_attributes,
    );
    run["parentSpanId"] = json!(span_id(&root));
    vec![run, step]
}

/// A span under the step's span for each consult its step asked in this visit, from the question
/// to the report. The step's `result` waits for its consult, so each has ended by now. A task that
/// stays at its step after a record, as a blocked one does, keeps `entered`, so a second record
/// of the visit would cover the first one's consults too: each goes with the first record after
/// its question, so it is sent once.
fn consult_spans(db: &Connection, row: &Row, step: &Value) -> rusqlite::Result<Vec<Value>> {
    let data = &row.event["data"];
    let source = row.event["source"].as_str().unwrap_or_default();
    let (Some(started), Some(time)) = (row.started, row.time) else {
        return Ok(Vec::new());
    };
    // The `+` and `max` keep the lookup of the visit's earlier records on `trace_by_day`, from
    // the visit's start: on `trace_by_type` or the key, it would read every earlier record.
    let mut statement = db.prepare_cached(
        "SELECT id, investigator, outcome, investigation, cost,
         CAST(round(unixepoch(asked, 'subsec') * 1000) AS INTEGER),
         CAST(round(unixepoch(reported, 'subsec') * 1000) AS INTEGER),
         consult_reuses.source IS NOT NULL
         FROM consults LEFT JOIN consult_reuses ON consult_reuses.consult = consults.id
         WHERE task = ?1 AND generation = ?2 AND step = ?3 AND reported IS NOT NULL
           AND unixepoch(asked, 'subsec') * 1000 BETWEEN ?4 AND ?5
           AND unixepoch(asked, 'subsec') * 1000 > coalesce((
             SELECT round(max(unixepoch(trace.time, 'subsec')) * 1000) FROM trace
             WHERE julianday(trace.time) >= julianday(?6) AND +trace.seq < ?7
               AND +trace.type = 'factory.step.ended'
               AND json_extract(trace.event, '$.data.task') = CAST(?1 AS TEXT)
               AND json_extract(trace.event, '$.data.generation') = ?2
               AND json_extract(trace.event, '$.data.step') = ?3), -1)
         ORDER BY id",
    )?;
    let task = data["task"]
        .as_str()
        .and_then(|task| task.parse::<i64>().ok());
    let consults = statement.query_map(
        params![
            task,
            data["generation"].as_i64(),
            data["step"].as_str(),
            started,
            time,
            data["started"].as_str(),
            row.seq
        ],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, Option<f64>>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, bool>(7)?,
            ))
        },
    )?;
    let mut spans = Vec::new();
    for consult in consults {
        let (id, investigator, outcome, investigation, cost, asked, reported, reused) = consult?;
        let id = json!(id.to_string());
        let attributes = [
            ("priory.task.id", &data["task"]),
            ("priory.run.id", &data["run"]),
            ("priory.step", &data["step"]),
            ("priory.consult.id", &id),
            ("priory.consult.investigator", &json!(investigator)),
            ("priory.consult.outcome", &json!(outcome)),
            (
                "priory.consult.investigation",
                &json!(investigation.map(|task| task.to_string())),
            ),
            // A reuse has no investigation of its own, so it carries none.
            ("priory.consult.reused", &json!(reused)),
            ("priory.cost_usd", &json!(cost)),
        ];
        let mut span = span(
            step["traceId"].as_str().unwrap_or_default(),
            &derive(source, "consult", &id),
            &format!("consult {investigator}"),
            asked * 1_000_000,
            reported * 1_000_000,
            &attributes,
        );
        span["parentSpanId"] = step["spanId"].clone();
        spans.push(span);
    }
    Ok(spans)
}

fn span(
    trace: &str,
    id: &Uuid,
    name: &str,
    start: i64,
    end: i64,
    attributes: &[(&str, &Value)],
) -> Value {
    let attributes: Vec<Value> = attributes
        .iter()
        .filter_map(|(key, value)| attribute(key, value))
        .collect();
    json!({
        "traceId": trace,
        "spanId": span_id(id),
        "name": name,
        "kind": 1,
        "startTimeUnixNano": start.to_string(),
        "endTimeUnixNano": end.max(start).to_string(),
        "attributes": attributes,
    })
}

/// A stable id for `kind` `id` of the factory and machine `source`, so a resend repeats it.
fn derive(source: &str, kind: &str, id: &Value) -> Uuid {
    let id = id.as_str().map_or_else(|| id.to_string(), str::to_owned);
    Uuid::new_v5(&IDS, format!("{source}/{kind}/{id}").as_bytes())
}

fn span_id(id: &Uuid) -> String {
    id.simple().to_string()[..16].to_owned()
}

/// An OTLP attribute, or none for a missing value.
pub(crate) fn attribute(key: &str, value: &Value) -> Option<Value> {
    let value = match value {
        Value::String(text) => json!({ "stringValue": text }),
        Value::Number(number) if number.is_i64() => json!({ "intValue": number.to_string() }),
        Value::Number(number) => json!({ "doubleValue": number }),
        Value::Bool(flag) => json!({ "boolValue": flag }),
        _ => return None,
    };
    Some(json!({ "key": key, "value": value }))
}

/// Writes the OTLP headers from `[telemetry] headers_env` to the file `name` in `home`, readable by
/// this user only, and returns its path. Refuses an unset, empty or malformed variable.
pub(crate) fn header_file(
    factory: &priory_factory::factory::Factory,
    home: &std::path::Path,
    name: &str,
) -> Result<Option<std::path::PathBuf>, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let Some(lines) = headers(factory)? else {
        return Ok(None);
    };
    let file = home.join(name);
    // A file left by an older process keeps its mode, so it is replaced rather than truncated.
    let _ = std::fs::remove_file(&file);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .and_then(|mut out| out.write_all(lines.as_bytes()))
        .map_err(|error| format!("{}: {error}", file.display()))?;
    Ok(Some(file))
}

/// The header lines of the variable the factory names, where it names one.
pub(crate) fn headers(
    factory: &priory_factory::factory::Factory,
) -> Result<Option<String>, String> {
    let Some(variable) = factory.otlp_headers_env() else {
        return Ok(None);
    };
    let text = crate::serve::env(variable, "the OTLP headers, as key1=value1,key2=value2")?;
    header_lines(&text)
        .map(Some)
        .map_err(|error| format!("{variable}: {error}"))
}

/// The header lines `curl --header @file` reads, from OTLP's `key1=value1,key2=value2` with
/// URL-encoded values. Its errors never quote the text, which holds credentials.
pub(crate) fn header_lines(text: &str) -> Result<String, String> {
    let refused = "OTLP headers need the form key1=value1,key2=value2 with URL-encoded values";
    let mut lines = String::new();
    for pair in text.split(',').filter(|pair| !pair.trim().is_empty()) {
        let (key, value) = pair.split_once('=').ok_or(refused)?;
        let key = key.trim();
        let value = decode(value.trim()).ok_or(refused)?;
        let token = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
        let control = |c: char| c.is_ascii_control() && c != '\t';
        if key.is_empty() || !key.bytes().all(token) || value.contains(control) {
            return Err(refused.to_owned());
        }
        lines.push_str(&format!("{key}: {value}\n"));
    }
    if lines.is_empty() {
        return Err(refused.to_owned());
    }
    Ok(lines)
}

/// `text` with each `%XX` replaced by its byte, or none for a broken escape or invalid UTF-8.
fn decode(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let hex = rest
            .get(..2)
            .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))?;
        bytes.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
        rest = &rest[2..];
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn reloaded(db: &Connection, id: &str) {
        let event = json!({"type": crate::reload::RELOADED, "id": id, "source": "factory://demo", "data": {}});
        db.execute(
            "INSERT INTO trace (id, type, time, event) VALUES (?1, ?2, '2026-12-01T00:00:00Z', ?3)",
            params![id, crate::reload::RELOADED, event.to_string()],
        )
        .unwrap();
    }

    fn span_ids(request: &Value) -> Vec<String> {
        request["resourceSpans"][0]["scopeSpans"][0]["spans"]
            .as_array()
            .unwrap()
            .iter()
            .map(|span| span["spanId"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn a_batch_recorded_but_never_spawned_is_sent_by_the_next_start_without_newer_records() {
        let db = crate::state::memory();
        let factory = priory_factory::factory::Factory::default();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        reloaded(&db, "a");
        reloaded(&db, "b");
        let Some(Pending::Batch(cursor, first)) = pending(&db, "e", &trace).unwrap() else {
            panic!("a batch is pending");
        };
        sending(&db, "e", cursor).unwrap();
        // The daemon stops here, before `curl` starts, and a record lands before it starts again.
        reloaded(&db, "c");

        let again = pending(&db, "e", &trace).unwrap();

        assert_eq!(again, Some(Pending::Batch(cursor, first.clone())));
        assert_eq!(span_ids(&first).len(), 2);
        sent(&db, "e", cursor).unwrap();
        let Some(Pending::Batch(_, next)) = pending(&db, "e", &trace).unwrap() else {
            panic!("the newer record is pending");
        };
        assert_eq!(span_ids(&next).len(), 1);
    }

    #[test]
    fn a_batch_sent_unseen_up_to_the_limit_is_skipped_and_a_seen_failure_does_not_count() {
        let db = crate::state::memory();
        let factory = priory_factory::factory::Factory::default();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        reloaded(&db, "a");
        let mut sends = 0;
        loop {
            match pending(&db, "e", &trace).unwrap() {
                Some(Pending::Batch(cursor, _)) => {
                    sending(&db, "e", cursor).unwrap();
                    sends += 1;
                    if sends == 1 {
                        failed(&db, "e").unwrap();
                    }
                }
                Some(Pending::Unseen(cursor)) => {
                    sent(&db, "e", cursor).unwrap();
                    break;
                }
                other => panic!("{other:?}"),
            }
        }

        assert_eq!(sends, UNSEEN + 1);
        assert_eq!(pending(&db, "e", &trace).unwrap(), None);
    }

    /// Sends the pending batch unseen until it is skipped, as a daemon that crashes mid-send does.
    fn skip(db: &Connection, endpoint: &str, trace: &Trace) {
        loop {
            match pending(db, endpoint, trace).unwrap() {
                Some(Pending::Batch(cursor, _)) => sending(db, endpoint, cursor).unwrap(),
                Some(Pending::Unseen(cursor)) => return skipped(db, endpoint, cursor).unwrap(),
                other => panic!("{other:?}"),
            }
        }
    }

    fn unread_reports(db: &Connection) -> Vec<(String, String)> {
        db.prepare(
            "SELECT subject, json_extract(data, '$.line') FROM inbox
             WHERE type = ?1 AND read IS NULL ORDER BY seq",
        )
        .unwrap()
        .query_map([crate::post::REPORT], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    #[test]
    fn a_skipped_batch_posts_one_desk_report_naming_the_endpoint() {
        let db = crate::state::memory();
        let factory = priory_factory::factory::Factory::default();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let endpoint = "http://collector:4318";
        reloaded(&db, "a");
        skip(&db, endpoint, &trace);
        assert_eq!(pending(&db, endpoint, &trace).unwrap(), None);
        let reports = unread_reports(&db);
        assert_eq!(reports.len(), 1, "{reports:?}");
        assert_eq!(reports[0].0, "priory");
        assert!(reports[0].1.contains(endpoint), "{}", reports[0].1);

        reloaded(&db, "b");
        skip(&db, endpoint, &trace);
        assert_eq!(unread_reports(&db), reports);

        reloaded(&db, "c");
        skip(&db, "http://other:4318", &trace);
        assert_eq!(unread_reports(&db).len(), 2);
    }

    #[test]
    fn an_accepted_batch_clears_the_skip_report_and_a_later_skip_posts_again() {
        let db = crate::state::memory();
        let factory = priory_factory::factory::Factory::default();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        let endpoint = "http://collector:4318";
        reloaded(&db, "a");
        skip(&db, endpoint, &trace);
        assert_eq!(unread_reports(&db).len(), 1);

        reloaded(&db, "b");
        let Some(Pending::Batch(cursor, _)) = pending(&db, endpoint, &trace).unwrap() else {
            panic!("no batch");
        };
        sending(&db, endpoint, cursor).unwrap();
        sent(&db, endpoint, cursor).unwrap();
        assert_eq!(unread_reports(&db), vec![]);

        reloaded(&db, "c");
        skip(&db, endpoint, &trace);
        assert_eq!(unread_reports(&db).len(), 1);
    }

    #[test]
    fn a_consult_of_this_visit_of_the_step_is_a_span_under_the_step_span() {
        let (step, consult) = exported_consult(false);

        assert_eq!(consult["parentSpanId"], step["spanId"]);
        assert_eq!(consult["traceId"], step["traceId"]);
        assert_eq!(consult["startTimeUnixNano"], "1796119260000000000");
        assert_eq!(consult["endTimeUnixNano"], "1796119410250000000");
        let attribute = |key: &str| span_attribute(&consult, key);
        assert_eq!(
            attribute("priory.consult.id"),
            Some(json!({"stringValue": "2"}))
        );
        assert_eq!(
            attribute("priory.consult.investigator"),
            Some(json!({"stringValue": "sentry"}))
        );
        assert_eq!(
            attribute("priory.consult.outcome"),
            Some(json!({"stringValue": "reported"}))
        );
        assert_eq!(
            attribute("priory.consult.investigation"),
            Some(json!({"stringValue": "9"}))
        );
        assert_eq!(
            attribute("priory.consult.reused"),
            Some(json!({"boolValue": false}))
        );
        assert_eq!(
            attribute("priory.cost_usd"),
            Some(json!({"doubleValue": 0.04}))
        );
    }

    #[test]
    fn a_consult_that_reused_a_report_is_a_reused_span_with_no_investigation() {
        let (_, consult) = exported_consult(true);

        assert_eq!(
            span_attribute(&consult, "priory.consult.reused"),
            Some(json!({"boolValue": true}))
        );
        assert_eq!(
            span_attribute(&consult, "priory.consult.investigation"),
            None
        );
    }

    /// The value of `span`'s attribute `key`, if it has one.
    fn span_attribute(span: &Value, key: &str) -> Option<Value> {
        span["attributes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|attribute| attribute["key"] == key)
            .map(|attribute| attribute["value"].clone())
    }

    /// Exports the end of task 7's step `build`, asked consult 2 of it after an earlier visit's
    /// consult 1, and returns the step's span and consult 2's span. With `reuse`, consult 2
    /// reused consult 1's report, so no investigator ran for it.
    fn exported_consult(reuse: bool) -> (Value, Value) {
        let db = crate::state::memory();
        let factory = priory_factory::factory::Factory::default();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
             VALUES (7, 'k', 'w', 'build', 'done', 't', 's'),
               (9, 'priory:consult:2', 'priory/consult/sentry', 'investigate', 'done', 't', 'c')",
            [],
        )
        .unwrap();
        for (asked, reported) in [
            ("2026-12-01T09:00:00.000Z", "2026-12-01T09:05:00.000Z"),
            ("2026-12-01T10:01:00.000Z", "2026-12-01T10:03:30.250Z"),
        ] {
            db.execute(
                "INSERT INTO consults (task, generation, step, agent, investigator, question,
                   asked, deadline, cap, investigation, outcome, reported, cost)
                 VALUES (7, 1, 'build', 'coder', 'sentry', 'q', ?1, ?1, 0.5, 9, 'reported',
                   ?2, 0.04)",
                [asked, reported],
            )
            .unwrap();
        }
        if reuse {
            db.execute_batch(
                "UPDATE consults SET investigation = NULL, cost = NULL WHERE id = 2;
                 INSERT INTO consult_reuses (consult, source) VALUES (2, 1);",
            )
            .unwrap();
        }
        let event = json!({"type": "factory.step.ended", "id": "e", "source": "factory://demo",
            "data": {"task": "7", "run": null, "step": "build", "generation": 1,
              "started": "2026-12-01T10:00:00.000Z", "duration_ms": 600000}});
        db.execute(
            "INSERT INTO trace (id, type, time, event)
             VALUES ('e', 'factory.step.ended', '2026-12-01T10:10:00.000Z', ?1)",
            [event.to_string()],
        )
        .unwrap();

        let Some(Pending::Batch(_, request)) = pending(&db, "e", &trace).unwrap() else {
            panic!("a batch is pending");
        };

        let spans = request["resourceSpans"][0]["scopeSpans"][0]["spans"]
            .as_array()
            .unwrap();
        let step = spans.iter().find(|span| span["name"] == "build").unwrap();
        let consults: Vec<_> = spans
            .iter()
            .filter(|span| span["name"] == "consult sentry")
            .collect();
        assert_eq!(consults.len(), 1, "{spans:?}");
        (step.clone(), consults[0].clone())
    }

    /// Two records of one visit share `started`, as when a task stays at its step after the
    /// first, such as a graded plan waiting for its approval or a blocked step.
    #[test]
    fn a_consult_of_a_step_ended_twice_in_one_visit_is_one_span_under_the_first_record() {
        let db = crate::state::memory();
        let factory = priory_factory::factory::Factory::default();
        let trace = Trace {
            factory: &factory,
            revision: None,
            machine: None,
            runner: None,
            usage: |_, _| None,
        };
        db.execute(
            "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
             VALUES (7, 'k', 'w', 'plan', 'done', 't', 's')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO consults (task, generation, step, agent, investigator, question,
               asked, deadline, cap, outcome, reported)
             VALUES (7, 1, 'plan', 'planner', 'sentry', 'q', '2026-12-01T10:01:00.000Z',
               '2026-12-01T10:01:00.000Z', 0.5, 'reported', '2026-12-01T10:02:00.000Z')",
            [],
        )
        .unwrap();
        for (id, time, duration) in [
            ("e1", "2026-12-01T10:05:00.000Z", 300_000),
            ("e2", "2026-12-01T10:20:00.000Z", 1_200_000),
        ] {
            let event = json!({"type": "factory.step.ended", "id": id, "source": "factory://demo",
                "data": {"task": "7", "step": "plan", "generation": 1,
                  "started": "2026-12-01T10:00:00.000Z", "duration_ms": duration}});
            db.execute(
                "INSERT INTO trace (id, type, time, event) VALUES (?1, 'factory.step.ended', ?2, ?3)",
                params![id, time, event.to_string()],
            )
            .unwrap();
        }

        let Some(Pending::Batch(_, request)) = pending(&db, "e", &trace).unwrap() else {
            panic!("a batch is pending");
        };

        let spans = request["resourceSpans"][0]["scopeSpans"][0]["spans"]
            .as_array()
            .unwrap();
        let first = spans
            .iter()
            .find(|span| span["name"] == "plan" && span["endTimeUnixNano"] == "1796119500000000000")
            .unwrap();
        let consults: Vec<_> = spans
            .iter()
            .filter(|span| span["name"] == "consult sentry")
            .map(|span| &span["parentSpanId"])
            .collect();
        assert_eq!(consults, [&first["spanId"]], "{spans:?}");
    }

    #[test]
    fn pairs_become_header_lines_with_their_values_decoded() {
        assert_eq!(
            header_lines(" x-honeycomb-team = a%2Cb ,authorization=Basic%20dTpw,").unwrap(),
            "x-honeycomb-team: a,b\nauthorization: Basic dTpw\n"
        );
    }

    #[test]
    fn a_pair_that_would_break_the_header_file_is_refused_without_quoting_it() {
        for text in [
            "secret",
            "=secret",
            "a b=secret",
            "x/secret=1",
            "k=secret%0Ax-evil: 1",
            "k=secret%01",
            "k=secret%2",
            " , ",
        ] {
            let error = header_lines(text).unwrap_err();
            assert!(!error.contains("secret"), "{text}: {error}");
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn text_of_any_shape_gives_one_line_per_header_or_is_refused(text in "\\PC{0,200}") {
            if let Ok(lines) = header_lines(&text) {
                prop_assert!(lines.lines().all(|line| line.contains(": ")));
                prop_assert!(!lines.contains('\r'));
            }
        }
    }
}
