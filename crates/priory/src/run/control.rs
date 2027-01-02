//! `priory pause`, `autopilot`, `move`, `hold` and the actions on a running task, `say` among them.

use crate::answer::{expected, remote_generation};
use crate::{bulk, exit, load, reply, send, usage};
use priory_core::{autopilot, runners, state, targets, tools};
use priory_factory::factory;
use priory_intake::intake;
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// `priory autopilot on|off|status|report`: what a person lets the daemon answer for a while.
pub(crate) fn autopilot(args: Vec<String>) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match &args[..] {
        ["on", flags @ ..] => autopilot_on(flags),
        ["off"] => autopilot_off(None),
        ["off", dir] if !dir.starts_with('-') => autopilot_off(Some(dir)),
        [] | ["status"] | ["status", "--json"] => exit(
            "autopilot",
            state::read_only()
                .and_then(|db| autopilot::status(&db).map_err(|error| error.to_string()))
                .map(|status| match args.len() {
                    2 => state::emit(&status.to_string()),
                    _ => state::emit(
                        &autopilot::line(&status).unwrap_or_else(|| "autopilot is off".to_owned()),
                    ),
                }),
        ),
        ["report", rest @ ..] => {
            let json = rest.contains(&"--json");
            let rest: Vec<_> = rest.iter().filter(|arg| **arg != "--json").collect();
            let window = match &rest[..] {
                [] => None,
                [id] => match id.parse() {
                    Ok(id) => Some(id),
                    Err(_) => return usage(),
                },
                _ => return usage(),
            };
            // The report needs no factory: one that loads lets it check each command's step.
            let (found, problems) = factory::load(&factory::folder(None));
            let known =
                Some(found).filter(|found| problems.is_empty() && !found.workflows.is_empty());
            let report = state::read_only()
                .and_then(|db| {
                    autopilot::report(&db, window, known.as_ref())
                        .map_err(|error| error.to_string())
                })
                .and_then(|found| {
                    found.ok_or_else(|| match window {
                        Some(id) => format!("there is no autopilot window {id}"),
                        None => "autopilot was never on".to_owned(),
                    })
                });
            exit(
                "autopilot",
                report.map(|report| match json {
                    true => state::emit(&report.to_string()),
                    false => autopilot::print(&report),
                }),
            )
        }
        _ => usage(),
    }
}

fn autopilot_on(flags: &[&str]) -> ExitCode {
    let (mut span, mut at, mut level, mut lanes, mut dir) = (None, None, None, Vec::new(), None);
    let mut flags = flags.iter().copied();
    while let Some(flag) = flags.next() {
        let slot = match flag {
            "--for" => &mut span,
            "--until" => &mut at,
            "--level" => &mut level,
            "--lane" => match flags.next() {
                Some(lane) if priory_factory::lanes::well_formed(lane) => {
                    lanes.push(lane.to_owned());
                    continue;
                }
                Some(lane) => {
                    let why = format!("--lane `{lane}` is not a lane such as `team/theme`");
                    return exit("autopilot on", Err(why));
                }
                None => return usage(),
            },
            _ if dir.is_none() && !flag.starts_with('-') => {
                dir = Some(flag);
                continue;
            }
            _ => return usage(),
        };
        match flags.next() {
            Some(value) if slot.is_none() => *slot = Some(value),
            _ => return usage(),
        }
    }
    let level = match level.unwrap_or("high") {
        "high" => factory::Confidence::High,
        "medium" => factory::Confidence::Medium,
        _ => return usage(),
    };
    if span.is_some() && at.is_some() {
        return usage();
    }
    let Some(factory) = load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let turned = (|| {
        let role = autopilot::role(&factory, priory_runtime::room::hostname().as_deref())?;
        let now = jiff::Timestamp::now();
        let setting = autopilot::Setting {
            until: autopilot::until(span, at, now, factory.autopilot_timezone())?,
            level,
            lanes,
        };
        let mut db = state::open()?;
        autopilot::unused(&db, &factory, &setting.lanes)?;
        let message = autopilot::message(Some(&setting));
        let queued = role == autopilot::Role::Runner;
        if role == autopilot::Role::Viewer {
            autopilot::barred(&db, &message)?;
            autopilot::publish_on(&factory, &message)?;
            autopilot::set(&mut db, Some(&setting), &message, queued).map_err(|why| {
                format!("{why}. The log holds it: run `priory autopilot off` to be sure")
            })?;
        } else {
            autopilot::set(&mut db, Some(&setting), &message, queued)?;
        }
        let status = autopilot::status(&db).map_err(|error| error.to_string())?;
        autopilot::line(&status).ok_or_else(|| "autopilot ended at once".to_owned())
    })();
    exit("autopilot on", turned.map(|line| println!("{line}")))
}

/// Off takes effect in this state file first, whatever the factory or the log, so neither keeps
/// autopilot on. Other runners that cannot be told fail the command.
fn autopilot_off(dir: Option<&str>) -> ExitCode {
    let turned = state::open().and_then(|mut db| {
        let factory = load(&factory::folder(dir));
        let host = priory_runtime::room::hostname();
        let off = autopilot::off(&mut db, factory.as_ref(), host.as_deref())?;
        println!("{}", off.ok);
        off.untold.map_or(Ok(()), |why| {
            Err(format!(
                "it is off here, and no other runner was told: {why}"
            ))
        })
    });
    exit("autopilot off", turned)
}

/// `priory pause [REASON] [--until TIME | --for DURATION]`: TIME is the next `HH:MM` on this
/// machine's clock or an RFC 3339 instant, and DURATION a span such as `2h`.
pub(crate) fn pause(args: Vec<String>) -> ExitCode {
    let (mut reason, mut at, mut span) = (None, None, None);
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        let (slot, value) = match arg {
            "--until" => (&mut at, args.next()),
            "--for" => (&mut span, args.next()),
            flag if flag.starts_with("--") => return usage(),
            text => (&mut reason, Some(text)),
        };
        match value {
            Some(value) if slot.replace(value).is_none() => {}
            _ => return usage(),
        }
    }
    let paused = (|| {
        let until = match (span, at) {
            (Some(_), Some(_)) => return Err("give --until or --for, not both".to_owned()),
            (None, None) => None,
            (span, at) => {
                let end = autopilot::until(span, at, intake::now()?, jiff::tz::TimeZone::system())?;
                Some(end.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
            }
        };
        let db = state::open()?;
        state::pause(&db, reason, until.as_deref()).map_err(|error| error.to_string())
    })();
    exit("pause", paused.map(|text| println!("{text}")))
}

/// Sets a task's band and its place in the band's person order.
pub(crate) fn move_task(args: Vec<String>) -> ExitCode {
    if bulk::names_lane(&args) {
        return bulk::lane_verb("move", args);
    }
    let Some((expected, args)) = expected(args) else {
        return usage();
    };
    let mut args = args.into_iter();
    let Some(Ok(task)) = args.next().map(|task| task.parse()) else {
        return usage();
    };
    let (mut band, mut place) = (None, None);
    while let Some(flag) = args.next() {
        let mut task = || args.next().and_then(|task| task.parse().ok());
        let parsed = match flag.as_str() {
            "--band" if band.is_none() => {
                band = args.next();
                band.is_some()
            }
            _ if place.is_some() => false,
            "--top" => {
                place = Some(state::Place::Top);
                true
            }
            "--before" => {
                place = task().map(state::Place::Before);
                place.is_some()
            }
            "--after" => {
                place = task().map(state::Place::After);
                place.is_some()
            }
            _ => false,
        };
        if !parsed {
            return usage();
        }
    }
    if band.is_none() && place.is_none() {
        return usage();
    }
    let moved = state::open()
        .and_then(|mut db| state::move_task(&mut db, task, band.as_deref(), place, expected));
    exit("move", moved)
}

/// Sends `priory unsay TASK PROMPT` to the daemon, which takes back the say the task keeps. With
/// `[DIR] (KEY | RUNNER:KEY) SAY` it takes back the say `<runner>:<prompt>` on whichever runner
/// holds the key.
pub(crate) fn unsay(args: Vec<String>) -> ExitCode {
    let (dir, task, prompt) = match &args[..] {
        [task, prompt] => (None, task, prompt),
        [dir, task, prompt] => (Some(dir.as_str()), task, prompt),
        _ => return usage(),
    };
    let (Ok(task), Ok(prompt)) = (task.parse(), prompt.parse()) else {
        return unsay_by_key(dir, task, prompt);
    };
    if dir.is_some() {
        return usage();
    }
    let line = serde_json::to_string(&tools::Act {
        act: "unsay".to_owned(),
        task,
        step: None,
        hold: None,
        text: None,
        pull_request: None,
        resume: false,
        expected: None,
        now: false,
        prompt: Some(prompt),
        say: None,
    })
    .expect("an action serializes");
    send("unsay", &line)
}

/// Takes back the say `say`, `<runner>:<prompt>`, of the task of `task`, a key or `RUNNER:KEY`.
fn unsay_by_key(dir: Option<&str>, task: &str, say: &str) -> ExitCode {
    let named = |(runner, prompt): (&str, &str)| {
        let prompt = prompt.strip_prefix("late/").unwrap_or(prompt);
        !runner.is_empty() && prompt.parse::<i64>().is_ok()
    };
    if !say.split_once(':').is_some_and(named) {
        return usage();
    }
    let Some(factory) = load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    match say_target(&factory, task) {
        Ok(targets::Target::Local(task)) => {
            let line = serde_json::to_string(&tools::Act {
                act: "unsay".to_owned(),
                task,
                step: None,
                hold: None,
                text: None,
                pull_request: None,
                resume: false,
                expected: None,
                now: false,
                prompt: None,
                say: Some(say.to_owned()),
            })
            .expect("an action serializes");
            send("unsay", &line)
        }
        Ok(targets::Target::Remote { runner, key }) => {
            remote_and_wait(&factory, "unsay", &runner, &key, None, None, Some(say))
        }
        Err(error) => exit("unsay", Err(error)),
    }
}

/// Sends `priory hold TASK --reason TEXT [CONDITION]` to the daemon, which applies it.
pub(crate) fn hold(args: Vec<String>) -> ExitCode {
    if bulk::names_lane(&args) {
        return bulk::lane_verb("hold", args);
    }
    let mut args = args.into_iter();
    let Some(task) = args.next() else {
        return usage();
    };
    let mut hold = factory::Hold::default();
    let (mut reason, mut task) = (None, vec![task]);
    let mut now = false;
    let (mut deployed, mut environment, mut then, mut give_up) = (None, None, None, None);
    while let Some(flag) = args.next() {
        if flag == "--now" {
            now = true;
            continue;
        }
        if flag == "--blockers" {
            hold.blockers = true;
            continue;
        }
        let Some(value) = args.next() else {
            return usage();
        };
        match flag.as_str() {
            "--reason" => reason = Some(value),
            "--until" if hold.until.is_none() => hold.until = Some(value),
            "--after" => match value.parse() {
                Ok(other) => hold.after.push(other),
                Err(error) => {
                    eprintln!("priory hold: {error}");
                    return ExitCode::FAILURE;
                }
            },
            "--after-merge" => match value.parse() {
                Ok(other) => hold.after_merge.push(other),
                Err(_) => {
                    eprintln!("priory hold: --after-merge takes a task id, not {value:?}");
                    return ExitCode::FAILURE;
                }
            },
            "--merge" => hold.merge.push(value),
            "--if-closed" => hold.if_closed = Some(value),
            "--deployed" if deployed.is_none() => deployed = Some(value),
            "--environment" if environment.is_none() => environment = Some(value),
            "--then" if then.is_none() => then = Some(value),
            "--give-up-days" if give_up.is_none() => give_up = Some(value),
            "--expected" if task.len() == 1 => task.extend([flag, value]),
            _ => return usage(),
        }
    }
    let Some(reason) = reason else {
        return usage();
    };
    match (deployed, environment) {
        (Some(reference), Some(environment)) => {
            match factory::Deployed::from_flags(
                &reference,
                environment,
                then.as_deref(),
                give_up.as_deref(),
            ) {
                Ok(deployed) => hold.deployed = Some(deployed),
                Err(error) => {
                    eprintln!("priory hold: {error}");
                    return ExitCode::FAILURE;
                }
            }
        }
        (None, None) if then.is_none() && give_up.is_none() => {}
        _ => return usage(),
    }
    hold.reason = reason;
    act("hold", task, Some(hold), now)
}

/// Sends `priory resume`, `cancel`, `revive TASK [--step STEP]`, `release`, `say [--generation N] TASK TEXT` or `hold` for one task to
/// the daemon, which applies it. Each but `hold` also takes `[DIR] RUNNER:KEY [--generation N]`,
/// another runner's task, which it publishes on the log for that runner to apply.
pub(crate) fn act(
    act: &str,
    mut args: Vec<String>,
    hold: Option<factory::Hold>,
    now: bool,
) -> ExitCode {
    if act == "release" && bulk::names_lane(&args) {
        return bulk::lane_verb(act, args);
    }
    // Taken first, so a text such as `--step` stays text.
    let text = match act {
        "say" if (2..=5).contains(&args.len()) => args.pop(),
        "say" => return usage(),
        _ => None,
    };
    let generation = match args.iter().position(|arg| arg == "--generation") {
        Some(flag) if hold.is_none() => match args.get(flag + 1).map(|value| value.parse()) {
            Some(Ok(generation)) => {
                args.drain(flag..flag + 2);
                Some(generation)
            }
            _ => return usage(),
        },
        Some(_) => return usage(),
        None => None,
    };
    let (expected, mut args) = match act {
        "hold" | "release" | "cancel" => match expected(args) {
            Some(split) => split,
            None => return usage(),
        },
        _ => (None, args),
    };
    let step = match args.iter().position(|arg| arg == "--step") {
        Some(flag) if act == "revive" && flag + 1 < args.len() => args.drain(flag..flag + 2).nth(1),
        Some(_) => return usage(),
        None => None,
    };
    let remote = match &args[..] {
        [task] if task.parse::<i64>().is_err() => Some((None, task)),
        [dir, task] => Some((Some(dir.as_str()), task)),
        _ => None,
    };
    if act == "fresh" && remote.is_some() {
        return usage();
    }
    if let Some((dir, task)) = remote.filter(|_| hold.is_none()) {
        if act == "say" {
            let Some(factory) = load(&factory::folder(dir)) else {
                return ExitCode::FAILURE;
            };
            return match say_target(&factory, task) {
                Ok(targets::Target::Local(task)) => {
                    if let Err(error) = local_generation(task, generation) {
                        return exit(act, Err(error));
                    }
                    let line = serde_json::to_string(&tools::Act {
                        act: act.to_owned(),
                        task,
                        step: None,
                        hold: None,
                        text,
                        pull_request: None,
                        resume: false,
                        expected: None,
                        now,
                        prompt: None,
                        say: None,
                    })
                    .expect("an action serializes");
                    send(act, &line)
                }
                Ok(targets::Target::Remote { runner, key }) => remote_and_wait(
                    &factory,
                    "say",
                    &runner,
                    &key,
                    generation,
                    text.as_deref(),
                    None,
                ),
                Err(error) => exit(act, Err(error)),
            };
        }
        let Some((runner, key)) = task.split_once(':') else {
            return usage();
        };
        if act == "cancel" && generation.is_none() && expected.is_none() {
            let Some(factory) = load(&factory::folder(dir)) else {
                return ExitCode::FAILURE;
            };
            // A key's source can be a runner's name too.
            let waits =
                state::read_only().is_ok_and(|db| runners::waits(&db, task).unwrap_or(false));
            if waits || !factory.runners.contains_key(runner) {
                return reply(act, drop_waiting(&factory, task));
            }
        }
        if expected.is_some() {
            return exit(
                act,
                Err(format!(
                    "task {task} is another runner's: name its --generation N, not --expected"
                )),
            );
        }
        let Some(factory) = load(&factory::folder(dir)) else {
            return ExitCode::FAILURE;
        };
        let sent = runners::known(&factory, runner)
            .and_then(|()| remote_generation(runner, key, generation))
            .and_then(|generation| {
                let sent = runners::TaskAct {
                    act,
                    runner,
                    key,
                    generation,
                    text: text.as_deref(),
                    step: step.as_deref(),
                    say: None,
                    by: "cli",
                };
                runners::act(factory.log(), &sent).map_err(|why| why.said("task"))
            })
            .map(|submission| {
                format!(
                    "{act} of task {task} sent to {runner} as submission {submission}: it applies when {runner} reads the log"
                )
            });
        return reply(act, sent);
    }
    if generation.is_some() && act != "say" {
        return usage();
    }
    let [task] = &args[..] else {
        return usage();
    };
    let Ok(task) = task.parse() else {
        return usage();
    };
    if let Err(error) = local_generation(task, generation) {
        return exit(act, Err(error));
    }
    let line = serde_json::to_string(&tools::Act {
        act: act.to_owned(),
        task,
        step,
        hold,
        text,
        pull_request: None,
        resume: false,
        expected,
        now,
        prompt: None,
        say: None,
    })
    .expect("an action serializes");
    send(act, &line)
}

/// Refuses a `--generation N` that is not this machine's `task`'s generation now.
fn local_generation(task: i64, generation: Option<i64>) -> Result<(), String> {
    let Some(sent) = generation else {
        return Ok(());
    };
    let db = state::read_only()?;
    targets::at_generation(&db, task, sent).map_err(|error| error.to_string())?
}

/// The task `priory say` names: a task key on any runner, else `RUNNER:KEY`. A machine whose state
/// file does not open reads it as `RUNNER:KEY`.
fn say_target(factory: &factory::Factory, task: &str) -> Result<targets::Target, String> {
    let Some(db) = state::current() else {
        let Some((runner, key)) = task.split_once(':') else {
            return Err(format!("no task has key {task} on this machine"));
        };
        runners::known(factory, runner)?;
        return Ok(targets::Target::Remote {
            runner: runner.to_owned(),
            key: key.to_owned(),
        });
    };
    targets::resolve(&db, |runner| factory.runners.contains_key(runner), task)
        .map_err(|error| error.to_string())?
}

/// How long `priory say` and `unsay` wait for another runner to apply or refuse what they sent.
const SAY_WAIT: Duration = Duration::from_secs(15);

/// Publishes a say or an unsay of `say` for runner `runner`'s task of `key`, then waits a while for
/// that runner's outcome, which this machine's daemon reads from the log, unless that runner is not
/// alive. A refusal fails with the owner's reason.
fn remote_and_wait(
    factory: &factory::Factory,
    act: &str,
    runner: &str,
    key: &str,
    generation: Option<i64>,
    text: Option<&str>,
    say: Option<&str>,
) -> ExitCode {
    let sent = remote_generation(runner, key, generation).and_then(|generation| {
        let sent = runners::TaskAct {
            act,
            runner,
            key,
            generation,
            text,
            step: None,
            say,
            by: "cli",
        };
        runners::act(factory.log(), &sent).map_err(|why| why.said("task"))
    });
    let submission = match sent {
        Ok(submission) => submission,
        Err(error) => return exit(act, Err(error)),
    };
    let sent = format!("{act} of task {runner}:{key} sent to {runner} as submission {submission}");
    let away = state::current().and_then(|db| runners::away(&db, runner).ok().flatten());
    if let Some(seen) = away {
        return reply(
            act,
            Ok(format!(
                "{sent}: runner {runner} is not alive (last seen {seen}); the {act} applies when it starts again"
            )),
        );
    }
    let deadline = Instant::now() + SAY_WAIT;
    while Instant::now() < deadline {
        let outcome = state::current().and_then(|db| {
            runners::act_outcome(&db, runner, &submission)
                .ok()
                .flatten()
        });
        match outcome {
            Some(Ok(())) => {
                return reply(
                    act,
                    Ok(format!("{act} of task {runner}:{key} applied by {runner}")),
                );
            }
            Some(Err(why)) => {
                return exit(act, Err(format!("runner {runner} refused it: {why}")));
            }
            None => std::thread::sleep(Duration::from_millis(200)),
        }
    }
    reply(
        act,
        Ok(format!("{sent}: it applies when {runner} reads the log")),
    )
}

/// Drops the request of `key` that no runner claimed.
fn drop_waiting(factory: &factory::Factory, key: &str) -> Result<String, String> {
    let db = state::read_only()?;
    if !runners::waits(&db, key).map_err(|error| error.to_string())? {
        let runner = key.split(':').next().unwrap_or_default();
        return Err(format!(
            "no runner is named {runner}, and no request of {key} waits for a runner"
        ));
    }
    runners::drop_request(factory, &db, key)
}
