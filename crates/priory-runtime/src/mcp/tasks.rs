//! The outside `ask` as an MCP task. The daemon keeps each task, so a task outlives this server
//! and the daemon's own restarts; the server passes `tasks/get` and `tasks/cancel` on to it.

use super::revision::CAPABILITIES;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;

/// The tasks extension, which a client declares on each request that may become a task.
pub const EXTENSION: &str = "io.modelcontextprotocol/tasks";

/// What the daemon answers a poll of a task this session does not own, or that does not exist.
pub const UNKNOWN: &str = "Failed to retrieve task: Task not found";

/// How often a client should poll, in milliseconds: a person answering on a phone does not notice.
pub const POLL_MS: u64 = 10_000;

/// Whether the request with `params` declares the tasks extension.
pub fn declares(params: &Value) -> bool {
    params["_meta"][CAPABILITIES]["extensions"]
        .get(EXTENSION)
        .is_some_and(Value::is_object)
}

/// The session that owns a task: its Claude session, which a resume keeps in any terminal, else
/// the hc terminal the server names.
pub fn owner(session: Option<&str>) -> Option<String> {
    std::env::var("CLAUDE_CODE_SESSION_ID")
        .ok()
        .filter(|id| !id.is_empty())
        .or_else(|| session.map(str::to_owned))
}

/// The socket line of `method`'s call on `params`, for the session `owner`.
pub(super) fn line(method: &str, params: &Value, session: Option<&str>, owner: &str) -> Value {
    let tool = match method {
        "tasks/get" => "task_get",
        _ => "task_cancel",
    };
    json!({ "outside": {
        "tool": tool,
        "session": session,
        "task": owner,
        "arguments": { "taskId": params["taskId"] },
    } })
}

/// The JSON-RPC result of the daemon's `reply` to a poll or a cancel.
pub(super) fn result(reply: Result<String, String>) -> Result<Value, (i64, String)> {
    match reply {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|error| (-32603, format!("unreadable task {text:?}: {error}"))),
        Err(message) if message == UNKNOWN => Err((-32602, message)),
        Err(message) => Err((-32603, message)),
    }
}

/// Why a poll the daemon did not answer still says `working`.
pub const NOT_ANSWERING: &str = "Priory is not answering. This session goes on following the ask, and gets the answer once the daemon is back.";

/// The tasks this server last read from the daemon, by id, so a poll the daemon does not answer
/// keeps the session following instead of failing the task.
#[derive(Default)]
pub(super) struct Seen(RefCell<HashMap<String, Value>>);

impl Seen {
    /// Answers the poll of `id` from the daemon's `reply`. An unknown task stays an error; any other
    /// failure, such as a stopped daemon or a slow migration, is the last state seen, `working`.
    pub(super) fn poll(
        &self,
        id: &str,
        reply: Result<String, String>,
    ) -> Result<Value, (i64, String)> {
        match result(reply) {
            Ok(task) => {
                self.keep(&task);
                Ok(task)
            }
            Err((-32602, message)) => Err((-32602, message)),
            Err(_) => Ok(self.waiting(id)),
        }
    }

    pub(super) fn keep(&self, task: &Value) {
        if let Some(id) = task["taskId"].as_str() {
            self.0.borrow_mut().insert(id.to_owned(), task.clone());
        }
    }

    /// The task `id` as last seen, still `working`. A server that restarted has seen nothing, so
    /// it says `working` from now on: that promises no answer, and the daemon's next reply corrects
    /// it, with `-32602` for an id it does not know.
    fn waiting(&self, id: &str) -> Value {
        let now = jiff::Timestamp::now()
            .strftime("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        let mut task = self.0.borrow().get(id).cloned().unwrap_or_else(
            || json!({ "taskId": id, "createdAt": now, "lastUpdatedAt": now, "ttlMs": null }),
        );
        if let Some(task) = task.as_object_mut() {
            task.remove("result");
            task.remove("resultType");
        }
        task["status"] = json!("working");
        task["statusMessage"] = json!(NOT_ANSWERING);
        task["pollIntervalMs"] = json!(POLL_MS);
        task
    }
}

/// The `tools/call` result of the daemon's `reply` to an ask asked as a task: the task, or the
/// plain reply of a daemon that made none.
pub(super) fn created(reply: Result<String, String>) -> Value {
    if let Ok(text) = &reply
        && let Ok(mut task) = serde_json::from_str::<Value>(text)
        && task["taskId"].is_string()
    {
        task["resultType"] = json!("task");
        return task;
    }
    super::content(reply)
}
