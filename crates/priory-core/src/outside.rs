//! The tool calls of `priory mcp --outside`, from a session Priory did not start. They read the
//! desk, the asks and a task, store an ask, add a task, claim a key, and answer or dismiss an ask a
//! lead could answer, recorded as the session's decision.

use crate::trace::{self, Trace};
use crate::{listing, tools};
use priory_factory::factory::Factory;
use priory_factory::outside::OutsideTool;
use rusqlite::{Connection, TransactionBehavior};
use serde_json::{Value, json};

mod tasks;

/// The socket's line: `{"outside": {"tool": ..., "session": ..., "arguments": ...}}`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub outside: Call,
}

/// One call. `session` is the asking session's hc terminal, then its Claude session, when it has
/// one: the server's environment names it, never the tool's arguments.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub tool: String,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub arguments: Value,
    /// The session that follows an ask as an MCP task, or reads or cancels its task. The server
    /// names it, from its environment, only when the client declared the tasks extension.
    #[serde(default)]
    pub task: Option<String>,
    /// The server's working folder, which an ask's plans must lie beneath. The server names it
    /// from its process, never from the tool's arguments.
    #[serde(default)]
    pub folder: Option<String>,
}

/// What a task added by a session with no hc terminal names as the session that added it.
pub const ANONYMOUS: &str = "outside";

/// The `add` tool's arguments.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AddArguments {
    text: String,
    #[serde(default)]
    workflow: Option<String>,
    #[serde(default)]
    band: Option<String>,
    #[serde(default)]
    lane: Option<String>,
    #[serde(default)]
    repo: Option<String>,
    /// The ask whose approved plan the task carries over: its number, `RUNNER:ID` or an outside
    /// ask's name.
    #[serde(default, rename = "approvedBy")]
    approved_by: Option<Value>,
}

/// The quick request the `add` tool asks for, naming the session that added it.
pub fn request(call: &Call) -> Result<priory_intake::request::Add, String> {
    let arguments = match &call.arguments {
        Value::Null => json!({}),
        arguments => arguments.clone(),
    };
    let added: AddArguments = serde_json::from_value(arguments).map_err(|error| {
        format!(
            "add takes text, and optionally workflow, band, lane and repo, all strings, and approvedBy: {error}"
        )
    })?;
    let approved_named = match &added.approved_by {
        None | Some(Value::Null) => None,
        Some(Value::Number(ask)) => Some(ask.to_string()),
        Some(Value::String(named)) => Some(named.clone()),
        Some(_) => return Err("approvedBy is an ask's number or name".to_owned()),
    };
    Ok(priory_intake::request::Add {
        text: added.text,
        workflow: added.workflow,
        band: added.band,
        lane: added.lane,
        repo: added.repo,
        relates: Vec::new(),
        intervention: None,
        auto_answer: None,
        labels: Vec::new(),
        alongside: false,
        approved_by: None,
        approved_named,
        session: Some(call.session.clone().unwrap_or_else(|| ANONYMOUS.to_owned())),
    })
}

/// Why the daemon refuses `call`: its tool is one only a person calls, and `run` says why its
/// sender is a run's process. None for every other call, which `run` never reads.
pub fn refused(call: &Call, run: impl FnOnce() -> Option<String>) -> Option<String> {
    OutsideTool::parse(&call.tool)?.person()?;
    Some(refusal(&call.tool, &run()?))
}

/// The reply to a person's write `name` that a run sent, `why` saying what shows it is a run's.
pub fn refusal(name: &str, why: &str) -> String {
    format!(
        "{name}: only a person calls it, and this call comes from a run ({why}). Priory changed nothing."
    )
}

/// Answers a call of `desk`, `asks`, `task`, `ask` or `claim`, or a session's end.
pub fn apply(
    db: &mut Connection,
    call: &Call,
    tool: OutsideTool,
    factory: &Factory,
    home: &std::path::Path,
) -> rusqlite::Result<Result<String, String>> {
    let arguments = &call.arguments;
    match tool {
        OutsideTool::Desk => {
            let now = priory_runtime::clock::wall();
            Ok(Ok(listing::desk(db, home, false, now)?.to_string()))
        }
        OutsideTool::Asks => {
            let all = match &arguments["all"] {
                Value::Null => false,
                Value::Bool(all) => *all,
                _ => return Ok(Err("all must be true or false".to_owned())),
            };
            let mut listed = listing::asks(db, &[], &[])?;
            if let (false, Some(asks)) = (all, listed["asks"].as_array_mut()) {
                asks.retain(|ask| ask["state"] == "open");
            }
            Ok(Ok(listed.to_string()))
        }
        OutsideTool::Task => {
            let Some(id) = arguments["id"].as_i64() else {
                return Ok(Err("id must be a task's number".to_owned()));
            };
            Ok(match listing::task(db, id)? {
                Some(task) => Ok(task.to_string()),
                None => Err(format!("no task {id}")),
            })
        }
        OutsideTool::Ask => ask(db, call, factory),
        OutsideTool::Claim => crate::person_claims::tool(db, call.session.as_deref(), arguments),
        // The plugin's SessionEnd hook calls it; the MCP server never serves it.
        OutsideTool::SessionEnded => {
            crate::person_claims::session_ended(db, call.session.as_deref())
        }
        OutsideTool::TaskGet => tasks::get(db, call),
        OutsideTool::TaskCancel => tasks::cancel(db, call),
        // The daemon sends them to `request` and `decide`.
        OutsideTool::Add | OutsideTool::Answer | OutsideTool::Dismiss => {
            Ok(Err(format!("unknown tool {}", call.tool)))
        }
    }
}

/// Stores the ask as `priory ask` does, with the session the server named, and says whether its
/// answer will reach the session.
fn ask(
    db: &mut Connection,
    call: &Call,
    factory: &Factory,
) -> rusqlite::Result<Result<String, String>> {
    let Some(fields) = call.arguments.as_object() else {
        return Ok(Err("ask takes an object of fields".to_owned()));
    };
    let mut fields = fields.clone();
    let Some(Value::String(id)) = fields.remove("id") else {
        return Ok(Err("id must be a string, such as cache.ship".to_owned()));
    };
    fields.remove("session");
    if let Some(session) = &call.session {
        fields.insert("session".to_owned(), json!(session));
    }
    let folder = call.folder.as_deref().map(std::path::Path::new);
    let tools::Stored {
        ignored,
        unattached,
        unshown,
    } = match tools::ask_outside(
        db,
        &id,
        &Value::Object(fields),
        folder,
        &crate::evidence::secrets(factory),
    )? {
        Ok(stored) => stored,
        Err(refused) => return Ok(Err(refused)),
    };
    if let Some(owner) = &call.task {
        let ask = db.query_row("SELECT id FROM asks WHERE name = ?1", [&id], |row| {
            row.get(0)
        })?;
        return Ok(Ok(tasks::create(db, ask, owner)?));
    }
    let reach = match (factory.deliver(), &call.session) {
        (Some(_), Some(session)) if session.contains(' ') => {
            "the answer will arrive as a message".to_owned()
        }
        (Some(_), Some(_)) => {
            "the answer will be typed into this terminal while it stays open; once it closes, read the answer with asks".to_owned()
        }
        _ => "no delivery is set up for this session, so read the answer with asks".to_owned(),
    };
    let ignored = ignored
        .iter()
        .map(|field| format!("; ignored unknown field {field}"))
        .collect::<String>();
    let hint = unattached
        .map(|path| tools::plan_hint(&path, "the plans field"))
        .unwrap_or_default();
    let unshown = tools::unshown_hint(&unshown);
    Ok(Ok(format!(
        "stored as ask {id}; {reach}{ignored}{hint}{unshown}"
    )))
}

/// Answers a call of `answer` or `dismiss`: the session decides an ask a lead could answer, at the
/// revision it read, and Priory records the session as the decider. Any other ask is refused.
pub fn decide(
    db: &mut Connection,
    call: &Call,
    trace: &Trace,
    head: &dyn Fn(&std::path::Path, &str) -> Option<String>,
) -> rusqlite::Result<Result<String, String>> {
    let arguments = &call.arguments;
    let named = match &arguments["ask"] {
        Value::Number(number) => number.as_i64().map(|id| id.to_string()),
        Value::String(name) if !name.is_empty() => Some(name.clone()),
        _ => None,
    };
    let Some(named) = named else {
        return Ok(Err(
            "ask must be the ask's id or name, as asks lists it".to_owned()
        ));
    };
    let Some(revision) = arguments["revision"].as_i64() else {
        return Ok(Err(
            "revision must be the ask's revision, as asks lists it".to_owned()
        ));
    };
    let text = match (call.tool.as_str(), &arguments["answer"]) {
        ("dismiss", _) => None,
        (_, Value::String(text)) if !text.trim().is_empty() => Some(text.clone()),
        _ => return Ok(Err("answer must be an option or a line of text".to_owned())),
    };
    let id = match named.bytes().all(|byte| byte.is_ascii_digit()) {
        true => named
            .parse()
            .map_err(|_| format!("there is no ask {named}")),
        false => tools::ask_named(db, &named),
    };
    let id = match id {
        Ok(id) => id,
        Err(error) => return Ok(Err(error)),
    };
    let session = call.session.as_deref().unwrap_or(ANONYMOUS);
    let by = format!("{}{session}", tools::SESSION);
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Err(refused) = tools::still_open(&tx, id, revision)? {
        return Ok(Err(refused));
    }
    if let Some(why) = tools::outside_refusal(
        &tx,
        id,
        call.session.as_deref(),
        text.as_deref(),
        &trace.factory.workflows,
    )? {
        return Ok(Err(format!(
            "ask {named} waits for a person: {why}. A person answers it in the desk."
        )));
    }
    let decided = match &text {
        Some(text) => {
            let answer = tools::Answer {
                ask: id,
                text: text.clone(),
                revision,
                run: false,
                by,
                comments: Vec::new(),
            };
            tools::answer_in_tx(&tx, &answer, trace, head)?
        }
        None => {
            let dismiss = tools::Dismiss {
                dismiss: id,
                revision: Some(revision),
            };
            tools::dismiss_in_tx(&tx, &dismiss, trace.factory, Some(&by))?
        }
    };
    if decided.is_ok() {
        trace::session_decided(&tx, trace, id, revision, session, text.as_deref())?;
    }
    // A refused answer keeps its refusal on the ask, as a person's does.
    if decided.is_ok() || text.is_some() {
        tx.commit()?;
    }
    Ok(decided.map(|reply| {
        format!("{reply}; Priory records that session {session} decided it, not a person")
    }))
}
