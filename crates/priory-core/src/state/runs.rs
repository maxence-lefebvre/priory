use super::*;

/// What the latest result of a task says for an action to describe its pull request or issue.
pub(crate) struct Described {
    pub summary: String,
    pub evidence: Option<String>,
    /// The branches of the stack to open, bottom first; none for the task's branch alone.
    pub branches: Option<Vec<String>>,
}

/// The summary, evidence and stack branches of the task's latest result.
pub(crate) fn last_result(db: &Connection, task: i64) -> rusqlite::Result<Option<Described>> {
    db.query_row(
        "SELECT summary, evidence, result_branches.branches FROM results
         LEFT JOIN result_branches USING (run) WHERE task = ?1 ORDER BY run DESC LIMIT 1",
        [task],
        |row| {
            let branches: Option<String> = row.get(2)?;
            Ok(Described {
                summary: row.get(0)?,
                evidence: row.get(1)?,
                branches: branches
                    .map(|branches| serde_json::from_str(&branches).expect("branches are JSON")),
            })
        },
    )
    .optional()
}

/// What a new run needs recorded before its tmux session starts.
pub(crate) struct NewRun<'a> {
    pub task: i64,
    pub step: &'a str,
    pub agent: &'a str,
    pub tmux: &'a str,
    pub session: &'a str,
    /// None for an investigator's task of a person's consult, which names no repository.
    pub repo: Option<&'a str>,
    /// None for an investigator's task, which works in an empty folder.
    pub branch: Option<&'a str>,
    pub worktree: &'a str,
    /// The step's prompt, for a fresh task. A ready task has its prompt queued.
    pub prompt: Option<&'a str>,
    /// How the step ends, which every prompt that wakes the task repeats.
    pub ending: &'a str,
    /// The session is the agent's shared one, which other tasks' runs resume too.
    pub shared: bool,
    /// What the agent's shared session starts with, which a later run compares its own against.
    pub definition: &'a str,
    /// The line telling a resumed shared session what changed in its agent.
    pub changed: Option<&'a str>,
    /// Derives the lane of a task again, once, now that its branch is known.
    pub lanes: &'a Lanes,
    /// A hash of the factory's skills and instructions the run gets, if any.
    pub kit_hash: Option<&'a str>,
    /// The kit commit the run gets, if any.
    pub kit_commit: Option<&'a str>,
    /// The debate the run takes a turn of. Its prompt carries no kept event: debaters judge, and
    /// the next step reads the events.
    pub debate: Option<i64>,
    /// The memories repository's commit the run gets, if any.
    pub memories_commit: Option<&'a str>,
    /// The harness that runs it, as `harness` in the agent's file names it.
    pub harness: &'a str,
    /// It resumes a session rather than starting one.
    pub resumes: bool,
    /// The sandbox of the task's workflow its agent starts in, if any.
    pub sandbox: Option<&'a str>,
    /// The detached checkout the run works in, if any.
    pub checkout: Option<&'a str>,
    /// The step's entry prompt, which a run in a detached checkout reads in each new conversation.
    pub instructions: Option<&'a str>,
    /// What a run in a detached checkout reads after the step's prompt: the checkout, the brief and
    /// the diff.
    pub review: Option<&'a str>,
    /// The Claude account it starts on, by name and id, when it is not the main one.
    pub account: Option<(&'a str, Option<&'a str>)>,
}

/// The name of the Claude account the first run of `session` started on: `main` when it recorded
/// none, as every run before `[accounts]` did.
pub(crate) fn session_account(db: &Connection, session: &str) -> rusqlite::Result<String> {
    first_account(db, "session", session)
}

/// The name of the Claude account the first run of cloud session `thread` started on, as
/// [`session_account`] reads it: every later call for that session uses that account.
pub(crate) fn thread_account(db: &Connection, thread: &str) -> rusqlite::Result<String> {
    first_account(db, "thread", thread)
}

fn first_account(db: &Connection, column: &str, value: &str) -> rusqlite::Result<String> {
    let name: Option<Option<String>> = db
        .query_row(
            &format!(
                "SELECT run_accounts.name FROM runs LEFT JOIN run_accounts ON run_accounts.run = runs.id
                 WHERE runs.{column} = ?1 ORDER BY runs.id LIMIT 1"
            ),
            [value],
            |row| row.get(0),
        )
        .optional()?;
    Ok(name
        .flatten()
        .unwrap_or_else(|| crate::plan_usage::accounts::MAIN.to_owned()))
}

/// The agent's shared session, once a run of it reached `SessionStart`, which every task resumes.
pub(crate) fn shared(db: &Connection, agent: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT session FROM shared_sessions WHERE agent = ?1
         AND EXISTS (SELECT 1 FROM runs WHERE runs.session = shared_sessions.session AND ready = 1)
         AND NOT EXISTS (SELECT 1 FROM runs WHERE runs.session = shared_sessions.session
           AND ended_as = 'unresumed')",
        [agent],
        |row| row.get(0),
    )
    .optional()
}

/// Whether the shared `session` has sat idle at least `after` since its last run ended, with no
/// live run and no prompt queued for one.
pub(crate) fn idle_past(
    db: &Connection,
    session: &str,
    after: std::time::Duration,
) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT count(*) = count(ended)
           AND max(ended) <= strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-' || ?2 || ' seconds')
           AND NOT EXISTS (SELECT 1 FROM outbox JOIN runs AS queued ON queued.id = outbox.run
             WHERE queued.session = ?1 AND outbox.state = 'queued')
         FROM runs WHERE session = ?1",
        params![session, after.as_secs() as i64],
        |row| row.get::<_, Option<bool>>(0),
    )
    .map(|idle| idle.unwrap_or(false))
}

/// The session of the task's latest run of the shared `agent` that Claude started, which the task
/// resumes even after an idle start gave the agent a newer shared session.
pub(crate) fn own_shared(
    db: &Connection,
    task: i64,
    agent: &str,
) -> rusqlite::Result<Option<String>> {
    db.query_row(
        &unlost(
            "SELECT session FROM runs WHERE task = ?1 AND agent = ?2 AND ready = 1 AND debate IS NULL
             AND session NOT IN (SELECT session FROM runs JOIN run_checkouts ON run_checkouts.run = runs.id)
             ORDER BY id DESC LIMIT 1",
        ),
        params![task, agent],
        |row| row.get(0),
    )
    .optional()
}

/// The harness session of the task's latest run of `agent` that Claude started, which a new run of
/// that agent resumes.
pub(crate) fn resumable(
    db: &Connection,
    task: i64,
    agent: &str,
) -> rusqlite::Result<Option<String>> {
    db.query_row(
        // A session the agent once shared stays shared, so two tasks cannot both resume it, even
        // after a harness change gave the agent another shared session.
        &unlost(
            "SELECT session FROM runs WHERE task = ?1 AND agent = ?2 AND ready = 1 AND debate IS NULL
             AND session NOT IN (SELECT session FROM shared_sessions)
             AND session NOT IN (SELECT session FROM runs GROUP BY session HAVING count(DISTINCT task) > 1)
             -- A detached checkout's conversation ran in a folder that is gone.
             AND session NOT IN (SELECT session FROM runs JOIN run_checkouts ON run_checkouts.run = runs.id)
             ORDER BY id DESC LIMIT 1",
        ),
        params![task, agent],
        |row| row.get(0),
    )
    .optional()
}

/// `latest`, a query of one session, with no row when that session was lost or a person dropped
/// it: an older session never stands in for it, so the next run starts a new one.
pub(crate) fn unlost(latest: &str) -> String {
    format!(
        "SELECT session FROM ({latest})
         WHERE session NOT IN (SELECT session FROM runs WHERE ended_as = 'unresumed')
         AND session NOT IN (SELECT session FROM dropped_sessions)"
    )
}

/// The transcript an earlier run of `session` recorded, if any.
pub(crate) fn transcript(db: &Connection, session: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT transcript FROM runs WHERE session = ?1 AND transcript IS NOT NULL
         ORDER BY id DESC LIMIT 1",
        [session],
        |row| row.get(0),
    )
    .optional()
}

/// What the shared `session` started with, if it was recorded.
pub(crate) fn definition(db: &Connection, session: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT definition FROM shared_sessions WHERE session = ?1",
        [session],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}

/// The harness's own id for `session`, when it differs from Priory's, as Codex's thread id does.
pub(crate) fn thread(db: &Connection, session: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT thread FROM runs WHERE session = ?1 AND thread IS NOT NULL ORDER BY id DESC LIMIT 1",
        [session],
        |row| row.get(0),
    )
    .optional()
}

/// Records a run and its first prompt: the step's prompt, if any, then the task's source event and
/// every event it kept that no prompt carried yet. Returns the run id.
pub(crate) fn start(db: &mut Connection, run: &NewRun) -> rusqlite::Result<i64> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // A new process replaces a kept one, in the same tmux session the start kills.
    tx.execute("DELETE FROM kept_runs WHERE task = ?1", [run.task])?;
    tx.execute(
        "INSERT INTO runs (task, step, agent, tmux, session, kit_hash, kit_commit, memories_commit,
           debate, harness, resumes, sandbox)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            run.task,
            run.step,
            run.agent,
            run.tmux,
            run.session,
            run.kit_hash,
            run.kit_commit,
            run.memories_commit,
            run.debate,
            run.harness,
            run.resumes,
            run.sandbox
        ],
    )?;
    let id = tx.last_insert_rowid();
    if let Some(checkout) = run.checkout {
        tx.execute(
            "INSERT INTO run_checkouts (run, path) VALUES (?1, ?2)",
            params![id, checkout],
        )?;
    }
    if let Some((name, identity)) = run.account {
        tx.execute(
            "INSERT INTO run_accounts (run, name, identity) VALUES (?1, ?2, ?3)",
            params![id, name, identity],
        )?;
    }
    tx.execute(
        "UPDATE tasks SET state = 'running', branch = ?2, worktree = ?3, reason = NULL, ending = ?4,
           retired = NULL
         WHERE id = ?1",
        params![run.task, run.branch, run.worktree, run.ending],
    )?;
    let (key, team, project, derived): (String, Option<String>, Option<String>, bool) = tx
        .query_row(
            "SELECT key, team, project, lane_derived FROM tasks WHERE id = ?1",
            [run.task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
    if derived {
        let lane = run.lanes.lane(&Subject {
            key: &key,
            team: team.as_deref(),
            project: project.as_deref(),
            branch: run.branch,
        });
        tx.execute(
            "UPDATE tasks SET lane = ?2, lane_derived = 0 WHERE id = ?1",
            params![run.task, lane],
        )?;
    }
    if let (Some(repo), Some(branch)) = (run.repo, run.branch) {
        tx.execute(
            "INSERT OR IGNORE INTO owns (task, resource) VALUES (?1, ?2)",
            params![run.task, route::branch(repo, branch)],
        )?;
    }
    first_prompt(
        &tx,
        run.task,
        run.prompt,
        run.review,
        run.debate,
        run.instructions,
    )?;
    if run.shared {
        share(&tx, run)?;
    }
    tx.commit()?;
    Ok(id)
}

/// Queues a new run's first prompt: `prompt`, if any, then `review`, the task's events no prompt
/// carried yet and the says held for it. A run that resumes a conversation reads them with the
/// prompt that woke it.
pub(crate) fn first_prompt(
    tx: &Transaction,
    task: i64,
    prompt: Option<&str>,
    review: Option<&str>,
    debate: Option<i64>,
    instructions: Option<&str>,
) -> rusqlite::Result<()> {
    let mut text = prompt.unwrap_or_default().to_owned();
    if let Some(review) = review {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(review);
    }
    if prompt.is_some()
        && let Some(tail) = crate::abbots::wakes::tail(tx, task, false)?
    {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&tail);
    }
    let unread = match debate {
        Some(_) => Vec::new(),
        None => unread(tx, task, true, None)?,
    };
    for (_, _, line) in &unread {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(line);
    }
    let events: Vec<i64> = unread.iter().map(|(seq, _, _)| *seq).collect();
    if crate::triage::any(tx, &events)? {
        text = format!("{text}\n{}", crate::triage::RULE);
    }
    if let Some(pending) = crate::decision::pending(tx, task)? {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&pending);
    }
    let held = match debate {
        Some(_) => Vec::new(),
        None => {
            crate::news::expire(tx, task)?;
            held(tx, task)?
        }
    };
    for (_, said) in &held {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(said);
    }
    // A resumed run reads what waited for it with the prompt that woke it, in its first turn.
    let entry: Option<i64> = match prompt {
        None if !text.is_empty() => tx.query_row(
            "SELECT min(id) FROM outbox WHERE task = ?1 AND state = 'queued' AND compact = 0",
            [task],
            |row| row.get(0),
        )?,
        _ => None,
    };
    // A new conversation that an answer, a wait or a lost run starts lacks the step's prompt.
    let lead = match (prompt, instructions, entry) {
        (None, Some(instructions), Some(entry)) => {
            let queued: String =
                tx.query_row("SELECT text FROM outbox WHERE id = ?1", [entry], |row| {
                    row.get(0)
                })?;
            (!queued.contains(instructions)).then_some(instructions)
        }
        (None, Some(instructions), None) => Some(instructions),
        _ => None,
    };
    if !text.is_empty() {
        let prompt = match entry {
            Some(entry) => {
                let queued: String =
                    tx.query_row("SELECT text FROM outbox WHERE id = ?1", [entry], |row| {
                        row.get(0)
                    })?;
                let lead = lead.map_or_else(String::new, |lead| format!("{lead}\n"));
                tx.execute(
                    "UPDATE outbox SET text = ?2 WHERE id = ?1",
                    params![entry, once(&format!("{lead}{queued}\n{text}"))],
                )?;
                entry
            }
            None => {
                if let Some(lead) = lead {
                    text = format!("{lead}\n{text}");
                }
                tx.execute(
                    "INSERT INTO outbox (task, text) VALUES (?1, ?2)",
                    params![task, once(&text)],
                )?;
                tx.last_insert_rowid()
            }
        };
        carry(tx, task, prompt, &unread)?;
        for (id, _) in &held {
            tx.execute(
                "UPDATE inbox SET outbox = ?1 WHERE outbox = ?2",
                params![prompt, id],
            )?;
            // A person's own words stay theirs, so a lost run's prompt goes back with them.
            tx.execute(
                "INSERT INTO says (outbox, said) SELECT ?1, said FROM says WHERE outbox = ?2
                 ON CONFLICT (outbox) DO UPDATE SET said = said || char(10) || excluded.said",
                params![prompt, id],
            )?;
            tx.execute(
                "INSERT INTO say_speakers (outbox, task) SELECT ?1, task FROM say_speakers
                 WHERE outbox = ?2
                 ON CONFLICT (outbox) DO UPDATE SET task = coalesce(say_speakers.task, excluded.task)",
                params![prompt, id],
            )?;
            tx.execute("DELETE FROM says WHERE outbox = ?1", [id])?;
            tx.execute("DELETE FROM say_speakers WHERE outbox = ?1", [id])?;
            tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
        }
    }
    Ok(())
}

/// The task's brief beside a step's entry prompt: its plan's goal and testing, as the entry prompt
/// carries the brief and verification, else its source event as its first prompt carried it.
pub(crate) fn brief(db: &mut Connection, task: i64) -> rusqlite::Result<Option<String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Deferred)?;
    if crate::tools::plan_text(&tx, task)?.is_some() {
        return crate::tools::plan_context(&tx, task);
    }
    let source: Option<(String, Option<String>, String)> = tx
        .query_row(
            "SELECT type, subject, data FROM inbox WHERE id = (SELECT source FROM tasks WHERE id = ?1)",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    source
        .map(|(kind, subject, data)| requested(&tx, task, &kind, subject.as_deref(), &data))
        .transpose()
}

/// The texts held for `task`, such as what a person said during a debate or a pair's line, by
/// outbox id. Its next run outside a debate reads them with its first prompt.
fn held(tx: &Transaction, task: i64) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut statement =
        tx.prepare("SELECT id, text FROM outbox WHERE task = ?1 AND state = 'held' ORDER BY id")?;
    statement
        .query_map([task], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// Each event `task` kept that no prompt carries, by seq, with whether a subscription delivered it
/// (its inbox entry belongs to another task) and its line: its own kept events, those a
/// subscription kept for it, and with `source` its source event, leaving out `except` and each item
/// that waits for the person's call.
pub(crate) fn unread(
    tx: &Transaction,
    task: i64,
    source: bool,
    except: Option<i64>,
) -> rusqlite::Result<Vec<(i64, bool, String)>> {
    let pending = crate::decision::PENDING;
    // Merge state reaches the worker only through a checks gate's wake line; draft state never.
    let unspoken = crate::tools::UNSPOKEN
        .map(|kind| format!("'{kind}'"))
        .join(", ");
    // A person's review that Priory copied to GitHub reached the task when it was sent.
    let feedback = priory_intake::intake::FEEDBACK
        .map(|kind| format!("'{kind}'"))
        .join(", ");
    let copy = format!("(json_extract(inbox.data, '$.copy') IS 1 AND inbox.type IN ({feedback}))");
    let mut statement = tx.prepare(&format!(
        "SELECT seq, 0, type, subject, data, id = (SELECT source FROM tasks WHERE id = ?1)
         FROM inbox WHERE outbox IS NULL AND seq IS NOT ?3 AND NOT {pending} AND NOT {copy}
           AND ((task = ?1 AND outcome = 'kept' AND type NOT IN ({unspoken}))
             OR (?2 AND id = (SELECT source FROM tasks WHERE id = ?1)))
         UNION ALL
         SELECT inbox.seq, 1, inbox.type, inbox.subject, inbox.data, 0
         FROM subscription_deliveries AS heard JOIN inbox ON inbox.seq = heard.seq
         WHERE heard.task = ?1 AND heard.outcome = 'kept' AND heard.outbox IS NULL
           AND heard.seq IS NOT ?3 AND NOT {pending} AND NOT {copy}
           AND inbox.type NOT IN ({unspoken})
         ORDER BY 1"
    ))?;
    let mut rows = statement.query(params![task, source, except])?;
    let mut events = Vec::new();
    while let Some(row) = rows.next()? {
        let (kind, subject) = (row.get::<_, String>(2)?, row.get::<_, Option<String>>(3)?);
        let data = row.get::<_, String>(4)?;
        let line = match row.get::<_, bool>(5)? {
            true => requested(tx, task, &kind, subject.as_deref(), &data)?,
            false => event(&kind, subject.as_deref(), &data),
        };
        events.push((row.get(0)?, row.get(1)?, line));
    }
    Ok(events)
}

/// The line of `task`'s source event, as its first prompt had it; empty without an event.
pub(crate) fn source(tx: &Transaction, task: i64) -> rusqlite::Result<String> {
    let event = tx
        .query_row(
            "SELECT type, subject, data FROM inbox
             WHERE id = (SELECT source FROM tasks WHERE id = ?1)",
            [task],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    match event {
        Some((kind, subject, data)) => requested(tx, task, &kind, subject.as_deref(), &data),
        None => Ok(String::new()),
    }
}

/// The line of `task`'s source event, with the title and text its trigger's `pre` script gave in
/// place of the event's, and the context it added after it.
fn requested(
    tx: &Transaction,
    task: i64,
    kind: &str,
    subject: Option<&str>,
    data: &str,
) -> rusqlite::Result<String> {
    let (title, text, context, by): (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = tx.query_row(
        "SELECT pre_title, pre_text, pre_context, pre_script FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    let event = match (
        &title,
        &text,
        serde_json::from_str::<serde_json::Value>(data),
    ) {
        (None, None, _) | (_, _, Err(_)) => line(kind, subject, data),
        (_, _, Ok(mut value)) => {
            if let Some(title) = title {
                value["title"] = serde_json::json!(title);
            }
            if let Some(text) = text {
                let field = ["text", "body", "description", "prompt"]
                    .into_iter()
                    .find(|field| value[*field].is_string())
                    .unwrap_or("text");
                value[field] = serde_json::json!(text);
            }
            line(kind, subject, &value.to_string())
        }
    };
    let mut said = marked(&event, outside(kind, data));
    if let Some(context) = context {
        let by = by.unwrap_or_default();
        said.push_str(&format!(
            "\nContext from the trigger's pre script {by}:\n{context}"
        ));
    }
    said.push_str(&intent(tx, task)?);
    Ok(said)
}

/// The lines of the brief that carry the intent and the no-op cases of `task`'s trigger, if it
/// named any.
fn intent(tx: &Transaction, task: i64) -> rusqlite::Result<String> {
    let (intent, noop): (Option<String>, Option<String>) = tx.query_row(
        "SELECT intent, noop FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let mut said = String::new();
    if let Some(intent) = intent {
        said.push_str(&format!("\nThe trigger's intent: {intent}"));
    }
    let noop: Vec<String> = noop
        .and_then(|noop| serde_json::from_str(&noop).ok())
        .unwrap_or_default();
    if !noop.is_empty() {
        said.push_str(
            "\nIf one of these cases holds, raise no ask and write nothing: end the step with a result that names the case.",
        );
        for case in noop {
            said.push_str(&format!("\n- {case}"));
        }
    }
    Ok(said)
}

/// Records that prompt `outbox` carries the `unread` events of `task`.
pub(crate) fn carry(
    tx: &Transaction,
    task: i64,
    outbox: i64,
    unread: &[(i64, bool, String)],
) -> rusqlite::Result<()> {
    for (seq, heard, _) in unread {
        if *heard {
            tx.execute(
                "UPDATE subscription_deliveries SET outbox = ?1 WHERE seq = ?2 AND task = ?3",
                params![outbox, seq, task],
            )?;
        } else {
            tx.execute(
                "UPDATE inbox SET outbox = ?1 WHERE seq = ?2",
                params![outbox, seq],
            )?;
        }
    }
    Ok(())
}

/// Records the run's session as its agent's shared one, and names the task in its first prompt.
fn share(tx: &Transaction, run: &NewRun) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO shared_sessions (agent, session, definition) VALUES (?1, ?2, ?3)
         ON CONFLICT (agent) DO UPDATE SET session = excluded.session, definition = excluded.definition
         -- A task that resumes its own older session leaves the agent's newer one shared.
         WHERE shared_sessions.session = excluded.session
           OR (SELECT count(*) FROM runs WHERE session = excluded.session) = 1",
        params![run.agent, run.session, run.definition],
    )?;
    let (key, trigger): (String, String) = tx.query_row(
        "SELECT key, trigger FROM tasks WHERE id = ?1",
        [run.task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let intro = format!(
        "This is task {} ({key}), from trigger {trigger}, in the worktree {}. Earlier turns of this conversation may belong to other tasks.",
        run.task, run.worktree
    );
    let intro = match run.changed {
        Some(changed) => format!("{changed}\n{intro}"),
        None => intro,
    };
    let prepended = tx.execute(
        "UPDATE outbox SET text = ?2 || char(10) || text WHERE id =
         (SELECT min(id) FROM outbox WHERE task = ?1 AND state = 'queued' AND compact = 0)",
        params![run.task, intro],
    )?;
    if prepended == 0 {
        tx.execute(
            "INSERT INTO outbox (task, text) VALUES (?1, ?2)",
            params![run.task, intro],
        )?;
    }
    Ok(())
}

/// Queues again the prompt `run` was launched with when it never reached `SessionStart`, so it never
/// took it. A resent prompt stays, since its copy carries it.
pub(crate) fn requeue_unready(tx: &Transaction, run: i64) -> rusqlite::Result<()> {
    tx.execute(
        &format!(
            "UPDATE outbox SET state = 'queued', run = NULL, attempted = NULL
             WHERE run = ?1 AND state IN ('attempted', 'uncertain') AND id NOT IN {RESENT}
             AND (SELECT NOT ready FROM runs WHERE id = ?1)"
        ),
        [run],
    )
    .map(drop)
}

/// Blocks `task` with `reason`, ending its live run first as `ended_as`, if it has one, after reading
/// its transcript.
pub(crate) fn block(
    db: &mut Connection,
    trace: &Trace,
    task: i64,
    ended_as: &str,
    reason: &str,
) -> rusqlite::Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    block_in(&tx, trace, task, ended_as, reason)?;
    tx.commit()
}

/// [`block`] inside `tx`, for a caller that commits more with it.
pub(crate) fn block_in(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    ended_as: &str,
    reason: &str,
) -> rusqlite::Result<()> {
    let live = tx
        .query_row(
            "SELECT id FROM runs WHERE task = ?1 AND ended IS NULL",
            [task],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    if let Some(run) = live {
        // The step goes on after a resume, so the turn cut short still counts toward it.
        crate::trace::account(tx, trace, run, None)?;
        requeue_unready(tx, run)?;
    }
    tx.execute(
        &format!("UPDATE runs SET ended = {NOW}, ended_as = ?2 WHERE task = ?1 AND ended IS NULL"),
        params![task, ended_as],
    )?;
    // A run that started without its `.envrc` keeps saying so, since that may be why it stopped.
    tx.execute(
        "UPDATE tasks SET state = 'blocked', reason = ?2 || coalesce('; ' || CASE
           WHEN ?3 AND instr(reason, ?4) = 1 THEN reason END, '')
         WHERE id = ?1",
        params![task, reason, live.is_some(), WITHOUT_ENVRC],
    )?;
    Ok(())
}

/// How many tasks are queued or ready to start a run.
pub(crate) fn waiting(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT count(*) FROM tasks WHERE state IN ('queued', 'ready')",
        [],
        |row| row.get(0),
    )
}
