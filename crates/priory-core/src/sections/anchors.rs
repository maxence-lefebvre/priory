//! The part of a report a comment is on: what names it, the quote the daemon reads from the
//! stored report, and where its thread is after a later write (docs/daemon/reports.md).

use super::{Report, Section, blocks};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Most characters of a part a comment quotes: about one line on a phone, as a report's `line`.
pub const QUOTE: usize = 280;

/// A kind of part of a report.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    Row,
    Headline,
    Stat,
    Chart,
    Prose,
    Table,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Part::Row => "row",
            Part::Headline => "headline",
            Part::Stat => "stat",
            Part::Chart => "chart",
            Part::Prose => "prose",
            Part::Table => "table",
        }
    }

    /// The part as a sentence names it.
    pub(super) fn named(self) -> &'static str {
        match self {
            Part::Row => "a row",
            Part::Headline => "the headline",
            Part::Stat => "a number",
            Part::Chart => "a chart point",
            Part::Prose => "a paragraph",
            Part::Table => "a table row",
        }
    }

    pub(super) fn parse(name: &str) -> Option<Part> {
        [
            Part::Row,
            Part::Headline,
            Part::Stat,
            Part::Chart,
            Part::Prose,
            Part::Table,
        ]
        .into_iter()
        .find(|part| part.name() == name)
    }

    /// Whether a label names the part, rather than its place among its section's parts.
    fn labelled(self) -> bool {
        matches!(self, Part::Stat | Part::Chart)
    }
}

/// What a comment is on. A row with an id is named by `row`, its id or key. A row without one, a
/// paragraph and a table row by `section` and `index`, their place from 0. A number and a chart
/// point by `section` and `label`. The headline by nothing more.
#[derive(Serialize, Deserialize, JsonSchema, Clone, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub kind: Part,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
}

impl Anchor {
    /// A row named by its id or key, as the row form of a comment names it.
    pub fn row(row: &str) -> Anchor {
        Anchor {
            kind: Part::Row,
            section: None,
            row: Some(row.to_owned()),
            label: None,
            index: None,
        }
    }

    /// The row id or key, when the anchor names a row by it.
    pub fn row_named(&self) -> Option<&str> {
        self.row.as_deref().filter(|_| self.kind == Part::Row)
    }

    /// Why the anchor's fields do not name a part of its kind, else `None`.
    fn misshapen(&self) -> Option<String> {
        let kind = self.kind.name();
        let wants: &[&str] = match self.kind {
            Part::Row if self.row.is_some() => &["row"],
            Part::Row | Part::Prose | Part::Table => &["section", "index"],
            Part::Headline => &[],
            Part::Stat | Part::Chart => &["section", "label"],
        };
        let fields = [
            ("section", self.section.is_some()),
            ("row", self.row.is_some()),
            ("label", self.label.is_some()),
            ("index", self.index.is_some()),
        ];
        if let Some((field, _)) = fields.iter().find(|(f, set)| *set && !wants.contains(f)) {
            return Some(format!("a {kind} anchor takes no {field}"));
        }
        let missing: Vec<&str> = fields
            .iter()
            .filter(|(field, set)| !set && wants.contains(field))
            .map(|(field, _)| *field)
            .collect();
        (!missing.is_empty()).then(|| format!("a {kind} anchor needs {}", missing.join(" and ")))
    }
}

/// A part found in a report: what the daemon stores beside the comment that is on it.
#[derive(Debug, PartialEq)]
pub(super) struct Located {
    pub kind: Part,
    pub section: Option<String>,
    /// The row's id, the label, or the place a part held when the comment was written.
    pub key: Option<String>,
    pub quote: String,
    pub digest: String,
    /// How many parts of its section with the same text come before it.
    pub occurrence: usize,
}

impl Located {
    /// The row id the comment is stored on, which an older release shows the thread on, or the
    /// empty text for any other part.
    pub fn row(&self) -> &str {
        match (self.kind, self.section.as_deref()) {
            (Part::Row, None) => self.key.as_deref().unwrap_or_default(),
            _ => "",
        }
    }

    /// The part's place, in words: report text the wake line quotes.
    pub fn place(&self) -> String {
        stored_place(self.kind, self.section.as_deref(), self.key.as_deref())
    }
}

/// Where a part is in words, from what is stored of it. `index` keys count from 1 for a person.
pub(super) fn stored_place(kind: Part, section: Option<&str>, key: Option<&str>) -> String {
    let key = key.unwrap_or_default();
    let section = section.unwrap_or_default();
    let place = |key: &str| {
        key.parse::<usize>()
            .map_or(key.to_owned(), |at| (at + 1).to_string())
    };
    match kind {
        Part::Row if section.is_empty() => format!("row {key}"),
        Part::Headline => "headline".to_owned(),
        Part::Stat => format!("section {section}, number {key}"),
        Part::Chart => format!("section {section}, point {key}"),
        Part::Prose => format!("section {section}, paragraph {}", place(key)),
        Part::Row | Part::Table => format!("section {section}, row {}", place(key)),
    }
}

/// One part of a section: its key, the row id or label when it has one, and its text.
struct Item {
    key: Option<String>,
    text: String,
}

/// The paragraphs of `text`: its lines between blank lines.
fn paragraphs(text: &str) -> Vec<String> {
    let mut found: Vec<Vec<&str>> = vec![Vec::new()];
    for line in text.lines() {
        match line.trim().is_empty() {
            true => found.push(Vec::new()),
            false => found.last_mut().expect("one at least").push(line),
        }
    }
    found
        .into_iter()
        .filter(|lines| !lines.is_empty())
        .map(|lines| lines.join("\n"))
        .collect()
}

/// The parts of `kind` in `section`, or why it holds none.
fn items(section: &Section, kind: Part) -> Result<Vec<Item>, String> {
    let held = match (kind, section.kind) {
        (Part::Row, None) => Some(
            section
                .rows
                .iter()
                .map(|row| Item {
                    key: row.id.clone(),
                    text: row.text.clone(),
                })
                .collect(),
        ),
        (Part::Stat, Some(blocks::Kind::Stats)) => section.stats.as_ref().map(|stats| {
            let texts = blocks::lines(section).unwrap_or_default();
            stats
                .iter()
                .zip(texts)
                .map(|(stat, text)| Item {
                    key: Some(stat.label.clone()),
                    text,
                })
                .collect()
        }),
        (Part::Chart, Some(blocks::Kind::Chart)) => section.chart.as_ref().map(|chart| {
            let texts = blocks::lines(section).unwrap_or_default();
            chart
                .labels
                .iter()
                .zip(texts)
                .map(|(label, text)| Item {
                    key: Some(label.clone()),
                    text,
                })
                .collect()
        }),
        (Part::Prose, Some(blocks::Kind::Prose)) => section.text.as_deref().map(|text| {
            let paragraphs = paragraphs(text).into_iter();
            paragraphs.map(|text| Item { key: None, text }).collect()
        }),
        (Part::Table, Some(blocks::Kind::Table)) => section.table.as_ref().map(|table| {
            let rows = table.cells.iter();
            rows.map(|cells| Item {
                key: None,
                text: cells.join(" · "),
            })
            .collect()
        }),
        _ => None,
    };
    held.ok_or_else(|| format!("section {:?} holds no {} parts", section.id, kind.name()))
}

fn section<'a>(report: &'a Report, id: Option<&str>) -> Result<&'a Section, String> {
    let id = id.unwrap_or_default();
    let found = report.sections.iter().find(|section| section.id == id);
    found.ok_or_else(|| format!("the report has no section {id:?}"))
}

fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `text` cut at `QUOTE` characters, with `…` when it was longer.
pub(super) fn quote(text: &str) -> String {
    match text.char_indices().nth(QUOTE) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

fn headline(report: &Report) -> &str {
    report.headline.as_deref().unwrap_or(&report.greeting)
}

/// The rows of `report` that `row` names: those with that id, else those with an id whose key it
/// is, and the id they share.
fn rows_named<'a>(report: &'a Report, row: &str) -> Option<(&'a str, &'a str)> {
    let rows = || report.sections.iter().flat_map(|section| &section.rows);
    let with_id = rows().find(|found| found.id.as_deref() == Some(row));
    let with_key = || rows().find(|found| found.id.is_some() && found.key.as_deref() == Some(row));
    let found = with_id.or_else(with_key)?;
    Some((found.id.as_deref()?, found.text.as_str()))
}

fn located(
    kind: Part,
    section: Option<&str>,
    key: Option<String>,
    text: &str,
    occurrence: usize,
) -> Located {
    Located {
        kind,
        section: section.map(str::to_owned),
        key,
        quote: quote(text),
        digest: digest(text),
        occurrence,
    }
}

/// Row `id` of the stored `report`, which the row form already found in it, read from its JSON so
/// a report of any shape takes a comment on a row.
pub(super) fn row(report: &serde_json::Value, id: &str) -> Located {
    let sections = report["sections"].as_array().into_iter().flatten();
    let mut rows = sections.flat_map(|section| section["rows"].as_array().into_iter().flatten());
    let found = rows.find(|row| row["id"] == id);
    let text = found
        .and_then(|row| row["text"].as_str())
        .unwrap_or_default();
    located(Part::Row, None, Some(id.to_owned()), text, 0)
}

/// The one part of `report` that `anchor` names, or why it names none or more than one.
pub(super) fn locate(report: &Report, anchor: &Anchor) -> Result<Located, String> {
    if let Some(misshapen) = anchor.misshapen() {
        return Err(misshapen);
    }
    if let Some(row) = anchor.row_named() {
        let (id, text) =
            rows_named(report, row).ok_or_else(|| format!("no report has the row {row}"))?;
        return Ok(located(Part::Row, None, Some(id.to_owned()), text, 0));
    }
    if anchor.kind == Part::Headline {
        return Ok(located(Part::Headline, None, None, headline(report), 0));
    }
    let within = section(report, anchor.section.as_deref())?;
    let parts = items(within, anchor.kind)?;
    let at = |what: String| format!("section {:?} {what}", within.id);
    let kind = anchor.kind.name();
    if let Some(label) = &anchor.label {
        let named: Vec<&Item> = parts
            .iter()
            .filter(|item| item.key.as_deref() == Some(label))
            .collect();
        return match named[..] {
            [item] => Ok(located(
                anchor.kind,
                Some(&within.id),
                item.key.clone(),
                &item.text,
                0,
            )),
            [] => Err(at(format!("has no {kind} labelled {label:?}"))),
            _ => Err(at(format!(
                "has {} {kind} parts labelled {label:?}",
                named.len()
            ))),
        };
    }
    let index = anchor.index.unwrap_or_default();
    let Some(item) = parts.get(index) else {
        return Err(at(format!(
            "has no {kind} {index}: it holds {}",
            parts.len()
        )));
    };
    if let Some(id) = &item.key {
        return Ok(located(Part::Row, None, Some(id.clone()), &item.text, 0));
    }
    let before = parts[..index]
        .iter()
        .filter(|other| other.key.is_none() && other.text == item.text)
        .count();
    Ok(located(
        anchor.kind,
        Some(&within.id),
        Some(index.to_string()),
        &item.text,
        before,
    ))
}

/// What is stored of the part a thread is on.
pub(super) struct Stored {
    pub kind: String,
    pub section: Option<String>,
    pub key: Option<String>,
    pub quote: String,
    pub digest: String,
    pub occurrence: usize,
}

/// Where a thread's part is after the report's last write.
#[derive(Serialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Placed {
    /// The part is there with the text the comment quotes.
    Here,
    /// The part is there, with other text.
    Changed,
    /// The report no longer shows the part.
    Gone,
}

/// Where the part `stored` names is in the stored report `raw`, `report` when it parses, and the
/// anchor that names it now: the place it holds, or the one it held when it is gone. A row by its
/// id is read from `raw`, so a report of any shape keeps its threads on rows.
pub(super) fn place(
    raw: &serde_json::Value,
    report: Option<&Report>,
    stored: &Stored,
) -> (Placed, Anchor) {
    let kind = Part::parse(&stored.kind).unwrap_or(Part::Row);
    let mut anchor = Anchor {
        kind,
        section: stored.section.clone(),
        row: None,
        label: None,
        index: None,
    };
    let same = |text: &str| digest(text) == stored.digest;
    let by_text = |found: &[&str]| match found {
        [] => Placed::Gone,
        found if found.iter().any(|text| same(text)) => Placed::Here,
        _ => Placed::Changed,
    };
    if kind == Part::Row && stored.section.is_none() {
        let id = stored.key.clone().unwrap_or_default();
        let sections = raw["sections"].as_array().into_iter().flatten();
        let rows = sections.flat_map(|section| section["rows"].as_array().into_iter().flatten());
        let texts: Vec<&str> = rows
            .filter(|row| row["id"] == id.as_str())
            .map(|row| row["text"].as_str().unwrap_or_default())
            .collect();
        anchor.row = Some(id);
        return (by_text(&texts), anchor);
    }
    let Some(report) = report else {
        return (Placed::Gone, anchor);
    };
    if kind == Part::Headline {
        return (by_text(&[headline(report)]), anchor);
    }
    let parts = section(report, stored.section.as_deref()).and_then(|found| items(found, kind));
    let parts = parts.unwrap_or_default();
    if kind.labelled() {
        let texts: Vec<&str> = parts
            .iter()
            .filter(|item| item.key == stored.key)
            .map(|item| item.text.as_str())
            .collect();
        anchor.label = stored.key.clone();
        return (by_text(&texts), anchor);
    }
    let equal = parts
        .iter()
        .enumerate()
        .filter(|(_, item)| item.key.is_none() && same(&item.text))
        .map(|(at, _)| at)
        .nth(stored.occurrence);
    let held = stored.key.as_deref().and_then(|key| key.parse().ok());
    anchor.index = equal.or(held);
    let placed = match equal {
        Some(_) => Placed::Here,
        None => Placed::Gone,
    };
    (placed, anchor)
}

#[cfg(test)]
#[path = "anchors_tests.rs"]
mod tests;
