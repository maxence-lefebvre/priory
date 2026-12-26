//! A review guide as data: the description block's format (docs/adapters/github.md), read from a
//! run or a description and checked against the diff before it is stored.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const MAX_STEPS: usize = 8;
const MAX_MAP: usize = 4;
const MAX_MORE: usize = 4;
const MAX_QUESTIONS: usize = 4;
const MAX_TEXT: usize = 500;
/// The most of a guide's JSON that is read, from a run or a description.
pub(crate) const MAX_BYTES: usize = 32 * 1024;

/// The lines a diff shows, by file: each hunk's first and last line, on the new side, or on the old
/// side for a deleted file. `None` when its lines were not read: a binary, too large or cut file.
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Shown(pub BTreeMap<String, Option<Vec<(u32, u32)>>>);

impl Shown {
    /// Why `file` at `lines` is not something the diff shows, if it is not.
    fn refuses(&self, file: &str, lines: Option<(u32, u32)>) -> Option<String> {
        let Some(hunks) = self.0.get(file) else {
            return Some(format!("{file} is not a file of the diff"));
        };
        let (first, last) = lines?;
        let inside = hunks
            .iter()
            .flatten()
            .any(|&(start, end)| start <= first && last <= end);
        (!inside).then(|| format!("{file}:{first}-{last} is not in a hunk of the diff"))
    }
}

/// The pull request a quiz's answers are hashed with, as the description block hashes them.
pub(crate) struct Pull<'a> {
    pub repo: &'a str,
    pub number: i64,
}

/// `sha256:` and the first 16 hex digits of SHA-256 of `<owner>/<repo>#<n>:<id>:<option>`.
pub(crate) fn answer_hash(pull: &Pull, id: &str, option: &str) -> String {
    let digest = Sha256::digest(format!("{}#{}:{id}:{option}", pull.repo, pull.number));
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256:{}", &hex[..16])
}

/// A checked guide: its JSON as stored, the files no step shows, and what was dropped and why.
#[derive(Debug)]
pub(crate) struct Checked {
    pub guide: Value,
    pub outside: Vec<String>,
    pub dropped: Vec<String>,
}

fn text(value: &Value) -> Option<&str> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty() && text.chars().count() <= MAX_TEXT)
}

/// `N` or `N-M` with `1 <= N <= M`.
fn lines(value: &str) -> Option<(u32, u32)> {
    let (first, last) = value.split_once('-').unwrap_or((value, value));
    let (first, last): (u32, u32) = (first.trim().parse().ok()?, last.trim().parse().ok()?);
    (first >= 1 && first <= last).then_some((first, last))
}

/// A file and its optional lines, or why they are not a range.
fn range(file: &Value, at: &Value) -> Result<(String, Option<(u32, u32)>), String> {
    let file = text(file).ok_or("a range names no file")?;
    let at = match at {
        Value::Null => None,
        Value::String(at) => {
            Some(lines(at).ok_or_else(|| format!("{file}: {at} is not N or N-M"))?)
        }
        _ => return Err(format!("{file}: its lines are not N or N-M")),
    };
    Ok((file.to_owned(), at))
}

/// `path:N` or `path:N-M`.
fn cite(value: &str) -> Option<(String, (u32, u32))> {
    let (file, at) = value.rsplit_once(':')?;
    Some((file.trim().to_owned(), lines(at)?))
}

fn shown_lines(at: Option<(u32, u32)>) -> Value {
    match at {
        Some((first, last)) if first == last => json!(first.to_string()),
        Some((first, last)) => json!(format!("{first}-{last}")),
        None => Value::Null,
    }
}

/// The guide a run or a description wrote, at `head` of `pull`, kept only where the diff shows
/// what it names: a step or a question that names a line outside it is dropped. `shown` is `None`
/// for a guide read back from the state, whose ranges were checked when it was stored.
pub(crate) fn check(
    written: &str,
    pull: &Pull,
    head: &str,
    shown: Option<&Shown>,
) -> Result<Checked, String> {
    if written.len() > MAX_BYTES {
        return Err(format!("the guide is over {} KiB", MAX_BYTES / 1024));
    }
    // A model may wrap its JSON in a fence or a sentence.
    let json = match (written.find('{'), written.rfind('}')) {
        (Some(start), Some(end)) if start < end => &written[start..=end],
        _ => return Err("the guide holds no JSON object".to_owned()),
    };
    let guide: Value = serde_json::from_str(json)
        .map_err(|error| format!("the guide's JSON does not parse ({error})"))?;
    let refuses = |file: &str, at| shown.and_then(|shown| shown.refuses(file, at));
    let mut dropped = Vec::new();
    let map: Vec<&str> = guide["map"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(text)
        .take(MAX_MAP)
        .collect();
    let given = guide["steps"].as_array().map_or(&[][..], Vec::as_slice);
    let mut steps = Vec::new();
    let mut named = BTreeSet::new();
    for step in given.iter().take(MAX_STEPS) {
        let kept = (|| {
            let title = text(&step["title"]).ok_or("a step has no title")?;
            let mut ranges = vec![range(&step["file"], &step["lines"])?];
            for more in step["more"].as_array().into_iter().flatten().take(MAX_MORE) {
                ranges.push(range(&more["file"], &more["lines"])?);
            }
            if let Some(why) = ranges.iter().find_map(|(file, at)| refuses(file, *at)) {
                return Err(format!("step \"{title}\": {why}"));
            }
            let mut kept = json!({ "title": title, "file": ranges[0].0 });
            if ranges[0].1.is_some() {
                kept["lines"] = shown_lines(ranges[0].1);
            }
            if let Some(about) = text(&step["text"]) {
                kept["text"] = json!(about);
            }
            if ranges.len() > 1 {
                let more = ranges[1..].iter().map(|(file, at)| match at {
                    Some(_) => json!({ "file": file, "lines": shown_lines(*at) }),
                    None => json!({ "file": file }),
                });
                kept["more"] = more.collect();
            }
            named.extend(ranges.into_iter().map(|(file, _)| file));
            Ok::<_, String>(kept)
        })();
        match kept {
            Ok(kept) => steps.push(kept),
            Err(why) => dropped.push(why),
        }
    }
    let offered = given.len().min(MAX_STEPS);
    if steps.is_empty() || steps.len() * 2 < offered {
        let why = dropped
            .first()
            .map_or(String::new(), |why| format!(": {why}"));
        return Err(format!(
            "the guide kept {} of its {offered} steps{why}",
            steps.len()
        ));
    }
    let mut out = Map::new();
    out.insert("version".into(), json!(1));
    out.insert("head".into(), json!(head));
    out.insert("map".into(), json!(map));
    out.insert("steps".into(), json!(steps));
    let questions = guide["quiz"]["questions"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let mut kept = Vec::new();
    for question in questions.iter().take(MAX_QUESTIONS) {
        match quiz_question(question, pull, shown) {
            Ok(question) => kept.push(question),
            Err(why) => dropped.push(why),
        }
    }
    if !kept.is_empty() {
        let half = kept.len().div_ceil(2) as u64;
        let pass = guide["quiz"]["pass"]
            .as_u64()
            .unwrap_or(half)
            .clamp(1, kept.len() as u64);
        out.insert("quiz".into(), json!({ "pass": pass, "questions": kept }));
    }
    let outside = match shown {
        Some(shown) => shown
            .0
            .keys()
            .filter(|file| !named.contains(*file))
            .cloned()
            .collect(),
        None => Vec::new(),
    };
    Ok(Checked {
        guide: Value::Object(out),
        outside,
        dropped,
    })
}

/// One question, with its right option as the block's hash: from `answer`, a hash one of its
/// options matches, or `right`, the option's number counted from 1, which a run writes.
fn quiz_question(
    question: &Value,
    pull: &Pull,
    shown: Option<&Shown>,
) -> Result<Value, String> {
    let id = text(&question["id"]).ok_or("a question has no id")?;
    let asked = text(&question["question"]).ok_or_else(|| format!("question {id} has no text"))?;
    let options: Vec<&str> = question["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(text)
        .collect();
    if !(2..=6).contains(&options.len()) {
        return Err(format!("question {id} does not have 2 to 6 options"));
    }
    let hashes: Vec<String> = options
        .iter()
        .map(|option| answer_hash(pull, id, option))
        .collect();
    let answer = match (&question["answer"], question["right"].as_u64()) {
        (Value::String(hash), _) if hashes.contains(hash) => hash.clone(),
        (_, Some(right)) if (1..=options.len() as u64).contains(&right) => {
            hashes[right as usize - 1].clone()
        }
        _ => return Err(format!("question {id} names no right option")),
    };
    let cited = question["cite"].as_str().and_then(cite);
    let Some((file, at)) = cited else {
        return Err(format!("question {id} cites no lines as path:N-M"));
    };
    if let Some(why) = shown.and_then(|shown| shown.refuses(&file, Some(at))) {
        return Err(format!("question {id}: {why}"));
    }
    let (first, last) = at;
    let mut kept = json!({
        "id": id, "question": asked, "options": options, "answer": answer,
        "cite": if first == last { format!("{file}:{first}") } else { format!("{file}:{first}-{last}") },
    });
    if let Some(why) = text(&question["why"]) {
        kept["why"] = json!(why);
    }
    Ok(kept)
}

/// The number, counted from 0, of the option of `question` that `answer` hashes, if one does.
pub(crate) fn right_option(pull: &Pull, question: &Value) -> Option<usize> {
    let id = question["id"].as_str()?;
    let options = question["options"].as_array()?;
    options.iter().position(|option| {
        option
            .as_str()
            .is_some_and(|option| answer_hash(pull, id, option) == question["answer"])
    })
}

/// The description block's JSON in a pull request's description, between its markers.
pub(crate) fn in_description(body: &str) -> Option<&str> {
    let (_, rest) = body.split_once("<!-- priory-guide -->")?;
    let (block, _) = rest.split_once("<!-- /priory-guide -->")?;
    let (_, fenced) = block.split_once("```json")?;
    let (json, _) = fenced.split_once("```")?;
    Some(json.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const PULL: Pull = Pull {
        repo: "owner/repo",
        number: 7,
    };

    fn shown() -> Shown {
        Shown(BTreeMap::from([
            ("a.txt".to_owned(), Some(vec![(7, 13), (40, 52)])),
            ("added.txt".to_owned(), Some(vec![(1, 1)])),
            ("bin.dat".to_owned(), None),
        ]))
    }

    fn step(title: &str, file: &str, lines: &str) -> Value {
        json!({ "title": title, "file": file, "lines": lines, "text": "Why it matters." })
    }

    #[test]
    fn a_step_or_a_question_outside_the_diff_is_dropped_and_the_rest_kept() {
        let written = json!({
            "map": ["One line."],
            "steps": [
                step("The edit", "a.txt", "8-12"),
                step("Past the hunk", "a.txt", "12-20"),
                step("The new file", "added.txt", "1"),
                json!({ "title": "The binary", "file": "bin.dat" }),
            ],
            "quiz": { "questions": [
                { "id": "1", "question": "What changed?", "options": ["ten", "eleven"], "right": 1,
                  "why": "Line 10 reads ten.", "cite": "a.txt:10" },
                { "id": "2", "question": "Where?", "options": ["here", "there"], "right": 2,
                  "cite": "nowhere.txt:3" },
            ]},
        });

        let checked = check(&written.to_string(), &PULL, "abc1234", Some(&shown())).unwrap();

        let titles: Vec<&Value> = checked.guide["steps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| &s["title"])
            .collect();
        assert_eq!(
            titles,
            [
                &json!("The edit"),
                &json!("The new file"),
                &json!("The binary")
            ]
        );
        assert_eq!(
            checked.guide["quiz"]["questions"].as_array().unwrap().len(),
            1
        );
        assert_eq!(
            checked.guide["quiz"]["questions"][0]["answer"],
            answer_hash(&PULL, "1", "ten")
        );
        assert_eq!(checked.guide["quiz"]["pass"], 1);
        assert_eq!(checked.guide["head"], "abc1234");
        assert_eq!(
            checked.dropped,
            [
                "step \"Past the hunk\": a.txt:12-20 is not in a hunk of the diff",
                "question 2: nowhere.txt is not a file of the diff",
            ]
        );
        assert!(checked.outside.is_empty(), "{:?}", checked.outside);
    }

    #[test]
    fn a_guide_that_keeps_less_than_half_its_steps_fails_and_says_why() {
        let written = json!({ "steps": [
            step("Kept", "a.txt", "8"),
            step("Gone", "b.txt", "1"),
            step("Gone too", "a.txt", "30"),
        ]});

        let failed = check(&written.to_string(), &PULL, "abc1234", Some(&shown())).unwrap_err();

        assert_eq!(
            failed,
            "the guide kept 1 of its 3 steps: step \"Gone\": b.txt is not a file of the diff"
        );
    }

    #[test]
    fn the_files_no_step_shows_are_outside_the_guide() {
        let written = json!({ "steps": [step("Only one", "a.txt", "41-45")] });

        let checked = check(&written.to_string(), &PULL, "abc1234", Some(&shown())).unwrap();

        assert_eq!(checked.outside, ["added.txt", "bin.dat"]);
    }

    #[test]
    fn the_description_block_with_its_hashed_answer_reads_as_it_is() {
        let hash = answer_hash(&PULL, "q", "yes");
        let body = format!(
            "Why.\n\n<!-- priory-guide -->\n<details><summary>Review guide</summary>\n\n```json\n{{\"version\": 1, \"head\": \"9f3c2e1\", \"map\": [\"m\"], \"steps\": [{{\"title\": \"t\", \"file\": \"a.txt\", \"lines\": \"40-56\"}}], \"quiz\": {{\"pass\": 1, \"questions\": [{{\"id\": \"q\", \"question\": \"?\", \"options\": [\"yes\", \"no\"], \"answer\": \"{hash}\", \"cite\": \"a.txt:41\"}}]}}}}\n```\n\n</details>\n<!-- /priory-guide -->\n"
        );

        let block = in_description(&body).unwrap();
        let checked = check(block, &PULL, "9f3c2e1aa", None).unwrap();

        assert_eq!(checked.guide["steps"][0]["lines"], "40-56");
        let question = &checked.guide["quiz"]["questions"][0];
        assert_eq!(right_option(&PULL, question), Some(0));
    }

    proptest! {
        #[test]
        fn check_reads_any_text_without_panicking(text in "\\PC{0,400}") {
            let _ = check(&text, &PULL, "abc1234", Some(&shown()));
        }

        #[test]
        fn check_reads_mutated_guides_without_panicking(
            cut in 0usize..400, byte in any::<u8>(), at in 0usize..400,
        ) {
            let written = json!({ "steps": [step("t", "a.txt", "8-12")], "quiz": { "questions": [
                { "id": "1", "question": "?", "options": ["a", "b"], "right": 1, "cite": "a.txt:9" }
            ]}}).to_string();
            let mut bytes = written.into_bytes();
            let at = at % bytes.len();
            bytes[at] = byte;
            bytes.truncate(cut.max(1).min(bytes.len()));
            let _ = check(&String::from_utf8_lossy(&bytes), &PULL, "abc1234", Some(&shown()));
        }
    }
}
