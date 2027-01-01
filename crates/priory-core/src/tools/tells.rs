use super::*;

/// The most lines an open step ask shows of what came while it waited; later ones are counted.
const TOLD: usize = 5;

/// What starts each line `tell_ask` adds to an ask.
const WAITED: &str = "While this waited: ";

/// Adds `line` to the open step ask of `task` as its next revision, which pushes, so the person
/// who answers reads it. Past `TOLD` lines it only counts them on the ask, with no new revision,
/// so text from outside can neither grow the ask nor keep a person's answer stale. Returns whether
/// the task waits on such an ask.
pub(crate) fn tell_ask(tx: &Transaction, task: i64, line: &str) -> rusqlite::Result<bool> {
    let Some((ask, text)) = open_step_ask(tx, task)? else {
        return Ok(false);
    };
    let text = text.unwrap_or_default();
    let told = text
        .split("\n\n")
        .filter(|part| part.starts_with(WAITED) && more(part).is_none())
        .count();
    if told < TOLD {
        let text = if text.is_empty() {
            format!("{WAITED}{line}")
        } else {
            format!("{text}\n\n{WAITED}{line}")
        };
        tx.execute(
            "UPDATE asks SET revision = revision + 1, text = ?2 WHERE id = ?1",
            params![ask, text],
        )?;
        unroute(tx, ask)?;
        return Ok(true);
    }
    let (kept, counted) = match text.rsplit_once("\n\n") {
        Some((kept, last)) if more(last).is_some() => (kept, more(last).unwrap_or(0)),
        _ => (text.as_str(), 0),
    };
    let text = format!("{kept}\n\n{WAITED}and {} more.", counted + 1);
    tx.execute(
        "UPDATE asks SET text = ?2 WHERE id = ?1",
        params![ask, text],
    )?;
    Ok(true)
}

/// The newest open step ask of `task`, with its text: the ask `tell_ask` adds a say to.
pub(super) fn open_step_ask(
    db: &Connection,
    task: i64,
) -> rusqlite::Result<Option<(i64, Option<String>)>> {
    db.query_row(
        "SELECT id, text FROM asks WHERE id = (SELECT max(id) FROM asks WHERE task = ?1
           AND kind = 'step' AND answer IS NULL AND withdrawn IS NULL)",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

/// The words that wait in `task`'s queued prompts for its next run, as a new step ask shows them:
/// a `While this waited: ` line each, the ones past `TOLD` only counted.
pub(crate) fn waited(tx: &Transaction, task: i64) -> rusqlite::Result<Option<String>> {
    let said: Vec<String> = tx
        .prepare(
            "SELECT says.said FROM says CROSS JOIN outbox ON outbox.id = says.outbox
             WHERE outbox.task = ?1 AND outbox.state = 'queued' ORDER BY outbox.id",
        )?
        .query_map([task], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if said.is_empty() {
        return Ok(None);
    }
    let mut parts: Vec<String> = said
        .iter()
        .take(TOLD)
        .map(|said| format!("{WAITED}{said}"))
        .collect();
    if said.len() > TOLD {
        parts.push(format!("{WAITED}and {} more.", said.len() - TOLD));
    }
    Ok(Some(parts.join("\n\n")))
}

/// Returns ask `ask` to the person at its new revision: its lead was called for the earlier one, so
/// the lead's answer would be refused.
pub(super) fn unroute(tx: &Transaction, ask: i64) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE asks SET routed = NULL,
           question = question || ' (' || routed || ' did not answer: the ask changed while it waited)'
         WHERE id = ?1 AND routed IS NOT NULL",
        [ask],
    )?;
    drop_lead(tx, ask, &format!("ask {ask} changed while it waited"))
}

/// The count in an ask's `While this waited: and N more.` line.
fn more(part: &str) -> Option<u64> {
    part.strip_prefix(WAITED)?
        .strip_prefix("and ")?
        .strip_suffix(" more.")?
        .parse()
        .ok()
}

/// Who said what on which resource in an event, `ana on owner/repo#42: Also the empty case. URL`,
/// for a person to read on an ask.
pub(crate) fn heard(kind: &str, subject: Option<&str>, data: &Value) -> String {
    let who = data["actor"]
        .as_str()
        .or(data["user"].as_str())
        .unwrap_or(kind);
    let said = ["body", "text", "title"]
        .iter()
        .find_map(|field| data[field].as_str())
        .and_then(|text| text.lines().find(|line| !line.trim().is_empty()))
        .unwrap_or(kind);
    let url = data["url"].as_str().unwrap_or_default();
    let (who, said, url) = (
        crate::judge::short(who),
        crate::judge::short(said),
        crate::judge::short(url),
    );
    format!("{who} on {}: {said} {url}", subject.unwrap_or("-"))
        .trim_end()
        .to_owned()
}

/// Moves a failed or dropped task back into its step, or `act.step`, as its next generation, and
/// withdraws the open asks and waits of the earlier ones so that no late answer or event reaches it.
pub(super) fn revive(
    tx: &Transaction,
    act: &Act,
    factory: &Factory,
) -> rusqlite::Result<Result<String, String>> {
    let workflows = &factory.workflows;
    let (key, workflow, at, state, reason, generation) = tx.query_row(
        "SELECT key, workflow, step, state, reason, generation FROM tasks WHERE id = ?1",
        [act.task],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, i64>(5)?,
            ))
        },
    )?;
    if !["failed", "dropped"].contains(&state.as_str()) {
        return Ok(Err(format!(
            "task {} is {state}, not failed or dropped",
            act.task
        )));
    }
    let target = act.step.as_deref().unwrap_or(&at);
    let Some(entered) = step(workflows, &workflow, target) else {
        return Ok(Err(format!("step {target} is not in workflow {workflow}")));
    };
    if let Some(rival) = rival(tx, act.task, &key)? {
        return Ok(Err(rival));
    }
    let generation = generation + 1;
    regenerate(tx, act.task, generation)?;
    crate::hold::revived(tx, act.task)?;
    enter(tx, act.task, &workflow, target, None, "", factory)?;
    if entered.decides == Decider::Model {
        let after = reason.map_or(state.clone(), |reason| format!("{state}: {reason}"));
        let text = format!(
            "A person revived this task as generation {generation} after it was {after}. The asks and waits of its earlier generation are withdrawn. Check the worktree, then continue."
        );
        queue_first(tx, act.task, &text)?;
    }
    crate::state::restart(tx, act.task)?;
    let now: String = tx.query_row("SELECT state FROM tasks WHERE id = ?1", [act.task], |row| {
        row.get(0)
    })?;
    let timed = crate::state::pause_banner(tx)?.is_some_and(|(_, until)| until.is_some());
    let unpause = if timed { "" } else { ", until priory unpause" };
    let paused = match crate::state::paused(tx)? {
        Some(paused) if ["queued", "ready"].contains(&now.as_str()) => {
            format!("; {paused}{unpause}")
        }
        _ => String::new(),
    };
    Ok(Ok(format!(
        "task {} is {now} at {target}, generation {generation}{paused}",
        act.task
    )))
}

/// The active task that holds the `key` or a resource of the ended `task`, as why it cannot restart.
/// A resource that either task only waits on is no work shared, and a task that took up the
/// ended one holds the pull requests it made.
pub(crate) fn rival(tx: &Connection, task: i64, key: &str) -> rusqlite::Result<Option<String>> {
    let active = tx
        .query_row(
            "SELECT id FROM tasks WHERE key = ?1 AND state NOT IN ('done', 'failed', 'dropped')",
            [key],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    if let Some(active) = active {
        return Ok(Some(format!(
            "task {active} is already active on key {key}"
        )));
    }
    // Each shared resource is tested apart: inside the join, the test scans `waits`, which has no
    // index on its task or resource, once per pair of rows.
    let shared = tx
        .prepare(
            "SELECT owned.resource, tasks.id FROM owned JOIN owned AS mine ON mine.resource = owned.resource
             JOIN tasks ON tasks.id = owned.task
             WHERE mine.task = ?1 AND owned.task != ?1 AND tasks.state NOT IN ('done', 'failed', 'dropped')
             UNION SELECT made.resource, tasks.id FROM relations JOIN tasks ON tasks.id = relations.task
             JOIN pull_requests AS made ON made.task = relations.other
             WHERE relations.other = ?1 AND relations.kind = 'takes-up'
             AND tasks.state NOT IN ('done', 'failed', 'dropped')
             ORDER BY 2",
        )?
        .query_map([task], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (resource, other) in shared {
        let on = [resource];
        if !crate::state::only_waits(tx, other, &on)? && !crate::state::only_waits(tx, task, &on)? {
            let [resource] = on;
            return Ok(Some(format!(
                "task {other} is already active on {resource}"
            )));
        }
    }
    Ok(None)
}

/// Makes `generation` the task's, withdrawing the open asks, waits and queued prompts of the
/// earlier ones so that no late answer or event reaches it. A person's unread `say` stays queued,
/// so the new generation's first prompt carries it.
pub(super) fn regenerate(tx: &Transaction, task: i64, generation: i64) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO generations (task, after)
         SELECT ?1, coalesce(max(id), 0) FROM runs WHERE task = ?1",
        [task],
    )?;
    tx.execute(
        "UPDATE asks SET withdrawn = 1, withdrawn_reason = 'revived' WHERE task = ?1
         AND answer IS NULL AND withdrawn IS NULL",
        [task],
    )?;
    tx.execute(
        "UPDATE waits SET withdrawn = 1, withdrawn_reason = 'revived' WHERE task = ?1
         AND fired IS NULL AND withdrawn IS NULL",
        [task],
    )?;
    // A kept say carries none of the events or news that were merged into its row. They move to a
    // withdrawn copy of the row, so neither `unread` nor `catch_up` reads them again.
    let kept = tx
        .prepare(
            "SELECT id FROM says CROSS JOIN outbox ON outbox.id = says.outbox
             WHERE task = ?1 AND state IN ('queued', 'held')",
        )?
        .query_map([task], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in kept {
        tx.execute(
            "INSERT INTO outbox (task, text, state) SELECT task, text, 'withdrawn' FROM outbox
             WHERE id = ?1",
            [id],
        )?;
        let withdrawn = tx.last_insert_rowid();
        for table in ["inbox", "news", "subscription_deliveries"] {
            tx.execute(
                &format!("UPDATE {table} SET outbox = ?2 WHERE outbox = ?1"),
                [id, withdrawn],
            )?;
        }
    }
    tx.execute(
        "UPDATE outbox SET
           state = iif(EXISTS (SELECT 1 FROM says WHERE says.outbox = outbox.id), 'queued', 'withdrawn'),
           text = coalesce((SELECT said FROM says WHERE says.outbox = outbox.id), text)
         WHERE task = ?1 AND state IN ('queued', 'held')",
        [task],
    )?;
    tx.execute(
        "UPDATE tasks SET generation = ?2 WHERE id = ?1",
        [task, generation],
    )
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A state with task 1 waiting on an open step ask at revision 1.
    fn waiting() -> Connection {
        let db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:a', 'build', 'approve', 'asleep', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'));
             INSERT INTO asks (task, step, kind, question, options)
             VALUES (1, 'approve', 'step', 'Merge it?', '[\"yes\",\"no\"]');",
        )
        .unwrap();
        db
    }

    #[test]
    fn an_ask_keeps_five_lines_of_what_came_while_it_waited_then_counts_the_rest() {
        let mut db = waiting();
        let tx = db.transaction().unwrap();
        let long = json!({ "actor": "eve", "body": "x".repeat(10_000), "url": "u" });
        for _ in 0..8 {
            let line = heard("github.issues.comment", Some("owner/repo#42"), &long);
            assert!(tell_ask(&tx, 1, &line).unwrap());
        }

        let (revision, text): (i64, String) = tx
            .query_row("SELECT revision, text FROM asks WHERE id = 1", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(revision, 6);
        let parts: Vec<&str> = text.split("\n\n").collect();
        assert_eq!(parts.len(), 6, "{text}");
        assert!(parts[0].len() < 300, "{}", parts[0]);
        assert_eq!(parts[5], "While this waited: and 3 more.");
    }

    #[test]
    fn a_rival_is_found_in_well_under_a_second_beside_5000_waits_of_other_tasks() {
        let db = crate::state::memory();
        db.execute_batch(
            "WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 502)
             INSERT INTO tasks (id, key, workflow, step, state, band, lane, lane_derived, trigger,
               source, entered)
             SELECT v, 'cli:' || v, 'build', 'implement', iif(v = 2, 'asleep', 'done'), 'now',
               'cli', 0, 'cli', 's' || v, '2026-12-01T00:00:00Z' FROM n;
             INSERT INTO runs (id, task, step, agent, tmux, session, transcript, started)
             VALUES (1, 2, 'implement', 'implementer', 'priory-2', 's', '/t', '2026-12-01T00:00:00Z');
             INSERT INTO pull_requests (task, resource, branch, base)
             VALUES (1, 'github:owner/repo#7', 'priory/1', 'main');
             INSERT INTO owns (task, resource) VALUES (1, 'github:owner/repo#7'),
               (2, 'github:owner/repo#7');
             INSERT INTO waits (task, run, kind, resource)
             VALUES (2, 1, 'pull_request', 'github:owner/repo#7');
             WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 5000)
             INSERT INTO waits (task, run, kind, resource, fired)
             SELECT v % 500 + 3, 1, 'checks', 'github:other/repo#' || v, 1 FROM n;
             INSERT OR IGNORE INTO owns (task, resource)
             SELECT task, resource FROM waits WHERE task > 2;",
        )
        .unwrap();

        let started = priory_runtime::clock::stopwatch();
        let found = rival(&db, 1, "cli:1").unwrap();

        assert_eq!(found, None);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_revive_into_a_human_step_shows_the_says_its_task_kept_on_the_new_ask() {
        let dir = std::env::temp_dir().join(format!("priory-tells-revive-{}", std::process::id()));
        let files = [
            ("factory.toml", "name = \"demo\"\n"),
            (
                "agents/implementer/agent.md",
                "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\nWork.\n",
            ),
            (
                "workflows/build.toml",
                "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\nagent = \"implementer\"\nprompt = \"Do it.\"\neffect = \"reversible\"\nnext = { passed = \"approve\", failed = \"stop\" }\n\n[[steps]]\nid = \"approve\"\ndecides = \"human\"\neffect = \"none\"\noptions = [\"yes\", \"no\"]\nnext = { yes = \"done\", no = \"stop\" }\n",
            ),
        ];
        for (path, text) in files {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let factory = priory_factory::factory::load(&dir).0;
        std::fs::remove_dir_all(&dir).unwrap();
        let mut db = crate::state::memory();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:a', 'build', 'approve', 'failed', 'now', 'cli', 0, 'cli', 'a', 'now');
             INSERT INTO outbox (task, text, wakes) VALUES (1, 'A person says: Merge main in.', 1);
             INSERT INTO says (outbox, said) SELECT id, text FROM outbox;",
        )
        .unwrap();
        let tx = db.transaction().unwrap();
        let act: Act = serde_json::from_value(json!({ "act": "revive", "task": 1 })).unwrap();

        revive(&tx, &act, &factory).unwrap().unwrap();

        let text: Option<String> = tx
            .query_row(
                "SELECT text FROM asks WHERE task = 1 AND answer IS NULL AND withdrawn IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            text.as_deref(),
            Some("While this waited: A person says: Merge main in.")
        );
    }
}
