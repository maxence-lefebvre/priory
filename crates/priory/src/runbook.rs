//! `priory runbook`: shows a runbook, a batch's or one that belongs to no batch, and publishes a
//! person's writes to it on the log: its operational steps, gates, notes and order, and a standalone
//! runbook's opening and closing.

use priory_core::runbook::write::{Fields, Move, Runbook};
use priory_core::{listing, state};
use priory_factory::factory;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Read};
use std::process::ExitCode;

/// The flags each verb takes a value after.
const VALUED: [&str; 13] = [
    "--title",
    "--pull-request",
    "--repo",
    "--key",
    "--issue",
    "--reason",
    "--kind",
    "--env",
    "--command",
    "--after",
    "--before",
    "--version",
    "--by",
];
/// The flags each verb takes alone.
const SWITCHES: [&str; 5] = ["--top", "--merge", "--remove", "--undo", "--json"];

/// Runs `priory runbook` with the arguments after the verb.
pub(crate) fn run(args: Vec<String>) -> ExitCode {
    let Some((verb, rest)) = args.split_first() else {
        return super::usage();
    };
    let (mut flags, mut switches, mut positional) = (BTreeMap::new(), Vec::new(), Vec::new());
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        if VALUED.contains(&arg.as_str()) {
            match rest.next() {
                Some(value) if !flags.contains_key(arg.as_str()) => {
                    flags.insert(arg.as_str(), value.clone());
                }
                _ => return super::usage(),
            }
        } else if SWITCHES.contains(&arg.as_str()) && !switches.contains(&arg.as_str()) {
            switches.push(arg.as_str());
        } else if arg.starts_with("--") {
            return super::usage();
        } else {
            positional.push(arg.as_str());
        }
    }
    let allowed: &[&str] = match verb.as_str() {
        "show" => &["--json"],
        "add" => &[
            "--title",
            "--pull-request",
            "--kind",
            "--env",
            "--command",
            "--top",
            "--after",
            "--by",
        ],
        "edit" => &["--title", "--kind", "--env", "--command", "--by"],
        "remove" => &["--by"],
        "move" => &["--top", "--before", "--after", "--by"],
        "gate" => &["--after", "--merge", "--remove", "--by"],
        "done" => &["--version", "--undo", "--by"],
        "note" => &["--remove", "--by"],
        "new" => &["--title", "--key", "--issue", "--repo", "--by"],
        "close" => &["--reason", "--by"],
        _ => return super::usage(),
    };
    if flags
        .keys()
        .chain(switches.iter())
        .any(|flag| !allowed.contains(flag))
    {
        return super::usage();
    }
    if verb == "show" {
        let [batch] = positional[..] else {
            return super::usage();
        };
        return show(batch, !switches.is_empty());
    }
    // After the factory's folder, each write names the runbook and, but for add and close, a step,
    // note or text. new names no runbook: it makes one, from the lines after the folder.
    let need = match verb.as_str() {
        "new" => positional.len() - usize::from(factory_folder(positional.first())),
        "add" | "close" => 1,
        _ => 2,
    };
    let (dir, named) = match positional.len().checked_sub(need) {
        Some(0) => (None, &positional[..]),
        Some(1) => (Some(positional[0]), &positional[1..]),
        _ => return super::usage(),
    };
    let batch = named.first().copied().unwrap_or_default();
    let item = named.get(1).copied().unwrap_or_default();
    let Some(factory) = super::load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let by = flags.remove("--by").unwrap_or_else(|| {
        std::env::var("USER")
            .ok()
            .filter(|user| !user.is_empty())
            .unwrap_or_else(|| "a person".to_owned())
    });
    let switch = |name: &str| switches.contains(&name);
    let runners: Vec<String> = factory.runners.keys().cloned().collect();
    let done = state::read_only().and_then(|db| {
        if verb == "new" {
            let title = flags.get("--title").ok_or_else(|| usage_of("new"))?;
            let given: Vec<String> = named.iter().map(|line| (*line).to_owned()).collect();
            let repo = flags.get("--repo").map(String::as_str);
            let steps = || {
                let mut lines = given.clone();
                if lines.is_empty() && !std::io::stdin().is_terminal() {
                    let mut text = String::new();
                    std::io::stdin()
                        .read_to_string(&mut text)
                        .map_err(|error| format!("cannot read the list on stdin: {error}"))?;
                    lines.push(text);
                }
                priory_core::runbook::lines::steps(&lines, repo)
            };
            let key = priory_core::runbook::write::open(
                (factory.log(), &runners),
                &db,
                &by,
                priory_core::runbook::write::Opening {
                    title,
                    slug: flags.get("--key").map(String::as_str),
                    issue: flags.get("--issue").map(String::as_str),
                    task: None,
                },
                !given.is_empty(),
                steps,
                &priory_core::runbook::write::Sent::default(),
            )?;
            return Ok(key);
        }
        let runbook = Runbook::of(factory.log(), &runners, &db, batch, &by)?;
        let pull_request = match flags.get("--pull-request") {
            Some(text) => Some(
                priory_core::runbook::lines::reference(text)
                    .map_err(|why| format!("--pull-request {why}"))?,
            ),
            None => None,
        };
        let kind = flags.get("--kind").cloned();
        let fields = Fields {
            kind: kind.or_else(|| pull_request.as_ref().map(|_| "pull_request".to_owned())),
            title: flags.get("--title").cloned(),
            environment: flags.get("--env").cloned(),
            command: flags.get("--command").cloned(),
            pull_request,
        };
        let written = match verb.as_str() {
            "add" => {
                let place = match (switch("--top"), flags.get("--after")) {
                    (true, None) => Some(None),
                    (false, after) => after.map(|after| Some(after.clone())),
                    (true, Some(_)) => return Err(usage_of("add")),
                };
                runbook.add(fields, place).map(|(_, said)| said)
            }
            "edit" => runbook.edit(item, fields),
            "remove" => runbook.remove(item),
            "move" => {
                let to = match (switch("--top"), flags.get("--before"), flags.get("--after")) {
                    (true, None, None) => Move::Top,
                    (false, Some(other), None) => Move::Before(other.clone()),
                    (false, None, Some(other)) => Move::After(other.clone()),
                    _ => return Err(usage_of("move")),
                };
                runbook.shift(item, to)
            }
            "gate" => {
                let after = flags.get("--after").ok_or_else(|| usage_of("gate"))?;
                match switch("--remove") {
                    true => runbook.ungate(item, after),
                    false => {
                        let moment = if switch("--merge") { "merge" } else { "start" };
                        runbook.gate(item, after, moment)
                    }
                }
            }
            "done" if switch("--undo") => match flags.get("--version") {
                None => runbook.undo(item),
                Some(_) => return Err(usage_of("done")),
            },
            "done" => runbook.done(item, flags.get("--version").map(String::as_str)),
            "note" if switch("--remove") => runbook.unnote(item),
            "note" => runbook.note(item).map(|(_, said)| said),
            "close" => runbook.close(flags.get("--reason").map(String::as_str)),
            _ => return Err(usage_of(verb)),
        };
        written.map_err(String::from)
    });
    super::reply("runbook", done)
}

/// Whether `arg` is a factory's folder, which `new` takes before its lines.
fn factory_folder(arg: Option<&&str>) -> bool {
    arg.is_some_and(|arg| std::path::Path::new(arg).join("factory.toml").is_file())
}

fn usage_of(verb: &str) -> String {
    format!("see `priory help runbook` for how to write `priory runbook {verb}`")
}

/// `priory runbook show RUNBOOK [--json]`: the runbook's steps in order, one row each.
fn show(batch: &str, json: bool) -> ExitCode {
    let shown = state::read_only().and_then(|db| {
        let key = priory_core::runbook::write::key(&db, batch)?;
        let standalone = priory_core::runbook::fold::runbook_key(&key);
        if standalone {
            let shown = priory_core::runbook::show(&db, &key).map_err(|error| error.to_string())?;
            if shown.is_null() {
                return Err(format!("there is no runbook {key} here"));
            }
            return Ok(shown);
        }
        if let Some(held) =
            priory_core::runbook::unmatched(&db, &key).map_err(|error| error.to_string())?
        {
            eprintln!(
                "priory runbook show: warning: this machine holds {held} batches and none is \
                 {key}: `priory batch show` lists them"
            );
        }
        priory_core::runbook::show(&db, &key).map_err(|error| error.to_string())
    });
    let shown = shown.map(|shown| {
        if json {
            return state::emit(&shown.to_string());
        }
        let closed = &shown["runbook"];
        if let Some(at) = closed["closed"].as_str() {
            let by = listing::visible(closed["closed_by"].as_str().unwrap_or("someone"));
            // A task signs its agent's close with its key, which the opening names.
            let by = if closed["task"] == closed["closed_by"] {
                format!("task {by}")
            } else {
                by.into_owned()
            };
            let why = closed["reason"]
                .as_str()
                .map(|why| format!(": {}", listing::visible(why)))
                .unwrap_or_default();
            eprintln!(
                "priory runbook show: {} was closed at {at} by {by}{why}. `priory runbook new \
                 --key {}` reopens it",
                listing::visible(closed["key"].as_str().unwrap_or_default()),
                listing::visible(closed["key"].as_str().unwrap_or_default())
                    .trim_start_matches("runbook:")
            );
        }
        let rows: Vec<Value> = shown["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|step| {
                let waits: Vec<String> = step["gates"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|gate| {
                        let after = gate["after"].as_str().unwrap_or_default();
                        let met = if gate["met"] == true { ", met" } else { "" };
                        format!("{after} ({}{met})", gate["moment"].as_str().unwrap_or_default())
                    })
                    .collect();
                let kind = if step["kind"] == "stack" { &step["kind"] } else { &step["operation"] };
                json!({
                    "#": step["position"], "id": step["id"], "kind": kind,
                    "env": step["environment"], "status": step["status"], "title": step["title"],
                    "waits on": if waits.is_empty() { Value::Null } else { json!(waits.join(", ")) },
                })
            })
            .collect();
        listing::print(&["#", "id", "kind", "env", "status", "title", "waits on"], &json!(rows));
    });
    super::exit("runbook show", shown)
}
