use priory_core::memory::{GAVE_UP, Gate};
use priory_core::{
    ack, autopilot, daemon, deliver, diocese, embed, evidence, grades, label, listing, post,
    progress, proof, relate, reload, report, risk, runners, search, sections, serve, snooze, state,
    subscribe, targets, todo, tools,
};
use priory_factory::{explain, factory, plural, readiness, rules};
use priory_intake::{intake, request};
use priory_runtime::{eval, mcp, runtime};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

mod abbot;
mod budget;
mod bulk;
mod claim;
mod follow;
mod help;
mod runbook;
mod runner_list;
mod tokens;

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    // A run's agent may fire a person's user-wide hook, which then does nothing and stays quiet.
    if std::env::var_os("PRIORY_SESSION").is_some()
        && words.first().is_none_or(|verb| verb != "hook")
        && priory_factory::guard::person_verb(&words)
    {
        eprintln!(
            "priory {}: only a person runs it, and this shell is a run's (PRIORY_SESSION is set)",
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
            let args: Vec<_> = args.collect();
            match &args[..] {
                [workflow] => draw(&factory::folder(None), workflow),
                [dir, workflow] => draw(Path::new(dir), workflow),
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
                "id\ttask\tstep\ttmux\tsession\tstarted\tended\tend\tkit\tcommit\tmemories\tsandbox",
                "SELECT id, task, step, tmux, coalesce(thread, session), started, ended, ended_as, kit_hash,
                   kit_commit, memories_commit, sandbox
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
        Some("move") => move_task(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some(verb @ ("resume" | "cancel" | "revive" | "release" | "say")) => act(
            verb,
            args.map(|arg| arg.to_string_lossy().into_owned()).collect(),
            None,
            false,
        ),
        Some("quiet") => quiet(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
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
            reply(
                "give",
                state::read_only().and_then(|db| runners::give(&factory, &db, key, runner, force)),
            )
        }
        Some("dismiss") => dismiss(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("handover") => handover(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("consult") => consult(args.map(|arg| arg.to_string_lossy().into_owned()).collect()),
        Some("ask") => {
            let args: Vec<String> = args.map(|arg| arg.to_string_lossy().into_owned()).collect();
            match linked(&args) {
                Some((rest, links)) if rest.len() == 2 => ask(&rest[0], &rest[1], &links),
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

fn usage() -> ExitCode {
    help::usage()
}

/// The factory, or `None` after printing its problems.
fn load(dir: &Path) -> Option<factory::Factory> {
    rules::validated(dir)
        .inspect_err(|problems| {
            for problem in problems {
                eprintln!("{problem}");
            }
        })
        .ok()
}

/// The factory in `dir`, and the files of the kit checkout `kit` when given, once both load and
/// check with no problems.
fn load_with_kit(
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
fn take_value(args: &mut Vec<OsString>, flag: &str) -> Result<Option<OsString>, ()> {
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

/// Runs `run` on the factory in `dir`, once it loads with no problems.
/// This runner's name and the open waits the intake polls for, with the pull requests of the
/// runbooks it holds among the runner files `names`, read from `PRIORY_DB`; none when the intake
/// runs without a state file.
fn watched(names: &BTreeSet<String>) -> Result<Option<intake::Local>, String> {
    if std::env::var_os("PRIORY_DB").is_none() {
        return Ok(None);
    }
    let db = state::open()?;
    let runner = runners::me(&db).map_err(|error| format!("this runner: {error}"))?;
    let watched = state::watched(&db).map_err(|error| format!("open waits: {error}"))?;
    let me = runner.as_deref().unwrap_or_default();
    let held = priory_core::runbook::held::watches(&db, me, names)
        .map_err(|error| format!("runbook pull requests: {error}"))?;
    let marked = watched.into_iter().map(|watch| (watch, false));
    let watches = marked
        .chain(held.into_iter().map(|watch| (watch, true)))
        .map(|((resource, since, rank), runbook)| {
            let since = since
                .parse()
                .map_err(|error| format!("wait on {resource} since `{since}`: {error}"))?;
            Ok(intake::Watch {
                resource,
                since,
                rank,
                runbook,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(Some(intake::Local { runner, watches }))
}

/// The task pull requests merged since `since` whose merge commits the intake reads check runs at;
/// none when the intake runs without a state file.
fn merged(since: &str) -> Result<Vec<intake::Merge>, String> {
    if std::env::var_os("PRIORY_DB").is_none() {
        return Ok(Vec::new());
    }
    let db = state::open()?;
    state::merges(&db, since).map_err(|error| format!("merged pull requests: {error}"))
}

/// The unread reports of merges since `since` that are red; none when the intake runs without a state file.
fn red(since: &str) -> Result<Vec<intake::Red>, String> {
    if std::env::var_os("PRIORY_DB").is_none() {
        return Ok(Vec::new());
    }
    let db = state::open()?;
    grades::red(&db, since).map_err(|error| format!("red merges: {error}"))
}

/// Marks read the report of a red merge whose checks passed again.
fn recovered(report: i64) -> Result<(), String> {
    post::read(&state::open()?, report)
}

/// How many tasks with `key` ended, from `PRIORY_DB`; none when the intake runs without a state
/// file.
fn ended(key: &str) -> Result<u64, String> {
    if std::env::var_os("PRIORY_DB").is_none() {
        return Ok(0);
    }
    let db = state::open()?;
    state::ended(&db, key).map_err(|error| format!("tasks with key {key}: {error}"))
}

/// Records each intake source's poll, and each repository a GitHub poll fetched, in the state, when
/// the intake has one. A source failing for longer than `alarm_after` reports.
fn health(
    outcomes: &intake::Outcomes,
    repos: Option<&intake::Repos>,
    at: jiff::Timestamp,
    alarm_after: std::time::Duration,
) -> Result<(), String> {
    if std::env::var_os("PRIORY_DB").is_none() {
        return Ok(());
    }
    let mut db = state::open()?;
    let at = at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    let host = priory_runtime::room::hostname().unwrap_or_else(|| "?".to_owned());
    for (source, error) in outcomes {
        post::polled(&mut db, &host, source, error.as_deref(), &at, alarm_after)
            .map_err(|error| format!("record the {source} poll: {error}"))?;
    }
    if let Some(repos) = repos {
        let repos = repos
            .iter()
            .map(|(repo, error)| (repo.as_str(), error.as_deref()));
        post::polled_repos(&mut db, &host, repos, &at)
            .map_err(|error| format!("record the repositories' poll: {error}"))?;
    }
    Ok(())
}

/// Runs the intake until stopped, or once. A validated edit of the factory starts this binary again
/// with the same arguments, and the new intake resumes from its cursors on the log. An edit that
/// fails `priory check` prints each problem once and keeps the last good factory.
fn intake_run(
    factory: &factory::Factory,
    once: bool,
    metrics: priory_core::metrics::Pending,
) -> Result<(), String> {
    let here = priory_runtime::room::hostname();
    if let Some(host) = factory.intake_elsewhere(here.as_deref()) {
        return Err(format!(
            "the factory runs the intake on `{host}` ([intake] host), and this machine is `{}`: \
             stop this machine's intake, such as its priory-intake unit",
            here.as_deref().unwrap_or("?")
        ));
    }
    metrics.start()?;
    let mut watch = reload::Watch::new(factory);
    let mut reloaded = false;
    let mut edited = || match watch.poll() {
        reload::Polled::Same | reload::Polled::Current => false,
        reload::Polled::Refused(problems) => {
            reload::report("intake", Err(&problems));
            false
        }
        reload::Polled::Loaded(..) => {
            reloaded = true;
            true
        }
    };
    intake::run(
        factory,
        once,
        watched,
        merged,
        red,
        recovered,
        health,
        ended,
        pre_ran,
        &mut edited,
    )?;
    if !reloaded {
        return Ok(());
    }
    reload::report("intake", Ok(&[]));
    let program = std::env::current_exe().map_err(|error| format!("find priory: {error}"))?;
    let error = std::os::unix::process::CommandExt::exec(
        Command::new(program).args(std::env::args_os().skip(1)),
    );
    Err(format!("start again on the edited factory: {error}"))
}

/// Records a `pre` script's run on the desk, when the intake has a state file.
fn pre_ran(trigger: &str, failure: Option<&str>) -> Result<(), String> {
    if std::env::var_os("PRIORY_DB").is_none() {
        return Ok(());
    }
    let mut db = state::open()?;
    post::pre_ran(&mut db, trigger, failure)
        .map_err(|error| format!("report the pre script of trigger {trigger}: {error}"))
}

/// `priory intake pre [DIR] TRIGGER < event.json`: runs the trigger's `pre` script on one event and
/// prints the message the intake would publish. It publishes and records nothing.
fn intake_pre(args: Vec<String>) -> ExitCode {
    let (dir, name) = match args.as_slice() {
        [name] => (factory::folder(None), name),
        [dir, name] => (PathBuf::from(dir), name),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let printed = (|| -> Result<serde_json::Value, String> {
        let trigger = factory
            .triggers
            .get(name)
            .map(|trigger| &trigger.value)
            .ok_or_else(|| format!("no trigger {name}"))?;
        // A cli request's flags, such as its workflow and band, are not in its source event, so
        // no event rebuilds the request its script reads.
        if name == request::TRIGGER {
            return Err(format!(
                "trigger {name} has no events to replay: priory add and priory request run its pre \
                 script on their own flags; pipe {{\"event\": ..., \"request\": ...}} to the script \
                 to try it"
            ));
        }
        let pre = trigger
            .pre
            .as_ref()
            .ok_or_else(|| format!("trigger {name} has no pre script"))?;
        let mut input = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut input)
            .map_err(|error| format!("read the event on stdin: {error}"))?;
        let source = priory_intake::pre::event(&input).map_err(|error| {
            format!(
                "the event on stdin is not a message such as `priory inbox --json` lists: {error}"
            )
        })?;
        let request = intake::request_for(name, trigger, &source);
        let bands: Vec<String> = factory.bands().into_iter().map(str::to_owned).collect();
        let cancel = priory_runtime::script::Cancel::default();
        let decided =
            priory_intake::pre::decide(&factory.dir, &bands, name, pre, &source, request, &cancel);
        let message = serde_json::to_value(&decided.message).expect("a message serializes");
        Ok(serde_json::json!({
            "outcome": if decided.dropped() {
                "dropped"
            } else if decided.asked().is_some() {
                "asked"
            } else {
                "published"
            },
            "failed": decided.failure,
            "message": message,
        }))
    })();
    match printed {
        Ok(printed) => {
            println!("{printed:#}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("priory intake pre: {error}");
            ExitCode::FAILURE
        }
    }
}

fn serve(
    verb: &str,
    dir: &Path,
    run: impl Fn(&factory::Factory, bool, priory_core::metrics::Pending) -> Result<(), String>,
    once: bool,
) -> ExitCode {
    let Some(factory) = load(dir) else {
        return ExitCode::FAILURE;
    };
    let metrics = match metrics(&factory, verb, once) {
        Ok(metrics) => metrics,
        Err(error) => {
            eprintln!("priory {verb}: {error}");
            return ExitCode::FAILURE;
        }
    };
    match run(&factory, once, metrics) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("priory {verb}: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Migrates the state and opens the log the environment names, which an upgrade's rehearsal runs on
/// copies, and prints nothing.
fn upgrade_probe(dir: &Path) -> Result<(), String> {
    let factory = load(dir).ok_or("the factory does not load")?;
    drop(state::migrate()?);
    priory_intake::log::open(factory.log())
        .map(drop)
        .map_err(|error| error.to_string())
}

/// Whether a daemon on `dir` could start in this environment, where the one that runs holds `bound`.
fn upgrade_startable(dir: &Path, bound: Option<&str>) -> Result<(), String> {
    let factory = load(dir).ok_or("the factory does not load")?;
    let bound = bound.map(str::parse).transpose();
    let bound = bound.map_err(|error| format!("ADDR does not parse: {error}"))?;
    if std::env::var_os("PRIORY_DB").is_none() {
        return Err("PRIORY_DB is unset".to_owned());
    }
    serve::startable(&factory, bound)
}

/// This process's metrics as `service`, to start once it may read the state, and none with `once`.
/// Refuses a `PRIORY_METRICS` that names an unknown group, even with `once`.
fn metrics(
    factory: &factory::Factory,
    service: &str,
    once: bool,
) -> Result<priory_core::metrics::Pending, String> {
    let groups = priory_core::metrics::groups(factory)?;
    if once {
        return Ok(priory_core::metrics::Pending::default());
    }
    priory_core::metrics::prepare(factory, service, groups)
}

/// Attaches this terminal to the tmux session of a task's live run, or of one run, or prints the
/// command that would. tmux keeps owning the session. `--follow` attaches to each of a task's runs.
fn attach(args: Vec<String>) -> ExitCode {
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
        expected: None,
        now: false,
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
fn screen(args: Vec<String>) -> ExitCode {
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

/// `word` as one shell word, in single quotes unless every character is plainly safe.
fn shell_word(word: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "-_./:@%+,".contains(c);
    if !word.is_empty() && word.chars().all(safe) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// Every trace record, oldest first, one CloudEvents JSON object per line.
fn trace() -> ExitCode {
    let printed = state::open().and_then(|db| {
        let events = state::events(&db).map_err(|error| error.to_string())?;
        events.iter().for_each(|event| state::emit(event));
        Ok(())
    });
    exit("trace", printed)
}

/// Prints `priory recap [--since <window>] [--max-bytes N] [--outcome]`: the window's results,
/// answers, says, step ends, failed or blocked tasks and candidate names, redacted and bounded, for
/// a dream to read. With `--outcome`, one line: `empty` when nothing in it is worth a dream, else
/// `day`.
fn recap(args: Vec<String>) -> ExitCode {
    let (mut since, mut max_bytes) = (
        priory_core::recap::SINCE.to_owned(),
        priory_core::recap::MAX_BYTES,
    );
    let mut outcome = false;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--outcome" {
            outcome = true;
            continue;
        }
        match (arg.as_str(), args.next()) {
            ("--since", Some(window)) => since = window,
            ("--max-bytes", Some(bytes)) => match bytes.parse() {
                Ok(bytes) => max_bytes = bytes,
                Err(_) => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let now = now.to_string();
        let db = state::open()?;
        let start = report::start(&db, &since, &now)?;
        if outcome {
            let except = priory_core::recap::own_key(&db, std::env::var("PRIORY_TASK").ok())
                .map_err(|error| error.to_string())?;
            let empty = priory_core::recap::empty(&db, &start, &now, except.as_deref())
                .map_err(|error| error.to_string())?;
            println!("{}", if empty { "empty" } else { "day" });
            return Ok(());
        }
        let recap = priory_core::recap::recap(&db, &start, &now, max_bytes)
            .map_err(|error| error.to_string())?;
        print!("{}", listing::lines(&recap));
        Ok(())
    });
    exit("recap", printed)
}

/// Prints `priory costs [DIR] [--since <window>] [--by <split>] [--json]`, priced from the factory's
/// `prices.toml`.
/// `priory score [DIR] TASK [--scorer NAME] [--budget USD] [--json]`: grades the latest finished
/// run of each step of the task with the factory's scorers, one row per run and scorer.
/// `priory score [DIR] --trigger NAME [--scorer NAME] [--budget USD] [--limit N] [--json]` grades
/// each ended task of the trigger that is left to grade, up to N tasks that call a model. `priory score [DIR] --calibrate SCORER [--budget USD]
/// [--json]` measures a judge or an intent scorer on its labeled cases instead.
fn score(args: Vec<String>) -> ExitCode {
    let (mut only, mut json, mut positional) = (None, false, Vec::new());
    let (mut budget, mut calibrate, mut trigger, mut limit) = (None, None, None, None);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--scorer" => match args.next() {
                Some(name) => only = Some(name),
                None => return usage(),
            },
            "--calibrate" => match args.next() {
                Some(name) => calibrate = Some(name),
                None => return usage(),
            },
            "--trigger" => match args.next() {
                Some(name) => trigger = Some(name),
                None => return usage(),
            },
            "--limit" => match args.next().and_then(|value| value.parse::<usize>().ok()) {
                Some(value) if value > 0 => limit = Some(value),
                _ => return usage(),
            },
            "--budget" => match args.next().and_then(|value| value.parse::<f64>().ok()) {
                Some(value) if value > 0.0 && value.is_finite() => budget = Some(value),
                _ => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => positional.push(arg),
        }
    }
    if let Some(name) = calibrate {
        let dir = match &positional[..] {
            [] => None,
            [dir] => Some(dir.as_str()),
            _ => return usage(),
        };
        if only.is_some() || trigger.is_some() || limit.is_some() {
            return usage();
        }
        return calibrate_judge(&factory::folder(dir), &name, budget, json);
    }
    if let Some(trigger) = trigger {
        let dir = match &positional[..] {
            [] => None,
            [dir] => Some(dir.as_str()),
            _ => return usage(),
        };
        return score_trigger(
            &factory::folder(dir),
            &trigger,
            only.as_deref(),
            budget,
            limit.unwrap_or(SCORE_LIMIT),
            json,
        );
    }
    if limit.is_some() {
        return usage();
    }
    let (dir, task) = match &positional[..] {
        [task] => (None, task),
        [dir, task] => (Some(dir.as_str()), task),
        _ => return usage(),
    };
    let Ok(task) = task.parse() else {
        return usage();
    };
    let Some(factory) = load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let scored = state::open().and_then(|mut db| {
        let scores = priory_core::score::score(
            &mut db,
            &factory,
            &runtime::home(),
            task,
            only.as_deref(),
            budget,
        )?;
        let rows = serde_json::Value::Array(scores.iter().map(|score| score.json()).collect());
        let mut columns = vec!["run", "step", "scorer", "verdict", "reason"];
        if scores.iter().any(|score| score.judged.is_some()) {
            columns.push("agreement");
        }
        if json {
            println!("{}", serde_json::json!({ "scores": rows }));
        } else {
            listing::print(&columns, &rows);
        }
        let spent: f64 = scores.iter().map(|score| score.cost).sum();
        if spent > 0.0 {
            eprintln!("the judges spent ${spent:.4}");
        }
        Ok(())
    });
    exit("score", scored)
}

/// How many tasks that call a model `priory score --trigger` grades when `--limit` is not given.
const SCORE_LIMIT: usize = 10;

/// `priory score [DIR] --trigger NAME [--scorer NAME] [--budget USD] [--limit N] [--json]`, one
/// row per task, run and scorer.
fn score_trigger(
    dir: &Path,
    trigger: &str,
    only: Option<&str>,
    budget: Option<f64>,
    limit: usize,
    json: bool,
) -> ExitCode {
    let Some(factory) = load(dir) else {
        return ExitCode::FAILURE;
    };
    let scored = state::open().and_then(|mut db| {
        let priory_core::score::Bulk { scored, left } = priory_core::score::score_trigger(
            &mut db,
            &factory,
            &runtime::home(),
            trigger,
            only,
            budget,
            limit,
        )?;
        let scores = || {
            scored
                .iter()
                .flat_map(|(task, scores)| scores.iter().map(move |score| (task, score)))
        };
        let rows = serde_json::Value::Array(
            scores()
                .map(|(task, score)| {
                    let mut row = score.json();
                    row["task"] = json!(task);
                    row
                })
                .collect(),
        );
        if json {
            println!("{}", json!({ "scores": rows, "left": left }));
        } else if scored.is_empty() && left == 0 {
            eprintln!("no ended task of trigger {trigger} is left to score");
        } else {
            let mut columns = vec!["task", "run", "step", "scorer", "verdict", "reason"];
            if scores().any(|(_, score)| score.judged.is_some()) {
                columns.push("agreement");
            }
            listing::print(&columns, &rows);
        }
        let spent: f64 = scores().map(|(_, score)| score.cost).sum();
        if spent > 0.0 {
            eprintln!("the judges spent ${spent:.4}");
        }
        if left > 0 {
            eprintln!(
                "{left} ended tasks of trigger {trigger} are left to score: run it again to score more"
            );
        }
        Ok(())
    });
    exit("score", scored)
}

/// `priory score [DIR] --calibrate SCORER [--budget USD] [--json]`: a judge needs the budget, an
/// intent scorer does not.
fn calibrate_judge(dir: &Path, name: &str, budget: Option<f64>, json: bool) -> ExitCode {
    let Some(factory) = load(dir) else {
        return ExitCode::FAILURE;
    };
    let kind = factory.scorers.get(name).map(|scorer| scorer.value.kind);
    if kind == Some(factory::ScoreKind::Intent) {
        return calibrate_intent(&factory, name, json);
    }
    if kind == Some(factory::ScoreKind::Decision) {
        return calibrate_decision(&factory, name, json);
    }
    let Some(budget) = budget else {
        eprintln!("priory score: give --budget USD, the most the calibration may spend");
        return ExitCode::FAILURE;
    };
    let calibrated = state::open().and_then(|mut db| {
        let calibrated =
            priory_core::judge::calibrate(&mut db, &factory, &runtime::home(), name, budget)?;
        let rows: Vec<serde_json::Value> = calibrated.rows.iter().map(|row| row.json()).collect();
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "scorer": name,
                    "cases": rows,
                    "agreed": calibrated.agreed(),
                    "of": calibrated.cases,
                    "needs": calibrated.needs,
                    "spent": (calibrated.spent * 10_000.0).round() / 10_000.0,
                    "complete": calibrated.complete,
                })
            );
        } else {
            listing::print(
                &["case", "label", "verdict", "agreed", "reason"],
                &serde_json::Value::Array(rows),
            );
            println!("{}", calibrated.line());
        }
        match calibrated.complete {
            true => Ok(()),
            false => Err(
                "the budget ran out before every labeled case ran, so nothing was stored: give a larger --budget"
                    .to_owned(),
            ),
        }
    });
    exit("score", calibrated)
}

/// `priory score [DIR] --calibrate SCORER [--json]` on an intent scorer.
fn calibrate_intent(factory: &factory::Factory, name: &str, json: bool) -> ExitCode {
    let calibrated = state::open().and_then(|mut db| {
        let measured = priory_core::intent::calibrate(&mut db, factory, name)?;
        let rows: Vec<serde_json::Value> = measured.rows.iter().map(|row| row.json()).collect();
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "scorer": name,
                    "cases": rows,
                    "agreed": measured.agreed(),
                    "of": measured.cases,
                    "needs": measured.needs,
                    "complete": measured.refused.is_none(),
                })
            );
        } else {
            listing::print(
                &["case", "label", "verdict", "agreed", "reason"],
                &serde_json::Value::Array(rows),
            );
            println!("{}", measured.line());
        }
        match &measured.refused {
            None => Ok(()),
            Some(refused) => Err(format!("{refused}, so nothing was stored")),
        }
    });
    exit("score", calibrated)
}

/// `priory score [DIR] --calibrate SCORER [--json]` on a decision scorer.
fn calibrate_decision(factory: &factory::Factory, name: &str, json: bool) -> ExitCode {
    let calibrated = state::open().and_then(|mut db| {
        let measured = priory_core::decision::scorer::calibrate(&mut db, factory, name)?;
        let rows: Vec<serde_json::Value> = measured.rows.iter().map(|row| row.json()).collect();
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "scorer": name,
                    "cases": rows,
                    "agreed": measured.agreed(),
                    "of": measured.rows.len(),
                    "needs": measured.needs,
                    "misses": measured.misses(),
                    "calibrated": measured.counts(),
                })
            );
        } else {
            listing::print(
                &["case", "label", "verdict", "agreed", "reason"],
                &serde_json::Value::Array(rows),
            );
            println!("{}", measured.line());
        }
        match &measured.refused {
            None => Ok(()),
            Some(refused) => Err(format!("{refused}, so nothing was stored")),
        }
    });
    exit("score", calibrated)
}

/// `priory calibrate triage|intake [DIR] [--json]` measures a decision model on its labeled
/// cases.
fn calibrate(args: Vec<String>) -> ExitCode {
    let json = args.iter().any(|arg| arg == "--json");
    let positional: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|arg| *arg != "--json")
        .collect();
    let (point, dir) = match positional[..] {
        [point @ ("triage" | "intake" | "asks")] => (point, None),
        [point @ ("triage" | "intake" | "asks"), dir] if !dir.starts_with("--") => {
            (point, Some(dir))
        }
        _ => return usage(),
    };
    let Some(factory) = load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    if point == "intake" {
        return exit("calibrate", calibrate_intake(&factory, json));
    }
    if point == "asks" {
        return exit("calibrate", calibrate_asks(&factory, json));
    }
    let calibrated = state::open().and_then(|mut db| {
        let calibrated = priory_core::decision::calibrate(&mut db, &factory)?;
        let rows: Vec<serde_json::Value> = calibrated.rows.iter().map(|row| row.json()).collect();
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "point": "triage",
                    "cases": rows,
                    "agreed": calibrated.agreed(),
                    "of": calibrated.rows.len(),
                    "needs": calibrated.needs,
                    "misses": calibrated.misses(),
                    "calibrated": calibrated.counts(),
                })
            );
        } else {
            listing::print(
                &["case", "label", "choice", "probability", "agreed", "error"],
                &serde_json::Value::Array(rows),
            );
            println!("{}", calibrated.line());
        }
        match &calibrated.refused {
            None => Ok(()),
            Some(refused) => Err(format!("{refused}, so nothing was stored")),
        }
    });
    exit("calibrate", calibrated)
}

/// `priory calibrate intake`: prints one row per labeled request and the agreement.
fn calibrate_intake(factory: &factory::Factory, json: bool) -> Result<(), String> {
    let mut db = state::open()?;
    let calibrated = priory_core::decision::intake::calibrate(&mut db, factory)?;
    if json {
        println!("{}", calibrated.json());
    } else {
        let rows = calibrated.rows.iter().map(|row| row.json()).collect();
        listing::print(
            &["case", "label", "noise", "band", "agreed", "error"],
            &serde_json::Value::Array(rows),
        );
        println!("{}", calibrated.line());
    }
    match &calibrated.refused {
        None => Ok(()),
        Some(refused) => Err(format!("{refused}, so nothing was stored")),
    }
}

/// `priory calibrate asks`: prints one row per labeled ask and the agreement.
fn calibrate_asks(factory: &factory::Factory, json: bool) -> Result<(), String> {
    let mut db = state::open()?;
    let calibrated = priory_core::decision::asks::calibrate(&mut db, factory)?;
    if json {
        println!("{}", calibrated.json());
    } else {
        let rows = calibrated.rows.iter().map(|row| row.json()).collect();
        listing::print(
            &["case", "picked", "choice", "probability", "agreed", "error"],
            &serde_json::Value::Array(rows),
        );
        println!("{}", calibrated.line());
    }
    match &calibrated.refused {
        None => Ok(()),
        Some(refused) => Err(format!("{refused}, so nothing was stored")),
    }
}

/// `priory bench capture`, `priory bench replay`, and `priory bench FILE --base REF --head REF`.
fn bench(args: Vec<String>) -> ExitCode {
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
fn person_trace(factory: &factory::Factory) -> priory_core::trace::Trace<'_> {
    priory_core::trace::Trace {
        factory,
        revision: runtime::revision(&factory.dir),
        machine: priory_runtime::room::hostname(),
        runner: None,
        usage: priory_runtime::transcript::usage,
    }
}

/// `priory patterns`: lists failure patterns, finds new ones in a window, shows, closes, dismisses
/// or captures one.
fn patterns(args: Vec<String>) -> ExitCode {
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

fn costs(args: Vec<String>) -> ExitCode {
    let (mut since, mut by, mut json, mut dirs) = (None, "workflow".to_owned(), false, Vec::new());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = Some(window),
                None => return usage(),
            },
            "--by" => match args.next() {
                Some(split) if report::BY.contains(&split.as_str()) => by = split,
                _ => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => dirs.push(arg),
        }
    }
    let dir = match &dirs[..] {
        [] => factory::folder(None),
        [dir] => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let printed = intake::now().and_then(|now| {
        let now = now.to_string();
        let db = state::open()?;
        let window = report::window(&db, since.as_deref(), &now)?;
        let caps = priory_core::spend::report(&db, &priory_core::spend::Book::new(&factory), &now)
            .map_err(|error| error.to_string())?;
        let held = priory_core::spend::held(&db).map_err(|error| error.to_string())?;
        let costs = report::costs(
            &db,
            &factory.prices,
            &factory.runners.keys().cloned().collect::<Vec<_>>(),
            &window,
            &by,
        )?
        .with_caps(caps, held);
        match json {
            true => state::emit(&costs.json().to_string()),
            false => costs.print(),
        }
        Ok(())
    });
    exit("costs", printed)
}

/// Prints `priory grades [--since <window>] [--by lane] [--json]`: each grade against its tasks'
/// outcomes.
fn grades(args: Vec<String>) -> ExitCode {
    let (mut since, mut json, mut by_lane) = (None, false, false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--by" => match args.next().as_deref() {
                Some("lane") => by_lane = true,
                _ => return usage(),
            },
            "--since" => match args.next() {
                Some(window) => since = Some(window),
                None => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let since = since
            .map(|since| report::start(&db, &since, &now.to_string()))
            .transpose()?;
        let grades = grades::grades(&db, since, by_lane)?;
        match json {
            true => state::emit(&grades.json().to_string()),
            false => grades.print(),
        }
        Ok(())
    });
    exit("grades", printed)
}

/// Prints `priory report attention [--since <window>] [--by <split>] [--json]`.
fn report_attention(args: Vec<String>) -> ExitCode {
    let (mut since, mut by, mut json) = (None, "workflow".to_owned(), false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = Some(window),
                None => return usage(),
            },
            "--by" => match args.next() {
                Some(split) if report::attention::BY.contains(&split.as_str()) => by = split,
                _ => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let window = report::window(&db, since.as_deref(), &now.to_string())?;
        let attention = report::attention::attention(&db, &window, &by)?;
        match json {
            true => state::emit(&attention.json().to_string()),
            false => attention.print(),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report asks [--since <window>] [--json]`.
fn report_asks(args: Vec<String>) -> ExitCode {
    let (mut since, mut json) = (report::SINCE.to_owned(), false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let start = report::start(&db, &since, &now.to_string())?;
        let rows = report::asks::asks(&db, &start)?;
        match json {
            true => state::emit(&report::asks::json(&start, &rows).to_string()),
            false => report::asks::print(&rows),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report intake [--since <window>] [--json]`.
fn report_intake(args: Vec<String>) -> ExitCode {
    let (mut since, mut json) = (report::SINCE.to_owned(), false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let start = report::start(&db, &since, &now.to_string())?;
        let rows = report::intake::intake(&db, &start)?;
        match json {
            true => state::emit(&report::intake::json(&start, &rows).to_string()),
            false => report::intake::print(&rows),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report consults [--since <window>] [--json]`.
fn report_consults(args: Vec<String>) -> ExitCode {
    let (mut since, mut json) = (report::SINCE.to_owned(), false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let start = report::start(&db, &since, &now.to_string())?;
        let rows = report::consults::consults(&db, &start)?;
        let steps = report::consults::steps(&db, &start)?;
        match json {
            true => state::emit(&report::consults::json(&start, &rows, &steps).to_string()),
            false => report::consults::print(&rows, &steps),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report debates [DIR] [--since <window>] [--json]`. It reads the factory for its
/// prices.
fn report_debates(args: Vec<String>) -> ExitCode {
    let (mut since, mut json) = (report::SINCE.to_owned(), false);
    let mut dirs = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => dirs.push(arg),
        }
    }
    let dir = match &dirs[..] {
        [] => factory::folder(None),
        [dir] => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let start = report::start(&db, &since, &now.to_string())?;
        let rows = report::debates::debates(&db, &factory.prices, &start)?;
        match json {
            true => state::emit(&report::debates::json(&start, &rows).to_string()),
            false => report::debates::print(&rows),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report risk [DIR] [--workflow <name>] [--since <window>] [--by lane] [--json]`.
/// It reads the factory for each irreversible step and the human steps that approve it.
fn report_risk(args: Vec<String>) -> ExitCode {
    let (mut workflow, mut since, mut json) = (None, risk::SINCE.to_owned(), false);
    let mut by_lane = false;
    let mut dirs = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--workflow" => match args.next() {
                Some(name) => workflow = Some(name),
                None => return usage(),
            },
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            "--by" => match args.next().as_deref() {
                Some("lane") => by_lane = true,
                _ => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => dirs.push(arg),
        }
    }
    let dir = match &dirs[..] {
        [] => factory::folder(None),
        [dir] => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let start = report::start(&db, &since, &now.to_string())?;
        let gates = risk::Gates::of(&factory);
        let risk = risk::risk(
            &db,
            &gates,
            workflow.as_deref(),
            &since,
            &start,
            now,
            by_lane,
        )?;
        match json {
            true => state::emit(&risk.json().to_string()),
            false => risk.print(),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report [DIR] --workflow <name> [--since <window>] [--cost]`. Only `--cost` reads
/// the factory, for its prices.
fn report(args: Vec<String>) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("put") => return report_put(&args[1..]),
        Some("show") => return report_show(&args[1..]),
        Some("list") => return report_list(&args[1..]),
        Some("pick") => return report_pick(&args[1..]),
        Some("attention") => return report_attention(args[1..].to_vec()),
        Some("asks") => return report_asks(args[1..].to_vec()),
        Some("intake") => return report_intake(args[1..].to_vec()),
        Some("consults") => return report_consults(args[1..].to_vec()),
        Some("risk") => return report_risk(args[1..].to_vec()),
        Some("debates") => return report_debates(args[1..].to_vec()),
        Some(verb @ ("comment" | "reply" | "resolve" | "reopen")) => {
            return report_comment(verb, &args[1..]);
        }
        _ => {}
    }
    let mut workflow = None;
    let mut since = report::SINCE.to_owned();
    let mut cost = false;
    let mut by_lane = false;
    let mut dirs = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--workflow" => workflow = args.next(),
            "--cost" => cost = true,
            "--by" if args.next().as_deref() == Some("lane") => by_lane = true,
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            "--by" => match args.next().as_deref() {
                Some("lane") => by_lane = true,
                _ => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => dirs.push(arg),
        }
    }
    if cost && by_lane {
        return usage();
    }
    let (Some(workflow), [] | [_]) = (workflow, &dirs[..]) else {
        return usage();
    };
    if !cost {
        let printed =
            state::open().and_then(|db| report::outcomes(&db, &workflow, &since, by_lane));
        return exit("report", printed);
    }
    let dir = factory::folder(dirs.first().map(String::as_str));
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let printed =
        state::open().and_then(|db| report::cost(&db, &workflow, &since, &factory.prices));
    exit("report", printed)
}

/// Stores a task's report from a file, or from stdin with `-`: `priory report put TASK FILE|-`.
fn report_put(args: &[String]) -> ExitCode {
    let Some((args, links)) = linked(args) else {
        return usage();
    };
    let [task, file] = args.as_slice() else {
        return usage();
    };
    let Ok(task) = task.parse() else {
        return usage();
    };
    let text = if file == "-" {
        std::io::read_to_string(std::io::stdin())
    } else {
        std::fs::read_to_string(file)
    };
    let put = text
        .map_err(|error| format!("{file}: {error}"))
        .and_then(|text| {
            serde_json::from_str(&text).map_err(|error| format!("the report is refused: {error}"))
        })
        .and_then(|report| with_links(report, &links))
        .and_then(|report| sections::checked(&report, &known_secrets("report put", &report)))
        .and_then(|report| state::open().and_then(|mut db| sections::put(&mut db, task, report)))
        .map(|done| println!("{done}"));
    exit("report put", put)
}

/// `args` without `--task TASK`, and the report `TASK` names: a number for this machine's,
/// `RUNNER:TASK` for another runner's. None when `--task` has no value.
fn report_named(args: &[String]) -> Option<(Vec<String>, Option<String>)> {
    let Some(at) = args.iter().position(|arg| arg == "--task") else {
        return Some((args.to_vec(), None));
    };
    let task = args.get(at + 1)?.clone();
    let mut rest = args.to_vec();
    rest.drain(at..at + 2);
    Some((rest, Some(task)))
}

/// Refuses a write on another runner from inside a run, as the daemon refuses `line` from one.
fn from_run(verb: &str, line: priory_factory::outside::SocketLine) -> Result<(), ExitCode> {
    sections::remote::from_run(line).map_err(|why| exit(verb, Err(why)))
}

/// Sends `priory report pick PICK OPTION --expected REVISION [--task TASK]` to the daemon, which
/// applies it, or to the runner whose report holds the pick.
fn report_pick(args: &[String]) -> ExitCode {
    let Some((args, report)) = report_named(args) else {
        return usage();
    };
    let [pick, option, flag, expected] = &args[..] else {
        return usage();
    };
    let (true, Ok(expected)) = (flag == "--expected", expected.parse()) else {
        return usage();
    };
    let choice = sections::Choice {
        pick: pick.clone(),
        option: option.clone(),
        expected,
        report,
    };
    let log = || {
        sections::remote::from_run(priory_factory::outside::SocketLine::Choice)?;
        report_log()
    };
    if let Some(db) = state::current()
        && let Some(sent) = sections::remote::pick(&db, log, &choice, "cli")
    {
        return report_sent("report pick", sent, |sent| {
            sections::remote::wait(&db, sent)
        });
    }
    send(
        "report pick",
        &serde_json::to_string(&choice).expect("a choice serializes"),
    )
}

/// The log of the factory that `PRIORY_FACTORY` or this folder holds, for a write on another
/// runner's report.
fn report_log() -> Result<factory::EventLog, String> {
    let dir = factory::folder(None);
    load(&dir)
        .map(|factory| factory.log().clone())
        .ok_or_else(|| format!("{}: no factory loads there to reach the log", dir.display()))
}

/// Waits a while for the outcome of a write sent to another runner's report, and prints what the
/// local verb prints, or its refusal.
fn report_sent(
    verb: &str,
    sent: Result<sections::remote::Sent, sections::remote::Refused>,
    wait: impl FnOnce(&sections::remote::Sent) -> Option<Result<String, String>>,
) -> ExitCode {
    use sections::remote::Refused;
    let sent = match sent {
        Ok(sent) => sent,
        Err(Refused::Gone(why) | Refused::Stale(why) | Refused::Other(why)) => {
            return exit(verb, Err(why));
        }
        Err(Refused::Unsent(why)) => return exit(verb, Err(why.said("report"))),
    };
    match wait(&sent) {
        Some(done) => reply(verb, done),
        None => reply(
            verb,
            Ok(format!(
                "{verb} sent to {} as submission {}: it applies when {} reads the log",
                sent.runner, sent.submission, sent.runner
            )),
        ),
    }
}

/// Sends `priory report comment ROW --expected REVISION TEXT`, `reply COMMENT TEXT`,
/// `resolve COMMENT` or `reopen COMMENT` to the daemon. A run's pane sets `PRIORY_SESSION`, which
/// tells the daemon an agent wrote it.
fn report_comment(verb: &str, args: &[String]) -> ExitCode {
    let Some((args, report)) = report_named(args) else {
        return usage();
    };
    let (remark, on, text, expected) = match (verb, &args[..]) {
        ("comment", [row, flag, expected, text]) if flag == "--expected" => {
            let Ok(expected) = expected.parse() else {
                return usage();
            };
            (sections::Remark::Comment, row, Some(text), Some(expected))
        }
        ("reply", [comment, text]) => (sections::Remark::Reply, comment, Some(text), None),
        ("resolve", [comment]) => (sections::Remark::Resolve, comment, None, None),
        ("reopen", [comment]) => (sections::Remark::Reopen, comment, None, None),
        _ => return usage(),
    };
    let comment = sections::Comment {
        comment: remark,
        on: on.clone(),
        text: text.cloned(),
        expected,
        session: std::env::var("PRIORY_SESSION")
            .ok()
            .filter(|id| !id.is_empty()),
        report,
    };
    let verb = format!("report {verb}");
    let log = || {
        sections::remote::from_run(priory_factory::outside::SocketLine::Comment)?;
        report_log()
    };
    // A run comments only on its own task's report, which is on its own runner.
    if comment.session.is_none()
        && let Some(db) = state::current()
        && let Some(sent) = sections::remote::comment(&db, log, &comment, "cli")
    {
        return report_sent(&verb, sent, |sent| sections::remote::wait(&db, sent));
    }
    send(
        &verb,
        &serde_json::to_string(&comment).expect("a comment serializes"),
    )
}

/// Prints a task's report, or the one written last: `priory report show [TASK] [--json]`.
fn report_show(args: &[String]) -> ExitCode {
    let (json, rest): (Vec<_>, Vec<_>) = args.iter().partition(|arg| *arg == "--json");
    let task = match rest[..] {
        [] => None,
        [task] => Some(task.as_str()),
        _ => return usage(),
    };
    let shown = state::open().and_then(|db| {
        let report = listing::revised(&db, "report", |db| sections::show(db, task))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| match task {
                Some(task) => format!("task {task} has no report"),
                None => "no task has a report".to_owned(),
            })?;
        if !json.is_empty() {
            state::emit(&report.to_string());
            return Ok(());
        }
        let report = &report["report"];
        state::emit(&format!(
            "task {} revision {} {}: {}",
            named(&report["task"]),
            report["revision"],
            listing::shown(&report["date"]),
            listing::shown(&report["greeting"])
        ));
        if let Some(cut) = report["cut"].as_i64() {
            state::emit(&format!(
                "its {cut} bytes are over what the log carries: its sections are only on runner {}",
                named(&report["runner"])
            ));
        }
        for section in report["sections"].as_array().into_iter().flatten() {
            state::emit(&listing::shown(&section["title"]));
            for row in section["rows"].as_array().into_iter().flatten() {
                let pick = &row["pick"];
                let choice = match &pick["chosen"] {
                    Value::Null if pick.is_object() => format!(
                        "  pick {}: {}",
                        listing::shown(&pick["id"]),
                        listing::shown(&pick["options"])
                    ),
                    Value::Null => String::new(),
                    chosen => format!(
                        "  pick {}: {}",
                        listing::shown(&pick["id"]),
                        listing::shown(chosen)
                    ),
                };
                state::emit(&format!("  {}{choice}", listing::shown(&row["text"])));
            }
        }
        Ok(())
    });
    exit("report show", shown)
}

/// A report's task as a person names it: a number of this machine, or `<runner>:<number>`.
fn named(task: &Value) -> String {
    listing::shown(task)
}

/// Prints every task's report, newest first: `priory report list [--json]`.
fn report_list(args: &[String]) -> ExitCode {
    let json = match args {
        [] => false,
        [flag] if flag == "--json" => true,
        _ => return usage(),
    };
    let listed = state::open().and_then(|db| {
        let listed = listing::revised(&db, "reports", |db| sections::list(db).map(Some))
            .map_err(|error| error.to_string())?
            .expect("a list is always some");
        if json {
            state::emit(&listed.to_string());
            return Ok(());
        }
        for head in listed["reports"].as_array().into_iter().flatten() {
            let text =
                |key: &str| listing::visible(head[key].as_str().unwrap_or_default()).into_owned();
            state::emit(&format!(
                "task {} {}: {}",
                named(&head["task"]),
                text("date"),
                text("greeting")
            ));
        }
        Ok(())
    });
    exit("report list", listed)
}

/// `priory seen [--person NAME] [--at TIME] [--task ID]` records a visit to the desk, or to one
/// task, now by default.
fn seen(args: Vec<String>) -> ExitCode {
    let (mut person, mut at, mut task) = (None, None, None);
    for pair in args.chunks(2) {
        match pair {
            [flag, value] if flag == "--person" && person.is_none() => person = Some(value),
            [flag, value] if flag == "--task" && task.is_none() => match value.parse() {
                Ok(id) => task = Some(id),
                Err(error) => return exit("seen", Err(format!("{value}: {error}"))),
            },
            [flag, value] if flag == "--at" && at.is_none() => match value.parse() {
                Ok(time) => at = Some(time),
                Err(error) => return exit("seen", Err(format!("{value}: {error}"))),
            },
            _ => return usage(),
        }
    }
    let at = at.unwrap_or_else(jiff::Timestamp::now);
    let visit = state::Visit {
        person: person.map_or(listing::ME, String::as_str).to_owned(),
        at,
        task,
    };
    let done =
        state::open().and_then(|db| state::seen(&db, &visit).map_err(|error| error.to_string()));
    exit("seen", done.map(|text| println!("{text}")))
}

/// `priory autopilot on|off|status|report`: what a person lets the daemon answer for a while.
fn autopilot(args: Vec<String>) -> ExitCode {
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

/// `priory todo add TEXT [--band B] [--due TIME]` and `priory todo done ID` go to the daemon;
/// `priory todo list [--json]` reads the state.
fn todo(args: Vec<String>) -> ExitCode {
    let change = match &args[..] {
        [verb, rest @ ..] if verb == "add" => {
            let (mut text, mut band, mut due) = (None, None, None);
            let mut rest = rest.iter();
            while let Some(arg) = rest.next() {
                let slot = match arg.as_str() {
                    "--band" => &mut band,
                    "--due" => &mut due,
                    _ if text.is_none() => {
                        text = Some(arg.clone());
                        continue;
                    }
                    _ => return usage(),
                };
                match rest.next() {
                    Some(value) if slot.is_none() => *slot = Some(value.clone()),
                    _ => return usage(),
                }
            }
            let Some(text) = text else {
                return usage();
            };
            todo::Change::Add(todo::Add { text, band, due })
        }
        [verb, id] if verb == "done" => match id.parse() {
            Ok(id) => todo::Change::Done(id),
            Err(_) => return usage(),
        },
        [verb, flags @ ..] if verb == "list" => {
            let json = match flags {
                [] => false,
                [flag] if flag == "--json" => true,
                _ => return usage(),
            };
            let listed =
                state::open().and_then(|db| todo::list(&db).map_err(|error| error.to_string()));
            return exit(
                "todo",
                listed.map(|rows| match json {
                    true => println!("{rows}"),
                    false => {
                        listing::print(&["id", "text", "band", "due", "created", "done"], &rows)
                    }
                }),
            );
        }
        _ => return usage(),
    };
    let line = serde_json::to_string(&todo::Line { todo: change }).expect("a to-do serializes");
    send("todo", &line)
}

/// Sends `priory deliver ASK (--retry | --clear)` to the daemon.
fn deliver(args: Vec<String>) -> ExitCode {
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

/// Sends `priory snooze KIND ID (--for DURATION | --until TIME | --clear)` to the daemon, with the
/// time in UTC to the second.
fn snooze(args: Vec<String>) -> ExitCode {
    let [kind, id, rest @ ..] = &args[..] else {
        return usage();
    };
    let id = match kind.as_str() {
        "ask" => match ask_id(id) {
            Ok(id) => id,
            Err(error) => return exit("snooze", Err(error)),
        },
        _ => match id.parse() {
            Ok(id) => id,
            Err(_) => return usage(),
        },
    };
    let until = match rest {
        [flag] if flag == "--clear" => snooze::until(None, None),
        [flag, span] if flag == "--for" => snooze::until(Some(span), None),
        [flag, time] if flag == "--until" => snooze::until(None, Some(time)),
        _ => return usage(),
    };
    let until = match until {
        Ok(until) => until,
        Err(error) => return exit("snooze", Err(error)),
    };
    let line = serde_json::to_string(&snooze::Snooze {
        snooze: snooze::Item {
            kind: kind.clone(),
            id,
        },
        until,
    })
    .expect("a snooze serializes");
    send("snooze", &line)
}

/// Sends `priory ack KIND ID [--person NAME]` to the daemon: `NAME`, `me` by default, saw the
/// desk item. ID is a number, or a name the desk lists, such as an outside ask's.
fn ack(args: Vec<String>) -> ExitCode {
    let (kind, id, person) = match &args[..] {
        [kind, id] => (kind, id, listing::ME),
        [kind, id, flag, person] if flag == "--person" => (kind, id, person.as_str()),
        _ => return usage(),
    };
    let id = id
        .parse::<i64>()
        .map_or_else(|_| Value::from(id.as_str()), Value::from);
    let line = serde_json::to_string(&ack::Ack {
        ack: ack::Item {
            kind: kind.clone(),
            id,
        },
        person: person.to_owned(),
    })
    .expect("an acknowledgement serializes");
    send("ack", &line)
}

/// `priory quiet --for DURATION`: no notification or repeat goes out for DURATION, such as `1h`.
/// `priory quiet --off` ends it early.
fn quiet(args: Vec<String>) -> ExitCode {
    if let [flag] = &args[..]
        && flag == "--off"
    {
        let ended = (|| {
            let db = state::open()?;
            priory_core::quiet::off(&db, intake::now()?).map_err(|error| error.to_string())
        })();
        return exit("quiet", ended.map(|text| println!("{text}")));
    }
    let [flag, span] = &args[..] else {
        return usage();
    };
    if flag != "--for" {
        return usage();
    }
    let quieted = (|| {
        let end = autopilot::until(
            Some(span),
            None,
            intake::now()?,
            jiff::tz::TimeZone::system(),
        )?;
        let db = state::open()?;
        priory_core::quiet::set(&db, &end.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
            .map_err(|error| error.to_string())
    })();
    exit("quiet", quieted.map(|text| println!("{text}")))
}

/// `priory pause [REASON] [--until TIME | --for DURATION]`: TIME is the next `HH:MM` on this
/// machine's clock or an RFC 3339 instant, and DURATION a span such as `2h`.
fn pause(args: Vec<String>) -> ExitCode {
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

/// `priory pools [DIR] [--json]` lists each pool's items in pick order. `skip KEY [--until TIME]`
/// and `unskip KEY` keep an item out and put it back, and `off NAME [DIR]` and `on NAME [DIR]` stop
/// and restart one pool.
fn pools(mut args: Vec<String>) -> ExitCode {
    let keep_busy = |verb: &str, done: Result<String, String>| {
        exit(
            &format!("pools {verb}"),
            done.map(|text| println!("{text}")),
        )
    };
    match &args[..] {
        [verb, key] if verb == "unskip" => {
            let done = state::open().and_then(|db| {
                priory_core::keep_busy::unskip(&db, key).map_err(|error| error.to_string())
            });
            return keep_busy(verb, done);
        }
        [verb, key, rest @ ..] if verb == "skip" => {
            let until = match rest {
                [] => None,
                [flag, time] if flag == "--until" => match snooze::until(None, Some(time)) {
                    Ok(until) => until,
                    Err(error) => return keep_busy(verb, Err(error)),
                },
                _ => return usage(),
            };
            let done = state::open().and_then(|db| {
                priory_core::keep_busy::skip(&db, key, until.as_deref())
                    .map_err(|error| error.to_string())
            });
            return keep_busy(verb, done);
        }
        [verb, name, rest @ ..] if verb == "off" || verb == "on" => {
            let dir = match rest {
                [] => None,
                [dir] if !dir.starts_with("--") => Some(dir.as_str()),
                _ => return usage(),
            };
            let Some(dir) = factory::named_folder(dir) else {
                return keep_busy(
                    verb,
                    Err("name the factory folder, or set PRIORY_FACTORY".into()),
                );
            };
            let Some(factory) = load(&dir) else {
                return ExitCode::FAILURE;
            };
            let done = state::open()
                .and_then(|db| priory_core::keep_busy::switch(&db, &factory, name, verb == "on"));
            return keep_busy(verb, done);
        }
        _ => {}
    }
    let json = args
        .iter()
        .position(|arg| arg == "--json")
        .map(|at| args.remove(at))
        .is_some();
    let dir = match &args[..] {
        [] => None,
        [dir] if !dir.starts_with("--") => Some(dir.as_str()),
        _ => return usage(),
    };
    let Some(dir) = factory::named_folder(dir) else {
        return exit(
            "pools",
            Err("name the factory folder, or set PRIORY_FACTORY".into()),
        );
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let listed = state::read_only().and_then(|db| {
        priory_core::keep_busy::listing(&db, &factory).map_err(|error| error.to_string())
    });
    let listed = match listed {
        Ok(listed) => listed,
        Err(error) => return exit("pools", Err(error)),
    };
    if json {
        println!("{listed}");
        return ExitCode::SUCCESS;
    }
    println!("pool\tkey\tzone\tskipped\ttitle");
    for pool in listed["pools"].as_array().into_iter().flatten() {
        for item in pool["items"].as_array().into_iter().flatten() {
            println!(
                "{}\t{}\t{}\t{}\t{}",
                pool["name"].as_str().unwrap_or_default(),
                listing::visible(item["key"].as_str().unwrap_or_default()),
                item["zone"].as_str().unwrap_or_default(),
                item["skipped"].as_str().unwrap_or("-"),
                listing::visible(item["title"].as_str().unwrap_or_default()),
            );
        }
    }
    if listed["green"] == "any" {
        println!("green: picked as green whoever set its label");
    }
    match listed["next"]["key"].as_str() {
        Some(key) => println!("next: {}", listing::visible(key)),
        None => println!("next: none"),
    }
    ExitCode::SUCCESS
}

fn runners(mut args: Vec<String>) -> ExitCode {
    let json = args
        .iter()
        .position(|arg| arg == "--json")
        .map(|at| args.remove(at))
        .is_some();
    let dir = match &args[..] {
        [] => None,
        [dir] if !dir.starts_with("--") => Some(dir.as_str()),
        _ => return usage(),
    };
    let Some(dir) = factory::named_folder(dir) else {
        return exit(
            "runners",
            Err("name the factory folder, or set PRIORY_FACTORY".into()),
        );
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let host = priory_runtime::room::hostname();
    let daemon = matches!(
        priory_runtime::slice::daemon(&runtime::home()),
        priory_runtime::slice::Daemon::Running
    );
    let here = priory_core::runners::wants::Here {
        runner: host.as_deref(),
        daemon,
        now: intake::now().unwrap_or_else(|_| jiff::Timestamp::now()),
    };
    let listed = state::read_only().and_then(|db| {
        priory_core::runners::wants::listing(&db, &factory, &here)
            .map_err(|error| error.to_string())
    });
    match listed {
        Ok(listed) if json => println!("{listed}"),
        Ok(listed) => print!("{}", runner_list::text(&listed)),
        Err(error) => return exit("runners", Err(error)),
    }
    ExitCode::SUCCESS
}

/// A desk line before the rows, with the count of the queued tasks its `cause` folds.
fn with_folded(line: &str, cause: &serde_json::Value) -> String {
    match cause["folded"].as_array().map_or(0, Vec::len) {
        0 => line.to_owned(),
        1 => format!("{line}; 1 queued task waits for it; see it with `priory queue`"),
        n => format!("{line}; {n} queued tasks wait for it; see them with `priory queue`"),
    }
}

/// The intake banner, with the count of the queued tasks folded under its log line while this
/// runner is cut off from the log.
fn with_log_folded(intake: &str, log: &serde_json::Value) -> String {
    let (Some(line), Some(folded)) = (log["line"].as_str(), log["folded"].as_array()) else {
        return intake.to_owned();
    };
    let tasks = match folded.len() {
        0 => return intake.to_owned(),
        1 => "1 queued task".to_owned(),
        n => format!("{n} queued tasks"),
    };
    intake.replacen(line, &format!("{line}; it folds {tasks}"), 1)
}

/// Prints `priory inbox|tasks|asks|desk|queue`, as a table or, with `--json`, as the JSON that
/// `serve` returns. `priory inbox read SEQ` marks a report read instead.
fn listed(verb: &str, mut args: Vec<String>) -> ExitCode {
    if verb == "tasks" && args.first().is_some_and(|arg| arg == "--graph") {
        return graph(&args[1..]);
    }
    if verb == "inbox" && args.first().is_some_and(|arg| arg == "read") {
        let [_, seq] = &args[..] else {
            return usage();
        };
        let Ok(seq) = seq.parse() else {
            return usage();
        };
        let mut db = match state::open() {
            Ok(db) => db,
            Err(error) => return exit("inbox read", Err(error)),
        };
        return match post::view_only(&db) {
            Ok(true) => send(
                "inbox read",
                &serde_json::to_string(&post::ReadLine { read: seq }).expect("a read serializes"),
            ),
            Ok(false) => exit("inbox read", post::read_by_person(&mut db, seq).map(drop)),
            Err(error) => exit("inbox read", Err(error)),
        };
    }
    let json = args
        .iter()
        .position(|arg| arg == "--json")
        .map(|at| args.remove(at));
    let all = args
        .iter()
        .position(|arg| arg == "--all" && ["asks", "desk", "tasks"].contains(&verb))
        .map(|at| args.remove(at))
        .is_some();
    let unrouted = verb == "inbox"
        && args
            .iter()
            .position(|arg| arg == "--unrouted")
            .map(|at| args.remove(at))
            .is_some();
    // Without the factory folder, the queue knows no schedules or workflows, so up next lists none.
    let (mut schedules, mut offered, mut now) = (Vec::new(), None, jiff::Timestamp::now());
    let mut default_workflow = None;
    let mut lanes = std::collections::BTreeMap::new();
    let mut runners: Option<Vec<String>> = None;
    let mut usage_caps = std::collections::BTreeMap::new();
    if ["queue", "desk"].contains(&verb) || unrouted {
        now = match intake::now() {
            Ok(now) => now,
            Err(error) => return exit(verb, Err(error)),
        };
    }
    if verb == "queue" {
        let dir = match &args[..] {
            [] => None,
            [dir] if !dir.starts_with("--") => Some(dir.as_str()),
            _ => return usage(),
        };
        if let Some(dir) = factory::named_folder(dir) {
            let Some(factory) = load(&dir) else {
                return ExitCode::FAILURE;
            };
            schedules = listing::schedule_triggers(&factory);
            default_workflow = factory.request().map(|defaults| defaults.workflow.clone());
            offered = Some((factory.requestable(), factory.not_requestable()));
            lanes = factory.lanes().lane.clone();
            runners = Some(factory.runners.keys().cloned().collect());
            usage_caps = priory_core::plan_usage::caps(&factory);
        }
        args.clear();
    }
    let (mut lane, mut grade, mut since) = (None, None, None);
    let (mut bands, mut risks, mut labels) = (Vec::new(), Vec::new(), Vec::new());
    for pair in args.chunks(2) {
        match (verb, pair) {
            ("asks", [flag, value]) if flag == "--band" => bands.extend(value.split(',')),
            ("asks", [flag, value]) if flag == "--risk" => risks.extend(value.split(',')),
            ("inbox", [flag, value]) if flag == "--since" && since.is_none() => {
                let Ok(value) = value.parse() else {
                    return usage();
                };
                since = Some(value)
            }
            ("tasks", [flag, value]) if flag == "--lane" && lane.is_none() => {
                lane = Some(value.as_str())
            }
            ("tasks", [flag, value]) if flag == "--label" => {
                let Ok(label) = priory_factory::filters::parse_label(value) else {
                    return usage();
                };
                labels.push(label)
            }
            ("tasks", [flag, value])
                if flag == "--grade"
                    && grade.is_none()
                    && tools::GRADES.contains(&value.as_str()) =>
            {
                grade = Some(value.as_str())
            }
            _ => return usage(),
        }
    }
    let home = runtime::home();
    let shown = state::open().and_then(|db| {
        for band in &bands {
            state::check_band(&db, band)?;
        }
        for risk in &risks {
            listing::check_risk(risk)?;
        }
        let name = if unrouted { "unrouted" } else { verb };
        let value = listing::revised(&db, name, |db| {
            match verb {
                "inbox" if unrouted => listing::unrouted(db, since.unwrap_or(0), now),
                "inbox" => listing::inbox(db, since.unwrap_or(0)),
                "tasks" => listing::tasks(db, lane, grade, &labels, all),
                "asks" => listing::asks(db, &bands, &risks),
                "desk" => listing::desk(db, &home, all, now),
                _ => {
                    let offered = offered.as_ref().map(|(yes, no)| (&yes[..], &no[..]));
                    let runners = runners.as_deref();
                    let default_workflow = default_workflow.as_deref();
                    listing::queue(db, &schedules, offered, default_workflow, &lanes, runners, now)
                        .map(|mut queue| {
                            queue["usage_caps"] =
                                priory_core::plan_usage::shown(&usage_caps, &home, now);
                            queue
                        })
                }
            }
            .map(Some)
        })
        .map_err(|error| error.to_string())?
        .expect("a listing always reads");
        if json.is_some() {
            state::emit(&value.to_string());
            return Ok(());
        }
        if unrouted {
            print_unrouted(&value[name]);
            print_outsider(&value["outsider"]);
            return Ok(());
        }
        let rows = &value[verb];
        match verb {
            "inbox" => listing::print(&["seq", "type", "subject", "task", "outcome", "line"], rows),
            "tasks" => {
                let mut columns = vec![
                    "id",
                    "key",
                    "workflow",
                    "step",
                    "state",
                    "band",
                    "lane",
                    "reason",
                    "position",
                    "generation",
                    "retired",
                    "grade",
                    "grade_reason",
                ];
                // In a factory of several runners, each task names its runner, hold and when that
                // runner was last alive.
                if priory_core::runners::me(&db)
                    .map_err(|error| error.to_string())?
                    .is_some()
                {
                    columns.extend(["runner", "hold", "last_seen"]);
                }
                listing::print(&columns, rows)
            }
            "asks" => {
                let open = rows
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|ask| ask["state"] == "open" && (all || ask["snoozed_until"].is_null()))
                    .map(|ask| {
                        let mut ask = ask.clone();
                        if ask["merge_risk"].is_object() {
                            let lines = tools::RISK_DIMENSIONS.map(|dimension| {
                                ask["merge_risk"][dimension].as_str().unwrap_or_default()
                            });
                            ask["merge_risk"] = lines.join("; ").into();
                        }
                        if let Some(estimate) = ask.get_mut("risk_estimate") {
                            *estimate = estimate["line"].clone();
                        }
                        ask
                    })
                    .collect();
                listing::print(
                    &[
                        "id",
                        "task",
                        "revision",
                        "question",
                        "options",
                        "snoozed_until",
                        "back_early",
                        "title",
                        "text",
                        "what_waits",
                        "next_action",
                        "command",
                        "coordinator",
                        "key",
                        "run_id",
                        "session",
                        "merge_risk",
                        "risk_estimate",
                    ],
                    &serde_json::Value::Array(open),
                );
            }
            "desk" => {
                let banner = |line: &str| state::emit(&listing::visible(line));
                if let Some(paused) = value["paused"].as_str() {
                    banner(&with_folded(paused, &value["pause"]));
                }
                if let Some(until) = value["quiet_until"].as_str() {
                    banner(&format!("notifications are quiet until {until}"));
                }
                if let Some(line) = autopilot::line(&value["autopilot"]) {
                    banner(&line);
                }
                let spend_caps = value["spend_caps"].as_array().cloned().unwrap_or_default();
                for cap in value["caps"].as_array().into_iter().flatten() {
                    let line = cap.as_str().unwrap_or_default();
                    match spend_caps.iter().find(|spend| spend["line"] == *cap) {
                        Some(spend) => banner(&with_folded(line, spend)),
                        None => banner(line),
                    }
                }
                for review in value["reviews"].as_array().into_iter().flatten() {
                    banner(review.as_str().unwrap_or_default());
                }
                for line in value["keep_busy"]["lines"].as_array().into_iter().flatten() {
                    banner(line.as_str().unwrap_or_default());
                }
                if let Some(intake) = value["intake"].as_str() {
                    banner(&with_log_folded(intake, &value["log"]));
                }
                if let Some(reclaim) = value["reclaim"].as_str() {
                    banner(reclaim);
                }
                if let Some(unrouted) = value["counts"]["unrouted"].as_u64().filter(|n| *n > 0) {
                    let events = if unrouted == 1 { "event" } else { "events" };
                    state::emit(&format!(
                        "{unrouted} {events} reached no task in the last 24 hours. See them with `priory inbox --unrouted`."
                    ));
                }
                if let Some(dropped) = value["counts"]["dropped"].as_u64().filter(|n| *n > 0) {
                    let (requests, it) = if dropped == 1 {
                        ("request", "it")
                    } else {
                        ("requests", "them")
                    };
                    state::emit(&format!(
                        "{dropped} {requests} a pre script dropped in the last 24 hours. See {it} with `priory inbox --unrouted`."
                    ));
                }
                if let Some(unheard) = value["counts"]["unheard"].as_u64().filter(|n| *n > 0) {
                    let (events, it) = if unheard == 1 {
                        ("event", "it")
                    } else {
                        ("events", "them")
                    };
                    state::emit(&format!(
                        "{unheard} {events} kept by a sleeping task reached no agent. See {it} with `priory inbox --unrouted`."
                    ));
                }
                if let Some(outsider) = value["counts"]["outsider"].as_u64().filter(|n| *n > 0) {
                    let (comments, them) = if outsider == 1 {
                        ("comment", "it")
                    } else {
                        ("comments", "them")
                    };
                    state::emit(&format!(
                        "{outsider} {comments} from outside the repository came in the last 24 hours. See {them} with `priory inbox --unrouted`."
                    ));
                }
                listing::print(
                    &[
                        "since",
                        "priority",
                        "kind",
                        "id",
                        "task",
                        "lane",
                        "what",
                        "generation",
                        "snoozed_until",
                        "back_early",
                        "acknowledged_by",
                    ],
                    &priory_core::aggregate::desk_rows(&value),
                );
            }
            _ => {
                listing::print(
                    &[
                        "position",
                        "band_position",
                        "id",
                        "key",
                        "workflow",
                        "step",
                        "state",
                        "band",
                        "aged",
                        "lane",
                        "reason",
                    ],
                    &value["waiting"],
                );
                print_asleep(&value["asleep"]);
                print_lanes(&value["lanes"]);
            }
        }
        Ok(())
    });
    exit(verb, shown)
}

/// After a blank line, each capped lane's live runs against its cap, then the cap and its window.
fn print_lanes(lanes: &Value) {
    let Some(lanes) = lanes.as_array().filter(|lanes| !lanes.is_empty()) else {
        return;
    };
    state::emit("");
    for lane in lanes {
        let now = match lane["cap"].as_u64() {
            Some(cap) => format!("{} of {cap} running", lane["running"]),
            None => format!("{} running, no cap now", lane["running"]),
        };
        let mut cap = format!("max_running {}", lane["max_running"]);
        if let Some(window) = lane["window"].as_str() {
            let outside = lane["max_running_outside"]
                .as_u64()
                .map_or("no cap outside".to_owned(), |max| format!("{max} outside"));
            cap = format!("{cap} {window}, {outside}");
        }
        state::emit(&format!(
            "lane {}: {now}; {cap}",
            lane["lane"].as_str().unwrap_or("-")
        ));
    }
}

/// After a blank line, each asleep task with what its waits wait on and since when, when one is.
fn print_asleep(asleep: &Value) {
    let Some(tasks) = asleep.as_array().filter(|tasks| !tasks.is_empty()) else {
        return;
    };
    state::emit("");
    state::emit("asleep\tkey\tsince\twaits on");
    for task in tasks {
        let waits: Vec<String> = task["waits"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|wait| {
                let text = |field: &str| wait[field].as_str().unwrap_or("-").to_owned();
                format!(
                    "{} {} since {}",
                    text("kind"),
                    listing::visible(&text("on")),
                    text("since")
                )
            })
            .collect();
        let cell = |field: &str| listing::visible(task[field].as_str().unwrap_or("-")).into_owned();
        state::emit(&format!(
            "{}\t{}\t{}\t{}",
            task["id"],
            cell("key"),
            cell("since"),
            if waits.is_empty() {
                "an ask".to_owned()
            } else {
                waits.join("; ")
            }
        ));
    }
}

/// Lists each abbot with its items and automations: `priory abbots [DIR] [--json]`.
fn abbots(mut args: Vec<String>) -> ExitCode {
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
fn schedules(mut args: Vec<String>) -> ExitCode {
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
fn links(mut args: Vec<String>) -> ExitCode {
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
fn flows(args: Vec<String>) -> ExitCode {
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
fn history(factory: &factory::Factory) -> Option<risk::Risk> {
    let db = state::read_only().ok()?;
    intake::now()
        .and_then(|now| risk::recent(&db, &risk::Gates::of(factory), now))
        .inspect_err(|error| eprintln!("warning: no history from the state: {error}"))
        .ok()
}

/// Prints the resolved views as `GET /api/views` serves them: `priory views [DIR] --json`.
fn views(mut args: Vec<String>) -> ExitCode {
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

/// How long `priory wait` waits without `--timeout`, as long as `serve`'s `/api/events`.
const WAIT_TIMEOUT: Duration = Duration::from_secs(25);

/// Prints the state's revision once it differs from `--since`, or the same one after the timeout:
/// `priory wait --since REV [--timeout D]`.
fn wait(args: Vec<String>) -> ExitCode {
    let (mut since, mut timeout) = (None, WAIT_TIMEOUT);
    for pair in args.chunks(2) {
        match pair {
            [flag, value] if flag == "--since" && since.is_none() => match value.parse::<i64>() {
                Ok(value) => since = Some(value),
                Err(_) => return usage(),
            },
            [flag, value] if flag == "--timeout" => {
                let Some(value) = value
                    .parse::<jiff::SignedDuration>()
                    .ok()
                    .and_then(|value| Duration::try_from(value).ok())
                else {
                    return usage();
                };
                timeout = value;
            }
            _ => return usage(),
        }
    }
    let Some(since) = since else {
        return usage();
    };
    let waited = state::open().and_then(|db| {
        state::wait(&db, since, timeout)
            .map(|revision| state::emit(&revision.to_string()))
            .map_err(|error| error.to_string())
    });
    exit("wait", waited)
}

/// Stores one report line on the inbox and prints its sequence number:
/// `priory post [--title TITLE] SOURCE LINE`.
fn post(args: Vec<String>) -> ExitCode {
    let (title, rest) = match &args[..] {
        [flag, title, rest @ ..] if flag == "--title" => (Some(title.as_str()), rest),
        rest => (None, rest),
    };
    let [source, line] = rest else {
        return usage();
    };
    let posted = state::open()
        .and_then(|db| post::post(&db, source, line, title))
        .map(|seq| state::emit(&seq.to_string()));
    exit("post", posted)
}

/// `priory gateway`: the diocese's MCP endpoint, and the grants it takes.
fn gateway(args: Vec<String>) -> ExitCode {
    let (mut rest, mut listen, mut span) = (Vec::new(), None, None);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" => match args.next().map(|addr| addr.parse()) {
                Some(Ok(addr)) => listen = Some(addr),
                _ => return usage(),
            },
            "--for" => match args.next() {
                Some(value) => span = Some(value),
                None => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => rest.push(arg),
        }
    }
    let (verb, rest) = match rest.first().map(String::as_str) {
        Some(verb @ ("grant" | "revoke")) => (verb, &rest[1..]),
        _ => ("serve", &rest[..]),
    };
    let (dir, argument) = match (verb, rest) {
        ("revoke", [grant]) => (None, Some(grant)),
        ("revoke", [dir, grant]) => (Some(dir.as_str()), Some(grant)),
        ("grant" | "serve", []) => (None, None),
        ("grant" | "serve", [dir]) => (Some(dir.as_str()), None),
        _ => return usage(),
    };
    let Some(factory) = load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let default = std::net::SocketAddr::from(([127, 0, 0, 1], 7429));
    match (verb, argument, span) {
        ("grant", None, Some(span)) if listen.is_none() => {
            reply("gateway grant", diocese::grant(&factory, &span))
        }
        ("revoke", Some(grant), None) if listen.is_none() => {
            reply("gateway revoke", diocese::revoke(&factory, grant))
        }
        ("serve", None, None) => exit(
            "gateway",
            diocese::serve(&factory, listen.unwrap_or(default)),
        ),
        _ => usage(),
    }
}

/// Serves the state over HTTP until killed: `priory serve [DIR] [--listen ADDR]`.
fn serve_http(args: Vec<String>) -> ExitCode {
    let (mut dirs, mut listen) = (Vec::new(), None);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" => match args.next().map(|addr| addr.parse()) {
                Some(Ok(addr)) => listen = Some(addr),
                _ => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => dirs.push(arg),
        }
    }
    let dir = match &dirs[..] {
        [] => factory::folder(None),
        [dir] => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let Some(config) = factory.serve() else {
        return exit(
            "serve",
            Err("factory.toml has no [serve] table, so nothing listens".to_owned()),
        );
    };
    if let Err(error) = metrics(&factory, "serve", false).and_then(|metrics| metrics.start()) {
        return exit("serve", Err(error));
    }
    // A worker keeps the log it opened, or failed to open, at its start.
    if let Err(error) = priory_runtime::upgrade::barrier() {
        return exit("serve", Err(error));
    }
    let mut watch = reload::Watch::new(&factory);
    let server = match serve::start(&factory, listen.unwrap_or(config.listen)) {
        Ok(server) => server,
        Err(error) => return exit("serve", Err(error)),
    };
    let mut live = factory;
    while !server.workers.iter().all(|worker| worker.is_finished()) {
        std::thread::sleep(reload::EVERY);
        match watch.poll() {
            reload::Polled::Same | reload::Polled::Current => {}
            reload::Polled::Refused(problems) => reload::report("serve", Err(&problems)),
            reload::Polled::Loaded(new, files) => {
                let restart = reload::restart_only(&live, &new);
                // Logged first, so the line is out before a client can see the change.
                reload::report("serve", Ok(&restart));
                server.update(&new);
                watch.applied(&new, files);
                live = *new;
            }
        }
    }
    ExitCode::SUCCESS
}

fn list(header: &str, query: &str) -> ExitCode {
    let printed = state::open()
        .and_then(|db| state::print(&db, header, query, []).map_err(|error| error.to_string()));
    match printed {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("priory: {error}");
            ExitCode::FAILURE
        }
    }
}

fn request(args: Vec<String>) -> ExitCode {
    let Some((dir, request)) = request::parse(args) else {
        return usage();
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    // A run starts without the log's connection string, so its daemon publishes for it.
    if factory.log().url_unset()
        && let Some(marker) = priory_runtime::peer::run_marker()
    {
        return request_from_run(&factory, &request, &marker);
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
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("priory request: {error}");
            ExitCode::FAILURE
        }
    }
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
        .map_err(|error| {
            format!(
                "[log] backend = \"postgres\" reads its connection string from ${}, which is not set, and the daemon did not take the request: {error}",
                factory.log().url_env()
            )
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
fn trigger_try(args: Vec<String>) -> ExitCode {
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
fn adopt(args: Vec<String>) -> ExitCode {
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

fn add(args: Vec<String>) -> ExitCode {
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
fn batch(args: Vec<String>) -> ExitCode {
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

fn exit(verb: &str, done: Result<(), String>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("priory {verb}: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `priory eval FILE --budget USD`: runs a prompt evaluation against a real model, prints its table,
/// and rewrites the doc's table when every case ran within the budget.
fn prompt_eval(args: Vec<String>) -> ExitCode {
    let Some((file, flags)) = args.split_first() else {
        return usage();
    };
    let (mut case, mut runs, mut model, mut budget) = (None, 5, "haiku".to_owned(), None);
    for pair in flags.chunks(2) {
        match pair {
            [flag, value] if flag == "--case" => case = Some(value.clone()),
            [flag, value] if flag == "--model" => model = value.clone(),
            [flag, value] if flag == "--runs" => match value.parse() {
                Ok(value) if value > 0 => runs = value,
                _ => return usage(),
            },
            [flag, value] if flag == "--budget" => match value.parse::<f64>() {
                Ok(value) if value > 0.0 && value.is_finite() => budget = Some(value),
                _ => return usage(),
            },
            _ => return usage(),
        }
    }
    let Some(budget) = budget else {
        eprintln!("priory eval: give --budget USD, the most the evaluation may spend");
        return ExitCode::FAILURE;
    };
    let path = Path::new(file);
    let done = eval::load(path).and_then(|loaded| {
        let scratch = std::env::temp_dir().join(format!("priory-eval-{}", std::process::id()));
        let options = eval::Options {
            runs,
            budget,
            case: case.as_deref(),
        };
        let report = eval::run(
            &loaded,
            &scratch,
            &options,
            &mut eval::Claude { model: &model },
        );
        let _ = std::fs::remove_dir_all(&scratch);
        let report = report?;
        let table = eval::table(&report, &model, runs);
        print!("{}", listing::lines(&table));
        match &loaded.doc {
            Some(doc) if case.is_none() && report.complete => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                eval::rewrite(doc, &name, &table)
            }
            _ => Ok(()),
        }
    });
    exit("eval", done)
}

/// `priory memory` lists the memory grants, held and waiting.
fn memory(args: Vec<OsString>) -> ExitCode {
    match args.split_first() {
        None => list(
            "id\ttask\tstate\tgb\tcommand\tage\tpid\tflag",
            priory_core::memory::LIST,
        ),
        Some((verb, args)) if verb == "acquire" => acquire(args, false),
        Some((verb, args)) if verb == "lease" => acquire(args, true),
        Some(_) => usage(),
    }
}

/// The exit code of `priory memory acquire` when the gate itself fails, as `env` and `timeout` use.
const GATE_FAILED: u8 = 125;
/// The exit code when the wait passes the factory's `[memory] give_up_after`: `EX_TEMPFAIL`.
const GATE_GAVE_UP: u8 = 75;
/// How long a grant waits without `--timeout`: two runs' grants can wait on each other's promises.
const GATE_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// Names the file that tells `priory gate` that a command it ran gave up its wait: a gate can exit 75
/// by itself, and a wrapper such as `make` turns 75 into another code.
const GATE_MARKER: &str = "PRIORY_GATE_GAVE_UP";
/// The GB a grant asks for without `--gb`, as Fleet's gate did and agents' instructions assume.
const GATE_GB: f64 = 10.0;

/// Runs a command once the daemon grants it `--gb` GB of memory, and releases the grant when it
/// exits. Exits with the command's code. A `lease` keeps the grant and stops the command when it dies.
fn acquire(args: &[OsString], lease: bool) -> ExitCode {
    let Some(split) = args.iter().position(|arg| arg == "--") else {
        return usage();
    };
    let (mut gb, mut timeout) = (None, None);
    for pair in args[..split].chunks(2) {
        match pair {
            [flag, value] if flag == "--gb" => {
                let Some(value) = value
                    .to_str()
                    .and_then(|value| value.parse::<f64>().ok())
                    .filter(|gb| *gb > 0.0 && gb.is_finite())
                else {
                    return usage();
                };
                gb = Some(value);
            }
            [flag, value] if flag == "--timeout" => {
                let Some(value) = value
                    .to_str()
                    .and_then(|value| value.parse::<jiff::SignedDuration>().ok())
                    .and_then(|value| Duration::try_from(value).ok())
                else {
                    return usage();
                };
                timeout = Some(value);
            }
            _ => return usage(),
        }
    }
    let command = &args[split + 1..];
    let gb = gb.unwrap_or(GATE_GB);
    let Some((program, rest)) = command.split_first() else {
        return usage();
    };
    let failed = |error: String| {
        eprintln!("priory memory: {error}; the command did not run");
        ExitCode::from(GATE_FAILED)
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    // A name without `/` is looked up on PATH; check it before the command waits for its grant.
    if !program.as_encoded_bytes().contains(&b'/')
        && !std::env::split_paths(&path).any(|dir| executable(&dir.join(program)))
    {
        eprintln!(
            "priory memory: {} is not on PATH ({}); the command did not run",
            program.to_string_lossy(),
            path.to_string_lossy()
        );
        return ExitCode::from(127);
    }
    let acquire = Gate::Acquire {
        bytes: (gb * f64::from(1u32 << 30)) as u64,
        pid: std::process::id(),
        session: std::env::var("PRIORY_SESSION").ok(),
        command: command.join(" ".as_ref()).to_string_lossy().into_owned(),
    };
    // CI cannot replace a leased server, and `--timeout` wins over the factory's limit.
    let gives_up = !lease && timeout.is_none();
    let timeout = timeout.unwrap_or(GATE_TIMEOUT);
    let began = Instant::now();
    let deadline = began + timeout;
    let (mut grant, mut said, mut sent) = (None, String::new(), false);
    // A restart's wait counts against `--timeout` too.
    let through_restart = |home: &Path, line: &str, wait: Duration| {
        let left = deadline.saturating_duration_since(Instant::now());
        runtime::call_retrying(home, line, wait, left)
    };
    // The daemon keeps a waiting grant while this process lives, so a lost reply or a daemon
    // restart only delays the next poll of the same grant.
    let grant = loop {
        let asked = match grant {
            Some(grant) => call(
                &Gate::Poll {
                    grant,
                    waited: gives_up.then(|| began.elapsed().as_secs()),
                },
                through_restart,
            ),
            None => call(&acquire, through_restart),
        };
        sent |= !matches!(&asked, Err(error) if error.starts_with(runtime::NO_DAEMON));
        let reply = match asked {
            Ok(Ok(reply)) => {
                let (id, _) = reply.split_once(' ').unwrap_or_default();
                grant = Some(id.parse().expect("the daemon replies with the grant id"));
                reply
            }
            Ok(Err(error)) => return failed(error),
            // Only an `Acquire` no daemon ever read is safe to give up: one that may have
            // arrived has a grant that lives while this process does.
            Err(error) if !sent && error.starts_with(runtime::NO_DAEMON) => {
                return failed(error);
            }
            Err(error) => format!(
                "{} waits: {error}",
                grant.map_or("?".into(), |id| id.to_string())
            ),
        };
        if let (Some(grant), true) = (grant, reply.ends_with(" held")) {
            break grant;
        }
        if let Some((_, why)) = reply.split_once(GAVE_UP) {
            eprintln!("priory memory: {why}; the command did not run: let CI run it");
            if let Some(marker) = std::env::var_os(GATE_MARKER) {
                let _ = std::fs::File::create_new(marker);
            }
            return ExitCode::from(GATE_GAVE_UP);
        }
        if said != reply {
            eprintln!("priory memory: grant {reply} for {gb} GB");
            said = reply;
        }
        if Instant::now() >= deadline {
            let Some(grant) = grant else {
                return failed(format!("no grant after {timeout:?}"));
            };
            let _ = gate(&Gate::Release { grant });
            return failed(format!("grant {grant} still waits after {timeout:?}"));
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let status = if lease {
        leased(program, rest)
    } else {
        match held(program, rest, grant) {
            Ok(status) => status,
            Err(error) => {
                let _ = gate(&Gate::Release { grant });
                return failed(error);
            }
        }
    };
    if let Err(error) = gate(&Gate::Release { grant }) {
        eprintln!(
            "priory memory: grant {grant} stays until the daemon sees this process end: {error}"
        );
    }
    match status {
        Ok(status) => {
            use std::os::unix::process::ExitStatusExt;
            let code = status
                .code()
                .or_else(|| status.signal().map(|signal| 128 + signal));
            ExitCode::from(code.unwrap_or(1) as u8)
        }
        Err(error) => {
            eprintln!("priory memory: {}: {error}", program.to_string_lossy());
            ExitCode::from(127)
        }
    }
}

fn executable(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(file)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// Runs a command that holds `grant` from before it starts: a shell waits for a go-ahead on a pipe,
/// the daemon takes its pid, and only then it execs the command. A holder that dies first closes
/// the pipe, so the command never runs without its grant.
fn held(
    program: &OsString,
    rest: &[OsString],
    grant: i64,
) -> Result<std::io::Result<std::process::ExitStatus>, String> {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    if !cfg!(target_os = "linux") {
        return held_without_proc(program, rest, grant);
    }
    let (reader, mut writer) = std::io::pipe().map_err(|error| error.to_string())?;
    // The shell opens the pipe's read end through /proc by this pid, not $PPID, which a dead holder turns into init, and which keeps the command's stdin as it was.
    let wait = format!(
        "read -r _ <\"/proc/{}/fd/{}\" && exec \"$@\"",
        std::process::id(),
        reader.as_raw_fd()
    );
    let mut child = match Command::new("sh")
        .args(["-c", &wait, "sh"])
        .arg(program)
        .args(rest)
        .spawn()
    {
        Ok(child) => child,
        Err(error) => return Ok(Err(error)),
    };
    let taken = take(&mut child, grant);
    if let Err(error) =
        taken.and_then(|_| writer.write_all(b"\n").map_err(|error| error.to_string()))
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    drop(writer);
    Ok(child.wait())
}

/// Has the daemon take the pid of `child` for `grant`, through a restart of the daemon.
fn take(child: &mut std::process::Child, grant: i64) -> Result<String, String> {
    let run = Gate::Run {
        grant,
        pid: child.id(),
    };
    // The daemon takes the same pid again, so a lost reply only delays the hand-over.
    let mut said = String::new();
    loop {
        match call(&run, runtime::call_through_restart) {
            Err(error) if matches!(child.try_wait(), Ok(None)) => {
                if said != error {
                    eprintln!("priory memory: grant {grant} waits to start its command: {error}");
                    said = error;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            taken => break taken.flatten(),
        }
    }
}

/// `held` where no `/proc` reaches the holder's pipe, as on macOS: the shell waits for a go-ahead
/// file instead, and gives up once this process, the holder, is gone.
fn held_without_proc(
    program: &OsString,
    rest: &[OsString],
    grant: i64,
) -> Result<std::io::Result<std::process::ExitStatus>, String> {
    let now = std::time::SystemTime::now();
    let nanos = now
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let name = format!("{grant}-{nanos}");
    let folder = go_ahead_folder(&std::env::temp_dir(), &name)?;
    let mut child = match waiting(&folder, std::process::id(), program, rest).spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = std::fs::remove_dir(&folder);
            return Ok(Err(error));
        }
    };
    let taken = take(&mut child, grant);
    if let Err(error) = taken.and_then(|_| {
        std::fs::File::create_new(folder.join("go"))
            .map(drop)
            .map_err(|error| format!("{}: {error}", folder.display()))
    }) {
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&folder);
        return Err(error);
    }
    Ok(child.wait())
}

/// Makes the folder of a go-ahead file, which only its owner can enter, and never takes one that is
/// already there: another user may have planted it.
fn go_ahead_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    use std::os::unix::fs::DirBuilderExt;
    let folder = parent.join(format!("priory-go-{}-{name}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&folder)
        .map_err(|error| format!("{}: {error}", folder.display()))?;
    Ok(folder)
}

/// A shell that runs the command once `go` is in `folder`, or exits once process `holder` is gone.
fn waiting(folder: &Path, holder: u32, program: &OsString, rest: &[OsString]) -> Command {
    let wait = "while [ ! -f \"$1/go\" ]; do \
                kill -0 \"$2\" 2>/dev/null || { rm -rf \"$1\"; exit 125; }; sleep 0.05; done; \
                rm -rf \"$1\"; shift 2; exec \"$@\"";
    let mut command = Command::new("sh");
    command
        .args(["-c", wait, "sh"])
        .arg(folder)
        .arg(holder.to_string())
        .arg(program)
        .args(rest);
    command
}

/// Runs a leased command in the process group of a guard that stops the group once its pipe from
/// this process closes, however this process ends.
fn leased(program: &OsString, rest: &[OsString]) -> std::io::Result<std::process::ExitStatus> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let guard = Command::new("sh")
        .args([
            "-c",
            "trap '' TERM; read _; kill -TERM -$$; sleep 5; kill -KILL -$$",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|error| std::io::Error::other(format!("its guard did not start: {error}")))?;
    let status = Command::new(program)
        .args(rest)
        .stdin(Stdio::null())
        .process_group(guard.id() as i32)
        .spawn()
        .and_then(|mut child| child.wait());
    // Dropping the guard closes its pipe, so it also stops what the command left behind.
    drop(guard);
    status
}

/// Sends `gate` to the daemon and returns its reply.
fn gate(gate: &Gate) -> Result<String, String> {
    call(gate, runtime::call_through_restart)?
}

/// Sends `gate` to the daemon with `send` and returns its reply, or why none came.
fn call(
    gate: &Gate,
    send: impl Fn(&Path, &str, Duration) -> Result<String, String>,
) -> Result<Result<String, String>, String> {
    let line = serde_json::to_string(gate).expect("a gate message serializes");
    let reply = send(&runtime::home(), &line, runtime::REPLY)?;
    serde_json::from_str(&reply).map_err(|error| format!("unreadable reply {reply:?}: {error}"))
}

/// `priory gate`, from a run's pane: runs the factory's gate in the run's task worktree at its head,
/// records the run with the daemon unless a command in it gave up its wait for memory, and exits with the gate's code, or 1 when a signal killed it.
fn project_gate() -> ExitCode {
    let Some(session) = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty())
    else {
        eprintln!("priory gate: PRIORY_SESSION is unset; run it from a run's pane");
        return ExitCode::FAILURE;
    };
    let call = |line: &proof::Line| {
        let line = serde_json::to_string(line).expect("a gate line serializes");
        runtime::call_through_restart(&runtime::home(), &line, runtime::REPLY).and_then(|reply| {
            serde_json::from_str::<Result<String, String>>(&reply)
                .map_err(|error| format!("unreadable reply {reply:?}: {error}"))?
        })
    };
    let started = call(&proof::Line::Start {
        session: session.clone(),
    })
    .and_then(|reply| {
        serde_json::from_str::<proof::Started>(&reply)
            .map_err(|error| format!("unreadable start {reply:?}: {error}"))
    });
    let started = match started {
        Ok(started) => started,
        Err(error) => {
            eprintln!("priory gate: {error}");
            return ExitCode::FAILURE;
        }
    };
    // The gate tests what is checked out, so a record for the branch head needs the two to match.
    let checked_out = || {
        priory_runtime::runtime::git(Path::new(&started.worktree))
            .args(["rev-parse", "HEAD"])
            .output()
            .ok()
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .unwrap_or_default()
    };
    let away = |at: String| {
        eprintln!(
            "priory gate: the worktree is at {at}, not at the head of its branch, {}: check out the branch, then run it again",
            started.commit
        );
        ExitCode::FAILURE
    };
    let at = checked_out();
    if at != started.commit {
        return away(at);
    }
    let nanos = jiff::Timestamp::now().as_nanosecond();
    let marker = std::env::temp_dir().join(format!("priory-gate-{}-{nanos}", std::process::id()));
    let clock = Instant::now();
    let ran = run_copied(
        Command::new("sh")
            .args(["-c", &started.command])
            .env(GATE_MARKER, &marker)
            .current_dir(&started.worktree),
    );
    let gave_up = std::fs::remove_file(&marker).is_ok();
    let (exit, error) = match ran {
        // shortcut: a gate killed by a signal records -1, the way a shell would not; fine for a proof.
        Ok((status, error)) => (status.code().unwrap_or(-1), error),
        Err(error) => {
            eprintln!("priory gate: cannot run sh: {error}");
            return ExitCode::FAILURE;
        }
    };
    let at = checked_out();
    if at != started.commit {
        return away(at);
    }
    if gave_up && exit != 0 {
        eprintln!("priory gate: not recorded: a command in the gate gave up its wait for memory");
        return ExitCode::from(u8::try_from(exit).unwrap_or(1));
    }
    let recorded = call(&proof::Line::Ran {
        session,
        commit: started.commit,
        exit,
        duration_ms: clock.elapsed().as_millis() as u64,
        error,
    });
    match recorded {
        Ok(text) => eprintln!("priory gate: {text}"),
        Err(error) => {
            eprintln!("priory gate: the gate ran, and the daemon did not record it: {error}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::from(u8::try_from(exit).unwrap_or(1))
}

/// Runs `gate` with its output copied to this pane line by line, stdout to stdout and stderr to
/// stderr, and returns its status and the first line that names an error: stderr's first, else
/// stdout's, so the same failure gives the same line however the two streams interleave.
fn run_copied(gate: &mut Command) -> std::io::Result<(std::process::ExitStatus, Option<String>)> {
    use std::io::{BufRead, Write};
    use std::sync::{Arc, Mutex, PoisonError};
    let mut child = gate
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let (done, finished) = std::sync::mpsc::channel();
    let copy = |from: Box<dyn std::io::Read + Send>, mut to: Box<dyn Write + Send>| {
        let first = Arc::new(Mutex::new(None::<String>));
        let (kept, done) = (first.clone(), done.clone());
        std::thread::spawn(move || {
            let mut from = std::io::BufReader::new(from);
            let mut line = Vec::new();
            while from.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
                let _ = to.write_all(&line).and_then(|()| to.flush());
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                if kept.is_none() {
                    *kept = priory_core::breaker::error_line(&String::from_utf8_lossy(&line));
                }
                line.clear();
            }
            let _ = done.send(());
        });
        first
    };
    let mut firsts = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        firsts.push(copy(Box::new(stderr), Box::new(std::io::stderr())));
    }
    if let Some(stdout) = child.stdout.take() {
        firsts.push(copy(Box::new(stdout), Box::new(std::io::stdout())));
    }
    let status = child.wait()?;
    // A process the gate left running may hold the pipes open, so the copies get a short while.
    let by = Instant::now() + Duration::from_secs(2);
    for _ in 0..firsts.len() {
        if finished
            .recv_timeout(by.saturating_duration_since(Instant::now()))
            .is_err()
        {
            break;
        }
    }
    let error = firsts
        .iter()
        .find_map(|first| first.lock().unwrap_or_else(PoisonError::into_inner).clone());
    Ok((status, error))
}

/// `priory evidence add FILE --caption TEXT`, from a run's pane, sends a cast to the daemon, which
/// checks and stores it. `priory evidence TASK [--json]` lists a task's items.
fn evidence(args: Vec<String>) -> ExitCode {
    match &args[..] {
        [add, file, flag, caption] | [add, flag, caption, file]
            if add == "add" && flag == "--caption" =>
        {
            evidence_add(file, caption)
        }
        [task] | [task, _] if args.len() == 1 || args[1] == "--json" => {
            let Ok(id) = task.parse::<i64>() else {
                return usage();
            };
            let listed = state::open().and_then(|db| {
                let found: bool = db
                    .query_row(
                        "SELECT EXISTS (SELECT 1 FROM tasks WHERE id = ?1)",
                        [id],
                        |row| row.get(0),
                    )
                    .map_err(|error| error.to_string())?;
                if !found {
                    return Err(format!("no task {id}"));
                }
                evidence::list(&db, id).map_err(|error| error.to_string())
            });
            let items = match listed {
                Ok(items) => items,
                Err(error) => return exit("evidence", Err(error)),
            };
            if args.len() == 2 {
                state::emit(&json!({ "evidence": items }).to_string());
                return ExitCode::SUCCESS;
            }
            state::emit("id\trun\tkind\tcaption\tcommit\tbytes\tsha256\tcreated\tapproved");
            for item in items.as_array().into_iter().flatten() {
                let cell = |name: &str| match &item[name] {
                    Value::String(text) => listing::visible(text).into_owned(),
                    Value::Bool(true) => "yes".to_owned(),
                    Value::Bool(false) | Value::Null => "-".to_owned(),
                    other => other.to_string(),
                };
                let row = [
                    "id",
                    "run",
                    "kind",
                    "caption",
                    "commit_sha",
                    "bytes",
                    "sha256",
                    "created",
                    "approved",
                ]
                .map(cell);
                state::emit(&row.join("\t"));
            }
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}

/// Sends the cast `file` with `caption` to the daemon for the run whose pane this is.
fn evidence_add(file: &str, caption: &str) -> ExitCode {
    let Some(session) = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty())
    else {
        eprintln!("priory evidence add: PRIORY_SESSION is unset; run it from a run's pane");
        return ExitCode::FAILURE;
    };
    let file = match std::path::absolute(file) {
        Ok(file) => file.to_string_lossy().into_owned(),
        Err(error) => return exit("evidence add", Err(format!("{file}: {error}"))),
    };
    let line = json!({ "evidence": evidence::Add { session, file, caption: caption.to_owned() } });
    let sent = runtime::call_through_restart(&runtime::home(), &line.to_string(), runtime::REPLY)
        .and_then(|reply| {
            serde_json::from_str::<Result<String, String>>(&reply)
                .map_err(|error| format!("unreadable reply {reply:?}: {error}"))?
        });
    reply("evidence add", sent)
}

/// Sends `priory answer ASK TEXT --revision N [--run]` to the daemon, which applies it. `--run`
/// confirms an answer that runs the ask's command.
fn answer(mut args: Vec<String>) -> ExitCode {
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
        let sent = runners::answer(&factory, runner, &answer).map(|submission| {
            let on = if runs { format!(" Runs on {runner}.") } else { String::new() };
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
fn remote_generation(runner: &str, key: &str, generation: Option<i64>) -> Result<i64, String> {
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

/// `priory memories [--all] [--json]` lists the memory candidates that wait for a person, or every
/// one; `priory memories (accept | drop) [DIR] CANDIDATE` publishes a person's verdict on the log.
fn memories(args: Vec<String>) -> ExitCode {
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

/// `priory journal append|read|put|get`: a run's pane, where `PRIORY_SESSION` is set, reaches its
/// task's trigger's journal through the daemon, as the `journal_*` tools do. A person reads any
/// trigger's journal from the state file with `--trigger`, and writes it on the log.
fn journal(args: Vec<String>) -> ExitCode {
    let Some(verb) = args.first().map(String::as_str) else {
        return usage();
    };
    if verb == "import" {
        return journal_import(&args[1..]);
    }
    if verb == "prune" {
        return journal_prune(&args[1..]);
    }
    if verb == "export" {
        return journal_export(&args[1..]);
    }
    let (mut flags, mut positional, mut json) = (serde_json::Map::new(), Vec::new(), false);
    let mut rest = args[1..].iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--json" => json = true,
            flag @ ("--kind" | "--last" | "--since" | "--trigger" | "--from") => {
                match rest.next() {
                    Some(value) => {
                        flags.insert(flag[2..].to_owned(), Value::String(value.clone()));
                    }
                    None => return usage(),
                }
            }
            _ if !arg.starts_with("--") => positional.push(arg.clone()),
            _ => return usage(),
        }
    }
    let flag = |name: &str| flags.get(name).and_then(Value::as_str);
    let last = match flag("last").map(str::parse::<i64>) {
        Some(Ok(last)) => Some(last),
        Some(Err(_)) => return exit("journal read", Err("--last takes a number".to_owned())),
        None => None,
    };
    // A body that is not JSON is Markdown text.
    let body = |text: String| serde_json::from_str(&text).unwrap_or(Value::String(text));
    let stdin = || {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).map(|_| text)
    };
    let arguments = match (verb, &positional[..]) {
        ("append", [text]) if flag("kind").is_some() => {
            json!({ "kind": flag("kind"), "body": body(text.clone()) })
        }
        ("append", []) if flag("kind").is_some() => match stdin() {
            Ok(text) => json!({ "kind": flag("kind"), "body": body(text) }),
            Err(error) => return exit("journal append", Err(error.to_string())),
        },
        ("put", [name]) => match stdin() {
            Ok(text) => json!({ "name": name, "body": body(text) }),
            Err(error) => return exit("journal put", Err(error.to_string())),
        },
        ("read", []) => json!({
            "last": last, "since": flag("since"), "kind": flag("kind"), "trigger": flag("from"),
        }),
        ("get", []) => json!({ "trigger": flag("from") }),
        ("get", [name]) => json!({ "name": name, "trigger": flag("from") }),
        _ => return usage(),
    };
    // A run reads another trigger's journal through the daemon, which checks its `[journal] reads`.
    if flag("from").is_some() && (flag("trigger").is_some() || !matches!(verb, "read" | "get")) {
        return usage();
    }
    let verb_name = format!("journal {verb}");
    // `main` refuses `--trigger` in a run's pane, since only a person reaches any trigger's journal.
    let session = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty());
    let replied = match flag("trigger") {
        Some(trigger) if matches!(verb, "read" | "get") => state::read_only().and_then(|db| {
            let read = if verb == "read" {
                priory_core::journals::entries(&db, trigger, last, flag("since"), flag("kind"))
            } else {
                priory_core::journals::documents(&db, trigger, arguments["name"].as_str())
            };
            read.map_err(|error| error.to_string())?
                .map(|value| value.to_string())
        }),
        // A person writes as an import does: no task, their name, the trigger's keep and its checks.
        Some(trigger) => (|| {
            let factory = load(&factory::folder(None)).ok_or("the factory did not load")?;
            let person = std::env::var("USER").unwrap_or_else(|_| "person".to_owned());
            let db = state::read_only()?;
            let write = vec![(
                arguments[if verb == "append" { "kind" } else { "name" }]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                arguments["body"].clone(),
            )];
            let (entries, puts) = if verb == "append" {
                (write, Vec::new())
            } else {
                (Vec::new(), write)
            };
            priory_core::journals::import(&factory, &db, trigger, &person, &entries, &puts, true)?;
            Ok(if verb == "append" {
                format!("appended an entry to the journal of {trigger}")
            } else {
                format!("put document {} in the journal of {trigger}", puts[0].0)
            })
        })(),
        None => {
            let Some(session) = session else {
                return exit(
                    &verb_name,
                    Err("PRIORY_SESSION is unset: run it from a run's pane, or read a journal with --trigger NAME".to_owned()),
                );
            };
            let mut arguments = arguments.clone();
            if let Some(map) = arguments.as_object_mut() {
                map.retain(|_, value| !value.is_null());
            }
            let line = json!({ "tool": format!("journal_{verb}"), "session": session, "arguments": arguments });
            runtime::call_for_run(&runtime::home(), &line.to_string(), runtime::REPLY).and_then(
                |reply| {
                    serde_json::from_str::<Result<String, String>>(&reply)
                        .map_err(|error| format!("unreadable reply {reply:?}: {error}"))?
                },
            )
        }
    };
    let text = match replied {
        Ok(text) => text,
        Err(error) => return exit(&verb_name, Err(error)),
    };
    if json || matches!(verb, "append" | "put") {
        println!("{text}");
        return ExitCode::SUCCESS;
    }
    let read: Value = serde_json::from_str(&text).unwrap_or_default();
    let field = listing::shown;
    if let Some(entries) = read["entries"].as_array() {
        for entry in entries {
            println!(
                "{}\t{}\t{}",
                field(&entry["written"]),
                field(&entry["kind"]),
                listing::visible(&entry["body"].to_string())
            );
        }
    } else if let Some(documents) = read["documents"].as_array() {
        for document in documents {
            println!(
                "{}\t{}\t{}",
                field(&document["name"]),
                document["bytes"],
                field(&document["written"])
            );
        }
    } else {
        let body = match &read["body"] {
            Value::String(body) => body.clone(),
            body => body.to_string(),
        };
        print!("{}", listing::lines(&body));
    }
    ExitCode::SUCCESS
}

/// `priory journal import [DIR] TRIGGER [--entries FILE [--kind KIND] [--skip N]]
/// [--document NAME FILE]... [--again]`: a person moves an automation's local files onto its trigger's journal.
fn journal_import(args: &[String]) -> ExitCode {
    let (mut positional, mut entries, mut kind, mut documents, mut again, mut skip) =
        (Vec::new(), None, None, Vec::new(), false, 0);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--again" => again = true,
            "--skip" => match rest.next().map(|n| n.parse::<usize>()) {
                Some(Ok(n)) => skip = n,
                _ => return usage(),
            },
            "--entries" => entries = rest.next(),
            "--kind" => kind = rest.next(),
            "--document" => match (rest.next(), rest.next()) {
                (Some(name), Some(file)) => documents.push((name.clone(), file)),
                _ => return usage(),
            },
            _ if !arg.starts_with("--") => positional.push(arg.as_str()),
            _ => return usage(),
        }
    }
    let (dir, trigger) = match positional[..] {
        [trigger] => (None, trigger),
        [dir, trigger] => (Some(dir), trigger),
        _ => return usage(),
    };
    if (kind.is_some() && entries.is_none()) || (entries.is_none() && documents.is_empty()) {
        return usage();
    }
    let read = |file: &String| {
        std::fs::read_to_string(file).map_err(|error| format!("read {file}: {error}"))
    };
    let imported = (|| {
        let mut lines = Vec::new();
        if let Some(file) = entries {
            for (n, line) in read(file)?.lines().enumerate() {
                if line.trim().is_empty() {
                    continue;
                }
                let line = serde_json::from_str::<Value>(line);
                match (kind, line) {
                    (Some(kind), Ok(object @ Value::Object(_))) => {
                        lines.push((kind.clone(), object))
                    }
                    (None, Ok(Value::Object(mut line))) => {
                        match (line.remove("kind"), line.remove("body")) {
                            (Some(Value::String(kind)), Some(body))
                                if !body.is_null() && line.is_empty() =>
                            {
                                lines.push((kind, body));
                            }
                            _ => {
                                return Err(format!(
                                    "{file}:{}: without --kind, a line holds {{\"kind\": KIND, \"body\": BODY}}, as `priory journal export` writes it",
                                    n + 1
                                ));
                            }
                        }
                    }
                    _ => return Err(format!("{file}:{}: a line holds one JSON object", n + 1)),
                }
            }
            // After an import the log cut short, the entries that reached it.
            lines.drain(..skip.min(lines.len()));
        }
        let mut bodies = Vec::new();
        for (name, file) in &documents {
            // A body that is not JSON is Markdown text, as `put` reads it.
            let text = read(file)?;
            bodies.push((
                name.clone(),
                serde_json::from_str(&text).unwrap_or(Value::String(text)),
            ));
        }
        let factory = load(&factory::folder(dir)).ok_or("the factory did not load")?;
        let person = std::env::var("USER").unwrap_or_else(|_| "person".to_owned());
        let db = state::read_only()?;
        priory_core::journals::import(&factory, &db, trigger, &person, &lines, &bodies, again)
    })();
    reply("journal import", imported)
}

/// `priory journal export TRIGGER --into FOLDER`: a person writes trigger `TRIGGER`'s entries to
/// `FOLDER/entries.jsonl` and each document to a file of `FOLDER/documents`, and prints the
/// `priory journal import` that reads them back.
fn journal_export(args: &[String]) -> ExitCode {
    let (trigger, into) = match args {
        [trigger, flag, into] if flag == "--into" && !trigger.starts_with("--") => {
            (trigger, Path::new(into))
        }
        _ => return usage(),
    };
    let exported = (|| {
        let db = state::read_only()?;
        let (entries, documents) =
            priory_core::journals::export(&db, trigger).map_err(|error| error.to_string())?;
        if entries.is_empty() && documents.is_empty() {
            return Err(format!(
                "the journal of {trigger} holds no entry and no document"
            ));
        }
        let write = |path: &Path, text: &str| {
            use std::io::Write as _;
            std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))
                .and_then(|()| std::fs::File::create_new(path))
                .and_then(|mut file| file.write_all(text.as_bytes()))
                .map_err(|error| format!("write {}: {error}", path.display()))
        };
        let quoted = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
        let mut import = format!("priory journal import {}", quoted(trigger));
        if !entries.is_empty() {
            let lines: String = entries
                .iter()
                .map(|(kind, body)| format!("{}\n", json!({ "kind": kind, "body": body })))
                .collect();
            let file = into.join("entries.jsonl");
            write(&file, &lines)?;
            import += &format!(" --entries {}", quoted(&file.to_string_lossy()));
        }
        // A document's name is agent text, so its file takes a number, never the name.
        for (n, (name, body)) in documents.iter().enumerate() {
            let file = into.join("documents").join((n + 1).to_string());
            // Markdown text goes as written, unless it would read back as other JSON.
            let text = match body {
                Value::String(text) if serde_json::from_str::<Value>(text).is_err() => text.clone(),
                body => body.to_string(),
            };
            write(&file, &text)?;
            import += &format!(
                " --document {} {}",
                quoted(name),
                quoted(&file.to_string_lossy())
            );
        }
        Ok(format!(
            "exported {} entries and {} documents of {trigger}. To import them into an empty journal:\n{import}",
            entries.len(),
            documents.len()
        ))
    })();
    reply("journal export", exported)
}

/// `priory journal prune [DIR] --trigger NAME`: a person applies trigger `NAME`'s `keep` on every
/// runner at once.
fn journal_prune(args: &[String]) -> ExitCode {
    let (dir, trigger) = match args {
        [flag, trigger] if flag == "--trigger" => (None, trigger),
        [dir, flag, trigger] if flag == "--trigger" => (Some(dir.as_str()), trigger),
        _ => return usage(),
    };
    let pruned = (|| {
        let factory = load(&factory::folder(dir)).ok_or("the factory did not load")?;
        let person = std::env::var("USER").unwrap_or_else(|_| "person".to_owned());
        let now = intake::now().map_err(|error| error.to_string())?;
        priory_core::journals::prune_now(&factory, trigger, &person, now)
    })();
    reply("journal prune", pruned)
}

/// `priory cloud setup-script [DIR] [--agent NAME]`: prints the setup script a person pastes into a
/// cloud environment, so a cloud run gets the instructions and skills a local run gets.
fn cloud(args: Vec<String>) -> ExitCode {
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

fn log(args: Vec<String>) -> ExitCode {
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

fn reply(verb: &str, done: Result<String, String>) -> ExitCode {
    match done {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => exit(verb, Err(error)),
    }
}

/// Sends `priory dismiss [--expected N] ASK` to the daemon, which closes the ask unanswered, or
/// publishes `priory dismiss --revision N [DIR] RUNNER:ASK` for that runner to apply.
fn dismiss(args: Vec<String>) -> ExitCode {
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
fn handover(args: Vec<String>) -> ExitCode {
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

/// `word` as one shell word.
fn quoted(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:@%+=,".contains(c));
    match plain {
        true => word.to_owned(),
        false => format!("'{}'", word.replace('\'', "'\\''")),
    }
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
fn expected(mut args: Vec<String>) -> Option<(Option<i64>, Vec<String>)> {
    let Some(at) = args.iter().position(|arg| arg == "--expected") else {
        return Some((None, args));
    };
    let revision = args.get(at + 1)?.parse().ok()?;
    args.drain(at..at + 2);
    Some((Some(revision), args))
}

/// An ask's number, or the number of the outside ask that `priory ask` named so.
fn ask_id(ask: &str) -> Result<i64, String> {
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

/// `args` without its `--link TITLE=URL` flags, and the links they name. None when a `--link`
/// has no value.
fn linked(args: &[String]) -> Option<(Vec<String>, Vec<String>)> {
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

/// `fields` with the `--link` flags `links` added after the links it lists.
fn with_links(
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
fn known_secrets(command: &str, value: &Value) -> Vec<priory_core::evidence::Secret> {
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

/// Stores or revises an ask from a session Priory did not start, from Fleet's JSON shape.
fn ask(name: &str, fields: &str, links: &[String]) -> ExitCode {
    let stored = serde_json::from_str(fields)
        .map_err(|error| format!("ask fields must be a JSON object: {error}"))
        .map(|mut fields: serde_json::Value| {
            if let (Some(fields), Some(session)) = (fields.as_object_mut(), asking_session()) {
                fields.entry("session").or_insert(session.into());
            }
            fields
        })
        .and_then(|fields| with_links(fields, links))
        .and_then(|fields| {
            let mut db = state::open()?;
            tools::ask_outside(&mut db, name, &fields, &known_secrets("ask", &fields))
                .map_err(|error| error.to_string())?
        })
        .map(|ignored| {
            for field in ignored {
                eprintln!("priory ask: ignored unknown field {field}");
            }
            println!("{name}");
        });
    exit("ask", stored)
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
fn consult(args: Vec<String>) -> ExitCode {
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

/// The hc terminal that runs `priory ask`, then the Claude session in it when there is one, so the
/// answer can reach it, or resume it once the terminal closed.
fn asking_session() -> Option<String> {
    let terminal = std::env::var("HC_TERMINAL_ID")
        .ok()
        .filter(|id| !id.is_empty())?;
    Some(match std::env::var("CLAUDE_CODE_SESSION_ID") {
        Ok(claude) if !claude.is_empty() => format!("{terminal} {claude}"),
        _ => terminal,
    })
}

/// Sets a task's TL;DR by hand.
/// Prints `priory task TASK --json`: the body `/api/tasks/TASK` returns.
/// Prints `priory inbox --unrouted`: each group of a resource a task owned, with that task, its
/// events and the command that routes the next one, then each request a `pre` script dropped, then
/// each task that kept events no agent read, then one count per source for the rest.
fn print_unrouted(unrouted: &serde_json::Value) {
    let events = |count: u64, what: &str| {
        priory_factory::plural(
            count as usize,
            &format!("{what}event"),
            &format!("{what}events"),
        )
    };
    for group in unrouted["owned"].as_array().into_iter().flatten() {
        let task = &group["task"];
        println!(
            "{}: {}, task {} {}",
            listing::visible(group["resource"].as_str().unwrap_or_default()),
            events(group["events"].as_array().map_or(0, Vec::len) as u64, ""),
            task["id"],
            task["state"].as_str().unwrap_or_default()
        );
        for event in group["events"].as_array().into_iter().flatten() {
            println!(
                "  {}  {}  {}  {}",
                event["seq"],
                listing::visible(event["type"].as_str().unwrap_or_default()),
                listing::visible(event["subject"].as_str().unwrap_or("-")),
                listing::visible(event["line"].as_str().unwrap_or(""))
            );
        }
        println!(
            "  {}",
            listing::visible(
                group["follow_up"]
                    .as_str()
                    .unwrap_or("no command can key a new task by it: start one from its thread")
            )
        );
    }
    let dropped = unrouted["dropped"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if !dropped.is_empty() {
        println!("Dropped by a pre script, each judged once:");
    }
    for drop in dropped {
        let why = drop["reason"].as_str().or(drop["failed"].as_str());
        println!(
            "  {}  {}  {}  dropped by {}{}",
            drop["seq"],
            listing::visible(drop["trigger"].as_str().unwrap_or_default()),
            listing::visible(drop["key"].as_str().unwrap_or("-")),
            listing::visible(drop["script"].as_str().unwrap_or_default()),
            why.map(|why| format!(": {}", listing::visible(why)))
                .unwrap_or_default()
        );
    }
    for group in unrouted["unheard"].as_array().into_iter().flatten() {
        let task = &group["task"];
        println!(
            "task {} {} kept {} no agent read:",
            task["id"],
            task["state"].as_str().unwrap_or_default(),
            events(group["events"].as_array().map_or(0, Vec::len) as u64, ""),
        );
        for event in group["events"].as_array().into_iter().flatten() {
            println!(
                "  {}  {}  {}  {}",
                event["seq"],
                listing::visible(event["type"].as_str().unwrap_or_default()),
                listing::visible(event["subject"].as_str().unwrap_or("-")),
                listing::visible(event["line"].as_str().unwrap_or(""))
            );
        }
        println!(
            "  {}",
            listing::visible(
                group["follow_up"]
                    .as_str()
                    .unwrap_or("its next run reads them")
            )
        );
    }
    let other: Vec<String> = unrouted["other"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|source| {
            let source_name = format!("{} ", source["source"].as_str().unwrap_or_default());
            events(source["events"].as_u64().unwrap_or(0), &source_name)
        })
        .collect();
    if !other.is_empty() {
        println!("No task ever owned: {}.", other.join(", "));
    }
}

/// Another runner's task as the log knows it: its name, owner, state and hold, and where to read
/// its events and runs.
fn print_remote_task(task: &serde_json::Value) {
    let text =
        |value: &serde_json::Value| listing::visible(value.as_str().unwrap_or("-")).into_owned();
    let (runner, key) = (text(&task["runner"]), text(&task["key"]));
    println!(
        "task {runner}:{key}  owned by runner {runner}, last seen {}",
        text(&task["last_seen"])
    );
    println!(
        "workflow {}, step {}, {}, hold {}",
        text(&task["workflow"]),
        text(&task["step"]),
        text(&task["state"]),
        text(&task["hold"])
    );
    if let Some(reason) = task["reason"].as_str() {
        println!("{}", listing::visible(reason));
    }
    println!("its events and runs are on runner {runner}: run `priory task {key}` there");
}

/// `priory task TASK`: the task's key, workflow, step and state, then its Inbox section. Another
/// runner's task prints what the log knows of it.
fn task_text(task: &str) -> ExitCode {
    let shown = state::open().and_then(|db| {
        let named = runners::named(&db, task).map_err(|error| error.to_string())?;
        let id = match named.ok_or_else(|| format!("no task {task}"))? {
            runners::Named::Local(id) => id,
            runners::Named::Remote(task) => {
                print_remote_task(&task);
                return Ok(());
            }
        };
        let task = listing::revised(&db, "task", |db| listing::task(db, id))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("no task {id}"))?;
        let text = |value: &serde_json::Value| {
            listing::visible(value.as_str().unwrap_or("-")).into_owned()
        };
        println!("task {id}  {}", text(&task["key"]));
        println!(
            "workflow {}, step {}, {}",
            text(&task["workflow"]),
            text(&task["step"]),
            text(&task["state"])
        );
        let kept = task["cloud_branches"].as_array().into_iter().flatten();
        for branch in kept {
            println!(
                "kept on origin: {}: {}",
                text(&branch["branch"]),
                text(&branch["why"])
            );
        }
        for stop in task["kept_stops"].as_array().into_iter().flatten() {
            println!(
                "kept process of run {} stopped at {}: {}",
                text(&stop["run"]),
                text(&stop["time"]),
                text(&stop["why"])
            );
        }
        println!("\nInbox");
        for event in task["inbox"].as_array().into_iter().flatten() {
            println!(
                "  {}  {}  {}  {}  {}",
                event["seq"],
                text(&event["time"]),
                text(&event["type"]),
                text(&event["subject"]),
                handled(event, id)
            );
        }
        Ok(())
    });
    exit("task", shown)
}

/// What one event of a task's inbox did: its outcome, what became of its prompt, the wait it fired
/// and the task routing gave it to when that is another task.
fn handled(event: &serde_json::Value, task: i64) -> String {
    let mut text = listing::visible(event["outcome"].as_str().unwrap_or("-")).into_owned();
    let prompt = match event["prompt"].as_str() {
        Some("confirmed") => "delivered as prompt",
        Some("queued") => "still queued",
        Some("attempted") => "being typed",
        Some("uncertain") => "typed, unconfirmed",
        Some("withdrawn") => "prompt withdrawn",
        _ if text == "kept" && event["task"].as_i64() == Some(task) => "for its next run",
        _ => "",
    };
    if !prompt.is_empty() {
        text = format!("{text}, {prompt}");
    }
    if let Some(wait) = event["wait"].as_i64() {
        text = format!("{text}, fired wait {wait}");
    }
    if let Some(other) = event["task"].as_i64().filter(|other| *other != task) {
        text = format!("{text} (routed to task {other})");
    }
    text
}

/// Prints the comments and reviews from outside the repository as a group of their own: its count
/// and one line per event, with who wrote it. No command routes them: they reach no task.
fn print_outsider(events: &serde_json::Value) {
    let Some(events) = events.as_array().filter(|events| !events.is_empty()) else {
        return;
    };
    println!(
        "from outside the repository: {}",
        plural(events.len(), "event", "events")
    );
    for event in events {
        println!(
            "  {}  {}  {}  {}",
            event["seq"],
            listing::visible(event["type"].as_str().unwrap_or_default()),
            listing::visible(event["subject"].as_str().unwrap_or("-")),
            listing::visible(event["actor"].as_str().unwrap_or("-"))
        );
    }
}

fn task_json(task: &str) -> ExitCode {
    let shown = state::open().and_then(|db| {
        let named = runners::named(&db, task).map_err(|error| error.to_string())?;
        let id = match named.ok_or_else(|| format!("no task {task}"))? {
            runners::Named::Local(id) => id,
            runners::Named::Remote(task) => {
                state::emit(&task.to_string());
                return Ok(());
            }
        };
        match listing::revised(&db, "task", |db| listing::task(db, id))
            .map_err(|error| error.to_string())?
        {
            Some(task) => {
                state::emit(&task.to_string());
                Ok(())
            }
            None => Err(format!("no task {id}")),
        }
    });
    exit("task", shown)
}

/// `priory runs --json`: every run with its task, outcome, model and tokens, as `/api/runs?all=1`.
fn runs_json() -> ExitCode {
    let shown = state::open().and_then(|db| {
        let runs = listing::revised(&db, "runs", |db| {
            listing::recent_runs(db, None, None).map(Some)
        })
        .map_err(|error| error.to_string())?
        .expect("a listing always reads");
        state::emit(&runs.to_string());
        Ok(())
    });
    exit("runs", shown)
}

/// `priory subscribe` or `priory unsubscribe`: starts or ends `task`'s subscription to `resource`.
/// `expected` refuses a subscribe once the state moved past that revision.
fn subscription(verb: &str, task: &str, resource: &str, expected: Option<i64>) -> ExitCode {
    let Ok(task) = task.parse() else {
        return usage();
    };
    let Some(resource) = subscribe::resource(resource) else {
        eprintln!(
            "priory {verb}: `{resource}` is not a resource: name github:owner/name#7, linear:ENG-7 or slack:C0123:1763500000.000100"
        );
        return ExitCode::from(2);
    };
    let done = state::open().and_then(|mut db| {
        let done = match verb {
            "subscribe" => subscribe::subscribe(&mut db, task, &resource, expected),
            _ => subscribe::unsubscribe(&mut db, task, &resource),
        };
        done.map_err(|error| error.to_string())?
            .map(|text| println!("{text}"))
    });
    exit(verb, done)
}

/// `priory tasks --graph [TASK] [--mermaid]`.
fn graph(args: &[String]) -> ExitCode {
    let (mermaid, rest): (Vec<_>, Vec<_>) = args.iter().partition(|arg| *arg == "--mermaid");
    let root = match &rest[..] {
        [] => None,
        [task] => match task.parse() {
            Ok(task) => Some(task),
            Err(_) => return usage(),
        },
        _ => return usage(),
    };
    let shown = state::open().and_then(|db| {
        relate::graph(&db, root, !mermaid.is_empty())
            .map_err(|error| error.to_string())?
            .map(|graph| print!("{graph}"))
    });
    exit("tasks", shown)
}

/// `priory label [DIR] TASK wrong (--evidence URL [--happened DATE] | --clear)`: a person marks a
/// task wrong, or clears the mark. It reads the factory for the records' name and revision.
fn label(args: Vec<String>) -> ExitCode {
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
    let (dir, task) = match &words[..] {
        [task, kind] if kind == "wrong" => (None, task),
        [dir, task, kind] if kind == "wrong" => (Some(dir.as_str()), task),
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
            None => label::clear(&mut db, &factory, task, now)?,
        };
        println!("{text}");
        Ok(())
    });
    exit("label", done)
}

/// `priory relate TASK KIND OTHER [--remove]`: records or removes how two tasks relate.
fn relate(mut args: Vec<String>) -> ExitCode {
    let remove = args.iter().position(|arg| arg == "--remove");
    if let Some(at) = remove {
        args.remove(at);
    }
    let [task, kind, other] = &args[..] else {
        return usage();
    };
    let (Ok(task), Ok(other)) = (task.parse(), other.parse()) else {
        return usage();
    };
    let by = std::env::var("USER").unwrap_or_else(|_| "person".to_owned());
    let done = state::open().and_then(|mut db| {
        let done = match remove {
            Some(_) => relate::unrelate(&mut db, task, kind, other),
            None => relate::relate(&mut db, task, kind, other, &by),
        };
        done.map_err(|error| error.to_string())?
            .map(|text| println!("{text}"))
    });
    exit("relate", done)
}

fn tldr(task: &str, text: &str) -> ExitCode {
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
fn progress(task: &str, fields: &str) -> ExitCode {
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

/// Prints the tasks that match a query, best first.
fn search(args: Vec<String>) -> ExitCode {
    let (mut query, mut states, mut limit) = (None, Vec::new(), search::LIMIT);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match (arg.as_str(), query.is_some()) {
            ("--state", _) => match args.next() {
                Some(value) => states.extend(value.split(',').map(str::to_owned)),
                None => return usage(),
            },
            ("--limit", _) => match args.next().map(|value| value.parse()) {
                Some(Ok(value)) => limit = value,
                _ => return usage(),
            },
            (flag, _) if flag.starts_with("--") => return usage(),
            (_, true) => return usage(),
            (_, false) => query = Some(arg),
        }
    }
    let Some(query) = query else {
        return usage();
    };
    let mut embedder = embed::Lazy::new(
        &runtime::home(),
        false,
        priory_runtime::script::Env::persons(),
    );
    let printed = state::open()
        .and_then(|db| search::search(&db, &query, &states, limit, &mut embedder))
        .map(|found| {
            if let Some(why) = found.unavailable {
                eprintln!("priory search: embeddings are unavailable, so this matched keywords only: {why}");
            }
            print!("{}", found.table);
        });
    exit("search", printed)
}

/// Sets a task's band and its place in the band's person order.
fn move_task(args: Vec<String>) -> ExitCode {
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

/// Sends `priory hold TASK --reason TEXT [CONDITION]` to the daemon, which applies it.
fn hold(args: Vec<String>) -> ExitCode {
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
fn act(act: &str, mut args: Vec<String>, hold: Option<factory::Hold>, now: bool) -> ExitCode {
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
                        expected: None,
                        now,
                    })
                    .expect("an action serializes");
                    send(act, &line)
                }
                Ok(targets::Target::Remote { runner, key }) => {
                    say_remote(&factory, &runner, &key, generation, text.as_deref())
                }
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
        expected,
        now,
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

/// How long `priory say` waits for another runner to apply or refuse what it sent.
const SAY_WAIT: Duration = Duration::from_secs(15);

/// Publishes a say for runner `runner`'s task of `key`, then waits a while for that runner's outcome,
/// which this machine's daemon reads from the log, unless that runner is not alive. A refusal fails
/// with the owner's reason.
fn say_remote(
    factory: &factory::Factory,
    runner: &str,
    key: &str,
    generation: Option<i64>,
    text: Option<&str>,
) -> ExitCode {
    let sent = remote_generation(runner, key, generation).and_then(|generation| {
        let sent = runners::TaskAct {
            act: "say",
            runner,
            key,
            generation,
            text,
            step: None,
            by: "cli",
        };
        runners::act(factory.log(), &sent).map_err(|why| why.said("task"))
    });
    let submission = match sent {
        Ok(submission) => submission,
        Err(error) => return exit("say", Err(error)),
    };
    let sent = format!("say of task {runner}:{key} sent to {runner} as submission {submission}");
    let away = state::current().and_then(|db| runners::away(&db, runner).ok().flatten());
    if let Some(seen) = away {
        return reply(
            "say",
            Ok(format!(
                "{sent}: runner {runner} is not alive (last seen {seen}); the say applies when it starts again"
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
                    "say",
                    Ok(format!("say of task {runner}:{key} applied by {runner}")),
                );
            }
            Some(Err(why)) => {
                return exit("say", Err(format!("runner {runner} refused it: {why}")));
            }
            None => std::thread::sleep(Duration::from_millis(200)),
        }
    }
    reply(
        "say",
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

/// `priory overturn ASK TEXT`: says the auto answer to this machine's ask was wrong.
fn overturn(ask: &str, text: &str) -> ExitCode {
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

/// Sends `line` to the daemon and prints its reply.
fn send(verb: &str, line: &str) -> ExitCode {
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

/// `priory check [DIR] [--kit KIT] [--verbose] [--explain [--json]]` or `priory check [DIR] --tokens`.
fn check(mut args: Vec<OsString>) -> ExitCode {
    if args.iter().any(|arg| arg == "--repo") {
        return check_repo(args);
    }
    let kit = match take_value(&mut args, "--kit") {
        Ok(kit) => kit.map(PathBuf::from),
        Err(()) => return usage(),
    };
    let (flags, dirs): (Vec<_>, Vec<_>) = args
        .iter()
        .partition(|arg| arg.to_str().is_some_and(|arg| arg.starts_with("--")));
    let mut flags: Vec<_> = flags.iter().filter_map(|flag| flag.to_str()).collect();
    let verbose = flags.contains(&"--verbose");
    flags.retain(|flag| *flag != "--verbose");
    let (explain, json, ask_tokens) = match flags[..] {
        [] => (false, false, false),
        ["--explain"] => (true, false, false),
        ["--explain", "--json"] | ["--json", "--explain"] => (true, true, false),
        ["--tokens"] if !verbose && kit.is_none() => (false, false, true),
        _ => return usage(),
    };
    let dir = match &dirs[..] {
        [] => factory::folder(None),
        [dir] => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some((factory, kit)) = load_with_kit(&dir, kit.as_deref()) else {
        return ExitCode::FAILURE;
    };
    let known = priory_factory::skills::Known::new(&factory, kit.as_ref());
    if ask_tokens {
        return tokens::check(&factory);
    }
    if let (Some(name), Some(guide)) = (
        factory
            .settings
            .as_ref()
            .and_then(|s| s.value.writing.as_ref()),
        &factory.writing,
    ) && guide.len() > factory::WRITING_LIMIT
    {
        eprintln!(
            "warning: {name} is {} bytes: every agent's prompt carries it, so keep it under {}",
            guide.len(),
            factory::WRITING_LIMIT
        );
    }
    // Only here: a runner without bubblewrap blocks each jailed task, and runs the others.
    let missing = rules::missing_bwrap(&factory, priory_runtime::jail::on_path("bwrap"));
    if !missing.is_empty() {
        for problem in &missing {
            eprintln!("{problem}");
        }
        return ExitCode::FAILURE;
    }
    let host = priory_runtime::room::hostname();
    for warning in priory_factory::rules::warnings(&factory, host.as_deref()) {
        if verbose || !warning.quiet() {
            eprintln!("{warning}");
        }
    }
    for hidden in known.hides() {
        eprintln!("warning: {hidden}");
    }
    if explain {
        print_explanation(&factory, json);
        return ExitCode::SUCCESS;
    }
    let skills = match factory.skills.len() {
        0 => String::new(),
        n => format!(", {}", plural(n, "skill", "skills")),
    };
    let memories = match factory.memories.len() {
        0 => String::new(),
        1 => ", 1 memory".to_owned(),
        n => format!(", {n} memories"),
    };
    let scorers = match factory.scorers.len() {
        0 => String::new(),
        n => format!(", {}", plural(n, "scorer", "scorers")),
    };
    let benchmarks = match factory.benchmarks.len() {
        0 => String::new(),
        n => format!(", {}", plural(n, "benchmark", "benchmarks")),
    };
    println!(
        "ok: {}, {}, {}, {}{skills}{memories}{scorers}{benchmarks}",
        plural(factory.agents.len(), "agent", "agents"),
        plural(factory.triggers.len(), "trigger", "triggers"),
        plural(factory.workflows.len(), "workflow", "workflows"),
        plural(factory.runners.len(), "runner", "runners"),
    );
    ExitCode::SUCCESS
}

/// `priory check [DIR] --repo PATH [--json]`: scores what an unattended agent needs from the
/// repository at `PATH`, and the gate of the factory in `DIR` when given. It only reads.
fn check_repo(args: Vec<OsString>) -> ExitCode {
    let mut repo = None;
    let mut dir = None;
    let mut json = false;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--repo") if repo.is_none() => match args.next() {
                Some(path) => repo = Some(PathBuf::from(path)),
                None => return usage(),
            },
            Some("--json") if !json => json = true,
            Some(flag) if flag.starts_with("--") => return usage(),
            _ if dir.is_none() => dir = Some(PathBuf::from(arg)),
            _ => return usage(),
        }
    }
    let Some(repo) = repo else {
        return usage();
    };
    if !repo.is_dir() {
        eprintln!("priory check: {} is not a folder", repo.display());
        return ExitCode::FAILURE;
    }
    let dir = dir.or_else(|| factory::named_folder(None));
    let factory = match &dir {
        Some(dir) => match load(dir) {
            Some(factory) => Some(factory),
            None => return ExitCode::FAILURE,
        },
        None => None,
    };
    let gate = match &factory {
        None => readiness::Gate::NoFactory,
        Some(factory) => match factory
            .settings
            .as_ref()
            .and_then(|settings| settings.value.gate.as_deref())
        {
            Some(command) => readiness::Gate::Set(command),
            None => readiness::Gate::Unset,
        },
    };
    let repository = priory_runtime::protection::repository(&repo);
    let recipe = match (&factory, &repository) {
        (None, _) => readiness::Recipe::NoFactory,
        (Some(factory), Ok(repository)) => {
            match factory.recipe(&repository.name, factory::Moment::Setup) {
                Some(_) => readiness::Recipe::Set(&repository.name),
                None => readiness::Recipe::Unset(Some(&repository.name)),
            }
        }
        (Some(factory), Err(_)) => {
            let any = factory.settings.as_ref().is_some_and(|settings| {
                settings
                    .value
                    .repos
                    .values()
                    .any(|repo| repo.setup.is_some())
            });
            if any {
                readiness::Recipe::Unnamed
            } else {
                readiness::Recipe::Unset(None)
            }
        }
    };
    let required = repository
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|repository| priory_runtime::protection::required_checks(&repo, repository));
    let report = readiness::assess(&repo, gate, recipe, required);
    if json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
        return ExitCode::SUCCESS;
    }
    println!(
        "readiness: {} of {} met, {} missing, {} unknown",
        report.met,
        report.criteria.len(),
        report.missing,
        report.unknown
    );
    for criterion in &report.criteria {
        let status = match criterion.status {
            readiness::Status::Met => "met",
            readiness::Status::Missing => "missing",
            readiness::Status::Unknown => "unknown",
        };
        println!("{status}\t{}\t{}", criterion.id, criterion.detail);
        if criterion.status != readiness::Status::Met {
            println!("\tfix: {}", criterion.fix);
        }
    }
    ExitCode::SUCCESS
}

/// Prints each workflow's irreversible steps with their gates, its paths to one with no human edge,
/// the guarded calls each agent can make and the outcomes the daemon verifies, as four tables or
/// as JSON.
fn print_explanation(factory: &factory::Factory, json: bool) {
    let risk = history(factory);
    if json {
        let mut flows = listing::flows(factory, None);
        listing::with_risk_estimates(&mut flows, risk.as_ref());
        if let Some(flows) = flows.as_object_mut() {
            flows.remove("workflows");
            flows.remove("kit");
            let investigators: Vec<_> = explain::investigators(factory)
                .into_iter()
                .map(|investigator| {
                    serde_json::json!({
                        "agent": investigator.agent,
                        "tools": investigator.tools,
                        "servers": investigator.servers.iter().map(|(name, read_only)| {
                            serde_json::json!({ "name": name, "read_only": read_only })
                        }).collect::<Vec<_>>(),
                    })
                })
                .collect();
            if !investigators.is_empty() {
                flows.insert("investigators".to_owned(), investigators.into());
            }
            let credentials: Vec<_> = priory_factory::secrets::credentials(factory)
                .into_iter()
                .map(|row| {
                    serde_json::json!({
                        "agent": row.agent,
                        "secrets": row.secrets,
                        "gets": row.gets.iter().map(|(name, repos)| {
                            serde_json::json!({ "env": name, "repos": repos })
                        }).collect::<Vec<_>>(),
                    })
                })
                .collect();
            if !credentials.is_empty() {
                flows.insert("credentials".to_owned(), credentials.into());
            }
        }
        state::emit(&flows.to_string());
        return;
    }
    let gates: Vec<_> = factory
        .workflows
        .iter()
        .flat_map(|(name, workflow)| {
            explain::gates(&workflow.value)
                .into_iter()
                .map(move |gate| (name, gate))
        })
        .collect();
    let paths: Vec<_> = factory
        .workflows
        .iter()
        .flat_map(|(name, workflow)| {
            explain::unattended_paths(&workflow.value)
                .into_iter()
                .map(move |path| (name, path))
        })
        .collect();
    let tools = explain::tools(factory);
    let cell = |text: &str| {
        text.replace('\t', "\\t")
            .replace('\r', "\\r")
            .replace('\n', "\\n")
    };
    let history = |workflow: &str, step: &str| {
        let Some(risk) = &risk else {
            return "-\t-\t-".to_owned();
        };
        let history = risk.step_history(workflow, step);
        let share = |outcome: &str| {
            let (k, n) = (&history[outcome]["k"], &history["trials"]);
            match history["shown"].as_bool() {
                Some(true) => format!(
                    "{k} of {n}, 95% bound {:.1}%",
                    history[outcome]["p95"].as_f64().unwrap_or_default() * 100.0
                ),
                _ => format!("{k} of {n}, needs {}", risk::FLOOR),
            }
        };
        format!(
            "{}\t{}\t{}",
            history["caught"],
            share("judged_wrong"),
            share("landed_wrong")
        )
    };
    state::emit("workflow\tstep\tgate\tcaught\tjudged wrong\tlanded wrong");
    for (name, gate) in &gates {
        let shown = match &gate.autonomous {
            Some(reason) => format!("autonomous: {reason}"),
            None => gate.approved_by.join(", "),
        };
        state::emit(&format!(
            "{}\t{}\t{}\t{}",
            cell(name),
            cell(&gate.step),
            cell(&shown),
            history(name, &gate.step)
        ));
    }
    state::emit("");
    state::emit("workflow\tpath with no human decision\tcaught\tjudged wrong\tlanded wrong");
    for (name, path) in &paths {
        let step = path.last().map_or("", String::as_str);
        state::emit(&format!(
            "{}\t{}\t{}",
            cell(name),
            cell(&path.join(" -> ")),
            history(name, step)
        ));
    }
    state::emit("");
    state::emit("agent\tguard\tworkflow\twhy");
    for reach in &tools {
        state::emit(&format!(
            "{}\t{}\t{}\t{}",
            cell(&reach.agent),
            cell(&reach.guard),
            cell(&reach.workflow),
            cell(&reach.why)
        ));
    }
    let investigators = explain::investigators(factory);
    if !investigators.is_empty() {
        state::emit("");
        state::emit("investigator\tallows\tread only");
    }
    for investigator in investigators {
        for tool in &investigator.tools {
            state::emit(&format!(
                "{}\ttool {}\t-",
                cell(&investigator.agent),
                cell(tool)
            ));
        }
        for (server, read_only) in &investigator.servers {
            state::emit(&format!(
                "{}\tserver {}\t{}",
                cell(&investigator.agent),
                cell(server),
                cell(read_only.as_deref().unwrap_or("-"))
            ));
        }
    }
    state::emit("");
    state::emit("workflow\tstep\toutcome\tproof");
    for (name, workflow) in &factory.workflows {
        for (step, outcome, proof) in explain::proofs(&workflow.value) {
            state::emit(&format!(
                "{}\t{}\t{}\t{}",
                cell(name),
                cell(step),
                cell(outcome),
                proof.name()
            ));
        }
    }
    let sandboxes = factory
        .settings
        .as_ref()
        .map(|settings| &settings.value.sandboxes)
        .filter(|sandboxes| !sandboxes.is_empty());
    if sandboxes.is_some() {
        state::emit("");
        state::emit("workflow\tsandbox\tkind\tread\twrite\tenv");
        let listed = |items: &[String]| match items {
            [] => "-".to_owned(),
            items => cell(&items.join(", ")),
        };
        for name in factory
            .workflows
            .keys()
            .filter(|name| !name.starts_with("priory/"))
        {
            match factory.sandbox_of(name) {
                Some((sandbox, value)) => state::emit(&format!(
                    "{}\t{}\tbwrap\t{}\t{}\t{}",
                    cell(name),
                    cell(sandbox),
                    listed(&value.read),
                    listed(&value.write),
                    listed(&value.env)
                )),
                None => state::emit(&format!("{}\t-\t-\t-\t-\t-", cell(name))),
            }
        }
    }
    let credentials = priory_factory::secrets::credentials(factory);
    if !credentials.is_empty() {
        state::emit("");
        state::emit("agent\tsecrets\tgets");
    }
    for row in &credentials {
        let (secrets, gets) = match row.secrets {
            None => ("-".to_owned(), "the person's own credentials".to_owned()),
            Some(secrets) => (
                secrets.join(", "),
                row.gets
                    .iter()
                    .map(|(name, repos)| match repos {
                        None => (*name).to_owned(),
                        Some(repos) => format!("{name} ({})", repos.join(", ")),
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        };
        let none = |text: String| {
            if text.is_empty() {
                "none".to_owned()
            } else {
                text
            }
        };
        let (secrets, gets) = (none(secrets), none(gets));
        state::emit(&format!(
            "{}\t{}\t{}",
            cell(row.agent),
            cell(&secrets),
            cell(&gets)
        ));
    }
    let debates: Vec<_> = factory
        .workflows
        .iter()
        .flat_map(|(name, workflow)| {
            explain::debates(factory, &workflow.value)
                .into_iter()
                .map(move |(step, line)| (name, step, line))
        })
        .collect();
    if !debates.is_empty() {
        state::emit("");
        state::emit("workflow\tstep\tdebate");
        for (name, step, line) in &debates {
            state::emit(&format!("{}\t{}\t{}", cell(name), cell(step), cell(line)));
        }
    }
}

fn draw(dir: &Path, workflow: &std::ffi::OsStr) -> ExitCode {
    let Some(factory) = load(dir) else {
        return ExitCode::FAILURE;
    };
    let name = workflow.to_string_lossy();
    match factory.workflows.get(name.as_ref()) {
        Some(workflow) => {
            print!("{}", priory_factory::draw::mermaid(&workflow.value));
            ExitCode::SUCCESS
        }
        None => exit("draw", Err(format!("unknown workflow `{name}`"))),
    }
}

/// How long the tool guard waits for the daemon before it denies the call. The daemon answers
/// between two passes, and one pass takes over 10 seconds when its log is slow.
const GUARD_WAIT: Duration = Duration::from_secs(20);

/// How long the whole tool guard hook may take, under Claude's 30-second hook timeout.
const GUARD_DEADLINE: Duration = Duration::from_secs(23);

/// The `PreToolUse` hook's reason to deny the call, if any: none for a call no guard matches, and
/// the daemon's answer for one that matches. Anything but the daemon's yes denies, since a hook
/// that fails lets the call through. Also whether a guard matched it, and the command to run in
/// its place when the guard read a `gh api --input` file: see `guard::pin`.
fn guard(input: &Value) -> (Option<String>, bool, Option<String>) {
    let deny = |reason: &str| (Some(reason.to_owned()), true, None);
    let guards: priory_factory::guard::Guards = match std::env::var("PRIORY_GUARD") {
        Ok(json) if !json.is_empty() => match serde_json::from_str(&json) {
            Ok(guards) => guards,
            Err(error) => {
                return deny(&format!(
                    "Priory's tool guard could not read PRIORY_GUARD ({error}), so it denied this call."
                ));
            }
        },
        _ => Default::default(),
    };
    let tool = input["tool_name"].as_str().unwrap_or_default();
    if let Some(reason) = unnamed_server(tool, std::env::var("PRIORY_MCP_SERVERS").ok().as_deref())
    {
        return deny(&reason);
    }
    let command = shell_command(input);
    if std::env::var("PRIORY_CHECKOUT").as_deref() == Ok("detached")
        && let Some(publish) =
            priory_factory::publish::calls(tool, command.as_deref(), &input["tool_input"]).first()
    {
        return deny(&format!(
            "Priory denied `{}`: this run checks the change in a detached checkout, and nothing it does reaches the task's branch or GitHub. Report what you found in your result instead.",
            publish.call
        ));
    }
    let cwd = input["cwd"].as_str().map(PathBuf::from);
    let git = |dir: Option<&str>, args: &[&str]| {
        let mut git = Command::new("git");
        if let Some(cwd) = &cwd {
            git.current_dir(cwd);
        }
        if let Some(dir) = dir {
            git.args(["-C", dir]);
        }
        let output = git
            .args(args)
            .output()
            .ok()
            .filter(|output| output.status.success())?;
        Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    // The hook can rewrite only a command it gets as one string, and lets a call run unsandboxed
    // only after the prompt that gates it.
    let rewritable = input["tool_input"]["command"].is_string()
        && input["tool_input"]["dangerouslyDisableSandbox"] != true;
    let pinned = std::cell::RefCell::new(None);
    // The guard reads only a body the hook can then send itself: see `guard::pin`.
    let read_input = |path: &str| {
        let root = git(None, &["rev-parse", "--show-toplevel"]);
        let text = input_file(cwd.as_deref(), root.as_deref(), path).filter(|_| rewritable)?;
        let command = priory_factory::guard::pin(command.as_deref()?, &text)?;
        pinned.replace(Some(command));
        Some(text)
    };
    let hits = guards.hits(tool, command.as_deref(), &git, &read_input);
    let guarded = !hits.is_empty();
    let moves_head = command
        .as_deref()
        .is_some_and(priory_factory::guard::moves_head);
    let session = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty())
        .or_else(|| input["session_id"].as_str().map(str::to_owned))
        .unwrap_or_default();
    // Each guard the call hits needs its own yes: one allowed command must not carry another.
    for hit in hits {
        let line = serde_json::json!({ "guard": {
            "session": session, "guard": hit.guard, "call": hit.call, "tool": tool,
            "moves_head": moves_head,
        } });
        let reply =
            runtime::call(&runtime::home(), &line.to_string(), GUARD_WAIT).and_then(|reply| {
                serde_json::from_str::<Result<String, String>>(&reply)
                    .map_err(|error| format!("unreadable reply {reply:?}: {error}"))
            });
        match reply {
            Ok(Ok(_)) => {}
            Ok(Err(reason)) => return deny(&reason),
            Err(error) => {
                return deny(&format!(
                    "Priory denied `{}`: it is irreversible (guard `{}`) and the daemon did not confirm an approval within {}s ({error}). Run the call again in a minute. If that fails too, call the ask tool of the priory MCP server.",
                    hit.call,
                    hit.guard,
                    GUARD_WAIT.as_secs()
                ));
            }
        }
    }
    if let Some(reason) = staged_publish(input, tool, command.as_deref(), &session, &git) {
        return deny(&reason);
    }
    if let Some(reason) = private_terms(input, tool, command.as_deref(), &session) {
        return deny(&reason);
    }
    report_connector_use(tool);
    (None, guarded, pinned.into_inner())
}

/// The largest `gh api --input` file the tool guard reads: the hook sends the body as one
/// argument, which Linux caps at 128 KiB.
const INPUT_LIMIT: u64 = 100 * 1024;

/// The text of the `gh api --input` file at `path`, resolved from `cwd`, when it is a regular file
/// of at most `INPUT_LIMIT` bytes inside the worktree `root` or the temp directory.
fn input_file(cwd: Option<&Path>, root: Option<&str>, path: &str) -> Option<String> {
    use std::io::Read;
    let path = cwd.map_or_else(|| PathBuf::from(path), |cwd| cwd.join(path));
    let path = path.canonicalize().ok()?;
    let inside = root
        .map(PathBuf::from)
        .into_iter()
        .chain([std::env::temp_dir()])
        .filter_map(|dir| dir.canonicalize().ok())
        .any(|dir| path.starts_with(dir));
    // Checked before the open, which would wait on a FIFO.
    let metadata = std::fs::metadata(&path).ok()?;
    if !inside || !metadata.is_file() || metadata.len() > INPUT_LIMIT {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(&path)
        .ok()?
        .take(INPUT_LIMIT + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= INPUT_LIMIT).then_some(text)
}

/// The daemon's denial of a call that may write outside the machine, at the irreversible step of
/// a staged task, whose pane sets `PRIORY_STAGED`. Staging denies by default: every call but the
/// reads `staged::writes` lists goes to the daemon, which records it as what the step would do.
/// Anything but the daemon's yes denies.
fn staged_publish(
    input: &Value,
    tool: &str,
    command: Option<&str>,
    session: &str,
    git: priory_factory::guard::Git,
) -> Option<String> {
    std::env::var_os("PRIORY_STAGED").filter(|flag| !flag.is_empty())?;
    let path = input["tool_input"]["file_path"]
        .as_str()
        .or_else(|| input["tool_input"]["notebook_path"].as_str());
    for call in priory_factory::staged::writes(tool, command, path, git) {
        // An MCP call's arguments are what it would write.
        let call = match tool.starts_with("mcp__") {
            true => format!("{call} {}", input["tool_input"]),
            false => call,
        };
        let line = serde_json::json!({ "guard": {
            "session": session, "guard": priory_factory::guard::STAGED_PUBLISH,
            "call": call, "tool": tool, "moves_head": false,
        } });
        let reply =
            runtime::call(&runtime::home(), &line.to_string(), GUARD_WAIT).and_then(|reply| {
                serde_json::from_str::<Result<String, String>>(&reply)
                    .map_err(|error| format!("unreadable reply {reply:?}: {error}"))
            });
        match reply {
            Ok(Ok(_)) => {}
            Ok(Err(reason)) => return Some(reason),
            Err(error) => {
                return Some(format!(
                    "Priory denied `{call}`: this task is a staged trial, and the daemon did not record the call within {}s ({error}).",
                    GUARD_WAIT.as_secs()
                ));
            }
        }
    }
    None
}

/// Why the call may not publish, when the factory has private terms: one is in what it would
/// publish to a repository the factory lists, or Priory cannot read what it would publish.
fn private_terms(
    input: &Value,
    tool: &str,
    command: Option<&str>,
    session: &str,
) -> Option<String> {
    std::env::var_os("PRIORY_PRIVATE").filter(|flag| !flag.is_empty())?;
    let publishes = priory_factory::publish::calls(tool, command, &input["tool_input"]);
    if publishes.is_empty() {
        return None;
    }
    let asked = runtime::call(&runtime::home(), r#"{"private":{}}"#, GUARD_WAIT)
        .and_then(|reply| {
            serde_json::from_str::<Result<String, String>>(&reply)
                .map_err(|_| "unreadable reply".to_owned())
        })
        .and_then(|rules| rules)
        .and_then(|rules| serde_json::from_str(&rules).map_err(|_| "unreadable rules".to_owned()));
    let rules: priory_factory::private::Private = match asked {
        Ok(rules) => rules,
        Err(error) => {
            return Some(format!(
                "Priory denied this call: it publishes, and the daemon did not give the factory's private terms ({error}). Try again."
            ));
        }
    };
    let cwd = input["cwd"]
        .as_str()
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    publishes.iter().find_map(|publish| {
        let reason = priory_core::private::screen(&rules, &cwd, publish).err()?;
        let line = serde_json::json!({ "guard": {
            "session": session, "guard": priory_factory::guard::PRIVATE,
            "call": publish.call, "tool": tool, "moves_head": false,
        } });
        // Best effort: the daemon records the denial, which stands either way.
        let _ = runtime::call(&runtime::home(), &line.to_string(), Duration::from_secs(1));
        Some(reason)
    })
}

/// The denial of an MCP tool whose server is none of `servers`, the comma-separated servers a run
/// with claude.ai connectors or a server Claude Code provides gets, as its tools name them. It starts without
/// `--strict-mcp-config`, so every connector of the person's account and every plugin's server
/// load too, and no permission rule can name the ones Priory cannot list.
fn unnamed_server(tool: &str, servers: Option<&str>) -> Option<String> {
    let servers = servers.filter(|servers| !servers.is_empty())?;
    let name = tool.strip_prefix("mcp__")?;
    if servers
        .split(',')
        .any(|server| name.starts_with(&format!("{server}__")))
    {
        return None;
    }
    let server = name.rsplit_once("__").map_or(name, |(server, _)| server);
    Some(format!(
        "Priory denied `{tool}`: this run gets only the MCP servers and claude.ai connectors its agent names ({}), and `{server}` is none of them. Do not try it another way: carry on with your other sources.",
        servers.split(',').collect::<Vec<_>>().join(", ")
    ))
}

/// A shell tool's command in a hook's input: Claude's string, or Codex's words quoted for a shell.
fn shell_command(input: &Value) -> Option<String> {
    match &input["tool_input"]["command"] {
        Value::String(command) => Some(command.clone()),
        Value::Array(words) => Some(
            words
                .iter()
                .map(|word| {
                    format!(
                        "'{}'",
                        word.as_str().unwrap_or_default().replace('\'', r"'\''")
                    )
                })
                .collect::<Vec<_>>()
                .join(" "),
        ),
        _ => None,
    }
}

/// Prints the `PreToolUse` hook's deny for `reason`.
fn print_deny(reason: &str) {
    let output = serde_json::json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": reason,
    } });
    println!("{output}");
}

/// The `PreToolUse` hook of a person's own session: it denies a verb only a person runs, since the
/// model decided the call, and asks no daemon. It exits 0 with a deny, as a failed hook lets a call through.
fn outside_hook() -> ExitCode {
    let reason = match serde_json::from_reader::<_, Value>(std::io::stdin()) {
        Err(error) => Some(format!(
            "Priory's person guard could not read this call ({error}), so it denied it."
        )),
        Ok(input) => shell_command(&input)
            .and_then(|command| priory_factory::guard::person(&command).into_iter().next())
            .map(|hit| match hit.guard.as_str() {
                priory_factory::guard::PERSON => format!(
                    "Priory denied `{}`: only a person runs it, and a model decided this call. Tell the person, who can run it themselves: ! {}",
                    hit.call, hit.call
                ),
                _ => format!(
                    "Priory denied {}: the guard cannot read it, so it cannot tell whether it runs a verb only a person runs.",
                    hit.call
                ),
            }),
    };
    if let Some(reason) = reason {
        print_deny(&reason);
    }
    ExitCode::SUCCESS
}

/// `priory mcp --outside`: the MCP server of a session Priory did not start, a person verb that
/// `main` refuses in a run. The daemon's home and state name the factory it reaches.
fn outside_mcp() -> ExitCode {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if !set("PRIORY_HOME") || !set("PRIORY_DB") {
        eprintln!(
            "priory mcp --outside: set PRIORY_HOME and PRIORY_DB to the daemon's, so the server reaches its factory"
        );
        return ExitCode::from(2);
    }
    exit("mcp", mcp::serve_outside(asking_session().as_deref()))
}

/// How long a call that news cannot hold waits for the daemon to show it.
const NEWS_WAIT: Duration = Duration::from_secs(1);

/// What the hook keeps of its deadline to print its answer.
const NEWS_MARGIN: Duration = Duration::from_millis(500);

/// One unread news item: its id, whether no call showed it yet, and its text.
type News = (i64, bool, String);

/// The run's session, as the pane or the hook's input names it.
fn hook_session(input: &Value) -> Option<String> {
    std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty())
        .or_else(|| input["session_id"].as_str().map(str::to_owned))
}

/// `wait`, or what is left of the hook's deadline `by` when less.
fn within(wait: Duration, by: std::time::Instant) -> Duration {
    wait.min(by.saturating_duration_since(std::time::Instant::now()))
}

/// The unread news of `session`, waiting `wait` for the daemon: none without the marker the daemon
/// writes, or when the daemon does not answer, since news is no approval and must not stop a call.
fn news(session: &str, wait: Duration) -> Vec<News> {
    let marker = priory_runtime::jail::news_dir(&runtime::home(), session).join("news");
    if wait.is_zero() || session.is_empty() || !marker.exists() {
        return Vec::new();
    }
    let line = serde_json::json!({ "news": { "session": session } });
    runtime::call(&runtime::home(), &line.to_string(), wait)
        .ok()
        .and_then(|reply| serde_json::from_str::<Result<String, String>>(&reply).ok())
        .and_then(Result::ok)
        .and_then(|news| serde_json::from_str(&news).ok())
        .unwrap_or_default()
}

/// Tells the daemon that the hook has `news`, as `mark`: `shown`, or `read` when it refuses the call
/// with it. Returns the texts. Best effort: news left unmarked comes with the next call too.
fn got_news(session: &str, mark: &str, news: Vec<News>, by: std::time::Instant) -> Option<String> {
    if news.is_empty() {
        return None;
    }
    let ids: Vec<i64> = news.iter().map(|(id, ..)| *id).collect();
    let line = serde_json::json!({ "news": { "session": session, mark: ids } });
    let _ = runtime::call(&runtime::home(), &line.to_string(), within(NEWS_WAIT, by));
    let texts: Vec<String> = news.into_iter().map(|(.., text)| text).collect();
    Some(texts.join("\n"))
}

/// Whether the call opens a pull request, pushes, or ends or sleeps the run.
fn holds_for_news(input: &Value) -> bool {
    let tool = input["tool_name"].as_str().unwrap_or_default();
    priory_factory::guard::holds_for_news(tool, shell_command(input).as_deref())
}

/// How long the hook waits for the daemon's answer to its gauge reading.
const GAUGE_WAIT: Duration = Duration::from_secs(1);

/// The context gauge's line for this call: the daemon's warning once the session's context, read
/// from its transcript's tail, reaches the agent's `contextGauge` (`PRIORY_CONTEXT_GAUGE`), with the
/// line that tells the daemon the call showed it. A subagent's call hears none.
fn gauge_context(input: &Value) -> Option<(String, Value)> {
    let threshold: u64 = std::env::var("PRIORY_CONTEXT_GAUGE").ok()?.parse().ok()?;
    if input["agent_id"].as_str().is_some_and(|id| !id.is_empty()) {
        return None;
    }
    let usage = priory_runtime::transcript::tail(Path::new(input["transcript_path"].as_str()?))?;
    let context = usage.context?;
    let window = std::env::var("PRIORY_CONTEXT_WINDOW")
        .ok()
        .and_then(|window| window.parse().ok())
        .or_else(|| factory::context_window(usage.model.as_deref()?))?;
    if priory_core::gauge::percent(context, window) < threshold {
        return None;
    }
    let mut line = json!({ "gauge": {
        "session": hook_session(input)?, "context": context, "model": usage.model,
    } });
    let text = daemon_text(&line, GAUGE_WAIT)?;
    line["gauge"]["heard"] = true.into();
    Some((text, line))
}

/// The daemon's non-empty text for the hook's `line`, if it answers within `wait`.
fn daemon_text(line: &Value, wait: Duration) -> Option<String> {
    runtime::call(&runtime::home(), &line.to_string(), wait)
        .ok()
        .and_then(|reply| serde_json::from_str::<Result<String, String>>(&reply).ok())
        .and_then(Result::ok)
        .filter(|text| !text.is_empty())
}

/// The budget notice the daemon left for this run's main agent, which the hook then tells the daemon
/// it showed, so it shows once. None
/// without the file the daemon writes, so a call costs no round trip without one.
fn budget_context(input: &Value) -> Option<String> {
    if input["agent_id"].as_str().is_some_and(|id| !id.is_empty()) {
        return None;
    }
    let session = hook_session(input)?;
    if !priory_core::notice::marker(&runtime::home(), &session).exists() {
        return None;
    }
    let text = daemon_text(&json!({ "budget": { "session": session } }), GAUGE_WAIT)?;
    let heard = json!({ "budget": { "session": session, "heard": true } });
    let _ = daemon_text(&heard, GAUGE_WAIT);
    Some(text)
}

/// How long the hook waits for the daemon to say which matching files a run has not got yet.
const SCOPED_WAIT: Duration = Duration::from_secs(1);

/// How long the whole lookup of a file tool's skills and memories may take.
const SCOPED_DEADLINE: Duration = Duration::from_secs(3);

/// What the added text says when the daemon recorded that the run got the file.
const SCOPED_ONCE: &str = "This run gets it once.";

/// What it says when the daemon did not answer within `SCOPED_WAIT`, so a later call may add it again.
const SCOPED_UNCHECKED: &str = "Priory could not check whether this run already got it.";

/// The Claude tools that read, edit or create the file their input names.
const FILE_TOOLS: [&str; 5] = ["Read", "Edit", "Write", "MultiEdit", "NotebookEdit"];

/// The text of each skill and memory whose `paths` match the file a file tool's call names, that
/// the run has not got yet. Without a daemon to ask, every match counts as new.
fn scoped_context(input: &Value) -> Option<String> {
    let tool = input["tool_name"].as_str()?;
    if !FILE_TOOLS.contains(&tool) {
        return None;
    }
    let arguments = &input["tool_input"];
    let path = arguments["file_path"]
        .as_str()
        .or_else(|| arguments["notebook_path"].as_str())?;
    let listed = std::env::var_os("PRIORY_PATHS").filter(|file| !file.is_empty())?;
    let root = std::env::var_os("PRIORY_WORKTREE").filter(|root| !root.is_empty())?;
    let cwd = input["cwd"]
        .as_str()
        .map_or_else(|| PathBuf::from(&root), PathBuf::from);
    let relative = relative_path(&cwd.join(path), Path::new(&root))?;
    let scoped: Vec<priory_factory::paths::Scoped> =
        serde_json::from_slice(&std::fs::read(listed).ok()?).ok()?;
    let matched: Vec<(&priory_factory::paths::Scoped, &str)> = scoped
        .iter()
        .filter_map(|entry| {
            let glob = entry
                .globs
                .iter()
                .find(|glob| priory_factory::paths::matches(glob, &relative))?;
            Some((entry, glob.as_str()))
        })
        .collect();
    if matched.is_empty() {
        return None;
    }
    let session = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty())
        .or_else(|| input["session_id"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let files: Vec<&str> = matched
        .iter()
        .map(|(entry, _)| entry.file.as_str())
        .collect();
    let line = serde_json::json!({ "scoped": { "session": session, "files": files } });
    let new: Option<Vec<String>> = runtime::call(&runtime::home(), &line.to_string(), SCOPED_WAIT)
        .ok()
        .and_then(|reply| serde_json::from_str::<Result<String, String>>(&reply).ok())
        .and_then(Result::ok)
        .map(|new| new.lines().map(str::to_owned).collect());
    let once = match new {
        Some(_) => SCOPED_ONCE,
        None => SCOPED_UNCHECKED,
    };
    let texts: Vec<String> = matched
        .iter()
        .filter(|(entry, _)| new.as_ref().is_none_or(|new| new.contains(&entry.file)))
        .map(|(entry, glob)| {
            format!(
                "Priory adds the {} `{}` ({}) because `{relative}` matches `{glob}`. {once}\n\n{}",
                entry.kind,
                entry.name,
                entry.file,
                entry.text.trim_end()
            )
        })
        .collect();
    (!texts.is_empty()).then(|| texts.join("\n\n"))
}

/// `path` relative to `root`, with `/` between its parts, once `.` and `..` are resolved; none for
/// a path outside `root`. A link in either, such as macOS's `/tmp`, resolves through the parts
/// that exist.
fn relative_path(path: &Path, root: &Path) -> Option<String> {
    let lexical = |path: &Path| {
        let mut out = PathBuf::new();
        for part in path.components() {
            match part {
                std::path::Component::ParentDir => {
                    out.pop();
                }
                std::path::Component::CurDir => {}
                part => out.push(part),
            }
        }
        out
    };
    let resolved = |path: &Path| {
        let path = lexical(path);
        let mut existing = path.as_path();
        let mut rest = Vec::new();
        loop {
            if let Ok(real) = existing.canonicalize() {
                return Some(
                    rest.iter()
                        .rev()
                        .fold(real, |real: PathBuf, part| real.join(part)),
                );
            }
            rest.push(existing.file_name()?.to_owned());
            existing = existing.parent()?;
        }
    };
    let inside = |path: &Path, root: &Path| {
        let relative = path.strip_prefix(root).ok()?;
        let parts: Option<Vec<&str>> = relative
            .components()
            .map(|part| part.as_os_str().to_str())
            .collect();
        Some(parts?.join("/")).filter(|relative| !relative.is_empty())
    };
    inside(&lexical(path), &lexical(root)).or_else(|| inside(&resolved(path)?, &resolved(root)?))
}

/// Tells the daemon a run used a connector with an open sign-in to-do, so it can clear the item.
/// Best effort after the guards allowed the call: a daemon that does not answer holds it for 1s at most.
fn report_connector_use(tool: &str) {
    let Some(name) = tool.strip_prefix("mcp__") else {
        return;
    };
    let Some((server, short)) = name.rsplit_once("__") else {
        return;
    };
    let watched = std::env::var("PRIORY_CONNECTORS").unwrap_or_default();
    if priory_factory::guard::SIGN_IN_TOOLS.contains(&short)
        || !watched.split(',').any(|name| name == server)
    {
        return;
    }
    let line = serde_json::json!({ "connector_used": server });
    let _ = runtime::call(&runtime::home(), &line.to_string(), Duration::from_secs(1));
}

/// Sends the plan's rate limits in a Claude Code status line's input to the daemon, as a usage
/// cap's reading of the run in `PRIORY_SESSION`. It prints nothing and never fails, so the run's
/// status line stays empty. The daemon names the account, so this never reads `.claude.json`.
fn status_line() {
    use priory_core::plan_usage::readings;
    let Some(session) = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    let Ok(input) = serde_json::from_reader::<_, Value>(std::io::stdin()) else {
        return;
    };
    let Some(snapshot) = readings::status_line(&input, jiff::Timestamp::now()) else {
        return;
    };
    if let Some(line) = readings::line(&session, &snapshot) {
        let _ = runtime::call(&runtime::home(), &line, Duration::from_secs(1));
    }
}

/// Reports a harness hook to the daemon: `event`, with the session and prompt from the hook's JSON
/// on stdin. A run's pane sets `PRIORY_SESSION`; a stdin session apart from it is the harness's own.
fn hook(event: &str) -> ExitCode {
    if event == "StatusLine" {
        status_line();
        return ExitCode::SUCCESS;
    }
    if event == "PreToolUse" {
        // A hook that fails or that Claude kills lets the call through, so a guard that panics or
        // hangs anywhere, in git, the connect or the reply, denies before Claude's timeout.
        let (sender, receiver) = std::sync::mpsc::channel();
        // News takes only what the guard leaves, so a slow daemon never denies a call over it.
        let by = std::time::Instant::now() + GUARD_DEADLINE - NEWS_MARGIN;
        std::thread::spawn(move || {
            let checked = match serde_json::from_reader::<_, Value>(std::io::stdin()) {
                Ok(input) => match guard(&input) {
                    (None, guarded, pinned) => {
                        let hold = guarded || holds_for_news(&input);
                        let session = hook_session(&input).unwrap_or_default();
                        // A call that news holds waits for it as long as the hook may.
                        let wait = if hold { Duration::MAX } else { NEWS_WAIT };
                        // A subagent's call must not use up the main agent's news.
                        let subagent = input["agent_id"].as_str().is_some_and(|id| !id.is_empty());
                        // The acknowledgement keeps its own second of what is left.
                        let mut news = match subagent && !hold {
                            true => Vec::new(),
                            false => news(&session, within(wait, by - NEWS_WAIT)),
                        };
                        if subagent && !news.is_empty() {
                            let held = priory_core::news::SUBAGENT.to_owned();
                            let _ = sender.send((Some(held), None, None, None));
                            return;
                        }
                        let mark = if hold { "read" } else { "shown" };
                        news.retain(|(_, new, _)| hold || *new);
                        match got_news(&session, mark, news, by) {
                            Some(lines) if hold => {
                                (Some(priory_core::news::held(&lines)), None, None, None)
                            }
                            lines => {
                                let updated = pinned.map(|pinned| {
                                    let mut updated = input["tool_input"].clone();
                                    updated["command"] = pinned.into();
                                    updated
                                });
                                (None, lines, Some(input), updated)
                            }
                        }
                    }
                    (denied, ..) => (denied, None, None, None),
                },
                Err(error) => (
                    Some(format!(
                        "Priory's tool guard could not read this call ({error}), so it denied it."
                    )),
                    None,
                    None,
                    None,
                ),
            };
            let _ = sender.send(checked);
        });
        let (denied, news, input, updated) = receiver.recv_timeout(GUARD_DEADLINE).unwrap_or_else(|_| {
            let reason = format!(
                "Priory's tool guard failed or did not finish within {}s on this call, so it denied it. If it pushes, fetch the remote first, or push fewer commits at a time.",
                GUARD_DEADLINE.as_secs()
            );
            (Some(reason), None, None, None)
        });
        let budget = input.as_ref().and_then(budget_context);
        let gauge = input.clone().and_then(|input| {
            // Best effort too: a slow daemon adds nothing.
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || sender.send(gauge_context(&input)));
            let (text, heard) = receiver.recv_timeout(GAUGE_WAIT * 2).ok().flatten()?;
            // Only a warning this call shows is heard, so a late one comes with the next call.
            let _ = daemon_text(&heard, GAUGE_WAIT);
            Some(text)
        });
        let scoped = input.and_then(|input| {
            // Best effort: a lookup that fails or hangs adds nothing and never holds the call.
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || sender.send(scoped_context(&input)));
            receiver.recv_timeout(SCOPED_DEADLINE).ok().flatten()
        });
        let news = news.map(|news| {
            format!("Priory news for this task, which may end its work. {}\n{news}\nDecide with it before you open a pull request, push or end the step.", priory_core::news::DATA)
        });
        let context: Vec<String> = news
            .into_iter()
            .chain(budget)
            .chain(scoped)
            .chain(gauge)
            .collect();
        if let Some(reason) = denied {
            print_deny(&reason);
        } else if !context.is_empty() || updated.is_some() {
            let mut output = serde_json::json!({ "hookEventName": "PreToolUse" });
            if !context.is_empty() {
                output["additionalContext"] = context.join("\n\n").into();
            }
            // The daemon allowed each hit, and `pin` rewrote only a pending review's body.
            if let Some(updated) = updated {
                output["permissionDecision"] = "allow".into();
                output["updatedInput"] = updated;
            }
            println!("{}", serde_json::json!({ "hookSpecificOutput": output }));
        }
        return ExitCode::SUCCESS;
    }
    let input: serde_json::Value = match serde_json::from_reader(std::io::stdin()) {
        Ok(input) => input,
        Err(error) => {
            eprintln!("priory hook: stdin: {error}");
            return ExitCode::FAILURE;
        }
    };
    let Some(session) = input["session_id"].as_str() else {
        eprintln!("priory hook: stdin has no session_id");
        return ExitCode::FAILURE;
    };
    let priory = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty());
    let thread = priory
        .as_ref()
        .filter(|id| *id != session)
        .map(|_| session.to_owned());
    let signal = state::Signal {
        event: event.to_owned(),
        session: priory.unwrap_or_else(|| session.to_owned()),
        prompt: input["prompt"].as_str().map(str::to_owned),
        message: input["message"].as_str().map(str::to_owned),
        transcript: input["transcript_path"].as_str().map(str::to_owned),
        thread,
        source: input["source"].as_str().map(str::to_owned),
    };
    let line = serde_json::to_string(&signal).expect("signal serializes");
    match runtime::send(&runtime::home(), &line) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("priory hook: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_gate_that_prints_errors_to_both_streams_gives_stderrs_first_line() {
        let (status, error) = run_copied(Command::new("sh").args([
            "-c",
            "echo 'test a ... FAILED'; sleep 0.2; echo 'error: b' >&2; echo 'error: c' >&2; exit 3",
        ]))
        .unwrap();
        assert_eq!(status.code(), Some(3));
        assert_eq!(error.as_deref(), Some("error: b"));
        let (_, error) =
            run_copied(Command::new("sh").args(["-c", "echo 'test a ... FAILED'; exit 1"]))
                .unwrap();
        assert_eq!(error.as_deref(), Some("test a ... FAILED"));
    }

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
    use std::os::unix::fs::PermissionsExt;

    /// A fresh folder, removed when the test ends.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("priory-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir(&dir).unwrap();
            Dir(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn touch(file: &Path, dir: &Dir, holder: u32) -> Command {
        waiting(&dir.0.join("f"), holder, &"touch".into(), &[file.into()])
    }

    #[test]
    fn only_its_owner_enters_a_go_ahead_folder_and_a_planted_one_is_refused() {
        let dir = Dir::new("go-folder");
        let folder = go_ahead_folder(&dir.0, "1").unwrap();
        let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert!(go_ahead_folder(&dir.0, "1").is_err());
        std::fs::write(folder.with_file_name("planted"), "").unwrap();
        std::os::unix::fs::symlink(
            "planted",
            folder.with_file_name(format!("priory-go-{}-2", std::process::id())),
        )
        .unwrap();
        assert!(go_ahead_folder(&dir.0, "2").is_err());
    }

    #[test]
    fn a_command_runs_after_its_go_ahead_file_and_not_for_a_folder_of_that_name() {
        let dir = Dir::new("go-runs");
        let (folder, ran) = (dir.0.join("f"), dir.0.join("ran"));
        std::fs::create_dir_all(folder.join("go")).unwrap();
        let mut child = touch(&ran, &dir, std::process::id()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(child.try_wait().unwrap().is_none() && !ran.exists());
        std::fs::remove_dir(folder.join("go")).unwrap();
        std::fs::write(folder.join("go"), "").unwrap();
        assert!(child.wait().unwrap().success());
        assert!(ran.exists() && !folder.exists());
    }

    #[test]
    fn a_command_whose_holder_is_gone_never_runs() {
        let dir = Dir::new("go-gone");
        let (folder, ran) = (dir.0.join("f"), dir.0.join("ran"));
        std::fs::create_dir(&folder).unwrap();
        let mut holder = Command::new("true").spawn().unwrap();
        holder.wait().unwrap();
        let status = touch(&ran, &dir, holder.id()).status().unwrap();
        assert_eq!(status.code(), Some(125));
        assert!(!ran.exists() && !folder.exists());
    }
}
