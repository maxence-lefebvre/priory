use crate::command;
use crate::route;
use crate::trace::{self, Trace};
use priory_factory::explain;
use priory_factory::factory::{
    Checkout, Confidence, Decider, Effect, Factory, Harness, Intervention, Loaded, Step, StepAfter,
    Workflow, lead_workflow,
};
use priory_intake::intake::{
    CHECK_RUNS, CHECKED, COMMENTED, CONFLICT_ENDED, CONFLICTED, ISSUE_CLOSED, ISSUE_COMMENTED,
    PASSING, PR_CLOSED as CLOSED, REVIEWED, THREAD_COMMENTED,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
pub(crate) mod redirect;
pub(crate) mod reruns;
pub(crate) mod undo;

mod acts;
mod answers;
mod approvals;
mod asks;
mod attach;
mod budgets;
mod calls;
mod checks;
mod clocks;
mod compaction;
mod conflicts;
mod endings;
mod fresh;
mod holds;
mod leads;
mod reopens;
mod results;
mod run_results;
mod says;
mod settling;
pub(crate) mod stacks;
mod staging;
pub(crate) mod steps;
pub(crate) mod stops;
mod tells;
mod unread;
mod waits;
pub(crate) mod wakes;

pub use acts::*;
pub(crate) use answers::*;
pub(crate) use approvals::*;
pub use asks::*;
pub(crate) use attach::*;
pub(crate) use budgets::*;
pub(crate) use calls::*;
pub(crate) use checks::*;
pub(crate) use compaction::*;
pub(crate) use conflicts::*;
pub use endings::*;
pub(crate) use fresh::work;
pub(crate) use holds::*;
pub use leads::*;
pub(crate) use reopens::*;
pub use results::*;
pub(crate) use run_results::RESULT_LIMIT;
pub use says::say_refusal;
pub(crate) use says::*;
pub use settling::*;
pub(crate) use stacks::*;
pub(crate) use staging::*;
pub(crate) use steps::*;
pub(crate) use tells::*;
pub(crate) use unread::*;
pub(crate) use waits::*;
pub(crate) use wakes::*;

type Workflows = BTreeMap<String, Loaded<Workflow>>;

const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";

/// A tool call from a run's `priory mcp`, as it arrives on the socket.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Call {
    pub tool: String,
    pub session: String,
    #[serde(default)]
    pub arguments: Value,
}

pub use crate::plan::LineComment;

/// A person's answer to an ask, as `priory answer` sends it on the socket.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Answer {
    pub ask: i64,
    pub text: String,
    pub revision: i64,
    /// The person confirmed that this answer runs the ask's command.
    #[serde(default)]
    pub run: bool,
    /// Where the answer came from: `cli` or `serve`, or `session:<name>` for a person's own
    /// session through `priory mcp --outside`.
    #[serde(default)]
    pub by: String,
    /// Comments on lines of the plan the answered revision shows, stored with the answer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<LineComment>,
}

/// A write of a person's with the id of the press that made it, which each resend carries.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Called<T> {
    #[serde(flatten)]
    pub write: T,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<uuid::Uuid>,
}

impl<T: serde::Serialize> Called<T> {
    /// What this call got when it applied before, or why it is refused as another write's. None
    /// when it has no id or never applied.
    pub(crate) fn before(
        &self,
        tx: &Transaction,
    ) -> rusqlite::Result<Option<Result<String, String>>> {
        let Some(call) = self.call else {
            return Ok(None);
        };
        let held = tx
            .query_row(
                "SELECT write, reply FROM calls WHERE id = ?1",
                [call.to_string()],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        Ok(held.map(|(write, reply)| match write == self.written() {
            true => Ok(reply),
            false => Err(format!("call {call} already made another write")),
        }))
    }

    /// Records that this call applied with `reply`, and forgets the calls no client resends.
    pub(crate) fn applied(&self, tx: &Transaction, reply: &str) -> rusqlite::Result<()> {
        let Some(call) = self.call else {
            return Ok(());
        };
        tx.execute(
            "DELETE FROM calls WHERE created < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-7 days')",
            [],
        )?;
        tx.execute(
            "INSERT INTO calls (id, write, reply) VALUES (?1, ?2, ?3)",
            params![call.to_string(), self.written(), reply],
        )?;
        Ok(())
    }

    fn written(&self) -> String {
        serde_json::to_string(&self.write).expect("a write serializes")
    }
}

/// A live run with its task's workflow.
pub(crate) struct Run {
    pub id: i64,
    pub task: i64,
    pub step: String,
    pub agent: Option<String>,
    pub workflow: String,
    pub tmux: String,
    pub session: String,
    /// The debate this run takes a turn of, if any.
    pub debate: Option<i64>,
}

/// The live run of the harness session `session`.
pub(crate) fn live_run(tx: &Transaction, session: &str) -> rusqlite::Result<Option<Run>> {
    run(tx, session)
}

/// The live run of the harness session `session`.
fn run(tx: &Transaction, session: &str) -> rusqlite::Result<Option<Run>> {
    tx.query_row(
        "SELECT runs.id, runs.task, runs.step, runs.agent, tasks.workflow, runs.tmux, runs.session,
         runs.debate
         FROM runs JOIN tasks ON tasks.id = runs.task WHERE runs.ended IS NULL AND runs.session = ?1",
        [session],
        |row| {
            Ok(Run {
                id: row.get(0)?,
                task: row.get(1)?,
                step: row.get(2)?,
                agent: row.get(3)?,
                workflow: row.get(4)?,
                tmux: row.get(5)?,
                session: row.get(6)?,
                debate: row.get(7)?,
            })
        },
    )
    .optional()
}

fn step<'a>(workflows: &'a Workflows, workflow: &str, id: &str) -> Option<&'a Step> {
    workflows.get(workflow)?.value.step(id)
}

fn text(arguments: &Value, name: &str) -> Result<String, String> {
    arguments[name]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{name} must be a string"))
}

/// The fields that describe an ask beyond its question: title, text, what waits and next action.
fn described(arguments: &Value) -> Result<[Option<String>; 4], String> {
    Ok([
        optional(arguments, "title")?,
        optional(arguments, "text")?,
        optional(arguments, "whatWaits")?,
        optional(arguments, "nextAction")?,
    ])
}

/// `commit` in lower case, as GitHub names a pull request head; an abbreviated SHA could never
/// match one.
fn full_sha(commit: &str) -> Result<String, String> {
    if matches!(commit.len(), 40 | 64) && commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Ok(commit.to_ascii_lowercase());
    }
    Err(format!(
        "commit {commit:?} is not a full commit SHA: send the 40 characters that git rev-parse HEAD prints"
    ))
}

/// A result's `branches`, bottom first: the task's own branch last, each lower one named after it,
/// so `open-pr` never pushes a branch of another task or the trunk.
fn branches(value: &Value, own: Option<&str>) -> Result<Option<Vec<String>>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let wrong = || {
        format!(
            "branches must list the stack's branches bottom first, each once, ending with the task's branch {}, each lower one named {}-<name>",
            own.unwrap_or("-"),
            own.unwrap_or("-")
        )
    };
    let branches: Vec<String> = serde_json::from_value(value.clone()).map_err(|_| wrong())?;
    let Some((top, lower)) = branches.split_last() else {
        return Err(wrong());
    };
    let named = |branch: &String| {
        own.and_then(|own| branch.strip_prefix(own)?.strip_prefix('-'))
            .is_some_and(|name| !name.is_empty())
    };
    let unique = branches.iter().collect::<BTreeSet<_>>().len() == branches.len();
    if Some(top.as_str()) != own || !lower.iter().all(named) || !unique {
        return Err(wrong());
    }
    Ok(Some(branches))
}

fn optional(arguments: &Value, name: &str) -> Result<Option<String>, String> {
    match &arguments[name] {
        Value::Null => Ok(None),
        _ => text(arguments, name).map(Some),
    }
}
