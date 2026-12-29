//! The commands runs and the daemon call: ask, tldr and progress.

pub(super) mod gate;
pub(super) mod hook;
pub(super) mod journal;
pub(super) mod sandbox;

use crate::{exit, send, usage};
use priory_core::{progress, search, state, tools};
use priory_factory::{factory, rules};
use priory_runtime::runtime;
use serde_json::Value;
use std::process::ExitCode;

/// `args` without its `--link TITLE=URL` flags, and the links they name. None when a `--link`
/// has no value.
pub(crate) fn linked(args: &[String]) -> Option<(Vec<String>, Vec<String>)> {
    let (mut rest, mut links) = (Vec::new(), Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--link" => links.push(args.next()?.clone()),
            _ => rest.push(arg.clone()),
        }
    }
    Some((rest, links))
}

/// `args` without its `--plan FILE` flags, and those files in order.
pub(crate) fn planned(args: &[String]) -> Option<(Vec<String>, Vec<String>)> {
    let (mut rest, mut plans) = (Vec::new(), Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--plan" => plans.push(args.next()?.clone()),
            _ => rest.push(arg.clone()),
        }
    }
    Some((rest, plans))
}

/// `fields` with the `--link` flags `links` added after the links it lists.
pub(crate) fn with_links(
    mut fields: serde_json::Value,
    links: &[String],
) -> Result<serde_json::Value, String> {
    if links.is_empty() {
        return Ok(fields);
    }
    let mut all = match fields.get("links") {
        Some(serde_json::Value::Array(listed)) => listed.clone(),
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(_) => return Err("links must be a list of {title, url, kind}".to_owned()),
    };
    for link in links {
        all.push(priory_core::links::flag(link)?);
    }
    let Some(object) = fields.as_object_mut() else {
        return Err("the fields must be a JSON object".to_owned());
    };
    object.insert("links".to_owned(), all.into());
    Ok(fields)
}

/// The secrets of the factory `PRIORY_FACTORY` names, which the links of `value` may not hold.
/// None when it names no factory that loads, which `command` then says on stderr if `value`
/// carries links, since they go unchecked for secrets.
pub(crate) fn known_secrets(command: &str, value: &Value) -> Vec<priory_core::evidence::Secret> {
    let named = factory::named_folder(None);
    let loaded = named.as_deref().and_then(|dir| rules::validated(dir).ok());
    let linked = value["links"]
        .as_array()
        .is_some_and(|links| !links.is_empty());
    match (loaded, named) {
        (Some(factory), _) => priory_core::evidence::secrets(&factory),
        (None, named) => {
            if linked {
                let why = named.map_or_else(
                    || "PRIORY_FACTORY is unset".to_owned(),
                    |dir| format!("the factory at {} does not load", dir.display()),
                );
                eprintln!("priory {command}: {why}, so the links are checked against no secrets");
            }
            Vec::new()
        }
    }
}

/// Stores or revises an ask from a session Priory did not start, from Fleet's JSON shape, with the
/// `--plan` files `plans`, read beneath this command's folder.
pub(crate) fn ask(name: &str, fields: &str, links: &[String], plans: &[String]) -> ExitCode {
    let stored = serde_json::from_str(fields)
        .map_err(|error| format!("ask fields must be a JSON object: {error}"))
        .map(|mut fields: serde_json::Value| {
            if let (Some(fields), Some(session)) = (fields.as_object_mut(), asking_session()) {
                fields.entry("session").or_insert(session.into());
            }
            fields
        })
        .and_then(|fields| with_links(fields, links))
        .and_then(|fields| with_plans(fields, plans))
        .and_then(|fields| {
            let mut db = state::open()?;
            let folder = std::env::current_dir().ok();
            let secrets = known_secrets("ask", &fields);
            tools::ask_outside(&mut db, name, &fields, folder.as_deref(), &secrets)
                .map_err(|error| error.to_string())?
        })
        .map(|stored| {
            for field in stored.ignored {
                eprintln!("priory ask: ignored unknown field {field}");
            }
            if let Some(path) = stored.unattached {
                eprintln!(
                    "priory ask: the ask names {path} but attaches no plan, so the person cannot open it: pass --plan {path} to show it in the ask's Plan section"
                );
            }
            for line in stored.unshown {
                eprintln!("priory ask: {line}");
            }
            println!("{name}");
        });
    exit("ask", stored)
}

/// `fields` with the `--plan` files `plans` added after the plans it lists.
fn with_plans(mut fields: Value, plans: &[String]) -> Result<Value, String> {
    if plans.is_empty() {
        return Ok(fields);
    }
    let mut all = match fields.get("plans") {
        Some(Value::Array(listed)) => listed.clone(),
        None | Some(Value::Null) => Vec::new(),
        Some(_) => return Err("plans must be a list of file paths".to_owned()),
    };
    all.extend(plans.iter().map(|plan| Value::from(plan.as_str())));
    let Some(object) = fields.as_object_mut() else {
        return Err("the fields must be a JSON object".to_owned());
    };
    object.insert("plans".to_owned(), all.into());
    Ok(fields)
}

/// The hc terminal that runs `priory ask`, then the Claude session in it when there is one, so the
/// answer can reach it, or resume it once the terminal closed.
pub(crate) fn asking_session() -> Option<String> {
    let terminal = std::env::var("HC_TERMINAL_ID")
        .ok()
        .filter(|id| !id.is_empty())?;
    Some(match std::env::var("CLAUDE_CODE_SESSION_ID") {
        Ok(claude) if !claude.is_empty() => format!("{terminal} {claude}"),
        _ => terminal,
    })
}

pub(crate) fn tldr(task: &str, text: &str) -> ExitCode {
    let Ok(task) = task.parse() else {
        return usage();
    };
    let set = state::open()
        .and_then(|db| {
            let counter = search::counter(&db, &runtime::home());
            search::set(&db, task, text, counter.as_ref())
        })
        .map(|done| println!("{done}"));
    exit("tldr", set)
}

/// Sends `priory progress TASK JSON` to the daemon.
pub(crate) fn progress(task: &str, fields: &str) -> ExitCode {
    let Ok(task) = task.parse() else {
        return usage();
    };
    let progress = match serde_json::from_str(fields) {
        Ok(progress) => progress,
        Err(error) => return exit("progress", Err(format!("{fields}: {error}"))),
    };
    let line = serde_json::to_string(&progress::Put { task, progress }).expect("a put serializes");
    send("progress", &line)
}
