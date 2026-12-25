//! The state the listing commands and the HTTP server show, one JSON payload per listing.

use crate::memory::{grant_age, grant_long};
use crate::{post, snooze, stall, state, sweep};
use jiff::Timestamp;
use priory_factory::explain;
use priory_factory::factory::{Factory, KitFiles, Trigger};
use priory_factory::lanes::Lane;
use priory_factory::skills::Known;
use priory_intake::intake::{CHECKED, schedule};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, Params, TransactionBehavior, params};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::Path;

#[cfg(test)]
mod desk_costs;
mod last_firing;
#[cfg(test)]
mod snapshot_tests;
#[cfg(test)]
mod title_tests;

/// An ask's id in every listing, on the desk, in `/api/asks` and on its web view page: its name
/// when it has one, as an outside ask or a daemon's ask does, else its row.
macro_rules! ask_id {
    () => {
        "coalesce(asks.name, asks.id)"
    };
}

/// [`ask_id!`] as a constant, for `format!`.
pub(crate) const ASK_ID: &str = ask_id!();

/// The web view's page of the ask whose [`ASK_ID`] is `id`, which a notification opens.
pub(crate) fn ask_page(id: &str) -> String {
    format!("/asks/{id}")
}

/// The web view's page of task `task`, which a notification or a report's link opens.
pub(crate) fn task_page(task: i64) -> String {
    format!("/tasks/{task}")
}

/// Each queued or ready task's place in the start order, overall and in its band, from 1.
/// The conditions of a task's open hold as a JSON array, null when it has none.
const CONDITIONS: &str = "(SELECT json_group_array(json_object('kind', kind, 'until', until,
     'task', target, 'resource', resource, 'met', met, 'met_as', met_as))
   FROM (SELECT * FROM holds WHERE holds.task = tasks.id AND holds.released IS NULL ORDER BY id)
   HAVING count(*) > 0) AS conditions";

/// The first line of the text column `$text`, without a leading Markdown heading mark, `# ` to
/// `###### `, so that a title never shows one.
macro_rules! first_line {
    ($text:literal) => {
        concat!(
            "(SELECT CASE WHEN line GLOB '#*' AND ltrim(line, '#') GLOB ' *' AND instr(line, ' ') <= 7
                THEN ltrim(ltrim(line, '#'), ' ') ELSE line END
              FROM (SELECT substr(",
            $text,
            ", 1, instr(",
            $text,
            " || char(10), char(10)) - 1) AS line))"
        )
    };
}
pub(crate) use first_line;

/// A schedule task's title over `tasks`: its schedule's name in words and when it was due, such as
/// `Mutation cleanup, 25 Dec 02:00`, in the schedule's zone, or in UTC marked `UTC` for a request
/// from before `due`. The name alone when its request holds no time; null for another source.
macro_rules! schedule_title {
    () => {
        "(CASE WHEN tasks.key GLOB 'schedule:*' AND tasks.trigger != ''
           THEN upper(substr(tasks.trigger, 1, 1))
             || replace(replace(substr(tasks.trigger, 2), '-', ' '), '_', ' ')
             || coalesce((SELECT ', ' || CAST(substr(at, 9, 2) AS INTEGER) || ' '
                   || substr('JanFebMarAprMayJunJulAugSepOctNovDec', substr(at, 6, 2) * 3 - 2, 3)
                   || ' ' || substr(at, 12, 5) || CASE WHEN utc THEN ' UTC' ELSE '' END
                 FROM (SELECT coalesce(data ->> '$.due', data ->> '$.scheduled') AS at,
                     data ->> '$.due' IS NULL AS utc
                   FROM inbox WHERE inbox.id = tasks.source)
                 WHERE at GLOB '[0-9][0-9][0-9][0-9]-[01][0-9]-[0-3][0-9]T[0-2][0-9]:[0-5][0-9]*'), '')
           END)"
    };
}

/// How a title names a task over `tasks`: its schedule's title, else `task <key>`.
macro_rules! task_name {
    () => {
        concat!("coalesce(", schedule_title!(), ", 'task ' || tasks.key)")
    };
}

/// [`task_name!`] as a constant, for `format!`.
pub(crate) const TASK_NAME: &str = task_name!();

/// A task's title: its TL;DR when set, else the first line of its request, else its schedule's
/// title, cut to 120 characters.
pub(crate) const TITLE: &str = concat!(
    "(SELECT substr(coalesce(nullif(task_text.tldr, ''), nullif(",
    first_line!("task_text.request"),
    ", ''), ",
    schedule_title!(),
    ", ",
    first_line!("task_text.request"),
    "), 1, 120) FROM task_text WHERE task_text.task = tasks.id) AS title"
);

fn places() -> String {
    format!(
        "WITH queue AS (SELECT id, row_number() OVER (ORDER BY {order}) AS place,
           row_number() OVER (PARTITION BY band ORDER BY {order}) AS band_place
         FROM tasks WHERE state IN ('queued', 'ready'))",
        order = state::START_ORDER
    )
}

/// Whether an open ask's answer lets an irreversible step run, over `asks` joined to its `tasks`.
const IRREVERSIBLE: &str = "CASE asks.kind
       WHEN 'step' THEN EXISTS (SELECT 1 FROM irreversible_asks AS gate
         WHERE gate.workflow = tasks.workflow AND gate.step = asks.step)
         OR coalesce(json_array_length(asks.command, '$.runs') > 0, 0)
       WHEN 'agent' THEN coalesce(json_array_length(asks.command, '$.runs') > 0, 0)
       ELSE 0 END";

/// The workflow and irreversible step a step ask's answer lets run, as a JSON array, or null.
const LETS: &str = "(SELECT json_array(gate.workflow, gate.lets) FROM irreversible_asks AS gate
       WHERE gate.workflow = tasks.workflow AND gate.step = asks.step AND asks.kind = 'step'
         AND gate.lets != '')";

/// Gives each ask with `lets` its `risk_estimate`, null when the trace cannot be read.
fn risk_estimates(db: &Connection, asks: &mut [Value]) {
    let lets = |ask: &mut Value| {
        let lets = ask.as_object_mut()?.remove("lets")?;
        serde_json::from_str::<(String, String)>(lets.as_str()?).ok()
    };
    let wanted: Vec<_> = asks.iter_mut().map(lets).collect();
    if wanted.iter().all(Option::is_none) {
        return;
    }
    let risk = priory_intake::intake::now()
        .and_then(|now| crate::risk::kept(db, now))
        .ok();
    for (ask, lets) in asks.iter_mut().zip(wanted) {
        if let Some((workflow, step)) = lets {
            ask["risk_estimate"] = risk
                .as_ref()
                .map_or(Value::Null, |risk| risk.estimate(&workflow, &step));
        }
    }
}

/// An open ask's order inside the warnings (see `ASKS`), null for every other item.
fn ask_order() -> String {
    format!(
        "CASE WHEN desk.kind = 'ask' THEN (SELECT CASE WHEN {IRREVERSIBLE} THEN 'irreversible'
               WHEN tasks.key GLOB '*:review:*' THEN 'review'
               WHEN asks.kind = 'step' THEN 'plan' ELSE 'ask' END
             FROM asks LEFT JOIN tasks ON tasks.id = asks.task
             WHERE {ASK_ID} = desk.id
               AND asks.answer IS NULL AND asks.withdrawn IS NULL) END AS ask_order"
    )
}

/// A desk item's priority in the desk alerts model (`docs/design/desk-alerts.md`), from its kind
/// alone, except a stall or a jam that `stall::escalate` turns into an alarm. The desk ranks by it (see `rank`).
const PRIORITY: &str = "CASE
       WHEN desk.kind IN ('blocked', 'failed', 'prompt', 'command', 'delivery', 'base')
         OR desk.kind = 'report' AND (desk.what LIKE 'intake: %'
           OR desk.what LIKE 'priory: landed wrong: %' OR desk.what LIKE 'stall: %')
         THEN 'alarm'
       WHEN desk.kind IN ('ask', 'pattern', 'stall', 'jam', 'review', 'comment')
         OR desk.kind = 'memory' AND desk.what LIKE 'holds %'
         THEN 'warning'
       WHEN desk.kind IN ('held', 'retired', 'memory') THEN 'caution'
       ELSE 'info' END AS priority";

/// An item's title as a notification carries it: an ask's title, or its task and step when it
/// has none, since a question can hold a result's summary; a task's key and kind; a report's
/// source, never its line, which can quote an error.
const DESK_TITLE: &str = concat!(
    "CASE WHEN desk.kind = 'ask' THEN (SELECT coalesce(asks.title, ",
    task_name!(),
    " || ' asks at ' || asks.step, 'ask ' || asks.name)
           FROM asks LEFT JOIN tasks ON tasks.id = asks.task
           WHERE ",
    ask_id!(),
    " = desk.id
             AND asks.answer IS NULL AND asks.withdrawn IS NULL)
         WHEN desk.kind = 'memories' THEN 'memory candidates wait for a person'
         WHEN desk.kind = 'pattern' THEN 'tasks stopped for one reason'
         WHEN desk.kind = 'base' THEN 'a base branch is red'
         WHEN desk.kind = 'delivery' THEN 'an answer did not reach its session'
         WHEN desk.kind = 'stall' THEN (SELECT 'the queue is stalled: short of ' || resource
           FROM stalls WHERE stalls.id = desk.id)
         WHEN desk.kind = 'jam' THEN (SELECT 'the queue' || coalesce(' on ' || runner, '')
             || ' is jammed: task ' || task || ' waits for '
             || CASE resource WHEN 'unmeasured' THEN 'room' ELSE resource END
           FROM jams WHERE jams.id = desk.id)
         WHEN desk.kind = 'review' THEN (SELECT scope || CASE WHEN lane IS NULL AND batch IS NULL
             THEN ' stay at their' ELSE ' stays at its' END || ' review limit'
           FROM review_limits WHERE review_limits.id = desk.id)
         WHEN desk.kind = 'report' AND desk.what LIKE 'notify: %'
           THEN (SELECT coalesce(data ->> '$.title', data ->> '$.line') FROM inbox
             WHERE inbox.seq = desk.id)
         WHEN desk.kind = 'comment' THEN (SELECT 'a comment on ' || subject
           || ' reached no agent' FROM inbox WHERE inbox.seq = desk.id)
         WHEN desk.task IS NOT NULL THEN (SELECT ",
    task_name!(),
    " FROM tasks WHERE tasks.id = desk.task) || ' ' || desk.kind
         WHEN desk.kind = 'report' AND desk.what LIKE 'intake: %' THEN 'the intake fails to poll '
           || substr(desk.what, 9, instr(substr(desk.what, 9), ':') - 1)
         WHEN desk.kind = 'report' AND desk.what LIKE 'priory: landed wrong: %'
           THEN 'a merge landed wrong'
         WHEN desk.kind = 'report' AND desk.what LIKE 'stall: %' THEN 'a run stalled'
         WHEN desk.kind = 'report' THEN 'a report from '
           || substr(desk.what, 1, instr(desk.what, ':') - 1)
         ELSE desk.kind || ' ' || desk.id END AS title"
);

/// Which occurrence of a desk item this is: its `since`, for an ask also its revision, and for a
/// blocked or failed task also its count of state changes, as `since` has one-second resolution.
/// An acknowledgement holds only for its occurrence.
const MARK: &str = "coalesce(desk.since, '') || CASE WHEN desk.kind = 'ask'
       THEN ' r' || (SELECT revision FROM asks WHERE coalesce(asks.name, asks.id) = desk.id)
       WHEN desk.kind IN ('blocked', 'failed') THEN coalesce(' s' ||
         (SELECT changes FROM task_state_changes WHERE task_state_changes.task = desk.id), '')
       ELSE '' END";

/// Asks, blocked tasks and uncertain prompts oldest first, then the queue in start order, each with
/// its snooze, its acknowledgement, its priority, an ask's order inside the warnings and its title.
pub(crate) fn desk_items() -> String {
    format!(
        "{} SELECT desk.since, desk.kind, desk.id, desk.task,
           (SELECT key FROM tasks WHERE tasks.id = desk.task) AS key,
           (SELECT step FROM tasks WHERE tasks.id = desk.task) AS step, desk.lane, desk.what,
           (SELECT generation FROM tasks WHERE tasks.id = desk.task) AS generation, {},
           acks.by AS acknowledged_by, acks.at AS acknowledged_at, {MARK} AS mark,
           {}, {PRIORITY}, {DESK_TITLE}
         FROM ({DESK}) AS desk
         LEFT JOIN snoozes ON snoozes.item = CASE WHEN typeof(desk.id) = 'integer' THEN desk.id
             WHEN desk.kind = 'ask' THEN (SELECT id FROM asks WHERE asks.name = desk.id) END
           AND snoozes.kind =
           CASE WHEN desk.kind IN ('blocked', 'failed') THEN 'task' ELSE desk.kind END
         LEFT JOIN acks ON acks.kind = desk.kind AND acks.item = CAST(desk.id AS TEXT)
           AND acks.mark = {MARK}
         ORDER BY desk.part, CASE WHEN desk.part = 0 THEN desk.since END, desk.kind, desk.id",
        places(),
        snooze::FIELDS,
        ask_order()
    )
}

/// No open `parked` hold holds the task: adopted tasks stay out of the lists until released.
const UNPARKED: &str = "NOT EXISTS (SELECT 1 FROM holds AS parked WHERE parked.task = tasks.id
  AND parked.kind = 'parked' AND parked.released IS NULL)";

/// Why autopilot left the open ask at its current revision, or null.
macro_rules! autopilot_left {
    () => {
        "(SELECT noted.why FROM autopilot_asks AS noted WHERE noted.ask = asks.id
           AND noted.revision = asks.revision AND noted.verdict = 'left'
           AND asks.answer IS NULL AND asks.withdrawn IS NULL ORDER BY noted.window DESC LIMIT 1)"
    };
}

const DESK: &str = concat!(
    "SELECT 0 AS part, asks.created AS since, 'ask' AS kind,
                 ",
    ask_id!(),
    " AS id, asks.task AS task, tasks.lane AS lane,
                 coalesce('autopilot left this (' || ",
    autopilot_left!(),
    " || '): ', '') || coalesce('routed to ' || asks.routed || ': ', '') || asks.question || ' '
                   || asks.options AS what
               FROM asks LEFT JOIN tasks ON tasks.id = asks.task
               WHERE asks.answer IS NULL AND asks.withdrawn IS NULL
                 AND coalesce(tasks.state, '') NOT IN ('done', 'failed', 'dropped')
                 AND NOT EXISTS (SELECT 1 FROM ask_weighs WHERE ask_weighs.ask = asks.id)
               UNION ALL
               SELECT 0, deliveries.ended, 'delivery', asks.name, NULL, NULL,
                 'the answer did not reach ' || asks.session || ' after ' || deliveries.tries
                   || CASE deliveries.tries WHEN 1 THEN ' try: ' ELSE ' tries: ' END
                   || coalesce(deliveries.error, '')
               FROM deliveries JOIN asks ON asks.id = deliveries.ask
               WHERE deliveries.state = 'failed' AND deliveries.cleared IS NULL
                 AND deliveries.revision = asks.revision
                 AND deliveries.id = (SELECT max(id) FROM deliveries AS later
                   WHERE later.ask = deliveries.ask)
               UNION ALL
               SELECT 0, changed, 'blocked', id, id, lane, reason FROM tasks WHERE state = 'blocked'
               UNION ALL
               SELECT 0, changed, 'failed', id, id, lane,
                 coalesce(reason, 'failed') || '; revive: priory revive ' || id
               FROM tasks WHERE state = 'failed'
               UNION ALL
               SELECT 0, outbox.attempted, 'prompt', outbox.id, outbox.task, tasks.lane,
                 'a prompt was typed but never confirmed: ' || outbox.text
               FROM outbox JOIN tasks ON tasks.id = outbox.task
               LEFT JOIN runs ON runs.id = outbox.run
               WHERE outbox.state = 'uncertain' AND tasks.state NOT IN ('done', 'failed', 'dropped')
                 AND outbox.id NOT IN (SELECT outbox FROM outbox_resent)
                 AND NOT (runs.ended IS NOT NULL AND (tasks.step IS NOT runs.step
                   OR EXISTS (SELECT 1 FROM outbox AS later WHERE later.task = outbox.task
                     AND later.id > outbox.id AND later.state = 'confirmed')))
               UNION ALL
               SELECT 0, run_dialogs.since, 'prompt', min(outbox.id), runs.task, tasks.lane,
                 iif(run_dialogs.unread, 'tmux cannot read the agent''s pane, so no prompt is typed: ',
                   'a dialog on the agent''s pane holds this prompt back; answer it: priory attach '
                     || runs.task || ': ') || outbox.text
               FROM run_dialogs JOIN runs ON runs.id = run_dialogs.run AND runs.ended IS NULL
               JOIN tasks ON tasks.id = runs.task
               JOIN outbox ON outbox.task = runs.task AND outbox.state = 'queued'
               WHERE julianday(run_dialogs.since) <= julianday('now', '-30 seconds')
               GROUP BY run_dialogs.run
               UNION ALL
               SELECT 0, actions.ended, 'command', actions.id, actions.task, tasks.lane,
                 'Priory stopped while answer ' || json_quote(asks.answer) || ' to ask ' || asks.id
                   || ' ran ' || json_extract(actions.command, '$.argv') || ' in '
                   || json_extract(actions.command, '$.dir') || ': check the target'
               FROM actions JOIN asks ON asks.id = actions.ask JOIN tasks ON tasks.id = actions.task
               WHERE actions.action = 'answer' AND actions.status = 'uncertain'
                 AND tasks.state NOT IN ('done', 'failed', 'dropped')
               UNION ALL
               SELECT 0, holds.created, 'held', holds.id, holds.task, tasks.lane,
                 CASE tasks.state WHEN 'held' THEN tasks.reason
                   ELSE iif(tasks.state = 'running' AND EXISTS (SELECT 1 FROM runs
                     WHERE runs.task = tasks.id AND runs.ended IS NULL),
                     'holds after this turn: ', 'holds once it is ready: ') || holds.reason END
               FROM holds JOIN tasks ON tasks.id = holds.task
               WHERE holds.released IS NULL AND tasks.state NOT IN ('done', 'failed', 'dropped')
                 AND holds.id = (
                 SELECT min(id) FROM holds AS hold WHERE hold.task = holds.task
                 AND hold.released IS NULL) AND holds.kind != 'parked'
                 AND (tasks.batch_entry IS NULL OR EXISTS (SELECT 1 FROM holds AS hold
                   WHERE hold.task = holds.task AND hold.released IS NULL
                   AND (hold.kind NOT IN ('merged', 'waiting') OR EXISTS (SELECT 1 FROM asks WHERE asks.id = hold.ask
                     AND asks.answer IS NULL AND asks.withdrawn IS NULL))))
               UNION ALL
               SELECT 0, batches.went, 'batch', batches.id, batches.task, tasks.lane, batches.title
               FROM batches JOIN tasks ON tasks.id = batches.task WHERE batches.went IS NOT NULL
                 AND (tasks.state NOT IN ('done', 'failed', 'dropped') OR EXISTS (SELECT 1
                   FROM tasks AS entry LEFT JOIN pull_requests ON pull_requests.task = entry.id
                   WHERE entry.batch = batches.id AND entry.id != batches.task
                   AND (entry.state NOT IN ('done', 'failed', 'dropped')
                     OR pull_requests.state = 'open')))
               UNION ALL
               SELECT 0, sweeps.started, 'sweep', sweeps.id, stalls.task, tasks.lane,
                 sweeps.script || ': ' || coalesce(sweeps.status
                   || coalesce(nullif(': ' || sweeps.output, ': '), ''), 'running')
               FROM sweeps JOIN stalls ON stalls.id = sweeps.stall JOIN tasks ON tasks.id = stalls.task
               WHERE stalls.ended IS NULL
               UNION ALL
               SELECT 0, stalls.since, 'stall', stalls.id, stalls.task, tasks.lane,
                 'short of ' || stalls.resource || ' by ' || stalls.missing || '; task '
                   || stalls.task || ' waits for room'
               FROM stalls LEFT JOIN tasks ON tasks.id = stalls.task WHERE stalls.ended IS NULL
               UNION ALL
               SELECT 0, jams.since, 'jam', jams.id, jams.task, tasks.lane, jams.line
               FROM jams LEFT JOIN tasks ON tasks.id = jams.task
               WHERE jams.ended IS NULL AND jams.alarmed IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM stalls WHERE stalls.ended IS NULL)
               UNION ALL
               SELECT 0, reached, 'review', id, NULL, lane,
                 scope || ' stayed at ' || their || ' review limit since ' || reached || ': '
                   || their || ' pull requests wait for a person'
                   || CASE WHEN batch IS NULL OR EXISTS (SELECT 1 FROM tasks
                       WHERE tasks.batch = limits.batch
                       AND tasks.state NOT IN ('done', 'failed', 'dropped'))
                     THEN ' and ' || their || ' new tasks wait to start' ELSE '' END
               FROM (SELECT *, CASE WHEN lane IS NULL AND batch IS NULL THEN 'their' ELSE 'its'
                   END AS their FROM review_limits WHERE noticed IS NOT NULL AND dropped IS NULL)
                 AS limits
               UNION ALL
               SELECT 0, started, 'sweep', id, NULL, NULL,
                 script || ': ' || coalesce(status
                   || coalesce(nullif(': ' || output, ': '), ''), 'running')
               FROM sweeps WHERE stall IS NULL AND coalesce(status, '') != 'exit 0'
                 AND id = (SELECT max(id) FROM sweeps AS later WHERE later.script = sweeps.script)
               UNION ALL
               SELECT 0, grants.created, 'memory', grants.id, grants.task, tasks.lane,
                 'waits for ' || printf('%.1f', grants.bytes / 1073741824.0) || ' GB: '
                 || grants.command || coalesce((SELECT '; grant ' || id
                     || coalesce(' of task ' || task, '') || ' holds '
                     || printf('%.1f', bytes / 1073741824.0) || ' GB for ' || ",
    grant_age!(),
    "              FROM grants WHERE state = 'held'
                   ORDER BY coalesce(granted, created), id LIMIT 1), '')
               FROM grants LEFT JOIN tasks ON tasks.id = grants.task WHERE grants.state = 'waiting'
               UNION ALL
               SELECT 0, grants.granted, 'memory', grants.id, grants.task, tasks.lane,
                 'holds ' || printf('%.1f', grants.bytes / 1073741824.0) || ' GB for ' || ",
    grant_age!(),
    "            || ' while ' || (SELECT count(*) || CASE count(*) WHEN 1 THEN ' grant waits'
                     ELSE ' grants wait' END FROM grants AS other WHERE other.state = 'waiting')
                 || ': ' || grants.command
               FROM grants LEFT JOIN tasks ON tasks.id = grants.task WHERE ",
    grant_long!(),
    "
               UNION ALL
               SELECT 0, retired, 'retired', id, id, lane,
                 'its worktree was removed to free disk; it resurrects from ' || branch
                   || ' when its wait fires'
               FROM tasks WHERE state = 'asleep' AND retired IS NOT NULL
               UNION ALL
               -- A note stored before notes kept their whole text holds it whole in text only.
               SELECT 0, time, 'report', seq, json_extract(data, '$.task'), NULL,
                 subject || ': ' || CASE WHEN subject = 'notify' AND data ->> '$.text' IS NOT NULL
                   THEN coalesce('task ' || (data ->> '$.key') || ' on ' || (data ->> '$.runner')
                       || ': ', '') || (data ->> '$.title') || ': '
                     || replace(replace(data ->> '$.text', char(13), ' '), char(10), ' ')
                   ELSE json_extract(data, '$.line') END
               FROM inbox WHERE type = 'priory.report' AND read IS NULL
               UNION ALL
               SELECT 0, created, 'todo', id, NULL, NULL,
                 text || coalesce(', due ' || due, '') FROM todos WHERE done IS NULL
               UNION ALL
               SELECT 0, min(written), 'memories', 'memories', NULL, NULL,
                 count(*) || CASE count(*) WHEN 1 THEN ' memory candidate waits'
                   ELSE ' memory candidates wait' END || ' for a person: '
                   || group_concat(name, ', ') || '; see them with `priory memories`'
               FROM memory_candidates
               WHERE logged IS NOT NULL AND accepted IS NULL AND dropped IS NULL
               HAVING count(*) > 0
               UNION ALL
               SELECT 0, last, 'pattern', pattern, NULL, NULL,
                 workflow || '/' || step || ': ' || tasks || ' tasks stopped for one reason: ' || text
                   || '; see it with `priory patterns show ' || pattern || '`'
               FROM (SELECT json_extract(event, '$.data.pattern') AS pattern,
                   max(julianday(json_extract(event, '$.data.happened'))),
                   json_extract(event, '$.data.happened') AS last,
                   json_extract(event, '$.data.workflow') AS workflow,
                   json_extract(event, '$.data.step') AS step,
                   json_extract(event, '$.data.text') AS text,
                   count(DISTINCT json_extract(event, '$.data.task')) AS tasks
                 FROM trace WHERE type = 'factory.pattern.matched' GROUP BY 1) AS patterns
               WHERE tasks >= coalesce((SELECT least FROM pattern_least), 2) AND NOT EXISTS (SELECT 1 FROM trace AS closed
                 WHERE closed.type = 'factory.pattern.closed'
                   AND json_extract(closed.event, '$.data.pattern') = patterns.pattern
                   AND (json_extract(closed.event, '$.data.dismissed')
                     OR closed.seq = (SELECT max(seq) FROM trace AS latest
                       WHERE latest.type = 'factory.pattern.closed'
                         AND json_extract(latest.event, '$.data.pattern') = patterns.pattern)
                       AND NOT EXISTS (SELECT 1 FROM trace AS later
                         WHERE later.type = 'factory.pattern.matched'
                           AND json_extract(later.event, '$.data.pattern') = patterns.pattern
                           AND later.seq > closed.seq
                           AND unixepoch(json_extract(later.event, '$.data.happened'))
                             >= unixepoch(closed.time))))
               UNION ALL
               SELECT 0, min(parked_gates.since), 'base',
                 parked_gates.repo || '@' || parked_gates.branch, NULL, NULL,
                 parked_gates.branch || ' of ' || parked_gates.repo || ' is red: '
                   || coalesce((SELECT group_concat(red.value || coalesce(' (' || (SELECT
                       line.value FROM json_each(tip.data, '$.errors') AS line
                       WHERE line.key = red.value) || ')', ''), ', ')
                     FROM (SELECT data FROM inbox WHERE type = 'github.branch.check_runs'
                       AND json_extract(data, '$.repo') = parked_gates.repo
                       AND json_extract(data, '$.branch') = parked_gates.branch
                     ORDER BY seq DESC LIMIT 1) AS tip, json_each(tip.data, '$.red') AS red), '-')
                   || '; ' || count(*) || CASE count(*) WHEN 1 THEN ' task waits'
                     ELSE ' tasks wait' END || ' on it: ' || group_concat(waits.task, ', ')
               FROM parked_gates JOIN waits ON waits.id = parked_gates.wait
               JOIN tasks ON tasks.id = waits.task
               WHERE waits.fired IS NULL AND waits.withdrawn IS NULL
                 AND tasks.state NOT IN ('done', 'failed', 'dropped')
               GROUP BY parked_gates.repo, parked_gates.branch
               UNION ALL
               ",
    crate::unanswered::unanswered!(),
    "
               UNION ALL
               SELECT 1, tasks.changed, 'queue', queue.place, tasks.id, tasks.lane,
                 coalesce(tasks.band, '-') || coalesce(': ' || tasks.reason, '')
               FROM tasks JOIN queue USING (id)"
);

// No ask is withdrawn as `sibling-fired` any more: its label names old rows.
fn asks_query() -> String {
    let confidence = crate::audit::hidden("confidence");
    let rationale = crate::audit::hidden("rationale");
    let audit = crate::audit::ANSWERED_SAMPLE;
    // Only an open ask takes an answer, so a closed one skips the subqueries and lists false.
    let takes_text = crate::tools::takes_text();
    let schedule = schedule_title!();
    format!(
        "SELECT {ASK_ID} AS id, asks.task,
     coalesce(tasks.key, asks.key) AS key, asks.step, tasks.lane, tasks.band, tasks.repo, asks.run,
     CASE WHEN asks.withdrawn IS NOT NULL THEN 'withdrawn'
       WHEN asks.answer IS NOT NULL THEN 'answered' ELSE 'open' END AS state,
     asks.withdrawn_reason, asks.withdrawn_at,
     CASE asks.withdrawn_reason WHEN 'sibling-fired' THEN 'a wait of its run fired first'
       WHEN 'moved-on' THEN 'a later run called another tool'
       WHEN 'task-ended' THEN 'its task ended'
       WHEN 'revived' THEN 'its task was revived'
       WHEN 'predecessor-revived' THEN 'the task it waits on was revived'
       WHEN 'dismissed' THEN 'dismissed' || coalesce(' by session ' || CASE WHEN asks.answered_by LIKE 'session:%'
         THEN substr(asks.answered_by, 9) END, '')
       ELSE asks.withdrawn_reason END AS withdrawn_why,
     asks.revision, asks.question, asks.options, asks.recommendation, asks.tradeoff, asks.answer,
     asks.answered AS answered_at, asks.answered_by, asks.routed AS routed_to, asks.created AS since, asks.title, asks.text,
     coalesce((SELECT nullif(task_text.title, '') FROM task_text WHERE task_text.task = asks.task),
       {schedule}) AS task_title,
     {confidence} AS confidence, {rationale} AS rationale, {} AS autopilot_left,
     {audit} AS audit,
     (SELECT noted.why FROM autopilot_asks AS noted WHERE noted.ask = asks.id
        AND noted.revision = asks.revision AND noted.verdict = 'answered'
        AND asks.answered_by = 'autopilot' ORDER BY noted.window DESC LIMIT 1) AS autopilot_why,
     asks.what_waits, asks.next_action, asks.command, asks.coordinator, asks.run_id, asks.session,
     (SELECT json_object('state', state, 'revision', revision, 'tries', tries, 'error', error,
        'since', coalesce(ended, created), 'cleared', cleared)
      FROM deliveries WHERE deliveries.ask = asks.id ORDER BY id DESC LIMIT 1) AS delivery,
     (SELECT json_object('status', status, 'revision', revision, 'error', error, 'stdout', stdout,
        'stderr', stderr)
      FROM actions WHERE actions.ask = asks.id ORDER BY id DESC LIMIT 1) AS ran,
     (SELECT json_group_array(json_object('revision', revision, 'question', question,
        'options', json(options), 'recommendation', recommendation, 'text', text, 'at', created,
        'answer', answer, 'answered_at', answered))
      FROM (SELECT * FROM ask_revisions WHERE ask = asks.id ORDER BY revision)) AS revisions,
     (SELECT json_group_array(json_object('revision', revision, 'answer', answer, 'by', by,
        'why', why, 'at', created))
      FROM (SELECT * FROM ask_refusals WHERE ask = asks.id ORDER BY id)) AS refused,
     {IRREVERSIBLE} AS irreversible, {LETS} AS lets, tasks.merge_risk, tasks.grade,
     asks.kind != 'step' AND NOT EXISTS (SELECT 1 FROM holds
       WHERE holds.ask = asks.id AND holds.released IS NULL) AS dismissable,
     CASE WHEN asks.answer IS NULL AND asks.withdrawn IS NULL THEN {takes_text} ELSE 0 END
       AS takes_text,
     EXISTS (SELECT 1 FROM ask_plans WHERE ask_plans.ask = asks.id) AS approves_plan,
     EXISTS (SELECT 1 FROM ask_reviews WHERE ask_reviews.ask = asks.id) AS review,
     EXISTS (SELECT 1 FROM redirects WHERE redirects.ask = asks.id) AS redirected,
     (SELECT links FROM ask_links WHERE ask_links.ask = asks.id) AS links, {}
   FROM asks LEFT JOIN tasks ON tasks.id = asks.task
   LEFT JOIN snoozes ON snoozes.kind = 'ask' AND snoozes.item = asks.id
   WHERE (?1 IS NULL OR asks.task = ?1
       OR (asks.answer IS NULL AND asks.withdrawn IS NULL
         AND asks.id IN (SELECT ask FROM gates WHERE gates.task = ?1 AND gates.state = 'grading')))
     AND (?2 IS NULL OR asks.id = ?2)
     AND (?3 IS NULL OR (asks.answer IS NULL AND asks.withdrawn IS NULL)
       OR coalesce(asks.answered, asks.withdrawn_at, asks.created) >= ?3)
   ORDER BY asks.id",
        autopilot_left!(),
        snooze::FIELDS
    )
}

/// What `read` returns, read in one snapshot with the revision it read. An object gains
/// `revision`; an array, or an object with a `revision` of its own, such as a report, becomes
/// `{"revision": N, "<name>": ...}`.
pub fn revised(
    db: &Connection,
    name: &str,
    read: impl FnOnce(&Connection) -> rusqlite::Result<Option<Value>>,
) -> rusqlite::Result<Option<Value>> {
    // Deferred, so a listing never holds the write lock that the daemon's pass waits for.
    let _snapshot = rusqlite::Transaction::new_unchecked(db, TransactionBehavior::Deferred)?;
    let changes = db.total_changes();
    let revision = state::revision(db)?;
    let read = read(db)?;
    debug_assert_eq!(db.total_changes(), changes, "a listing of {name} wrote");
    Ok(read.map(|value| match value {
        Value::Object(mut object) if !object.contains_key("revision") => {
            object.insert("revision".to_owned(), revision.into());
            Value::Object(object)
        }
        value => json!({ "revision": revision, name: value }),
    }))
}

/// Every inbox message and report after sequence number `since`, oldest first.
pub fn inbox(db: &Connection, since: i64) -> rusqlite::Result<Value> {
    rows(
        db,
        "SELECT seq, type, subject, task, outcome, time,
           CASE type WHEN ?2 THEN json_extract(data, '$.line')
             WHEN ?3 THEN 'dropped by ' || json_extract(data, '$.script')
               || coalesce(': ' || coalesce(json_extract(data, '$.reason'),
                 json_extract(data, '$.failed')), '') END AS line, read
         FROM inbox WHERE seq > ?1 ORDER BY seq",
        params![since, post::REPORT, priory_intake::pre::DROPPED],
    )
}

/// The events after sequence number `since` that reached no task and changed nothing. `owned`
/// groups them by the resource each names first, newest first, when a task owned or subscribed to
/// it: with that task and the command that routes the next event. `other` counts the rest per
/// source, since no task ever owned them.
/// `unheard` groups by task what a task kept and no agent read: see `unheard_events`.
/// `outsider` lists the comments and reviews from outside the repository, newest first.
pub fn unrouted(db: &Connection, since: i64, now: Timestamp) -> rusqlite::Result<Value> {
    let mut owned: Vec<(String, Value, Vec<Value>)> = Vec::new();
    let mut other: Vec<(String, usize)> = Vec::new();
    let dropped = dropped_requests(db, since)?;
    let sources: Vec<&Value> = dropped.iter().map(|drop| &drop["event"]["seq"]).collect();
    for (resource, event) in unrouted_events(db, since, None)? {
        if let Some((_, _, events)) = owned.iter_mut().find(|(named, ..)| *named == resource) {
            events.push(event);
            continue;
        }
        if let Some(task) = owner(db, &resource)? {
            owned.push((resource, task, vec![event]));
            continue;
        }
        // A trigger wanted it: `dropped` lists it with the script's reason.
        if sources.contains(&&event["seq"]) {
            continue;
        }
        let source = resource.split(':').next().unwrap_or_default().to_owned();
        match other.iter_mut().find(|(named, _)| *named == source) {
            Some((_, count)) => *count += 1,
            None => other.push((source, 1)),
        }
    }
    other.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let owned: Vec<Value> = owned
        .into_iter()
        .map(|(resource, task, events)| {
            let request_text = request_text(&resource, &events);
            let follow_up = follow_up(&task, &resource, request_text.as_deref());
            json!({
                "resource": resource, "task": task, "events": events,
                "follow_up": follow_up, "request_text": request_text,
            })
        })
        .collect();
    let other: Vec<Value> = other
        .into_iter()
        .map(|(source, events)| json!({ "source": source, "events": events }))
        .collect();
    let mut unheard: Vec<(Value, bool, Vec<Value>)> = Vec::new();
    for (task, asking, event) in unheard_events(db, since, None, now)? {
        match unheard
            .iter_mut()
            .find(|(named, _, _)| named["id"] == task["id"])
        {
            Some((_, _, events)) => events.push(event),
            None => unheard.push((task, asking, vec![event])),
        }
    }
    let unheard: Vec<Value> = unheard
        .into_iter()
        .map(|(task, asking, events)| {
            let state = task["state"].as_str().unwrap_or_default();
            // A task at a step a person decides shows its events on that step's ask.
            let say_text =
                (["asleep", "blocked"].contains(&state) && !asking).then_some(UNHEARD_SAY);
            let request_text = (state == "done")
                .then(|| request_text(task["key"].as_str().unwrap_or_default(), &events))
                .flatten();
            let follow_up = unheard_follow_up(&task, say_text, request_text.as_deref());
            json!({
                "task": task, "events": events, "follow_up": follow_up,
                "say_text": say_text, "request_text": request_text,
            })
        })
        .collect();
    Ok(json!({
        "unrouted": { "owned": owned, "dropped": dropped, "other": other, "unheard": unheard },
        "outsider": outsider_events(db, since, None)?,
    }))
}

/// How long a kept event waits for an agent before `unheard_events` lists it: a few polls, so a
/// task about to start or wake is not listed.
const UNHEARD_AFTER: jiff::SignedDuration = jiff::SignedDuration::from_mins(5);

/// Each event after `since`, and within `window` (from, to) when given, newest first, that a task
/// that is not running kept, itself or through a subscription, that no prompt carries and no wait took, written more than
/// `UNHEARD_AFTER` before `now` by someone other than the agent, with its task. Only what people
/// say, edit and close counts: checks and pushes stay with the checks gate, and an item a decision
/// model settled waits for the task's next prompt by design. Each comes with whether
/// its task waits on a step's ask.
fn unheard_events(
    db: &Connection,
    since: i64,
    window: Option<(&str, &str)>,
    now: Timestamp,
) -> rusqlite::Result<Vec<(Value, bool, Value)>> {
    let kinds = state::OWN_KEY
        .iter()
        .chain([&priory_intake::request::REQUESTED])
        .collect::<Vec<_>>();
    let kinds = serde_json::to_string(&kinds).expect("kinds serialize");
    let before = (now - UNHEARD_AFTER).to_string();
    let (from, to) = window.unzip();
    let mut statement = db.prepare(
        "WITH kept (seq, task) AS (
           SELECT seq, task FROM inbox WHERE outcome = 'kept' AND outbox IS NULL AND seq > ?1
           UNION ALL SELECT seq, task FROM subscription_deliveries
             WHERE outcome = 'kept' AND outbox IS NULL AND seq > ?1)
         SELECT inbox.seq, inbox.type, inbox.subject, inbox.time, inbox.data,
           tasks.id, tasks.key, tasks.state, tasks.workflow,
           EXISTS (SELECT 1 FROM asks WHERE asks.task = tasks.id AND kind = 'step'
             AND answer IS NULL AND withdrawn IS NULL)
         FROM kept JOIN inbox ON inbox.seq = kept.seq JOIN tasks ON tasks.id = kept.task
         WHERE tasks.state != 'running'
           AND inbox.seq > ?1
           AND (?2 IS NULL OR julianday(inbox.time) BETWEEN julianday(?2) AND julianday(?3))
           AND inbox.type IN (SELECT value FROM json_each(?4))
           AND julianday(inbox.time) <= julianday(?5)
           AND coalesce(json_extract(inbox.data, '$.agent'), 0) != 1
           AND coalesce(json_extract(inbox.data, '$.decided.class'), '') != 'nothing-to-do'
           AND inbox.seq NOT IN (SELECT inbox FROM waits WHERE task = kept.task
             AND inbox IS NOT NULL)
         ORDER BY inbox.seq DESC",
    )?;
    let mut rows = statement.query(params![since, from, to, kinds, before])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        let (_, event) = event_json(
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            &row.get::<_, String>(4)?,
        );
        let task = json!({
            "id": row.get::<_, i64>(5)?, "key": row.get::<_, String>(6)?,
            "state": row.get::<_, String>(7)?, "workflow": row.get::<_, String>(8)?,
        });
        events.push((task, row.get(9)?, event));
    }
    Ok(events)
}

/// What `priory say` tells an asleep or blocked task that kept unheard events.
const UNHEARD_SAY: &str = "Read the events that came while you slept.";

/// The command that gets a task's unheard events to an agent: `say` with `say_text`, which wakes an
/// asleep task and reaches a blocked one when it resumes; for an ended task, what an unrouted event
/// of it would get. None for a task whose next run reads them anyway.
fn unheard_follow_up(
    task: &Value,
    say_text: Option<&str>,
    request_text: Option<&str>,
) -> Option<String> {
    if let Some(text) = say_text {
        return Some(format!("priory say {} {}", task["id"], quoted(text)));
    }
    match task["state"].as_str().unwrap_or_default() {
        "done" | "failed" | "dropped" => {
            follow_up(task, task["key"].as_str().unwrap_or_default(), request_text)
        }
        _ => None,
    }
}

/// Each comment or review after `since`, and within `window` (from, to) when given, from someone
/// outside the repository, newest first, with who wrote it.
fn outsider_events(
    db: &Connection,
    since: i64,
    window: Option<(&str, &str)>,
) -> rusqlite::Result<Value> {
    let (from, to) = window.unzip();
    rows(
        db,
        "SELECT seq, type, subject, time, json_extract(data, '$.actor') AS actor FROM inbox
         WHERE outcome = 'outsider' AND seq > ?1
           AND (?2 IS NULL OR julianday(time) BETWEEN julianday(?2) AND julianday(?3))
         ORDER BY seq DESC",
        params![since, from, to],
    )
}

/// The sequence number before the first inbox row dated from an hour before `from`, found through
/// `inbox_by_day`, so a count of the rows since `from` reads only the end of the inbox. Rows are not
/// in time order. The hour covers a time whose text sorts apart from its instant, as the dropped
/// count compares text.
fn before_day(db: &Connection, from: &str) -> rusqlite::Result<i64> {
    db.query_row(BEFORE_DAY, [from], |row| row.get(0))
}

/// [`before_day`]'s query. Without the hint, `min(seq)` walks the rows in seq order from the oldest.
pub(crate) const BEFORE_DAY: &str =
    "SELECT coalesce(min(seq), (SELECT coalesce(max(seq), 0) FROM inbox) + 1) - 1
     FROM inbox INDEXED BY inbox_by_day WHERE julianday(time) >= julianday(?1) - 1.0 / 24";

/// The newest task that owned or subscribed to `resource`, in any state.
fn owner(db: &Connection, resource: &str) -> rusqlite::Result<Option<Value>> {
    db.query_row(
        "SELECT id, key, state, workflow FROM tasks
         WHERE id = (SELECT max(task) FROM owned WHERE resource = ?1)",
        [resource],
        |row| {
            Ok(json!({
                "id": row.get::<_, i64>(0)?, "key": row.get::<_, String>(1)?,
                "state": row.get::<_, String>(2)?, "workflow": row.get::<_, String>(3)?,
            }))
        },
    )
    .optional()
}

/// The command that routes `resource`'s next event, given its owner: revive a failed or dropped
/// one, add a task of the same workflow whose text keys it by `resource` after a done one, else
/// subscribe the active one. None after a done task when no URL can key a new task by it.
fn follow_up(task: &Value, resource: &str, request_text: Option<&str>) -> Option<String> {
    let id = &task["id"];
    match task["state"].as_str().unwrap_or_default() {
        "failed" | "dropped" => Some(format!("priory revive {id}")),
        "done" => request_text.map(|text| {
            let workflow = task["workflow"].as_str().unwrap_or_default();
            format!(
                "priory add --workflow {} {}",
                quoted(workflow),
                quoted(text)
            )
        }),
        _ => Some(format!("priory subscribe {id} {}", quoted(resource))),
    }
}

/// The text of a new task whose key is `resource`: a GitHub or Linear URL, which `priory add`
/// turns into that key, and the newest event's number, so each follow-up is a new request.
fn request_text(resource: &str, events: &[Value]) -> Option<String> {
    let url = match resource.split_once(':')? {
        ("github", pull) => {
            let (repo, number) = pull.rsplit_once('#')?;
            format!("https://github.com/{repo}/issues/{number}")
        }
        ("linear", _) => events
            .iter()
            .find_map(|event| {
                event["url"]
                    .as_str()
                    .filter(|url| url.starts_with("https://linear.app/"))
            })?
            .to_owned(),
        _ => return None,
    };
    Some(format!(
        "Follow up on {url} after event {}",
        events.first()?["seq"]
    ))
}

/// `text` as one shell word: as it is when it holds only safe characters, else single-quoted.
fn quoted(text: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "-_./:#@,+=%".contains(c);
    if !text.is_empty() && !text.starts_with('#') && text.chars().all(safe) {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

const UNROUTED: &str = "SELECT seq, type, subject, time, data FROM inbox
     WHERE task IS NULL AND outcome = 'ignored' AND seq > ?1
       AND (?2 IS NULL OR julianday(time) BETWEEN julianday(?2) AND julianday(?3))
       AND NOT EXISTS (SELECT 1 FROM tasks WHERE tasks.source = inbox.id)
     ORDER BY seq DESC";

/// Each unrouted event after `since`, and within `window` (from, to) when given, newest first,
/// with the first resource it names. An event that names no resource is left out: no task could
/// own it.
fn unrouted_events(
    db: &Connection,
    since: i64,
    window: Option<(&str, &str)>,
) -> rusqlite::Result<Vec<(String, Value)>> {
    let mut statement = db.prepare(UNROUTED)?;
    let (from, to) = window.unzip();
    let mut rows = statement.query(params![since, from, to])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        let data: String = row.get(4)?;
        let (resource, event) =
            event_json(row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, &data);
        let Some(resource) = resource else {
            continue;
        };
        events.push((resource, event));
    }
    Ok(events)
}

/// The first resource of each event [`unrouted_events`] lists, without the rest of the event.
fn unrouted_resources(
    db: &Connection,
    since: i64,
    window: (&str, &str),
) -> rusqlite::Result<Vec<String>> {
    let mut statement = db.prepare(UNROUTED)?;
    let mut rows = statement.query(params![since, window.0, window.1])?;
    let mut resources = Vec::new();
    while let Some(row) = rows.next()? {
        let message = message(
            &row.get::<_, String>(1)?,
            row.get(2)?,
            &row.get::<_, String>(4)?,
        );
        resources.extend(crate::route::resources(&message).into_iter().next());
    }
    Ok(resources)
}

/// Each request a trigger's `pre` script dropped after `since`, newest first, with its source event,
/// unless a task has its key since. A view entry is judged once, so nothing else lists it.
fn dropped_requests(db: &Connection, since: i64) -> rusqlite::Result<Vec<Value>> {
    let mut statement = db.prepare(
        "SELECT dropped.seq, dropped.time, dropped.data,
           source.seq, source.type, source.subject, source.time, source.data
         FROM inbox AS dropped
         LEFT JOIN inbox AS source ON source.id = json_extract(dropped.data, '$.source')
         WHERE dropped.type = ?1 AND dropped.seq > ?2
           AND NOT EXISTS (SELECT 1 FROM tasks WHERE tasks.key = json_extract(dropped.data, '$.key'))
         ORDER BY dropped.seq DESC",
    )?;
    let mut rows = statement.query(params![priory_intake::pre::DROPPED, since])?;
    let mut dropped = Vec::new();
    while let Some(row) = rows.next()? {
        let data: Value = serde_json::from_str(&row.get::<_, String>(2)?).unwrap_or(Value::Null);
        let event = match row.get::<_, Option<i64>>(3)? {
            Some(seq) => {
                let data: String = row.get(7)?;
                event_json(seq, row.get(4)?, row.get(5)?, row.get(6)?, &data).1
            }
            None => Value::Null,
        };
        dropped.push(json!({
            "seq": row.get::<_, i64>(0)?, "time": row.get::<_, String>(1)?,
            "trigger": data["trigger"], "script": data["script"], "reason": data["reason"],
            "failed": data["failed"], "key": data["key"], "event": event,
        }));
    }
    Ok(dropped)
}

/// An inbox entry as the unrouted listing shows it, with the first resource it names.
fn event_json(
    seq: i64,
    kind: String,
    subject: Option<String>,
    time: String,
    data: &str,
) -> (Option<String>, Value) {
    let message = message(&kind, subject.clone(), data);
    let resource = crate::route::resources(&message).into_iter().next();
    let said = ["body", "text", "title"]
        .iter()
        .find_map(|field| message.data[field].as_str())
        .and_then(|text| text.lines().find(|line| !line.trim().is_empty()))
        .map(str::to_owned)
        .or_else(|| checked(&kind, &message.data));
    let event = json!({
        "seq": seq, "type": kind, "subject": subject,
        "time": time, "line": said, "url": message.data["url"].as_str(),
    });
    (resource, event)
}

/// An inbox entry as routing reads it.
fn message(kind: &str, subject: Option<String>, data: &str) -> herdr_bus::Message {
    let mut message =
        herdr_bus::Message::new(kind, serde_json::from_str(data).unwrap_or(Value::Null));
    message.subject = subject;
    message
}

/// A check run's name and conclusion, `test (ubuntu) failure`, as the line of its event.
fn checked(kind: &str, data: &Value) -> Option<String> {
    let name = data["name"].as_str().filter(|_| kind == CHECKED)?;
    Some(format!("{name} {}", data["conclusion"].as_str()?))
}

/// Every task in start order but parked ones, or every task with `all`, or the tasks of one lane,
/// of one grade, or both, that carry every label of `labels`, as `tasks`, with the person's
/// `last_visit`.
pub fn tasks(
    db: &Connection,
    lane: Option<&str>,
    grade: Option<&str>,
    labels: &[(String, String)],
    all: bool,
) -> rusqlite::Result<Value> {
    let mut tasks = tasks_since(db, lane, grade, None, all)?;
    if let (None, None, Some(list)) = (lane, grade, tasks.as_array_mut()) {
        list.extend(crate::person_claims::task_rows(db)?);
    }
    if let Some(list) = tasks.as_array_mut() {
        list.retain(|task| {
            labels
                .iter()
                .all(|(key, value)| task["labels"][key].as_str() == Some(value))
        });
    }
    Ok(json!({ "tasks": tasks, "last_visit": visit(db, ME)? }))
}

/// The tasks still going and those that ended since `since`, or every task without it, in start
/// order, as `tasks`, with the number of tasks left out as `older` and the person's `last_visit`.
pub fn recent_tasks(db: &Connection, since: Option<&str>) -> rusqlite::Result<Value> {
    let older: i64 = db.query_row(
        "SELECT count(*) FROM tasks WHERE state IN ('done', 'failed', 'dropped') AND changed < ?1",
        [since],
        |row| row.get(0),
    )?;
    Ok(json!({
        "tasks": tasks_since(db, None, None, since, false)?,
        "older": older,
        "last_visit": visit(db, ME)?,
    }))
}

/// When `person` last looked at the desk, if they did.
fn visit(db: &Connection, person: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT seen FROM visits WHERE person = ?1",
        [person],
        |row| row.get(0),
    )
    .optional()
}

/// The time of each task's newest change since `person` last looked, and since they opened the
/// task: a new task, step or state, an event routed to it or a new ask. None without a visit.
fn changes(db: &Connection, person: &str) -> rusqlite::Result<BTreeMap<i64, String>> {
    db.prepare_cached(
        "WITH visit AS (SELECT julianday(seen) AS at FROM visits WHERE person = ?1),
         changes (task, time) AS (
           SELECT task, touched FROM task_touches WHERE julianday(touched) >= (SELECT at FROM visit)
           UNION ALL SELECT task, time FROM inbox
             WHERE task IS NOT NULL AND outcome IS NOT 'ignored'
               AND julianday(time) >= (SELECT at FROM visit)
           UNION ALL SELECT task, created FROM asks
             WHERE task IS NOT NULL AND julianday(created) >= (SELECT at FROM visit))
         SELECT task, time, max(julianday(time)) FROM changes
         WHERE julianday(time) >= coalesce((SELECT julianday(seen) FROM task_visits
           WHERE person = ?1 AND task_visits.task = changes.task), 0)
         GROUP BY task",
    )?
    .query_map([person], |row| Ok((row.get(0)?, row.get(1)?)))?
    .collect()
}

/// The runs live or started since `since`, or every run without it, newest first, each with its
/// task, its result's outcome and the model and tokens its `factory.step.ended` event recorded,
/// as `runs`, with the number of runs left out as `older`. Another runner's live run shows only
/// while it is in `runners`, when given, and its lease holds.
pub fn recent_runs(
    db: &Connection,
    since: Option<&str>,
    runners: Option<&[String]>,
) -> rusqlite::Result<Value> {
    let older: i64 = db.query_row(
        "SELECT (SELECT count(*) FROM runs WHERE ended IS NOT NULL AND started < ?1)
           + (SELECT count(*) FROM remote_runs WHERE ended IS NOT NULL
               AND runner IS NOT (SELECT name FROM runner) AND julianday(started) < julianday(?1))",
        [since],
        |row| row.get(0),
    )?;
    let mut runs = rows(
        db,
        "WITH ended AS MATERIALIZED (SELECT json_extract(event, '$.data.run') AS run, max(seq),
           json_extract(event, '$.data.model') AS model, json_extract(event, '$.data.tokens') AS tokens
           FROM trace WHERE type = 'factory.step.ended' AND (?1 IS NULL OR time >= ?1) GROUP BY 1)
         SELECT runs.id AS run, runs.task, tasks.key, runs.step, runs.agent, runs.started,
           runs.ended, runs.ended_as AS end, results.outcome, ended.model, ended.tokens,
           json_object('cpu_usec', usage.cpu_usec, 'user_usec', usage.user_usec,
             'system_usec', usage.system_usec, 'memory_peak', usage.memory_peak,
             'io_read', usage.io_read, 'io_write', usage.io_write, 'disk', usage.disk) AS usage
         FROM runs JOIN tasks ON tasks.id = runs.task
         LEFT JOIN results ON results.run = runs.id
         LEFT JOIN run_usage AS usage ON usage.run = runs.id
         LEFT JOIN ended ON ended.run = CAST(runs.id AS TEXT)
         WHERE ?1 IS NULL OR runs.ended IS NULL OR runs.started >= ?1
         ORDER BY runs.id DESC",
        [since],
    )?;
    let runs = runs.as_array_mut().expect("rows are an array");
    for run in runs.iter_mut() {
        parse_run(run);
    }
    // Another runner's runs come from its posts, newest first among this runner's.
    runs.extend(crate::runners::remote_runs(db, since, runners)?);
    runs.sort_by(|a, b| {
        let started = |run: &Value| run["started"].as_str().unwrap_or_default().to_owned();
        started(b).cmp(&started(a))
    });
    Ok(json!({ "runs": runs, "older": older }))
}

/// The live runs only, newest first, as `runs`, in the shape of [`recent_runs`]. It skips the trace,
/// so a live run's model and tokens are null, as they are until its step ends. Another runner's
/// live run shows only while it is in `runners`, when given, and its lease holds.
pub fn live_runs(db: &Connection, runners: Option<&[String]>) -> rusqlite::Result<Value> {
    // No run started after this time, so only the live runs pass the `since` filter.
    const NONE_SINCE: &str = "9999-12-31T00:00:00Z";
    let mut runs = rows(
        db,
        "SELECT runs.id AS run, runs.task, tasks.key, runs.step, runs.agent, runs.started,
           runs.ended, runs.ended_as AS end, NULL AS outcome, NULL AS model, NULL AS tokens,
           NULL AS usage
         FROM runs JOIN tasks ON tasks.id = runs.task WHERE runs.ended IS NULL
         ORDER BY runs.id DESC",
        [],
    )?;
    let runs = runs.as_array_mut().expect("rows are an array");
    runs.extend(crate::runners::remote_runs(db, Some(NONE_SINCE), runners)?);
    runs.sort_by(|a, b| {
        let started = |run: &Value| run["started"].as_str().unwrap_or_default().to_owned();
        started(b).cmp(&started(a))
    });
    Ok(json!({ "runs": runs }))
}

/// Turns a run's `tokens` and `usage` from their JSON text into values.
fn parse_run(run: &mut Value) {
    for key in ["tokens", "usage"] {
        if let Some(text) = run[key].as_str() {
            run[key] = serde_json::from_str(text).unwrap_or(Value::Null);
        }
    }
}

/// What a task's runs used in all: CPU and IO summed, the highest memory peak, and the disk of the
/// last run that measured it, since every run of a task shares its worktree. A value no run
/// measured is null.
fn usage_total(runs: &Value) -> Value {
    let runs = runs.as_array().map(Vec::as_slice).unwrap_or_default();
    let values = |key: &'static str| {
        runs.iter()
            .filter_map(move |run| run["usage"][key].as_u64())
    };
    let sum = |key: &'static str| values(key).reduce(u64::saturating_add);
    json!({
        "cpu_usec": sum("cpu_usec"),
        "user_usec": sum("user_usec"),
        "system_usec": sum("system_usec"),
        "memory_peak": values("memory_peak").max(),
        "io_read": sum("io_read"),
        "io_write": sum("io_write"),
        "disk": values("disk").next_back(),
    })
}

fn tasks_since(
    db: &Connection,
    lane: Option<&str>,
    grade: Option<&str>,
    since: Option<&str>,
    all: bool,
) -> rusqlite::Result<Value> {
    let query = format!(
        "{} SELECT id, key, workflow, step, state, band, lane, reason, queue.place AS position,
           generation, retired, tldr, changed AS since, grade, grade_reason, progress, {CONDITIONS},
           {TITLE}, batch, added_by, coalesce(labels, '{{}}') AS labels
         FROM tasks LEFT JOIN queue USING (id)
         WHERE (?1 IS NULL OR lane = ?1) AND (?2 IS NULL OR grade = ?2)
           AND (?3 IS NULL OR state NOT IN ('done', 'failed', 'dropped') OR changed >= ?3)
           AND (?4 OR {UNPARKED})
         ORDER BY {}",
        places(),
        state::START_ORDER
    );
    let mut tasks = rows(db, &query, params![lane, grade, since, all])?;
    for task in tasks.as_array_mut().expect("rows are an array") {
        parse_json(task);
        let id = task["id"].as_i64().expect("a task has an id");
        task["stack"] = crate::stack::json(db, id)?;
        task["relations"] = crate::relate::json(db, id)?;
    }
    // Another runner's task carries no lane or grade of its own, so a filter keeps this runner's.
    if lane.is_none() && grade.is_none() {
        crate::runners::with_remote_tasks(db, &mut tasks, since)?;
    }
    // Another runner's task has no id here, so it gets a null `changed`.
    mark_changed(db, &mut tasks, "id")?;
    Ok(tasks)
}

/// `progress`, `conditions` and `waits` as the JSON they are stored or read as.
/// The active tasks that hold pull request `number` of `repo`, each with how it holds it: `key`,
/// `stack`, `wait`, `subscription`, `review`, or else `owns`, the ownership routing reads. Those
/// that own its branch, by key or stack, come first, then by id. With none, the done tasks that
/// hold it and that `say` reopens, newest first. `repo` matches in any case, as GitHub's owner and
/// repository names do.
pub fn holding(db: &Connection, repo: &str, number: u64) -> rusqlite::Result<Value> {
    let mut tasks = rows(
        db,
        &holders(
            "state NOT IN ('done', 'failed', 'dropped')",
            "min(rank) > 1, id",
        ),
        params![
            format!("github:{repo}#{number}"),
            format!("github:{repo}:pulls/{number}:review:*")
        ],
    )?;
    if tasks.as_array().is_some_and(Vec::is_empty) {
        tasks = done_holding(db, repo, number)?;
    }
    for task in tasks.as_array_mut().expect("rows are an array") {
        let holds = task["holds"].as_str().unwrap_or("[]");
        task["holds"] = serde_json::from_str(holds).unwrap_or(Value::Null);
    }
    Ok(tasks)
}

/// The done tasks that hold the open pull request `number` of `repo` and that `say` reopens.
fn done_holding(db: &Connection, repo: &str, number: u64) -> rusqlite::Result<Value> {
    let resource = format!("github:{repo}#{number}");
    let done = rows(
        db,
        &holders(
            "state = 'done' AND held.task NOT IN (SELECT task FROM named WHERE how = 'review')",
            "min(rank) > 1, id DESC",
        ),
        params![resource, format!("github:{repo}:pulls/{number}:review:*")],
    )?;
    let done = done.as_array().cloned().unwrap_or_default();
    let mut reopen = Vec::new();
    for task in done {
        let id = task["id"].as_i64().expect("a task has an id");
        if crate::tools::says_reopens(db, id, None, Some(&resource))?.is_ok() {
            reopen.push(task);
        }
    }
    Ok(Value::Array(reopen))
}

/// The query of the tasks in `state` that hold a pull request, in `order`.
fn holders(state: &str, order: &str) -> String {
    format!(
        "WITH named (task, how, rank) AS (
           SELECT id, 'key', 0 FROM tasks WHERE key = ?1 COLLATE NOCASE
           UNION ALL SELECT task, 'stack', 1 FROM pull_requests WHERE resource = ?1 COLLATE NOCASE
           UNION ALL SELECT DISTINCT task, 'wait', 2 FROM waits WHERE resource = ?1 COLLATE NOCASE
           UNION ALL SELECT task, 'subscription', 3 FROM subscriptions
             WHERE resource = ?1 COLLATE NOCASE
           UNION ALL SELECT id, 'review', 4 FROM tasks WHERE lower(key) GLOB lower(?2)
         ),
         held (task, how, rank) AS (
           SELECT * FROM named
           UNION ALL SELECT task, 'owns', 5 FROM owns
             WHERE resource = ?1 COLLATE NOCASE AND task NOT IN (SELECT task FROM named)
         )
         SELECT id, key, workflow, step, state, json_group_array(how) AS holds
         FROM (SELECT * FROM held ORDER BY rank) AS held JOIN tasks ON tasks.id = held.task
         WHERE {state}
         GROUP BY id ORDER BY {order}"
    )
}

fn parse_json(task: &mut Value) {
    for field in [
        "progress",
        "conditions",
        "waits",
        "stops",
        "protected",
        "labels",
    ] {
        if let Some(text) = task[field].as_str() {
            task[field] = serde_json::from_str(text).unwrap_or(Value::Null);
        }
    }
}

/// An ask's risk values in the order the Risk facet shows them; `none` picks an ask with no risk.
pub const RISKS: [&str; 8] = [
    "irreversible",
    "high",
    "medium",
    "low",
    "red",
    "yellow",
    "green",
    "none",
];

/// Refuses `risk` with `RISKS` when it is not one of them.
pub fn check_risk(risk: &str) -> Result<(), String> {
    if RISKS.contains(&risk) {
        return Ok(());
    }
    Err(format!("risk `{risk}` is not one of {}", RISKS.join(", ")))
}

/// Every ask with its state, its task's band and its risk, oldest first, or the asks of tasks in
/// one of `bands` with one of `risks`, beside the factory's bands highest first.
pub fn asks(db: &Connection, bands: &[&str], risks: &[&str]) -> rusqlite::Result<Value> {
    let asks = asks_in(db, bands, risks, None)?;
    let bands = state::band_names(db)?;
    Ok(json!({ "asks": asks, "bands": bands, "last_visit": visit(db, ME)? }))
}

/// As `asks`, with only the open asks and those closed since `since` when it is given, and the
/// number of answered and withdrawn asks left out as `older`. A withdrawn ask counts as closed
/// when it was withdrawn, or when it was asked if it was withdrawn before schema 71 kept the time.
pub fn recent_asks(
    db: &Connection,
    bands: &[&str],
    risks: &[&str],
    since: Option<&str>,
) -> rusqlite::Result<Value> {
    let (answered, withdrawn) = if risks.is_empty() {
        db.query_row(
            "SELECT count(*) FILTER (WHERE asks.withdrawn IS NULL),
               count(*) FILTER (WHERE asks.withdrawn IS NOT NULL)
             FROM asks LEFT JOIN tasks ON tasks.id = asks.task
             WHERE (asks.answer IS NOT NULL OR asks.withdrawn IS NOT NULL)
               AND coalesce(asks.answered, asks.withdrawn_at, asks.created) < ?1
               AND (?2 = '[]' OR tasks.band IN (SELECT value FROM json_each(?2)))",
            params![since, json!(bands).to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
    } else if let Some(since) = since {
        // An ask's risk is computed per row, so the older asks of a risk are counted from the rows.
        let all = asks_in(db, bands, risks, None)?;
        let older = |state: &str| {
            all.as_array()
                .into_iter()
                .flatten()
                .filter(|ask| {
                    let closed = ask["answered_at"].as_str();
                    let closed = closed
                        .or(ask["withdrawn_at"].as_str())
                        .or(ask["since"].as_str());
                    ask["state"] == state && closed.is_some_and(|closed| closed < since)
                })
                .count() as i64
        };
        (older("answered"), older("withdrawn"))
    } else {
        (0, 0)
    };
    Ok(json!({
        "asks": asks_in(db, bands, risks, since)?,
        "bands": state::band_names(db)?,
        "older": { "answered": answered, "withdrawn": withdrawn },
        "last_visit": visit(db, ME)?,
    }))
}

/// Sets `changed` on each row whose task, named by its `key` field, changed since the visit.
fn mark_changed(db: &Connection, rows: &mut Value, key: &str) -> rusqlite::Result<()> {
    let changes = changes(db, ME)?;
    for row in rows.as_array_mut().into_iter().flatten() {
        let time = row[key].as_i64().and_then(|task| changes.get(&task));
        row["changed"] = time.map_or(Value::Null, |time| time.as_str().into());
    }
    Ok(())
}

fn asks_in(
    db: &Connection,
    bands: &[&str],
    risks: &[&str],
    since: Option<&str>,
) -> rusqlite::Result<Value> {
    let mut asks = asks_of(db, None, None, since)?;
    // Another runner's ask names that runner's task, so only this runner's asks are marked.
    mark_changed(db, &mut asks, "task")?;
    let local = asks.as_array().map_or(0, Vec::len);
    crate::runners::with_remote_asks(db, &mut asks, since)?;
    for ask in asks.as_array_mut().into_iter().flatten().skip(local) {
        ask["changed"] = Value::Null;
    }
    if let (Some(asks), false) = (asks.as_array_mut(), bands.is_empty()) {
        asks.retain(|ask| {
            ask["band"]
                .as_str()
                .is_some_and(|band| bands.contains(&band))
        });
    }
    if let (Some(asks), false) = (asks.as_array_mut(), risks.is_empty()) {
        asks.retain(|ask| {
            let risk = ask["risk"].as_array().expect("every ask carries its risk");
            risk.iter()
                .filter_map(Value::as_str)
                .chain(risk.is_empty().then_some("none"))
                .any(|value| risks.contains(&value))
        });
    }
    Ok(asks)
}

/// Ask `id` as `asks` lists it to the person, with `changed`, if there is one.
pub fn listed_ask(db: &Connection, id: i64) -> rusqlite::Result<Option<Value>> {
    let mut asks = asks_of(db, None, Some(id), None)?;
    mark_changed(db, &mut asks, "task")?;
    Ok(asks.as_array().and_then(|asks| asks.first()).cloned())
}

/// Ask `id` as `asks` lists it, if there is one.
pub fn ask(db: &Connection, id: i64) -> rusqlite::Result<Option<Value>> {
    let asks = asks_of(db, None, Some(id), None)?;
    Ok(asks.as_array().and_then(|asks| asks.first()).cloned())
}

fn asks_of(
    db: &Connection,
    task: Option<i64>,
    id: Option<i64>,
    since: Option<&str>,
) -> rusqlite::Result<Value> {
    let mut asks = rows(db, &asks_query(), params![task, id, since])?;
    for ask in asks.as_array_mut().into_iter().flatten() {
        if let Some(options) = ask["options"].as_str() {
            ask["options"] = serde_json::from_str(options).unwrap_or(Value::Null);
        }
        for field in ["delivery", "ran", "revisions", "refused", "merge_risk"] {
            if let Some(text) = ask[field].as_str() {
                ask[field] = serde_json::from_str(text).unwrap_or(Value::Null);
            }
        }
        // An agent's command is an object; an outside ask's stays the string it sent.
        let agents = ask["task"].is_i64();
        if let Some(Ok(command)) = ask["command"]
            .as_str()
            .filter(|_| agents)
            .map(serde_json::from_str)
        {
            ask["command"] = command;
        }
        ask["links"] = crate::links::listed(ask["links"].as_str().map(str::to_owned));
        parse_back_early(ask);
        let object = ask.as_object_mut().expect("rows are objects");
        let irreversible = object
            .remove("irreversible")
            .and_then(|value| value.as_i64())
            == Some(1);
        let risk: Vec<Value> = irreversible
            .then(|| json!("irreversible"))
            .into_iter()
            .chain(object["merge_risk"].get("verdict").cloned())
            .chain(object.remove("grade").filter(Value::is_string))
            .collect();
        object.insert("risk".to_owned(), risk.into());
        let dismissable = object["dismissable"].as_i64() == Some(1);
        object.insert("dismissable".to_owned(), dismissable.into());
        let takes_text = object["takes_text"].as_i64() == Some(1);
        object.insert("takes_text".to_owned(), takes_text.into());
        let approves_plan = object["approves_plan"].as_i64() == Some(1);
        object.insert("approves_plan".to_owned(), approves_plan.into());
        let review = object["review"].as_i64() == Some(1);
        object.insert("review".to_owned(), review.into());
        let redirected = object["redirected"].as_i64() == Some(1);
        object.insert("redirected".to_owned(), redirected.into());
        let audit = object["audit"].as_i64() == Some(1);
        object.insert("audit".to_owned(), audit.into());
    }
    if let Some(asks) = asks.as_array_mut() {
        risk_estimates(db, asks);
    }
    Ok(asks)
}

/// The factory's bands highest first, its requestable and opted-out workflows (`null` without the factory), its `[request]` workflow, the waiting tasks in start order, then the held ones with
/// their hold, the live runs, and the tasks that ended in the last day, each with its title, and up next: the next three runs, with `schedules`' firings.
/// `lanes` gives each capped lane's running count, cap in force and window. Another runner's live run
/// shows only while it is in `runners`, when given, and its lease holds.
pub fn queue(
    db: &Connection,
    schedules: &[(String, Trigger)],
    offered: Option<(&[String], &[String])>,
    default_workflow: Option<&str>,
    lanes: &BTreeMap<String, Lane>,
    runners: Option<&[String]>,
    now: Timestamp,
) -> rusqlite::Result<Value> {
    let waiting = format!(
        "{} SELECT position, band_position, id, key, title, workflow, step, state, band, aged, lane,
           reason, since, conditions, stops, protected FROM (
           SELECT 0 AS part, queue.place AS position, queue.band_place AS band_position, id, key,
             {TITLE}, workflow, step, state, band, {aged} AS aged, lane, reason, changed AS since,
             NULL AS conditions,
             (SELECT json_group_array(runs.task) FROM runs
               WHERE runs.preempted_for = tasks.id AND runs.ended IS NULL) AS stops,
             coalesce(tasks.protected, '[]') AS protected,
             queue.place AS sort
           FROM tasks JOIN queue USING (id)
           UNION ALL
           SELECT 1, NULL, NULL, tasks.id, key, {TITLE}, workflow, step, state, band, NULL, lane,
             tasks.reason,
             changed, {CONDITIONS}, '[]', '[]',
             (SELECT min(id) FROM holds WHERE holds.task = tasks.id AND holds.released IS NULL)
           FROM tasks WHERE tasks.state = 'held' AND {UNPARKED}
         ) ORDER BY part, sort",
        places(),
        aged = state::AGED_BAND
    );
    let mut waiting = rows(db, &waiting, [])?;
    waiting
        .as_array_mut()
        .expect("rows are an array")
        .iter_mut()
        .for_each(parse_json);
    let up_next = up_next(db, &waiting, schedules, now)?;
    // Another runner's tasks, by the state its held messages said, after this runner's own.
    let remote = |states: &[&str], since: Option<&str>| {
        crate::runners::remote_tasks_in(db, states, since).map(Value::from)
    };
    append(&mut waiting, remote(&["queued", "ready", "held"], None)?);
    let mut asleep = asleep(db)?;
    append(&mut asleep, remote(&["asleep"], None)?);
    let mut running = rows(
        db,
        &format!(
            "SELECT runs.id AS run, runs.task, tasks.key, {TITLE}, tasks.band, runs.step,
               runs.agent, ?1 AS runner, runs.started
             FROM runs JOIN tasks ON tasks.id = runs.task WHERE runs.ended IS NULL
             ORDER BY runs.id"
        ),
        [crate::runners::me(db)?],
    )?;
    // Another runner's run takes its band from the task its held messages said runs.
    let bands = crate::runners::remote_tasks_in(db, &["running"], None)?
        .into_iter()
        .map(|task| {
            (
                format!("{}:{}", task["runner"], task["key"]),
                task["band"].clone(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let live = crate::runners::remote_runs(db, None, runners)?
        .into_iter()
        .filter(|run| run["ended"].is_null())
        .map(|run| {
            let band = bands.get(&format!("{}:{}", run["runner"], run["key"]));
            json!({ "run": run["run"], "runner": run["runner"], "task": null, "key": run["key"],
                "title": run["title"], "band": band, "step": run["step"], "agent": run["agent"],
                "started": run["started"] })
        })
        .collect::<Vec<_>>();
    append(&mut running, Value::from(live));
    // A task can run or block with no live run, at a script or gate step, so count tasks by state.
    let busy = |state: &str| -> rusqlite::Result<usize> {
        let own: i64 = db.query_row(
            "SELECT count(*) FROM tasks WHERE state = ?1",
            [state],
            |row| row.get(0),
        )?;
        Ok(own as usize + crate::runners::remote_tasks_in(db, &[state], None)?.len())
    };
    let busy = json!({ "running": busy("running")?, "blocked": busy("blocked")? });
    let mut ended = rows(
        db,
        &format!(
            "SELECT id, key, {TITLE}, workflow, step, state, reason, changed AS ended FROM tasks
             WHERE state IN ('done', 'failed', 'dropped')
               AND changed >= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')
             ORDER BY changed DESC, id DESC"
        ),
        [],
    )?;
    // A task's change time is the database clock's, as this runner's own ended tasks are read.
    let day_ago: String = db.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')",
        [],
        |row| row.get(0),
    )?;
    let others =
        crate::runners::remote_tasks_in(db, &["done", "failed", "dropped"], Some(&day_ago))?
            .into_iter()
            .map(|mut task| {
                task["ended"] = task["since"].clone();
                task["reason"] = Value::Null;
                task
            })
            .collect::<Vec<_>>();
    append(&mut ended, Value::from(others));
    if let Some(ended) = ended.as_array_mut() {
        ended.sort_by(|a, b| {
            let at = |task: &Value| task["ended"].as_str().unwrap_or_default().to_owned();
            at(b).cmp(&at(a))
        });
    }
    Ok(json!({
        "bands": state::band_names(db)?,
        "workflows": offered.map(|(requestable, _)| requestable),
        "opted_out": offered.map(|(_, opted_out)| opted_out),
        "default_workflow": default_workflow,
        "up_next": up_next,
        "lanes": capped_lanes(db, lanes, now)?,
        "waiting": waiting,
        "asleep": asleep,
        "running": running,
        "busy": busy,
        "ended": ended,
        "view_only": db.query_row("SELECT EXISTS (SELECT 1 FROM view_only)", [], |row| row.get::<_, bool>(0))?,
        "unheard": unheard(db, runners, now)?,
    }))
}

/// The factory's other runners whose lease lapsed at `now`: this machine does not know their
/// runs or queue. None without `runners` or without a name of its own.
fn unheard(
    db: &Connection,
    runners: Option<&[String]>,
    now: Timestamp,
) -> rusqlite::Result<Vec<String>> {
    let (Some(runners), Some(me)) = (runners, crate::runners::me(db)?) else {
        return Ok(Vec::new());
    };
    let mut unheard = Vec::new();
    for runner in runners.iter().filter(|runner| **runner != me) {
        if crate::runners::lost(db, runner, now)? {
            unheard.push(runner.clone());
        }
    }
    Ok(unheard)
}

/// Adds the rows of `more` after those of `list`, both JSON arrays.
fn append(list: &mut Value, more: Value) {
    if let (Some(list), Value::Array(more)) = (list.as_array_mut(), more) {
        list.extend(more);
    }
}

/// Each lane with a `max_running`: its live runs, the cap in force at `now`, and the cap's
/// window.
fn capped_lanes(
    db: &Connection,
    lanes: &BTreeMap<String, Lane>,
    now: Timestamp,
) -> rusqlite::Result<Value> {
    lanes
        .iter()
        .filter(|(_, lane)| lane.max_running.is_some())
        .map(|(name, lane)| {
            Ok(json!({
                "lane": name,
                "running": state::running_in(db, "lane", name)?,
                "cap": lane.cap(now),
                "max_running": lane.max_running,
                "window": lane.when.as_ref().map(ToString::to_string),
                "max_running_outside": lane.max_running_outside,
            }))
        })
        .collect()
}

/// The asleep tasks, longest asleep first, each with its open waits: what each waits on, as
/// `priory waits` shows it, and since when.
fn asleep(db: &Connection) -> rusqlite::Result<Value> {
    let mut asleep = rows(
        db,
        &format!(
            "SELECT id, key, {TITLE}, workflow, step, band, lane, changed AS since, retired,
               (SELECT json_group_array(json_object('kind', kind, 'on', coalesce(resource, until,
                  'task ' || target, printf('%.1f GB free', bytes / 1073741824.0)),
                  'since', created))
                FROM (SELECT * FROM waits WHERE waits.task = tasks.id AND fired IS NULL
                  AND withdrawn IS NULL ORDER BY id)) AS waits
             FROM tasks WHERE state = 'asleep' ORDER BY changed, id"
        ),
        [],
    )?;
    asleep
        .as_array_mut()
        .expect("rows are an array")
        .iter_mut()
        .for_each(parse_json);
    Ok(asleep)
}

/// The factory's resolved views, as `serve` and `priory views --json` show them.
pub fn views(factory: &Factory) -> Value {
    let abbots: Vec<Value> = factory
        .abbots
        .iter()
        .map(|(id, abbot)| {
            let avatar = abbot
                .value
                .avatar
                .as_ref()
                .map(|_| format!("/api/abbots/{id}/avatar"));
            json!({ "id": id, "name": abbot.value.name, "avatar": avatar })
        })
        .collect();
    json!({ "factory": factory.name, "views": factory.views(), "abbots": abbots })
}

/// The factory's links, as `serve` and `priory links --json` show them.
pub fn links(factory: &Factory) -> Value {
    json!({ "links": factory.links() })
}

/// Gives each irreversible step of `flows` its `risk_estimate` from `risk`, or null when no state
/// was read.
pub fn with_risk_estimates(flows: &mut Value, risk: Option<&crate::risk::Risk>) {
    for step in flows["irreversible"].as_array_mut().into_iter().flatten() {
        step["risk_estimate"] = match (risk, step["workflow"].as_str(), step["step"].as_str()) {
            (Some(risk), Some(workflow), Some(id)) => risk.step_history(workflow, id),
            _ => Value::Null,
        };
    }
}

/// What `priory check --explain --json` prints and `GET /api/flows` serves, before
/// `with_risk_estimates`: the irreversible steps with their gates, the paths to one with no human
/// decision, the tools reached, and, for the drawing, each workflow's steps and edges, with the
/// skills each step's runs get. `kit` is the folder of a kit checkout and its files, whose skills
/// the listing then includes.
pub fn flows(factory: &Factory, kit: Option<(&Path, &KitFiles)>) -> Value {
    let known = Known::new(factory, kit.map(|(_, files)| files));
    let mut irreversible = Vec::new();
    let mut paths = Vec::new();
    let mut proofs = Vec::new();
    let mut workflows = Vec::new();
    for (name, workflow) in &factory.workflows {
        let workflow = &workflow.value;
        let gates = explain::gates(workflow);
        for gate in &gates {
            irreversible.push(json!({
                "workflow": name,
                "step": gate.step,
                "approved_by": gate.approved_by,
                "autonomous": gate.autonomous,
            }));
        }
        for path in explain::unattended_paths(workflow) {
            paths.push(json!({ "workflow": name, "path": path }));
        }
        for (step, outcome, proof) in explain::proofs(workflow) {
            proofs.push(json!({
                "workflow": name, "step": step, "outcome": outcome, "proof": proof.name(),
            }));
        }
        let steps: Vec<_> = workflow
            .steps
            .iter()
            .map(|step| {
                let edges: Vec<_> = step
                    .next
                    .iter()
                    .map(|(outcome, to)| {
                        json!({ "outcome": outcome, "to": to, "by": step.by(outcome) })
                    })
                    .collect();
                let mut value = json!({
                    "id": step.id,
                    "decides": step.decides.name(),
                    "effect": step.effect.name(),
                    "kind": explain::kind(step),
                    "edges": edges,
                });
                let optional = [
                    ("agent", step.agent.as_ref().map(|agent| json!(agent))),
                    (
                        "options",
                        (!step.options.is_empty()).then(|| json!(step.options)),
                    ),
                    (
                        "approves",
                        (!step.approves.is_empty()).then(|| json!(step.approves)),
                    ),
                    (
                        "autonomous",
                        step.autonomous.as_ref().map(|reason| json!(reason)),
                    ),
                ];
                for (key, field) in optional {
                    if let Some(field) = field {
                        value[key] = field;
                    }
                }
                if let Some(gate) = gates.iter().find(|gate| gate.step == step.id) {
                    value["approved_by"] = json!(gate.approved_by);
                }
                let agent = step
                    .agent
                    .as_ref()
                    .and_then(|name| factory.agents.get(name));
                if let Some(agent) = agent {
                    let skills: Vec<_> = known
                        .gets(step.named_skills(&agent.value))
                        .into_iter()
                        .map(|(name, source)| json!({ "name": name, "source": source }))
                        .collect();
                    value["skills"] = json!(skills);
                }
                value
            })
            .collect();
        workflows.push(json!({ "name": name, "start": workflow.start, "steps": steps }));
    }
    let tools: Vec<_> = explain::tools(factory)
        .iter()
        .map(|reach| {
            json!({
                "agent": reach.agent,
                "guard": reach.guard,
                "workflow": reach.workflow,
                "why": reach.why,
            })
        })
        .collect();
    json!({
        "irreversible": irreversible,
        "paths": paths,
        "tools": tools,
        "proofs": proofs,
        "workflows": workflows,
        "kit": kit.map(|(dir, _)| dir.display().to_string()),
    })
}

/// The factory's schedule triggers by name.
pub fn schedule_triggers(factory: &Factory) -> Vec<(String, Trigger)> {
    factory
        .triggers
        .iter()
        .filter(|(_, trigger)| trigger.value.source == "schedule")
        .map(|(name, trigger)| (name.clone(), trigger.value.clone()))
        .collect()
}

/// The next three runs, soonest first: queued tasks now in start order, tasks held until a time,
/// and schedule firings that start or wake a task.
fn up_next(
    db: &Connection,
    waiting: &Value,
    schedules: &[(String, Trigger)],
    now: Timestamp,
) -> rusqlite::Result<Value> {
    let entry = |at: String, kind, row: &Value, trigger: &Value, why: String| json!({ "at": at, "kind": kind, "task": row["id"], "key": row["key"], "title": row["title"], "trigger": trigger, "why": why });
    let mut next: Vec<(Timestamp, Value)> = Vec::new();
    for row in waiting.as_array().into_iter().flatten() {
        if let Some(position) = row["position"].as_i64() {
            // A queued task's reason, such as waiting for room or its claim, says why it has not started.
            let why = match (
                row["reason"].as_str(),
                position,
                row["band_position"].as_i64(),
            ) {
                (Some(reason), _, _) => reason.to_owned(),
                (None, 1, _) => "first in the queue".to_owned(),
                (None, _, Some(1)) => "a band above it".to_owned(),
                _ => format!("queue position {position}"),
            };
            next.push((
                now,
                entry(now.to_string(), "queued", row, &Value::Null, why),
            ));
            continue;
        }
        // A held task comes up once its time passes, when time is all it still waits for.
        let unmet: Vec<&Value> = row["conditions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|condition| condition["met"].is_null())
            .collect();
        let times: Option<Vec<Timestamp>> = unmet
            .iter()
            .map(|condition| condition["until"].as_str()?.parse().ok())
            .collect();
        if let Some(until) = times.and_then(|times| times.into_iter().max()) {
            let at = Timestamp::max(until, now);
            let why = format!("held until {until}");
            next.push((at, entry(at.to_string(), "held", row, &Value::Null, why)));
        }
    }
    for firing in firings(db, schedules, now)? {
        // A held task waits for its release, and a live task that is not asleep coalesces the
        // firing, so neither starts a run then.
        if firing.trigger.hold.is_some()
            || firing
                .task
                .as_ref()
                .is_some_and(|(_, state)| state != "asleep")
        {
            continue;
        }
        // Each firing of a keyless schedule is its own task; a fixed key's later ones coalesce.
        let count = if firing.key.is_none() { 3 } else { 1 };
        let row = json!({
            "id": firing.task.map(|(id, _)| id), "key": firing.key, "title": firing.title,
        });
        let slots = std::iter::successors(firing.next, |at| schedule::next(firing.trigger, *at));
        for at in slots.take(count) {
            let why = format!("schedule {} fires", firing.name);
            next.push((
                at,
                entry(at.to_string(), "scheduled", &row, &json!(firing.name), why),
            ));
        }
    }
    next.sort_by_key(|(at, _)| *at);
    Ok(next.into_iter().take(3).map(|(_, entry)| entry).collect())
}

/// Each schedule trigger by name with its next firing after `now`, its fixed key, the live task
/// that key names, which a firing wakes or coalesces into, and its last firing.
pub fn schedules(
    db: &Connection,
    schedules: &[(String, Trigger)],
    now: Timestamp,
) -> rusqlite::Result<Value> {
    let listed = firings(db, schedules, now)?.into_iter().map(|firing| {
        let (task, task_state) = firing.task.unzip();
        let mut entry = json!({
            "trigger": firing.name,
            "workflow": firing.trigger.workflow,
            "next": firing.next.map(|next| next.to_string()),
            "key": firing.key,
            "task": task,
            "task_state": task_state,
        });
        let last = last_firing::of(db, firing.name)?;
        for (field, value) in last.as_object().into_iter().flatten() {
            entry[field] = value.clone();
        }
        Ok(entry)
    });
    listed
        .collect::<rusqlite::Result<Vec<Value>>>()
        .map(Value::from)
}

struct Firing<'a> {
    name: &'a str,
    trigger: &'a Trigger,
    next: Option<Timestamp>,
    key: Option<String>,
    /// The live task the fixed key names, and its state.
    task: Option<(i64, String)>,
    /// That task's title.
    title: Option<String>,
}

fn firings<'a>(
    db: &Connection,
    schedules: &'a [(String, Trigger)],
    now: Timestamp,
) -> rusqlite::Result<Vec<Firing<'a>>> {
    let mut live = db.prepare(&format!(
        "SELECT id, state, {TITLE} FROM tasks
         WHERE key = ?1 AND state NOT IN ('done', 'failed', 'dropped') ORDER BY id DESC LIMIT 1"
    ))?;
    let mut firings = Vec::new();
    for (name, trigger) in schedules {
        let key = trigger.key.as_ref().map(|key| format!("schedule:{key}"));
        let (task, title) = match &key {
            Some(key) => live
                .query_row([key], |row| {
                    Ok((Some((row.get(0)?, row.get(1)?)), row.get(2)?))
                })
                .optional()?
                .unwrap_or_default(),
            None => (None, None),
        };
        firings.push(Firing {
            name,
            trigger,
            next: schedule::next(trigger, now),
            key,
            task,
            title,
        });
    }
    Ok(firings)
}

/// `back_early` as the object it is stored as.
fn parse_back_early(item: &mut Value) {
    if let Some(back) = item["back_early"].as_str() {
        item["back_early"] = serde_json::from_str(back).unwrap_or(Value::Null);
    }
}

/// The person a desk is for when no one is named.
pub const ME: &str = "me";

/// Why an alarm ranks first.
const ALARM: &str = "work stopped and waits on a person";

/// The priorities, first to last.
const PRIORITIES: [&str; 4] = ["alarm", "warning", "caution", "info"];

/// Why an item ranks where it does when nothing more specific says so.
const WAITS: &str = "it waits on a person";

/// An open ask's order inside the warnings, first to last, each with why it ranks there.
/// Irreversible and review asks share a place, and every other warning ranks after the asks.
const ASKS: [(&str, usize, &str); 4] = [
    (
        "irreversible",
        0,
        "its answer lets an irreversible step run",
    ),
    ("review", 0, "it reviews a pull request"),
    ("plan", 1, "it approves a plan"),
    ("ask", 2, WAITS),
];

/// Whether an item ranks: the queue and batch rows never do.
fn ranks(item: &Value) -> bool {
    !matches!(item["kind"].as_str(), Some("queue" | "batch"))
}

/// Whether a ranked item can be the desk's `next`: an alarm, a warning or a to-do.
fn can_be_next(item: &Value) -> bool {
    matches!(item["priority"].as_str(), Some("alarm" | "warning")) || item["kind"] == "todo"
}

/// What waits on a person, best first: by priority, unacknowledged first inside each priority,
/// asks first inside the warnings in `ASKS` order, then oldest first. The queue, batches, planned
/// holds and snoozed items never rank. Each item gains `why` and keeps its `title`.
fn rank(items: &[Value]) -> Vec<Value> {
    let mut ranked: Vec<((usize, bool, usize), Value)> = items
        .iter()
        .filter(|item| ranks(item) && item["snoozed_until"].is_null() && item["planned"].is_null())
        .map(|item| {
            let priority = PRIORITIES
                .iter()
                .position(|priority| item["priority"] == *priority)
                .unwrap_or(PRIORITIES.len());
            let (order, why) = match ASKS.iter().find(|(order, ..)| item["ask_order"] == *order) {
                Some((_, order, why)) => (*order, *why),
                None if item["priority"] == "alarm" => (0, ALARM),
                None if item["kind"] == "todo" => (ASKS.len(), "a to-do of yours"),
                None => (ASKS.len(), WAITS),
            };
            let acknowledged = !item["acknowledged_by"].is_null();
            let mut item = item.clone();
            let object = item.as_object_mut().expect("rows are objects");
            object.remove("ask_order");
            object.remove("mark");
            let acts = object.remove("acts").filter(|acts| !acts.is_null());
            object.insert("why".to_owned(), acts.unwrap_or(json!(why)));
            ((priority, acknowledged, order), item)
        })
        .collect();
    ranked.sort_by(|(a, x), (b, y)| (a, x["since"].as_str()).cmp(&(b, y["since"].as_str())));
    ranked.into_iter().map(|(_, item)| item).collect()
}

/// The desk's `next` at `now`: the first ranked alarm, warning or to-do, if any waits on a person.
pub(crate) fn next(db: &Connection, now: Timestamp) -> rusqlite::Result<Option<Value>> {
    let mut items = rows(db, &desk_items(), [])?;
    let items = items.as_array_mut().expect("rows are an array");
    stall::escalate(items, now);
    routed_to(db, items)?;
    acts(db, items)?;
    crate::suppress::intake(db, items)?;
    Ok(rank(items).into_iter().find(can_be_next))
}

/// Drops the fields an item carries only for ranking and notifications.
fn unlisted(item: &mut Value) {
    let item = item.as_object_mut().expect("rows are objects");
    item.remove("ask_order");
    item.remove("acts");
    item.remove("title");
    item.remove("mark");
}

/// The alarms, and the asks no lead holds, that no person acknowledged or snoozed at `now`, each
/// with its `mark`: what the daemon tells again.
pub(crate) fn unseen(db: &Connection, now: Timestamp) -> rusqlite::Result<Vec<Value>> {
    let mut items = rows(db, &desk_items(), [])?;
    let items = items.as_array_mut().expect("rows are an array");
    stall::escalate(items, now);
    crate::suppress::intake(db, items)?;
    let mut routed = db.prepare(
        "SELECT routed IS NOT NULL FROM asks
         WHERE id = ?1 AND name IS NULL OR name = ?2",
    )?;
    let mut unseen = Vec::new();
    for item in items.drain(..) {
        if !item["snoozed_until"].is_null() || !item["acknowledged_by"].is_null() {
            continue;
        }
        let ask = item["kind"] == "ask"
            && !routed
                .query_row(params![item["id"].as_i64(), item["id"].as_str()], |row| {
                    row.get(0)
                })
                .optional()?
                .unwrap_or(false);
        if item["priority"] == "alarm" || ask {
            unseen.push(item);
        }
    }
    Ok(unseen)
}

/// The title and task of the desk's `kind` item `id` while it is an alarm at `now` and no one
/// snoozed it, for a push.
pub(crate) fn alarm(
    db: &Connection,
    kind: &str,
    id: &Value,
    now: Timestamp,
) -> rusqlite::Result<Option<(String, Option<i64>)>> {
    let mut items = rows(db, &desk_items(), [])?;
    let items = items.as_array_mut().expect("rows are an array");
    stall::escalate(items, now);
    Ok(items
        .iter()
        .find(|item| {
            item["kind"] == kind
                && item["id"] == *id
                && item["priority"] == "alarm"
                && item["snoozed_until"].is_null()
        })
        .map(|item| {
            (
                item["title"].as_str().unwrap_or_default().to_owned(),
                item["task"].as_i64(),
            )
        }))
}

/// Gives each `ask` item `acts`: what its answer does, when it runs a command or lets an
/// irreversible step run, or null. The command's `runs` is non-empty for an ask that runs one (see
/// `IRREVERSIBLE`).
fn acts(db: &Connection, items: &mut [Value]) -> rusqlite::Result<()> {
    let mut asked = db.prepare(&format!(
        "SELECT asks.command, {LETS}
             FROM asks LEFT JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1"
    ))?;
    for item in items.iter_mut().filter(|item| item["kind"] == "ask") {
        let (command, lets) = match item["id"].as_i64() {
            Some(ask) => asked.query_row([ask], |row| Ok((row.get(0)?, row.get(1)?)))?,
            None => (None::<String>, None::<String>),
        };
        item["lets"] = json!(lets);
        let lets = lets
            .and_then(|lets| serde_json::from_str::<(String, String)>(&lets).ok())
            .map(|(_, step)| step);
        item["acts"] = command
            .and_then(|command| serde_json::from_str::<Value>(&command).ok())
            .filter(|command| {
                command["runs"]
                    .as_array()
                    .is_some_and(|runs| !runs.is_empty())
            })
            .and_then(|command| {
                let program = command["argv"][0].as_str()?;
                let target = command["target"].as_str().unwrap_or("worktree");
                Some(json!(format!("it runs `{program}` in {target}")))
            })
            .or_else(|| lets.map(|step| json!(format!("it lets step `{step}` run"))))
            .unwrap_or(Value::Null);
    }
    Ok(())
}

/// Gives each `ask` item the lead it is routed to, and the confidence and rationale its agent
/// stated, and why autopilot left it, each or null.
fn routed_to(db: &Connection, items: &mut [Value]) -> rusqlite::Result<()> {
    let mut routed = db.prepare(&format!(
        "SELECT routed, {}, {}, {} FROM asks WHERE id = ?1",
        crate::audit::hidden("confidence"),
        crate::audit::hidden("rationale"),
        autopilot_left!(),
    ))?;
    for item in items.iter_mut().filter(|item| item["kind"] == "ask") {
        let [to, confidence, rationale, left] = match item["id"].as_i64() {
            Some(ask) => routed.query_row([ask], |row| {
                Ok([
                    row.get::<_, Option<String>>(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                ])
            })?,
            None => [None, None, None, None],
        };
        item["routed_to"] = json!(to);
        item["confidence"] = json!(confidence);
        item["rationale"] = json!(rationale);
        item["autopilot_left"] = json!(left);
    }
    Ok(())
}

/// The pause's line, a stalled queue's banner, the intake's banner, the asleep and snoozed counts, what waits on a person, the queue, then
/// every worktree under `home` that stays and why. The snoozed items show only with `all`. Then
/// `person`'s last visit and what happened since.
pub fn desk(db: &Connection, home: &Path, all: bool, now: Timestamp) -> rusqlite::Result<Value> {
    let mut items = rows(db, &desk_items(), [])?;
    let list = items.as_array_mut().expect("rows are an array");
    stall::escalate(list, now);
    list.iter_mut().for_each(parse_back_early);
    for item in list.iter_mut().filter(|item| item["kind"] == "batch") {
        let id = item["id"].as_i64().expect("a batch's id is a number");
        item["what"] = json!(crate::batch::desk_line(db, id)?);
    }
    list.retain(|item| item["kind"] != "batch" || !item["what"].is_null());
    crate::notes::attach(db, list)?;
    let snoozed = list
        .iter()
        .filter(|item| !item["snoozed_until"].is_null())
        .count();
    routed_to(db, list)?;
    acts(db, list)?;
    risk_estimates(db, list);
    if let Some(me) = crate::runners::me(db)? {
        for item in list.iter_mut().filter(|item| item["kind"] == "ask") {
            item["runner"] = json!(me);
        }
        // Another runner's asks join what waits on a person, before the queue, oldest first.
        let remote = crate::runners::remote_desk_items(db)?;
        let waiting = list.iter().take_while(|item| ranks(item)).count();
        let added = remote.len();
        list.splice(waiting..waiting, remote);
        list[..waiting + added].sort_by(|a, b| a["since"].as_str().cmp(&b["since"].as_str()));
    }
    for item in list.iter_mut().filter(|item| item["kind"] == "memories") {
        item["candidates"] = json!(crate::memories::list(db, false)?);
    }
    // Both before the ranking, so an item a cause folds is never `next`. The log folds `queue`
    // rows and the intake folds timeout asks, so neither takes the other's rows.
    let mut log = crate::suppress::log(db, list)?;
    crate::suppress::intake(db, list)?;
    let aggregates = crate::aggregate::aggregates(db, list)?;
    let planned = crate::planned::fold(db, list, now)?;
    let mut ranked = rank(list);
    for item in list.iter_mut().chain(ranked.iter_mut()) {
        for folded in item["folded"].as_array_mut().into_iter().flatten() {
            unlisted(folded);
        }
    }
    for folded in log
        .get_mut("folded")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        unlisted(folded);
    }
    list.iter_mut().for_each(unlisted);
    list.retain(|item| all || item["snoozed_until"].is_null());
    if let Some(folded) = log.get_mut("folded").and_then(Value::as_array_mut) {
        folded.retain(|item| all || item["snoozed_until"].is_null());
    }
    let pause = crate::suppress::pause(db, list)?;
    let spend_caps = crate::suppress::caps(db, list)?;
    list.extend(crate::runners::unaccepted_desk_items(db)?);
    list.extend(crate::person_claims::desk_items(db)?);
    for (path, task, reason) in sweep::stays(db, home)? {
        list.push(json!({
            "since": null, "priority": "info", "kind": "worktree", "id": path, "task": task, "key": null,
            "step": null, "lane": null, "what": reason, "generation": null,
            "snoozed_until": null, "snoozed_at": null, "back_early": null,
            "acknowledged_by": null, "acknowledged_at": null,
        }));
    }
    let asleep: i64 = db.query_row(
        "SELECT count(*) FROM tasks WHERE state = 'asleep'",
        [],
        |row| row.get::<_, i64>(0),
    )? + crate::runners::remote_tasks_in(db, &["asleep"], None)?.len() as i64;
    let day_ago = (now - jiff::SignedDuration::from_hours(24)).to_string();
    let day = (day_ago.as_str(), now.to_string());
    let since = before_day(db, day.0)?;
    let mut owners = BTreeMap::new();
    let mut unrouted = 0;
    for resource in unrouted_resources(db, since, (day.0, &day.1))? {
        let owned = match owners.get(&resource) {
            Some(owned) => *owned,
            None => {
                let owned = owner(db, &resource)?.is_some();
                owners.insert(resource, owned);
                owned
            }
        };
        unrouted += usize::from(owned);
    }
    let unheard = unheard_events(db, since, Some((day.0, &day.1)), now)?.len();
    let dropped = dropped_requests(db, since)?
        .iter()
        .filter(|drop| drop["time"].as_str() >= Some(day.0))
        .count();
    let outside = [
        crate::link::banner(db)?,
        post::intake_banner(db)?,
        crate::kit::banner(db)?,
        sweep::fetch_banner(home),
        sweep::slice_banner(home),
        crate::unit::banner(home),
        sweep::moved_banner(home),
        crate::watchdog::banner(home),
    ]
    .into_iter()
    .flatten()
    .reduce(|first, next| format!("{first}; {next}"));
    let outsider = outsider_events(db, since, Some((day.0, &day.1)))?
        .as_array()
        .map_or(0, Vec::len);
    let (paused, paused_until) = state::pause_banner(db)?.unzip();
    let caps = [
        crate::spend::desk_lines(db)?,
        crate::starts::desk_lines(db)?,
        crate::abbots::caps::desk_lines(db)?,
    ]
    .concat();
    Ok(json!({
        "paused": paused,
        "paused_until": paused_until.flatten(),
        "pause": pause,
        "log": log,
        "quiet_until": crate::quiet::until(db, now)?
            .map(|until| until.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()),
        "autopilot": crate::autopilot::status(db)?,
        "caps": caps,
        "spend_caps": spend_caps,
        "reviews": crate::review::desk_lines(db)?,
        "keep_busy": crate::keep_busy::desk(db)?,
        "banner": stall::banner(db)?,
        "intake": outside,
        "reclaim": sweep::reclaim_line(db, now)?,
        "counts": {
            "asleep": asleep, "snoozed": snoozed, "unrouted": unrouted, "unheard": unheard,
            "dropped": dropped, "outsider": outsider,
        },
        "items": items,
        "aggregates": aggregates,
        "planned": planned,
        "next": ranked.iter().find(|item| can_be_next(item)),
        "ranked": ranked,
    }))
}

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
               json_extract(event, '$.data.timed_out') AS timed_out, time
             FROM trace WHERE type IN ('factory.context.warned', 'factory.context.compacted')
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
               intent, noop, coalesce(labels, '{{}}') AS labels, {CONDITIONS}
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
               created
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
    task["pull_request"] = pull_request(db, id)?.unwrap_or(Value::Null);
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
    }
    Ok(plan)
}

/// The plan ask `ask`'s current revision shows, shaped as a task's `plan_file`, or null.
pub(crate) fn ask_plan(db: &Connection, ask: i64) -> rusqlite::Result<Value> {
    let found = rows(
        db,
        "SELECT asks.id AS ask, asks.revision, ask_plans.step, ask_plans.run, ask_plans.files
         FROM ask_plans JOIN asks ON asks.id = ask_plans.ask WHERE asks.id = ?1",
        [ask],
    )?;
    let mut plan = parsed_plan(found);
    if !plan.is_null() {
        plan["comments"] = crate::plan::listed(db, ask)?;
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

/// The latest pull request that has stored GitHub events of task `id`'s stack, else of those it
/// owns, as `pull_request_at` reads it. A pull request the task waits on is owned but comes after
/// its stack.
fn pull_request(db: &Connection, id: i64) -> rusqlite::Result<Option<Value>> {
    let subject: Option<String> = db
        .query_row(
            "SELECT substr(own.resource, 8) FROM (
               SELECT resource, 1 AS rank, rowid AS at FROM pull_requests WHERE task = ?1
               UNION ALL SELECT resource, 0, rowid FROM owns WHERE task = ?1
             ) AS own
             WHERE own.resource LIKE 'github:%#%' AND EXISTS (
               SELECT 1 FROM inbox WHERE inbox.subject = substr(own.resource, 8)
                 AND (inbox.type LIKE 'github.pull_request%' OR inbox.type LIKE 'github.check_run%'))
             ORDER BY own.rank DESC, own.at DESC LIMIT 1",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    match subject {
        Some(subject) => pull_request_at(db, &subject),
        None => Ok(None),
    }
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
           (SELECT json_group_array(json_array(seq, time, json(data)))
            FROM (SELECT seq, time, data FROM events WHERE type = 'github.check_run.completed'
                AND events.head_sha = known.head_sha
              ORDER BY json_extract(data, '$.name'), seq)) AS checks
         FROM head, known";

/// Pull request `subject`, such as `owner/name#7`, as its stored GitHub events tell it: its title,
/// state, latest review and the latest conclusion of each check run on its latest head. The head
/// comes from the pull request's own events, since a check run on an older commit can complete
/// later. None when no event of it is stored.
pub(crate) fn pull_request_at(db: &Connection, subject: &str) -> rusqlite::Result<Option<Value>> {
    let found = rows(db, PULL_REQUEST_AT, [subject])?;
    let Some(mut pull) = found.as_array().and_then(|rows| rows.first()).cloned() else {
        return Ok(None);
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

/// The rows of `query` as JSON objects keyed by column name.
pub(crate) fn rows(db: &Connection, query: &str, params: impl Params) -> rusqlite::Result<Value> {
    let mut statement = db.prepare(query)?;
    let names: Vec<String> = statement
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let rows = statement
        .query_map(params, |row| {
            let mut object = Map::new();
            for (i, name) in names.iter().enumerate() {
                let value = match row.get_ref(i)? {
                    ValueRef::Null | ValueRef::Blob(_) => Value::Null,
                    ValueRef::Integer(n) => n.into(),
                    ValueRef::Real(x) => x.into(),
                    ValueRef::Text(text) => String::from_utf8_lossy(text).into(),
                };
                object.insert(name.clone(), value);
            }
            Ok(Value::Object(object))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Value::Array(rows))
}

/// Prints `columns` of each row tab-separated after a header: `-` for null, and each cell as
/// [`shown`] writes it.
pub fn print(columns: &[&str], rows: &Value) {
    state::emit(&columns.join("\t"));
    for row in rows.as_array().into_iter().flatten() {
        let cells: Vec<String> = columns
            .iter()
            .map(|column| match &row[*column] {
                Value::Null => "-".to_owned(),
                value => shown(value),
            })
            .collect();
        state::emit(&cells.join("\t"));
    }
}

/// `value` as a person reads it in a terminal: a string's text, any other value's JSON, each
/// through [`visible`].
pub fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => visible(text).into_owned(),
        value => visible(&value.to_string()).into_owned(),
    }
}

/// `text` through [`visible`] line by line, so its line breaks stay.
pub fn lines(text: &str) -> String {
    text.split('\n').map(visible).collect::<Vec<_>>().join("\n")
}

/// `text` with every character a terminal would act on written out: `\n` and `\t`, and `\u{1b}`
/// for the other C0 and C1 controls, DEL and the bidirectional controls, so stored text cannot
/// recolor, retitle or reorder what a person reads.
pub fn visible(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains(control) {
        return text.into();
    }
    let mut written = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '\n' => written.push_str("\\n"),
            '\t' => written.push_str("\\t"),
            c if control(c) => written.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            c => written.push(c),
        }
    }
    written.into()
}

/// Whether a terminal acts on `c`: a C0 or C1 control, DEL, or a bidirectional control.
fn control(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_writes_out_every_character_a_terminal_acts_on_and_borrows_plain_text() {
        assert!(matches!(
            visible("Plain, café"),
            std::borrow::Cow::Borrowed("Plain, café")
        ));
        assert_eq!(visible("a\nb\tc"), "a\\nb\\tc");
        assert_eq!(
            visible("\x1b[31m \x07\r\x7f \u{9b}2J \u{202e}\u{2066}\u{200f}\u{61c}"),
            r"\u{1b}[31m \u{7}\u{d}\u{7f} \u{9b}2J \u{202e}\u{2066}\u{200f}\u{61c}"
        );
    }

    proptest::proptest! {
        #[test]
        fn visible_leaves_no_control_or_bidirectional_character(
            chars in proptest::collection::vec(proptest::char::any(), 0..40),
        ) {
            let text: String = chars.into_iter().collect();
            let written = visible(&text);
            proptest::prop_assert!(
                !written.contains(control),
                "{written:?}"
            );
        }
    }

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
    fn runs_show_what_they_used_and_a_task_its_total_with_null_for_unmeasured() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 'review', 'running', 't', 'e');
             INSERT INTO runs (task, step, tmux, session, ended)
               VALUES (1, 'plan', 't', 's', '2026-11-26T10:00:00Z'),
                      (1, 'build', 't', 's', '2026-11-26T11:00:00Z'),
                      (1, 'review', 't', 's', NULL);
             INSERT INTO run_usage (run, cpu_usec, user_usec, system_usec, memory_peak, disk)
               VALUES (1, 100, 60, 40, 500, 7000), (2, 300, 200, 100, 900, 9000);",
        )
        .unwrap();

        let task = task(&db, 1).unwrap().unwrap();
        let runs = recent_runs(&db, None, None).unwrap();

        assert_eq!(
            task["runs"][1]["usage"],
            json!({ "cpu_usec": 300, "user_usec": 200, "system_usec": 100, "memory_peak": 900,
                    "io_read": null, "io_write": null, "disk": 9000 })
        );
        // The live run outside a scope has no row: every value is null, never 0.
        assert!(
            task["runs"][2]["usage"]
                .as_object()
                .unwrap()
                .values()
                .all(Value::is_null)
        );
        assert_eq!(
            task["usage"],
            json!({ "cpu_usec": 400, "user_usec": 260, "system_usec": 140, "memory_peak": 900,
                    "io_read": null, "io_write": null, "disk": 9000 })
        );
        assert_eq!(runs["runs"][1]["usage"], task["runs"][1]["usage"]);
    }

    #[test]
    fn the_queue_names_each_live_runs_band_and_runner() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source, band)
               VALUES ('k', 'w', 'build', 'running', 't', 'e', 'today');
             INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's');",
        )
        .unwrap();
        let running = |db: &Connection| {
            queue(
                db,
                &[],
                None,
                None,
                &BTreeMap::new(),
                None,
                Timestamp::now(),
            )
            .unwrap()["running"][0]
                .clone()
        };

        assert_eq!(running(&db)["band"], "today");
        assert_eq!(running(&db)["runner"], Value::Null);
        db.execute("INSERT INTO runner (id, name) VALUES (1, 'desk')", [])
            .unwrap();
        assert_eq!(running(&db)["runner"], "desk");
    }

    /// A view-only machine `viewer` that heard runner `desk` claim task `k` in band `today`, say it
    /// runs, and post its live run 4; `desk` was last alive `alive` seconds ago.
    fn viewing_a_desk_run(alive: i64) -> Connection {
        let db = state::memory();
        let now = Timestamp::now().as_second();
        db.execute_batch(&format!(
            "INSERT INTO runner (id, name) VALUES (1, 'viewer');
             INSERT INTO view_only (id) VALUES (1);
             INSERT INTO inbox (id, type, time, data, links, outcome)
               VALUES ('r1', 'priory.task.requested', '2026-12-16T10:00:00Z',
                 '{{\"workflow\":\"w\",\"band\":\"today\",\"text\":\"Fix the queue\"}}', '[]', 'ok');
             INSERT INTO claims (key, runner, request) VALUES ('k', 'desk', 'r1');
             INSERT INTO held_states (key, runner, state, step, changed)
               VALUES ('k', 'desk', 'running', 'build', '2026-12-16T10:00:00Z');
             INSERT INTO remote_runs (runner, run, key, started, data) VALUES ('desk', 4, 'k',
               '2026-12-16T10:00:00Z', '{{\"runner\":\"desk\",\"run\":4,\"key\":\"k\",
               \"title\":\"Fix the queue\",\"step\":\"build\",\"agent\":\"claude\",
               \"started\":\"2026-12-16T10:00:00Z\"}}');
             INSERT INTO leases (runner, alive) VALUES ('desk', {});",
            now - alive
        ))
        .unwrap();
        db
    }

    fn queue_of(db: &Connection) -> Value {
        let runners = ["desk".to_owned(), "viewer".to_owned()];
        queue(
            db,
            &[],
            None,
            None,
            &BTreeMap::new(),
            Some(&runners),
            Timestamp::now(),
        )
        .unwrap()
    }

    #[test]
    fn a_view_only_machine_runs_list_another_runners_live_run_with_its_band() {
        let queue = queue_of(&viewing_a_desk_run(10));

        assert_eq!(queue["view_only"], true);
        assert_eq!(queue["unheard"], json!([]));
        assert_eq!(
            queue["running"],
            json!([{ "run": 4, "runner": "desk", "task": null, "key": "k", "title": "Fix the queue",
                "band": "today", "step": "build", "agent": "claude",
                "started": "2026-12-16T10:00:00Z" }])
        );
    }

    #[test]
    fn the_queue_counts_running_and_blocked_tasks_that_have_no_live_run() {
        let db = viewing_a_desk_run(10);
        db.execute_batch(
            "DELETE FROM remote_runs;
             INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('gate', 'w', 'checks', 'running', 'manual', 'cli'),
                      ('stuck', 'w', 'build', 'blocked', 'manual', 'cli');",
        )
        .unwrap();
        let queue = queue_of(&db);

        assert_eq!(queue["running"], json!([]));
        assert_eq!(queue["busy"], json!({ "running": 2, "blocked": 1 }));
    }

    #[test]
    fn a_view_only_machine_hides_a_lost_runners_run_and_names_the_runner_unheard() {
        let queue = queue_of(&viewing_a_desk_run(3600));

        assert_eq!(queue["running"], json!([]));
        assert_eq!(queue["unheard"], json!(["desk"]));
    }

    #[test]
    fn an_uncertain_prompt_leaves_the_desk_once_its_run_ended_and_the_task_moved_on() {
        let db = state::memory();
        db.execute_batch(
            "INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 'build', 'running', 't', 'e');
             INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's');
             INSERT INTO outbox (task, run, text, state, attempted)
               VALUES (1, 1, 'Your last turn ended in text only.', 'uncertain', '2026-01-01T00:00:00Z');",
        )
        .unwrap();
        let prompts = || -> Vec<String> {
            rows(&db, &desk_items(), [])
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["kind"] == "prompt")
                .map(|item| item["what"].as_str().unwrap().to_owned())
                .collect()
        };

        assert_eq!(
            prompts(),
            ["a prompt was typed but never confirmed: Your last turn ended in text only."]
        );
        db.execute_batch("INSERT INTO outbox_resent (outbox, copy) VALUES (1, 9)")
            .unwrap();
        assert_eq!(prompts(), Vec::<String>::new(), "its copy settles it");
        db.execute_batch("DELETE FROM outbox_resent").unwrap();
        db.execute_batch("UPDATE runs SET ended = '2026-01-01T00:05:00Z' WHERE id = 1")
            .unwrap();
        assert_eq!(prompts().len(), 1, "nothing later was confirmed");

        db.execute_batch(
            "INSERT INTO runs (task, step, tmux, session) VALUES (1, 'build', 't', 's2');
             INSERT INTO outbox (task, run, text, state) VALUES (1, 2, 'Go on.', 'confirmed');",
        )
        .unwrap();
        assert_eq!(prompts(), Vec::<String>::new());
        assert_eq!(
            alarm(&db, "prompt", &json!(1), Timestamp::now()).unwrap(),
            None
        );

        db.execute_batch("UPDATE outbox SET state = 'queued' WHERE id = 2")
            .unwrap();
        assert_eq!(prompts().len(), 1);
        db.execute_batch("UPDATE tasks SET step = 'review'")
            .unwrap();
        assert_eq!(prompts(), Vec::<String>::new());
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
    fn unrouted_events_look_up_the_tasks_by_source() {
        let db = state::memory();
        db.execute_batch(
            r#"INSERT INTO inbox (id, type, time, data, links, outcome) VALUES
               ('taken', 'github.issue.labeled', '2026-01-01T00:00:00Z',
                 '{"repo":"owner/repo","issue":1}', '[]', 'ignored'),
               ('free', 'github.issue.labeled', '2026-01-02T00:00:00Z',
                 '{"repo":"owner/repo","issue":2}', '[]', 'ignored'),
               ('routed', 'github.issue.labeled', '2026-01-03T00:00:00Z',
                 '{"repo":"owner/repo","issue":3}', '[]', 'created');
             INSERT INTO tasks (key, workflow, step, state, trigger, source)
               VALUES ('k', 'w', 's', 'done', 't', 'taken');"#,
        )
        .unwrap();
        let resources = || -> Vec<(String, Value)> {
            unrouted_events(&db, 0, None)
                .unwrap()
                .into_iter()
                .map(|(resource, event)| (resource, event["seq"].clone()))
                .collect()
        };

        let indexed = resources();

        let plan = state::query_plan(&db, UNROUTED);
        assert!(plan.contains("tasks_by_source (source=?)"), "{plan}");
        assert_eq!(indexed, [("github:owner/repo#2".to_owned(), json!(2))]);
        db.execute_batch("DROP INDEX tasks_by_source").unwrap();
        assert_eq!(resources(), indexed);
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
