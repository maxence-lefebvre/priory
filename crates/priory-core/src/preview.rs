//! A person's preview of a task's app: `priory preview TASK` starts the factory's `[preview]`
//! command in the task's worktree, and the daemon serves it behind a secret until 15 minutes pass
//! without a request, the task ends, or the person stops it (docs/daemon/previews.md).

use crate::room::{Need, Share};
use priory_factory::factory::Factory;
use priory_runtime::preview::{self as proxy, App, Proxy};
use priory_runtime::{runtime, script};
use rusqlite::{Connection, OptionalExtension, params};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a preview lives without a request.
pub const IDLE: Duration = Duration::from_secs(15 * 60);
/// What a preview needs of the room: one app, with no worktree of its own.
const NEED: Need = Need {
    memory: 1 << 30,
    disk: 0,
};
const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";
/// Where previews keep their logs and empty homes, under `PRIORY_HOME`.
const DIR: &str = "previews";

/// `priory preview`'s socket line.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub preview: Asked,
}

/// What a person asks of a task's preview.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    pub task: i64,
    /// Stops it instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stop: bool,
}

/// Starts or stops a task's preview for a person, or says why not. A start answers the address,
/// with a new secret each time: the address an earlier start printed stops working.
pub(crate) fn apply(
    db: &mut Connection,
    line: &Line,
    factory: &Factory,
    machine: Option<&str>,
) -> rusqlite::Result<Result<String, String>> {
    let task = line.preview.task;
    let Some(preview) = factory.preview() else {
        return Ok(Err(
            "the factory has no `[preview]` table: add one to factory.toml to preview a task"
                .to_owned(),
        ));
    };
    if line.preview.stop {
        let stopped = db.execute(
            "UPDATE previews SET state = 'stopping'
             WHERE task = ?1 AND state IN ('wanted', 'running')",
            [task],
        )?;
        return Ok(match stopped {
            0 => Err(format!("task {task} has no preview running")),
            _ => Ok(format!("task {task}'s preview stops")),
        });
    }
    let found: Option<(String, Option<String>)> = db
        .query_row(
            "SELECT state, worktree FROM tasks WHERE id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((state, worktree)) = found else {
        return Ok(Err(format!("no task {task}")));
    };
    if let Some(why) = ended(&state, worktree.as_deref()) {
        return Ok(Err(format!("task {task} {why}")));
    }
    let live: Option<(i64, i64)> = db
        .query_row(
            "SELECT id, task FROM previews WHERE state IN ('wanted', 'running')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let secret = proxy::secret();
    let key = hex(&proxy::digest(&secret));
    match live {
        Some((_, other)) if other != task => {
            return Ok(Err(format!(
                "task {other}'s preview runs: stop it with `priory preview {other} --stop` first"
            )));
        }
        Some((id, _)) => {
            db.execute(
                "UPDATE previews SET key = ?2 WHERE id = ?1",
                params![id, key],
            )?;
        }
        None => {
            let promised = crate::state::promised(db, factory)?;
            let share = Share::of(factory, machine);
            let short = match priory_runtime::room::measure(&runtime::home()) {
                Ok(room) => {
                    crate::room::wait(&room, &share, promised, NEED).map(|short| short.reason)
                }
                Err(error) => Some(format!("waits for room: {error}")),
            };
            if let Some(reason) = short {
                return Ok(Err(format!(
                    "task {task}'s preview needs 1 GB of memory, and the room check {reason}"
                )));
            }
            db.execute(
                "INSERT INTO previews (task, key) VALUES (?1, ?2)",
                params![task, key],
            )?;
        }
    }
    Ok(Ok(format!(
        "http://{}{}{secret}\nTask {task}'s preview stops after 15 minutes without a request, when the task ends, or with `priory preview {task} --stop`.",
        preview.listen,
        proxy::ENTER
    )))
}

/// Why a task in `state` with `worktree` has no app to preview, if it has none.
fn ended(state: &str, worktree: Option<&str>) -> Option<String> {
    if matches!(state, "done" | "failed" | "dropped") {
        return Some(format!("is {state}"));
    }
    match worktree {
        Some(worktree) if Path::new(worktree).is_dir() => None,
        _ => Some("has no worktree on this runner".to_owned()),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn key_of(text: &str) -> Option<[u8; 32]> {
    let mut key = [0; 32];
    for (at, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(at * 2..at * 2 + 2)?, 16).ok()?;
    }
    Some(key)
}

/// The preview that runs now, at most one.
#[derive(Default)]
pub struct Previews {
    live: Option<Live>,
}

struct Live {
    id: i64,
    task: i64,
    key: String,
    app: App,
    proxy: Proxy,
}

/// A preview a person asked for: its id, task and key, and the task's worktree and repo.
type Wanted = (i64, i64, String, Option<String>, Option<String>);

/// Stops the preview that should end, and starts the one a person asked for.
pub(crate) fn tick(
    db: &mut Connection,
    factory: &Factory,
    home: &Path,
    previews: &mut Previews,
) -> rusqlite::Result<()> {
    if let Some(live) = previews.live.as_mut() {
        let (state, key, task_state, worktree): (String, String, String, Option<String>) = db
            .query_row(
                "SELECT previews.state, previews.key, tasks.state, tasks.worktree
                 FROM previews JOIN tasks ON tasks.id = previews.task WHERE previews.id = ?1",
                [live.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
        if key != live.key
            && let Some(digest) = key_of(&key)
        {
            live.proxy.rekey(digest);
            live.key = key;
        }
        let why = match () {
            _ if state == "stopping" => Some("a person stopped it".to_owned()),
            _ if factory.preview().is_none() => Some("the factory has no `[preview]`".to_owned()),
            _ if live.app.ended() => Some("its command ended".to_owned()),
            _ => match ended(&task_state, worktree.as_deref()) {
                Some(why) => Some(format!("task {} {why}", live.task)),
                None => idle(live.proxy.last(), Instant::now()),
            },
        };
        if let Some(why) = why {
            let live = previews.live.take().expect("a live preview");
            live.app.stop();
            drop(live.proxy);
            stopped(db, live.id, &why)?;
        }
    }
    if previews.live.is_some() {
        return Ok(());
    }
    let wanted: Option<Wanted> = db
        .query_row(
            "SELECT previews.id, previews.task, previews.key, tasks.worktree, tasks.repo
             FROM previews JOIN tasks ON tasks.id = previews.task
             WHERE previews.state = 'wanted' ORDER BY previews.id LIMIT 1",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()?;
    let Some((id, task, key, worktree, repo)) = wanted else {
        return Ok(());
    };
    match start(factory, home, id, task, &key, worktree, repo.as_deref()) {
        Ok(live) => {
            db.execute(
                &format!(
                    "UPDATE previews SET state = 'running', pid = ?2, started = {NOW} WHERE id = ?1"
                ),
                params![id, live.app.pid()],
            )?;
            previews.live = Some(live);
        }
        Err(why) => stopped(db, id, &why)?,
    }
    Ok(())
}

/// Why a preview whose proxy last let a request through at `last` ends at `now`, if it does.
fn idle(last: Instant, now: Instant) -> Option<String> {
    (now.saturating_duration_since(last) >= IDLE)
        .then(|| "no request came for 15 minutes".to_owned())
}

/// Ends each preview an earlier daemon left: its app's group, if any of it is left. The daemon
/// calls it before it reads a line, so a new start never takes the row of a preview that is gone.
pub(crate) fn adopt(db: &Connection) -> rusqlite::Result<()> {
    let left: Vec<(i64, Option<u32>)> = db
        .prepare("SELECT id, pid FROM previews WHERE state IN ('wanted', 'running', 'stopping')")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, pid) in left {
        if let Some(pid) = pid {
            script::kill(pid);
        }
        stopped(db, id, "the daemon stopped")?;
    }
    Ok(())
}

fn stopped(db: &Connection, id: i64, why: &str) -> rusqlite::Result<()> {
    db.execute(
        &format!("UPDATE previews SET state = 'stopped', reason = ?2, ended = {NOW} WHERE id = ?1"),
        params![id, why],
    )
    .map(drop)
}

fn start(
    factory: &Factory,
    home: &Path,
    id: i64,
    task: i64,
    key: &str,
    worktree: Option<String>,
    repo: Option<&str>,
) -> Result<Live, String> {
    let preview = factory.preview().ok_or("the factory has no `[preview]`")?;
    let program = priory_factory::rules::recorder(&factory.dir, &preview.command)
        .map_err(|why| format!("`[preview] command`: {why}"))?;
    let worktree = PathBuf::from(worktree.ok_or("the task has no worktree")?);
    let digest = key_of(key).ok_or("the preview's key does not read")?;
    let given = crate::secrets::resolve(factory, "[preview]", preview.secrets.as_deref(), repo)?;
    let listener = TcpListener::bind(preview.listen)
        .map_err(|why| format!("cannot listen on {}: {why}", preview.listen))?;
    let port = proxy::free_port().map_err(|why| format!("no free port for the app: {why}"))?;
    let folder = home.join(DIR);
    let own_home = folder.join(format!("{id}.home"));
    std::fs::create_dir_all(&own_home).map_err(|why| format!("{}: {why}", own_home.display()))?;
    let commit = runtime::run(runtime::git(&worktree).args(["rev-parse", "HEAD"]))
        .map(|head| head.trim().to_owned())
        .unwrap_or_default();
    let mut env = script::Env::cleared();
    for name in ["PATH", "LANG", "TERM"] {
        if let Some(value) = std::env::var_os(name) {
            env = env.set(name, value);
        }
    }
    env = env
        .set("HOME", own_home.as_os_str())
        .set("PRIORY_TASK", task.to_string())
        .set("PRIORY_COMMIT", commit)
        .set("PORT", port.to_string());
    for (name, value) in &given.given {
        env = env.set(name.as_str(), value.expose());
    }
    let app = App::start(&program, &worktree, &env, &folder.join(format!("{id}.log")))?;
    let proxy = match Proxy::serve(listener, port, digest) {
        Ok(proxy) => proxy,
        Err(why) => {
            app.stop();
            return Err(format!("cannot serve the preview: {why}"));
        }
    };
    Ok(Live {
        id,
        task,
        key: key.to_owned(),
        app,
        proxy,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_lives_until_15_minutes_pass_without_a_request() {
        let last = Instant::now();
        assert_eq!(idle(last, last + IDLE - Duration::from_secs(1)), None);
        assert!(idle(last, last + IDLE).is_some());
    }

    #[test]
    fn a_key_reads_back_from_its_hex() {
        let digest = proxy::digest("a-secret");
        assert_eq!(key_of(&hex(&digest)), Some(digest));
        assert_eq!(key_of("zz"), None);
    }
}
