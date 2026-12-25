//! The set-up commands: abbots, schedules, links, flows, views, cloud and log.

pub(super) mod check;

use crate::{exit, load, reply, usage};
use priory_core::{listing, risk, state};
use priory_factory::{factory, rules};
use priory_intake::intake;
use priory_runtime::runtime;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The factory in `dir`, and the files of the kit checkout `kit` when given, once both load and
/// check with no problems.
pub(crate) fn load_with_kit(
    dir: &Path,
    kit: Option<&Path>,
) -> Option<(factory::Factory, Option<factory::KitFiles>)> {
    let Some(kit) = kit else {
        return load(dir).map(|factory| (factory, None));
    };
    rules::validated_with_kit(dir, kit)
        .inspect_err(|problems| {
            for problem in problems {
                eprintln!("{problem}");
            }
        })
        .ok()
        .map(|(factory, files)| (factory, Some(files)))
}

/// Removes `flag` and the value after it from `args`: none without the flag, an error when it has
/// no value or comes twice.
pub(crate) fn take_value(args: &mut Vec<OsString>, flag: &str) -> Result<Option<OsString>, ()> {
    let Some(at) = args.iter().position(|arg| arg == flag) else {
        return Ok(None);
    };
    if at + 1 >= args.len() {
        return Err(());
    }
    let value = args.remove(at + 1);
    args.remove(at);
    if args.iter().any(|arg| arg == flag) {
        return Err(());
    }
    Ok(Some(value))
}

/// Lists each abbot with its items and automations: `priory abbots [DIR] [--json]`.
pub(crate) fn abbots(mut args: Vec<String>) -> ExitCode {
    let json = args
        .iter()
        .position(|arg| arg == "--json")
        .map(|at| args.remove(at));
    let dir = match &args[..] {
        [] => factory::folder(None),
        [dir] if !dir.starts_with("--") => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let shown = intake::now().and_then(|now| {
        let db = state::open()?;
        let home = runtime::home();
        let abbots = priory_core::abbots::Abbots::of(&factory);
        let value = abbots
            .list(&db, &home, now)
            .map_err(|error| error.to_string())?;
        match json {
            Some(_) => state::emit(&value.to_string()),
            None => {
                let mut rows = value["abbots"].clone();
                for row in rows.as_array_mut().into_iter().flatten() {
                    let triggers: Vec<String> = row["automations"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|automation| match automation["next"].as_str() {
                            Some(next) => format!(
                                "{} ({next})",
                                automation["trigger"].as_str().unwrap_or_default()
                            ),
                            None => automation["trigger"]
                                .as_str()
                                .unwrap_or_default()
                                .to_owned(),
                        })
                        .collect();
                    row["automations"] = serde_json::json!(triggers.join(", "));
                    row["closed"] = row["closed_count"].clone();
                    let spend = &row["spend"];
                    let dollars =
                        |value: &serde_json::Value| value.as_f64().map(|v| format!("${v:.2}"));
                    let spent = match (dollars(&spend["today"]), dollars(&spend["day"])) {
                        (Some(today), Some(day)) => format!("{today} of {day}"),
                        (Some(today), None) => today,
                        _ => "-".to_owned(),
                    };
                    row["spend"] = serde_json::json!(spent);
                }
                listing::print(
                    &[
                        "id",
                        "name",
                        "lane",
                        "state",
                        "spend",
                        "needs",
                        "closed",
                        "automations",
                    ],
                    &rows,
                );
                let unpriced = value["abbots"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|abbot| abbot["spend"]["unpriced"] == true);
                if unpriced {
                    state::emit(&format!("caps: {}", priory_core::abbots::UNPRICED));
                }
            }
        }
        Ok(())
    });
    exit("abbots", shown)
}

/// Lists each schedule trigger with its next firing: `priory schedules [DIR] [--json]`.
pub(crate) fn schedules(mut args: Vec<String>) -> ExitCode {
    let json = args
        .iter()
        .position(|arg| arg == "--json")
        .map(|at| args.remove(at));
    let dir = match &args[..] {
        [] => factory::folder(None),
        [dir] if !dir.starts_with("--") => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let shown = intake::now().and_then(|now| {
        let db = state::open()?;
        let schedules = listing::schedule_triggers(&factory);
        let value = listing::revised(&db, "schedules", |db| {
            listing::schedules(db, &schedules, now).map(Some)
        })
        .map_err(|error| error.to_string())?
        .expect("a listing always reads");
        match json {
            Some(_) => state::emit(&value.to_string()),
            None => listing::print(
                &[
                    "trigger",
                    "next",
                    "last",
                    "last_outcome",
                    "key",
                    "task",
                    "workflow",
                ],
                &value["schedules"],
            ),
        }
        Ok(())
    });
    exit("schedules", shown)
}

/// The factory's links, as `GET /api/links` serves them: `priory links [DIR] [--json]`.
pub(crate) fn links(mut args: Vec<String>) -> ExitCode {
    let json = args
        .iter()
        .position(|arg| arg == "--json")
        .map(|at| args.remove(at));
    let dir = match &args[..] {
        [] => factory::folder(None),
        [dir] if !dir.starts_with("--") => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let links = listing::links(&factory);
    match json {
        Some(_) => println!("{links}"),
        None => listing::print(&["pattern", "url"], &links["links"]),
    }
    ExitCode::SUCCESS
}

/// Prints what `GET /api/flows` serves: `priory flows [DIR] --json`. `priory check --explain`
/// prints the same facts as text.
pub(crate) fn flows(args: Vec<String>) -> ExitCode {
    let mut args: Vec<OsString> = args.into_iter().map(OsString::from).collect();
    let Some(at) = args.iter().position(|arg| arg == "--json") else {
        return usage();
    };
    args.remove(at);
    let kit = match take_value(&mut args, "--kit") {
        Ok(kit) => kit.map(PathBuf::from),
        Err(()) => return usage(),
    };
    let dir = match &args[..] {
        [] => factory::folder(None),
        [dir] if !dir.to_string_lossy().starts_with("--") => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some((factory, files)) = load_with_kit(&dir, kit.as_deref()) else {
        return ExitCode::FAILURE;
    };
    let loaded = kit.as_deref().zip(files.as_ref());
    let mut flows = listing::flows(&factory, loaded);
    listing::with_risk_estimates(&mut flows, history(&factory).as_ref());
    println!("{flows}");
    ExitCode::SUCCESS
}

/// Each irreversible step's trials, when `PRIORY_DB` names a state file this priory reads.
pub(crate) fn history(factory: &factory::Factory) -> Option<risk::Risk> {
    let db = state::read_only().ok()?;
    intake::now()
        .and_then(|now| risk::recent(&db, &risk::Gates::of(factory), now))
        .inspect_err(|error| eprintln!("warning: no history from the state: {error}"))
        .ok()
}

/// Prints the resolved views as `GET /api/views` serves them: `priory views [DIR] --json`.
pub(crate) fn views(mut args: Vec<String>) -> ExitCode {
    let Some(at) = args.iter().position(|arg| arg == "--json") else {
        return usage();
    };
    args.remove(at);
    let dir = match &args[..] {
        [] => factory::folder(None),
        [dir] if !dir.starts_with("--") => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    println!("{}", listing::views(&factory));
    ExitCode::SUCCESS
}

/// `priory cloud setup-script [DIR] [--agent NAME]`: prints the setup script a person pastes into a
/// cloud environment, so a cloud run gets the instructions and skills a local run gets.
pub(crate) fn cloud(args: Vec<String>) -> ExitCode {
    let (dir, agent) = match &args[..] {
        [verb] if verb == "setup-script" => (None, None),
        [verb, dir] if verb == "setup-script" => (Some(dir.as_str()), None),
        [verb, flag, name] if verb == "setup-script" && flag == "--agent" => (None, Some(name)),
        [verb, dir, flag, name] if verb == "setup-script" && flag == "--agent" => {
            (Some(dir.as_str()), Some(name))
        }
        _ => return usage(),
    };
    let Some(factory) = load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let script = state::open().and_then(|db| {
        priory_core::cloud::setup_script(&db, &factory, &runtime::home(), agent.map(String::as_str))
    });
    match script {
        Ok(script) => {
            print!("{script}");
            ExitCode::SUCCESS
        }
        Err(error) => exit("cloud setup-script", Err(error)),
    }
}

pub(crate) fn log(args: Vec<String>) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match &args[..] {
        ["intake-role", role] => reply(
            "log intake-role",
            priory_intake::log::sql::intake_role(role),
        ),
        ["gateway-role", role] => reply(
            "log gateway-role",
            priory_intake::log::sql::gateway_role(role),
        ),
        ["compact-role", role] => reply(
            "log compact-role",
            priory_intake::log::sql::compact_role(role),
        ),
        ["compact", rest @ ..] => {
            let dry_run = rest.last() == Some(&"--dry-run");
            let dir = match &rest[..rest.len() - usize::from(dry_run)] {
                [] => None,
                [dir] if !dir.starts_with('-') => Some(*dir),
                _ => return usage(),
            };
            let Some(factory) = load(&factory::folder(dir)) else {
                return ExitCode::FAILURE;
            };
            reply(
                "log compact",
                priory_core::compact::compact(&factory, dry_run),
            )
        }
        ["retire", rest @ ..] => {
            let (rest, output) = match rest {
                [rest @ .., "--output", output] => (rest, Some(*output)),
                rest => (rest, None),
            };
            let (dir, consumer) = match rest {
                [consumer] if !consumer.starts_with('-') => (None, *consumer),
                [dir, consumer] if !consumer.starts_with('-') => (Some(*dir), *consumer),
                _ => return usage(),
            };
            let Some(factory) = load(&factory::folder(dir)) else {
                return ExitCode::FAILURE;
            };
            reply(
                "log retire",
                priory_core::compact::retire(&factory, &runtime::home(), consumer, output),
            )
        }
        ["copy", rest @ ..] => {
            let dry_run = rest.last() == Some(&"--dry-run");
            let rest = &rest[..rest.len() - usize::from(dry_run)];
            let (dir, from) = match rest {
                ["--from", "herdr-bus", from] => (None, from),
                [dir, "--from", "herdr-bus", from] => (Some(*dir), from),
                _ => return usage(),
            };
            let Some(factory) = load(&factory::folder(dir)) else {
                return ExitCode::FAILURE;
            };
            reply(
                "log copy",
                priory_intake::log::copy(factory.log(), Path::new(from), dry_run)
                    .map_err(|error| error.to_string()),
            )
        }
        _ => usage(),
    }
}
