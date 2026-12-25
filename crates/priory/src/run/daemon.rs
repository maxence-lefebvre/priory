//! The intake, the daemon, the web server, the gateway and the upgrade probes.

use crate::{exit, load, reply, usage};
use priory_core::{diocese, grades, post, reload, runners, serve, state};
use priory_factory::factory;
use priory_intake::{intake, request};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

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
pub(crate) fn intake_run(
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
pub(crate) fn intake_pre(args: Vec<String>) -> ExitCode {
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

pub(crate) fn serve(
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
pub(crate) fn upgrade_probe(dir: &Path) -> Result<(), String> {
    let factory = load(dir).ok_or("the factory does not load")?;
    drop(state::migrate()?);
    priory_intake::log::open(factory.log())
        .map(drop)
        .map_err(|error| error.to_string())
}

/// Whether a daemon on `dir` could start in this environment, where the one that runs holds `bound`.
pub(crate) fn upgrade_startable(dir: &Path, bound: Option<&str>) -> Result<(), String> {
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

/// `priory gateway`: the diocese's MCP endpoint, and the grants it takes.
pub(crate) fn gateway(args: Vec<String>) -> ExitCode {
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
pub(crate) fn serve_http(args: Vec<String>) -> ExitCode {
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
