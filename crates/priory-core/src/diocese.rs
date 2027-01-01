//! The diocese's gateway: an HTTP MCP endpoint that a cloud run reaches with a run grant's token.
//! It serves `whoami`, which acts on nothing, and `ask`, `wait` and `result`, which it hands to the
//! runner that owns the run's task through the log and answers with that runner's reply.

use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_intake::intake::{self, OUTPUT, TASK_CLAIMED as CLAIMED};
use priory_intake::log::Log;
use priory_intake::log::sql::GATEWAY_CONSUMER;
use priory_runtime::http::{self, Lane, Reply, Request};
use priory_runtime::mcp;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod headers;

/// A runner made a run grant: the cloud session it binds, or a token's hash for a grant made by
/// hand, and how long it lasts from when the log took it.
pub const GRANTED: &str = "priory.run.granted";
/// A run grant stops working.
pub const REVOKED: &str = "priory.run.revoked";
/// The gateway hands a cloud session's tool call to the runner that made its grant.
pub const CALLED: &str = "priory.run.called";
/// That runner applied the call once, with this text or error.
pub const REPLIED: &str = "priory.run.replied";

/// The variable that holds the cloud key: on the gateway's machine, in the cloud environment, and on
/// a runner that screens its cloud runs' pushes for it.
pub const CLOUD_KEY: &str = "PRIORY_CLOUD_KEY";
/// The header that names a cloud session: `cse_<suffix>` for the session the runner knows as
/// `session_<suffix>`.
const SESSION: &str = "x-priory-session";

/// The one path the gateway serves.
const PATH: &str = "/mcp";
/// The largest request body the gateway reads; a longer one gets 413 before it is read.
const BODY: usize = 64 * 1024;
/// How old the last good read of the log may be before every call gets 503, so a revocation the
/// gateway cannot read never leaves a grant working.
const STALE: Duration = Duration::from_secs(10);
/// The most bytes of a tool or method name an audit line keeps.
const TOOL: usize = 64;
/// Calls a minute one grant may make.
const CALLS: u32 = 60;
/// New calls a minute one grant may hand to its runner through the log.
const HANDED: u32 = 6;
/// The largest arguments, as JSON, a call hands to its runner.
const ARGUMENTS: usize = 8 * 1024;
/// Refused requests a minute, from anyone: behind the TLS proxy every peer is loopback anyway.
const REFUSALS: u32 = 10;
const MINUTE: Duration = Duration::from_secs(60);
/// How long a call waits for its runner's reply: the bound a run's MCP server waits on the socket.
const REPLY: Duration = Duration::from_secs(40);
/// How many calls wait for a reply at once.
// shortcut: the server has 8 handler threads, so past 8 waiting calls the rest queue; raise its
// threads for this lane if a factory runs more cloud sessions at once.
const WAITING: usize = 128;
/// How many calls of one grant wait for a reply at once, so one session whose runner is away cannot
/// hold every handler thread.
const GRANT_WAITING: usize = 2;

/// Makes a grant that lasts `span`, such as `30m`, publishes its hash on the log, and returns the
/// grant's id and its token as JSON. The token reaches nothing else.
pub fn grant(factory: &Factory, span: &str) -> Result<String, String> {
    let seconds = span
        .parse::<jiff::SignedDuration>()
        .map_err(|error| format!("--for {span}: {error}"))?
        .as_secs();
    if seconds < 1 {
        return Err(format!("--for {span}: a grant lasts at least 1s"));
    }
    let token = crate::serve::new_secret()?;
    let id = uuid::Uuid::now_v7().to_string();
    let data = json!({ "grant": id, "hash": hash(&token), "seconds": seconds, "task": null,
        "run": null, "runner": null });
    crate::runners::publish(factory.log(), &Message::new(GRANTED, data).subject(&id))?;
    Ok(json!({ "grant": id, "token": token }).to_string())
}

/// The cloud key this process holds in `PRIORY_CLOUD_KEY`, or none when it is unset, or why it is
/// no key: 32 hex digits, as `openssl rand -hex 16` prints, so a push scan finds it.
pub fn cloud_key() -> Result<Option<String>, String> {
    let Ok(key) = std::env::var(CLOUD_KEY) else {
        return Ok(None);
    };
    parse_key(&key).map(Some).ok_or_else(|| {
        format!("{CLOUD_KEY} is not 32 hex digits: make one with `openssl rand -hex 16`")
    })
}

/// The cloud key `text` holds, in lower case, or none when it is no 32 hex digits.
fn parse_key(text: &str) -> Option<String> {
    let key = text.trim();
    (key.len() == TOKEN && key.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| key.to_ascii_lowercase())
}

/// The `<id>` of the cloud session id `cse_<id>` that `header` holds, or none when it holds none.
fn session_suffix(header: &[u8]) -> Option<&str> {
    std::str::from_utf8(header)
        .ok()
        .and_then(|session| session.strip_prefix("cse_"))
        .filter(|suffix| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Publishes that grant `id` stops working.
pub fn revoke(factory: &Factory, id: &str) -> Result<String, String> {
    let data = json!({ "grant": id });
    crate::runners::publish(factory.log(), &Message::new(REVOKED, data).subject(id))?;
    Ok(format!(
        "grant {id} revoked: the gateway refuses it once it reads the log"
    ))
}

/// Serves the gateway on `listen`, a loopback address, until the process ends. It reads the log as
/// `priory.gateway` once before it listens and then each second.
pub fn serve(factory: &Factory, listen: SocketAddr) -> Result<(), String> {
    if !listen.ip().is_loopback() {
        return Err(format!(
            "{listen} is beyond this machine: the gateway listens on loopback, behind a TLS proxy"
        ));
    }
    let home = priory_runtime::runtime::home();
    std::fs::create_dir_all(&home).map_err(|error| format!("{}: {error}", home.display()))?;
    let state = home.join("diocese-gateway.db");
    let db = open(&state)?;
    let log = priory_intake::log::open(factory.log()).map_err(|error| error.to_string())?;
    log.declare(&intake::output())
        .map_err(|error| error.to_string())?;
    let audit = home.join("diocese-gateway.audit.jsonl");
    let audit = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&audit)
        .map_err(|error| format!("{}: {error}", audit.display()))?;
    let key = cloud_key()?;
    if key.is_none() && factory.cloud_gateway().is_some() {
        eprintln!(
            "priory gateway: [cloud] gateway = true but {CLOUD_KEY} is unset: every cloud session's call gets 401"
        );
    }
    let gate = Arc::new(Gate {
        key: key.map(|key| hash(&key)),
        audit: Mutex::new(audit),
        calls: Mutex::new(Window::default()),
        handed: Mutex::new(Window::default()),
        refusals: Mutex::new(Window::default()),
        synced: Mutex::new(priory_runtime::clock::stopwatch()),
        waiting: Mutex::new(HashMap::new()),
    });
    gate.sync(&*log, &db)?;
    let listener =
        TcpListener::bind(listen).map_err(|error| format!("listen on {listen}: {error}"))?;
    let bound = listener.local_addr().map_err(|error| error.to_string())?;
    // Every path but `PATH` needs this token, which nobody holds.
    let nobody = crate::serve::new_secret()?;
    let served = Arc::clone(&gate);
    let events = factory.log().clone();
    let make = move || {
        let (state, events) = (state.clone(), events.clone());
        worker(Arc::clone(&served), move || {
            let log = priory_intake::log::open(&events).map_err(|error| error.to_string());
            open(&state).and_then(|db| Ok((db, log?)))
        })
    };
    http::serve(
        listener,
        nobody,
        Vec::new(),
        &[PATH],
        BODY,
        |_| http::WRITE,
        // Any method on `PATH` reaches the handler, which answers 405 to all but POST.
        |path| path == PATH,
        |_| Lane::Write,
        |_| Reply::error(404, "no such path"),
        make,
    )
    .map_err(|error| format!("start the server threads: {error}"))?;
    eprintln!("priory: serving on http://{bound}");
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if let Err(error) = gate.sync(&*log, &db) {
            eprintln!("priory gateway: read the log: {error}");
        }
    }
}

/// A handler thread's worker. It opens its connections on its first request, and again on each
/// one after a failed open, so a log that was down at start is reached once it is back.
fn worker(
    gate: Arc<Gate>,
    mut connect: impl FnMut() -> Result<(Connection, Box<dyn Log>), String>,
) -> impl FnMut(&Request) -> Reply {
    let mut opened = None;
    move |request: &Request| {
        if opened.is_none() {
            match connect() {
                Ok(connections) => opened = Some(connections),
                Err(error) => eprintln!("priory gateway: open the state or the log: {error}"),
            }
        }
        match &opened {
            Some((db, log)) => gate.handle(db, &**log, request),
            None => Reply::error(503, UNREACHABLE),
        }
    }
}

/// What a worker answers while it cannot open the gateway's state or the log; stderr says why.
const UNREACHABLE: &str = "the gateway cannot reach its state or the log: retry in a minute";

fn open(path: &Path) -> Result<Connection, String> {
    let db = Connection::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    db.busy_timeout(Duration::from_secs(5))
        .and_then(|()| {
            db.execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE IF NOT EXISTS grants (
                     id TEXT PRIMARY KEY,
                     hash TEXT UNIQUE,
                     deadline INTEGER,
                     revoked INTEGER NOT NULL DEFAULT 0
                 );",
            )?;
            let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
            if version == 0 {
                // The grants a runner makes per cloud run name their task, run and runner.
                db.execute_batch(
                    "BEGIN IMMEDIATE;
                 ALTER TABLE grants ADD COLUMN task TEXT;
                 ALTER TABLE grants ADD COLUMN run INTEGER;
                 ALTER TABLE grants ADD COLUMN runner TEXT;
                 CREATE TABLE claims (key TEXT PRIMARY KEY, runner TEXT NOT NULL);
                 CREATE TABLE calls (
                     key TEXT PRIMARY KEY,
                     call TEXT NOT NULL,
                     delivered INTEGER NOT NULL DEFAULT 0
                 );
                 CREATE TABLE replies (
                     call TEXT PRIMARY KEY,
                     text TEXT NOT NULL,
                     error INTEGER NOT NULL
                 );
                 PRAGMA user_version = 1;
                 COMMIT;",
                )?;
            }
            if version <= 1 {
                // A call names its grant, so the calls and replies of an ended grant are pruned.
                db.execute_batch(
                    "BEGIN IMMEDIATE;
                     ALTER TABLE calls ADD COLUMN grant_id TEXT;
                     PRAGMA user_version = 2;
                     COMMIT;",
                )?;
            }
            if version <= 2 {
                // A cloud run's grant names its session instead of a token's hash.
                db.execute_batch(
                    "BEGIN IMMEDIATE;
                     ALTER TABLE grants ADD COLUMN session TEXT;
                     CREATE UNIQUE INDEX grants_session ON grants (session);
                     PRAGMA user_version = 3;
                     COMMIT;",
                )?;
            }
            Ok(())
        })
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(db)
}

pub(crate) fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The length of a run grant's token: 128 bits in hex.
const TOKEN: usize = 32;

/// Whether `text` holds the token whose SHA-256 is `hash`, in any case. It hashes every run of
/// `TOKEN` hex digits, so the runner never keeps the token itself.
pub(crate) fn holds_token(text: &str, hash: &str) -> bool {
    let hex: Vec<u8> = text.bytes().map(|byte| byte.to_ascii_lowercase()).collect();
    hex.split(|byte| !byte.is_ascii_hexdigit())
        .filter(|run| run.len() >= TOKEN)
        .any(|run| {
            run.windows(TOKEN).any(|window| {
                let digest = Sha256::digest(window);
                digest
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
                    == hash
            })
        })
}

/// Counts per key within the current minute.
#[derive(Default)]
struct Window {
    start: Option<Instant>,
    counts: HashMap<String, u32>,
}

impl Window {
    /// Counts one for `key`, and returns its count this minute.
    fn count(&mut self, key: &str) -> u32 {
        if self.start.is_none_or(|start| start.elapsed() >= MINUTE) {
            self.start = Some(priory_runtime::clock::stopwatch());
            self.counts.clear();
        }
        let count = self.counts.entry(key.to_owned()).or_default();
        *count += 1;
        *count
    }
}

/// `text` cut to at most `bytes` bytes, on a character boundary.
fn cut(text: &str, bytes: usize) -> &str {
    let end = (0..=bytes.min(text.len()))
        .rev()
        .find(|end| text.is_char_boundary(*end))
        .unwrap_or_default();
    &text[..end]
}

struct Gate {
    /// The SHA-256 of the cloud key, which every cloud session sends with its session's id.
    key: Option<String>,
    audit: Mutex<std::fs::File>,
    calls: Mutex<Window>,
    /// The new calls each grant handed to its runner this minute.
    handed: Mutex<Window>,
    refusals: Mutex<Window>,
    /// When the gateway last read the log to its end.
    synced: Mutex<Instant>,
    /// How many calls of each grant wait for a runner's reply.
    waiting: Mutex<HashMap<String, usize>>,
}

/// One call that waits for its runner's reply, counted while it lives.
struct Waiting<'g> {
    gate: &'g Gate,
    grant: String,
}

impl<'g> Waiting<'g> {
    /// Counts a call of `grant`, unless as many wait as may.
    fn begin(gate: &'g Gate, grant: &str) -> Option<Self> {
        let mut waiting = gate.waiting.lock().ok()?;
        let all: usize = waiting.values().sum();
        let mine = waiting.entry(grant.to_owned()).or_default();
        if all >= WAITING || *mine >= GRANT_WAITING {
            return None;
        }
        *mine += 1;
        Some(Waiting {
            gate,
            grant: grant.to_owned(),
        })
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if let Ok(mut waiting) = self.gate.waiting.lock()
            && let Some(count) = waiting.get_mut(&self.grant)
        {
            *count -= 1;
            if *count == 0 {
                waiting.remove(&self.grant);
            }
        }
    }
}

impl Gate {
    /// Records each grant and revocation the log holds past the gateway's cursor, and moves it. A
    /// message it cannot record is skipped with an audit line, so it never blocks the ones after it.
    /// It counts as current from the start of each read that reaches the log's newest message,
    /// so a log that never empties while calls flow does not make it stale.
    fn sync(&self, log: &dyn Log, db: &Connection) -> Result<(), String> {
        loop {
            let began = priory_runtime::clock::stopwatch();
            let newest = log
                .messages(OUTPUT, None, 1)
                .map_err(|error| error.to_string())?
                .first()
                .map(|newest| newest.seq);
            let read = log
                .read(GATEWAY_CONSUMER, OUTPUT, 100)
                .map_err(|error| error.to_string())?;
            if read.is_empty() {
                prune(db)?;
                self.synced_at(began);
                return Ok(());
            }
            // One transaction and one acknowledgement a read: a read handed again after a crash
            // replays in order onto what it recorded, and no call sees it halfway.
            let tx = db
                .unchecked_transaction()
                .map_err(|error| error.to_string())?;
            let mut recorded = None;
            for delivery in &read {
                if let Err(why) = record(&tx, delivery) {
                    let grant = delivery.message.data["grant"].as_str();
                    let kind = &delivery.message.kind;
                    // An unrecorded revocation stays unread, so the gateway goes stale and
                    // answers 503 rather than keep its grant working.
                    if kind == REVOKED && grant.is_some_and(|grant| !grant.is_empty()) {
                        if tx.commit().is_ok()
                            && let Some(recorded) = recorded
                        {
                            let _ = log.ack(GATEWAY_CONSUMER, recorded);
                        }
                        return Err(format!("record the revocation of {grant:?}: {why}"));
                    }
                    self.audit(grant, None, None, &format!("skipped {kind}: {why}"));
                }
                recorded = Some(delivery);
            }
            tx.commit().map_err(|error| error.to_string())?;
            if let Some(recorded) = recorded {
                log.ack(GATEWAY_CONSUMER, recorded)
                    .map_err(|error| error.to_string())?;
            }
            if read
                .last()
                .is_some_and(|last| newest.is_none_or(|newest| last.seq >= newest))
            {
                self.synced_at(began);
            }
        }
    }

    /// Notes that every message published before `began` is recorded.
    fn synced_at(&self, began: Instant) {
        if let Ok(mut synced) = self.synced.lock() {
            *synced = began;
        }
    }

    fn handle(&self, db: &Connection, log: &dyn Log, request: &Request) -> Reply {
        if self
            .synced
            .lock()
            .is_ok_and(|synced| synced.elapsed() > STALE)
        {
            return Reply::error(503, "the gateway cannot read the log: retry in a minute");
        }
        if request.method != "POST" {
            return Reply::error(405, "POST a JSON-RPC message to /mcp");
        }
        let line = String::from_utf8_lossy(request.body);
        let message: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        let grant = match self.grant(db, request, message["method"] == "tools/call") {
            Ok(grant) => grant,
            Err(Refused::Ended(grant)) => return self.ended(&grant, &message),
            Err(Refused::Why(why)) => {
                let count = self.refusals.lock().map_or(u32::MAX, |mut w| w.count(""));
                // Past the limit, one line says so and the rest go unwritten.
                match count {
                    ..=REFUSALS => self.audit(None, None, Some(401), &why),
                    count if count == REFUSALS + 1 => {
                        let over = format!("over {REFUSALS} refusals a minute: {why}");
                        self.audit(None, None, Some(429), &over);
                    }
                    _ => {}
                }
                let status = if count <= REFUSALS { 401 } else { 429 };
                return limited(status, &why);
            }
        };
        let id = grant.id.as_str();
        if self.calls.lock().map_or(u32::MAX, |mut w| w.count(id)) > CALLS {
            let why = format!("over {CALLS} calls a minute");
            self.audit(Some(id), None, Some(429), &why);
            return limited(429, &why);
        }
        let modern = mcp::modern(&message["params"]);
        if let Some(why) = modern
            .then(|| headers::mismatch(request, &message))
            .flatten()
        {
            self.audit(Some(id), None, Some(400), &why);
            let reply = json!({ "jsonrpc": "2.0", "id": message["id"],
                "error": { "code": -32020, "message": why } });
            return Reply::json(400, reply.to_string());
        }
        let tool = match message["method"].as_str() {
            Some("tools/call") => message["params"]["name"].as_str(),
            method => method,
        }
        .map(|tool| cut(tool, TOOL));
        let deadline = jiff::Timestamp::from_second(grant.deadline)
            .map_or_else(|_| grant.deadline.to_string(), |at| at.to_string());
        let call = |params: &Value| match params["name"].as_str() {
            Some("whoami") => Ok(json!({ "content": [{ "type": "text", "text":
                format!("run grant {id}, valid until {deadline}: the gateway reached Priory") }] })),
            Some(tool @ ("ask" | "wait" | "result")) => {
                let reply = self.hand_over(db, log, &grant, tool, &params["arguments"]);
                let (text, failed) = match reply {
                    Ok(text) => (text, false),
                    Err(text) => (text, true),
                };
                Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": failed }))
            }
            _ => Err("the gateway serves whoami, ask, wait and result".to_owned()),
        };
        let mut tools = mcp::gateway_tools();
        tools
            .as_array_mut()
            .expect("tools are a list")
            .insert(0, whoami());
        let (status, body, outcome) = match mcp::respond(&line, &tools, INSTRUCTIONS, &call) {
            None => (202, String::new(), "notification".to_owned()),
            Some(reply) => {
                let failed = reply["result"]["isError"] == true;
                let outcome = reply["error"]["message"].as_str().map_or_else(
                    || {
                        if failed {
                            "refused".to_owned()
                        } else {
                            "served".to_owned()
                        }
                    },
                    // The error may echo the method name: keep as much of it as of a tool's.
                    |error| format!("error: {}", cut(error, TOOL + 32)),
                );
                let status = match reply["error"]["code"].as_i64() {
                    Some(code) if modern => headers::status(code),
                    _ => 200,
                };
                (status, reply.to_string(), outcome)
            }
        };
        self.audit(Some(id), tool, Some(status), &outcome);
        Reply::json(status, body)
    }

    /// Hands `tool` to the runner of `grant` through the log, and returns its reply, or why there is
    /// none. A call that got no reply is the same call when the session makes it again, so the
    /// runner applies it once; once a reply reached the session, the same arguments make a new call.
    fn hand_over(
        &self,
        db: &Connection,
        log: &dyn Log,
        grant: &Grant,
        tool: &str,
        arguments: &Value,
    ) -> Result<String, String> {
        let Some(run) = grant.run else {
            return Err(format!(
                "run grant {} names no cloud run, so it reaches whoami only",
                grant.id
            ));
        };
        let runner = grant.runner.as_deref();
        // With no runner files, one runner owns every task and no claim names it.
        if let (Some(task), Some(runner)) = (&grant.task, runner) {
            let owner: Option<String> = db
                .query_row("SELECT runner FROM claims WHERE key = ?1", [task], |row| {
                    row.get(0)
                })
                .optional()
                .map_err(|error| error.to_string())?;
            if let Some(owner) = owner.filter(|owner| owner != runner) {
                return Err(format!(
                    "task {task} moved to runner {owner}, so run grant {} no longer reaches it",
                    grant.id
                ));
            }
        }
        let owner = runner.map_or_else(
            || "its runner".to_owned(),
            |runner| format!("runner {runner}"),
        );
        if let Some(why) = mcp::gateway_refusal(tool, arguments) {
            return Err(why);
        }
        let text = arguments.to_string();
        if text.len() > ARGUMENTS {
            return Err(format!(
                "{tool}'s arguments are {} bytes, over the gateway's {ARGUMENTS}",
                text.len()
            ));
        }
        let key = hash(&format!("{}\n{tool}\n{text}", grant.id));
        let pending: bool = db
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM calls WHERE key = ?1 AND NOT delivered)",
                [&key],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        // A call made again for its reply adds nothing to the log, so only new calls count.
        if !pending
            && self
                .handed
                .lock()
                .map_or(u32::MAX, |mut w| w.count(&grant.id))
                > HANDED
        {
            return Err(format!(
                "over {HANDED} new calls a minute: call again in a minute"
            ));
        }
        let Some(_waiting) = Waiting::begin(self, &grant.id) else {
            return Err(format!(
                "over {GRANT_WAITING} calls of this grant, or {WAITING} in all, wait on their runners: call again in a minute"
            ));
        };
        // The call is stored before it is published, and a call with no reply yet is the same call
        // again, so two requests or a crash between the two never make a second call.
        let mine = uuid::Uuid::now_v7().to_string();
        db.execute(
            "INSERT INTO calls (key, call, grant_id) VALUES (?1, ?2, ?3)
             ON CONFLICT (key) DO UPDATE SET call = ?2, delivered = 0 WHERE delivered",
            params![key, mine, grant.id],
        )
        .map_err(|error| error.to_string())?;
        let call: String = db
            .query_row("SELECT call FROM calls WHERE key = ?1", [&key], |row| {
                row.get(0)
            })
            .map_err(|error| error.to_string())?;
        let data = json!({ "call": call, "grant": grant.id, "run": run, "runner": runner,
            "tool": tool, "arguments": arguments });
        // The log keeps the first message of an id, so publishing the same call again adds nothing.
        let id = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, call.as_bytes());
        let message = Message::new(CALLED, data)
            .id(id)
            .subject(&call)
            .time(intake::now()?);
        // The log's error may name its role or host: stderr keeps it, the session gets a fixed line.
        if let Err(error) = log.publish(OUTPUT, &message) {
            eprintln!("priory gateway: hand call {call} to {owner}: {error}");
            return Err(UNREACHABLE.to_owned());
        }
        let Some(reply) = self.reply(db, &call)? else {
            return Err(format!(
                "{owner} is away: it applies the call once it reads the log. Call the tool again with the same arguments for its reply"
            ));
        };
        db.execute("UPDATE calls SET delivered = 1 WHERE key = ?1", [&key])
            .map_err(|error| error.to_string())?;
        reply
    }

    /// The reply to `call` once the log holds it, or none within `REPLY`.
    #[allow(clippy::type_complexity)]
    fn reply(&self, db: &Connection, call: &str) -> Result<Option<Result<String, String>>, String> {
        let deadline = priory_runtime::clock::stopwatch() + REPLY;
        loop {
            let found = db
                .query_row(
                    "SELECT text, error FROM replies WHERE call = ?1",
                    [call],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
                )
                .optional()
                .map_err(|error| error.to_string())?;
            if let Some((text, error)) = found {
                return Ok(Some(if error { Err(text) } else { Ok(text) }));
            }
            if priory_runtime::clock::stopwatch() >= deadline {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The grant the request names, while it is live, or why it is refused. A cloud session sends
    /// the cloud key and its session's id; any other caller sends a grant's token. A session whose
    /// grant the gateway has not read yet still connects, but no tool call of it passes.
    fn grant(
        &self,
        db: &Connection,
        request: &Request,
        calls_tool: bool,
    ) -> Result<Grant, Refused> {
        let token = request
            .header("authorization")
            .and_then(|value| value.get(..7).zip(value.get(7..)))
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case(b"bearer "))
            .and_then(|(_, token)| std::str::from_utf8(token).ok())
            .ok_or("send the run grant's token as `Authorization: Bearer <token>`")?;
        let Some(session) = request.header(SESSION) else {
            return self.granted(db, "hash", &hash(token));
        };
        // Equal digests say nothing of where two keys differ, so the comparison leaks no prefix.
        let sent = parse_key(token).map(|key| hash(&key));
        if sent.is_none() || self.key != sent {
            return Err("the cloud key is wrong, or the gateway has none".into());
        }
        let suffix = session_suffix(session)
            .ok_or("send the session's id as `X-Priory-Session: cse_<id>`")?;
        match self.granted(db, "session", &format!("session_{suffix}")) {
            Err(_) if !calls_tool => Ok(Grant {
                id: format!("cse_{suffix}"),
                deadline: i64::MAX,
                task: None,
                run: None,
                runner: None,
            }),
            found => found,
        }
    }

    /// The live grant whose `column`, `hash` or `session`, is `value`, or why there is none.
    fn granted(&self, db: &Connection, column: &str, value: &str) -> Result<Grant, Refused> {
        let found = db
            .query_row(
                &format!(
                    "SELECT id, deadline, revoked, task, run, runner FROM grants WHERE {column} = ?1"
                ),
                [value],
                |row| {
                    Ok((
                        Grant {
                            id: row.get(0)?,
                            deadline: row.get(1)?,
                            task: row.get(3)?,
                            run: row.get(4)?,
                            runner: row.get(5)?,
                        },
                        row.get::<_, bool>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| error.to_string())?;
        let Some((grant, revoked)) = found else {
            return Err(match column {
                "session" => format!("no run grant names cloud session {value}"),
                _ => "no run grant has this token".to_owned(),
            }
            .into());
        };
        let why = if revoked {
            format!("run grant {} is revoked", grant.id)
        } else if intake::now()?.as_second() >= grant.deadline {
            format!("run grant {} has expired", grant.id)
        } else {
            return Ok(grant);
        };
        // The session sent the right key, so it may read that its last run ended.
        Err(match column {
            "session" => Refused::Ended(grant.id),
            _ => Refused::Why(why),
        })
    }

    /// The answer to a tool call of a cloud session whose grant ended: a tool error that tells it
    /// to stop, since a 401 reads to its client as a wrong header.
    fn ended(&self, grant: &str, message: &Value) -> Reply {
        if self.calls.lock().map_or(u32::MAX, |mut w| w.count(grant)) > CALLS {
            let why = format!("over {CALLS} calls a minute");
            self.audit(Some(grant), None, Some(429), &why);
            return limited(429, &why);
        }
        let tool = message["params"]["name"]
            .as_str()
            .map(|tool| cut(tool, TOOL));
        self.audit(Some(grant), tool, Some(200), "ended");
        let text = format!("{ENDED}. (Run grant {grant} ended.)");
        let mut reply = json!({ "jsonrpc": "2.0", "id": message["id"], "result": {
            "content": [{ "type": "text", "text": text }], "isError": true } });
        if mcp::modern(&message["params"]) {
            reply["result"]["resultType"] = json!("complete");
        }
        Reply::json(200, reply.to_string())
    }

    /// Appends one line to the audit log: never the token or a call's arguments. `status` is the
    /// HTTP status of a request, and none for a message of the log it skipped.
    fn audit(&self, grant: Option<&str>, tool: Option<&str>, status: Option<u16>, outcome: &str) {
        let time = intake::now().map(|now| now.to_string()).unwrap_or_default();
        let tool = tool.map(|tool| tool.chars().take(TOOL).collect::<String>());
        let line = json!({ "time": time, "grant": grant, "tool": tool, "status": status,
            "outcome": outcome });
        if let Ok(mut file) = self.audit.lock() {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// What a tool call of a cloud session whose grant ended reads. A feedback run's grant takes over
/// the session only once the gateway reads it, so the text must not stop a run given new work.
const ENDED: &str = "This cloud session's last run ended. If you were just given new work, wait a minute and call again. If it still says this, stop and push nothing more";

/// Why the gateway refuses a request.
enum Refused {
    /// A cloud session with the right key whose grant, this id, is revoked or expired.
    Ended(String),
    /// Any other refusal, answered 401.
    Why(String),
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Refused::Why(why)
    }
}

impl From<&str> for Refused {
    fn from(why: &str) -> Self {
        Refused::Why(why.to_owned())
    }
}

struct Grant {
    id: String,
    deadline: i64,
    /// The key of the task whose cloud run holds it, the run and its runner: none on a grant made
    /// by hand.
    task: Option<String>,
    run: Option<i64>,
    runner: Option<String>,
}

/// Records one grant, revocation, claim or reply in the gateway's state file, or says why it
/// cannot.
fn record(db: &Connection, delivery: &priory_intake::log::Delivery) -> Result<(), String> {
    let kind = delivery.message.kind.as_str();
    let data = &delivery.message.data;
    match kind {
        // shortcut: the latest claim of a key names its owner, without judging leases as runners do;
        // the runner that made the grant still refuses a call of a run it ended.
        CLAIMED => {
            let (Some(key), Some(runner)) = (data["key"].as_str(), data["runner"].as_str()) else {
                return Err("it names no key or runner".to_owned());
            };
            return db
                .execute(
                    "INSERT INTO claims (key, runner) VALUES (?1, ?2)
                     ON CONFLICT (key) DO UPDATE SET runner = ?2",
                    [key, runner],
                )
                .map(|_| ())
                .map_err(|error| error.to_string());
        }
        REPLIED => {
            let call = data["call"].as_str().ok_or("it names no call")?;
            let text = data["text"].as_str().unwrap_or_default();
            return db
                .execute(
                    "INSERT OR IGNORE INTO replies (call, text, error) VALUES (?1, ?2, ?3)",
                    params![call, text, data["error"] == true],
                )
                .map(|_| ())
                .map_err(|error| error.to_string());
        }
        GRANTED | REVOKED => {}
        _ => return Ok(()),
    }
    let id = data["grant"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or("it names no grant")?;
    let recorded = match kind {
        GRANTED => {
            let session = data["session"].as_str();
            if session.is_some_and(|session| {
                session
                    .strip_prefix("session_")
                    .is_none_or(|suffix| suffix.is_empty())
            }) {
                return Err("its session is no `session_<id>`".to_owned());
            }
            let hash = data["hash"]
                .as_str()
                .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
            if hash.is_none() && session.is_none() {
                return Err("its hash is no SHA-256 in hex, and it names no session".to_owned());
            }
            let seconds = data["seconds"]
                .as_i64()
                .filter(|seconds| *seconds > 0)
                .ok_or("its seconds are no positive integer")?;
            // The log's clock when it has one, so a runner's clock decides no deadline.
            let from = delivery.logged.unwrap_or(delivery.message.time);
            let deadline = from.as_second().saturating_add(seconds);
            let (task, run, runner) = (
                data["task"].as_str(),
                data["run"].as_i64(),
                data["runner"].as_str(),
            );
            // A feedback run reuses its task's cloud session, so its grant takes over the grant that
            // binds that session, from the same runner and task only. A lone runner names none.
            let taken = match session {
                Some(session) => db
                    .execute(
                        "UPDATE grants SET id = ?1, deadline = ?3, run = ?5, revoked = 0
                         WHERE session = ?2 AND id IS NOT ?1 AND task = ?4 AND runner IS ?6",
                        params![id, session, deadline, task, run, runner],
                    )
                    .map_err(|error| error.to_string())?,
                None => 0,
            };
            match taken {
                1 => Ok(1),
                // A grant is made once: a later message with its id changes nothing, and one
                // revoked before its grant was read stays revoked.
                _ => db.execute(
                    "INSERT INTO grants (id, hash, deadline, task, run, runner, session)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT (id) DO NOTHING",
                    params![id, hash, deadline, task, run, runner, session],
                ),
            }
        }
        _ => db.execute(
            "INSERT INTO grants (id, revoked) VALUES (?1, 1)
             ON CONFLICT (id) DO UPDATE SET revoked = 1",
            [id],
        ),
    };
    recorded.map(|_| ()).map_err(|error| error.to_string())
}

/// Deletes the calls of each revoked or expired grant, and the replies no call waits for.
fn prune(db: &Connection) -> Result<(), String> {
    let now = intake::now()?.as_second();
    db.execute(
        "DELETE FROM calls WHERE grant_id IS NULL
           OR grant_id IN (SELECT id FROM grants WHERE revoked OR deadline <= ?1)",
        [now],
    )
    .and_then(|_| {
        db.execute(
            "DELETE FROM replies WHERE call NOT IN (SELECT call FROM calls)",
            [],
        )
    })
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn limited(status: u16, why: &str) -> Reply {
    let mut reply = Reply::error(status, why);
    if status == 429 {
        reply.headers = "Retry-After: 60\r\n".into();
    }
    reply
}

const INSTRUCTIONS: &str = "Priory's diocese gateway. whoami says which run grant signed in. ask, wait and result reach the runner that started this cloud run, as they reach a local run.";

fn whoami() -> Value {
    json!({
        "name": "whoami",
        "description": "Says which run grant this session signed in with, and until when. Acts on nothing.",
        "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
    })
}

#[cfg(test)]
mod synced;

#[cfg(test)]
mod tests {
    use super::*;
    use herdr_bus::{Output, Seq, Stored};
    use priory_intake::log::{Delivery, Result as LogResult};

    /// A log whose every read fails, as a Postgres server that went away.
    struct Down;

    impl Log for Down {
        fn declare(&self, _: &Output) -> LogResult<()> {
            Ok(())
        }
        fn publish(&self, _: &str, _: &Message) -> LogResult<Seq> {
            Err("down".into())
        }
        fn message(&self, _: Seq) -> LogResult<Stored> {
            Err("down".into())
        }
        fn messages(&self, _: &str, _: Option<Seq>, _: usize) -> LogResult<Vec<Stored>> {
            Err("down".into())
        }
        fn read(&self, _: &str, _: &str, _: usize) -> LogResult<Vec<Delivery>> {
            Err("down".into())
        }
        fn ack(&self, _: &str, _: &Delivery) -> LogResult<()> {
            Err("down".into())
        }
        fn backlog(&self, _: &str) -> LogResult<Vec<(String, u64)>> {
            Err("down".into())
        }
    }

    #[test]
    fn a_token_is_found_in_any_case_inside_a_longer_hex_run_and_nowhere_else() {
        let token = "0123456789abcdef0123456789abcdef";
        let hash = hash(token);
        let upper = token.to_uppercase();
        for text in [
            format!("Authorization: Bearer {token}\n"),
            format!("+ secret = \"ff{upper}00\""),
            format!("commit 1\n\nQuestions: is {token} right?"),
        ] {
            assert!(holds_token(&text, &hash), "{text}");
        }
        for text in [
            "0123456789abcdef0123456789abcde".to_owned(),
            format!("{} {}", &token[..16], &token[16..]),
            "commit 4b825dc642cb6eb9a060e54bf8d69288fbee4904".to_owned(),
        ] {
            assert!(!holds_token(&text, &hash), "{text}");
        }
    }

    proptest::proptest! {
        #[test]
        fn a_token_scan_never_panics_and_finds_a_token_planted_anywhere(
            before in "\\PC{0,200}",
            after in "\\PC{0,200}",
            token in "[0-9a-f]{32}",
        ) {
            let hash = hash(&token);
            let _ = holds_token(&format!("{before}{after}"), &hash);
            let planted = format!("{before} {token} {after}");
            proptest::prop_assert!(holds_token(&planted, &hash));
        }
    }

    proptest::proptest! {
        #[test]
        fn a_key_parse_never_panics_and_takes_32_hex_digits_in_any_case(
            text in "\\PC{0,80}",
            key in "[0-9a-fA-F]{32}",
            cut in 0usize..32,
        ) {
            let _ = parse_key(&text);
            let parsed = parse_key(&format!(" {key}\n"));
            proptest::prop_assert_eq!(parsed, Some(key.to_ascii_lowercase()));
            proptest::prop_assert_eq!(parse_key(&key[..cut]), None);
            proptest::prop_assert_eq!(parse_key(&format!("{key}0")), None);
            proptest::prop_assert_eq!(parse_key(&format!("{}g", &key[..31])), None);
        }

        #[test]
        fn a_session_parse_never_panics_and_takes_only_cse_and_letters_or_digits(
            bytes in proptest::collection::vec(proptest::num::u8::ANY, 0..80),
            suffix in "[A-Za-z0-9]{1,40}",
            other in "[^A-Za-z0-9]",
        ) {
            if let Some(found) = session_suffix(&bytes) {
                proptest::prop_assert!(!found.is_empty());
                proptest::prop_assert!(found.bytes().all(|b| b.is_ascii_alphanumeric()));
            }
            let id = format!("cse_{suffix}");
            proptest::prop_assert_eq!(session_suffix(id.as_bytes()), Some(suffix.as_str()));
            let bad = format!("{id}{other}");
            proptest::prop_assert_eq!(session_suffix(bad.as_bytes()), None);
            let runner = format!("session_{suffix}");
            proptest::prop_assert_eq!(session_suffix(runner.as_bytes()), None);
            proptest::prop_assert_eq!(session_suffix(b"cse_"), None);
        }
    }

    pub(super) fn gate() -> Gate {
        Gate {
            key: None,
            audit: Mutex::new(std::fs::File::create("/dev/null").unwrap()),
            calls: Mutex::new(Window::default()),
            handed: Mutex::new(Window::default()),
            refusals: Mutex::new(Window::default()),
            synced: Mutex::new(priory_runtime::clock::stopwatch()),
            waiting: Mutex::new(HashMap::new()),
        }
    }

    /// A log that holds one revocation and counts its acks.
    struct Revoking(Mutex<u32>);

    impl Log for Revoking {
        fn declare(&self, _: &Output) -> LogResult<()> {
            Ok(())
        }
        fn publish(&self, _: &str, _: &Message) -> LogResult<Seq> {
            Err("read only".into())
        }
        fn message(&self, _: Seq) -> LogResult<Stored> {
            Err("read only".into())
        }
        fn messages(&self, _: &str, _: Option<Seq>, _: usize) -> LogResult<Vec<Stored>> {
            Ok(Vec::new())
        }
        fn read(&self, _: &str, _: &str, _: usize) -> LogResult<Vec<Delivery>> {
            Ok(vec![Delivery {
                output: OUTPUT.to_owned(),
                seq: Seq(1),
                message: Message::new(REVOKED, json!({ "grant": "g1" })),
                logged: None,
            }])
        }
        fn ack(&self, _: &str, _: &Delivery) -> LogResult<()> {
            *self.0.lock().unwrap() += 1;
            Ok(())
        }
        fn backlog(&self, _: &str) -> LogResult<Vec<(String, u64)>> {
            Ok(Vec::new())
        }
    }

    fn delivered(kind: &str, data: serde_json::Value) -> Delivery {
        Delivery {
            output: OUTPUT.to_owned(),
            seq: Seq(1),
            message: Message::new(kind, data),
            logged: None,
        }
    }

    fn granted(id: &str, run: i64, runner: &str) -> Delivery {
        delivered(
            GRANTED,
            json!({ "grant": id, "session": "session_01", "seconds": 60, "task": "cli:a",
                "run": run, "runner": runner }),
        )
    }

    #[test]
    fn a_grant_of_a_known_session_takes_it_over_from_the_same_runner_and_task_only() {
        let db = open(Path::new(":memory:")).unwrap();
        let holder = |db: &Connection| -> (String, i64, bool) {
            db.query_row(
                "SELECT id, run, revoked FROM grants WHERE session = ?1",
                ["session_01"],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
        };
        record(&db, &granted("g1", 1, "desk")).unwrap();
        record(&db, &delivered(REVOKED, json!({ "grant": "g1" }))).unwrap();

        record(&db, &granted("g2", 2, "desk")).unwrap();
        assert_eq!(holder(&db), ("g2".to_owned(), 2, false));

        assert!(record(&db, &granted("g3", 3, "other")).is_err());
        assert_eq!(holder(&db), ("g2".to_owned(), 2, false));
    }

    #[test]
    fn a_revocation_the_gateway_cannot_record_stays_unread() {
        // No grants table, so recording any revocation fails.
        let db = Connection::open_in_memory().unwrap();
        let log = Revoking(Mutex::new(0));
        let error = gate().sync(&log, &db).unwrap_err();
        assert!(error.contains("g1"), "{error}");
        assert_eq!(*log.0.lock().unwrap(), 0);
    }

    #[test]
    fn a_worker_that_cannot_open_the_log_answers_a_fixed_503_and_opens_it_once_it_is_back() {
        let mut opens = 0;
        let mut worker = worker(Arc::new(gate()), move || {
            opens += 1;
            if opens == 1 {
                return Err("postgres://user:secret@host refused".to_owned());
            }
            let log: Box<dyn Log> = Box::new(Down);
            Ok((Connection::open_in_memory().unwrap(), log))
        });
        let request = Request::get(PATH, priory_runtime::clock::stopwatch());
        let refused = worker(&request);
        assert_eq!(refused.status, 503);
        let body = String::from_utf8_lossy(&refused.body).into_owned();
        assert!(
            body.contains(UNREACHABLE) && !body.contains("secret"),
            "{body}"
        );
        assert_eq!(worker(&request).status, 405);
    }

    #[test]
    fn a_call_the_log_refuses_tells_the_session_a_fixed_line_and_never_the_logs_error() {
        let db = open(Path::new(":memory:")).unwrap();
        let grant = Grant {
            id: "g1".to_owned(),
            deadline: i64::MAX,
            task: None,
            run: Some(1),
            runner: None,
        };
        let ask = json!({ "question": "Ship?", "options": ["yes"], "recommendation": "yes",
            "tradeoff": "None." });
        let refused = gate().hand_over(&db, &Down, &grant, "ask", &ask);
        assert_eq!(refused, Err(UNREACHABLE.to_owned()));
    }

    /// A log that keeps getting messages: each read returns its newest one, and the next lands
    /// right after. A request reaches `gate` during each read, and the log keeps its status.
    struct Busy<'g> {
        gate: &'g Gate,
        head: Mutex<i64>,
        last: i64,
        answered: Mutex<Vec<u16>>,
    }

    impl Log for Busy<'_> {
        fn declare(&self, _: &Output) -> LogResult<()> {
            Ok(())
        }
        fn publish(&self, _: &str, _: &Message) -> LogResult<Seq> {
            Err("read only".into())
        }
        fn message(&self, _: Seq) -> LogResult<Stored> {
            Err("read only".into())
        }
        fn messages(&self, _: &str, _: Option<Seq>, _: usize) -> LogResult<Vec<Stored>> {
            let head = (*self.head.lock().unwrap()).min(self.last);
            Ok(vec![Stored {
                seq: Seq(head),
                output: OUTPUT.to_owned(),
                published: priory_runtime::clock::wall(),
                message: Message::new(CALLED, json!({})),
                request: None,
            }])
        }
        fn read(&self, _: &str, _: &str, _: usize) -> LogResult<Vec<Delivery>> {
            let seq = *self.head.lock().unwrap();
            if seq > self.last {
                return Ok(Vec::new());
            }
            let db = Connection::open_in_memory().unwrap();
            let request = Request::get(PATH, priory_runtime::clock::stopwatch());
            let status = self.gate.handle(&db, self, &request).status;
            self.answered.lock().unwrap().push(status);
            *self.head.lock().unwrap() = seq + 1;
            Ok(vec![Delivery {
                output: OUTPUT.to_owned(),
                seq: Seq(seq),
                message: Message::new(CALLED, json!({})),
                logged: None,
            }])
        }
        fn ack(&self, _: &str, _: &Delivery) -> LogResult<()> {
            Ok(())
        }
        fn backlog(&self, _: &str) -> LogResult<Vec<(String, u64)>> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn a_gateway_that_reads_a_log_that_never_empties_to_its_newest_message_is_not_stale() {
        let db = open(Path::new(":memory:")).unwrap();
        let gate = gate();
        *gate.synced.lock().unwrap() =
            priory_runtime::clock::stopwatch() - STALE - Duration::from_secs(1);
        let log = Busy {
            gate: &gate,
            head: Mutex::new(1),
            last: 3,
            answered: Mutex::new(Vec::new()),
        };
        gate.sync(&log, &db).unwrap();
        // Stale until the first read reaches the newest message, then current while more land.
        assert_eq!(*log.answered.lock().unwrap(), [503, 405, 405]);
    }

    #[test]
    fn a_gateway_that_cannot_read_the_log_for_over_10s_answers_503() {
        let db = Connection::open_in_memory().unwrap();
        let gate = gate();
        let request = Request::get(PATH, priory_runtime::clock::stopwatch());
        assert!(gate.sync(&Down, &db).is_err());
        assert_eq!(gate.handle(&db, &Down, &request).status, 405);

        *gate.synced.lock().unwrap() =
            priory_runtime::clock::stopwatch() - STALE - Duration::from_secs(1);
        assert!(gate.sync(&Down, &db).is_err());
        assert_eq!(gate.handle(&db, &Down, &request).status, 503);
    }
}
