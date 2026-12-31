use super::*;

/// Stores the result `arguments` of `run`, or, when `hold` names the kit runs get and a gate grades
/// its outcome, holds it for the gate and stores nothing.
pub(super) fn result(
    tx: &Transaction,
    run: &Run,
    arguments: &Value,
    factory: &Factory,
    head: &dyn Fn(&Path, &str) -> Option<String>,
    hold: Option<crate::kit::Current<'_>>,
) -> rusqlite::Result<Result<String, String>> {
    let workflows = &factory.workflows;
    let fields = (|| {
        Ok::<_, String>((
            text(arguments, "outcome")?,
            text(arguments, "summary")?,
            optional(arguments, "evidence")?,
            optional(arguments, "commit")?,
            optional(arguments, "reason")?,
            PLAN_FIELDS
                .map(|(name, _)| optional(arguments, name))
                .into_iter()
                .collect::<Result<Vec<_>, _>>()?,
        ))
    })();
    let (outcome, summary, evidence, commit, reason, plan) = match fields {
        Ok(fields) => fields,
        Err(error) => return Ok(Err(error)),
    };
    let (confidence, rationale) = match stated(arguments) {
        Ok(stated) if stated.0.is_none() || GRADES.contains(&outcome.as_str()) => stated,
        Ok(_) => {
            return Ok(Err(format!(
                "a confidence goes only with a grade: {}",
                GRADES.join(", ")
            )));
        }
        Err(error) => return Ok(Err(error)),
    };
    let links = match crate::links::check(&arguments["links"], &crate::evidence::secrets(factory)) {
        Ok(links) => links,
        Err(error) => return Ok(Err(error)),
    };
    let commit = match commit.as_deref().map(full_sha).transpose() {
        Ok(commit) => commit,
        Err(error) => return Ok(Err(error)),
    };
    let own: Option<String> = tx.query_row(
        "SELECT branch FROM tasks WHERE id = ?1",
        [run.task],
        |row| row.get(0),
    )?;
    let branches = match branches(&arguments["branches"], own.as_deref()) {
        Ok(branches) => branches,
        Err(error) => return Ok(Err(error)),
    };
    let merge_risk = match merge_risk(&outcome, &arguments["risk"]) {
        Ok(merge_risk) => merge_risk,
        Err(error) => return Ok(Err(error)),
    };
    // A cloud session has no `result` tool to class its feedback with.
    let cloud = crate::cloud::is_cloud_run(tx, run.id)?;
    let triage = match crate::triage::sorted(tx, run.task, &arguments["feedback"], !cloud)? {
        Ok(triage) => triage,
        Err(error) => return Ok(Err(error)),
    };
    let replies = match crate::plan::replies(tx, run.task, &arguments["replies"])? {
        Ok(replies) => replies,
        Err(error) => return Ok(Err(error)),
    };
    let Some(step) = step(workflows, &run.workflow, &run.step) else {
        return Ok(Err(format!(
            "step {} is not in workflow {}",
            run.step, run.workflow
        )));
    };
    let Some(next) = step.next.get(&outcome) else {
        let valid: Vec<_> = step.next.keys().map(String::as_str).collect();
        return Ok(Err(format!(
            "outcome {outcome:?} is not one of step {}'s outcomes: {}",
            step.id,
            valid.join(", ")
        )));
    };
    if let Some(refused) = crate::proof::refused(tx, run.task, step, &outcome, head)? {
        return Ok(Err(refused));
    }
    let flow = workflows.get(&run.workflow).map(|flow| &flow.value);
    // A cloud session has no turn to fix a refusal: past the next step its block frees itself.
    let gated = next == "done"
        || waits_for_merge(flow, next)
        || match flow {
            Some(flow) if !cloud => gate_ahead(flow, next, !fixed_schedule(tx, run.task, factory)?),
            _ => false,
        };
    if let Some(commit) = &commit
        && crate::adopt::pushes(factory, &run.workflow, &run.step)
    {
        crate::adopt::at_result(tx, run.task, commit)?;
    }
    let mut relink = None;
    if gated
        && !all_merged(tx, run.task)?
        && let Some(resource) = pull_request(tx, run.task)?
    {
        let Some(commit) = &commit else {
            return Ok(Err(format!(
                "task {} owns {resource}: send the result with the commit its head must match",
                run.task
            )));
        };
        relink = own_open_at(tx, run.task, commit)?;
        // The gate pins the commit where `step_in` stores it.
        let pinned = match &relink {
            Some(own) => own.clone(),
            None => crate::stack::pinned(tx, run.task, &resource)?,
        };
        if let Some(refused) = on_another_pull_request(tx, &pinned, commit)? {
            return Ok(Err(refused));
        }
    }
    if !arguments["batch"].is_null()
        && let Err(refused) = crate::batch::planned(tx, run.task, &arguments["batch"], &summary)?
    {
        return Ok(Err(refused));
    }
    // A gate's refusal needs a turn to fix it, which a cloud session has not: its ask says so.
    if let Some(kit) = hold.filter(|_| !cloud) {
        let mut scorers = crate::gates::scorers(
            tx,
            run.task,
            &run.workflow,
            step,
            &outcome,
            confidence,
            factory,
        )?;
        let lessons = crate::gates::pre_review(
            tx,
            run.id,
            run.task,
            &run.workflow,
            step,
            &outcome,
            factory,
            kit,
        )?
        // A step's own gate on the judge keeps its ordinary role, and so its calibration ask.
        .filter(|(name, _)| !scorers.contains(name));
        if let Some((name, _)) = &lessons {
            scorers.push(name.clone());
        }
        if !scorers.is_empty() {
            let read = json!({
                "run": run.id, "step": run.step, "outcome": outcome, "summary": summary,
                "evidence": evidence, "commit": commit, "reason": reason,
            });
            crate::gates::hold(
                tx,
                run.id,
                run.task,
                &run.step,
                &outcome,
                arguments,
                &read,
                &scorers,
                lessons.as_ref().map(|(_, lessons)| lessons.as_slice()),
            )?;
            return Ok(Ok(format!(
                "result held: its gate grades outcome {outcome} when this turn ends, and the task moves to {next} unless the gate refuses it"
            )));
        }
    }
    tx.execute(
        "INSERT INTO results (run, task, step, outcome, summary, evidence, commit_sha, reason, merge_risk, inbox)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, (SELECT max(seq) FROM inbox))",
        params![
            run.id, run.task, run.step, outcome, summary, evidence, commit, reason, merge_risk
        ],
    )?;
    if let Some(links) = crate::links::stored(&links) {
        tx.execute(
            "INSERT INTO result_links (run, links) VALUES (?1, ?2)",
            params![run.id, links],
        )?;
    }
    crate::triage::store(tx, run.task, run.id, &triage)?;
    if let (Some(confidence), Some(rationale)) = (confidence, &rationale) {
        tx.execute(
            "INSERT INTO result_confidence (run, confidence, rationale) VALUES (?1, ?2, ?3)",
            params![run.id, confidence.as_str(), rationale],
        )?;
    }
    crate::plan::reply(tx, run.id, &replies)?;
    if let Some(record) = step.record.as_deref() {
        let worktree: Option<String> = tx.query_row(
            "SELECT worktree FROM tasks WHERE id = ?1",
            [run.task],
            |row| row.get(0),
        )?;
        let at = commit.clone().or_else(|| {
            worktree
                .zip(own.as_deref())
                .and_then(|(worktree, branch)| head(Path::new(&worktree), branch))
        });
        crate::evidence::owe(tx, run.id, run.task, record, at.as_deref())?;
    }
    for ((_, column), value) in PLAN_FIELDS.iter().zip(&plan) {
        tx.execute(
            &format!("UPDATE tasks SET {column} = coalesce(?2, {column}) WHERE id = ?1"),
            params![run.task, value],
        )?;
    }
    if let Some(branches) = &branches {
        tx.execute(
            "INSERT INTO result_branches (run, branches) VALUES (?1, ?2)",
            params![run.id, json!(branches).to_string()],
        )?;
    }
    if let Some(own) = relink {
        crate::stack::relink(tx, run.task, &own)?;
    }
    moved_heads(tx, run, commit.as_deref(), branches.as_deref(), head)?;
    // A new result's gates replace the ones a person stopped.
    tx.execute(
        "DELETE FROM stopped_watches WHERE wait IN (SELECT id FROM waits WHERE task = ?1)",
        [run.task],
    )?;
    if next == "done" && crate::plan::waits_for_approval(&summary) {
        unseen_plan(tx, run.task)?;
    }
    Ok(Ok(format!(
        "result stored: the task moves to {next} when this turn ends"
    )))
}

fn waits_for_merge(flow: Option<&Workflow>, step: &str) -> bool {
    flow.and_then(|flow| flow.step(step))
        .is_some_and(|step| step.after == Some(StepAfter::Merged))
}

/// Whether a path from the step `next` reaches a gate, `done` when `done_gates` or a step that
/// waits for the merge, with no new result on the way. A model step sends its own result, and an
/// `open-pr` action records the commit it pushed, so either ends its path. A code step's action and
/// a person's answer store no result: the gate would read this one.
fn gate_ahead(flow: &Workflow, next: &str, done_gates: bool) -> bool {
    let mut seen = BTreeSet::new();
    let mut pending = vec![next];
    while let Some(id) = pending.pop() {
        let Some(step) = flow.step(id).filter(|_| seen.insert(id)) else {
            continue;
        };
        if step.decides == Decider::Model || step.action.as_deref() == Some("open-pr") {
            continue;
        }
        for target in step.next.values() {
            if (target == "done" && done_gates) || waits_for_merge(Some(flow), target) {
                return true;
            }
            pending.push(target);
        }
    }
    false
}

/// Reads each branch of the task's stack from its worktree, for its gate to judge, and ends at once
/// the open gates of each pull request whose head the result moves or that it could not read, so
/// no green report counts a check of an older head, even while an approval waits.
fn moved_heads(
    tx: &Transaction,
    run: &Run,
    commit: Option<&str>,
    branches: Option<&[String]>,
    head: &dyn Fn(&Path, &str) -> Option<String>,
) -> rusqlite::Result<()> {
    let worktree: Option<String> = tx.query_row(
        "SELECT worktree FROM tasks WHERE id = ?1",
        [run.task],
        |row| row.get(0),
    )?;
    let stack = crate::stack::of(tx, run.task)?;
    let mut names: BTreeSet<&str> = stack.iter().map(|pull| pull.branch.as_str()).collect();
    names.extend(branches.into_iter().flatten().map(String::as_str));
    let mut read = BTreeMap::new();
    for branch in names {
        let at = worktree
            .as_deref()
            .and_then(|worktree| head(Path::new(worktree), branch));
        tx.execute(
            "INSERT OR REPLACE INTO result_heads (run, branch, commit_sha) VALUES (?1, ?2, ?3)",
            params![run.id, branch, at],
        )?;
        read.insert(branch, at);
    }
    let (Some(commit), Some(resource)) = (commit, pull_request(tx, run.task)?) else {
        return Ok(());
    };
    let pinned = crate::stack::pinned(tx, run.task, &resource)?;
    let gates = tx
        .prepare(
            "SELECT DISTINCT resource, head_sha FROM waits WHERE task = ?1 AND daemon
               AND kind = 'checks' AND fired IS NULL AND withdrawn IS NULL",
        )?
        .query_map([run.task], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (on, was) in gates {
        let now = match on == pinned {
            true => Some(commit.to_owned()),
            false => stack
                .iter()
                .find(|pull| pull.resource == on)
                .and_then(|pull| read.get(pull.branch.as_str()).cloned().flatten()),
        };
        let was = match was {
            Some(was) => Some(was),
            None => seen_head(tx, &on)?,
        };
        if now.is_none() || now != was {
            move_on(tx, run.task, &on)?;
        }
    }
    Ok(())
}

/// Puts a to-do on the desk for task `task`, which ends while its result says a plan waits for
/// approval, unless an open ask already shows the person.
fn unseen_plan(tx: &Transaction, task: i64) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO todos (text)
         SELECT 'Task ' || id || ' (' || key || ') ended saying a plan waits for approval, with no ask open: read its result and decide.'
         FROM tasks WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM asks
           WHERE asks.task = tasks.id AND asks.answer IS NULL AND asks.withdrawn IS NULL)",
        [task],
    )
    .map(drop)
}

// `inbox_by_pull` indexes this expression.
const PULL: &str = "'github:' || json_extract(data, '$.repo') || '#'
  || coalesce(json_extract(data, '$.pull_request'), json_extract(data, '$.issue'))";

const SEEN: &str =
    "outcome IN ('kept', 'ignored', 'woke') AND json_extract(data, '$.pull_request') IS NOT NULL";

/// The latest pull request other than `?1` whose head an inbox event carried `?2` as.
/// `inbox_by_head` indexes the head, and a state test checks the plan uses it.
pub(crate) fn other_pull_request_of_head() -> String {
    format!(
        "SELECT {PULL} FROM inbox WHERE {SEEN} AND json_extract(data, '$.head_sha') = ?2
         AND {PULL} != ?1 ORDER BY seq DESC LIMIT 1"
    )
}

/// The latest head the inbox saw on the pull request `resource`.
fn seen_head(tx: &Transaction, resource: &str) -> rusqlite::Result<Option<String>> {
    tx.query_row(
        &format!(
            "SELECT json_extract(data, '$.head_sha') FROM inbox WHERE {SEEN} AND {PULL} = ?1
             AND json_extract(data, '$.head_sha') IS NOT NULL ORDER BY seq DESC LIMIT 1"
        ),
        [resource],
        |row| row.get(0),
    )
    .optional()
}

/// The open pull request that `task` opened or claimed whose head the inbox last saw at `commit`.
fn own_open_at(tx: &Transaction, task: i64, commit: &str) -> rusqlite::Result<Option<String>> {
    for pull in crate::stack::of(tx, task)? {
        if pull.state == "open" && seen_head(tx, &pull.resource)?.as_deref() == Some(commit) {
            return Ok(Some(pull.resource));
        }
    }
    Ok(None)
}

/// Why `commit` cannot be the head of `resource`, when the inbox knows another head for it, never saw
/// `commit` on it, and saw `commit` as the head of another pull request. A commit the inbox never
/// saw passes, since the intake may not have heard the push yet.
fn on_another_pull_request(
    tx: &Transaction,
    resource: &str,
    commit: &str,
) -> rusqlite::Result<Option<String>> {
    let Some(head) = seen_head(tx, resource)?.filter(|head| head != commit) else {
        return Ok(None);
    };
    let ours: bool = tx.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM inbox WHERE {SEEN} AND {PULL} = ?1
             AND json_extract(data, '$.head_sha') = ?2)"
        ),
        [resource, commit],
        |row| row.get(0),
    )?;
    if ours {
        return Ok(None);
    }
    let other: Option<String> = tx
        .query_row(&other_pull_request_of_head(), [resource, commit], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(other.map(|other| {
        format!(
            "commit {commit} is not on {resource}, whose head is {head}: it is the head of {other}. Send the commit you pushed to {resource}; if you just pushed {commit} there, send the result again once the intake sees the push"
        )
    }))
}

/// The outcomes of a risk step, lowest first: its verdict on the finished change.
pub const RISK_LEVELS: [&str; 3] = ["low", "medium", "high"];

/// What a risk step grades the change on, one line each.
pub const RISK_DIMENSIONS: [&str; 5] = [
    "ask",
    "blast_radius",
    "verification",
    "rollback",
    "detection",
];

/// The merge risk a result with `outcome` and `risk` stores, as JSON: the verdict and the line of
/// each dimension. `risk` needs the outcome its highest line has; without it, nothing is stored.
fn merge_risk(outcome: &str, risk: &Value) -> Result<Option<String>, String> {
    if risk.is_null() {
        return Ok(None);
    }
    let Some(verdict) = RISK_LEVELS.iter().position(|level| *level == outcome) else {
        return Err("risk needs a low, medium or high outcome: its verdict".to_owned());
    };
    let shape = format!(
        "risk must be an object with one line per dimension, {}, each its level, a colon and why, on one line",
        RISK_DIMENSIONS.join(", ")
    );
    let Some(lines) = risk.as_object() else {
        return Err(shape);
    };
    if lines.len() != RISK_DIMENSIONS.len() {
        return Err(shape);
    }
    let mut highest = 0;
    for dimension in RISK_DIMENSIONS {
        let level = lines
            .get(dimension)
            .and_then(Value::as_str)
            .filter(|line| !line.contains(['\n', '\r', '\t']))
            .and_then(|line| line.split_once(": "))
            .filter(|(_, why)| !why.trim().is_empty())
            .and_then(|(level, _)| RISK_LEVELS.iter().position(|known| *known == level));
        let Some(level) = level else {
            return Err(shape);
        };
        highest = highest.max(level);
    }
    if highest != verdict {
        return Err(format!(
            "outcome {outcome} must be the highest level of risk's lines: {}",
            RISK_LEVELS[highest]
        ));
    }
    let mut stored = lines.clone();
    stored.insert("verdict".to_owned(), outcome.into());
    Ok(Some(Value::Object(stored).to_string()))
}

/// The longest line, in characters, that a human step's question keeps of a summary its task's
/// Brief or Plan section already shows.
pub(super) const SUMMARY_LINE: usize = 160;

/// The task's plan brief and verification, then its latest merge risk, as an ask's Markdown body.
pub(super) fn ask_text(tx: &Transaction, task: i64) -> rusqlite::Result<Option<String>> {
    let parts = [plan_text(tx, task)?, risk_text(tx, task)?];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    Ok((!parts.is_empty()).then(|| parts.join("\n\n")))
}

/// The fields a plan result may carry beside its summary, with the task column each is kept in, in
/// the order an approval shows them.
const PLAN_FIELDS: [(&str, &str); 4] = [
    ("goal", "plan_goal"),
    ("testing", "plan_testing"),
    ("brief", "plan_brief"),
    ("verification", "verification"),
];

/// The plan fields a plan result proposed, as Markdown, if it sent any.
pub(crate) fn plan_text(tx: &Transaction, task: i64) -> rusqlite::Result<Option<String>> {
    fields_text(tx, task, &PLAN_FIELDS)
}

/// The plan's goal and testing, the fields a step's entry prompt does not carry, as Markdown.
pub(crate) fn plan_context(tx: &Transaction, task: i64) -> rusqlite::Result<Option<String>> {
    fields_text(tx, task, &PLAN_FIELDS[..2])
}

fn fields_text(
    tx: &Transaction,
    task: i64,
    fields: &[(&str, &str)],
) -> rusqlite::Result<Option<String>> {
    let columns: Vec<_> = fields.iter().map(|(_, column)| *column).collect();
    let stored: Vec<Option<String>> = tx.query_row(
        &format!("SELECT {} FROM tasks WHERE id = ?1", columns.join(", ")),
        [task],
        |row| (0..columns.len()).map(|at| row.get(at)).collect(),
    )?;
    let lines: Vec<_> = fields
        .iter()
        .zip(stored)
        .filter_map(|((name, _), text)| {
            let (first, rest) = name.split_at(1);
            Some(format!("{}{rest}: {}", first.to_uppercase(), text?))
        })
        .collect();
    Ok((!lines.is_empty()).then(|| lines.join("\n\n")))
}

/// The prompt that entering `step` queues: the step's own, then the brief and verification the
/// plan gave, then the latest JSON result a `run` step stored.
pub(crate) fn entry_prompt(tx: &Transaction, task: i64, step: &Step) -> rusqlite::Result<String> {
    let (brief, verification): (Option<String>, Option<String>) = tx.query_row(
        "SELECT plan_brief, verification FROM tasks WHERE id = ?1",
        [task],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let brief = brief
        .filter(|_| step.brief)
        .map(|brief| format!("Brief: {brief}"));
    let verification =
        verification.map(|verification| format!("Prove the change with: {verification}"));
    let result = super::run_results::prompt_line(tx, task)?;
    let lines: Vec<_> = [Some(step_prompt(step)), brief, verification, result]
        .into_iter()
        .flatten()
        .collect();
    Ok(lines.join("\n"))
}

/// The task's latest merge risk as an ask's Markdown body, if it has one.
fn risk_text(tx: &Transaction, task: i64) -> rusqlite::Result<Option<String>> {
    let stored: Option<String> = tx.query_row(
        "SELECT merge_risk FROM tasks WHERE id = ?1",
        [task],
        |row| row.get(0),
    )?;
    Ok(stored
        .and_then(|stored| serde_json::from_str::<Value>(&stored).ok())
        .map(|risk| {
            let lines = RISK_DIMENSIONS.map(|dimension| {
                format!(
                    "- {dimension}: {}",
                    risk[dimension].as_str().unwrap_or_default()
                )
            });
            format!(
                "Merge risk: {}\n\n{}",
                risk["verdict"].as_str().unwrap_or_default(),
                lines.join("\n")
            )
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn risk_lines_of_any_shape_are_stored_or_refused_without_panicking(
            outcome in "(low|medium|high|\\PC{0,8})",
            lines in proptest::collection::vec(
                prop_oneof![
                    "(low|medium|high|): \\PC{0,20}",
                    "\\PC{0,30}",
                    "(low|medium|high): [a-z]{1,5}[\\t\\n\\r][a-z]{0,5}",
                ],
                0..7,
            ),
        ) {
            let risk: serde_json::Map<String, Value> = RISK_DIMENSIONS
                .iter()
                .zip(lines)
                .map(|(dimension, line)| ((*dimension).to_owned(), line.into()))
                .collect();
            if let Ok(Some(stored)) = merge_risk(&outcome, &Value::Object(risk)) {
                let stored: Value = serde_json::from_str(&stored).unwrap();
                prop_assert_eq!(stored["verdict"].as_str(), Some(outcome.as_str()));
            }
        }
    }
}
