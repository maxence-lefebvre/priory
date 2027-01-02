//! The one pass that checks every table of a factory.

use super::{
    CLOUDWATCH, FEEDBACK, FIGMA, HONEYCOMB, INTERCOM, PERSON_ONLY, REVIEW_REQUESTED, SENTRY,
    SIGN_IN_ONLY, UNKNOWN_GUARD, UNREAD, approval_step, check_auto_answer, check_band,
    check_benchmark, check_caps, check_cloud, check_codex, check_connectors, check_consult,
    check_counts, check_debounce, check_gauge, check_github, check_github_tokens, check_give_up,
    check_hooked, check_intent, check_investigator, check_lanes, check_lead, check_linear,
    check_pre, check_provided, check_schedule, check_scorer, check_shared, check_skills,
    check_slack, check_step_skills, check_workflow, has_go, kit_problems, memories_problems,
    not_a_lane, not_executable, owner_name, path_problems, plan_never_approved, problem,
    recipe_problem, sandbox_problems, secure, variable,
};
use crate::factory::{Backend, Factory, Harness, KitFiles, Moment, Problem, ScoreKind, ScoreOn};
use crate::guard::{OUTSIDE, PERSON, SIGN_IN, UNREADABLE};
use crate::labels;
use crate::lanes::{self};
use crate::skills::Known;
use std::collections::BTreeSet;
use std::path::Path;

/// The problems of `factory`, with the files of a kit checkout when one is loaded.
pub(super) fn check_with(factory: &Factory, kit: Option<&KitFiles>) -> Vec<Problem> {
    let known = Known::new(factory, kit);
    let mut problems = Vec::new();
    crate::abbots::check(factory, &mut problems);
    super::check_accounts(factory, &mut problems);
    check_counts(factory, &mut problems);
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
        for message in runner.value.account_problems() {
            problems.push(problem(runner, runner.lines.field("accounts"), message));
        }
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
            ("review", "guide", settings.value.review.guide.as_ref()),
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
        if let Some(preview) = &settings.value.preview {
            let line = settings.lines.field("preview");
            if let Err(message) = preview.allows(settings.value.serve.as_ref()) {
                problems.push(problem(settings, line, message));
            }
            if let Err(refused) = super::recorder(&factory.dir, &preview.command) {
                problems.push(problem(
                    settings,
                    line,
                    format!("`[preview] command`: {refused}"),
                ));
            }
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
            for (check, pulls) in &recipes.base_checks {
                if pulls.is_empty() {
                    let message = format!(
                        "`[repos.\"{repo}\"] base_checks` key `{check}` needs at least one pull request check"
                    );
                    problems.push(problem(settings, at, message));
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
