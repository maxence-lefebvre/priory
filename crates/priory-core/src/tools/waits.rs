use super::*;

pub(super) fn open_wait(tx: &Transaction, run: i64) -> rusqlite::Result<Option<i64>> {
    tx.query_row(
        "SELECT id FROM waits WHERE run = ?1 AND fired IS NULL AND withdrawn IS NULL",
        [run],
        |row| row.get(0),
    )
    .optional()
}

const CONDITIONS: &str =
    "pull_request, checks, review, time, task, linear_comment, linear_state, slack_reply or disk";

/// What a resource wait names: its resource, and the head or the state it wants.
type Named = (String, Option<String>, Option<String>);

/// The resource `on` names for a resource wait of `kind`, with its head or state.
fn named(kind: &str, on: &Value) -> Result<Named, String> {
    let text = |field: &str| on[field].as_str().filter(|value| !value.is_empty());
    match kind {
        "pull_request" | "checks" | "review" => {
            let (Some(repo), Some(number)) = (text("repo"), on["pull_request"].as_u64()) else {
                return Err(format!(
                    "a {kind} wait needs repo, as owner/name, and pull_request, a number"
                ));
            };
            let head = match &on["head_sha"] {
                Value::Null => None,
                Value::String(head) if kind == "checks" => Some(full_sha(head)?),
                _ => return Err("head_sha must be a commit, on a checks wait only".into()),
            };
            Ok((route::pull_request(repo, number), head, None))
        }
        "linear_comment" | "linear_state" => {
            let state = text("state").filter(|_| kind == "linear_state");
            match (text("issue"), state) {
                (Some(issue), None) if kind == "linear_comment" => {
                    Ok((format!("linear:{issue}"), None, None))
                }
                (Some(issue), Some(state)) => {
                    Ok((format!("linear:{issue}"), None, Some(state.to_owned())))
                }
                _ if kind == "linear_comment" => {
                    Err("a linear_comment wait needs issue, such as ENG-7".into())
                }
                _ => Err(
                    "a linear_state wait needs issue, such as ENG-7, and state, such as Done"
                        .into(),
                ),
            }
        }
        _ => match (text("channel"), text("thread_ts")) {
            (Some(channel), Some(thread)) => Ok((format!("slack:{channel}:{thread}"), None, None)),
            _ => Err(
                "a slack_reply wait needs channel, such as C0123, and thread_ts, the ts of the thread's first message"
                    .into(),
            ),
        },
    }
}

/// The resource a `subscribe` or `unsubscribe` condition names: a pull request, a Linear issue or
/// a Slack thread.
pub(crate) fn resource(on: &Value) -> Result<String, String> {
    match on["type"].as_str().unwrap_or_default() {
        kind @ ("pull_request" | "checks" | "review" | "linear_comment" | "slack_reply") => {
            named(kind, on).map(|(resource, ..)| resource)
        }
        "linear_state" => named("linear_comment", on).map(|(resource, ..)| resource),
        kind => Err(format!(
            "cannot subscribe to {kind:?}: subscribe to pull_request, checks, review, linear_comment, linear_state or slack_reply"
        )),
    }
}

/// Stores a wait on each condition of `on` or `any`, and fires the first that already holds: an
/// event since the agent's last prompt, a passed time or an ended task. The daemon reads the
/// current states it can afterwards, outside this call (see `readable`). Also returns the tmux
/// session of a run that a merge the catch-up judged ended, to kill once the agent has its reply.
pub(super) fn wait(
    tx: &Transaction,
    run: &Run,
    arguments: &Value,
    factory: &Factory,
) -> rusqlite::Result<(Result<String, String>, Option<String>)> {
    let conditions = match conditions(arguments) {
        Ok(conditions) => conditions,
        Err(error) => return Ok((Err(error), None)),
    };
    let mut ids = Vec::new();
    for on in conditions {
        match condition(tx, run, on)? {
            Ok(id) => ids.push(id.to_string()),
            Err(error) => return Ok((Err(error), None)),
        }
    }
    let ids = ids.join(", ");
    let (caught, kill) = catch_up(tx, run.task, factory)?;
    if !caught {
        due(tx)?;
    }
    let fired = tx
        .query_row(
            &format!("SELECT id FROM waits WHERE id IN ({ids}) AND fired IS NOT NULL"),
            [],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    let reply = match fired {
        Some(id) if caught => format!(
            "wait {id} already holds: end your turn; the event that satisfies it is your next prompt"
        ),
        Some(id) => format!("wait {id} already holds: end your turn; your next prompt says so"),
        None if !ids.contains(',') => format!(
            "wait {ids} stored: end your turn now; Priory wakes you with the event that satisfies it"
        ),
        None => format!(
            "waits {ids} stored: end your turn now; Priory wakes you with the first event that satisfies one of them"
        ),
    };
    Ok((Ok(reply), kill))
}

/// The conditions of a wait call: `on`, one condition, or `any`, a list of them.
fn conditions(arguments: &Value) -> Result<&[Value], String> {
    match (&arguments["on"], &arguments["any"]) {
        (on, Value::Null) => Ok(std::slice::from_ref(on)),
        (Value::Null, Value::Array(any)) if !any.is_empty() => Ok(any),
        _ => Err(
            "wait takes either on, one condition, or any, a non-empty list of conditions".into(),
        ),
    }
}

/// An open wait's id, kind, resource, age in seconds, and whether it is the daemon's checks gate.
pub(crate) type Readable = (i64, String, String, i64, bool);

/// The open waits whose current state the daemon can read: a Linear state, as `linear:<issue>`,
/// and a pull request of a pull request, checks or review wait, or of the daemon's checks gate, as
/// `github:<owner/name>#<number>`.
pub(crate) fn readable(db: &Connection) -> rusqlite::Result<Vec<Readable>> {
    db.prepare(
        "SELECT waits.id, waits.kind, waits.resource,
           CAST((julianday('now') - julianday(waits.created)) * 86400 AS INTEGER), waits.daemon
         FROM waits JOIN tasks ON tasks.id = waits.task
         WHERE waits.fired IS NULL AND waits.withdrawn IS NULL
         AND (waits.kind IN ('linear_state', 'pull_request', 'checks', 'review') AND NOT waits.daemon
           OR waits.kind = 'checks' AND waits.daemon)
         AND tasks.state NOT IN ('done', 'failed', 'dropped') ORDER BY waits.id",
    )?
    .query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
    })?
    .collect()
}

/// Fires the wait `wait` if `current`, the state the daemon read for its condition, already
/// satisfies it: a Linear issue in the wanted state, or a pull request merged or closed. A wait
/// that fired or was withdrawn meanwhile stays as it is.
pub(crate) fn read(db: &mut Connection, wait: i64, current: &str) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let found = tx
        .query_row(
            "SELECT waits.task, waits.kind, waits.resource, waits.state FROM waits
             JOIN tasks ON tasks.id = waits.task
             WHERE waits.id = ?1 AND tasks.state NOT IN ('done', 'failed', 'dropped')",
            [wait],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((task, kind, resource, state)) = found else {
        return Ok(());
    };
    let line = match kind.as_str() {
        "linear_state" if state.as_deref() == Some(current) => {
            format!(
                "{} is already {current}",
                resource.trim_start_matches("linear:")
            )
        }
        "pull_request" | "checks" | "review" if current != "OPEN" => {
            format!("{resource} is already {}", current.to_lowercase())
        }
        _ => return Ok(()),
    };
    fire(&tx, wait, task, &format!("wait {wait} fired: {line}"), None)?;
    tx.commit()
}

/// Gives task `?1` the ignored events of resource `?3` since its wait `?2`'s prompt.
pub(crate) const KEEP_IGNORED: &str = "UPDATE inbox SET task = ?1, outcome = 'kept'
     WHERE outcome = 'ignored' AND task IS NULL
     AND julianday(time) >= julianday((SELECT since FROM waits WHERE id = ?2))
     AND ?3 = CASE
       WHEN type LIKE 'linear.%' THEN 'linear:' || json_extract(data, '$.issue')
       WHEN type LIKE 'slack.%' THEN 'slack:' || json_extract(data, '$.channel') || ':'
         || coalesce(json_extract(data, '$.thread_ts'), json_extract(data, '$.ts'))
     END";

/// Stores a wait on the one condition `on` and returns its id.
fn condition(tx: &Transaction, run: &Run, on: &Value) -> rusqlite::Result<Result<i64, String>> {
    let kind = on["type"].as_str().unwrap_or_default();
    match kind {
        "pull_request" | "checks" | "review" | "linear_comment" | "linear_state"
        | "slack_reply" => {
            let (resource, head, state) = match named(kind, on) {
                Ok(named) => named,
                Err(error) => return Ok(Err(error)),
            };
            if let Some(refused) =
                crate::state::taken(tx, run.task, &resource, kind == "pull_request")?
            {
                return Ok(Err(refused));
            }
            tx.execute(
                "INSERT OR IGNORE INTO owns (task, resource) VALUES (?1, ?2)",
                params![run.task, resource],
            )?;
            // A Linear or Slack event reaches the task only once it waits, so the agent's last
            // prompt bounds it: an event at or after it counts, one before it does not.
            tx.execute(
                "INSERT INTO waits (task, run, kind, resource, head_sha, state, since)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, iif(?3 IN ('linear_comment', 'linear_state', 'slack_reply'),
                   coalesce((SELECT max(confirmed) FROM outbox WHERE task = ?1),
                     (SELECT started FROM runs WHERE id = ?2)), NULL))",
                params![run.task, run.id, kind, resource, head, state],
            )?;
            let id = tx.last_insert_rowid();
            // No task owned the resource before: its events since the last prompt were ignored.
            tx.execute(KEEP_IGNORED, params![run.task, id, resource])?;
            return Ok(Ok(id));
        }
        "time" => {
            let until = on["until"].as_str().unwrap_or_default();
            let at = match instant(tx, until)? {
                Ok(at) => at,
                Err(error) => return Ok(Err(error)),
            };
            tx.execute(
                "INSERT INTO waits (task, run, kind, until) VALUES (?1, ?2, 'time', ?3)",
                params![run.task, run.id, at],
            )?;
        }
        "task" => {
            let target = on["task"].as_i64().unwrap_or_default();
            let known = tx
                .query_row("SELECT 1 FROM tasks WHERE id = ?1", [target], |_| Ok(()))
                .optional()?;
            if known.is_none() || target == run.task {
                return Ok(Err(format!(
                    "task must name another task's id, not {}",
                    on["task"]
                )));
            }
            tx.execute(
                "INSERT INTO waits (task, run, kind, target) VALUES (?1, ?2, 'task', ?3)",
                params![run.task, run.id, target],
            )?;
        }
        "disk" => {
            let Some(gb) = on["gb"].as_f64().filter(|gb| gb.is_finite() && *gb > 0.0) else {
                return Ok(Err(
                    "a disk wait needs gb, the free disk in GB to wait for".into()
                ));
            };
            tx.execute(
                "INSERT INTO waits (task, run, kind, bytes) VALUES (?1, ?2, 'disk', ?3)",
                params![run.task, run.id, (gb * GB) as i64],
            )?;
        }
        other => {
            return Ok(Err(format!(
                "unknown condition {other:?}: wait on {CONDITIONS}"
            )));
        }
    }
    Ok(Ok(tx.last_insert_rowid()))
}

/// The instant `until` names: an RFC 3339 instant, or a duration from now such as `2 hours`.
pub(crate) fn instant(tx: &Transaction, until: &str) -> rusqlite::Result<Result<String, String>> {
    let at: Option<String> = match until.parse::<herdr_bus::Timestamp>() {
        Ok(instant) => tx.query_row(
            "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1)",
            [instant.to_string()],
            |row| row.get(0),
        )?,
        // The `+` refuses the SQLite modifiers that are not durations, such as `start of day`.
        Err(_) => tx.query_row(
            "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+' || ?1)",
            [until],
            |row| row.get(0),
        )?,
    };
    Ok(at.ok_or_else(|| {
        format!(
            "until {until:?} is neither an RFC 3339 instant nor a duration such as 30 seconds, 5 minutes or 2 hours"
        )
    }))
}

/// Fires the task's open wait on the first event since the agent's last prompt that satisfies it,
/// on which none of its waits fired: one it kept and was not typed yet, or one another task kept
/// since that prompt. Says whether one did, with the tmux session of a run its firing ended.
fn catch_up(tx: &Transaction, task: i64, factory: &Factory) -> rusqlite::Result<Fired> {
    let mut candidates = Vec::new();
    {
        let mut statement = tx.prepare(
            "SELECT inbox.seq FROM inbox LEFT JOIN outbox ON outbox.id = inbox.outbox
             WHERE inbox.outcome = 'kept'
             AND (inbox.task = ?1 AND (inbox.outbox IS NULL OR outbox.state = 'queued')
               OR inbox.task IS NOT ?1 AND julianday(inbox.time) >= julianday(coalesce(
                 (SELECT max(confirmed) FROM outbox WHERE task = ?1),
                 (SELECT max(started) FROM runs WHERE task = ?1))))
             AND inbox.seq NOT IN (SELECT inbox FROM waits WHERE task = ?1 AND inbox IS NOT NULL)
             ORDER BY inbox.seq",
        )?;
        let mut rows = statement.query([task])?;
        while let Some(row) = rows.next()? {
            candidates.push(row.get::<_, i64>(0)?);
        }
    }
    for seq in candidates {
        let fired = event(tx, task, seq, factory)?;
        if fired.0 {
            return Ok(fired);
        }
    }
    Ok((false, None))
}

/// Whether the inbox first saw `head` on the pull request `resource` after it first saw `pinned`,
/// so `head` replaced it. A late check of an older head is never newer.
fn newer_head(
    tx: &Transaction,
    resource: &str,
    pinned: &str,
    head: &str,
) -> rusqlite::Result<bool> {
    tx.query_row(
        "WITH seen AS (SELECT seq, json_extract(data, '$.head_sha') AS head FROM inbox
           WHERE 'github:' || json_extract(data, '$.repo') || '#'
             || json_extract(data, '$.pull_request') = ?1)
         SELECT coalesce((SELECT min(seq) FROM seen WHERE head = ?3)
           > (SELECT min(seq) FROM seen WHERE head = ?2), 0)",
        params![resource, pinned, head],
        |row| row.get(0),
    )
}

/// Whether a wait fired, and the tmux session of a run its firing ended, to kill once committed.
pub(crate) type Fired = (bool, Option<String>);

/// Fires the first of the task's open waits that the inbox entry `seq` satisfies, and says whether
/// one did.
pub(crate) fn event(
    tx: &Transaction,
    task: i64,
    seq: i64,
    factory: &Factory,
) -> rusqlite::Result<Fired> {
    let open = tx
        .prepare(
            "SELECT waits.id, waits.kind, waits.resource, waits.head_sha, waits.state,
               waits.since, waits.daemon, waits.created FROM waits
             JOIN tasks ON tasks.id = waits.task
             WHERE waits.task = ?1 AND waits.fired IS NULL AND waits.withdrawn IS NULL
             AND tasks.state NOT IN ('done', 'failed', 'dropped') ORDER BY waits.id",
        )?
        .query_map([task], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, bool>(6)?,
                row.get::<_, String>(7)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (wait, kind, resource, head, state, since, daemon, created) in open {
        let Some(resource) = resource else {
            continue;
        };
        let (kind_of_event, subject, data, after, kept, later): (
            String,
            Option<String>,
            String,
            bool,
            bool,
            bool,
        ) = tx.query_row(
            "SELECT type, subject, data, coalesce(julianday(time) >= julianday(?2), 1), task IS ?3,
               julianday(time) >= julianday(?4)
                 FROM inbox WHERE seq = ?1",
            params![seq, since, task, created],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )?;
        let mut line = crate::state::line(&kind_of_event, subject.as_deref(), &data);
        let data: Value = serde_json::from_str(&data).expect("inbox data is JSON");
        // It reaches the task with the next prompt that wakes it for another reason.
        // A person's review that Priory copied to GitHub reached the task when it was sent.
        let copy = priory_intake::intake::FEEDBACK.contains(&kind_of_event.as_str())
            && data["copy"] == true;
        if crate::decision::settled(&data) || copy {
            continue;
        }
        let on = data["repo"]
            .as_str()
            .zip(data["pull_request"].as_u64())
            .map(|(repo, number)| route::pull_request(repo, number));
        let reviewed = kind_of_event == REVIEWED && data["agent"] != true;
        // Each pull request of a stack has its own gate, which only its events decide.
        if daemon && on.as_deref() != Some(resource.as_str()) {
            // A merged pull request's gate already fired, so a person's feedback on it fires the
            // lowest open one, which is this one since gates are visited in id order.
            let Some(on) = on else {
                continue;
            };
            if !merged_in_stack(tx, task, &on)? {
                continue;
            }
            let place = crate::stack::place(tx, task, &on)?;
            let said = feedback(&on, place.as_deref(), &kind_of_event, &data)
                .filter(|_| later || reviewed || not_agents(&data))
                .filter(|_| !settles(&kind_of_event, &data));
            let Some(said) = said else {
                continue;
            };
            fire(
                tx,
                wait,
                task,
                &format!("wait {wait} fired: {said}"),
                Some(seq),
            )?;
            return Ok((true, None));
        }
        // A comment written before the wait, such as the agent's own, wakes nothing.
        let place = crate::stack::place(tx, task, &resource)?;
        let said = feedback(&resource, place.as_deref(), &kind_of_event, &data)
            .filter(|_| later || reviewed || not_agents(&data));
        if daemon {
            let Some(said) = said.filter(|_| !settles(&kind_of_event, &data)) else {
                // Each gate on the pull request judges the event, as an older one may not fire.
                let fired = judge(tx, wait, factory)?;
                if fired.0 {
                    return Ok(fired);
                }
                continue;
            };
            fire(
                tx,
                wait,
                task,
                &format!("wait {wait} fired: {said}"),
                Some(seq),
            )?;
            return Ok((true, None));
        }
        let wanted = head.as_deref().or(state.as_deref());
        let moved = match (kind.as_str(), head.as_deref(), data["head_sha"].as_str()) {
            // A red newer head reaches the agent as red CI, so only green checks fire it here.
            ("checks", Some(pinned), Some(at)) if said.is_none() && pinned != at => {
                kind_of_event == CHECKED
                    && data["pending"].as_u64() == Some(0)
                    && data["failing"].as_u64() == Some(0)
                    && on.as_deref() == Some(resource.as_str())
                    && newer_head(tx, &resource, pinned, at)?
            }
            _ => false,
        };
        if moved {
            line = format!(
                "wait {wait} fired: the head of {resource} moved to {}, away from the commit {} the wait named\n{line}",
                data["head_sha"].as_str().unwrap_or_default(),
                head.as_deref().unwrap_or_default(),
            );
        }
        let woken = moved
            || match &said {
                Some(_) => ["pull_request", "review"].contains(&kind.as_str()),
                // A comment or reply written before the wait, such as the agent's own question, wakes nothing.
                None => {
                    !FEEDBACK.contains(&kind_of_event.as_str())
                        && (later || !["linear_comment", "slack_reply"].contains(&kind.as_str()))
                        && route::satisfies(&kind, &resource, wanted, &kind_of_event, &data)
                }
            };
        if !after || !woken {
            continue;
        }
        if let Some(said) = said {
            line = format!("wait {wait} fired: {said}");
        }
        if !kept {
            // Another task kept the event and its prompt: this one gets the line in a prompt of its own.
            mark_fired(tx, wait, Some(seq))?;
            let from = crate::state::outside(&kind_of_event, &data.to_string());
            let line = crate::state::marked(&line, from);
            wake_noting(tx, task, &line, None, open_asks(tx, wait)?.as_deref())?;
            return Ok((true, None));
        }
        fire(tx, wait, task, &line, Some(seq))?;
        return Ok((true, None));
    }
    Ok((false, None))
}
