//! `priory check` and `priory draw`: validate a factory, explain it and draw a workflow.

use crate::set_up::{history, load_with_kit, take_value};
use crate::{exit, load, tokens, usage};
use priory_core::{listing, risk, state};
use priory_factory::{explain, factory, plural, readiness, rules, stage};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// `priory check [DIR] [--kit KIT] [--verbose] [--explain [--json]]` or `priory check [DIR] --tokens`.
pub(crate) fn check(mut args: Vec<OsString>) -> ExitCode {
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
            let stages: Vec<_> = stages(factory)
                .map(|(workflow, step, stage, from)| {
                    serde_json::json!({
                        "workflow": workflow, "step": step,
                        "stage": stage.name(), "from": from.name(),
                    })
                })
                .collect();
            flows.insert("stages".to_owned(), stages.into());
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
    state::emit("");
    state::emit("workflow\tstep\tstage\tfrom");
    for (name, step, stage, from) in stages(factory) {
        state::emit(&format!(
            "{}\t{}\t{}\t{}",
            cell(name),
            cell(step),
            stage.name(),
            from.name()
        ));
    }
    let sandboxes = factory
        .settings
        .as_ref()
        .map(|settings| &settings.value.sandboxes)
        .filter(|sandboxes| !sandboxes.is_empty());
    if sandboxes.is_some() {
        state::emit("");
        state::emit("workflow\tsandbox\tkind\tread\twrite\tenv\tnetwork");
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
                    "{}\t{}\tbwrap\t{}\t{}\t{}\t{}",
                    cell(name),
                    cell(sandbox),
                    listed(&value.read),
                    listed(&value.write),
                    listed(&value.env),
                    match &value.network {
                        None => "shared".to_owned(),
                        Some(hosts) if hosts.is_empty() => "none".to_owned(),
                        Some(hosts) => cell(&hosts.join(", ")),
                    }
                )),
                None => state::emit(&format!("{}\t-\t-\t-\t-\t-\t-", cell(name))),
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

/// Each step of each workflow with its stage and whether its `stage` key or the rule gave it.
fn stages(
    factory: &factory::Factory,
) -> impl Iterator<Item = (&str, &str, stage::Stage, stage::Source)> {
    factory.workflows.iter().flat_map(|(name, workflow)| {
        let workflow = &workflow.value;
        workflow.steps.iter().map(move |step| {
            let (stage, from) = stage::stage(workflow, step);
            (name.as_str(), step.id.as_str(), stage, from)
        })
    })
}

/// `priory draw [DIR] WORKFLOW [--since WINDOW]`: with `--since`, each edge carries how many
/// tasks took it in the window and the share of them judged wrong after.
pub(crate) fn draw(dir: &Path, workflow: &str, since: Option<&str>) -> ExitCode {
    let Some(factory) = load(dir) else {
        return ExitCode::FAILURE;
    };
    let Some(loaded) = factory.workflows.get(workflow) else {
        return exit("draw", Err(format!("unknown workflow `{workflow}`")));
    };
    let Some(since) = since else {
        print!("{}", priory_factory::draw::mermaid(&loaded.value));
        return ExitCode::SUCCESS;
    };
    let rates = priory_core::state::open().and_then(|db| {
        let start = priory_core::report::start(&db, since, "now")?;
        priory_core::edges::rates(&db, workflow, &start).map_err(|error| error.to_string())
    });
    let rates = match rates {
        Ok(rates) => rates,
        Err(error) => return exit("draw", Err(error)),
    };
    let note = |step: &str, outcome: &str| {
        let rate = rates.get(&(step.to_owned(), outcome.to_owned()));
        Some(priory_core::edges::label(rate))
    };
    print!("{}", priory_factory::draw::annotated(&loaded.value, &note));
    ExitCode::SUCCESS
}
