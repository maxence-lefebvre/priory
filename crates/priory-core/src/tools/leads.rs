use super::*;

/// The trigger a lead task names. No trigger file has a `/` in its name, so none collides.
pub const LEAD_TRIGGER: &str = "priory/lead";

/// Who answers an ask the daemon answered with its recommendation, at or above its task's
/// `auto_answer` level.
pub const AUTO: &str = "auto";

/// Answers the open ask `ask` of run `run` with its recommendation as `auto`, stated at
/// `confidence` for a task at `level`, and returns whether the answer stood.
pub(crate) fn auto_answer(
    tx: &Transaction,
    trace: &Trace,
    run: i64,
    ask: i64,
    [confidence, level]: [Confidence; 2],
    rationale: &str,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<bool> {
    let (revision, recommendation): (i64, String) = tx.query_row(
        "SELECT revision, recommendation FROM asks WHERE id = ?1",
        [ask],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let answer = Answer {
        ask,
        text: recommendation.clone(),
        revision,
        run: false,
        by: AUTO.to_owned(),
        comments: Vec::new(),
    };
    // The agent is never told its ask was answered this way until the answer arrives.
    if answer_in(tx, &answer, trace, head)?.is_err() {
        return Ok(false);
    }
    // An auto-answered ask never notifies: the push its insert queued is dropped.
    tx.execute(
        "DELETE FROM push_queue WHERE kind = 'ask' AND item = ?1",
        [ask],
    )?;
    trace::auto_answered(
        tx,
        trace,
        run,
        ask,
        revision,
        &recommendation,
        [confidence, level],
        rationale,
    )?;
    Ok(true)
}

/// Who answers an ask the daemon answered while a person had autopilot on.
pub const AUTOPILOT: &str = "autopilot";

/// What `answered_by` starts with for an ask a person's own session answered or dismissed through
/// `priory mcp --outside`: `session:` and the session's name.
pub const SESSION: &str = "session:";

/// Who decided, at the start of a sentence: `Session <name>` for an outside session, else
/// `A person`.
pub(super) fn decider(by: &str) -> String {
    match by.strip_prefix(SESSION) {
        Some(session) => format!("Session {session}"),
        None => "A person".to_owned(),
    }
}

/// Why a person's own session may not answer or dismiss ask `ask`, or `None` when it may. It may
/// decide only what a lead may: an agent's or outside ask, or a human step's, that
/// `explain::delegable` allows, and never an outside ask it asked itself. Priory's own asks, such as a hold's, a gate's or a spend cap's, a
/// graded plan's approval and a debate's pick stay a person's.
pub(crate) fn outside_refusal(
    tx: &Transaction,
    ask: i64,
    session: Option<&str>,
    text: Option<&str>,
    workflows: &Workflows,
) -> rusqlite::Result<Option<String>> {
    let found = tx
        .query_row(
            "SELECT asks.kind, asks.run IS NOT NULL, coalesce(asks.step, ''), asks.command IS NOT NULL,
               coalesce(tasks.workflow, ''), coalesce(asks.session, '') = coalesce(?2, ''),
               EXISTS (SELECT 1 FROM ask_reviews WHERE ask_reviews.ask = asks.id),
               asks.recommendation, asks.options
             FROM asks LEFT JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1",
            params![ask, session],
            |row| {
                Ok((
                    (
                        row.get::<_, String>(0)?,
                        row.get::<_, bool>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, bool>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, bool>(5)?,
                    ),
                    row.get::<_, bool>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, String>(8)?,
                ))
            },
        )
        .optional()?;
    // A missing ask is refused by `open_ask`, with the same words a person gets.
    let Some(((kind, asked_by_agent, at, command, workflow, own), review, recommendation, options)) =
        found
    else {
        return Ok(None);
    };
    if let Some(why) = crate::autopilot::kept_for_a_person(review, recommendation.as_deref()) {
        return Ok(Some(why.to_owned()));
    }
    let options: Vec<String> = serde_json::from_str(&options).expect("options are stored as JSON");
    // Only the person knows whether they did what the answer says, as a lead's answer is told.
    if let Some(text) = text.map(str::trim)
        && (crate::autopilot::reports_an_act(text)
            || meant(text, &options).is_some_and(|option| crate::autopilot::reports_an_act(option)))
    {
        return Ok(Some(format!(
            "the answer {text:?} says a person did something"
        )));
    }
    if kind == "outside" {
        return Ok(match (command, own) {
            (true, _) => Some("it carries a command".to_owned()),
            // A session that put a question to the person cannot settle it for them.
            (_, true) => Some("this session asked it".to_owned()),
            _ => None,
        });
    }
    if crate::hold::of_ask(tx, ask)?.is_some() || (kind == "agent" && !asked_by_agent) {
        return Ok(Some("Priory asked it, not an agent".to_owned()));
    }
    if crate::audit::of(tx, ask)? {
        return Ok(Some("it is an audit sample of auto_answer".to_owned()));
    }
    let Some(flow) = workflows.get(&workflow) else {
        return Ok(Some(format!(
            "its workflow {workflow} is no longer in the factory"
        )));
    };
    if kind == "step" {
        match flow.value.step(&at) {
            Some(step) if step.debate.is_some() => {
                return Ok(Some("it picks a debate's answer".to_owned()));
            }
            // An instruction only sends the plan back to its author, so a person still approves.
            Some(step) if step.decides != Decider::Human => {
                let options = PLAN_OPTIONS.map(str::to_owned);
                return Ok(text
                    .is_none_or(|text| meant(text, &options).is_some())
                    .then(|| "it approves a graded plan".to_owned()));
            }
            _ => {}
        }
    }
    Ok(explain::undelegable(&flow.value, &at, command))
}

/// The lead a new ask of `task` at step `at` goes to: a `hands-off` task's lead, unless the ask
/// runs a command, its answer can let an irreversible step run, or its step approves one.
pub(super) fn lead_of(
    tx: &Transaction,
    task: i64,
    at: &str,
    command: bool,
    workflows: &Workflows,
) -> rusqlite::Result<Option<String>> {
    let (workflow, intervention, lead): (String, Option<String>, Option<String>) = tx.query_row(
        "SELECT workflow, intervention, lead FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    if command || intervention.as_deref() != Some(Intervention::HandsOff.as_str()) {
        return Ok(None);
    }
    let Some(flow) = workflows.get(&workflow) else {
        return Ok(None);
    };
    // A lead no trigger names any more has no workflow to answer in.
    if lead
        .as_ref()
        .is_none_or(|lead| !workflows.contains_key(&lead_workflow(lead)))
    {
        return Ok(None);
    }
    Ok(lead.filter(|_| explain::delegable(&flow.value, at, false)))
}

/// Queues a lead task that answers `ask` in the person's place. Its source event carries the ask,
/// so its first prompt names it.
pub(crate) fn call_lead(tx: &Transaction, ask: i64, lead: &str) -> rusqlite::Result<()> {
    let source = uuid::Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO tasks
           (key, workflow, step, state, band, lane, lane_derived, trigger, source, repo, entered)
         SELECT 'priory:ask:' || asks.id || ':' || asks.revision, ?2, 'answer', 'queued',
           tasks.band, tasks.lane, 0, ?3, ?4, tasks.repo, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         FROM asks JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1",
        params![ask, lead_workflow(lead), LEAD_TRIGGER, source],
    )?;
    let task = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO owns (task, resource) SELECT id, key FROM tasks WHERE id = ?1",
        [task],
    )?;
    tx.execute(
        "INSERT INTO inbox (id, type, time, data, links, task, outcome)
         SELECT ?2, 'priory.ask.routed', strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
           json_object('task', asks.task, 'key', tasks.key, 'ask', asks.id,
             'revision', asks.revision, 'question', asks.question, 'options', json(asks.options),
             'recommendation', asks.recommendation, 'tradeoff', asks.tradeoff,
             'title', asks.title, 'text', asks.text,
             'plan', coalesce(
               (SELECT json(ask_plans.files) FROM ask_plans WHERE ask_plans.ask = asks.id),
               (SELECT json(files) FROM ask_attachments WHERE ask_attachments.ask = asks.id))),
           '[]', ?3, 'created'
         FROM asks JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1",
        params![ask, source, task],
    )?;
    Ok(())
}

/// Applies a lead task's `answered` result to the ask it was called for, as answered by its agent.
pub(super) fn lead_answer(
    tx: &Transaction,
    run: &Run,
    arguments: &Value,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<(), String>> {
    if arguments["outcome"] != "answered" {
        return Ok(Ok(()));
    }
    let called = tx
        .query_row(
            "SELECT json_extract(inbox.data, '$.ask'), json_extract(inbox.data, '$.revision')
             FROM tasks JOIN inbox ON inbox.id = tasks.source
             WHERE tasks.id = ?1 AND tasks.trigger = ?2 AND inbox.type = 'priory.ask.routed'",
            params![run.task, LEAD_TRIGGER],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()?;
    let Some((ask, revision)) = called else {
        return Ok(Ok(()));
    };
    let text = arguments["summary"].as_str().unwrap_or_default().trim();
    let options: String = tx.query_row("SELECT options FROM asks WHERE id = ?1", [ask], |row| {
        row.get(0)
    })?;
    let options: Vec<String> = serde_json::from_str(&options).expect("options are stored as JSON");
    // A person may answer an agent's ask in free text; a lead picks one of its options.
    if !options.is_empty() && !options.iter().any(|option| option == text) {
        return Ok(Err(format!(
            "ask {ask} takes one of: {}",
            options.join(", ")
        )));
    }
    // Only the person knows whether they did what the option says.
    if crate::autopilot::reports_an_act(text) {
        return Ok(Err(format!(
            "ask {ask} waits for a person: the answer {text:?} says a person did something. \
             End with skipped"
        )));
    }
    let answer = Answer {
        ask,
        text: text.to_owned(),
        revision,
        run: false,
        by: format!("agent:{}", run.agent.as_deref().unwrap_or_default()),
        comments: Vec::new(),
    };
    Ok(answer_in_tx(tx, &answer, trace, head)?
        .map(drop)
        .map_err(|why| format!("{why}. If the person has the ask now, end with skipped")))
}

/// Drops the lead task still queued for `ask`, which a person answered or dismissed first.
pub(super) fn drop_lead(tx: &Transaction, ask: i64, why: &str) -> rusqlite::Result<()> {
    let queued = tx
        .prepare(
            "SELECT id FROM tasks WHERE trigger = ?1 AND state = 'queued'
             AND key LIKE 'priory:ask:' || ?2 || ':%'",
        )?
        .query_map(params![LEAD_TRIGGER, ask], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for task in queued {
        set(tx, task, "dropped", None, Some(why))?;
    }
    Ok(())
}

/// The confidence and rationale the result of `run` stated, if any.
pub(super) fn stated_by(
    tx: &Transaction,
    run: i64,
) -> rusqlite::Result<(Option<Confidence>, Option<String>)> {
    let stated = tx
        .query_row(
            "SELECT confidence, rationale FROM result_confidence WHERE run = ?1",
            [run],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    Ok(match stated {
        Some((confidence, rationale)) => (Confidence::parse(&confidence), Some(rationale)),
        None => (None, None),
    })
}

/// Whether the daemon approves the green plan `task` grades at step `at`, stated at `confidence`:
/// its `auto_answer` level is met, and a person decides again before any irreversible step.
pub(crate) fn auto_approves(
    tx: &Transaction,
    factory: &Factory,
    task: i64,
    workflow: &str,
    at: &str,
    outcome: &str,
    confidence: Option<Confidence>,
) -> rusqlite::Result<bool> {
    let Some(flow) = factory
        .workflows
        .get(workflow)
        .filter(|_| outcome == "green")
    else {
        return Ok(false);
    };
    let level: Option<String> = tx.query_row(
        "SELECT auto_answer FROM tasks WHERE id = ?1",
        [task],
        |row| row.get(0),
    )?;
    let level = level.as_deref().and_then(Confidence::parse);
    Ok(explain::plan_auto_approvable(
        &flow.value,
        at,
        level,
        confidence,
    ))
}

/// Answers the plan ask `ask` of `run`'s task `approved` as `auto`, as a person's approval would
/// move the task, with no notification.
pub(super) fn auto_approve(
    tx: &Transaction,
    run: &Run,
    ask: i64,
    trace: &Trace,
    rationale: &str,
) -> rusqlite::Result<()> {
    let (confidence, level, revision): (String, String, i64) = tx.query_row(
        "SELECT asks.confidence, tasks.auto_answer, asks.revision FROM asks
         JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1",
        [ask],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let (Some(confidence), Some(level)) =
        (Confidence::parse(&confidence), Confidence::parse(&level))
    else {
        return Ok(());
    };
    let answer = Answer {
        ask,
        text: PLAN_OPTIONS[0].to_owned(),
        revision,
        run: false,
        by: AUTO.to_owned(),
        comments: Vec::new(),
    };
    // A plan's approval runs no command and pins no commit, so it reads no branch head.
    if answer_in(tx, &answer, trace, &|_, _| None)?.is_err() {
        return Ok(());
    }
    tx.execute(
        "DELETE FROM push_queue WHERE kind = 'ask' AND item = ?1",
        [ask],
    )?;
    trace::auto_answered(
        tx,
        trace,
        run.id,
        ask,
        revision,
        PLAN_OPTIONS[0],
        [confidence, level],
        rationale,
    )
}

/// The options of the ask a `plan` task's grading step waits on.
pub(super) const PLAN_OPTIONS: [&str; 2] = ["approved", "rejected"];

/// Whether a `plan` task's grade waits for a person: the grade leads to a model or code step,
/// so no human step of the workflow approves the plan.
pub(super) fn gates_plan(
    tx: &Transaction,
    run: &Run,
    outcome: &str,
    target: &str,
    workflows: &Workflows,
) -> rusqlite::Result<bool> {
    if !GRADES.contains(&outcome) {
        return Ok(false);
    }
    let unattended =
        step(workflows, &run.workflow, target).is_some_and(|step| step.decides != Decider::Human);
    if !unattended {
        return Ok(false);
    }
    let intervention: Option<String> = tx.query_row(
        "SELECT intervention FROM tasks WHERE id = ?1",
        [run.task],
        |row| row.get(0),
    )?;
    Ok(intervention.as_deref() == Some(Intervention::Plan.as_str()))
}
