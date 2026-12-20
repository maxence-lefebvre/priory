//! `priory abbot`: says a person's message to an abbot, and retires or resumes it.

use priory_factory::factory;
use priory_intake::abbot;
use std::process::ExitCode;

/// Runs `priory abbot [DIR] say ID TEXT`, `priory abbot [DIR] retire ID` or
/// `priory abbot [DIR] resume ID` with the arguments after `abbot`.
pub(crate) fn run(args: Vec<String>) -> ExitCode {
    let (dir, rest) = match args.split_first() {
        Some((first, rest)) if !["say", "retire", "resume"].contains(&first.as_str()) => {
            (Some(first.as_str()), rest)
        }
        _ => (None, &args[..]),
    };
    let (verb, id, text) = match rest {
        [verb, id, text] if verb == "say" => (verb, id, Some(text)),
        [verb, id] if verb == "retire" || verb == "resume" => (verb, id, None),
        _ => return super::usage(),
    };
    let Some(factory) = super::load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let done = match text {
        Some(text) => abbot::say(&factory, id, text).map(|said| said.line),
        None => abbot::set(&factory, id, verb == "retire"),
    };
    super::reply(&format!("abbot {verb}"), done)
}
