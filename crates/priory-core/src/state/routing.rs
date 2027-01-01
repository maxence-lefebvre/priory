use super::*;

/// The desk line of a Linear view whose filter changed.
fn refiltered(data: &serde_json::Value) -> String {
    let count = |field: &str| data[field].as_array().map_or(0, Vec::len);
    let pools: Vec<&str> = data["pools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|pool| pool.as_str())
        .collect();
    let fed = match pools.as_slice() {
        [] => "with no task requested".to_string(),
        [pool] => format!("fed to pool {pool}"),
        pools => format!("fed to pools {}", pools.join(", ")),
    };
    format!(
        "view {} changed its filter: {} entered and {} left, {fed}",
        data["view"].as_str().unwrap_or_default(),
        priory_factory::plural(count("entered"), "issue", "issues"),
        count("left")
    )
}

/// Records `message` in the inbox and applies its route, in one transaction. A message
/// already in the inbox changes nothing. Returns the tmux sessions of the runs it ended, to kill.
pub(crate) fn handle(
    db: &mut Connection,
    message: &Message,
    trace: &crate::trace::Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let kill = routed(&tx, message, trace, counter)?;
    tx.commit()?;
    Ok(kill)
}

/// Handles `message` as `consumer` read it from the log, as `handle` does, unless `consumer`
/// handled it already: then it returns `None` and changes nothing.
pub(crate) fn handle_drained(
    db: &mut Connection,
    consumer: &str,
    message: &Message,
    trace: &crate::trace::Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Option<Vec<String>>, Box<dyn std::error::Error>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !super::drains(&tx, consumer, message)? {
        return Ok(None);
    }
    let kill = routed(&tx, message, trace, counter)?;
    tx.commit()?;
    Ok(Some(kill))
}

/// Routes `message` in `tx`, or records a schedule's late request, and returns the tmux sessions
/// to kill once it commits.
fn routed(
    tx: &Transaction,
    message: &Message,
    trace: &crate::trace::Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    match skipped_late(tx, message, trace)? {
        true => Ok(Vec::new()),
        false => handle_in(tx, message, trace, counter),
    }
}

/// Records `message` in `tx` and routes it, returning the tmux sessions to kill once it commits.
pub(crate) fn handle_in(
    tx: &Transaction,
    message: &Message,
    trace: &crate::trace::Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    // First and with one write: a runner reads every other runner's want every 2 minutes.
    if message.kind == priory_intake::intake::RUNNER_WANTED {
        crate::runners::wants::read(tx, message, trace)?;
        return Ok(Vec::new());
    }
    // A runner's watches would only fill the inbox: keep the other runners' newest instead.
    if message.kind == priory_intake::intake::WATCH_POSTED {
        crate::runners::posted(tx, message, trace)?;
        return Ok(Vec::new());
    }
    if message.kind == priory_intake::intake::TASK_POSTED {
        crate::runners::stories::mirror(tx, message, trace)?;
        return Ok(Vec::new());
    }
    if message.kind == priory_intake::intake::PICTURE_WANTED {
        let me = trace.runner.as_deref();
        let consumer = crate::runners::consumer(me);
        crate::runners::pictures::wanted(tx, &message.data, me, &consumer, trace.factory)?;
        return Ok(Vec::new());
    }
    if message.kind == priory_intake::intake::PICTURE_SENT {
        let me = trace.runner.as_deref();
        crate::runners::pictures::received(tx, &message.data, me, trace.factory)?;
        return Ok(Vec::new());
    }
    if message.kind == priory_intake::intake::DETAIL_WANTED {
        let me = trace.runner.as_deref();
        crate::runners::details::wanted(tx, message, me, trace.factory)?;
        return Ok(Vec::new());
    }
    if message.kind == priory_intake::intake::DETAIL_SENT {
        let me = trace.runner.as_deref();
        let consumer = crate::runners::consumer(me);
        crate::runners::details::received(tx, &message.data, me, &consumer, trace.factory)?;
        return Ok(Vec::new());
    }
    if message.kind == priory_intake::intake::SCREEN_WANTED {
        let me = trace.runner.as_deref();
        crate::runners::screens::wanted(tx, message, me, trace.factory)?;
        return Ok(Vec::new());
    }
    if message.kind == priory_intake::intake::SCREEN_SENT {
        let me = trace.runner.as_deref();
        let consumer = crate::runners::consumer(me);
        crate::runners::screens::received(tx, &message.data, me, &consumer, trace.factory)?;
        return Ok(Vec::new());
    }
    if message.kind == priory_intake::intake::REPORT_POSTED {
        let me = trace.runner.as_deref();
        crate::runners::reports::mirror(tx, &message.data, me, trace.factory)?;
        return Ok(Vec::new());
    }
    if message.kind == priory_intake::intake::ABBOT_STATUS {
        let me = trace.runner.as_deref();
        crate::runners::abbots::mirror(tx, &message.data, me, trace.factory)?;
        return Ok(Vec::new());
    }
    let seen = tx
        .query_row(
            "SELECT 1 FROM inbox WHERE id = ?1",
            [message.id.to_string()],
            |_| Ok(()),
        )
        .optional()?;
    if seen.is_some() {
        return Ok(Vec::new());
    }
    // Every runner reads every request: the one that holds the ask binds its approval.
    // A fault there leaves the approval unbound, so the task's step asks: the message still routes.
    if let Err(error) = crate::plan::carried::bind(tx, message, trace.runner.as_deref()) {
        eprintln!(
            "priory daemon: message {}: its approval does not bind: {error}",
            message.id
        );
    }
    // A copy that the intake could not tell, as after `gh`'s login changed, is a copy all the same.
    if message.data["copy"] != true && crate::reviews::copied(tx, &message.kind, &message.data)? {
        let mut copy = message.clone();
        copy.data["copy"] = serde_json::json!(true);
        copy.data["agent"] = serde_json::json!(true);
        return route_in(tx, &copy, trace, counter);
    }
    if let Some(kept) = crate::red::kept_timed_out(tx, message)? {
        return route_in(tx, &kept, trace, counter);
    }
    route_in(tx, message, trace, counter)
}

/// Records a schedule's request first read later than its trigger's `late` as `late`, on the task
/// its key names if any, and returns whether it did. Only the live read judges it: a replay of the
/// log, or a request routed again, keeps the route it had on time.
fn skipped_late(tx: &Transaction, message: &Message, trace: &Trace) -> rusqlite::Result<bool> {
    let now = priory_intake::intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    if !route::late(message, trace.factory, now) {
        return Ok(false);
    }
    let seen = tx
        .query_row(
            "SELECT 1 FROM inbox WHERE id = ?1",
            [message.id.to_string()],
            |_| Ok(()),
        )
        .optional()?;
    if seen.is_some() {
        return Ok(false);
    }
    let owner = keyed(tx, route::resources(message).first())?;
    record(tx, message, owner.map(|task| task.id), "late", None)?;
    eprintln!(
        "schedule {}: skipped the {} firing, later than `late` at {now}",
        message.data["trigger"].as_str().unwrap_or("?"),
        message.data["scheduled"].as_str().unwrap_or("?"),
    );
    Ok(true)
}

/// Moves what names a Linear issue moved to another team onto its new identifier `to`: the keys
/// of its tasks and their batch entries, its requests that wait for a runner, what they own and
/// subscribe to, and open waits and holds.
pub(crate) fn renamed(
    tx: &Transaction,
    message: &Message,
    to: Option<&String>,
) -> rusqlite::Result<()> {
    let (Some(to), Some(previous)) = (to, message.data["previous_issue"].as_str()) else {
        return Ok(());
    };
    let moved = message.kind == "linear.issue.updated"
        && message.data["changed"]
            .as_array()
            .is_some_and(|changed| changed.iter().any(|field| field == "identifier"));
    let from = format!("linear:{previous}");
    if !moved || from == *to {
        return Ok(());
    }
    // Every runner and view reads the move, so each renames its own copy of who owns the key.
    for table in ["task_subjects", "claim_subjects"] {
        tx.execute(
            &format!("UPDATE OR IGNORE {table} SET subject = ?2 WHERE subject = ?1"),
            params![from, to],
        )?;
    }
    for table in [
        "tasks",
        "claims",
        "claim_subjects",
        "claim_ends",
        "remote_task_submissions",
    ] {
        tx.execute(
            &format!(
                "UPDATE OR IGNORE {table} SET key = ?2 || substr(key, length(?1) + 1)
                 WHERE key = ?1 OR substr(key, 1, length(?1) + 1) = ?1 || '.'"
            ),
            params![from, to],
        )?;
    }
    // A hold published under the old key and not read yet names no claim now, so it is said again.
    tx.execute(
        "UPDATE claims SET published = NULL, published_generation = NULL
         WHERE key = ?1 OR substr(key, 1, length(?1) + 1) = ?1 || '.'",
        [to],
    )?;
    crate::runners::unclaim(tx, &from, true)?;
    tx.execute(
        "UPDATE inbox SET subject = ?2 || substr(subject, length(?1) + 1),
           data = json_replace(data, '$.key', ?2 || substr(subject, length(?1) + 1))
         WHERE outcome = 'unaccepted'
           AND (subject = ?1 OR substr(subject, 1, length(?1) + 1) = ?1 || '.')",
        params![from, to],
    )?;
    for table in ["owns", "subscriptions", "closed_subscriptions"] {
        tx.execute(
            &format!("UPDATE OR IGNORE {table} SET resource = ?2 WHERE resource = ?1"),
            params![from, to],
        )?;
        // What is left already names the new identifier too.
        tx.execute(&format!("DELETE FROM {table} WHERE resource = ?1"), [&from])?;
    }
    tx.execute(
        "UPDATE waits SET resource = ?2 WHERE resource = ?1 AND fired IS NULL",
        params![from, to],
    )?;
    tx.execute(
        "UPDATE issue_links SET resource = ?2 WHERE resource = ?1",
        params![from, to],
    )?;
    tx.execute(
        "UPDATE holds SET resource = ?2 WHERE resource = ?1 AND released IS NULL",
        params![from, to],
    )
    .map(drop)
}

/// Routes `message` in `tx` and records it, or records its new route when the inbox holds it.
/// Returns the tmux session of each run it ended, to kill once it commits.
pub(crate) fn route_in(
    tx: &Transaction,
    message: &Message,
    trace: &crate::trace::Trace,
    counter: Option<&crate::embed::Counter>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let factory = trace.factory;
    if route::outsider(message) {
        record(tx, message, None, "outsider", None)?;
        return Ok(Vec::new());
    }
    // Before the trial check, which only concerns source events: a view-only machine folds a
    // runbook message whatever its fields, and a runner must end with the same runbook.
    if crate::runbook::fold::handle(tx, factory, message)?.is_some()
        || crate::count::handle(tx, factory, message)?.is_some()
    {
        return Ok(Vec::new());
    }
    // A trial copy only gives its staged request a source: the event itself reaches tasks as the
    // intake publishes it.
    if message.data["trial"] == true {
        record(tx, message, None, "ignored", None)?;
        return Ok(Vec::new());
    }
    if let Some(kill) = crate::decision::intake::fold(tx, message, trace, counter)? {
        return Ok(kill);
    }
    if crate::memories::handle(tx, message)?.is_some()
        || crate::journals::handle(tx, message)?.is_some()
        || crate::autopilot::handle(tx, message, trace.runner.is_some())?.is_some()
        || crate::person_claims::handle(tx, message)?.is_some()
        || crate::abbots::states::handle(tx, message)?.is_some()
        || crate::abbots::states::refused(tx, factory, message)?
    {
        return Ok(Vec::new());
    }
    if crate::grant::called(tx, message)? || crate::post::heard(tx, message, factory)? {
        return Ok(Vec::new());
    }
    // Before the runners' claims: a pool keeps its trigger's request on the runner it names.
    if crate::keep_busy::fill(tx, factory, trace.runner.as_deref(), message)? {
        return Ok(Vec::new());
    }
    crate::keep_busy::read_pick(tx, factory, trace.runner.as_deref(), message)?;
    crate::keep_busy::updated(tx, factory, message)?;
    if let Some(me) = trace.runner.as_deref()
        && let Some(kill) = crate::runners::handle(tx, message, me, trace, counter)?
    {
        return Ok(kill);
    }
    // After the claims: only the runner that creates the task asks the intake model.
    if crate::decision::intake::holds(tx, message, factory)? {
        record(tx, message, None, crate::decision::intake::DECIDING, None)?;
        return Ok(Vec::new());
    }
    let resources = route::resources(message);
    renamed(tx, message, resources.first())?;
    let settled = match trace.runner.as_deref() {
        Some(me) if message.kind == "linear.issue.updated" => {
            crate::runners::settle(tx, me, trace, counter)?
        }
        _ => Vec::new(),
    };
    claim_pull_request(tx, message, factory)?;
    // The intake publishes no reopen, so a later event of an open pull request or issue tells it,
    // and gives back the subscriptions its close ended.
    if ![CLOSED, ISSUE_CLOSED].contains(&message.kind.as_str()) && message.data["open"] == true {
        tx.execute(
            "UPDATE pull_requests SET state = 'open' WHERE resource = ?1 AND state = 'closed'",
            [resources.first()],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO subscriptions (task, resource, created, chosen)
             SELECT task, resource, created, chosen FROM closed_subscriptions WHERE resource = ?1",
            [resources.first()],
        )?;
        tx.execute(
            "DELETE FROM closed_subscriptions WHERE resource = ?1",
            [resources.first()],
        )?;
    }
    if message.kind == CLOSED {
        let state = if message.data["merged"] == true {
            "merged"
        } else {
            "closed"
        };
        tx.execute(
            "UPDATE pull_requests SET state = ?2 WHERE resource = ?1",
            params![resources.first(), state],
        )?;
        // A task left with one other open pull request of its own links to that one.
        tx.execute(
            "INSERT OR REPLACE INTO pull_request_links (task, resource)
             SELECT closed.task, (SELECT resource FROM pull_requests AS other
               WHERE other.task = closed.task AND other.state = 'open')
             FROM pull_requests AS closed WHERE closed.resource = ?1 AND closed.state = 'closed'
             AND (SELECT count(*) FROM pull_requests AS other
               WHERE other.task = closed.task AND other.state = 'open') = 1",
            [resources.first()],
        )?;
    }
    // A review event goes to its review task first, even when an older task is keyed by its PR.
    // A comment's task request joins the task its comment reached, or one that owns its pull request.
    let feedback = route::feedback(message, factory);
    let subjects = crate::subjects::of(message);
    let mut joining = None;
    let (keyed, owners) = match (route::requests(message), route::review(message)) {
        (true, _) if feedback => (
            keyed(tx, resources.first())?,
            joined(tx, message, &resources)?,
        ),
        (true, _) => {
            let by_key = keyed(tx, resources.first())?;
            let by_subject = match by_key {
                Some(_) => None,
                None => crate::subjects::active(
                    tx,
                    &subjects,
                    crate::subjects::workflow(&message.data),
                )?,
            };
            let by_subject = by_subject.map(|(task, subject, key)| {
                joining = Some(format!("joined: {subject} is active as {key}"));
                task
            });
            (by_key.or(by_subject), Vec::new())
        }
        (false, Some(review)) => (keyed(tx, Some(&review))?, owners(tx, &resources)?),
        (false, None) => (None, owners(tx, &resources)?),
    };
    let closed = crate::tools::closed_pull(&message.kind, &message.data).is_some();
    let owners = match closed {
        true => with_closed(tx, owners, &resources)?,
        false => owners,
    };
    let mut working = None;
    for owner in &owners {
        if !only_waits(tx, owner.id, &resources)? {
            working = Some(owner);
            break;
        }
    }
    let owner = keyed.as_ref().or(working);
    // A comment whose trigger runs a `pre` script reopens nothing itself: its request does, with
    // the comment's inbox entry, once the script decided.
    let reopening = match owner {
        Some(_) => None,
        None if feedback => crate::screened::reopenable(tx, message, factory)?
            .map(|(task, source)| (task, Some(source))),
        None if crate::screened::screened(message, factory) => None,
        None => crate::tools::reopenable(tx, message)?.map(|task| (task, None)),
    };
    // A task that only waits keeps the event when no task that works on the resource reopens.
    let owner = owner.or(owners.first().filter(|_| reopening.is_none()));
    // A failed or dropped task keeps its pull request: `priory revive` brings it back.
    let ended = feedback && owner.is_none() && key_ended(tx, resources.first())?;
    let asked = route::asked(message);
    let (task, outcome) = match route::route(message, owner, factory) {
        _ if reopening.is_some() => (reopening.map(|(task, _)| task), "reopened"),
        _ if ended => (None, "ignored"),
        _ if keyed.is_some() && route::withdraws(message) => {
            (keyed.as_ref().map(|task| task.id), "withdrew")
        }
        Decision::Create(new) => {
            // Another workflow's active task on its subject, or a repeat that brings nothing new,
            // ends the task as it is created, with no run.
            let stops = match crate::subjects::stopped_by(tx, message, &new.key, &new.subjects)? {
                Some(holder) => {
                    crate::subjects::skipped(tx, message, &holder)?;
                    Some(("dropped", holder.reason(), "skipped"))
                }
                None => crate::subjects::settles(tx, message, &new)?
                    .map(|reason| ("done", reason, "settled")),
            };
            tx.execute(
                "INSERT INTO tasks
                   (key, workflow, step, state, band, lane, team, project, lane_derived, trigger, source, repo, entered, tldr, intervention, lead,
                    pre_title, pre_text, pre_context, pre_script, added_by, auto_answer, intent, noop, issue_order, labels)
                 VALUES (?1, ?2, ?3, 'queued', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?12, ?13, ?14,
                   ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
                params![
                    new.key,
                    new.workflow,
                    new.step,
                    new.band,
                    new.lane,
                    new.team,
                    new.project,
                    new.lane_derived,
                    new.trigger,
                    new.source,
                    new.repo,
                    new.tldr
                        .as_deref()
                        .map(str::trim)
                        .filter(|tldr| !tldr.is_empty())
                        .map(|tldr| crate::search::fit(tldr, counter)),
                    new.intervention.map(|intervention| intervention.as_str()),
                    new.lead,
                    new.title,
                    new.text,
                    new.context,
                    new.pre.as_ref().map(|pre| &pre.script),
                    new.session,
                    new.auto_answer.map(|level| level.as_str()),
                    new.intent,
                    (!new.noop.is_empty()).then(|| serde_json::json!(new.noop).to_string()),
                    new.order.is_object().then(|| new.order.to_string()),
                    (!new.labels.is_empty()).then(|| serde_json::json!(new.labels).to_string())
                ],
            )?;
            let id = tx.last_insert_rowid();
            crate::subjects::created(tx, id, &new.subjects)?;
            if let Some((state, reason, outcome)) = stops {
                tx.execute(
                    "UPDATE tasks SET state = ?3, reason = ?2 WHERE id = ?1",
                    params![id, reason, state],
                )?;
                tx.execute(
                    "INSERT INTO owns (task, resource) VALUES (?1, ?2)",
                    params![id, new.key],
                )?;
                let seq = record(tx, message, Some(id), outcome, None)?;
                // A skipped request keeps its holder in its reason, which `reoffer` matches.
                if outcome == "skipped" {
                    tx.execute(
                        "UPDATE inbox SET reason = ?2 WHERE seq = ?1",
                        params![seq, reason],
                    )?;
                }
                crate::keep_busy::routed(tx, message, Some(id))?;
                return Ok(settled);
            }
            if new.staged {
                tx.execute("INSERT INTO staged_tasks (task) VALUES (?1)", [id])?;
            }
            if message.data["picked"] == true {
                tx.execute("INSERT INTO picked_tasks (task) VALUES (?1)", [id])?;
            }
            tx.execute(
                "INSERT INTO owns (task, resource) VALUES (?1, ?2)",
                params![id, new.key],
            )?;
            // Its own issue, pull request or thread wakes it and reopens it once done. It reads from
            // the request's time, so a reply posted before the task existed still reaches it.
            if let Some(resource) = crate::subscribe::resource(&new.key) {
                tx.execute(
                    "INSERT INTO subscriptions (task, resource, created) VALUES (?1, ?2,
                       min(strftime('%Y-%m-%dT%H:%M:%SZ', ?3, 'unixepoch'), strftime('%Y-%m-%dT%H:%M:%SZ', 'now')))",
                    params![id, resource, message.time.as_second()],
                )?;
                tx.execute(
                    "DELETE FROM subscriptions WHERE resource = ?2 AND task != ?1
                     AND task IN (SELECT id FROM tasks WHERE state = 'done')",
                    params![id, resource],
                )?;
            }
            if let Some(hold) = &new.hold {
                crate::hold::filed(tx, id, hold, factory)?;
            }
            if let Some(pre) = &new.pre
                && let Some(question) = &pre.asked
            {
                crate::hold::asked(tx, id, &pre.script, question)?;
            }
            crate::relate::created(tx, id, &new.key, &new.relates)?;
            crate::plan::carried::requested(
                tx,
                id,
                new.approved_by.as_ref(),
                &message.id.to_string(),
            )?;
            if let Some(batch) = &new.batch {
                crate::batch::created(tx, id, &new.key, batch)?;
            }
            crate::closed_issue::created(tx, id, new.issue.as_deref(), message.time)?;
            (Some(id), "created")
        }
        // A parked task's release starts its first run, which reads the events it kept.
        Decision::Keep(id) if feedback => (
            Some(id),
            match crate::hold::unpark(
                tx,
                id,
                message.data["trigger"].as_str().unwrap_or("?"),
                asked
                    .as_ref()
                    .map(|(script, question)| (script.as_str(), question.as_str())),
            )? {
                true => "released",
                false => "coalesced",
            },
        ),
        Decision::Keep(id) if route::tick(message, factory) => (
            Some(id),
            if wakes(tx, id, factory)? {
                "woke"
            } else {
                "coalesced"
            },
        ),
        Decision::Keep(id) if message.kind == priory_intake::request::REQUESTED => {
            (Some(id), "said")
        }
        // `priory abbot say` publishes the text, then a task request that the text already reached.
        Decision::Keep(id) if heard_from_source(tx, id, message)? => (Some(id), "coalesced"),
        Decision::Keep(id) => (Some(id), "kept"),
        Decision::Ignore => (None, "ignored"),
    };
    if let Some(id) = task.filter(|_| ["created", "kept"].contains(&outcome)) {
        merged(tx, id, message)?;
    }
    crate::keep_busy::routed(tx, message, task.filter(|_| outcome == "created"))?;
    let running = match task {
        Some(id) => tx
            .query_row(
                "SELECT 1 FROM tasks WHERE id = ?1 AND state = 'running'",
                [id],
                |_| Ok(()),
            )
            .optional()?
            .is_some(),
        None => false,
    };
    // A debater never reads what the task keeps: the step after the debate reads it unread.
    let debating = match task {
        Some(id) if running => crate::debate::open(tx, id)?,
        _ => false,
    };
    let quiet = match task {
        Some(id) if checks(&message.kind) => !chose(tx, id, &resources)?,
        _ => false,
    };
    // Merge state reaches the worker only through a checks gate's wake line; draft state never.
    let typed = !crate::tools::UNSPOKEN.contains(&message.kind.as_str());
    let outbox = if let Some(task) =
        task.filter(|_| running && !debating && !quiet && typed && outcome == "kept")
    {
        let mut text = marked(
            &placed(tx, task, &resources, &heard_line(message))?,
            outside(&message.kind, &message.data.to_string()),
        );
        if crate::triage::item(&message.kind, &message.data).is_some() {
            text = format!("{text}\n{}", crate::triage::RULE);
        }
        tx.execute(
            "INSERT INTO outbox (task, text) VALUES (?1, ?2)",
            params![task, text],
        )?;
        Some(tx.last_insert_rowid())
    } else {
        None
    };
    let seq = record(tx, message, task, outcome, outbox)?;
    if let Some(line) = joining.filter(|_| outcome == "kept") {
        tx.execute(
            "UPDATE inbox SET reason = ?2 WHERE seq = ?1",
            params![seq, line],
        )?;
    }
    if outcome == "ignored"
        && let Some(line) = crate::tools::unheard(tx, message)?
    {
        crate::post::report(tx, "priory", &line)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
    }
    crate::grades::label(tx, trace, message)?;
    crate::memories::reviewed(tx, trace, message)?;
    if message.kind == "linear.view.changed" {
        crate::post::report(tx, "linear", &refiltered(&message.data))?;
    }
    crate::milestones::read(tx, factory, message)?;
    crate::hold::event(tx, &resources)?;
    if message.kind == "linear.issue.left"
        && let Some(resource) = resources.first()
    {
        crate::hold::left(tx, resource, &crate::hold::origin(&message.data))?;
        crate::keep_busy::left(tx, resource)?;
    }
    if message.kind == "linear.issue.entered"
        && let Some(resource) = resources.first()
    {
        crate::hold::entered(tx, resource, &crate::hold::origin(&message.data))?;
    }
    if message.kind == priory_intake::intake::PR_CLOSED && message.data["merged"] == true {
        crate::tools::restack_stacked(tx, trace, seq, &message.data)?;
    }
    // The keyed task keeps the event; another task that shares the resource hears it through its
    // wait or its subscription. A merge that fires a gate may end a run a person's `say` started.
    let mut kill = settled;
    if message.kind == priory_intake::intake::BRANCH_CHECKS {
        kill.extend(crate::red_base::moved(tx, &message.data, factory)?);
    }
    for other in owners.iter().filter(|other| Some(other.id) != task) {
        let (fired, ended) = crate::tools::event(tx, other.id, seq, factory)?;
        kill.extend(ended);
        if fired {
            continue;
        }
        let heard = match delivered(tx, other.id, message, &resources, None, factory)? {
            Some(heard) => Some(heard),
            // A task that cannot hear it now keeps it for its next run, as the first owner does.
            None if subscribes(tx, other.id, &resources, &message.kind, closed)? => {
                told(tx, other.id, message)?;
                Some(("kept", None))
            }
            None => None,
        };
        if let Some((outcome, prompt)) = heard {
            tx.execute(
                "INSERT OR IGNORE INTO subscription_deliveries (seq, task, outcome, outbox)
                 VALUES (?1, ?2, ?3, ?4)",
                params![seq, other.id, outcome, prompt],
            )?;
            crate::news::keep(tx, other.id, seq, &message.kind, &message.data)?;
        }
    }
    match (task, outcome) {
        (Some(task), "kept") => {
            crate::news::keep(tx, task, seq, &message.kind, &message.data)?;
            let (fired, ended) = crate::tools::event(tx, task, seq, factory)?;
            kill.extend(ended);
            if !fired {
                if delivered(tx, task, message, &resources, Some(seq), factory)?
                    .is_some_and(|(outcome, _)| outcome == "woke")
                {
                    tx.execute("UPDATE inbox SET outcome = 'woke' WHERE seq = ?1", [seq])?;
                } else {
                    told(tx, task, message)?;
                }
            }
        }
        (Some(task), "woke") => {
            let line = line(
                &message.kind,
                message.subject.as_deref(),
                &message.data.to_string(),
            );
            let text = message.data["prompt"].as_str().unwrap_or(&line);
            let text = match crate::findings::memory(tx, task)? {
                Some(memory) => format!("{text}\n{memory}"),
                None => text.to_owned(),
            };
            crate::tools::wake_on(tx, task, &text, Some(seq))?;
        }
        (Some(task), "said") => {
            let state: String =
                tx.query_row("SELECT state FROM tasks WHERE id = ?1", [task], |row| {
                    row.get(0)
                })?;
            let text = message.data["text"].as_str().unwrap_or_default();
            // A run's `priory add` names its task: its words are that agent's, never a person's.
            let (text, speaker) = match message.data["task"].as_i64() {
                Some(sender) => {
                    // Task 0 stands for a task of another runner, whose number names none here.
                    let (name, sender) = match message.data["runner"].as_str() {
                        Some(runner) if Some(runner) != trace.runner.as_deref() => {
                            (format!("{runner}:{sender}"), 0)
                        }
                        _ => (sender.to_string(), sender),
                    };
                    let text = format!(
                        "Task {name} says:\n{}\n{}",
                        crate::consult::DATA,
                        crate::consult::quoted(text)
                    );
                    (text, crate::tools::Speaker::Agent(sender))
                }
                None => (
                    match crate::sections::about::of(&message.kind, &message.data) {
                        Some(about) => format!(
                            "{}\n{}{text}",
                            crate::sections::about::lines(&about),
                            crate::tools::SAYS
                        ),
                        None => format!("{}{text}", crate::tools::SAYS),
                    },
                    crate::tools::Speaker::Person,
                ),
            };
            // An agent that cannot hear it yet reads the request with its next prompt instead, and
            // the inbox lists a task that has not started as unheard.
            if crate::tools::unstarted(tx, task)?
                || crate::tools::say_or_hold(tx, task, &text, &state, &factory.workflows, speaker)?
                    .is_err()
            {
                tx.execute("UPDATE inbox SET outcome = 'kept' WHERE seq = ?1", [seq])?;
                kill.extend(crate::tools::event(tx, task, seq, factory)?.1);
            } else {
                tx.execute(
                    "UPDATE inbox SET outbox = (SELECT max(id) FROM outbox WHERE task = ?2 AND state IN ('queued', 'held'))
                     WHERE seq = ?1",
                    [seq, task],
                )?;
            }
        }
        (Some(task), "reopened") => {
            let source = reopening.and_then(|(_, source)| source);
            crate::tools::reopen(tx, trace, task, source.unwrap_or(seq))?;
            if let Some(source) = source {
                tx.execute(
                    "UPDATE inbox SET task = ?2, outcome = 'reopened' WHERE seq = ?1",
                    [source, task],
                )?;
            }
            if let Some((script, question)) = &asked {
                crate::hold::asked(tx, task, script, question)?;
            }
        }
        (Some(task), "withdrew") => {
            kill.extend(crate::tools::cancel(tx, task, "review request removed")?);
            return Ok(kill);
        }
        _ => {}
    }
    if let Some(reopened) = crate::red::heard(tx, trace, seq, message, factory)? {
        tx.execute(
            "UPDATE inbox SET task = ?2, outcome = 'reopened' WHERE seq = ?1",
            [seq, reopened],
        )?;
    }
    if let Some(pull) = message.data["repo"]
        .as_str()
        .zip(message.data["pull_request"].as_u64())
        .map(|(repo, number)| route::pull_request(repo, number))
    {
        kill.extend(crate::tools::timeouts_ended(tx, factory, &pull, None)?);
        kill.extend(crate::tools::reruns::passed(tx, factory, &pull)?);
        kill.extend(crate::tools::stops::reopened(tx, factory, &pull)?);
    }
    // After the delivery above, so the close reaches its subscribers.
    if [CLOSED, ISSUE_CLOSED].contains(&message.kind.as_str()) {
        tx.execute(
            "INSERT OR REPLACE INTO closed_subscriptions (task, resource, created, chosen)
             SELECT task, resource, created, chosen FROM subscriptions WHERE resource = ?1",
            [resources.first()],
        )?;
        tx.execute(
            "DELETE FROM subscriptions WHERE resource = ?1",
            [resources.first()],
        )?;
    }
    // After the delivery above, which may have woken the task it drops.
    kill.extend(crate::closed_issue::closed(tx, message)?);
    if let (Some(task), "created", Some(_)) = (task, outcome, trace.runner.as_deref()) {
        kill.extend(crate::subjects::join_waiting(tx, task, trace, counter)?);
    }
    Ok(kill)
}

/// Stores `message` in the inbox with the task it went to and its outcome, and returns its seq.
pub(crate) fn record(
    tx: &Transaction,
    message: &Message,
    task: Option<i64>,
    outcome: &str,
    outbox: Option<i64>,
) -> rusqlite::Result<i64> {
    tx.query_row(
        "INSERT INTO inbox (id, type, subject, time, data, links, task, outcome, outbox)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (id) DO UPDATE SET task = excluded.task, outcome = excluded.outcome,
           outbox = excluded.outbox
         RETURNING seq",
        params![
            message.id.to_string(),
            message.kind,
            message.subject,
            message.time.to_string(),
            message.data.to_string(),
            serde_json::to_string(&message.links).expect("links serialize"),
            task,
            outcome,
            outbox
        ],
        |row| row.get(0),
    )
}

/// Subscribes the task whose branch is the head of the open pull request `message` names, on the
/// first event of that pull request, when no other active task owns it, and adds it to its stack.
/// A head named after the task's branch, `priory/7-api`, counts too when its base is the trunk (a
/// branch outside `priory/`) or another branch of the task. So a pull request or a stack a worker
/// opened itself is its own, and a later `unsubscribe` holds.
fn claim_pull_request(
    tx: &Transaction,
    message: &Message,
    factory: &Factory,
) -> rusqlite::Result<()> {
    let data = &message.data;
    let (Some(repo), Some(number), Some(head)) = (
        data["repo"].as_str(),
        data["pull_request"].as_u64(),
        data["head_branch"].as_str(),
    ) else {
        return Ok(());
    };
    if !message.kind.starts_with("github.") || message.kind == CLOSED || data["open"] == false {
        return Ok(());
    }
    if data.get("head_repo").is_some_and(|head| head != repo) {
        return Ok(());
    }
    let resource = route::pull_request(repo, number);
    let base = data["base_branch"].as_str().unwrap_or_default();
    let claimer = tx
        .query_row(
            &format!(
                "SELECT owns.task, tasks.worktree FROM owns JOIN tasks ON tasks.id = owns.task
                 WHERE owns.resource GLOB 'github:*@*' AND tasks.state NOT IN ('failed', 'dropped')
                 AND (owns.resource = ?2 OR (?2 GLOB owns.resource || '-?*'
                   AND (?4 NOT GLOB 'priory/*' OR ('github:' || ?3 || '@' || ?4) = owns.resource
                     OR ('github:' || ?3 || '@' || ?4) GLOB owns.resource || '-?*')))
                 AND NOT EXISTS (SELECT 1 FROM owned AS held JOIN tasks AS other ON other.id = held.task
                   WHERE held.resource = ?1 AND held.task != owns.task
                   AND other.state NOT IN ('done', 'failed', 'dropped') AND NOT {WAITS_ONLY})
                 AND NOT EXISTS (SELECT 1 FROM inbox WHERE 'github:' || json_extract(data, '$.repo') || '#'
                     || coalesce(json_extract(data, '$.pull_request'), json_extract(data, '$.issue')) = ?1
                   AND json_extract(data, '$.pull_request') IS NOT NULL AND outcome != 'outsider')
                 ORDER BY owns.task DESC LIMIT 1"
            ),
            params![resource, route::branch(repo, head), repo, base],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()?;
    // Only a branch the task made in its worktree is its own: a same-named one is someone else's.
    let made = |worktree: &str| {
        priory_runtime::runtime::head(std::path::Path::new(worktree), head).is_some()
    };
    let Some((task, Some(_))) =
        claimer.filter(|(_, worktree)| worktree.as_deref().is_some_and(made))
    else {
        return crate::adopt::Pull::of(data)
            .map_or(Ok(()), |pull| crate::adopt::at_event(tx, factory, &pull));
    };
    tx.execute(
        "INSERT OR IGNORE INTO subscriptions (task, resource) VALUES (?1, ?2)",
        params![task, resource],
    )?;
    // A pull request `open-pr` already recorded keeps the base it was opened on.
    let known = tx
        .query_row(
            "SELECT 1 FROM pull_requests WHERE task = ?1 AND resource = ?2",
            params![task, resource],
            |_| Ok(()),
        )
        .optional()?;
    if known.is_some() {
        return Ok(());
    }
    crate::stack::record(tx, task, &resource, head, base)
}

/// Whether `task` sleeps where an event can wake it: asleep at a model step, with no daemon's
/// checks gate, no `plan` approval open and no result a gate holds, since a human step or a gate
/// has no agent turn to wake.
pub(crate) fn wakes(tx: &Transaction, task: i64, factory: &Factory) -> rusqlite::Result<bool> {
    wakes_where(tx, task, factory, "daemon")
}

/// Whether `task` sleeps where an event can wake it, as `wakes` says, but for its daemon's checks
/// gates, which a red head of another of its pull requests withdraws.
pub(crate) fn wakes_past_gates(
    tx: &Transaction,
    task: i64,
    factory: &Factory,
) -> rusqlite::Result<bool> {
    wakes_where(tx, task, factory, "daemon AND kind != 'checks'")
}

/// `wakes`, where an open wait that matches `daemon` holds the task asleep.
fn wakes_where(
    tx: &Transaction,
    task: i64,
    factory: &Factory,
    daemon: &str,
) -> rusqlite::Result<bool> {
    let asleep_at: Option<(String, String)> = tx
        .query_row(
            &format!(
                "SELECT workflow, step FROM tasks WHERE id = ?1 AND state = 'asleep'
                 AND NOT EXISTS (SELECT 1 FROM waits WHERE task = ?1 AND fired IS NULL AND withdrawn IS NULL AND {daemon})
                 AND NOT EXISTS (SELECT 1 FROM asks WHERE task = ?1 AND kind = 'step'
                   AND answer IS NULL AND withdrawn IS NULL)
                 AND NOT EXISTS ({})",
                crate::tools::HELD
            ),
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(asleep_at.is_some_and(|(workflow, step)| {
        factory
            .workflows
            .get(&workflow)
            .and_then(|workflow| workflow.value.step(&step))
            .is_some_and(|step| step.decides == priory_factory::factory::Decider::Model)
    }))
}

/// Delivers `message` to `task` when it subscribes to a resource of `resources` and no wait took
/// it: a wake while it sleeps where an event can wake it, else a queued prompt while it runs. `kept`
/// is the inbox entry when `task` kept the message, whose own prompt is already queued. Returns
/// `woke` or `kept`, with the prompt that carries the message, when it reached the task.
fn delivered(
    tx: &Transaction,
    task: i64,
    message: &Message,
    resources: &[String],
    kept: Option<i64>,
    factory: &Factory,
) -> rusqlite::Result<Option<(&'static str, Option<i64>)>> {
    // Only a checks gate acts on merge state: it wakes once per head, a subscriber at each base tip.
    // Only a runbook reads draft state.
    // A person's review that Priory copied to GitHub reached the task when it was sent: only
    // GitHub feedback can be such a copy.
    let copy = priory_intake::intake::FEEDBACK.contains(&message.kind.as_str())
        && message.data["copy"] == true;
    if crate::tools::UNSPOKEN.contains(&message.kind.as_str()) || copy {
        return Ok(None);
    }
    let closed = crate::tools::closed_pull(&message.kind, &message.data).is_some();
    if !subscribes(tx, task, resources, &message.kind, closed)? {
        return Ok(None);
    }
    let queued = |tx: &Transaction| -> rusqlite::Result<Option<i64>> {
        tx.query_row(
            "SELECT max(id) FROM outbox WHERE task = ?1 AND state = 'queued' AND compact = 0",
            [task],
            |row| row.get(0),
        )
    };
    let line = heard_line(message);
    let from = outside(&message.kind, &message.data.to_string());
    // An event the task keeps that was written while it ran, such as the agent's own comment,
    // wakes nothing: its next wake carries it. To the second, as waits: the last second is after.
    // A comment the intake knows no agent wrote is a person's, whenever it was written.
    // An item a decision model settled wakes no one; the task's next prompt carries it.
    let fresh: bool = !crate::decision::settled(&message.data)
        && (kept.is_none() || crate::tools::not_agents(&message.data)
        || tx.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM runs WHERE id = (SELECT max(id) FROM runs WHERE task = ?1)
               AND julianday(?2) >= (SELECT julianday(min(started)) FROM runs WHERE task = ?1)
               AND julianday(?2) < julianday(ended))",
            params![task, message.time.to_string()],
            |row| row.get(0),
        )?);
    if fresh && wakes(tx, task, factory)? {
        let text = marked(&placed(tx, task, resources, &line)?, from);
        crate::tools::wake_on(tx, task, &text, kept)?;
        return Ok(Some(("woke", queued(tx)?)));
    }
    if fresh && crate::tools::gate_feedback(tx, task, message, kept)? {
        return Ok(Some(("woke", queued(tx)?)));
    }
    if kept.is_none()
        && tx.execute(
            "INSERT INTO outbox (task, text) SELECT id, ?2 FROM tasks WHERE id = ?1 AND state = 'running'
             AND NOT EXISTS (SELECT 1 FROM debates WHERE task = ?1 AND ended IS NULL)",
            params![task, marked(&placed(tx, task, resources, &line)?, from)],
        )? == 1
    {
        return Ok(Some(("kept", Some(tx.last_insert_rowid()))));
    }
    Ok(None)
}

/// The line a task's prompt carries for `message`, and for feedback on a merged or closed pull
/// request, the line that says so.
/// Whether `message` is a task request whose CLI source event was already routed to `task`.
fn heard_from_source(tx: &Transaction, task: i64, message: &Message) -> rusqlite::Result<bool> {
    let Some(source) = message.data["source"]
        .as_str()
        .filter(|_| route::requests(message))
    else {
        return Ok(false);
    };
    Ok(tx
        .query_row(
            "SELECT 1 FROM inbox WHERE id = ?1 AND type = ?2 AND task = ?3",
            params![source, priory_intake::request::REQUESTED, task],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn heard_line(message: &Message) -> String {
    let text = line(
        &message.kind,
        message.subject.as_deref(),
        &message.data.to_string(),
    );
    match crate::tools::after_close(&message.kind, &message.data) {
        Some(note) => format!("{text}\n{note}"),
        None => text,
    }
}

/// `owners`, then each other active task whose subscription to any of `resources` a close ended.
fn with_closed(
    tx: &Transaction,
    mut owners: Vec<Task>,
    resources: &[String],
) -> rusqlite::Result<Vec<Task>> {
    let resources = serde_json::to_string(resources).expect("resources serialize");
    let closed: Vec<i64> = tx
        .prepare(
            "SELECT DISTINCT tasks.id FROM closed_subscriptions JOIN tasks ON tasks.id = task
             WHERE resource IN (SELECT value FROM json_each(?1))
             AND tasks.state NOT IN ('done', 'failed', 'dropped') ORDER BY tasks.id",
        )?
        .query_map([resources], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in closed {
        if !owners.iter().any(|owner| owner.id == id) {
            owners.push(Task { id });
        }
    }
    Ok(owners)
}

/// Adds what a person said in `message` to the open step ask of `task`, since no agent runs while
/// a person decides and the answer may lead to `done` with no run at all.
fn told(tx: &Transaction, task: i64, message: &Message) -> rusqlite::Result<bool> {
    if !OWN_KEY.contains(&message.kind.as_str()) || message.data["own"] == true {
        return Ok(false);
    }
    let line = crate::tools::heard(&message.kind, message.subject.as_deref(), &message.data);
    crate::tools::tell_ask(tx, task, &line)
}
