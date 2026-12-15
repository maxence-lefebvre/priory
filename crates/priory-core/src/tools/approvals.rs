use super::*;

/// Why `answer` is refused when the plan its ask showed changed: the ask then shows the plan as its
/// next revision.
pub(super) fn plan_changed(
    tx: &Transaction,
    answer: &Answer,
    label: &str,
) -> rusqlite::Result<Option<String>> {
    if !crate::plan::changed(tx, answer.ask)? {
        return Ok(None);
    }
    crate::plan::again(tx, answer.ask)?;
    tx.execute(
        "UPDATE asks SET revision = revision + 1 WHERE id = ?1",
        [answer.ask],
    )?;
    unroute(tx, answer.ask)?;
    Ok(Some(format!(
        "the plan of ask {label} changed since revision {}: read revision {} and answer again",
        answer.revision,
        answer.revision + 1
    )))
}

/// The option that `text` is, case and surrounding whitespace ignored.
pub(super) fn option_typed<'a>(text: &str, options: &'a [String]) -> Option<&'a String> {
    let typed = text.trim().to_lowercase();
    options.iter().find(|option| option.to_lowercase() == typed)
}

/// The option that `text`, or its part before a colon, misspells: it differs from the option only
/// by case and whitespace, or is a lone word a letter or two away from one of 5 letters or more.
pub(crate) fn meant<'a>(text: &str, options: &'a [String]) -> Option<&'a String> {
    let squeeze = |text: &str| -> Vec<char> {
        text.chars()
            .filter(|char| !char.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let head = text.split(':').next().unwrap_or_default();
    options
        .iter()
        .flat_map(|option| [text, head].map(|typed| (typed.trim(), option)))
        .map(|(typed, option)| {
            let known = squeeze(option);
            let lone = !typed.contains(char::is_whitespace);
            let most = if lone && known.len() >= 5 { 2 } else { 0 };
            (distance(&squeeze(typed), &known), most, option)
        })
        .filter(|(far, most, _)| far <= most)
        .min_by_key(|(far, ..)| *far)
        .map(|(.., option)| option)
}

/// The Levenshtein distance between `left` and `right`.
fn distance(left: &[char], right: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (at, a) in left.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = at + 1;
        for (to, b) in right.iter().enumerate() {
            let cost = diagonal + usize::from(a != b);
            diagonal = row[to + 1];
            row[to + 1] = cost.min(diagonal + 1).min(row[to] + 1);
        }
    }
    row[right.len()]
}

/// Voids the approvals of `task`'s current generation, so each irreversible step asks again.
pub(super) fn void_approvals(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE approvals SET commit_sha = NULL WHERE task = ?1
           AND generation IS (SELECT generation FROM tasks WHERE id = ?1)",
        [task],
    )
    .map(drop)
}

/// SQL over an ask as `asks` and its task as `tasks`: the model step that a person's written answer
/// goes back to, the last its task ran in its current generation that reads one, or null.
const WRITES_BACK: &str = "(SELECT runs.step FROM runs JOIN written_steps AS reads
       ON reads.workflow = tasks.workflow AND reads.step = runs.step AND reads.reads
     WHERE runs.task = asks.task
       AND runs.id > (SELECT coalesce(max(task_ends.run), 0) FROM task_ends
         WHERE task_ends.task = asks.task AND task_ends.generation < tasks.generation)
     ORDER BY runs.id DESC LIMIT 1)";

/// SQL over an ask as `asks` and its task as `tasks`: whether the ask takes a person's written
/// answer. A hold's ask, an agent's ask and a plan gate take one; a human step's ask takes one
/// only when `WRITES_BACK` finds a step, and `answer_in` refuses it otherwise.
pub(crate) fn takes_text() -> String {
    format!(
        "(asks.kind != 'step'
       OR EXISTS (SELECT 1 FROM holds WHERE holds.ask = asks.id AND holds.released IS NULL)
       OR EXISTS (SELECT 1 FROM written_steps AS asked
         WHERE asked.workflow = tasks.workflow AND asked.step = asks.step
           AND (asked.asks = 'redirect' OR (asked.asks = 'back' AND {WRITES_BACK} IS NOT NULL))))"
    )
}

/// The model step that a person's written answer to ask `ask` goes back to, by `WRITES_BACK`.
pub(super) fn written_back(tx: &Transaction, ask: i64) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        &format!("SELECT {WRITES_BACK} FROM asks LEFT JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1"),
        [ask],
        |row| row.get(0),
    )
}

/// Where answer `answer` to the ask of step `at` leads.
pub(super) fn answered_target(
    workflows: &Workflows,
    workflow: &str,
    at: &str,
    answer: &str,
) -> String {
    step(workflows, workflow, at)
        .and_then(|step| step.next.get(answer))
        .cloned()
        .unwrap_or_else(|| format!("{at}?{answer}"))
}

/// The irreversible steps that step `at` approves and `target` leads toward.
pub(super) fn approvals<'a>(
    workflows: &'a Workflows,
    workflow: &str,
    at: &str,
    target: &str,
) -> Vec<&'a String> {
    workflows
        .get(workflow)
        .and_then(|flow| Some((&flow.value, flow.value.step(at)?)))
        .into_iter()
        .flat_map(|(flow, asked)| {
            asked
                .approves
                .iter()
                .filter(|approved| flow.reaches(target, approved))
        })
        .collect()
}

/// The command `step`'s ask stores as JSON, its target resolved to a folder as an agent's ask
/// command is, or why it cannot run for the task.
pub(super) fn step_command(
    tx: &Transaction,
    task: i64,
    step: &Step,
    values: &BTreeMap<&'static str, String>,
    factory: &Factory,
) -> rusqlite::Result<Result<Option<String>, String>> {
    let Some(command) = &step.command else {
        return Ok(Ok(None));
    };
    let worktree: Option<String> =
        tx.query_row("SELECT worktree FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
    let options: Vec<&str> = step.options.iter().map(String::as_str).collect();
    let mut asked = serde_json::to_value(command).expect("a step command serializes");
    asked["argv"] = command
        .argv
        .iter()
        .map(|arg| command::filled(arg, values))
        .collect();
    Ok(
        command::parse(&asked, &options, "", worktree.as_deref(), factory).map(|mut parsed| {
            parsed.timeout = step.timeout.map(|timeout| timeout.as_secs());
            Some(serde_json::to_string(&parsed).expect("a command serializes"))
        }),
    )
}

/// The values of the event fields that `step`'s question and command name, from the task's
/// source event, or why the task cannot take them.
pub(super) fn step_values(
    tx: &Transaction,
    task: i64,
    step: &Step,
) -> rusqlite::Result<Result<BTreeMap<&'static str, String>, String>> {
    let texts: Vec<&str> = step
        .question
        .iter()
        .chain(step.command.iter().flat_map(|command| &command.argv))
        .map(String::as_str)
        .collect();
    let data: Option<String> = tx
        .query_row(
            "SELECT inbox.data FROM tasks JOIN inbox ON inbox.id = tasks.source WHERE tasks.id = ?1",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    let data = data.and_then(|data| serde_json::from_str::<Value>(&data).ok());
    Ok(command::event_values(&texts, data.as_ref()))
}

/// An open ask, as `open_ask` finds it. An outside ask has no task, and an empty step, workflow
/// and state.
pub(super) struct OpenAsk {
    pub(super) label: String,
    pub(super) task: Option<i64>,
    pub(super) kind: String,
    pub(super) step: String,
    pub(super) options: String,
    pub(super) workflow: String,
    pub(super) state: String,
    pub(super) command: Option<String>,
}

/// The ask `id` if a person can still answer or dismiss it at `revision`, else why not.
pub(super) fn open_ask(
    tx: &Transaction,
    id: i64,
    revision: Option<i64>,
) -> rusqlite::Result<Result<OpenAsk, String>> {
    let found = tx
        .query_row(
            "SELECT coalesce(asks.name, CAST(asks.id AS TEXT)), asks.task, asks.kind, coalesce(asks.step, ''),
               asks.revision, asks.options, asks.answer, coalesce(tasks.workflow, ''),
               coalesce(tasks.state, ''), asks.withdrawn_reason, asks.command
             FROM asks LEFT JOIN tasks ON tasks.id = asks.task WHERE asks.id = ?1",
            [id],
            |row| {
                Ok((
                    OpenAsk {
                        label: row.get(0)?,
                        task: row.get(1)?,
                        kind: row.get(2)?,
                        step: row.get(3)?,
                        options: row.get(5)?,
                        workflow: row.get(7)?,
                        state: row.get(8)?,
                        command: row.get(10)?,
                    },
                    row.get::<_, i64>(4)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(9)?,
                ))
            },
        )
        .optional()?;
    let Some((ask, at, answered, withdrawn_reason)) = found else {
        return Ok(Err(format!("there is no ask {id}")));
    };
    let (label, task) = (&ask.label, ask.task.unwrap_or_default());
    let refused = match withdrawn_reason.as_deref() {
        Some("dismissed") => Some(format!("ask {label} was dismissed")),
        // Only asks withdrawn before a wait's firing kept them open have this reason.
        Some("sibling-fired") => Some(format!(
            "ask {label} was withdrawn when a wait of its run fired first"
        )),
        Some("task-ended") => Some(format!("ask {label} was withdrawn when task {task} ended")),
        Some("moved-on") => Some(format!(
            "ask {label} was withdrawn when a later run of task {task} called another tool"
        )),
        Some("revived") => Some(format!(
            "ask {label} was withdrawn when task {task} was revived"
        )),
        Some(reason) => Some(format!("ask {label} was withdrawn: {reason}")),
        None if ["done", "failed", "dropped"].contains(&ask.state.as_str()) => {
            Some(format!("task {task} is {}", ask.state))
        }
        None => answered.map(|answered| format!("ask {label} is already answered: {answered}")),
    };
    if let Some(refused) = refused {
        return Ok(Err(refused));
    }
    if let Some(revision) = revision.filter(|revision| *revision != at) {
        return Ok(Err(format!(
            "ask {label} is at revision {at}, not {revision}"
        )));
    }
    Ok(Ok(ask))
}

/// Why ask `id` cannot be answered or dismissed at `revision`, as `priory answer` is told.
pub(crate) fn still_open(
    tx: &Transaction,
    id: i64,
    revision: i64,
) -> rusqlite::Result<Result<(), String>> {
    Ok(open_ask(tx, id, Some(revision))?.map(drop))
}
