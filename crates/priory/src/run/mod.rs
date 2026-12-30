//! The run commands: the daemon, starting tasks and steering them. `relate` and `subscribe` live here.

pub(super) mod control;
pub(super) mod daemon;
pub(super) mod requests;

use crate::{exit, usage};
use priory_core::{relate, state, subscribe};
use std::process::ExitCode;

/// `priory subscribe` or `priory unsubscribe`: starts or ends `task`'s subscription to `resource`.
/// `expected` refuses a subscribe once the state moved past that revision.
pub(crate) fn subscription(
    verb: &str,
    task: &str,
    resource: &str,
    expected: Option<i64>,
) -> ExitCode {
    let Ok(task) = task.parse() else {
        return usage();
    };
    let Some(resource) = subscribe::resource(resource) else {
        eprintln!(
            "priory {verb}: `{resource}` is not a resource: name github:owner/name#7, linear:ENG-7 or slack:C0123:1763500000.000100"
        );
        return ExitCode::from(2);
    };
    let done = state::open().and_then(|mut db| {
        let done = match verb {
            "subscribe" => subscribe::subscribe(&mut db, task, &resource, expected),
            _ => subscribe::unsubscribe(&mut db, task, &resource),
        };
        done.map_err(|error| error.to_string())?
            .map(|text| println!("{text}"))
    });
    exit(verb, done)
}

/// `priory relate TASK KIND OTHER [--remove]`: records or removes how two tasks relate.
pub(crate) fn relate(mut args: Vec<String>) -> ExitCode {
    let remove = args.iter().position(|arg| arg == "--remove");
    if let Some(at) = remove {
        args.remove(at);
    }
    let [task, kind, other] = &args[..] else {
        return usage();
    };
    let (Ok(task), Ok(other)) = (task.parse(), other.parse()) else {
        return usage();
    };
    let by = std::env::var("USER").unwrap_or_else(|_| "person".to_owned());
    let done = state::open().and_then(|mut db| {
        let done = match remove {
            Some(_) => relate::unrelate(&mut db, task, kind, other),
            None => relate::relate(&mut db, task, kind, other, &by),
        };
        done.map_err(|error| error.to_string())?
            .map(|text| println!("{text}"))
    });
    exit("relate", done)
}

/// `priory preview TASK [--stop]`: asks the daemon to start or stop the task's preview.
pub(crate) fn preview(args: Vec<String>) -> ExitCode {
    let (task, stop) = match &args[..] {
        [task] => (task, false),
        [task, flag] if flag == "--stop" => (task, true),
        _ => return usage(),
    };
    let Ok(task) = task.parse::<i64>() else {
        return usage();
    };
    let mut asked = serde_json::json!({ "task": task });
    if stop {
        asked["stop"] = serde_json::json!(true);
    }
    let line = serde_json::json!({ "preview": asked }).to_string();
    let reply = priory_runtime::runtime::call_through_restart(
        &priory_runtime::runtime::home(),
        &line,
        priory_runtime::runtime::REPLY,
    )
    .and_then(|reply| {
        serde_json::from_str::<Result<String, String>>(&reply)
            .map_err(|error| format!("unreadable reply {reply:?}: {error}"))?
    });
    let started = match reply {
        Ok(text) if stop => Ok(text),
        Ok(text) => started(task).map(|()| text),
        Err(error) => Err(error),
    };
    crate::reply("preview", started)
}

/// How long `priory preview` waits for the app to answer: longer than the daemon gives it.
const STARTS: std::time::Duration = std::time::Duration::from_secs(90);

/// Waits until the app of `task`'s newest preview answers on its port, or says why it stopped.
fn started(task: i64) -> Result<(), String> {
    use priory_core::preview::Newest;
    let deadline = std::time::Instant::now() + STARTS;
    loop {
        let db = state::open()?;
        let newest = priory_core::preview::newest(&db, task).map_err(|error| error.to_string())?;
        match newest {
            Some(Newest::Answered) => return Ok(()),
            Some(Newest::Stopped(reason)) => {
                return Err(format!(
                    "task {task}'s preview did not start: {}",
                    reason.unwrap_or_else(|| "it was stopped".to_owned())
                ));
            }
            _ if std::time::Instant::now() > deadline => {
                return Err(format!(
                    "task {task}'s app has not answered after {} seconds: run `priory preview {task}` again",
                    STARTS.as_secs()
                ));
            }
            _ => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
}
