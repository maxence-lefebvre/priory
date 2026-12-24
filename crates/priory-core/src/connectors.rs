//! Whether the claude.ai account a runner's `claude` signs in with has the connectors an agent
//! names. Before such an agent's run starts, a background check asks `claude mcp get` for each
//! one, so a missing or doubled connector blocks the task with a reason instead of leaving the
//! agent without its tools.

use priory_runtime::runtime::{self, Lookup, LookupFailure};
use priory_runtime::script::Env;
use priory_runtime::servers;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a found connector counts as found, so most runs start without a check.
const FOUND_FOR: Duration = Duration::from_secs(10 * 60);

/// How long a lookup may take, how often it is tried, and the pause after each failed try.
#[derive(Debug, Clone, Copy)]
struct Limits {
    /// How long one `claude mcp get` may take, with its fetch of the account's connector list.
    timeout: Duration,
    tries: u32,
    pause: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            timeout: Duration::from_secs(60),
            tries: 3,
            pause: Duration::from_secs(3),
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
                self.found.insert(name, Instant::now());
            }
        }
        let unchecked: Vec<String> = connectors
            .iter()
            .filter(|name| {
                self.found
                    .get(*name)
                    .is_none_or(|at| at.elapsed() >= FOUND_FOR)
            })
            .cloned()
            .collect();
        if unchecked.is_empty() {
            return Before::Go;
        }
        let verdict = Arc::new(Mutex::new(None));
        let (filled, names, dir) = (verdict.clone(), unchecked.clone(), dir.to_path_buf());
        let (env, limits) = (env.clone(), self.limits);
        std::thread::spawn(move || {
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

/// Asks `claude mcp get` in `dir` for each of `names`, all at once, and for a second connector of
/// that name, which Claude Code names `claude.ai <name> (2)`. Each call starts with `env`. The
/// verdict is that of the first name, in `names`' order, whose check found something wrong.
fn check(names: &[String], dir: &Path, env: &Env, limits: Limits) -> Verdict {
    std::thread::scope(|scope| {
        let checks: Vec<_> = names
            .iter()
            .map(|name| scope.spawn(move || check_one(name, dir, env, limits)))
            .collect();
        checks.into_iter().try_for_each(|check| {
            check.join().unwrap_or_else(|_| {
                Err("cannot check its connectors: a lookup panicked".to_owned())
            })
        })
    })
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
/// quickly or lists no claude.ai connector. A lookup that timed out is not asked again, since a
/// hung fetch would hang again. A failed list is never taken as an absent server. A list cut
/// before any connector counts as absent only once a lookup found the connector, `loaded`.
fn finds(
    name: &str,
    server: &str,
    loaded: bool,
    dir: &Path,
    env: &Env,
    limits: Limits,
) -> Result<bool, String> {
    let mut tries = 1;
    loop {
        let failed = match runtime::claude_finds(dir, server, env, limits.timeout) {
            Ok(Lookup::NoConnectors) => "lists no claude.ai connector, so claude on this runner could not load the account's connector list or the account has none: check claude's sign-in and network, then resume the task".to_owned(),
            Ok(Lookup::Cut) if loaded => return Ok(false),
            Ok(Lookup::Cut) => "did not find it, and its list of servers is cut before any claude.ai connector: run claude mcp list on this runner to see whether the account has it, then resume the task".to_owned(),
            Ok(Lookup::Found) => return Ok(true),
            Ok(Lookup::Absent) => return Ok(false),
            Err(failure @ LookupFailure::TimedOut(_)) => {
                return Err(format!(
                    "cannot check its connector {name}: claude mcp get \"{server}\" {failure}"
                ));
            }
            Err(LookupFailure::Failed(error)) => error,
        };
        if tries >= limits.tries {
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

    const SHORT: Limits = Limits {
        timeout: Duration::from_secs(1),
        tries: 3,
        pause: Duration::ZERO,
    };

    /// A folder whose `claude` logs each server it is asked for to `asked`, then runs `body`.
    fn fake(name: &str, body: &str) -> (PathBuf, Env) {
        let dir =
            std::env::temp_dir().join(format!("priory-connectors-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("claude");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$3\" >> \"{}/asked\"\n{body}\n",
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

    fn asked(dir: &Path) -> String {
        fs::read_to_string(dir.join("asked")).unwrap_or_default()
    }

    #[test]
    fn a_lookup_that_hangs_is_tried_once_and_three_hang_at_the_same_time() {
        let (dir, env) = fake("hang", "sleep 30");
        let names: Vec<String> = ["Linear", "Slack", "Figma"].map(String::from).to_vec();

        let started = Instant::now();
        let verdict = check(&names, &dir, &env, SHORT);

        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(
            verdict,
            Err("cannot check its connector Linear: claude mcp get \"claude.ai Linear\" did not answer within 1s".to_owned())
        );
        let asked = asked(&dir);
        let mut lines: Vec<&str> = asked.lines().collect();
        lines.sort_unstable();
        assert_eq!(
            lines,
            ["claude.ai Figma", "claude.ai Linear", "claude.ai Slack"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lookup_that_fails_once_then_answers_is_tried_twice_and_passes() {
        let (dir, env) = fake(
            "once",
            r#"[ "$(grep -c . "$(dirname "$0")/asked")" = 1 ] && exit 1
[ "$3" = "claude.ai Linear" ] && exit 0
echo "No MCP server named \"$3\". Configured servers: claude.ai Linear" >&2
exit 1"#,
        );

        let verdict = check(&["Linear".to_owned()], &dir, &env, SHORT);

        assert_eq!(verdict, Ok(()));
        assert_eq!(
            asked(&dir),
            "claude.ai Linear\nclaude.ai Linear\nclaude.ai Linear (2)\n"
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
            &["Slack".to_owned(), "Linear".to_owned()],
            &dir,
            &env,
            SHORT,
        );

        assert_eq!(
            verdict,
            Err("cannot check its connector Slack: claude mcp get \"claude.ai Slack\" did not answer within 1s".to_owned())
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
