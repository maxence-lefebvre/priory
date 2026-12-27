//! A plan a person approved in an earlier ask, carried over to the approval step of the task whose
//! request named that ask. Priory compares the hashes the ask stored with those of the documents
//! the step would show, and passes the step with no ask only when both are the same.

use super::{Contents, FILES, Shown, choose, documents, hash, source};
use priory_factory::factory::Step;
use priory_intake::request::ApprovedBy;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// How long after its answer an approval still carries over.
pub(crate) const HOURS: i64 = 72;

/// One document an ask showed, or that a step would show: its path, as the worktree or the
/// asker's folder names it, its content's hash, and whether the ask cut it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Approved {
    pub(crate) path: String,
    pub(crate) hash: String,
    #[serde(default)]
    pub(crate) cut: bool,
}

/// What an ask's runner says of the plan it approved: what the task's runner checks before it
/// carries the approval over. The ask's listing carries it, so another runner's post does too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Approval {
    pub(crate) revision: i64,
    pub(crate) answered_at: Option<String>,
    /// Who answered, as `answered_by` holds it: null for a person in the desk.
    pub(crate) answered_by: Option<String>,
    /// Whether `answered_by` is a person, by the rule `tools::by_person` keeps.
    pub(crate) by_person: bool,
    pub(crate) answer: Option<String>,
    /// Whether the answer is one of the options the asker marked as approving the plan as shown.
    pub(crate) approving: bool,
    /// Whether the answer carried written comments on the plan, or redirected it.
    pub(crate) written: bool,
    pub(crate) withdrawn: bool,
    pub(crate) repo: Option<String>,
    pub(crate) documents: Vec<Approved>,
    /// The request key this revision's approval carries over to, once its runner bound it.
    pub(crate) bound: Option<String>,
}

/// An approval that passes a task's approval step, and the step its option leads to.
pub(crate) struct Carry {
    approved: ApprovedBy,
    approval: Approval,
    documents: Vec<Approved>,
    pub(crate) target: String,
}

/// The ask `named` names, as `--approved-by` takes it: `RUNNER:ID`, `ID` or an outside ask's name,
/// found on this machine or in its mirror of the other runners' asks.
pub fn resolve(db: &Connection, named: &str) -> Result<ApprovedBy, String> {
    let me = crate::runners::me(db).map_err(|error| error.to_string())?;
    let missing = || {
        format!(
            "--approved-by {named}: neither this machine nor its mirror of the other runners holds ask {named}"
        )
    };
    let found = |runner: Option<&str>, ask: i64| -> rusqlite::Result<bool> {
        match runner.filter(|runner| Some(*runner) != me.as_deref()) {
            Some(runner) => db.query_row(
                "SELECT EXISTS (SELECT 1 FROM remote_asks WHERE runner = ?1 AND ask = ?2)",
                params![runner, ask],
                |row| row.get(0),
            ),
            None => db.query_row(
                "SELECT EXISTS (SELECT 1 FROM asks WHERE id = ?1)",
                [ask],
                |row| row.get(0),
            ),
        }
    };
    let error = |error: rusqlite::Error| error.to_string();
    if let Some(parsed) = ApprovedBy::parse(named) {
        let runner = parsed.runner.clone().or_else(|| me.clone());
        if !found(runner.as_deref(), parsed.ask).map_err(error)? {
            return Err(missing());
        }
        return Ok(ApprovedBy {
            runner,
            ask: parsed.ask,
        });
    }
    let local: Option<i64> = db
        .query_row("SELECT id FROM asks WHERE name = ?1", [named], |row| {
            row.get(0)
        })
        .optional()
        .map_err(error)?;
    if let Some(ask) = local {
        return Ok(ApprovedBy { runner: me, ask });
    }
    db.query_row(
        "SELECT runner, ask FROM remote_asks WHERE json_extract(data, '$.id') = ?1
         ORDER BY version DESC LIMIT 1",
        [named],
        |row| {
            Ok(ApprovedBy {
                runner: Some(row.get(0)?),
                ask: row.get(1)?,
            })
        },
    )
    .optional()
    .map_err(error)?
    .ok_or_else(missing)
}

/// Keeps the ask that the request of new task `task` named.
pub(crate) fn requested(
    tx: &Transaction,
    task: i64,
    approved: Option<&ApprovedBy>,
) -> rusqlite::Result<()> {
    let Some(approved) = approved else {
        return Ok(());
    };
    tx.execute(
        "INSERT OR REPLACE INTO task_approvals (task, runner, ask) VALUES (?1, ?2, ?3)",
        params![task, approved.runner, approved.ask],
    )
    .map(drop)
}

/// Binds the approval of the ask a task request names to the request's key, when this runner,
/// `me`, holds the ask and no request bound its current revision first.
pub(crate) fn bind(
    tx: &Transaction,
    message: &herdr_bus::Message,
    me: Option<&str>,
) -> rusqlite::Result<()> {
    if message.kind != crate::route::TASK_REQUESTED {
        return Ok(());
    }
    let Ok(approved) = ApprovedBy::deserialize(&message.data["approved_by"]) else {
        return Ok(());
    };
    let Some(key) = message.data["key"].as_str() else {
        return Ok(());
    };
    if approved.runner.is_some() && approved.runner.as_deref() != me {
        return Ok(());
    }
    tx.execute(
        "INSERT OR IGNORE INTO plan_bindings (ask, revision, key, request)
         SELECT id, revision, ?2, ?3 FROM asks WHERE id = ?1",
        params![approved.ask, key, message.id.to_string()],
    )
    .map(drop)
}

/// What ask `ask` of this runner approved, when it shows a plan: its documents and its answer.
pub(crate) fn approval(db: &Connection, ask: i64) -> rusqlite::Result<Option<Approval>> {
    let Some(documents) = shown(db, ask)? else {
        return Ok(None);
    };
    db.query_row(
        "SELECT asks.revision, asks.answered, asks.answered_by, asks.answer,
           asks.answer IS NOT NULL AND asks.answer IN
             (SELECT value FROM ask_plan_options, json_each(ask_plan_options.options)
              WHERE ask_plan_options.ask = asks.id),
           EXISTS (SELECT 1 FROM ask_comments WHERE ask_comments.ask = asks.id
             AND ask_comments.revision = asks.revision)
             OR EXISTS (SELECT 1 FROM redirects WHERE redirects.ask = asks.id),
           asks.withdrawn IS NOT NULL,
           coalesce((SELECT repo FROM ask_plan_options WHERE ask_plan_options.ask = asks.id),
             (SELECT repo FROM tasks WHERE tasks.id = asks.task)),
           (SELECT key FROM plan_bindings WHERE plan_bindings.ask = asks.id
             AND plan_bindings.revision = asks.revision)
         FROM asks WHERE asks.id = ?1",
        [ask],
        |row| {
            let answered_by: Option<String> = row.get(2)?;
            Ok(Approval {
                revision: row.get(0)?,
                answered_at: row.get(1)?,
                by_person: crate::tools::by_person(answered_by.as_deref().unwrap_or_default()),
                answered_by,
                answer: row.get(3)?,
                approving: row.get(4)?,
                written: row.get(5)?,
                withdrawn: row.get(6)?,
                repo: row.get(7)?,
                documents,
                bound: row.get(8)?,
            })
        },
    )
    .optional()
}

/// The documents ask `ask` showed, from its step's plan or its asker's attachment. None when it
/// shows no plan.
fn shown(db: &Connection, ask: i64) -> rusqlite::Result<Option<Vec<Approved>>> {
    let step: Option<(String, String)> = db
        .query_row(
            "SELECT files, contents FROM ask_plans WHERE ask = ?1",
            [ask],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((files, contents)) = step {
        // A row an older release wrote may hold no hashes: it approves nothing to carry over.
        let (Ok(files), Ok(contents)) = (
            serde_json::from_str::<Vec<Shown>>(&files),
            serde_json::from_str::<Contents>(&contents),
        ) else {
            return Ok(None);
        };
        let documents = FILES
            .iter()
            .zip(contents)
            .filter_map(|(file, hash)| {
                let shown = files.iter().find(|shown| {
                    shown
                        .path
                        .as_deref()
                        .is_some_and(|path| Path::new(path).ends_with(file))
                })?;
                Some(Approved {
                    path: (*file).to_owned(),
                    hash: hash?,
                    cut: shown.truncated,
                })
            })
            .collect();
        return Ok(Some(documents));
    }
    let attached: Option<(String, String, String, String)> = db
        .query_row(
            "SELECT folder, paths, files, contents FROM ask_attachments WHERE ask = ?1",
            [ask],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((folder, paths, files, contents)) = attached else {
        return Ok(None);
    };
    let (Ok(paths), Ok(files), Ok(contents)) = (
        serde_json::from_str::<Vec<String>>(&paths),
        serde_json::from_str::<Vec<Shown>>(&files),
        serde_json::from_str::<Contents>(&contents),
    ) else {
        return Ok(None);
    };
    let documents = paths
        .iter()
        .zip(contents)
        .filter_map(|(path, hash)| {
            let cut = files
                .iter()
                .any(|shown| shown.path.as_deref() == Some(path.as_str()) && shown.truncated);
            let named = Path::new(path)
                .strip_prefix(&folder)
                .map_or_else(|_| path.clone(), |named| named.display().to_string());
            Some(Approved {
                path: named,
                hash: hash?,
                cut,
            })
        })
        .collect();
    Ok(Some(documents))
}

/// What another runner posted of its ask `ask`'s approval, if its post carried one.
fn mirrored(db: &Connection, runner: &str, ask: i64) -> rusqlite::Result<Option<Option<Approval>>> {
    let data: Option<String> = db
        .query_row(
            "SELECT json_extract(data, '$.approval') FROM remote_asks WHERE runner = ?1 AND ask = ?2",
            params![runner, ask],
            |row| row.get(0),
        )
        .optional()?;
    Ok(data.map(|data| serde_json::from_str(&data).ok()))
}

/// Whether the approval step `step` of `task` passes with the approval its request named, when it
/// named one. `plan` is the author of the plan the step's ask would approve, the outer none when it
/// approves no plan. The error is the sentence the ask then leads with.
pub(crate) fn check(
    tx: &Transaction,
    task: i64,
    step: &Step,
    plan: Option<Option<&str>>,
) -> rusqlite::Result<Option<Result<Carry, String>>> {
    let named: Option<ApprovedBy> = tx
        .query_row(
            "SELECT runner, ask FROM task_approvals WHERE task = ?1",
            [task],
            |row| {
                Ok(ApprovedBy {
                    runner: row.get(0)?,
                    ask: row.get(1)?,
                })
            },
        )
        .optional()?;
    let Some(approved) = named else {
        return Ok(None);
    };
    judge(tx, task, step, plan, approved).map(Some)
}

fn judge(
    tx: &Transaction,
    task: i64,
    step: &Step,
    plan: Option<Option<&str>>,
    approved: ApprovedBy,
) -> rusqlite::Result<Result<Carry, String>> {
    let ask = approved.ask;
    let refused = |why: String| Ok(Err(why));
    let Some(option) = step.approves_plan.as_deref() else {
        return refused(format!(
            "Step {} marks no option that approves a plan as it stands, so the approval in ask {ask} does not carry over.",
            step.id
        ));
    };
    let Some(target) = step.next.get(option).cloned() else {
        return refused(format!(
            "Option {option} of step {} leads nowhere, so the approval in ask {ask} does not carry over.",
            step.id
        ));
    };
    let Some(Some(author)) = plan else {
        return refused(format!(
            "This step shows no plan file, so the approval in ask {ask} has nothing to carry over to."
        ));
    };
    let me = crate::runners::me(tx)?;
    let approval = match approved
        .runner
        .as_deref()
        .filter(|runner| Some(*runner) != me.as_deref())
    {
        None => approval(tx, ask)?,
        Some(runner) => match mirrored(tx, runner, ask)? {
            Some(approval) => approval,
            None => {
                return refused(format!(
                    "Runner {runner} has not posted ask {ask} here yet, so its approval does not carry over."
                ));
            }
        },
    };
    let Some(approval) = approval else {
        return refused(format!(
            "Ask {ask} showed no plan, so it approved none to carry over."
        ));
    };
    if let Some(why) = refusal(tx, task, ask, &approval)? {
        return refused(why);
    }
    let previous: Option<Option<String>> = tx
        .query_row(
            "SELECT broken FROM plan_carries WHERE runner IS ?1 AND ask = ?2 AND revision = ?3
             ORDER BY id DESC LIMIT 1",
            params![approved.runner, ask, approval.revision],
            |row| row.get(0),
        )
        .optional()?;
    match previous {
        Some(Some(broken)) => return refused(broken),
        Some(None) => {
            return refused(format!(
                "The approval in ask {ask} already carried over once, so this step asks again."
            ));
        }
        None => {}
    }
    let documents = match current(tx, task, author)? {
        Ok(documents) => documents,
        Err(why) => return refused(approved_since(ask, &approval, &why)),
    };
    if let Some(why) = changed(&approval.documents, &documents) {
        return refused(approved_since(ask, &approval, &why));
    }
    Ok(Ok(Carry {
        approved,
        approval,
        documents,
        target,
    }))
}

/// Why `approval`, from ask `ask`, does not carry over to `task`, apart from its documents.
fn refusal(
    tx: &Transaction,
    task: i64,
    ask: i64,
    approval: &Approval,
) -> rusqlite::Result<Option<String>> {
    if approval.withdrawn {
        return Ok(Some(format!(
            "Ask {ask} was withdrawn, so its approval does not carry over."
        )));
    }
    let (Some(answer), Some(answered_at)) = (&approval.answer, &approval.answered_at) else {
        return Ok(Some(format!(
            "Ask {ask} has no answer, so no approval carries over."
        )));
    };
    if !approval.by_person {
        let by = approval.answered_by.as_deref().unwrap_or("someone");
        return Ok(Some(format!(
            "Ask {ask} was answered by {by}, not by a person, so its approval does not carry over."
        )));
    }
    if approval.written {
        return Ok(Some(format!(
            "The answer to ask {ask} came with written comments or a redirect, so it does not carry over."
        )));
    }
    if !approval.approving {
        return Ok(Some(format!(
            "The answer to ask {ask}, \"{answer}\", is no option its asker marked as approving the plan as it stands, so it does not carry over."
        )));
    }
    let (key, repo): (String, Option<String>) =
        tx.query_row("SELECT key, repo FROM tasks WHERE id = ?1", [task], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    if approval.repo.is_none() || approval.repo != repo {
        let approved = approval.repo.as_deref().unwrap_or("no named repository");
        let here = repo.as_deref().unwrap_or("no named repository");
        return Ok(Some(format!(
            "Ask {ask} approved a plan for {approved}, and this task works in {here}, so its approval does not carry over."
        )));
    }
    let old: bool = tx.query_row(
        "SELECT julianday(strftime('%Y-%m-%dT%H:%M:%SZ', 'now')) - julianday(?1) > ?2 / 24.0",
        params![answered_at, HOURS],
        |row| row.get(0),
    )?;
    if old {
        return Ok(Some(format!(
            "You approved a plan for this in ask {ask} on {}, more than {HOURS} hours ago, so the approval does not carry over.",
            day(answered_at)
        )));
    }
    match &approval.bound {
        Some(bound) if *bound == key => Ok(None),
        Some(bound) => Ok(Some(format!(
            "The approval in ask {ask} carries over to {bound}, the first request that named it, not to this task."
        ))),
        None => Ok(Some(format!(
            "The runner that holds ask {ask} has not bound its approval to this task yet, so it does not carry over."
        ))),
    }
}

/// The sentence an ask leads with when the plan changed since ask `ask` approved it.
fn approved_since(ask: i64, approval: &Approval, change: &str) -> String {
    let on = approval.answered_at.as_deref().map(day).unwrap_or_default();
    format!("You approved a plan for this in ask {ask} on {on}, and {change}.")
}

/// `26 Dec` for an RFC 3339 time.
fn day(at: &str) -> String {
    at.parse::<jiff::Timestamp>()
        .map_or_else(|_| at.to_owned(), |at| at.strftime("%-d %b").to_string())
}

/// The documents the approval step of `task` would show of the plan of `author`, or why it cannot
/// show them as they are.
fn current(
    db: &Connection,
    task: i64,
    author: &str,
) -> rusqlite::Result<Result<Vec<Approved>, String>> {
    let Some(source) = source(db, task, author)? else {
        return Ok(Err(format!("step {author} has no result now")));
    };
    let (found, contents) = documents(source.worktree.as_deref());
    for (file, document) in FILES.iter().zip(&found) {
        if document.is_err() {
            return Ok(Err(format!("Priory cannot read {file} now")));
        }
    }
    let documents = choose(source.started, &found, &contents, None)
        .map(|document| Approved {
            path: FILES
                .iter()
                .find(|file| document.path.ends_with(file))
                .map_or_else(
                    || document.path.display().to_string(),
                    |file| (*file).to_owned(),
                ),
            hash: hash(&document.bytes),
            cut: document.bytes.len() > super::SHOWN,
        })
        .collect();
    Ok(Ok(documents))
}

/// What differs between the documents a person approved and those shown now, in words that follow
/// "and", or None when both hold the same contents.
pub(crate) fn changed(approved: &[Approved], now: &[Approved]) -> Option<String> {
    if let Some(cut) = approved.iter().find(|document| document.cut) {
        return Some(format!(
            "that ask cut {} at 64 KB, so not all of it was read",
            cut.path
        ));
    }
    if let Some(unread) = approved
        .iter()
        .find(|document| document.hash == "unreadable")
    {
        return Some(format!("that ask could not show {}", unread.path));
    }
    if approved.is_empty() {
        return Some("that ask showed no plan file".to_owned());
    }
    if now.is_empty() {
        return Some("this task's plan step wrote no plan file".to_owned());
    }
    let mut left: Vec<&Approved> = approved.iter().collect();
    let mut unmatched = Vec::new();
    for document in now {
        match left.iter().position(|old| old.hash == document.hash) {
            Some(at) => {
                left.remove(at);
            }
            None => unmatched.push(document),
        }
    }
    if let Some(document) = unmatched.first() {
        let verb = match now.len() > approved.len() {
            true => "appeared",
            false => "changed",
        };
        return Some(format!("{} {verb} since", document.path));
    }
    left.first()
        .map(|gone| format!("{} is not in this task's plan", gone.path))
}

/// Records that `carry` passed step `step` of `task`, for the thread and the launch's check.
pub(crate) fn record(
    tx: &Transaction,
    task: i64,
    step: &str,
    author: &str,
    carry: &Carry,
) -> rusqlite::Result<i64> {
    let mut hashes: Vec<&str> = carry
        .documents
        .iter()
        .map(|document| document.hash.as_str())
        .collect();
    hashes.sort_unstable();
    tx.execute(
        "INSERT INTO plan_carries (task, step, author, target, runner, ask, revision, answered,
           contents, files)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            task,
            step,
            author,
            carry.target,
            carry.approved.runner,
            carry.approved.ask,
            carry.approval.revision,
            carry.approval.answered_at,
            serde_json::to_string(&hashes).expect("hashes serialize"),
            serde_json::to_string(&carry.documents).expect("documents serialize"),
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Notes what entering the carry's target did: the prompt it queued, which the paste's check
/// covers, or a run's process that carried into it with no prompt, which leaves no gap to cover.
pub(crate) fn entered(tx: &Transaction, carry: i64, task: i64) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE plan_carries SET
           prompt = (SELECT max(id) FROM outbox WHERE task = ?2 AND state = 'queued' AND compact = 0)
         WHERE id = ?1",
        params![carry, task],
    )?;
    tx.execute(
        "UPDATE plan_carries SET launched = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
         WHERE id = ?1 AND prompt IS NULL AND EXISTS (SELECT 1 FROM runs
           WHERE task = ?2 AND step = plan_carries.target AND ended IS NULL)",
        params![carry, task],
    )
    .map(drop)
}

/// What a check before a carried step's start found: the approval still holds, or the task went
/// back to its approval step, which asks, with the tmux session of the run that ended then.
#[derive(Debug, PartialEq)]
pub(crate) enum Again {
    Holds,
    Asks(Option<String>),
}

/// Checks the documents again before the first run of a carried step starts. When they changed,
/// the task goes back to its approval step, which asks, and no run starts.
pub(crate) fn recheck(
    db: &mut Connection,
    task: i64,
    step: &str,
    factory: &priory_factory::factory::Factory,
) -> rusqlite::Result<Again> {
    again(
        db,
        "plan_carries.task = ?1 AND plan_carries.target = ?2",
        params![task, step],
        factory,
    )
}

/// Checks the documents again before the prompt `outbox` of a carried step is pasted into the run
/// that carried into it. When they changed, the prompt goes, the run ends as a human step's entry
/// ends it, and the approval step asks.
pub(crate) fn retyped(
    db: &mut Connection,
    outbox: i64,
    factory: &priory_factory::factory::Factory,
) -> rusqlite::Result<Again> {
    again(db, "plan_carries.prompt = ?1", params![outbox], factory)
}

/// A carry whose next step has not started yet.
struct Pending {
    id: i64,
    task: i64,
    approval_step: String,
    author: String,
    files: String,
    workflow: String,
    prompt: Option<i64>,
}

/// Checks the documents of the newest pending carry that `pending` selects, with `params`.
fn again(
    db: &mut Connection,
    pending: &str,
    params: &[&dyn rusqlite::ToSql],
    factory: &priory_factory::factory::Factory,
) -> rusqlite::Result<Again> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let found = tx
        .query_row(
            &format!(
                "SELECT plan_carries.id, plan_carries.task, plan_carries.step, plan_carries.author,
                   plan_carries.files, tasks.workflow, plan_carries.prompt
                 FROM plan_carries JOIN tasks ON tasks.id = plan_carries.task
                 WHERE {pending} AND plan_carries.launched IS NULL AND plan_carries.broken IS NULL
                 ORDER BY plan_carries.id DESC LIMIT 1"
            ),
            params,
            |row| {
                Ok(Pending {
                    id: row.get(0)?,
                    task: row.get(1)?,
                    approval_step: row.get(2)?,
                    author: row.get(3)?,
                    files: row.get(4)?,
                    workflow: row.get(5)?,
                    prompt: row.get(6)?,
                })
            },
        )
        .optional()?;
    let Some(Pending {
        id,
        task,
        approval_step,
        author,
        files,
        workflow,
        prompt,
    }) = found
    else {
        return Ok(Again::Holds);
    };
    let approved: Vec<Approved> =
        serde_json::from_str(&files).expect("documents are stored as JSON");
    let change = match current(&tx, task, &author)? {
        Ok(now) => changed(&approved, &now),
        Err(why) => Some(why),
    };
    let Some(change) = change else {
        tx.execute(
            "UPDATE plan_carries SET launched = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?1",
            [id],
        )?;
        tx.commit()?;
        return Ok(Again::Holds);
    };
    let (ask, answered): (i64, String) = tx.query_row(
        "SELECT ask, answered FROM plan_carries WHERE id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let why = format!(
        "You approved a plan for this in ask {ask} on {}, and {change}.",
        day(&answered)
    );
    tx.execute(
        "UPDATE plan_carries SET broken = ?2 WHERE id = ?1",
        params![id, why],
    )?;
    if let Some(prompt) = prompt {
        tx.execute(
            "UPDATE outbox SET state = 'withdrawn' WHERE id = ?1 AND state IN ('queued', 'held')",
            [prompt],
        )?;
    }
    let session: Option<String> = tx
        .query_row(
            "SELECT session FROM runs WHERE task = ?1 AND ended IS NULL ORDER BY id DESC LIMIT 1",
            [task],
            |row| row.get(0),
        )
        .optional()?;
    let live = match session {
        Some(session) => crate::tools::live_run(&tx, &session)?,
        None => None,
    };
    let kill = crate::tools::enter(
        &tx,
        task,
        &workflow,
        &approval_step,
        live.as_ref(),
        "",
        factory,
    )?;
    tx.commit()?;
    Ok(Again::Asks(kill))
}

/// The line a task's thread and `priory task` show for each step a person's earlier approval passed:
/// `Plan approved in ask 893 on 26 Dec, unchanged`, with the ask, its runner and when it carried.
pub(crate) fn carried(db: &Connection, task: i64) -> rusqlite::Result<Vec<serde_json::Value>> {
    let me = crate::runners::me(db)?;
    let mut statement = db.prepare(
        "SELECT step, target, runner, ask, revision, answered, carried, launched, broken, files
         FROM plan_carries WHERE task = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map([task], |row| {
        let ask: i64 = row.get(3)?;
        let answered: String = row.get(5)?;
        let broken: Option<String> = row.get(8)?;
        let files: String = row.get(9)?;
        let runner: Option<String> = row.get(2)?;
        let line = match &broken {
            None => format!(
                "Plan approved in ask {ask} on {}, unchanged",
                day(&answered)
            ),
            Some(broken) => broken.clone(),
        };
        // Another runner's ask is listed as `RUNNER:ID`, as its page's address names it.
        let id = match runner
            .as_deref()
            .filter(|runner| Some(*runner) != me.as_deref())
        {
            Some(runner) => format!("{runner}:{ask}"),
            None => ask.to_string(),
        };
        Ok(serde_json::json!({
            "step": row.get::<_, String>(0)?,
            "target": row.get::<_, String>(1)?,
            "runner": runner,
            "ask_id": id,
            "ask": ask,
            "revision": row.get::<_, i64>(4)?,
            "answered_at": answered,
            "at": row.get::<_, String>(6)?,
            "launched": row.get::<_, Option<String>>(7)?,
            "broken": broken.is_some(),
            "documents": serde_json::from_str::<serde_json::Value>(&files).unwrap_or_default(),
            "line": line,
        }))
    })?;
    rows.collect()
}

/// Stores the options of ask `ask` that approve its plan as it stands, and an outside ask's
/// repository, in place of any it had.
pub(crate) fn mark(
    tx: &Transaction,
    ask: i64,
    options: &[String],
    repo: Option<&str>,
) -> rusqlite::Result<()> {
    if options.is_empty() {
        tx.execute("DELETE FROM ask_plan_options WHERE ask = ?1", [ask])?;
        return Ok(());
    }
    tx.execute(
        "INSERT OR REPLACE INTO ask_plan_options (ask, options, repo) VALUES (?1, ?2, ?3)",
        params![
            ask,
            serde_json::to_string(options).expect("options serialize"),
            repo
        ],
    )
    .map(drop)
}

/// The options an asker's `approves` marks, each one of `options`, or why it refuses them. An
/// ask that attaches no plan approves none.
pub(crate) fn approves(
    arguments: &serde_json::Value,
    options: &[&str],
    plans: bool,
) -> Result<Vec<String>, String> {
    let marked = match &arguments["approves"] {
        serde_json::Value::Null => return Ok(Vec::new()),
        serde_json::Value::Array(marked) => marked
            .iter()
            .map(|option| option.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .ok_or("approves must be a list of the ask's options")?,
        _ => return Err("approves must be a list of the ask's options".to_owned()),
    };
    if marked.is_empty() {
        return Ok(marked);
    }
    if !plans {
        return Err(
            "approves marks options that approve an attached plan: pass plans too".to_owned(),
        );
    }
    if let Some(unknown) = marked
        .iter()
        .find(|option| !options.contains(&option.as_str()))
    {
        return Err(format!(
            "approves names {unknown:?}, which is not one of the options"
        ));
    }
    Ok(marked)
}

#[cfg(all(test, unix))]
mod tests;
