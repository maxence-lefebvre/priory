use super::*;

pub(super) const RESUMED: &str = "A person resumed this task";

pub(super) const CONTINUE: &str = "Check the worktree, then continue.";

/// Takes the line of an earlier resume that no run took out of the task's queued prompt.
pub(super) fn unresume(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    let queued = tx
        .query_row(
            "SELECT id, text FROM outbox WHERE task = ?1 AND state = 'queued' ORDER BY id LIMIT 1",
            [task],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    let Some((id, text)) = queued else {
        return Ok(());
    };
    // A shared session's task intro may come first.
    let Some(start) = (text.starts_with(RESUMED))
        .then_some(0)
        .or_else(|| text.find(&format!("\n{RESUMED}")).map(|at| at + 1))
    else {
        return Ok(());
    };
    let end = format!("{CONTINUE}\n");
    let Some(length) = text[start..].find(&end) else {
        return Ok(());
    };
    let rest = format!("{}{}", &text[..start], &text[start + length + end.len()..]);
    tx.execute(
        "UPDATE outbox SET text = ?2 WHERE id = ?1",
        params![id, rest],
    )
    .map(drop)
}

/// Queues `text` as a wake prompt: `text`, then how to end the step the task is in, if it is a
/// model step and no queued prompt says so already.
pub(crate) fn wake(tx: &Transaction, task: i64, text: &str) -> rusqlite::Result<i64> {
    let ending: Option<String> = tx
        .query_row(
            "SELECT ending FROM tasks WHERE id = ?1 AND NOT EXISTS (
           SELECT 1 FROM outbox WHERE task = ?1 AND state = 'queued'
           AND instr(char(10) || text || char(10), char(10) || ending || char(10)) > 0)",
            [task],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    match ending {
        Some(ending) => queue_first(tx, task, &format!("{text}\n{ending}")),
        None => queue_first(tx, task, text),
    }
}

/// Queues `text` as the task's next prompt, ahead of the prompts already queued, which it carries
/// after it: an event kept during the last turn must not reach the agent before its new instructions.
pub(crate) fn queue_first(tx: &Transaction, task: i64, text: &str) -> rusqlite::Result<i64> {
    let mut merged = text.to_owned();
    let mut said: Option<String> = None;
    let mut queued = Vec::new();
    // Who spoke the merged words: any agent's make them no person's own, and words of no recorded
    // speaker leave the merged prompt with none.
    let (mut person, mut agent, mut unknown) = (false, None, false);
    {
        let mut statement = tx.prepare(
            "SELECT id, text, said, say_speakers.outbox IS NOT NULL, say_speakers.task
             FROM outbox LEFT JOIN says ON says.outbox = outbox.id
               LEFT JOIN say_speakers ON say_speakers.outbox = outbox.id
             WHERE outbox.task = ?1 AND state = 'queued' AND compact = 0 ORDER BY id",
        )?;
        let mut rows = statement.query([task])?;
        while let Some(row) = rows.next()? {
            queued.push(row.get::<_, i64>(0)?);
            merged.push('\n');
            merged.push_str(&row.get::<_, String>(1)?);
            if let Some(text) = row.get::<_, Option<String>>(2)? {
                said = Some(said.map_or(text.clone(), |said| format!("{said}\n{text}")));
                match (row.get::<_, bool>(3)?, row.get::<_, Option<i64>>(4)?) {
                    (false, _) => unknown = true,
                    (true, None) => person = true,
                    (true, Some(sender)) => agent = agent.or(Some(sender)),
                }
            }
        }
    }
    let speaker = match (agent, unknown, person) {
        (Some(sender), ..) => Some(Speaker::Agent(sender)),
        (None, false, true) => Some(Speaker::Person),
        _ => None,
    };
    tx.execute(
        "INSERT INTO outbox (task, text, wakes) VALUES (?1, ?2, (SELECT coalesce(max(wakes), 0)
           FROM outbox WHERE task = ?1 AND state = 'queued' AND compact = 0))",
        params![task, crate::state::once(&merged)],
    )?;
    let id = tx.last_insert_rowid();
    hear(tx, id, said.as_deref())?;
    spoke(tx, id, speaker)?;
    for old in queued {
        // The merged prompt holds more than the news, so reading the news must not withdraw it.
        tx.execute("UPDATE news SET outbox = NULL WHERE outbox = ?1", [old])?;
        tx.execute("UPDATE inbox SET outbox = ?1 WHERE outbox = ?2", [id, old])?;
        tx.execute(
            "UPDATE subscription_deliveries SET outbox = ?1 WHERE outbox = ?2",
            [id, old],
        )?;
        tx.execute(
            "UPDATE OR IGNORE attach_prompts SET outbox = ?1 WHERE outbox = ?2",
            [id, old],
        )?;
        tx.execute("DELETE FROM attach_prompts WHERE outbox = ?1", [old])?;
        tx.execute("DELETE FROM says WHERE outbox = ?1", [old])?;
        tx.execute("DELETE FROM say_speakers WHERE outbox = ?1", [old])?;
        // A merged copy stays one, so its original is never typed a third time. It holds other
        // prompts now, so a late submit of its original no longer withdraws it.
        tx.execute(
            "UPDATE outbox_resent SET copy = ?1, merged = 1 WHERE copy = ?2",
            [id, old],
        )?;
        tx.execute("DELETE FROM outbox WHERE id = ?1", [old])?;
    }
    // A queued `/compact` must be typed alone, so it follows the new prompt instead of joining it.
    let moved = tx.execute(
        "INSERT INTO outbox (task, text, compact) SELECT task, text, 1 FROM outbox
         WHERE task = ?1 AND state = 'queued' AND compact = 1 AND id < ?2",
        [task, id],
    )?;
    if moved > 0 {
        for table in [
            "runs SET crossed = ?3 WHERE crossed",
            "gauge_compactions SET outbox = ?3 WHERE outbox",
        ] {
            tx.execute(
                &format!(
                    "UPDATE {table} IN (SELECT id FROM outbox
                     WHERE task = ?1 AND state = 'queued' AND compact = 1 AND id < ?2)"
                ),
                params![task, id, tx.last_insert_rowid()],
            )?;
        }
    }
    tx.execute(
        "DELETE FROM outbox WHERE task = ?1 AND state = 'queued' AND compact = 1 AND id < ?2",
        [task, id],
    )?;
    Ok(id)
}

/// Ends the open gates of `task` on the pull request `resource`, with the asks their timeouts put
/// to a person.
pub(super) fn move_on(tx: &Transaction, task: i64, resource: &str) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE asks SET withdrawn = 1, withdrawn_reason = 'moved-on'
         WHERE answer IS NULL AND withdrawn IS NULL AND name IN (
           SELECT 'ci-timeout-' || task || '-' || id FROM waits
           WHERE task = ?1 AND resource = ?2 AND daemon AND kind = 'checks')",
        params![task, resource],
    )?;
    tx.execute(
        "UPDATE waits SET withdrawn = 1, withdrawn_reason = 'moved-on'
         WHERE task = ?1 AND resource = ?2 AND daemon AND kind = 'checks'
           AND fired IS NULL AND withdrawn IS NULL",
        params![task, resource],
    )?;
    Ok(())
}

/// The pull request the task owns: the one its link moved to, else the latest one of its stack,
/// else the latest one its actions opened, else the one its latest checks or review wait named,
/// withdrawn or not, else the latest one opened from its branch, else its key when a pull request
/// event created it. A pull_request wait names one the task waits on, not one it made, so it
/// confers nothing. One the task made, by its link, stack, an action, its branch or its key, comes
/// first while an event reads it open: a wait may name another task's pull request. A review request's task reviews the pull request and does
/// not own it.
pub(crate) fn pull_request(tx: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    tx.query_row(&pull_request_sql(), params![task, CLOSED], |row| row.get(0))
        .optional()
}

/// The query of [`pull_request`], with `?1` the task and `?2` the closed event's type.
pub(crate) fn pull_request_sql() -> String {
    format!(
        "SELECT resource FROM (
           SELECT resource, 5 AS rank, 0 AS at FROM pull_request_links WHERE task = ?1
           UNION ALL
           SELECT resource, 4, rowid FROM pull_requests WHERE task = ?1
           UNION ALL
           SELECT pull_request, 3, id FROM actions
             WHERE task = ?1 AND pull_request IS NOT NULL
           UNION ALL
           SELECT resource, 2, id FROM waits
             WHERE task = ?1 AND kind IN ('checks', 'review')
           UNION ALL
           SELECT 'github:' || json_extract(inbox.data, '$.repo') || '#' || json_extract(inbox.data, '$.pull_request'), 1, inbox.seq
             FROM inbox JOIN tasks ON tasks.id = inbox.task
             WHERE inbox.task = ?1 AND inbox.outcome IN ('kept', 'woke')
             AND json_extract(inbox.data, '$.pull_request') IS NOT NULL
             AND json_extract(inbox.data, '$.head_branch') = tasks.branch
           UNION ALL
           SELECT tasks.key, 0, 0 FROM tasks JOIN holds ON holds.task = tasks.id
             WHERE tasks.id = ?1 AND holds.kind = 'parked'
           UNION ALL
           SELECT tasks.key, 0, 0 FROM tasks JOIN inbox ON inbox.id = tasks.source
             WHERE tasks.id = ?1 AND inbox.type LIKE 'github.pull_request.%'
             AND inbox.type NOT LIKE 'github.pull_request.review_request%'
         ) AS owned
         ORDER BY rank != 2 AND coalesce(({}) = 'open', 0) DESC, rank DESC, at DESC LIMIT 1",
        // The `+` drops the column's TEXT affinity, which would keep the lookup off the index.
        pull_state_sql("+owned.resource")
    )
}

pub(crate) fn end(tx: &Transaction, run: i64, ended_as: &str) -> rusqlite::Result<()> {
    tx.execute(
        &format!("UPDATE runs SET ended = {NOW}, ended_as = ?2 WHERE id = ?1"),
        params![run, ended_as],
    )
    .map(drop)
}

pub(super) fn set(
    tx: &Transaction,
    task: i64,
    state: &str,
    step: Option<&str>,
    reason: Option<&str>,
) -> rusqlite::Result<()> {
    let ended = ["done", "failed", "dropped"].contains(&state);
    let named = match ended {
        true => ending_reason(tx, task, state, reason)?,
        false => None,
    };
    let reason = named.as_deref().or(reason);
    tx.execute(
        "UPDATE tasks SET state = ?2, step = coalesce(?3, step), reason = ?4,
         entered = iif(?3 IS NULL, entered, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
         tokens = iif(?3 IS NULL, tokens, NULL), model = iif(?3 IS NULL, model, NULL) WHERE id = ?1",
        params![task, state, step, reason],
    )?;
    if reason.is_some() {
        return Ok(());
    }
    crate::hold::show_mark(tx, task)
}

/// The first line of `text` with no tab, for a task's reason or a question: a tab would split it
/// across `priory tasks` columns.
pub(super) fn one_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().replace('\t', " ")
}

/// Keeps the first line of the summary of the result that stopped the run's task as the task's
/// reason, and posts it as a report, so the desk shows why the work ended.
pub(super) fn stopped(
    tx: &Transaction,
    run: &Run,
    outcome: &str,
    summary: &str,
) -> rusqlite::Result<()> {
    let line = one_line(summary);
    tx.execute(
        "UPDATE tasks SET reason = ?2 WHERE id = ?1 AND state = 'dropped'",
        params![run.task, line],
    )?;
    let key: String = tx.query_row("SELECT key FROM tasks WHERE id = ?1", [run.task], |row| {
        row.get(0)
    })?;
    let line = format!(
        "task {} ({key}) stopped at {}, {outcome}: {line}",
        run.task, run.step
    );
    crate::post::report(tx, "priory", &line)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))
}

/// Ends `task`, which no run started, at `done`, with `reason`.
pub(crate) fn end_unstarted(
    tx: &Transaction,
    task: i64,
    workflow: &str,
    reason: &str,
    factory: &Factory,
) -> rusqlite::Result<()> {
    enter(tx, task, workflow, "done", None, "", factory)?;
    tx.execute(
        "UPDATE tasks SET reason = ?2 WHERE id = ?1",
        params![task, reason],
    )
    .map(drop)
}

/// Moves `task` to `target`: a step id, `done` or `stop`. `from` is the run whose result moved it,
/// still live; an answer moves an asleep task with none. Returns the tmux session to kill.
pub(crate) fn enter(
    tx: &Transaction,
    task: i64,
    workflow: &str,
    target: &str,
    from: Option<&Run>,
    context: &str,
    factory: &Factory,
) -> rusqlite::Result<Option<String>> {
    step_in(tx, task, workflow, target, from, context, factory, true)
}

/// As `enter`. `gate` false enters a step after the merge without its gate, as the merge that
/// fired the gate does.
#[allow(clippy::too_many_arguments)]
pub(super) fn step_in(
    tx: &Transaction,
    task: i64,
    workflow: &str,
    target: &str,
    from: Option<&Run>,
    context: &str,
    factory: &Factory,
    gate: bool,
) -> rusqlite::Result<Option<String>> {
    let workflows = &factory.workflows;
    let finish = |ended_as: &str| -> rusqlite::Result<Option<String>> {
        let Some(run) = from else {
            return Ok(None);
        };
        end(tx, run.id, ended_as)?;
        Ok(Some(run.tmux.clone()))
    };
    let rest = || -> rusqlite::Result<Option<String>> {
        let Some(run) = from else {
            return Ok(None);
        };
        crate::kept::rest(tx, factory, run)
    };
    let merge_step =
        step(workflows, workflow, target).filter(|s| s.after == Some(StepAfter::Merged));
    let after = merge_step.filter(|_| gate).map(|_| target);
    let owned = pull_request(tx, task)?;
    if after.is_some() && owned.is_none() {
        let reason = format!("step {target} waits for a merge, but the task owns no pull request");
        set(tx, task, "blocked", None, Some(&reason))?;
        return finish("blocked");
    }
    // A task with no result changed nothing, as a runbook keyed by a pull request, so its done
    // has no change for the checks to gate. A gate on a fixed schedule key would coalesce its next
    // firing, so red CI reopens that task instead.
    let gated = after.is_some()
        || (target == "done" && has_result(tx, task)? && !fixed_schedule(tx, task, factory)?);
    if gated
        && !all_merged(tx, task)?
        && let Some(resource) = owned
    {
        let last = tx
            .query_row(
                "SELECT results.run, results.step, coalesce(results.commit_sha,
                   (SELECT commit_sha FROM actions WHERE result = results.run AND status = 'opened'
                    ORDER BY id DESC LIMIT 1))
                 FROM results WHERE task = ?1 ORDER BY run DESC LIMIT 1",
                [task],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()?;
        let Some((result_run, at, Some(commit))) = last else {
            let reason =
                format!("task reached {target} owning {resource}, but no result names a commit");
            set(tx, task, "blocked", None, Some(&reason))?;
            // `commitless` enters `target` once every pull request of the task merged.
            tx.execute(
                "INSERT OR REPLACE INTO commitless_gates (task, gate) VALUES (?1, ?2)",
                params![task, target],
            )?;
            return finish("blocked");
        };
        let stack = crate::stack::of(tx, task)?;
        // A closed pull request of a stack waits for a person's decision before anything else,
        // unless it strands nothing: no open one is based on it, and another one is open.
        for closed in (0..stack.len()).filter(|&at| {
            stack.len() > 1 && stack[at].state == "closed" && crate::stack::strands(&stack, at)
        }) {
            let asked = stranded(task, &stack, closed);
            if answered(tx, &asked.name)? {
                continue;
            }
            ask_stack(tx, task, asked)?;
            sleep_or_hear(tx, task, &at, workflows)?;
            set_ending(tx, task, step(workflows, workflow, &at))?;
            return rest();
        }
        // A stack gates each open pull request, the pinned one at the result's commit.
        let pin = crate::stack::pinned(tx, task, &resource)?;
        let gates: Vec<(String, Option<&str>)> = match stack.len() {
            2.. => stack
                .iter()
                .filter(|pull| pull.state == "open")
                .map(|pull| {
                    let pinned = (pull.resource == pin).then_some(commit.as_str());
                    (pull.resource.clone(), pinned)
                })
                .collect(),
            _ if told_closed(tx, task, &resource)? => Vec::new(),
            _ => vec![(resource, Some(commit.as_str()))],
        };
        // A stack with no open pull request left is past its gates.
        if !gates.is_empty() {
            let mut waits = Vec::new();
            for (resource, pinned) in gates {
                // Only the newest result's head counts, so an older gate on the pull request ends.
                move_on(tx, task, &resource)?;
                tx.execute(
                    "INSERT INTO waits (task, run, kind, resource, head_sha, daemon, after)
                 VALUES (?1, ?2, 'checks', ?3, ?4, 1, ?5)",
                    params![task, result_run, resource, pinned, after],
                )?;
                waits.push(tx.last_insert_rowid());
            }
            // The agent of the result's step fixes what the checks find, even after a human step.
            sleep_or_hear(tx, task, &at, workflows)?;
            set_ending(tx, task, step(workflows, workflow, &at))?;
            for wait in waits {
                judge(tx, wait, factory)?;
            }
            return rest();
        }
        // Closed pull requests left no gate, and no merge.
        if after.is_some() {
            let reason = format!(
                "step {target} waits for a merge, but a pull request of the task closed without one"
            );
            set(tx, task, "blocked", None, Some(&reason))?;
            return finish("blocked");
        }
    }
    if target == "done" || target == "stop" {
        let state = if target == "done" { "done" } else { "dropped" };
        set(tx, task, state, None, None)?;
        return finish(state);
    }
    let Some(step) = step(workflows, workflow, target) else {
        let reason = format!("step {target} is not in workflow {workflow}");
        set(tx, task, "blocked", None, Some(&reason))?;
        return finish("blocked");
    };
    if step.effect == Effect::Irreversible && crate::state::replaying(tx)? {
        let reason = format!("the replay ends before irreversible step {target}");
        set(tx, task, "blocked", Some(target), Some(&reason))?;
        return finish("blocked");
    }
    drop_ending(tx, task)?;
    drop_nudge(tx, task)?;
    set_ending(tx, task, Some(step))?;
    match step.decides {
        // Each debate turn is a run of its own, whose start types the turn's prompt.
        Decider::Model if step.debate.is_some() => {
            set(tx, task, "ready", Some(target), None)?;
            finish("moved")
        }
        Decider::Model => {
            let mut prompt = entry_prompt(tx, task, step)?;
            if let Some(tail) = crate::abbots::wakes::tail(tx, task, true)? {
                prompt = format!("{prompt}\n{tail}");
            }
            queue_first(tx, task, &prompt)?;
            // An irreversible step starts a new run, whose start checks its approval. A debater's
            // process never carries into the next step, nor a process into or out of a detached
            // checkout, which runs elsewhere, nor into a step with other skills.
            let task_checkout =
                |step: Option<&Step>| step.is_none_or(|step| step.checkout == Checkout::Task);
            let carry = |run: &&Run| {
                run.agent == step.agent
                    && step.effect != Effect::Irreversible
                    && run.debate.is_none()
                    && task_checkout(Some(step))
                    && task_checkout(self::step(workflows, workflow, &run.step))
                    && crate::kept::same_skills(self::step(workflows, workflow, &run.step), step)
            };
            // A cloud run has no process to carry on: each step starts its own session.
            let cloud = match from {
                Some(run) => crate::cloud::is_cloud_run(tx, run.id)?,
                None => false,
            };
            let Some(run) = from.filter(carry).filter(|_| !cloud) else {
                set(tx, task, "ready", Some(target), None)?;
                return finish("moved");
            };
            end(tx, run.id, "moved")?;
            tx.execute(
                "INSERT INTO runs (task, step, agent, tmux, session, idle, ready, transcript, read, thread,
                   kit_hash, kit_commit, memories_commit, harness, resumes, sandbox)
                 SELECT ?1, ?2, ?3, ?4, ?5, 1, 1, transcript, read, thread, kit_hash, kit_commit,
                   memories_commit, harness, resumes, sandbox
                 FROM runs WHERE id = ?6",
                params![task, target, run.agent, run.tmux, run.session, run.id],
            )?;
            let carried = tx.last_insert_rowid();
            // Its process carries on, so an unconfirmed prompt may still sit in its input.
            tx.execute(
                "UPDATE outbox SET run = ?2 WHERE run = ?1 AND state IN ('attempted', 'uncertain')",
                params![run.id, carried],
            )?;
            // The pane stays the same, so a person typing in it keeps the keyboard.
            tx.execute(
                "UPDATE keyboard_grants SET run = ?2 WHERE run = ?1 AND ended IS NULL",
                params![run.id, carried],
            )?;
            set(tx, task, "running", Some(target), None)?;
            Ok(None)
        }
        Decider::Human => {
            let values = match step_values(tx, task, step)? {
                Ok(values) => values,
                Err(reason) => {
                    let reason = format!("step {target}: {reason}");
                    set(tx, task, "dropped", Some(target), Some(&reason))?;
                    return finish("dropped");
                }
            };
            let asked = step
                .question
                .as_deref()
                .map(|question| one_line(&command::filled(question, &values)));
            let go = crate::batch::go_ask(tx, task)?;
            // The Brief or Plan section shows a brief or plan step's summary whole: the question
            // keeps its first line, so Why does not repeat it.
            let shown = from
                .and_then(|run| self::step(workflows, workflow, &run.step))
                .is_some_and(crate::plan::writes);
            let context = if shown {
                crate::judge::cut(&one_line(context), SUMMARY_LINE)
            } else {
                context.to_owned()
            };
            // A result's summary is no news on a go; a failed start's error is.
            let question = match (&go, context.is_empty(), asked) {
                (Some((asked, _)), _, _) if context.is_empty() || from.is_some() => asked.clone(),
                (Some((asked, _)), _, _) => format!("{context}. {asked}"),
                (None, true, Some(asked)) => asked,
                (None, false, Some(asked)) => format!("{asked} ({context})"),
                (None, true, None) => target.to_owned(),
                (None, false, None) => format!("{target}: {context}"),
            };
            let (mut text, approves) = match &go {
                Some((_, plan)) => (Some(plan.clone()), None),
                None => (
                    ask_text(tx, task)?,
                    crate::plan::approved_at(tx, task, target, |at| {
                        self::step(workflows, workflow, at)
                    })?,
                ),
            };
            let plan = approves.as_ref().map(Option::as_deref);
            let carried = match plan.is_some() && go.is_none() {
                true => crate::plan::carried::check(tx, task, step, plan),
                false => None,
            };
            match carried {
                Some(Ok(carry)) => {
                    let author = plan.flatten().unwrap_or_default();
                    let carried = crate::plan::carried::record(tx, task, target, author, &carry)?;
                    let kill = step_in(
                        tx,
                        task,
                        workflow,
                        &carry.target,
                        from,
                        &context,
                        factory,
                        gate,
                    )?;
                    crate::plan::carried::entered(tx, carried, task)?;
                    return Ok(kill);
                }
                Some(Err(why)) => {
                    text = Some(match text {
                        Some(text) if !text.is_empty() => format!("{why}\n\n{text}"),
                        _ => why,
                    });
                }
                None => {}
            }
            let command = match step_command(tx, task, step, &values, factory)? {
                Ok(command) => command,
                Err(error) => {
                    let reason = format!("step {target}: {error}");
                    set(tx, task, "blocked", Some(target), Some(&reason))?;
                    return finish("blocked");
                }
            };
            // Words kept for the task's next run show on the ask, and a person answers it.
            let waited = waited(tx, task)?;
            if let Some(waited) = &waited {
                text = Some(match text {
                    Some(text) if !text.is_empty() => format!("{text}\n\n{waited}"),
                    _ => waited.clone(),
                });
            }
            let lead = match waited {
                Some(_) => None,
                None => lead_of(tx, task, target, command.is_some(), workflows)?,
            };
            tx.execute(
                "INSERT INTO asks (task, step, kind, question, options, routed, command, text,
                   recommendation, rationale)
                 VALUES (?1, ?2, 'step', ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    task,
                    target,
                    question,
                    serde_json::to_string(&step.options).expect("options serialize"),
                    lead,
                    command,
                    text,
                    step.recommendation,
                    step.rationale
                ],
            )?;
            let ask = tx.last_insert_rowid();
            // The person's answer to this ask decides now, not an older carry's check.
            crate::plan::carried::closed(tx, task)?;
            if let Some(author) = approves {
                crate::plan::present(tx, ask, task, author.as_deref())?;
                if let Some(option) = &step.approves_plan {
                    crate::plan::carried::mark(tx, ask, std::slice::from_ref(option), None)?;
                }
            }
            if let Some(lead) = &lead {
                call_lead(tx, ask, lead)?;
            }
            set(tx, task, "asleep", Some(target), None)?;
            rest()
        }
        Decider::Code => {
            set(tx, task, "ready", Some(target), None)?;
            finish("moved")
        }
    }
}

/// Whether `task` came from a schedule with a fixed `key`, which names one task every firing.
pub(super) fn fixed_schedule(
    tx: &Transaction,
    task: i64,
    factory: &Factory,
) -> rusqlite::Result<bool> {
    let trigger: Option<String> =
        tx.query_row("SELECT trigger FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    Ok(trigger
        .and_then(|trigger| factory.triggers.get(&trigger))
        .is_some_and(|trigger| trigger.value.source == "schedule" && trigger.value.key.is_some()))
}

/// Whether any run of `task` ended with a result.
fn has_result(tx: &Transaction, task: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM results WHERE task = ?1)",
        [task],
        |row| row.get(0),
    )
}

/// Run it with `cargo test --release -p priory-core --lib a_prompt_ahead_of_23 -- --ignored --nocapture`.
#[test]
#[ignore = "a benchmark: run it with --release --ignored --nocapture"]
fn a_prompt_ahead_of_23_queued_ones_on_268000_inbox_rows() {
    let path = std::env::temp_dir().join(format!("priory-merge-{}.db", std::process::id()));
    let mut db = crate::state::open_at(&path).unwrap();
    db.execute_batch(
        "INSERT INTO tasks (id, key, workflow, step, state, trigger, source)
           VALUES (1, 'k', 'w', 's', 'running', 'cli', 'e');
         WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 268000)
         INSERT INTO inbox (seq, id, type, subject, time, data, links, outcome)
           SELECT n, 'm' || n, 'github.check_run.completed', 'owner/repo#' || (n % 30),
             '2026-11-25T00:00:00Z', json_object('head_sha', 'sha' || n), '[]', 'ignored' FROM n",
    )
    .unwrap();
    let queue = |db: &mut Connection| {
        let tx = db.transaction().unwrap();
        for n in 0..23 {
            tx.execute("INSERT INTO outbox (task, text) VALUES (1, 'queued')", [])
                .unwrap();
            let id = tx.last_insert_rowid();
            tx.execute(
                "UPDATE inbox SET outbox = ?1 WHERE seq = ?2",
                [id, 1000 + n],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let tx = db.transaction().unwrap();
        let began = priory_runtime::clock::stopwatch();
        let id = queue_first(&tx, 1, "answered").unwrap();
        tx.commit().unwrap();
        let took = began.elapsed();
        let moved: i64 = db
            .query_row(
                "SELECT count(*) FROM inbox WHERE outbox = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        db.execute("UPDATE inbox SET outbox = NULL", []).unwrap();
        db.execute("DELETE FROM outbox", []).unwrap();
        assert_eq!(moved, 23);
        took
    };

    let indexed = queue(&mut db);
    db.execute_batch("DROP INDEX inbox_by_outbox").unwrap();
    let scanned = queue(&mut db);

    eprintln!(
        "a prompt ahead of 23 queued ones: {scanned:?} without inbox_by_outbox, {indexed:?} with it"
    );
    drop(db);
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    assert!(
        indexed < std::time::Duration::from_millis(100),
        "{indexed:?}"
    );
}
