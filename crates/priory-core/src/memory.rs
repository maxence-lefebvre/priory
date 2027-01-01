use crate::room::{self, Share};
use crate::state::{self, Grants};
use priory_factory::factory::Factory;
use priory_runtime::peer::{self, Peer};
use priory_runtime::room::{Room, TOOL, tool};
use priory_runtime::runtime::fed_within;
use rusqlite::{Connection, OptionalExtension, params};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

mod head;
mod parked;
mod taken;

pub(crate) use head::waits_for_log;
pub(crate) use parked::{answer, park, release_all};
pub(crate) use taken::{Taken, forget, gate_now};

/// A message from `priory memory acquire`, which waits for a memory grant by polling.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "memory", rename_all = "lowercase")]
pub enum Gate {
    /// Queues a grant of `bytes` for the process `pid`. `session` names its run only off Linux, where
    /// the daemon cannot read it from the sender.
    Acquire {
        bytes: u64,
        pid: u32,
        session: Option<String>,
        command: String,
    },
    Poll {
        grant: i64,
        /// How many seconds the command waited, when it gives up at the factory's limit.
        #[serde(default)]
        waited: Option<u64>,
        /// Whether the command waits for the reply until its grant is held, up to `parked::PARK`.
        /// A command from before it polls again at once.
        #[serde(default)]
        wait: bool,
    },
    /// Hands a held grant to the command's process `pid`, so it holds while the command runs even
    /// when `acquire` dies.
    Run { grant: i64, pid: u32 },
    /// Ends a grant. A waiting grant leaves its request time to a retry of its command.
    Release { grant: i64 },
}

/// Who sent a gate line, read once from its process. A grant belongs to the sender that acquired it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Sender {
    /// A process of the run whose session it is.
    Run(String),
    /// A process outside every run.
    Person,
    /// A process inside a run whose session the daemon cannot read, and why: it owns no grant.
    Stranger(String),
    /// Off Linux, where the daemon cannot read the sender: it owns every grant, as before senders
    /// were checked, and its `Acquire` names its own session.
    Unread,
}

impl Sender {
    /// The sender of a line from `peer`.
    pub(crate) fn of(peer: Peer) -> Sender {
        if peer == Peer::Unread && !cfg!(target_os = "linux") {
            return Sender::Unread;
        }
        match peer::session_of(peer) {
            Ok(Some(session)) => Sender::Run(session),
            Ok(None) => peer::refusal(peer).map_or(Sender::Person, Sender::Stranger),
            Err(why) => Sender::Stranger(why),
        }
    }

    /// Why this sender may not end, hand over or poll `grant`, whose owner is the run `owner`, or a
    /// person when it is None.
    fn refusal(&self, grant: i64, owner: Option<&str>) -> Option<String> {
        match (self, owner) {
            (Sender::Unread, _) | (Sender::Person, None) => None,
            (Sender::Run(session), Some(owner)) if session == owner => None,
            (Sender::Stranger(why), _) => Some(format!("grant {grant} is not yours: {why}")),
            (Sender::Run(_), Some(_)) => Some(format!("grant {grant} belongs to another run")),
            (Sender::Person, Some(_)) => Some(format!("grant {grant} belongs to a run")),
            (Sender::Run(_), None) => Some(format!("grant {grant} belongs to a person")),
        }
    }
}

/// Why `sender` may not touch `grant`, when the grant exists and is not its own.
fn foreign(db: &Connection, sender: &Sender, grant: i64) -> rusqlite::Result<Option<String>> {
    let owner: Option<Option<String>> = db
        .query_row(
            "SELECT owner.session FROM grants
             LEFT JOIN grant_owners AS owner ON owner.grant_id = grants.id WHERE grants.id = ?1",
            [grant],
            |row| row.get(0),
        )
        .optional()?;
    Ok(owner.and_then(|owner| sender.refusal(grant, owner.as_deref())))
}

/// What comes after the id in the reply to a poll whose wait passed the limit, before the reason.
pub const GAVE_UP: &str = " gave up: ";

/// Applies `gate` from `sender` and replies with the grant's id and state: `<id> held` or
/// `<id> waiting`, or `GAVE_UP` once a poll that still waits has waited `give_up_after`, which ends
/// the grant. A `Release`, `Run` or `Poll` of a grant `sender` does not own changes nothing.
pub(crate) fn gate(
    db: &mut Connection,
    gate: &Gate,
    sender: &Sender,
    factory: &Factory,
    share: &Share,
    give_up_after: Option<Duration>,
    taken: &mut Taken,
) -> rusqlite::Result<Result<String, String>> {
    if let Gate::Release { grant } | Gate::Run { grant, .. } | Gate::Poll { grant, .. } = gate
        && let Some(refused) = foreign(db, sender, *grant)?
    {
        return Ok(Err(refused));
    }
    match gate {
        Gate::Release { grant } => {
            end(db, *grant)?;
            Ok(Ok(format!("{grant} released")))
        }
        Gate::Run { grant, pid } => {
            let started = match started(*pid) {
                Ok(Some(started)) => started,
                Ok(None) => return Ok(Err(format!("process {pid} is not running"))),
                Err(error) => return Ok(Err(format!("cannot check process {pid}: {error}"))),
            };
            let tx = db.transaction()?;
            tx.execute(
                "UPDATE grants SET pid = ?2, started = ?3 WHERE id = ?1",
                params![grant, pid, started],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO grant_runs (grant_id) SELECT id FROM grants WHERE id = ?1",
                [grant],
            )?;
            tx.commit()?;
            // Its command takes memory from now on: the next line reads the room and it together.
            taken.forget();
            Ok(Ok(format!("{grant} held")))
        }
        Gate::Poll { grant, waited, .. } => {
            let measured = taken.room().is_ok();
            let reply = reply(db, *grant, factory, share, taken)?;
            match (waited, give_up_after, &reply) {
                (_, _, Ok(state)) if state.ends_with(" held") => Ok(reply),
                (Some(waited), Some(limit), _) if *waited >= limit.as_secs() => {
                    let why = gave_up(db, *grant, limit, measured)?;
                    // Ended before the reply, so no other poll can grant it after its command left.
                    end(db, *grant)?;
                    Ok(Ok(format!("{grant}{GAVE_UP}{why}")))
                }
                _ => Ok(reply),
            }
        }
        Gate::Acquire {
            bytes,
            pid,
            session,
            command,
        } => {
            let session = match sender {
                Sender::Run(session) => Some(session),
                Sender::Person => None,
                Sender::Stranger(why) => {
                    return Ok(Err(format!("cannot tell which run asks: {why}")));
                }
                Sender::Unread => session.as_ref(),
            };
            let started = match started(*pid) {
                Ok(Some(started)) => started,
                Ok(None) => return Ok(Err(format!("process {pid} is not running"))),
                Err(error) => return Ok(Err(format!("cannot check process {pid}: {error}"))),
            };
            let task: Option<i64> = db
                .query_row(
                    "SELECT task FROM runs WHERE session = ?1 AND ended IS NULL",
                    [session],
                    |row| row.get(0),
                )
                .optional()?;
            // An `acquire` that lost the reply asks again, and keeps its grant even once its run
            // ended, which is why `session` finds an ended run here and not for a new grant. A pid
            // alone does not name it: a nested `acquire` takes its parent's pid, and a jail numbers
            // its own.
            let asked: Option<i64> = db
                .query_row(
                    "SELECT id FROM grants WHERE pid = ?1 AND started = ?2 AND bytes = ?3
                       AND command = ?4 AND (SELECT session FROM grant_owners WHERE grant_id = grants.id) IS ?6
                       AND (task IS ?5
                         OR task = (SELECT task FROM runs WHERE session = ?6 ORDER BY id DESC))",
                    params![pid, started, *bytes as i64, command, task, session],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(grant) = asked {
                return reply(db, grant, factory, share, taken);
            }
            let room = match taken.room() {
                Ok(room) => room,
                Err(error) => return Ok(Err(format!("cannot measure room: {error}"))),
            };
            if *bytes as f64 > room::ceiling(&room, share) {
                return Ok(Err(format!(
                    "{:.1} GB never fits: this runner's agents may take {:.1} GB",
                    *bytes as f64 / GB,
                    room::ceiling(&room, share) / GB
                )));
            }
            // A killed waiter that no tick reclaimed yet must leave its lapse before this one takes it.
            reclaim_in(db, taken)?;
            let tx = db.transaction()?;
            tx.execute(
                "DELETE FROM lapses WHERE lapsed < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?1)",
                [LAPSE],
            )?;
            tx.execute(
                "INSERT INTO grants (bytes, pid, started, task, command, created)
                 VALUES (?1, ?2, ?3, ?4, ?5, coalesce(
                   (SELECT min(created) FROM lapses WHERE task = ?4 AND command = ?5 AND bytes = ?1),
                   strftime('%Y-%m-%dT%H:%M:%SZ', 'now')))",
                params![*bytes as i64, pid, started, task, command],
            )?;
            let grant = tx.last_insert_rowid();
            if let Some(session) = session {
                tx.execute(
                    "INSERT INTO grant_owners (grant_id, session) VALUES (?1, ?2)",
                    params![grant, session],
                )?;
            }
            tx.execute(
                "DELETE FROM lapses WHERE rowid = (SELECT rowid FROM lapses
                   WHERE task = ?1 AND command = ?2 AND bytes = ?3 ORDER BY created LIMIT 1)",
                params![task, command, *bytes as i64],
            )?;
            tx.commit()?;
            reply(db, grant, factory, share, taken)
        }
    }
}

/// Why the waiting `grant` gives up at `limit`, with the held and earlier waiting grants before it.
/// A grant that is gone already gave up, and its command lost that reply.
fn gave_up(
    db: &Connection,
    grant: i64,
    limit: Duration,
    measured: bool,
) -> rusqlite::Result<String> {
    let found: Option<(i64, i64)> = db
        .query_row(
            "SELECT bytes, (SELECT count(*) FROM grants AS other WHERE other.id != grants.id
           AND (other.state = 'held'
             OR (other.created, other.id) < (grants.created, grants.id)))
         FROM grants WHERE id = ?1",
            [grant],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let waited = format!(
        "waited {:#}",
        jiff::SignedDuration::from_secs(limit.as_secs() as i64)
    );
    let Some((bytes, ahead)) = found else {
        return Ok(waited);
    };
    let ahead = match ahead {
        0 if !measured => "while the room cannot be measured".to_owned(),
        0 => "with no grant ahead".to_owned(),
        1 => "behind 1 grant".to_owned(),
        count => format!("behind {count} grants"),
    };
    Ok(format!(
        "{waited} for {} GB {ahead}",
        (bytes as f64 / GB * 10.0).round() / 10.0,
    ))
}

/// How long the grant in the `grants` row has been in its state, such as `1h 51m`, `12m` or `40s`.
macro_rules! grant_age {
    () => {
        "(SELECT CASE WHEN age >= 3600 THEN printf('%dh %dm', age / 3600, age % 3600 / 60)
             WHEN age >= 60 THEN printf('%dm', age / 60) ELSE printf('%ds', age) END
           FROM (SELECT unixepoch('now')
             - unixepoch(coalesce(grants.granted, grants.created)) AS age))"
    };
}

/// A held grant that a person should look at: it is past an hour, the gate's default timeout, while
/// another waits. Priory keeps no usual time of a command to compare with.
macro_rules! grant_long {
    () => {
        "(grants.state = 'held'
           AND unixepoch('now') - unixepoch(coalesce(grants.granted, grants.created)) >= 3600
           AND EXISTS (SELECT 1 FROM grants AS other WHERE other.state = 'waiting'))"
    };
}
pub(crate) use {grant_age, grant_long};

/// The query of `priory memory`.
pub const LIST: &str = concat!(
    "SELECT id, task, state, printf('%.1f', bytes / 1073741824.0),
       replace(command, char(10), '\\n'), ",
    grant_age!(),
    ", pid, CASE WHEN ",
    grant_long!(),
    " THEN 'long' ELSE '-' END FROM grants ORDER BY created, id"
);

/// Grants what fits, then replies with `grant`'s state. An unmeasured room grants nothing.
fn reply(
    db: &Connection,
    grant: i64,
    factory: &Factory,
    share: &Share,
    taken: &mut Taken,
) -> rusqlite::Result<Result<String, String>> {
    let room = admit_now(db, factory, share, taken)?;
    let state: Option<String> = db
        .prepare_cached("SELECT state FROM grants WHERE id = ?1")?
        .query_row([grant], |row| row.get(0))
        .optional()?;
    Ok(match (state, room) {
        (Some(state), _) if state == "held" => Ok(format!("{grant} held")),
        (Some(_), Ok(_)) => Ok(format!("{grant} waiting")),
        (Some(_), Err(error)) => Ok(format!("{grant} waiting: cannot measure room: {error}")),
        (None, _) => Err(format!("no memory grant {grant}")),
    })
}

const GB: f64 = (1u64 << 30) as f64;

/// Reclaims the grants whose holders are gone, then grants what fits now, in the room `taken`
/// measured, which it returns. An unmeasured room grants nothing.
fn admit_now(
    db: &Connection,
    factory: &Factory,
    share: &Share,
    taken: &mut Taken,
) -> rusqlite::Result<Result<Room, String>> {
    reclaim_in(db, taken)?;
    let room = taken.room();
    if let Ok(room) = &room {
        let now: String = db
            .prepare_cached("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')")?
            .query_row([], |row| row.get(0))?;
        admit(db, factory, share, room, &now, taken)?;
    }
    Ok(room)
}

/// Ends a grant. A task's grant that still waits leaves its request time to a retry of its command.
fn end(db: &Connection, grant: i64) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO lapses (task, command, bytes, created)
         SELECT task, command, bytes, created FROM grants
         WHERE id = ?1 AND state = 'waiting' AND task IS NOT NULL",
        [grant],
    )?;
    tx.execute("DELETE FROM grants WHERE id = ?1", [grant])?;
    tx.commit()
}

/// Removes the grants whose holder process is gone, so a killed holder frees its memory.
pub(crate) fn reclaim(db: &Connection) -> rusqlite::Result<()> {
    reclaim_by(db, &mut started_each)
}

/// As `reclaim`, with the start times `taken` read in its pass.
fn reclaim_in(db: &Connection, taken: &mut Taken) -> rusqlite::Result<()> {
    reclaim_by(db, &mut |pids| taken.starts(pids))
}

/// When each process started, as `started` says it.
type Starts = BTreeMap<u32, Result<Option<i64>, String>>;
type Started<'a> = &'a dyn Fn(&BTreeSet<u32>) -> Starts;

fn reclaim_by(
    db: &Connection,
    started: &mut dyn FnMut(&BTreeSet<u32>) -> Starts,
) -> rusqlite::Result<()> {
    let mut statement = db.prepare_cached("SELECT id, pid, started FROM grants")?;
    let grants = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, u32>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let starts = started(&grants.iter().map(|(_, pid, _)| *pid).collect());
    for (id, pid, at) in grants {
        match &starts[&pid] {
            // A pid the kernel reused has another start time.
            Ok(now) if *now != Some(at) => end(db, id)?,
            Ok(_) => {}
            // Nothing says that it is gone.
            Err(error) => eprintln!("priory memory: grant {id} stays: {error}"),
        }
    }
    Ok(())
}

/// When the live, unreaped process `pid` started, in clock ticks since boot, from `/proc/<pid>/stat`,
/// or `None` when it is gone. On macOS, which has no `/proc`, the time is the one `ps` prints, to the
/// second, and an error means `ps` could not say.
pub(crate) fn started(pid: u32) -> Result<Option<i64>, String> {
    let mut starts = started_each(&BTreeSet::from([pid]));
    starts.remove(&pid).expect("a start for each pid")
}

/// As `started` for each of `pids`, with one `ps` for all of them.
fn started_each(pids: &BTreeSet<u32>) -> Starts {
    if cfg!(target_os = "macos") {
        return started_by_ps(pids, &mut |command, left| fed_within(command, None, left));
    }
    let start = |pid: &u32| (*pid, Ok(started_of_stat(*pid)));
    pids.iter().map(start).collect()
}

/// As `started`, with nothing for a process whose start time is unknown.
pub(crate) fn start_time(pid: u32) -> Option<i64> {
    started(pid).ok().flatten()
}

fn started_of_stat(pid: u32) -> Option<i64> {
    let stat =
        std::fs::read_to_string(Path::new("/proc").join(pid.to_string()).join("stat")).ok()?;
    // The command name, in parentheses, may hold spaces; the fields after it are state, ppid, ...
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    (fields.first() != Some(&"Z")).then_some(())?;
    fields.get(19)?.parse().ok()
}

/// How often `ps` runs before it counts as unable to say, as when fork fails for lack of memory.
const PS_TRIES: u32 = 3;

type RunPs<'a> = &'a mut dyn FnMut(&mut Command, Duration) -> std::io::Result<Option<Output>>;

fn started_by_ps(pids: &BTreeSet<u32>, run: RunPs) -> Starts {
    if pids.is_empty() {
        return Starts::new();
    }
    let until = priory_runtime::clock::stopwatch() + TOOL;
    let list: Vec<String> = pids.iter().map(u32::to_string).collect();
    let mut ps = tool("ps", &["-o", "pid=,stat=,lstart=", "-p", &list.join(",")]);
    // UTC keeps the text the same across a time zone change.
    ps.env("TZ", "UTC");
    let all = |error: String| -> Starts {
        let start = |pid: &u32| (*pid, Err(error.clone()));
        pids.iter().map(start).collect()
    };
    let mut tried = 1;
    loop {
        let starts = match run(
            &mut ps,
            until.saturating_duration_since(priory_runtime::clock::stopwatch()),
        ) {
            Ok(Some(output)) => {
                let starts = started_of_output(pids, &output);
                // `ps` would print the same rows again.
                let said = !output.stdout.trim_ascii().is_empty() && output.stderr.is_empty();
                if said && output.status.success() {
                    return starts;
                }
                starts
            }
            // It used up the deadline.
            Ok(None) => return all(format!("ps: timed out after {}s", TOOL.as_secs())),
            Err(error) => all(format!("ps: {error}")),
        };
        if tried == PS_TRIES || starts.values().all(Result::is_ok) {
            return starts;
        }
        tried += 1;
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `ps` leaves a process that is gone out of its lines, and exits 1 when it has none. One left out
/// beside an error, or beside a line that is not a process, may still run.
fn started_of_output(pids: &BTreeSet<u32>, output: &Output) -> Starts {
    let text = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let of = |line: &str| {
        let (pid, rest) = line.trim_start().split_once(' ')?;
        Some((pid.parse::<u32>().ok()?, rest.trim_start().to_owned()))
    };
    let rows: Option<BTreeMap<u32, String>> = lines.iter().map(|line| of(line)).collect();
    let code = if lines.is_empty() { 1 } else { 0 };
    let sure = output.status.code() == Some(code) && output.stderr.is_empty() && rows.is_some();
    let rows = rows.unwrap_or_default();
    let start = |pid: &u32| {
        let start = match rows.get(pid) {
            Some(row) if row.starts_with('Z') => Ok(None),
            Some(row) => started_of_ps(row)
                .map(Some)
                .ok_or_else(|| format!("ps printed {row:?}")),
            None if sure => Ok(None),
            None => Err(format!(
                "ps: {}: {text:?} {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )),
        };
        (*pid, start)
    };
    pids.iter().map(start).collect()
}

/// Reads a line of `ps -o stat=,lstart=`, such as `Ss Mon Nov 23 07:07:41 2026`, as the number
/// `20261123070741`.
fn started_of_ps(line: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let fields: Vec<&str> = line.split_whitespace().collect();
    let [_, _, month, day, time, year] = fields[..] else {
        return None;
    };
    let month = MONTHS.iter().position(|name| *name == month)? as i64 + 1;
    let clock: Vec<&str> = time.split(':').collect();
    let [hour, minute, second] = clock[..] else {
        return None;
    };
    [day, hour, minute, second].iter().try_fold(
        i64::from(year.parse::<u16>().ok()?) * 100 + month,
        |sum, part| {
            Some(sum * 100 + i64::from(part.parse::<u8>().ok().filter(|part| *part < 100)?))
        },
    )
}

/// How long a waiting grant that does not fit holds back the grants behind it. A build it waits for ends
/// within minutes, so it is rarely overtaken, and a grant behind a head that cannot fit still has most
/// of its 1-hour default timeout left to run.
const PATIENCE: &str = "-300 seconds";

/// How long a grant waits before the grants behind it stop overtaking it, so held grants drain
/// towards it.
const STARVING: &str = "-900 seconds";

/// How long after its grant a held grant counts as one that will end. A head waits for no older one,
/// such as a hung test or a dev server's lease.
const RELEASE: &str = "-1800 seconds";

/// How long a timed-out grant's request time waits for a retry of its command.
const LAPSE: &str = "-3600 seconds";

/// How the gate measures: the room, when each process started, and the memory of a holder's
/// process tree and of a live run.
pub(crate) struct Uses<'a> {
    pub room: &'a dyn Fn() -> Result<Room, String>,
    pub started: Started<'a>,
    /// The memory of a process and its descendants, except those it already counted in the set.
    pub tree: &'a dyn Fn(u32, &mut BTreeSet<u32>) -> u64,
    /// The memory a live run uses, by its id, tmux session and harness session.
    pub run: &'a dyn Fn(i64, &str, &str) -> Option<u64>,
}

fn measured_room() -> Result<Room, String> {
    priory_runtime::room::measure(&priory_runtime::runtime::home())
}

const MEASURED: Uses = Uses {
    room: &measured_room,
    started: &started_each,
    tree: &priory_runtime::room::tree,
    run: &crate::usage::memory,
};

/// Grants waiting grants in request order while each fits beside the live runs and held grants, at
/// the time `now`. A grant does not count its own run's promise, which would make it wait for that
/// run to end. The first that does not fit holds back the rest, so a large build is never starved.
/// Once it has waited past `PATIENCE`, later grants that fit go first, and it keeps its place ahead
/// of them for the next room. Past `STARVING`, it holds them back again while the
/// held grants within `RELEASE` would make it fit by ending.
///
/// The queue's head that waits for room goes before the grants of tasks behind it in start order,
/// as `head::holds_back` says.
fn admit(
    db: &Connection,
    factory: &Factory,
    share: &Share,
    room: &Room,
    now: &str,
    taken: &mut Taken,
) -> rusqlite::Result<()> {
    let mut statement = db.prepare_cached(
        "SELECT id, bytes, task, created <= strftime('%Y-%m-%dT%H:%M:%SZ', ?1, ?2),
           created <= strftime('%Y-%m-%dT%H:%M:%SZ', ?1, ?3)
         FROM grants WHERE state = 'waiting' ORDER BY created, id",
    )?;
    let waiting = statement
        .query_map(params![now, PATIENCE, STARVING], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)? as u64,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, bool>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if waiting.is_empty() {
        return Ok(());
    }
    let head = head::read(db, factory, now)?;
    let taken = RefCell::new(taken);
    let mut queue = head::Queue::new(db, head, now)?;
    // What all but each task's runs promise, and with None all of them, until a grant changes it.
    let promises = RefCell::new(BTreeMap::<Option<i64>, u64>::new());
    let promised_to = |task: Option<i64>| -> rusqlite::Result<u64> {
        if let Some(promised) = promises.borrow().get(&task) {
            return Ok(*promised);
        }
        let promised = state::promised_with(
            db,
            factory,
            task,
            Grants::All,
            |run, tmux, session| taken.borrow_mut().run(run, tmux, session),
            |grant, pid| taken.borrow_mut().tree(grant, pid),
        )?
        .memory;
        promises.borrow_mut().insert(task, promised);
        Ok(promised)
    };
    for (id, bytes, task, overdue, starving) in waiting {
        let promised = promised_to(task)?;
        if queue.waits_behind(task)
            && queue.holds_back(
                db,
                factory,
                share,
                room,
                now,
                &taken,
                promised_to(None)?,
                bytes,
            )?
        {
            continue;
        }
        if !room::fits(room, share, promised, bytes) {
            if !overdue
                || (starving && {
                    let (room, promised) = released(db, factory, room, now, task, &taken)?;
                    room::fits(&room, share, promised, bytes)
                })
            {
                break;
            }
            continue;
        }
        db.prepare_cached("UPDATE grants SET state = 'held', granted = ?2 WHERE id = ?1")?
            .execute(params![id, now])?;
        queue.granted();
        promises.borrow_mut().clear();
    }
    Ok(())
}

/// The room, and the memory promised in it to all but the run of `task`, once the held grants that
/// may still end soon have ended, at the time `now`. It only predicts: no grant is given by it.
fn released(
    db: &Connection,
    factory: &Factory,
    room: &Room,
    now: &str,
    task: Option<i64>,
    taken: &RefCell<&mut Taken>,
) -> rusqlite::Result<(Room, u64)> {
    // A nested grant is the newer one, so its processes count for it and not for its parent's.
    let mut statement = db.prepare_cached(
        "SELECT bytes, pid, task, id FROM grants
         WHERE state = 'held' AND granted > strftime('%Y-%m-%dT%H:%M:%SZ', ?1, ?2)
         ORDER BY id DESC",
    )?;
    let mut held = statement.query(params![now, RELEASE])?;
    let mut of_tasks = BTreeMap::<i64, u64>::new();
    let mut releasable = BTreeSet::new();
    let mut returned = 0u64;
    while let Some(row) = held.next()? {
        let bytes = row.get::<_, i64>(0)? as u64;
        let id = row.get(3)?;
        let used = taken.borrow_mut().tree(id, row.get(1)?);
        releasable.insert(id);
        // Copied-on-write pages count once per process, so a tree can sum to more than it holds.
        returned += used.min(bytes);
        if let Some(task) = row.get::<_, Option<i64>>(2)? {
            *of_tasks.entry(task).or_default() += used;
        }
    }
    let mut statement = db.prepare_cached("SELECT id, task FROM runs WHERE ended IS NULL")?;
    let tasks = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<BTreeMap<i64, i64>>>()?;
    // A build runs inside its run's scope, so its end gives the run its unused promise back.
    let ended = Grants::Except(&releasable);
    let used = |run, tmux: &str, session: &str| {
        let used = taken.borrow_mut().run(run, tmux, session)?;
        let build = tasks.get(&run).and_then(|task| of_tasks.get(task));
        Some(used.saturating_sub(*build.unwrap_or(&0)))
    };
    let tree = |grant, pid| taken.borrow_mut().tree(grant, pid);
    let promised = state::promised_with(db, factory, task, ended, used, tree)?.memory;
    let room = Room {
        memory_free: room.memory_free.saturating_add(returned),
        ..room.clone()
    };
    Ok((room, promised))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::cell::Cell;

    pub(super) const GB: u64 = 1 << 30;

    /// 30 GB of memory with 19 GB free, and the default 90 % share, which keeps 3 GB free.
    pub(super) fn room() -> Room {
        Room {
            memory_free: 19 * GB,
            memory_total: 30 * GB,
            disk_free: 500 * GB,
            disk_total: 1000 * GB,
            load: 0.0,
            cpus: 8,
        }
    }

    pub(super) fn share() -> Share {
        Share {
            memory: 0.9,
            cpu: 0.9,
        }
    }

    fn test_room() -> Result<Room, String> {
        Ok(room())
    }

    /// The gate's reads with the test machine's room.
    const TEST: Uses = Uses {
        room: &test_room,
        started: &started_each,
        tree: &priory_runtime::room::tree,
        run: &crate::usage::memory,
    };

    /// `admit` with a pass's reads by `uses`.
    fn admit(
        db: &Connection,
        factory: &Factory,
        share: &Share,
        room: &Room,
        now: &str,
        uses: &Uses,
    ) -> rusqlite::Result<()> {
        super::admit(db, factory, share, room, now, &mut Taken::new(uses))
    }

    /// The daemon's clock in these tests.
    pub(super) const NOW: &str = "2026-11-23T12:00:00Z";

    fn admit_now(db: &Connection) {
        admit_using(db, 0);
    }

    /// `admit_now` while each held grant's command uses `gb` GB, and each run none.
    fn admit_using(db: &Connection, gb: u64) {
        let held: u64 = db
            .query_row(
                "SELECT count(*) FROM grants WHERE state = 'held'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap() as u64;
        let mut room = room();
        room.memory_free -= held * gb * GB;
        let uses = Uses {
            room: &test_room,
            started: &started_each,
            tree: &|_, _| gb * GB,
            run: &|_, _, _| Some(0),
        };
        admit(db, &Factory::default(), &share(), &room, NOW, &uses).unwrap();
    }

    /// Queues a waiting grant of `gb` GB requested `ago` seconds before `NOW`.
    fn waiting(db: &Connection, gb: u64, ago: u64) -> i64 {
        db.execute(
            "INSERT INTO grants (bytes, pid, started, command, created)
             VALUES (?1, 1, 1, 'build', strftime('%Y-%m-%dT%H:%M:%SZ', ?2, ?3))",
            params![(gb * GB) as i64, NOW, format!("-{ago} seconds")],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    pub(super) fn states(db: &Connection) -> Vec<(u64, String)> {
        let mut statement = db
            .prepare("SELECT bytes, state FROM grants ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)? as u64 / GB, row.get(1)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    pub(super) fn held(gb: u64) -> (u64, String) {
        (gb, "held".to_owned())
    }

    pub(super) fn wait(gb: u64) -> (u64, String) {
        (gb, "waiting".to_owned())
    }

    /// A held grant of `gb` GB, which leaves the room 19 - `gb` GB for the rest.
    fn hold(db: &Connection, gb: u64) {
        hold_since(db, gb, 0);
    }

    /// `hold`, granted `ago` seconds before `NOW`.
    fn hold_since(db: &Connection, gb: u64, ago: u64) {
        db.execute(
            "INSERT INTO grants (bytes, pid, started, command, state, granted)
             VALUES (?1, 1, 1, 'build', 'held', strftime('%Y-%m-%dT%H:%M:%SZ', ?2, ?3))",
            params![(gb * GB) as i64, NOW, format!("-{ago} seconds")],
        )
        .unwrap();
    }

    #[test]
    fn a_head_that_cannot_fit_holds_back_a_smaller_grant_before_the_bound() {
        let db = state::memory();
        hold(&db, 8);
        waiting(&db, 10, 240);
        waiting(&db, 4, 10);

        admit_now(&db);

        assert_eq!(states(&db), [held(8), wait(10), wait(4)]);
    }

    #[test]
    fn a_head_that_cannot_fit_lets_a_smaller_grant_through_after_the_bound_and_keeps_its_place() {
        let db = state::memory();
        hold(&db, 8);
        waiting(&db, 10, 301);
        waiting(&db, 4, 10);
        waiting(&db, 6, 5);

        admit_now(&db);

        // 19 - 8 = 11 GB keeps 3 GB free: 4 GB fits, then 6 GB does not, and it holds back no one.
        assert_eq!(states(&db), [held(8), wait(10), held(4), wait(6)]);
        db.execute("DELETE FROM grants WHERE state = 'held'", [])
            .unwrap();
        hold(&db, 4);

        admit_now(&db);

        // 15 GB is enough for either the head or the 6 GB behind it, and the head goes first.
        assert_eq!(states(&db), [held(10), wait(6), held(4)]);
    }

    #[test]
    fn every_grant_past_the_bound_that_cannot_fit_lets_a_smaller_one_through() {
        let db = state::memory();
        hold(&db, 8);
        waiting(&db, 10, 400);
        waiting(&db, 9, 350);
        waiting(&db, 2, 10);

        admit_now(&db);

        assert_eq!(states(&db), [held(8), wait(10), wait(9), held(2)]);
    }

    #[test]
    fn past_the_second_bound_a_head_that_cannot_fit_holds_back_smaller_grants_while_releases_would_fit_it()
     {
        let db = state::memory();
        hold(&db, 8);
        waiting(&db, 10, 16 * 60);
        waiting(&db, 4, 10);

        admit_now(&db);

        assert_eq!(states(&db), [held(8), wait(10), wait(4)]);
    }

    #[test]
    fn between_the_bounds_a_head_that_cannot_fit_lets_a_smaller_grant_through() {
        let db = state::memory();
        hold(&db, 8);
        waiting(&db, 10, 6 * 60);
        waiting(&db, 4, 10);

        admit_now(&db);

        assert_eq!(states(&db), [held(8), wait(10), held(4)]);
    }

    #[test]
    fn a_starving_head_that_no_release_can_fit_lets_a_smaller_grant_through() {
        let db = state::memory();
        // 19 GB free keeps 3 GB: 17 GB fits under the 27 GB ceiling and never in the room.
        waiting(&db, 17, 16 * 60);
        waiting(&db, 4, 10);
        waiting(&db, 2, 5);

        admit_now(&db);

        assert_eq!(states(&db), [wait(17), held(4), held(2)]);
    }

    #[test]
    fn a_starving_head_that_releases_cannot_fit_lets_a_smaller_grant_through() {
        let db = state::memory();
        hold(&db, 2);
        // 17 GB plus the 3 GB kept is above 19 GB even once the 2 GB holder ends.
        waiting(&db, 17, 16 * 60);
        waiting(&db, 4, 10);

        admit_now(&db);

        assert_eq!(states(&db), [held(2), wait(17), held(4)]);
    }

    #[test]
    fn a_starving_head_stops_holding_back_for_a_holder_that_never_ends() {
        for (ago, small) in [(29 * 60, wait(4)), (30 * 60, held(4))] {
            let db = state::memory();
            hold_since(&db, 8, ago);
            // A retry keeps an old request time, which renews nothing.
            waiting(&db, 10, 3 * 3600);
            waiting(&db, 4, 10);

            admit_now(&db);

            assert_eq!(states(&db), [held(8), wait(10), small]);
        }
    }

    #[test]
    fn a_holder_that_never_ends_leaves_a_head_the_release_of_a_newer_grant() {
        let db = state::memory();
        hold_since(&db, 4, 2 * 3600);
        hold(&db, 6);
        waiting(&db, 10, 16 * 60);
        waiting(&db, 2, 10);

        admit_now(&db);

        assert_eq!(states(&db), [held(4), held(6), wait(10), wait(2)]);
    }

    #[test]
    fn a_starving_head_waits_for_the_memory_its_holders_use() {
        let db = state::memory();
        hold(&db, 4);
        waiting(&db, 14, 50 * 60);
        waiting(&db, 4, 10);

        // 15 GB is free, and the holder's end makes it 19: enough for 14 GB and the 3 GB kept.
        admit_using(&db, 4);

        assert_eq!(states(&db), [held(4), wait(14), wait(4)]);
        db.execute("DELETE FROM grants WHERE state = 'held'", [])
            .unwrap();

        admit_using(&db, 0);

        assert_eq!(states(&db), [held(14), wait(4)]);
    }

    #[test]
    fn a_starving_head_that_its_holders_memory_cannot_fit_lets_a_smaller_grant_through() {
        let db = state::memory();
        hold(&db, 4);
        waiting(&db, 17, 50 * 60);
        waiting(&db, 4, 10);

        admit_using(&db, 4);

        assert_eq!(states(&db), [held(4), wait(17), held(4)]);
    }

    #[test]
    fn a_holder_returns_at_most_its_grant() {
        let db = state::memory();
        hold(&db, 4);
        waiting(&db, 14, 50 * 60);
        waiting(&db, 2, 10);

        // It uses 8 GB of its 4: 11 GB is free and 4 GB counts as returned, so 14 GB does not fit.
        admit_using(&db, 8);

        assert_eq!(states(&db), [held(4), wait(14), held(2)]);
    }

    #[test]
    fn a_holder_past_its_release_returns_no_memory() {
        let db = state::memory();
        hold_since(&db, 4, 30 * 60);
        waiting(&db, 14, 50 * 60);
        waiting(&db, 4, 10);

        admit_using(&db, 4);

        assert_eq!(states(&db), [held(4), wait(14), held(4)]);
    }

    #[test]
    fn a_nested_grants_memory_is_returned_once() {
        let db = state::memory();
        hold(&db, 4);
        hold(&db, 4);
        waiting(&db, 14, 50 * 60);
        waiting(&db, 2, 10);
        let mut room = room();
        room.memory_free = 14 * GB;
        let uses = Uses {
            room: &test_room,
            started: &started_each,
            // Both grants' trees are the inner command's 4 GB.
            tree: &|pid, seen| if seen.insert(pid) { 4 * GB } else { 0 },
            run: &|_, _, _| Some(0),
        };

        admit(&db, &Factory::default(), &share(), &room, NOW, &uses).unwrap();

        // 18 GB once both end: 14 GB and 3 GB kept fit. Counted twice, 16 GB would fit too.
        assert_eq!(states(&db)[3], wait(2));
        db.execute(
            "UPDATE grants SET bytes = ?1 WHERE id = 3",
            [(16 * GB) as i64],
        )
        .unwrap();

        admit(&db, &Factory::default(), &share(), &room, NOW, &uses).unwrap();

        assert_eq!(states(&db)[3], held(2));
    }

    #[test]
    fn a_builds_end_gives_its_run_its_promise_back() {
        for (head, small) in [(10, wait(1)), (14, held(1))] {
            let db = one_run();
            hold(&db, 4);
            db.execute("UPDATE grants SET task = 1", []).unwrap();
            waiting(&db, head, 50 * 60);
            waiting(&db, 1, 10);
            let mut room = room();
            room.memory_free = 14 * GB;
            let uses = Uses {
                room: &test_room,
                started: &started_each,
                tree: &|_, _| 4 * GB,
                // The run's scope holds its agent's 1 GB and the build's 4 GB.
                run: &|_, _, _| Some(5 * GB),
            };

            admit(&db, &Factory::default(), &share(), &room, NOW, &uses).unwrap();

            // 18 GB less the 3 GB kept and the run's unused 3 of 4 GB leaves 12 GB, not 15.
            assert_eq!(states(&db), [held(4), wait(head), small]);
        }
    }

    #[test]
    fn a_pass_measures_each_holder_and_run_once_for_all_its_heads() {
        let db = one_run();
        hold(&db, 2);
        hold(&db, 2);
        for _ in 0..4 {
            waiting(&db, 26, 50 * 60);
        }
        let (trees, runs) = (Cell::new(0), Cell::new(0));
        let uses = Uses {
            room: &test_room,
            started: &started_each,
            tree: &|_, _| {
                trees.set(trees.get() + 1);
                2 * GB
            },
            run: &|_, _, _| {
                runs.set(runs.get() + 1);
                Some(0)
            },
        };

        admit(&db, &Factory::default(), &share(), &room(), NOW, &uses).unwrap();

        assert_eq!((trees.get(), runs.get()), (2, 1));
        assert_eq!(
            states(&db),
            [held(2), held(2), wait(26), wait(26), wait(26), wait(26)]
        );

        db.execute("DELETE FROM grants WHERE state = 'waiting'", [])
            .unwrap();
        waiting(&db, 1, 10);
        trees.set(0);

        admit(&db, &Factory::default(), &share(), &room(), NOW, &uses).unwrap();

        assert_eq!(trees.get(), 0);
    }

    #[test]
    fn a_holder_granted_between_two_heads_counts_for_the_second() {
        let db = state::memory();
        waiting(&db, 26, 50 * 60);
        waiting(&db, 2, 49 * 60);
        waiting(&db, 15, 48 * 60);
        waiting(&db, 1, 10);

        admit_using(&db, 0);

        // 19 GB less the 3 kept and the new 2 GB leaves 14, and 16 once that holder ends.
        assert_eq!(states(&db), [wait(26), held(2), wait(15), wait(1)]);
    }

    /// Sends `message` to the gate with the test machine's room.
    fn send(db: &mut Connection, message: Gate) -> String {
        sent(db, &run("s1"), message).unwrap()
    }

    /// The reply to `message` from `sender`.
    fn sent(db: &mut Connection, sender: &Sender, message: Gate) -> Result<String, String> {
        gate(
            db,
            &message,
            sender,
            &Factory::default(),
            &share(),
            None,
            &mut Taken::new(&TEST),
        )
        .unwrap()
    }

    fn run(session: &str) -> Sender {
        Sender::Run(session.to_owned())
    }

    /// An `acquire` of `gb` GB from this test's process, inside run `s1`.
    fn acquire(gb: u64, command: &str) -> Gate {
        Gate::Acquire {
            bytes: gb * GB,
            pid: std::process::id(),
            session: Some("s1".to_owned()),
            command: command.to_owned(),
        }
    }

    /// A grant of `gb` GB that the test's parent process holds, so `reclaim` keeps it.
    fn parents(db: &Connection, gb: u64, state: &str, created: &str) -> i64 {
        let pid = std::os::unix::process::parent_id();
        db.execute(
            "INSERT INTO grants (bytes, pid, started, command, state, created)
             VALUES (?1, ?2, ?3, 'other', ?4, ?5)",
            params![(gb * GB) as i64, pid, start_time(pid), state, created],
        )
        .unwrap();
        let grant = db.last_insert_rowid();
        db.execute(
            "INSERT INTO grant_owners (grant_id, session) VALUES (?1, 's1')",
            [grant],
        )
        .unwrap();
        grant
    }

    fn created(db: &Connection, grant: &str) -> String {
        let id: i64 = grant.split_once(' ').unwrap().0.parse().unwrap();
        db.query_row("SELECT created FROM grants WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .unwrap()
    }

    /// A state with task 1 and its live run `s1`.
    pub(super) fn one_run() -> Connection {
        let db = state::memory();
        db.execute(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             VALUES ('cli:1', 'build', 'implement', 'running', 'now', 'cli', 0, 'cli', 'a',
               strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO runs (task, step, agent, tmux, session)
             VALUES (1, 'implement', 'implementer', 'priory-1', 's1')",
            [],
        )
        .unwrap();
        db
    }

    /// Polls `grant` as a command that waited `waited` seconds, where the limit is 10 minutes.
    fn poll(db: &mut Connection, grant: i64, waited: Option<u64>) -> String {
        let limit = Some(Duration::from_secs(600));
        let poll = Gate::Poll {
            grant,
            waited,
            wait: false,
        };
        gate(
            db,
            &poll,
            &run("s1"),
            &Factory::default(),
            &share(),
            limit,
            &mut Taken::new(&TEST),
        )
        .unwrap()
        .unwrap()
    }

    /// A grant of `gb` GB that waits behind a held one of 16 GB.
    fn behind_one(gb: u64) -> (Connection, i64) {
        let mut db = one_run();
        parents(&db, 16, "held", "2026-11-23T12:00:00Z");
        let reply = send(&mut db, acquire(gb, "cargo build"));
        let grant = reply.split_once(' ').unwrap().0.parse().unwrap();
        (db, grant)
    }

    #[test]
    fn a_poll_gives_up_once_it_has_waited_the_limit_and_again_after_a_lost_reply() {
        let (mut db, grant) = behind_one(8);
        parents(&db, 4, "waiting", "2026-11-23T11:00:00Z");
        parents(&db, 4, "waiting", "2099-01-01T00:00:00Z");
        let asked = created(&db, &format!("{grant} waiting"));

        assert_eq!(poll(&mut db, grant, Some(599)), format!("{grant} waiting"));
        assert_eq!(
            poll(&mut db, grant, Some(600)),
            format!("{grant} gave up: waited 10m for 8 GB behind 2 grants")
        );
        assert_eq!(
            poll(&mut db, grant, Some(601)),
            format!("{grant} gave up: waited 10m")
        );
        let lapses: Vec<(i64, i64, String)> = db
            .prepare("SELECT task, bytes, created FROM lapses")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(lapses, [(1, (8 * GB) as i64, asked)]);
    }

    #[test]
    fn room_that_frees_after_a_give_up_goes_to_the_next_grant_and_the_retry_keeps_its_request_time()
    {
        let (mut db, grant) = behind_one(8);
        db.execute(
            "UPDATE grants SET created = '2026-11-23T10:00:00Z' WHERE id = ?1",
            [grant],
        )
        .unwrap();
        poll(&mut db, grant, Some(600));
        db.execute("DELETE FROM grants WHERE state = 'held'", [])
            .unwrap();
        let next = parents(&db, 4, "waiting", "2026-11-23T11:00:00Z");

        assert_eq!(poll(&mut db, next, Some(1)), format!("{next} held"));
        assert_eq!(states(&db), [held(4)]);
        let retry = send(&mut db, acquire(8, "cargo build"));
        assert_eq!(created(&db, &retry), "2026-11-23T10:00:00Z");
    }

    #[test]
    fn a_held_reply_lost_at_the_limit_is_held_again_at_the_next_poll() {
        let (mut db, grant) = behind_one(8);
        db.execute("DELETE FROM grants WHERE id != ?1", [grant])
            .unwrap();
        poll(&mut db, grant, Some(600));
        parents(&db, 4, "waiting", "2026-11-23T11:00:00Z");

        assert_eq!(poll(&mut db, grant, Some(640)), format!("{grant} held"));
        assert_eq!(states(&db)[0], held(8));
    }

    #[test]
    fn a_poll_that_says_no_wait_never_gives_up() {
        let (mut db, grant) = behind_one(8);

        assert_eq!(poll(&mut db, grant, None), format!("{grant} waiting"));
    }

    #[test]
    fn a_grant_that_fits_at_the_limit_is_held() {
        let (mut db, grant) = behind_one(8);
        db.execute("DELETE FROM grants WHERE id != ?1", [grant])
            .unwrap();

        assert_eq!(poll(&mut db, grant, Some(600)), format!("{grant} held"));
    }

    #[test]
    fn a_grant_with_an_old_request_time_gives_up_by_its_own_wait() {
        let (mut db, grant) = behind_one(8);
        db.execute(
            "UPDATE grants SET created = '2026-11-23T10:00:00Z' WHERE id = ?1",
            [grant],
        )
        .unwrap();

        assert_eq!(poll(&mut db, grant, Some(5)), format!("{grant} waiting"));
    }

    #[test]
    fn a_grant_that_only_runs_hold_back_gives_up_with_no_grant_ahead() {
        let (mut db, grant) = behind_one(4);
        db.execute("DELETE FROM grants WHERE id != ?1", [grant])
            .unwrap();
        db.execute("UPDATE grants SET bytes = ?1", [(17 * GB) as i64])
            .unwrap();

        assert_eq!(
            poll(&mut db, grant, Some(600)),
            format!("{grant} gave up: waited 10m for 17 GB with no grant ahead")
        );
    }

    #[test]
    fn a_grant_with_none_ahead_gives_up_naming_a_room_it_cannot_measure() {
        let (mut db, grant) = behind_one(8);
        db.execute("DELETE FROM grants WHERE id != ?1", [grant])
            .unwrap();
        let poll = Gate::Poll {
            grant,
            waited: Some(600),
            wait: false,
        };
        let limit = Some(Duration::from_secs(600));
        let unmeasured = Uses {
            room: &|| Err("no meter".to_owned()),
            ..TEST
        };

        let reply = gate(
            &mut db,
            &poll,
            &run("s1"),
            &Factory::default(),
            &share(),
            limit,
            &mut Taken::new(&unmeasured),
        );

        assert_eq!(
            reply.unwrap().unwrap(),
            format!("{grant} gave up: waited 10m for 8 GB while the room cannot be measured")
        );
    }

    #[test]
    fn an_acquire_sent_again_by_the_same_process_keeps_its_grant() {
        let mut db = one_run();
        parents(&db, 16, "held", "2026-11-23T12:00:00Z");

        let first = send(&mut db, acquire(4, "cargo build"));
        let again = send(&mut db, acquire(4, "cargo build"));

        assert!(first.ends_with(" waiting"), "{first}");
        assert_eq!(again, first);
        assert_eq!(states(&db), [held(16), wait(4)]);
    }

    #[test]
    fn an_acquire_sent_again_after_its_run_ended_keeps_its_grant() {
        let mut db = one_run();

        let first = send(&mut db, acquire(4, "make"));
        db.execute("UPDATE runs SET ended = '2026-11-23T12:00:00Z'", [])
            .unwrap();
        let again = send(&mut db, acquire(4, "make"));

        assert_eq!((first.as_str(), again.as_str()), ("1 held", "1 held"));
        // A new grant of the ended run is not its task's.
        send(&mut db, acquire(4, "other"));
        let task: Option<i64> = db
            .query_row("SELECT task FROM grants WHERE id = 2", [], |row| row.get(0))
            .unwrap();
        assert_eq!(task, None);
    }

    #[test]
    fn two_lapsed_waiters_of_one_command_each_leave_a_retry_its_request_time() {
        let mut db = one_run();
        parents(&db, 16, "held", "2026-11-23T12:00:00Z");
        for at in ["10:30", "10:00"] {
            let grant = parents(&db, 4, "waiting", &format!("2026-11-23T{at}:00Z"));
            db.execute(
                "UPDATE grants SET task = 1, command = 'make' WHERE id = ?1",
                [grant],
            )
            .unwrap();
            send(&mut db, Gate::Release { grant });
        }

        let first = send(&mut db, acquire(4, "make"));
        assert_eq!(created(&db, &first), "2026-11-23T10:00:00Z");
        // Another process retries while the first one waits.
        let pid = std::os::unix::process::parent_id();
        db.execute(
            "UPDATE grants SET pid = ?1, started = ?2 WHERE id = ?3",
            params![pid, start_time(pid), id(&first)],
        )
        .unwrap();
        let second = send(&mut db, acquire(4, "make"));

        assert_eq!(created(&db, &second), "2026-11-23T10:30:00Z");
    }

    #[test]
    fn a_retry_of_a_lapsed_grant_keeps_its_request_time_and_goes_before_newer_grants() {
        let mut db = one_run();
        let filler = parents(&db, 16, "held", "2026-11-23T12:00:00Z");
        let lapsed = send(&mut db, acquire(4, "cargo build"));
        let id: i64 = lapsed.split_once(' ').unwrap().0.parse().unwrap();
        db.execute(
            "UPDATE grants SET created = '2026-11-23T10:00:00Z' WHERE id = ?1",
            [id],
        )
        .unwrap();
        send(&mut db, Gate::Release { grant: id });
        let other = send(&mut db, acquire(4, "cargo test"));
        assert_ne!(created(&db, &other), "2026-11-23T10:00:00Z");
        send(&mut db, Gate::Release { grant: id + 1 });
        parents(&db, 4, "waiting", "2026-11-23T11:00:00Z");
        // 19 - 12 GB leaves room for one 4 GB grant beside the 3 GB the share keeps.
        db.execute(
            "UPDATE grants SET bytes = ?2 WHERE id = ?1",
            params![filler, (12 * GB) as i64],
        )
        .unwrap();

        let retry = send(&mut db, acquire(4, "cargo build"));

        assert_eq!(retry, format!("{} held", id + 3));
        assert_eq!(created(&db, &retry), "2026-11-23T10:00:00Z");
        assert_eq!(states(&db), [held(12), wait(4), held(4)]);
    }

    fn id(reply: &str) -> i64 {
        reply.split_once(' ').unwrap().0.parse().unwrap()
    }

    #[test]
    fn a_nested_acquire_in_the_same_process_gets_its_own_grant() {
        let mut db = one_run();

        let outer = send(
            &mut db,
            acquire(4, "bash -c 'priory memory acquire -- make'"),
        );
        let command = send(&mut db, acquire(4, "make"));
        let bytes = send(&mut db, acquire(2, "make"));

        assert_eq!(outer, "1 held");
        assert_eq!(command, "2 held");
        assert_eq!(bytes, "3 held");
    }

    #[test]
    fn two_jailed_runs_with_one_pid_get_a_grant_each() {
        let mut db = one_run();
        db.execute_batch(
            "INSERT INTO tasks
               (key, workflow, step, state, band, lane, lane_derived, trigger, source, entered)
             SELECT 'cli:2', workflow, step, state, band, lane, lane_derived, trigger, source, entered
             FROM tasks;
             INSERT INTO runs (task, step, agent, tmux, session)
             VALUES (2, 'implement', 'implementer', 'priory-2', 's2');",
        )
        .unwrap();
        let mut other = acquire(4, "make");
        if let Gate::Acquire { session, .. } = &mut other {
            *session = Some("s2".to_owned());
        }

        assert_eq!(send(&mut db, acquire(4, "make")), "1 held");
        assert_eq!(sent(&mut db, &run("s2"), other), Ok("2 held".to_owned()));
    }

    /// Every column of every grant.
    fn rows(db: &Connection) -> Vec<Vec<rusqlite::types::Value>> {
        let mut statement = db
            .prepare("SELECT * FROM grants LEFT JOIN grant_owners ON grant_id = id ORDER BY id")
            .unwrap();
        let count = statement.column_count();
        statement
            .query_map([], |row| (0..count).map(|i| row.get(i)).collect())
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// A grant of 4 GB that `sender` acquired and holds, and the process that runs its command.
    fn owned(db: &mut Connection, sender: &Sender) -> (i64, std::process::Child) {
        let grant = id(&sent(db, sender, acquire(4, "make")).unwrap());
        let child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        assert_eq!(
            sent(
                db,
                sender,
                Gate::Run {
                    grant,
                    pid: child.id()
                }
            ),
            Ok(format!("{grant} held"))
        );
        (grant, child)
    }

    #[test]
    fn a_run_cannot_end_hand_over_or_poll_another_runs_grant_or_a_persons() {
        let mut db = one_run();
        let (theirs, mut a) = owned(&mut db, &run("s1"));
        let (persons, mut b) = owned(&mut db, &Sender::Person);
        let before = rows(&db);

        for (grant, owner) in [(theirs, "another run"), (persons, "a person")] {
            let refused = Err(format!("grant {grant} belongs to {owner}"));
            let pid = std::process::id();
            assert_eq!(sent(&mut db, &run("s2"), Gate::Release { grant }), refused);
            assert_eq!(sent(&mut db, &run("s2"), Gate::Run { grant, pid }), refused);
            let poll = Gate::Poll {
                grant,
                waited: Some(u64::MAX),
                wait: false,
            };
            assert_eq!(sent(&mut db, &run("s2"), poll), refused);
        }
        let release = Gate::Release { grant: theirs };
        assert_eq!(
            sent(&mut db, &Sender::Person, release),
            Err(format!("grant {theirs} belongs to a run"))
        );
        let stranger = Sender::Stranger("it runs in priory-agents.slice".to_owned());
        assert_eq!(
            sent(&mut db, &stranger, Gate::Release { grant: persons }),
            Err(format!(
                "grant {persons} is not yours: it runs in priory-agents.slice"
            ))
        );

        assert_eq!(rows(&db), before);
        for child in [&mut a, &mut b] {
            child.kill().unwrap();
            child.wait().unwrap();
        }
    }

    #[test]
    fn a_grant_records_its_hand_over_so_the_room_counts_it_in_full_until_then() {
        let mut db = one_run();
        let ran = |db: &Connection| -> i64 {
            db.query_row("SELECT count(*) FROM grant_runs", [], |row| row.get(0))
                .unwrap()
        };
        let grant = id(&sent(&mut db, &run("s1"), acquire(4, "make")).unwrap());
        assert_eq!(ran(&db), 0);

        // The same acquire again finds its grant, and `owned` hands it over.
        let (handed, mut child) = owned(&mut db, &run("s1"));
        assert_eq!(handed, grant);
        assert_eq!(ran(&db), 1);
        let release = Gate::Release { grant };
        let released = sent(&mut db, &run("s1"), release);
        assert_eq!(released, Ok(format!("{grant} released")));
        assert_eq!(ran(&db), 0);
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn a_run_and_a_person_each_acquire_poll_hand_over_and_release_their_own_grant() {
        let mut db = one_run();
        for sender in [run("s1"), Sender::Person] {
            let (grant, mut child) = owned(&mut db, &sender);
            let poll = Gate::Poll {
                grant,
                waited: None,
                wait: false,
            };
            assert_eq!(sent(&mut db, &sender, poll), Ok(format!("{grant} held")));
            let release = Gate::Release { grant };
            assert_eq!(
                sent(&mut db, &sender, release),
                Ok(format!("{grant} released"))
            );
            child.kill().unwrap();
            child.wait().unwrap();
        }
        assert_eq!(rows(&db), Vec::<Vec<_>>::new());
    }

    #[test]
    fn an_acquire_stores_the_session_read_from_its_sender_not_the_one_it_names() {
        let mut db = one_run();
        let session = |db: &Connection, grant: i64| -> Option<String> {
            db.query_row(
                "SELECT session FROM grant_owners WHERE grant_id = ?1",
                [grant],
                |row| row.get(0),
            )
            .optional()
            .unwrap()
        };
        let person = id(&sent(&mut db, &Sender::Person, acquire(4, "make")).unwrap());
        let unread = id(&sent(&mut db, &Sender::Unread, acquire(4, "make test")).unwrap());

        assert_eq!(session(&db, person), None);
        assert_eq!(session(&db, unread), Some("s1".to_owned()));
        assert_eq!(
            sent(&mut db, &Sender::Unread, Gate::Release { grant: person }),
            Ok(format!("{person} released"))
        );
        let stranger = Sender::Stranger("the daemon cannot read process 7".to_owned());
        assert_eq!(
            sent(&mut db, &stranger, acquire(4, "make")),
            Err("cannot tell which run asks: the daemon cannot read process 7".to_owned())
        );
    }

    /// A waiting grant of task 1 requested at 10:00, beside a 16 GB grant that holds the room.
    fn old_waiter(db: &mut Connection) -> i64 {
        parents(db, 16, "held", "2026-11-23T12:00:00Z");
        let grant = id(&send(db, acquire(4, "make")));
        db.execute(
            "UPDATE grants SET created = '2026-11-23T10:00:00Z' WHERE id = ?1",
            [grant],
        )
        .unwrap();
        grant
    }

    #[test]
    fn a_waiter_reclaimed_before_its_release_leaves_its_request_time_once() {
        let mut db = one_run();
        let grant = old_waiter(&mut db);
        db.execute("UPDATE grants SET started = 0 WHERE id = ?1", [grant])
            .unwrap();

        reclaim(&db).unwrap();
        send(&mut db, Gate::Release { grant });
        let retry = send(&mut db, acquire(4, "make"));

        assert_eq!(created(&db, &retry), "2026-11-23T10:00:00Z");
        db.execute("DELETE FROM grants WHERE id = ?1", [id(&retry)])
            .unwrap();
        let later = send(&mut db, acquire(4, "make"));
        assert_ne!(created(&db, &later), "2026-11-23T10:00:00Z");
    }

    #[test]
    fn a_retry_that_arrives_before_any_reclaim_keeps_a_dead_waiters_request_time() {
        let mut db = one_run();
        let grant = old_waiter(&mut db);
        db.execute("UPDATE grants SET started = 0 WHERE id = ?1", [grant])
            .unwrap();

        let retry = send(&mut db, acquire(4, "make"));

        assert_eq!(created(&db, &retry), "2026-11-23T10:00:00Z");
    }

    #[test]
    fn a_retry_that_asks_for_other_bytes_queues_at_the_back() {
        let mut db = one_run();
        let grant = old_waiter(&mut db);
        send(&mut db, Gate::Release { grant });

        let other = send(&mut db, acquire(5, "make"));

        assert_ne!(created(&db, &other), "2026-11-23T10:00:00Z");
    }

    fn lapses(db: &Connection) -> i64 {
        db.query_row("SELECT count(*) FROM lapses", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn a_grant_and_its_lapse_change_together_or_not_at_all() {
        let mut db = one_run();
        let grant = old_waiter(&mut db);
        let refused = |db: &mut Connection, change: &str, message: Gate| {
            db.execute_batch(&format!(
                "CREATE TEMP TRIGGER refuse BEFORE {change}
                 BEGIN SELECT raise(ABORT, 'refused'); END;"
            ))
            .unwrap();
            gate(
                db,
                &message,
                &run("s1"),
                &Factory::default(),
                &share(),
                None,
                &mut Taken::new(&TEST),
            )
            .unwrap_err();
            db.execute_batch("DROP TRIGGER refuse").unwrap();
        };

        refused(&mut db, "DELETE ON main.grants", Gate::Release { grant });
        assert_eq!((states(&db).len(), lapses(&db)), (2, 0));

        send(&mut db, Gate::Release { grant });
        refused(&mut db, "DELETE ON main.lapses", acquire(4, "make"));
        assert_eq!((states(&db).len(), lapses(&db)), (1, 1));
    }

    fn output(code: i32, stdout: &str, stderr: &str) -> Output {
        use std::os::unix::process::ExitStatusExt;
        Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: stdout.into(),
            stderr: stderr.into(),
        }
    }

    const LIVE: &str = "    7 Ss   Mon Nov 23 07:07:41 2026    \n";

    #[test]
    fn ps_gives_each_start_time_or_says_the_process_is_gone_or_cannot_say() {
        let pids = BTreeSet::from([7, 8]);
        let told = |code, stdout: &str, stderr| {
            let mut starts = started_of_output(&pids, &output(code, stdout, stderr));
            (starts.remove(&7).unwrap(), starts.remove(&8).unwrap())
        };
        let start = Ok(Some(20261123070741));
        let eight = |rest: &str| format!("{LIVE}    8 {rest}\n");
        assert_eq!(told(0, LIVE, ""), (start.clone(), Ok(None)));
        let both = eight("S    Mon Nov 23 07:07:42 2026");
        assert_eq!(
            told(0, &both, ""),
            (start.clone(), Ok(Some(20261123070742)))
        );
        let zombie = eight("Z    Mon Nov 23 07:07:42 2026");
        assert_eq!(told(0, &zombie, ""), (start.clone(), Ok(None)));
        assert_eq!(told(1, "", ""), (Ok(None), Ok(None)));

        let french = told(0, &eight("Ss lun 23 nov 07:07:41 2026"), "");
        assert!(french.0 == start && french.1.is_err());
        let warned = told(0, LIVE, "ps: 8: cannot read");
        assert!(warned.0 == start && warned.1.is_err());
        for (code, stdout, stderr) in [
            (1, "", "ps: fork failed"),
            (0, "", ""),
            (2, "", ""),
            (0, "a line of no process\n", ""),
        ] {
            let (seven, eight) = told(code, stdout, stderr);
            assert!(seven.is_err() && eight.is_err(), "{stdout:?}");
        }
    }

    #[test]
    fn one_ps_asks_for_every_pid_and_runs_again_only_when_it_cannot_say_and_not_past_its_deadline()
    {
        let pids = BTreeSet::from([7, 8]);
        let mut calls = 0;
        let told = started_by_ps(&pids, &mut |command, _| {
            calls += 1;
            let env: Vec<_> = command.get_envs().collect();
            assert!(env.contains(&("LC_ALL".as_ref(), Some("C".as_ref()))));
            assert!(env.contains(&("TZ".as_ref(), Some("UTC".as_ref()))));
            assert_eq!(command.get_args().last(), Some("7,8".as_ref()));
            match calls {
                1 => Err(std::io::ErrorKind::OutOfMemory.into()),
                _ => Ok(Some(output(0, LIVE, ""))),
            }
        });
        let expected = Starts::from([(7, Ok(Some(20261123070741))), (8, Ok(None))]);
        assert_eq!((told, calls), (expected, 2));

        let mut calls = 0;
        let failed = started_by_ps(&pids, &mut |_, _| {
            calls += 1;
            Err(std::io::ErrorKind::OutOfMemory.into())
        });
        assert!(failed.values().all(Result::is_err) && failed.len() == 2 && calls == PS_TRIES);

        let mut calls = 0;
        let late = started_by_ps(&pids, &mut |_, left| {
            calls += 1;
            assert!(left <= TOOL);
            Ok(None)
        });
        assert!(late[&7].clone().unwrap_err().contains("timed out") && calls == 1);

        let mut calls = 0;
        let odd = started_by_ps(&pids, &mut |_, _| {
            calls += 1;
            Ok(Some(output(0, &format!("{LIVE}    8 Ss   -\n"), "")))
        });
        assert!(odd[&7] == Ok(Some(20261123070741)) && odd[&8].is_err() && calls == 1);

        let none = started_by_ps(&BTreeSet::new(), &mut |_, _| panic!("no pid to ask for"));
        assert!(none.is_empty());
    }

    #[test]
    fn started_reads_this_process_and_no_process_that_is_gone() {
        assert!(matches!(started(std::process::id()), Ok(Some(_))));
        let mut child = Command::new("true").spawn().unwrap();
        child.wait().unwrap();
        assert_eq!(started(child.id()), Ok(None));
    }

    fn reclaim_when(db: &Connection, told: Result<Option<i64>, String>) -> usize {
        reclaim_by(db, &mut |pids| {
            pids.iter().map(|pid| (*pid, told.clone())).collect()
        })
        .unwrap();
        states(db).len()
    }

    #[test]
    fn a_grant_stays_while_nothing_says_its_holder_is_gone() {
        let db = one_run();
        waiting(&db, 4, 0);
        assert_eq!(reclaim_when(&db, Err("ps: fork failed".to_owned())), 1);
        assert_eq!(reclaim_when(&db, Ok(Some(1))), 1);
        assert_eq!(reclaim_when(&db, Ok(None)), 0);
    }

    #[test]
    fn a_grant_ends_when_its_holders_pid_is_another_process() {
        let db = one_run();
        waiting(&db, 4, 0);
        assert_eq!(reclaim_when(&db, Ok(Some(2))), 0);
    }

    #[test]
    fn a_dead_holders_grant_ends_after_one_that_cannot_be_checked() {
        let db = one_run();
        waiting(&db, 4, 0);
        waiting(&db, 5, 0);
        db.execute(
            "UPDATE grants SET pid = 2 WHERE bytes = ?1",
            [(5 * GB) as i64],
        )
        .unwrap();
        reclaim_by(&db, &mut |pids| {
            assert_eq!(*pids, BTreeSet::from([1, 2]));
            Starts::from([(1, Err("unsure".to_owned())), (2, Ok(None))])
        })
        .unwrap();
        assert_eq!(states(&db), [(4, "waiting".to_owned())]);
    }

    proptest! {
        #[test]
        fn started_of_ps_reads_any_text_without_panicking(line in "[SZa-zJN0-9: ]{0,80}") {
            let _ = started_of_ps(&line);
            let _ = started_of_output(&BTreeSet::from([7]), &output(0, &line, ""));
        }
    }
}
