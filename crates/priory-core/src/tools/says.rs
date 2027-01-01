use super::*;

/// The first words of a person's `say` text in the agent's prompt.
pub(crate) const SAYS: &str = "A person says: ";

/// Why a task has no open pull request when it owns none at all.
pub(crate) const OWNS_NONE: &str = "owns no pull request";

/// Who spoke a say: a person, or the agent of a task.
#[derive(Clone, Copy)]
pub(crate) enum Speaker {
    Person,
    Agent(i64),
}

/// Records who spoke the prompt `prompt`. Any agent's words in it make it no person's own.
pub(super) fn spoke(
    tx: &Transaction,
    prompt: i64,
    speaker: Option<Speaker>,
) -> rusqlite::Result<()> {
    let Some(speaker) = speaker else {
        return Ok(());
    };
    let task = match speaker {
        Speaker::Person => None,
        Speaker::Agent(task) => Some(task),
    };
    tx.execute(
        "INSERT INTO say_speakers (outbox, task) VALUES (?1, ?2)
         ON CONFLICT (outbox) DO UPDATE SET task = coalesce(say_speakers.task, excluded.task)",
        params![prompt, task],
    )
    .map(drop)
}

/// As `say`, from `speaker`, but a task that waits on a step's ask, where no agent runs while a
/// person decides, shows `text` on that ask and queues it for its next agent run.
pub(crate) fn say_or_hold(
    tx: &Transaction,
    task: i64,
    text: &str,
    state: &str,
    workflows: &Workflows,
    speaker: Speaker,
) -> rusqlite::Result<Result<String, String>> {
    if !["done", "failed", "dropped"].contains(&state) && tell_ask(tx, task, text)? {
        // It wakes as any say does, so a run that reads a merge of it never sleeps over it.
        tx.execute(
            "INSERT INTO outbox (task, text, wakes) VALUES (?1, ?2, 1)",
            params![task, text],
        )?;
        hear(tx, tx.last_insert_rowid(), Some(text))?;
        spoke(tx, tx.last_insert_rowid(), Some(speaker))?;
        let at: String = tx.query_row("SELECT step FROM tasks WHERE id = ?1", [task], |row| {
            row.get(0)
        })?;
        return Ok(Ok(format!(
            "task {task} waits at step {at}: its ask shows it, and its next agent run reads it"
        )));
    }
    queue_say(tx, task, text, state, workflows, Some(speaker))
}

/// Reopens the done `task` with `text` as its first prompt on `wanted`, else its lowest open pull
/// request, or says why not.
pub(crate) fn say_reopens(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    text: &str,
    wanted: Option<&str>,
) -> rusqlite::Result<Result<String, String>> {
    let resource = match open_pull_request(tx, task, wanted)? {
        Ok(resource) => resource,
        Err(why) => return Ok(Err(format!("task {task} is done and {why}"))),
    };
    let target = match reopens_at(tx, &trace.factory.workflows, task, &resource)? {
        Ok(target) => target,
        Err(why) => return Ok(Err(format!("task {task} is done and {why}"))),
    };
    let (workflow, at, generation): (String, String, i64) = tx.query_row(
        "SELECT workflow, step, generation FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let generation = reenter(tx, trace, task, &workflow, &at, generation, &resource)?;
    let prompt = format!(
        "{text}\nThis reopened your done task as generation {generation}: {resource} is still open. Check the worktree, then continue."
    );
    wake_on(tx, task, &prompt, None)?;
    crate::state::restart(tx, task)?;
    trace::reopened(tx, trace, task, &resource, Some(&resource))?;
    Ok(Ok(format!(
        "task {task} reopened at {target}, generation {generation}"
    )))
}

/// Why a person's `say` to the done `task` would be refused, as `say_reopens` refuses it, or none
/// when it would reopen the task or wait for its pull request.
pub(crate) fn done_say_refusal(
    tx: &Connection,
    workflows: &Workflows,
    task: i64,
) -> rusqlite::Result<Option<String>> {
    if crate::late_says::awaited(tx, workflows, task)?.is_some() {
        return Ok(None);
    }
    let reopens = match open_pull_request(tx, task, None)? {
        Ok(resource) => reopens_at(tx, workflows, task, &resource)?.map(drop),
        Err(why) => Err(why),
    };
    Ok(reopens
        .err()
        .map(|why| format!("task {task} is done and {why}")))
}

/// Whether a `say` on `wanted`, else on no pull request in particular, reopens the done `task`, or
/// why not. Without `factory`, its step goes unchecked.
pub(crate) fn says_reopens(
    tx: &Connection,
    task: i64,
    factory: Option<&Factory>,
    wanted: Option<&str>,
) -> rusqlite::Result<Result<(), String>> {
    let resource = match open_pull_request(tx, task, wanted)? {
        Ok(resource) => resource,
        Err(why) => return Ok(Err(why)),
    };
    match factory {
        Some(factory) => Ok(reopens_at(tx, &factory.workflows, task, &resource)?.map(drop)),
        None => {
            let key: String =
                tx.query_row("SELECT key FROM tasks WHERE id = ?1", [task], |row| {
                    row.get(0)
                })?;
            Ok(rival(tx, task, &key)?.map_or(Ok(()), Err))
        }
    }
}

/// The step the done `task` reopens at for `resource`, or why it cannot: an active task holds its
/// key or a resource of it, or no agent runs that step.
fn reopens_at(
    tx: &Connection,
    workflows: &Workflows,
    task: i64,
    resource: &str,
) -> rusqlite::Result<Result<String, String>> {
    let (key, workflow, at): (String, String, String) = tx.query_row(
        "SELECT key, workflow, step FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    if let Some(rival) = rival(tx, task, &key)? {
        return Ok(Err(rival));
    }
    let target = reentry(tx, workflows, task, &workflow, &at, resource)?;
    if step(workflows, &workflow, &target).is_none_or(|step| step.decides != Decider::Model) {
        return Ok(Err(format!(
            "would reopen at step {target}, which no agent runs: name the step it goes back to in its workflow's `reopen`"
        )));
    }
    Ok(Ok(target))
}

/// The open pull request `wanted`, else the lowest open one of `task`, or why it has none: it
/// owns none, they merged or closed, or it does not hold `wanted`. Past its own pull requests, it
/// holds those of its repository it subscribes to or waits on now, once an event read them open.
pub(crate) fn open_pull_request(
    tx: &Connection,
    task: i64,
    wanted: Option<&str>,
) -> rusqlite::Result<Result<String, String>> {
    let stack = crate::stack::of(tx, task)?;
    let own = match stack.is_empty() {
        true => pull_request(tx, task)?
            .map(|resource| (resource, "open".to_owned()))
            .into_iter()
            .collect(),
        false => stack
            .into_iter()
            .map(|pull| (pull.resource, pull.state))
            .collect::<Vec<_>>(),
    };
    let mut pulls = Vec::new();
    for (resource, state) in own {
        let state = match state.as_str() {
            "open" => pull_state(tx, &resource)?.unwrap_or(state),
            _ => state,
        };
        pulls.push((resource, state));
    }
    let open = pulls.iter().any(|(_, state)| state == "open");
    if let Some((merged, _)) = pulls.iter().find(|(_, state)| state == "merged")
        && !open
    {
        return Ok(Err(format!("its pull request {merged} is merged")));
    }
    for resource in held(
        tx,
        task,
        pulls.first().map(|(resource, _)| resource.as_str()),
    )? {
        if pulls
            .iter()
            .any(|(known, _)| known.eq_ignore_ascii_case(&resource))
        {
            continue;
        }
        if let Some(state) = pull_state(tx, &resource)? {
            pulls.push((resource, state));
        }
    }
    if let Some(wanted) = wanted {
        return Ok(
            match pulls
                .into_iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(wanted))
            {
                Some((resource, state)) if state == "open" => Ok(resource),
                Some((resource, state)) => Err(format!("its pull request {resource} is {state}")),
                None => Err(format!("does not hold {wanted}")),
            },
        );
    }
    let mut why = OWNS_NONE.to_owned();
    for (resource, state) in pulls {
        if state == "open" {
            return Ok(Ok(resource));
        }
        why = format!("its pull request {resource} is {state}");
    }
    Ok(Err(why))
}

/// The pull requests of the repository of `task` it subscribes to or waits on now, by name. Its
/// repository is the one it was requested in, else that of `own`, its own pull request, or its key.
fn held(tx: &Connection, task: i64, own: Option<&str>) -> rusqlite::Result<Vec<String>> {
    let (repo, key): (Option<String>, String) =
        tx.query_row("SELECT repo, key FROM tasks WHERE id = ?1", [task], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    let named = own.unwrap_or(&key).strip_prefix("github:");
    let repo =
        repo.or_else(|| named.and_then(|name| name.split(['#', ':']).next().map(str::to_owned)));
    let Some(repo) = repo else {
        return Ok(Vec::new());
    };
    tx.prepare(
        "SELECT resource FROM (SELECT resource FROM subscriptions WHERE task = ?1
           UNION SELECT resource FROM waits WHERE task = ?1
             AND kind IN ('pull_request', 'checks', 'review') AND fired IS NULL AND withdrawn IS NULL)
         WHERE substr(resource, 1, length(?2) + 8) = 'github:' || ?2 || '#' COLLATE NOCASE
         ORDER BY CAST(substr(resource, length(?2) + 9) AS INTEGER), resource",
    )?
    .query_map(params![task, repo], |row| row.get(0))?
    .collect()
}

/// The query of the state of the pull request `resource`, an SQL expression, with `?2` the closed
/// event's type. It repeats the expression of the `inbox_by_pull_nocase` index, so the lookup seeks it.
pub(super) fn pull_state_sql(resource: &str) -> String {
    format!(
        "SELECT state FROM (
   SELECT seq, CASE WHEN type = ?2 AND json_extract(data, '$.merged') = 1 THEN 'merged'
     WHEN type != ?2 AND json_extract(data, '$.open') = 1 THEN 'open' ELSE 'closed' END AS state
   FROM inbox
   WHERE 'github:' || json_extract(data, '$.repo') || '#' || json_extract(data, '$.pull_request')
     = {resource} COLLATE NOCASE
   AND json_extract(data, '$.pull_request') IS NOT NULL
   AND (type = ?2 OR json_extract(data, '$.open') IS NOT NULL))
 ORDER BY state = 'merged' DESC, seq DESC LIMIT 1"
    )
}

/// Whether the newest event that says so read the pull request `resource` `open`, `closed` or
/// `merged`, if one did. A merge stands whatever came after it.
pub(crate) fn pull_state(tx: &Connection, resource: &str) -> rusqlite::Result<Option<String>> {
    tx.query_row(&pull_state_sql("?1"), params![resource, CLOSED], |row| {
        row.get(0)
    })
    .optional()
}

/// Whether `task` has neither a run nor a queued prompt, so its first run builds its step's prompt.
pub(crate) fn unstarted(tx: &Connection, task: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM runs WHERE task = ?1)
         AND NOT EXISTS (SELECT 1 FROM outbox WHERE task = ?1 AND state = 'queued')",
        [task],
        |row| row.get(0),
    )
}

/// Takes back the person's say `prompt` that `task` keeps for its next run, before that run reads
/// it. `say` names it by its id on every runner instead. `me` is this machine's runner.
pub(crate) fn unsay(
    tx: &Transaction,
    me: Option<&str>,
    task: i64,
    prompt: Option<i64>,
    say: Option<&str>,
) -> rusqlite::Result<Result<String, String>> {
    let me = me.unwrap_or_default();
    if let Some(late) = say
        .and_then(|say| say.strip_prefix(me)?.strip_prefix(":late/"))
        .and_then(|late| late.parse::<i64>().ok())
    {
        let taken = tx.execute(
            "UPDATE late_says SET ended = strftime('%Y-%m-%dT%H:%M:%SZ', 'now'),
               ended_as = 'refused', reply = 'taken back by priory unsay'
             WHERE id = ?1 AND task = ?2 AND ended IS NULL",
            params![late, task],
        )?;
        return Ok(match taken {
            0 => Err(format!(
                "task {task} keeps no late say {late}: it was sent, refused or taken back"
            )),
            _ => Ok(format!("late say {late} of task {task} taken back")),
        });
    }
    let prompt = match (prompt, say) {
        (Some(prompt), _) => prompt,
        (None, Some(say)) => {
            let named = tx
                .query_row(
                    "SELECT outbox.id FROM outbox JOIN says ON says.outbox = outbox.id
                       LEFT JOIN say_origins ON say_origins.outbox = outbox.id
                     WHERE outbox.task = ?1 AND coalesce(origin, ?2 || ':' || outbox.id) = ?3",
                    params![task, me, say],
                    |row| row.get(0),
                )
                .optional()?;
            // A say a run's tool call may show keeps the prompt id its reply named.
            let heard = say
                .strip_prefix(me)
                .and_then(|id| id.strip_prefix(':')?.parse::<i64>().ok());
            let Some(prompt) = named.or(heard) else {
                return Ok(Err(format!(
                    "task {task} keeps no say {say}: its run read it, or it was never kept here"
                )));
            };
            prompt
        }
        (None, None) => return Ok(Err("unsay needs a prompt".to_owned())),
    };
    let (key, reason): (String, Option<String>) = tx.query_row(
        "SELECT key, reason FROM tasks WHERE id = ?1 AND state = 'dropped'
         UNION ALL SELECT key, NULL FROM tasks WHERE id = ?1 AND state != 'dropped'",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if let Some(moved) = reason.filter(|reason| {
        reason.starts_with("moved to runner ") || reason.starts_with("given to runner ")
    }) {
        let id: String = tx
            .query_row(
                "SELECT coalesce((SELECT origin FROM say_origins WHERE outbox = ?1), ?2 || ':' || ?1)",
                params![prompt, me],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or_else(|| format!("{me}:{prompt}"));
        return Ok(Err(format!(
            "task {task} was {moved}; priory unsay {key} {id} takes the say back on the runner that holds it"
        )));
    }
    if let Some(unsaid) = crate::heard::unsay(tx, task, prompt)? {
        return Ok(unsaid);
    }
    let taken = tx.execute(
        "UPDATE outbox SET state = 'withdrawn' WHERE id = ?1 AND task = ?2 AND state = 'held'
         AND EXISTS (SELECT 1 FROM says WHERE says.outbox = outbox.id)",
        params![prompt, task],
    )?;
    if taken == 0 {
        return Ok(Err(format!(
            "task {task} keeps no say as prompt {prompt}: its run read it, or it was never kept"
        )));
    }
    Ok(Ok(format!("prompt {prompt} of task {task} taken back")))
}

/// Why `say_or_hold` would refuse a person's say to `task` because no agent runs its step, or none
/// when it would take it. An ended task's say has its own refusal: see `done_say_refusal`.
pub fn say_refusal(
    db: &Connection,
    workflows: &Workflows,
    task: i64,
) -> rusqlite::Result<Option<String>> {
    let found: Option<(String, String, String)> = db
        .query_row(
            "SELECT state, workflow, step FROM tasks WHERE id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((state, workflow, at)) = found else {
        return Ok(None);
    };
    if ["done", "failed", "dropped"].contains(&state.as_str())
        || super::tells::open_step_ask(db, task)?.is_some()
    {
        return Ok(None);
    }
    Ok(no_agent_at(workflows, task, &workflow, &at))
}

/// Why a say to `task` at step `at` of `workflow` is refused: no agent runs that step.
fn no_agent_at(workflows: &Workflows, task: i64, workflow: &str, at: &str) -> Option<String> {
    step(workflows, workflow, at)
        .is_none_or(|step| step.decides != Decider::Model)
        .then(|| format!("task {task} is at step {at}, which no agent runs"))
}

/// Queues `text` as the next prompt of the agent at the task's model step, as an answer
/// is: typed once its run is idle, or waking an asleep task into a new run that resumes the session.
pub(crate) fn say(
    tx: &Transaction,
    task: i64,
    text: &str,
    state: &str,
    workflows: &Workflows,
) -> rusqlite::Result<Result<String, String>> {
    queue_say(tx, task, text, state, workflows, None)
}

/// As `say`, and marks the queued `text` as said by `speaker`, if any.
fn queue_say(
    tx: &Transaction,
    task: i64,
    text: &str,
    state: &str,
    workflows: &Workflows,
    speaker: Option<Speaker>,
) -> rusqlite::Result<Result<String, String>> {
    let said = speaker.map(|_| text);
    if ["done", "failed", "dropped"].contains(&state) {
        return Ok(Err(format!("task {task} is {state}")));
    }
    let (workflow, at): (String, String) = tx.query_row(
        "SELECT workflow, step FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if let Some(refused) = no_agent_at(workflows, task, &workflow, &at) {
        return Ok(Err(refused));
    }
    // A task with no run and no queued prompt still has its step's prompt to build at its first
    // run, which a queued text would skip: the text is kept for that run's first prompt.
    if unstarted(tx, task)? {
        tx.execute(
            "INSERT INTO outbox (task, text, state) VALUES (?1, ?2, 'held')",
            params![task, text],
        )?;
        let kept = tx.last_insert_rowid();
        hear(tx, kept, said)?;
        spoke(tx, kept, speaker)?;
        return Ok(Ok(format!(
            "task {task} has not started: its first run reads it (prompt {kept}; priory unsay {task} {kept} takes it back)"
        )));
    }
    // A debater never reads it: the step after the debate does, with its first prompt.
    if crate::debate::open(tx, task)? {
        tx.execute(
            "INSERT INTO outbox (task, text, state) VALUES (?1, ?2, 'held')",
            params![task, text],
        )?;
        hear(tx, tx.last_insert_rowid(), said)?;
        spoke(tx, tx.last_insert_rowid(), speaker)?;
        return Ok(Ok(format!(
            "task {task} is in a debate at step {at}: the step after the debate reads it"
        )));
    }
    let prompt = wake(tx, task, text)?;
    tx.execute("UPDATE outbox SET wakes = 1 WHERE id = ?1", [prompt])?;
    hear(tx, prompt, said)?;
    spoke(tx, prompt, speaker)?;
    if let (Some(Speaker::Person), "running") = (speaker, state)
        && crate::heard::keep(tx, task, prompt, text)?.is_some()
    {
        return Ok(Ok(format!(
            "task {task} is in a turn: its agent sees it on its next tool call, else once the turn ends (prompt {prompt}; priory unsay {task} {prompt} takes it back until the agent sees it)"
        )));
    }
    let parked: Option<String> = tx
        .query_row(
            &format!(
                "SELECT {} FROM asks WHERE id IN ({HELD}) AND answer IS NULL AND withdrawn IS NULL",
                crate::listing::ASK_ID
            ),
            [task],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(ask) = parked.filter(|_| state == "asleep") {
        return Ok(Ok(format!(
            "task {task} waits for the answer to ask {ask}: its next run reads it"
        )));
    }
    if state == "asleep" {
        set_ready(tx, task)?;
    }
    Ok(Ok(format!("task {task} will hear it")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Task 1, done, in `octo/demo`, subscribed to its pull requests `numbers`, each read open.
    fn subscribed(numbers: &[u32]) -> Connection {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, repo)
             VALUES ('cli:a', 'build', 'implement', 'done', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'octo/demo');",
        )
        .unwrap();
        for number in numbers {
            db.execute(
                "INSERT INTO subscriptions (task, resource) VALUES (1, ?1)",
                [format!("github:octo/demo#{number}")],
            )
            .unwrap();
            db.execute(
                "INSERT INTO inbox (id, type, time, data, links, outcome)
                 VALUES (?1, 'github.pull_request.synchronize', '2026-01-01T00:00:00Z', ?2, '[]', 'noted')",
                params![
                    format!("e{number}"),
                    json!({ "repo": "Octo/Demo", "pull_request": number, "open": true }).to_string()
                ],
            )
            .unwrap();
        }
        db
    }

    /// A factory whose `build` workflow's `implement` step an agent runs and code runs `open-pr`.
    fn stepped() -> priory_factory::factory::Factory {
        let dir = std::env::temp_dir().join(format!("priory-say-refusal-{}", std::process::id()));
        for (path, text) in [
            ("factory.toml", "name = \"demo\"\n"),
            (
                "agents/implementer/agent.md",
                "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\nWork.\n",
            ),
            (
                "workflows/build.toml",
                "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\n\
                 agent = \"implementer\"\nprompt = \"Implement.\"\neffect = \"reversible\"\n\
                 next = { passed = \"open-pr\", failed = \"stop\" }\n\n[[steps]]\nid = \"open-pr\"\n\
                 decides = \"code\"\naction = \"open-pr\"\neffect = \"irreversible\"\n\
                 next = { opened = \"done\", failed = \"stop\" }\n",
            ),
        ] {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let factory = priory_factory::factory::load(&dir).0;
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(factory.workflows.contains_key("build"), "the factory loads");
        factory
    }

    #[test]
    fn say_refusal_names_the_refusal_say_or_hold_gives_at_a_step_no_agent_runs() {
        let factory = stepped();
        for (state, at, asked, refused) in [
            ("blocked", "implement", false, false),
            ("blocked", "open-pr", false, true),
            ("queued", "open-pr", false, true),
            ("asleep", "open-pr", true, false),
            ("failed", "open-pr", false, false),
            ("dropped", "open-pr", false, false),
        ] {
            let mut db = crate::state::memory();
            db.execute(
                "INSERT INTO tasks
                   (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
                 VALUES ('cli:a', 'build', ?1, ?2, 'now', 'cli', 0, 'cli', 'a',
                   strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                params![at, state],
            )
            .unwrap();
            if asked {
                db.execute(
                    "INSERT INTO asks (task, step, kind, question, options)
                     VALUES (1, ?1, 'step', 'Open it?', '[\"yes\",\"no\"]')",
                    [at],
                )
                .unwrap();
            }
            let refusal = say_refusal(&db, &factory.workflows, 1).unwrap();
            let tx = db.transaction().unwrap();
            let said = say_or_hold(
                &tx,
                1,
                "A person says: hi",
                state,
                &factory.workflows,
                Speaker::Person,
            )
            .unwrap();
            let case = format!("{state} at {at}, asked {asked}: {said:?}");
            assert_eq!(refusal.is_some(), refused, "{case}");
            if ["failed", "dropped"].contains(&state) {
                assert_eq!(said, Err(format!("task 1 is {state}")), "{case}");
            } else {
                assert_eq!(said.err(), refusal, "{case}");
            }
        }
    }

    #[test]
    fn a_pull_requests_state_is_read_in_any_case_by_a_seek_of_the_inbox() {
        let db = subscribed(&[7]);

        assert_eq!(
            pull_state(&db, "github:octo/demo#7").unwrap().as_deref(),
            Some("open")
        );
        let plan = crate::state::query_plan(&db, &pull_state_sql("?1"));
        assert!(
            plan.contains("USING INDEX inbox_by_pull_nocase (<expr>=?)"),
            "{plan}"
        );
        let plan = crate::state::query_plan(&db, &pull_request_sql());
        assert!(
            plan.contains("CORRELATED SCALAR SUBQUERY")
                && plan.contains("SEARCH inbox USING INDEX inbox_by_pull_nocase (<expr>=?)")
                && !plan.contains("SCAN inbox"),
            "{plan}"
        );
        db.execute_batch("DROP INDEX inbox_by_pull_nocase").unwrap();
        let plan = crate::state::query_plan(&db, &pull_state_sql("?1"));
        assert!(plan.contains("SCAN inbox"), "{plan}");
    }

    #[test]
    fn say_reopens_a_task_on_its_lowest_numbered_open_pull_request() {
        let db = subscribed(&[10, 9]);

        assert_eq!(
            open_pull_request(&db, 1, None).unwrap(),
            Ok("github:octo/demo#9".to_owned())
        );
    }

    #[test]
    fn a_task_whose_pull_request_merged_reads_merged_while_it_waits_on_another_tasks_open_one() {
        let mut db = subscribed(&[]);
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, repo)
             VALUES ('cli:b', 'build', 'implement', 'held', 'now', 'cli', 0, 'cli', 'b',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), 'octo/demo');
             INSERT INTO holds (task, reason, kind, target, resume)
               VALUES (2, 'after task 1', 'merged', 1, 'queued');
             INSERT INTO actions (task, step, action, status, pull_request)
               VALUES (1, 'implement', 'open-pr', 'done', 'github:octo/demo#3');
             INSERT INTO runs (task, step, tmux, session) VALUES (1, 'implement', 't', 's');
             INSERT INTO waits (task, run, kind, resource)
               VALUES (1, 1, 'pull_request', 'github:octo/demo#9');",
        )
        .unwrap();
        for (id, kind, data) in [
            (
                "merged",
                CLOSED,
                json!({ "repo": "octo/demo", "pull_request": 3, "merged": true }),
            ),
            (
                "open",
                "github.pull_request.synchronize",
                json!({ "repo": "octo/demo", "pull_request": 9, "open": true }),
            ),
        ] {
            db.execute(
                "INSERT INTO inbox (id, type, time, data, links, outcome)
                 VALUES (?1, ?2, '2026-01-01T00:00:00Z', ?3, '[]', 'noted')",
                params![id, kind, data.to_string()],
            )
            .unwrap();
        }

        assert_eq!(
            pull_request(&db, 1).unwrap().as_deref(),
            Some("github:octo/demo#3")
        );
        assert!(all_merged(&db, 1).unwrap());
        let tx = db.transaction().unwrap();
        let factory = priory_factory::factory::Factory::default();
        crate::hold::merged(&tx, &factory, &|_, _| None).unwrap();
        let released: Option<String> = tx
            .query_row("SELECT released_as FROM holds WHERE task = 2", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(released.as_deref(), Some("task 1 merged"));
    }

    #[test]
    fn a_task_owns_the_pull_request_of_its_checks_waits_and_not_one_its_later_withdrawn_wait_names()
    {
        let db = subscribed(&[]);
        db.execute_batch(
            "INSERT INTO runs (task, step, tmux, session) VALUES (1, 'implement', 't', 's');
             INSERT INTO waits (task, run, kind, resource, withdrawn)
               VALUES (1, 1, 'checks', 'github:octo/demo#527', 1),
                      (1, 1, 'review', 'github:octo/demo#527', 1),
                      (1, 1, 'pull_request', 'github:octo/demo#21169', 1);",
        )
        .unwrap();

        assert_eq!(
            pull_request(&db, 1).unwrap().as_deref(),
            Some("github:octo/demo#527")
        );
    }
}
