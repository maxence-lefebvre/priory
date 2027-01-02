use priory_core::{daemon, runners, state};
use priory_factory::{factory, rules};
use priory_runtime::{eval, mcp, runtime};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

mod abbot;
mod accounts;
mod answer;
mod budget;
mod bulk;
mod claim;
mod count;
mod follow;
mod help;
mod inspect;
mod run;
mod runbook;
mod runner_list;
mod runs;
mod set_up;
mod tokens;
mod watch;

use crate::answer::consult::{consult, memories, patterns};
use crate::answer::{answer, deliver, dismiss, expected, handover, label, overturn};
use crate::inspect::bench::bench;
use crate::inspect::reports::report;
use crate::inspect::score::{calibrate, score};
use crate::inspect::{costs, evidence, grades, list, prompt_eval, recap, runs_json, trace};
use crate::run::control::{act, autopilot, hold, move_task, pause, unsay};
use crate::run::daemon::{
    gateway, intake_pre, intake_run, serve, serve_http, upgrade_probe, upgrade_startable,
};
use crate::run::requests::{add, adopt, batch, request, trigger_try};
use crate::run::{relate, subscription};
use crate::runs::gate::{memory, project_gate};
use crate::runs::hook::{hook, outside_hook, outside_mcp};
use crate::runs::journal::journal;
use crate::runs::{ask, linked, planned, progress, tldr};
use crate::set_up::check::{check, draw};
use crate::set_up::{abbots, cloud, flows, links, log, schedules, views};
use crate::watch::attach::{attach, screen};
use crate::watch::lists::{listed, pools, runners};
use crate::watch::{ack, post, quiet, search, seen, snooze, task_json, task_text, todo, wait};

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    // A run's agent may fire a person's user-wide hook, which then does nothing and stays quiet.
    // An upgrade's probe only opens copies of the databases, and the daemon starts it wherever the
    // daemon runs.
    if words.first().is_none_or(|verb| verb != "hook")
        && !words.starts_with(&["upgrade".to_owned(), "probe".to_owned()])
        && priory_factory::guard::person_verb(&words)
        && let Some(marker) = priory_runtime::peer::run_marker()
    {
        eprintln!(
            "priory {}: only a person runs it, and this shell is a run's ({marker})",
            words[0]
        );
        return ExitCode::from(2);
    }
    if words.first().is_some_and(|verb| verb == "consult")
        && let Some(marker) = priory_runtime::peer::run_marker()
    {
        eprintln!(
            "priory consult: a run consults with its consult tool, and this shell is a run's ({marker})"
        );
        return ExitCode::from(2);
    }
    if let Some(code) = help::intercept(&words) {
        return code;
    }
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|verb| verb.to_str()) {
        Some("--version" | "-V") => {
            println!("priory {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("check") => check(args.collect()),
        Some("draw") => {
            let mut words: Vec<String> = Vec::new();
            let mut since = None;
            let mut args = args.map(|arg| arg.to_string_lossy().into_owned());
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--since" => match args.next() {
                        Some(window) => since = Some(window),
                        None => return usage(),
                    },
                    _ if arg.starts_with("--") => return usage(),
                    _ => words.push(arg),
                }
            }
            match &words[..] {
                [workflow] => draw(&factory::folder(None), workflow, since.as_deref()),
                [dir, workflow] => draw(Path::new(dir), workflow, since.as_deref()),
                _ => usage(),
            }
        }
        Some("daemon") if std::env::args_os().any(|arg| arg == "--view-only") => {
            let diocese = std::env::args_os().any(|arg| arg == "--diocese");
            let dirs: Vec<_> = args
                .filter(|arg| *arg != "--view-only" && *arg != "--diocese")
                .collect();
            let dir = match dirs.as_slice() {
                [] => factory::folder(None),
                [dir] if *dir != "--once" => PathBuf::from(dir),
                _ => return usage(),
            };
            serve(
                "daemon",
                &dir,
                |factory, _, metrics| daemon::view_only(factory, diocese, metrics),
                false,
            )
        }
        Some("intake") if std::env::args_os().nth(2).is_some_and(|arg| arg == "pre") => {
            intake_pre(args.skip(1).map(|arg| arg.to_string_lossy().into_owned()).collect())
        }
        Some(verb @ ("intake" | "daemon")) => {
            let (once, dirs): (Vec<_>, Vec<_>) = args.partition(|arg| arg == "--once");
            let dir = match dirs.as_slice() {
                [] => factory::folder(None),
                [dir] => PathBuf::from(dir),
                _ => return usage(),
            };
            if verb == "intake"
                && once.is_empty()
                && let Err(error) = priory_runtime::upgrade::admit(&runtime::home(), false)
            {
                return exit("intake", Err(error));
            }
            let run = if verb == "intake" {
                intake_run
            } else {
                daemon::run
            };
            serve(verb, &dir, run, !once.is_empty())
        }
        Some("upgrade") => {
            let args: Vec<String> = args.map(|arg| arg.to_string_lossy().into_owned()).collect();
            let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                ["resume"] => priory_core::swap::resume(&priory_core::swap::genuine),
                ["retry", version] => priory_core::upgrade::retry(version),
                ["probe", dir] => upgrade_probe(Path::new(dir)),
                ["startable", dir] => upgrade_startable(Path::new(dir), None),
                ["startable", dir, bound] => upgrade_startable(Path::new(dir), Some(bound)),
                ["--rollback"] => priory_core::upgrade::roll_back(false),
                ["--rollback", "--yes"] => priory_core::upgrade::roll_back(true),
                ["--release", version] => priory_core::upgrade::stage_release(version),
                [path] if !matches!(path, "retry" | "probe" | "startable") && !path.starts_with('-') => {
                    priory_core::upgrade::stage_build(Path::new(path))
                }
                _ => return usage(),
            };
            exit("upgrade", done)
        }
        Some("batch") => batch(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("add") => add(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("request") => request(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("adopt") => adopt(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("trigger") if std::env::args_os().nth(2).is_some_and(|arg| arg == "try") => {
            trigger_try(args.skip(1).map(|arg| arg.to_string_lossy().into_owned()).collect())
        }
        Some("post") => post(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some(verb @ ("inbox" | "tasks" | "asks" | "desk" | "queue")) => {
            listed(verb, args.map(|arg| arg.to_string_lossy().into_owned()).collect())
        }
        Some("wait") => wait(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("abbot") => abbot::run(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("abbots") => abbots(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("schedules") => {
            schedules(args.map(|arg| arg.to_string_lossy().into_owned()).collect())
        }
        Some("links") => links(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("flows") => flows(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("views") => views(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("todo") => todo(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("deliver") => deliver(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("snooze") => snooze(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("ack") => ack(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("gateway") => gateway(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("serve") => serve_http(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("runs") => match (args.next(), args.next()) {
            (None, _) => list(
                "id\ttask\tstep\ttmux\tsession\tstarted\tended\tend\tkit\tcommit\tmemories\tsandbox\taccount",
                "SELECT id, task, step, tmux, coalesce(thread, session), started, ended, ended_as, kit_hash,
                   kit_commit, memories_commit, sandbox,
                   coalesce((SELECT name FROM run_accounts WHERE run = runs.id), 'main')
                 FROM runs ORDER BY id",
            ),
            (Some(flag), None) if flag == "--json" => runs_json(),
            _ => usage(),
        },
        Some("outbox") => list(
            "id\ttask\trun\tstate\ttext",
            "SELECT id, task, run, state, replace(text, char(10), '\\n') FROM outbox ORDER BY id",
        ),
        Some("waits") => list(
            "id\ttask\trun\tkind\ton\tcreated",
            "SELECT id, task, run, kind, coalesce(resource, until, 'task ' || target,
               printf('%.1f GB free', bytes / 1073741824.0)), created
             FROM waits WHERE fired IS NULL AND withdrawn IS NULL ORDER BY id",
        ),
        Some("attach") => attach(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("screen") => screen(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("trace") => trace(),
        Some("recap") => recap(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("report") => report(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("costs") => costs(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("grades") => grades(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("calibrate") => calibrate(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("score") => score(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("bench") => bench(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("cases") => crate::inspect::cases::cases(
            args.map(|arg| arg.to_string_lossy().into_owned())
                .collect(),
        ),
        Some("improve") => crate::inspect::improve::improve(
            args.map(|arg| arg.to_string_lossy().into_owned())
                .collect(),
        ),
        Some("move") => move_task(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("preview") => run::preview(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some(verb @ ("resume" | "cancel" | "revive" | "fresh" | "release" | "say")) => act(
            verb,
            args.map(|arg| arg.to_string_lossy().into_owned()).collect(),
            None,
            false,
        ),
        Some("unsay") => unsay(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("quiet") => quiet(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("accounts") => {
            accounts::accounts(args.map(|arg| arg.to_string_lossy().into_owned()).collect())
        }
        Some("budget") => {
            budget::budget(args.map(|arg| arg.to_string_lossy().into_owned()).collect())
        }
        Some("pause") => pause(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("autopilot") => {
            autopilot(args.map(|arg| arg.to_string_lossy().into_owned()).collect())
        }
        Some("seen") => seen(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("unpause") => match args.next() {
            None => {
                let unpaused = state::open()
                    .and_then(|db| state::unpause(&db).map_err(|error| error.to_string()));
                exit("unpause", unpaused.map(|text| println!("{text}")))
            }
            Some(_) => usage(),
        },
        Some("hold") => hold(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("pools") => pools(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("runners") => runners(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("actions") => list(
            "id\ttask\tstep\taction\tstatus\tpull_request\tcommit\terror\tstdout\tstderr",
            "SELECT id, task, step, action, status, pull_request, commit_sha,
             replace(replace(error, '\\', '\\\\'), char(10), '\\n'),
             replace(replace(stdout, '\\', '\\\\'), char(10), '\\n'),
             replace(replace(stderr, '\\', '\\\\'), char(10), '\\n') FROM actions ORDER BY id",
        ),
        Some("task") => match (args.next(), args.next(), args.next()) {
            (Some(task), Some(flag), None) if flag == "--json" => task_json(&task.to_string_lossy()),
            (Some(task), None, None) => task_text(&task.to_string_lossy()),
            _ => usage(),
        },
        Some(verb @ ("subscribe" | "unsubscribe")) => {
            match expected(args.map(|arg| arg.to_string_lossy().into_owned()).collect()) {
                Some((revision, args)) if revision.is_none() || verb == "subscribe" => {
                    match &args[..] {
                        [task, resource] => subscription(verb, task, resource, revision),
                        _ => usage(),
                    }
                }
                _ => usage(),
            }
        }
        Some("label") => label(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("patterns") => patterns(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("relate") => relate(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("tldr") => match (args.next(), args.next(), args.next()) {
            (Some(task), Some(text), None) => tldr(&task.to_string_lossy(), &text.to_string_lossy()),
            _ => usage(),
        },
        Some("progress") => match (args.next(), args.next(), args.next()) {
            (Some(task), Some(fields), None) => {
                progress(&task.to_string_lossy(), &fields.to_string_lossy())
            }
            _ => usage(),
        },
        Some("search") => search(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("memory") => memory(args.collect()),
        Some("sandbox") => runs::sandbox::sandbox(args.collect()),
        Some("cloud") => cloud(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("log") => log(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("memories") => memories(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("journal") => journal(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("gate") if args.next().is_none() => project_gate(),
        Some("evidence") => evidence(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("answer") => answer(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("overturn") => match (args.next(), args.next(), args.next()) {
            (Some(ask), Some(text), None) => {
                overturn(&ask.to_string_lossy(), &text.to_string_lossy())
            }
            _ => usage(),
        },
        Some("claim") => claim::run(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("runbook") => {
            runbook::run(args.map(|arg| arg.to_string_lossy().into_owned()).collect())
        }
        Some("count") => count::run(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("give") => {
            let mut args: Vec<String> = args.map(|arg| arg.to_string_lossy().into_owned()).collect();
            let before = args.len();
            args.retain(|arg| arg != "--force");
            let force = args.len() < before;
            let (dir, key, runner) = match &args[..] {
                [key, runner] => (None, key, runner),
                [dir, key, runner] => (Some(dir.as_str()), key, runner),
                _ => return usage(),
            };
            let Some(factory) = load(&factory::folder(dir)) else {
                return ExitCode::FAILURE;
            };
            let gift = runners::Gift {
                key,
                to: runner,
                from: None,
                force,
                filters: None,
                call: None,
                by: "cli",
            };
            let names: Vec<String> = factory.runners.keys().cloned().collect();
            reply(
                "give",
                state::read_only().and_then(|db| {
                    runners::give(factory.log(), &names, &db, &gift).map_err(String::from)
                }),
            )
        }
        Some("dismiss") => dismiss(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("handover") => handover(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("consult") => consult(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("ask") => {
            let args: Vec<String> = args.map(|arg| arg.to_string_lossy().into_owned()).collect();
            match planned(&args).and_then(|(args, plans)| Some((linked(&args)?, plans))) {
                Some(((rest, links), plans)) if rest.len() == 2 => {
                    ask(&rest[0], &rest[1], &links, &plans)
                }
                _ => usage(),
            }
        }
        Some("mcp") => match (args.next(), args.next(), args.next()) {
            (Some(flag), None, None) if flag == "--outside" => outside_mcp(),
            (Some(flag), Some(session), first) if flag == "--session" => {
                let mut debate = false;
                let mut gives_up = false;
                let mut set = mcp::Tools::Worker;
                for flag in first.into_iter().chain(args.by_ref()) {
                    let flag = flag.to_string_lossy();
                    match mcp::Tools::of_flag(&flag) {
                        _ if flag == "--debate" && !debate => debate = true,
                        _ if flag == "--gives-up" && !gives_up => gives_up = true,
                        Some(picked) if set == mcp::Tools::Worker => set = picked,
                        _ => return usage(),
                    }
                }
                let session = session.to_string_lossy();
                exit("mcp", mcp::serve(&session, set, debate, gives_up))
            }
            (Some(flag), Some(log), describe) if flag == "--eval" => {
                let rest: Vec<String> = describe
                    .into_iter()
                    .chain(args)
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect();
                let describe = match rest.as_slice() {
                    [] => None,
                    [flag, tool, text] if flag == "--describe" => Some((tool.as_str(), text.as_str())),
                    _ => return usage(),
                };
                exit("mcp", eval::serve(Path::new(&log), describe))
            }
            _ => usage(),
        },
        Some("eval") => prompt_eval(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("hook") => match (args.next(), args.next(), args.next()) {
            (Some(event), None, None) => hook(&event.to_string_lossy()),
            (Some(event), Some(flag), None) if event == "PreToolUse" && flag == "--outside" => {
                outside_hook()
            }
            (Some(event), Some(flag), None) if event == "SessionEnd" && flag == "--outside" => {
                claim::session_ended()
            }
            _ => usage(),
        },
        _ => usage(),
    }
}

pub(crate) fn usage() -> ExitCode {
    help::usage()
}

/// The factory, or `None` after printing its problems.
pub(crate) fn load(dir: &Path) -> Option<factory::Factory> {
    rules::validated(dir)
        .inspect_err(|problems| {
            for problem in problems {
                eprintln!("{problem}");
            }
        })
        .ok()
}

/// `word` as one shell word, in single quotes unless every character is plainly safe.
pub(crate) fn shell_word(word: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "-_./:@%+,".contains(c);
    if !word.is_empty() && word.chars().all(safe) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

pub(crate) fn exit(verb: &str, done: Result<(), String>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("priory {verb}: {error}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn reply(verb: &str, done: Result<String, String>) -> ExitCode {
    match done {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => exit(verb, Err(error)),
    }
}

/// `word` as one shell word.
pub(crate) fn quoted(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:@%+=,".contains(c));
    match plain {
        true => word.to_owned(),
        false => format!("'{}'", word.replace('\'', "'\\''")),
    }
}

/// Sends `line` to the daemon and prints its reply.
pub(crate) fn send(verb: &str, line: &str) -> ExitCode {
    let reply =
        runtime::call_through_restart(&runtime::home(), line, runtime::REPLY).and_then(|reply| {
            serde_json::from_str::<Result<String, String>>(&reply)
                .map_err(|error| format!("unreadable reply {reply:?}: {error}"))?
        });
    match reply {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("priory {verb}: {error}");
            ExitCode::FAILURE
        }
    }
}
