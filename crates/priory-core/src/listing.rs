//! The state the listing commands and the HTTP server show, one JSON payload per listing.

use crate::memory::{grant_age, grant_long};
use crate::{snooze, state};
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{Value, json};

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

/// The web view's place of the ask whose [`ASK_ID`] is `id`, which a notification opens: its card on
/// the Desk when it has a task, else its own page. A card that was answered meanwhile says so.
pub(crate) fn ask_page(id: &str, task: Option<i64>) -> String {
    match task {
        Some(_) => format!("/?card=ask%3A{id}"),
        None => format!("/asks/{id}"),
    }
}

/// The web view's page of task `task`, which a notification or a report's link opens.
pub(crate) fn task_page(task: i64) -> String {
    format!("/tasks/{task}")
}

/// Each queued or ready task's place in the start order, overall and in its band, from 1.
/// The stage of the step a task is at, as the daemon last loaded the factory, or null at `done`,
/// `stop` or a step it no longer has: one lookup of the primary key inside the row's query.
const STAGE: &str = "(SELECT stage FROM step_stages
  WHERE step_stages.workflow = tasks.workflow AND step_stages.step = tasks.step) AS stage";
/// The conditions of a task's open hold as a JSON array, null when it has none. A deploy hold's
/// kind is `deploy`, though its row says `time`.
const CONDITIONS: &str = concat!(
    "(SELECT json_group_array(json_object('id', id, 'kind', ",
    crate::deployed::deploy_kind!(),
    ", 'until', until, 'task', target, 'resource', resource, 'met', met, 'met_as', met_as))
   FROM (SELECT * FROM holds WHERE holds.task = tasks.id AND holds.released IS NULL ORDER BY id)
     AS holds
   HAVING count(*) > 0) AS conditions"
);
/// An asleep task's open waits as a JSON array, null when it has none or is not asleep.
const WAITS: &str = "CASE WHEN state = 'asleep' THEN (SELECT json_group_array(json_object('id', id,
     'kind', kind, 'resource', resource, 'until', until, 'task', target))
   FROM (SELECT * FROM waits WHERE waits.task = tasks.id AND fired IS NULL AND withdrawn IS NULL
     ORDER BY id) HAVING count(*) > 0) END AS waits";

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
pub(crate) const IRREVERSIBLE: &str = "CASE asks.kind
       WHEN 'step' THEN EXISTS (SELECT 1 FROM irreversible_asks AS gate
         WHERE gate.workflow = tasks.workflow AND gate.step = asks.step)
         OR coalesce(json_array_length(asks.command, '$.runs') > 0, 0)
       WHEN 'agent' THEN coalesce(json_array_length(asks.command, '$.runs') > 0, 0)
       ELSE 0 END";

/// The options of an ask, over `asks` joined to its `tasks`, whose answer lets no irreversible
/// step and no command run, as a JSON array: the answers a server may hold for undo.
pub(crate) const UNDOABLE: &str =
    "(SELECT json_group_array(opt.value) FROM json_each(asks.options) AS opt
       WHERE asks.kind NOT IN ('step', 'agent')
         OR NOT EXISTS (SELECT 1 FROM json_each(asks.command, '$.runs') AS run
             WHERE run.value = opt.value)
           AND NOT (asks.kind = 'step' AND EXISTS (SELECT 1 FROM irreversible_asks AS gate
             WHERE gate.workflow = tasks.workflow AND gate.step = asks.step
               AND NOT EXISTS (SELECT 1 FROM undoable_options AS held
                 WHERE held.workflow = gate.workflow AND held.step = gate.step
                   AND held.option = opt.value))))";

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

/// An open ask's order inside the warnings (see `ASKS`), null for every other item, over the
/// item joined to its open ask and that ask's task.
fn ask_order() -> String {
    format!(
        "CASE WHEN desk.kind = 'ask' THEN CASE WHEN {IRREVERSIBLE} THEN 'irreversible'
               WHEN tasks.key GLOB '*:review:*' THEN 'review'
               WHEN asks.kind = 'step' THEN 'plan' ELSE 'ask' END END AS ask_order"
    )
}

/// A desk item's priority in the desk alerts model (`docs/design/desk-alerts.md`), from its kind
/// alone, except a stall or a jam that `stall::escalate` turns into an alarm. A stall the daemon
/// recorded as an alarm is one here too, so the Desk reads `stall_alarms`: a body kept by its
/// tables is read again when the alarm is recorded. The desk ranks by it (see `rank`).
const PRIORITY: &str = "CASE
       WHEN desk.kind = 'stall' AND acks.by IS NULL
         AND EXISTS (SELECT 1 FROM stall_alarms WHERE stall_alarms.stall = desk.id) THEN 'alarm'
       WHEN desk.kind IN ('blocked', 'failed', 'prompt', 'command', 'delivery', 'base', 'claim')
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
    "CASE WHEN desk.kind = 'ask' THEN coalesce(asks.title, ",
    task_name!(),
    " || ' asks at ' || asks.step, 'ask ' || asks.name)
         WHEN desk.kind = 'memories' THEN 'memory candidates wait for a person'
         WHEN desk.kind = 'pattern' THEN 'tasks stopped for one reason'
         WHEN desk.kind = 'base' THEN 'a base branch is red'
         WHEN desk.kind = 'delivery' THEN 'an answer did not reach its session'
         WHEN desk.kind = 'stall' THEN (SELECT 'the queue is stalled: short of ' || resource
           FROM stalls WHERE stalls.id = desk.id)
         WHEN desk.kind = 'review' THEN (SELECT scope || CASE WHEN lane IS NULL AND batch IS NULL
             THEN ' stay at their' ELSE ' stays at its' END || ' review limit'
           FROM review_limits WHERE review_limits.id = desk.id)
         WHEN desk.kind = 'report' AND desk.what LIKE 'notify: %'
           THEN (SELECT coalesce(data ->> '$.title', data ->> '$.line') FROM inbox
             WHERE inbox.seq = desk.id)
         WHEN desk.kind = 'comment' THEN (SELECT 'a comment on ' || subject
           || ' reached no agent' FROM inbox WHERE inbox.seq = desk.id)
         WHEN desk.kind = 'prompt' AND desk.what LIKE 'a dialog on the agent''s pane %'
           THEN (SELECT 'task ' || tasks.key || coalesce(' ' || nullif((SELECT substr(coalesce(
               nullif(task_text.tldr, ''), ",
    first_line!("task_text.request"),
    "), 1, 50) FROM task_text WHERE task_text.task = tasks.id), ''), '')
             || coalesce(': a dialog asks: ' || nullif(screens.question, ''), ': a dialog holds its prompt back')
           FROM tasks JOIN runs ON runs.task = tasks.id AND runs.ended IS NULL
           LEFT JOIN run_dialog_screens AS screens ON screens.run = runs.id
           WHERE tasks.id = desk.task)
         WHEN desk.kind = 'claim' THEN (SELECT ",
    task_name!(),
    " FROM tasks WHERE tasks.id = desk.task) || ' waits for its claim'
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
       THEN ' r' || asks.revision
       WHEN desk.kind IN ('blocked', 'failed') THEN coalesce(' s' ||
         (SELECT changes FROM task_state_changes WHERE task_state_changes.task = desk.id), '')
       ELSE '' END";

/// Asks, blocked tasks and uncertain prompts oldest first, then the queue in start order, each with
/// its snooze, its acknowledgement, its priority, an ask's order inside the warnings and its title.
/// Each item joins its task, and an ask item its open ask and that ask's task, once.
pub(crate) fn desk_items() -> String {
    format!(
        "{} SELECT desk.since, desk.kind, desk.id, desk.task, item_task.key AS key,
           item_task.step AS step, desk.lane, desk.what, item_task.generation AS generation, {},
           acks.by AS acknowledged_by, acks.at AS acknowledged_at, {MARK} AS mark,
           {}, {PRIORITY}, {DESK_TITLE}
         FROM ({DESK}) AS desk
         LEFT JOIN tasks AS item_task ON item_task.id = desk.task
         LEFT JOIN asks ON desk.kind = 'ask' AND {ASK_ID} = desk.id
           AND asks.answer IS NULL AND asks.withdrawn IS NULL
         LEFT JOIN tasks ON tasks.id = asks.task
         LEFT JOIN snoozes ON snoozes.item = CASE WHEN typeof(desk.id) = 'integer' THEN desk.id
             WHEN desk.kind = 'ask' THEN asks.id END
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

/// Whether the desk shows an `uncertain` prompt, over `outbox` joined to its `tasks` and `runs`: a
/// person's say until it or a copy of it is confirmed, since no one knows whether a run read it.
/// Any other prompt leaves once its copy was queued, or once its run ended and its task moved on
/// or confirmed a later prompt.
macro_rules! uncertain_shown {
    () => {
        "outbox.state = 'uncertain' AND tasks.state NOT IN ('done', 'failed', 'dropped')
           AND CASE WHEN EXISTS (SELECT 1 FROM says WHERE says.outbox = outbox.id)
             THEN NOT EXISTS (SELECT 1 FROM outbox_resent
               JOIN outbox AS copy ON copy.id = outbox_resent.copy
               WHERE outbox_resent.outbox = outbox.id AND copy.state = 'confirmed')
             ELSE outbox.id NOT IN (SELECT outbox FROM outbox_resent)
               AND NOT (runs.ended IS NOT NULL AND (tasks.step IS NOT runs.step
                 OR EXISTS (SELECT 1 FROM outbox AS later WHERE later.task = outbox.task
                   AND later.id > outbox.id AND later.state = 'confirmed'))) END"
    };
}
pub(crate) use uncertain_shown;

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
               WHERE ",
    uncertain_shown!(),
    "
               UNION ALL
               SELECT 0, run_dialogs.since, 'prompt', min(outbox.id), runs.task, tasks.lane,
                 iif(run_dialogs.unread, 'tmux cannot read the agent''s pane, so no prompt is typed: ',
                   'a dialog on the agent''s pane holds this prompt back'
                     || coalesce(': ' || nullif(screens.question, ''), '')
                     || '; answer it: priory attach ' || runs.task || ': ') || outbox.text
               FROM run_dialogs LEFT JOIN run_dialog_screens AS screens USING (run)
               JOIN runs ON runs.id = run_dialogs.run AND runs.ended IS NULL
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
               -- An unreachable log has its own banner, so no claim wait is an alarm then.
               SELECT 0, claim_waits.since, 'claim', tasks.id, tasks.id, tasks.lane,
                 'its claim of ' || tasks.key || ' has not come back from the log since '
                   || claim_waits.since || ': check its runners with priory runners, then drop it '
                   || 'with priory cancel ' || tasks.id || ' or request it again'
               FROM claim_waits JOIN tasks ON tasks.id = claim_waits.task
               WHERE julianday(claim_waits.since) <= julianday('now', '-15 minutes')
                 AND NOT EXISTS (SELECT 1 FROM log_link)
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

mod asks;
mod desk;
mod flows;
mod inbox;
mod print;
mod queue;
mod runs;
mod task;
mod tasks;

pub use asks::*;
pub use desk::*;
pub use flows::*;
pub use inbox::*;
pub use print::*;
pub use queue::*;
pub use runs::*;
pub use task::*;
pub use tasks::*;
