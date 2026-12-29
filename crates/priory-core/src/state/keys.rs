use super::*;
use std::collections::BTreeSet;

/// The events a task's subscription to its own key carries: what people say, edit, close and take
/// out of a view. Checks,
/// labels and pushes stay with the checks gate and waits, since each would start a run.
pub(crate) const OWN_KEY: [&str; 11] = [
    "github.pull_request_review.submitted",
    "github.pull_request.comment",
    "github.pull_request_review_comment",
    CLOSED,
    "github.issues.comment",
    ISSUE_CLOSED,
    "linear.comment.created",
    "linear.issue.state_changed",
    "linear.issue.updated",
    "linear.issue.left",
    "slack.thread.replied",
];

/// `line`, after the place in the stack of `task` of the pull request `resources` names first, as
/// `#58, 2 of 3: <line>`.
pub(super) fn placed(
    tx: &Transaction,
    task: i64,
    resources: &[String],
    line: &str,
) -> rusqlite::Result<String> {
    let place = match resources.first() {
        Some(resource) => crate::stack::place(tx, task, resource)?,
        None => None,
    };
    Ok(place.map_or_else(|| line.to_owned(), |place| format!("{place}: {line}")))
}

/// Whether `task` subscribes to any of `resources` with no open wait on them: a wait on the
/// resource decides which of its events wake the task. Its own key's subscription takes only
/// events of `OWN_KEY` kinds. Feedback on a `closed` pull request takes the subscriptions its
/// close ended too. Check runs reach only a subscription the agent chose: an owner hears red ones
/// through `red::heard`, once per head.
pub(super) fn subscribes(
    tx: &Transaction,
    task: i64,
    resources: &[String],
    kind: &str,
    closed: bool,
) -> rusqlite::Result<bool> {
    let resources = serde_json::to_string(resources).expect("resources serialize");
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM (SELECT task, resource, chosen FROM subscriptions
             UNION ALL SELECT task, resource, chosen FROM closed_subscriptions WHERE ?4)
           WHERE task = ?1 AND resource IN (SELECT value FROM json_each(?2))
           AND (?3 OR chosen OR resource IS NOT (SELECT key FROM tasks WHERE id = ?1))
           AND (NOT ?5 OR chosen))
         AND NOT EXISTS (SELECT 1 FROM waits WHERE task = ?1 AND fired IS NULL AND withdrawn IS NULL
           AND resource IN (SELECT value FROM json_each(?2)))",
        params![
            task,
            resources,
            OWN_KEY.contains(&kind),
            closed,
            checks(kind)
        ],
        |row| row.get(0),
    )
}

/// Whether events of `kind` report check runs, which reach a running or subscribed task only
/// when it chose to hear them.
pub(super) fn checks(kind: &str) -> bool {
    [CHECKED, priory_intake::intake::CHECK_RUNS].contains(&kind)
}

/// Whether `task` chose, with `subscribe`, to hear every event of one of `resources`.
pub(super) fn chose(tx: &Transaction, task: i64, resources: &[String]) -> rusqlite::Result<bool> {
    let resources = serde_json::to_string(resources).expect("resources serialize");
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM subscriptions WHERE task = ?1 AND chosen
           AND resource IN (SELECT value FROM json_each(?2)))",
        params![task, resources],
        |row| row.get(0),
    )
}

/// The factory's bands, highest first, as the daemon last recorded them.
pub fn band_names(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare("SELECT name FROM bands ORDER BY rank")?
        .query_map([], |row| row.get(0))?
        .collect()
}

/// Refuses `band` with the factory's list when the factory has no band of that name.
pub fn check_band(db: &Connection, band: &str) -> Result<(), String> {
    let bands = band_names(db).map_err(|error| error.to_string())?;
    if bands.iter().any(|known| known == band) {
        return Ok(());
    }
    Err(format!("band `{band}` is not one of {}", bands.join(", ")))
}

/// Records the factory's bands, highest first, and its `[queue] age`, so listings and moves read
/// them without the factory.
pub(crate) fn bands(
    db: &mut Connection,
    bands: &[&str],
    age: Option<(Duration, usize)>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM bands", [])?;
    tx.execute("DELETE FROM aging", [])?;
    if let Some((every, top)) = age {
        tx.execute(
            "INSERT INTO aging (id, every, top) VALUES (1, ?1, ?2)",
            params![
                i64::try_from(every.as_secs()).unwrap_or(i64::MAX),
                top as i64
            ],
        )?;
    }
    for (rank, band) in bands.iter().enumerate() {
        tx.execute(
            "INSERT INTO bands (name, rank) VALUES (?1, ?2)",
            params![band, rank as i64],
        )?;
    }
    // Tasks from before bands have none: the last band is what a request without one gets.
    tx.execute(
        "UPDATE tasks SET band = ?1 WHERE band IS NULL",
        [bands.last()],
    )?;
    tx.commit()
}

/// Records `[patterns] least`, so the desk and `priory patterns` read it without the factory.
pub(crate) fn pattern_least(db: &Connection, least: u32) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO pattern_least (id, least) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET least = ?1 WHERE least IS NOT ?1",
        [least],
    )
    .map(drop)
}

/// Records `[queue] fair` and each lane's `weight`, so listings show the order the daemon starts
/// tasks in without the factory.
pub(crate) fn fairness(
    db: &mut Connection,
    fair: Option<Fair>,
    weights: &[(&str, u32)],
) -> rusqlite::Result<()> {
    let tx = db.transaction()?;
    match fair {
        Some(fair) => tx.execute(
            "INSERT INTO fairness (id, key) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET key = ?1",
            [match fair {
                Fair::Lane => "lane",
                Fair::Trigger => "trigger",
            }],
        ),
        None => tx.execute("DELETE FROM fairness", []),
    }?;
    tx.execute("DELETE FROM lane_weights", [])?;
    for (lane, weight) in weights {
        tx.execute(
            "INSERT INTO lane_weights (lane, weight) VALUES (?1, ?2)",
            rusqlite::params![lane, weight],
        )?;
    }
    tx.commit()
}

/// Records each workflow's human steps whose answer lets an irreversible step run, with the
/// options that let none run, so listings read an ask's risk without the factory.
pub(crate) fn irreversible_asks(
    db: &mut Connection,
    workflows: &BTreeMap<String, Loaded<Workflow>>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM irreversible_asks", [])?;
    tx.execute("DELETE FROM undoable_options", [])?;
    for (name, workflow) in workflows {
        for step in &workflow.value.steps {
            if let Some(lets) = explain::irreversible_step_after(&workflow.value, &step.id) {
                tx.execute(
                    "INSERT INTO irreversible_asks (workflow, step, lets) VALUES (?1, ?2, ?3)",
                    params![name, step.id, lets],
                )?;
                for option in explain::undoable_options(&workflow.value, &step.id) {
                    tx.execute(
                        "INSERT INTO undoable_options (workflow, step, option) VALUES (?1, ?2, ?3)",
                        params![name, step.id, option],
                    )?;
                }
            }
        }
    }
    tx.commit()
}

/// Records each workflow's steps whose asks only a person answers, with why, as
/// `explain::undelegable` says for an ask that runs no command, so the desk reads them without
/// the factory.
pub(crate) fn undelegable_asks(
    db: &mut Connection,
    workflows: &BTreeMap<String, Loaded<Workflow>>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM undelegable_asks", [])?;
    for (name, workflow) in workflows {
        for step in &workflow.value.steps {
            if let Some(why) = explain::undelegable(&workflow.value, &step.id, false) {
                tx.execute(
                    "INSERT INTO undelegable_asks (workflow, step, why) VALUES (?1, ?2, ?3)",
                    params![name, step.id, why],
                )?;
            }
        }
    }
    tx.commit()
}

/// Records each workflow's steps whose ask takes a person's written answer, and its model steps
/// that read one, so the answer path and the listings read them alike.
pub(crate) fn written_steps(
    db: &mut Connection,
    workflows: &BTreeMap<String, Loaded<Workflow>>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM written_steps", [])?;
    for (name, workflow) in workflows {
        for step in &workflow.value.steps {
            let model = step.decides == Decider::Model && step.debate.is_none();
            let asks = match step.decides {
                Decider::Human => Some("back"),
                _ if model => Some("redirect"),
                _ => None,
            };
            let reads = model && step.effect != Effect::Irreversible;
            if asks.is_some() || reads {
                tx.execute(
                    "INSERT INTO written_steps (workflow, step, asks, reads) VALUES (?1, ?2, ?3, ?4)",
                    params![name, step.id, asks, reads],
                )?;
            }
        }
    }
    tx.commit()
}

/// Records the stage of each workflow step, so a listing reads it without the factory. It writes
/// only the rows that change, since each write bumps the revision every page reads.
pub(crate) fn step_stages(
    db: &mut Connection,
    workflows: &BTreeMap<String, Loaded<Workflow>>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "CREATE TEMP TABLE IF NOT EXISTS loaded_stages (workflow TEXT, step TEXT, stage TEXT)",
        [],
    )?;
    tx.execute("DELETE FROM temp.loaded_stages", [])?;
    for (name, workflow) in workflows {
        for step in &workflow.value.steps {
            let (stage, _) = priory_factory::stage::stage(&workflow.value, step);
            tx.execute(
                "INSERT INTO temp.loaded_stages (workflow, step, stage) VALUES (?1, ?2, ?3)",
                params![name, step.id, stage.name()],
            )?;
        }
    }
    tx.execute_batch(
        "DELETE FROM step_stages WHERE NOT EXISTS (SELECT 1 FROM temp.loaded_stages AS loaded
           WHERE loaded.workflow = step_stages.workflow AND loaded.step = step_stages.step);
         INSERT INTO step_stages (workflow, step, stage)
           SELECT workflow, step, stage FROM temp.loaded_stages WHERE true
           ON CONFLICT (workflow, step) DO UPDATE SET stage = excluded.stage
           WHERE stage IS NOT excluded.stage;
         DELETE FROM temp.loaded_stages;",
    )?;
    tx.commit()
}

/// Records each workflow's `wake_band`, so a wake reads it without the factory.
pub(crate) fn wake_bands(
    db: &mut Connection,
    workflows: &BTreeMap<String, Loaded<Workflow>>,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM wake_bands", [])?;
    for (name, workflow) in workflows {
        if let Some(band) = &workflow.value.wake_band {
            tx.execute(
                "INSERT INTO wake_bands (workflow, band) VALUES (?1, ?2)",
                params![name, band],
            )?;
        }
    }
    tx.commit()
}

/// Fires every time wait whose instant passed and task wait whose task ended, and asks about each
/// done gate pending past the factory's `ci_timeout` or waiting on its base past its
/// `red_base_timeout`. `head` reads the commit a branch points to in
/// a worktree.
pub(crate) fn due(
    db: &mut Connection,
    factory: &Factory,
    head: &dyn Fn(&str, &str) -> Option<String>,
) -> rusqlite::Result<()> {
    let ci_timeout = factory
        .settings
        .as_ref()
        .and_then(|settings| settings.value.ci_timeout)
        .unwrap_or(crate::tools::CI_TIMEOUT);
    let red_base_timeout = factory
        .settings
        .as_ref()
        .and_then(|settings| settings.value.red_base_timeout)
        .unwrap_or(crate::red_base::RED_BASE_TIMEOUT);
    read_first(db, |tx| {
        crate::tools::due(tx)?;
        crate::tools::timed_out(tx, factory, ci_timeout)?;
        crate::red_base::timed_out(tx, factory, red_base_timeout)?;
        crate::hold::due(tx)?;
        crate::hold::merged(tx, factory, head)?;
        crate::tools::commitless(tx, factory)
    })
}

/// How many tasks with `key` ended: done, failed or dropped.
pub fn ended(db: &Connection, key: &str) -> rusqlite::Result<u64> {
    db.query_row(
        "SELECT count(*) FROM tasks WHERE key = ?1 AND state IN ('done', 'failed', 'dropped')",
        [key],
        |row| row.get::<_, i64>(0).map(i64::unsigned_abs),
    )
}

/// The query of `watched`.
const WATCHED: &str = "SELECT resource, since, rank FROM (
           SELECT 0 AS source, waits.id, waits.resource, coalesce(waits.since, waits.created) AS since,
             0 AS rank
           FROM waits
           JOIN tasks ON tasks.id = waits.task AND tasks.state NOT IN ('done', 'failed', 'dropped')
           WHERE waits.fired IS NULL AND waits.withdrawn IS NULL
           AND waits.kind IN ('linear_comment', 'linear_state', 'slack_reply', 'pull_request', 'checks', 'review')
           UNION ALL
           SELECT 1, holds.id, holds.resource, holds.created, 0 FROM holds
           JOIN tasks ON tasks.id = holds.task AND tasks.state NOT IN ('done', 'failed', 'dropped')
           WHERE holds.kind IN ('merge', 'issue') AND holds.released IS NULL
           AND (holds.met IS NULL OR holds.kind = 'issue')
           UNION ALL
           SELECT 2, subscriptions.rowid, subscriptions.resource, subscriptions.created,
             CASE WHEN tasks.state IN ('done', 'failed', 'dropped') THEN 2 ELSE 1 END
           FROM subscriptions
           JOIN tasks ON tasks.id = subscriptions.task AND (tasks.state NOT IN ('failed', 'dropped')
             -- A comment on the own key of an ended task's newest generation asks for a revive.
             OR (subscriptions.resource = tasks.key
               AND tasks.id = (SELECT max(id) FROM tasks AS newest WHERE newest.key = tasks.key)))
           -- Slack reads one thread per call, so an ended task's own thread is read for a week only.
           WHERE NOT (tasks.state IN ('done', 'failed', 'dropped') AND subscriptions.resource = tasks.key
             AND tasks.key GLOB 'slack:*' AND julianday('now') - julianday(tasks.changed) >= 7)
           -- Feedback reopens a done task for a week; after that its subscriptions only grow the list.
           AND NOT (tasks.state = 'done' AND julianday('now') - julianday(tasks.changed) >= ?1)
           UNION ALL
           SELECT 4, closed_subscriptions.rowid, closed_subscriptions.resource,
             closed_subscriptions.created, 3
           FROM closed_subscriptions JOIN tasks ON tasks.id = closed_subscriptions.task
           WHERE tasks.state NOT IN ('failed', 'dropped')
           -- A day past the reopen window, so a poll reads feedback written just inside it.
           AND NOT (tasks.state = 'done' AND julianday('now') - julianday(tasks.changed) >= ?1 + 1)
           AND EXISTS (SELECT 1 FROM inbox WHERE type = 'github.pull_request.closed'
             AND 'github:' || json_extract(data, '$.repo') || '#' || json_extract(data, '$.pull_request')
               -- The `+` drops the column's text affinity, which would keep `inbox_closed_pulls` unused.
               = +closed_subscriptions.resource)
           UNION ALL
           -- A pull request a task done inside the reopen window waited on: feedback on it reopens
           -- that task, so another runner leaves the feedback's request to this one.
           SELECT 7, waits.id, waits.resource, tasks.changed, 2 FROM waits
           JOIN tasks ON tasks.id = waits.task AND tasks.state = 'done'
           WHERE waits.kind = 'pull_request' AND julianday('now') - julianday(tasks.changed) < ?1
           UNION ALL
           -- A Linear pool item, whose label edits change the zone the picker reads.
           SELECT 5, pool_items.rowid, pool_items.key, pool_items.entered, 2 FROM pool_items
           WHERE pool_items.key GLOB 'linear:*'
           UNION ALL
           -- A deploy hold: its pull request until it merges, then its commit in its environment.
           SELECT 6, holds.id,
             CASE WHEN d.sha IS NULL THEN 'github:' || d.repo || '#' || d.pull_request
               ELSE 'github:' || d.repo || '@deploy:' || d.environment || ':' || d.sha END,
             holds.created, 0
           FROM holds JOIN deploy_holds AS d ON d.hold = holds.id
           JOIN tasks ON tasks.id = holds.task AND tasks.state NOT IN ('done', 'failed', 'dropped')
           WHERE holds.released IS NULL AND holds.met IS NULL
           UNION ALL
           SELECT 3, owns.rowid, owns.resource, tasks.changed,
             CASE WHEN tasks.state IN ('done', 'failed', 'dropped') THEN 2 ELSE 1 END FROM owns
           JOIN tasks ON tasks.id = owns.task
           WHERE owns.resource GLOB 'github:*@*' AND (tasks.state NOT IN ('done', 'failed', 'dropped')
             OR (tasks.state = 'done' AND julianday('now') - julianday(tasks.changed) < 10.0 / 1440
               -- The `+` drops the column's text affinity, which would keep `inbox_by_branch` unused.
               AND NOT EXISTS (SELECT 1 FROM inbox WHERE inbox.outcome != 'outsider' AND +owns.resource =
                 'github:' || json_extract(inbox.data, '$.repo') || '@' || json_extract(inbox.data, '$.head_branch'))))
         ) WHERE since IS NOT NULL ORDER BY source, id";

/// The resource and the agent's last prompt of each open wait that the intake polls for, then the
/// pull request or Linear issue and creation time of each unmet merge condition and each issue
/// condition of an open hold, met or not, then each subscription of a task that has not failed or
/// been dropped, nor been done for 7 days, and the own key of the newest task on a key that failed or
/// was dropped, then the branch of each
/// active task, or of a task done in the last 10 minutes whose branch no event named yet, so the
/// intake sees a pull request its worker opened itself, then each pull request whose close ended a
/// subscription of a task still active or done for under 8 days, then each pull request a task
/// done for under 7 days waited on, then each Linear issue a pool
/// holds, from its entry on, then each open deploy hold's pull request until it merges and its
/// commit in its environment after. Each comes with its rank: 0 for an open wait or hold, 1 for an active
/// task, 2 for one that ended or a pool item, 3 for a closed pull request, whose feedback the intake
/// reads.
pub fn watched(db: &Connection) -> rusqlite::Result<Vec<(String, String, u8)>> {
    db.prepare(WATCHED)?
        .query_map([CLOSED_FEEDBACK_DAYS], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect()
}

/// The merged pull requests of a task or an open runbook, the pull request's repository, number, head and base branch,
/// merge commit and merge time, merged since `since` and with no check run event at the merge
/// commit that saw every check complete: the commits the intake still reads check runs at.
pub fn merges(db: &Connection, since: &str) -> rusqlite::Result<Vec<priory_intake::intake::Merge>> {
    db.prepare(&format!(
        "SELECT DISTINCT json_extract(data, '$.repo'), json_extract(data, '$.pull_request'),
           json_extract(data, '$.head_branch'), json_extract(data, '$.base_branch'),
           json_extract(data, '$.merge_commit'), time
         FROM inbox closed
         WHERE type = ?1 AND json_extract(data, '$.merged') = 1 AND time >= ?2
         AND json_extract(data, '$.merge_commit') IS NOT NULL
         AND (EXISTS (SELECT 1 FROM pull_requests WHERE resource = 'github:'
               || json_extract(closed.data, '$.repo') || '#' || json_extract(closed.data, '$.pull_request'))
           OR EXISTS (SELECT 1 FROM owns WHERE resource = 'github:'
               || json_extract(closed.data, '$.repo') || '@' || json_extract(closed.data, '$.head_branch'))
           OR EXISTS (SELECT 1 FROM runbook_pull_requests AS pull
             JOIN runbooks ON runbooks.key = pull.batch AND runbooks.closed IS NULL
             WHERE pull.pull_request = 'github:'
               || json_extract(closed.data, '$.repo') || '#' || json_extract(closed.data, '$.pull_request')))
         AND NOT EXISTS (SELECT 1 FROM inbox WHERE type = ?3
           AND json_extract(data, '$.repo') = json_extract(closed.data, '$.repo')
           AND json_extract(data, '$.head_sha') = json_extract(closed.data, '$.merge_commit')
           AND json_extract(data, '$.pending') = 0
           -- A crash may have stored the passing events of the batch and not the failing ones.
           AND json_extract(data, '$.failing') <= (SELECT count(*) FROM inbox AS red
             WHERE red.type = ?3 AND json_extract(red.data, '$.repo') = json_extract(closed.data, '$.repo')
             AND json_extract(red.data, '$.head_sha') = json_extract(closed.data, '$.merge_commit')
             AND {}))
         ORDER BY time",
        crate::route::COUNTED_RED
    ))?
    .query_map(params![CLOSED, since, CHECKED], |row| {
        Ok(priory_intake::intake::Merge {
            repo: row.get(0)?,
            pull_request: row.get::<_, i64>(1)? as u64,
            head_branch: row.get(2)?,
            base_branch: row.get(3)?,
            commit: row.get(4)?,
            time: row.get(5)?,
        })
    })?
    .collect()
}

/// Fires the disk waits the free disk that `free` measures satisfies; measures only while one is open.
pub(crate) fn disk_due(
    db: &mut Connection,
    free: impl FnOnce() -> Option<u64>,
) -> rusqlite::Result<()> {
    let open = db
        .query_row(
            "SELECT 1 FROM waits WHERE kind = 'disk' AND fired IS NULL AND withdrawn IS NULL",
            [],
            |_| Ok(()),
        )
        .optional()?;
    let Some(free) = open.and_then(|()| free()) else {
        return Ok(());
    };
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    crate::tools::disk_due(&tx, free)?;
    tx.commit()
}

/// The active task whose own key is `key`, or the oldest batch part of it, keyed `<key>.<part>`:
/// owning the key as a resource is not enough.
pub(crate) fn keyed(tx: &Transaction, key: Option<&String>) -> rusqlite::Result<Option<Task>> {
    tx.query_row(
        "SELECT id FROM tasks WHERE (key = ?1 OR batch IS NOT NULL
           AND substr(key, 1, length(?1) + 1) = ?1 || '.' AND batch_entry IS NOT NULL)
         AND state NOT IN ('done', 'failed', 'dropped') ORDER BY key != ?1, id LIMIT 1",
        [key],
        |row| Ok(Task { id: row.get(0)? }),
    )
    .optional()
}

/// The tasks a comment trigger's task request joins: the one its source event reached, kept or
/// reopened, then every active task that owns its pull request. A task that only waits on the pull
/// request is none of them, unless the event reopened it.
pub(super) fn joined(
    tx: &Transaction,
    message: &Message,
    resources: &[String],
) -> rusqlite::Result<Vec<Task>> {
    let reached = tx
        .query_row(
            "SELECT task, outcome = 'reopened' FROM inbox WHERE id = ?1 AND task IS NOT NULL",
            [message.data["source"].as_str()],
            |row| Ok((Task { id: row.get(0)? }, row.get(1)?)),
        )
        .optional()?;
    let owners = owners(tx, resources)?.into_iter().map(|task| (task, false));
    let mut joined = Vec::new();
    for (task, reopened) in reached.into_iter().chain(owners) {
        if reopened || !only_waits(tx, task.id, resources)? {
            joined.push(task);
        }
    }
    Ok(joined)
}

/// The pull requests and issues an active task works on, more than by waiting for a merge.
pub(crate) fn worked(db: &Connection) -> rusqlite::Result<BTreeSet<String>> {
    db.prepare(&format!(
        "SELECT DISTINCT held.resource FROM owned AS held JOIN tasks ON tasks.id = held.task
         WHERE tasks.state NOT IN ('done', 'failed', 'dropped')
         AND held.resource GLOB 'github:*#*' AND NOT {WAITS_ONLY}"
    ))?
    .query_map([], |row| row.get(0))?
    .collect()
}

/// Whether a comment's task request `message` joins a task here: the one its comment reached, an
/// active one that owns its pull request, or the done one a screened comment's request reopens.
pub(crate) fn joins(
    tx: &Transaction,
    message: &Message,
    factory: &Factory,
) -> rusqlite::Result<bool> {
    Ok(!joined(tx, message, &route::resources(message))?.is_empty()
        || crate::screened::reopenable(tx, message, factory)?.is_some())
}

/// Whether the newest task keyed `key` failed or was dropped. A trial from `priory trigger try`
/// does not count, so cancelling one leaves the trigger's real feedback to start a task.
pub(super) fn key_ended(tx: &Transaction, key: Option<&String>) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT 1 FROM tasks WHERE key = ?1 AND state IN ('failed', 'dropped')
         AND id = (SELECT max(id) FROM tasks AS newest WHERE newest.key = ?1
           AND NOT EXISTS (SELECT 1 FROM staged_tasks WHERE staged_tasks.task = newest.id))",
        [key],
        |_| Ok(()),
    )
    .optional()
    .map(|found| found.is_some())
}

/// The active task that owns any of `resources`: one whose own key is among them, else the oldest.
pub(crate) fn owner(tx: &Connection, resources: &[String]) -> rusqlite::Result<Option<Task>> {
    Ok(owners(tx, resources)?.into_iter().next())
}

/// An SQL condition on `held`, a row of `owned`: its task holds the resource only through
/// `pull_request` waits, so it does no work there. A `checks` or `review` wait names the pull
/// request a task works on, as `steps::pull_request` reads it, and so do its key, a pull request
/// it opened, claimed, linked or acted on, a subscription, open or ended by a close, and taking
/// up a task that made it.
pub(crate) const WAITS_ONLY: &str = "(coalesce((SELECT min(waits.kind = 'pull_request') FROM waits
    WHERE waits.task = held.task AND waits.resource = held.resource), 0) = 1
  AND NOT EXISTS (SELECT 1 FROM tasks AS waiter WHERE waiter.id = held.task
    AND waiter.key = held.resource)
  AND NOT EXISTS (SELECT 1 FROM pull_requests WHERE pull_requests.task = held.task
    AND pull_requests.resource = held.resource)
  AND NOT EXISTS (SELECT 1 FROM pull_request_links WHERE pull_request_links.task = held.task
    AND pull_request_links.resource = held.resource)
  AND NOT EXISTS (SELECT 1 FROM actions WHERE actions.task = held.task
    AND actions.pull_request = held.resource)
  AND NOT EXISTS (SELECT 1 FROM subscriptions WHERE subscriptions.task = held.task
    AND subscriptions.resource = held.resource)
  AND NOT EXISTS (SELECT 1 FROM closed_subscriptions WHERE closed_subscriptions.task = held.task
    AND closed_subscriptions.resource = held.resource)
  AND NOT EXISTS (SELECT 1 FROM relations JOIN pull_requests AS made ON made.task = relations.other
    WHERE relations.task = held.task AND relations.kind = 'takes-up'
    AND made.resource = held.resource))";

/// Whether `task` holds those of `resources` it owns only through waits.
pub(crate) fn only_waits(
    tx: &Connection,
    task: i64,
    resources: &[String],
) -> rusqlite::Result<bool> {
    let resources = serde_json::to_string(resources).expect("resources serialize");
    tx.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM owned AS held WHERE held.task = ?1
               AND held.resource IN (SELECT value FROM json_each(?2)))
             AND NOT EXISTS (SELECT 1 FROM owned AS held WHERE held.task = ?1
               AND held.resource IN (SELECT value FROM json_each(?2)) AND NOT {WAITS_ONLY})"
        ),
        params![task, resources],
        |row| row.get(0),
    )
}

/// Why `task` cannot take `resource`: another task works on it and `task` does not own it yet. A
/// `pull_request` wait, `merge_wait`, claims no work, so no task refuses it, and a task that only
/// waits on `resource` refuses nothing.
pub(crate) fn taken(
    tx: &Transaction,
    task: i64,
    resource: &str,
    merge_wait: bool,
) -> rusqlite::Result<Option<String>> {
    let resources = [resource.to_owned()];
    let owns = tx
        .query_row(
            "SELECT 1 FROM owned WHERE task = ?1 AND resource = ?2",
            params![task, resource],
            |_| Ok(()),
        )
        .optional()?;
    if owns.is_some() || merge_wait {
        return Ok(None);
    }
    for other in owners(tx, &resources)? {
        if other.id != task && !only_waits(tx, other.id, &resources)? {
            return Ok(Some(format!(
                "{resource} belongs to task {}, not this one",
                other.id
            )));
        }
    }
    Ok(None)
}

/// Every active task that owns any of `resources`, in the order `owner` ranks them. The oldest
/// active batch part of a resource, keyed `<resource>.<part>`, owns it too, and only that part.
/// Subscribes task `id` to the issue, pull request or thread of a request whose `pre` script
/// printed another `key`, so that resource's own events, which name no printed key, still reach it.
pub(super) fn merged(tx: &Transaction, id: i64, message: &Message) -> rusqlite::Result<()> {
    if message.kind != route::TASK_REQUESTED {
        return Ok(());
    }
    let Some(resource) = message.data["pre"]["key"]["from"]
        .as_str()
        .and_then(crate::subscribe::resource)
    else {
        return Ok(());
    };
    tx.execute(
        "INSERT OR IGNORE INTO subscriptions (task, resource, created) VALUES (?1, ?2,
           min(strftime('%Y-%m-%dT%H:%M:%SZ', ?3, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now')))",
        params![id, resource, message.time.as_second()],
    )
    .map(drop)
}

pub(super) fn owners(tx: &Connection, resources: &[String]) -> rusqlite::Result<Vec<Task>> {
    let resources = serde_json::to_string(resources).expect("resources serialize");
    tx.prepare(
        "SELECT DISTINCT tasks.id, tasks.key IN (SELECT value FROM json_each(?1)) AS keyed
         FROM tasks WHERE tasks.state NOT IN ('done', 'failed', 'dropped')
         AND (tasks.id IN (SELECT task FROM owned WHERE resource IN (SELECT value FROM json_each(?1)))
           OR tasks.id = (SELECT min(part.id) FROM tasks AS part, json_each(?1) AS named
             WHERE part.batch_entry IS NOT NULL
             AND part.state NOT IN ('done', 'failed', 'dropped')
             AND substr(part.key, 1, length(named.value) + 1) = named.value || '.'))
         ORDER BY keyed DESC, tasks.id",
    )?
    .query_map([resources], |row| Ok(Task { id: row.get(0)? }))?
    .collect()
}

/// The newest task in any state that owns `resource`, by key, claim, wait or subscription, or the
/// newest active task that owns `branch`, the resource of its pull request's head branch.
pub fn any_owner(
    db: &Connection,
    resource: &str,
    branch: Option<&str>,
) -> rusqlite::Result<Option<i64>> {
    db.query_row(
        "SELECT coalesce((SELECT max(task) FROM owned WHERE resource = ?1),
           (SELECT max(owns.task) FROM owns JOIN tasks ON tasks.id = owns.task
            WHERE owns.resource = ?2 AND tasks.state NOT IN ('done', 'failed', 'dropped')))",
        params![resource, branch],
        |row| row.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watched_closed_pull_requests_are_looked_up_by_the_closed_pulls_index() {
        let db = memory();

        let plan = query_plan(&db, WATCHED);

        assert!(
            plan.contains("INDEX inbox_closed_pulls"),
            "without it each pass builds an index over the inbox:\n{plan}"
        );
        assert!(!plan.contains("AUTOMATIC"), "{plan}");
    }

    #[test]
    fn a_done_tasks_branch_is_looked_up_by_the_branch_index() {
        let db = memory();

        let plan = query_plan(&db, WATCHED);

        assert!(
            plan.contains("SEARCH inbox USING INDEX inbox_by_branch"),
            "without it each task done in the last 10 minutes reads the whole inbox:\n{plan}"
        );
    }
}
