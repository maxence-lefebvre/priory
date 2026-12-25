//! `priory consult`, `memories` and `patterns`.

use crate::inspect::bench::person_trace;
use crate::{exit, load, reply, usage};
use priory_core::{listing, report, state};
use priory_factory::factory;
use priory_intake::intake;
use priory_runtime::runtime;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// `priory patterns`: lists failure patterns, finds new ones in a window, shows, closes, dismisses
/// or captures one.
pub(crate) fn patterns(args: Vec<String>) -> ExitCode {
    let (mut all, mut json, mut since, mut into) = (false, false, None, None);
    let mut words = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--all" => all = true,
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = Some(window),
                None => return usage(),
            },
            "--into" => match args.next() {
                Some(folder) => into = Some(PathBuf::from(folder)),
                None => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => words.push(arg),
        }
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let flags = |allowed: &[bool]| allowed.iter().all(|flag| !flag);
    match words[..] {
        [] if since.is_none() && into.is_none() => {
            let listed = state::open().and_then(|db| {
                let least = priory_core::patterns::least(&db).map_err(|error| error.to_string())?;
                let patterns = priory_core::patterns::patterns(&db)
                    .map_err(|error| error.to_string())?
                    .into_iter()
                    .filter(|pattern| all || priory_core::patterns::shown(pattern, least))
                    .collect::<Vec<_>>();
                if json {
                    let listed: Vec<Value> = patterns
                        .iter()
                        .map(|pattern| {
                            let mut value = json!(pattern);
                            value.as_object_mut().map(|fields| fields.remove("matches"));
                            value
                        })
                        .collect();
                    println!("{}", Value::Array(listed));
                    return Ok(());
                }
                println!("id\tstate\tworkflow\tstep\ttasks\tlast\ttext");
                for pattern in &patterns {
                    println!(
                        "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                        pattern.id,
                        pattern.state,
                        pattern.workflow,
                        pattern.step,
                        pattern.tasks.len(),
                        pattern.last,
                        listing::visible(&pattern.text)
                    );
                }
                Ok(())
            });
            exit("patterns", listed)
        }
        ["find", ref rest @ ..] if rest.len() <= 1 && flags(&[all, json, into.is_some()]) => {
            let Some(factory) = load(Path::new(rest.first().copied().unwrap_or("."))) else {
                return ExitCode::FAILURE;
            };
            let since = since.unwrap_or_else(|| priory_core::patterns::SINCE.to_owned());
            let found = intake::now().and_then(|now| {
                let now = now.to_string();
                let mut db = state::open()?;
                let start = report::start(&db, &since, &now)?;
                let found =
                    priory_core::patterns::find(&mut db, &person_trace(&factory), &start, &now)?;
                let patterns =
                    priory_core::patterns::patterns(&db).map_err(|error| error.to_string())?;
                let new: usize = found.matched.values().sum();
                println!(
                    "{new} new {} from {start} to {now}",
                    if new == 1 { "match" } else { "matches" }
                );
                for pattern in patterns
                    .iter()
                    .filter(|pattern| found.matched.contains_key(&pattern.id))
                {
                    println!(
                        "{}\t{}\t{}/{}\t+{}, {} {}\t{}",
                        pattern.id,
                        pattern.state,
                        pattern.workflow,
                        pattern.step,
                        found.matched[&pattern.id],
                        pattern.tasks.len(),
                        if pattern.tasks.len() == 1 {
                            "task"
                        } else {
                            "tasks"
                        },
                        listing::visible(&pattern.text)
                    );
                }
                Ok(())
            });
            exit("patterns find", found)
        }
        ["show", id] if flags(&[all, since.is_some(), into.is_some()]) => {
            let shown = state::open().and_then(|db| {
                let pattern = priory_core::patterns::pattern(&db, id)?;
                if json {
                    println!("{}", json!(pattern));
                    return Ok(());
                }
                println!(
                    "pattern {}: {}, {}/{}, {} tasks, last {}\n{}\n",
                    pattern.id,
                    pattern.state,
                    pattern.workflow,
                    pattern.step,
                    pattern.tasks.len(),
                    pattern.last,
                    listing::visible(&pattern.text)
                );
                println!("task\tkey\tkind\thappened\ttext");
                for found in &pattern.matches {
                    println!(
                        "{}\t{}\t{}\t{}\t{}",
                        found.task,
                        listing::visible(&found.key),
                        found.kind,
                        found.happened,
                        listing::visible(&found.text)
                    );
                }
                Ok(())
            });
            exit("patterns show", shown)
        }
        [verb @ ("close" | "dismiss"), ref rest @ ..]
            if !rest.is_empty()
                && rest.len() <= 2
                && flags(&[all, json, since.is_some(), into.is_some()]) =>
        {
            let (dir, id) = match rest {
                [id] => (".", *id),
                [dir, id] => (*dir, *id),
                _ => return usage(),
            };
            let Some(factory) = load(Path::new(dir)) else {
                return ExitCode::FAILURE;
            };
            let closed = state::open().and_then(|mut db| {
                let text = priory_core::patterns::close(
                    &mut db,
                    &person_trace(&factory),
                    id,
                    verb == "dismiss",
                )?;
                println!("{text}");
                Ok(())
            });
            exit(&format!("patterns {verb}"), closed)
        }
        ["capture", ref rest @ ..] if flags(&[all, json, since.is_some()]) => {
            let (dir, id) = match rest {
                [id] => (".", *id),
                [dir, id] => (*dir, *id),
                _ => return usage(),
            };
            let Some(into) = into else {
                return usage();
            };
            let Some(factory) = load(Path::new(dir)) else {
                return ExitCode::FAILURE;
            };
            let captured = state::open().and_then(|db| {
                let pattern = priory_core::patterns::pattern(&db, id)?;
                let mut kept = 0;
                for task in priory_core::patterns::tasks(&pattern) {
                    let folder = into.join(format!("task-{task}"));
                    if folder.exists() {
                        println!("skipped task {task}: {} already exists", folder.display());
                        continue;
                    }
                    match priory_core::capture::capture_into(&db, &factory, task, &folder) {
                        Ok(line) => {
                            kept += 1;
                            println!("{line}");
                        }
                        Err(error) => println!("skipped task {task}: {error}"),
                    }
                }
                if kept == 0 {
                    return Err(format!("no task of pattern {id} could be captured"));
                }
                Ok(())
            });
            exit("patterns capture", captured)
        }
        _ => usage(),
    }
}

/// `priory memories [--all] [--json]` lists the memory candidates that wait for a person, or every
/// one; `priory memories (accept | drop) [DIR] CANDIDATE` publishes a person's verdict on the log.
pub(crate) fn memories(args: Vec<String>) -> ExitCode {
    let verdict = match args.first().map(String::as_str) {
        Some("accept") => Some(true),
        Some("drop") => Some(false),
        _ => None,
    };
    if let Some(accept) = verdict {
        let (dir, id) = match &args[1..] {
            [id] => (None, id),
            [dir, id] => (Some(dir.as_str()), id),
            _ => return usage(),
        };
        let Some(factory) = load(&factory::folder(dir)) else {
            return ExitCode::FAILURE;
        };
        let decided = state::read_only().and_then(|db| {
            priory_core::memories::decide(factory.log(), &db, accept, id).map_err(String::from)
        });
        return reply("memories", decided);
    }
    let (mut all, mut json, mut dir) = (false, false, None);
    for arg in &args {
        match arg.as_str() {
            "--all" => all = true,
            "--json" => json = true,
            _ if dir.is_none() && !arg.starts_with('-') => dir = Some(arg),
            _ => return usage(),
        }
    }
    // With the factory's folder, each candidate says what memory of its name runs get now.
    let factory = match factory::named_folder(dir.map(String::as_str)) {
        Some(dir) => match load(&dir) {
            Some(factory) => Some(factory),
            None => return ExitCode::FAILURE,
        },
        None => None,
    };
    let listed = state::read_only().and_then(|db| {
        let mut candidates =
            priory_core::memories::list(&db, all).map_err(|error| error.to_string())?;
        if let Some(factory) = &factory {
            priory_core::memories::Held::of(factory)
                .mark(&db, &runtime::home(), &mut candidates)
                .map_err(|error| error.to_string())?;
        }
        Ok(candidates)
    });
    let candidates = match listed {
        Ok(candidates) => candidates,
        Err(error) => return exit("memories", Err(error)),
    };
    if json {
        println!("{}", serde_json::json!({ "candidates": candidates }));
        return ExitCode::SUCCESS;
    }
    println!("id\tname\tkind\tstate\ttask\trunner\twritten");
    for candidate in candidates {
        let field = |name: &str| candidate[name].as_str().unwrap_or("-").to_owned();
        let kind = if candidate["forget"] == true {
            "forget"
        } else {
            "remember"
        };
        println!(
            "{}\t{}\t{kind}\t{}\t{}\t{}\t{}",
            field("id"),
            listing::visible(&field("name")),
            field("state"),
            field("task"),
            field("runner"),
            field("written")
        );
    }
    ExitCode::SUCCESS
}

/// The arguments of `priory consult`.
#[derive(Debug)]
struct ConsultArgs {
    dir: Option<String>,
    repo: Option<String>,
    agent: String,
    question: String,
}

/// Parses `[DIR] [--repo OWNER/NAME] AGENT QUESTION`, or `None` for anything else.
fn consult_args(args: Vec<String>) -> Option<ConsultArgs> {
    let (mut repo, mut words) = (None, Vec::new());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--repo" if repo.is_none() => repo = Some(args.next()?),
            _ => words.push(arg),
        }
    }
    let mut words = words.into_iter();
    let (dir, agent, question) = match (words.next(), words.next(), words.next(), words.next()) {
        (Some(agent), Some(question), None, None) => (None, agent, question),
        (Some(dir), Some(agent), Some(question), None) => (Some(dir), agent, question),
        _ => return None,
    };
    Some(ConsultArgs {
        dir,
        repo,
        agent,
        question,
    })
}

/// `priory consult [DIR] [--repo OWNER/NAME] AGENT QUESTION`: asks an investigator one question,
/// waits for its report and prints it, or prints why none came and fails.
pub(crate) fn consult(args: Vec<String>) -> ExitCode {
    let Some(ConsultArgs {
        dir,
        repo,
        agent,
        question,
    }) = consult_args(args)
    else {
        return usage();
    };
    let Some(factory) = load(&factory::folder(dir.as_deref())) else {
        return ExitCode::FAILURE;
    };
    let repo = repo.or_else(|| factory.triggers.get("cli")?.value.repo.clone());
    let trace = person_trace(&factory);
    let asked = state::open().and_then(|mut db| {
        let (id, deadline) =
            priory_core::consult::ask_person(&mut db, &trace, &agent, &question, repo.as_deref())
                .map_err(|error| error.to_string())??;
        eprintln!("consult {id} asked of {agent}; waiting for its report");
        // The daemon ends the consult at its deadline; past that and a minute, none is running.
        let until = Instant::now() + deadline + Duration::from_secs(60);
        loop {
            if let Some(ended) =
                priory_core::consult::ended(&db, id).map_err(|error| error.to_string())?
            {
                return Ok(ended);
            }
            if Instant::now() > until {
                return Err(format!(
                    "consult {id} has no report a minute past its deadline: is priory daemon running?"
                ));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    });
    match asked {
        Ok((outcome, told)) => {
            println!("{}", listing::lines(&told));
            if outcome == "reported" {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => exit("consult", Err(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn consult_arguments_parse_or_refuse_without_panicking(
            args in proptest::collection::vec(
                prop_oneof![Just("--repo".to_owned()), Just("--".to_owned()), ".{0,12}"],
                0..7,
            ),
        ) {
            if let Some(parsed) = consult_args(args.clone()) {
                prop_assert!(args.contains(&parsed.agent));
                prop_assert!(args.contains(&parsed.question));
                prop_assert_eq!(parsed.repo.is_some(), args.iter().any(|arg| arg == "--repo"));
            }
        }
    }

    #[test]
    fn consult_arguments_take_a_folder_and_a_repository_in_any_order() {
        let words = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();

        let parsed = consult_args(words("/factory sentry --repo o/r Which")).unwrap();

        assert_eq!(parsed.dir.as_deref(), Some("/factory"));
        assert_eq!(parsed.repo.as_deref(), Some("o/r"));
        assert_eq!(
            (parsed.agent.as_str(), parsed.question.as_str()),
            ("sentry", "Which")
        );
        assert!(consult_args(words("sentry --repo")).is_none());
        assert!(consult_args(words("a b c d")).is_none());
    }
}
