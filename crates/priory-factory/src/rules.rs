use crate::factory::{
    ASK_SHAPE, Agent, Backend, Benchmark, CODEX_PROMPT_LIMIT, Caps, Checkout, Confidence, Debate,
    Decider, Effect, Factory, FilterValue, HELD_SIGNALS, Harness, IDLE_COMPACT_AFTER, INSTRUCTIONS,
    Intervention, KitFiles, Loaded, Moment, OPEN_MEMORIES_PR, OnChange, PermissionMode, Problem,
    Proof, Recipe, ScoreKind, ScoreOn, Scorer, Session, Step, Terminal, Trigger, Until, Workflow,
    join_instructions,
};
use crate::guard::{NEED_APPROVAL, OUTSIDE, PERSON, SIGN_IN, UNREADABLE};
use crate::labels;
use crate::lanes::{self, Lanes};
use crate::skills::Known;
use priory_runtime::servers;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

const ENDS: [&str; 2] = ["done", "stop"];

/// The factory in `dir` once it loads and passes every rule, or its problems.
pub fn validated(dir: &Path) -> Result<Factory, Vec<Problem>> {
    let (factory, mut problems) = crate::factory::load(dir);
    // Rules on a partly loaded factory would report references to the files that failed to parse.
    if problems.is_empty() {
        problems = check(&factory);
    }
    if problems.is_empty() {
        Ok(factory)
    } else {
        Err(problems)
    }
}

/// The gate's default timeout, which `[memory] give_up_after` stays below.
const GIVE_UP_LIMIT: Duration = Duration::from_secs(60 * 60);

fn check_give_up<T>(
    loaded: &Loaded<T>,
    give_up_after: Option<Duration>,
    problems: &mut Vec<Problem>,
) {
    if give_up_after.is_some_and(|after| after >= GIVE_UP_LIMIT) {
        problems.push(problem(
            loaded,
            loaded.lines.field("memory"),
            "`[memory] give_up_after` is below 1h, the default timeout of a gated command".into(),
        ));
    }
}

/// Loads the factory in `dir` and the kit checked out in `kit`, as `[kit]` places its files, and
/// checks both: a skill name nobody holds is then an error, and the kit's files count toward a
/// Codex agent's limit.
pub fn validated_with_kit(dir: &Path, kit: &Path) -> Result<(Factory, KitFiles), Vec<Problem>> {
    let (factory, problems) = crate::factory::load(dir);
    if !problems.is_empty() {
        return Err(problems);
    }
    let Some(settings) = factory.settings.as_ref().and_then(|s| s.value.kit.as_ref()) else {
        return Err(vec![Problem {
            file: PathBuf::from("factory.toml"),
            at: None,
            message: "`--kit` needs `[kit]`, which names the paths of the kit to read".into(),
        }]);
    };
    if !kit.is_dir() {
        return Err(vec![Problem {
            file: kit.to_path_buf(),
            at: None,
            message: "is not a folder, so `--kit` has no kit to read".into(),
        }]);
    }
    let (files, problems) = crate::factory::load_kit(kit, settings);
    if !problems.is_empty() {
        return Err(problems
            .into_iter()
            .map(|problem| Problem {
                file: kit.join(problem.file),
                ..problem
            })
            .collect());
    }
    let problems = check_with(&factory, Some(&files));
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok((factory, files))
}

pub fn check(factory: &Factory) -> Vec<Problem> {
    check_with(factory, None)
}

/// The problems of `factory`, with the files of a kit checkout when one is loaded.
fn check_with(factory: &Factory, kit: Option<&KitFiles>) -> Vec<Problem> {
    let known = Known::new(factory, kit);
    let mut problems = Vec::new();
    crate::abbots::check(factory, &mut problems);
    // Each machine shows when the others' windows lift, so none may mean its own local zone.
    for runner in factory
        .runners
        .values()
        .filter(|_| factory.runners.len() > 1)
    {
        for filter in &runner.value.filters {
            let Some(when) = &filter.when else { continue };
            if when.timezone.is_none() {
                problems.push(problem(
                    runner,
                    runner.lines.field("filters"),
                    format!(
                        "filter `{}` has a window with no `timezone`, which a factory of {} runners needs",
                        filter.matches,
                        factory.runners.len()
                    ),
                ));
            }
        }
    }
    if let Some(settings) = &factory.settings {
        check_give_up(settings, settings.value.memory.give_up_after, &mut problems);
        if settings
            .value
            .ci_timeout
            .is_some_and(|timeout| timeout.as_secs() < 600)
        {
            problems.push(problem(
                settings,
                settings.lines.field("ci_timeout"),
                "`ci_timeout` is under 10 minutes: a head with no checks finishes its gate only \
                 5 minutes after the pull request's last update"
                    .into(),
            ));
        }
    }
    for runner in factory.runners.values() {
        check_give_up(runner, runner.value.memory.give_up_after, &mut problems);
    }
    let bands = factory.bands();
    if let Some(settings) = &factory.settings {
        let unique: BTreeSet<_> = bands.iter().collect();
        if bands.is_empty() || unique.len() < bands.len() {
            problems.push(problem(
                settings,
                settings.lines.field("bands"),
                "`bands` needs at least one band, each named once".into(),
            ));
        }
        for band in factory.preempt() {
            let message = if !bands.contains(&band.as_str()) {
                format!(
                    "`preempt` names band `{band}`, which is not one of {}",
                    bands.join(", ")
                )
            } else if bands.last() == Some(&band.as_str()) {
                format!("`preempt` names band `{band}`, the last band, which has no band below it")
            } else {
                continue;
            };
            problems.push(problem(settings, settings.lines.field("queue"), message));
        }
        let ignore = factory.overlap_ignore();
        let mut catch_all = false;
        for glob in ignore {
            let why = crate::paths::problem(glob).or_else(|| {
                crate::paths::matches_every_path(&[glob]).then(|| {
                    catch_all = true;
                    format!(
                        "the path glob `{glob}` matches every file, which would turn the \
overlap hold off: set `overlap = false` instead"
                    )
                })
            });
            if let Some(why) = why {
                let message = format!("in `overlap_ignore`, {why}");
                problems.push(problem(settings, settings.lines.field("queue"), message));
            }
        }
        if !catch_all && crate::paths::matches_every_path(ignore) {
            let message = "in `overlap_ignore`, the path globs together match every file, which \
would turn the overlap hold off: set `overlap = false` instead"
                .to_string();
            problems.push(problem(settings, settings.lines.field("queue"), message));
        }
        if let Some(agent) = settings
            .value
            .queue
            .jam_agent
            .as_ref()
            .filter(|agent| !factory.agents.contains_key(*agent))
        {
            problems.push(problem(
                settings,
                settings.lines.field("queue"),
                format!("the jam agent `{agent}` does not exist"),
            ));
        }
        if let Some(agent) = settings
            .value
            .sweep
            .agent
            .as_ref()
            .filter(|agent| !factory.agents.contains_key(*agent))
        {
            problems.push(problem(
                settings,
                settings.lines.field("sweep"),
                format!("the sweeper agent `{agent}` does not exist"),
            ));
        }
        for script in &settings.value.sweep.scripts {
            if script.when.is_none() && script.every.is_none() {
                problems.push(problem(
                    settings,
                    settings.lines.field("sweep"),
                    format!(
                        "the sweep script `{}` needs `when`, `every` or both",
                        script.run
                    ),
                ));
            }
            let least = crate::factory::SCRIPT_EVERY_LEAST;
            if let Some(every) = script.every.filter(|every| *every < least) {
                problems.push(problem(
                    settings,
                    settings.lines.field("sweep"),
                    format!(
                        "the sweep script `{}` has `every` {}s: it needs to be {}s or more",
                        script.run,
                        every.as_secs(),
                        least.as_secs()
                    ),
                ));
            }
            let most = crate::factory::SCRIPT_EVERY_MOST_DAYS;
            if let Some(every) = script.every.filter(|every| every.as_secs() > most * 86400) {
                problems.push(problem(
                    settings,
                    settings.lines.field("sweep"),
                    format!(
                        "the sweep script `{}` has `every` {}s: it needs to be {most}d or less",
                        script.run,
                        every.as_secs()
                    ),
                ));
            }
        }
        if let Some(kit) = &settings.value.kit {
            let at = settings.lines.field("kit");
            for message in kit_problems(kit, settings.value.memories.is_some()) {
                problems.push(problem(settings, at, message));
            }
        }
        let secrets = factory.secret_envs();
        for (name, sandbox) in &settings.value.sandboxes {
            for message in sandbox_problems(name, sandbox, &secrets) {
                problems.push(problem(
                    settings,
                    settings.lines.field("sandboxes"),
                    message,
                ));
            }
        }
        if let Some(memories) = &settings.value.memories {
            let at = settings.lines.field("memories");
            for message in memories_problems(memories, settings.value.kit.as_ref()) {
                problems.push(problem(settings, at, message));
            }
        }
        let one_shots = [
            ("handler", "handler", settings.value.handler.as_ref()),
            ("search", "summarizer", settings.value.search.tldr.as_ref()),
        ];
        for (field, role, name) in one_shots {
            let Some(name) = name else {
                continue;
            };
            let refused = match factory.agents.get(name) {
                None => Some(format!("the {role} agent `{name}` does not exist")),
                Some(agent) if !matches!(agent.value.harness, Harness::ClaudeCode) => Some(
                    format!("the {role} agent `{name}` needs harness = \"claude-code\""),
                ),
                Some(_) => None,
            };
            if let Some(message) = refused {
                problems.push(problem(settings, settings.lines.field(field), message));
            }
        }
        if let Some(critic) = &settings.value.critic {
            let refused = match factory.scorers.get(critic) {
                None => Some(format!("the critic `{critic}` is no scorer in scorers/")),
                Some(scorer) if scorer.value.on != ScoreOn::Result => Some(format!(
                    "the critic `{critic}` reads on = \"{}\": a critic reads a plan, which names no commit, so use one on result",
                    scorer.value.on.name()
                )),
                Some(_) => None,
            };
            if let Some(message) = refused {
                problems.push(problem(settings, settings.lines.field("critic"), message));
            }
        }
        for name in &settings.value.autopilot.approve_plans {
            let refused = match factory.workflows.get(name) {
                None => Some(format!(
                    "`approve_plans` names workflow `{name}`, which does not exist"
                )),
                Some(_) if settings.value.critic.is_none() => Some(format!(
                    "`approve_plans` names workflow `{name}`, and the factory has no `critic` to read its plans first"
                )),
                Some(flow) => plan_never_approved(name, &flow.value),
            };
            if let Some(message) = refused {
                problems.push(problem(
                    settings,
                    settings.lines.field("autopilot"),
                    message,
                ));
            }
        }
        if let Some(name) = &settings.value.pre_review {
            let refused = match factory.scorers.get(name) {
                None => Some(format!("the pre-review `{name}` is no scorer in scorers/")),
                Some(scorer) if scorer.value.kind != ScoreKind::Judge => Some(format!(
                    "the pre-review `{name}` is of kind {}: a pre-review is a judge, which reads the lessons",
                    scorer.value.kind.name()
                )),
                Some(_) => None,
            };
            if let Some(message) = refused {
                problems.push(problem(
                    settings,
                    settings.lines.field("pre_review"),
                    message,
                ));
            }
        }
        // `sh -c ""` exits 0, so a blank gate would pass every proof.
        if settings
            .value
            .gate
            .as_deref()
            .is_some_and(|gate| gate.trim().is_empty())
        {
            problems.push(problem(
                settings,
                settings.lines.field("gate"),
                "`gate` is empty".to_owned(),
            ));
        }
        let commands = [
            ("asks", "deliver", &settings.value.asks.deliver),
            ("runs", "attach", &settings.value.runs.attach),
        ];
        for (table, key, named) in commands {
            if let Some(named) = named
                && let Some(refused) = not_executable(&factory.dir, named)
            {
                problems.push(problem(
                    settings,
                    settings.lines.field(table),
                    format!("`[{table}] {key}`: {refused}"),
                ));
            }
        }
        let cloud = &settings.value.cloud;
        if cloud.gateway && !cloud.gateway_url.as_deref().is_some_and(secure) {
            problems.push(problem(
                settings,
                settings.lines.field("cloud"),
                "`[cloud] gateway = true` needs `gateway_url`, the gateway's https MCP endpoint, which each cloud session connects to with its token; http is only for a loopback host".to_owned(),
            ));
        }
        if !cfg!(feature = "postgres") && settings.value.log.backend == Backend::Postgres {
            problems.push(problem(
                settings,
                settings.lines.field("log"),
                "[log] backend = \"postgres\" needs a priory built with `--features postgres`"
                    .to_owned(),
            ));
        }
        let search = &settings.value.search;
        if search.model.is_some() && search.command.is_some() {
            problems.push(problem(
                settings,
                settings.lines.field("search"),
                "[search] names both a model and a command: keep one".to_owned(),
            ));
        }
        if let Some(Err(message)) = settings
            .value
            .serve
            .as_ref()
            .map(|serve| serve.allows(serve.listen))
        {
            problems.push(problem(settings, settings.lines.field("serve"), message));
        }
        if factory
            .otlp_headers_env()
            .is_some_and(|name| !variable(name))
        {
            problems.push(problem(
                settings,
                settings.lines.field("telemetry"),
                "`headers_env` names the environment variable that holds the headers, such as \
                 OTEL_EXPORTER_OTLP_HEADERS, never the headers themselves"
                    .to_owned(),
            ));
        }
        if let Some(telemetry) = factory.telemetry() {
            let line = settings.lines.field("telemetry");
            let mut refuse = |message: String| problems.push(problem(settings, line, message));
            for group in &telemetry.metrics {
                if !crate::factory::METRIC_GROUPS.contains(&group.as_str()) {
                    refuse(format!(
                        "`metrics` names `{group}`, which is not a metrics group: the groups are {}",
                        crate::factory::METRIC_GROUPS.join(", ")
                    ));
                }
            }
            let least = crate::factory::METRICS_EVERY_LEAST;
            if let Some(every) = telemetry.metrics_every.filter(|every| *every < least) {
                refuse(format!(
                    "`metrics_every` is {}s: it needs to be {}s or more",
                    every.as_secs(),
                    least.as_secs()
                ));
            }
            if telemetry.metrics_cap == Some(0) {
                refuse("`metrics_cap` is 0: it needs to be 1 or more".to_owned());
            }
        }
        if settings
            .value
            .desk
            .repeat
            .is_some_and(|repeat| repeat.as_secs() < 60)
        {
            problems.push(problem(
                settings,
                settings.lines.field("desk"),
                "`[desk] repeat` is under 1 minute: it would notify a person every few seconds"
                    .to_owned(),
            ));
        }
        if let Some(upgrade) = &settings.value.upgrade {
            let line = settings.lines.field("upgrade");
            let mut refuse = |message: &str| {
                problems.push(problem(settings, line, message.to_owned()));
            };
            if settings.value.log.backend == crate::factory::Backend::Postgres {
                refuse(
                    "`[upgrade]` needs the herdr-bus log: Priory cannot tell whether a release \
                     changes a Postgres log's tables, so upgrade these machines by hand",
                );
            }
            if upgrade.units[0] == upgrade.units[1] {
                refuse(
                    "`[upgrade] units` names one unit twice: give the daemon's, then the intake's",
                );
            }
            if upgrade.every.is_some_and(|every| every.as_secs() < 600) {
                refuse("`[upgrade] every` is under 10 minutes: GitHub limits anonymous requests");
            }
        }
        if settings
            .value
            .log
            .url_env
            .as_deref()
            .is_some_and(|name| !variable(name))
        {
            problems.push(problem(
                settings,
                settings.lines.field("log"),
                "`[log] url_env` names the environment variable that holds the connection \
                 string, such as PRIORY_LOG_URL, never the string itself"
                    .to_owned(),
            ));
        }
        if let Some(share) = settings
            .value
            .attention
            .notice
            .filter(|share| !(*share > 0.0 && *share <= 1.0))
        {
            problems.push(problem(
                settings,
                settings.lines.field("attention"),
                format!(
                    "`[attention] notice` is {share}: give a share above 0 and at most 1, such as 0.1"
                ),
            ));
        }
        if let Some(minutes) = settings
            .value
            .attention
            .notice_minutes
            .filter(|minutes| !(*minutes >= 0.0 && minutes.is_finite()))
        {
            problems.push(problem(
                settings,
                settings.lines.field("attention"),
                format!(
                    "`[attention] notice_minutes` is {minutes}: give person-minutes of 0 or more, such as 60"
                ),
            ));
        }
        let decisions = &settings.value.decisions;
        let points = [
            ("triage", &decisions.triage),
            ("intake", &decisions.intake),
            ("asks", &decisions.asks),
        ];
        for (point, decision) in points {
            let Some(decision) = decision else {
                continue;
            };
            let line = settings.lines.field("decisions");
            let mut refuse = |message: String| problems.push(problem(settings, line, message));
            if !variable(&decision.key_env) {
                refuse(format!(
                    "`[decisions.{point}] key_env` names the environment variable that holds the \
                     model's key, such as TYPESAFE_API_KEY, never the key itself"
                ));
            }
            for (key, share) in [
                ("agreement", decision.agreement),
                ("threshold", decision.threshold),
            ] {
                if let Some(share) = share.filter(|share| !(0.5..=1.0).contains(share)) {
                    refuse(format!(
                        "`[decisions.{point}] {key}` is {share}: give a share from 0.5 to 1, such as 0.9"
                    ));
                }
            }
            if decision.timeout().as_secs() > 30 {
                refuse(format!(
                    "`[decisions.{point}] timeout` is {}s: give at most 30s",
                    decision.timeout().as_secs()
                ));
            }
            if decision.daily_calls == Some(0) {
                refuse(format!(
                    "`[decisions.{point}] daily_calls` is 0: give at least 1"
                ));
            }
            let cases = factory.dir.join(&decision.evaluation);
            let loaded = match point {
                "triage" => labels::load_triage(&cases).map(|_| ()),
                "asks" => labels::load_asks(&cases).map(|_| ()),
                _ => labels::load_intake(&cases, &factory.bands()).map(|_| ()),
            };
            if let Err(why) = loaded {
                refuse(format!(
                    "`[decisions.{point}] evaluation` {}: {why}",
                    decision.evaluation.display()
                ));
            }
        }
        if settings.value.webhooks.is_some() && settings.value.serve.is_none() {
            problems.push(problem(
                settings,
                settings.lines.field("webhooks"),
                "`[webhooks]` needs a `[serve]` table to listen on".to_owned(),
            ));
        }
        for refused in settings
            .value
            .links
            .iter()
            .filter_map(|link| link.check().err())
        {
            problems.push(problem(settings, settings.lines.field("links"), refused));
        }
        let shortcut = settings
            .value
            .slack
            .as_ref()
            .and_then(|slack| slack.shortcut.as_ref());
        if let Some(shortcut) = shortcut {
            let line = settings.lines.field("slack");
            if shortcut.users.is_empty() {
                let message = "`[slack.shortcut] users` is empty, so nobody could use the shortcut";
                problems.push(problem(settings, line, message.to_owned()));
            }
            let slack_id = |user: &String| {
                user.len() > 1
                    && user.starts_with(['U', 'W'])
                    && user
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            };
            for user in shortcut.users.iter().filter(|user| !slack_id(user)) {
                let message = format!(
                    "`[slack.shortcut] users` `{user}` is not a Slack user id such as U0123ABCD"
                );
                problems.push(problem(settings, line, message));
            }
        }
        if let Some(caps) = &settings.value.caps {
            let line = settings.lines.field("caps");
            for lane in caps
                .lanes
                .keys()
                .filter(|lane| !crate::lanes::well_formed(lane))
            {
                let message = format!("`[caps.lanes]` `{lane}` is not a lane such as `team/theme`");
                problems.push(problem(settings, line, message));
            }
        }
        if let Some(request) = &settings.value.request {
            let line = settings.lines.field("request");
            if !factory.workflows.contains_key(&request.workflow) {
                let message = format!("`[request] workflow` `{}` does not exist", request.workflow);
                problems.push(problem(settings, line, message));
            }
            if let Some(band) = request.band.as_deref().filter(|band| !bands.contains(band)) {
                let message = format!(
                    "`[request] band` `{band}` is not one of {}",
                    bands.join(", ")
                );
                problems.push(problem(settings, line, message));
            }
        }
        if let Some(batch) = &settings.value.batch {
            let line = settings.lines.field("batch");
            match factory.workflows.get(&batch.workflow) {
                None => {
                    let message = format!("`[batch] workflow` `{}` does not exist", batch.workflow);
                    problems.push(problem(settings, line, message));
                }
                Some(flow) if !has_go(&flow.value) => {
                    let message = format!(
                        "`[batch] workflow` `{}` needs a human step after a model step: the go that starts the batch",
                        batch.workflow
                    );
                    problems.push(problem(settings, line, message));
                }
                Some(_) => {}
            }
            if let Some(entries) = batch
                .entries
                .as_ref()
                .filter(|entries| !factory.workflows.contains_key(*entries))
            {
                let message = format!("`[batch] entries` `{entries}` does not exist");
                problems.push(problem(settings, line, message));
            }
        }
        if !owner_name(settings.value.sweep.repo()) {
            problems.push(problem(
                settings,
                settings.lines.field("sweep"),
                "`[sweep] repo` needs to be `owner/name`".into(),
            ));
        }
        let at = settings.lines.field("repos");
        for (repo, recipes) in &settings.value.repos {
            if !owner_name(repo) {
                let message = format!("`[repos]` key `{repo}` needs to be `owner/name`");
                problems.push(problem(settings, at, message));
                continue;
            }
            if let Some(setup) = &recipes.cloud_setup {
                let table = format!("repos.\"{repo}\"");
                for message in
                    path_problems(&table, "a cloud setup script", &[("cloud_setup", setup)])
                {
                    problems.push(problem(settings, at, message));
                }
            }
            for moment in Moment::ALL {
                if let Some(recipe) = recipes.recipe(moment) {
                    let name = format!("`[repos.\"{repo}\"] {}`", moment.name());
                    if let Some(message) = recipe_problem(&settings.value.guard, &name, recipe) {
                        problems.push(problem(settings, at, message));
                    }
                }
            }
            for path in recipes.build.iter().flatten() {
                let inside = Path::new(path)
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)));
                if path.is_empty() || !inside {
                    let message = format!(
                        "`[repos.\"{repo}\"] build` path `{path}` needs to be a folder inside the worktree, with no `..`"
                    );
                    problems.push(problem(settings, at, message));
                }
            }
        }
        for message in settings.value.private.problems() {
            problems.push(problem(settings, settings.lines.field("private"), message));
        }
        let mut named: Vec<&str> = crate::guard::BUILT_IN.to_vec();
        named.push(crate::guard::PRIVATE);
        for command in &settings.value.guard.commands {
            let message = if named.contains(&command.name.as_str()) {
                format!(
                    "`[guard]` command `{}` has the name of another guard",
                    command.name
                )
            } else if command.run.is_empty() {
                format!(
                    "`[guard]` command `{}` needs a program in `run`",
                    command.name
                )
            } else {
                named.push(&command.name);
                continue;
            };
            problems.push(problem(settings, settings.lines.field("guard"), message));
        }
        let guard = &settings.value.guard;
        let known = guard.names();
        let granted: Vec<&String> = factory
            .workflows
            .values()
            .flat_map(|flow| {
                let steps = flow.value.steps.iter().flat_map(|step| &step.guard.allow);
                flow.value.guard.allow.iter().chain(steps)
            })
            .collect();
        for (name, cap) in &guard.caps {
            let why = if !known.contains(name) {
                UNKNOWN_GUARD
            } else if name == PERSON || name == OUTSIDE {
                PERSON_ONLY
            } else if name == UNREADABLE {
                UNREAD
            } else if name == SIGN_IN {
                SIGN_IN_ONLY
            } else if !granted.contains(&name) {
                "which no workflow's or step's `guard.allow` names, so nothing grants it"
            } else if cap.max_per_task.is_none() && cap.max_per_day.is_none() {
                "and caps nothing: set `max_per_task` or `max_per_day`"
            } else {
                continue;
            };
            let message = format!("`[guard.caps]` names `{name}`, {why}");
            problems.push(problem(settings, settings.lines.field("guard"), message));
        }
    }
    check_caps(factory, &mut problems);
    for (name, trigger) in &factory.triggers {
        for read in trigger.value.reads() {
            let message = if read == name {
                format!(
                    "`[journal] reads` lists `{name}` itself: its runs read their own journal already"
                )
            } else if !factory.triggers.contains_key(read) {
                format!("`[journal] reads` lists `{read}`, which is no trigger of the factory")
            } else {
                continue;
            };
            problems.push(problem(trigger, trigger.lines.field("journal"), message));
        }
    }
    check_github_tokens(factory, &mut problems);
    crate::review_tokens::check(factory, &mut problems);
    // `cli` is priory-intake's `request::TRIGGER`, which this crate cannot name.
    if let Some(cli) = factory.triggers.get("cli")
        && cli.value.decision.is_some()
    {
        problems.push(problem(
            cli,
            cli.lines.field("decision"),
            "a person types each `priory request`, so the `cli` trigger takes no `decision`"
                .to_owned(),
        ));
    }
    for trigger in factory.triggers.values() {
        check_band(
            trigger,
            "band",
            trigger.value.band.as_deref(),
            &bands,
            &mut problems,
        );
        if !factory.workflows.contains_key(&trigger.value.workflow) {
            problems.push(problem(
                trigger,
                trigger.lines.field("workflow"),
                format!("workflow `{}` does not exist", trigger.value.workflow),
            ));
        }
        if let Some(lane) = trigger
            .value
            .lane
            .as_deref()
            .filter(|lane| !lanes::well_formed(lane))
        {
            problems.push(problem(
                trigger,
                trigger.lines.field("lane"),
                not_a_lane(lane),
            ));
        }
        check_lead(factory, trigger, &mut problems);
        check_auto_answer(trigger, &mut problems);
        check_pre(factory, trigger, &mut problems);
        check_debounce(trigger, &mut problems);
        check_intent(trigger, &mut problems);
        if trigger.value.decision.is_some() && factory.intake().is_none() {
            problems.push(problem(
                trigger,
                trigger.lines.field("decision"),
                "`decision = \"intake\"` needs a `[decisions.intake]` table in factory.toml"
                    .to_owned(),
            ));
        }
        let feedback =
            trigger.value.source == "github" && FEEDBACK.contains(&trigger.value.on.as_str());
        if trigger.value.closed.is_some() && !feedback {
            problems.push(problem(
                trigger,
                trigger.lines.field("closed"),
                format!(
                    "only a GitHub `{}` trigger has `closed`",
                    FEEDBACK.join("`, `")
                ),
            ));
        }
        match trigger.value.source.as_str() {
            "github" => check_github(trigger, &mut problems),
            "linear" | "linear.view" | "linear.project" => check_linear(trigger, &mut problems),
            "slack" => check_slack(trigger, &mut problems),
            "sentry" => check_hooked(
                trigger,
                &SENTRY,
                factory.sentry_webhook().is_some(),
                &mut problems,
            ),
            "honeycomb" => check_hooked(
                trigger,
                &HONEYCOMB,
                factory.honeycomb_webhook().is_some(),
                &mut problems,
            ),
            "figma" => check_hooked(
                trigger,
                &FIGMA,
                factory.figma_webhook().is_some(),
                &mut problems,
            ),
            "cloudwatch" => check_hooked(
                trigger,
                &CLOUDWATCH,
                factory.cloudwatch_webhook().is_some(),
                &mut problems,
            ),
            "intercom" => check_hooked(
                trigger,
                &INTERCOM,
                factory.intercom_webhook().is_some(),
                &mut problems,
            ),
            _ if trigger.value.backfill.is_some() => problems.push(problem(
                trigger,
                trigger.lines.field("backfill"),
                "only a GitHub, Linear or Slack trigger has `backfill`".into(),
            )),
            _ => {}
        }
        let checked = [
            "github",
            "linear",
            "linear.view",
            "linear.project",
            "sentry",
            "cloudwatch",
            "honeycomb",
            "figma",
            "intercom",
            "slack",
            "schedule",
        ];
        if !checked.contains(&trigger.value.source.as_str())
            && trigger
                .value
                .repo
                .as_deref()
                .is_some_and(|repo| !owner_name(repo))
        {
            problems.push(problem(
                trigger,
                trigger.lines.field("repo"),
                "a trigger's `repo` is `owner/name`".into(),
            ));
        }
        if trigger.value.source != "linear.project" && trigger.value.project.is_some() {
            problems.push(problem(
                trigger,
                trigger.lines.field("project"),
                "only a `linear.project` trigger names a `project`".into(),
            ));
        }
        for (key, _) in trigger
            .value
            .filter
            .iter()
            .flatten()
            .filter(|(key, value)| {
                value.one().is_none()
                    && (trigger.value.source != "linear.project" || *key != "state")
            })
        {
            problems.push(problem(
                trigger,
                trigger.lines.field("filter"),
                format!("filter `{key}` is a string, not a list"),
            ));
        }
        if trigger.value.source != "slack" && trigger.value.channel.is_some() {
            problems.push(problem(
                trigger,
                trigger.lines.field("channel"),
                "only a Slack trigger names a `channel`".into(),
            ));
        }
        let reviews = trigger.value.source == "github" && trigger.value.on == REVIEW_REQUESTED;
        for (field, set, what) in [
            ("reviewer", trigger.value.reviewer.is_some(), "a `reviewer`"),
            ("teams", trigger.value.teams.is_some(), "`teams`"),
            ("owner", trigger.value.owner.is_some(), "an `owner`"),
            ("repos", trigger.value.repos.is_some(), "`repos`"),
        ] {
            if !reviews && set {
                problems.push(problem(
                    trigger,
                    trigger.lines.field(field),
                    format!("only a GitHub `{REVIEW_REQUESTED}` trigger names {what}"),
                ));
            }
        }
        if trigger.value.source == "schedule" {
            check_schedule(trigger, &mut problems);
        } else {
            let value = &trigger.value;
            let fields = [
                ("at", value.at.is_some()),
                ("days", value.days.is_some()),
                ("every", value.every.is_some()),
                ("until", value.until.is_some()),
                ("late", value.late.is_some()),
                ("timezone", value.timezone.is_some()),
                ("prompt", value.prompt.is_some()),
            ];
            for (field, _) in fields.into_iter().filter(|(_, set)| *set) {
                problems.push(problem(
                    trigger,
                    trigger.lines.field(field),
                    format!("only a schedule trigger has `{field}`"),
                ));
            }
        }
    }
    check_consult(factory, &mut problems);
    for (name, agent) in &factory.agents {
        check_investigator(factory, name, agent, &mut problems);
    }
    for agent in factory.agents.values() {
        check_codex(known, agent, &mut problems);
        check_shared(agent, &mut problems);
        check_gauge(agent, &mut problems);
        check_cloud(agent, &mut problems);
        check_skills(known, agent, &mut problems);
        check_connectors(agent, &mut problems);
        check_provided(agent, &mut problems);
    }
    problems.extend(crate::secrets::problems(factory));
    for workflow in factory.workflows.values() {
        check_step_skills(known, workflow, &mut problems);
        check_band(
            workflow,
            "band",
            workflow.value.band.as_deref(),
            &bands,
            &mut problems,
        );
        check_band(
            workflow,
            "wake_band",
            workflow.value.wake_band.as_deref(),
            &bands,
            &mut problems,
        );
        check_workflow(factory, workflow, &mut problems);
    }
    if let Some(lanes) = &factory.lanes {
        check_lanes(lanes, &mut problems);
    }
    for scorer in factory.scorers.values() {
        check_scorer(factory, scorer, &mut problems);
    }
    for benchmark in factory.benchmarks.values() {
        check_benchmark(factory, benchmark, &mut problems);
    }
    for memory in factory.memories.values() {
        if let Some(step) = &memory.value.step
            && !approval_step(factory, step)
        {
            problems.push(problem(
                memory,
                memory.lines.field("step"),
                format!(
                    "`step` is `{step}`: a lesson names `<workflow>/<step>`, a human step with `approves`"
                ),
            ));
        }
    }
    problems.extend(crate::keep_busy::check(factory));
    problems
}

/// Whether `scope`, as `<workflow>/<step>`, names a human step with `approves`, which a lesson
/// is for.
pub fn approval_step(factory: &Factory, scope: &str) -> bool {
    scope
        .split_once('/')
        .and_then(|(workflow, step)| factory.workflows.get(workflow)?.value.step(step))
        .is_some_and(|step| step.decides == Decider::Human && !step.approves.is_empty())
}

fn check_benchmark(factory: &Factory, benchmark: &Loaded<Benchmark>, problems: &mut Vec<Problem>) {
    let value = &benchmark.value;
    if !factory.workflows.contains_key(&value.workflow) {
        problems.push(problem(
            benchmark,
            benchmark.lines.field("workflow"),
            format!("no workflow `{}` in workflows/", value.workflow),
        ));
    }
    match factory.scorers.get(&value.primary) {
        None => problems.push(problem(
            benchmark,
            benchmark.lines.field("primary"),
            format!("no scorer `{}` in scorers/", value.primary),
        )),
        Some(scorer) if scorer.value.on == ScoreOn::Ask => problems.push(problem(
            benchmark,
            benchmark.lines.field("primary"),
            format!(
                "the primary scorer `{}` reads asks, which not every replay makes: use one on result or diff",
                value.primary
            ),
        )),
        Some(_) => {}
    }
    // A replay ends before its first irreversible step, so it never merges.
    let named = std::iter::once(("primary", &value.primary))
        .chain(value.scorers.iter().map(|name| ("scorers", name)));
    for (field, name) in named {
        if factory
            .scorers
            .get(name)
            .is_some_and(|scorer| scorer.value.on == ScoreOn::Merge)
        {
            problems.push(problem(
                benchmark,
                benchmark.lines.field(field),
                format!("the scorer `{name}` reads what followed a merge, and a replay never merges: use one on result, diff or ask"),
            ));
        }
    }
    for name in value
        .scorers
        .iter()
        .filter(|name| !factory.scorers.contains_key(*name))
    {
        problems.push(problem(
            benchmark,
            benchmark.lines.field("scorers"),
            format!("no scorer `{name}` in scorers/"),
        ));
    }
    if value.cases.is_empty() {
        problems.push(problem(
            benchmark,
            benchmark.lines.field("cases"),
            "a benchmark needs `cases`: folders that priory bench capture wrote".to_owned(),
        ));
    }
    for case in &value.cases {
        if case.is_absolute() || case.components().any(|part| part.as_os_str() == "..") {
            problems.push(problem(
                benchmark,
                benchmark.lines.field("cases"),
                format!(
                    "the case {} is not inside the benchmarks folder",
                    case.display()
                ),
            ));
        }
    }
}

fn check_scorer(factory: &Factory, scorer: &Loaded<Scorer>, problems: &mut Vec<Problem>) {
    let value = &scorer.value;
    let kind = value.kind.name();
    let reads = match value.kind {
        ScoreKind::Outcome => ScoreOn::Result,
        ScoreKind::Command => ScoreOn::Diff,
        ScoreKind::AskShape => ScoreOn::Ask,
        ScoreKind::Judge => ScoreOn::Diff,
        ScoreKind::Held => ScoreOn::Merge,
        ScoreKind::Intent => ScoreOn::Result,
        ScoreKind::Decision => ScoreOn::Diff,
    };
    // A judge reads the result alone, as a plan's critic does, or the result and its diff.
    let judged =
        matches!(value.kind, ScoreKind::Judge | ScoreKind::Decision) && value.on == ScoreOn::Result;
    if value.on != reads && !judged {
        problems.push(problem(
            scorer,
            scorer.lines.field("on"),
            match value.kind {
                ScoreKind::Judge | ScoreKind::Decision => format!(
                    "kind `{kind}` reads on = \"result\" or \"diff\", not \"{}\"",
                    value.on.name()
                ),
                _ => format!(
                    "kind `{kind}` reads on = \"{}\", not \"{}\"",
                    reads.name(),
                    value.on.name()
                ),
            },
        ));
    }
    let expect = scorer.lines.field("expect");
    match value.kind {
        ScoreKind::Outcome if value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "an `outcome` scorer needs `expect`: the outcomes that pass".to_owned(),
        )),
        ScoreKind::AskShape if value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            format!(
                "an `ask-shape` scorer needs `expect`: some of {}",
                ASK_SHAPE.join(", ")
            ),
        )),
        ScoreKind::AskShape => {
            for part in value
                .expect
                .iter()
                .filter(|part| !ASK_SHAPE.contains(&part.as_str()))
            {
                problems.push(problem(
                    scorer,
                    expect,
                    format!(
                        "`{part}` is not part of an ask's shape: use {}",
                        ASK_SHAPE.join(", ")
                    ),
                ));
            }
        }
        ScoreKind::Command if !value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "a `command` scorer takes no `expect`: its exit code is its answer".to_owned(),
        )),
        ScoreKind::Judge if !value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "a `judge` scorer takes no `expect`: its answer is pass or fail".to_owned(),
        )),
        ScoreKind::Held if !value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "a `held` scorer takes no `expect`: name what fails it in `fails`".to_owned(),
        )),
        ScoreKind::Intent if !value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "an `intent` scorer takes no `expect`: its questions come from the trigger".to_owned(),
        )),
        ScoreKind::Decision if !value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "a `decision` scorer takes no `expect`: its answer is pass or fail".to_owned(),
        )),
        _ => {}
    }
    check_held(scorer, problems);
    check_decision(scorer, problems);
    if value.kind == ScoreKind::Judge {
        check_judge(factory, scorer, problems);
    } else {
        let intent = matches!(value.kind, ScoreKind::Intent | ScoreKind::Decision);
        if intent {
            check_cases(factory, scorer, problems);
        }
        for (field, set, kinds) in [
            ("model", value.model.is_some(), "`judge`"),
            ("prompt", value.prompt.is_some(), "`judge`"),
            (
                "evaluation",
                value.evaluation.is_some() && !intent,
                "`judge`, `intent` or `decision`",
            ),
            (
                "agreement",
                value.agreement.is_some() && !intent,
                "`judge`, `intent` or `decision`",
            ),
        ] {
            if set {
                problems.push(problem(
                    scorer,
                    scorer.lines.field(field),
                    format!("`{field}` is for kind {kinds}, not `{kind}`"),
                ));
            }
        }
    }
    match (&value.key_env, value.kind) {
        (Some(_), kind) if !matches!(kind, ScoreKind::Intent | ScoreKind::Decision) => {
            problems.push(problem(
                scorer,
                scorer.lines.field("key_env"),
                format!(
                    "`key_env` is for kind `intent` or `decision`, not `{kind}`",
                    kind = kind.name()
                ),
            ))
        }
        (Some(name), _) if !variable(name) => problems.push(problem(
            scorer,
            scorer.lines.field("key_env"),
            "`key_env` names the environment variable that holds the model's key, such as TYPESAFE_API_KEY, never the key itself".to_owned(),
        )),
        _ => {}
    }
    if !matches!(
        value.kind,
        ScoreKind::Command | ScoreKind::Intent | ScoreKind::Decision
    ) {
        for (field, set) in [
            ("run", value.run.is_some()),
            ("timeout", value.timeout.is_some()),
        ] {
            if set {
                problems.push(problem(
                    scorer,
                    scorer.lines.field(field),
                    format!(
                        "`{field}` is for kind `command`, `intent` or `decision`, not `{kind}`"
                    ),
                ));
            }
        }
        return;
    }
    let Some(run) = &value.run else {
        let message = match value.kind {
            ScoreKind::Intent => {
                "an `intent` scorer needs `run`: a decision model in the factory folder"
            }
            ScoreKind::Decision => {
                "a `decision` scorer needs `run`: a decision model in the factory folder"
            }
            _ => "a `command` scorer needs `run`: an executable in the factory folder",
        };
        problems.push(problem(
            scorer,
            scorer.lines.field("kind"),
            message.to_owned(),
        ));
        return;
    };
    use std::os::unix::fs::PermissionsExt;
    let named = run.display();
    let refused = match std::fs::metadata(factory.dir.join(run)) {
        _ if run.is_absolute() || run.components().any(|part| part.as_os_str() == "..") => Some(
            format!("`run` names {named}, which is not in the factory folder"),
        ),
        Ok(file) if file.is_file() && file.permissions().mode() & 0o111 == 0 => Some(format!(
            "`run` names {named}, which is not executable: chmod +x it"
        )),
        Ok(file) if file.is_file() => None,
        _ => Some(format!(
            "`run` names {named}, which is missing from the factory folder"
        )),
    };
    if let Some(refused) = refused {
        problems.push(problem(scorer, scorer.lines.field("run"), refused));
    }
}

/// A `decision` scorer needs `key_env` and `evaluation`, a `threshold` from 0.5 to 1, a `timeout`
/// of at most 30s and `daily_calls` of at least 1; no other kind takes `threshold` or `daily_calls`.
fn check_decision(scorer: &Loaded<Scorer>, problems: &mut Vec<Problem>) {
    let value = &scorer.value;
    let at = |field| scorer.lines.field(field).or(scorer.lines.field("kind"));
    if value.kind != ScoreKind::Decision {
        for (field, set) in [
            ("threshold", value.threshold.is_some()),
            ("daily_calls", value.daily_calls.is_some()),
        ] {
            if set {
                problems.push(problem(
                    scorer,
                    scorer.lines.field(field),
                    format!(
                        "`{field}` is for kind `decision`, not `{}`",
                        value.kind.name()
                    ),
                ));
            }
        }
        return;
    }
    let mut refuse = |field, message: String| problems.push(problem(scorer, at(field), message));
    if value.key_env.is_none() {
        refuse(
            "kind",
            "a `decision` scorer needs `key_env`: the variable that holds the model's key"
                .to_owned(),
        );
    }
    if value.evaluation.is_none() {
        refuse(
            "kind",
            "a `decision` scorer needs `evaluation`: a file beside it with its labeled cases"
                .to_owned(),
        );
    }
    if let Some(threshold) = value
        .threshold
        .filter(|threshold| !(0.5..=1.0).contains(threshold))
    {
        refuse(
            "threshold",
            format!("`threshold` is {threshold}: give a share from 0.5 to 1, such as 0.9"),
        );
    }
    if value.timeout().as_secs() > 30 {
        refuse(
            "timeout",
            format!(
                "`timeout` is {}s: a `decision` scorer gets at most 30s",
                value.timeout().as_secs()
            ),
        );
    }
    if value.daily_calls == Some(0) {
        refuse(
            "daily_calls",
            "`daily_calls` is 0: give at least 1".to_owned(),
        );
    }
}

/// A `held` scorer needs `after` and `fails`, each signal one it can read; no other kind takes them.
fn check_held(scorer: &Loaded<Scorer>, problems: &mut Vec<Problem>) {
    let value = &scorer.value;
    if value.kind != ScoreKind::Held {
        for (field, set) in [
            ("after", value.after.is_some()),
            ("fails", !value.fails.is_empty()),
        ] {
            if set {
                problems.push(problem(
                    scorer,
                    scorer.lines.field(field),
                    format!("`{field}` is for kind `held`, not `{}`", value.kind.name()),
                ));
            }
        }
        return;
    }
    if value.after.is_none() {
        problems.push(problem(
            scorer,
            scorer.lines.field("kind"),
            "a `held` scorer needs `after`: when to grade, such as \"merged + 7d\"".to_owned(),
        ));
    }
    let signals = HELD_SIGNALS.join(", ");
    if value.fails.is_empty() {
        problems.push(problem(
            scorer,
            scorer.lines.field("kind"),
            format!("a `held` scorer needs `fails`: some of {signals}"),
        ));
    }
    for signal in value
        .fails
        .iter()
        .filter(|signal| !HELD_SIGNALS.contains(&signal.as_str()))
    {
        problems.push(problem(
            scorer,
            scorer.lines.field("fails"),
            format!("`{signal}` is no signal a `held` scorer reads: use {signals}"),
        ));
    }
}

/// Why the scorer `name` cannot be part of a step's `gate`, if it cannot.
fn gate_refused(factory: &Factory, name: &str) -> Option<String> {
    match factory.scorers.get(name) {
        None => Some(format!("`{name}`, which is no scorer in scorers/")),
        Some(scorer) if scorer.value.on == ScoreOn::Ask => Some(format!(
            "`{name}`, which reads asks: a gate grades a result, so use a scorer on result or diff"
        )),
        Some(scorer) if scorer.value.on == ScoreOn::Merge => Some(format!(
            "`{name}`, which reads what followed a merge: a gate grades a result, so use a scorer on result or diff"
        )),
        Some(_) => None,
    }
}

/// A judge's file beside its scorer: `file` resolved from the scorer's folder, or why it cannot be.
pub fn beside(factory: &Factory, scorer: &Loaded<Scorer>, file: &Path) -> Result<PathBuf, String> {
    let named = file.display();
    if file.is_absolute() || file.components().any(|part| part.as_os_str() == "..") {
        return Err(format!("{named}, which is not beside the scorer"));
    }
    let folder = scorer.file.parent().unwrap_or(Path::new(""));
    let path = factory.dir.join(folder).join(file);
    match path.is_file() {
        true => Ok(path),
        false => Err(format!(
            "{named}, which is missing from {}",
            folder.join("").display()
        )),
    }
}

fn check_judge(factory: &Factory, scorer: &Loaded<Scorer>, problems: &mut Vec<Problem>) {
    let value = &scorer.value;
    let at = |field| scorer.lines.field(field).or(scorer.lines.field("kind"));
    if value
        .model
        .as_deref()
        .is_none_or(|model| model.trim().is_empty())
    {
        problems.push(problem(
            scorer,
            at("model"),
            "a `judge` scorer needs `model`: the model that grades".to_owned(),
        ));
    }
    match &value.prompt {
        None => problems.push(problem(
            scorer,
            at("kind"),
            "a `judge` scorer needs `prompt`: a file beside it with the judge's whole prompt"
                .to_owned(),
        )),
        Some(file) => {
            if let Err(why) = beside(factory, scorer, file) {
                problems.push(problem(
                    scorer,
                    at("prompt"),
                    format!("`prompt` names {why}"),
                ));
            }
        }
    }
    if value.evaluation.is_none() {
        problems.push(problem(
            scorer,
            at("kind"),
            "a `judge` scorer needs `evaluation`: a file beside it with its labeled cases"
                .to_owned(),
        ));
    }
    check_cases(factory, scorer, problems);
}

/// Checks a judge's or an intent scorer's `evaluation` file, when it names one, and `agreement`.
fn check_cases(factory: &Factory, scorer: &Loaded<Scorer>, problems: &mut Vec<Problem>) {
    let value = &scorer.value;
    let at = |field| scorer.lines.field(field).or(scorer.lines.field("kind"));
    if let Some(file) = &value.evaluation {
        match beside(factory, scorer, file) {
            Err(why) => problems.push(problem(
                scorer,
                at("evaluation"),
                format!("`evaluation` names {why}"),
            )),
            Ok(path) => match labels::load(&path) {
                Err(why) => problems.push(problem(
                    scorer,
                    at("evaluation"),
                    format!("`evaluation` {}: {why}", file.display()),
                )),
                Ok(labels) if value.kind == ScoreKind::Intent => {
                    let bare = labels
                        .cases
                        .iter()
                        .find(|case| case.intent.is_none() && case.noop.is_empty());
                    if let Some(case) = bare {
                        problems.push(problem(
                            scorer,
                            at("evaluation"),
                            format!(
                                "`evaluation` {}: case {} names no `intent` and no `noop`: an intent scorer grades nothing without them",
                                file.display(),
                                case.name
                            ),
                        ));
                    }
                }
                Ok(_) => {}
            },
        }
    }
    if let Some(agreement) = value.agreement
        && !(agreement > 0.0 && agreement <= 1.0)
    {
        problems.push(problem(
            scorer,
            at("agreement"),
            format!("`agreement` is {agreement}: give a share above 0 and at most 1, such as 0.8"),
        ));
    }
}

/// The warnings `priory check` prints and does not refuse: a judge whose model is also an agent's,
/// since a model tends to prefer its own work.
pub fn warnings(factory: &Factory, host: Option<&str>) -> Vec<crate::warning::Warning> {
    let mut warnings: Vec<crate::warning::Warning> = Vec::new();
    warnings.extend(early_warnings(factory).into_iter().map(Into::into));
    warnings.extend(crate::keep_busy::warnings(factory));
    warnings.extend(late_warnings(factory, host).into_iter().map(Into::into));
    warnings
}

/// The warnings with no code that print before the keep-busy ones.
fn early_warnings(factory: &Factory) -> Vec<Problem> {
    let mut warnings = Vec::new();
    for scorer in factory.scorers.values() {
        let Some(model) = scorer.value.model.as_deref() else {
            continue;
        };
        if scorer.value.kind != ScoreKind::Judge {
            continue;
        }
        let same: Vec<&str> = factory
            .agents
            .iter()
            .filter(|(_, agent)| agent.value.model.as_deref() == Some(model))
            .map(|(name, _)| name.as_str())
            .collect();
        if !same.is_empty() {
            warnings.push(problem(
                scorer,
                scorer.lines.field("model"),
                format!(
                    "the judge's model `{model}` is also the model of {}: a model tends to prefer its own work",
                    same.iter()
                        .map(|name| format!("agent `{name}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
    }
    for agent in factory.agents.values() {
        if matches!(agent.value.session, Session::Shared)
            && fresh_before_idle_compact(&agent.value) == Some(false)
        {
            let message = "`idleCompactAt` compacts a session that `freshAfterIdle` drops later, unless a task resumes it in between: keep one of the two".to_owned();
            warnings.push(problem(agent, agent.lines.field("freshAfterIdle"), message));
        }
    }
    if let Some(settings) = &factory.settings {
        for message in settings.value.private.warnings() {
            warnings.push(problem(settings, settings.lines.field("private"), message));
        }
    }
    warnings.extend(caps_warnings(factory));
    warnings.extend(usage_warnings(factory));
    warnings.extend(cloud_warnings(factory));
    warnings.extend(crate::secrets::warnings(factory));
    warnings
}

/// The warnings with no code that print after the keep-busy ones.
fn late_warnings(factory: &Factory, host: Option<&str>) -> Vec<Problem> {
    let mut warnings = keep_warnings(factory);
    if let Some(settings) = &factory.settings
        && factory.intake_elsewhere(host).is_none()
    {
        for (owner, variable) in &settings.value.intake.github_tokens {
            if variable_name(variable)
                && std::env::var_os(variable).is_none_or(|value| value.is_empty())
            {
                warnings.push(problem(
                    settings,
                    settings.lines.field("intake"),
                    format!("`[intake] github_tokens.{owner}` names `{variable}`, which is unset or empty here: the intake fails the polls of `{owner}`'s repositories without it"),
                ));
            }
        }
    }
    warnings
}

/// A kept run with `attach` opens a terminal no one can type into without `[serve] terminal = "type"`.
fn keep_warnings(factory: &Factory) -> Vec<Problem> {
    let typing = factory
        .serve()
        .is_some_and(|serve| serve.terminal == Terminal::Type);
    if typing {
        return Vec::new();
    }
    let mut warnings = Vec::new();
    for workflow in factory.workflows.values() {
        for (index, step) in workflow.value.steps.iter().enumerate() {
            if step.keep && step.attach {
                let message = format!(
                    "step `{}` has `keep = true` and `attach = true`, and `[serve] terminal` is not \"type\": no one can take the keyboard of its kept run, so people only watch it",
                    step.id
                );
                warnings.push(problem(workflow, workflow.lines.step(index), message));
            }
        }
    }
    warnings
}

/// A cloud step starts with a push of the task's branch, which publishes what local steps committed
/// with no person's look, and only a repository that opts in starts one.
fn cloud_warnings(factory: &Factory) -> Vec<Problem> {
    let mut warnings = Vec::new();
    let is_cloud = |step: &Step| step.agent.as_ref().is_some_and(|name| cloud(factory, name));
    for workflow in factory.workflows.values() {
        let steps = &workflow.value.steps;
        let mut any = false;
        for (index, step) in steps.iter().enumerate() {
            any |= is_cloud(step);
            let commits = (step.decides == Decider::Model || step.action.as_deref() == Some("run"))
                && !matches!(step.effect, Effect::None | Effect::Read)
                && !is_cloud(step);
            if !commits {
                continue;
            }
            let mut seen = BTreeSet::new();
            let mut ahead: Vec<&str> = step.next.values().map(String::as_str).collect();
            while let Some(id) = ahead.pop() {
                let Some(target) = steps.iter().find(|target| target.id == id) else {
                    continue;
                };
                if target.decides == Decider::Human || !seen.insert(id) {
                    continue;
                }
                if is_cloud(target) {
                    let message = format!(
                        "step `{}` may commit and leads to cloud step `{id}` with no human step between: the cloud step pushes its commits to GitHub before a person sees them",
                        step.id
                    );
                    let line = workflow.lines.step(index);
                    warnings.push(problem(workflow, line, message));
                }
                ahead.extend(target.next.values().map(String::as_str));
            }
        }
        let opted = factory
            .settings
            .as_ref()
            .is_some_and(|settings| settings.value.repos.values().any(|repo| repo.cloud));
        if any && !opted {
            warnings.push(problem(
                workflow,
                None,
                "has a cloud step, and no repository sets `cloud = true` in `[repos]`: its tasks block before their first session".into(),
            ));
        }
    }
    warnings
}

/// Whether agent `name` runs in the cloud.
fn cloud(factory: &Factory, name: &str) -> bool {
    factory
        .agents
        .get(name)
        .is_some_and(|agent| matches!(agent.value.harness, Harness::ClaudeCloud))
}

/// Claude Code's model aliases: a transcript names the full model, which no price key can predict.
const CLAUDE_ALIASES: &[&str] = &[
    "default",
    "sonnet",
    "opus",
    "haiku",
    "opusplan",
    "sonnet[1m]",
];

const CAPS_PRICED: &str = "needs prices.toml, which turns the steps' tokens into dollars";

/// A spend cap counts dollars, so a factory with a cap and no `prices.toml` would never reach it.
fn check_caps(factory: &Factory, problems: &mut Vec<Problem>) {
    if !factory.prices.is_empty() {
        return;
    }
    if let Some(settings) = &factory.settings
        && settings
            .value
            .caps
            .as_ref()
            .is_some_and(Caps::counts_dollars)
    {
        let message = format!("`[caps]` {CAPS_PRICED}");
        problems.push(problem(settings, settings.lines.field("caps"), message));
    }
    for trigger in factory.triggers.values() {
        if trigger.value.caps.is_some() {
            let message = format!("`caps` {CAPS_PRICED}");
            problems.push(problem(trigger, trigger.lines.field("caps"), message));
        }
    }
}

/// The agents of model steps whose spend no cap can count: one whose model `prices.toml` does not
/// price. A Claude Code alias is let through, since Claude's transcript names the full model; Codex
/// names the model it was given. Only for a factory with a cap and a price table.
fn caps_warnings(factory: &Factory) -> Vec<Problem> {
    let capped = factory.settings.as_ref().is_some_and(|settings| {
        settings
            .value
            .caps
            .as_ref()
            .is_some_and(Caps::counts_dollars)
    }) || factory
        .triggers
        .values()
        .any(|trigger| trigger.value.caps.is_some());
    if !capped || factory.prices.is_empty() {
        return Vec::new();
    }
    let named: BTreeSet<&str> = factory
        .workflows
        .values()
        .flat_map(|workflow| &workflow.value.steps)
        .filter(|step| step.decides == Decider::Model)
        .filter_map(|step| step.agent.as_deref())
        .collect();
    let mut warnings = Vec::new();
    for name in named {
        let Some(agent) = factory.agents.get(name) else {
            continue;
        };
        let alias = |model: &str| {
            matches!(agent.value.harness, Harness::ClaudeCode) && CLAUDE_ALIASES.contains(&model)
        };
        let Some(model) = agent
            .value
            .model
            .as_deref()
            .filter(|model| !alias(model))
            .filter(|model| !factory.prices.contains_key(*model))
        else {
            continue;
        };
        warnings.push(problem(
            agent,
            agent.lines.field("model"),
            format!(
                "the spend caps count nothing for agent `{name}`: prices.toml has no price for its model `{model}`"
            ),
        ));
    }
    warnings
}

/// A usage cap reads the Claude plan, so it holds nothing in a factory with no Claude agent.
fn usage_warnings(factory: &Factory) -> Vec<Problem> {
    let Some(settings) = &factory.settings else {
        return Vec::new();
    };
    let capped = settings
        .value
        .caps
        .as_ref()
        .is_some_and(|caps| !caps.usage.is_empty());
    let claude = factory.agents.values().any(|agent| {
        matches!(
            agent.value.harness,
            Harness::ClaudeCode | Harness::ClaudeCloud
        )
    });
    if !capped || claude {
        return Vec::new();
    }
    vec![problem(
        settings,
        settings.lines.field("caps"),
        "`[caps.usage]` holds no run: the factory has no Claude Code agent, whose plan it reads"
            .to_owned(),
    )]
}

fn not_a_lane(lane: &str) -> String {
    format!("lane `{lane}` is not `<team>/<theme>`")
}

fn check_lanes(lanes: &Loaded<Lanes>, problems: &mut Vec<Problem>) {
    if let Some(fallback) = lanes
        .value
        .fallback
        .as_deref()
        .filter(|lane| !lanes::well_formed(lane))
    {
        problems.push(problem(
            lanes,
            lanes.lines.field("fallback"),
            not_a_lane(fallback),
        ));
    }
    for (index, rule) in lanes.value.rules.iter().enumerate() {
        let at = lanes.lines.step(index);
        if rule.is_bare() {
            problems.push(problem(
                lanes,
                at,
                "a rule needs `key`, `team`, `project` or `branch`".into(),
            ));
        }
        if !lanes::well_formed(&rule.lane) {
            problems.push(problem(lanes, at, not_a_lane(&rule.lane)));
        }
    }
    for name in lanes
        .value
        .lane
        .keys()
        .filter(|name| !lanes::well_formed(name))
    {
        problems.push(problem(
            lanes,
            lanes.lines.field("lane"),
            format!("`[lane]` `{name}` is not a lane such as `team/theme`"),
        ));
    }
    for (name, _) in lanes
        .value
        .lane
        .iter()
        .filter(|(_, lane)| lane.is_incomplete())
    {
        problems.push(problem(
            lanes,
            lanes.lines.field("lane"),
            format!(
                "`[lane]` `{name}` needs `max_running` beside `when`, and `when` beside `max_running_outside`"
            ),
        ));
    }
}

fn check_band<T>(
    loaded: &Loaded<T>,
    key: &str,
    band: Option<&str>,
    bands: &[&str],
    problems: &mut Vec<Problem>,
) {
    if let Some(band) = band.filter(|band| !bands.contains(band)) {
        problems.push(problem(
            loaded,
            loaded.lines.field(key),
            format!("{key} `{band}` is not one of {}", bands.join(", ")),
        ));
    }
}

/// Refuses an empty or repeated name in an agent's `skills`, and a name nobody holds, unless the
/// factory has `[kit]` and no checkout of it is loaded.
fn check_skills(known: Known, agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let Some(skills) = &agent.value.skills else {
        return;
    };
    let line = agent.lines.field("skills");
    for message in skill_names(known, skills, None) {
        problems.push(problem(agent, line, message));
    }
}

/// Refuses `skills` on a step with no agent, or whose agent shares its session or runs in the
/// cloud, since those get their skills per agent; and in a step's list, what an agent's list
/// refuses, and a name outside its agent's own list.
fn check_step_skills(known: Known, workflow: &Loaded<Workflow>, problems: &mut Vec<Problem>) {
    for (index, step) in workflow.value.steps.iter().enumerate() {
        let Some(skills) = &step.skills else {
            continue;
        };
        let mut report = |message: String| {
            problems.push(problem(
                workflow,
                workflow.lines.step(index),
                format!("step `{}`: {message}", step.id),
            ))
        };
        let Some(agent) = step
            .agent
            .as_ref()
            .and_then(|name| known.factory.agents.get(name))
        else {
            report("only a model step with an `agent` has `skills`".into());
            continue;
        };
        if matches!(agent.value.session, Session::Shared) {
            report("a step whose agent shares its session cannot have `skills`: the session's digest and its idle compaction follow the agent's list".into());
            continue;
        }
        if matches!(agent.value.harness, Harness::ClaudeCloud) {
            report("a cloud step cannot have `skills`: its environment's setup script writes the agent's skills".into());
            continue;
        }
        for message in skill_names(known, skills, agent.value.skills.as_deref()) {
            report(message);
        }
    }
}

/// The problems of the `skills` list `names`, which may name only skills of `within` when set.
fn skill_names(known: Known, names: &[String], within: Option<&[String]>) -> Vec<String> {
    let mut messages = Vec::new();
    let mut seen = BTreeSet::new();
    for name in names {
        let message = if name.is_empty() {
            "`skills` holds an empty name".to_owned()
        } else if !seen.insert(name) {
            format!("`skills` names `{name}` twice")
        } else if let Some(within) = within.filter(|within| !within.contains(name)) {
            format!(
                "`skills` names `{name}`, which its agent's `skills` lacks: {}",
                list_or_none(within.iter().map(String::as_str))
            )
        } else if known.kit_unseen() || known.source(name).is_some() {
            continue;
        } else if known.kit.is_some() {
            format!(
                "`skills` names `{name}`, which neither this factory nor the kit holds: {}",
                list_or_none(known.names().into_iter())
            )
        } else {
            format!(
                "`skills` names `{name}`, which is not a skill of this factory: {}",
                list_or_none(known.names().into_iter())
            )
        };
        messages.push(message);
    }
    messages
}

fn list_or_none<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.collect();
    if names.is_empty() {
        "it has none".to_owned()
    } else {
        names.join(", ")
    }
}

/// Refuses a connector name that is empty, repeated, written with Claude Code's `claude.ai `
/// prefix, or whose tools Claude Code would name as another's, and any connector on a Codex agent.
/// Whether the person's account has the connector only the runner can tell, when the run starts.
fn check_connectors(agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let connectors = &agent.value.connectors;
    let line = agent.lines.field("connectors");
    if !connectors.is_empty() && matches!(agent.value.harness, Harness::Codex) {
        let message =
            "a codex agent cannot take `connectors`: claude.ai connectors reach Claude Code alone";
        problems.push(problem(agent, line, message.into()));
    }
    let mut seen: Vec<(&String, String)> = Vec::new();
    for name in connectors {
        let tools = servers::tool_server(&servers::connector_server(name));
        let message = if name.trim().is_empty() {
            "`connectors` holds an empty name".to_owned()
        } else if let Some(bare) = name.strip_prefix(servers::CONNECTOR) {
            format!(
                "`connectors` names `{name}`: write the connector's name as claude.ai shows it, `{bare}`, since Claude Code adds `{}` itself",
                servers::CONNECTOR
            )
        } else if seen.iter().any(|(other, _)| *other == name) {
            format!("`connectors` names `{name}` twice")
        } else if let Some((other, _)) = seen.iter().find(|(_, other)| *other == tools) {
            format!(
                "`connectors` names `{other}` and `{name}`, whose tools Claude Code names alike, mcp__{tools}__<tool>: keep one"
            )
        } else {
            seen.push((name, tools));
            continue;
        };
        problems.push(problem(agent, line, message));
    }
}

/// Refuses a server Claude Code provides on a Codex agent, and a near miss of one on a Claude Code
/// agent: a name equal to a provided one, or a prefix of one, once lowercased without `-` and `_`.
/// A cloud agent's are refused with its other keys.
fn check_provided(agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let norm = |name: &str| name.to_lowercase().replace(['-', '_'], "");
    let line = agent.lines.field("mcpServers");
    for name in &agent.value.mcp_servers {
        let provided = servers::PROVIDED.contains(&name.as_str());
        let message = match agent.value.harness {
            Harness::Codex if provided => format!(
                "a codex agent cannot take `{name}` in `mcpServers`: Claude Code provides it"
            ),
            Harness::ClaudeCode
                if !provided
                    && servers::PROVIDED.iter().any(|known| {
                        let (name, known) = (norm(name), norm(known));
                        name.starts_with(&known) || known.starts_with(&name)
                    }) =>
            {
                format!(
                    "`mcpServers` names `{name}`, which Claude Code does not provide: the servers it provides are {}",
                    servers::PROVIDED.join(", ")
                )
            }
            _ => continue,
        };
        problems.push(problem(agent, line, message));
    }
}

/// Refuses a `contextGauge` past 100, and the gauge's keys on a Codex agent, whose transcript
/// Priory reads apart from Claude's. A cloud agent's are refused with its other keys.
fn check_gauge(agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let value = &agent.value;
    if let Some(percent) = value.context_gauge.filter(|percent| *percent > 100) {
        let message = format!(
            "`contextGauge` is a percent of the context window: {percent} is past 100. Set 0 to turn it off"
        );
        problems.push(problem(agent, agent.lines.field("contextGauge"), message));
    }
    if !matches!(value.harness, Harness::Codex) {
        return;
    }
    for (field, set) in [
        ("contextGauge", value.context_gauge.is_some()),
        ("contextWindow", value.context_window.is_some()),
    ] {
        if set {
            let message = format!(
                "a codex agent cannot take `{field}`: the gauge reads Claude Code's transcript. Use `compactAt`"
            );
            problems.push(problem(agent, agent.lines.field(field), message));
        }
    }
}

/// Refuses the keys that only a shared session reads.
fn check_shared(agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let value = &agent.value;
    if matches!(value.session, Session::Shared) {
        if fresh_before_idle_compact(value) == Some(true) {
            let message = "`freshAfterIdle` of 55 minutes or less cannot go with `idleCompactAt`: the idle compaction runs at 55 minutes, on a session no task resumes again".to_owned();
            problems.push(problem(agent, agent.lines.field("freshAfterIdle"), message));
        }
        return;
    }
    for (field, set) in [
        ("idleCompactAt", value.idle_compact_at.is_some()),
        ("freshAfterIdle", value.fresh_after_idle.is_some()),
        ("onChange", value.on_change != OnChange::Tell),
    ] {
        if set {
            let message = format!(
                "`{field}` needs `session = \"shared\"`: only a shared session is resumed across tasks"
            );
            problems.push(problem(agent, agent.lines.field(field), message));
        }
    }
}

/// With both `freshAfterIdle` and `idleCompactAt` set: whether the session starts over before the
/// idle compaction would run.
fn fresh_before_idle_compact(value: &Agent) -> Option<bool> {
    value.idle_compact_at?;
    Some(value.fresh_after_idle? <= IDLE_COMPACT_AFTER)
}

/// Refuses the Claude Code permissions a Codex run cannot apply.
fn check_codex(known: Known, agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let factory = known.factory;
    let value = &agent.value;
    if !matches!(value.harness, Harness::Codex) {
        return;
    }
    // What a Codex run gets as `developer_instructions`, as the daemon joins it.
    let name = file_name_of(agent);
    let named = value.skills.as_deref();
    let instructions = join_instructions(
        &known.codex_instructions(named),
        &factory.consult_index(&name),
    );
    let size = join_instructions(&instructions, &factory.prompt(value)).len();
    if size > CODEX_PROMPT_LIMIT {
        let mut parts = Vec::new();
        let (instructions, memories, skills) = known.parts(named);
        if instructions {
            parts.push(INSTRUCTIONS);
        }
        if memories {
            parts.push("the memory index");
        }
        if skills {
            parts.push("the skill index");
        }
        if !factory.consult_index(&name).is_empty() {
            parts.push("the investigator index");
        }
        let (parts, they) = if parts.is_empty() {
            ("its own prompt".to_owned(), "it is")
        } else {
            (
                format!("{} and its own prompt", parts.join(", ")),
                "together they are",
            )
        };
        problems.push(problem(
            agent,
            agent.lines.field("harness"),
            format!("a codex agent takes {parts} on its command line, as `developer_instructions`: {they} {size} bytes, over the limit of {CODEX_PROMPT_LIMIT}"),
        ));
    }
    if value.idle_compact_at.is_some() {
        let message = "a codex agent cannot take `idleCompactAt`: a resumed Codex session sends no `SessionStart` before its first prompt, so Priory never knows when to type `/compact`";
        problems.push(problem(
            agent,
            agent.lines.field("idleCompactAt"),
            message.into(),
        ));
    }
    let line = agent.lines.field("permissions");
    let permissions = &value.permissions;
    if matches!(permissions.default_mode, Some(PermissionMode::Plan)) {
        let message = "a codex agent cannot take `permissions.defaultMode = \"plan\"`: use manual, acceptEdits, auto or dontAsk";
        problems.push(problem(agent, line, message.into()));
    }
    for (field, rules) in [("allow", &permissions.allow), ("deny", &permissions.deny)] {
        if !rules.is_empty() {
            problems.push(problem(
                agent,
                line,
                format!("a codex agent cannot take `permissions.{field}`: Codex has no per-tool rules, so its sandbox and approvals follow `defaultMode` alone"),
            ));
        }
    }
}

/// Whether `url` keeps a bearer token off the network in plain text: https, or http to loopback.
fn secure(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match authority.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => authority
            .rsplit_once(':')
            .map_or(authority, |(host, _)| host),
    };
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The outcomes a cloud step may route: the daemon stores the result, and has only these two.
pub const CLOUD_OUTCOMES: [&str; 2] = ["pushed", "failed"];

/// Refuses what a cloud session cannot take: it runs on Anthropic's machines, with no hook, MCP
/// server or local process.
fn check_cloud(agent: &Loaded<Agent>, problems: &mut Vec<Problem>) {
    let value = &agent.value;
    if !matches!(value.harness, Harness::ClaudeCloud) {
        return;
    }
    let refused = [
        (
            "model",
            value.model.is_some(),
            "the cloud environment picks it",
        ),
        (
            "effort",
            value.effort.is_some(),
            "the cloud environment picks it",
        ),
        (
            "session",
            matches!(value.session, Session::Shared),
            "a cloud session serves one task",
        ),
        (
            "mcpServers",
            !value.mcp_servers.is_empty(),
            "a cloud session cannot reach this machine",
        ),
        (
            "connectors",
            !value.connectors.is_empty(),
            "Priory cannot check a cloud session's connectors",
        ),
        (
            "permissions",
            value.permissions.default_mode.is_some()
                || !value.permissions.allow.is_empty()
                || !value.permissions.deny.is_empty(),
            "the cloud environment sets its own",
        ),
        (
            "memory",
            value.memory.is_some(),
            "a cloud run takes no room on this machine",
        ),
        (
            "disk",
            value.disk.is_some(),
            "a cloud run takes no room on this machine",
        ),
        (
            "compactAt",
            value.compact_at.is_some(),
            "Priory cannot read a cloud session's context",
        ),
        (
            "contextGauge",
            value.context_gauge.is_some(),
            "Priory cannot read a cloud session's context",
        ),
        (
            "contextWindow",
            value.context_window.is_some(),
            "Priory cannot read a cloud session's context",
        ),
        (
            "secrets",
            value.secrets.is_some(),
            "Priory cannot set a cloud session's environment",
        ),
    ];
    for (field, _, why) in refused.iter().filter(|(_, set, _)| *set) {
        problems.push(problem(
            agent,
            agent.lines.field(field),
            format!("harness = \"claude-cloud\" cannot take `{field}`: {why}"),
        ));
    }
}

/// What a step whose agent runs in the cloud cannot have: the daemon stores its result from the
/// branch the session pushes, so nothing checks a proof, a guard or a plan field.
fn cloud_step_problems(factory: &Factory, step: &Step, sandboxed: bool) -> Vec<String> {
    let cloud = |name: &String| cloud(factory, name);
    let mut problems = Vec::new();
    if let Some(debate) = &step.debate
        && debate.agents.iter().any(cloud)
    {
        problems.push(
            "a debate cannot name a claude-cloud agent: a cloud session has no turns Priory sees"
                .into(),
        );
    }
    let Some(agent) = step.agent.as_ref().filter(|name| cloud(name)) else {
        return problems;
    };
    let fields = [
        (!step.proof.is_empty(), "a `proof`"),
        (!step.guard.allow.is_empty(), "a `guard`"),
        (!step.plan_requires.is_empty(), "`plan_requires`"),
        (!step.gate.is_empty(), "a `gate`"),
        (step.budget.is_some(), "a `budget`"),
        (step.attach, "`attach`"),
        (step.keep, "`keep`"),
        (
            step.checkout == Checkout::Detached,
            "`checkout = \"detached\"`",
        ),
    ];
    for (_, field) in fields.iter().filter(|(set, _)| *set) {
        problems.push(format!(
            "agent `{agent}` runs in the cloud, so the step cannot have {field}: Priory never sees the session's work"
        ));
    }
    if matches!(step.effect, Effect::None | Effect::Read) {
        problems.push(format!(
            "agent `{agent}` runs in the cloud, so the step's `effect` cannot be `{}`: Priory pushes the task's branch before the session starts",
            step.effect.name()
        ));
    }
    if sandboxed {
        problems.push(format!(
            "agent `{agent}` runs in the cloud, so the workflow cannot have `sandbox`: Priory cannot jail a cloud session"
        ));
    }
    // Through the gateway, a cloud session calls `result` with any outcome of its step.
    let routed = |key: &&String| {
        factory.cloud_gateway().is_none() && !CLOUD_OUTCOMES.contains(&key.as_str())
    };
    for outcome in step.next.keys().filter(routed) {
        problems.push(format!(
            "agent `{agent}` runs in the cloud, so `next` cannot name outcome `{outcome}`: a cloud step ends `pushed` or `failed`"
        ));
    }
    problems
}

/// Why autopilot approves no plan of workflow `name`, when none of its steps has one it may.
fn plan_never_approved(name: &str, workflow: &Workflow) -> Option<String> {
    let mut refusals = Vec::new();
    for step in &workflow.steps {
        let why = crate::explain::plan_refusal(workflow, &step.id)?;
        if step.next.contains_key("green") {
            refusals.push(why);
        }
    }
    let why = match refusals.is_empty() {
        true => "no step grades a plan green".to_owned(),
        false => refusals.join("; "),
    };
    Some(format!(
        "`approve_plans` names workflow `{name}`, where autopilot may approve no plan: {why}"
    ))
}

/// `auto_answer = "low"` would accept every ask an agent makes, which is `hands-off` with no reader.
fn check_auto_answer(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    if trigger.value.auto_answer == Some(Confidence::Low) {
        problems.push(problem(
            trigger,
            trigger.lines.field("auto_answer"),
            "`auto_answer = \"low\"` would answer every ask an agent makes: use `high` or `medium`, or leave it unset".into(),
        ));
    }
}

/// The agent's name: the folder that holds its `agent.md`.
fn file_name_of(agent: &Loaded<Agent>) -> String {
    agent
        .file
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The tools an investigator's `allow` may never name: each one writes. Its run's `claude` gets
/// them, and [`SUBAGENT_TOOLS`], in `--disallowedTools` too.
const WRITING_TOOLS: [&str; 5] = ["Edit", "MultiEdit", "Write", "NotebookEdit", "Bash"];

/// The tools that start a Claude Code subagent, whose own `permissionMode` an investigator's
/// rules would not bind.
const SUBAGENT_TOOLS: [&str; 2] = ["Agent", "Task"];

/// An investigator reads and never writes: every tool it may call is named, none of them writes,
/// and each MCP server it names carries a person's statement of where its limit is enforced.
fn check_investigator(
    factory: &Factory,
    name: &str,
    agent: &Loaded<Agent>,
    problems: &mut Vec<Problem>,
) {
    let value = &agent.value;
    if !value.investigator {
        return;
    }
    let mut refuse = |field: &str, message: String| {
        problems.push(problem(
            agent,
            agent
                .lines
                .field(field)
                .or(agent.lines.field("investigator")),
            format!("investigator `{name}` {message}"),
        ));
    };
    if !matches!(value.harness, Harness::ClaudeCode) {
        refuse(
            "harness",
            "needs harness = \"claude-code\": only Claude Code takes per-tool rules".into(),
        );
    }
    if !matches!(
        value.permissions.default_mode,
        Some(PermissionMode::DontAsk)
    ) {
        refuse(
            "permissions",
            "needs permissions.defaultMode = \"dontAsk\", so every tool it may call is named in `allow`".into(),
        );
    }
    for rule in &value.permissions.allow {
        let tool = rule.split('(').next().unwrap_or_default().trim();
        let why = if WRITING_TOOLS.contains(&tool) {
            "names a tool that writes"
        } else if SUBAGENT_TOOLS.contains(&tool) {
            "starts a subagent, which can carry its own permission mode"
        } else if rule.contains('*') {
            "holds a `*`: write out each tool by its exact name"
        } else if tool.starts_with("mcp__") && !tool["mcp__".len()..].contains("__") {
            "names a whole MCP server: write out each of its tools by its exact name"
        } else {
            continue;
        };
        refuse("permissions", format!("may not allow `{rule}`: it {why}"));
    }
    let stated = |server: &String| {
        factory
            .settings
            .as_ref()
            .and_then(|settings| settings.value.mcp.get(server))
            .and_then(|mcp| mcp.read_only.as_deref())
            .is_some_and(|sentence| !sentence.trim().is_empty())
    };
    for server in value.mcp_servers.iter().filter(|server| !stated(server)) {
        refuse(
            "mcpServers",
            format!(
                "names MCP server `{server}`, which needs a `read_only` sentence under [mcp.{server}] in factory.toml: where the service enforces that it only reads"
            ),
        );
    }
    // A connector loads with every other one of the account, so only its exact tools may be allowed.
    for connector in &value.connectors {
        let server = servers::connector_server(connector);
        let tools = format!("mcp__{}__", servers::tool_server(&server));
        if !stated(&server) {
            refuse(
                "connectors",
                format!(
                    "names connector `{connector}`, which needs a `read_only` sentence under [mcp.\"{server}\"] in factory.toml: where the service enforces that it only reads"
                ),
            );
        } else if !value
            .permissions
            .allow
            .iter()
            .any(|rule| rule.starts_with(&tools))
        {
            refuse(
                "connectors",
                format!(
                    "names connector `{connector}`, but its `allow` names none of the connector's tools: write each as {tools}<tool>"
                ),
            );
        }
    }
    if matches!(value.session, Session::Shared) {
        refuse(
            "session",
            "cannot take session = \"shared\": each consult starts a fresh session, so no task's data reaches another's report".into(),
        );
    }
    if value.connector_sign_in {
        refuse(
            "connectorSignIn",
            "cannot take `connectorSignIn`: an unattended investigator never signs in".into(),
        );
    }
    match &value.model {
        None => refuse(
            "model",
            "needs a `model` with a price in prices.toml, so its cap can be enforced".into(),
        ),
        Some(model) if !factory.prices.contains_key(model) => refuse(
            "model",
            format!(
                "runs model `{model}`, which prices.toml does not price, so its cap cannot be enforced"
            ),
        ),
        Some(_) => {}
    }
}

/// Each line of `[consult.allow]` names an agent that is no investigator, and investigators only.
fn check_consult(factory: &Factory, problems: &mut Vec<Problem>) {
    let Some(settings) = &factory.settings else {
        return;
    };
    let Some(consult) = &settings.value.consult else {
        return;
    };
    let line = settings.lines.field("consult");
    let investigator = |name: &str| {
        factory
            .agents
            .get(name)
            .map(|agent| agent.value.investigator)
    };
    for (asker, targets) in &consult.allow {
        let refused = match investigator(asker) {
            None => Some(format!(
                "`[consult.allow]` names `{asker}`, which is no agent"
            )),
            Some(true) => Some(format!(
                "`[consult.allow]` names investigator `{asker}` as an asker: an investigator cannot consult, so a consult is one hop"
            )),
            Some(false) => None,
        };
        if let Some(message) = refused {
            problems.push(problem(settings, line, message));
        }
        for target in targets {
            let refused = match investigator(target) {
                None => format!(
                    "`[consult.allow]` lets `{asker}` consult `{target}`, which is no agent"
                ),
                Some(false) => format!(
                    "`[consult.allow]` lets `{asker}` consult `{target}`, which is no investigator: set `investigator = true` on it"
                ),
                Some(true) => continue,
            };
            problems.push(problem(settings, line, refused));
        }
    }
}

/// A `hands-off` trigger names a lead, and a lead is a Claude Code agent with a shared session.
fn check_lead(factory: &Factory, trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let Some(lead) = &trigger.value.lead else {
        if trigger.value.intervention == Some(Intervention::HandsOff) {
            problems.push(problem(
                trigger,
                trigger.lines.field("intervention"),
                "`intervention = \"hands-off\"` needs a `lead`: the agent that answers asks in the person's place".into(),
            ));
        }
        return;
    };
    let at = trigger.lines.field("lead");
    let Some(agent) = factory.agents.get(lead) else {
        problems.push(problem(
            trigger,
            at,
            format!("lead `{lead}` does not exist"),
        ));
        return;
    };
    if agent.value.investigator {
        problems.push(problem(
            trigger,
            at,
            format!("lead `{lead}` is an investigator, which only answers consults"),
        ));
        return;
    }
    let shared = matches!(agent.value.session, Session::Shared);
    if !shared || !matches!(agent.value.harness, Harness::ClaudeCode) {
        problems.push(problem(
            trigger,
            at,
            format!("lead `{lead}` needs harness = \"claude-code\" and session = \"shared\""),
        ));
    }
}

/// An `intent` is one sentence on one line, and each `noop` case says something.
fn check_intent(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    if let Some(intent) = &trigger.value.intent {
        let lines = intent.trim().lines().count();
        let message = match lines {
            0 => Some(
                "`intent` is empty: say in one sentence the outcome the trigger exists for"
                    .to_owned(),
            ),
            1 => None,
            n => Some(format!(
                "`intent` is one sentence on one line, not {n} lines"
            )),
        };
        if let Some(message) = message {
            problems.push(problem(trigger, trigger.lines.field("intent"), message));
        }
    }
    for (at, case) in trigger.value.noop.iter().enumerate() {
        if case.trim().is_empty() {
            problems.push(problem(
                trigger,
                trigger.lines.field("noop"),
                format!(
                    "`noop` case {} is empty: say which case must create no ask and no write",
                    at + 1
                ),
            ));
        }
    }
}

/// A schedule's run works in `repo`, as a GitHub trigger's does.
fn check_schedule(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let value = &trigger.value;
    check_repo(trigger, "schedule", problems);
    let Some(at) = value.at else {
        problems.push(problem(
            trigger,
            trigger.lines.field("source"),
            "a schedule trigger needs `at = \"HH:MM\"`".into(),
        ));
        return;
    };
    if value.every.is_some_and(|every| every.as_secs() < 60) {
        problems.push(problem(
            trigger,
            trigger.lines.field("every"),
            "`every` is shorter than the intake's 1-minute poll".into(),
        ));
    }
    // The intake polls each minute plus its tick's work, so a slot can be first seen two polls on.
    if value.late.is_some_and(|late| late.as_secs() < 5 * 60) {
        problems.push(problem(
            trigger,
            trigger.lines.field("late"),
            "`late` is under 5 minutes, so a firing the intake sees a poll late is skipped".into(),
        ));
    }
    if matches!(value.until, Some(Until::At(until)) if until < at) {
        problems.push(problem(
            trigger,
            trigger.lines.field("until"),
            "`until` is before `at`, so it never fires".into(),
        ));
    }
}

pub(crate) const REVIEW_REQUESTED: &str = "pull_request.review_requested";

/// The comments and reviews on a pull request a GitHub trigger can start a task from.
pub const FEEDBACK: [&str; 3] = [
    "pull_request.comment",
    "pull_request_review_comment",
    "pull_request_review.submitted",
];

/// A review request trigger polls one person's requests in every repository, so it names that
/// person and no repository, filter or key; `repos` only narrows which requests start tasks.
fn check_review_request(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let value = &trigger.value;
    let mut report = |field: &str, message: &str| {
        let line = trigger.lines.field(field).or(trigger.lines.field("on"));
        problems.push(problem(trigger, line, message.into()));
    };
    let login = |login: &str| {
        !login.is_empty()
            && !login.starts_with('-')
            && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    if !value.reviewer.as_deref().is_some_and(login) {
        report(
            "reviewer",
            "a `pull_request.review_requested` trigger needs `reviewer = \"<GitHub login>\"`",
        );
    }
    let slug = |slug: &str| {
        !slug.is_empty()
            && !slug.starts_with('-')
            && slug
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    if value.teams.as_deref() == Some(&[]) {
        report(
            "teams",
            "`teams` is empty: list an `org/team`, or leave `teams` out for the reviewer's own requests",
        );
    }
    for team in value.teams.iter().flatten() {
        if !team
            .split_once('/')
            .is_some_and(|(org, name)| login(org) && slug(name))
        {
            report(
                "teams",
                &format!("team `{team}` is not `org/team`, a GitHub organization and team slug"),
            );
        }
    }
    match value.repos.as_deref() {
        Some([]) => report(
            "repos",
            "`repos` is empty, so the trigger starts no task: list an `owner/name`, or leave `repos` out for every repository",
        ),
        Some(repos) => {
            for repo in repos.iter().filter(|repo| !owner_name(repo)) {
                report(
                    "repos",
                    &format!("`repos` names `{repo}`: a GitHub `owner/name`"),
                );
            }
        }
        None => {}
    }
    for (field, set) in [
        ("repo", value.repo.is_some()),
        ("filter", value.filter.is_some()),
        ("key", value.key.is_some()),
    ] {
        if set {
            let hint = if field == "repo" {
                "; list repositories in `repos` to start tasks only there"
            } else {
                ""
            };
            report(
                field,
                &format!(
                    "a `pull_request.review_requested` trigger takes no `{field}`: its tasks work in the pull request's repository, keyed by it and the reviewer{hint}"
                ),
            );
        }
    }
}

/// Why a repository's recipe `name` cannot run: no command, two, or one the guard holds
/// irreversible, since a recipe runs with no person's approval.
fn recipe_problem(guards: &crate::guard::Guards, name: &str, recipe: &Recipe) -> Option<String> {
    match (&recipe.argv, &recipe.shell) {
        (Some(_), Some(_)) => {
            return Some(format!("{name} needs one of `argv` or `shell`, not both"));
        }
        (None, None) => return Some(format!("{name} needs one of `argv` or `shell`")),
        (Some(argv), None) if argv.first().is_none_or(String::is_empty) => {
            return Some(format!("{name} needs a program in `argv`"));
        }
        (None, Some(shell)) if shell.trim().is_empty() => {
            return Some(format!("{name} needs a command in `shell`"));
        }
        _ => {}
    }
    let command = recipe.command();
    let hit = guards
        .hits("Bash", Some(&command), &|_, _| None, &|_| None)
        .into_iter()
        .next()?;
    Some(format!(
        "{name} runs `{}`, which the guard `{}` holds irreversible: a recipe runs with no person's approval",
        hit.call, hit.guard
    ))
}

/// `[intake] github_tokens`: each key a GitHub owner, each value an environment variable name.
fn check_github_tokens(factory: &Factory, problems: &mut Vec<Problem>) {
    let Some(settings) = &factory.settings else {
        return;
    };
    for (owner, variable) in &settings.value.intake.github_tokens {
        let message = if !owner_name(&format!("{owner}/x")) {
            format!("`[intake] github_tokens` names `{owner}`: a GitHub owner, such as `acme`")
        } else if !variable_name(variable) {
            format!(
                "`[intake] github_tokens.{owner}` is `{variable}`: an environment variable name, such as `GH_TOKEN_ACME`"
            )
        } else if crate::factory::GH_TOKEN_VARIABLES.contains(&variable.as_str()) {
            format!(
                "`[intake] github_tokens.{owner}` is `{variable}`, which `gh` reads for every call: name a variable of its own, such as `GH_TOKEN_ACME`"
            )
        } else {
            continue;
        };
        problems.push(problem(settings, settings.lines.field("intake"), message));
    }
    let owners: Vec<&String> = settings.value.intake.github_tokens.keys().collect();
    for (index, owner) in owners.iter().enumerate() {
        if let Some(first) = owners[..index]
            .iter()
            .find(|other| other.eq_ignore_ascii_case(owner))
        {
            problems.push(problem(
                settings,
                settings.lines.field("intake"),
                format!(
                    "`[intake] github_tokens` names `{first}` and `{owner}`, which differ only in case: GitHub owners match without case, so keep one"
                ),
            ));
        }
    }
    if let Some(host) = &settings.value.intake.host
        && !host_name(host)
    {
        problems.push(problem(
            settings,
            settings.lines.field("intake"),
            format!("`[intake] host` is `{host}`: a host name, such as `diocese`"),
        ));
    }
    if let Some(login) = &settings.value.intake.github_login
        && !owner_name(&format!("{login}/x"))
    {
        problems.push(problem(
            settings,
            settings.lines.field("intake"),
            format!("`[intake] github_login` is `{login}`: a GitHub login, such as `octocat`"),
        ));
    }
}

/// Whether `name` is a host name: a letter or digit, then letters, digits, `.` or `-`.
fn host_name(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|char| char.is_ascii_alphanumeric() || char == '.' || char == '-')
}

/// Whether `name` is an environment variable name: a letter or `_`, then letters, digits or `_`.
pub(crate) fn variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|next| next.is_ascii_alphanumeric() || next == '_')
}

pub(crate) fn owner_name(repo: &str) -> bool {
    priory_runtime::runtime::check_repo(repo).is_ok()
}

fn check_repo(trigger: &Loaded<Trigger>, source: &str, problems: &mut Vec<Problem>) {
    if !trigger.value.repo.as_deref().is_some_and(owner_name) {
        problems.push(problem(
            trigger,
            trigger
                .lines
                .field("repo")
                .or(trigger.lines.field("source")),
            format!("a {source} trigger needs `repo = \"owner/name\"`"),
        ));
    }
}

fn check_github(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let value = &trigger.value;
    if value.on == REVIEW_REQUESTED {
        return check_review_request(trigger, problems);
    }
    check_repo(trigger, "GitHub", problems);
    const ON: [&str; 4] = [
        "issues.labeled",
        "issues.opened",
        "pull_request.labeled",
        "pull_request.opened",
    ];
    let feedback = FEEDBACK.contains(&value.on.as_str());
    if !ON.contains(&value.on.as_str()) && !feedback {
        problems.push(problem(
            trigger,
            trigger.lines.field("on").or(trigger.lines.field("source")),
            format!(
                "a GitHub trigger handles `issues.labeled`, `issues.opened`, `pull_request.labeled`, `pull_request.opened`, `{}` or `{REVIEW_REQUESTED}`, not `{}`",
                FEEDBACK.join("`, `"),
                value.on
            ),
        ));
    }
    let label_only = |filter: &BTreeMap<String, FilterValue>| {
        value.on.ends_with(".labeled") && filter.keys().all(|key| key == "label")
    };
    let by_people = |filter: &BTreeMap<String, FilterValue>| {
        filter.contains_key("author")
            && filter
                .keys()
                .all(|key| ["author", "commenter"].contains(&key.as_str()))
    };
    if feedback && !value.filter.as_ref().is_some_and(by_people) {
        problems.push(problem(
            trigger,
            trigger.lines.field("filter").or(trigger.lines.field("on")),
            format!(
                "a `{}` trigger needs `filter = {{ author = \"<GitHub login>\" }}`, and takes `commenter` too",
                value.on
            ),
        ));
    }
    if !feedback && !value.filter.as_ref().is_none_or(label_only) {
        problems.push(problem(
            trigger,
            trigger.lines.field("filter"),
            "`filter` works only with `on = \"*.labeled\"`, on `label`".into(),
        ));
    }
    let number = if value.on.starts_with("pull_request") {
        "pull_request.number"
    } else {
        "issue.number"
    };
    if value.key.as_deref().is_some_and(|key| key != number) {
        problems.push(problem(
            trigger,
            trigger.lines.field("key"),
            format!("a GitHub trigger's `key` is `{number}`"),
        ));
    }
}

/// A source whose events arrive only by webhook: the one event it takes, its filters and its key.
struct Hooked {
    source: &'static str,
    vendor: &'static str,
    on: &'static str,
    filters: &'static [&'static str],
    key: &'static str,
    events: &'static str,
}

const SENTRY: Hooked = Hooked {
    source: "sentry",
    vendor: "Sentry",
    on: "issue.created",
    filters: &["project", "level"],
    key: "issue.id",
    events: "events",
};

const HONEYCOMB: Hooked = Hooked {
    source: "honeycomb",
    vendor: "Honeycomb",
    on: "trigger.fired",
    filters: &["environment", "trigger"],
    key: "trigger.id",
    events: "alerts",
};

const FIGMA: Hooked = Hooked {
    source: "figma",
    vendor: "Figma",
    on: "file.comment_created",
    filters: &["file"],
    key: "file.key",
    events: "comments",
};

const CLOUDWATCH: Hooked = Hooked {
    source: "cloudwatch",
    vendor: "CloudWatch",
    on: "alarm.state_changed",
    filters: &["name", "state", "previous_state"],
    key: "alarm.arn",
    events: "alarm state changes",
};

const INTERCOM: Hooked = Hooked {
    source: "intercom",
    vendor: "Intercom",
    on: "conversation.created",
    filters: &[],
    key: "conversation.id",
    events: "conversations",
};

/// A trigger of a webhook-only source takes its one event, its filters and its key, and needs its
/// `[webhooks.<source>]` table.
fn check_hooked(
    trigger: &Loaded<Trigger>,
    hooked: &Hooked,
    webhook: bool,
    problems: &mut Vec<Problem>,
) {
    let value = &trigger.value;
    let Hooked {
        source, vendor, on, ..
    } = hooked;
    let a = if source.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    let mut report = |field: &str, message: String| {
        let line = trigger.lines.field(field).or(trigger.lines.field("source"));
        problems.push(problem(trigger, line, message));
    };
    if value.backfill.is_some() {
        report(
            "backfill",
            "only a GitHub, Linear or Slack trigger has `backfill`".into(),
        );
    }
    if !webhook {
        report(
            "source",
            format!(
                "{a} `{source}` trigger needs `[webhooks.{source}]` in factory.toml: {vendor} {} arrive only by webhook",
                hooked.events
            ),
        );
    }
    if value.on != *on {
        report(
            "on",
            format!("{a} `{source}` trigger handles `{on}`, not `{}`", value.on),
        );
    }
    if value.filter.as_ref().is_some_and(|filter| {
        filter
            .keys()
            .any(|key| !hooked.filters.contains(&key.as_str()))
    }) {
        let message = match hooked.filters {
            [] => format!("{a} `{source}` trigger takes no `filter`"),
            filters => format!(
                "{a} `{source}` trigger filters on `{}`",
                filters.join("` or `")
            ),
        };
        report("filter", message);
    }
    if value.repo.as_deref().is_some_and(|repo| !owner_name(repo)) {
        report(
            "repo",
            format!("{a} {vendor} trigger's `repo` is `owner/name`"),
        );
    }
    if value.key.as_deref().is_some_and(|key| key != hooked.key) {
        report(
            "key",
            format!("{a} {vendor} trigger's `key` is `{}`", hooked.key),
        );
    }
}

/// The types of a Linear workflow state.
const STATES: [&str; 7] = [
    "triage",
    "backlog",
    "unstarted",
    "started",
    "completed",
    "canceled",
    "duplicate",
];

/// Whether `user` has the shape of an email or of a Linear id, a UUID.
fn linear_user(user: &str) -> bool {
    match user.split_once('@') {
        Some((name, host)) => {
            !name.is_empty() && !host.is_empty() && !user.contains(char::is_whitespace)
        }
        None => {
            let groups: Vec<usize> = user.split('-').map(str::len).collect();
            groups == [8, 4, 4, 4, 12] && user.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
        }
    }
}

fn check_linear(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let value = &trigger.value;
    let view = value.source == "linear.view";
    let (on, filters): (&[&str], &[&str]) = match value.source.as_str() {
        "linear.view" => (&["issue.entered", "issue.left"], &[]),
        "linear.project" => (&["issue.entered", "issue.left"], &["assignee", "state"]),
        _ => (
            &["issue.created", "issue.state_changed", "comment.created"],
            &["team", "project", "label", "state"],
        ),
    };
    let mut report = |field: &str, message: String| {
        let line = trigger.lines.field(field).or(trigger.lines.field("source"));
        problems.push(problem(trigger, line, message));
    };
    if view != value.view.is_some() {
        report(
            "view",
            "a `linear.view` trigger, and only it, names a `view`".into(),
        );
    }
    if !on.contains(&value.on.as_str()) {
        let on = on
            .iter()
            .map(|on| format!("`{on}`"))
            .collect::<Vec<_>>()
            .join(", ");
        report(
            "on",
            format!(
                "a `{}` trigger handles {on}, not `{}`",
                value.source, value.on
            ),
        );
    }
    let unknown = |filter: &BTreeMap<String, FilterValue>| {
        filter.keys().any(|key| !filters.contains(&key.as_str()))
    };
    if value.filter.as_ref().is_some_and(unknown) {
        let message = match value.source.as_str() {
            "linear.view" => "a `linear.view` trigger takes no `filter`: its view filters",
            "linear.project" => "a `linear.project` trigger filters on `assignee` or `state`",
            _ => "a `linear` trigger filters on `team`, `project`, `label` or `state`",
        };
        report("filter", message.to_string());
    }
    if value.source == "linear.project" {
        let named = |project: &str| {
            !project.is_empty()
                && project
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
        };
        if !value.project.as_deref().is_some_and(named) {
            report(
                "project",
                "a `linear.project` trigger names a `project`: its UUID or its slug id".into(),
            );
        }
        let filter = |key: &str| value.filter.as_ref().and_then(|filter| filter.get(key));
        if filter("assignee")
            .and_then(FilterValue::one)
            .is_some_and(|assignee| !linear_user(assignee))
        {
            report(
                "filter",
                "filter `assignee` is a Linear user's id or email".into(),
            );
        }
        let states = match filter("state") {
            Some(FilterValue::One(state)) => std::slice::from_ref(state),
            Some(FilterValue::Any(states)) => states.as_slice(),
            None => &[],
        };
        if filter("state").is_some()
            && (states.is_empty() || states.iter().any(|state| !STATES.contains(&state.as_str())))
        {
            report(
                "filter",
                format!(
                    "filter `state` lists state types: `{}`",
                    STATES.join("`, `")
                ),
            );
        }
    }
    if value.repo.as_deref().is_some_and(|repo| !owner_name(repo)) {
        report("repo", "a Linear trigger's `repo` is `owner/name`".into());
    }
    if value
        .key
        .as_deref()
        .is_some_and(|key| key != "issue.identifier")
    {
        report(
            "key",
            "a Linear trigger's `key` is `issue.identifier`".into(),
        );
    }
}

/// A `[pre]` script is an executable file inside the factory folder, with a timeout of at most 60
/// seconds and `env` names that are variable names.
fn check_pre(factory: &Factory, trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let Some(pre) = &trigger.value.pre else {
        return;
    };
    let mut report = |message: String| {
        problems.push(problem(trigger, trigger.lines.field("pre"), message));
    };
    match pre.argv.first() {
        None => report("`[pre] argv` needs a program".into()),
        Some(program) => {
            if let Some(refused) = inside(&factory.dir, program) {
                report(format!("`[pre] argv`: {refused}"));
            }
        }
    }
    if pre.timeout() > crate::factory::Pre::MAX_TIMEOUT {
        report(format!(
            "`[pre] timeout` is {}s: a pre script runs at most 60s",
            pre.timeout().as_secs()
        ));
    }
    for name in pre.env.iter().filter(|name| !variable(name)) {
        report(format!("`[pre] env`: `{name}` is not a variable name"));
    }
}

/// A `debounce` table needs events to fold, and a `max_wait` from `quiet` to 7 days.
fn check_debounce(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let Some(debounce) = &trigger.value.debounce else {
        return;
    };
    let mut report = |message: String| {
        problems.push(problem(trigger, trigger.lines.field("debounce"), message));
    };
    if ["schedule", "cli"].contains(&trigger.value.source.as_str()) {
        report(
            "a schedule or `priory request` has no burst to fold, so it takes no `debounce`".into(),
        );
    }
    let (quiet, max_wait) = (debounce.quiet(), debounce.max_wait());
    if max_wait < quiet {
        report(format!(
            "`debounce.max_wait` is {}s, shorter than its `quiet` of {}s",
            max_wait.as_secs(),
            quiet.as_secs()
        ));
    }
    if max_wait > crate::debounce::Debounce::MAX_WAIT_LIMIT {
        report(format!(
            "`debounce.max_wait` is {}s: the intake reads back a group at most 7 days",
            max_wait.as_secs()
        ));
    }
}

/// Why `program` is not an executable file inside `dir`, if it is not.
fn inside(dir: &Path, program: &str) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;
    let path = Path::new(program);
    let leaves = path.is_absolute()
        || path
            .components()
            .any(|part| part == std::path::Component::ParentDir);
    let resolved = dir.join(path).canonicalize();
    let folder = dir.canonicalize();
    match (resolved, folder) {
        _ if leaves => Some(format!("{program} leaves the factory folder")),
        (Ok(resolved), Ok(folder)) if !resolved.starts_with(&folder) => {
            Some(format!("{program} leaves the factory folder"))
        }
        (Ok(resolved), _) => match std::fs::metadata(&resolved) {
            Ok(file) if file.is_file() && file.permissions().mode() & 0o111 == 0 => {
                Some(format!("{program} is not executable: chmod +x it"))
            }
            Ok(file) if file.is_file() => None,
            _ => Some(format!("{program} is not a file in the factory folder")),
        },
        (Err(_), _) => Some(format!("{program} is not a file in the factory folder")),
    }
}

/// Whether `name` can name an environment variable.
fn variable(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn check_slack(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let value = &trigger.value;
    let mut report = |field: &str, message: String| {
        let line = trigger.lines.field(field).or(trigger.lines.field("source"));
        problems.push(problem(trigger, line, message));
    };
    if value.on != "message.posted" {
        report(
            "on",
            format!(
                "a Slack trigger handles `message.posted`, not `{}`",
                value.on
            ),
        );
    }
    if value.channel.as_deref().is_none_or(str::is_empty) {
        report(
            "channel",
            "a Slack trigger needs `channel = \"<channel id>\"`".into(),
        );
    }
    if value
        .filter
        .as_ref()
        .is_some_and(|filter| filter.keys().any(|key| key != "text"))
    {
        report("filter", "a Slack trigger filters on `text` only".into());
    }
    if value.view.is_some() {
        report("source", "a Slack trigger names no `view`".into());
    }
    if value.repo.as_deref().is_some_and(|repo| !owner_name(repo)) {
        report("repo", "a Slack trigger's `repo` is `owner/name`".into());
    }
    if value.key.as_deref().is_some_and(|key| key != "message.ts") {
        report("key", "a Slack trigger's `key` is `message.ts`".into());
    }
}

fn check_workflow(factory: &Factory, workflow: &Loaded<Workflow>, problems: &mut Vec<Problem>) {
    let mut steps: BTreeMap<&str, &Step> = BTreeMap::new();
    for (index, step) in workflow.value.steps.iter().enumerate() {
        let line = workflow.lines.step(index);
        if ENDS.contains(&step.id.as_str()) {
            problems.push(problem(
                workflow,
                line,
                format!(
                    "step id `{}` is reserved for the end of a workflow",
                    step.id
                ),
            ));
            return;
        }
        if steps.insert(step.id.as_str(), step).is_some() {
            problems.push(problem(
                workflow,
                line,
                format!("step `{}` is defined twice", step.id),
            ));
            return;
        }
    }
    let guards = factory.guards().names();
    for allowed in &workflow.value.guard.allow {
        let why = if !guards.contains(allowed) {
            UNKNOWN_GUARD
        } else if allowed == PERSON || allowed == OUTSIDE {
            PERSON_ONLY
        } else if allowed == UNREADABLE {
            UNREAD
        } else if allowed == SIGN_IN {
            SIGN_IN_ONLY
        } else if NEED_APPROVAL.contains(&allowed.as_str()) {
            "which only a person's approval grants, so only an irreversible step may name it"
        } else {
            continue;
        };
        problems.push(problem(
            workflow,
            workflow.lines.field("guard"),
            format!("`guard.allow` names `{allowed}`, {why}"),
        ));
    }
    if let Some(sandbox) = &workflow.value.sandbox {
        let declared = factory
            .settings
            .as_ref()
            .is_some_and(|settings| settings.value.sandboxes.contains_key(sandbox));
        if !declared {
            problems.push(problem(
                workflow,
                workflow.lines.field("sandbox"),
                format!("`sandbox` names `{sandbox}`, which `[sandboxes]` in factory.toml does not declare"),
            ));
        }
    }
    let start = workflow.value.start.as_str();
    if !steps.contains_key(start) {
        problems.push(problem(
            workflow,
            workflow.lines.field("start"),
            format!("start `{start}` is not a step"),
        ));
        return;
    }
    if steps[start].after.is_some() {
        problems.push(problem(
            workflow,
            workflow.lines.field("start"),
            format!(
                "start `{start}` waits for a merge, and a task starts before it owns a pull request"
            ),
        ));
    }
    if let Some(reopen) = &workflow.value.reopen
        && steps
            .get(reopen.as_str())
            .is_none_or(|step| step.decides != Decider::Model)
    {
        problems.push(problem(
            workflow,
            workflow.lines.field("reopen"),
            format!("reopen `{reopen}` is not a model step"),
        ));
    }
    if let Some(check) = &workflow.value.check_later
        && !factory.workflows.contains_key(check.as_str())
    {
        problems.push(problem(
            workflow,
            workflow.lines.field("check_later"),
            format!("check_later `{check}` is not a workflow"),
        ));
    }
    let reached = reachable(&steps, start, |_| false);
    for (index, step) in workflow.value.steps.iter().enumerate() {
        let mut report = |message: String| {
            problems.push(problem(
                workflow,
                workflow.lines.step(index),
                format!("step `{}`: {message}", step.id),
            ))
        };
        let fields = [
            (step.agent.is_some(), Decider::Model, "an `agent`"),
            (step.prompt.is_some(), Decider::Model, "a `prompt`"),
            (
                !step.plan_requires.is_empty(),
                Decider::Model,
                "`plan_requires`",
            ),
            (!step.options.is_empty(), Decider::Human, "`options`"),
            (step.question.is_some(), Decider::Human, "a `question`"),
            (!step.approves.is_empty(), Decider::Human, "`approves`"),
            (step.command.is_some(), Decider::Human, "a `command`"),
            (step.budget.is_some(), Decider::Model, "a `budget`"),
            (step.record.is_some(), Decider::Model, "a `record` command"),
            (step.attach, Decider::Model, "`attach = true`"),
            (step.keep, Decider::Model, "`keep = true`"),
            (!step.brief, Decider::Model, "`brief = false`"),
            (
                step.checkout == Checkout::Detached,
                Decider::Model,
                "`checkout = \"detached\"`",
            ),
            (step.action.is_some(), Decider::Code, "an `action`"),
            (step.run.is_some(), Decider::Code, "a `run` command"),
        ];
        for (_, owner, field) in fields
            .iter()
            .filter(|(set, owner, _)| *set && *owner != step.decides)
        {
            report(format!("only a {} step has {field}", owner.name()));
        }
        if step.debate.is_some() && step.decides != Decider::Model {
            report("only a model step has a `debate`".into());
        }
        if step.debate.is_some() && !step.brief {
            report(
                "a debate step cannot have `brief = false`: its turns never carry the brief".into(),
            );
        }
        if step.debate.is_some() && step.keep {
            report(
                "a debate step cannot have `keep = true`: each debate turn is a run of its own"
                    .into(),
            );
        }
        if step.keep
            && let Some(agent) = step
                .agent
                .as_ref()
                .and_then(|name| factory.agents.get(name))
            && matches!(agent.value.session, Session::Shared)
        {
            report("a step whose agent shares its session cannot have `keep = true`: another task resumes that session in its own process".into());
        }
        if step.debate.is_some() && step.checkout == Checkout::Detached {
            report("a debate step cannot have `checkout = \"detached\"`: its turns share the task's worktree".into());
        }
        for message in cloud_step_problems(factory, step, workflow.value.sandbox.is_some()) {
            report(message);
        }
        match step.decides {
            Decider::Model => {
                match (&step.agent, &step.debate) {
                    (Some(_), Some(_)) => {
                        report("a debate step has no `agent`: its `debate` names both".into())
                    }
                    (Some(agent), None) if !factory.agents.contains_key(agent) => {
                        report(format!("agent `{agent}` does not exist"))
                    }
                    (Some(agent), None)
                        if factory.agents[agent].value.investigator
                            && !built_in(factory, workflow) =>
                    {
                        report(format!(
                            "agent `{agent}` is an investigator, which only answers consults"
                        ))
                    }
                    (_, Some(debate)) => {
                        for message in debate_problems(factory, step, debate) {
                            report(message);
                        }
                        for agent in debate.agents.iter().filter(|agent| {
                            factory
                                .agents
                                .get(*agent)
                                .is_some_and(|agent| agent.value.investigator)
                        }) {
                            report(format!(
                                "agent `{agent}` is an investigator, which only answers consults"
                            ));
                        }
                    }
                    (Some(_), None) => {}
                    (None, None) => report("a model step needs an `agent`".into()),
                }
                if step.prompt.is_none() {
                    report("a model step needs a `prompt`".into());
                }
                if let Some(record) = &step.record
                    && let Err(refused) = recorder(&factory.dir, record)
                {
                    report(format!("`record`: {refused}"));
                }
                if step.attach && factory.attach().is_none() {
                    report(
                        "`attach = true` needs `[runs] attach` in the factory's settings".into(),
                    );
                }
                if let Some(budget) = &step.budget {
                    if step.budget().is_none() {
                        report(format!(
                            "`budget` {budget:?} is not an amount of dollars above zero, such as \"1.00\""
                        ));
                    }
                    if factory.prices.is_empty() {
                        report(
                            "`budget` needs prices.toml, which turns the step's tokens into dollars"
                                .into(),
                        );
                    }
                }
                let asked = format!(
                    "{} {}",
                    step.prompt.as_deref().unwrap_or_default(),
                    step.agent
                        .as_ref()
                        .and_then(|agent| factory.agents.get(agent))
                        .map_or("", |agent| agent.value.body.as_str())
                )
                .to_lowercase();
                for field in step
                    .plan_requires
                    .iter()
                    .filter(|field| !asked.contains(field.name()))
                {
                    report(format!(
                        "`plan_requires` names `{}`, which neither the step's prompt nor its agent's instructions mention",
                        field.name()
                    ));
                }
            }
            Decider::Human => {
                for option in step
                    .options
                    .iter()
                    .filter(|option| !step.next.contains_key(*option))
                {
                    report(format!("option `{option}` has no `next`"));
                }
                for outcome in step
                    .next
                    .keys()
                    .filter(|outcome| !step.options.contains(outcome))
                {
                    report(format!(
                        "`next` has outcome `{outcome}`, which is not an option"
                    ));
                }
                for message in unknown_fields("question", step.question.iter()) {
                    report(message);
                }
                if let Some(command) = &step.command {
                    for message in unknown_fields("command argv", command.argv.iter()) {
                        report(message);
                    }
                    if command.argv.first().is_none_or(String::is_empty) {
                        report("command argv must start with a program".into());
                    }
                    if let Some(target) = command.target.as_deref().filter(|target| {
                        *target != "worktree" && !factory.targets().contains(target)
                    }) {
                        report(format!(
                            "command target `{target}` is not worktree nor a name in [asks.targets]"
                        ));
                    }
                    for run in command
                        .runs
                        .iter()
                        .filter(|run| !step.options.contains(run))
                    {
                        report(format!("command runs `{run}`, which is not an option"));
                    }
                }
            }
            Decider::Code if step.action.is_none() => {
                report("a code step needs an `action`".into())
            }
            Decider::Code => match (step.action.as_deref() == Some("run"), &step.run) {
                (true, None) => report("a `run` action needs a `run` command".into()),
                (false, Some(_)) => report("only a `run` action has a `run` command".into()),
                _ if step.action.as_deref() == Some(OPEN_MEMORIES_PR)
                    && factory.settings.as_ref().is_none_or(|settings| {
                        settings.value.kit.is_none() && settings.value.memories.is_none()
                    }) =>
                {
                    report(format!(
                        "an `{OPEN_MEMORIES_PR}` action writes to the memories repository or the kit, so factory.toml needs a `[memories]` or a `[kit]`"
                    ))
                }
                _ => {}
            },
        }
        if step.next.is_empty() {
            report("`next` is empty".into());
        }
        for (outcome, target) in &step.next {
            if !steps.contains_key(target.as_str()) && !ENDS.contains(&target.as_str()) {
                report(format!(
                    "outcome `{outcome}` leads to `{target}`, which is not a step, `done` or `stop`"
                ));
            }
        }
        for outcome in step
            .by
            .keys()
            .filter(|outcome| !step.next.contains_key(*outcome))
        {
            report(format!(
                "`by` has outcome `{outcome}`, which is not in `next`"
            ));
        }
        if !step.proof.is_empty() && step.decides != Decider::Model {
            report("only a model step has a `proof`".into());
        }
        for outcome in step
            .proof
            .keys()
            .filter(|outcome| !step.next.contains_key(*outcome))
        {
            report(format!(
                "`proof` has outcome `{outcome}`, which is not in `next`"
            ));
        }
        if step.proof.values().any(|proof| *proof == Proof::GatePassed) && factory.gate().is_none()
        {
            report("`proof` names `gate-passed`, and factory.toml sets no `gate`".into());
        }
        if !step.gate.is_empty() && step.decides != Decider::Model {
            report("only a model step has a `gate`".into());
        }
        for (outcome, scorers) in &step.gate {
            if !step.next.contains_key(outcome) {
                report(format!(
                    "`gate` has outcome `{outcome}`, which is not in `next`"
                ));
            }
            for name in scorers {
                if let Some(why) = gate_refused(factory, name) {
                    report(format!("`gate` of outcome `{outcome}` names {why}"));
                }
            }
        }
        if !reached.contains(step.id.as_str()) {
            report("no path from start reaches it".into());
        }
        for approved in &step.approves {
            if steps
                .get(approved.as_str())
                .is_none_or(|target| target.effect != Effect::Irreversible)
            {
                report(format!(
                    "approves `{approved}`, which is not an irreversible step"
                ));
            }
        }
        let autonomous = step
            .autonomous
            .as_deref()
            .filter(|reason| !reason.trim().is_empty());
        if step.autonomous.is_some() && autonomous.is_none() {
            report("`autonomous` needs a reason".into());
        }
        let grants = step.effect == Effect::Irreversible && step.decides == Decider::Model;
        if !grants && !step.guard.allow.is_empty() {
            report(
                "`guard.allow` grants nothing on a step that is not an irreversible model step"
                    .into(),
            );
        }
        for allowed in &step.guard.allow {
            if !guards.contains(allowed) {
                report(format!("`guard.allow` names `{allowed}`, {UNKNOWN_GUARD}"));
            } else if allowed == PERSON || allowed == OUTSIDE {
                report(format!("`guard.allow` names `{allowed}`, {PERSON_ONLY}"));
            } else if allowed == UNREADABLE {
                report(format!("`guard.allow` names `{allowed}`, {UNREAD}"));
            } else if allowed == SIGN_IN {
                report(format!("`guard.allow` names `{allowed}`, {SIGN_IN_ONLY}"));
            } else if step.autonomous.is_some() && NEED_APPROVAL.contains(&allowed.as_str()) {
                report(format!(
                    "`guard.allow` names `{allowed}`, which only a person's approval grants, and the step is `autonomous`"
                ));
            }
        }
        for (key, cap) in [
            ("max_per_run", step.max_per_run),
            ("max_per_day", step.max_per_day),
        ] {
            // The guard counts only the calls of the guards a step's own `guard.allow` names.
            if cap.is_some() && (!grants || step.guard.allow.is_empty()) {
                report(format!(
                    "`{key}` caps the calls an irreversible model step's `guard.allow` grants, and this step grants none"
                ));
            }
        }
        if step.effect == Effect::Irreversible && autonomous.is_none() {
            let unapproved = reachable(&steps, start, |other| {
                other.decides == Decider::Human && other.approves.contains(&step.id)
            });
            if unapproved.contains(step.id.as_str()) {
                report("irreversible, and a path from start reaches it with no human step that approves it".into());
            }
        }
    }
}

/// What is wrong with a debate step's `debate` and the keys beside it.
fn debate_problems(factory: &Factory, step: &Step, debate: &Debate) -> Vec<String> {
    let mut problems = Vec::new();
    match debate.agents.as_slice() {
        [first, second] if first == second => problems.push(format!(
            "a debate's two agents must differ: `{first}` is named twice"
        )),
        [_, _] => {}
        agents => problems.push(format!(
            "a debate needs exactly two agents, in speaking order, not {}",
            agents.len()
        )),
    }
    if !(1..=5).contains(&debate.rounds) {
        problems.push(format!(
            "`rounds` is {}; a debate takes 1 to 5 rounds",
            debate.rounds
        ));
    }
    if !matches!(step.effect, Effect::None | Effect::Read) {
        problems.push(format!(
            "a debate step's effect is `none` or `read`, not `{}`: debaters judge and change nothing",
            step.effect.name()
        ));
    }
    if !step.proof.is_empty() {
        problems.push("a debate step has no `proof`: debaters judge and change nothing".into());
    }
    if step.timeout.is_none() {
        problems.push("a debate step needs a `timeout`: its cap cannot bound one turn".into());
    }
    for (name, role) in &debate.roles {
        if !debate.agents.contains(name) {
            problems.push(format!(
                "`roles` names `{name}`, which is not one of the debate's agents"
            ));
        } else if role.trim().is_empty() || role.contains('\n') {
            problems.push(format!(
                "agent `{name}`'s role must be one line of text, not {role:?}"
            ));
        }
    }
    let mut named = BTreeSet::new();
    for name in &debate.agents {
        if !named.insert(name) {
            continue;
        }
        let Some(agent) = factory.agents.get(name) else {
            problems.push(format!("agent `{name}` does not exist"));
            continue;
        };
        if matches!(agent.value.session, Session::Shared) {
            problems.push(format!(
                "agent `{name}` keeps a shared session, and a debater needs its own"
            ));
        }
        match &agent.value.model {
            Some(model) if factory.prices.contains_key(model) => {}
            Some(model) => problems.push(format!(
                "agent `{name}`'s model `{model}` has no price in prices.toml, so the debate's cap cannot count it"
            )),
            None => problems.push(format!(
                "agent `{name}` names no model, so prices.toml cannot price it for the debate's cap"
            )),
        }
    }
    problems
}

const UNKNOWN_GUARD: &str = "which is no built-in guard nor one of `[guard]` in factory.toml";
const PERSON_ONLY: &str = "which only a person runs, so nothing may grant it";
const SIGN_IN_ONLY: &str = "which only an agent's `connectorSignIn` grants";
const UNREAD: &str = "which the guard cannot read, so nothing may grant it";

/// Steps reachable from `start`, never walking past a step for which `stops` holds.
pub(crate) fn reachable<'a>(
    steps: &BTreeMap<&'a str, &'a Step>,
    start: &'a str,
    stops: impl Fn(&Step) -> bool,
) -> BTreeSet<&'a str> {
    let mut reached = BTreeSet::from([start]);
    let mut pending = vec![start];
    while let Some(id) = pending.pop() {
        let Some(step) = steps.get(id).filter(|step| !stops(step)) else {
            continue;
        };
        for target in step.next.values() {
            if steps.contains_key(target.as_str()) && reached.insert(target.as_str()) {
                pending.push(target.as_str());
            }
        }
    }
    reached
}

/// Whether `workflow` is one Priory builds, such as a lead's or an investigator's: its own name
/// has a `/`, which no workflow file's has, and its problems are reported where it comes from.
fn built_in(factory: &Factory, workflow: &Loaded<Workflow>) -> bool {
    factory
        .workflows
        .iter()
        .any(|(name, other)| name.starts_with("priory/") && std::ptr::eq(other, workflow))
}

/// A problem for each workflow that turns a sandbox on, when this machine has no `bwrap`.
pub fn missing_bwrap(factory: &Factory, installed: bool) -> Vec<Problem> {
    if installed {
        return Vec::new();
    }
    factory
        .workflows
        .values()
        .filter_map(|workflow| {
            let sandbox = workflow.value.sandbox.as_ref()?;
            Some(problem(
                workflow,
                workflow.lines.field("sandbox"),
                format!(
                    "`sandbox` turns on sandbox `{sandbox}`, and `bwrap` is not on PATH: install bubblewrap, or remove `sandbox`"
                ),
            ))
        })
        .collect()
}

/// What is wrong with `[sandboxes.<name>]`: a path that is not absolute or under `~/`, or is the
/// home itself, and a variable that is no name, which the run's shell could not keep, or that
/// holds one of the factory's secrets.
fn sandbox_problems(
    name: &str,
    sandbox: &crate::factory::Sandbox,
    secrets: &[String],
) -> Vec<String> {
    let mut problems = Vec::new();
    for (field, paths) in [("read", &sandbox.read), ("write", &sandbox.write)] {
        for path in paths {
            let rooted = path.starts_with('/') || path.starts_with("~/");
            let trimmed = path.trim_end_matches('/');
            let why = if trimmed == "~" {
                "the home itself, which would undo the jail"
            } else if rooted && trimmed.is_empty() {
                "the whole file system, which would undo the jail"
            } else if !rooted {
                "not absolute or under `~/`"
            } else {
                continue;
            };
            problems.push(format!(
                "sandbox `{name}` has `{field}` path `{path}`, which is {why}"
            ));
        }
    }
    for variable in &sandbox.env {
        let named = variable
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && variable
                .chars()
                .all(|char| char.is_ascii_alphanumeric() || char == '_');
        if !named {
            problems.push(format!(
                "sandbox `{name}` keeps `{variable}` in `env`, which is not a variable name"
            ));
        } else if secrets.contains(variable) {
            problems.push(format!(
                "sandbox `{name}` keeps `{variable}` in `env`, which holds a secret of the factory"
            ));
        }
    }
    problems
}

pub(crate) fn problem<T>(loaded: &Loaded<T>, line: Option<usize>, message: String) -> Problem {
    Problem {
        file: loaded.file.clone(),
        at: line.map(|line| line.to_string()),
        message,
    }
}

/// A problem for each `{name}` in `texts` that is not a field of a task's event, once per name.
fn unknown_fields<'a>(what: &str, texts: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut unknown: Vec<&str> = Vec::new();
    for name in texts.flat_map(|text| crate::factory::placeholders(text)) {
        if !crate::factory::EVENT_FIELDS.contains(&name) && !unknown.contains(&name) {
            unknown.push(name);
        }
    }
    unknown
        .into_iter()
        .map(|name| {
            format!(
                "{what} names `{{{name}}}`, which is not a field of the task's event: use {{repo}}, {{pull_request}}, {{head_sha}} or {{base_branch}}"
            )
        })
        .collect()
}

/// Whether a model step of `workflow` leads straight to a human step, the go a batch's plan needs.
fn has_go(workflow: &Workflow) -> bool {
    workflow
        .steps
        .iter()
        .filter(|step| step.decides == Decider::Model)
        .flat_map(|step| step.next.values())
        .any(|next| {
            workflow
                .step(next)
                .is_some_and(|step| step.decides == Decider::Human)
        })
}

/// What `priory check` refuses in `[kit]`: an empty repository or ref, one git would read as an
/// option, and a path that leaves the repository.
fn kit_problems(kit: &crate::factory::Kit, memories: bool) -> Vec<String> {
    let mut problems = repo_problems("kit", &kit.repo, kit.reference.as_deref());
    problems.extend(path_problems("kit", "a kit path", &kit.paths()));
    if let Some(index) = kit.index.as_deref() {
        if memories {
            problems.push(
                "`[kit]` `index` is unused beside `[memories]`, where the pull request goes: set `[memories]` `index`".to_owned(),
            );
        }
        problems.extend(index_problems("kit", index, kit.paths()[2].1, Some(kit)));
    }
    problems
}

/// An `index` of `[table]` that leaves the repository, that sits in the memories folder `folder`
/// under any name but `MEMORY.md`, the one file that folder skips, or that is a file runs read from
/// `kit`, the kit in the same repository: its instructions file or a file under its skills folder.
fn index_problems(
    table: &str,
    index: &str,
    folder: &str,
    kit: Option<&crate::factory::Kit>,
) -> Vec<String> {
    let mut problems = path_problems(table, "an index path", &[("index", index)]);
    if !problems.is_empty() {
        return problems;
    }
    let path = std::path::Path::new(index);
    if let Some([(_, skills), (_, instructions), _]) = kit.map(|kit| kit.paths()) {
        if path == std::path::Path::new(instructions) {
            problems.push(format!(
                "`[{table}]` `index` is `{index}`, the kit's instructions file, which runs read: name another file"
            ));
        }
        if path.starts_with(skills) {
            problems.push(format!(
                "`[{table}]` `index` is `{index}`, in the kit's skills folder, which runs read: name a file outside it"
            ));
        }
    }
    let inside = path
        .parent()
        .is_some_and(|parent| parent == std::path::Path::new(folder.trim_end_matches('/')));
    if inside && path.file_name() != Some("MEMORY.md".as_ref()) {
        problems.push(format!(
            "`[{table}]` `index` is `{index}`, in the memories folder: name it `MEMORY.md`, the one file that folder skips"
        ));
    }
    problems
}

/// What `priory check` refuses in `[memories]`, as in `[kit]`.
fn memories_problems(
    memories: &crate::factory::MemoriesRepo,
    kit: Option<&crate::factory::Kit>,
) -> Vec<String> {
    let mut problems = repo_problems("memories", &memories.repo, memories.reference.as_deref());
    problems.extend(path_problems(
        "memories",
        "a memories path",
        &[("path", memories.path())],
    ));
    if let Some(index) = memories.index.as_deref() {
        let kit = kit.filter(|kit| kit.repo == memories.repo);
        problems.extend(index_problems("memories", index, memories.path(), kit));
    }
    problems
}

/// An empty `repo` or `ref` of `[table]`, or one git would read as an option.
fn repo_problems(table: &str, repo: &str, reference: Option<&str>) -> Vec<String> {
    let mut problems = Vec::new();
    for (key, value) in [("repo", Some(repo)), ("ref", reference)] {
        match value.map(str::trim) {
            Some("") => problems.push(format!("`[{table}]` `{key}` is empty")),
            Some(value) if value.starts_with('-') => problems.push(format!(
                "`[{table}]` `{key}` is `{value}`: it cannot start with `-`"
            )),
            _ => {}
        }
    }
    problems
}

/// Each path of `[table]` that is empty, absolute, or leaves the repository.
fn path_problems(table: &str, what: &str, paths: &[(&str, &str)]) -> Vec<String> {
    let mut problems = Vec::new();
    for (key, path) in paths {
        let inside = !path.is_empty()
            && std::path::Path::new(path)
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)));
        if !inside {
            problems.push(format!(
                "`[{table}]` `{key}` is `{path}`: {what} is relative and stays inside the repository"
            ));
        }
    }
    problems
}

/// Why the command `named`, under the factory folder `dir`, is not an executable file, if it is not.
fn not_executable(dir: &Path, named: &Path) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;
    let shown = named.display();
    match std::fs::metadata(dir.join(named)) {
        Ok(file) if file.is_file() && file.permissions().mode() & 0o111 == 0 => {
            Some(format!("{shown} is not executable: chmod +x it"))
        }
        Ok(file) if file.is_file() => None,
        _ => Some(format!("{shown} is not a file in the factory folder")),
    }
}

/// Why the `record` command `record` is not an executable file inside the factory folder `dir`, as
/// through `..` or a symbolic link that leads out.
pub fn recorder(dir: &Path, record: &Path) -> Result<std::path::PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;
    let shown = record.display();
    let folder = dir
        .canonicalize()
        .map_err(|why| format!("cannot read the factory folder: {why}"))?;
    let program = dir
        .join(record)
        .canonicalize()
        .map_err(|_| format!("{shown} is not a file in the factory folder"))?;
    if !program.starts_with(&folder) {
        return Err(format!("{shown} leads outside the factory folder"));
    }
    match std::fs::metadata(&program) {
        Ok(file) if file.is_file() && file.permissions().mode() & 0o111 == 0 => {
            Err(format!("{shown} is not executable: chmod +x it"))
        }
        Ok(file) if file.is_file() => Ok(program),
        _ => Err(format!("{shown} is not a file in the factory folder")),
    }
}
