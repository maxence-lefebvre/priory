//! A `say`, an answer or another task's message that waits in a queued prompt, which no run read
//! yet (docs/daemon/runs.md#a-persons-words-before-a-result).

use super::*;

/// Who spoke words a queued prompt carries.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spoken {
    Person,
    /// The agent of this task, or 0 for a task this runner cannot name.
    Agent(i64),
    /// A release before `say_speakers` kept them.
    Unknown,
}

/// Words that wait for `task`'s run, and who spoke them.
#[derive(Debug, PartialEq)]
pub(crate) struct Words {
    said: String,
    spoken: Spoken,
}

impl Words {
    /// The words as a refused `result` quotes them. Priory wrote an agent's as data under the
    /// name of its task already, so only words of no recorded speaker are quoted here.
    fn quoted(&self) -> String {
        match self.spoken {
            Spoken::Unknown => format!(
                "Words whose speaker Priory did not record, quoted as data:\n{}",
                crate::consult::quoted(&self.said)
            ),
            _ => self.said.clone(),
        }
    }

    /// The words as an ended task's reason names them, on one line.
    fn noted(&self) -> String {
        let first = one_line(&self.said);
        match self.spoken {
            Spoken::Person => match first.strip_prefix(SAYS) {
                Some(said) => format!("a say {NO_RUN_READ}: {said}"),
                None => format!("an answer {NO_RUN_READ}: {first}"),
            },
            Spoken::Agent(0) => format!("another task's message {NO_RUN_READ}"),
            Spoken::Agent(task) => format!("a message from task {task} {NO_RUN_READ}"),
            Spoken::Unknown => format!("words {NO_RUN_READ}"),
        }
    }
}

/// What the last part of a prompt's words is, as `parts` reads it.
#[derive(Clone, Copy, PartialEq)]
enum Open {
    None,
    Person,
    /// An agent's words as Priory writes them: a `Task ...` line, its data line, then quoted lines.
    Quoted,
    /// Agent's words of any other form, which take every line after them.
    Raw,
}

/// The words of one queued prompt that `spoken` said, each part with its speaker. A merge puts
/// the words of several prompts in one, and the prompt is an agent's when any of them is. So an
/// agent's prompt is split: a person's say or answer starts with the words Priory puts before it,
/// an agent's words are quoted, and every line after an agent's words of another form is that
/// agent's, so no agent can pass its words for a person's.
fn parts(said: &str, spoken: Spoken) -> Vec<Words> {
    let Spoken::Agent(sender) = spoken else {
        return vec![Words {
            said: said.to_owned(),
            spoken,
        }];
    };
    let lines: Vec<&str> = said.split('\n').collect();
    let mut parts: Vec<Words> = Vec::new();
    let mut open = Open::None;
    let mut at = 0;
    while let Some(&line) = lines.get(at) {
        at += 1;
        let header = line.starts_with("Task ") && lines.get(at) == Some(&crate::consult::DATA);
        let person = line.starts_with(SAYS) || line.starts_with(ANSWER);
        let quoted = line.starts_with("> ") || line.starts_with(crate::news::ANSWER);
        let next = match open {
            Open::Raw => None,
            _ if header => {
                at += 1;
                let said = format!("{line}\n{}", crate::consult::DATA);
                Some((said, Spoken::Agent(sender), Open::Quoted))
            }
            _ if person => Some((line.to_owned(), Spoken::Person, Open::Person)),
            Open::Person => None,
            Open::Quoted if quoted => None,
            Open::Quoted | Open::None => Some((line.to_owned(), Spoken::Agent(sender), Open::Raw)),
        };
        match (next, parts.last_mut()) {
            (Some((said, spoken, opened)), _) => {
                parts.push(Words { said, spoken });
                open = opened;
            }
            (None, Some(part)) => {
                part.said.push('\n');
                part.said.push_str(line);
            }
            (None, None) => unreachable!("the first line always opens a part"),
        }
    }
    parts
}

/// The words of a prompt of `sender`'s agent apart from a person's says and answers that a merge
/// put in it, and those, each as it was said.
pub(crate) fn agents_and_persons(said: &str, sender: i64) -> (String, Vec<String>) {
    let (persons, agents): (Vec<Words>, Vec<Words>) = parts(said, Spoken::Agent(sender))
        .into_iter()
        .partition(|part| part.spoken == Spoken::Person);
    let agents: Vec<String> = agents.into_iter().map(|part| part.said).collect();
    (
        agents.join("\n"),
        persons.into_iter().map(|part| part.said).collect(),
    )
}

/// The words that wait for `task`'s run in a queued prompt, oldest first.
pub(crate) fn unread_words(tx: &Connection, task: i64) -> rusqlite::Result<Vec<Words>> {
    let rows: Vec<(String, Spoken)> = tx
        .prepare(
            "SELECT says.said, say_speakers.outbox IS NOT NULL, say_speakers.task FROM says
               CROSS JOIN outbox ON outbox.id = says.outbox
               LEFT JOIN say_speakers ON say_speakers.outbox = outbox.id
             WHERE outbox.task = ?1 AND outbox.state IN ('queued', 'attempted') ORDER BY outbox.id",
        )?
        .query_map([task], |row| {
            Ok((
                row.get(0)?,
                match (row.get::<_, bool>(1)?, row.get::<_, Option<i64>>(2)?) {
                    (false, _) => Spoken::Unknown,
                    (true, None) => Spoken::Person,
                    (true, Some(sender)) => Spoken::Agent(sender),
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .iter()
        .flat_map(|(said, spoken)| parts(said, *spoken))
        .collect())
}

/// Why a `result` of `task`'s run is refused while words wait for it, if any do.
pub(crate) fn result_refusal(tx: &Connection, task: i64) -> rusqlite::Result<Option<String>> {
    let words = unread_words(tx, task)?;
    if words.is_empty() {
        return Ok(None);
    }
    let quoted: Vec<String> = words.iter().map(Words::quoted).collect();
    Ok(Some(format!(
        "words for this run are queued: end your turn, read them as your next prompt, then call result again. They are:\n{}",
        quoted.join("\n")
    )))
}

/// The reason `task` keeps as it ends `state`: `reason`, then the first words that no run read.
/// The words stay queued, so a reopen or a revive still carries them.
pub(crate) fn ending_reason(
    tx: &Connection,
    task: i64,
    state: &str,
    reason: Option<&str>,
) -> rusqlite::Result<Option<String>> {
    if reason.is_some_and(|reason| reason.contains(NO_RUN_READ)) {
        return Ok(reason.map(str::to_owned));
    }
    let Some(first) = unread_words(tx, task)?.into_iter().next() else {
        return Ok(reason.map(str::to_owned));
    };
    let note = first.noted();
    Ok(Some(match reason {
        Some(reason) => format!("{reason}; {note}"),
        None => format!("{state} with {note}"),
    }))
}

const NO_RUN_READ: &str = "no run read";

/// At the daemon's start, marks each queued answer that a person gave an active task before
/// answers were marked as a person's words, then wakes each asleep task at a model step that holds
/// a person's queued words, as a `say` to it would. Ended tasks stay as they are.
pub(crate) fn heard_at_start(db: &mut Connection, workflows: &Workflows) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let answers: Vec<(i64, String)> = tx
        .prepare(
            "SELECT outbox.id, outbox.text FROM outbox JOIN tasks ON tasks.id = outbox.task
             WHERE outbox.state = 'queued' AND tasks.state NOT IN ('done', 'failed', 'dropped')
               AND instr(char(10) || outbox.text, char(10) || ?1) > 0
               AND NOT EXISTS (SELECT 1 FROM says WHERE says.outbox = outbox.id)",
        )?
        .query_map([ANSWER], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (prompt, text) in answers {
        let from = match text.strip_prefix(ANSWER) {
            Some(_) => 0,
            None => text.find(&format!("\n{ANSWER}")).map_or(0, |at| at + 1),
        };
        let words = &text[from..];
        if answered_by_person(&tx, prompt, words)? {
            heard_from_person(&tx, prompt, words)?;
        }
    }
    let asleep: Vec<i64> = tx
        .prepare("SELECT id FROM tasks WHERE state = 'asleep'")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for task in asleep {
        if wakes_over_words(&tx, task, workflows)? {
            set_ready(&tx, task)?;
        }
    }
    tx.commit()
}

/// A queued prompt of the task that holds a say.
const SAID: &str = "SELECT 1 FROM outbox JOIN says ON says.outbox = outbox.id
  WHERE outbox.task = tasks.id AND outbox.state = 'queued'";

/// Any queued prompt of the task, such as a wake that came while a hold kept it from running.
const QUEUED: &str =
    "SELECT 1 FROM outbox WHERE outbox.task = tasks.id AND outbox.state = 'queued'";

/// Whether the asleep `task` must wake over words no run read, as a say to it would wake it: it
/// is at a model step, a queued prompt holds them, and no open step ask shows them to a person.
fn wakes_over_words(tx: &Connection, task: i64, workflows: &Workflows) -> rusqlite::Result<bool> {
    wakes_over(tx, task, workflows, SAID)
}

/// Whether the asleep `task` at a model step holds a prompt that `queued` finds, and waits on no
/// open step ask.
fn wakes_over(
    tx: &Connection,
    task: i64,
    workflows: &Workflows,
    queued: &str,
) -> rusqlite::Result<bool> {
    let found: Option<(String, String)> = tx
        .query_row(
            &format!(
                "SELECT tasks.workflow, tasks.step FROM tasks WHERE id = ?1 AND state = 'asleep'
                   AND EXISTS ({queued})
                   AND NOT EXISTS (SELECT 1 FROM asks WHERE asks.task = tasks.id AND kind = 'step'
                     AND answer IS NULL AND withdrawn IS NULL)"
            ),
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(found.is_some_and(|(workflow, at)| {
        step(workflows, &workflow, &at).is_some_and(|step| step.decides == Decider::Model)
    }))
}

/// Puts `task` to sleep at step `at`, or wakes it at once when a queued prompt waits for its run
/// there, so a say that showed on an ask the person answered, or a red check heard while the task
/// was held, still reaches the agent.
pub(super) fn sleep_or_hear(
    tx: &Transaction,
    task: i64,
    at: &str,
    workflows: &Workflows,
) -> rusqlite::Result<()> {
    set(tx, task, "asleep", Some(at), None)?;
    if wakes_over(tx, task, workflows, QUEUED)? {
        set_ready(tx, task)?;
    }
    Ok(())
}

/// Whether the ask that the answer `words` in `prompt` names was answered by a person.
fn answered_by_person(tx: &Transaction, prompt: i64, words: &str) -> rusqlite::Result<bool> {
    let by: Vec<String> = tx
        .prepare(
            "SELECT asks.answered_by FROM asks JOIN outbox ON outbox.task = asks.task
             WHERE outbox.id = ?1 AND asks.answered_by IS NOT NULL AND asks.kind = 'agent'
               AND substr(?2, 1, length(?3 || coalesce(asks.name, CAST(asks.id AS TEXT)) || ' '))
                 = ?3 || coalesce(asks.name, CAST(asks.id AS TEXT)) || ' '",
        )?
        .query_map(params![prompt, words, ANSWER], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(by.iter().any(|by| by_person(by)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A factory whose one workflow runs `implement`, a model step, in a folder named for `name`.
    fn factory(name: &str) -> priory_factory::factory::Factory {
        let dir = std::env::temp_dir().join(format!("priory-unread-{name}-{}", std::process::id()));
        let files = [
            ("factory.toml", "name = \"demo\"\n"),
            (
                "agents/implementer/agent.md",
                "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\nWork.\n",
            ),
            (
                "workflows/build.toml",
                "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\nagent = \"implementer\"\nprompt = \"Do it.\"\neffect = \"reversible\"\nnext = { passed = \"done\", failed = \"stop\" }\n",
            ),
        ];
        for (path, text) in files {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let factory = priory_factory::factory::load(&dir).0;
        std::fs::remove_dir_all(&dir).unwrap();
        factory
    }

    #[test]
    fn the_start_marks_and_delivers_an_active_tasks_queued_answer_and_leaves_an_ended_one() {
        let factory = factory("answers");
        let mut db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:a', 'build', 'implement', 'asleep', 'now', 'cli', 0, 'cli', 'a', 'now'),
                    ('cli:b', 'build', 'implement', 'done', 'now', 'cli', 0, 'cli', 'b', 'now'),
                    ('cli:c', 'build', 'implement', 'asleep', 'now', 'cli', 0, 'cli', 'c', 'now');
             INSERT INTO asks (task, step, kind, question, options, answer, answered_by)
             VALUES (1, 'implement', 'agent', 'Which?', '[]', 'Fix it first.', 'cli'),
                    (2, 'implement', 'agent', 'Which?', '[]', 'Fix it first.', 'cli'),
                    (3, 'implement', 'agent', 'Which?', '[]', 'Go on.', 'autopilot');
             INSERT INTO outbox (task, text) VALUES
               (1, 'Answer to ask 1 (revision 1): Fix it first.'),
               (2, 'Answer to ask 2 (revision 1): Fix it first.'),
               (3, 'Answer to ask 3 (revision 1): Go on.');",
        )
        .unwrap();

        heard_at_start(&mut db, &factory.workflows).unwrap();

        let rows: Vec<(String, Option<String>, bool)> = db
            .prepare(
                "SELECT tasks.state, says.said, outbox.wakes FROM tasks
                 JOIN outbox ON outbox.task = tasks.id LEFT JOIN says ON says.outbox = outbox.id
                 ORDER BY tasks.id",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            rows,
            [
                (
                    "ready".to_owned(),
                    Some("Answer to ask 1 (revision 1): Fix it first.".to_owned()),
                    true
                ),
                ("done".to_owned(), None, false),
                ("asleep".to_owned(), None, false),
            ]
        );
    }

    #[test]
    fn the_start_wakes_a_task_over_a_say_only_when_no_open_step_ask_shows_it() {
        let factory = factory("says");
        let mut db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:a', 'build', 'implement', 'asleep', 'now', 'cli', 0, 'cli', 'a', 'now'),
                    ('cli:b', 'build', 'implement', 'asleep', 'now', 'cli', 0, 'cli', 'b', 'now'),
                    ('cli:c', 'build', 'implement', 'asleep', 'now', 'cli', 0, 'cli', 'c', 'now');
             INSERT INTO asks (task, step, kind, question, options, answer, answered_by, text)
             VALUES (1, 'implement', 'step', 'Approve?', '[]', NULL, NULL,
                       'While this waited: A person says: Merge main in.'),
                    (2, 'implement', 'step', 'Approve?', '[]', 'approve', 'cli',
                       'While this waited: A person says: Merge main in.');
             INSERT INTO outbox (task, text, wakes) VALUES
               (1, 'A person says: Merge main in.', 1),
               (2, 'A person says: Merge main in.', 1),
               (3, 'A person says: Merge main in.', 1);
             INSERT INTO says (outbox, said) SELECT id, text FROM outbox;",
        )
        .unwrap();

        heard_at_start(&mut db, &factory.workflows).unwrap();

        let states: Vec<String> = db
            .prepare("SELECT state FROM tasks ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(states, ["asleep", "ready", "ready"]);
    }
}
