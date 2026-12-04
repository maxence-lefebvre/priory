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
            format!("{KEEP_BUSY}cooldown = \"7d\"\n"),
            "keep-busy.toml:6:1: unknown field `cooldown`, expected one of `name`, `band`, `runner`\n",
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
