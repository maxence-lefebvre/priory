//! Whether the claude.ai account a run will use has the connectors its agent names. Before such
//! an agent's run starts, a background check asks `claude mcp get` for each one in that account's
//! config folder. On the main account a missing or doubled connector blocks the task with a reason
//! instead of leaving the agent without its tools. On another account it keeps that account out
//! of such runs for a while, and the run goes to the next account or waits for main.

use priory_runtime::runtime::{self, Lookup, LookupFailure};
use priory_runtime::script::Env;
use priory_runtime::servers;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a found connector counts as found, so most runs start without a check.
const FOUND_FOR: Duration = Duration::from_secs(10 * 60);

/// How long a lookup may take, how often it is tried, the pause after each failed try, and how
/// many connectors are looked up at once.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// How long one `claude mcp get` may take, with its fetch of the account's connector list.
    timeout: Duration,
    tries: u32,
    /// How many of those tries may time out: one slow start of `claude` should not block a task.
    timed_out_tries: u32,
    pause: Duration,
    /// Each lookup starts a whole `claude`, so a short machine runs only this many at once.
    at_once: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            timeout: Duration::from_secs(60),
            tries: 3,
            timed_out_tries: 2,
            pause: Duration::from_secs(3),
            at_once: 2,
        }
    }
}

/// The reason a task carries while its connectors are checked.
pub(crate) const CHECKING: &str = "checks its connectors with claude mcp get";

/// What a check found wrong: the connector, and the end of a block reason after `agent <name> `.
type Verdict = Result<(), (String, String)>;

/// The account a run will use: its name, and its config folder, none for the main account.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Account<'a> {
    pub name: &'a str,
    pub dir: Option<&'a Path>,
}

/// A check of one task's connectors on one account, which a thread fills in.
struct Check {
    account: String,
    connectors: Vec<String>,
    verdict: Arc<Mutex<Option<Verdict>>>,
}

/// The checks under way, by task, and when each connector was last found, by account and name.
#[derive(Default)]
pub struct Probes {
    checks: HashMap<i64, Check>,
    found: HashMap<(String, String), Instant>,
    limits: Limits,
}

/// Where a task's run stands once its connectors are looked at.
pub(crate) enum Before {
    /// Every connector was found lately: the run starts.
    Go,
    /// A check runs: the run starts once it finds them.
    Waits,
    /// A connector is missing, doubled or could not be checked: the task is blocked with this.
    Blocked(String),
    /// The same on an account other than main, for a new session: the run waits with this
    /// reason, and the next pass picks another account.
    Skipped(String),
}

impl Probes {
    /// Whether a check of `task`'s connectors still runs.
    pub(crate) fn checking(&self, task: i64) -> bool {
        self.checks.get(&task).is_some_and(|check| {
            check
                .verdict
                .lock()
                .map(|verdict| verdict.is_none())
                .unwrap_or(false)
        })
    }

    /// Looks at the `connectors` agent `agent` names for `task`'s run on `account`, and starts a
    /// check of those not found there lately, with `env` and the account's folder. `fresh` says
    /// the run starts a new session, which may go to another account. Each lookup runs in
    /// `home`'s `connectors` folder, since it reads the account's connectors, never a worktree's
    /// files.
    pub(crate) fn before_run(
        &mut self,
        task: i64,
        (agent, connectors): (&str, &[String]),
        (account, fresh): (Account, bool),
        home: &Path,
        env: &Env,
    ) -> Before {
        let main = account.name == crate::plan_usage::accounts::MAIN;
        if let Some(check) = self.checks.get(&task) {
            let verdict = check
                .verdict
                .lock()
                .ok()
                .and_then(|mut verdict| verdict.take());
            let Some(verdict) = verdict else {
                return Before::Waits;
            };
            let check = self.checks.remove(&task).expect("the check is there");
            // A check of another account than the one this run now uses tells nothing about it.
            if check.account == account.name {
                let failed = verdict.as_ref().err();
                if !main {
                    let failed = failed.map(|(name, reason)| (name.as_str(), reason.as_str()));
                    crate::plan_usage::skips::record(
                        home,
                        &check.account,
                        &check.connectors,
                        failed,
                    );
                }
                if let Err((_, reason)) = verdict {
                    return match (main, fresh) {
                        (false, true) => Before::Skipped(format!(
                            "account {} for agent {agent}: {reason}",
                            account.name
                        )),
                        _ => Before::Blocked(format!("agent {agent} {reason}")),
                    };
                }
                for name in check.connectors {
                    self.found.insert(
                        (check.account.clone(), name),
                        priory_runtime::clock::instant(),
                    );
                }
            }
        }
        let unchecked: Vec<String> = connectors
            .iter()
            .filter(|name| {
                self.found
                    .get(&(account.name.to_owned(), (*name).clone()))
                    .is_none_or(|at| priory_runtime::clock::since(*at) >= FOUND_FOR)
            })
            .cloned()
            .collect();
        if unchecked.is_empty() {
            return Before::Go;
        }
        let dir = home.join("connectors");
        let _ = std::fs::create_dir_all(&dir);
        let env = match account.dir {
            Some(folder) => env.clone().set("CLAUDE_CONFIG_DIR", folder),
            None => env.clone(),
        };
        let after = match main {
            true => "then resume the task".to_owned(),
            false => format!(
                "then wait: Priory asks account {} again after {} minutes",
                account.name,
                crate::plan_usage::skips::SKIPPED_FOR.as_mins()
            ),
        };
        let verdict = Arc::new(Mutex::new(None));
        let (filled, names) = (verdict.clone(), unchecked.clone());
        let limits = self.limits;
        priory_runtime::clock::spawn(move || {
            let found = check(&names, &dir, &env, limits, &after);
            if let Ok(mut verdict) = filled.lock() {
                *verdict = Some(found);
            }
        });
        self.checks.insert(
            task,
            Check {
                account: account.name.to_owned(),
                connectors: unchecked,
                verdict,
            },
        );
        Before::Waits
    }
}

/// Asks `claude mcp get` in `dir` for each of `names`, `limits.at_once` of them at a time, and
/// for a second connector of that name, which Claude Code names `claude.ai <name> (2)`. Each call
/// starts with `env`. Once a name's check finds something wrong, no further name starts. The
/// verdict is that of the first such name in `names`' order, as a check of one name after the
/// other would give, since names start in that order. Each reason ends with `after`, what the
/// person does next.
fn check(names: &[String], dir: &Path, env: &Env, limits: Limits, after: &str) -> Verdict {
    // The next name to start, and whether a check found something wrong.
    let next = Mutex::new((0, false));
    let verdicts: Vec<Mutex<Option<Verdict>>> = names.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..limits.at_once.clamp(1, names.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let index = {
                        let mut next = next.lock().unwrap_or_else(PoisonError::into_inner);
                        if next.1 || next.0 == names.len() {
                            break;
                        }
                        next.0 += 1;
                        next.0 - 1
                    };
                    let verdict = check_one(&names[index], dir, env, limits, after)
                        .map_err(|reason| (names[index].clone(), reason));
                    if verdict.is_err() {
                        next.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
                    }
                    *verdicts[index]
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = Some(verdict);
                }
            });
        }
    });
    verdicts
        .into_iter()
        .filter_map(|verdict| verdict.into_inner().unwrap_or_else(PoisonError::into_inner))
        .find(Result::is_err)
        .unwrap_or(Ok(()))
}

/// Checks that the account holds connector `name` once.
fn check_one(name: &str, dir: &Path, env: &Env, limits: Limits, after: &str) -> Result<(), String> {
    let server = servers::connector_server(name);
    let twin = format!("{server} (2)");
    if !finds(name, &server, false, dir, env, limits, after)? {
        return Err(format!(
            "names connector {name}, which the claude.ai account that claude signs in with on this runner does not have: connect it in claude.ai under Settings, Connectors, {after}"
        ));
    }
    if finds(name, &twin, true, dir, env, limits, after)? {
        return Err(format!(
            "names connector {name}, which the claude.ai account holds twice, as {server} and {twin}: rename one in claude.ai, {after}"
        ));
    }
    Ok(())
}

/// Whether `claude mcp get <server>` finds it, asked up to `limits.tries` times while it fails
/// or lists no claude.ai connector, and at most `limits.timed_out_tries` times while it times out.
/// A failed list is never taken as an absent server. A list cut before any connector counts as
/// absent only once a lookup found the connector, `loaded`.
fn finds(
    name: &str,
    server: &str,
    loaded: bool,
    dir: &Path,
    env: &Env,
    limits: Limits,
    after: &str,
) -> Result<bool, String> {
    let (mut tries, mut timed_out) = (1, 0);
    loop {
        let failed = match runtime::claude_finds(dir, server, env, limits.timeout) {
            Ok(Lookup::NoConnectors) => format!(
                "lists no claude.ai connector, so claude on this runner could not load the account's connector list or the account has none: check claude's sign-in and network, {after}"
            ),
            Ok(Lookup::Cut) if loaded => return Ok(false),
            Ok(Lookup::Cut) => format!(
                "did not find it, and its list of servers is cut before any claude.ai connector: run claude mcp list on this runner to see whether the account has it, {after}"
            ),
            Ok(Lookup::Found) => return Ok(true),
            Ok(Lookup::Absent) => return Ok(false),
            Err(failure @ LookupFailure::TimedOut(_)) => {
                timed_out += 1;
                failure.to_string()
            }
            Err(LookupFailure::Failed(error)) => error,
        };
        if tries >= limits.tries || timed_out >= limits.timed_out_tries {
            return Err(format!(
                "cannot check its connector {name}: claude mcp get \"{server}\" {failed}"
            ));
        }
        tries += 1;
        std::thread::sleep(limits.pause);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// Today's tries, with a short timeout and no pause.
    fn short(timeout: u64) -> Limits {
        Limits {
            timeout: Duration::from_secs(timeout),
            pause: Duration::ZERO,
            ..Limits::default()
        }
    }

    /// A folder whose `claude` logs each server it is asked for to `asked`, then runs `body` with
    /// the folder as `$D`.
    fn fake(name: &str, body: &str) -> (PathBuf, Env) {
        let dir =
            std::env::temp_dir().join(format!("priory-connectors-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("claude");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nD='{}'\nprintf '%s\\n' \"$3\" >> \"$D/asked\"\n{body}\n",
                dir.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!(
            "{}:{}",
            dir.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        (dir, Env::persons().set("PATH", path))
    }

    /// The servers the fake was asked for, sorted, since lookups run at the same time.
    fn asked(dir: &Path) -> Vec<String> {
        let mut lines: Vec<String> = fs::read_to_string(dir.join("asked"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect();
        lines.sort_unstable();
        lines
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// A `claude` that answers a `(2)` lookup at once, with no second connector, and finds any other
    /// server once each of `servers` has a lookup running, with its marker file in `$D`.
    fn meeting(servers: &[&str]) -> String {
        let waits: String = servers
            .iter()
            .map(|server| format!(" [ -e \"$D/in-{server}\" ] &&"))
            .collect();
        format!(
            r#"case "$3" in *"(2)") echo "No MCP server named \"$3\". Configured servers: claude.ai Figma" >&2; exit 1 ;; esac
touch "$D/in-$3"
until{waits} true; do sleep 0.05; done"#
        )
    }

    #[test]
    fn a_lookup_that_hangs_is_tried_twice_then_blocks() {
        let (dir, env) = fake("hang", "sleep 30");

        let verdict = check(
            &names(&["Linear"]),
            &dir,
            &env,
            short(1),
            "then resume the task",
        );

        assert_eq!(
            verdict,
            Err((
                "Linear".to_owned(),
                "cannot check its connector Linear: claude mcp get \"claude.ai Linear\" did not answer within 1s".to_owned()
            ))
        );
        assert_eq!(asked(&dir), ["claude.ai Linear", "claude.ai Linear"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_connectors_are_looked_up_at_the_same_time() {
        let (dir, env) = fake(
            "overlap",
            &meeting(&["claude.ai Linear", "claude.ai Slack"]),
        );

        let verdict = check(
            &names(&["Linear", "Slack"]),
            &dir,
            &env,
            short(20),
            "then resume the task",
        );

        assert_eq!(verdict, Ok(()));
        assert_eq!(
            asked(&dir),
            [
                "claude.ai Linear",
                "claude.ai Linear (2)",
                "claude.ai Slack",
                "claude.ai Slack (2)"
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_more_than_two_connectors_are_looked_up_at_once() {
        let (dir, env) = fake(
            "at-once",
            &meeting(&["claude.ai Figma", "claude.ai Linear", "claude.ai Slack"]),
        );

        let verdict = check(
            &names(&["Figma", "Linear", "Slack"]),
            &dir,
            &env,
            short(1),
            "then resume the task",
        );

        assert_eq!(
            verdict,
            Err((
                "Figma".to_owned(),
                "cannot check its connector Figma: claude mcp get \"claude.ai Figma\" did not answer within 1s".to_owned()
            ))
        );
        assert_eq!(
            asked(&dir),
            [
                "claude.ai Figma",
                "claude.ai Figma",
                "claude.ai Linear",
                "claude.ai Linear"
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lookup_that_fails_once_then_answers_is_tried_twice_and_passes() {
        let (dir, env) = fake(
            "once",
            r#"[ "$(grep -c . "$D/asked")" = 1 ] && exit 1
[ "$3" = "claude.ai Linear" ] && exit 0
echo "No MCP server named \"$3\". Configured servers: claude.ai Linear" >&2
exit 1"#,
        );

        let verdict = check(
            &names(&["Linear"]),
            &dir,
            &env,
            short(1),
            "then resume the task",
        );

        assert_eq!(verdict, Ok(()));
        assert_eq!(
            asked(&dir),
            [
                "claude.ai Linear",
                "claude.ai Linear",
                "claude.ai Linear (2)"
            ]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_reason_is_that_of_the_first_connector_in_the_agents_order() {
        let (dir, env) = fake(
            "order",
            r#"[ "$3" = "claude.ai Slack" ] && sleep 30
echo "No MCP server named \"$3\". Configured servers: claude.ai Figma" >&2
exit 1"#,
        );

        let verdict = check(
            &names(&["Slack", "Linear", "Figma"]),
            &dir,
            &env,
            short(1),
            "then resume the task",
        );

        assert_eq!(
            verdict,
            Err((
                "Slack".to_owned(),
                "cannot check its connector Slack: claude mcp get \"claude.ai Slack\" did not answer within 1s".to_owned()
            ))
        );
        assert_eq!(
            asked(&dir),
            ["claude.ai Linear", "claude.ai Slack", "claude.ai Slack"],
            "no connector starts once Linear is found missing"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// Calls `before_run` for task 1 until its check ends.
    fn settle(probes: &mut Probes, account: Account, home: &Path, env: &Env) -> Before {
        let connectors = names(&["Linear"]);
        loop {
            let before = probes.before_run(1, ("a", &connectors), (account, true), home, env);
            if !matches!(before, Before::Waits) || !probes.checks.contains_key(&1) {
                return before;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_connector_main_found_is_checked_again_on_another_account() {
        let (dir, env) = fake(
            "per-account",
            r#"echo "${CLAUDE_CONFIG_DIR-unset}" >> "$D/dirs"
case "$3" in *"(2)") echo "No MCP server named \"$3\". Configured servers: claude.ai Linear" >&2; exit 1 ;; esac"#,
        );
        let mut probes = Probes::default();
        let main = Account {
            name: "main",
            dir: None,
        };
        let folder = dir.join("second");
        let second = Account {
            name: "second",
            dir: Some(&folder),
        };

        assert!(matches!(settle(&mut probes, main, &dir, &env), Before::Go));
        assert!(matches!(settle(&mut probes, main, &dir, &env), Before::Go));
        assert!(matches!(
            settle(&mut probes, second, &dir, &env),
            Before::Go
        ));

        let dirs = fs::read_to_string(dir.join("dirs")).unwrap();
        let second_dir = folder.display().to_string();
        assert_eq!(
            dirs.lines().collect::<Vec<_>>(),
            ["unset", "unset", second_dir.as_str(), second_dir.as_str()],
            "main's second run asks nothing, and second asks its own folder"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_connector_missing_on_another_account_skips_it_and_blocks_on_main() {
        let (dir, env) = fake(
            "skips",
            r#"echo "No MCP server named \"$3\". Configured servers: claude.ai Figma" >&2; exit 1"#,
        );
        let mut probes = Probes::default();
        let folder = dir.join("second");
        let second = Account {
            name: "second",
            dir: Some(&folder),
        };
        let Before::Skipped(reason) = settle(&mut probes, second, &dir, &env) else {
            panic!("a fresh session on second skips it");
        };
        assert!(
            reason.starts_with("account second for agent a: names connector Linear, which"),
            "{reason}"
        );
        let skips = crate::plan_usage::skips::current(&dir, priory_runtime::clock::wall());
        assert_eq!(
            skips
                .iter()
                .map(|skip| (skip.account.as_str(), skip.connector.as_str()))
                .collect::<Vec<_>>(),
            [("second", "Linear")]
        );

        let main = Account {
            name: "main",
            dir: None,
        };
        assert!(matches!(
            settle(&mut probes, main, &dir, &env),
            Before::Blocked(_)
        ));
        let _ = fs::remove_dir_all(&dir);
    }
}
