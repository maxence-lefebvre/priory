//! A person's preview of a task's app: `priory preview TASK` starts the factory's `[preview]`
//! command in the task's worktree, and the daemon serves it behind a secret until 15 minutes pass
//! without a request, the task ends, or the person stops it (docs/daemon/previews.md).

use crate::room::{Need, Share};
use priory_factory::factory::Factory;
use priory_runtime::preview::{self as proxy, App, Proxy};
use priory_runtime::{runtime, script};
use rusqlite::{Connection, OptionalExtension, params};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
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
    let found: Option<(String, Option<String>, String)> = db
        .query_row(
            "SELECT state, worktree, workflow FROM tasks WHERE id = ?1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((state, worktree, workflow)) = found else {
        return Ok(Err(format!("no task {task}")));
    };
    if let Some(why) = ended(&state, worktree.as_deref()) {
        return Ok(Err(format!("task {task} {why}")));
    }
    let Some(found) = factory.workflows.get(&workflow) else {
        return Ok(Err(format!(
            "task {task}'s workflow {workflow} is no longer in the factory, so nothing says how its app may run"
        )));
    };
    if found.value.sandbox.is_some() {
        return Ok(Err(format!(
            "task {task}'s workflow {workflow} runs in a sandbox, and a preview has no jail: it would run the app outside it"
        )));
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
    /// Its systemd scope, which holds every process of the app, even one that left its group.
    unit: String,
    /// Its empty home and its log, removed once it stops.
    files: [PathBuf; 2],
    /// The app's port on loopback, and whether it answered there yet.
    port: u16,
    answered: bool,
    started: Instant,
}

/// How long an app gets to listen on its port.
const ANSWER: Duration = Duration::from_secs(60);

/// Why a preview whose command exited stopped.
const ENDED: &str = "its command ended";

impl Live {
    /// Ends the app and the proxy, removes the preview's files, and records why it stopped. The
    /// reason ends with the app's last line when its command ended, unless it holds a secret.
    fn end(self, db: &Connection, factory: &Factory, why: &str) -> rusqlite::Result<()> {
        let mut app = self.app;
        app.stop();
        let _ = priory_runtime::slice::signal(&self.unit, "KILL");
        drop(self.proxy);
        let mut why = why.to_owned();
        if why == ENDED
            && let Some(line) = app.last_line(Duration::from_secs(1))
            && crate::evidence::holds(&[line.as_bytes()], &crate::evidence::secrets(factory))
                .is_none()
        {
            why = format!("{why}: {line}");
        }
        let [home, log] = &self.files;
        let _ = std::fs::remove_dir_all(home);
        let _ = std::fs::remove_file(log);
        stopped(db, self.id, &why)
    }
}

/// A preview a person asked for, as its row reads: its id, task and key, and the task's worktree
/// and repo.
type Row = (i64, i64, String, Option<String>, Option<String>);

/// A preview to start.
struct Wanted<'a> {
    id: i64,
    task: i64,
    key: &'a str,
    worktree: Option<String>,
    repo: Option<&'a str>,
}

/// Stops the preview that should end, and starts the one a person asked for. `scope` is the
/// command that starts a process in a scope of the agents' slice, empty with no systemd user
/// manager, when no preview starts.
pub(crate) fn tick(
    db: &mut Connection,
    factory: &Factory,
    home: &Path,
    scope: &[String],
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
            _ if live.app.ended() => Some(ENDED.to_owned()),
            _ if !live.answered && live.started.elapsed() >= ANSWER => Some(format!(
                "its command did not listen on the port PORT names within {} seconds",
                ANSWER.as_secs()
            )),
            _ => match ended(&task_state, worktree.as_deref()) {
                Some(why) => Some(format!("task {} {why}", live.task)),
                None => idle(live.proxy.last(), Instant::now()),
            },
        };
        if let Some(why) = why {
            let live = previews.live.take().expect("a live preview");
            live.end(db, factory, &why)?;
        } else if !live.answered
            && TcpStream::connect_timeout(
                &(Ipv4Addr::LOCALHOST, live.port).into(),
                Duration::from_millis(50),
            )
            .is_ok()
        {
            live.answered = true;
            db.execute(
                &format!("UPDATE previews SET answered = {NOW} WHERE id = ?1"),
                [live.id],
            )?;
        }
    }
    if previews.live.is_some() {
        return Ok(());
    }
    let wanted: Option<Row> = db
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
    let wanted = Wanted {
        id,
        task,
        key: &key,
        worktree,
        repo: repo.as_deref(),
    };
    match start(factory, home, scope, wanted) {
        Ok(live) => {
            let pid = live.app.pid();
            db.execute(
                &format!(
                    "UPDATE previews SET state = 'running', pid = ?2, pid_started = ?3, unit = ?4,
                       started = {NOW} WHERE id = ?1"
                ),
                params![id, pid, crate::memory::start_time(pid), live.unit],
            )?;
            previews.live = Some(live);
        }
        Err(why) => stopped(db, id, &why)?,
    }
    Ok(())
}

/// Why a preview whose proxy last let bytes through at `last` ends at `now`, if it does.
fn idle(last: Instant, now: Instant) -> Option<String> {
    (now.saturating_duration_since(last) >= IDLE)
        .then(|| "no request came for 15 minutes".to_owned())
}

/// Ends each preview an earlier daemon left: its app's group, when its leader is still the
/// process that started then, and its scope. The daemon calls it before it reads a line, so a new
/// start never takes the row of a preview that is gone.
pub(crate) fn adopt(db: &Connection, home: &Path) -> rusqlite::Result<()> {
    type Left = (i64, Option<u32>, Option<i64>, Option<String>);
    let left: Vec<Left> = db
        .prepare(
            "SELECT id, pid, pid_started, unit FROM previews
             WHERE state IN ('wanted', 'running', 'stopping')",
        )?
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (id, pid, started, unit) in left {
        if let (Some(pid), Some(started)) = (pid, started)
            && crate::memory::started(pid) == Ok(Some(started))
        {
            script::kill(pid);
        }
        if let Some(unit) = unit {
            let _ = priory_runtime::slice::signal(&unit, "KILL");
        }
        let folder = home.join(DIR);
        let _ = std::fs::remove_dir_all(folder.join(format!("{id}.home")));
        let _ = std::fs::remove_file(folder.join(format!("{id}.log")));
        stopped(db, id, "the daemon stopped")?;
    }
    Ok(())
}

fn stopped(db: &Connection, id: i64, why: &str) -> rusqlite::Result<()> {
    eprintln!("priory daemon: preview {id} stopped: {why}");
    db.execute(
        &format!("UPDATE previews SET state = 'stopped', reason = ?2, ended = {NOW} WHERE id = ?1"),
        params![id, why],
    )
    .map(drop)
}

fn start(factory: &Factory, home: &Path, scope: &[String], wanted: Wanted) -> Result<Live, String> {
    let Wanted {
        id,
        task,
        key,
        worktree,
        repo,
    } = wanted;
    let preview = factory.preview().ok_or("the factory has no `[preview]`")?;
    let Some((ends, before)) = scope.split_last().filter(|(ends, _)| *ends == "--") else {
        return Err(
            "this runner has no systemd user manager, so the app could not run in a scope of the agents' slice, where a process it left behind could act as a person: Priory starts no preview here"
                .to_owned(),
        );
    };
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
    let log = folder.join(format!("{id}.log"));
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
        .set("PORT", port.to_string())
        .set(priory_runtime::peer::PREVIEW, id.to_string());
    for (name, value) in &given.given {
        env = env.set(name.as_str(), value.expose());
    }
    let unit = format!("priory-preview-{}.scope", uuid::Uuid::new_v4().simple());
    let mut scoped = before.to_vec();
    scoped.extend([format!("--unit={unit}"), ends.clone()]);
    let mut app = App::start(&scoped, &program, &worktree, &env, &log).inspect_err(|_| {
        let _ = std::fs::remove_dir_all(&own_home);
    })?;
    let proxy = match Proxy::serve(listener, port, digest) {
        Ok(proxy) => proxy,
        Err(why) => {
            app.stop();
            let _ = std::fs::remove_dir_all(&own_home);
            let _ = std::fs::remove_file(&log);
            return Err(format!("cannot serve the preview: {why}"));
        }
    };
    Ok(Live {
        id,
        task,
        key: key.to_owned(),
        app,
        proxy,
        unit,
        files: [own_home, log],
        port,
        answered: false,
        started: Instant::now(),
    })
}

/// How `task`'s newest preview stands, as `priory preview` waits for its app to answer.
pub enum Newest {
    /// The daemon has not started it, or its app does not answer yet.
    Starting,
    /// Its app answered on its port.
    Answered,
    /// It stopped, or stops, for this reason.
    Stopped(Option<String>),
}

/// How `task`'s newest preview stands, None when it has none.
pub fn newest(db: &Connection, task: i64) -> rusqlite::Result<Option<Newest>> {
    let row: Option<(String, Option<String>, Option<String>)> = db
        .query_row(
            "SELECT state, answered, reason FROM previews WHERE task = ?1 ORDER BY id DESC LIMIT 1",
            [task],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(row.map(|(state, answered, reason)| match state.as_str() {
        "stopping" | "stopped" => Newest::Stopped(reason),
        "running" if answered.is_some() => Newest::Answered,
        _ => Newest::Starting,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::CommandExt;

    #[test]
    fn a_preview_lives_until_15_minutes_pass_without_a_request() {
        let last = Instant::now();
        assert_eq!(idle(last, last + IDLE - Duration::from_secs(1)), None);
        assert!(idle(last, last + IDLE).is_some());
    }

    #[test]
    fn adopt_kills_a_stored_group_only_while_its_leader_is_the_process_that_started() {
        let db = crate::state::memory();
        let home = Path::new("/nonexistent/priory-home");
        let mut other = std::process::Command::new("sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = other.id();
        let started = crate::memory::start_time(pid).expect("a start time");
        db.execute(
            "INSERT INTO previews (task, key, state, pid, pid_started) VALUES (1, 'k', 'running', ?1, ?2)",
            params![pid, started - 1],
        )
        .unwrap();

        adopt(&db, home).unwrap();

        std::thread::sleep(Duration::from_millis(200));
        assert!(
            matches!(other.try_wait(), Ok(None)),
            "a reused pid's group was killed"
        );
        let reason: String = db
            .query_row("SELECT reason FROM previews WHERE pid = ?1", [pid], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(reason, "the daemon stopped");

        db.execute(
            "INSERT INTO previews (task, key, state, pid, pid_started) VALUES (1, 'k', 'running', ?1, ?2)",
            params![pid, started],
        )
        .unwrap();
        adopt(&db, home).unwrap();
        let ended = other.wait().unwrap();
        assert!(!ended.success(), "{ended:?}");
    }

    #[test]
    fn a_task_of_a_sandboxed_or_a_removed_workflow_gets_no_preview() {
        let dir = std::env::temp_dir().join(format!("priory-preview-jail-{}", std::process::id()));
        let step = "start = \"implement\"\n\n[[steps]]\nid = \"implement\"\ndecides = \"model\"\nagent = \"implementer\"\nprompt = \"Do it.\"\neffect = \"reversible\"\nnext = { passed = \"done\", failed = \"stop\" }\n";
        let jailed = format!("sandbox = \"jail\"\n{step}");
        let files = [
            (
                "factory.toml",
                "name = \"demo\"\n\n[sandboxes.jail]\nkind = \"bwrap\"\n\n[preview]\ncommand = \"app\"\nlisten = \"127.0.0.1:7350\"\n",
            ),
            (
                "agents/implementer.md",
                "+++\ndescription = \"Implements.\"\nharness = \"claude-code\"\n+++\nWork.\n",
            ),
            ("workflows/build.toml", step),
            ("workflows/jailed.toml", &jailed),
        ];
        for (path, text) in files {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let factory = priory_factory::factory::load(&dir).0;
        assert!(
            factory
                .workflows
                .get("jailed")
                .is_some_and(|w| w.value.sandbox.is_some())
        );
        let mut db = crate::state::memory();
        for (key, workflow) in [("cli:a", "jailed"), ("cli:b", "gone")] {
            db.execute(
                "INSERT INTO tasks
                   (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered, worktree)
                 VALUES (?1, ?2, 'implement', 'running', 'now', 'cli', 0, 'cli', 'a',
                   strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?3)",
                params![key, workflow, dir.display().to_string()],
            )
            .unwrap();
        }
        let asked = |task| Line {
            preview: Asked { task, stop: false },
        };

        let jailed = apply(&mut db, &asked(1), &factory, None).unwrap();
        let gone = apply(&mut db, &asked(2), &factory, None).unwrap();

        assert_eq!(
            jailed,
            Err("task 1's workflow jailed runs in a sandbox, and a preview has no jail: it would run the app outside it".to_owned())
        );
        assert_eq!(
            gone,
            Err("task 2's workflow gone is no longer in the factory, so nothing says how its app may run".to_owned())
        );
        let rows: i64 = db
            .query_row("SELECT count(*) FROM previews", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_key_reads_back_from_its_hex() {
        let digest = proxy::digest("a-secret");
        assert_eq!(key_of(&hex(&digest)), Some(digest));
        assert_eq!(key_of("zz"), None);
    }
}
