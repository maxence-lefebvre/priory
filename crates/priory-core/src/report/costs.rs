//! Whose costs `priory costs` counts: each runner of the factory, how late its costs may be, the
//! days they have not reached this machine, and the titles a day landed.

use crate::merge_lines::{first_close, first_remote_merge, owned_close};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The most titles a day lists of what it landed, and the most tasks a split by task lists.
pub(super) const LANDED: usize = 3;
pub(super) const COSTLIEST: usize = 20;

/// The most characters of a title the server sends.
const TITLE: usize = 120;

/// The newest cost a runner sent this machine. The type is a literal, so `inbox_costs_by_runner`
/// serves it.
pub(crate) const LAST_SENT: &str = "SELECT max(json_extract(data, '$.time')) FROM inbox
     WHERE type = 'priory.step.cost' AND json_extract(data, '$.runner') = ?1";

/// Each of `runners` with `last_seen`, when its lease was last renewed, and `last_cost`, the time
/// of its newest cost this machine holds, or null.
pub(super) fn runners(db: &Connection, runners: &[String]) -> rusqlite::Result<Vec<Value>> {
    let me = crate::runners::me(db)?;
    runners
        .iter()
        .map(|runner| {
            let sent: Option<String> = db.query_row(LAST_SENT, [runner], |row| row.get(0))?;
            let own = match me.as_deref() == Some(runner.as_str()) {
                true => own(db)?,
                false => None,
            };
            Ok(json!({
                "runner": runner,
                "last_seen": crate::runners::last_seen(db, runner)?,
                "last_cost": sent.max(own),
            }))
        })
        .collect()
}

/// The time of this runner's newest priced record.
fn own(db: &Connection) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT time FROM trace
         WHERE type IN ('factory.handler.called', 'factory.summarizer.called',
             'factory.guide.called', 'factory.debate.turn_ended', 'factory.subagent.called')
           OR (type = 'factory.step.ended'
           AND json_extract(event, '$.data.decider') = 'model'
           AND json_extract(event, '$.data.debate') IS NULL)
         ORDER BY seq DESC LIMIT 1",
        [],
        |row| row.get(0),
    )
    .optional()
}

/// Each local day from `first` to `until`'s whose costs some of `runners` have not sent here: a
/// runner that is away, on each day after the day of its `last_cost`, or every day with none. This
/// machine's own runner, and one whose lease holds, are never missing. Only `machine` counts when
/// given.
pub(super) fn missing(
    db: &Connection,
    runners: &[Value],
    machine: Option<&str>,
    first: &str,
    until: &str,
) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let me = crate::runners::me(db).map_err(|error| error.to_string())?;
    let mut missing: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for runner in runners {
        let name = runner["runner"].as_str().unwrap_or_default();
        if machine.is_some_and(|machine| machine != name) || me.as_deref() == Some(name) {
            continue;
        }
        if crate::runners::away(db, name)?.is_none() {
            continue;
        }
        let mut days = db
            .prepare(
                "WITH RECURSIVE day (day) AS (
                   SELECT max(date(?1, 'localtime'), coalesce(date(?2, 'localtime', '+1 day'), ''))
                   UNION ALL SELECT date(day, '+1 day') FROM day WHERE day < date(?3, 'localtime'))
                 SELECT day FROM day WHERE day <= date(?3, 'localtime')",
            )
            .map_err(|error| error.to_string())?;
        let days = days
            .query_map(params![first, runner["last_cost"].as_str(), until], |row| {
                row.get::<_, String>(0)
            })
            .and_then(Iterator::collect::<rusqlite::Result<Vec<_>>>)
            .map_err(|error| error.to_string())?;
        for day in days {
            missing.entry(day).or_default().insert(name.to_owned());
        }
    }
    Ok(missing)
}

/// A merge of the windows: its time and local day, the runner whose task merged it, its title, and its lines
/// added and deleted, or none when unknown.
pub(super) struct Landed {
    pub(super) time: String,
    pub(super) day: String,
    pub(super) runner: Option<String>,
    pub(super) pull_request: String,
    pub(super) title: Option<String>,
    pub(super) lines: Option<(i64, i64)>,
}

/// Each pull request whose first merged close falls from `from` to `until`, oldest first, as
/// `merges` counts it: this machine's owned closes, under its runner `me`, and other runners'.
pub(super) fn landed(
    db: &Connection,
    me: Option<&str>,
    from: &str,
    until: &str,
) -> rusqlite::Result<Vec<Landed>> {
    db.prepare(&landing())?
        .query_map(params![from, until, me], |row| {
            let added: Option<i64> = row.get(4)?;
            let deleted: Option<i64> = row.get(5)?;
            Ok(Landed {
                time: row.get(0)?,
                day: row.get(6)?,
                runner: row.get(1)?,
                pull_request: row.get(2)?,
                title: row.get::<_, Option<String>>(3)?.map(|title| cut(&title)),
                lines: added.map(|added| (added, deleted.unwrap_or(0))),
            })
        })?
        .collect()
}

/// The query `landed` runs, from `?1` to `?2`, under runner `?3`.
pub(crate) fn landing() -> String {
    let at = "'%Y-%m-%dT%H:%M:%fZ'";
    format!(
        "SELECT merged.time, merged.runner, merged.subject, merged.title, merge_lines.added,
           merge_lines.deleted, date(merged.time, 'localtime')
         FROM (SELECT strftime({at}, inbox.time) AS time, ?3 AS runner, inbox.subject AS subject,
             {title} AS title
           FROM inbox WHERE julianday(inbox.time) >= julianday(?1)
             AND julianday(inbox.time) < julianday(?2) AND {owned} AND {first}
           UNION ALL SELECT strftime({at}, time), runner, pull_request, {remote_title}
           FROM remote_merges WHERE julianday(time) >= julianday(?1)
             AND julianday(time) < julianday(?2) AND {first_remote}) AS merged
         LEFT JOIN merge_lines ON merge_lines.pull_request = merged.subject
         ORDER BY merged.time, merged.subject",
        title = crate::history::merge_title(),
        owned = owned_close("inbox"),
        first = first_close("inbox"),
        remote_title = crate::history::remote_merge_title(),
        first_remote = first_remote_merge("remote_merges"),
    )
}

/// The title of the task keyed `key`: this machine's, else the request another runner claimed.
pub(super) fn task_title(db: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    let own: Option<String> = db
        .query_row(
            &format!(
                "SELECT {title} FROM tasks WHERE key = ?1 ORDER BY id DESC LIMIT 1",
                title = crate::listing::TITLE
            ),
            [key],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let title = match own {
        Some(title) => Some(title),
        None => db
            .query_row(
                &format!(
                    "SELECT {title} FROM claims LEFT JOIN inbox AS request
                       ON request.id = claims.request
                     WHERE claims.key = ?1",
                    title = crate::runners::request_title("request")
                ),
                [key],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten(),
    };
    Ok(title
        .map(|title| cut(&title))
        .filter(|title| !title.is_empty()))
}

/// Agent or issue text as a title: its first line, without control characters, at most `TITLE`
/// characters.
fn cut(text: &str) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    line.chars()
        .filter(|char| !char.is_control())
        .take(TITLE)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_keeps_its_first_line_without_control_characters_up_to_120_characters() {
        assert_eq!(
            cut("\n  Fix the\u{1b}[31m bill\r\nsecond line"),
            "Fix the[31m bill"
        );
        assert_eq!(cut(&"é".repeat(200)).chars().count(), 120);
    }
}
