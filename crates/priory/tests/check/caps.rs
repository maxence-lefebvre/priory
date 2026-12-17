use super::*;

#[test]
fn usage_cap_passes_without_prices_and_a_bad_window_ceiling_or_max_age_is_refused() {
    let caps = |cap: &str| format!("name = \"demo\"\n\n[caps.usage.seven_day]\n{cap}");
    let good = caps(
        "ceiling = 40\nmax_age = \"10m\"\nwhen = { days = [\"mon\", \"tue\"], hours = \"08:00-18:00\" }\n",
    );
    let ok = check(&factory("usage-cap-ok", &with("factory.toml", &good)));
    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));

    for (name, text, error) in [
        (
            "usage-cap-window",
            "name = \"demo\"\n\n[caps.usage.monthly]\nceiling = 40\n".to_owned(),
            "unknown variant `monthly`, expected `five_hour` or `seven_day`",
        ),
        (
            "usage-cap-ceiling",
            caps("ceiling = 120\n"),
            "120 is not a usage ceiling: give a percent from 1 to 100",
        ),
        (
            "usage-cap-age",
            caps("ceiling = 40\nmax_age = \"30s\"\n"),
            "`max_age` is below 1m",
        ),
    ] {
        let refused = check(&factory(name, &with("factory.toml", &text)));
        assert_eq!(refused.code, 1, "{name}");
        assert!(refused.stderr.contains(error), "{name}: {}", refused.stderr);
    }

    let codex = "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\n+++\n";
    let mut files = with("factory.toml", &good);
    files.retain(|(path, _)| *path != "agents/implementer/agent.md");
    files.push(("agents/implementer/agent.md", codex));
    let warned = check(&factory("usage-cap-codex", &files));
    assert_eq!(
        (warned.code, warned.stderr.as_str()),
        (
            0,
            "warning: factory.toml:3: `[caps.usage]` holds no run: the factory has no Claude Code agent, whose plan it reads\n"
        )
    );
}

#[test]
fn usage_cap_with_a_weekday_ceiling_passes_and_a_bad_day_or_field_is_refused() {
    let caps = |cap: &str| format!("name = \"demo\"\n\n[caps.usage.seven_day]\n{cap}");
    let good = caps(concat!(
        "ceiling = { tue = 20, wed = 40, thu = 60, fri = 80, mon = 97 }\n",
        "day_starts = \"06:00\"\nstale = \"start\"\nmax_age = \"30m\"\n",
        "source = { file = \"~/.cache/over9k/usage/claude.json\", used = \".seven_day.used_percentage\", at = \".at\" }\n",
    ));
    let ok = check(&factory("usage-weekdays-ok", &with("factory.toml", &good)));
    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));

    for (name, text, error) in [
        (
            "usage-weekdays-day",
            caps("ceiling = { tues = 20 }\n"),
            "\"tues\" is not a day: use mon, tue, wed, thu, fri, sat or sun",
        ),
        (
            "usage-weekdays-field",
            caps(
                "ceiling = 40\nsource = { file = \"/u.json\", used = \"seven_day\", at = \".at\" }\n",
            ),
            "\"seven_day\" is not a field",
        ),
    ] {
        let refused = check(&factory(name, &with("factory.toml", &text)));
        assert_eq!(refused.code, 1, "{name}");
        assert!(refused.stderr.contains(error), "{name}: {}", refused.stderr);
    }
}

#[test]
fn spend_caps_pass_and_a_cap_not_above_zero_or_a_malformed_lane_is_refused() {
    let good = "name = \"demo\"\n\n[caps]\ntask = 5.0\nday = 50\n\n[caps.lanes.\"core/intake\"]\nweek = 100.0\n";
    let trigger = format!("{TRIGGER}caps = {{ task = 2.5, day = 10 }}\n");
    let mut files = with("factory.toml", good);
    files.retain(|(path, _)| *path != "triggers/agent-label.toml");
    files.push(("triggers/agent-label.toml", &trigger));
    files.push(("prices.toml", PRICES));
    let ok = check(&factory("caps-ok", &files));
    let bad = "name = \"demo\"\n\n[caps]\ntask = 0\n\n[caps.lanes.intake]\nday = 1.0\n";
    let refused = check(&factory("caps-bad", &with("factory.toml", bad)));
    let negative = format!("{TRIGGER}caps = {{ week = -3.0 }}\n");
    let mut files = valid();
    files.retain(|(path, _)| *path != "triggers/agent-label.toml");
    files.push(("triggers/agent-label.toml", &negative));
    let trigger_refused = check(&factory("caps-trigger-bad", &files));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(refused.code, 1);
    assert!(
        refused
            .stderr
            .contains("0 is not a spend cap: give dollars above zero"),
        "{}",
        refused.stderr
    );
    assert_eq!(trigger_refused.code, 1);
    assert!(
        trigger_refused
            .stderr
            .contains("-3 is not a spend cap: give dollars above zero"),
        "{}",
        trigger_refused.stderr
    );
    let lane = "name = \"demo\"\n\n[caps.lanes.intake]\nday = 1.0\n";
    let mut files = with("factory.toml", lane);
    files.push(("prices.toml", PRICES));
    let lane = check(&factory("caps-lane-bad", &files));
    assert_eq!(lane.code, 1);
    assert_eq!(
        lane.stderr,
        "factory.toml:3: `[caps.lanes]` `intake` is not a lane such as `team/theme`\n"
    );
}

/// The valid factory with `[pre]` table `pre` on its trigger, and an executable `scripts/pre`.
fn with_pre(name: &str, pre: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let trigger = format!("{TRIGGER}\n[pre]\n{pre}");
    let mut files = with("triggers/agent-label.toml", &trigger);
    files.push(("scripts/pre", "#!/bin/sh\nexit 0\n"));
    files.push(("scripts/plain", "#!/bin/sh\nexit 0\n"));
    let dir = factory(name, &files);
    fs::set_permissions(dir.join("scripts/pre"), fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

#[test]
fn a_pre_script_inside_the_factory_with_a_short_timeout_passes() {
    let outcome = check(&with_pre(
        "pre-valid",
        "argv = [\"scripts/pre\", \"--min-level\", \"error\"]\ntimeout = \"60s\"\nenv = [\"AMPLITUDE_READ_TOKEN\"]\non_error = \"drop\"\n",
    ));

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn check_refuses_a_pre_script_outside_the_factory_or_not_executable_and_a_long_timeout() {
    let cases = [
        (
            "pre-outside",
            "argv = [\"../outside\"]\n",
            "triggers/agent-label.toml:9: `[pre] argv`: ../outside leaves the factory folder\n",
        ),
        (
            "pre-absolute",
            "argv = [\"/bin/true\"]\n",
            "triggers/agent-label.toml:9: `[pre] argv`: /bin/true leaves the factory folder\n",
        ),
        (
            "pre-plain",
            "argv = [\"scripts/plain\"]\n",
            "triggers/agent-label.toml:9: `[pre] argv`: scripts/plain is not executable: chmod +x it\n",
        ),
        (
            "pre-missing",
            "argv = [\"scripts/missing\"]\n",
            "triggers/agent-label.toml:9: `[pre] argv`: scripts/missing is not a file in the factory folder\n",
        ),
        (
            "pre-slow",
            "argv = [\"scripts/pre\"]\ntimeout = \"2m\"\n",
            "triggers/agent-label.toml:9: `[pre] timeout` is 120s: a pre script runs at most 60s\n",
        ),
        (
            "pre-env",
            "argv = [\"scripts/pre\"]\nenv = [\"NOT-A-NAME\"]\n",
            "triggers/agent-label.toml:9: `[pre] env`: `NOT-A-NAME` is not a variable name\n",
        ),
    ];
    for (name, pre, expected) in cases {
        let outcome = check(&with_pre(name, pre));

        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (1, expected),
            "{name}"
        );
    }
}

#[test]
fn check_refuses_an_unknown_pre_on_error_with_its_line() {
    let outcome = check(&with_pre(
        "pre-on-error",
        "argv = [\"scripts/pre\"]\non_error = \"retry\"\n",
    ));

    assert_eq!(
        (outcome.code, outcome.stderr.as_str()),
        (
            1,
            "triggers/agent-label.toml:11:12: unknown variant `retry`, expected `pass` or `drop`\n"
        )
    );
}

#[test]
fn check_passes_a_pre_script_on_the_cli_trigger_and_refuses_a_long_timeout_there() {
    use std::os::unix::fs::PermissionsExt;
    let cli = |pre: &str| {
        format!("source = \"cli\"\nrepo = \"owner/repo\"\nworkflow = \"implement\"\n\n[pre]\n{pre}")
    };
    for (name, pre, expected) in [
        ("pre-cli", "argv = [\"scripts/pre\"]\n", (0, "")),
        (
            "pre-cli-slow",
            "argv = [\"scripts/pre\"]\ntimeout = \"2m\"\n",
            (
                1,
                "triggers/cli.toml:5: `[pre] timeout` is 120s: a pre script runs at most 60s\n",
            ),
        ),
    ] {
        let text = cli(pre);
        let mut files = with("triggers/cli.toml", &text);
        files.push(("scripts/pre", "#!/bin/sh\nexit 1\n"));
        let dir = factory(name, &files);
        fs::set_permissions(dir.join("scripts/pre"), fs::Permissions::from_mode(0o755)).unwrap();

        let outcome = check(&dir);

        assert_eq!((outcome.code, outcome.stderr.as_str()), expected, "{name}");
    }
}

#[test]
fn a_symlink_out_of_the_factory_is_refused_as_a_pre_script() {
    let dir = with_pre("pre-symlink", "argv = [\"scripts/link\"]\n");
    std::os::unix::fs::symlink("/bin/true", dir.join("scripts/link")).unwrap();

    let outcome = check(&dir);

    assert_eq!(
        (outcome.code, outcome.stderr.as_str()),
        (
            1,
            "triggers/agent-label.toml:9: `[pre] argv`: scripts/link leaves the factory folder\n"
        )
    );
}

#[test]
fn a_budget_needs_a_price_table_and_an_amount_above_zero_on_either_harness() {
    let budgeted = WORKFLOW.replace(
        "prompt = \"Implement the issue.\"",
        "prompt = \"Implement the issue.\"\nbudget = \"1.00\"",
    );
    let prices =
        "[claude-sonnet-5-5]\ninput = 2.0\noutput = 10.0\ncache_read = 0.1\ncache_write = 2.5\n";
    let mut files = with("workflows/implement.toml", &budgeted);
    files.push(("prices.toml", prices));
    assert_eq!(check(&factory("budget", &files)).stderr, "");

    let unpriced = check(&factory(
        "budget-unpriced",
        &with("workflows/implement.toml", &budgeted),
    ));
    assert_eq!(unpriced.code, 1);
    assert_eq!(
        unpriced.stderr,
        "workflows/implement.toml:4: step `implement`: `budget` needs prices.toml, which turns the step's tokens into dollars\n"
    );

    let negative = budgeted.replace("\"1.00\"", "\"-1\"");
    let mut files = with("workflows/implement.toml", &negative);
    files.push(("prices.toml", prices));
    let refused = check(&factory("budget-negative", &files));
    assert_eq!(refused.code, 1);
    assert_eq!(
        refused.stderr,
        "workflows/implement.toml:4: step `implement`: `budget` \"-1\" is not an amount of dollars above zero, such as \"1.00\"\n"
    );

    let codex =
        "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\n+++\nMake the change.\n";
    let mut files = with("workflows/implement.toml", &budgeted);
    files.retain(|(path, _)| *path != "agents/implementer/agent.md");
    files.push(("agents/implementer/agent.md", codex));
    files.push(("prices.toml", prices));
    let codex = check(&factory("budget-codex", &files));
    assert_eq!((codex.code, codex.stderr.as_str()), (0, ""));
}

#[test]
fn an_open_memories_pr_step_takes_a_memories_repository_in_place_of_a_kit() {
    let mut files: Vec<_> = valid()
        .into_iter()
        .filter(|(file, _)| *file != "factory.toml")
        .collect();
    files.push(("workflows/memories.toml", MEMORIES_WORKFLOW));
    files.push((
        "factory.toml",
        "name = \"demo\"\n\n[memories]\nrepo = \"git@github.com:owner/scriptorium.git\"\n",
    ));

    let outcome = check(&factory("memories-pr-scriptorium", &files));

    assert_eq!(outcome.code, 0, "{}", outcome.stderr);
}

/// A `[decisions.triage]` table with `extra` keys, and labeled cases with `nothing` thanks.
fn decisions(name: &str, extra: &str, nothing: usize) -> Outcome {
    let toml = format!(
        "name = \"demo\"\n\n[decisions.triage]\nrun = \"python3 jev.py\"\nevaluation = \"triage.eval.toml\"\n{extra}"
    );
    let mut cases = String::new();
    for (label, count) in [
        ("nothing-to-do", nothing),
        ("trivial", 3),
        ("persons-call", 3),
    ] {
        for n in 0..count {
            cases.push_str(&format!(
                "[[cases]]\nname = \"{label}-{n}\"\nbody = \"b\"\nlabel = \"{label}\"\n"
            ));
        }
    }
    let mut files = with("factory.toml", &toml);
    files.push(("triage.eval.toml", Box::leak(cases.into_boxed_str())));
    check(&factory(name, &files))
}

#[test]
fn a_decision_model_with_its_key_named_and_ten_cases_passes() {
    let outcome = decisions("decisions-ok", "key_env = \"TYPESAFE_API_KEY\"\n", 4);

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn a_decision_model_refuses_a_pasted_key_bad_shares_a_long_timeout_and_too_few_cases() {
    let extra = "key_env = \"sk-live-123\"\nagreement = 0.3\nthreshold = 1.5\ntimeout = \"60s\"\n";

    let outcome = decisions("decisions-bad", extra, 2);

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "factory.toml:3: `[decisions.triage] key_env` names the environment variable that holds \
         the model's key, such as TYPESAFE_API_KEY, never the key itself\n\
         factory.toml:3: `[decisions.triage] agreement` is 0.3: give a share from 0.5 to 1, such as 0.9\n\
         factory.toml:3: `[decisions.triage] threshold` is 1.5: give a share from 0.5 to 1, such as 0.9\n\
         factory.toml:3: `[decisions.triage] timeout` is 60s: give at most 30s\n\
         factory.toml:3: `[decisions.triage] evaluation` triage.eval.toml: triage needs at least 10 \
         labeled cases, 3 of each class: this file has 8 (3 trivial, 2 nothing-to-do, 3 persons-call)\n"
    );
}

#[test]
fn the_asks_point_refuses_a_bad_threshold_and_a_recommendation_that_is_no_option() {
    let toml = "name = \"demo\"\n\n[decisions.asks]\nrun = \"decision\"\nkey_env = \"TYPESAFE_API_KEY\"\nevaluation = \"asks.eval.toml\"\nthreshold = 0.3\n";
    let case = "[[cases]]\nname = \"one\"\nquestion = \"q\"\noptions = [\"a\", \"b\"]\nrecommendation = \"c\"\npicked = true\n";

    let outcome = check(&factory(
        "decisions-asks-bad",
        &[("factory.toml", toml), ("asks.eval.toml", case)],
    ));

    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        "factory.toml:3: `[decisions.asks] threshold` is 0.3: give a share from 0.5 to 1, such as 0.9\n\
         factory.toml:3: `[decisions.asks] evaluation` asks.eval.toml: one recommends `c`, not one \
         of its options\n"
    );
}

#[test]
fn a_trigger_naming_the_intake_point_needs_its_table_and_ten_labeled_cases() {
    let trigger = format!("{TRIGGER}decision = \"intake\"\n");
    let missing = check(&factory(
        "intake-missing",
        &with("triggers/agent-label.toml", &trigger),
    ));
    let toml = "name = \"demo\"\n\n[decisions.intake]\nrun = \"decision\"\nkey_env = \"TYPESAFE_API_KEY\"\nevaluation = \"intake.eval.toml\"\n";
    let mut files = with("triggers/agent-label.toml", &trigger);
    files.push(("factory.toml", toml));
    files.push((
        "intake.eval.toml",
        "[[cases]]\nname = \"one\"\nkind = \"sentry.issue.created\"\ntitle = \"t\"\nnoise = true\n",
    ));
    let short = check(&factory("intake-short", &files));

    assert_eq!(missing.code, 1);
    assert!(
        missing.stderr.ends_with(
            "`decision = \"intake\"` needs a `[decisions.intake]` table in factory.toml\n"
        ),
        "{}",
        missing.stderr
    );
    assert_eq!(
        short.stderr,
        "factory.toml:3: `[decisions.intake] evaluation` intake.eval.toml: intake needs at least \
         10 labeled cases, 3 of them noise and 3 not: this file has 1 (1 noise, 0 not)\n"
    );
}

#[test]
fn the_cli_trigger_refuses_the_intake_point() {
    let toml = "name = \"demo\"\n\n[decisions.intake]\nrun = \"decision\"\nkey_env = \"TYPESAFE_API_KEY\"\nevaluation = \"intake.eval.toml\"\n";
    let mut files = with(
        "triggers/cli.toml",
        "source = \"cli\"\nworkflow = \"implement\"\ndecision = \"intake\"\n",
    );
    files.push(("factory.toml", toml));

    let outcome = check(&factory("intake-cli", &files));

    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.contains(
            "triggers/cli.toml:3: a person types each `priory request`, so the `cli` trigger \
             takes no `decision`\n"
        ),
        "{}",
        outcome.stderr
    );
}

#[test]
fn a_debate_step_with_two_priced_agents_passes_and_explain_prints_its_worst_case() {
    let dir = debate_factory("debate-valid", TWO, READ);
    let outcome = check(&dir);
    assert_eq!(outcome.stderr, "");
    assert_eq!(outcome.code, 0);

    let explained = harness::priory()
        .args(["check", "--explain"])
        .arg(&dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8(explained.stdout).unwrap();
    assert!(
        stdout.ends_with(
            "workflow\tstep\tdebate\nimplement\tdebate\t2 agents, up to 8 turns, cap $3.00\n"
        ),
        "{stdout}"
    );
}

#[test]
fn explain_notes_a_debate_whose_agents_share_a_harness_and_a_model() {
    let dir = debate_factory("debate-same", TWO, READ);
    fs::write(dir.join("agents/skeptic/agent.md"), DEBATER).unwrap();
    let explained = harness::priory()
        .args(["check", "--explain"])
        .arg(&dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8(explained.stdout).unwrap();
    assert!(
        stdout.contains("cap $3.00; both agents run claude-code with model m1, so the debate mostly agrees with itself\n"),
        "{stdout}"
    );
}

/// The one problem `priory check` reports for the debate step, on its line.
fn debate_problem(name: &str, debate: &str, extra: &str) -> String {
    let outcome = check(&debate_factory(name, debate, extra));
    assert_eq!(outcome.code, 1, "{}", outcome.stdout);
    outcome.stderr
}

fn at_debate(message: &str) -> String {
    format!("workflows/implement.toml:3: step `debate`: {message}\n")
}

#[test]
fn a_debate_needs_two_different_agents_and_one_to_five_rounds() {
    assert_eq!(
        debate_problem(
            "debate-one",
            r#"{ agents = ["architect"], rounds = 3, cap = "$3.00" }"#,
            READ
        ),
        at_debate("a debate needs exactly two agents, in speaking order, not 1")
    );
    assert_eq!(
        debate_problem(
            "debate-twice",
            r#"{ agents = ["architect", "architect"], rounds = 3, cap = "$3.00" }"#,
            READ
        ),
        at_debate("a debate's two agents must differ: `architect` is named twice")
    );
    assert_eq!(
        debate_problem(
            "debate-rounds",
            r#"{ agents = ["architect", "skeptic"], rounds = 6, cap = "$3.00" }"#,
            READ
        ),
        at_debate("`rounds` is 6; a debate takes 1 to 5 rounds")
    );
}

#[test]
fn debate_roles_name_the_debates_agents_with_one_line_each() {
    let dir = debate_factory(
        "debate-roles",
        r#"{ agents = ["architect", "skeptic"], rounds = 3, cap = "$3.00", roles = { architect = "propose", skeptic = "attack" } }"#,
        READ,
    );
    let outcome = check(&dir);
    assert_eq!(outcome.stderr, "");
    assert_eq!(outcome.code, 0);
    assert_eq!(
        debate_problem(
            "debate-roles-third",
            r#"{ agents = ["architect", "skeptic"], rounds = 3, cap = "$3.00", roles = { judge = "decide" } }"#,
            READ
        ),
        at_debate("`roles` names `judge`, which is not one of the debate's agents")
    );
    assert_eq!(
        debate_problem(
            "debate-roles-blank",
            r#"{ agents = ["architect", "skeptic"], rounds = 3, cap = "$3.00", roles = { skeptic = " " } }"#,
            READ
        ),
        at_debate("agent `skeptic`'s role must be one line of text, not \" \"")
    );
}

#[test]
fn a_debate_step_changes_nothing_and_needs_a_timeout() {
    assert_eq!(
        debate_problem(
            "debate-reversible",
            TWO,
            "effect = \"reversible\"\ntimeout = \"15m\"\n"
        ),
        at_debate(
            "a debate step's effect is `none` or `read`, not `reversible`: debaters judge and change nothing"
        )
    );
    assert_eq!(
        debate_problem(
            "debate-approves",
            TWO,
            "effect = \"read\"\ntimeout = \"15m\"\napproves = [\"debate\"]\n"
        ),
        at_debate("only a human step has `approves`")
            + &at_debate("approves `debate`, which is not an irreversible step")
    );
    assert_eq!(
        debate_problem("debate-timeout", TWO, "effect = \"read\"\n"),
        at_debate("a debate step needs a `timeout`: its cap cannot bound one turn")
    );
    assert_eq!(
        debate_problem(
            "debate-agent",
            TWO,
            "effect = \"read\"\ntimeout = \"15m\"\nagent = \"architect\"\n"
        ),
        at_debate("a debate step has no `agent`: its `debate` names both")
    );
}

#[test]
fn a_debates_cap_needs_a_price_for_each_agents_model() {
    let dir = debate_factory("debate-unpriced", TWO, READ);
    fs::write(
        dir.join("prices.toml"),
        "[m1]\ninput = 1.0\noutput = 2.0\ncache_read = 0.1\ncache_write = 1.25\n",
    )
    .unwrap();
    let outcome = check(&dir);
    assert_eq!(outcome.code, 1);
    assert_eq!(
        outcome.stderr,
        at_debate(
            "agent `skeptic`'s model `m2` has no price in prices.toml, so the debate's cap cannot count it"
        )
    );
}

#[test]
fn a_debate_needs_a_cap() {
    let outcome = check(&debate_factory(
        "debate-no-cap",
        r#"{ agents = ["architect", "skeptic"], rounds = 3 }"#,
        READ,
    ));
    assert_eq!(outcome.code, 1);
    assert!(
        outcome.stderr.contains("missing field `cap`"),
        "{}",
        outcome.stderr
    );
}

const PRICES: &str =
    "[claude-sonnet-5-5]\ninput = 2.0\noutput = 10.0\ncache_read = 0.1\ncache_write = 2.5\n";

#[test]
fn a_spend_cap_needs_a_price_table() {
    let capped = format!("{FACTORY}\n\n[caps]\ntask = 5.0\nday = 50.0\n");
    let refused = check(&factory("caps-unpriced", &with("factory.toml", &capped)));
    assert_eq!(
        (refused.code, refused.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[caps]` needs prices.toml, which turns the steps' tokens into dollars\n"
        )
    );

    let trigger = format!("{TRIGGER}caps = {{ day = 10.0 }}\n");
    let refused = check(&factory(
        "caps-trigger-unpriced",
        &with("triggers/agent-label.toml", &trigger),
    ));
    assert_eq!(
        (refused.code, refused.stderr.as_str()),
        (
            1,
            "triggers/agent-label.toml:8: `caps` needs prices.toml, which turns the steps' tokens into dollars\n"
        )
    );

    let lane = format!("{FACTORY}\n\n[caps.lanes.\"core/intake\"]\nday = 10.0\n");
    let refused = check(&factory("caps-lane-unpriced", &with("factory.toml", &lane)));
    assert_eq!(refused.code, 1, "{}", refused.stderr);

    let mut files = with("factory.toml", &capped);
    files.push(("prices.toml", PRICES));
    let priced = check(&factory("caps-priced", &files));
    assert_eq!((priced.code, priced.stderr.as_str()), (0, ""));
}

#[test]
fn a_spend_cap_warns_for_an_agent_whose_model_has_no_price_on_either_harness() {
    let capped = format!("{FACTORY}\n\n[caps]\nday = 50.0\n");
    let unpriced = AGENT.replace("session = ", "model = \"claude-opus-5-5\"\nsession = ");
    let mut files = with("factory.toml", &capped);
    files.retain(|(path, _)| *path != "agents/implementer/agent.md");
    files.push(("agents/implementer/agent.md", &unpriced));
    files.push(("prices.toml", PRICES));
    let warned = check(&factory("caps-model-unpriced", &files));
    assert_eq!(
        (warned.code, warned.stderr.as_str()),
        (
            0,
            "warning: agents/implementer/agent.md:4: the spend caps count nothing for agent `implementer`: prices.toml has no price for its model `claude-opus-5-5`\n"
        )
    );

    let alias = AGENT.replace("session = ", "model = \"sonnet\"\nsession = ");
    let mut files = with("factory.toml", &capped);
    files.retain(|(path, _)| *path != "agents/implementer/agent.md");
    files.push(("agents/implementer/agent.md", &alias));
    files.push(("prices.toml", PRICES));
    let quiet = check(&factory("caps-model-alias", &files));
    assert_eq!((quiet.code, quiet.stderr.as_str()), (0, ""));

    let codex =
        "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\n+++\nMake the change.\n";
    let mut files = with("factory.toml", &capped);
    files.retain(|(path, _)| *path != "agents/implementer/agent.md");
    files.push(("agents/implementer/agent.md", codex));
    files.push(("prices.toml", PRICES));
    let quiet = check(&factory("caps-codex", &files));
    assert_eq!((quiet.code, quiet.stderr.as_str()), (0, ""));

    // Codex names the model it was given, so a Claude alias is no exception there.
    for (name, model) in [
        ("caps-codex-unpriced", "gpt-6-astra"),
        ("caps-codex-alias", "sonnet"),
    ] {
        let agent = format!(
            "+++\ndescription = \"Implements one task.\"\nharness = \"codex\"\nmodel = \"{model}\"\n+++\nMake the change.\n"
        );
        let mut files = with("factory.toml", &capped);
        files.retain(|(path, _)| *path != "agents/implementer/agent.md");
        files.push(("agents/implementer/agent.md", &agent));
        files.push(("prices.toml", PRICES));
        let warned = check(&factory(name, &files));
        assert_eq!(
            (warned.code, warned.stderr),
            (
                0,
                format!(
                    "warning: agents/implementer/agent.md:4: the spend caps count nothing for agent `implementer`: prices.toml has no price for its model `{model}`\n"
                )
            ),
            "{name}"
        );
    }
}

/// `WORKFLOW` with `record = <path>` on its model step.
fn recording(path: &str) -> String {
    WORKFLOW.replace(
        "prompt = \"Implement the issue.\"\n",
        &format!("prompt = \"Implement the issue.\"\nrecord = {path:?}\n"),
    )
}

#[test]
fn a_record_command_is_an_executable_file_inside_the_factory_folder() {
    use std::os::unix::fs::PermissionsExt;
    let outside = recording("../record");
    let mut files = with("workflows/implement.toml", &outside);
    files.push(("bin/record", "#!/bin/sh\nexit 0\n"));
    let dir = factory("record-outside", &files);
    fs::write(dir.join("../record"), "#!/bin/sh\nexit 0\n").unwrap();
    let leaves = check(&dir);
    let inside = recording("bin/record");
    let mut files = with("workflows/implement.toml", &inside);
    files.push(("bin/record", "#!/bin/sh\nexit 0\n"));
    let dir = factory("record-inside", &files);
    std::os::unix::fs::symlink(dir.join("../record"), dir.join("bin/linked")).unwrap();
    let plain = check(&dir);
    fs::set_permissions(dir.join("bin/record"), fs::Permissions::from_mode(0o755)).unwrap();
    let runnable = check(&dir);
    fs::write(
        dir.join("workflows/implement.toml"),
        recording("bin/linked"),
    )
    .unwrap();
    let linked = check(&dir);

    assert_eq!(leaves.code, 1);
    assert!(
        leaves
            .stderr
            .ends_with("step `implement`: `record`: ../record leads outside the factory folder\n"),
        "{}",
        leaves.stderr
    );
    assert!(
        plain
            .stderr
            .ends_with("step `implement`: `record`: bin/record is not executable: chmod +x it\n"),
        "{}",
        plain.stderr
    );
    assert_eq!((runnable.code, runnable.stderr.as_str()), (0, ""));
    assert!(
        linked
            .stderr
            .ends_with("step `implement`: `record`: bin/linked leads outside the factory folder\n"),
        "{}",
        linked.stderr
    );
}

#[test]
fn only_a_model_step_has_a_record_command() {
    let on_code = WORKFLOW.replace(
        "action = \"open-pr\"\n",
        "action = \"open-pr\"\nrecord = \"bin/record\"\n",
    );

    let refused = check(&factory(
        "record-code-step",
        &with("workflows/implement.toml", &on_code),
    ));

    assert_eq!(refused.code, 1);
    assert!(
        refused
            .stderr
            .contains("step `open-pr`: only a model step has a `record` command\n"),
        "{}",
        refused.stderr
    );
}

#[test]
fn the_servers_url_is_an_http_address() {
    let toml = |url: &str| format!("name = \"demo\"\n\n[serve]\nurl = {url:?}\n");
    let ok = check(&factory(
        "serve-url",
        &with("factory.toml", &toml("https://runner.example.ts.net:7390")),
    ));
    let bad = check(&factory(
        "serve-url-bad",
        &with("factory.toml", &toml("runner:7390")),
    ));

    assert_eq!((ok.code, ok.stderr.as_str()), (0, ""));
    assert_eq!(
        (bad.code, bad.stderr.as_str()),
        (
            1,
            "factory.toml:3: `[serve] url` \"runner:7390\" is not an address: write it as https://host:port\n"
        )
    );
}
