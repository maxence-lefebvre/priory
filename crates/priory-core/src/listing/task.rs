//! One task's page: its inbox, posts, debates, plan and pull request.

use super::{CONDITIONS, STAGE, asks_of, parse_json, parse_run, places, rows, usage_total};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// The events of task `?1`, newest first: its own, those its subscriptions delivered, and those
/// that fired its waits. Each source is an index lookup, so a task does not read the whole inbox.
pub(crate) const TASK_INBOX: &str = "WITH own AS (SELECT seq FROM inbox WHERE task = ?1
     UNION SELECT seq FROM inbox WHERE id = (SELECT source FROM tasks WHERE id = ?1)),
   listed AS (SELECT seq FROM own
     UNION SELECT seq FROM subscription_deliveries WHERE task = ?1
     UNION SELECT inbox FROM waits WHERE task = ?1 AND inbox IS NOT NULL)
   SELECT inbox.seq, inbox.type, inbox.subject, inbox.time, inbox.task,
     CASE WHEN inbox.seq IN own THEN inbox.outcome
       ELSE coalesce(heard.outcome, inbox.outcome) END AS outcome,
     CASE WHEN inbox.seq IN own THEN outbox.state ELSE prompt.state END AS prompt,
     (SELECT min(id) FROM waits WHERE task = ?1 AND waits.inbox = inbox.seq) AS wait
   FROM listed JOIN inbox ON inbox.seq = listed.seq
   LEFT JOIN outbox ON outbox.id = inbox.outbox
   LEFT JOIN subscription_deliveries AS heard ON heard.seq = inbox.seq AND heard.task = ?1
   LEFT JOIN outbox AS prompt ON prompt.id = heard.outbox
   ORDER BY inbox.seq DESC";

/// One task with its runs, code steps, asks, waits and results; none when it does not exist.
/// `plan_file` is the plan its latest approval ask shows.
pub fn task(db: &Connection, id: i64) -> rusqlite::Result<Option<Value>> {
    let Some(mut task) = posted(db, id)? else {
        return Ok(None);
    };
    let lists = [
        (
            "runs",
            "SELECT id, step, agent, tmux, coalesce(thread, session) AS session, thread,
               (SELECT head FROM cloud_heads WHERE run = runs.id) AS cloud_head,
               (SELECT branch FROM cloud_pushed_branches WHERE run = runs.id) AS cloud_branch,
               started, ended,
               ended_as AS end, (SELECT outcome FROM results WHERE results.run = runs.id) AS outcome,
               (SELECT json_extract(event, '$.data.model') FROM trace
                WHERE type = 'factory.step.ended'
                  AND json_extract(event, '$.data.run') = CAST(runs.id AS TEXT)
                ORDER BY seq DESC LIMIT 1) AS model,
               (SELECT json_extract(event, '$.data.tokens') FROM trace
                WHERE type = 'factory.step.ended'
                  AND json_extract(event, '$.data.run') = CAST(runs.id AS TEXT)
                ORDER BY seq DESC LIMIT 1) AS tokens,
               json_object('cpu_usec', usage.cpu_usec, 'user_usec', usage.user_usec,
               'system_usec', usage.system_usec, 'memory_peak', usage.memory_peak,
               'io_read', usage.io_read, 'io_write', usage.io_write, 'disk', usage.disk) AS usage
             FROM runs LEFT JOIN run_usage AS usage ON usage.run = runs.id
             WHERE task = ?1 ORDER BY id",
        ),
        (
            "waits",
            "SELECT id, run, kind, resource, until, target, created, fired, withdrawn,
               withdrawn_reason, withdrawn_at
             FROM waits WHERE task = ?1 ORDER BY id",
        ),
        (
            "cloud_branches",
            "SELECT branch, why FROM cloud_branches WHERE task = ?1 ORDER BY branch",
        ),
        (
            "subscriptions",
            "SELECT resource, created FROM subscriptions
             WHERE task = ?1 AND (SELECT state FROM tasks WHERE id = ?1) NOT IN ('failed', 'dropped')
             ORDER BY created, resource",
        ),
        ("inbox", TASK_INBOX),
        (
            "prompts",
            "SELECT outbox.id, outbox.state, outbox.created, says.said, outbox.text
             FROM outbox LEFT JOIN says ON says.outbox = outbox.id
             WHERE outbox.task = ?1 AND outbox.state IN ('queued', 'held')
             ORDER BY outbox.id",
        ),
        (
            "heard",
            "SELECT prompt, said, created, offered AS shown, read,
               CASE WHEN read IS NOT NULL THEN 'read' WHEN ended IS NOT NULL THEN 'typed'
                 WHEN later THEN 'later' ELSE 'waiting' END AS state
             FROM say_news WHERE task = ?1 ORDER BY id",
        ),
        (
            "scores",
            "SELECT run, step, scorer, kind, verdict, reason, time FROM (
               SELECT json_extract(event, '$.data.run') AS run,
                 json_extract(event, '$.data.step') AS step,
                 json_extract(event, '$.data.scorer') AS scorer,
                 json_extract(event, '$.data.kind') AS kind,
                 json_extract(event, '$.data.verdict') AS verdict,
                 json_extract(event, '$.data.reason') AS reason, time,
                 row_number() OVER (PARTITION BY json_extract(event, '$.data.run'),
                   json_extract(event, '$.data.scorer') ORDER BY seq DESC) AS latest
               FROM trace WHERE type = 'factory.run.scored'
                 AND json_extract(event, '$.data.task') = CAST(?1 AS TEXT))
             WHERE latest = 1 ORDER BY CAST(run AS INTEGER), scorer",
        ),
        (
            "context",
            "SELECT json_extract(event, '$.data.run') AS run,
               substr(type, length('factory.context.') + 1) AS kind,
               json_extract(event, '$.data.percent') AS percent,
               json_extract(event, '$.data.before') AS before,
               json_extract(event, '$.data.after') AS after,
               json_extract(event, '$.data.timed_out') AS timed_out,
               CASE json_extract(event, '$.data.choice')
                 WHEN 'summary' THEN 'Resumed from a summary of the session'
                 WHEN 'full' THEN 'Resumed the full session' END AS line, time
             FROM trace WHERE type IN ('factory.context.warned', 'factory.context.compacted',
               'factory.context.resumed')
               AND json_extract(event, '$.data.task') = CAST(?1 AS TEXT)
             ORDER BY seq",
        ),
        (
            "kept_stops",
            "SELECT json_extract(event, '$.data.run') AS run,
               json_extract(event, '$.data.reason') AS reason,
               json_extract(event, '$.data.why') AS why, time
             FROM trace WHERE type = 'factory.kept.stopped'
               AND json_extract(event, '$.data.task') = CAST(?1 AS TEXT)
             ORDER BY seq",
        ),
        (
            "sandbox_refused",
            "SELECT json_extract(event, '$.data.run') AS run,
               json_extract(event, '$.data.host') AS host,
               json_extract(event, '$.data.port') AS port,
               json_extract(event, '$.data.reason') AS reason,
               json_extract(event, '$.data.asker') AS asker, time
             FROM trace WHERE type = 'factory.sandbox.refused'
               AND json_extract(event, '$.data.task') = CAST(?1 AS TEXT)
             ORDER BY seq",
        ),
        (
            "held_scores",
            "SELECT json_extract(event, '$.data.scorer') AS scorer,
               json_extract(event, '$.data.verdict') AS verdict,
               json_extract(event, '$.data.evidence') AS reason,
               json_extract(event, '$.data.happened') AS happened, time
             FROM trace WHERE type = 'factory.step.labeled'
               AND json_extract(event, '$.data.task') = CAST(?1 AS TEXT)
               AND json_extract(event, '$.data.label') = 'scored'
             ORDER BY seq",
        ),
    ];
    for (name, query) in lists {
        task[name] = rows(db, query, [id])?;
    }
    task["triage"] = rows(
        db,
        "SELECT item, class, run, created FROM feedback_triage WHERE task = ?1 ORDER BY rowid",
        [id],
    )?;
    task["consults"] = Value::from(crate::consult::of_task(db, id)?);
    task["debates"] = debates(db, id)?;
    task["stack"] = crate::stack::json(db, id)?;
    task["relations"] = crate::relate::json(db, id)?;
    task["checks"] = crate::later::json(db, id)?;
    task["check_of"] = json!(task["key"].as_str().and_then(crate::later::parent_of));
    task["moved"] = json!(crate::runners::moves::of_task(db, id)?);
    if let Some(line) = crate::later::line(db, id)? {
        task["reason"] = json!(match task["reason"].as_str() {
            Some(reason) if !reason.is_empty() => format!("{reason} {line}"),
            _ => line,
        });
    }
    for run in task["runs"].as_array_mut().expect("rows are an array") {
        parse_run(run);
    }
    task["usage"] = usage_total(&task["runs"]);
    task["plan_file"] = plan_file(db, id)?;
    task["plan_carried"] = Value::from(crate::plan::carried::carried(db, id)?);
    crate::turn::attach(db, std::slice::from_mut(&mut task), "id", None)?;
    Ok(Some(task))
}

/// Task `id` with only the parts its runner posts on the log, as `task` builds them: its brief,
/// plan, code steps, results, asks and pull request. None when it does not exist.
pub(crate) fn posted(db: &Connection, id: i64) -> rusqlite::Result<Option<Value>> {
    let found = rows(
        db,
        &format!(
            "{} SELECT id, key, workflow, step, state, band, lane, reason, queue.place AS position,
               generation, retired, tldr, changed AS since, repo, branch, base_sha, grade, grade_reason,
               merge_risk, progress, plan_goal, plan_testing, plan_brief, verification, intervention, lead, auto_answer, batch, added_by,
               intent, noop, coalesce(labels, '{{}}') AS labels, {CONDITIONS}, {STAGE}
             FROM tasks LEFT JOIN queue USING (id) WHERE id = ?1",
            places()
        ),
        [id],
    )?;
    let Some(mut task) = found.as_array().and_then(|rows| rows.first()).cloned() else {
        return Ok(None);
    };
    for (name, query) in [
        (
            "steps",
            "SELECT id, step, action, status, pull_request, commit_sha, error, stdout, stderr,
               created, (SELECT object FROM action_results WHERE action = actions.id) AS result
             FROM actions WHERE task = ?1 ORDER BY id",
        ),
        (
            "results",
            "SELECT run, step, outcome, summary, evidence, commit_sha, reason, merge_risk, created,
               (SELECT links FROM result_links WHERE result_links.run = results.run) AS links
             FROM results WHERE task = ?1 ORDER BY run",
        ),
    ] {
        task[name] = rows(db, query, [id])?;
    }
    task["asks"] = asks_of(db, Some(id), None, None)?;
    let parse = |merge_risk: &mut Value| {
        if let Some(text) = merge_risk.as_str() {
            *merge_risk = serde_json::from_str(text).unwrap_or(Value::Null);
        }
    };
    parse(&mut task["merge_risk"]);
    for action in task["steps"].as_array_mut().expect("rows are an array") {
        parse(&mut action["result"]);
    }
    for result in task["results"].as_array_mut().expect("rows are an array") {
        parse(&mut result["merge_risk"]);
        result["links"] = crate::links::listed(result["links"].as_str().map(str::to_owned));
    }
    crate::evidence::attach(db, id, &mut task["results"])?;
    let first = |rows: Value| rows.as_array().and_then(|rows| rows.first()).cloned();
    let request = first(rows(
        db,
        "SELECT nullif(task_text.title, '') AS title, nullif(request, '') AS request,
           json_extract(inbox.data, '$.issue_description') AS description,
           CASE WHEN json_extract(inbox.data, '$.issue_description') IS NOT NULL
             THEN json_extract(inbox.data, '$.url') END AS url
         FROM task_text JOIN tasks ON tasks.id = task_text.task
         LEFT JOIN inbox ON inbox.id = tasks.source WHERE task_text.task = ?1",
        [id],
    )?)
    .unwrap_or_else(|| json!({ "title": null, "request": null, "description": null, "url": null }));
    let latest = |step: &str| {
        task["results"]
            .as_array()
            .and_then(|results| results.iter().rev().find(|result| result["step"] == step))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let brief = latest(crate::plan::BRIEF_STEP);
    let plan = match latest(crate::plan::PLAN_STEP) {
        Value::Null => task["results"]
            .as_array()
            .and_then(|results| {
                results.iter().rev().find(|result| {
                    result["step"]
                        .as_str()
                        .is_some_and(|step| step.starts_with(crate::plan::PLAN_PREFIX))
                })
            })
            .cloned()
            .unwrap_or(Value::Null),
        plan => plan,
    };
    let noop = task
        .as_object_mut()
        .and_then(|fields| fields.remove("noop"))
        .and_then(|noop| serde_json::from_str::<Value>(noop.as_str()?).ok())
        .unwrap_or_else(|| json!([]));
    let intent = task
        .as_object_mut()
        .and_then(|fields| fields.remove("intent"))
        .unwrap_or(Value::Null);
    task["brief"] = json!({
        "title": request["title"],
        "request": request["request"],
        "description": request["description"],
        "url": request["url"],
        "result": brief,
        "intent": intent,
        "noop": noop,
        "issue_state": issue_state(db, task["key"].as_str().unwrap_or_default())?,
    });
    task["plan"] = plan;
    if let Some(doing) = crate::doing::json(db, id)? {
        task["doing"] = doing;
    }
    let pulls = pull_requests(db, id)?;
    task["pull_request"] = pulls.first().cloned().unwrap_or(Value::Null);
    // The one of the task's own branch, which the diff, the description and the review page read.
    let own = own_pull_request(db, id)?;
    task["own_pull_request"] = pulls
        .iter()
        .find(|pull| {
            own.as_deref()
                == Some(
                    format!(
                        "{}#{}",
                        pull["repo"].as_str().unwrap_or_default(),
                        pull["number"]
                    )
                    .as_str(),
                )
        })
        .cloned()
        .unwrap_or(Value::Null);
    task["pull_requests"] = json!(pulls);
    parse_json(&mut task);
    Ok(Some(task))
}

/// The state the newest event of a Linear task's issue names, as `name` and `at`, or null.
fn issue_state(db: &Connection, key: &str) -> rusqlite::Result<Value> {
    if !key.starts_with("linear:") {
        return Ok(Value::Null);
    }
    db.query_row(
        "SELECT coalesce(json_extract(data, '$.to'), json_extract(data, '$.state')) AS name, time
         FROM inbox WHERE 'linear:' || json_extract(data, '$.issue') = ?1
           AND type LIKE 'linear.issue.%' AND name IS NOT NULL
         ORDER BY seq DESC LIMIT 1",
        [key],
        |row| Ok(json!({ "name": row.get::<_, String>(0)?, "at": row.get::<_, String>(1)? })),
    )
    .optional()
    .map(|state| state.unwrap_or(Value::Null))
}

/// The task's debates, oldest first, each with the positions stored so far, so a debate still
/// running lists the positions its agents took before its result exists. An open debate's
/// openings stay withheld until both are stored: a debater's shell can read this JSON, and the
/// second opener must not see the first. A withheld opening keeps its run, round and time only.
fn debates(db: &Connection, task: i64) -> rusqlite::Result<Value> {
    const OPENINGS: usize = 2;
    let mut debates = rows(
        db,
        "SELECT id, step, commit_sha, started, ended, ended_as, reason
         FROM debates WHERE task = ?1 ORDER BY id",
        [task],
    )?;
    for debate in debates.as_array_mut().expect("rows are an array") {
        let mut positions = rows(
            db,
            "SELECT run, round, agent, harness, model, verdict, argument, concedes, created
             FROM positions WHERE debate = ?1 ORDER BY id",
            [debate["id"].as_i64().expect("a debate has an id")],
        )?;
        let list = positions.as_array_mut().expect("rows are an array");
        let opening = |position: &Value| position["round"] == 0;
        let blind = debate["ended"].is_null()
            && list.iter().filter(|position| opening(position)).count() < OPENINGS;
        for position in list.iter_mut() {
            let withheld = blind && opening(position);
            if withheld {
                for field in [
                    "agent", "harness", "model", "verdict", "argument", "concedes",
                ] {
                    position[field] = Value::Null;
                }
            }
            position["withheld"] = Value::Bool(withheld);
        }
        debate["positions"] = positions;
    }
    Ok(debates)
}

/// The plan the task's latest approval ask shows, as that ask's revision snapshotted it. An
/// answered ask's plan gives way to a later plan result, and a task another runner holds has none
/// here.
fn plan_file(db: &Connection, task: i64) -> rusqlite::Result<Value> {
    let found = rows(
        db,
        "SELECT asks.id AS ask, asks.revision, ask_plans.step, ask_plans.run, ask_plans.files
         FROM ask_plans JOIN asks ON asks.id = ask_plans.ask JOIN tasks ON tasks.id = asks.task
         WHERE asks.task = ?1
           AND ((asks.answer IS NULL AND asks.withdrawn IS NULL) OR NOT EXISTS (
             SELECT 1 FROM results WHERE results.task = ?1 AND results.run > ask_plans.run
             AND (results.step = 'plan' OR results.step LIKE 'plan-%')))
           AND ((asks.answer IS NULL AND asks.withdrawn IS NULL) OR NOT EXISTS (
             SELECT 1 FROM asks AS open WHERE open.task = ?1 AND open.answer IS NULL
             AND open.withdrawn IS NULL AND instr(open.text, ?2)))
           AND NOT EXISTS (SELECT 1 FROM claims WHERE claims.key = tasks.key
             AND claims.hold != 'ended' AND claims.runner != (SELECT name FROM runner))
         ORDER BY asks.answer IS NULL AND asks.withdrawn IS NULL DESC, asks.id DESC LIMIT 1",
        params![task, crate::plan::NO_PLAN],
    )?;
    let mut plan = parsed_plan(found);
    if let Some(ask) = plan["ask"].as_i64() {
        plan["comments"] = crate::plan::listed(db, ask)?;
        plan["earlier_comments"] = crate::plan::earlier(db, task, ask)?;
        plan["pictures"] = crate::pictures::listed(db, ask)?;
    }
    Ok(plan)
}

/// The plan ask `ask`'s current revision shows, its step's or the one its asker attached, shaped
/// as a task's `plan_file`, or null.
pub(crate) fn ask_plan(db: &Connection, ask: i64) -> rusqlite::Result<Value> {
    let found = rows(
        db,
        "SELECT asks.id AS ask, asks.revision, ask_plans.step, ask_plans.run, ask_plans.files
         FROM ask_plans JOIN asks ON asks.id = ask_plans.ask WHERE asks.id = ?1
         UNION ALL
         SELECT asks.id, asks.revision, asks.step, asks.run, ask_attachments.files
         FROM ask_attachments JOIN asks ON asks.id = ask_attachments.ask WHERE asks.id = ?1",
        [ask],
    )?;
    let mut plan = parsed_plan(found);
    if !plan.is_null() {
        plan["comments"] = crate::plan::listed(db, ask)?;
        plan["pictures"] = crate::pictures::listed(db, ask)?;
    }
    Ok(plan)
}

fn parsed_plan(mut found: Value) -> Value {
    let Some(mut plan) = found.as_array_mut().and_then(Vec::pop) else {
        return Value::Null;
    };
    let files = plan["files"].as_str().unwrap_or_default();
    plan["files"] = serde_json::from_str(files).unwrap_or(Value::Null);
    plan
}

/// The pull requests that have stored GitHub events of task `id`'s stack, newest first, else the
/// latest of those it owns, each as `pull_request_at` reads it with `conflict.woken` added. A pull
/// request the task waits on is owned but comes after its stack.
pub(crate) fn pull_requests(db: &Connection, id: i64) -> rusqlite::Result<Vec<Value>> {
    let mut pulls = Vec::new();
    for subject in pull_request_subjects(db, id)? {
        let Some(mut pull) = pull_request_at(db, &subject)? else {
            continue;
        };
        if let Some(head) = pull["conflict"]["head_sha"].as_str() {
            let woken = db
                .query_row(
                    "SELECT 1 FROM repairs WHERE task = ?1 AND resource = ?2
                       AND kind = 'conflict' AND head_sha = ?3",
                    params![id, format!("github:{subject}"), head],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            pull["conflict"]["woken"] = json!(woken);
        }
        pulls.push(pull);
    }
    Ok(pulls)
}

/// The pull request of task `id`'s own branch, as `owner/name#7`: the newest the task opened from
/// it, else the newest from a branch Priory did not name, as an adopted pull request's. A task of a
/// stack owns several, so the diff, its description and the review page each read this one, and
/// never mix two. Without one, the diff is the branch's, and there is no description and no review
/// page.
pub(crate) fn own_pull_request(db: &Connection, id: i64) -> rusqlite::Result<Option<String>> {
    db.query_row(
        &format!(
            "SELECT substr(resource, 8) FROM pull_requests
             WHERE rowid = {} AND resource LIKE 'github:%#%'",
            own_pull_of("?1")
        ),
        [id],
        |row| row.get(0),
    )
    .optional()
}

/// The SQL for the `rowid` in `pull_requests` of the own pull request of the task `task` names,
/// whatever its state: the newest from the task's branch, else the newest from a branch Priory did
/// not name, which the task adopted. A stack's lower branches are named `priory/...` after the
/// task's. The task page, the review page, the guide and each stack read this one row, so they
/// never name two pull requests. `task` is an SQL expression, outside the aliases `pr` and `own`.
pub(crate) fn own_pull_of(task: &str) -> String {
    format!(
        "(SELECT pr.rowid FROM pull_requests AS pr JOIN tasks AS own ON own.id = pr.task
          WHERE pr.task = {task} AND (pr.branch = own.branch OR pr.branch NOT LIKE 'priory/%')
          ORDER BY pr.branch = own.branch DESC, pr.rowid DESC LIMIT 1)"
    )
}

/// The subjects `pull_requests` reads, in its order.
fn pull_request_subjects(db: &Connection, id: i64) -> rusqlite::Result<Vec<String>> {
    let mut found = db.prepare(
        "SELECT substr(own.resource, 8), own.rank FROM (
           SELECT resource, 1 AS rank, rowid AS at FROM pull_requests WHERE task = ?1
           UNION ALL SELECT resource, 0, rowid FROM owns WHERE task = ?1
         ) AS own
         WHERE own.resource LIKE 'github:%#%' AND EXISTS (
           SELECT 1 FROM inbox WHERE inbox.subject = substr(own.resource, 8)
             AND (inbox.type LIKE 'github.pull_request%' OR inbox.type LIKE 'github.check_run%'))
         ORDER BY own.rank DESC, own.at DESC",
    )?;
    let subjects = found
        .query_map([id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let stacked = subjects.iter().any(|(_, rank)| *rank == 1);
    Ok(subjects
        .into_iter()
        .filter(|(_, rank)| *rank == i64::from(stacked))
        .take(if stacked { usize::MAX } else { 1 })
        .map(|(subject, _)| subject)
        .collect())
}

/// The query of `pull_request_at`. Each inbox read goes through `inbox_by_subject`, once: a
/// pull request with thousands of check runs reads each of them a single time.
const PULL_REQUEST_AT: &str = "WITH pr AS (SELECT ?1 AS subject),
         events AS MATERIALIZED (SELECT inbox.seq, inbox.type, inbox.time, inbox.data,
             inbox.type LIKE 'github.pull_request%' AS own,
             json_extract(inbox.data, '$.head_branch') AS branch,
             json_extract(inbox.data, '$.base_branch') AS base,
             json_extract(inbox.data, '$.head_sha') AS head_sha,
             json_extract(inbox.data, '$.title') AS title
           FROM inbox JOIN pr ON inbox.subject = pr.subject
           WHERE inbox.type LIKE 'github.pull_request%' OR inbox.type LIKE 'github.check_run%'),
         head AS (SELECT data FROM events ORDER BY own DESC, seq DESC LIMIT 1),
         -- An event can come without the branches, so each takes the newest event that has it.
         known AS (SELECT
           (SELECT branch FROM events WHERE branch IS NOT NULL
            ORDER BY own DESC, seq DESC LIMIT 1) AS branch,
           (SELECT base FROM events WHERE base IS NOT NULL
            ORDER BY own DESC, seq DESC LIMIT 1) AS base,
           (SELECT head_sha FROM events WHERE head_sha IS NOT NULL
            ORDER BY own DESC, seq DESC LIMIT 1) AS head_sha)
         SELECT json_extract(head.data, '$.repo') AS repo,
           json_extract(head.data, '$.pull_request') AS number,
           (SELECT title FROM events WHERE title IS NOT NULL ORDER BY seq DESC LIMIT 1) AS title,
           'https://github.com/' || json_extract(head.data, '$.repo') || '/pull/'
             || json_extract(head.data, '$.pull_request') AS url,
           known.branch, known.base, known.head_sha,
           coalesce((SELECT CASE WHEN json_extract(data, '$.merged') THEN 'merged' ELSE 'closed' END
             FROM events WHERE type = 'github.pull_request.closed' ORDER BY seq DESC LIMIT 1),
             'open') AS state,
           (SELECT json_extract(data, '$.state') FROM events
            WHERE type = 'github.pull_request_review.submitted' ORDER BY seq DESC LIMIT 1) AS review,
           (SELECT json_extract(data, '$.draft') FROM events
            WHERE type = 'github.pull_request.draft_state' ORDER BY seq DESC LIMIT 1) AS draft,
           -- The newest merge state, when it says the current head conflicts.
           (SELECT json_object('base', base, 'base_sha', json_extract(data, '$.base_sha'),
               'head_sha', head_sha, 'since', time)
             FROM (SELECT type, data, time, base, head_sha FROM events
               WHERE type IN ('github.pull_request.conflicted',
                 'github.pull_request.conflict_ended')
               ORDER BY seq DESC LIMIT 1) AS merge_state
             WHERE merge_state.type = 'github.pull_request.conflicted'
               AND merge_state.head_sha = known.head_sha) AS conflict,
           (SELECT json_group_array(json_array(seq, time, json(data)))
            FROM (SELECT seq, time, data FROM events WHERE type = 'github.check_run.completed'
                AND events.head_sha = known.head_sha
              ORDER BY json_extract(data, '$.name'), seq)) AS checks
         FROM head, known";

/// Pull request `subject`, such as `owner/name#7`, as its stored GitHub events tell it: its title,
/// state, latest review, whether it is a draft, its conflict with its base while open, and the
/// latest conclusion of each check run on its latest head. The head comes from the pull request's
/// own events, since a check run on an older commit can complete later. None when no event of it
/// is stored.
pub(crate) fn pull_request_at(db: &Connection, subject: &str) -> rusqlite::Result<Option<Value>> {
    let found = super::print::cached_rows(db, PULL_REQUEST_AT, [subject])?;
    let Some(mut pull) = found.as_array().and_then(|rows| rows.first()).cloned() else {
        return Ok(None);
    };
    // Only an open pull request is a draft, and only once the intake said so.
    pull["draft"] = json!(pull["state"] == "open" && pull["draft"] == 1);
    pull["conflict"] = match pull["conflict"].as_str() {
        Some(conflict) if pull["state"] == "open" => {
            serde_json::from_str(conflict).unwrap_or(Value::Null)
        }
        _ => Value::Null,
    };
    if let Some(checks) = pull["checks"].as_str() {
        let checks: Vec<(i64, Value, Value)> = serde_json::from_str(checks).unwrap_or_default();
        let newest: Vec<&(i64, Value, Value)> = checks
            .iter()
            .filter(|(seq, _, data)| {
                let later = |(other, _, later): &(i64, Value, Value)| {
                    crate::route::supersedes((*other, later), (*seq, data))
                };
                !checks.iter().any(later)
            })
            .collect();
        // As the intake counts them: a run of the same app and name, of another origin, that
        // completed otherwise replaces a cancelled one.
        let check = |data: &Value| (data["app"].clone(), data["name"].clone());
        let replaced = |data: &Value| {
            data["conclusion"] == "cancelled"
                && newest.iter().any(|(_, _, other)| {
                    check(other) == check(data) && other["conclusion"] != "cancelled"
                })
        };
        // Whether the newest check event counts none still running, past the cancelled ones.
        let ended = checks
            .iter()
            .max_by_key(|(seq, _, _)| *seq)
            .map(|(_, _, data)| {
                data["pending"].as_u64() == Some(data["cancelled"].as_u64().unwrap_or_default())
            });
        pull["checks"] = newest
            .iter()
            .filter(|(_, _, data)| !replaced(data))
            .map(|(_, at, data)| {
                json!({
                    "name": data["name"],
                    "conclusion": data["conclusion"],
                    "at": at,
                    // Whether GitHub said why it ended, as for a cancel a newer run made.
                    "explained": data["error"].is_string(),
                })
            })
            .collect();
        pull["checks_ended"] = json!(ended);
    }
    Ok(Some(pull))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state;

    #[test]
    fn a_pull_requests_checks_drop_a_cancel_another_origin_replaced_and_say_when_all_ended() {
        let db = state::memory();
        let check = |seq: i64, name: &str, origin: &str, conclusion: &str, extra: Value| {
            let mut data = json!({ "repo": "owner/repo", "pull_request": 7, "head_sha": "abc",
                "name": name, "origin": origin, "app": "github-actions", "conclusion": conclusion,
                "github_id": seq, "pending": 1, "failing": 0, "cancelled": 1 });
            data.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            db.execute(
                "INSERT INTO inbox (seq, id, type, subject, time, data, links, outcome)
                 VALUES (?1, ?2, 'github.check_run.completed', 'owner/repo#7',
                   '2026-12-25T00:00:00Z', ?3, '[]', 'ignored')",
                params![seq, format!("m{seq}"), data.to_string()],
            )
            .unwrap();
        };
        check(
            1,
            "test",
            "workflow:3:push",
            "cancelled",
            json!({ "error": "canceled" }),
        );
        check(2, "test", "workflow:3:pull_request", "success", json!({}));
        check(3, "lint", "workflow:3:pull_request", "cancelled", json!({}));

        let pull = pull_request_at(&db, "owner/repo#7").unwrap().unwrap();

        let checks: Vec<(&str, &str, bool)> = pull["checks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|check| {
                (
                    check["name"].as_str().unwrap(),
                    check["conclusion"].as_str().unwrap(),
                    check["explained"] == true,
                )
            })
            .collect();
        assert_eq!(
            checks,
            [("lint", "cancelled", false), ("test", "success", false)]
        );
        assert_eq!(pull["checks_ended"], true);
        check(
            4,
            "build",
            "workflow:3:pull_request",
            "success",
            json!({ "pending": 2 }),
        );
        let pull = pull_request_at(&db, "owner/repo#7").unwrap().unwrap();
        assert_eq!(pull["checks_ended"], false);
    }

    #[test]
    fn a_task_lists_its_queued_and_held_prompts_oldest_first_with_a_persons_own_words() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 'build', 'running', 't', 'e'),
                      ('other', 'w', 'build', 'running', 't', 'f');
             INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's');",
        )
        .unwrap();
        assert_eq!(task(&db, 1).unwrap().unwrap()["prompts"], json!([]));

        db.execute_batch(
            "INSERT INTO outbox (task, run, text, state, created) VALUES
               (1, 1, 'Implement it.', 'confirmed', '2026-12-09T10:00:00Z'),
               (1, 1, 'Use the cache.\nEnd this step by calling the result tool.', 'queued',
                '2026-12-09T10:01:00Z'),
               (1, 1, 'Typed already.', 'uncertain', '2026-12-09T10:02:00Z'),
               (1, NULL, 'Read the plan again.', 'held', '2026-12-09T10:03:00Z'),
               (1, NULL, 'Never sent.', 'withdrawn', '2026-12-09T10:04:00Z'),
               (2, NULL, 'Another task.', 'queued', '2026-12-09T10:05:00Z');
             INSERT INTO says (outbox, said) VALUES (2, 'Use the cache.');",
        )
        .unwrap();

        assert_eq!(
            task(&db, 1).unwrap().unwrap()["prompts"],
            json!([
                { "id": 2, "state": "queued", "created": "2026-12-09T10:01:00Z",
                  "said": "Use the cache.",
                  "text": "Use the cache.\nEnd this step by calling the result tool." },
                { "id": 4, "state": "held", "created": "2026-12-09T10:03:00Z",
                  "said": null, "text": "Read the plan again." },
            ])
        );
    }

    #[test]
    fn each_pull_request_of_a_stack_says_while_its_head_conflicts_and_whether_the_agent_was_woken()
    {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 'build', 'asleep', 't', 'e');
             INSERT INTO pull_requests (task, resource, branch, base)
               VALUES (1, 'github:owner/repo#7', 'priory/1', 'main'),
                      (1, 'github:owner/repo#8', 'priory/1-ui', 'priory/1');",
        )
        .unwrap();
        let seq = std::cell::Cell::new(0);
        let event = |kind: &str, number: u64, head: &str| {
            seq.set(seq.get() + 1);
            let data = json!({ "repo": "owner/repo", "pull_request": number, "head_sha": head,
                "base_branch": if number == 7 { "main" } else { "priory/1" }, "base_sha": "b1",
                "merged": false });
            db.execute(
                "INSERT INTO inbox (seq, id, type, subject, time, data, links, outcome)
                 VALUES (?1, ?2, ?3, ?4, '2026-12-25T00:00:00Z', ?5, '[]', 'ignored')",
                params![
                    seq.get(),
                    format!("m{}", seq.get()),
                    kind,
                    format!("owner/repo#{number}"),
                    data.to_string()
                ],
            )
            .unwrap();
        };
        let conflicts = || -> Vec<(u64, Value)> {
            task(&db, 1).unwrap().unwrap()["pull_requests"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pull| (pull["number"].as_u64().unwrap(), pull["conflict"].clone()))
                .collect()
        };
        event("github.pull_request.opened", 7, "a1");
        event("github.pull_request.opened", 8, "c1");
        event("github.pull_request.conflicted", 7, "a1");
        let conflict = json!({ "base": "main", "base_sha": "b1", "head_sha": "a1",
            "since": "2026-12-25T00:00:00Z", "woken": false });
        assert_eq!(conflicts(), [(8, Value::Null), (7, conflict.clone())]);

        db.execute(
            "INSERT INTO repairs (task, resource, kind, head_sha, wait, created)
             VALUES (1, 'github:owner/repo#7', 'conflict', 'a1', 1, '2026-12-25T00:00:00Z')",
            [],
        )
        .unwrap();
        assert_eq!(conflicts()[1].1["woken"], true);

        event("github.pull_request.conflict_ended", 7, "a1");
        assert_eq!(conflicts()[1].1, Value::Null);
        event("github.pull_request.conflicted", 7, "a2");
        event("github.pull_request.synchronize", 7, "a3");
        assert_eq!(
            conflicts()[1].1,
            Value::Null,
            "a newer head no longer conflicts"
        );
        event("github.pull_request.conflicted", 7, "a3");
        assert_eq!(conflicts()[1].1["woken"], false);
        event("github.pull_request.closed", 7, "a3");
        assert_eq!(conflicts()[1].1, Value::Null);
    }

    #[test]
    fn a_pull_request_reads_its_events_once_through_the_subject_index_with_no_inbox_scan() {
        let db = state::memory();
        let plan: Vec<String> = db
            .prepare(&format!("EXPLAIN QUERY PLAN {PULL_REQUEST_AT}"))
            .unwrap()
            .query_map(["owner/repo#7"], |row| row.get(3))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let reads: Vec<&String> = plan
            .iter()
            .filter(|line| line.split_whitespace().any(|word| word == "inbox"))
            .collect();
        assert_eq!(reads.len(), 1, "{plan:#?}");
        assert!(
            reads[0].contains("USING INDEX inbox_by_subject"),
            "{plan:#?}"
        );
    }
}
