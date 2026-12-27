//! The newest thing an agent did in its transcript: a tool call or a message, read from where the
//! last read stopped and never more than the file's last `LATEST_TAIL` bytes.

use serde_json::Value;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The most bytes one read takes: the newest entry sits at the end, and a transcript reaches tens of
/// megabytes.
pub const LATEST_TAIL: u64 = 256 * 1024;

/// What the agent did last.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// A shell command, as the agent wrote it.
    Shell(String),
    /// A call on a file: `read`, `edit` or `write`, and its path as the agent named it.
    File(&'static str, String),
    /// Any other tool, by its name.
    Tool(String),
    /// The text of the agent's last message.
    Message(String),
}

/// The newest act and the time its entry gives, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Latest {
    pub act: Act,
    pub time: Option<String>,
}

/// Where the last read of a transcript stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub path: PathBuf,
    /// The file's inode, so a file put in its place reads as another file.
    pub file: u64,
    /// The byte past the last whole line read.
    pub end: u64,
}

/// The newest act in the transcript at `path` past `cursor`, and where this read stopped. A read
/// starts at the cursor, or at the last `LATEST_TAIL` bytes when the cursor is further back, names
/// another file, or lies past the end of a file that was cut. A read that starts inside a line
/// skips it. None when the new bytes hold no act; an error when the file is missing.
pub fn latest(path: &Path, cursor: Option<&Cursor>) -> io::Result<(Option<Latest>, Cursor)> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    let (size, id) = (metadata.len(), inode(&metadata));
    let tail = size.saturating_sub(LATEST_TAIL);
    let same =
        cursor.filter(|cursor| cursor.path == path && cursor.file == id && cursor.end <= size);
    let from = same.map_or(tail, |cursor| cursor.end.max(tail));
    let resumed = same.is_some_and(|cursor| cursor.end == from);
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::with_capacity((size - from) as usize);
    file.take(size - from).read_to_end(&mut bytes)?;
    let at = |end| Cursor {
        path: path.to_owned(),
        file: id,
        end,
    };
    let Some(last) = bytes.iter().rposition(|&byte| byte == b'\n') else {
        // A line longer than the tail would never end in reach: the next read starts past it.
        let end = if bytes.len() as u64 >= LATEST_TAIL {
            size
        } else {
            from
        };
        return Ok((None, at(end)));
    };
    let whole = &bytes[..=last];
    let first = match from == 0 || resumed {
        true => 0,
        false => whole
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(0, |at| at + 1),
    };
    let found = whole[first..]
        .split(|&byte| byte == b'\n')
        .rev()
        .find_map(entry);
    Ok((found, at(from + last as u64 + 1)))
}

#[cfg(unix)]
fn inode(metadata: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(metadata)
}

#[cfg(not(unix))]
fn inode(_: &std::fs::Metadata) -> u64 {
    0
}

/// The act of one transcript line, when it is a Claude assistant entry or a Codex response item.
fn entry(line: &[u8]) -> Option<Latest> {
    let looks = |needle: &[u8]| line.windows(needle.len()).any(|window| window == needle);
    if !looks(b"\"assistant\"") && !looks(b"\"response_item\"") {
        return None;
    }
    let entry: Value = serde_json::from_slice(line).ok()?;
    let act = match entry["type"].as_str()? {
        "assistant" => claude(&entry["message"]["content"])?,
        "response_item" => codex(&entry["payload"])?,
        _ => return None,
    };
    Some(Latest {
        act,
        time: entry["timestamp"].as_str().map(str::to_owned),
    })
}

/// The last tool call or non-empty text of a Claude assistant entry.
fn claude(content: &Value) -> Option<Act> {
    content
        .as_array()?
        .iter()
        .rev()
        .find_map(|block| match block["type"].as_str()? {
            "tool_use" => Some(claude_tool(block["name"].as_str()?, &block["input"])),
            "text" => message(block["text"].as_str()?),
            _ => None,
        })
}

fn claude_tool(name: &str, input: &Value) -> Act {
    let path = || {
        input["file_path"]
            .as_str()
            .or(input["notebook_path"].as_str())
            .map(str::to_owned)
    };
    let file =
        |verb| path().map_or_else(|| Act::Tool(name.to_owned()), |path| Act::File(verb, path));
    match name {
        "Bash" => input["command"].as_str().map_or_else(
            || Act::Tool(name.to_owned()),
            |command| Act::Shell(command.to_owned()),
        ),
        "Read" => file("read"),
        "Edit" | "MultiEdit" | "NotebookEdit" => file("edit"),
        "Write" => file("write"),
        _ => Act::Tool(name.to_owned()),
    }
}

/// The act of a Codex response item: a function, custom or local shell call, or an assistant
/// message.
fn codex(payload: &Value) -> Option<Act> {
    match payload["type"].as_str()? {
        "message" if payload["role"] == "assistant" => {
            let text: Vec<&str> = payload["content"]
                .as_array()?
                .iter()
                .filter(|part| part["type"] == "output_text")
                .filter_map(|part| part["text"].as_str())
                .collect();
            message(&text.join(" "))
        }
        "local_shell_call" => argv(&payload["action"]["command"]).map(Act::Shell),
        "function_call" => {
            let name = payload["name"].as_str()?;
            let arguments: Value = payload["arguments"]
                .as_str()
                .and_then(|text| serde_json::from_str(text).ok())
                .unwrap_or(Value::Null);
            let command = match &arguments["cmd"] {
                Value::String(cmd) => Some(cmd.clone()),
                _ => argv(&arguments["command"]),
            };
            match name {
                "shell" | "exec_command" | "container.exec" => command.map(Act::Shell),
                _ => None,
            }
            .or_else(|| Some(Act::Tool(name.to_owned())))
        }
        "custom_tool_call" => {
            let name = payload["name"].as_str()?;
            let patched = payload["input"].as_str().and_then(patched_file);
            match (name, patched) {
                ("apply_patch", Some(path)) => Some(Act::File("edit", path)),
                _ => Some(Act::Tool(name.to_owned())),
            }
        }
        _ => None,
    }
}

/// A Codex command list as one script: the script of `bash -lc <script>`, or its words joined.
fn argv(command: &Value) -> Option<String> {
    let words: Vec<&str> = command
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    match words.as_slice() {
        [shell, flag, script]
            if shell.ends_with("sh") && flag.starts_with('-') && flag.ends_with('c') =>
        {
            Some((*script).to_owned())
        }
        [] => None,
        words => Some(words.join(" ")),
    }
}

/// The first file an `apply_patch` input names.
fn patched_file(patch: &str) -> Option<String> {
    patch.lines().find_map(|line| {
        ["*** Update File: ", "*** Add File: ", "*** Delete File: "]
            .iter()
            .find_map(|head| line.strip_prefix(head))
            .map(|path| path.trim().to_owned())
    })
}

fn message(text: &str) -> Option<Act> {
    let text = text.trim();
    (!text.is_empty()).then(|| Act::Message(text.to_owned()))
}

#[cfg(test)]
mod tests;
