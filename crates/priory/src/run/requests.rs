//! `priory request`, `add`, `adopt`, `batch` and `trigger try`: the commands that start tasks.

use crate::answer::expected;
use crate::{exit, load, usage};
use priory_core::{listing, relate, state};
use priory_factory::{factory, rules};
use priory_intake::{intake, request};
use priory_runtime::runtime;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub(crate) fn request(args: Vec<String>) -> ExitCode {
    let Some((dir, mut request)) = request::parse(args) else {
        return usage();
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    if let Some(named) = request.approved_named().map(str::to_owned) {
        let resolved = match state::current() {
            Some(db) => priory_core::approval_named(&db, &named),
            None => Err(format!(
                "--approved-by {named}: this machine has no current state file to find the ask in"
            )),
        };
        match resolved {
            Ok(approved) => request.approve_by(approved),
            Err(error) => {
                eprintln!("priory request: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    // A run starts without the log's connection string, so its daemon publishes for it.
    let marker = priory_runtime::peer::run_marker();
    if factory.log().url_unset()
        && let Some(marker) = &marker
    {
        return request_from_run(&factory, &request, marker);
    }
    // A run that publishes itself names only an ask of its own task, as the daemon checks.
    if marker.is_some()
        && let Some(approved) = request.approved_by()
    {
        let session = std::env::var("PRIORY_SESSION").ok();
        let checked = match state::current() {
            Some(db) => priory_core::approval_of_run(&db, session.as_deref(), approved),
            None => Err(format!(
                "--approved-by {}: this machine has no current state file to check the ask in",
                approved.named()
            )),
        };
        if let Err(error) = checked {
            eprintln!("priory request: {error}");
            return ExitCode::FAILURE;
        }
    }
    if let Err(error) = related(request.relates()) {
        eprintln!("priory request: {error}");
        return ExitCode::FAILURE;
    }
    if let Some(error) = held_elsewhere(&request.about(&factory)) {
        eprintln!("priory request: {error}");
        return ExitCode::FAILURE;
    }
    match request::run_screened(&factory, &request) {
        Ok(published) => {
            if let Some(failed) = published.failed {
                eprintln!("priory request: warning: {failed}");
            }
            if let Some(held) = published.held {
                eprintln!("priory request: {held}");
            }
            for unreadable in unreadable(&request) {
                eprintln!(
                    "priory request: warning: {unreadable}; its merge cannot release the hold"
                );
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("priory request: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Why the intake cannot read each repository whose merge the request's hold waits for, as far as
/// this machine's state knows.
fn unreadable(request: &request::Request) -> Vec<String> {
    let Some(db) = state::current() else {
        return Vec::new();
    };
    request
        .merge_repos()
        .into_iter()
        .filter_map(|repo| priory_core::post::unreadable(&db, repo).ok().flatten())
        .collect()
}

/// `priory request` inside a run whose log needs the connection string the run lacks: the daemon
/// checks it and publishes it on the run's task's behalf, for `factory`'s folder only.
fn request_from_run(
    factory: &factory::Factory,
    request: &request::Request,
    marker: &str,
) -> ExitCode {
    let folder = factory
        .dir
        .canonicalize()
        .unwrap_or_else(|_| factory.dir.clone());
    let line = json!({
        "request": request,
        "run": marker,
        "factory": folder,
    });
    let replied = runtime::call_for_run(&runtime::home(), &line.to_string(), runtime::REPLY)
        .map_err(|error| match runtime::may_have_applied(&error) {
            true => lost("request", &error),
            false => format!(
                "[log] backend = \"postgres\" reads its connection string from ${}, which is not set, and the daemon did not take the request: {error}",
                factory.log().url_env()
            ),
        })
        .and_then(|reply| {
            serde_json::from_str::<Result<String, String>>(&reply)
                .map_err(|_| format!("the daemon answered {reply}"))?
        })
        .and_then(|reply| {
            serde_json::from_str::<Value>(&reply).map_err(|_| format!("the daemon answered {reply}"))
        });
    let reply = match replied {
        Ok(reply) => reply,
        Err(error) => {
            eprintln!("priory request: {error}");
            return ExitCode::FAILURE;
        }
    };
    for (field, prefix) in [("warning", "warning: "), ("held", "")] {
        if let Some(text) = reply[field].as_str() {
            eprintln!("priory request: {prefix}{text}");
        }
    }
    ExitCode::SUCCESS
}

/// Why the request `about` starts nothing, as the daemon decides. A state file that is missing, of
/// another schema or held by an upgrade lets it through untouched, and the daemon decides.
fn held_elsewhere(about: &request::About) -> Option<String> {
    priory_core::subjects::held_elsewhere(&state::current()?, about)
        .ok()
        .flatten()
}

/// `priory trigger try [DIR] NAME` polls trigger `NAME` once and requests one staged task from the
/// oldest new event it matches.
pub(crate) fn trigger_try(args: Vec<String>) -> ExitCode {
    let (dir, name) = match args.as_slice() {
        [name] => (factory::folder(None), name),
        [dir, name] => (PathBuf::from(dir), name),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    match intake::try_trigger(&factory, name) {
        Ok(intake::Tried::Requested(key)) => {
            println!("requested {key}, staged");
            ExitCode::SUCCESS
        }
        Ok(intake::Tried::Dropped) => {
            println!("the pre script of trigger {name} dropped the request");
            ExitCode::SUCCESS
        }
        Ok(intake::Tried::Nothing) => {
            println!("no new event matched trigger {name}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("priory trigger try: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `priory adopt [DIR] TRIGGER [PR...]` parks a task on each open pull request of the comment or
/// review trigger `TRIGGER`'s author that no task in any state owns, or on the ones `PR...` names.
pub(crate) fn adopt(args: Vec<String>) -> ExitCode {
    let mut args = args.into_iter().peekable();
    let dir = match args.peek() {
        Some(dir) if Path::new(dir).is_dir() => PathBuf::from(args.next().unwrap_or_default()),
        _ => factory::folder(None),
    };
    let Some(name) = args.next().filter(|name| !name.starts_with("--")) else {
        return usage();
    };
    let named: Vec<String> = args.collect();
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let fail = |error: &str| {
        eprintln!("priory adopt: {error}");
        ExitCode::FAILURE
    };
    let Some(trigger) = factory.triggers.get(&name).map(|trigger| &trigger.value) else {
        return fail(&format!("the factory has no trigger {name}"));
    };
    let (Some(repo), Some(author)) = (
        trigger.repo.as_deref(),
        trigger
            .filter
            .as_ref()
            .and_then(|filter| filter.get("author"))
            .and_then(factory::FilterValue::one),
    ) else {
        return fail(&format!(
            "trigger {name} is not a pull request comment or review trigger"
        ));
    };
    if trigger.source != "github" || !rules::FEEDBACK.contains(&trigger.on.as_str()) {
        return fail(&format!(
            "trigger {name} is not a pull request comment or review trigger"
        ));
    }
    let mut numbers = vec![];
    for pr in &named {
        match pull_request_number(pr, repo) {
            Some(number) => numbers.push(number),
            None => return fail(&format!("{pr} is not a pull request of {repo}")),
        }
    }
    let open = match runtime::open_pull_requests(repo, Some(author)) {
        Ok(open) => open,
        Err(error) => return fail(&error),
    };
    let listed = |number: u64| {
        open.iter()
            .find(|pull| pull["number"].as_u64() == Some(number))
    };
    if let Some(number) = numbers.iter().find(|&&number| listed(number).is_none()) {
        return fail(&format!(
            "{repo}#{number} is not an open pull request by {author}"
        ));
    }
    let db = match state::open() {
        Ok(db) => db,
        Err(error) => return fail(&error),
    };
    for pull in &open {
        let Some(number) = pull["number"].as_u64() else {
            continue;
        };
        if !numbers.is_empty() && !numbers.contains(&number) {
            continue;
        }
        let key = format!("github:{repo}#{number}");
        // A fork's branch of the same name is someone else's.
        let branch = pull["headRefName"]
            .as_str()
            .filter(|_| pull["isCrossRepository"] == false)
            .map(|head| format!("github:{repo}@{head}"));
        match state::any_owner(&db, &key, branch.as_deref()) {
            Ok(Some(task)) => {
                println!("{key}: task {task} owns it");
                continue;
            }
            Ok(None) => {}
            Err(error) => return fail(&error.to_string()),
        }
        let title = pull["title"].as_str().unwrap_or_default();
        let url = pull["url"].as_str().unwrap_or_default();
        match request::adopt(&factory, &name, trigger, number, title, url) {
            Ok(key) => println!("adopted {key}"),
            Err(error) => return fail(&error),
        }
    }
    ExitCode::SUCCESS
}

/// The number of the pull request `pr` names in `repo`: `42`, `owner/name#42` or its URL.
fn pull_request_number(pr: &str, repo: &str) -> Option<u64> {
    let url = format!("https://github.com/{repo}/pull/");
    let number = match (pr.strip_prefix(&url), pr.split_once('#')) {
        (Some(number), _) => number,
        (None, Some((named, number))) if named == repo => number,
        (None, None) => pr,
        _ => return None,
    };
    number.parse().ok()
}

pub(crate) fn add(args: Vec<String>) -> ExitCode {
    let Some((dir, add)) = request::parse_add(args) else {
        return usage();
    };
    // The daemon reads which run sent it from the process, so an abbot's worker carries its label.
    if let Some(marker) = priory_runtime::peer::run_marker() {
        return add_from_run(&add, &marker);
    }
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    if let Err(error) = related(&add.relates) {
        eprintln!("priory add: {error}");
        return ExitCode::FAILURE;
    }
    if let Some(error) = request::add_about(&factory, &add).and_then(|about| held_elsewhere(&about))
    {
        eprintln!("priory add: {error}");
        return ExitCode::FAILURE;
    }
    match request::add_screened(&factory, &add) {
        Ok(published) => {
            if let Some(failed) = published.failed {
                eprintln!("priory add: warning: {failed}");
            }
            if let Some(held) = published.held {
                eprintln!("priory add: {held}");
            }
            println!("{}", published.key);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("priory add: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `priory add` inside a run: the daemon publishes it, and refuses it when it cannot tell the run.
/// The line names `marker`, which off Linux is all the daemon can know of the run.
fn add_from_run(add: &request::Add, marker: &str) -> ExitCode {
    let line = serde_json::json!({ "add": add, "run": marker }).to_string();
    let replied = runtime::call_for_run(&runtime::home(), &line, runtime::REPLY)
        .map_err(|error| match runtime::may_have_applied(&error) {
            true => lost("add", &error),
            false => error,
        })
        .and_then(|reply| {
            serde_json::from_str::<Result<String, String>>(&reply)
                .map_err(|_| format!("the daemon answered {reply}"))?
        })
        .and_then(|reply| {
            serde_json::from_str::<serde_json::Value>(&reply)
                .map_err(|_| format!("the daemon answered {reply}"))
        });
    let reply = match replied {
        Ok(reply) => reply,
        Err(error) => {
            eprintln!("priory add: {error}");
            return ExitCode::FAILURE;
        }
    };
    for (field, prefix) in [("warning", "warning: "), ("held", "")] {
        if let Some(text) = reply[field].as_str() {
            eprintln!("priory add: {prefix}{text}");
        }
    }
    if let Some(error) = reply["error"].as_str() {
        eprintln!("priory add: {error}");
        return ExitCode::FAILURE;
    }
    println!("{}", reply["key"].as_str().unwrap_or_default());
    ExitCode::SUCCESS
}

/// The error of a `verb` inside a run whose reply never came: the daemon may have stored it, so a
/// second `verb` of the same text would add the task twice.
fn lost(verb: &str, error: &str) -> String {
    format!(
        "{error}. The {verb} may already be stored: run `priory tasks` to see it before you {verb} it again"
    )
}

/// Refuses `--relates` to a task the state file does not hold, before anything is published.
fn related(relates: &[request::Relation]) -> Result<(), String> {
    if relates.is_empty() {
        return Ok(());
    }
    let db = state::open()?;
    match relate::missing(&db, relates).map_err(|error| error.to_string())? {
        Some(missing) => Err(missing),
        None => Ok(()),
    }
}

/// `priory batch add [DIR] ISSUE...` publishes a batch's planning request.
pub(crate) fn batch(args: Vec<String>) -> ExitCode {
    match args.split_first() {
        Some((verb, rest)) if verb == "add" => {
            let Some((dir, batch)) = request::parse_batch(rest.to_vec()) else {
                return usage();
            };
            let Some(factory) = load(&dir) else {
                return ExitCode::FAILURE;
            };
            let added = request::add_batch(&factory, &batch).map_err(|error| error.to_string());
            exit("batch add", added.map(|key| println!("{key}")))
        }
        Some((verb, rest)) if verb == "show" => {
            let (json, which): (Vec<&String>, Vec<&String>) =
                rest.iter().partition(|arg| *arg == "--json");
            let which = match which[..] {
                [] => None,
                [which] if !which.starts_with("--") => Some(which.as_str()),
                _ => return usage(),
            };
            let shown = state::open()
                .and_then(|db| priory_core::batch::show(&db, which))
                .map(|shown| match (json.is_empty(), which) {
                    (false, _) => state::emit(&shown.to_string()),
                    (true, None) => listing::print(
                        &["id", "key", "state", "title", "repo", "band", "went"],
                        &shown["batches"],
                    ),
                    (true, Some(_)) => {
                        listing::print(&["id", "key", "state", "title", "repo"], &json!([shown]));
                        listing::print(
                            &["entry", "position", "issue", "task", "state", "stage"],
                            &shown["entries"],
                        );
                        listing::print(&["issue", "why", "closed"], &shown["closes"]);
                    }
                });
            exit("batch show", shown)
        }
        Some((verb, rest)) if verb == "edit" => {
            let Some((Some(expected), args)) = expected(rest.to_vec()) else {
                return usage();
            };
            let Some((which, change)) = batch_edit(&args) else {
                return usage();
            };
            let edited = state::open()
                .and_then(|mut db| priory_core::batch::edit(&mut db, which, expected, &change));
            exit("batch edit", edited.map(|edited| println!("{edited}")))
        }
        _ => usage(),
    }
}

/// `BATCH (--drop ENTRY [--with-successors] | --move ENTRY (--top | --before OTHER | --after
/// OTHER) | --moment ENTRY OTHER MOMENT)`, the rest of `priory batch edit` after `--expected`.
fn batch_edit(args: &[String]) -> Option<(&str, priory_core::batch::Edit)> {
    use priory_core::batch::{Edit, Place};
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (which, rest) = words.split_first()?;
    let change = match *rest {
        ["--drop", entry] | ["--drop", entry, "--with-successors"] => Edit::Drop {
            entry: entry.to_owned(),
            with_successors: rest.len() == 3,
        },
        ["--move", entry, "--top"] => Edit::Move {
            entry: entry.to_owned(),
            place: Place::Top,
        },
        ["--move", entry, "--before", other] => Edit::Move {
            entry: entry.to_owned(),
            place: Place::Before(other.to_owned()),
        },
        ["--move", entry, "--after", other] => Edit::Move {
            entry: entry.to_owned(),
            place: Place::After(other.to_owned()),
        },
        ["--moment", entry, other, moment] => Edit::Moment {
            entry: entry.to_owned(),
            other: other.to_owned(),
            moment: moment.to_owned(),
        },
        _ => return None,
    };
    Some((which, change))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_add_whose_reply_never_came_says_it_may_be_stored_and_how_to_see_it() {
        let error = "the daemon did not reply within 10s (the last of 3 tries, 31 s in all), and it may still apply this call";

        assert_eq!(
            lost("add", error),
            format!(
                "{error}. The add may already be stored: run `priory tasks` to see it before you add it again"
            )
        );
    }
}
