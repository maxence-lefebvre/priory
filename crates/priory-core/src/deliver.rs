//! Delivers the answer of an ask from a session Priory did not start, through the factory's
//! `deliver` command. A delivery is a row of `deliveries`, stored with the answer.

use crate::listing::ASK_ID;
use crate::memory;
use priory_factory::factory::Factory;
use priory_runtime::script::{self, Script};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long one delivery may run: `hc send` alone waits up to a minute for a person's draft.
const TIMEOUT: Duration = Duration::from_secs(180);
/// How many times a delivery runs its command before it fails.
const TRIES: i64 = 5;
/// How long the delivery of an ask a session follows as an MCP task waits for that session's poll
/// to collect it: 3 poll intervals. Past it, the session is taken to be gone.
pub(crate) const COLLECT_SECONDS: u64 = 3 * priory_runtime::mcp::tasks::POLL_MS / 1000;

/// Stores the delivery of ask `ask`'s answer, or of its dismissal when `answer` is none, if the
/// factory delivers answers and the ask is an outside one with a session. `by` is who decided, as
/// `answered_by` holds it; `None` is a person.
pub(crate) fn queue(
    db: &Connection,
    ask: i64,
    answer: Option<&str>,
    by: Option<&str>,
    factory: &Factory,
) -> rusqlite::Result<()> {
    if factory.deliver().is_none() {
        return Ok(());
    }
    let queued = db.execute(
        "INSERT INTO deliveries (ask, revision, session, answer)
         SELECT id, revision, session, ?2 FROM asks
         WHERE id = ?1 AND kind = 'outside' AND session IS NOT NULL",
        params![ask, answer],
    )?;
    if queued == 1 {
        let delivery = db.last_insert_rowid();
        db.execute(
            "INSERT INTO delivery_answerers (delivery, by) VALUES (?1, ?2)",
            params![delivery, answerer(by)],
        )?;
        db.execute(
            &format!(
                "UPDATE deliveries SET due = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '+{COLLECT_SECONDS} seconds')
                 WHERE id = ?1 AND EXISTS (SELECT 1 FROM ask_tasks
                   WHERE ask_tasks.ask = deliveries.ask AND ask_tasks.cancelled IS NULL)"
            ),
            [delivery],
        )?;
    }
    Ok(())
}

/// Who decided, at the start of a sentence, as `adapters/herdr/deliver` words `PRIORY_ANSWERED_BY`.
pub(crate) fn decider(by: Option<&str>) -> String {
    let by = answerer(by);
    let (kind, name) = by.split_once(':').unwrap_or((by, ""));
    match (kind, name) {
        ("session", name) if !name.is_empty() => format!("Session {name}"),
        ("agent", name) if !name.is_empty() => format!("Lead {name}"),
        ("autopilot", _) => "Autopilot".to_owned(),
        ("auto", _) => "Priory's auto answer".to_owned(),
        _ => "A person".to_owned(),
    }
}

/// The message `adapters/herdr/deliver` types for ask `name`'s answer, or its dismissal when
/// `answer` is none, decided by `by`.
pub(crate) fn message(name: &str, revision: i64, answer: Option<&str>, by: Option<&str>) -> String {
    let by = decider(by);
    match answer {
        Some(answer) => format!("{by} answered ask {name} (revision {revision}): {answer}"),
        None => format!("{by} dismissed ask {name} without an answer. Continue your task."),
    }
}

/// What `PRIORY_ANSWERED_BY` says of `by`: `session:<name>`, `agent:<name>`, `autopilot`, `auto`,
/// or `person` for anyone else, as `by_person` decides.
fn answerer(by: Option<&str>) -> &str {
    match by {
        Some(by)
            if by.starts_with(crate::tools::SESSION)
                || by.starts_with("agent:")
                || by == crate::tools::AUTO
                || by == crate::tools::AUTOPILOT =>
        {
            by
        }
        _ => "person",
    }
}

/// A person's `priory deliver ASK (--retry | --clear)` on the socket: `act` is `retry` or `clear`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub deliver: i64,
    pub act: Act,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Act {
    Retry,
    Clear,
}

/// Queues the failed latest delivery of an ask again with fresh tries, or clears it from the desk.
pub(crate) fn act(db: &Connection, line: &Line) -> rusqlite::Result<Result<String, String>> {
    let found: Option<(String, i64, String, i64, i64)> = db
        .query_row(
            &format!(
                "SELECT {ASK_ID}, deliveries.id, deliveries.state,
               deliveries.revision, asks.revision
             FROM asks JOIN deliveries ON deliveries.ask = asks.id
             WHERE asks.id = ?1 ORDER BY deliveries.id DESC LIMIT 1"
            ),
            [line.deliver],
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
    let Some((label, id, state, revision, current)) = found else {
        return Ok(Err(format!("ask {} has no delivery", line.deliver)));
    };
    if state != "failed" {
        return Ok(Err(format!("the delivery of {label} has not failed")));
    }
    if matches!(line.act, Act::Retry) && revision != current {
        return Ok(Err(format!(
            "the failed delivery of {label} is of revision {revision}, and the ask is at revision {current} now: answer it again"
        )));
    }
    let (sql, done) = match line.act {
        Act::Retry => (
            "UPDATE deliveries SET state = 'queued', tries = 0, error = NULL, ended = NULL,
               cleared = NULL, due = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?1",
            "is queued again",
        ),
        Act::Clear => (
            "UPDATE deliveries SET cleared = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?1",
            "is cleared from the desk",
        ),
    };
    db.execute(sql, [id])?;
    Ok(Ok(format!("the delivery of {label} {done}")))
}

/// Runs the command in `"$@"` and writes its exit code to the file `$0`, so a daemon that restarts
/// while it runs still learns how it ended. The arguments never pass through the shell's parser.
const WRAP: &str = r#""$@"; status=$?; echo "$status" > "$0"; exit "$status""#;

/// A delivery whose command runs: the daemon's own child, or one a stopped daemon started, which
/// is killed at `deadline`.
pub(crate) struct Delivering {
    id: i64,
    pid: u32,
    started: Option<i64>,
    script: Option<Script>,
    deadline: Instant,
}

/// The deliveries a stopped daemon left running, for [`tick`] to settle once their command ends.
pub(crate) fn adopt(db: &Connection) -> rusqlite::Result<Vec<Delivering>> {
    db.prepare(
        "SELECT id, pid, pid_started,
           max(0, ?1 - (unixepoch('now') - coalesce(unixepoch(attempted), 0)))
         FROM deliveries WHERE state = 'running'",
    )?
    .query_map([TIMEOUT.as_secs() as i64], |row| {
        Ok(Delivering {
            id: row.get(0)?,
            pid: row.get::<_, Option<u32>>(1)?.unwrap_or_default(),
            started: row.get(2)?,
            script: None,
            deadline: priory_runtime::clock::stopwatch()
                + Duration::from_secs(row.get::<_, u32>(3)?.into()),
        })
    })?
    .collect()
}

/// A due delivery: its id, ask name, revision, session, answer and who decided.
type Due = (i64, String, i64, String, Option<String>, Option<String>);

/// Settles the deliveries whose command ended, then starts the due ones.
pub(crate) fn tick(
    db: &Connection,
    factory: &Factory,
    home: &Path,
    running: &mut Vec<Delivering>,
) -> rusqlite::Result<()> {
    let mut still = Vec::new();
    for mut delivering in running.drain(..) {
        let ended = match &mut delivering.script {
            Some(script) => script.poll(),
            None if delivering.started.is_some() => match memory::started(delivering.pid) {
                // A pid the kernel reused has another start time.
                Ok(now) if now == delivering.started => {
                    (priory_runtime::clock::stopwatch() >= delivering.deadline).then(|| {
                        script::kill(delivering.pid);
                        let output = script::collect(&file(home, delivering.id, "log"));
                        (script::timed_out(TIMEOUT), output)
                    })
                }
                // It may still run, and a kill needs proof that the pid is still its own.
                Err(_) if priory_runtime::clock::stopwatch() < delivering.deadline => None,
                _ => Some(adopted_status(home, delivering.id)),
            },
            None => Some(adopted_status(home, delivering.id)),
        };
        match ended {
            Some((status, output)) => settle(db, home, delivering.id, &status, &output)?,
            None => still.push(delivering),
        }
    }
    *running = still;
    let Some(deliver) = factory.deliver() else {
        return Ok(());
    };
    let due: Vec<Due> = db
        .prepare(
            "SELECT deliveries.id, asks.name, deliveries.revision, deliveries.session,
               deliveries.answer, delivery_answerers.by
             FROM deliveries JOIN asks ON asks.id = deliveries.ask
             LEFT JOIN delivery_answerers ON delivery_answerers.delivery = deliveries.id
             WHERE deliveries.state = 'queued'
               AND deliveries.due <= strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
             ORDER BY deliveries.id",
        )?
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (id, name, revision, session, answer, by) in due {
        // An earlier try's exit code would pass for this one's after a restart.
        match std::fs::remove_file(file(home, id, "status")) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                eprintln!("priory daemon: delivery {id} waits: {error}");
                continue;
            }
            _ => {}
        }
        db.execute(
            "UPDATE deliveries SET state = 'running', tries = tries + 1,
               attempted = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?1",
            [id],
        )?;
        let mut command = crate::secrets::daemon_env(factory).command("sh");
        command
            .args(["-c", WRAP])
            .arg(file(home, id, "status"))
            .arg(&deliver)
            .args([
                name.as_str(),
                &revision.to_string(),
                &session,
                if answer.is_some() {
                    "answered"
                } else {
                    "dismissed"
                },
                answer.as_deref().unwrap_or_default(),
            ]);
        // A delivery queued before schema 234 has none: the command then names no one.
        if let Some(by) = &by {
            command.env("PRIORY_ANSWERED_BY", by);
        }
        match script::spawn_command(command, &factory.dir, &file(home, id, "log"), TIMEOUT) {
            Ok(script) => {
                let (pid, started) = (script.pid(), memory::start_time(script.pid()));
                db.execute(
                    "UPDATE deliveries SET pid = ?2, pid_started = ?3 WHERE id = ?1",
                    params![id, pid, started],
                )?;
                running.push(Delivering {
                    id,
                    pid,
                    started,
                    script: Some(script),
                    deadline: priory_runtime::clock::stopwatch() + TIMEOUT,
                });
            }
            Err(error) => settle(db, home, id, &format!("cannot start: {error}"), "")?,
        }
    }
    Ok(())
}

/// How the command of an adopted delivery ended, from its status file and log.
fn adopted_status(home: &Path, id: i64) -> (String, String) {
    let code = std::fs::read_to_string(file(home, id, "status")).ok();
    let status = code.map_or_else(
        || INTERRUPTED.to_owned(),
        |code| format!("exit {}", code.trim()),
    );
    (status, script::collect(&file(home, id, "log")))
}

/// Why a delivery whose command left no exit code failed without another try.
const INTERRUPTED: &str =
    "a daemon restart interrupted its command, which may have reached the session";

/// Records how delivery `id`'s command ended, from its status and output. A failed try is tried
/// again 1, 2, then 4 and 8 seconds later; the last one fails the delivery. An interrupted or
/// timed-out one fails at once, since another try could deliver the answer twice.
fn settle(
    db: &Connection,
    home: &Path,
    id: i64,
    status: &str,
    output: &str,
) -> rusqlite::Result<()> {
    record(db, id, status, output)?;
    // Only once the state is stored, so a crash before it still finds the exit code.
    let _ = std::fs::remove_file(file(home, id, "status"));
    Ok(())
}

fn record(db: &Connection, id: i64, status: &str, output: &str) -> rusqlite::Result<()> {
    let timed_out = script::timed_out(TIMEOUT);
    let killed = format!("{timed_out}, so its command may have reached the session");
    let status = if status == timed_out { &killed } else { status };
    let last = status == INTERRUPTED || status == killed;
    if status == "exit 0" {
        db.execute(
            "UPDATE deliveries SET state = 'delivered', error = NULL,
               ended = strftime('%Y-%m-%dT%H:%M:%SZ', 'now') WHERE id = ?1",
            [id],
        )?;
        return Ok(());
    }
    let error = [status, output]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(": ");
    let tx = db.unchecked_transaction()?;
    tx.execute(
        "UPDATE deliveries SET error = ?2,
           state = CASE WHEN tries >= ?3 OR ?4 THEN 'failed' ELSE 'queued' END,
           ended = CASE WHEN tries >= ?3 OR ?4 THEN strftime('%Y-%m-%dT%H:%M:%SZ', 'now') END,
           due = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', (1 << (tries - 1)) || ' seconds')
         WHERE id = ?1",
        params![id, error, TRIES, last],
    )?;
    // A failed delivery is an alarm: a browser hears of it as of a task that stopped.
    tx.execute(
        "INSERT INTO push_queue (kind, item, state) SELECT 'alarm', id, 'delivery'
         FROM deliveries WHERE id = ?1 AND state = 'failed'
           AND EXISTS (SELECT 1 FROM push_subscriptions)",
        [id],
    )?;
    tx.commit()
}

/// Delivery `id`'s file with `extension`: `log` for its command's output, `status` for its exit code.
fn file(home: &Path, id: i64, extension: &str) -> PathBuf {
    home.join("deliveries").join(format!("{id}.{extension}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A running first try of the delivery of outside ask `name`, asked from session `worker`.
    fn running(db: &Connection, name: &str) -> i64 {
        db.execute(
            "INSERT INTO asks (task, step, kind, question, options, name, session)
             VALUES (NULL, 'ask', 'outside', 'Ship?', '[]', ?1, 'worker')",
            [name],
        )
        .unwrap();
        db.execute(
            "INSERT INTO deliveries (ask, revision, session, answer, state, tries)
             VALUES (?1, 1, 'worker', 'ship', 'running', 1)",
            [db.last_insert_rowid()],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    fn ended(db: &Connection, id: i64) -> (String, i64, Option<String>) {
        db.query_row(
            "SELECT state, tries, error FROM deliveries WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
    }

    #[test]
    fn a_failed_delivery_queues_a_push_while_a_browser_subscribes() {
        let db = crate::state::memory();
        let home = Path::new("no-delivery-files");
        let (unheard, heard) = (running(&db, "cache.ship"), running(&db, "cache.test"));
        settle(&db, home, unheard, INTERRUPTED, "").unwrap();
        db.execute(
            "INSERT INTO push_subscriptions (endpoint, p256dh, auth) VALUES ('e', '', '')",
            [],
        )
        .unwrap();

        settle(&db, home, heard, "exit 3", "hc is down").unwrap();
        settle(&db, home, heard, INTERRUPTED, "").unwrap();

        let queued: Vec<(String, i64, String)> = db
            .prepare("SELECT kind, item, state FROM push_queue")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(queued, [("alarm".to_owned(), heard, "delivery".to_owned())]);
    }

    #[test]
    fn a_timed_out_delivery_fails_after_one_try_and_a_failed_exit_is_tried_again() {
        let db = crate::state::memory();
        let home = Path::new("no-delivery-files");
        let (killed, exited) = (running(&db, "cache.ship"), running(&db, "cache.test"));

        settle(&db, home, killed, &script::timed_out(TIMEOUT), "sending").unwrap();
        settle(&db, home, exited, "exit 3", "hc is down").unwrap();

        let error = "timed out after 180s, so its command may have reached the session: sending";
        assert_eq!(
            ended(&db, killed),
            ("failed".to_owned(), 1, Some(error.to_owned()))
        );
        assert_eq!(
            ended(&db, exited),
            (
                "queued".to_owned(),
                1,
                Some("exit 3: hc is down".to_owned())
            )
        );
        let desk = crate::listing::desk(&db, home, true, priory_runtime::clock::wall()).unwrap();
        let lines: Vec<&str> = desk["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "delivery")
            .map(|item| item["what"].as_str().unwrap())
            .collect();
        assert_eq!(
            lines,
            [format!(
                "the answer did not reach worker after 1 try: {error}"
            )]
        );
    }
}
