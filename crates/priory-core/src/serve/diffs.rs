//! `GET /api/tasks/{id}/files` and `GET /api/tasks/{id}/diff`: a task's diff, read from its
//! clone (`crate::diff`). Another runner's diff never crosses the log. The same reads under
//! `/api/pulls/{owner}/{name}/{number}/` answer for a pull request no task holds, through `answer`.

use super::decode;
use crate::{diff, runners};
use priory_runtime::http::Reply;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::Path;

/// The reply to `GET /api/tasks/{task}/{read}?{query}`, or `None` when `read` is not a diff read.
pub(super) fn read(
    db: &Connection,
    home: &Path,
    task: &str,
    read: &str,
    query: &str,
) -> Option<Reply> {
    let takes = takes(read)?;
    // A task by its key, or as `<runner>:<key>`, reads as the task page does.
    let named = decode(task).map(|named| runners::named(db, &named));
    let id = match named {
        Some(Ok(Some(runners::Named::Local(id)))) => id,
        Some(Err(error)) => return Some(Reply::error(500, &error.to_string())),
        _ => return Some(elsewhere(task)),
    };
    let asked = match asked(query, takes) {
        Ok(asked) => asked,
        Err(refused) => return Some(Reply::error(400, &refused)),
    };
    let at = match diff::locate(db, home, id) {
        Ok(Some(at)) => at,
        Ok(None) => return Some(Reply::error(404, "no such task")),
        Err(error) => return Some(Reply::error(500, &error.to_string())),
    };
    Some(answer(at, read, &asked))
}

/// The parameters diff read `read` takes, or none when it is not a diff read.
pub(super) fn takes(read: &str) -> Option<&'static [&'static str]> {
    match read {
        "files" => Some(&["base", "head"]),
        "diff" => Some(&["path", "base", "head", "from"]),
        _ => None,
    }
}

/// The reply to diff read `read`, `files` or `diff`, of the diff at `at`, a task's or a pull
/// request's.
pub(super) fn answer(
    at: Result<diff::Located, diff::Missing>,
    read: &str,
    asked: &BTreeMap<String, String>,
) -> Reply {
    let given = |name: &str| asked.get(name).map(String::as_str);
    let shown = match read {
        "files" => diff::files(at, given("base"), given("head")),
        _ => {
            let (Some(path), Some(base), Some(head)) =
                (given("path"), given("base"), given("head"))
            else {
                return Reply::error(400, "diff takes path, base and head, and from");
            };
            let Ok(from) = given("from").unwrap_or("0").parse() else {
                return Reply::error(400, "from is a line number counted from 0");
            };
            diff::hunks(
                at,
                &diff::Asked {
                    path,
                    base,
                    head,
                    from,
                },
            )
        }
    };
    match shown {
        Ok(shown) => Reply::json(200, shown.to_string()),
        Err((status, why)) => Reply::error(status, &why),
    }
}

/// The refusal for a task named `<runner>:<key>`: its diff stays on its runner.
fn elsewhere(task: &str) -> Reply {
    match decode(task)
        .as_deref()
        .and_then(|named| named.split_once(':'))
    {
        Some((runner, _)) => Reply::error(
            404,
            &format!("the diff stays on runner {runner}: open the task in that runner's web view"),
        ),
        None => Reply::error(404, "no such task"),
    }
}

/// The query's values by name, each named once and among `takes`.
pub(super) fn asked(query: &str, takes: &[&str]) -> Result<BTreeMap<String, String>, String> {
    let mut asked = BTreeMap::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        if !takes.contains(&name) {
            return Err(format!("this read takes {}", takes.join(", ")));
        }
        let Some(value) = decode(value) else {
            return Err(format!("{name} is not percent-encoded UTF-8"));
        };
        if asked.insert(name.to_owned(), value).is_some() {
            return Err(format!("{name} is named twice"));
        }
    }
    Ok(asked)
}
