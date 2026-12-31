//! The checks of workflows and their steps.

use super::{cloud_step_problems, gate_refused, problem, recorder};
use crate::factory::{
    Checkout, Debate, Decider, Effect, Factory, Loaded, OPEN_MEMORIES_PR, Problem, Proof, Session,
    Step, Workflow,
};
use crate::guard::{NEED_APPROVAL, OUTSIDE, PERSON, SIGN_IN, UNREADABLE};
use std::collections::{BTreeMap, BTreeSet};

const ENDS: [&str; 2] = ["done", "stop"];

/// Why autopilot approves no plan of workflow `name`, when none of its steps has one it may.
pub(super) fn plan_never_approved(name: &str, workflow: &Workflow) -> Option<String> {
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

pub(super) fn check_workflow(
    factory: &Factory,
    workflow: &Loaded<Workflow>,
    problems: &mut Vec<Problem>,
) {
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
            (
                step.recommendation.is_some(),
                Decider::Human,
                "a `recommendation`",
            ),
            (step.rationale.is_some(), Decider::Human, "a `rationale`"),
            (!step.approves.is_empty(), Decider::Human, "`approves`"),
            (
                step.approves_plan.is_some(),
                Decider::Human,
                "`approves_plan`",
            ),
            (step.command.is_some(), Decider::Human, "a `command`"),
            (step.budget.is_some(), Decider::Model, "a `budget`"),
            (step.record.is_some(), Decider::Model, "a `record` command"),
            (step.record_before, Decider::Model, "`record_before = true`"),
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
            (step.result.is_some(), Decider::Code, "`result`"),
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
                if step.record_before && step.record.is_none() {
                    report("`record_before = true` needs a `record` command".into());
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
                (false, None) if step.result.is_some() => {
                    report("only a `run` action has `result`".into())
                }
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
        if let Some(option) = &step.approves_plan
            && step.decides == Decider::Human
            && let Some(why) = plan_carry_refused(step, option, &steps)
        {
            report(format!("`approves_plan` is `{option}`, but {why}"));
        }
        if let Some(option) = &step.recommendation
            && step.decides == Decider::Human
            && !step.options.contains(option)
        {
            report(format!(
                "`recommendation` is `{option}`, which is not one of its options"
            ));
        }
        if let Some(rationale) = &step.rationale
            && (rationale.trim().is_empty()
                || rationale.contains(['\n', '\r'])
                || rationale.chars().count() > 200)
        {
            report("`rationale` needs one line of at most 200 characters".into());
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

pub(super) const UNKNOWN_GUARD: &str =
    "which is no built-in guard nor one of `[guard]` in factory.toml";

pub(super) const PERSON_ONLY: &str = "which only a person runs, so nothing may grant it";

pub(super) const SIGN_IN_ONLY: &str = "which only an agent's `connectorSignIn` grants";

pub(super) const UNREAD: &str = "which the guard cannot read, so nothing may grant it";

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
pub(super) fn has_go(workflow: &Workflow) -> bool {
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

/// Why the human step `step` may not carry an earlier approval over through its option `option`,
/// if it may not: only a plan's approval carries over, and never into a command, an approval of an
/// irreversible step, or a step that runs one.
fn plan_carry_refused(step: &Step, option: &str, steps: &BTreeMap<&str, &Step>) -> Option<String> {
    if !step.options.iter().any(|named| named == option) {
        return Some("it is not one of the step's `options`".to_owned());
    }
    if step.command.is_some() {
        return Some("the step's answer runs a `command`".to_owned());
    }
    if !step.approves.is_empty() {
        return Some("the step approves an irreversible step".to_owned());
    }
    let plans = steps.values().any(|before| {
        before.decides == Decider::Model
            && before.next.iter().any(|(outcome, next)| {
                next == &step.id
                    && (["red", "yellow", "green"].contains(&outcome.as_str())
                        || (before.debate.is_none() && writes_plan(&before.id)))
            })
    });
    if !plans {
        return Some(
            "no groom, plan or grading step leads to the step, so it approves no plan".to_owned(),
        );
    }
    let target = step.next.get(option)?;
    let next = steps.get(target.as_str())?;
    if next.run.is_some() {
        return Some(format!("it leads to `{target}`, which runs a command"));
    }
    // A carried approval never stands in for a person's approval of an irreversible step, so only
    // one that may run without it, with its own `autonomous`, can follow.
    if next.effect == Effect::Irreversible && next.autonomous.is_none() {
        return Some(format!(
            "it leads to `{target}`, which is irreversible and not `autonomous`"
        ));
    }
    None
}

/// Whether a step of this id writes the task's plan, as a step named `groom`, `plan` or
/// `plan-<something>` does.
fn writes_plan(id: &str) -> bool {
    id == "groom" || id == "plan" || id.starts_with("plan-")
}
