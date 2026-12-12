//! `priory claim [DIR] KEY [--for DURATION] [--by NAME]`, `priory claim --release [DIR] KEY`, and
//! the plugin's `SessionEnd` hook, which releases the claims its session made.

use priory_core::{person_claims, state};
use priory_factory::factory;
use priory_runtime::runtime;
use serde_json::{Value, json};
use std::process::ExitCode;

/// Runs `priory claim` with the arguments after the verb.
pub(crate) fn run(args: Vec<String>) -> ExitCode {
    let (mut span, mut by, mut release, mut rest) = (None, None, false, Vec::new());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--release" if !release => {
                release = true;
                continue;
            }
            "--for" => &mut span,
            "--by" => &mut by,
            _ if !arg.starts_with('-') => {
                rest.push(arg);
                continue;
            }
            _ => return super::usage(),
        };
        match args.next() {
            Some(value) if slot.is_none() => *slot = Some(value),
            _ => return super::usage(),
        }
    }
    let (dir, key) = match &rest[..] {
        [key] => (None, key.as_str()),
        [dir, key] => (Some(dir.as_str()), key.as_str()),
        _ => return super::usage(),
    };
    if release && span.is_some() {
        return super::usage();
    }
    let Some(factory) = super::load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let by = by.unwrap_or_else(|| {
        std::env::var("USER")
            .ok()
            .filter(|user| !user.is_empty())
            .unwrap_or_else(|| "a person".to_owned())
    });
    let done = state::read_only().and_then(|db| match release {
        true => person_claims::release(&factory, &db, key, &by),
        false => person_claims::claim(
            &factory,
            &db,
            key,
            &by,
            person_claims::until(span.as_deref())?,
        ),
    });
    super::reply("claim", done)
}

/// `priory hook SessionEnd --outside`: tells the daemon the session ended, so it releases the
/// claims the session made. It prints nothing and exits 0, also without a daemon: the claims then
/// lapse at their time. In a run, where `PRIORY_SESSION` is set, it does nothing.
pub(crate) fn session_ended() -> ExitCode {
    if std::env::var_os("PRIORY_SESSION").is_some() {
        return ExitCode::SUCCESS;
    }
    let input: Value = serde_json::from_reader(std::io::stdin()).unwrap_or_default();
    let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    // Named as `mcp::claim_session` names the server's, with the hook's input for a missing id.
    let claude = set("CLAUDE_CODE_SESSION_ID").or_else(|| {
        input["session_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    });
    let session = match (set("HC_TERMINAL_ID"), claude) {
        (Some(terminal), Some(claude)) => Some(format!("{terminal} {claude}")),
        (terminal, claude) => terminal.or(claude),
    };
    let line = json!({ "outside": {
        "tool": "session_ended",
        "session": session,
        "arguments": {},
    } });
    let _ = runtime::call_for_run(&runtime::home(), &line.to_string(), runtime::REPLY);
    ExitCode::SUCCESS
}
