//! Taking a run's keyboard, typing in it and giving it back.

use super::{line, new_secret, send};
use crate::{keyboard, state};
use priory_runtime::http::{Reply, Request};
use rusqlite::Connection;
use std::path::Path;

pub(super) const NOT_TYPING: &str =
    "[serve] terminal is not \"type\", so no one takes a run's keyboard";

/// A path that types into a run's pane, served only under `[serve] terminal = "type"`.
#[derive(Clone, Copy)]
pub(super) enum Typing {
    Take,
    Return,
    Keys,
}

impl Typing {
    pub(super) fn of(path: &str) -> Option<(&str, Typing)> {
        let (run, rest) = path.strip_prefix("/api/runs/")?.split_once('/')?;
        let typing = match rest {
            "keyboard" => Typing::Take,
            "keyboard/return" => Typing::Return,
            "keys" => Typing::Keys,
            _ => return None,
        };
        Some((run, typing))
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TakeBody {
    /// Sent by an older page, and not checked.
    #[serde(default)]
    #[allow(dead_code)]
    revision: Option<i64>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReturnBody {
    secret: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct KeysBody {
    secret: String,
    request: String,
    text: Option<String>,
    key: Option<String>,
}

/// Takes or gives back run `run`'s keyboard, or sends it keys, through the daemon. The page's
/// secret is made and hashed here, so the daemon, its socket and the state only see the hash.
pub(super) fn type_in(
    db: &Connection,
    home: &Path,
    request: &Request,
    run: &str,
    typing: Typing,
) -> Reply {
    let Ok(run) = run.parse::<i64>() else {
        return Reply::error(404, "no such path");
    };
    let bad = |error: serde_json::Error| Reply::error(400, &error.to_string());
    let mut secret = None;
    let line = match typing {
        Typing::Take => {
            if let Err(error) = serde_json::from_slice::<TakeBody>(request.body) {
                return bad(error);
            }
            let made = match new_secret() {
                Ok(made) => made,
                Err(error) => return Reply::error(500, &error),
            };
            let label = request
                .header("user-agent")
                .map(|agent| String::from_utf8_lossy(agent).into_owned())
                .unwrap_or_default();
            let mut end = label.len().min(64);
            while !label.is_char_boundary(end) {
                end -= 1;
            }
            let take = keyboard::Take {
                run,
                label: label[..end].to_owned(),
                hash: keyboard::hash(&made),
            };
            secret = Some(made);
            line(&keyboard::TakeLine { keyboard: take })
        }
        Typing::Return => {
            let body: ReturnBody = match serde_json::from_slice(request.body) {
                Ok(body) => body,
                Err(error) => return bad(error),
            };
            let held = keyboard::Held {
                run,
                hash: keyboard::hash(&body.secret),
            };
            line(&keyboard::ReturnLine {
                keyboard_return: held,
            })
        }
        Typing::Keys => {
            let body: KeysBody = match serde_json::from_slice(request.body) {
                Ok(body) => body,
                Err(error) => return bad(error),
            };
            let input = match (body.text, body.key) {
                (Some(text), None) => keyboard::Input::Text(text),
                (None, Some(key)) => keyboard::Input::Key(key),
                _ => return Reply::error(400, "send one of text and key"),
            };
            if let Err(refused) =
                keyboard::check(&input).and_then(|()| keyboard::check_request(&body.request))
            {
                return Reply::error(400, &refused);
            }
            let keys = keyboard::Keys {
                run,
                hash: keyboard::hash(&body.secret),
                request: body.request,
                input,
            };
            line(&keyboard::KeysLine { keys })
        }
    };
    let reply = match send(home, &line) {
        Ok(reply) => reply,
        Err(reply) => return reply,
    };
    match serde_json::from_str::<Result<String, String>>(&reply) {
        Ok(Ok(done)) => match (typing, secret) {
            (Typing::Take, Some(secret)) => {
                let mut grant: serde_json::Value = serde_json::from_str(&done).unwrap_or_default();
                grant["secret"] = serde_json::json!(secret);
                Reply::json(200, grant.to_string())
            }
            (Typing::Keys, _) => Reply::json(200, done),
            _ => Reply::json(200, serde_json::json!({ "ok": done }).to_string()),
        },
        Ok(Err(refused)) => match state::live_run(db, &state::Attach::Run(run)) {
            Err(_) => Reply::error(404, &refused),
            Ok(_) => Reply::error(403, &refused),
        },
        Err(error) => Reply::error(500, &format!("unreadable reply {reply:?}: {error}")),
    }
}
