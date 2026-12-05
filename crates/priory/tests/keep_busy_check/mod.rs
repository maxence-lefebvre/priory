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
            "pool-later-key",
            POOL_TRIGGER.to_owned(),
            format!("{KEEP_BUSY}share = 2\n"),
            "keep-busy.toml:6:1: unknown field `share`, expected one of `name`, `band`, `runner`, `cooldown`\n",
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
fn a_pool_check_refuses_an_unpinned_pool_or_an_unknown_runner_in_a_factory_of_two_runners() {
    let two = |name: &str, keep_busy: &str| {
        let mut files = valid();
        files.push(("runners/server.toml", RUNNER));
        files.push(("triggers/backlog.toml", POOL_TRIGGER));
        files.push(("keep-busy.toml", keep_busy));
        check(&factory(name, &files))
    };

    let unpinned = two("pool-unpinned", KEEP_BUSY);
    assert_eq!(
        (unpinned.code, unpinned.stderr.as_str()),
        (
            1,
            "keep-busy.toml:3: pool `backlog` needs `runner` in a factory of 2 runners: name the one runner that fills and picks it\n"
        )
    );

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
