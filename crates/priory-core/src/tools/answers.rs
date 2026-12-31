use super::*;

/// Applies a person's answer, or records why it was refused on the ask it names.
pub(crate) fn answer(
    db: &mut Connection,
    answer: &Called<Answer>,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(before) = answer.before(&tx)? {
        return Ok(before);
    }
    let applied = answer_in_tx(&tx, &answer.write, trace, head)?;
    if let Ok(reply) = &applied {
        answer.applied(&tx, reply)?;
    }
    tx.commit()?;
    Ok(applied)
}

/// Applies a person's answer in `tx`, or records why it was refused. The first answer to an ask's
/// current revision stands. A step's ask moves the task by the chosen option; an agent's ask queues
/// the answer as its next prompt. An answer toward a step the asked step `approves` records an
/// approval at the task's commit, which `head` reads from its worktree.
pub(crate) fn answer_in_tx(
    tx: &Transaction,
    answer: &Answer,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<String, String>> {
    let waiting = super::undo::waiting(tx, answer.ask)?;
    if waiting.is_none()
        && let Some(replaced) = replace_autopilot(tx, answer, trace)?
    {
        return Ok(Ok(replaced));
    }
    let mut applied = match (waiting, unfit(&answer.ask.to_string(), &answer.text)) {
        (Some(waiting), _) => Err(waiting),
        (None, Some(refused)) if autopilot_answered(tx, answer)?.is_some() => Err(refused),
        _ => answer_with_comments(tx, answer, trace, head)?,
    };
    if let Err(why) = &mut applied
        && unfit("", &answer.text).is_none()
        && by_person(&answer.by)
        && let Some(task) = autopilot_answered(tx, answer)?
        && say_refusal(tx, &trace.factory.workflows, task)?.is_none()
    {
        why.push_str(&format!(
            " by autopilot, and its task went on: tell it with `priory say {task} TEXT`"
        ));
    }
    if let Err(why) = &applied {
        let refused: String = answer.text.chars().take(REFUSED_CHARS).collect();
        tx.execute(
            "INSERT INTO ask_refusals (ask, revision, answer, by, why)
             SELECT id, ?2, ?3, ?4, ?5 FROM asks WHERE id = ?1",
            params![answer.ask, answer.revision, refused, answer.by, why],
        )?;
    }
    Ok(applied)
}

/// `answer_in`, once the comments the answer carries are stored. A refused answer keeps none.
fn answer_with_comments(
    tx: &Transaction,
    answer: &Answer,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<String, String>> {
    let stored = match crate::plan::with_answer(tx, answer.ask, answer.revision, &answer.comments)?
    {
        Ok(stored) => stored,
        Err(refused) => return Ok(Err(refused)),
    };
    let applied = answer_in(tx, answer, trace, head)?;
    if applied.is_err() {
        crate::plan::drop_comments(tx, &stored)?;
    }
    Ok(applied)
}

/// Why ask `label` takes no answer `text`: it is blank or too long.
fn unfit(label: &str, text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return Some(format!("ask {label} takes no blank answer"));
    }
    (text.len() > ANSWER_BYTES).then(|| {
        format!(
            "ask {label} takes an answer of at most {ANSWER_BYTES} bytes, not {}",
            text.len()
        )
    })
}

/// Whether `by`, an answer's author, is a person, and no agent, session or the daemon itself.
pub(crate) fn by_person(by: &str) -> bool {
    by != AUTO && by != AUTOPILOT && !by.starts_with("agent:") && !by.starts_with(SESSION)
}

/// The task of the ask that `answer` names, when autopilot answered it at that revision.
fn autopilot_answered(tx: &Transaction, answer: &Answer) -> rusqlite::Result<Option<i64>> {
    tx.query_row(
        "SELECT task FROM asks WHERE id = ?1 AND revision = ?2 AND answered_by = ?3
         AND answer IS NOT NULL AND withdrawn IS NULL",
        params![answer.ask, answer.revision, AUTOPILOT],
        |row| row.get(0),
    )
    .optional()
}

/// Puts a person's answer in place of the one autopilot gave an agent's ask, while the prompt that
/// carries it is still queued. The agent then reads only the person's.
fn replace_autopilot(
    tx: &Transaction,
    answer: &Answer,
    trace: &Trace,
) -> rusqlite::Result<Option<String>> {
    if !by_person(&answer.by) || unfit("", &answer.text).is_some() {
        return Ok(None);
    }
    let Some(task) = autopilot_answered(tx, answer)? else {
        return Ok(None);
    };
    let (kind, given): (String, String) = tx.query_row(
        "SELECT kind, answer FROM asks WHERE id = ?1",
        [answer.ask],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if kind != "agent" {
        return Ok(None);
    }
    let prompt = |text: &str| answer_prompt(&answer.ask.to_string(), answer.revision, text);
    let queued = tx
        .prepare("SELECT id, text FROM outbox WHERE task = ?1 AND state = 'queued' ORDER BY id")?
        .query_map([task], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let old = format!("\n{}", prompt(&given));
    let Some((id, text)) = queued
        .into_iter()
        .map(|(id, text)| (id, format!("\n{text}")))
        .find(|(_, text)| text.contains(&old))
    else {
        return Ok(None);
    };
    let text = text.replacen(&old, &format!("\n{}", prompt(&answer.text)), 1);
    tx.execute(
        "UPDATE outbox SET text = ?2 WHERE id = ?1",
        params![id, &text[1..]],
    )?;
    heard_from_person(tx, id, &prompt(&answer.text))?;
    tx.execute(
        &format!("UPDATE asks SET answer = ?2, answered = {NOW}, answered_by = ?3 WHERE id = ?1"),
        params![answer.ask, answer.text, answer.by],
    )?;
    let replaced = json!({
        "ask": answer.ask.to_string(),
        "revision": answer.revision,
        "option": answer.text,
        "replaced": given,
        "by": answer.by,
    });
    trace::autopilot(
        tx,
        trace,
        "factory.ask.autopilot_replaced",
        answer.ask,
        replaced,
    )?;
    Ok(Some(format!(
        "ask {} answered, in place of autopilot's answer {given}",
        answer.ask
    )))
}

/// Marks the queued `prompt` as holding a person's `words`, as a person's `say` is marked, so the
/// rules for a person's words reach it.
pub(super) fn heard_from_person(
    tx: &Transaction,
    prompt: i64,
    words: &str,
) -> rusqlite::Result<()> {
    tx.execute("UPDATE outbox SET wakes = 1 WHERE id = ?1", [prompt])?;
    hear(tx, prompt, Some(words))?;
    spoke(tx, prompt, Some(Speaker::Person))
}

/// The first words of the line that carries an answer to its agent.
pub(crate) const ANSWER: &str = "Answer to ask ";

/// The line that carries `text`, the answer to ask `label`, to its agent.
fn answer_prompt(label: &str, revision: i64, text: &str) -> String {
    format!("{ANSWER}{label} (revision {revision}): {text}")
}

/// The longest answer an ask takes.
const ANSWER_BYTES: usize = 16 * 1024;

/// How much of a refused answer an ask keeps.
const REFUSED_CHARS: usize = 200;

/// Applies `answer` in `tx`. A refusal writes nothing, except that a plan that changed since the
/// ask showed it is shown as the ask's next revision.
pub(crate) fn answer_in(
    tx: &Transaction,
    answer: &Answer,
    trace: &Trace,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<String, String>> {
    if let Some(waiting) = super::undo::waiting(tx, answer.ask)? {
        return Ok(Err(waiting));
    }
    let workflows = &trace.factory.workflows;
    let OpenAsk {
        label,
        task,
        kind,
        step: at,
        options,
        workflow,
        state,
        command,
    } = match open_ask(tx, answer.ask, Some(answer.revision))? {
        Ok(ask) => ask,
        Err(error) => return Ok(Err(error)),
    };
    let options: Vec<String> = serde_json::from_str(&options).expect("options are stored as JSON");
    if let Some(refused) = unfit(&label, &answer.text) {
        return Ok(Err(refused));
    }
    let asked = step(workflows, &workflow, &at);
    let plan_gate = kind == "step"
        && asked.is_some_and(|asked| asked.decides == Decider::Model && asked.debate.is_none());
    let typed;
    let answer = match option_typed(&answer.text, &options) {
        Some(option) if *option != answer.text => {
            typed = Answer {
                text: option.clone(),
                by: answer.by.clone(),
                comments: Vec::new(),
                ..*answer
            };
            &typed
        }
        _ => answer,
    };
    // A gate's and a breaker's asks read the answer as given: they take no plan comments.
    if let Some(applied) = crate::gates::answered(tx, trace, answer, &options)? {
        return Ok(applied);
    }
    if let Some(applied) = crate::abbots::caps::answered(tx, answer.ask, &answer.text, &answer.by)?
    {
        return Ok(applied);
    }
    // The option is the answer as given, before the comments on its plan's lines join it.
    let given = answer.text.clone();
    // An answer carries those comments after its text, or as a step's note.
    let commented;
    let answer = match crate::plan::comments_block(tx, answer.ask, answer.revision, task.is_some())?
    {
        Some(block) => {
            let joint = if kind == "step" && options.contains(&answer.text) {
                ": "
            } else {
                "\n\n"
            };
            commented = Answer {
                ask: answer.ask,
                text: format!("{}{joint}{block}", answer.text),
                revision: answer.revision,
                run: answer.run,
                by: answer.by.clone(),
                comments: Vec::new(),
            };
            &commented
        }
        _ => answer,
    };
    let hold = crate::hold::of_ask(tx, answer.ask)?;
    let noted = answer
        .text
        .split_once(':')
        .filter(|(_, note)| {
            kind == "step" && !options.contains(&answer.text) && !note.trim().is_empty()
        })
        .and_then(|(option, note)| Some((option_typed(option, &options)?, note.trim())));
    let (chosen, note) = match noted {
        Some((known, note)) => (known.clone(), Some(note)),
        None if options.contains(&given) => (given.clone(), None),
        None => (answer.text.clone(), None),
    };
    let runs = command
        .as_deref()
        .filter(|_| kind == "agent" || kind == "step")
        .and_then(|command| serde_json::from_str::<command::Command>(command).ok())
        .filter(|command| command.runs.contains(&chosen));
    if (kind == "step" || hold.is_some())
        && !options.contains(&chosen)
        && let Some(meant) = meant(&given, &options)
    {
        return Ok(Err(format!(
            "ask {label} takes one of: {}; did you mean {meant}?",
            options.join(", ")
        )));
    }
    if plan_gate
        && !options.contains(&chosen)
        && let Some(task) = task
    {
        return redirect::redirect(tx, trace, answer, task, &label, &workflow, &at, &options);
    }
    let written = hold.is_some()
        || (kind == "step"
            && asked.is_some_and(|asked| asked.decides == Decider::Human)
            // Going back can rerun an autonomous irreversible step with no person deciding.
            && !answer.by.starts_with(SESSION));
    if written
        && !options.contains(&chosen)
        && let Some(task) = task
    {
        let by = decider(&answer.by);
        if let Some(hold) = hold {
            let text = format!("{by} wrote on ask {label}: {}", answer.text);
            let unstarted: bool = tx.query_row(
                "SELECT resume = 'queued' FROM holds WHERE id = ?1",
                [hold],
                |row| row.get(0),
            )?;
            // A first run's prompt and a debate's turn are built at the start: queued text would
            // precede them.
            if unstarted || asked.is_some_and(|asked| asked.debate.is_some()) {
                tx.execute(
                    "INSERT INTO outbox (task, text, state) VALUES (?1, ?2, 'held')",
                    params![task, text],
                )?;
            } else {
                queue_first(tx, task, &text)?;
            }
            void_approvals(tx, task)?;
            return Ok(Ok(format!(
                "ask {label}: the text waits for the task's next run; its hold still takes one of: {}",
                options.join(", ")
            )));
        }
        let Some(back) = written_back(tx, answer.ask)? else {
            return Ok(Err(format!(
                "ask {label} takes one of: {}; no earlier model step reads a written answer",
                options.join(", ")
            )));
        };
        if let Some(refused) = plan_changed(tx, answer, &label)? {
            return Ok(Err(refused));
        }
        tx.execute(
            &format!(
                "UPDATE asks SET answer = ?2, answered = {NOW}, answered_by = ?3 WHERE id = ?1"
            ),
            params![answer.ask, answer.text, answer.by],
        )?;
        drop_lead(tx, answer.ask, &format!("ask {label} was answered first"))?;
        void_approvals(tx, task)?;
        trace::ended(tx, trace, task, "written", None)?;
        queue_first(
            tx,
            task,
            &format!("{by} answered step {at} in writing: {}", answer.text),
        )?;
        enter(tx, task, &workflow, &back, None, "", trace.factory)?;
        return Ok(Ok(format!("ask {label} answered: back to step {back}")));
    }
    if (kind == "step" || hold.is_some()) && !options.contains(&chosen) {
        return Ok(Err(format!(
            "ask {label} takes one of: {}",
            options.join(", ")
        )));
    }
    let target = match (kind == "step", asked) {
        (false, _) => None,
        // A `plan` task's grading step: an approval moves it by its grade.
        (true, Some(asked)) if asked.debate.is_some() => {
            Some(answered_target(workflows, &workflow, &at, &chosen))
        }
        (true, Some(asked)) if asked.decides == Decider::Model => Some(match chosen.as_str() {
            "approved" => {
                let grade: Option<String> = match task {
                    Some(task) => {
                        tx.query_row("SELECT grade FROM tasks WHERE id = ?1", [task], |row| {
                            row.get(0)
                        })?
                    }
                    None => None,
                };
                grade
                    .as_deref()
                    .and_then(|grade| asked.next.get(grade))
                    .cloned()
                    .unwrap_or_else(|| format!("{at}?{}", grade.unwrap_or_default()))
            }
            _ => "stop".to_owned(),
        }),
        (true, _) => Some(answered_target(workflows, &workflow, &at, &chosen)),
    };
    // A note goes where someone reads it: the next model step's prompt, the next human step's
    // question, or the dropped task's reason.
    let reads_note = |target: &str| {
        target == "stop"
            || step(workflows, &workflow, target).is_some_and(|next| {
                next.debate.is_none() && matches!(next.decides, Decider::Model | Decider::Human)
            })
    };
    if let (Some(_), Some(target)) = (note, target.as_deref())
        && (runs.is_some() || !reads_note(target))
    {
        return Ok(Err(format!(
            "ask {label} answered {chosen} leads to {target}, which reads no note: answer {chosen} alone"
        )));
    }
    if let Some(runs) = &runs
        && !answer.run
    {
        return Ok(Err(format!(
            "ask {label} runs {} in {} (target {}), bound to revision {}, when answered {:?}: answer again with --run to run it",
            runs.shown(),
            runs.dir.display(),
            runs.target,
            answer.revision,
            given
        )));
    }
    if kind == "step"
        && let Some(task) = task
    {
        let target = answered_target(workflows, &workflow, &at, &chosen);
        let go = step(workflows, &workflow, &target)
            .is_some_and(|starts| starts.action.as_deref() == Some("start-batch"));
        if let Err(refused) = crate::batch::answering(tx, task, go, &answer.by)? {
            return Ok(Err(refused));
        }
    }
    if let Some(refused) = plan_changed(tx, answer, &label)? {
        return Ok(Err(refused));
    }
    tx.execute(
        &format!("UPDATE asks SET answer = ?2, answered = {NOW}, answered_by = ?3 WHERE id = ?1"),
        params![answer.ask, answer.text, answer.by],
    )?;
    drop_lead(tx, answer.ask, &format!("ask {label} was answered first"))?;
    let Some(task) = task else {
        crate::deliver::queue(
            tx,
            answer.ask,
            Some(&answer.text),
            Some(&answer.by),
            trace.factory,
        )?;
        if command.is_some() {
            return Ok(Ok(format!(
                "ask {label} answered; its command does not run: Priory runs only the commands of its own runs' asks"
            )));
        }
        let confirms = crate::plan::carried::confirms(tx, answer.ask, &answer.text);
        return Ok(Ok(format!("ask {label} answered{confirms}")));
    };
    if let Some(runs) = runs {
        if kind == "step" {
            let target = answered_target(workflows, &workflow, &at, &chosen);
            approve(
                tx,
                task,
                answer,
                &approvals(workflows, &workflow, &at, &target),
                head,
            )?;
        }
        withdraw_waits(tx, answer.ask, "answered-elsewhere")?;
        tx.execute(
            "INSERT INTO actions (task, step, action, status, ask, revision, command, generation)
             VALUES (?1, ?2, 'answer', 'running', ?3, ?4, ?5,
               (SELECT generation FROM tasks WHERE id = ?1))",
            params![
                task,
                at,
                answer.ask,
                answer.revision,
                serde_json::to_string(&runs).expect("a command serializes")
            ],
        )?;
        // A running task keeps the sweep from removing the worktree the command runs in.
        tx.execute(
            "UPDATE tasks SET state = 'running' WHERE id = ?1 AND state = 'asleep'",
            [task],
        )?;
        return Ok(Ok(format!(
            "ask {label} answered: running {} in {}",
            runs.shown(),
            runs.dir.display()
        )));
    }
    if let Some(hold) = hold {
        crate::hold::answered(tx, hold, &answer.text)?;
    } else if let Some(target) = target {
        if asked.is_some_and(|asked| asked.debate.is_some()) {
            // A person's pick on a debate that did not converge: the record's decider is human.
            let debate = crate::debate::picked(tx, trace.factory, task, &at, &chosen)?;
            trace::ended_with(tx, trace, task, &chosen, None, Some("human"), debate)?;
        } else if !asked.is_some_and(|asked| asked.decides == Decider::Model) {
            approve(
                tx,
                task,
                answer,
                &approvals(workflows, &workflow, &at, &target),
                head,
            )?;
            // A note on an approval step's answer that stops the task or sends the work back to a
            // model step is a rejection, with why: a lesson for that step.
            let sent_back = target == "stop"
                || step(workflows, &workflow, &target)
                    .is_some_and(|next| next.decides == Decider::Model);
            if let Some(note) = note
                && sent_back
                && asked.is_some_and(|asked| !asked.approves.is_empty())
            {
                crate::memories::propose_lesson(
                    tx, trace, task, &workflow, &at, answer.ask, &chosen, note,
                )?;
            }
            trace::ended(tx, trace, task, &chosen, None)?;
            crate::grades::answered(tx, trace, task, &at, &chosen, &target)?;
        }
        let note = note.map(|note| {
            format!(
                "{} answered {chosen} on step {at}, with a note: {note}",
                decider(&answer.by)
            )
        });
        let next = step(workflows, &workflow, &target).map(|next| &next.decides);
        if let (Some(note), Some(Decider::Model)) = (&note, next) {
            queue_first(tx, task, note)?;
        }
        let line = note.as_deref().map(one_line);
        let context = line.as_deref().filter(|_| next == Some(&Decider::Human));
        enter(
            tx,
            task,
            &workflow,
            &target,
            None,
            context.unwrap_or_default(),
            trace.factory,
        )?;
        if let (Some(line), "stop") = (&line, target.as_str()) {
            tx.execute(
                "UPDATE tasks SET reason = ?2 WHERE id = ?1",
                params![task, line],
            )?;
        }
    } else if chosen == "stop" && super::stops::stopped(tx, answer.ask, task)? {
        // A person stopped a CI watch: only a new head, a merge or a close reopens its gates.
    } else {
        withdraw_waits(tx, answer.ask, "answered-elsewhere")?;
        let line = answer_prompt(&label, answer.revision, &answer.text);
        let prompt = wake(tx, task, &line)?;
        if by_person(&answer.by) {
            heard_from_person(tx, prompt, &line)?;
        }
        // An answer that beats the run's Stop leaves it running: the answer is its next prompt.
        if state == "asleep" {
            set(tx, task, "ready", None, None)?;
            raise(tx, task)?;
        }
    }
    let confirms = crate::plan::carried::confirms(tx, answer.ask, &answer.text);
    Ok(Ok(format!("ask {label} answered{confirms}")))
}
