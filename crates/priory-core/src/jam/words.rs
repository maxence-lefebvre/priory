//! What a person reads of a jam: one short sentence, what happens next, and what holds the room.

use super::GB;
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

/// A run that promises less than this folds with the others like it into one holder line.
const SMALL: u64 = 1 << 30;

/// A jam as the desk, its push and `priory desk` show it.
struct Jam {
    runner: Option<String>,
    key: Option<String>,
    title: Option<String>,
    task: i64,
    resource: String,
    missing: Option<String>,
    holders: Vec<Value>,
    since: String,
    agent: bool,
}

/// Gives each `jam` item of `items` its `title`, `head`, `next`, `holders` and `runner`, and makes its
/// `what` the title followed by the holders, at `now`.
pub(crate) fn attach(db: &Connection, items: &mut [Value], now: Timestamp) -> rusqlite::Result<()> {
    if !items.iter().any(|item| item["kind"] == "jam") {
        return Ok(());
    }
    let me = crate::runners::me(db)?;
    let mut read = db.prepare_cached(&format!(
        "SELECT jams.runner, coalesce(jam_heads.key, tasks.key), jams.task, jams.resource, jams.missing,
           jams.holders, jams.since, EXISTS (SELECT 1 FROM tasks AS agent WHERE agent.id = jams.agent
             AND agent.state NOT IN ('done', 'failed', 'dropped')), jam_heads.title, {}
         FROM jams LEFT JOIN jam_heads ON jam_heads.jam = jams.id
           LEFT JOIN tasks ON tasks.id = jams.task WHERE jams.id = ?1",
        crate::listing::TITLE
    ))?;
    for item in items.iter_mut().filter(|item| item["kind"] == "jam") {
        let jam = read
            .query_row([item["id"].as_i64()], |row| {
                Ok(Jam {
                    runner: row.get(0)?,
                    key: row.get(1)?,
                    task: row.get(2)?,
                    resource: row.get(3)?,
                    missing: row.get(4)?,
                    holders: serde_json::from_str(&row.get::<_, String>(5)?).unwrap_or_default(),
                    since: row.get(6)?,
                    agent: row.get(7)?,
                    title: row
                        .get::<_, Option<String>>(8)?
                        .or(row.get(9)?)
                        .filter(|title| !title.is_empty()),
                })
            })
            .optional()?;
        let Some(jam) = jam else { continue };
        let runner = jam.runner.clone().or_else(|| me.clone());
        let title = title(&jam, runner.as_deref(), now);
        let holders = listed(&jam.holders);
        let lines: Vec<String> = holders.iter().map(line).collect();
        item["what"] = json!(match lines.is_empty() {
            true => title.clone(),
            false => format!("{title}; held by {}", lines.join(", ")),
        });
        item["title"] = json!(title);
        item["head"] = json!({ "name": name(jam.key.as_deref(), Some(jam.task)), "key": jam.key, "title": jam.title });
        item["next"] = json!(next(&jam));
        item["holders"] = json!(holders);
        item["runner"] = json!(runner);
    }
    Ok(())
}

/// "The queue on desktop is full: ENG-12 has waited 51 min for 4.2 GB".
fn title(jam: &Jam, runner: Option<&str>, now: Timestamp) -> String {
    let queue = runner.map_or_else(
        || "The queue".to_owned(),
        |runner| format!("The queue on {runner}"),
    );
    let head = name(jam.key.as_deref(), Some(jam.task));
    let wants = match (jam.resource.as_str(), jam.missing.as_deref()) {
        ("memory", Some(missing)) => missing.to_owned(),
        ("disk", Some(missing)) => format!("{missing} of disk"),
        (crate::room::UNMEASURED, _) => "room".to_owned(),
        (resource, _) => resource.to_owned(),
    };
    let waited = crate::turn::span(&jam.since, now);
    format!("{queue} is full: {head} has waited {waited} for {wants}")
}

/// What happens next: the jam agent acts, or the head starts once a holder ends.
fn next(jam: &Jam) -> &'static str {
    if jam.agent {
        return "The jam agent is on it.";
    }
    let holds = |kind: &str| jam.holders.iter().any(|holder| holder["holds"] == kind);
    match (holds("run"), holds("grant")) {
        (true, true) => "It starts when a run or a grant ends.",
        (true, false) => "It starts when a run ends.",
        (false, true) => "It starts when a grant ends.",
        (false, false) => "It starts when room frees up.",
    }
}

/// A task as a sentence names it: its key without the scheme, else its number.
fn name(key: Option<&str>, task: Option<i64>) -> String {
    match (key.filter(|key| !key.is_empty()), task) {
        (Some(key), _) => crate::turn::label(key).to_owned(),
        (None, Some(task)) if task > 0 => format!("task {task}"),
        (None, _) => "a task".to_owned(),
    }
}

/// The holders largest first, each named by its task's key and title, with the plain runs that
/// promise less than `SMALL` folded into one `runs` entry when there are two or more.
fn listed(holders: &[Value]) -> Vec<Value> {
    let bytes = |holder: &Value| holder["bytes"].as_u64().unwrap_or_default();
    let small = |holder: &&Value| {
        holder["holds"] == "run"
            && bytes(holder) < SMALL
            && holder["is"].is_null()
            && holder["marked"] != true
    };
    let folded: Vec<&Value> = holders.iter().filter(small).collect();
    let fold = folded.len() >= 2;
    let mut listed: Vec<Value> = holders
        .iter()
        .filter(|holder| !fold || !small(holder))
        .map(|holder| {
            let task = holder["task"].as_i64();
            let name = match (holder["holds"].as_str(), task) {
                (Some("grant"), None) => "a person".to_owned(),
                _ => name(holder["key"].as_str(), task),
            };
            json!({
                "holds": holder["holds"], "name": name, "key": holder["key"],
                "title": holder["title"].as_str().filter(|title| !title.is_empty()),
                "bytes": bytes(holder), "memory": holder["memory"], "since": holder["since"],
                "is": holder["is"], "marked": holder["marked"] == true,
            })
        })
        .collect();
    if fold {
        let total: u64 = folded.iter().map(|holder| bytes(holder)).sum();
        listed.push(json!({
            "holds": "runs", "count": folded.len(), "bytes": total,
            "memory": format!("{:.1} GB", total as f64 / GB),
        }));
    }
    listed.sort_by_key(|holder| std::cmp::Reverse(bytes(holder)));
    listed
}

/// One listed holder in a line of text, such as `ENG-7 Fix the login: a 10.0 GB grant since 08:12`.
fn line(holder: &Value) -> String {
    let memory = holder["memory"].as_str().unwrap_or_default();
    if holder["holds"] == "runs" {
        return format!("{} runs promise {memory}", holder["count"]);
    }
    let since = holder["since"].as_str().unwrap_or_default();
    let since = since.get(11..16).unwrap_or(since);
    let name = holder["name"].as_str().unwrap_or_default();
    let name = match holder["title"].as_str() {
        Some(title) => format!("{name} {title}"),
        None => name.to_owned(),
    };
    let is = holder["is"]
        .as_str()
        .map(|is| format!(" ({is})"))
        .unwrap_or_default();
    let marked = match holder["marked"] == true {
        true => ", stops at its next turn end",
        false => "",
    };
    match holder["holds"].as_str() {
        Some("grant") => format!("{name}: a {memory} grant since {since}"),
        _ => format!("{name}{is}: a run that promises {memory} since {since}{marked}"),
    }
}
