use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

mod latest;
mod model_calls;
pub use latest::{Act, Cursor, LATEST_TAIL, Latest, latest};
pub use model_calls::{MODEL_CALLS, ModelCalls, model_calls};

/// Opens the transcript at `path` to read, refusing what an agent could put in its place to hold
/// or mislead the daemon: a file outside the transcript's folder through a symlink, and anything
/// that is not a regular file, such as a FIFO, which the open never waits on.
pub(crate) fn open(path: &Path) -> std::io::Result<File> {
    let refused = |why: &str| std::io::Error::new(ErrorKind::InvalidInput, why.to_owned());
    let target = std::fs::canonicalize(path)?;
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if !target.starts_with(std::fs::canonicalize(folder)?) {
        return Err(refused("the transcript links out of its folder"));
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NONBLOCK | libc::O_NOFOLLOW,
    );
    let file = options.open(&target)?;
    if !file.metadata()?.is_file() {
        return Err(refused("the transcript is not a regular file"));
    }
    Ok(file)
}

/// The tokens of the assistant messages in part of a Claude Code session transcript.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub messages: usize,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// The part of `cache_write` that the cache keeps for 1 hour, not 5 minutes.
    pub cache_write_1h: u64,
    /// The model of the last message.
    pub model: Option<String>,
    /// The context size after the last message Claude's model wrote, in tokens: its input, cached
    /// input and output.
    pub context: Option<u64>,
    /// The byte offset past the last whole line read, where the next read starts.
    pub end: u64,
}

/// Sums the usage of the assistant messages in the transcript at `path` from byte `from`. Claude
/// writes one line per content block, each with its message's usage, so a message id counts once.
/// A Codex session file counts each `token_count` event's last usage instead, and takes its model
/// from the latest `turn_context`. A missing file reads as empty; `None` when the file cannot be
/// read.
pub fn usage(path: &Path, from: u64) -> Option<Usage> {
    let (bytes, whole) = read_from(path, from)?;
    let mut messages = BTreeMap::new();
    let mut model = None;
    let mut context = None;
    let mut codex = Codex::default();
    for line in bytes[..whole].split(|&byte| byte == b'\n') {
        let Ok(entry) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if codex.read(&entry, &mut model, &mut context) {
            continue;
        }
        let message = &entry["message"];
        if entry["type"] != "assistant" || !message["usage"].is_object() {
            continue;
        }
        let usage = &message["usage"];
        // Claude marks the messages it writes itself, such as API errors, as `<synthetic>`.
        if let Some(name) = message["model"]
            .as_str()
            .filter(|name| *name != "<synthetic>")
        {
            model = Some(name.to_owned());
            context = Some(
                [
                    "input_tokens",
                    "cache_read_input_tokens",
                    "cache_creation_input_tokens",
                    "output_tokens",
                ]
                .iter()
                .map(|name| usage[name].as_u64().unwrap_or(0))
                .sum(),
            );
        }
        let id = message["id"].as_str().unwrap_or_default().to_owned();
        messages.insert(id, usage.clone());
    }
    let mut usage = Usage {
        end: from + whole as u64,
        messages: messages.len() + codex.events,
        model,
        context,
        input: codex.input,
        output: codex.output,
        cache_read: codex.cache_read,
        cache_write: codex.cache_write,
        cache_write_1h: 0,
    };
    for tokens in messages.values() {
        add_tokens(&mut usage, tokens);
    }
    Some(usage)
}

/// The bytes of the file at `path` from byte `from`, and the length of their whole lines. A
/// missing file reads as empty; `None` when the file cannot be read.
fn read_from(path: &Path, from: u64) -> Option<(Vec<u8>, usize)> {
    let mut bytes = Vec::new();
    match open(path) {
        Ok(mut file) => {
            file.seek(SeekFrom::Start(from)).ok()?;
            file.read_to_end(&mut bytes).ok()?;
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    let whole = bytes
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |last| last + 1);
    Some((bytes, whole))
}

/// Adds the counts of `tokens`, the `usage` object of one Claude model call, to `usage`.
fn add_tokens(usage: &mut Usage, tokens: &Value) {
    let write_1h = tokens["cache_creation"]["ephemeral_1h_input_tokens"]
        .as_u64()
        .unwrap_or(0);
    let tokens = |name: &str| tokens[name].as_u64().unwrap_or(0);
    usage.input += tokens("input_tokens");
    usage.output += tokens("output_tokens");
    usage.cache_read += tokens("cache_read_input_tokens");
    usage.cache_write += tokens("cache_creation_input_tokens");
    usage.cache_write_1h += write_1h.min(tokens("cache_creation_input_tokens"));
}

/// The transcripts of the subagents of the Claude Code session whose transcript is at `path`: the
/// regular files `agent-*.jsonl` in `<session>/subagents/`, where Claude Code writes each
/// subagent's turns apart from the session's own, by file name, and those in
/// `<session>/subagents/workflows/<run>/`, where it writes a Workflow's agents, by
/// `workflows/<run>/<file name>`. Only those two levels are read. It also holds the file of the
/// session's side calls, by [`MODEL_CALLS`]. A folder or file that is a symlink holds none, so an
/// agent cannot point the daemon elsewhere.
pub fn subagents(path: &Path) -> BTreeMap<String, PathBuf> {
    let session = path.with_extension("");
    let folder = session.join("subagents");
    if path
        .extension()
        .is_none_or(|extension| extension != "jsonl")
        || !real_folder(&session)
        || !real_folder(&folder)
    {
        return BTreeMap::new();
    }
    let mut found = agent_files(&folder, "");
    let workflows = folder.join(WORKFLOWS);
    if real_folder(&workflows)
        && let Ok(runs) = std::fs::read_dir(&workflows)
    {
        for run in runs.flatten() {
            let Ok(name) = run.file_name().into_string() else {
                continue;
            };
            if run.file_type().is_ok_and(|kind| kind.is_dir()) {
                found.extend(agent_files(&run.path(), &format!("{WORKFLOWS}/{name}/")));
            }
        }
    }
    let calls = folder.join(MODEL_CALLS);
    if calls.parent().is_some_and(real_folder)
        && std::fs::symlink_metadata(&calls).is_ok_and(|metadata| metadata.file_type().is_file())
    {
        found.insert(MODEL_CALLS.to_owned(), calls);
    }
    found
}

/// The folder under `<session>/subagents/` where Claude Code writes a Workflow's agents, one
/// folder per Workflow run. A key that starts with it names a file there.
const WORKFLOWS: &str = "workflows";

fn real_folder(folder: &Path) -> bool {
    std::fs::symlink_metadata(folder).is_ok_and(|metadata| metadata.file_type().is_dir())
}

/// The regular files `agent-*.jsonl` in `folder`, keyed by `prefix` and their file name.
fn agent_files(folder: &Path, prefix: &str) -> BTreeMap<String, PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return BTreeMap::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            (name.starts_with("agent-") && name.ends_with(".jsonl"))
                .then(|| (format!("{prefix}{name}"), entry.path()))
        })
        .collect()
}

/// The usage of the transcript at `path` past its last 256 KiB, which hold its last message's
/// context and model. A line cut at the start reads as no line.
pub fn tail(path: &Path) -> Option<Usage> {
    tail_of(path, TAIL)
}

fn tail_of(path: &Path, bytes: u64) -> Option<Usage> {
    let length = std::fs::metadata(path).ok()?.len();
    usage(path, length.saturating_sub(bytes))
}

/// The error of the API error that ended the last turn of the Claude Code transcript at `path`:
/// its last message of the main conversation is one Claude wrote itself, as model `<synthetic>`
/// with `isApiErrorMessage`. `None` when a later message came, or the file cannot be read.
pub fn api_error(path: &Path) -> Option<String> {
    let mut file = open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let last = bytes
        .split(|&byte| byte == b'\n')
        .rev()
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find(|entry| {
            (entry["type"] == "user" || entry["type"] == "assistant")
                && entry["isSidechain"] != true
        })?;
    (last["type"] == "assistant"
        && last["message"]["model"] == "<synthetic>"
        && last["isApiErrorMessage"] == true)
        .then(|| last["error"].as_str().unwrap_or("unknown").to_owned())
}

/// The tokens of a Codex session file's `token_count` events read so far.
#[derive(Default)]
struct Codex {
    events: usize,
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    /// The last cumulative usage counted, so an event that repeats it counts once.
    total: Option<Value>,
}

impl Codex {
    /// Counts `entry` when it is a Codex `token_count` event, or takes its model when it is a
    /// `turn_context`. Codex writes an event either under `payload` or flat. Says whether `entry`
    /// was one of the two.
    fn read(
        &mut self,
        entry: &Value,
        model: &mut Option<String>,
        context: &mut Option<u64>,
    ) -> bool {
        let payload = match &entry["payload"] {
            Value::Object(_) => &entry["payload"],
            _ => entry,
        };
        if entry["type"] == "turn_context" {
            if let Some(name) = payload["model"].as_str() {
                *model = Some(name.to_owned());
            }
            return true;
        }
        if payload["type"] != "token_count" {
            return false;
        }
        let info = &payload["info"];
        let last = &info["last_token_usage"];
        if !last.is_object()
            || (info["total_token_usage"].is_object()
                && self.total.as_ref() == Some(&info["total_token_usage"]))
        {
            return true;
        }
        self.total = Some(info["total_token_usage"].clone());
        let tokens = |name: &str| last[name].as_u64().unwrap_or(0);
        // Codex's input counts its cached input too.
        let cached = tokens("cached_input_tokens").min(tokens("input_tokens"));
        self.events += 1;
        self.input += tokens("input_tokens") - cached;
        self.cache_read += cached;
        self.cache_write += tokens("cache_write_input_tokens");
        self.output += tokens("output_tokens");
        *context = Some(tokens("input_tokens") + tokens("output_tokens"));
        true
    }
}

/// Whether the agent of a Claude Code transcript or Codex session file is inside a tool call: one it
/// made in its latest message holds no result yet. `None` when the file holds no line of either, or
/// its last line is cut short.
pub fn in_tool_call(bytes: &[u8]) -> Option<bool> {
    open_call(bytes).0
}

/// How much of a file's end `in_tool_call_at` reads first, and `tail` reads.
const TAIL: u64 = 256 << 10;

/// `in_tool_call` of the file `path`, read from its end only as far as the answer needs.
pub fn in_tool_call_at(path: &Path) -> std::io::Result<Option<bool>> {
    tail_call(path, TAIL)
}

fn tail_call(path: &Path, mut tail: u64) -> std::io::Result<Option<bool>> {
    let mut file = open(path)?;
    let size = file.metadata()?.len();
    loop {
        let from = size.saturating_sub(tail);
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        (&mut file).take(size - from).read_to_end(&mut bytes)?;
        if from == 0 {
            return Ok(in_tool_call(&bytes));
        }
        // The first line may be cut. Without a whole one, the next read reaches further.
        let whole = bytes.iter().position(|&byte| byte == b'\n');
        let (open, settled) = open_call(whole.map_or(&[], |end| &bytes[end + 1..]));
        if settled {
            return Ok(open);
        }
        tail = tail.saturating_mul(4);
    }
}

/// What `in_tool_call` says, and whether no line before `bytes` could change it: a point in them
/// closed every earlier call.
fn open_call(bytes: &[u8]) -> (Option<bool>, bool) {
    let mut settled = false;
    let mut spoke = false;
    let mut open: Vec<String> = Vec::new();
    let (mut known, mut message) = (false, None);
    let last = bytes
        .trim_ascii_end()
        .split(|&byte| byte == b'\n')
        .next_back()
        .unwrap_or_default();
    if serde_json::from_slice::<Value>(last).is_err() {
        // No earlier line changes that the last one is cut.
        return (None, !last.is_empty());
    }
    for line in bytes.split(|&byte| byte == b'\n') {
        let Ok(entry) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let payload = &entry["payload"];
        if let Some(id) = payload["call_id"].as_str() {
            known = true;
            match payload["type"].as_str() {
                Some("function_call" | "custom_tool_call" | "local_shell_call") => {
                    open.push(id.to_owned());
                }
                Some("function_call_output" | "custom_tool_call_output") => {
                    open.retain(|call| call != id);
                }
                _ => {}
            }
            continue;
        }
        if entry["type"] == "event_msg" {
            known = true;
            if matches!(
                payload["type"].as_str(),
                Some("task_complete" | "turn_aborted")
            ) {
                open.clear();
                settled = true;
            }
        }
        let assistant = entry["type"] == "assistant";
        if !assistant && entry["type"] != "user" {
            continue;
        }
        known = true;
        // A later message ends the calls of a session that was killed inside one.
        if assistant && message.as_ref() != entry["message"].get("id") {
            message = entry["message"].get("id").cloned();
            open.clear();
            settled |= spoke;
        }
        spoke |= assistant;
        for block in entry["message"]["content"].as_array().into_iter().flatten() {
            match (block["type"].as_str(), &block["id"], &block["tool_use_id"]) {
                (Some("tool_use"), Value::String(id), _) => open.push(id.clone()),
                (Some("tool_result"), _, Value::String(id)) => open.retain(|call| call != id),
                _ => {}
            }
        }
    }
    (known.then_some(!open.is_empty()), settled)
}

/// A Bash call in a Claude Code session transcript, with what it printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    /// The tool call's id, which its result names.
    pub id: String,
    pub command: String,
    /// What the call printed; `None` when the transcript holds no result for it.
    pub output: Option<Printed>,
}

/// The result of one Bash call, as the transcript holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Printed {
    pub text: String,
    /// The call failed, or was interrupted: the text is not the whole of what it printed.
    pub failed: bool,
    /// Claude cut the output down, so the text is not the whole of what it printed.
    pub truncated: bool,
}

/// What Claude writes in a Bash result whose output it cut down.
const TRUNCATED: &[&str] = &["lines truncated] ...", "Output too large"];

/// The Bash calls in a Claude Code session transcript, in the order Claude made them, each with
/// its result when the transcript holds one. Lines that are not JSON, or not of this shape, are
/// skipped: the transcript is outside text.
pub fn shell_calls(bytes: &[u8]) -> Vec<Shell> {
    let mut calls: Vec<Shell> = Vec::new();
    for line in bytes.split(|&byte| byte == b'\n') {
        let Ok(entry) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let Some(content) = entry["message"]["content"].as_array() else {
            continue;
        };
        for block in content {
            match block["type"].as_str() {
                Some("tool_use") if block["name"] == "Bash" => {
                    let (Some(id), Some(command)) =
                        (block["id"].as_str(), block["input"]["command"].as_str())
                    else {
                        continue;
                    };
                    calls.push(Shell {
                        id: id.to_owned(),
                        command: command.to_owned(),
                        output: None,
                    });
                }
                Some("tool_result") => {
                    let Some(call) = calls.iter_mut().find(|call| {
                        call.output.is_none() && block["tool_use_id"] == call.id.as_str()
                    }) else {
                        continue;
                    };
                    let text = match &block["content"] {
                        Value::String(text) => text.clone(),
                        Value::Array(parts) => parts
                            .iter()
                            .filter_map(|part| part["text"].as_str())
                            .collect::<Vec<_>>()
                            .join("\n"),
                        _ => continue,
                    };
                    let failed =
                        block["is_error"] == true || entry["toolUseResult"]["interrupted"] == true;
                    let truncated = TRUNCATED.iter().any(|marker| text.contains(marker));
                    call.output = Some(Printed {
                        text,
                        failed,
                        truncated,
                    });
                }
                _ => {}
            }
        }
    }
    calls
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_call_is_open_until_its_result_or_a_later_message() {
        let call = r#"{"type":"assistant","message":{"id":"a","content":[{"type":"tool_use","id":"t1"},{"type":"tool_use","id":"t2"}]}}"#;
        let result = |id: &str| {
            format!(
                r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"{id}"}}]}}}}"#
            )
        };
        let later = r#"{"type":"assistant","message":{"id":"b","content":[{"type":"text"}]}}"#;
        let read = |lines: &[&str]| in_tool_call(lines.join("\n").as_bytes());
        assert_eq!(read(&[call]), Some(true));
        assert_eq!(read(&[call, &result("t1")]), Some(true));
        assert_eq!(read(&[call, &result("t1"), &result("t2")]), Some(false));
        assert_eq!(read(&[call, later]), Some(false));
        assert_eq!(read(&["", "not json", "{}"]), None);
        assert_eq!(read(&[call, later, &call[..40]]), None);
    }

    #[test]
    fn a_codex_call_is_open_until_its_output_or_the_end_of_its_turn() {
        let call = r#"{"type":"response_item","payload":{"type":"function_call","call_id":"c"}}"#;
        let output =
            r#"{"type":"response_item","payload":{"type":"function_call_output","call_id":"c"}}"#;
        let ended = r#"{"type":"event_msg","payload":{"type":"turn_aborted"}}"#;
        let read = |lines: &[&str]| in_tool_call(lines.join("\n").as_bytes());
        assert_eq!(read(&[call]), Some(true));
        assert_eq!(read(&[call, output]), Some(false));
        assert_eq!(read(&[call, ended]), Some(false));
    }

    proptest::proptest! {
        #[test]
        fn the_end_of_a_file_answers_as_the_whole_file_does(
            codex in proptest::bool::ANY,
            picks in proptest::collection::vec((0..4_usize, 0..3_u8), 0..40),
            tail in 1..600_u64,
        ) {
            let line = |(kind, id): &(usize, u8)| match kind + 4 * usize::from(codex) {
                0 => format!(r#"{{"type":"assistant","message":{{"id":"m{id}","content":[{{"type":"text"}}]}}}}"#),
                1 | 2 => format!(r#"{{"type":"assistant","message":{{"id":"m{id}","content":[{{"type":"tool_use","id":"t{id}"}}]}}}}"#),
                3 => format!(r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"t{id}"}}]}}}}"#),
                4 => format!(r#"{{"type":"response_item","payload":{{"type":"function_call","call_id":"c{id}"}}}}"#),
                5 => format!(r#"{{"type":"response_item","payload":{{"type":"function_call_output","call_id":"c{id}"}}}}"#),
                6 => r#"{"type":"event_msg","payload":{"type":"task_complete"}}"#.to_owned(),
                _ => r#"{"type":"attachment"}"#.to_owned(),
            };
            let lines: Vec<String> = picks.iter().map(line).collect();
            let text = lines.join("\n");
            let path = std::env::temp_dir().join(format!("priory-tail-{}", std::process::id()));
            std::fs::write(&path, &text).unwrap();
            let read = tail_call(&path, tail).unwrap();
            std::fs::remove_file(&path).unwrap();
            proptest::prop_assert_eq!(read, in_tool_call(text.as_bytes()));
        }

        #[test]
        fn any_transcript_reads_without_panicking(
            lines in proptest::collection::vec("[^\n]{0,60}", 0..8),
            kind in "(assistant|user|event_msg)",
            content in "[\\[\\]{}\":,a-z0-9]{0,40}",
        ) {
            let built = format!(r#"{{"type":"{kind}","message":{{"content":{content}}}}}"#);
            let _ = in_tool_call(lines.join("\n").as_bytes());
            let _ = in_tool_call(built.as_bytes());
        }
    }

    proptest::proptest! {
        #[test]
        fn the_tail_reads_the_last_context_once_it_holds_the_last_line(
            inputs in proptest::collection::vec(0..2_000_000_u64, 1..30),
            junk in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..200),
            bytes in 1..4_000_u64,
        ) {
            let lines: Vec<String> = inputs.iter().enumerate().map(|(id, input)| format!(
                r#"{{"type":"assistant","message":{{"id":"m{id}","model":"claude-opus-5-5","usage":{{"input_tokens":{input},"output_tokens":1}}}}}}"#
            )).collect();
            let mut text = junk;
            text.push(b'\n');
            text.extend(lines.join("\n").into_bytes());
            text.push(b'\n');
            let path = std::env::temp_dir().join(format!("priory-gauge-{}", std::process::id()));
            std::fs::write(&path, &text).unwrap();
            let read = tail_of(&path, bytes);
            std::fs::remove_file(&path).unwrap();
            let last = lines.last().unwrap().len() as u64 + 1;
            if bytes >= last {
                let read = read.unwrap();
                proptest::prop_assert_eq!(read.context, Some(inputs.last().unwrap() + 1));
                proptest::prop_assert_eq!(read.model.as_deref(), Some("claude-opus-5-5"));
            }
        }
    }

    #[test]
    fn an_api_error_counts_only_while_no_message_follows_it() {
        let path =
            std::env::temp_dir().join(format!("priory-api-error-{}.jsonl", std::process::id()));
        let error = r#"{"type":"assistant","isApiErrorMessage":true,"error":"server_error","message":{"model":"<synthetic>","content":[]}}"#;
        let user = r#"{"type":"user","message":{"role":"user","content":"go on"}}"#;
        let side = r#"{"type":"user","isSidechain":true,"message":{"content":"sub"}}"#;
        let cases = [
            (
                vec![user, error, r#"{"type":"cost-state"}"#, side],
                Some("server_error"),
            ),
            (vec![error, user], None),
            (vec![user], None),
        ];
        for (lines, want) in cases {
            std::fs::write(&path, lines.join("\n") + "\n").unwrap();
            assert_eq!(api_error(&path).as_deref(), want, "{lines:?}");
        }
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_context_is_the_last_real_message_s_and_a_synthetic_error_leaves_it() {
        let path =
            std::env::temp_dir().join(format!("priory-transcript-{}.jsonl", std::process::id()));
        let line = |id: &str, model: &str, input: u64| {
            format!(
                r#"{{"type":"assistant","message":{{"id":"{id}","model":"{model}","usage":{{"input_tokens":{input},"cache_read_input_tokens":1000,"cache_creation_input_tokens":50,"output_tokens":10}}}}}}"#
            ) + "\n"
        };
        let transcript = [
            line("a", "claude-x", 100),
            line("b", "claude-x", 200),
            line("c", "<synthetic>", 0),
        ];
        std::fs::write(&path, transcript.concat()).unwrap();

        let read = usage(&path, 0).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(read.context, Some(200 + 1000 + 50 + 10));
        assert_eq!(read.messages, 3);
    }

    #[test]
    fn a_sessions_subagents_are_its_agent_files_and_never_behind_a_symlink() {
        let dir = std::env::temp_dir().join(format!("priory-subagents-{}", std::process::id()));
        let folder = dir.join("s/subagents");
        std::fs::create_dir_all(&folder).unwrap();
        for name in [
            "agent-a.jsonl",
            "agent-b.jsonl",
            "notes.jsonl",
            "agent-c.meta.json",
        ] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        std::os::unix::fs::symlink(folder.join("agent-a.jsonl"), folder.join("agent-l.jsonl"))
            .unwrap();
        std::fs::create_dir_all(dir.join("t")).unwrap();
        std::os::unix::fs::symlink(&folder, dir.join("t/subagents")).unwrap();
        std::fs::create_dir_all(folder.join("model-calls")).unwrap();
        std::fs::write(folder.join(MODEL_CALLS), "").unwrap();
        // A session whose side call folder is a symlink to the first's.
        std::fs::create_dir_all(dir.join("v/subagents")).unwrap();
        std::os::unix::fs::symlink(
            folder.join("model-calls"),
            dir.join("v/subagents/model-calls"),
        )
        .unwrap();

        let names =
            |session: &str| -> Vec<String> { subagents(&dir.join(session)).into_keys().collect() };
        let found = (names("s.jsonl"), names("t.jsonl"), names("u.jsonl"));
        let linked = names("v.jsonl");
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(found.0, ["agent-a.jsonl", "agent-b.jsonl", MODEL_CALLS]);
        assert!(found.1.is_empty() && found.2.is_empty(), "{found:?}");
        assert!(linked.is_empty(), "{linked:?}");
    }

    #[test]
    fn a_workflows_agents_are_its_sessions_subagents_two_levels_down_and_never_behind_a_symlink() {
        let dir = std::env::temp_dir().join(format!("priory-workflows-{}", std::process::id()));
        let folder = dir.join("s/subagents");
        let workflows = folder.join("workflows");
        for run in ["wf_1", "wf_2", "wf_1/deeper"] {
            std::fs::create_dir_all(workflows.join(run)).unwrap();
        }
        for name in [
            "agent-d.jsonl",
            "workflows/wf_1/agent-a.jsonl",
            "workflows/wf_1/notes.jsonl",
            "workflows/wf_2/agent-a.jsonl",
            "workflows/wf_1/deeper/agent-x.jsonl",
        ] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let link = std::os::unix::fs::symlink;
        link(
            workflows.join("wf_1/agent-a.jsonl"),
            workflows.join("wf_2/agent-l.jsonl"),
        )
        .unwrap();
        link(workflows.join("wf_1"), workflows.join("wf_link")).unwrap();
        // A session whose `workflows` folder is a symlink to the first's.
        std::fs::create_dir_all(dir.join("t/subagents")).unwrap();
        link(workflows.clone(), dir.join("t/subagents/workflows")).unwrap();

        let names =
            |session: &str| -> Vec<String> { subagents(&dir.join(session)).into_keys().collect() };
        let found = (names("s.jsonl"), names("t.jsonl"));
        let path = subagents(&dir.join("s.jsonl"))["workflows/wf_2/agent-a.jsonl"].clone();
        std::fs::remove_dir_all(&dir).unwrap();

        assert_eq!(
            found.0,
            [
                "agent-d.jsonl",
                "workflows/wf_1/agent-a.jsonl",
                "workflows/wf_2/agent-a.jsonl",
            ]
        );
        assert!(found.1.is_empty(), "{found:?}");
        assert_eq!(path, workflows.join("wf_2/agent-a.jsonl"));
    }

    #[test]
    fn a_codex_session_file_counts_each_token_count_once_with_cached_input_apart() {
        let path = std::env::temp_dir().join(format!("priory-codex-{}.jsonl", std::process::id()));
        let count = |input: u64, cached: u64, output: u64, total: u64| {
            serde_json::json!({"timestamp": "2026-11-22T10:00:00.000Z", "type": "event_msg",
                "payload": {"type": "token_count", "info": {
                    "total_token_usage": {"input_tokens": total, "cached_input_tokens": 0, "output_tokens": 0, "reasoning_output_tokens": 0, "total_tokens": total},
                    "last_token_usage": {"input_tokens": input, "cached_input_tokens": cached, "output_tokens": output, "reasoning_output_tokens": 0, "total_tokens": input + output},
                    "model_context_window": 200000}}})
            .to_string()
        };
        let lines = [
            serde_json::json!({"type": "turn_context", "payload": {"model": "gpt-fake-5", "cwd": "/w"}}).to_string(),
            count(1000, 800, 50, 1050),
            // A repeated event, as when only the rate limits changed, counts once.
            count(1000, 800, 50, 1050),
            serde_json::json!({"type": "event_msg", "payload": {"type": "token_count", "info": null}}).to_string(),
            count(2000, 1500, 70, 3120),
        ];
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();

        let read = usage(&path, 0).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(read.messages, 2);
        assert_eq!(read.input, 200 + 500);
        assert_eq!(read.cache_read, 800 + 1500);
        assert_eq!(read.output, 50 + 70);
        assert_eq!(read.model.as_deref(), Some("gpt-fake-5"));
        assert_eq!(read.context, Some(2070));
    }

    fn bash(id: &str, command: &str) -> String {
        serde_json::json!({"type": "assistant", "message": {"id": format!("msg_{id}"),
            "content": [{"type": "text", "text": "Reading."}, {"type": "tool_use", "id": id, "name": "Bash", "input": {"command": command}}]}})
        .to_string()
    }

    fn printed(id: &str, content: serde_json::Value, error: bool) -> String {
        serde_json::json!({"type": "user", "message": {"role": "user",
            "content": [{"type": "tool_result", "tool_use_id": id, "content": content, "is_error": error}]}})
        .to_string()
    }

    #[test]
    fn shell_calls_pairs_each_bash_call_with_what_it_printed_in_call_order() {
        let transcript = [
            bash("t1", "gh issue view 42"),
            bash("t2", "cargo test"),
            printed(
                "t2",
                serde_json::json!([{"type": "text", "text": "ok"}]),
                false,
            ),
            printed("t1", serde_json::json!("title: A widget"), false),
            bash("t3", "gh pr list"),
            printed(
                "t3",
                serde_json::json!("a\n\n... [120 lines truncated] ...\n\nz"),
                false,
            ),
            bash("t4", "gh api user"),
            printed("t4", serde_json::json!("Exit code 1\nHTTP 502"), true),
            bash("t5", "gh issue list"),
            "{not json".to_owned(),
        ]
        .join("\n");

        let calls = shell_calls(transcript.as_bytes());

        type Seen<'a> = (&'a str, Option<(&'a str, bool, bool)>);
        let seen: Vec<Seen> = calls
            .iter()
            .map(|call| {
                (
                    call.command.as_str(),
                    call.output
                        .as_ref()
                        .map(|out| (out.text.as_str(), out.failed, out.truncated)),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("gh issue view 42", Some(("title: A widget", false, false))),
                ("cargo test", Some(("ok", false, false))),
                (
                    "gh pr list",
                    Some(("a\n\n... [120 lines truncated] ...\n\nz", false, true))
                ),
                ("gh api user", Some(("Exit code 1\nHTTP 502", true, false))),
                ("gh issue list", None),
            ]
        );
    }

    proptest::proptest! {
        #[test]
        fn shell_calls_reads_any_transcript_without_panicking(
            command in "[ -~]{0,40}",
            content in "[ -~]{0,40}",
            cut in 0usize..400,
            junk in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..64),
        ) {
            let mut text = format!("{}\n{}\n", bash("t1", &command), printed("t1", serde_json::json!(content), false)).into_bytes();
            let cut = cut.min(text.len());
            text.truncate(cut);
            text.extend(junk);
            let _ = shell_calls(&text);
            let _ = shell_calls(content.as_bytes());
        }
    }
}
