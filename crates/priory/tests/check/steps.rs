use super::*;

#[test]
fn plan_requires_needs_each_field_in_the_prompt_or_the_agent() {
    let required = WORKFLOW.replace(
        "prompt = \"Implement the issue.\"",
        "prompt = \"Plan the goal and its verification.\"\nplan_requires = [\"goal\", \"testing\", \"verification\"]",
    );

    let outcome = check(&factory(
        "plan-requires",
        &with("workflows/implement.toml", &required),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:4: step `implement`: `plan_requires` names `testing`, which neither the step's prompt nor its agent's instructions mention\n"
    );
    let met = required.replace("goal and its", "goal, its testing and its");
    assert_eq!(
        check(&factory(
            "plan-requires-met",
            &with("workflows/implement.toml", &met)
        ))
        .code,
        0
    );
}

#[test]
fn next_must_name_a_step_done_or_stop() {
    let outcome = workflow_with(
        "next-target",
        "failed = \"stop\" }\n\n[[steps]]\nid = \"approve-pr\"",
        "failed = \"retry\" }\n\n[[steps]]\nid = \"approve-pr\"",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:4: step `implement`: outcome `failed` leads to `retry`, which is not a step, `done` or `stop`\n"
    );
}

#[test]
fn start_must_name_a_step() {
    let outcome = workflow_with("start", "start = \"implement\"", "start = \"plan\"");

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:2: start `plan` is not a step\n"
    );
}

#[test]
fn max_prs_must_be_a_positive_number() {
    let outcome = workflow_with(
        "max-prs-zero",
        "start = \"implement\"",
        "start = \"implement\"\nmax_prs = 0",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:3:11: invalid value: integer `0`, expected a nonzero usize\n"
    );
}

#[test]
fn a_workflow_with_max_prs_passes() {
    let outcome = workflow_with(
        "max-prs",
        "start = \"implement\"",
        "start = \"implement\"\nmax_prs = 3",
    );

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn a_write_cap_on_a_step_that_is_not_irreversible_is_refused() {
    let outcome = workflow_with(
        "cap-reversible",
        "effect = \"reversible\"",
        "effect = \"reversible\"\nmax_per_run = 3",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:4: step `implement`: `max_per_run` caps the calls an irreversible model step's `guard.allow` grants, and this step grants none\n"
    );
}

#[test]
fn a_write_cap_on_an_irreversible_code_step_is_refused() {
    let outcome = workflow_with(
        "cap-open-pr",
        "action = \"open-pr\"",
        "action = \"open-pr\"\nmax_per_run = 3",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:20: step `open-pr`: `max_per_run` caps the calls an irreversible model step's `guard.allow` grants, and this step grants none\n"
    );
}

#[test]
fn a_write_cap_must_be_a_positive_number() {
    let outcome = workflow_with(
        "cap-zero",
        "action = \"open-pr\"",
        "action = \"open-pr\"\nmax_per_day = 0",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:24:15: invalid value: integer `0`, expected a nonzero usize\n"
    );
}

#[test]
fn the_start_step_cannot_wait_for_a_merge() {
    let outcome = workflow_with(
        "start-after",
        "id = \"implement\"\ndecides",
        "id = \"implement\"\nafter = \"merged\"\ndecides",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:2: start `implement` waits for a merge, and a task starts before it owns a pull request\n"
    );
}

#[test]
fn reopen_must_name_a_model_step() {
    let outcome = workflow_with(
        "reopen",
        "start = \"implement\"",
        "start = \"implement\"\nreopen = \"approve-pr\"",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:3: reopen `approve-pr` is not a model step\n"
    );
}

#[test]
fn check_later_must_name_a_workflow() {
    let outcome = workflow_with(
        "check-later",
        "start = \"implement\"",
        "start = \"implement\"\ncheck_later = \"verify\"",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:3: check_later `verify` is not a workflow\n"
    );
}

#[test]
fn every_step_must_be_reachable_from_start() {
    let outcome = workflow_with(
        "unreachable",
        "start = \"implement\"",
        "start = \"approve-pr\"",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:4: step `implement`: no path from start reaches it\n"
    );
}

#[test]
fn a_human_step_maps_each_option_to_a_next_step() {
    let outcome = workflow_with(
        "human-options",
        "options = [\"open\", \"stop\"]",
        "options = [\"open\", \"later\"]",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:12: step `approve-pr`: option `later` has no `next`\n\
         workflows/implement.toml:12: step `approve-pr`: `next` has outcome `stop`, which is not an option\n"
    );
}

#[test]
fn a_human_steps_recommendation_must_be_one_of_its_options() {
    let outcome = workflow_with(
        "human-recommendation",
        "options = [\"open\", \"stop\"]\n",
        "options = [\"open\", \"stop\"]\nrecommendation = \"merge\"\n",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:12: step `approve-pr`: `recommendation` is `merge`, which is not one of its options\n"
    );
}

#[test]
fn a_human_step_with_options_and_neither_recommendation_nor_rationale_warns() {
    let outcome = workflow_with(
        "human-unrecommended",
        "rationale = \"Its answer opens a pull request, so a person reads the work first\"\n",
        "",
    );

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(
        outcome.stderr,
        "warning: workflows/implement.toml:12: human step `approve-pr` has `options` and neither `recommendation` nor `rationale`: name the option its ask recommends, or say in `rationale` why it recommends none\n"
    );
    let recommended = workflow_with(
        "human-recommended",
        "rationale = \"Its answer opens a pull request, so a person reads the work first\"\n",
        "recommendation = \"open\"\n",
    );
    assert_eq!((recommended.code, recommended.stderr.as_str()), (0, ""));
}

#[test]
fn a_code_step_needs_an_action() {
    let outcome = workflow_with("code-action", "action = \"open-pr\"\n", "");

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:20: step `open-pr`: a code step needs an `action`\n"
    );
}

#[test]
fn a_model_step_needs_an_agent() {
    let outcome = workflow_with("model-agent", "agent = \"implementer\"\n", "");

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:4: step `implement`: a model step needs an `agent`\n"
    );
}

fn unapproved(line: usize) -> String {
    format!(
        "workflows/implement.toml:{line}: step `open-pr`: irreversible, and a path from start reaches it with no human step that approves it\n"
    )
}

#[test]
fn an_irreversible_step_needs_approval() {
    let outcome = workflow_with("no-approval", "approves = [\"open-pr\"]\n", "");

    assert_eq!(outcome.code, 1);
    assert_eq!(outcome.stderr, unapproved(19));
}

#[test]
fn every_path_to_an_irreversible_step_needs_approval() {
    let outcome = workflow_with(
        "bypass",
        "next = { passed = \"approve-pr\", failed = \"stop\" }",
        "next = { passed = \"approve-pr\", failed = \"open-pr\" }",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(outcome.stderr, unapproved(20));
}

#[test]
fn an_autonomous_step_needs_no_approval() {
    let workflow = WORKFLOW.replace("approves = [\"open-pr\"]\n", "").replace(
        "effect = \"irreversible\"",
        "effect = \"irreversible\"\nautonomous = \"draft PRs only\"",
    );

    let outcome = check(&factory(
        "autonomous",
        &with("workflows/implement.toml", &workflow),
    ));

    assert_eq!(outcome.stderr, "");
    assert_eq!(outcome.code, 0);
}

#[test]
fn approves_must_name_an_irreversible_step() {
    let outcome = workflow_with(
        "approves-target",
        "approves = [\"open-pr\"]",
        "approves = [\"open-pr\", \"implement\"]",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:12: step `approve-pr`: approves `implement`, which is not an irreversible step\n"
    );
}

#[test]
fn step_ids_are_unique() {
    let workflow = format!(
        "{WORKFLOW}\n[[steps]]\nid = \"open-pr\"\ndecides = \"code\"\naction = \"comment\"\neffect = \"reversible\"\nnext = {{ done = \"done\" }}\n"
    );

    let outcome = check(&factory(
        "duplicate",
        &with("workflows/implement.toml", &workflow),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:27: step `open-pr` is defined twice\n"
    );
}

#[test]
fn a_factory_needs_its_settings_file() {
    let files: Vec<_> = valid()
        .into_iter()
        .filter(|(file, _)| *file != "factory.toml")
        .collect();

    let outcome = check(&factory("no-settings", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "factory.toml: missing: a factory needs factory.toml or factory.yaml\n"
    );
}

#[test]
fn an_autonomous_step_needs_a_reason() {
    let workflow = WORKFLOW.replace("approves = [\"open-pr\"]\n", "").replace(
        "effect = \"irreversible\"",
        "effect = \"irreversible\"\nautonomous = \" \"",
    );

    let outcome = check(&factory(
        "blank-autonomous",
        &with("workflows/implement.toml", &workflow),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        format!(
            "workflows/implement.toml:19: step `open-pr`: `autonomous` needs a reason\n{}",
            unapproved(19)
        )
    );
}

#[test]
fn a_model_step_needs_a_prompt() {
    let outcome = workflow_with("model-prompt", "prompt = \"Implement the issue.\"\n", "");

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:4: step `implement`: a model step needs a `prompt`\n"
    );
}

#[test]
fn every_step_needs_a_next() {
    let outcome = workflow_with(
        "empty-next",
        "next = { opened = \"done\", failed = \"stop\" }",
        "next = {}",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:20: step `open-pr`: `next` is empty\n"
    );
}

#[test]
fn a_run_action_needs_a_command_and_only_a_run_action_has_one() {
    let bare = workflow_with("run-bare", "action = \"open-pr\"", "action = \"run\"");
    let foreign = workflow_with(
        "run-foreign",
        "action = \"open-pr\"",
        "action = \"open-pr\"\nrun = \"true\"",
    );
    let model = workflow_with(
        "run-model",
        "agent = \"implementer\"",
        "agent = \"implementer\"\nrun = \"true\"",
    );

    assert_eq!(bare.code, 1);
    assert_eq!(
        bare.stderr,
        "workflows/implement.toml:20: step `open-pr`: a `run` action needs a `run` command\n"
    );
    assert_eq!(
        foreign.stderr,
        "workflows/implement.toml:20: step `open-pr`: only a `run` action has a `run` command\n"
    );
    assert_eq!(
        model.stderr,
        "workflows/implement.toml:4: step `implement`: only a code step has a `run` command\n"
    );
}

#[test]
fn only_a_run_action_has_result_and_its_one_value_is_json() {
    let run = "action = \"run\"\nrun = \"true\"";
    let foreign = workflow_with(
        "result-open-pr",
        "action = \"open-pr\"",
        "action = \"open-pr\"\nresult = \"json\"",
    );
    let model = workflow_with(
        "result-model",
        "agent = \"implementer\"",
        "agent = \"implementer\"\nresult = \"json\"",
    );
    let unknown = workflow_with(
        "result-yaml",
        "action = \"open-pr\"",
        &format!("{run}\nresult = \"yaml\""),
    );
    let json = workflow_with(
        "result-json",
        "action = \"open-pr\"",
        &format!("{run}\nresult = \"json\""),
    );

    assert_eq!(
        foreign.stderr,
        "workflows/implement.toml:20: step `open-pr`: only a `run` action has `result`\n"
    );
    assert_eq!(
        model.stderr,
        "workflows/implement.toml:4: step `implement`: only a code step has `result`\n"
    );
    assert_eq!(unknown.code, 1);
    assert!(
        unknown
            .stderr
            .contains("unknown variant `yaml`, expected `json`"),
        "{}",
        unknown.stderr
    );
    assert_eq!(json.code, 0, "{}", json.stderr);
}

#[test]
fn a_human_steps_command_needs_a_program_a_known_target_and_runs_among_its_options() {
    let human = workflow_with(
        "step-command",
        "options = [\"open\", \"stop\"]",
        "options = [\"open\", \"stop\"]\ncommand = { argv = [], target = \"ops\", runs = [\"later\"] }",
    );
    let model = workflow_with(
        "model-command",
        "prompt = \"Implement the issue.\"",
        "prompt = \"Implement the issue.\"\ncommand = { argv = [\"true\"], runs = [\"passed\"] }",
    );

    assert_eq!(human.code, 1);
    assert_eq!(
        human.stderr,
        "workflows/implement.toml:12: step `approve-pr`: command argv must start with a program\n\
         workflows/implement.toml:12: step `approve-pr`: command target `ops` is not worktree nor a name in [asks.targets]\n\
         workflows/implement.toml:12: step `approve-pr`: command runs `later`, which is not an option\n"
    );
    assert_eq!(
        model.stderr,
        "workflows/implement.toml:4: step `implement`: only a human step has a `command`\n"
    );
}

#[test]
fn a_human_steps_question_and_command_name_only_fields_of_the_tasks_event() {
    let named = workflow_with(
        "step-fields",
        "options = [\"open\", \"stop\"]",
        "options = [\"open\", \"stop\"]\nquestion = \"Compare {pull_request} at {head_sha} by {author}?\"\ncommand = { argv = [\"priory\", \"--head\", \"{head_sha}\", \"--post\", \"{repo}#{pull_request}\", \"{title}\", \"{}\"], target = \"worktree\", runs = [\"open\"] }",
    );
    let model = workflow_with(
        "model-question",
        "prompt = \"Implement the issue.\"",
        "prompt = \"Implement the issue.\"\nquestion = \"Implement?\"",
    );

    assert_eq!(named.code, 1);
    assert_eq!(
        named.stderr,
        "workflows/implement.toml:12: step `approve-pr`: question names `{author}`, which is not a field of the task's event: use {repo}, {pull_request}, {head_sha} or {base_branch}\n\
         workflows/implement.toml:12: step `approve-pr`: command argv names `{title}`, which is not a field of the task's event: use {repo}, {pull_request}, {head_sha} or {base_branch}\n"
    );
    assert_eq!(
        model.stderr,
        "workflows/implement.toml:4: step `implement`: only a human step has a `question`\n"
    );
}

#[test]
fn a_step_holds_only_its_deciders_fields() {
    let outcome = workflow_with(
        "foreign-field",
        "action = \"open-pr\"",
        "action = \"open-pr\"\nagent = \"implementer\"",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:20: step `open-pr`: only a model step has an `agent`\n"
    );
}

#[test]
fn done_and_stop_are_not_step_ids() {
    let workflow = format!(
        "{WORKFLOW}\n[[steps]]\nid = \"stop\"\ndecides = \"code\"\naction = \"comment\"\neffect = \"reversible\"\nnext = {{ ok = \"done\" }}\n"
    );

    let outcome = check(&factory(
        "reserved-id",
        &with("workflows/implement.toml", &workflow),
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:27: step id `stop` is reserved for the end of a workflow\n"
    );
}

#[test]
fn one_name_has_one_definition() {
    let mut files = valid();
    files.push(("workflows/implement.yaml", "start: a\nsteps: []\n"));

    let outcome = check(&factory("two-formats", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.yaml: `implement` is also defined in workflows/implement.toml\n"
    );
}

#[test]
fn an_agent_name_keeps_its_dots() {
    let mut files: Vec<_> = valid()
        .into_iter()
        .filter(|(file, _)| !file.starts_with("agents/"))
        .collect();
    files.push(("agents/implementer.v2/agent.md", AGENT));
    let workflow = WORKFLOW.replace("agent = \"implementer\"", "agent = \"implementer.v2\"");
    files.retain(|(file, _)| *file != "workflows/implement.toml");
    files.push(("workflows/implement.toml", &workflow));

    let outcome = check(&factory("dotted-agent", &files));

    assert_eq!(outcome.stderr, "");
    assert_eq!(outcome.code, 0);
}

#[cfg(unix)]
#[test]
fn an_unreadable_folder_fails_the_check() {
    use std::os::unix::fs::PermissionsExt;
    let dir = factory("unreadable", &valid());
    let workflows = dir.join("workflows");
    fs::set_permissions(&workflows, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&workflows).is_ok() {
        // root reads a 000 folder anyway, so this case cannot be set up.
        fs::set_permissions(&workflows, fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }

    let outcome = check(&dir);
    fs::set_permissions(&workflows, fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.starts_with("workflows: "),
        "{}",
        outcome.stderr
    );
}

/// A factory whose `factory.toml` caps guards with `caps`, and whose workflow allows
/// `gh-pr-comment` and `gh-issue-comment`.
fn with_guard_caps(name: &str, caps: &str) -> Outcome {
    let factory_toml = format!("name = \"demo\"\n\n[guard.caps]\n{caps}");
    let workflow = WORKFLOW.replacen(
        "start = \"implement\"",
        "start = \"implement\"\nguard = { allow = [\"gh-pr-comment\", \"gh-issue-comment\"] }",
        1,
    );
    let mut files = with("factory.toml", &factory_toml);
    files.retain(|(file, _)| *file != "workflows/implement.toml");
    files.push(("workflows/implement.toml", &workflow));
    check(&factory(name, &files))
}

#[test]
fn a_guard_cap_on_a_guard_a_workflow_allows_passes() {
    let outcome = with_guard_caps(
        "guard-cap",
        "gh-pr-comment = { max_per_task = 3, max_per_day = 10 }\n",
    );

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

#[test]
fn a_guard_cap_on_an_unknown_or_never_granted_guard_is_refused() {
    let outcome = with_guard_caps(
        "guard-cap-bad",
        "gh-pr-coment = { max_per_task = 3 }\npriory-person = { max_per_task = 1 }\ngh-issue-comment = {}\nlinear-write = { max_per_day = 5 }\n",
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "factory.toml:3: `[guard.caps]` names `gh-issue-comment`, and caps nothing: set `max_per_task` or `max_per_day`\n\
         factory.toml:3: `[guard.caps]` names `gh-pr-coment`, which is no built-in guard nor one of `[guard]` in factory.toml\n\
         factory.toml:3: `[guard.caps]` names `linear-write`, which no workflow's or step's `guard.allow` names, so nothing grants it\n\
         factory.toml:3: `[guard.caps]` names `priory-person`, which only a person runs, so nothing may grant it\n"
    );
}

/// A plan step whose plan a person approves at `approve-plan` before the implement step.
fn planned(approves_plan: &str) -> String {
    let plan = format!(
        r#"start = "plan"

[[steps]]
id = "plan"
decides = "model"
agent = "implementer"
prompt = "Plan the issue."
effect = "reversible"
next = {{ passed = "approve-plan", failed = "stop" }}

[[steps]]
id = "approve-plan"
decides = "human"
effect = "none"
options = ["approved", "rejected"]
{approves_plan}
next = {{ approved = "implement", rejected = "stop" }}
rationale = "A person reads the plan first""#
    );
    plan + &WORKFLOW.replace("start = \"implement\"\n", "")
}

/// `planned` with its approved option leading to `open-pr`, the irreversible step, and its other
/// option to `implement`, so every step stays reachable.
fn planned_to_open_pr(open_pr: &str) -> String {
    planned("approves_plan = \"approved\"")
        .replace(
            "next = { approved = \"implement\", rejected = \"stop\" }",
            "next = { approved = \"open-pr\", rejected = \"implement\" }",
        )
        .replace("effect = \"irreversible\"", open_pr)
}

#[test]
fn approves_plan_names_an_option_of_a_plans_approval_that_leads_to_no_unguarded_irreversible_step()
{
    let carried = check(&factory(
        "approves-plan",
        &with(
            "workflows/implement.toml",
            &planned("approves_plan = \"approved\""),
        ),
    ));
    assert_eq!((carried.stderr.as_str(), carried.code), ("", 0));
    // An irreversible step with its own reason to run alone may follow: the carried approval is
    // not its approval.
    let autonomous =
        planned_to_open_pr("effect = \"irreversible\"\nautonomous = \"draft PRs only\"");
    let carried = check(&factory(
        "approves-plan-autonomous",
        &with("workflows/implement.toml", &autonomous),
    ));
    assert_eq!((carried.stderr.as_str(), carried.code), ("", 0));

    for (at, (step, workflow, refused)) in [
        (
            "approve-plan",
            planned("approves_plan = \"merged\""),
            "`approves_plan` is `merged`, but it is not one of the step's `options`",
        ),
        (
            "approve-pr",
            planned("").replace(
                "approves = [\"open-pr\"]",
                "approves = [\"open-pr\"]\napproves_plan = \"open\"",
            ),
            "`approves_plan` is `open`, but the step approves an irreversible step",
        ),
        (
            "approve-plan",
            planned_to_open_pr("effect = \"irreversible\""),
            "`approves_plan` is `approved`, but it leads to `open-pr`, which is irreversible and not `autonomous`",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let outcome = check(&factory(
            &format!("approves-plan-{at}"),
            &with("workflows/implement.toml", &workflow),
        ));
        assert_eq!(outcome.code, 1, "{}", outcome.stderr);
        assert!(
            outcome
                .stderr
                .contains(&format!("step `{step}`: {refused}")),
            "{}",
            outcome.stderr
        );
    }
}
