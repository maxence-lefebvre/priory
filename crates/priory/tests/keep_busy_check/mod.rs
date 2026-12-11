//! `priory check` on `keep-busy.toml` and the triggers that fill its pools.

use super::*;

const POOL_TRIGGER: &str = r#"source = "linear.view"
view = "6b3c2f9a1d4e"
on = "issue.entered"
repo = "owner/repo"
workflow = "implement"
key = "issue.identifier"
pool = "backlog"
"#;

const KEEP_BUSY: &str = "depth = 1\n\n[[pools]]\nname = \"backlog\"\nband = \"later\"\n";

fn pooled(name: &str, trigger: &str, keep_busy: &str) -> Outcome {
    let mut files = valid();
    files.push(("triggers/backlog.toml", trigger));
    files.push(("keep-busy.toml", keep_busy));
    check(&factory(name, &files))
}

#[test]
fn a_pool_trigger_and_its_keep_busy_file_pass() {
    let outcome = pooled("pool-valid", POOL_TRIGGER, KEEP_BUSY);

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
    assert_eq!(
        outcome.stdout,
        "ok: 1 agent, 2 triggers, 1 workflow, 1 runner\n"
    );
}

#[test]
fn a_pool_check_refuses_each_rule_of_slice_one_with_its_line() {
    let cases = [
        (
            "pool-unknown",
            POOL_TRIGGER.replace("\"backlog\"", "\"errors\""),
            KEEP_BUSY.to_owned(),
            "triggers/backlog.toml:7: `pool` names `errors`, which is no pool of keep-busy.toml\n",
        ),
        (
            "pool-no-key",
            POOL_TRIGGER.replace("key = \"issue.identifier\"\n", ""),
            KEEP_BUSY.to_owned(),
            "triggers/backlog.toml:6: trigger `backlog` fills pool `backlog` and needs a `key`\n",
        ),
        (
            "pool-twice",
            POOL_TRIGGER.to_owned(),
            format!("{KEEP_BUSY}\n[[pools]]\nname = \"backlog\"\n"),
            "keep-busy.toml:3: two pools are named `backlog`\n",
        ),
        (
            "pool-band",
            POOL_TRIGGER.to_owned(),
            KEEP_BUSY.replace("\"later\"", "\"someday\""),
            "keep-busy.toml:3: pool `backlog` has band `someday`, which is not one of blocker, now, today, later\n",
        ),
        (
            "pool-depth",
            POOL_TRIGGER.to_owned(),
            KEEP_BUSY.replace("depth = 1", "depth = 0"),
            "keep-busy.toml:1:9: invalid value: integer `0`, expected a nonzero u32\n",
        ),
        (
            "pool-unknown-key",
            POOL_TRIGGER.to_owned(),
            format!("{KEEP_BUSY}size = 2\n"),
            "keep-busy.toml:6:1: unknown field `size`, expected one of `name`, `band`, `runner`, `weight`, `share`, `cooldown`, `settle`\n",
        ),
    ];
    for (name, trigger, keep_busy, refused) in cases {
        let outcome = pooled(name, &trigger, &keep_busy);

        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (1, refused),
            "{name}"
        );
    }
}

#[test]
fn a_pool_check_warns_of_a_pool_no_trigger_fills_and_of_a_staged_pool_trigger() {
    let unfilled = pooled(
        "pool-unfilled",
        POOL_TRIGGER,
        &format!("{KEEP_BUSY}\n[[pools]]\nname = \"errors\"\n"),
    );
    assert_eq!(
        (unfilled.code, unfilled.stderr.as_str()),
        (
            0,
            "warning: keep-busy.toml:3: no trigger fills pool `errors`: give a trigger `pool = \"errors\"`\n"
        )
    );

    let staged = pooled(
        "pool-staged",
        &format!("{POOL_TRIGGER}staged = true\n"),
        KEEP_BUSY,
    );
    assert_eq!(
        (staged.code, staged.stderr.as_str()),
        (
            0,
            "warning: triggers/backlog.toml:8: trigger `backlog` fills pool `backlog` with `staged = true`: its picked tasks stop before writing\n"
        )
    );
}

#[test]
fn a_pool_check_takes_a_shared_or_pinned_pool_and_refuses_an_unknown_runner_in_a_factory_of_two_runners()
 {
    let two = |name: &str, keep_busy: &str| {
        let mut files = valid();
        files.push(("runners/server.toml", RUNNER));
        files.push(("triggers/backlog.toml", POOL_TRIGGER));
        files.push(("keep-busy.toml", keep_busy));
        check(&factory(name, &files))
    };

    let shared = two("pool-shared", KEEP_BUSY);
    assert_eq!((shared.code, shared.stderr.as_str()), (0, ""));

    let unknown = two(
        "pool-unknown-runner",
        &format!("{KEEP_BUSY}runner = \"laptop\"\n"),
    );
    assert_eq!(
        (unknown.code, unknown.stderr.as_str()),
        (
            1,
            "keep-busy.toml:3: pool `backlog` names runner `laptop`, which has no file in runners/\n"
        )
    );

    let pinned = two("pool-pinned", &format!("{KEEP_BUSY}runner = \"server\"\n"));
    assert_eq!((pinned.code, pinned.stderr.as_str()), (0, ""));
}

#[test]
fn a_zone_table_with_a_prefix_and_each_zones_workflow_passes() {
    let zones = format!(
        "{KEEP_BUSY}\n[zones]\nprefix = \"agent:\"\n\n[zones.green]\nintervention = \"plan\"\nworkflow = \"implement\"\n\n[zones.yellow]\nworkflow = \"implement\"\n"
    );

    let outcome = pooled("zones-valid", POOL_TRIGGER, &zones);

    assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""));
}

#[test]
fn a_zone_check_refuses_each_rule_of_slice_two_with_its_line() {
    let cases = [
        (
            "zones-red",
            "[zones.red]\nintervention = \"plan\"\n",
            "keep-busy.toml:7:8: unknown field `red`, expected one of `from`, `prefix`, `field`, `green`, `yellow`\n",
        ),
        (
            "zones-blue",
            "[zones.blue]\n",
            "keep-busy.toml:7:8: unknown field `blue`, expected one of `from`, `prefix`, `field`, `green`, `yellow`\n",
        ),
        (
            "zones-intervention",
            "[zones.yellow]\nintervention = \"auto\"\n",
            "keep-busy.toml:8:16: unknown variant `auto`, expected `plan` or `hands-off`\n",
        ),
        (
            "zones-workflow",
            "[zones.yellow]\nworkflow = \"ship\"\n",
            "keep-busy.toml:7: `[zones.yellow]` names workflow `ship`, which does not exist\n",
        ),
        (
            "zones-no-field",
            "[zones]\nfrom = \"field\"\n",
            "keep-busy.toml:7: `[zones]` has `from = \"field\"` and needs `field`: the issue field that names the zone\n",
        ),
        (
            "zones-field-label",
            "[zones]\nfield = \"zone\"\n",
            "keep-busy.toml:7: `[zones]` has `field`, which needs `from = \"field\"`\n",
        ),
        (
            "zones-field-prefix",
            "[zones]\nfrom = \"field\"\nfield = \"zone\"\nprefix = \"zone:\"\n",
            "keep-busy.toml:7: `[zones]` has `from = \"field\"`, which takes no `prefix`\n",
        ),
        (
            "zones-trust",
            "[zones.green]\ntrust = \"maybe\"\n",
            "keep-busy.toml:8:9: unknown variant `maybe`, expected `person` or `any`\n",
        ),
        (
            "zones-yellow-trust",
            "[zones.yellow]\ntrust = \"any\"\n",
            "keep-busy.toml:8:1: unknown field `trust`, expected `intervention` or `workflow`\n",
        ),
        (
            "zones-no-lead",
            "[zones.green]\n",
            "keep-busy.toml:7: `[zones.green]` is `hands-off`, so trigger `backlog`, which fills pool `backlog`, needs a `lead`: the agent that answers asks in the person's place\n",
        ),
    ];
    for (name, zones, refused) in cases {
        let outcome = pooled(name, POOL_TRIGGER, &format!("{KEEP_BUSY}\n{zones}"));

        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (1, refused),
            "{name}"
        );
    }
}

#[test]
fn a_pool_check_refuses_a_cooldown_below_an_hour() {
    let refused = pooled(
        "pool-cooldown-short",
        POOL_TRIGGER,
        &format!("{KEEP_BUSY}cooldown = \"30m\"\n"),
    );
    assert_eq!(
        (refused.code, refused.stderr.as_str()),
        (
            1,
            "keep-busy.toml:6: pool `backlog` has a `cooldown` below 1h: a failing item would loop\n"
        )
    );

    // The second pool's `cooldown` line, not the first pool's.
    let second = pooled(
        "pool-cooldown-second",
        POOL_TRIGGER,
        &format!("{KEEP_BUSY}\n[[pools]]\nname = \"errors\"\ncooldown = \"10m\"\n"),
    );
    assert_eq!(
        (second.code, second.stderr.as_str()),
        (
            1,
            "keep-busy.toml:9: pool `errors` has a `cooldown` below 1h: a failing item would loop\n"
        )
    );

    for (name, cooldown) in [("pool-cooldown-hour", "1h"), ("pool-cooldown-week", "7d")] {
        let outcome = pooled(
            name,
            POOL_TRIGGER,
            &format!("{KEEP_BUSY}cooldown = \"{cooldown}\"\n"),
        );
        assert_eq!((outcome.code, outcome.stderr.as_str()), (0, ""), "{name}");
    }
}

#[test]
fn a_pool_check_takes_a_weight_from_1_to_10_on_any_pool_and_refuses_a_share_or_a_gap() {
    let errors = "\n[[pools]]\nname = \"errors\"\n";
    let taken = pooled(
        "pool-weight",
        POOL_TRIGGER,
        &format!("{KEEP_BUSY}weight = 10\n{errors}weight = 1\n"),
    );
    assert_eq!(
        (taken.code, taken.stderr.as_str()),
        (
            0,
            "warning: keep-busy.toml:3: no trigger fills pool `errors`: give a trigger `pool = \"errors\"`\n"
        )
    );

    let later = "\n[[pools]]\nname = \"later\"\n";
    let cases = [
        (
            "pool-share",
            format!("{KEEP_BUSY}{errors}share = 25\n"),
            "keep-busy.toml:9: pool `errors` has `share`, which `weight` replaced: give the weighted pools a relative `weight` each\n",
        ),
        (
            "pool-weight-zero",
            format!("{KEEP_BUSY}{errors}weight = 0\n"),
            "keep-busy.toml:9: pool `errors` has `weight = 0`: give a whole number from 1 to 10, or no weight to wait for the pools above it\n",
        ),
        (
            "pool-weight-eleven",
            format!("{KEEP_BUSY}weight = 1\n{errors}weight = 11\n"),
            "keep-busy.toml:10: pool `errors` has `weight = 11`: give a whole number from 1 to 10, or no weight to wait for the pools above it\n",
        ),
        (
            "pool-weight-gap",
            format!("{KEEP_BUSY}weight = 2\n{errors}{later}weight = 1\n"),
            "keep-busy.toml:9: pool `errors` has no `weight` but sits between weighted pools: give it a `weight`, or move it above or below them\n",
        ),
    ];
    for (name, keep_busy, refused) in cases {
        let outcome = pooled(name, POOL_TRIGGER, &keep_busy);

        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (1, refused),
            "{name}"
        );
    }
}

const WARNING: &str = "keep-busy.toml:7: `[zones.green]` has `trust = \"any\"` and workflow `implement` runs irreversible step `open-pr` autonomously: an item whose green label no person set can reach it with no person";

/// A factory whose green trusts any setter, with `green` added to `[zones.green]`, and whose
/// workflow runs `open-pr` autonomously when `autonomous` is set.
fn trusted_green(name: &str, green: &str, autonomous: bool) -> PathBuf {
    let trigger = format!("{POOL_TRIGGER}lead = \"lead\"\n");
    let lead = AGENT.replace("session = \"per-task\"", "session = \"shared\"");
    let keep_busy = format!("{KEEP_BUSY}\n[zones.green]\ntrust = \"any\"\n{green}");
    let workflow = match autonomous {
        true => WORKFLOW.replace("approves = [\"open-pr\"]\n", "").replace(
            "effect = \"irreversible\"",
            "effect = \"irreversible\"\nautonomous = \"a person reviews the pull request\"",
        ),
        false => WORKFLOW.to_owned(),
    };
    let mut files: Vec<(&str, &str)> = valid();
    files.retain(|(path, _)| *path != "workflows/implement.toml");
    files.push(("workflows/implement.toml", &workflow));
    files.push(("triggers/backlog.toml", &trigger));
    files.push(("keep-busy.toml", &keep_busy));
    files.push(("agents/lead/agent.md", &lead));
    factory(name, &files)
}

fn check_verbose(dir: &Path) -> Outcome {
    check_flags(dir, &["--verbose"])
}

fn check_flags(dir: &Path, flags: &[&str]) -> Outcome {
    let output = harness::priory()
        .arg("check")
        .args(flags)
        .arg(dir)
        .env(
            "HERDR_APP_HOME",
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-herdr"),
        )
        .output()
        .unwrap();
    Outcome {
        code: output.status.code().unwrap(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

#[test]
fn a_green_that_trusts_any_setter_warns_of_each_autonomous_irreversible_step_it_reaches() {
    let warned = check(&trusted_green("zones-trust-autonomous", "", true));
    let quiet = check(&trusted_green("zones-trust-approved", "", false));

    assert_eq!(
        (warned.code, warned.stderr),
        (0, format!("warning[green-trusts-any]: {WARNING}\n"))
    );
    assert_eq!((quiet.code, quiet.stderr.as_str()), (0, ""));
}

#[test]
fn a_green_that_acknowledges_green_trusts_any_is_silent_and_verbose_shows_the_reason() {
    let dir = trusted_green(
        "zones-trust-acknowledged",
        "acknowledge = { green-trusts-any = \"a person reviews every pull request\" }\n",
        true,
    );

    let plain = check(&dir);
    let verbose = check_verbose(&dir);

    assert_eq!((plain.code, plain.stderr.as_str()), (0, ""));
    assert_eq!(
        (verbose.code, verbose.stderr),
        (
            0,
            format!(
                "warning[green-trusts-any]: {WARNING} (acknowledged: a person reviews every pull request)\n"
            )
        )
    );
    assert_eq!(plain.stdout, verbose.stdout);
}

#[test]
fn a_green_that_acknowledges_an_unknown_code_or_with_no_reason_is_refused() {
    let cases = [
        (
            "zones-acknowledge-unknown",
            "acknowledge = { trusts-any = \"decided\" }\n",
            "keep-busy.toml:7: `[zones.green]` acknowledges `trusts-any`, which is no warning code of `[zones.green]`: it takes `green-trusts-any`\n",
        ),
        (
            "zones-acknowledge-empty",
            "acknowledge = { green-trusts-any = \" \" }\n",
            "keep-busy.toml:7: `[zones.green]` acknowledges `green-trusts-any` with an empty reason: say why the factory keeps it\n",
        ),
    ];
    for (name, green, refused) in cases {
        let outcome = check(&trusted_green(name, green, true));

        assert_eq!(
            (outcome.code, outcome.stderr.as_str()),
            (1, refused),
            "{name}"
        );
    }
}

const ACKNOWLEDGED: &str =
    "acknowledge = { green-trusts-any = \"a person reviews every pull request\" }\n";

#[test]
fn an_acknowledged_warning_leaves_another_warning_of_the_factory_printing() {
    let dir = trusted_green("zones-trust-acknowledged-staged", ACKNOWLEDGED, true);
    let trigger = format!("{POOL_TRIGGER}lead = \"lead\"\nstaged = true\n");
    fs::write(dir.join("triggers/backlog.toml"), trigger).unwrap();

    let outcome = check(&dir);

    assert_eq!(
        (outcome.code, outcome.stderr.as_str()),
        (
            0,
            "warning: triggers/backlog.toml:9: trigger `backlog` fills pool `backlog` with `staged = true`: its picked tasks stop before writing\n"
        )
    );
}

#[test]
fn an_acknowledgement_whose_warning_no_longer_fires_shows_as_stale_only_under_verbose() {
    let dir = trusted_green("zones-trust-acknowledged-approved", ACKNOWLEDGED, false);

    let plain = check(&dir);
    let verbose = check_verbose(&dir);

    assert_eq!((plain.code, plain.stderr.as_str()), (0, ""));
    assert_eq!(
        (verbose.code, verbose.stderr.as_str()),
        (
            0,
            "warning[green-trusts-any]: keep-busy.toml:7: `[zones.green]` acknowledges `green-trusts-any`, which no longer fires: remove the key\n"
        )
    );
}

#[test]
fn verbose_with_tokens_is_refused_with_the_usage() {
    let dir = trusted_green("zones-trust-verbose-tokens", ACKNOWLEDGED, true);

    let outcome = check_flags(&dir, &["--verbose", "--tokens"]);

    assert_eq!(outcome.code, 2);
    assert!(
        outcome.stderr.starts_with("usage: ")
            && outcome
                .stderr
                .contains("priory check [DIR] [--kit KIT] [--verbose] [--explain [--json]]"),
        "{}",
        outcome.stderr
    );
    assert_eq!(outcome.stdout, "");
}

#[test]
fn verbose_with_explain_prints_the_acknowledged_warning_and_the_same_explanation() {
    let dir = trusted_green("zones-trust-verbose-explain", ACKNOWLEDGED, true);
    let acknowledged = format!(
        "warning[green-trusts-any]: {WARNING} (acknowledged: a person reviews every pull request)\n"
    );

    for json in [false, true] {
        let flags: &[&str] = if json {
            &["--explain", "--json"]
        } else {
            &["--explain"]
        };
        let plain = check_flags(&dir, flags);
        let verbose = check_flags(&dir, &[&["--verbose"], flags].concat());

        assert_eq!((plain.code, plain.stderr.as_str()), (0, ""), "json {json}");
        assert_eq!(
            (verbose.code, &verbose.stderr),
            (0, &acknowledged),
            "json {json}"
        );
        assert_eq!(verbose.stdout, plain.stdout, "json {json}");
        if json {
            serde_json::from_str::<serde_json::Value>(&verbose.stdout).unwrap();
        }
    }
}

#[test]
fn keep_busy_warnings_print_before_the_kept_run_warnings() {
    let dir = trusted_green("zones-trust-before-keep", "", true);
    fs::write(
        dir.join("factory.toml"),
        "name = \"demo\"\n\n[runs]\nattach = \"bin/attach\"\n",
    )
    .unwrap();
    fs::create_dir_all(dir.join("bin")).unwrap();
    fs::write(dir.join("bin/attach"), "#!/bin/sh\nexit 0\n").unwrap();
    let runnable = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    fs::set_permissions(dir.join("bin/attach"), runnable).unwrap();
    let workflow = fs::read_to_string(dir.join("workflows/implement.toml"))
        .unwrap()
        .replace(
            "prompt = \"Implement the issue.\"\n",
            "prompt = \"Implement the issue.\"\nkeep = true\nattach = true\n",
        );
    fs::write(dir.join("workflows/implement.toml"), workflow).unwrap();

    let outcome = check(&dir);

    assert_eq!(
        (outcome.code, outcome.stderr),
        (
            0,
            format!(
                "warning[green-trusts-any]: {WARNING}\n\
                 warning: workflows/implement.toml:4: step `implement` has `keep = true` and `attach = true`, and `[serve] terminal` is not \"type\": no one can take the keyboard of its kept run, so people only watch it\n"
            )
        )
    );
}
