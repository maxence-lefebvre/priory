//! Whether the claude.ai account a runner's `claude` signs in with has the connectors an agent
//! names. Before such an agent's run starts, a background check asks `claude mcp get` for each
//! one, so a missing or doubled connector blocks the task with a reason instead of leaving the
//! agent without its tools.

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

/// What a check found wrong, as the end of a block reason after `agent <name> `.
type Verdict = Result<(), String>;

/// A check of one task's connectors, which a thread fills in.
struct Check {
    connectors: Vec<String>,
    verdict: Arc<Mutex<Option<Verdict>>>,
}

/// The checks under way, by task, and when each connector was last found.
#[derive(Default)]
pub struct Probes {
    checks: HashMap<i64, Check>,
    found: HashMap<String, Instant>,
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

    /// Looks at the `connectors` agent `agent` names for `task`'s run in `dir`, and starts a check
    /// of those not found lately, with `env`.
    pub(crate) fn before_run(
        &mut self,
        task: i64,
        agent: &str,
        connectors: &[String],
        dir: &Path,
        env: &Env,
    ) -> Before {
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
            if let Err(reason) = verdict {
                return Before::Blocked(format!("agent {agent} {reason}"));
            }
            for name in check.connectors {
                self.found.insert(name, priory_runtime::clock::instant());
            }
        }
        let unchecked: Vec<String> = connectors
            .iter()
            .filter(|name| {
                self.found
                    .get(*name)
                    .is_none_or(|at| priory_runtime::clock::since(*at) >= FOUND_FOR)
            })
            .cloned()
            .collect();
        if unchecked.is_empty() {
            return Before::Go;
        }
        let verdict = Arc::new(Mutex::new(None));
        let (filled, names, dir) = (verdict.clone(), unchecked.clone(), dir.to_path_buf());
        let (env, limits) = (env.clone(), self.limits);
        priory_runtime::clock::spawn(move || {
            let found = check(&names, &dir, &env, limits);
            if let Ok(mut verdict) = filled.lock() {
                *verdict = Some(found);
            }
        });
        self.checks.insert(
            task,
            Check {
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
/// other would give, since names start in that order.
fn check(names: &[String], dir: &Path, env: &Env, limits: Limits) -> Verdict {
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
                    let verdict = check_one(&names[index], dir, env, limits);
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
fn check_one(name: &str, dir: &Path, env: &Env, limits: Limits) -> Verdict {
    let server = servers::connector_server(name);
    let twin = format!("{server} (2)");
    if !finds(name, &server, false, dir, env, limits)? {
        return Err(format!(
            "names connector {name}, which the claude.ai account that claude signs in with on this runner does not have: connect it in claude.ai under Settings, Connectors, then resume the task"
        ));
    }
    if finds(name, &twin, true, dir, env, limits)? {
        return Err(format!(
            "names connector {name}, which the claude.ai account holds twice, as {server} and {twin}: rename one in claude.ai, then resume the task"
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
) -> Result<bool, String> {
    let (mut tries, mut timed_out) = (1, 0);
    loop {
        let failed = match runtime::claude_finds(dir, server, env, limits.timeout) {
            Ok(Lookup::NoConnectors) => "lists no claude.ai connector, so claude on this runner could not load the account's connector list or the account has none: check claude's sign-in and network, then resume the task".to_owned(),
            Ok(Lookup::Cut) if loaded => return Ok(false),
            Ok(Lookup::Cut) => "did not find it, and its list of servers is cut before any claude.ai connector: run claude mcp list on this runner to see whether the account has it, then resume the task".to_owned(),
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

        let verdict = check(&names(&["Linear"]), &dir, &env, short(1));

        assert_eq!(
            verdict,
            Err("cannot check its connector Linear: claude mcp get \"claude.ai Linear\" did not answer within 1s".to_owned())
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

        let verdict = check(&names(&["Linear", "Slack"]), &dir, &env, short(20));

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

        let verdict = check(&names(&["Figma", "Linear", "Slack"]), &dir, &env, short(1));

        assert_eq!(
            verdict,
            Err("cannot check its connector Figma: claude mcp get \"claude.ai Figma\" did not answer within 1s".to_owned())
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

        let verdict = check(&names(&["Linear"]), &dir, &env, short(1));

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

        let verdict = check(&names(&["Slack", "Linear", "Figma"]), &dir, &env, short(1));

        assert_eq!(
            verdict,
            Err("cannot check its connector Slack: claude mcp get \"claude.ai Slack\" did not answer within 1s".to_owned())
        );
        assert_eq!(
            asked(&dir),
            ["claude.ai Linear", "claude.ai Slack", "claude.ai Slack"],
            "no connector starts once Linear is found missing"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
