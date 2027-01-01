//! `priory abbot`: says a person's message to an abbot, and retires or resumes it.

use priory_core::{runners, sections, state};
use priory_factory::factory::{self, Factory};
use priory_intake::abbot::{self, About};
use std::process::ExitCode;

/// Runs `priory abbot [DIR] say ID TEXT [--about REPORT]`, `priory abbot [DIR] retire ID` or
/// `priory abbot [DIR] resume ID` with the arguments after `abbot`.
pub(crate) fn run(args: Vec<String>) -> ExitCode {
    let (dir, rest) = match args.split_first() {
        Some((first, rest)) if !["say", "retire", "resume"].contains(&first.as_str()) => {
            (Some(first.as_str()), rest)
        }
        _ => (None, &args[..]),
    };
    let (verb, id, text, about) = match rest {
        [verb, id, text] if verb == "say" => (verb, id, Some(text), None),
        [verb, id, text, flag, report] if verb == "say" && flag == "--about" => {
            (verb, id, Some(text), Some(report))
        }
        [verb, id, flag, report, text] if verb == "say" && flag == "--about" => {
            (verb, id, Some(text), Some(report))
        }
        [verb, id] if verb == "retire" || verb == "resume" => (verb, id, None, None),
        _ => return super::usage(),
    };
    let Some(factory) = super::load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let done = match text {
        Some(text) => about
            .map(|report| resolved(&factory, id, report))
            .transpose()
            .and_then(|about| abbot::say(&factory, id, text, about.as_ref()))
            .map(|said| said.line),
        None => abbot::set(&factory, id, verb == "retire"),
    };
    super::reply(&format!("abbot {verb}"), done)
}

/// The report `report` names for a message to abbot `id`, from the state file, or why it is refused.
fn resolved(factory: &Factory, id: &str, report: &str) -> Result<About, String> {
    let owned = factory
        .abbots
        .get(id)
        .map_or_else(Vec::new, |abbot| abbot.value.triggers.clone());
    let db = state::open()?;
    let me = runners::me(&db).map_err(|error| error.to_string())?;
    sections::about::resolve(&db, me.as_deref(), (id, &owned), report)
        .map_err(|error| error.to_string())?
}
