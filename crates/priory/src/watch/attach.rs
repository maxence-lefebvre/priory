//! `priory attach` and `priory screen`: open or read a task's terminal.

use crate::{exit, follow, load, shell_word, usage};
use priory_core::{state, tools};
use priory_factory::factory;
use priory_runtime::runtime;
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

/// Attaches this terminal to the tmux session of a task's live run, or of one run, or prints the
/// command that would. tmux keeps owning the session. `--follow` attaches to each of a task's runs.
pub(crate) fn attach(args: Vec<String>) -> ExitCode {
    let (mut target, mut print, mut read_only, mut follow) = (None, false, false, false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--print" => print = true,
            "--read-only" => read_only = true,
            "--follow" => follow = true,
            "--run" if target.is_none() => match args.next().map(|run| run.parse()) {
                Some(Ok(run)) => target = Some(state::Attach::Run(run)),
                _ => return usage(),
            },
            _ if target.is_none() => match arg.parse() {
                Ok(task) => target = Some(state::Attach::Task(task)),
                Err(_) => return usage(),
            },
            _ => return usage(),
        }
    }
    let Some(target) = target else {
        return usage();
    };
    if follow {
        let state::Attach::Task(task) = target else {
            return exit(
                "attach",
                Err("--follow follows a task; name TASK, not --run".into()),
            );
        };
        if !read_only {
            return exit(
                "attach",
                Err(
                    "--follow needs --read-only: following never wakes a task or types into it"
                        .into(),
                ),
            );
        }
        return exit(
            "attach",
            if print {
                follow::print(task)
            } else {
                follow::follow(task)
            },
        );
    }
    let found = state::open().and_then(|db| {
        let pane = |run: state::Attached| {
            runtime::attach(&run.tmux, &run.session, read_only)
                .map(|command| (run.id, command))
                .ok_or_else(|| state::no_pane(&run))
        };
        let live = state::live_run(&db, &target);
        if live.is_err()
            && let Some(kept) = state::kept_run(&db, &target)?
        {
            if !read_only {
                return Err(format!(
                    "run {} of task {} is kept between wakes, and no one types into a kept run; attach with --read-only to watch it",
                    kept.id, kept.task
                ));
            }
            return pane(kept);
        }
        match (live, target) {
            (Err(_), state::Attach::Task(task)) if state::wakeable(&db, task)? => {
                if read_only {
                    return Err(format!(
                        "task {task} is asleep, with no live run; run priory attach {task} to wake it"
                    ));
                }
                wake(task, |run| pane(run).ok())
            }
            (live, _) => live.and_then(pane),
        }
    });
    let (run, command) = match found {
        Ok(found) => found,
        Err(error) => return exit("attach", Err(error)),
    };
    if !read_only {
        let issued = priory_core::keyboard::AttachLine {
            attach_issued: priory_core::keyboard::Attach {
                run,
                printed: print,
            },
        };
        let line = serde_json::to_string(&issued).expect("a socket line serializes");
        // tmux owns the session, so a person attaches even when nothing can record it.
        let recorded = runtime::call(&runtime::home(), &line, runtime::REPLY).and_then(|reply| {
            serde_json::from_str::<Result<String, String>>(&reply)
                .map_err(|_| format!("unreadable reply {reply:?}"))?
                .map(drop)
        });
        match recorded {
            Err(error) if error.starts_with(runtime::NO_DAEMON) => {
                eprintln!("priory attach: not recorded: no priory daemon listens; attaching anyway")
            }
            Err(error) => eprintln!("priory attach: not recorded: {error}"),
            Ok(()) => {}
        }
    }
    if print {
        let quoted: Vec<_> = command.iter().map(|word| shell_word(word)).collect();
        println!("{}", quoted.join(" "));
        return ExitCode::SUCCESS;
    }
    use std::os::unix::process::CommandExt;
    let error = Command::new(&command[0]).args(&command[1..]).exec();
    exit("attach", Err(format!("{}: {error}", command[0])))
}

/// How long `priory attach` waits for the run that wakes an asleep task, which may wait for room.
const WAKING: Duration = Duration::from_secs(120);

/// Asks the daemon to wake the asleep `task`, then waits for its new run to show `found`.
fn wake<T>(task: i64, found: impl Fn(state::Attached) -> Option<T>) -> Result<T, String> {
    let line = serde_json::to_string(&tools::Act {
        act: "wake".to_owned(),
        task,
        step: None,
        hold: None,
        text: None,
        pull_request: None,
        resume: false,
        expected: None,
        now: false,
        prompt: None,
        say: None,
    })
    .expect("an action serializes");
    runtime::call(&runtime::home(), &line, runtime::REPLY).and_then(|reply| {
        serde_json::from_str::<Result<String, String>>(&reply)
            .map_err(|_| format!("unreadable reply {reply:?}"))?
    })?;
    eprintln!("priory attach: waking task {task}");
    let db = state::open()?;
    let deadline = Instant::now() + WAKING;
    loop {
        let live = state::live_run(&db, &state::Attach::Task(task));
        let live = match live {
            Ok(run) => match found(run) {
                Some(found) => return Ok(found),
                None => Ok(()),
            },
            Err(why) => Err(why),
        };
        if Instant::now() > deadline {
            let why = live
                .err()
                .unwrap_or_else(|| format!("task {task} shows no pane yet"));
            return Err(format!("no run started in {} s: {why}", WAKING.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Prints the screen of a task's live run, or of one run, after up to `--history` rows of its
/// scrollback, as `GET /api/runs/{id}/screen` shows it. It hides the secret shapes and the values of
/// the secret variables of the factory in `DIR`, or the default ones without it.
pub(crate) fn screen(args: Vec<String>) -> ExitCode {
    let (mut run, mut json, mut history, mut positional) = (None, false, 0, Vec::new());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--history" => match args.next().map(|rows| rows.parse::<usize>()) {
                Some(Ok(rows)) => history = rows.min(priory_core::screen::HISTORY),
                _ => return usage(),
            },
            "--run" if run.is_none() => match args.next().map(|run| run.parse()) {
                Some(Ok(id)) => run = Some(id),
                _ => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => positional.push(arg),
        }
    }
    let task = |task: &String| task.parse().ok().map(state::Attach::Task);
    let (dir, target) = match (run, &positional[..]) {
        (Some(run), []) => (None, Some(state::Attach::Run(run))),
        (Some(run), [dir]) => (Some(dir), Some(state::Attach::Run(run))),
        (None, [one]) => (None, task(one)),
        (None, [dir, one]) => (Some(dir), task(one)),
        _ => return usage(),
    };
    let Some(target) = target else {
        return usage();
    };
    let factory = match factory::named_folder(dir.map(String::as_str)) {
        Some(dir) => match load(&dir) {
            Some(factory) => factory,
            None => return ExitCode::FAILURE,
        },
        None => factory::Factory::default(),
    };
    let secrets = priory_core::screen::secrets(&factory.secret_envs());
    let read = state::open().and_then(|db| {
        priory_core::screen::read(&db, &target, &secrets, history).map_err(String::from)
    });
    let colours = std::io::IsTerminal::is_terminal(&std::io::stdout());
    exit(
        "screen",
        read.map(|screen| match json {
            true => println!("{screen}"),
            false => screen["lines"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|line| line.as_str().unwrap_or_default())
                .for_each(|line| match colours {
                    true => println!("{line}"),
                    false => println!("{}", priory_core::screen::plain(line)),
                }),
        }),
    )
}
