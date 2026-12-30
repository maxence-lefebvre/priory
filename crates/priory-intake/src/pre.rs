//! A trigger's `pre` script: it runs on each matching event before the intake publishes the task
//! request, and passes, changes, holds with an ask or drops it. See `docs/design/intake-scripts.md`.

use crate::beside::Pool;
use herdr_bus::{Message, Uuid};
use priory_factory::factory::{EventLog, OnError, Pre, Trigger};
use priory_runtime::script::{self, Bounded, Ended};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// The record of a request that `pre` dropped.
pub const DROPPED: &str = "factory.intake.dropped";
/// The most a script may print on each of stdout and stderr.
pub const CAP: usize = 64 * 1024;
const TITLE_MAX: usize = 200;
const TEXT_MAX: usize = 16 * 1024;
const REASON_MAX: usize = 500;
/// The fields a script may print, in the order `pre.changed` lists them.
const FIELDS: [&str; 6] = ["title", "text", "context", "band", "lane", "key"];
/// The fields of an event's data that hold its request text, in the order a task reads them.
pub const TEXT_FIELDS: [&str; 4] = ["text", "body", "description", "prompt"];

/// Records the outcome of a script that ran: the failure it reports, or none to mark the last one
/// read.
pub type Report = Box<dyn Fn(&str, Option<&str>) + Send + Sync>;
/// Stores a request whose script runs later, in the order stored.
pub type Store = Box<dyn Fn(&Pending) -> Result<(), String> + Send + Sync>;

/// What the process that builds requests needs to run `pre` scripts.
pub struct Context {
    /// The factory folder, where scripts run.
    pub dir: PathBuf,
    /// The factory's bands, which a script's `band` must name.
    pub bands: Vec<String>,
    pub report: Report,
    /// Set in the server, which replies to a webhook before its script ends: requests wait there.
    pub store: Option<Store>,
    /// Set in the intake, which runs scripts beside its poll.
    pub beside: Option<Beside>,
}

/// Scripts that run in a pool beside the poll. Each job publishes its own decision once its
/// script decided, and one trigger's jobs run in the order of its events.
pub struct Beside {
    pool: Pool,
    log: EventLog,
    /// The requests decided on the log or queued here, so none runs twice in this process.
    // shortcut: grows by one id per event for the life of the process; prune ids older than the
    // start scan's window if a long-running intake ever needs it.
    decided: Mutex<HashSet<Uuid>>,
    /// Held by the job that publishes, so the scripts take one of the log role's connections.
    publishing: Mutex<()>,
}

impl Beside {
    /// At most `scripts` scripts at once, each publishing on `log`.
    pub fn new(scripts: usize, log: EventLog) -> Self {
        Beside {
            pool: Pool::new(scripts),
            log,
            decided: Mutex::new(HashSet::new()),
            publishing: Mutex::new(()),
        }
    }

    fn decided(&self) -> std::sync::MutexGuard<'_, HashSet<Uuid>> {
        self.decided
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn beside() -> Option<&'static Beside> {
    CONTEXT.get()?.beside.as_ref()
}

/// Records requests the log already holds a decision for, so their scripts do not run again.
pub fn decided(ids: impl IntoIterator<Item = Uuid>) {
    if let Some(beside) = beside() {
        beside.decided().extend(ids);
    }
}

/// Waits for every queued script and its publish, and returns the first error since the last
/// call.
pub fn settle() -> Result<(), String> {
    let Some(beside) = beside() else {
        return Ok(());
    };
    beside.pool.wait();
    errors()
}

/// Waits for the running scripts and their publishes, and forgets the queued ones: the next start
/// finds their events undecided on the log.
pub fn finish() {
    if let Some(beside) = beside() {
        beside.pool.finish();
    }
}

/// The first error a script's publish returned since the last call.
pub fn errors() -> Result<(), String> {
    let errors = beside().map(|beside| beside.pool.take_errors());
    match errors.unwrap_or_default().into_iter().next() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

static CONTEXT: OnceLock<Context> = OnceLock::new();

/// Sets how this process runs `pre` scripts. The first call wins.
pub fn configure(context: Context) {
    let _ = CONTEXT.set(context);
}

/// A request whose `pre` script has not run yet, as the server stores it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Pending {
    pub trigger: String,
    pub source: Message,
    pub request: Message,
}

/// What one script decided for one request: the message to publish, and its failure, if it failed.
#[derive(Debug)]
pub struct Decided {
    pub message: Message,
    pub failure: Option<String>,
}

impl Decided {
    pub fn dropped(&self) -> bool {
        self.message.kind == DROPPED
    }

    /// The question the script asks a person, when it exited 3: the request is published held
    /// until they answer.
    pub fn asked(&self) -> Option<&str> {
        self.message.data["pre"]["asked"].as_str()
    }
}

/// The request to publish for `request`, which trigger `name` built from `source`: itself when the
/// trigger has no `pre`, else what its script decides, or none when the server stores it or the
/// intake queues it to run the script later, or the intake decided it already.
pub(crate) fn apply(
    name: &str,
    trigger: &Trigger,
    source: &Message,
    request: Message,
) -> Result<Option<Message>, String> {
    let Some(pre) = &trigger.pre else {
        return Ok(Some(request));
    };
    let context = CONTEXT
        .get()
        .ok_or_else(|| format!("trigger {name} has a pre script this process cannot run"))?;
    if let Some(store) = &context.store {
        store(&Pending {
            trigger: name.to_owned(),
            source: source.clone(),
            request,
        })?;
        return Ok(None);
    }
    if let Some(beside) = &context.beside {
        if beside.decided().insert(request.id) {
            queue(beside, name, trigger, source, request);
        }
        return Ok(None);
    }
    Ok(Some(run(context, name, pre, source, request)))
}

fn queue(
    beside: &'static Beside,
    name: &str,
    trigger: &Trigger,
    source: &Message,
    request: Message,
) {
    let key = name.to_owned();
    let (name, trigger, source) = (name.to_owned(), trigger.clone(), source.clone());
    let job = move || {
        let id = request.id;
        let context = CONTEXT.get().expect("a configured process queues scripts");
        let pre = trigger
            .pre
            .as_ref()
            .expect("a queued request's trigger has a script");
        let decided = run(context, &name, pre, &source, request);
        let _publishing = beside
            .publishing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let published = crate::log::open(&beside.log)
            .map_err(|error| error.to_string())
            .and_then(|bus| crate::intake::decided(&*bus, &name, Some(&trigger), &source, decided));
        if published.is_err() {
            beside.decided().remove(&id);
        }
        published
    };
    beside.pool.submit(&key, Box::new(job));
}

/// Runs the script of a stored request, from the server's queue.
pub fn run_pending(pending: &Pending, trigger: &Trigger) -> Result<Message, String> {
    let context = CONTEXT.get().ok_or("this process cannot run pre scripts")?;
    let Some(pre) = &trigger.pre else {
        return Ok(pending.request.clone());
    };
    Ok(run(
        context,
        &pending.trigger,
        pre,
        &pending.source,
        pending.request.clone(),
    ))
}

fn run(context: &Context, name: &str, pre: &Pre, source: &Message, request: Message) -> Message {
    let decided = decide(
        &context.dir,
        &context.bands,
        name,
        pre,
        source,
        request,
        &script::Cancel::default(),
    );
    (context.report)(name, decided.failure.as_deref());
    decided.message
}

/// Runs `pre` on `source` and `request`, in `dir`, and returns what it decided. It publishes and
/// records nothing. A `cancel` ends the script at once.
pub fn decide(
    dir: &Path,
    bands: &[String],
    name: &str,
    pre: &Pre,
    source: &Message,
    request: Message,
    cancel: &script::Cancel,
) -> Decided {
    let input = json!({
        "event": {
            "id": source.id.to_string(),
            "type": source.kind,
            "subject": source.subject,
            "time": source.time.to_string(),
            "data": source.data,
        },
        "request": {
            "workflow": request.data["workflow"],
            "key": request.data["key"],
            "band": request.data["band"],
            "lane": request.data["lane"],
            "trigger": name,
        },
    });
    let ran = script::run_bounded(
        &pre.argv,
        &environment(dir, name, pre),
        dir,
        input.to_string().as_bytes(),
        pre.timeout(),
        CAP,
        cancel,
    );
    judge(bands, name, pre, source, request, &ran)
}

/// The short list of variables a script gets: `PATH`, `LANG`, `HOME`, `PRIORY_FACTORY`,
/// `PRIORY_TRIGGER` and the names in `env`, each copied when this process has it.
fn environment(dir: &Path, name: &str, pre: &Pre) -> Vec<(String, OsString)> {
    let copied = ["PATH", "LANG", "HOME"]
        .into_iter()
        .map(str::to_owned)
        .chain(pre.env.iter().cloned())
        .filter_map(|name| std::env::var_os(&name).map(|value| (name, value)));
    copied
        .chain([
            ("PRIORY_FACTORY".to_owned(), dir.as_os_str().to_owned()),
            ("PRIORY_TRIGGER".to_owned(), OsString::from(name)),
        ])
        .collect()
}

/// The message `ran` decides for `request`.
fn judge(
    bands: &[String],
    name: &str,
    pre: &Pre,
    source: &Message,
    mut request: Message,
    ran: &Bounded,
) -> Decided {
    let script = pre.argv.first().cloned().unwrap_or_default();
    let seconds = (ran.seconds * 1000.0).round() / 1000.0;
    let outcome = match &ran.ended {
        Ended::Exit(0) => read(&ran.stdout).and_then(|changes| check(bands, changes)),
        // An ask holds the request whatever else the script printed: a rewrite that fails is dropped.
        Ended::Exit(3) => {
            let (reason, changes) = asking(&ran.stdout);
            let question =
                reason.unwrap_or_else(|| format!("{script} asks whether to start this task"));
            let (changes, failed) = match changes.and_then(|changes| check(bands, changes)) {
                Ok(changes) => (changes, None),
                Err(why) => (Changes::new(), Some(with_stderr(why, &ran.stderr))),
            };
            let mut pre = changed(&mut request, source, &script, changes, seconds);
            pre["asked"] = json!(question);
            pre["seconds"] = json!(seconds);
            if let Some(failed) = &failed {
                pre["failed"] = json!(failed);
            }
            request.data["pre"] = pre;
            return Decided {
                message: request,
                failure: failed.map(|failed| format!("pre of trigger {name}: {failed}")),
            };
        }
        Ended::Exit(1) => {
            let reason = first_line(&String::from_utf8_lossy(&ran.stdout));
            return Decided {
                message: dropped(
                    name,
                    &script,
                    source,
                    &request,
                    Some(1),
                    reason,
                    None,
                    seconds,
                ),
                failure: None,
            };
        }
        ended => Err(ended.to_string()),
    };
    match outcome {
        Ok(changes) => {
            request.data["pre"] = changed(&mut request, source, &script, changes, seconds);
            Decided {
                message: request,
                failure: None,
            }
        }
        Err(why) => {
            let failed = with_stderr(why, &ran.stderr);
            let report = format!("pre of trigger {name}: {failed}");
            let exit = match ran.ended {
                Ended::Exit(code) => Some(code),
                _ => None,
            };
            let message = match pre.on_error {
                OnError::Pass => {
                    request.data["pre"] =
                        json!({ "script": script, "seconds": seconds, "failed": failed });
                    request
                }
                OnError::Drop => dropped(
                    name,
                    &script,
                    source,
                    &request,
                    exit,
                    None,
                    Some(failed),
                    seconds,
                ),
            };
            Decided {
                message,
                failure: Some(report),
            }
        }
    }
}

/// A source event as the log holds it, such as `priory inbox --json` or the log lists it.
pub fn event(text: &str) -> Result<Message, serde_json::Error> {
    serde_json::from_str(text)
}

/// The fields a script printed, each checked.
pub type Changes = Map<String, Value>;

/// The object a script printed, or none for nothing; refuses anything else.
pub fn read(stdout: &[u8]) -> Result<Changes, String> {
    let text = std::str::from_utf8(stdout).map_err(|_| "stdout is not UTF-8".to_owned())?;
    if text.trim().is_empty() {
        return Ok(Changes::new());
    }
    let value: Value =
        serde_json::from_str(text).map_err(|error| format!("stdout is not JSON: {error}"))?;
    let Value::Object(changes) = value else {
        return Err("stdout is not a JSON object".to_owned());
    };
    fields(changes)
}

/// What a script that exits 3 printed: the question it asks, from a JSON object's `reason` or the
/// first line of other text, and the fields the object also sets, or why they are refused. Text
/// that starts with `{` but is not JSON gives its first line as the question.
pub fn asking(stdout: &[u8]) -> (Option<String>, Result<Changes, String>) {
    let Ok(text) = std::str::from_utf8(stdout) else {
        return (None, Err("stdout is not UTF-8".to_owned()));
    };
    if !text.trim_start().starts_with('{') {
        return (first_line(text), Ok(Changes::new()));
    }
    let mut changes = match serde_json::from_str(text) {
        Ok(Value::Object(changes)) => changes,
        Ok(_) => {
            return (
                first_line(text),
                Err("stdout is not a JSON object".to_owned()),
            );
        }
        Err(error) => {
            return (
                first_line(text),
                Err(format!("stdout is not JSON: {error}")),
            );
        }
    };
    match changes.remove("reason") {
        None => (None, fields(changes)),
        Some(Value::String(reason)) => (first_line(&reason), fields(changes)),
        Some(_) => (None, Err("`reason` is not a string".to_owned())),
    }
}

/// `why`, followed by the script's stderr tail when it printed one, its lines joined by spaces
/// and each made printable.
fn with_stderr(why: String, stderr: &str) -> String {
    let tail = stderr
        .lines()
        .map(|line| printable(line).trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    match tail.as_str() {
        "" => why,
        tail => format!("{why}: {tail}"),
    }
}

/// The first line of `text`, without control characters, trimmed and cut to `REASON_MAX`
/// characters; none when it is empty.
fn first_line(text: &str) -> Option<String> {
    text.lines()
        .next()
        .map(|line| {
            printable(line)
                .trim()
                .chars()
                .take(REASON_MAX)
                .collect::<String>()
        })
        .filter(|line| !line.is_empty())
}

/// `text` without control characters, the terminal escape sequences they start and format
/// characters, a tab as a space, so a script's line cannot restyle, reorder or rewrite a terminal
/// or the desk.
fn printable(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\t' => kept.push(' '),
            // CSI: parameters up to a final byte.
            '\u{1b}' if chars.peek() == Some(&'[') => {
                chars.next();
                chars.find(|c| ('\u{40}'..='\u{7e}').contains(c));
            }
            '\u{9b}' => {
                chars.find(|c| ('\u{40}'..='\u{7e}').contains(c));
            }
            // OSC, DCS, SOS, PM and APC: a string up to BEL or ESC `\`.
            '\u{1b}' if matches!(chars.peek(), Some(']' | 'P' | 'X' | '^' | '_')) => {
                chars.next();
                while let Some(c) = chars.next() {
                    if c == '\u{7}' || c == '\u{9c}' {
                        break;
                    }
                    if c == '\u{1b}' {
                        chars.next_if_eq(&'\\');
                        break;
                    }
                }
            }
            // Any other escape: ESC and the one character it takes.
            '\u{1b}' => {
                chars.next();
            }
            c if c.is_control() || format(c) => {}
            c => kept.push(c),
        }
    }
    kept
}

/// Whether `c` is a Unicode format character (general category Cf), such as a bidirectional
/// override or a zero-width space, which reorders or hides text without showing itself.
fn format(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{600}'..='\u{605}'
            | '\u{61c}'
            | '\u{6dd}'
            | '\u{70f}'
            | '\u{890}'..='\u{891}'
            | '\u{8e2}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{110bd}'
            | '\u{110cd}'
            | '\u{13430}'..='\u{1343f}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0001}'
            | '\u{e0020}'..='\u{e007f}'
    )
}

/// `changes`, refused when it names a field a script cannot set or holds a value that is not a
/// string.
fn fields(changes: Changes) -> Result<Changes, String> {
    if let Some(unknown) = changes.keys().find(|key| !FIELDS.contains(&key.as_str())) {
        return Err(format!(
            "stdout names `{unknown}`, which a pre script cannot set"
        ));
    }
    if let Some((field, _)) = changes.iter().find(|(_, value)| !value.is_string()) {
        return Err(format!("`{field}` is not a string"));
    }
    Ok(changes)
}

/// Refuses a field whose value breaks its rule.
fn check(bands: &[String], changes: Changes) -> Result<Changes, String> {
    let text = |field: &str| changes.get(field).and_then(Value::as_str);
    if let Some(title) = text("title")
        && (title.contains(['\n', '\r']) || title.chars().count() > TITLE_MAX)
    {
        return Err(format!(
            "`title` must be one line of at most {TITLE_MAX} characters"
        ));
    }
    for field in ["text", "context"] {
        if text(field).is_some_and(|text| text.len() > TEXT_MAX) {
            return Err(format!("`{field}` is over 16 KiB"));
        }
    }
    if let Some(band) = text("band")
        && !bands.iter().any(|known| known == band)
    {
        return Err(format!(
            "band `{band}` is not one of the factory's: {}",
            bands.join(", ")
        ));
    }
    if let Some(lane) = text("lane")
        && !priory_factory::lanes::well_formed(lane)
    {
        return Err(format!("lane `{lane}` is not `<team>/<theme>`"));
    }
    if let Some(key) = text("key")
        && (key.trim().is_empty() || key.contains(['\n', '\r']) || key.len() > TITLE_MAX)
    {
        return Err(format!(
            "`key` must be one line of 1 to {TITLE_MAX} characters"
        ));
    }
    Ok(changes)
}

/// Applies `changes` to `request` and returns its `pre` object: the script's name alone when it
/// changed nothing.
fn changed(
    request: &mut Message,
    source: &Message,
    script: &str,
    changes: Changes,
    seconds: f64,
) -> Value {
    let mut pre = json!({ "script": script });
    let mut names = Vec::new();
    let data = &source.data;
    let event_text = TEXT_FIELDS
        .iter()
        .find_map(|field| data[*field].as_str())
        .map(str::to_owned);
    for field in FIELDS {
        let Some(new) = changes.get(field).and_then(Value::as_str) else {
            continue;
        };
        match field {
            "title" | "text" | "context" => {
                let old = match field {
                    "title" => data["title"].as_str().map(str::to_owned),
                    "text" => event_text.clone(),
                    _ => None,
                };
                if old.as_deref() == Some(new) {
                    continue;
                }
                let length = |text: Option<&str>| text.map(|text| text.chars().count());
                pre[field] = json!({ "from": length(old.as_deref()), "to": length(Some(new)) });
                request.data[field] = json!(new);
            }
            _ => {
                let old = request.data[field].clone();
                let new = match field {
                    // The source's scope, so a script cannot name another source's task.
                    "key" => {
                        let key = old.as_str().unwrap_or_default();
                        let scope = key.split(':').next().unwrap_or_default();
                        json!(format!("{scope}:{new}"))
                    }
                    _ => json!(new),
                };
                if old == new {
                    continue;
                }
                pre[field] = json!({ "from": old, "to": new });
                request.data[field] = new.clone();
                if field == "key" {
                    request.subject = new.as_str().map(str::to_owned);
                }
            }
        }
        names.push(field);
    }
    if !names.is_empty() {
        pre["changed"] = json!(names);
        pre["seconds"] = json!(seconds);
    }
    pre
}

/// The record of a dropped request: it takes the request's id, so one decision stands per event
/// and trigger.
#[allow(clippy::too_many_arguments)]
fn dropped(
    name: &str,
    script: &str,
    source: &Message,
    request: &Message,
    exit: Option<i32>,
    reason: Option<String>,
    failed: Option<String>,
    seconds: f64,
) -> Message {
    let mut data = json!({
        "trigger": name,
        "source": source.id.to_string(),
        "key": request.data["key"],
        "script": script,
        "exit": exit,
        "reason": reason,
        "seconds": seconds,
    });
    if let Some(failed) = failed {
        data["failed"] = json!(failed);
    }
    let mut message = Message::new(DROPPED, data)
        .id(request.id)
        .time(request.time);
    message.subject = request.subject.clone();
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn nothing_printed_changes_nothing_and_an_object_names_its_fields() {
        assert!(read(b"  \n").unwrap().is_empty());
        let changes = read(br#"{"band": "today", "title": "T"}"#).unwrap();
        assert_eq!(changes.len(), 2);
    }

    #[test]
    fn a_field_a_script_cannot_set_or_a_value_that_is_not_a_string_is_refused() {
        for refused in [
            &br#"{"workflow": "x"}"#[..],
            br#"{"band": 3}"#,
            br#"[1]"#,
            b"not json",
            b"\xff\xfe",
        ] {
            assert!(
                read(refused).is_err(),
                "{}",
                String::from_utf8_lossy(refused)
            );
        }
    }

    #[test]
    fn an_asking_script_s_plain_text_gives_its_first_line_as_the_question() {
        let (reason, changes) = asking(b"  Is this a duplicate of #12?  \nmore\n");
        assert_eq!(reason.as_deref(), Some("Is this a duplicate of #12?"));
        assert!(changes.unwrap().is_empty());
        assert_eq!(asking(b"").0, None);
        let (reason, changes) = asking(br#"{"reason": "Start it?", "band": "today"}"#);
        assert_eq!(reason.as_deref(), Some("Start it?"));
        assert_eq!(changes.unwrap().keys().collect::<Vec<_>>(), ["band"]);
        let (reason, changes) = asking(br#"{"reason": "x", "workflow": "y"}"#);
        assert_eq!(reason.as_deref(), Some("x"));
        assert!(changes.is_err());
    }

    /// What `pre` decides for a script that ended as `ended` and printed `stdout`, with `on_error`
    /// `pass`, for a request in the band `today`.
    fn judged(ended: Ended, stdout: &[u8]) -> Decided {
        judged_with(ended, stdout, "")
    }

    /// What `judged` decides when the script also printed `stderr`.
    fn judged_with(ended: Ended, stdout: &[u8], stderr: &str) -> Decided {
        let pre: Pre = serde_json::from_value(json!({ "argv": ["scripts/pre"] })).unwrap();
        let source = Message::new("github.issues.labeled", json!({ "title": "T" }));
        let request = Message::new(
            "factory.task.requested",
            json!({ "key": "github:owner/repo#1", "band": "today" }),
        );
        let ran = Bounded {
            ended,
            stdout: stdout.to_vec(),
            stderr: stderr.to_owned(),
            seconds: 0.1,
        };
        judge(
            &["today".into(), "later".into()],
            "t",
            &pre,
            &source,
            request,
            &ran,
        )
    }

    #[test]
    fn an_ask_whose_line_starts_with_a_brace_but_is_not_json_still_holds_on_that_line() {
        let decided = judged(
            Ended::Exit(3),
            b"{bug} Crash on start: is it a duplicate?\n",
        );

        assert!(!decided.dropped());
        assert_eq!(
            decided.asked(),
            Some("{bug} Crash on start: is it a duplicate?")
        );
        let failed = decided.message.data["pre"]["failed"].as_str().unwrap();
        assert!(failed.starts_with("stdout is not JSON"), "{failed}");
        assert!(decided.failure.is_some());
    }

    #[test]
    fn an_ask_with_a_band_the_factory_lacks_holds_with_its_reason_and_changes_nothing() {
        let decided = judged(
            Ended::Exit(3),
            br#"{"reason": "Start it?", "band": "tomorow", "title": "New"}"#,
        );

        assert_eq!(decided.asked(), Some("Start it?"));
        assert_eq!(decided.message.data["band"], "today");
        assert_eq!(decided.message.data["title"], Value::Null);
        assert_eq!(decided.message.data["pre"]["changed"], Value::Null);
        assert_eq!(
            decided.message.data["pre"]["failed"],
            "band `tomorow` is not one of the factory's: today, later"
        );
    }

    #[test]
    fn an_ask_whose_reason_is_not_a_string_holds_on_the_default_question() {
        let decided = judged(Ended::Exit(3), br#"{"reason": 3, "band": "later"}"#);

        assert_eq!(
            decided.asked(),
            Some("scripts/pre asks whether to start this task")
        );
        assert_eq!(decided.message.data["band"], "today");
        assert_eq!(
            decided.message.data["pre"]["failed"],
            "`reason` is not a string"
        );
    }

    #[test]
    fn a_question_and_a_drop_reason_lose_their_escape_sequences_and_control_characters() {
        let asked = judged(
            Ended::Exit(3),
            b"\x1b[31mDuplicate?\x1b[0m\x07 \x1b]8;;https://x\x1b\\see\x1b]8;;\x1b\\\tnow\r\n",
        );
        assert_eq!(asked.asked(), Some("Duplicate? see now"));

        let reason = br#"{"reason": "\u001b[2J\u001b[HWipe\u0000d?"}"#;
        assert_eq!(judged(Ended::Exit(3), reason).asked(), Some("Wiped?"));

        let dropped = judged(Ended::Exit(1), b"\x1b[1mnot for us\x1b[m\x08\n");
        assert!(dropped.dropped());
        assert_eq!(dropped.message.data["reason"], "not for us");
    }

    #[test]
    fn a_question_and_a_stderr_tail_lose_their_format_characters() {
        let asked = judged(
            Ended::Exit(3),
            "Dup\u{202e}?\u{200b}\u{200d}\u{2066}\u{feff}\n".as_bytes(),
        );
        assert_eq!(asked.asked(), Some("Dup?"));
        assert_eq!(printable("a\u{ad}b\u{e0041}c"), "abc");
    }

    #[test]
    fn a_failure_s_stderr_tail_loses_its_escape_sequences_control_and_format_characters() {
        let stderr = "\x1b[31mboom\x1b[0m\u{202e}gnp.exe\x07\r\n  at line 2\n\n";
        let failed = judged_with(Ended::Exit(2), b"", stderr);
        assert_eq!(
            failed.message.data["pre"]["failed"],
            "exit 2: boomgnp.exe at line 2"
        );
        assert_eq!(
            failed.failure.as_deref(),
            Some("pre of trigger t: exit 2: boomgnp.exe at line 2")
        );

        let asked = judged_with(
            Ended::Exit(3),
            b"{\"band\": \"x\"}",
            "\x1b]0;title\x07oops\n",
        );
        assert_eq!(
            asked.message.data["pre"]["failed"],
            "band `x` is not one of the factory's: today, later: oops"
        );
    }

    #[test]
    fn a_reason_is_refused_from_a_script_that_exits_0() {
        assert_eq!(
            read(br#"{"reason": "Start it?"}"#).unwrap_err(),
            "stdout names `reason`, which a pre script cannot set"
        );
    }

    proptest! {
        #[test]
        fn the_reader_returns_or_refuses_random_and_mutated_json(
            value in crate::intake::fuzz::json_value(),
            cut in 0usize..64,
            noise in proptest::collection::vec(any::<u8>(), 0..32),
        ) {
            let text = value.to_string();
            let _ = read(text.as_bytes()).and_then(|changes| check(&["today".into()], changes));
            let mut mutated = text.into_bytes();
            mutated.truncate(mutated.len().saturating_sub(cut));
            mutated.extend(noise);
            let _ = read(&mutated).and_then(|changes| check(&["today".into()], changes));
        }

        #[test]
        fn an_ask_never_panics_and_its_question_has_no_control_character(
            text in "(\\PC|\\pC|\u{1b}\\[[0-9;]{0,4}[A-Za-z]?){0,40}",
            noise in proptest::collection::vec(any::<u8>(), 0..32),
        ) {
            for stdout in [text.as_bytes().to_vec(), [text.as_bytes(), &noise].concat()] {
                let (reason, _) = asking(&stdout);
                let reason = reason.unwrap_or_default();
                let shown = |c: char| !c.is_control() && !format(c);
                prop_assert!(reason.chars().all(shown), "{reason:?}");
                let line = first_line(&String::from_utf8_lossy(&stdout)).unwrap_or_default();
                prop_assert!(line.chars().all(shown), "{line:?}");
                let failed = with_stderr(String::new(), &String::from_utf8_lossy(&stdout));
                prop_assert!(failed.chars().all(shown), "{failed:?}");
            }
        }

        #[test]
        fn the_reader_returns_or_refuses_objects_of_the_fields_it_knows(
            fields in proptest::collection::vec(
                (proptest::sample::select(FIELDS.to_vec()), "\\PC{0,40}|.{0,300}"),
                0..6,
            ),
        ) {
            let object: Map<String, Value> = fields
                .into_iter()
                .map(|(field, value)| (field.to_owned(), json!(value)))
                .collect();
            let text = Value::Object(object).to_string();
            let _ = read(text.as_bytes()).and_then(|changes| check(&["today".into()], changes));
        }
    }
}
