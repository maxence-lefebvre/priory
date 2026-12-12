use super::*;

const DECISION: &str = "description = \"Does what was asked, cheaply.\"\non = \"diff\"\nkind = \"decision\"\nrun = \"scripts/decide\"\nkey_env = \"TYPESAFE_API_KEY\"\nevaluation = \"cheap.eval.toml\"\nthreshold = 0.9\ndaily_calls = 50\ntimeout = \"10s\"\n";

fn with_decision(name: &str, scorers: &[(&str, &str)]) -> Outcome {
    use std::os::unix::fs::PermissionsExt;
    let cases = labeled(5, 5);
    let mut files = valid();
    files.extend_from_slice(&[
        ("scorers/cheap.eval.toml", cases.as_str()),
        ("scripts/decide", "#!/bin/sh\nexit 0\n"),
    ]);
    files.extend_from_slice(scorers);
    let dir = factory(name, &files);
    fs::set_permissions(
        dir.join("scripts/decide"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    check(&dir)
}

#[test]
fn check_passes_a_decision_scorer_and_refuses_each_malformed_key() {
    let good = with_decision("decision-ok", &[("scorers/cheap.toml", DECISION)]);
    let bad = with_decision(
        "decision-bad",
        &[
            (
                "scorers/cheap.toml",
                "description = \"D.\"\non = \"ask\"\nkind = \"decision\"\nrun = \"scripts/decide\"\nexpect = [\"passed\"]\nthreshold = 0.3\ntimeout = \"1m\"\ndaily_calls = 0\nmodel = \"opus\"\n",
            ),
            (
                "scorers/passed.toml",
                "description = \"P.\"\non = \"result\"\nkind = \"outcome\"\nexpect = [\"passed\"]\nthreshold = 0.9\ndaily_calls = 5\n",
            ),
        ],
    );

    assert_eq!((good.code, good.stderr.as_str()), (0, ""));
    assert_eq!(bad.code, 1);
    assert_eq!(
        bad.stderr,
        "scorers/cheap.toml:2: kind `decision` reads on = \"result\" or \"diff\", not \"ask\"\n\
         scorers/cheap.toml:5: a `decision` scorer takes no `expect`: its answer is pass or fail\n\
         scorers/cheap.toml:3: a `decision` scorer needs `key_env`: the variable that holds the model's key\n\
         scorers/cheap.toml:3: a `decision` scorer needs `evaluation`: a file beside it with its labeled cases\n\
         scorers/cheap.toml:6: `threshold` is 0.3: give a share from 0.5 to 1, such as 0.9\n\
         scorers/cheap.toml:7: `timeout` is 60s: a `decision` scorer gets at most 30s\n\
         scorers/cheap.toml:8: `daily_calls` is 0: give at least 1\n\
         scorers/cheap.toml:9: `model` is for kind `judge`, not `decision`\n\
         scorers/passed.toml:5: `threshold` is for kind `decision`, not `outcome`\n\
         scorers/passed.toml:6: `daily_calls` is for kind `decision`, not `outcome`\n"
    );
}
