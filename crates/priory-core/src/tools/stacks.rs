use super::*;

/// How long a done gate's checks stay pending before the daemon asks a person, unless the factory
/// sets `ci_timeout`.
pub(crate) const CI_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Asks a person about each done gate whose checks stayed undecided at their head for `timeout`,
/// or for `SPENT_BOUND` timeouts in all, instead of letting its task sleep on forever. An answer
/// ends the wait, since it withdraws the gate.
pub(crate) fn timed_out(
    tx: &Transaction,
    factory: &Factory,
    timeout: std::time::Duration,
) -> rusqlite::Result<()> {
    let gates = super::clocks::overdue(tx, timeout, None)?;
    let after = crate::consult::span(timeout);
    for super::clocks::Overdue { wait, .. } in gates {
        // The gate's stored events decide first: green or red checks fire it as usual.
        judge(tx, wait, factory)?;
        // The first ask ends every gate of the task, so a stack asks once, and a new head restarts the clock.
        let Some(gate) = super::clocks::overdue(tx, timeout, Some(wait))?.pop() else {
            continue;
        };
        let super::clocks::Overdue {
            task,
            resource,
            commit,
            head,
            pending,
            spent,
            ..
        } = gate;
        // GitHub decides before a person is asked: the intake may have missed a newer head.
        let mut moved_again = None;
        // A lower gate pins no commit: it reads the head it was judged at.
        let judged = commit.as_ref().or(head.as_ref());
        if let Some(judged) = judged
            && let Some(seq) = newest_check(tx, &resource)?
        {
            tx.execute(
                "INSERT OR IGNORE INTO gate_timeouts (wait, seq)
                 SELECT ?1, coalesce(max(seq), 0) FROM inbox",
                [wait],
            )?;
            // A read that never comes holds the ask back for READ_BOUND at most.
            let (since, overdue): (i64, bool) = tx.query_row(
                "SELECT seq, julianday('now') - julianday(at) > ?2 / 86400.0
                 FROM gate_timeouts WHERE wait = ?1",
                params![wait, READ_BOUND.as_secs() as i64],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let read = crate::head_reads::read(tx, &resource, (judged, seq, since), false)?;
            if read.is_none() && !overdue {
                continue;
            }
            if !still_open(tx, wait)? {
                continue;
            }
            let mut moved = read
                .as_ref()
                .and_then(|read| read["head_sha"].as_str())
                .filter(|head| head != judged);
            // A lower gate follows the head GitHub read, unless its branch holds a commit GitHub lacks.
            if commit.is_none() && moved.is_some() {
                judge(tx, wait, factory)?;
                let again = super::clocks::overdue(tx, timeout, Some(wait))?;
                if again.is_empty() || !still_open(tx, wait)? {
                    continue;
                }
                // A head an event named is on GitHub: a read that names another lags the intake.
                if seen_on(tx, &resource)?.iter().any(|event| {
                    event.kind != crate::head_reads::HEAD_READ && event.head == *judged
                }) {
                    moved = None;
                }
            }
            // One wake for a moved head in a row: a second one asks a person.
            if let Some(head) = moved
                && tx.execute(
                    "INSERT OR IGNORE INTO moved_wakes (task, resource) VALUES (?1, ?2)",
                    params![task, resource],
                )? == 1
            {
                let reason = match &commit {
                    Some(commit) => format!(
                        "wait {wait} fired: the head of {resource} moved to {head}, away from your result's commit {commit}"
                    ),
                    None => format!(
                        "wait {wait} fired: your branch of {resource} holds {}, a commit GitHub does not have: its head there is {}. Push the branch, or send your result again at the head GitHub has",
                        seven(judged),
                        seven(head)
                    ),
                };
                fire(tx, wait, task, &reason, None)?;
                continue;
            }
            moved_again = moved.map(|head| (head.to_owned(), judged.clone()));
        }
        let short = |sha: &str| format!(" at {}", sha.chars().take(7).collect::<String>());
        let at = commit.as_deref().map(short).unwrap_or_default();
        let pending_at = head.as_deref().map(short).unwrap_or_default();
        let cancelled = match &commit {
            Some(commit) => lone_cancels(tx, &resource, commit)?,
            None => Vec::new(),
        };
        let cancelled = match cancelled.as_slice() {
            [] => String::new(),
            checks => {
                let one = checks.len() == 1;
                let names: Vec<&str> = checks.iter().map(|(name, _)| name.as_str()).collect();
                let start = format!(
                    " {} {} cancelled, and no run replaced {}:",
                    names.join(", "),
                    if one { "was" } else { "were" },
                    if one { "it" } else { "them" },
                );
                // A cancel GitHub gave no reason for may have run out of time.
                match checks.iter().all(|(_, known)| *known) {
                    true => format!(
                        "{start} {} a rerun, not a fix.",
                        if one { "it needs" } else { "they need" }
                    ),
                    false => format!(
                        "{start} GitHub did not say why, so {} may have run out of time.",
                        if one { "it" } else { "they" }
                    ),
                }
            }
        };
        let (now, in_all) = (
            super::clocks::span(pending),
            super::clocks::span(pending + spent),
        );
        let in_all = match in_all == now {
            true => String::new(),
            false => format!(", and for {in_all} in all since the worker's result"),
        };
        let pending = match &moved_again {
            Some((head, _)) if commit.is_some() => format!(
                "GitHub says the head of {resource} moved to {}, away from {}, and the worker \
                 was already woken once for a moved head. What should the worker do?",
                seven(head),
                at.trim_start_matches(" at "),
            ),
            Some((head, local)) => format!(
                "The worker's branch of {resource} holds {}, a commit GitHub does not have: its \
                 head there is {}, and the worker was already woken once for it. What should the \
                 worker do?",
                seven(local),
                seven(head),
            ),
            None => format!(
                "The checks of {resource}{pending_at} have been pending at this commit for \
                 {now}{in_all}.{cancelled} What should the worker do?"
            ),
        };
        let gate = (wait, task);
        let Some(question) = timed_out_repair(
            tx,
            factory,
            gate,
            &resource,
            commit.as_deref(),
            &after,
            pending,
        )?
        else {
            continue;
        };
        tx.execute(
            "DELETE FROM moved_wakes WHERE task = ?1 AND resource = ?2",
            params![task, resource],
        )?;
        let name = format!("ci-timeout-{task}-{wait}");
        let title = format!("ci-timeout: {resource}{pending_at}");
        let ask = crate::breaker::Ask {
            task,
            run: None,
            resource: Some(&resource),
            name: &name,
            question: &question,
            title: &title,
        };
        let waited = crate::breaker::Loop::Waited {
            reason: "ci-timeout",
            waited: timeout.as_secs(),
        };
        crate::breaker::stop(tx, factory, &ask, waited)?;
    }
    Ok(())
}

/// The first 7 characters of `sha`, as a question names a commit.
fn seven(sha: &str) -> String {
    sha.chars().take(7).collect()
}

/// How long a timed-out gate waits for its read of the pull request's head before it asks anyway.
const READ_BOUND: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Whether gate `wait` is open and not green.
fn still_open(tx: &Transaction, wait: i64) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT withdrawn IS NULL AND fired IS NULL AND green IS NOT 1 FROM waits WHERE id = ?1",
        [wait],
        |row| row.get(0),
    )
}

/// The inbox entry of the newest check run of `resource`, at any head.
fn newest_check(tx: &Transaction, resource: &str) -> rusqlite::Result<Option<i64>> {
    Ok(seen_on(tx, resource)?
        .iter()
        .find(|event| event.kind == CHECKED)
        .map(|event| event.seq))
}

/// The open `ci-timeout` asks of the gates a timeout on `?1` ended. The wait's id ends the ask's
/// name, so the wait is read by its key from the few open asks.
pub(crate) const TIMEOUT_ASKS: &str =
    "SELECT asks.id, asks.task, asked.id, asked.withdrawn_at, asked.resource, asked.head_sha
     FROM asks JOIN tasks ON tasks.id = asks.task
     JOIN waits AS asked ON asked.id = CAST(substr(asks.name, length(rtrim(asks.name, '0123456789')) + 1) AS INTEGER)
       AND 'ci-timeout-' || asked.task || '-' || asked.id = asks.name
     WHERE asks.name GLOB 'ci-timeout-*' AND asks.answer IS NULL AND asks.withdrawn IS NULL
       AND asked.withdrawn_reason = 'asked' AND asked.fired IS NULL
       AND tasks.state NOT IN ('done', 'failed', 'dropped')
       AND EXISTS (SELECT 1 FROM waits WHERE task = asked.task AND daemon
         AND withdrawn_reason = 'asked' AND withdrawn_at = asked.withdrawn_at
         AND resource = ?1)
     ORDER BY asks.id";

/// Judges again the gates that each open `ci-timeout` ask ended, when one of them is on the pull
/// request `resource`, from the news the inbox holds now and never from a green they stored. The
/// asked gate goes last, and the first that fires ends the ask: red checks, a moved head or a close.
/// So does `read`, a read of the head made after the timeout, when it names a moved head. When every
/// gate is green, the ask is withdrawn and the gates stay open, waiting as they would have. Else
/// they stay ended. The ask is withdrawn as `sibling-fired`. Returns the tmux sessions to kill.
pub(crate) fn timeouts_ended(
    tx: &Transaction,
    factory: &Factory,
    resource: &str,
    read: Option<&Value>,
) -> rusqlite::Result<Vec<String>> {
    let asks = tx
        .prepare(TIMEOUT_ASKS)?
        .query_map([resource], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut kill = Vec::new();
    for (ask, task, asked, ended, on, commit) in asks {
        // The ask ended every gate of its task in one statement, so they share its time.
        let gates = tx
            .prepare(
                "SELECT id FROM waits WHERE task = ?1 AND daemon AND withdrawn_reason = 'asked'
                   AND withdrawn_at = ?2 AND fired IS NULL ORDER BY id = ?3, id",
            )?
            .query_map(params![task, ended, asked], |row| row.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let ids = serde_json::json!(gates).to_string();
        tx.execute(
            "UPDATE waits SET withdrawn = NULL, withdrawn_reason = NULL, green = NULL
             WHERE id IN (SELECT value FROM json_each(?1))",
            [&ids],
        )?;
        let moved = read
            .filter(|read| on == resource && read["red_head"].as_str() == commit.as_deref())
            .and_then(|read| read["head_sha"].as_str())
            .zip(commit.as_deref())
            .filter(|(head, commit)| head != commit);
        let mut fired = false;
        if let Some((head, commit)) = moved
            && tx.execute(
                "INSERT OR IGNORE INTO moved_wakes (task, resource) VALUES (?1, ?2)",
                params![task, on],
            )? == 1
        {
            let reason = format!(
                "wait {asked} fired: the head of {on} moved to {head}, away from your result's commit {commit}"
            );
            fire(tx, asked, task, &reason, None)?;
            fired = true;
        }
        for gate in gates.iter().filter(|_| !fired) {
            let judged = judge(tx, *gate, factory)?;
            kill.extend(judged.1);
            if judged.0 {
                fired = true;
                break;
            }
        }
        let green: bool = tx.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM json_each(?1) JOIN waits ON waits.id = value
               WHERE waits.fired IS NULL AND waits.withdrawn IS NULL AND waits.green IS NOT 1)",
            [&ids],
            |row| row.get(0),
        )?;
        if fired || green {
            tx.execute(
                "UPDATE asks SET withdrawn = 1, withdrawn_reason = 'sibling-fired'
                 WHERE id = ?1 AND answer IS NULL AND withdrawn IS NULL",
                [ask],
            )?;
            // A gate that times out again reads the head again.
            tx.execute(
                "DELETE FROM gate_timeouts WHERE wait IN (SELECT value FROM json_each(?1))",
                [&ids],
            )?;
            continue;
        }
        tx.execute(
            "UPDATE waits SET withdrawn = 1, withdrawn_reason = 'asked'
             WHERE id IN (SELECT value FROM json_each(?1)) AND withdrawn IS NULL AND fired IS NULL",
            [&ids],
        )?;
    }
    Ok(kill)
}

/// The names of the checks at `commit` of `resource` that keep it pending only because they were
/// cancelled and no run replaced them, as the newest check event there counts them, each with
/// whether GitHub said why it was cancelled.
fn lone_cancels(
    tx: &Transaction,
    resource: &str,
    commit: &str,
) -> rusqlite::Result<Vec<(String, bool)>> {
    let seen = seen_on(tx, resource)?;
    let Some(newest) = seen
        .iter()
        .find(|event| event.kind == CHECKED && event.head == commit)
    else {
        return Ok(Vec::new());
    };
    let cancelled = newest.data["cancelled"].as_u64().unwrap_or_default();
    let stalled = cancelled > 0
        && newest.data["failing"].as_u64() == Some(0)
        && newest.data["pending"].as_u64() == Some(cancelled);
    if !stalled {
        return Ok(Vec::new());
    }
    Ok(cancelled_at(&seen, commit)
        .iter()
        .map(|check| {
            let name = crate::red::field(&check.data, "name", "-");
            (name, check.data["error"].is_string())
        })
        .collect())
}

/// Records whether gate `wait` of `task`'s stack is green. When that makes every open pull request
/// green at a gate of the task's newest result, posts one report naming the pull request to merge
/// first, since only a person merges a stack.
pub(super) fn stack_green(
    tx: &Transaction,
    wait: i64,
    task: i64,
    (green, head): (bool, &str),
    stack: &[crate::stack::Pull],
) -> rusqlite::Result<bool> {
    let all_green = || -> rusqlite::Result<bool> {
        tx.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM waits WHERE task = ?1 AND daemon
               AND fired IS NULL AND withdrawn IS NULL AND green IS NOT 1)
             AND NOT EXISTS (SELECT 1 FROM pull_requests WHERE task = ?1 AND state = 'open'
               AND NOT EXISTS (SELECT 1 FROM waits WHERE task = ?1 AND daemon AND kind = 'checks'
                 AND resource = pull_requests.resource AND fired IS NULL AND withdrawn IS NULL
                 AND green IS 1 AND run = (SELECT max(run) FROM results WHERE task = ?1)))",
            [task],
            |row| row.get(0),
        )
    };
    let before = all_green()?;
    super::clocks::set_green(tx, wait, green, head)?;
    let Some(bottom) = stack.iter().find(|pull| pull.state == "open") else {
        return Ok(false);
    };
    if before || !all_green()? {
        return Ok(false);
    }
    let key: String = tx.query_row("SELECT key FROM tasks WHERE id = ?1", [task], |row| {
        row.get(0)
    })?;
    let line = format!(
        "the stack of task {task} ({key}) is green: merge #{} first",
        bottom.number()
    );
    crate::post::report(tx, "priory", &line)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
    Ok(false)
}

/// A daemon's ask about a stack: its stable name, so a repeated event asks once, and its question.
pub(super) struct StackAsk {
    pub(super) name: String,
    question: String,
    onto: String,
}

/// The ask about the pull request at `at` of `stack`, which closed without a merge.
pub(super) fn stranded(task: i64, stack: &[crate::stack::Pull], at: usize) -> StackAsk {
    let pull = &stack[at];
    let above = open_above(stack, at);
    let based = match above.len() {
        0 => String::new(),
        1 => format!(", and {} is based on it", listed(&above)),
        _ => format!(", and {} are based on it", listed(&above)),
    };
    StackAsk {
        name: format!("stack-{task}-closed-{}", pull.number()),
        question: format!(
            "#{} ({} of {}) closed without a merge{based}. What should the worker do?",
            pull.number(),
            at + 1,
            stack.len()
        ),
        onto: pull.base.clone(),
    }
}

/// Whether a person answered the daemon's ask `name`: their decision stands, so the same event
/// never asks again.
pub(super) fn answered(tx: &Transaction, name: &str) -> rusqlite::Result<bool> {
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM asks WHERE name = ?1 AND answer IS NOT NULL)",
        [name],
        |row| row.get(0),
    )
}

/// The ask when `resource`, the bottom of `stack`, is now based on another branch than its trunk,
/// as when someone retargets it by hand: Priory cannot tell where the stack should land. The
/// `expected` base, which a stacked task's bottom moves to once its parent's pull request merges,
/// asks no one, even when the retarget arrives before that merge.
pub(super) fn retargeted(
    task: i64,
    stack: &[crate::stack::Pull],
    resource: &str,
    seen: &Seen,
    expected: Option<&str>,
) -> Option<StackAsk> {
    let bottom = stack.first().filter(|_| stack.len() > 1)?;
    let base = seen.data["base_branch"].as_str()?;
    if bottom.resource != resource || base == bottom.base || Some(base) == expected {
        return None;
    }
    Some(StackAsk {
        name: format!("stack-{task}-retargeted-{}", bottom.number()),
        question: format!(
            "#{}, the bottom of the stack, is now based on {base}, not {}. What should the worker do?",
            bottom.number(),
            bottom.base
        ),
        onto: bottom.base.clone(),
    })
}

/// The base of the pull request that the task `task` stacks on from `branch`, its bottom's base:
/// where GitHub retargets that bottom once the parent's pull request merges.
pub(super) fn expected_base(
    tx: &Transaction,
    task: i64,
    branch: &str,
) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        "SELECT parent.base FROM tasks JOIN pull_requests AS parent
           ON parent.task = tasks.base_task AND parent.branch = ?2
         WHERE tasks.id = ?1 ORDER BY parent.created DESC LIMIT 1",
        params![task, branch],
        |row| row.get(0),
    )
    .optional()
}

/// The open pull requests above position `at` of `stack`, as `#8`.
fn open_above(stack: &[crate::stack::Pull], at: usize) -> Vec<String> {
    stack[at + 1..]
        .iter()
        .filter(|pull| pull.state == "open")
        .map(|pull| format!("#{}", pull.number()))
        .collect()
}

/// `#8`, `#8 and #9`, or `#8, #9 and #10`.
fn listed(items: &[String]) -> String {
    match items.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// What an ask the daemon writes itself says of its options. It never states a confidence, so no
/// automatic answer takes its recommendation.
#[derive(Clone, Copy)]
pub(crate) enum Pick<'a> {
    /// The option that only waits or keeps things as they are, which the ask recommends.
    Safe(&'a str),
    /// Why no option is safe to recommend, as the ask's rationale.
    Unsafe(&'a str),
}

impl<'a> Pick<'a> {
    /// The ask's recommendation and rationale columns.
    pub(crate) fn columns(self) -> [Option<&'a str>; 2] {
        match self {
            Pick::Safe(option) => [Some(option), None],
            Pick::Unsafe(why) => [None, Some(why)],
        }
    }
}

/// Why a restack or a stop is for a person to pick: one rewrites branches, the other ends the work.
const RESTACK: Pick = Pick::Unsafe(
    "Priory cannot tell where the stack should land: a restack rewrites branches, and stop ends the work",
);

/// Puts `asked` about a stack to a person for `task`, as `ask_person` does.
pub(super) fn ask_stack(tx: &Transaction, task: i64, asked: StackAsk) -> rusqlite::Result<bool> {
    let options = [format!("restack onto {}", asked.onto), "stop".to_owned()];
    ask_person(
        tx,
        task,
        &asked.name,
        &asked.question,
        &options,
        None,
        RESTACK,
    )?;
    Ok(true)
}

/// Puts the daemon's ask `name` to a person for `task`, once by its name, and ends the task's
/// gates: the answer wakes the agent. A dismissed or withdrawn ask of that name is asked again as
/// its next revision. Returns the id of the ask it put, or None when one of that name stands.
pub(crate) fn ask_person(
    tx: &Transaction,
    task: i64,
    name: &str,
    question: &str,
    options: &[String],
    title: Option<&str>,
    pick: Pick,
) -> rusqlite::Result<Option<i64>> {
    let options = serde_json::json!(options).to_string();
    let [recommendation, rationale] = pick.columns();
    let put = tx
        .query_row(
            "INSERT INTO asks (task, step, kind, name, question, options, title, recommendation,
           rationale)
         SELECT id, step, 'agent', ?2, ?3, ?4, ?5, ?6, ?7 FROM tasks WHERE id = ?1
         ON CONFLICT (name) DO UPDATE SET revision = revision + 1, withdrawn = NULL,
           withdrawn_reason = NULL, step = excluded.step, question = excluded.question,
           options = excluded.options, title = excluded.title,
           recommendation = excluded.recommendation, rationale = excluded.rationale
         WHERE withdrawn IS NOT NULL AND answer IS NULL
         RETURNING id",
            params![
                task,
                name,
                question,
                options,
                title,
                recommendation,
                rationale
            ],
            |row| row.get(0),
        )
        .optional()?;
    tx.execute(
        "UPDATE waits SET withdrawn = 1, withdrawn_reason = 'asked' WHERE task = ?1 AND daemon
         AND fired IS NULL AND withdrawn IS NULL",
        [task],
    )?;
    Ok(put)
}

/// Fires the gate `wait` of a stack's pull request that merged: the task is done once every pull
/// request merged, and wakes to restack the ones still open above it.
pub(super) fn merged(
    tx: &Transaction,
    wait: i64,
    task: i64,
    resource: &str,
    close: &Seen,
    stack: &[crate::stack::Pull],
    factory: &Factory,
) -> rusqlite::Result<Fired> {
    // A pull request a person dropped with a restack stays closed, so it ends the stack too.
    if stack.iter().all(|pull| pull.state != "open") {
        return done(tx, wait, task, close.seq, factory);
    }
    let above = stack
        .iter()
        .position(|pull| pull.resource == resource)
        .map(|at| open_above(stack, at))
        .unwrap_or_default();
    if above.is_empty() {
        mark_fired(tx, wait, Some(close.seq))?;
        return Ok((true, None));
    }
    let onto = close.data["base_branch"].as_str().unwrap_or("its base");
    let number = resource.rsplit_once('#').map_or("", |(_, number)| number);
    let text = format!("#{number} merged; rebase {} onto {onto}", listed(&above));
    fire(tx, wait, task, &text, Some(close.seq))?;
    Ok((true, None))
}

/// Tells each task stacked on the merged pull request in `close`, the event `seq`, to rebase its
/// open pull requests onto the merged one's base. A stacked task expects that retarget, so its
/// bottom pull request's base becomes that base and no person is asked. The line fires the task's
/// gate, reaches it while it runs, or reopens it when its checks already made it done.
pub(crate) fn restack_stacked(
    tx: &Transaction,
    trace: &Trace,
    seq: i64,
    close: &Value,
) -> rusqlite::Result<()> {
    let (Some(repo), Some(number), Some(branch)) = (
        close["repo"].as_str(),
        close["pull_request"].as_u64(),
        close["head_branch"].as_str(),
    ) else {
        return Ok(());
    };
    let resource = route::pull_request(repo, number);
    let onto = close["base_branch"].as_str().unwrap_or("its base");
    let stacked: Vec<i64> = tx
        .prepare(
            "SELECT DISTINCT tasks.id
             FROM tasks JOIN pull_requests AS parent
               ON parent.task = tasks.base_task AND parent.resource = ?1
             JOIN pull_requests AS own ON own.task = tasks.id AND own.base = ?2
               AND own.state = 'open'
             WHERE tasks.state NOT IN ('failed', 'dropped') ORDER BY tasks.id",
        )?
        .query_map(params![resource, branch], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for task in stacked {
        tx.execute(
            "UPDATE pull_requests SET base = ?3 WHERE task = ?1 AND base = ?2 AND state = 'open'",
            params![task, branch, onto],
        )?;
        let stack = crate::stack::of(tx, task)?;
        let open: Vec<String> = stack
            .iter()
            .filter(|pull| pull.state == "open")
            .map(|pull| format!("#{}", pull.number()))
            .collect();
        let text = format!("#{number} merged; rebase {} onto {onto}", listed(&open));
        tell_stacked(tx, trace, task, &text, Some(seq))?;
    }
    Ok(())
}

/// Tells the stacked `task` `text`, from the event `seq` when one brought it: the line fires its
/// gate, reaches it while it runs, reopens it when its checks already made it done, or waits in its
/// queue while it sleeps on an ask or is held, for the run that wakes it.
pub(crate) fn tell_stacked(
    tx: &Transaction,
    trace: &Trace,
    task: i64,
    text: &str,
    seq: Option<i64>,
) -> rusqlite::Result<()> {
    let (state, workflow, step, generation): (String, String, String, i64) = tx.query_row(
        "SELECT state, workflow, step, generation FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    let gate: Option<i64> = tx
        .query_row(
            "SELECT id FROM waits WHERE task = ?1 AND daemon AND fired IS NULL
             AND withdrawn IS NULL ORDER BY id LIMIT 1",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    match (gate, state.as_str()) {
        (Some(gate), _) => fire(tx, gate, task, text, seq)?,
        (None, "done") => {
            let stack = crate::stack::of(tx, task)?;
            let bottom = stack.first().map(|pull| pull.resource.clone());
            let bottom = bottom.unwrap_or_default();
            let generation = reenter(tx, trace, task, &workflow, &step, generation, &bottom)?;
            let text = format!("This done task reopened as generation {generation}: {text}");
            wake_on(tx, task, &text, seq)?;
            crate::state::restart(tx, task)?;
            trace::reopened(tx, trace, task, &bottom, Some(&bottom))?;
        }
        (None, "failed" | "dropped") => {}
        (None, _) => {
            tx.execute(
                "INSERT INTO outbox (task, text) VALUES (?1, ?2)",
                params![task, text],
            )?;
        }
    }
    Ok(())
}

/// Fires the daemon's checks wait `wait` on the event `seq` and marks its task done, or enters
/// the step the gate waited to enter. A run a person's `say` started ends when the task is done or
/// that step does.
pub(super) fn done(
    tx: &Transaction,
    wait: i64,
    task: i64,
    seq: i64,
    factory: &Factory,
) -> rusqlite::Result<Fired> {
    mark_fired(tx, wait, Some(seq))?;
    let (workflow, after): (String, Option<String>) = tx.query_row(
        "SELECT tasks.workflow, waits.after FROM waits JOIN tasks ON tasks.id = waits.task
         WHERE waits.id = ?1",
        [wait],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    // A person's `say` may have started a run while the task slept on its gate.
    let live: Option<String> = tx
        .query_row(
            "SELECT session FROM runs WHERE task = ?1 AND ended IS NULL",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    let from = match live {
        Some(session) => run(tx, &session)?,
        None => None,
    };
    let Some(after) = after else {
        set(tx, task, "done", None, None)?;
        let Some(from) = from else {
            return Ok((true, None));
        };
        end(tx, from.id, "done")?;
        return Ok((true, Some(from.tmux)));
    };
    let kill = step_in(
        tx,
        task,
        &workflow,
        &after,
        from.as_ref(),
        "",
        factory,
        false,
    )?;
    Ok((true, kill))
}

/// Enters the gate each task blocked at for want of a commit, once every pull request it owns
/// merged: the gate then has no head left to match.
pub(crate) fn commitless(tx: &Transaction, factory: &Factory) -> rusqlite::Result<()> {
    let blocked: Vec<(i64, String, String)> = tx
        .prepare(
            "SELECT tasks.id, tasks.workflow, commitless_gates.gate
             FROM commitless_gates JOIN tasks ON tasks.id = commitless_gates.task
             WHERE tasks.state = 'blocked' ORDER BY tasks.id",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (task, workflow, gate) in blocked {
        if all_merged(tx, task)? {
            enter(tx, task, &workflow, &gate, None, "", factory)?;
        }
    }
    Ok(())
}

/// Whether `task` owns a pull request and every one of its stack merged.
pub(crate) fn all_merged(tx: &Connection, task: i64) -> rusqlite::Result<bool> {
    let stack = crate::stack::of(tx, task)?;
    if !stack.is_empty() {
        return Ok(stack.iter().all(|pull| pull.state == "merged"));
    }
    let Some(resource) = pull_request(tx, task)? else {
        return Ok(false);
    };
    let merged = tx
        .query_row(
            "SELECT json_extract(data, '$.merged') FROM inbox WHERE type = 'github.pull_request.closed'
             AND 'github:' || json_extract(data, '$.repo') || '#' || json_extract(data, '$.pull_request') = ?1
             ORDER BY seq DESC LIMIT 1",
            params![resource],
            |row| row.get::<_, Option<bool>>(0),
        )
        .optional()?
        .flatten();
    Ok(merged == Some(true))
}

/// Whether a pull request `task` owns closed without a merge: one of its stack, or its only one.
pub(crate) fn closed_unmerged(db: &Connection, task: i64) -> rusqlite::Result<bool> {
    let stack = crate::stack::of(db, task)?;
    if !stack.is_empty() {
        return Ok(stack.iter().any(|pull| pull.state == "closed"));
    }
    let Some(resource) = pull_request(db, task)? else {
        return Ok(false);
    };
    let merged = db
        .query_row(
            "SELECT json_extract(data, '$.merged') FROM inbox WHERE type = 'github.pull_request.closed'
             AND 'github:' || json_extract(data, '$.repo') || '#' || json_extract(data, '$.pull_request') = ?1
             ORDER BY seq DESC LIMIT 1",
            params![resource],
            |row| row.get::<_, Option<bool>>(0),
        )
        .optional()?
        .flatten();
    Ok(merged == Some(false))
}

/// Whether a wait of `task` already woke its agent on the close without a merge that still stands
/// for `resource`. Another gate would fire on that same close again, after every result.
pub(super) fn told_closed(tx: &Transaction, task: i64, resource: &str) -> rusqlite::Result<bool> {
    if pull_state(tx, resource)?.as_deref() != Some("closed") {
        return Ok(false);
    }
    tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM waits WHERE task = ?1 AND resource = ?2
           AND fired IS NOT NULL AND inbox = (SELECT max(seq) FROM inbox WHERE type = ?3
             AND outcome IN ('kept', 'ignored', 'woke')
             AND 'github:' || json_extract(data, '$.repo') || '#'
               || coalesce(json_extract(data, '$.pull_request'), json_extract(data, '$.issue')) = ?2
             AND json_extract(data, '$.pull_request') IS NOT NULL))",
        params![task, resource, CLOSED],
        |row| row.get(0),
    )
}
