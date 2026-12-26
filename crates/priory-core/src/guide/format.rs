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

/// What the run read of one file of the diff.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Seen {
    /// Its hunks: each one's first and last line, on the new side, or on the old side for a
    /// deleted file. A file with no lines changed, such as a rename, has none.
    Hunks(Vec<(u32, u32)>),
    /// A binary file, named with no lines.
    Binary,
    /// A text file it did not read, and why.
    Unread(String),
}

/// What the run read of the diff, by file, and how many files the diff's list left out.
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Shown {
    pub files: BTreeMap<String, Seen>,
    pub unlisted: u64,
}

impl Shown {
    /// Why `file` at `lines` is not something the diff shows, if it is not.
    fn refuses(&self, file: &str, lines: Option<(u32, u32)>) -> Option<String> {
        let Some(seen) = self.files.get(file) else {
            return Some(format!("{file} is not a file of the diff"));
        };
        match (seen, lines) {
            (Seen::Hunks(hunks), None) if !hunks.is_empty() => {
                Some(format!("{file} names no lines of a text file"))
            }
            (Seen::Hunks(_) | Seen::Binary | Seen::Unread(_), None) => None,
            (Seen::Hunks(hunks), Some((first, last))) => {
                let inside = hunks
                    .iter()
                    .any(|&(start, end)| start <= first && last <= end);
                (!inside).then(|| format!("{file}:{first}-{last} is not in a hunk of the diff"))
            }
            (Seen::Binary, Some(_)) => Some(format!("{file} is binary and has no lines")),
            (Seen::Unread(_), Some(_)) => Some(format!("{file} was not read, so no line of it")),
        }
    }
}

/// Whether a reader cannot see `c`, or it reorders the text around it: a control other than a
/// newline or a tab, a bidirectional control, or an invisible format character.
fn hidden(c: char) -> bool {
    (c.is_control() && c != '\n' && c != '\t')
        || matches!(c,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

/// `text` with each hidden character written out as `\u{..}`, so it shows where it was.
pub(crate) fn marked(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains(hidden) {
        return text.into();
    }
    let mut written = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match hidden(c) {
            true => written.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            false => written.push(c),
        }
    }
    written.into()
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
    /// The files the run did not read, each with why.
    pub unread: Vec<Value>,
    /// How many files the diff's list left out.
    pub unlisted: u64,
    pub dropped: Vec<String>,
}

/// A string of the guide, trimmed and with its hidden characters marked, if it is not empty and
/// stays under `MAX_TEXT` characters.
fn text(value: &Value) -> Option<String> {
    let text = marked(value.as_str()?.trim()).into_owned();
    (!text.is_empty() && text.chars().count() <= MAX_TEXT).then_some(text)
}

/// `N` or `N-M` with `1 <= N <= M`.
fn lines(value: &str) -> Option<(u32, u32)> {
    let (first, last) = value.split_once('-').unwrap_or((value, value));
    let (first, last): (u32, u32) = (first.trim().parse().ok()?, last.trim().parse().ok()?);
    (first >= 1 && first <= last).then_some((first, last))
}

/// A file and its optional lines, or why they are not a range.
fn range(file: &Value, at: &Value) -> Result<(String, Option<(u32, u32)>), String> {
    let file = path(&text(file).ok_or("a range names no file")?);
    let at = match at {
        Value::Null => None,
        Value::String(at) => {
            Some(lines(at).ok_or_else(|| format!("{file}: {} is not N or N-M", marked(at)))?)
        }
        _ => return Err(format!("{file}: its lines are not N or N-M")),
    };
    Ok((file, at))
}

/// `path:N` or `path:N-M`.
fn cite(value: &str) -> Option<(String, (u32, u32))> {
    let (file, at) = value.rsplit_once(':')?;
    Some((path(&marked(file.trim())), lines(at)?))
}

/// A path as the diff names it: the run reads each `@` as `＠` (`prompt::inert`).
fn path(file: &str) -> String {
    file.replace('＠', "@")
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
    let map: Vec<String> = guide["map"]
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
    let mut kept: Vec<Value> = Vec::new();
    for question in questions.iter().take(MAX_QUESTIONS) {
        match quiz_question(question, pull, shown) {
            // An answer names its question by id, so a second question of that id is dropped.
            Ok(question) if kept.iter().any(|other| other["id"] == question["id"]) => {
                dropped.push(format!("question {} repeats an id", question["id"]));
            }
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
    // A step names a file it did not read only as a pointer: the file stays outside the guide.
    let (mut outside, mut unread) = (Vec::new(), Vec::new());
    for (file, seen) in shown.map(|shown| &shown.files).into_iter().flatten() {
        if let Seen::Unread(why) = seen {
            unread.push(json!({ "file": file, "why": why }));
        }
        if !named.contains(file) || matches!(seen, Seen::Unread(_)) {
            outside.push(file.clone());
        }
    }
    Ok(Checked {
        guide: Value::Object(out),
        outside,
        unread,
        unlisted: shown.map_or(0, |shown| shown.unlisted),
        dropped,
    })
}

/// One question, with its right option as the block's hash: from `answer`, a hash one of its
/// options matches, or `right`, the option's number counted from 1, which a run writes.
fn quiz_question(question: &Value, pull: &Pull, shown: Option<&Shown>) -> Result<Value, String> {
    let id = text(&question["id"]).ok_or("a question has no id")?;
    let asked = text(&question["question"]).ok_or_else(|| format!("question {id} has no text"))?;
    let given = question["options"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let options: Vec<String> = given.iter().filter_map(text).collect();
    if options.len() != given.len() || !(2..=6).contains(&options.len()) {
        return Err(format!("question {id} does not have 2 to 6 options"));
    }
    // A block hashes the options as written; the stored guide hashes them as marked.
    let raw = question["id"].as_str().unwrap_or_default().trim();
    let written = given.iter().position(|option| {
        let option = option.as_str().unwrap_or_default().trim();
        question["answer"] == answer_hash(pull, raw, option)
    });
    let right = match (written, question["right"].as_u64()) {
        (Some(right), _) => right,
        (None, Some(right)) if (1..=options.len() as u64).contains(&right) => right as usize - 1,
        _ => return Err(format!("question {id} names no right option")),
    };
    let answer = answer_hash(pull, &id, &options[right]);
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
        Shown {
            files: BTreeMap::from([
                ("a.txt".to_owned(), Seen::Hunks(vec![(7, 13), (40, 52)])),
                ("added.txt".to_owned(), Seen::Hunks(vec![(1, 1)])),
                ("bin.dat".to_owned(), Seen::Binary),
            ]),
            unlisted: 0,
        }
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
    fn a_text_file_named_with_no_lines_or_a_file_not_read_hides_nothing() {
        let mut shown = shown();
        let unread = [
            ("big.txt", "over the diff's size limit"),
            ("late.txt", "past the guide's text budget"),
            ("\u{fffd}.txt", "its name is not UTF-8"),
        ];
        for (file, why) in unread {
            shown
                .files
                .insert(file.to_owned(), Seen::Unread(why.to_owned()));
        }
        shown.unlisted = 12;
        let written = json!({ "steps": [
            step("The edit", "a.txt", "8-12"),
            json!({ "title": "The whole file", "file": "added.txt" }),
            json!({ "title": "The binary", "file": "bin.dat" }),
            json!({ "title": "The big one", "file": "big.txt" }),
        ]});

        let checked = check(&written.to_string(), &PULL, "abc1234", Some(&shown)).unwrap();

        assert_eq!(
            checked.dropped,
            ["step \"The whole file\": added.txt names no lines of a text file"]
        );
        assert_eq!(
            checked.outside,
            ["added.txt", "big.txt", "late.txt", "\u{fffd}.txt"]
        );
        assert_eq!(
            checked.unread,
            unread.map(|(file, why)| json!({ "file": file, "why": why }))
        );
        assert_eq!(checked.unlisted, 12);
    }

    #[test]
    fn a_second_question_of_one_id_is_dropped_so_the_first_grades_right() {
        let written = json!({ "steps": [step("t", "a.txt", "8-12")], "quiz": { "questions": [
            { "id": "1", "question": "First?", "options": ["a", "b"], "right": 1, "cite": "a.txt:9" },
            { "id": "1", "question": "Second?", "options": ["b", "a"], "right": 1, "cite": "a.txt:9" },
        ]}});

        let checked = check(&written.to_string(), &PULL, "abc1234", Some(&shown())).unwrap();

        let questions = checked.guide["quiz"]["questions"].as_array().unwrap();
        assert_eq!(questions.len(), 1);
        assert_eq!(questions[0]["question"], "First?");
        assert_eq!(right_option(&PULL, &questions[0]), Some(0));
        assert_eq!(checked.dropped, ["question \"1\" repeats an id"]);
    }

    #[test]
    fn hidden_and_right_to_left_characters_are_written_out_where_they_were() {
        let hash = answer_hash(&PULL, "q", "y\u{200b}es");
        let written = json!({
            "map": ["Adds \u{202e}txet\u{202c} here."],
            "steps": [{ "title": "Look\u{2066}", "file": "a.txt", "lines": "8", "text": "a\u{feff}b" }],
            "quiz": { "questions": [{ "id": "q", "question": "?", "options": ["y\u{200b}es", "no"],
                "answer": hash, "cite": "a.txt:9" }]},
        });

        let checked = check(&written.to_string(), &PULL, "abc1234", Some(&shown())).unwrap();
        let again = check(&checked.guide.to_string(), &PULL, "abc1234", None).unwrap();

        assert_eq!(checked.guide["map"][0], r"Adds \u{202e}txet\u{202c} here.");
        assert_eq!(checked.guide["steps"][0]["title"], r"Look\u{2066}");
        assert_eq!(checked.guide["steps"][0]["text"], r"a\u{feff}b");
        let question = &checked.guide["quiz"]["questions"][0];
        assert_eq!(question["options"][0], r"y\u{200b}es");
        assert_eq!(right_option(&PULL, question), Some(0));
        assert_eq!(
            again.guide, checked.guide,
            "a marked guide reads back as it is"
        );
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
