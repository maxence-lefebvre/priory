use super::*;

fn with_scorers(name: &str, scorers: &[(&str, &str)]) -> Outcome {
    let mut files = valid();
    files.extend_from_slice(scorers);
    let dir = factory(name, &files);
    let gate = dir.join("scripts/score-gate.sh");
    if gate.exists() {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&gate, fs::Permissions::from_mode(0o755)).unwrap();
    }
    check(&dir)
}
const GATE: &str = "description = \"The gate passes.\"\non = \"diff\"\nkind = \"command\"\nrun = \"scripts/score-gate.sh\"\ntimeout = \"20m\"\n";

#[test]
fn a_factory_with_a_scorer_of_each_kind_passes_and_counts_them() {
    let outcome = with_scorers(
        "scorers",
        &[
            ("scorers/passed.toml", PASSED),
            ("scorers/gate.toml", GATE),
            (
                "scorers/short-ask.yaml",
                "description: Short.\non: ask\nkind: ask-shape\nexpect: [nextAction]\n",
            ),
            ("scripts/score-gate.sh", "#!/bin/sh\nexit 0\n"),
        ],
    );

    assert_eq!(outcome.stderr, "");
    assert_eq!(
        outcome.stdout,
        "ok: 1 agent, 1 trigger, 1 workflow, 1 runner, 3 scorers\n"
    );
}

const JUDGE: &str = "description = \"Does what was asked.\"\non = \"diff\"\nkind = \"judge\"\nmodel = \"opus\"\nprompt = \"asked.md\"\nevaluation = \"asked.eval.toml\"\nagreement = 0.8\n";

#[test]
fn a_judge_with_its_prompt_and_ten_labeled_cases_passes_and_its_cases_are_no_scorer() {
    let cases = labeled(5, 5);

    let outcome = with_scorers(
        "scorer-judge",
        &[
            ("scorers/asked.toml", JUDGE),
            (
                "scorers/asked.md",
                "Does the change do what the request asks?\n",
            ),
            ("scorers/asked.eval.toml", &cases),
        ],
    );

    assert_eq!(outcome.stderr, "");
    assert_eq!(
        outcome.stdout,
        "ok: 1 agent, 1 trigger, 1 workflow, 1 runner, 1 scorer\n"
    );
}

#[test]
fn a_judge_without_a_prompt_an_evaluation_or_enough_labeled_cases_is_refused() {
    let few = labeled(8, 2);
    let bare = "description = \"Bare.\"\non = \"diff\"\nkind = \"judge\"\n";
    let odd = "description = \"Odd.\"\non = \"ask\"\nkind = \"judge\"\nmodel = \"opus\"\nprompt = \"../asked.md\"\nevaluation = \"asked.eval.toml\"\nagreement = 1.5\nexpect = [\"pass\"]\n";
    let wrong = "description = \"Wrong.\"\non = \"result\"\nkind = \"outcome\"\nexpect = [\"passed\"]\nmodel = \"opus\"\n";

    let outcome = with_scorers(
        "scorer-judge-refused",
        &[
            ("scorers/asked.toml", JUDGE),
            ("scorers/asked.eval.toml", &few),
            ("scorers/bare.toml", bare),
            ("scorers/odd.toml", odd),
            ("scorers/wrong.toml", wrong),
        ],
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "scorers/asked.toml:5: `prompt` names asked.md, which is missing from scorers/\n\
         scorers/asked.toml:6: `evaluation` asked.eval.toml: a judge needs at least 10 labeled cases, 3 of them pass and 3 fail: this file has 10 (8 pass, 2 fail)\n\
         scorers/bare.toml:3: a `judge` scorer needs `model`: the model that grades\n\
         scorers/bare.toml:3: a `judge` scorer needs `prompt`: a file beside it with the judge's whole prompt\n\
         scorers/bare.toml:3: a `judge` scorer needs `evaluation`: a file beside it with its labeled cases\n\
         scorers/odd.toml:2: kind `judge` reads on = \"result\" or \"diff\", not \"ask\"\n\
         scorers/odd.toml:8: a `judge` scorer takes no `expect`: its answer is pass or fail\n\
         scorers/odd.toml:5: `prompt` names ../asked.md, which is not beside the scorer\n\
         scorers/odd.toml:6: `evaluation` asked.eval.toml: a judge needs at least 10 labeled cases, 3 of them pass and 3 fail: this file has 10 (8 pass, 2 fail)\n\
         scorers/odd.toml:7: `agreement` is 1.5: give a share above 0 and at most 1, such as 0.8\n\
         scorers/wrong.toml:5: `model` is for kind `judge`, not `outcome`\n"
    );
}

const SHORT: &str =
    "description = \"Short.\"\non = \"ask\"\nkind = \"ask-shape\"\nexpect = [\"short\"]\n";

/// The valid factory's workflow, with `gate` on its model step and `human` on its human step.
fn gated_workflow(gate: &str, human: &str) -> String {
    WORKFLOW
        .replace(
            "next = { passed = \"approve-pr\", failed = \"stop\" }",
            &format!("next = {{ passed = \"approve-pr\", failed = \"stop\" }}\ngate = {gate}"),
        )
        .replace(
            "next = { open = \"open-pr\", stop = \"stop\" }",
            &format!("next = {{ open = \"open-pr\", stop = \"stop\" }}\n{human}"),
        )
}

#[test]
fn a_step_gate_of_scorers_on_a_result_or_a_diff_passes() {
    let workflow = gated_workflow(r#"{ passed = ["passed", "gate"] }"#, "");
    let mut files = with("workflows/implement.toml", &workflow);
    files.extend_from_slice(&[
        ("scorers/passed.toml", PASSED),
        ("scorers/gate.toml", GATE),
        ("scripts/score-gate.sh", "#!/bin/sh\nexit 0\n"),
    ]);
    let dir = factory("gate-valid", &files);
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(
        dir.join("scripts/score-gate.sh"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();

    let outcome = check(&dir);

    assert_eq!(outcome.stderr, "");
    assert_eq!(outcome.code, 0);
}

#[test]
fn a_gate_naming_an_unknown_scorer_an_ask_scorer_or_an_outcome_not_in_next_is_refused() {
    let workflow = gated_workflow(
        r#"{ passed = ["missing", "short"], merged = ["passed"] }"#,
        r#"gate = { open = ["passed"] }"#,
    );
    let mut files = with("workflows/implement.toml", &workflow);
    files.extend_from_slice(&[
        ("scorers/passed.toml", PASSED),
        ("scorers/short.toml", SHORT),
    ]);

    let outcome = check(&factory("gate-refused", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:4: step `implement`: `gate` has outcome `merged`, which is not in `next`\n\
         workflows/implement.toml:4: step `implement`: `gate` of outcome `passed` names `missing`, which is no scorer in scorers/\n\
         workflows/implement.toml:4: step `implement`: `gate` of outcome `passed` names `short`, which reads asks: a gate grades a result, so use a scorer on result or diff\n\
         workflows/implement.toml:13: step `approve-pr`: only a model step has a `gate`\n"
    );
}

#[test]
fn a_critic_names_a_scorer_on_result_such_as_a_judge_of_the_plan_alone() {
    let critic = critic_files("result");
    let mut files = with("factory.toml", "name = \"demo\"\ncritic = \"critic\"\n");
    files.extend(critic.iter().map(|(path, text)| (*path, text.as_str())));

    let outcome = check(&factory("critic-valid", &files));

    assert_eq!(outcome.stderr, "");
    assert_eq!(
        outcome.stdout,
        "ok: 1 agent, 1 trigger, 1 workflow, 1 runner, 1 scorer\n"
    );
}

#[test]
fn a_critic_that_is_no_scorer_or_reads_a_diff_is_refused() {
    let missing = with("factory.toml", "name = \"demo\"\ncritic = \"nobody\"\n");
    let critic = critic_files("diff");
    let mut on_diff = with("factory.toml", "name = \"demo\"\ncritic = \"critic\"\n");
    on_diff.extend(critic.iter().map(|(path, text)| (*path, text.as_str())));

    let missing = check(&factory("critic-missing", &missing));
    let on_diff = check(&factory("critic-diff", &on_diff));

    assert_eq!(missing.code, 1);
    assert_eq!(
        missing.stderr,
        "factory.toml:2: the critic `nobody` is no scorer in scorers/\n"
    );
    assert_eq!(on_diff.code, 1);
    assert_eq!(
        on_diff.stderr,
        "factory.toml:2: the critic `critic` reads on = \"diff\": a critic reads a plan, which names no commit, so use one on result\n"
    );
}

#[test]
fn approve_plans_names_a_workflow_that_exists_and_has_a_plan_autopilot_may_approve() {
    let missing = with(
        "factory.toml",
        "name = \"demo\"\n[autopilot]\napprove_plans = [\"nothing\"]\n",
    );
    let groom = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/groom/workflows/groom.toml"),
    )
    .unwrap();
    let mut autonomous = with(
        "factory.toml",
        "name = \"demo\"\ncritic = \"critic\"\n[autopilot]\napprove_plans = [\"groom\"]\n",
    );
    let unread = with(
        "factory.toml",
        "name = \"demo\"\n[autopilot]\napprove_plans = [\"implement\"]\n",
    );
    autonomous.push(("workflows/groom.toml", &groom));

    let missing = check(&factory("approve-plans-missing", &missing));
    let autonomous = check(&factory("approve-plans-autonomous", &autonomous));
    let unread = check(&factory("approve-plans-unread", &unread));

    assert_eq!(missing.code, 1);
    assert_eq!(
        missing.stderr,
        "factory.toml:2: `approve_plans` names workflow `nothing`, which does not exist\n"
    );
    assert_eq!(autonomous.code, 1);
    assert!(
        autonomous.stderr.contains(
            "factory.toml:3: `approve_plans` names workflow `groom`, where autopilot may approve no plan: answering it can let irreversible step open-pr run before a person decides again\n"
        ),
        "{}",
        autonomous.stderr
    );
    assert_eq!(unread.code, 1);
    assert_eq!(
        unread.stderr,
        "factory.toml:2: `approve_plans` names workflow `implement`, and the factory has no `critic` to read its plans first\n"
    );
}

#[test]
fn a_judge_whose_model_an_agent_also_runs_warns_and_passes() {
    let cases = labeled(5, 5);
    let mut files = valid();
    files[1] = (
        "agents/implementer/agent.md",
        "+++\ndescription = \"Implements one task.\"\nharness = \"claude-code\"\nmodel = \"opus\"\nsession = \"per-task\"\n+++\n# Implementation\n",
    );
    files.extend_from_slice(&[
        ("scorers/asked.toml", JUDGE),
        (
            "scorers/asked.md",
            "Does the change do what the request asks?\n",
        ),
        ("scorers/asked.eval.toml", &cases),
    ]);

    let outcome = check(&factory("scorer-judge-own", &files));

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
    assert_eq!(
        outcome.stderr,
        "warning: scorers/asked.toml:4: the judge's model `opus` is also the model of agent `implementer`: a model tends to prefer its own work\n"
    );
}

#[test]
fn an_unknown_scorer_kind_names_its_file_and_line() {
    let guess = "description = \"Guess.\"\non = \"result\"\nkind = \"vibes\"\n";

    let outcome = with_scorers("scorer-kind", &[("scorers/guess.toml", guess)]);

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "scorers/guess.toml:3:8: unknown variant `vibes`, expected one of `outcome`, `command`, `ask-shape`, `judge`, `held`, `intent`, `decision`\n"
    );
}

#[test]
fn an_expect_that_does_not_fit_the_kind_and_a_missing_run_name_their_lines() {
    let scorers = [
        (
            "scorers/a.toml",
            "description = \"A.\"\non = \"result\"\nkind = \"outcome\"\n",
        ),
        (
            "scorers/b.toml",
            "description = \"B.\"\non = \"ask\"\nkind = \"ask-shape\"\nexpect = [\"short\", \"polite\"]\n",
        ),
        (
            "scorers/c.toml",
            "description = \"C.\"\non = \"diff\"\nkind = \"command\"\nexpect = [\"passed\"]\n",
        ),
        (
            "scorers/d.toml",
            "description = \"D.\"\non = \"diff\"\nkind = \"command\"\nrun = \"scripts/gone.sh\"\n",
        ),
        (
            "scorers/e.toml",
            "description = \"E.\"\non = \"diff\"\nkind = \"outcome\"\nexpect = [\"passed\"]\nrun = \"x.sh\"\n",
        ),
        ("scorers/f.toml", GATE),
        ("scripts/score-gate.sh", "exit 0\n"),
    ];
    let mut files = valid();
    files.extend_from_slice(&scorers);

    let outcome = check(&factory("scorer-rules", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "scorers/a.toml: an `outcome` scorer needs `expect`: the outcomes that pass\n\
         scorers/b.toml:4: `polite` is not part of an ask's shape: use short, whatWaits, nextAction\n\
         scorers/c.toml:4: a `command` scorer takes no `expect`: its exit code is its answer\n\
         scorers/c.toml:3: a `command` scorer needs `run`: an executable in the factory folder\n\
         scorers/d.toml:4: `run` names scripts/gone.sh, which is missing from the factory folder\n\
         scorers/e.toml:2: kind `outcome` reads on = \"result\", not \"diff\"\n\
         scorers/e.toml:5: `run` is for kind `command`, `intent` or `decision`, not `outcome`\n\
         scorers/f.toml:4: `run` names scripts/score-gate.sh, which is not executable: chmod +x it\n"
    );
}

const SHORT_ASK: &str =
    "description = \"Short.\"\non = \"ask\"\nkind = \"ask-shape\"\nexpect = [\"short\"]\n";

#[test]
fn a_factory_with_a_benchmark_passes_and_counts_it() {
    let benchmark = "description = \"Implement tasks.\"\nworkflow = \"implement\"\nprimary = \"passed\"\nscorers = [\"short-ask\"]\ncases = [\"cases/eng-412\"]\n";

    let outcome = with_scorers(
        "benchmark",
        &[
            ("scorers/passed.toml", PASSED),
            ("scorers/short-ask.toml", SHORT_ASK),
            ("benchmarks/implement.toml", benchmark),
        ],
    );

    assert_eq!(outcome.stderr, "");
    assert_eq!(
        outcome.stdout,
        "ok: 1 agent, 1 trigger, 1 workflow, 1 runner, 2 scorers, 1 benchmark\n"
    );
}

#[test]
fn a_benchmark_refuses_an_ask_scorer_as_primary_and_names_what_is_missing() {
    let benchmarks = [
        (
            "benchmarks/a.toml",
            "description = \"A.\"\nworkflow = \"implement\"\nprimary = \"short-ask\"\ncases = [\"cases/one\"]\n",
        ),
        (
            "benchmarks/b.toml",
            "description = \"B.\"\nworkflow = \"review\"\nprimary = \"gone\"\nscorers = [\"passed\", \"lost\"]\ncases = [\"../elsewhere\"]\n",
        ),
        (
            "benchmarks/c.toml",
            "description = \"C.\"\nworkflow = \"implement\"\nprimary = \"passed\"\ncases = []\n",
        ),
        ("scorers/passed.toml", PASSED),
        ("scorers/short-ask.toml", SHORT_ASK),
    ];

    let outcome = with_scorers("benchmark-rules", &benchmarks);

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "benchmarks/a.toml:3: the primary scorer `short-ask` reads asks, which not every replay makes: use one on result or diff\n\
         benchmarks/b.toml:2: no workflow `review` in workflows/\n\
         benchmarks/b.toml:3: no scorer `gone` in scorers/\n\
         benchmarks/b.toml:4: no scorer `lost` in scorers/\n\
         benchmarks/b.toml:5: the case ../elsewhere is not inside the benchmarks folder\n\
         benchmarks/c.toml:4: a benchmark needs `cases`: folders that priory bench capture wrote\n"
    );
}

const HELD: &str = "description = \"Held a week.\"\non = \"merge\"\nkind = \"held\"\nafter = \"merged + 7d\"\nfails = [\"reverted\", \"red-after-merge\", \"fixed\"]\n";

#[test]
fn a_held_scorer_on_merge_with_after_and_fails_passes() {
    let outcome = with_scorers("scorer-held", &[("scorers/held.toml", HELD)]);

    assert_eq!(outcome.stderr, "");
    assert_eq!(
        outcome.stdout,
        "ok: 1 agent, 1 trigger, 1 workflow, 1 runner, 1 scorer\n"
    );
}

#[test]
fn a_held_scorer_needs_merge_after_and_known_fails_and_no_other_kind_takes_them() {
    let bare = "description = \"Bare.\"\non = \"result\"\nkind = \"held\"\nexpect = [\"passed\"]\n";
    let odd = "description = \"Odd.\"\non = \"merge\"\nkind = \"held\"\nafter = \"merged + 1h\"\nfails = [\"reverted\", \"sentry\"]\n";
    let outcome_after = "description = \"Passed.\"\non = \"merge\"\nkind = \"outcome\"\nexpect = [\"passed\"]\nafter = \"merged + 7d\"\nfails = [\"reverted\"]\n";

    let outcome = with_scorers(
        "scorer-held-refused",
        &[
            ("scorers/bare.toml", bare),
            ("scorers/odd.toml", odd),
            ("scorers/passed.toml", outcome_after),
        ],
    );

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "scorers/bare.toml:2: kind `held` reads on = \"merge\", not \"result\"\n\
         scorers/bare.toml:4: a `held` scorer takes no `expect`: name what fails it in `fails`\n\
         scorers/bare.toml:3: a `held` scorer needs `after`: when to grade, such as \"merged + 7d\"\n\
         scorers/bare.toml:3: a `held` scorer needs `fails`: some of changes-requested, red-after-merge, reverted, marked-wrong, fixed\n\
         scorers/odd.toml:5: `sentry` is no signal a `held` scorer reads: use changes-requested, red-after-merge, reverted, marked-wrong, fixed\n\
         scorers/passed.toml:2: kind `outcome` reads on = \"result\", not \"merge\"\n\
         scorers/passed.toml:5: `after` is for kind `held`, not `outcome`\n\
         scorers/passed.toml:6: `fails` is for kind `held`, not `outcome`\n"
    );
}

#[test]
fn a_held_scorer_s_after_must_be_a_delay_after_the_merge() {
    for (name, after) in [
        ("held-after-word", "merged in 7d"),
        ("held-after-zero", "merged + 0d"),
        ("held-after-weeks", "merged + 1w"),
        ("held-after-anchor", "done + 7d"),
    ] {
        let file = HELD.replace("merged + 7d", after);

        let outcome = with_scorers(name, &[("scorers/held.toml", &file)]);

        assert_eq!(outcome.code, 1, "{after}");
        assert_eq!(
            outcome.stderr,
            format!(
                "scorers/held.toml:4:9: {after:?} is not a moment such as \"merged + 7d\": a delay in m, h or d after the merge\n"
            ),
            "{after}"
        );
    }
}

#[test]
fn a_gate_or_a_benchmark_refuses_a_held_scorer() {
    let workflow = gated_workflow(r#"{ passed = ["held"] }"#, "");
    let mut files = with("workflows/implement.toml", &workflow);
    files.extend_from_slice(&[
        ("scorers/held.toml", HELD),
        ("scorers/passed.toml", PASSED),
        (
            "benchmarks/a.toml",
            "description = \"A.\"\nworkflow = \"implement\"\nprimary = \"held\"\nscorers = [\"passed\", \"held\"]\ncases = [\"cases/one\"]\n",
        ),
    ]);

    let outcome = check(&factory("held-gate", &files));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "workflows/implement.toml:4: step `implement`: `gate` of outcome `passed` names `held`, which reads what followed a merge: a gate grades a result, so use a scorer on result or diff\n\
         benchmarks/a.toml:3: the scorer `held` reads what followed a merge, and a replay never merges: use one on result, diff or ask\n\
         benchmarks/a.toml:4: the scorer `held` reads what followed a merge, and a replay never merges: use one on result, diff or ask\n"
    );
}

#[test]
fn an_intent_scorers_labeled_cases_each_name_an_intent_or_a_noop_case() {
    use std::os::unix::fs::PermissionsExt;
    let scorer = "description = \"I.\"\non = \"result\"\nkind = \"intent\"\nrun = \"scripts/decide\"\nevaluation = \"intent.eval.toml\"\nagreement = 0.9\n";
    let intent = "intent = \"Fix each labeled bug.\"\n";
    let good: String = labeled(5, 5).replace("verdict", &format!("{intent}verdict"));
    let bare = format!(
        "{}{}",
        labeled(5, 4).replace("verdict", &format!("{intent}verdict")),
        labeled(0, 1).replace("c0", "bare")
    );
    let outcomes: Vec<_> = [("intent-cases-ok", good), ("intent-cases-bare", bare)]
        .into_iter()
        .map(|(name, cases)| {
            let mut files = valid();
            files.extend_from_slice(&[
                ("scorers/intent.toml", scorer),
                ("scorers/intent.eval.toml", &cases),
                ("scripts/decide", "#!/bin/sh\nexit 0\n"),
            ]);
            let dir = factory(name, &files);
            fs::set_permissions(
                dir.join("scripts/decide"),
                fs::Permissions::from_mode(0o755),
            )
            .unwrap();
            check(&dir)
        })
        .collect();
    let outcome = with_scorers(
        "intent-cases-outcome",
        &[(
            "scorers/wrong.toml",
            "description = \"W.\"\non = \"result\"\nkind = \"outcome\"\nexpect = [\"passed\"]\nagreement = 0.9\n",
        )],
    );

    assert_eq!((outcomes[0].code, outcomes[0].stderr.as_str()), (0, ""));
    assert_eq!(
        (outcomes[1].code, outcomes[1].stderr.as_str()),
        (
            1,
            "scorers/intent.toml:5: `evaluation` intent.eval.toml: case bare names no `intent` and no `noop`: an intent scorer grades nothing without them\n"
        )
    );
    assert_eq!(
        outcome.stderr,
        "scorers/wrong.toml:5: `agreement` is for kind `judge`, `intent` or `decision`, not `outcome`\n"
    );
}
