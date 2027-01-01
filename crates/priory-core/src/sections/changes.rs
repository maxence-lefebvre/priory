//! What is new and gone in a report since the report before it in its series, and two reports of
//! one series side by side (docs/daemon/reports.md#what-changed-since-the-report-before).

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};

/// What a row stands for across two reports: its key, or its id when it has no key.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Item {
    Key(String),
    Id(String),
}

/// A row of a rows section, where the report holds it.
struct Place<'a> {
    section: &'a str,
    title: &'a str,
    index: usize,
    row: &'a Value,
}

impl Place<'_> {
    fn key(&self) -> Option<&str> {
        text(&self.row["key"])
    }

    fn id(&self) -> Option<&str> {
        text(&self.row["id"])
    }

    fn item(&self) -> Option<Item> {
        match (self.key(), self.id()) {
            (Some(key), _) => Some(Item::Key(key.to_owned())),
            (None, Some(id)) => Some(Item::Id(id.to_owned())),
            (None, None) => None,
        }
    }
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

/// Every row of `report`'s rows sections, in order. A block section's rows only stand in for it.
fn places(report: &Value) -> Vec<Place<'_>> {
    let sections = report["sections"].as_array().into_iter().flatten();
    sections
        .filter(|section| section["kind"].is_null())
        .flat_map(|section| {
            let id = section["id"].as_str().unwrap_or_default();
            let title = section["title"].as_str().unwrap_or_default();
            let rows = section["rows"].as_array().into_iter().flatten();
            rows.enumerate().map(move |(index, row)| Place {
                section: id,
                title,
                index,
                row,
            })
        })
        .collect()
}

/// How the rows of `now` meet the rows of `then`.
struct Matched<'a> {
    now: Vec<Place<'a>>,
    then: Vec<Place<'a>>,
    /// Whether each row of `now`, then of `then`, has a row on the other side.
    kept_now: Vec<bool>,
    kept_then: Vec<bool>,
}

/// Pairs rows by key first. Rows still alone pair by id, where at least one of the two has no
/// key: two rows with two keys are two things. A row with neither pairs with nothing.
fn matched<'a>(now: &'a Value, then: &'a Value) -> Matched<'a> {
    let (now, then) = (places(now), places(then));
    let keys = |places: &[Place]| -> HashSet<String> {
        places
            .iter()
            .filter_map(|place| place.key().map(str::to_owned))
            .collect()
    };
    let (keys_now, keys_then) = (keys(&now), keys(&then));
    let by_key =
        |place: &Place, other: &HashSet<String>| place.key().is_some_and(|key| other.contains(key));
    let mut kept_now: Vec<bool> = now.iter().map(|place| by_key(place, &keys_then)).collect();
    let mut kept_then: Vec<bool> = then.iter().map(|place| by_key(place, &keys_now)).collect();
    // Alone after the keys: (id, whether the row has a key).
    let alone = |places: &[Place], kept: &[bool]| -> Vec<(usize, String, bool)> {
        places
            .iter()
            .enumerate()
            .filter(|(at, _)| !kept[*at])
            .filter_map(|(at, place)| {
                place
                    .id()
                    .map(|id| (at, id.to_owned(), place.key().is_some()))
            })
            .collect()
    };
    let (alone_now, alone_then) = (alone(&now, &kept_now), alone(&then, &kept_then));
    for (at, id, keyed) in &alone_now {
        for (other, other_id, other_keyed) in &alone_then {
            if id == other_id && !(*keyed && *other_keyed) {
                kept_now[*at] = true;
                kept_then[*other] = true;
            }
        }
    }
    Matched {
        now,
        then,
        kept_now,
        kept_then,
    }
}

/// The items of `places` that `kept` marks or does not mark, each once, at its first row.
fn items<'p, 'a>(places: &'p [Place<'a>], kept: &[bool], want: bool) -> Vec<&'p Place<'a>> {
    let mut seen = HashSet::new();
    places
        .iter()
        .zip(kept)
        .filter(|(_, kept)| **kept == want)
        .filter_map(|(place, _)| {
            place
                .item()
                .filter(|item| seen.insert(item.clone()))
                .map(|_| place)
        })
        .collect()
}

/// A report read from the store with no threads, heads or neighbours, or none when no machine
/// here holds it: its body, or its `cut` size when its sections stayed on its runner.
fn body(db: &Connection, task: &str) -> rusqlite::Result<Option<Value>> {
    let found: Option<(String, Option<i64>)> = match task.parse::<i64>() {
        Ok(number) => db
            .query_row(
                "SELECT report, NULL FROM reports WHERE task = ?1",
                [number],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?,
        Err(_) => match task
            .split_once(':')
            .map(|(runner, n)| (runner, n.parse::<i64>()))
        {
            Some((runner, Ok(number))) => db
                .query_row(
                    "SELECT report, cut FROM remote_reports WHERE runner = ?1 AND task = ?2",
                    params![runner, number],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?,
            _ => None,
        },
    };
    Ok(found.map(|(text, cut)| {
        let mut report: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({}));
        report["task"] = task_value(task);
        if let Some(cut) = cut {
            report["cut"] = cut.into();
        }
        report
    }))
}

/// A task as `/api/reports` names it: a number here, else `<runner>:<number>`.
fn task_value(task: &str) -> Value {
    task.parse::<i64>()
        .map_or_else(|_| task.into(), Value::from)
}

/// The runner of a task named `<runner>:<number>`, or none for a task here.
fn runner_of(task: &str) -> Option<&str> {
    task.split_once(':').map(|(runner, _)| runner)
}

/// `report` with `changes`: what is new and gone since `older`, the report before it in its
/// series, or null for a first report. It reads the report before, and stores nothing.
pub(super) fn since(db: &Connection, mut report: Value) -> rusqlite::Result<Value> {
    let older = match &report["older"] {
        Value::Null => None,
        Value::String(task) => Some(task.clone()),
        task => Some(task.to_string()),
    };
    let changes = match older {
        Some(older) => match body(db, &older)? {
            Some(then) => changes(&report, &then, &older),
            None => Value::Null,
        },
        None => Value::Null,
    };
    report["changes"] = changes;
    Ok(report)
}

/// What `now` holds that `then`, the report of task `older`, did not, and the reverse.
fn changes(now: &Value, then: &Value, older: &str) -> Value {
    let mut changes = json!({
        "with": task_value(older),
        "date": then["date"],
        "runner": runner_of(older),
        "cut": null,
    });
    if then["cut"].is_i64() || now["cut"].is_i64() {
        changes["cut"] = runner_of(older).or(now["runner"].as_str()).into();
        return changes;
    }
    let matched = matched(now, then);
    let fresh: Vec<Value> = matched
        .now
        .iter()
        .zip(&matched.kept_now)
        .filter(|(place, kept)| !**kept && place.item().is_some())
        .map(|(place, _)| json!([place.section, place.index]))
        .collect();
    let mut sections: BTreeMap<&str, (HashSet<Item>, HashSet<Item>)> = BTreeMap::new();
    for (place, kept) in matched.now.iter().zip(&matched.kept_now) {
        let Some(item) = place.item() else { continue };
        let (all, new) = sections.entry(place.section).or_default();
        if !kept {
            new.insert(item.clone());
        }
        all.insert(item);
    }
    let sections: Map<String, Value> = sections
        .into_iter()
        .map(|(id, (all, new))| {
            (
                id.to_owned(),
                json!({ "items": all.len(), "new": new.len() }),
            )
        })
        .collect();
    changes["new"] = items(&matched.now, &matched.kept_now, false).len().into();
    changes["gone"] = items(&matched.then, &matched.kept_then, false).len().into();
    changes["kept"] = items(&matched.now, &matched.kept_now, true).len().into();
    changes["uncounted"] = matched
        .now
        .iter()
        .filter(|place| place.item().is_none())
        .count()
        .into();
    changes["fresh"] = fresh.into();
    changes["sections"] = sections.into();
    changes
}

/// Why two reports cannot be compared.
#[derive(Debug, PartialEq)]
pub enum Refused {
    /// No machine here holds this report.
    Gone(String),
    /// The two are not of one series.
    Apart(String),
}

/// Reports `report` and `against` of one series side by side: the heads of both, their numbers
/// paired by section and label, then the items new in `report`, gone from it and still in it,
/// each once at its first row. It reads those two reports and nothing else.
pub fn compare(
    db: &Connection,
    report: &str,
    against: &str,
) -> rusqlite::Result<Result<Value, Refused>> {
    let Some(now) = body(db, report)? else {
        return Ok(Err(Refused::Gone(format!(
            "no machine here holds the report of task {report}"
        ))));
    };
    let Some(then) = body(db, against)? else {
        return Ok(Err(Refused::Gone(format!(
            "no machine here holds the report of task {against}"
        ))));
    };
    let (series_now, series_then) = (series_of(db, report)?, series_of(db, against)?);
    match (&series_now, &series_then) {
        (Some(one), Some(other)) if one == other => {}
        (None, _) | (_, None) => {
            return Ok(Err(Refused::Apart(
                "a one-off report has no series to compare in".into(),
            )));
        }
        _ => {
            return Ok(Err(Refused::Apart(format!(
                "task {report} is of {} and task {against} of {}",
                series_now.unwrap_or_default(),
                series_then.unwrap_or_default()
            ))));
        }
    }
    let head = |report: &Value| {
        json!({
            "task": report["task"],
            "date": report["date"],
            "headline": report.get("headline").unwrap_or(&report["greeting"]),
            "runner": report["task"].as_str().and_then(runner_of),
            "cut": report["cut"],
        })
    };
    let mut compared = json!({
        "series": series_now,
        "report": head(&now),
        "against": head(&then),
        "stats": stats(&now, &then),
    });
    if now["cut"].is_i64() || then["cut"].is_i64() {
        for field in ["new", "gone", "kept"] {
            compared[field] = Value::Null;
        }
        compared["uncounted"] = Value::Null;
        return Ok(Ok(compared));
    }
    let matched = matched(&now, &then);
    let listed = |places: Vec<&Place>| -> Value {
        places
            .into_iter()
            .map(|place| {
                let mut row = place.row.clone();
                if let Some(fields) = row.as_object_mut() {
                    fields.remove("comments");
                }
                row["section"] = place.section.into();
                row["section_title"] = place.title.into();
                row["index"] = place.index.into();
                row
            })
            .collect()
    };
    compared["new"] = listed(items(&matched.now, &matched.kept_now, false));
    compared["gone"] = listed(items(&matched.then, &matched.kept_then, false));
    compared["kept"] = listed(items(&matched.now, &matched.kept_now, true));
    compared["uncounted"] = matched
        .now
        .iter()
        .filter(|place| place.item().is_none())
        .count()
        .into();
    Ok(Ok(compared))
}

/// The series of the report of `task`, as its head keeps it.
fn series_of(db: &Connection, task: &str) -> rusqlite::Result<Option<String>> {
    let found = match task.parse::<i64>() {
        Ok(number) => db
            .query_row(
                "SELECT series FROM report_heads WHERE task = ?1",
                [number],
                |row| row.get(0),
            )
            .optional()?,
        Err(_) => match task
            .split_once(':')
            .map(|(runner, n)| (runner, n.parse::<i64>()))
        {
            Some((runner, Ok(number))) => db
                .query_row(
                    "SELECT series FROM remote_report_heads WHERE runner = ?1 AND task = ?2",
                    params![runner, number],
                    |row| row.get(0),
                )
                .optional()?,
            _ => None,
        },
    };
    Ok(found.flatten())
}

/// The numbers of both reports' `stats` sections, paired by section id and label: `now`'s in its
/// order, then those only `then` holds. A side without the number has null.
fn stats(now: &Value, then: &Value) -> Value {
    let numbers = |report: &Value| -> Vec<(String, String, String, Value)> {
        let sections = report["sections"].as_array().into_iter().flatten();
        sections
            .filter(|section| section["kind"] == "stats")
            .flat_map(|section| {
                let id = section["id"].as_str().unwrap_or_default().to_owned();
                let title = section["title"].as_str().unwrap_or_default().to_owned();
                let stats = section["stats"].as_array().into_iter().flatten();
                stats.map(move |stat| {
                    let label = stat["label"].as_str().unwrap_or_default().to_owned();
                    (id.clone(), title.clone(), label, stat.clone())
                })
            })
            .collect()
    };
    let (now, then) = (numbers(now), numbers(then));
    let find = |list: &[(String, String, String, Value)], section: &str, label: &str| {
        list.iter()
            .find(|(id, _, name, _)| id == section && name == label)
            .map(|(_, _, _, stat)| stat.clone())
    };
    let pair =
        |section: &str, title: &str, label: &str, fresh: Option<Value>, old: Option<Value>| {
            let shown = fresh
                .as_ref()
                .or(old.as_ref())
                .cloned()
                .unwrap_or(Value::Null);
            json!({
                "section": section,
                "title": title,
                "label": label,
                "unit": shown["unit"],
                "better": shown["better"],
                "now": fresh.map_or(Value::Null, |stat| stat["value"].clone()),
                "then": old.map_or(Value::Null, |stat| stat["value"].clone()),
            })
        };
    let mut paired: Vec<Value> = now
        .iter()
        .map(|(id, title, label, stat)| {
            pair(id, title, label, Some(stat.clone()), find(&then, id, label))
        })
        .collect();
    for (id, title, label, stat) in &then {
        if find(&now, id, label).is_none() {
            paired.push(pair(id, title, label, None, Some(stat.clone())));
        }
    }
    paired.into()
}

#[cfg(test)]
#[path = "changes_tests.rs"]
mod tests;
