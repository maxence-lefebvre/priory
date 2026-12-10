//! `priory check [DIR] --tokens`: asks GitHub, with each declared secret, what it may do in each
//! repository it serves, and prints the verdict, scopes and expiry, never the value.

use priory_factory::factory::Factory;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

/// How long one `gh` call may take, unless the factory's `command_timeout` is shorter.
const TIMEOUT: Duration = Duration::from_secs(15);

/// The variables `gh` would read a token or a host from besides `GH_TOKEN`. Without `GH_HOST`, the
/// token goes to github.com only.
const OTHER_TOKENS: &[&str] = &[
    "GH_HOST",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
];

/// What a token may do in one repository, as far as GitHub's answer shows.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    CanPush,
    CannotPush,
    /// GitHub answered, and its answer does not tell; the text says why.
    Unknown(&'static str),
    /// GitHub refused the token: 401.
    Refused,
    /// The token cannot read the repository: 403 or 404.
    NoAccess,
    /// GitHub gave no usable answer; the text says what happened.
    NoAnswer(String),
}

/// GitHub's answer to `gh api --include repos/OWNER/NAME`, read.
#[derive(Debug, PartialEq, Eq)]
pub struct Answer {
    pub verdict: Verdict,
    /// `X-OAuth-Scopes`, which only a classic token's answer carries.
    pub scopes: Option<String>,
    /// `GitHub-Authentication-Token-Expiration`, when the token has one.
    pub expires: Option<String>,
}

/// Reads `gh api --include` output: a status line, headers, a blank line and a JSON body.
pub fn read(output: &str) -> Answer {
    let (head, body) = output
        .split_once("\r\n\r\n")
        .or_else(|| output.split_once("\n\n"))
        .unwrap_or((output, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .filter(|line| line.starts_with("HTTP/"))
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok());
    let mut scopes = None;
    let mut expires = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim().to_owned();
        if name.trim().eq_ignore_ascii_case("x-oauth-scopes") {
            scopes = Some(value);
        } else if name
            .trim()
            .eq_ignore_ascii_case("github-authentication-token-expiration")
        {
            expires = Some(value);
        }
    }
    let verdict = match status {
        None => Verdict::NoAnswer("gh printed no HTTP status".to_owned()),
        Some(401) => Verdict::Refused,
        Some(403 | 404) => Verdict::NoAccess,
        Some(200..=299) => {
            let push = serde_json::from_str::<serde_json::Value>(body)
                .ok()
                .and_then(|body| body.pointer("/permissions/push")?.as_bool());
            let classic_push = scopes.as_deref().is_some_and(|scopes| {
                scopes
                    .split(',')
                    .any(|scope| matches!(scope.trim(), "repo" | "public_repo"))
            });
            match push {
                Some(false) => Verdict::CannotPush,
                Some(true) if classic_push => Verdict::CanPush,
                Some(true) => Verdict::Unknown(
                    "GitHub says the person can push, and does not say whether this token can",
                ),
                None => Verdict::Unknown("GitHub's answer lists no permissions"),
            }
        }
        Some(code) => Verdict::NoAnswer(format!("GitHub answered {code}")),
    };
    Answer {
        verdict,
        scopes,
        expires,
    }
}

/// One printed line for `secret` in `repo`.
fn line(secret: &str, repo: &str, answer: &Answer) -> String {
    let verdict = match &answer.verdict {
        Verdict::CanPush => "can push".to_owned(),
        Verdict::CannotPush => "cannot push".to_owned(),
        Verdict::Unknown(why) => format!("unknown: {why}"),
        Verdict::Refused => "refused: GitHub does not accept the token".to_owned(),
        Verdict::NoAccess => "no access: the token cannot read the repository".to_owned(),
        Verdict::NoAnswer(why) => format!("unknown: {why}"),
    };
    let scopes = match answer.scopes.as_deref() {
        Some("") => "none",
        Some(scopes) => scopes,
        None => "none listed",
    };
    let expires = answer.expires.as_deref().unwrap_or("none listed");
    format!("{secret} {repo}: {verdict}; scopes: {scopes}; expires: {expires}")
}

/// The repositories a secret serves: its `repos`, or every repository the factory names, each
/// once without case.
fn repositories<'a>(factory: &'a Factory, repos: Option<&'a [String]>) -> Vec<&'a str> {
    let all: Vec<&str> = match repos {
        Some(repos) => repos.iter().map(String::as_str).collect(),
        None => factory.named_repos().collect(),
    };
    let mut unique: Vec<&str> = Vec::new();
    for repo in all {
        if !unique.iter().any(|seen| seen.eq_ignore_ascii_case(repo)) {
            unique.push(repo);
        }
    }
    unique
}

/// Runs `gh api --include repos/<repo>` with `token` in its environment only.
fn ask(repo: &str, token: &str, config: &Path, timeout: Duration) -> Answer {
    let mut command = Command::new("gh");
    command
        .args(["api", "--include", &format!("repos/{repo}")])
        .env("GH_TOKEN", token)
        .env("GH_CONFIG_DIR", config)
        .env("GH_PROMPT_DISABLED", "1");
    for name in OTHER_TOKENS {
        command.env_remove(name);
    }
    match priory_runtime::runtime::fed_within(&mut command, None, timeout) {
        Ok(None) => Answer {
            verdict: Verdict::NoAnswer("gh timed out".to_owned()),
            scopes: None,
            expires: None,
        },
        Ok(Some(output)) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let mut answer = read(&stdout);
            if let Verdict::NoAnswer(why) = &mut answer.verdict {
                let stderr = String::from_utf8_lossy(&output.stderr);
                if let Some(first) = stderr.lines().find(|line| !line.trim().is_empty()) {
                    *why = format!("gh failed: {}", first.trim());
                }
            }
            answer
        }
        Err(error) => Answer {
            verdict: Verdict::NoAnswer(format!("cannot start gh: {error}")),
            scopes: None,
            expires: None,
        },
    }
}

/// A new folder only this user can open, for `gh`'s empty config. It never reuses a folder that
/// exists, so no other user can plant a login there first.
fn private_dir() -> std::io::Result<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.subsec_nanos());
    let dir = std::env::temp_dir().join(format!("priory-tokens-{}-{nanos:09}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    Ok(dir)
}

/// `priory check [DIR] --tokens`. Exits 1 when a value is missing or GitHub gave no answer.
pub fn check(factory: &Factory) -> ExitCode {
    let secrets = factory.secrets();
    if secrets.is_empty() {
        println!("no secrets declared");
        return ExitCode::SUCCESS;
    }
    let config = match private_dir() {
        Ok(config) => config,
        Err(error) => {
            eprintln!("priory check: cannot create gh's empty config folder: {error}");
            return ExitCode::FAILURE;
        }
    };
    let timeout = TIMEOUT.min(factory.command_timeout());
    let mut failed = false;
    for (name, secret) in secrets {
        let Some(value) = priory_core::secrets::value(secret) else {
            println!("{name}: {} is not set", secret.env);
            failed = true;
            continue;
        };
        let token = value.expose();
        let repos = repositories(factory, secret.repos.as_deref());
        if repos.is_empty() {
            println!("{name}: no repository to ask about");
            continue;
        }
        for repo in repos {
            let answer = ask(repo, token, &config, timeout);
            failed |= matches!(answer.verdict, Verdict::NoAnswer(_));
            println!("{}", line(name, repo, &answer).replace(token, "[redacted]"));
        }
    }
    let _ = std::fs::remove_dir_all(&config);
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_classic_token_that_can_push_names_its_scopes_and_expiry() {
        let answer = read(
            "HTTP/2.0 200 OK\nX-Oauth-Scopes: repo, workflow\nGithub-Authentication-Token-Expiration: 2027-01-01 00:00:00 UTC\n\n{\"permissions\":{\"push\":true}}",
        );
        assert_eq!(
            answer,
            Answer {
                verdict: Verdict::CanPush,
                scopes: Some("repo, workflow".to_owned()),
                expires: Some("2027-01-01 00:00:00 UTC".to_owned()),
            }
        );
    }

    proptest! {
        #[test]
        fn gh_output_reads_without_panicking(output in ".{0,400}") {
            let _ = read(&output);
        }

        #[test]
        fn a_mutated_answer_reads_without_panicking(cut in 0usize..120, noise in ".{0,20}") {
            let answer = "HTTP/2.0 200 OK\r\nX-OAuth-Scopes: repo\r\n\r\n{\"permissions\":{\"push\":true}}";
            let cut = answer.char_indices().map(|(at, _)| at).find(|&at| at >= cut).unwrap_or(answer.len());
            let _ = read(&format!("{}{noise}{}", &answer[..cut], &answer[cut..]));
        }
    }
}
