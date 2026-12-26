//! The outside `ask` as an MCP task. The daemon keeps each task, so a task outlives this server
//! and the daemon's own restarts; the server passes `tasks/get` and `tasks/cancel` on to it.

use super::revision::CAPABILITIES;
use serde_json::{Value, json};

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
