//! The answer commands: answer, dismiss, handover, overturn, deliver and label.

pub(super) mod consult;

use crate::inspect::reports::from_run;
use crate::{exit, load, quoted, reply, send, usage};
use priory_core::{deliver, label, listing, runners, state, tools};
use priory_factory::factory;
use priory_intake::intake;
use std::process::ExitCode;

/// Sends `priory deliver ASK (--retry | --clear)` to the daemon.
pub(crate) fn deliver(args: Vec<String>) -> ExitCode {
    let (ask, act) = match &args[..] {
        [ask, flag] if flag == "--retry" => (ask, deliver::Act::Retry),
        [ask, flag] if flag == "--clear" => (ask, deliver::Act::Clear),
        _ => return usage(),
    };
    let deliver = match ask_id(ask) {
        Ok(deliver) => deliver,
        Err(error) => return exit("deliver", Err(error)),
    };
    let line =
        serde_json::to_string(&deliver::Line { deliver, act }).expect("a deliver serializes");
    send("deliver", &line)
}

/// Sends `priory answer ASK TEXT --revision N [--run]` to the daemon, which applies it. `--run`
/// confirms an answer that runs the ask's command.
pub(crate) fn answer(mut args: Vec<String>) -> ExitCode {
    let run = args
        .iter()
        .take_while(|arg| *arg != "--")
        .position(|arg| arg == "--run");
    if let Some(at) = run {
        args.remove(at);
    }
    let mut comments = Vec::new();
    let mut commented = String::new();
    while let Some(at) = args
        .iter()
        .take_while(|arg| *arg != "--")
        .position(|arg| arg == "--comment")
    {
        let [_, anchor, body] = &args[at..(at + 3).min(args.len())] else {
            return usage();
        };
        match tools::LineComment::parse(anchor, body) {
            Ok(comment) => comments.push(comment),
            Err(refused) => return exit("answer", Err(refused)),
        }
        commented.push_str(&format!("--comment {} {} ", quoted(anchor), quoted(body)));
        args.drain(at..at + 3);
    }
    let Some((revision, rest)) = revised(args) else {
        return usage();
    };
    let (dir, ask, text) = match &rest[..] {
        [ask, text] => (None, ask, text),
        [dir, ask, text] => (Some(dir.as_str()), ask, text),
        _ => return usage(),
    };
    let Some(revision) = revision else {
        let run = if run.is_some() { "--run " } else { "" };
        let rest = [dir, Some(ask.as_str()), Some(text.as_str())];
        return unrevised("answer", ask, |revision| {
            format!(
                "priory answer --revision {revision} {run}{commented}{}",
                words(&rest)
            )
        });
    };
    // This machine's ask by its number or name, else another runner's, which goes through the log
    // and applies when that runner reads it.
    let local = ask_id(ask);
    let remote = local
        .is_err()
        .then(|| ask.split_once(':'))
        .flatten()
        .and_then(|(runner, id)| Some((runner, id.parse::<i64>().ok()?)));
    let ask = match (remote, local) {
        (Some((_, id)), _) | (None, Ok(id)) => id,
        (None, Err(error)) => return exit("answer", Err(error)),
    };
    let answer = tools::Answer {
        ask,
        revision,
        text: text.clone(),
        run: run.is_some(),
        by: "cli".to_owned(),
        comments,
    };
    if let Some((runner, _)) = remote {
        if let Err(code) = from_run("answer", priory_factory::outside::SocketLine::Answer) {
            return code;
        }
        let Some(factory) = load(&factory::folder(dir)) else {
            return ExitCode::FAILURE;
        };
        let label = format!("{runner}:{}", answer.ask);
        let mirrored = match remote_ask(runner, answer.ask, answer.revision, true) {
            Ok(mirrored) => mirrored,
            Err(refused) => return exit("answer", Err(refused)),
        };
        // A runner older than comments on answers would apply the answer and drop its comments.
        let takes_comments = mirrored
            .as_ref()
            .is_some_and(|ask| ask["plan_file"]["comments"].is_array());
        if !answer.comments.is_empty() && !takes_comments {
            return exit(
                "answer",
                Err(format!(
                    "ask {label} shows no plan with comments here, so {runner} may drop them: answer without --comment, or wait for its plan to show"
                )),
            );
        }
        // The command runs on the ask's own runner, so the person confirms it knowing where.
        let runs = mirrored.as_ref().is_some_and(|ask| {
            ask["command"]["runs"]
                .as_array()
                .is_some_and(|runs| runs.iter().any(|option| *option == answer.text))
        });
        if runs && !answer.run {
            return exit(
                "answer",
                Err(format!(
                    "ask {label} runs its command when answered {:?}. Runs on {runner}: answer again with --run to run it",
                    answer.text
                )),
            );
        }
        let approves = mirrored.as_ref().is_some_and(|ask| {
            ask["plan_options"]
                .as_array()
                .is_some_and(|marked| marked.iter().any(|option| *option == answer.text))
        });
        let sent = runners::answer(&factory, runner, &answer).map(|submission| {
            let mut on = if runs { format!(" Runs on {runner}.") } else { String::new() };
            if approves {
                on.push_str(&format!(
                    " Once it applies, {}.",
                    priory_core::APPROVES_CONFIRMS
                ));
            }
            format!(
                "answer to ask {label} sent to {runner} as submission {submission}: it applies when {runner} reads the log.{on}"
            )
        });
        return reply("answer", sent);
    }
    let line = serde_json::to_string(&answer).expect("an answer serializes");
    send("answer", &line)
}

/// Another runner's ask as this machine's mirror holds it, refused when the mirror shows it closed
/// or at another revision, for one that `answers` it or dismisses it. An ask the mirror lacks, or a machine whose state file `state::current` does not open, goes to its
/// runner unchecked, which checks it again anyway.
fn remote_ask(
    runner: &str,
    ask: i64,
    revision: i64,
    answers: bool,
) -> Result<Option<serde_json::Value>, String> {
    let Some(db) = state::current() else {
        return Ok(None);
    };
    let mirrored = runners::mirrored(&db, runner, ask).map_err(|error| error.to_string())?;
    if let Some(stale) = mirrored
        .as_ref()
        .and_then(|ask| runners::stale(ask, revision, answers))
    {
        return Err(stale);
    }
    Ok(mirrored)
}

/// The generation to send with an action on runner `runner`'s task of `key`: `generation`, checked
/// against this machine's claims, else the one they hold. A machine whose state file `state::current` does not open sends the
/// one the person named unchecked, which the runner checks again anyway.
pub(crate) fn remote_generation(
    runner: &str,
    key: &str,
    generation: Option<i64>,
) -> Result<i64, String> {
    let Some(db) = state::current() else {
        return generation.ok_or_else(|| {
            format!("this machine knows no generation of task {runner}:{key}: pass --generation N")
        });
    };
    match runners::task_generation(&db, runner, key, generation) {
        Ok(Ok(generation)) => Ok(generation),
        Ok(Err(runners::Refused::Unknown(why) | runners::Refused::Stale(why))) => Err(why),
        Err(error) => Err(error.to_string()),
    }
}

/// Splits `<runner>:<ask>` when `ask` names no ask of this machine.
fn remote_id(ask: &str, local: &Result<i64, String>) -> Option<(String, i64)> {
    let (runner, id) = ask.split_once(':').filter(|_| local.is_err())?;
    Some((runner.to_owned(), id.parse().ok()?))
}

/// Sends `priory dismiss [--expected N] ASK` to the daemon, which closes the ask unanswered, or
/// publishes `priory dismiss --revision N [DIR] RUNNER:ASK` for that runner to apply.
pub(crate) fn dismiss(args: Vec<String>) -> ExitCode {
    let Some((revision, rest)) = revised(args) else {
        return usage();
    };
    let (dir, ask) = match &rest[..] {
        [ask] => (None, ask),
        [dir, ask] => (Some(dir.as_str()), ask),
        _ => return usage(),
    };
    let local = ask_id(ask);
    if let Some((runner, id)) = remote_id(ask, &local) {
        let Some(revision) = revision else {
            let rest = [dir, Some(ask.as_str())];
            return unrevised("dismiss", ask, |revision| {
                format!("priory dismiss --revision {revision} {}", words(&rest))
            });
        };
        if let Err(code) = from_run("dismiss", priory_factory::outside::SocketLine::Dismiss) {
            return code;
        }
        let Some(factory) = load(&factory::folder(dir)) else {
            return ExitCode::FAILURE;
        };
        let sent = remote_ask(&runner, id, revision, false)
            .and_then(|_| runners::dismiss(&factory, &runner, id, revision))
            .map(|submission| {
                format!(
                    "dismiss of ask {runner}:{id} sent to {runner} as submission {submission}: it applies when {runner} reads the log"
                )
            });
        return reply("dismiss", sent);
    }
    let dismiss = match local {
        Ok(dismiss) => dismiss,
        Err(error) => return exit("dismiss", Err(error)),
    };
    let line =
        serde_json::to_string(&tools::Dismiss { dismiss, revision }).expect("a dismiss serializes");
    send("dismiss", &line)
}

/// Sends `priory handover [--revision N] ASK [--person NAME]` to the daemon: `NAME`, `me` by
/// default, hands this machine's open ask ASK to the lead its task's trigger names.
pub(crate) fn handover(args: Vec<String>) -> ExitCode {
    let Some((revision, rest)) = revised(args) else {
        return usage();
    };
    let (ask, person) = match &rest[..] {
        [ask] => (ask, listing::ME),
        [ask, flag, person] if flag == "--person" => (ask, person.as_str()),
        _ => return usage(),
    };
    let local = ask_id(ask);
    if remote_id(ask, &local).is_some() {
        return exit(
            "handover",
            Err(format!(
                "ask {ask} is another runner's: only that runner hands it to a lead"
            )),
        );
    }
    let handover = match local {
        Ok(handover) => handover,
        Err(error) => return exit("handover", Err(error)),
    };
    let line = serde_json::to_string(&priory_core::handover::Handover {
        handover,
        revision,
        person: person.to_owned(),
    })
    .expect("a handover serializes");
    send("handover", &line)
}

/// Refuses an `answer` or `dismiss` of `ask` that lacks the ask's revision, as an argument error.
/// While this machine knows the ask open, it prints the command to run, from `command` given the
/// ask's current revision.
fn unrevised(verb: &str, ask: &str, command: impl FnOnce(i64) -> String) -> ExitCode {
    let run = current_revision(ask)
        .map(|revision| format!("; run: {}", command(revision)))
        .unwrap_or_default();
    eprintln!(
        "priory {verb}: ask {ask} needs --revision N, the revision `priory asks` prints for it{run}"
    );
    ExitCode::from(2)
}

/// The revision of `ask` while it is open: this machine's ask in its state, or another runner's
/// in this machine's mirror. None when neither holds it open.
fn current_revision(ask: &str) -> Option<i64> {
    let db = state::read_only().ok()?;
    let local = match ask.bytes().all(|byte| byte.is_ascii_digit()) {
        true => ask.parse().map_err(|_| String::new()),
        false => tools::ask_named(&db, ask),
    };
    if let Some((runner, id)) = remote_id(ask, &local) {
        let mirrored = runners::mirrored(&db, &runner, id).ok()??;
        return (mirrored["state"] == "open")
            .then(|| mirrored["revision"].as_i64())
            .flatten();
    }
    tools::open_revision(&db, local.ok()?).ok()?
}

/// `words` as one shell command line's arguments: each quoted when the shell would split or expand
/// it, after `--` when one starts with `-`.
fn words(words: &[Option<&str>]) -> String {
    let words: Vec<&str> = words.iter().flatten().copied().collect();
    let quoted = words.iter().map(|word| quoted(word));
    let dashes = words.iter().any(|word| word.starts_with('-'));
    dashes
        .then(|| "--".to_owned())
        .into_iter()
        .chain(quoted)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Splits `[--revision N | --expected N] [--] ARGS` into the revision and the other arguments.
fn revised(args: Vec<String>) -> Option<(Option<i64>, Vec<String>)> {
    let (mut revision, mut rest, mut args) = (None, Vec::new(), args.into_iter());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--" => {
                rest.extend(args);
                break;
            }
            "--revision" | "--expected" if revision.is_none() => {
                revision = Some(args.next()?.parse().ok()?);
            }
            _ => rest.push(arg),
        }
    }
    Some((revision, rest))
}

/// Takes `--expected N` out of a task verb's arguments, which carry no free text.
pub(crate) fn expected(mut args: Vec<String>) -> Option<(Option<i64>, Vec<String>)> {
    let Some(at) = args.iter().position(|arg| arg == "--expected") else {
        return Some((None, args));
    };
    let revision = args.get(at + 1)?.parse().ok()?;
    args.drain(at..at + 2);
    Some((Some(revision), args))
}

/// An ask's number, or the number of the outside ask that `priory ask` named so.
pub(crate) fn ask_id(ask: &str) -> Result<i64, String> {
    // `priory ask` refuses an all-digit ID, so only one is a number.
    if let Some(id) = ask
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| ask.parse().ok())
        .flatten()
    {
        return Ok(id);
    }
    // Another runner's `RUNNER:N` goes to it unchecked when this state file does not open at once.
    let remote = ask
        .split_once(':')
        .is_some_and(|(_, id)| id.parse::<i64>().is_ok());
    let db = match remote {
        true => state::current().ok_or_else(|| format!("no ask {ask} on this machine"))?,
        false => state::open()?,
    };
    tools::ask_named(&db, ask)
}

/// `priory label [DIR] TASK wrong (--evidence URL [--happened DATE] | --clear)`: a person marks a
/// task wrong, or clears the mark. `priory label [DIR] TASK commented-wrong --clear` withdraws the
/// verdicts of its comments. It reads the factory for the records' name and revision.
pub(crate) fn label(args: Vec<String>) -> ExitCode {
    let (mut evidence, mut happened, mut clear) = (None, None, false);
    let mut words = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--clear" => clear = true,
            "--evidence" => match args.next() {
                Some(url) => evidence = Some(url),
                None => return usage(),
            },
            "--happened" => match args.next() {
                Some(date) => happened = Some(date),
                None => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => words.push(arg),
        }
    }
    let (dir, task, kind) = match &words[..] {
        [task, kind] => (None, task, kind.as_str()),
        [dir, task, kind] => (Some(dir.as_str()), task, kind.as_str()),
        _ => return usage(),
    };
    let label = match kind {
        "wrong" => label::MARKED_WRONG,
        label::COMMENTED_WRONG if clear => label::COMMENTED_WRONG,
        _ => return usage(),
    };
    let Ok(task) = task.parse() else {
        return usage();
    };
    if clear != evidence.is_none() || (clear && happened.is_some()) {
        return usage();
    }
    let Some(factory) = load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let done = intake::now().and_then(|now| {
        let mut db = state::open()?;
        let text = match &evidence {
            Some(evidence) => {
                label::mark(&mut db, &factory, task, evidence, happened.as_deref(), now)?
            }
            None => label::clear(&mut db, &factory, task, label, now)?,
        };
        println!("{text}");
        Ok(())
    });
    exit("label", done)
}

/// `priory overturn ASK TEXT`: says the auto answer to this machine's ask was wrong.
pub(crate) fn overturn(ask: &str, text: &str) -> ExitCode {
    let ask = match ask_id(ask) {
        Ok(ask) => ask,
        Err(error) => return exit("overturn", Err(error)),
    };
    let line = serde_json::to_string(&priory_core::overturn::Line {
        overturn: ask,
        text: text.to_owned(),
    })
    .expect("an overturn serializes");
    send("overturn", &line)
}
