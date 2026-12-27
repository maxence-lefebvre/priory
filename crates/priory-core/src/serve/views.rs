//! The reads `route` answers itself: evidence, a run's screen, batches, reports and journals.

use super::{SNAPSHOTS, Served};
use crate::{grades, report, screen, state};
use priory_factory::factory::Terminal;
use priory_intake::intake::{self};
use priory_runtime::http::Reply;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What every evidence file is served with: never sniffed, and sandboxed when opened alone.
const EVIDENCE: &str = "X-Content-Type-Options: nosniff\r\nContent-Security-Policy: sandbox\r\n";

/// The same, for an image or a video, which a browser shows in place.
const EVIDENCE_INLINE: &str = "Content-Disposition: inline\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: sandbox\r\n";

/// `GET /api/evidence/{id}`: the item's bytes with the fixed content type of its kind.
pub(super) fn evidence(db: &Connection, home: &Path, id: &str) -> Reply {
    let Ok(id) = id.parse() else {
        return Reply::error(404, "no such path");
    };
    match crate::evidence::served(db, home, id) {
        Ok(Some((sniffed, body))) => Reply {
            status: 200,
            kind: sniffed.media,
            headers: Cow::Borrowed(match sniffed.kind {
                "cast" => EVIDENCE,
                _ => EVIDENCE_INLINE,
            }),
            body: body.into(),
        },
        Ok(None) => Reply::error(404, "no such evidence"),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// `GET /api/asks/{id}/pictures/{n}?v=SHA256`: the bytes Priory stored of the ask's picture when
/// it was asked, with its content type, served as evidence is. A `v` that is not the stored hash,
/// such as an earlier revision's, is not found.
pub(super) fn ask_picture(db: &Connection, ask: &str, n: &str, query: &str) -> Reply {
    let (Ok(ask), Ok(n)) = (ask.parse(), n.parse()) else {
        return Reply::error(404, "no such path");
    };
    // The address names the content, so a later revision's picture never reads as an earlier one.
    let Some(sha256) = query.split('&').find_map(|pair| pair.strip_prefix("v=")) else {
        return Reply::error(404, "no such picture");
    };
    match crate::pictures::served(db, ask, n, sha256) {
        Ok(Some((media, body))) => Reply {
            status: 200,
            kind: crate::pictures::media(&media),
            headers: Cow::Borrowed(EVIDENCE_INLINE),
            body: body.into(),
        },
        Ok(None) => Reply::error(404, "no such picture"),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// `GET /api/asks/{runner}:{ask}/pictures/{n}?v=SHA256`: this machine's copy of another runner's
/// picture, served as a local one. Without a copy, it wants the bytes from that runner over the
/// log and answers `202`, `422` with why the bytes it sent show none, or `503` while it is away.
pub(super) fn remote_picture(
    db: &Connection,
    served: &Served,
    runner: &str,
    ask: &str,
    n: &str,
    query: &str,
) -> Reply {
    let (Ok(ask), Ok(n)) = (ask.parse::<i64>(), n.parse::<i64>()) else {
        return Reply::error(404, "no such path");
    };
    let Some(sha256) = query.split('&').find_map(|pair| pair.strip_prefix("v=")) else {
        return Reply::error(404, "no such picture");
    };
    let now = match intake::now() {
        Ok(now) => now,
        Err(error) => return Reply::error(500, &error),
    };
    let copy = match crate::runners::pictures::copy(db, runner, ask, n, sha256, now) {
        Ok(Some(copy)) => copy,
        Ok(None) => return Reply::error(404, "no such picture"),
        Err(error) => return Reply::error(500, &error.to_string()),
    };
    use crate::runners::pictures::Copy;
    match copy {
        Copy::Kept(media, body) => Reply {
            status: 200,
            kind: crate::pictures::media(&media),
            headers: Cow::Borrowed(EVIDENCE_INLINE),
            body: body.into(),
        },
        Copy::Refused(reason) => Reply::error(422, &reason),
        Copy::Away(since) => {
            let said = json!({
                "error": format!("the picture is on {runner}, last seen {since}: it cannot be read now"),
                "runner": runner,
                "last_seen": (since != "never").then_some(since),
            });
            Reply::json(503, said.to_string())
        }
        Copy::Missing { held, parts } => {
            let from = match crate::runners::local_consumer(db) {
                Ok((from, _)) => from,
                Err(error) => return Reply::error(500, &error.to_string()),
            };
            let wanting = Wanting {
                log: served.remote.log.clone(),
                from,
                runner: runner.to_owned(),
                ask,
                n,
                sha256: sha256.to_owned(),
                now,
            };
            match wanting.start(&WANTS) {
                Ok(()) => Reply::json(
                    202,
                    json!({ "fetching": runner, "held": held, "parts": parts }).to_string(),
                ),
                Err(why) => super::remote::unsent(why, "picture"),
            }
        }
    }
}

/// When this server last asked for each picture, by runner and hash, and why the last ask failed.
type Wants = Mutex<HashMap<(String, String), (Instant, Option<crate::runners::Unsent>)>>;

static WANTS: std::sync::LazyLock<Wants> = std::sync::LazyLock::new(Default::default);

/// A want of another runner's picture that a page's read starts.
struct Wanting {
    log: priory_factory::factory::EventLog,
    from: String,
    runner: String,
    ask: i64,
    n: i64,
    sha256: String,
    now: jiff::Timestamp,
}

/// The one thread that publishes the wants a page's reads start, so the wants of 50 pictures hold
/// one log connection and no request.
static WANTER: std::sync::LazyLock<Mutex<std::sync::mpsc::Sender<Wanting>>> =
    std::sync::LazyLock::new(|| {
        let (sender, wanted) = std::sync::mpsc::channel::<Wanting>();
        std::thread::spawn(move || {
            for wanting in wanted {
                wanting.publish(&WANTS);
            }
        });
        Mutex::new(sender)
    });

impl Wanting {
    /// Queues the want for the publishing thread, at most once a minute per picture. A want that
    /// failed fails the next read, which asks again.
    fn start(self, wants: &'static Wants) -> Result<(), crate::runners::Unsent> {
        let key = (self.runner.clone(), self.sha256.clone());
        let mut asked = wants.lock().unwrap_or_else(PoisonError::into_inner);
        let again = Duration::from_secs(crate::runners::pictures::AGAIN as u64);
        asked.retain(|_, (at, _)| at.elapsed() < again);
        match asked.remove(&key) {
            Some((_, Some(why))) => return Err(why),
            Some(pending) => {
                asked.insert(key, pending);
                return Ok(());
            }
            None => {}
        }
        asked.insert(key, (Instant::now(), None));
        drop(asked);
        let queued = WANTER
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(self);
        queued.map_err(|_| crate::runners::Unsent::Nothing("the server's wants stopped".into()))
    }

    /// Publishes the want, and notes why when it failed.
    fn publish(self, wants: &Wants) {
        let sent = crate::runners::pictures::want(
            &self.log,
            &self.from,
            &self.runner,
            self.ask,
            self.n,
            &self.sha256,
            self.now,
        );
        if let Err(why) = sent {
            let mut asked = wants.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(entry) = asked.get_mut(&(self.runner, self.sha256)) {
                entry.1 = Some(why);
            }
        }
    }
}

/// Every batch, or the one `which` names, as `priory batch show --json` prints it.
/// `GET /api/runs/{id}/screen`: the run's screen, read by at most `SNAPSHOTS` requests at once.
pub(super) fn terminal(db: &Connection, served: &Served, run: &str, query: &str) -> Reply {
    let Ok(run) = run.parse() else {
        return Reply::error(404, "no such path");
    };
    if served.terminal == Terminal::Off {
        return Reply::error(404, "[serve] terminal = \"off\" serves no screen");
    }
    let taken = served.snapshots.fetch_add(1, Ordering::SeqCst);
    let _slot = Slot(&served.snapshots);
    if taken >= SNAPSHOTS {
        return Reply::error(503, "too many screens are being read; retry in a second");
    }
    let have = query.split('&').find_map(|pair| pair.strip_prefix("have="));
    let history = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("history="));
    let history = match history.map(str::parse::<usize>) {
        None => 0,
        Some(Ok(rows)) => rows.min(screen::HISTORY),
        Some(Err(_)) => return Reply::error(400, "history is a number of rows"),
    };
    match screen::read(db, &state::Attach::Run(run), &served.secrets, history) {
        Ok(mut shown) => {
            // Outside the hash, as the setting is not the screen's: the page offers keys only then.
            if served.terminal == Terminal::Type {
                shown["keyboard"] = serde_json::json!(true);
            }
            Reply::json(200, screen::reply(shown, have).to_string())
        }
        Err(screen::Unread::Gone(error)) => Reply::error(404, &error),
        // The run is live, so a later read may show it, or the daemon ends the run.
        Err(screen::Unread::Unreadable(error)) => Reply::error(503, &error),
    }
}

/// How often a live run's tail is read at most, however many pages ask.
const TAIL_EVERY: Duration = Duration::from_secs(10);
/// How long a pane whose read failed waits before the next one, so a hung pane rarely holds a reader.
const TAIL_BACKOFF: Duration = Duration::from_secs(60);
/// Threads reading tails at once; each read also takes a screen slot.
const TAIL_READERS: usize = 2;

/// The last terminal line of each live local run, read in the background so no request waits on
/// tmux, at most once per [`TAIL_EVERY`] a pane, and within the screens' [`SNAPSHOTS`] slots.
pub(crate) struct Tails {
    snapshots: Arc<AtomicUsize>,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    panes: HashMap<i64, Pane>,
    readers: usize,
}

/// A live run's pane: where it is, what its tail showed, and when to read it next.
struct Pane {
    tmux: String,
    session: String,
    tail: Option<(String, String)>,
    next: Instant,
    reading: bool,
}

impl Tails {
    pub(crate) fn new(snapshots: Arc<AtomicUsize>) -> Arc<Tails> {
        Arc::new(Tails {
            snapshots,
            held: Mutex::default(),
        })
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Each of the `live` runs' tail as `{line, at}` when one was read, forgetting every other run,
    /// and readers started for the runs whose read is due.
    fn of(
        self: &Arc<Self>,
        live: Vec<(i64, String, String)>,
        secrets: &[String],
    ) -> HashMap<i64, Value> {
        let now = Instant::now();
        let mut held = self.held();
        held.panes
            .retain(|run, _| live.iter().any(|(id, _, _)| id == run));
        for (run, tmux, session) in live {
            held.panes.entry(run).or_insert(Pane {
                tmux,
                session,
                tail: None,
                next: now,
                reading: false,
            });
        }
        let due = held
            .panes
            .values()
            .filter(|pane| !pane.reading && pane.next <= now)
            .count();
        let start = due.min(TAIL_READERS.saturating_sub(held.readers));
        held.readers += start;
        let tails = held
            .panes
            .iter()
            .filter_map(|(run, pane)| {
                let (line, at) = pane.tail.as_ref()?;
                Some((*run, json!({ "line": line, "at": at })))
            })
            .collect();
        drop(held);
        for _ in 0..start {
            let (tails, secrets) = (Arc::clone(self), secrets.to_vec());
            let started = std::thread::Builder::new()
                .name("tails".to_owned())
                .spawn(move || tails.read(&secrets));
            if started.is_err() {
                self.held().readers -= 1;
            }
        }
        tails
    }

    /// Reads the stalest due pane, again until none is due or no screen slot is free.
    fn read(&self, secrets: &[String]) {
        loop {
            let mut held = self.held();
            let now = Instant::now();
            let next = held
                .panes
                .iter_mut()
                .filter(|(_, pane)| !pane.reading && pane.next <= now)
                .min_by_key(|(_, pane)| pane.next);
            let Some((&run, pane)) = next else {
                held.readers -= 1;
                return;
            };
            if self.snapshots.fetch_add(1, Ordering::SeqCst) >= SNAPSHOTS {
                self.snapshots.fetch_sub(1, Ordering::SeqCst);
                held.readers -= 1;
                return;
            }
            pane.reading = true;
            let (tmux, session) = (pane.tmux.clone(), pane.session.clone());
            drop(held);
            let read = {
                let _slot = Slot(&self.snapshots);
                screen::tail(&tmux, &session, secrets)
            };
            let mut held = self.held();
            let Some(pane) = held.panes.get_mut(&run) else {
                continue;
            };
            pane.reading = false;
            pane.next = Instant::now()
                + match read {
                    Some(_) => TAIL_EVERY,
                    None => TAIL_BACKOFF,
                };
            if let Some(line) = read {
                let same = pane.tail.as_ref().map(|(shown, _)| shown) == line.as_ref();
                if !same {
                    pane.tail = line.map(|line| (line, stamp()));
                }
            }
        }
    }
}

/// Now, as the listings write a time.
fn stamp() -> String {
    intake::now()
        .unwrap_or_else(|_| jiff::Timestamp::now())
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// `GET /api/runs?live=1`: the live runs, each local one with its `tail`, null before its first read
/// and for another runner's run or with `[serve] terminal = "off"`.
pub(super) fn live_runs(db: &Connection, served: &Served) -> rusqlite::Result<Value> {
    let mut listed = crate::listing::live_runs(db, Some(&served.runners))?;
    let tails = match served.terminal {
        Terminal::Off => HashMap::new(),
        _ => {
            let mut statement =
                db.prepare("SELECT id, tmux, session FROM runs WHERE ended IS NULL")?;
            let live = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            served.tails.of(live, &served.secrets)
        }
    };
    for run in listed["runs"].as_array_mut().into_iter().flatten() {
        let local = run.get("runner").is_none();
        let tail = run["run"]
            .as_i64()
            .filter(|_| local)
            .and_then(|id| tails.get(&id).cloned());
        run["tail"] = tail.unwrap_or(Value::Null);
    }
    Ok(listed)
}

/// A place among those counted, such as a screen being read, given back when its request ends, even by a panic.
pub(super) struct Slot<'a>(pub(super) &'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) fn batches(db: &Connection, which: Option<&str>) -> Reply {
    let _snapshot =
        rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Deferred);
    match crate::batch::show(db, which) {
        Ok(shown) => Reply::json(200, shown.to_string()),
        Err(error) if error.starts_with("there is no batch") => Reply::error(404, &error),
        Err(error) => Reply::error(500, &error),
    }
}

/// A report's `since=WINDOW&by=SPLIT` query: its window, its split, one of `splits`, the first by
/// default, and with `machines`, a `machine=RUNNER` that names one of them.
fn window_by(
    db: &Connection,
    report: &str,
    query: &str,
    splits: &[&str],
    machines: Option<&[String]>,
) -> Result<(report::Window, String, Option<String>), Reply> {
    let (mut since, mut by, mut machine) = (None, splits[0].to_owned(), None);
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let Some((name @ ("since" | "by" | "machine"), value)) = pair.split_once('=') else {
            return Err(refused(report, machines));
        };
        if name == "machine" && machines.is_none() {
            return Err(refused(report, machines));
        }
        let Some(value) = decode(value) else {
            return Err(Reply::error(
                400,
                &format!("{name} is not percent-encoded UTF-8"),
            ));
        };
        match name {
            "since" => since = Some(value),
            "machine" => machine = Some(value),
            _ => by = value,
        }
    }
    if let (Some(machine), Some(machines)) = (&machine, machines)
        && !machines.contains(machine)
    {
        return Err(Reply::error(
            400,
            &format!("machine is none of the runners {}", machines.join(", ")),
        ));
    }
    if !splits.contains(&by.as_str()) {
        return Err(Reply::error(
            400,
            &format!("by is none of {}", splits.join(", ")),
        ));
    }
    let now = intake::now().map_err(|error| Reply::error(500, &error))?;
    let window = report::window(db, since.as_deref(), &now.to_string())
        .map_err(|refusal| Reply::error(400, &refusal))?;
    Ok((window, by, machine))
}

fn refused(report: &str, machines: Option<&[String]>) -> Reply {
    let takes = match machines {
        Some(_) => "since=WINDOW, by=SPLIT and machine=RUNNER",
        None => "since=WINDOW and by=SPLIT",
    };
    Reply::error(400, &format!("{report} takes {takes}"))
}

/// `GET /api/costs?since=WINDOW&by=SPLIT&machine=RUNNER`: what `priory costs --json` prints.
pub(super) fn costs(db: &Connection, served: &Served, query: &str) -> Reply {
    let runners = Some(&served.runners[..]);
    let (window, by, machine) = match window_by(db, "costs", query, &report::BY, runners) {
        Ok(window_by) => window_by,
        Err(reply) => return reply,
    };
    let now = match intake::now() {
        Ok(now) => now.to_string(),
        Err(error) => return Reply::error(500, &error),
    };
    let spend = crate::spend::report(db, &served.book, &now)
        .and_then(|caps| crate::spend::held(db).map(|held| (caps, held)));
    let (caps, held) = match spend {
        Ok(spend) => spend,
        Err(error) => return Reply::error(500, &error.to_string()),
    };
    let machine = machine.as_deref();
    match report::costs(db, &served.prices, &served.runners, &window, &by, machine) {
        Ok(costs) => Reply::json(200, costs.with_caps(caps, held).json().to_string()),
        Err(error) => Reply::error(500, &error),
    }
}

/// `GET /api/grades?since=WINDOW`: what `priory grades --json` prints.
pub(super) fn grades(db: &Connection, query: &str) -> Reply {
    let mut since = None;
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let Some(("since", value)) = pair.split_once('=') else {
            return Reply::error(400, "grades takes since=WINDOW");
        };
        let Some(value) = decode(value) else {
            return Reply::error(400, "since is not percent-encoded UTF-8");
        };
        since = Some(value);
    }
    let now = match intake::now() {
        Ok(now) => now.to_string(),
        Err(error) => return Reply::error(500, &error),
    };
    let since = match since
        .map(|since| report::start(db, &since, &now))
        .transpose()
    {
        Ok(since) => since,
        Err(refusal) => return Reply::error(400, &refusal),
    };
    match grades::grades(db, since, false) {
        Ok(grades) => Reply::json(200, grades.json().to_string()),
        Err(error) => Reply::error(500, &error),
    }
}

/// `GET /api/attention?since=WINDOW&by=SPLIT`: what `priory report attention --json` prints.
pub(super) fn attention(db: &Connection, query: &str) -> Reply {
    let (window, by, _) = match window_by(db, "attention", query, &report::attention::BY, None) {
        Ok(window_by) => window_by,
        Err(reply) => return reply,
    };
    match report::attention::attention(db, &window, &by) {
        Ok(attention) => Reply::json(200, attention.json().to_string()),
        Err(error) => Reply::error(500, &error),
    }
}

/// `GET /api/journals`: each trigger with a journal, with its trigger's `keep` and `reads`.
pub(super) fn journals(db: &Connection, served: &Served) -> Reply {
    match crate::journals::listed(db) {
        Ok(mut listed) => {
            for journal in &mut listed {
                let trigger = journal["trigger"].as_str().unwrap_or_default();
                let kept = served.journals.get(trigger);
                journal["keep"] = kept.map_or(serde_json::Value::Null, |kept| kept["keep"].clone());
                journal["reads"] = kept.map_or(serde_json::json!([]), |kept| kept["reads"].clone());
            }
            Reply::json(200, serde_json::json!({ "journals": listed }).to_string())
        }
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// `GET /api/journals/{trigger}?before=SEQ&kind=KIND`: a page of its entries, newest first;
/// `GET /api/journals/{trigger}/documents`: its documents without their bodies; and
/// `GET /api/journals/{trigger}/documents/{name}`: one document with its body.
pub(super) fn journal(db: &Connection, rest: &str, query: &str) -> Reply {
    // Each part is percent-encoded, so a `/` inside a trigger or document name never splits it.
    let parts: Vec<Option<String>> = rest.split('/').map(decode).collect();
    let (trigger, documents, name) = match &parts[..] {
        [Some(trigger)] => (trigger, false, None),
        [Some(trigger), Some(part)] if part == "documents" => (trigger, true, None),
        [Some(trigger), Some(part), Some(name)] if part == "documents" => {
            (trigger, true, Some(name))
        }
        _ => return Reply::error(404, "no such path"),
    };
    if trigger.is_empty() || name.is_some_and(String::is_empty) {
        return Reply::error(404, "no such path");
    }
    let read = if documents {
        if !query.is_empty() {
            return Reply::error(400, "documents take no parameter");
        }
        match name {
            None => crate::journals::listed_documents(db, trigger),
            Some(name) => match crate::journals::opened_document(db, trigger, name) {
                Ok(Some(document)) => Ok(document),
                Ok(None) => return Reply::error(404, "no such document"),
                Err(error) => Err(error),
            },
        }
    } else {
        let (mut before, mut kind) = (None, None);
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            match pair.split_once('=') {
                Some(("before", value)) => match value.parse::<i64>() {
                    Ok(seq) => before = Some(seq),
                    Err(_) => return Reply::error(400, "before is a log position"),
                },
                Some(("kind", value)) => match decode(value) {
                    Some(value) => kind = Some(value),
                    None => return Reply::error(400, "kind is not percent-encoded UTF-8"),
                },
                _ => return Reply::error(400, "a journal takes before=SEQ and kind=KIND"),
            }
        }
        crate::journals::page(db, trigger, before, kind.as_deref())
    };
    match read {
        Ok(read) => Reply::json(200, read.to_string()),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// The time from which `/api/tasks` keeps ended tasks: a week ago, or none for `all=1`.
pub(super) fn since(query: &str) -> Result<Option<String>, Reply> {
    match query {
        "all=1" => Ok(None),
        "" => week_ago(),
        _ => Err(Reply::error(400, "this listing takes one parameter: all=1")),
    }
}

/// The repository and number of `github:OWNER/REPO#N`.
pub(super) fn pull_request(resource: &str) -> Option<(String, u64)> {
    let (repo, number) = resource.strip_prefix("github:")?.split_once('#')?;
    let (owner, name) = repo.split_once('/')?;
    let part = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    (part(owner) && part(name))
        .then(|| Some((repo.to_owned(), number.parse().ok()?)))
        .flatten()
}

/// The time a week ago, from which a listing keeps closed rows.
pub(super) fn week_ago() -> Result<Option<String>, Reply> {
    let now = intake::now().map_err(|error| Reply::error(500, &error))?;
    let week = now
        .checked_sub(jiff::SignedDuration::from_hours(7 * 24))
        .map_err(|error| Reply::error(500, &error.to_string()))?;
    Ok(Some(week.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()))
}

/// A query value with its `%XX` escapes and `+` decoded; none when an escape or the UTF-8 is broken.
pub(crate) fn decode(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        bytes.push(match byte {
            b'+' => b' ',
            b'%' => {
                let hex = std::str::from_utf8(rest.get(..2)?)
                    .ok()
                    .filter(|hex| hex.bytes().all(|digit| digit.is_ascii_hexdigit()))?;
                rest = &rest[2..];
                u8::from_str_radix(hex, 16).ok()?
            }
            byte => byte,
        });
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::pull_request;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn a_pr_parameter_parses_to_the_resource_it_names_or_is_refused(
            text in "(github:)?[a-z./#0-9+-]{0,30}|.{0,40}"
        ) {
            if let Some((repo, number)) = pull_request(&text) {
                let resource = format!("github:{repo}#{number}");
                prop_assert_eq!(pull_request(&resource), Some((repo, number)));
            }
        }
    }

    #[test]
    fn a_pr_parameter_names_a_github_pull_request() {
        assert_eq!(
            pull_request("github:o-1/r.s#7"),
            Some(("o-1/r.s".to_owned(), 7))
        );
        for bad in [
            "github:o/r",
            "github:o#7",
            "github:/r#7",
            "github:o/r/x#7",
            "linear:E-7",
        ] {
            assert_eq!(pull_request(bad), None, "{bad}");
        }
    }
}
