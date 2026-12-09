//! `priory check --tokens`: each declared secret's verdict, scopes and expiry, from a stand-in `gh`.

use super::*;
use std::os::unix::fs::PermissionsExt;

const REVIEW: &str = "review-token-value-1234";
const WRITE: &str = "write-token-value-5678";

/// Logs its arguments and the `GH_TOKEN` it got, then prints `answers/<owner>_<name>`. With
/// `fail`, it prints an error that holds the token and exits 1. An answer of `hang` sleeps.
const GH: &str = r#"#!/bin/sh
echo "$*" >> "$FAKE_DIR/argv"
echo "$GH_TOKEN" >> "$FAKE_DIR/tokens"
[ -z "${GITHUB_TOKEN:-}${GH_HOST:-}" ] || echo leaked >> "$FAKE_DIR/tokens"
if [ -e "$FAKE_DIR/fail" ]; then echo "error connecting with token $GH_TOKEN" >&2; exit 1; fi
answer="$FAKE_DIR/answers/$(echo "${3#repos/}" | tr / _)"
if [ "$(cat "$answer")" = hang ]; then sleep 30; fi
sed "s/@TOKEN@/$GH_TOKEN/" "$answer"
"#;

const SETTINGS: &str = "name = \"demo\"\n\n[secrets.review]\nenv = \"FAKE_REVIEW_TOKEN\"\nas = \"GH_TOKEN\"\n\n\
                        [repos.\"owner/one\"]\n\n[repos.\"owner/two\"]\n";

const CLASSIC_PUSH: &str = "HTTP/2.0 200 OK\nX-Oauth-Scopes: repo, workflow\nGithub-Authentication-Token-Expiration: 2027-01-01 00:00:00 UTC\n\n{\"permissions\":{\"push\":true}}";
const NO_PUSH: &str =
    "HTTP/2.0 200 OK\nX-Oauth-Scopes: public_repo\n\n{\"permissions\":{\"push\":false}}";
const FINE_GRAINED: &str = "HTTP/2.0 200 OK\nGithub-Authentication-Token-Expiration: 2027-02-01 00:00:00 UTC\n\n{\"permissions\":{\"push\":true}}";

struct Run {
    outcome: Outcome,
    fake: PathBuf,
}

impl Run {
    fn argv(&self) -> String {
        fs::read_to_string(self.fake.join("argv")).unwrap_or_default()
    }
}

/// Runs `priory check --tokens` on a factory of `settings`, with `answers` per repository and the
/// review token in the environment unless `unset`.
fn tokens(name: &str, settings: &str, answers: &[(&str, &str)], fail: bool, unset: bool) -> Run {
    let dir = factory(&format!("tokens-{name}"), &[("factory.toml", settings)]);
    let fake = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("check-tokens")
        .join(name);
    let _ = fs::remove_dir_all(&fake);
    let bin = fake.join("bin");
    fs::create_dir_all(bin.clone()).unwrap();
    fs::create_dir_all(fake.join("answers")).unwrap();
    fs::write(bin.join("gh"), GH).unwrap();
    fs::set_permissions(bin.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();
    for (repo, answer) in answers {
        fs::write(fake.join("answers").join(repo.replace('/', "_")), answer).unwrap();
    }
    if fail {
        fs::write(fake.join("fail"), "").unwrap();
    }
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut command = harness::priory();
    command
        .arg("check")
        .arg(&dir)
        .arg("--tokens")
        .env("PATH", path)
        .env("FAKE_DIR", &fake)
        .env("FAKE_WRITE_TOKEN", WRITE)
        .env("GITHUB_TOKEN", "the-person-own-token")
        .env("GH_HOST", "example.com");
    if unset {
        command.env_remove("FAKE_REVIEW_TOKEN");
    } else {
        command.env("FAKE_REVIEW_TOKEN", REVIEW);
    }
    let output = command.output().unwrap();
    let outcome = Outcome {
        code: output.status.code().unwrap(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    };
    for text in [&outcome.stdout, &outcome.stderr] {
        assert!(!text.contains(REVIEW) && !text.contains(WRITE), "{text}");
    }
    Run { outcome, fake }
}

#[test]
fn tokens_print_each_verdict_with_its_scopes_and_expiry() {
    let run = tokens(
        "verdicts",
        SETTINGS,
        &[("owner/one", CLASSIC_PUSH), ("owner/two", NO_PUSH)],
        false,
        false,
    );

    assert_eq!(
        (
            run.outcome.code,
            run.outcome.stdout.as_str(),
            run.outcome.stderr.as_str()
        ),
        (
            0,
            "review owner/one: can push; scopes: repo, workflow; expires: 2027-01-01 00:00:00 UTC\n\
             review owner/two: cannot push; scopes: public_repo; expires: none listed\n",
            ""
        )
    );
    assert_eq!(
        run.argv(),
        "api --include repos/owner/one\napi --include repos/owner/two\n"
    );
    assert_eq!(
        fs::read_to_string(run.fake.join("tokens")).unwrap(),
        format!("{REVIEW}\n{REVIEW}\n"),
        "gh gets the secret as GH_TOKEN, and neither the person's GITHUB_TOKEN nor GH_HOST"
    );
}

#[test]
fn tokens_call_a_token_without_scopes_that_the_person_can_push_with_unknown() {
    let settings = SETTINGS.replace(
        "as = \"GH_TOKEN\"\n",
        "as = \"GH_TOKEN\"\nrepos = [\"owner/one\"]\n",
    );

    let run = tokens(
        "unknown",
        &settings,
        &[("owner/one", FINE_GRAINED)],
        false,
        false,
    );

    assert_eq!(
        (run.outcome.code, run.outcome.stdout.as_str()),
        (
            0,
            "review owner/one: unknown: GitHub says the person can push, and does not say whether this token can; scopes: none listed; expires: 2027-02-01 00:00:00 UTC\n"
        )
    );
    assert_eq!(
        run.argv(),
        "api --include repos/owner/one\n",
        "repos narrows the repositories asked"
    );
}

#[test]
fn tokens_name_a_refused_token_a_repository_it_cannot_read_and_a_server_error() {
    let run = tokens(
        "refused",
        &format!("{SETTINGS}\n[repos.\"owner/three\"]\n"),
        &[
            (
                "owner/one",
                "HTTP/2.0 401 Unauthorized\n\n{\"message\":\"Bad credentials\"}",
            ),
            ("owner/two", "HTTP/2.0 404 Not Found\n\n{}"),
            ("owner/three", "HTTP/2.0 500 Internal Server Error\n\n{}"),
        ],
        false,
        false,
    );

    assert_eq!(
        (run.outcome.code, run.outcome.stdout.as_str()),
        (
            1,
            "review owner/one: refused: GitHub does not accept the token; scopes: none listed; expires: none listed\n\
             review owner/three: unknown: GitHub answered 500; scopes: none listed; expires: none listed\n\
             review owner/two: no access: the token cannot read the repository; scopes: none listed; expires: none listed\n"
        )
    );
}

#[test]
fn tokens_redact_a_token_that_gh_prints() {
    let settings = SETTINGS.replace(
        "as = \"GH_TOKEN\"\n",
        "as = \"GH_TOKEN\"\nrepos = [\"owner/one\"]\n",
    );
    let echoed = "HTTP/2.0 200 OK\nX-Oauth-Scopes: @TOKEN@\n\n{\"permissions\":{\"push\":false}}";

    let echoes = tokens("echoed", &settings, &[("owner/one", echoed)], false, false);
    let fails = tokens("failing", &settings, &[], true, false);

    assert_eq!(
        echoes.outcome.stdout,
        "review owner/one: cannot push; scopes: [redacted]; expires: none listed\n"
    );
    assert_eq!(
        (fails.outcome.code, fails.outcome.stdout.as_str()),
        (
            1,
            "review owner/one: unknown: gh failed: error connecting with token [redacted]; scopes: none listed; expires: none listed\n"
        )
    );
    for run in [&echoes, &fails] {
        assert!(
            !run.argv().contains(REVIEW),
            "no value is an argument of gh"
        );
    }
}

#[test]
fn tokens_name_an_unset_variable_and_ask_nothing() {
    let run = tokens("unset", SETTINGS, &[], false, true);

    assert_eq!(
        (run.outcome.code, run.outcome.stdout.as_str()),
        (1, "review: FAKE_REVIEW_TOKEN is not set\n")
    );
    assert_eq!(run.argv(), "");
}

#[test]
fn tokens_say_when_there_is_no_secret_or_no_repository() {
    let none = tokens("none", "name = \"demo\"\n", &[], false, false);
    let alone = tokens(
        "alone",
        "name = \"demo\"\n\n[secrets.review]\nenv = \"FAKE_REVIEW_TOKEN\"\nas = \"GH_TOKEN\"\n",
        &[],
        false,
        false,
    );

    assert_eq!(
        (none.outcome.code, none.outcome.stdout.as_str()),
        (0, "no secrets declared\n")
    );
    assert_eq!(
        (alone.outcome.code, alone.outcome.stdout.as_str()),
        (0, "review: no repository to ask about\n")
    );
    assert_eq!(none.argv() + &alone.argv(), "");
}

#[test]
fn tokens_ask_each_repository_once_without_case() {
    let settings = SETTINGS.replace(
        "as = \"GH_TOKEN\"\n",
        "as = \"GH_TOKEN\"\nrepos = [\"owner/one\", \"Owner/One\"]\n",
    );

    let run = tokens("once", &settings, &[("owner/one", NO_PUSH)], false, false);

    assert_eq!(run.argv(), "api --include repos/owner/one\n");
}

#[test]
fn tokens_give_up_on_a_gh_that_hangs() {
    let settings = SETTINGS
        .replace(
            "name = \"demo\"\n",
            "name = \"demo\"\ncommand_timeout = \"1s\"\n",
        )
        .replace(
            "as = \"GH_TOKEN\"\n",
            "as = \"GH_TOKEN\"\nrepos = [\"owner/one\"]\n",
        );
    let started = std::time::Instant::now();

    let run = tokens("hang", &settings, &[("owner/one", "hang")], false, false);

    assert_eq!(
        (run.outcome.code, run.outcome.stdout.as_str()),
        (
            1,
            "review owner/one: unknown: gh timed out; scopes: none listed; expires: none listed\n"
        )
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}
