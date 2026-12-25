//! `priory bench`: compare, replay and capture.

use crate::{exit, load, usage};
use priory_core::{listing, state};
use priory_factory::factory;
use priory_runtime::runtime;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

/// `priory bench capture`, `priory bench replay`, and `priory bench FILE --base REF --head REF`.
pub(crate) fn bench(args: Vec<String>) -> ExitCode {
    let Some((verb, rest)) = args.split_first().map(|(verb, rest)| (verb.as_str(), rest)) else {
        return usage();
    };
    match verb {
        "capture" => capture(rest),
        "replay" => replay(rest),
        _ => compare(&args),
    }
}

/// `priory bench FILE --base REF --head REF --budget USD [--runs N] [--case NAME]
/// [--turn-timeout DURATION] [--post OWNER/NAME#N]`: compares two commits of the factory on the
/// benchmark `FILE`, prints the table, and with `--post` writes it on the pull request and sets
/// its head commit's status.
fn compare(args: &[String]) -> ExitCode {
    let (mut base, mut head, mut budget, mut positional) = (None, None, None, Vec::new());
    let mut options = priory_core::bench::Options {
        post: None,
        budget: 0.0,
        runs: 3,
        case: None,
        turn: priory_core::replay::TURN,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--base" => match args.next() {
                Some(value) => base = Some(value.clone()),
                None => return usage(),
            },
            "--head" => match args.next() {
                Some(value) => head = Some(value.clone()),
                None => return usage(),
            },
            "--case" => match args.next() {
                Some(value) => options.case = Some(value.clone()),
                None => return usage(),
            },
            "--post" => match args.next().filter(|value| pull_request(value).is_some()) {
                Some(value) => options.post = Some(value.clone()),
                None => return usage(),
            },
            "--runs" => match args.next().and_then(|value| value.parse::<usize>().ok()) {
                Some(value) if value > 0 => options.runs = value,
                _ => return usage(),
            },
            "--budget" => match args.next().and_then(|value| value.parse::<f64>().ok()) {
                Some(value) if value > 0.0 && value.is_finite() => budget = Some(value),
                _ => return usage(),
            },
            "--turn-timeout" => match args
                .next()
                .and_then(|value| value.parse::<jiff::SignedDuration>().ok())
                .and_then(|value| Duration::try_from(value).ok())
                .filter(|value| !value.is_zero())
            {
                Some(value) => options.turn = value,
                None => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => positional.push(arg.as_str()),
        }
    }
    let ([file], Some(base), Some(head)) = (&positional[..], base, head) else {
        return usage();
    };
    let Some(budget) = budget else {
        eprintln!("priory bench: give --budget USD, the most the comparison may spend");
        return ExitCode::FAILURE;
    };
    options.budget = budget;
    let compared = state::open().and_then(|mut db| {
        let compared = priory_core::bench::compare(
            &mut db,
            &runtime::home(),
            Path::new(file),
            &base,
            &head,
            &options,
            &mut |line| println!("{}", listing::lines(line)),
        )?;
        println!();
        print!("{}", compared.table);
        let Some((repo, number)) = options.post.as_deref().and_then(pull_request) else {
            return Ok(());
        };
        let body = priory_core::bench::comment(&compared.table);
        let url = runtime::comment_on_pull_request(repo, number, &body).map_err(|error| {
            format!("the comparison ran, but its comment was not posted: {error}")
        })?;
        println!("posted: {url}");
        match compared.status {
            Some((state, description)) => {
                let context = priory_core::bench::CONTEXT;
                runtime::set_commit_status(repo, &compared.head, state, context, &description)
                    .map_err(|error| {
                        format!("the comparison ran, but its status was not set: {error}")
                    })?;
                println!("status: {context} {state} on {}", compared.head);
            }
            None => println!("status: left as it is, since this comparison is a repeat"),
        }
        Ok(())
    });
    exit("bench", compared)
}

/// The repository and number of a pull request written `owner/name#12`.
fn pull_request(text: &str) -> Option<(&str, u64)> {
    let (repo, number) = text.split_once('#')?;
    let (owner, name) = repo.split_once('/')?;
    let word = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['-', '.'])
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    (word(owner) && word(name))
        .then_some(())
        .and(number.parse().ok().filter(|number| *number > 0))
        .map(|number| (repo, number))
}

/// `priory bench replay [DIR] CASE --budget USD [--turn-timeout DURATION]`: plays one case again
/// under the factory in `DIR`, and prints its estimate, its ending and what it spent.
fn replay(args: &[String]) -> ExitCode {
    let (mut budget, mut turn, mut positional) = (None, priory_core::replay::TURN, Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--budget" => match args.next().and_then(|value| value.parse::<f64>().ok()) {
                Some(value) if value > 0.0 && value.is_finite() => budget = Some(value),
                _ => return usage(),
            },
            "--turn-timeout" => match args
                .next()
                .and_then(|value| value.parse::<jiff::SignedDuration>().ok())
                .and_then(|value| Duration::try_from(value).ok())
                .filter(|value| !value.is_zero())
            {
                Some(value) => turn = value,
                None => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => positional.push(arg.as_str()),
        }
    }
    let (dir, case) = match positional[..] {
        [case] => (None, case),
        [dir, case] => (Some(dir), case),
        _ => return usage(),
    };
    let Some(budget) = budget else {
        eprintln!("priory bench replay: give --budget USD, the most the replay may spend");
        return ExitCode::FAILURE;
    };
    let dir = factory::folder(dir);
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let replayed = priory_factory::case::load(Path::new(case)).and_then(|loaded| {
        let estimate = priory_core::replay::estimate(&loaded.case, &factory, turn)?;
        println!(
            "estimate: ${:.4} of a ${budget:.4} budget, plus at most ${:.4} if it ends inside a turn of {}",
            estimate.dollars,
            estimate.overrun,
            jiff::SignedDuration::try_from(turn).map_or_else(|_| format!("{turn:?}"), |turn| format!("{turn:#}"))
        );
        priory_core::replay::fits(&estimate, budget)?;
        let options = priory_core::replay::Options { budget, turn };
        let replayed = priory_core::replay::replay(
            &dir,
            &factory,
            &loaded,
            &options,
            &mut |line| println!("{}", listing::lines(line)),
            &mut |_, _, _| Vec::new(),
        )?;
        if replayed.ending.incomplete() {
            println!("Incomplete");
        }
        println!(
            "ending: {}",
            listing::visible(&replayed.ending.to_string())
        );
        println!(
            "spent: ${:.4} of ${budget:.4} in {}s",
            replayed.spent,
            replayed.took.as_secs()
        );
        println!("gh calls not recorded: {}", replayed.unrecorded.len());
        for call in &replayed.unrecorded {
            println!("  gh {}", listing::visible(call));
        }
        Ok(())
    });
    exit("bench replay", replayed)
}

/// `priory bench capture [DIR] TASK --into FOLDER`: captures a past task into a new benchmark case
/// folder.
fn capture(args: &[String]) -> ExitCode {
    let (mut into, mut positional) = (None, Vec::new());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--into" => match args.next() {
                Some(folder) => into = Some(PathBuf::from(folder)),
                None => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => positional.push(arg.as_str()),
        }
    }
    let (dir, task) = match positional[..] {
        [task] => (None, task),
        [dir, task] => (Some(dir), task),
        _ => return usage(),
    };
    let (Some(into), Ok(task)) = (into, task.parse()) else {
        return usage();
    };
    let Some(factory) = load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let captured = state::open().and_then(|db| {
        if into.exists() {
            return Err(format!(
                "{} already exists: capture into a new folder",
                into.display()
            ));
        }
        println!(
            "{}",
            priory_core::capture::capture_into(&db, &factory, task, &into)?
        );
        Ok(())
    });
    exit("bench capture", captured)
}

/// The trace of a person's command on the factory, on this machine.
pub(crate) fn person_trace(factory: &factory::Factory) -> priory_core::trace::Trace<'_> {
    priory_core::trace::Trace {
        factory,
        revision: runtime::revision(&factory.dir),
        machine: priory_runtime::room::hostname(),
        runner: None,
        usage: priory_runtime::transcript::usage,
    }
}
