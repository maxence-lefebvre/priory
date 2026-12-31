//! The calls Claude Code makes to its model outside any turn, such as compactions, recaps and the
//! reads behind its web tools. Only a compaction's answer holds a usage today, so only compactions
//! count. See `docs/daemon/trace.md`.

use super::{Usage, add_tokens, read_from};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// The file, under `<session>/subagents/`, where Claude Code writes a session's side calls.
pub const MODEL_CALLS: &str = "model-calls/calls.jsonl.record";

/// The side calls in part of a session's side call file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ModelCalls {
    /// Their usage, one per model. Calls whose request lies before the read have no model.
    pub usage: Vec<Usage>,
    /// The byte offset where the next read starts.
    pub end: u64,
}

/// How many lines up an answer's request may lie, through `parentUuid`.
const HOPS: usize = 4;

/// Sums the side calls in the file at `path` from byte `from`. Claude Code writes a call's request
/// as a `model_call` attachment with `sent`, which holds its model, and its answer as one with
/// `came`, below it through `parentUuid`. An answer with a `requestId` and a `usage` counts once by
/// request id; one without, such as a recap's, counts nothing but still answers its request. The
/// read stops before a request that no answer follows yet, so its answer finds it next time. A
/// line of another shape counts nothing. A missing file reads as empty; `None` when the file cannot
/// be read.
pub fn model_calls(path: &Path, from: u64) -> Option<ModelCalls> {
    let (bytes, whole) = read_from(path, from)?;
    let mut parents: HashMap<String, String> = HashMap::new();
    let mut requests: HashMap<String, (usize, Option<String>)> = HashMap::new();
    let mut answers = Vec::new();
    let mut start = 0;
    for line in bytes[..whole].split_inclusive(|&byte| byte == b'\n') {
        let at = start;
        start += line.len();
        let Ok(entry) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let Some(uuid) = entry["uuid"].as_str() else {
            continue;
        };
        let parent = entry["parentUuid"].as_str().map(str::to_owned);
        if let Some(parent) = &parent {
            parents.insert(uuid.to_owned(), parent.clone());
        }
        let call = &entry["attachment"];
        if call["type"] != "model_call" {
            continue;
        }
        let came = &call["came"];
        if call["sent"].is_object() {
            let model = call["sent"]["model"].as_str().map(str::to_owned);
            requests.insert(uuid.to_owned(), (at, model));
        } else if came.is_object() {
            let counted = came["usage"]
                .is_object()
                .then(|| came["requestId"].as_str());
            let counted = counted
                .flatten()
                .map(|id| (id.to_owned(), came["usage"].clone()));
            answers.push((at, parent, counted));
        }
    }
    let last_answer = answers.last().map(|(at, ..)| *at);
    let mut answered = HashSet::new();
    let mut calls: BTreeMap<String, (Option<String>, Value)> = BTreeMap::new();
    for (_, parent, counted) in answers {
        let request = std::iter::successors(parent, |uuid| parents.get(uuid).cloned())
            .take(HOPS)
            .find(|uuid| requests.contains_key(uuid));
        let model = request.and_then(|uuid| {
            let model = requests[&uuid].1.clone();
            answered.insert(uuid);
            model
        });
        if let Some((id, tokens)) = counted {
            calls.entry(id).or_insert((model, tokens));
        }
    }
    let open = requests
        .iter()
        .filter(|(uuid, (at, _))| {
            !answered.contains(*uuid) && last_answer.is_none_or(|answer| *at > answer)
        })
        .map(|(_, (at, _))| *at)
        .min();
    let end = from + open.unwrap_or(whole) as u64;
    let mut by_model: BTreeMap<Option<String>, Usage> = BTreeMap::new();
    for (model, tokens) in calls.into_values() {
        let usage = by_model.entry(model.clone()).or_insert_with(|| Usage {
            model,
            end,
            ..Usage::default()
        });
        usage.messages += 1;
        add_tokens(usage, &tokens);
    }
    Some(ModelCalls {
        usage: by_model.into_values().collect(),
        end,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sent(uuid: &str, model: &str) -> String {
        let call = json!({"type": "model_call", "source": "compact", "sent": {"model": model}});
        line(uuid, None, call)
    }

    fn meta(uuid: &str, parent: &str) -> String {
        json!({"uuid": uuid, "parentUuid": parent, "type": "user", "isMeta": true}).to_string()
            + "\n"
    }

    fn came(uuid: &str, parent: &str, id: &str, input: u64) -> String {
        let call = json!({"type": "model_call", "source": "compact", "came": {"requestId": id,
            "isAnswered": true, "usage": {"input_tokens": input, "output_tokens": 1}}});
        line(uuid, Some(parent), call)
    }

    fn line(uuid: &str, parent: Option<&str>, attachment: Value) -> String {
        json!({"uuid": uuid, "parentUuid": parent, "type": "attachment", "attachment": attachment})
            .to_string()
            + "\n"
    }

    fn read(path: &Path, from: u64) -> (Vec<(Option<String>, usize, u64)>, u64) {
        let calls = model_calls(path, from).unwrap();
        let usage = calls.usage.into_iter();
        let usage = usage.map(|usage| (usage.model, usage.messages, usage.input));
        (usage.collect(), calls.end)
    }

    fn file(name: &str, text: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("priory-calls-{name}-{}", std::process::id()));
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn a_call_counts_once_at_its_requests_model_and_one_read_waits_for_its_answer() {
        let first = sent("s1", "claude-a") + &meta("u1", "s1") + &came("c1", "u1", "r1", 10);
        let second = sent("s2", "claude-b") + &meta("u2", "s2");
        let start = first.len() as u64;
        let path = file("pair", &(first.clone() + &second));
        let early = read(&path, 0);
        let mut text = first + &second + &came("c2", "u2", "r2", 20);
        // The same answer written twice counts once.
        text += &came("c3", "u2", "r2", 20);
        std::fs::write(&path, &text).unwrap();
        let late = read(&path, early.1);
        std::fs::remove_file(&path).unwrap();

        assert_eq!(early, (vec![(Some("claude-a".into()), 1, 10)], start));
        assert_eq!(
            late,
            (vec![(Some("claude-b".into()), 1, 20)], text.len() as u64)
        );
    }

    #[test]
    fn a_recaps_answer_without_a_usage_counts_nothing_and_holds_nothing_back() {
        let recap = json!({"type": "model_call", "source": "recap", "came": {"requestId": "r1",
            "isAborted": false, "isAnswered": true, "stop_reason": "end_turn"}});
        let text = sent("s1", "claude-a") + &meta("u1", "s1") + &line("c1", Some("u1"), recap);
        let path = file("recap", &text);
        let found = read(&path, 0);
        std::fs::remove_file(&path).unwrap();

        assert_eq!(found, (vec![], text.len() as u64));
    }

    #[test]
    fn an_abandoned_request_holds_nothing_and_an_orphan_answer_has_no_model() {
        let text = [
            sent("s1", "claude-a"),
            meta("u1", "s1"),
            sent("s2", "claude-a"),
            meta("u2", "s2"),
            came("c2", "u2", "r2", 20),
            came("c0", "gone", "r0", 5),
            // Lines of other shapes count nothing and stop nothing.
            "not json\n".to_owned(),
            line(
                "x1",
                Some("u2"),
                json!({"type": "model_call", "came": {"requestId": "r9"}}),
            ),
            line(
                "x2",
                Some("u2"),
                json!({"type": "other", "came": {"requestId": "r8",
                "usage": {"input_tokens": 7}}}),
            ),
            json!({"attachment": {"type": "model_call", "sent": {"model": "m"}}}).to_string()
                + "\n",
        ]
        .concat();
        let path = file("orphan", &text);
        let found = read(&path, 0);
        std::fs::remove_file(&path).unwrap();

        assert_eq!(
            found,
            (
                vec![(None, 1, 5), (Some("claude-a".into()), 1, 20)],
                text.len() as u64
            )
        );
    }

    proptest::proptest! {
        #[test]
        fn reading_in_two_parts_counts_each_answer_once(
            picks in proptest::collection::vec(0..4_usize, 0..40),
            cut in 0..40_usize,
            junk in "[^\n]{0,40}",
        ) {
            let mut lines = Vec::new();
            for (n, pick) in picks.iter().enumerate() {
                lines.push(match pick {
                    0 => sent(&format!("s{n}"), "claude-a"),
                    1 => meta(&format!("u{n}"), &format!("s{}", n.saturating_sub(1))),
                    2 => came(&format!("c{n}"), &format!("u{}", n.saturating_sub(1)), &format!("r{n}"), 1),
                    _ => format!("{junk}\n"),
                });
            }
            let answers = picks.iter().filter(|pick| **pick == 2).count();
            let path = file("parts", &lines.concat());
            let whole = model_calls(&path, 0).unwrap();
            std::fs::write(&path, lines[..cut.min(lines.len())].concat()).unwrap();
            let first = model_calls(&path, 0).unwrap();
            std::fs::write(&path, lines.concat()).unwrap();
            let second = model_calls(&path, first.end).unwrap();
            std::fs::remove_file(&path).unwrap();
            let count = |calls: &ModelCalls| calls.usage.iter().map(|usage| usage.messages).sum::<usize>();
            proptest::prop_assert_eq!(count(&whole), answers);
            proptest::prop_assert_eq!(count(&first) + count(&second), answers);
        }
    }
}
