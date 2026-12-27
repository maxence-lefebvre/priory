//! The turn of each desk item.

use super::*;

/// The unread reports the desk lists: which is the newest of its source, its line, and how many
/// picks of its task's report wait.
#[derive(Default)]
pub(super) struct Reports {
    newest: BTreeSet<i64>,
    lines: BTreeMap<i64, String>,
    picks: BTreeMap<i64, i64>,
}

impl Reports {
    fn read<'v>(
        db: &Connection,
        items: impl Iterator<Item = &'v Value>,
    ) -> rusqlite::Result<Reports> {
        let mut reports = Reports::default();
        let seqs: Vec<i64> = items
            .filter(|item| item["kind"] == "report")
            .filter_map(|item| item["id"].as_i64())
            .collect();
        if seqs.is_empty() {
            return Ok(reports);
        }
        let seqs = json!(seqs).to_string();
        let mut statement = db.prepare_cached(
            "SELECT seq, subject || coalesce(':' || (data ->> '$.key'), ''),
               coalesce(data ->> '$.title', data ->> '$.line', data ->> '$.text', subject),
               data ->> '$.task'
             FROM inbox WHERE seq IN (SELECT value FROM json_each(?1)) ORDER BY time DESC, seq DESC",
        )?;
        let rows = statement.query_map([&seqs], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                row.get::<_, Option<i64>>(3)?,
            ))
        })?;
        let mut sources = BTreeSet::new();
        let mut tasks = BTreeSet::new();
        for row in rows {
            let (seq, source, line, task) = row?;
            if sources.insert(source) {
                reports.newest.insert(seq);
            }
            reports.lines.insert(seq, first_line(&line).to_owned());
            tasks.extend(task);
        }
        let tasks = json!(tasks.into_iter().collect::<Vec<_>>()).to_string();
        let mut statement = db.prepare_cached(
            "SELECT reports.task, count(*) FROM reports,
               json_each(reports.report, '$.sections') AS section,
               json_each(section.value, '$.rows') AS row
             WHERE reports.task IN (SELECT value FROM json_each(?1))
               AND json_type(row.value, '$.pick') = 'object'
               AND (row.value ->> '$.pick.chosen') IS NULL
             GROUP BY reports.task",
        )?;
        let rows = statement.query_map([&tasks], |row| Ok((row.get(0)?, row.get(1)?)))?;
        for row in rows {
            let (task, picks) = row?;
            reports.picks.insert(task, picks);
        }
        Ok(reports)
    }

    /// An unread report's turn: a person's for the newest of its source, nobody's for the older.
    fn turn(&self, item: &Value) -> Turn {
        let id = item["id"].as_i64();
        let line = id
            .and_then(|id| self.lines.get(&id))
            .map_or("a report", String::as_str);
        let picks = item["task"].as_i64().and_then(|task| self.picks.get(&task));
        let why = match picks {
            Some(1) => format!("{line}: 1 pick waits on you"),
            Some(picks) => format!("{line}: {picks} picks wait on you"),
            None => line.to_owned(),
        };
        let newest = id.is_some_and(|id| self.newest.contains(&id));
        let party = if newest { Party::You } else { Party::Nobody };
        Turn::new(party, item["since"].as_str(), &why, Source::Item, id)
    }
}

/// Gives each desk item of `lists` that has none its `turn`, reading the facts once for all.
pub fn attach_desk(db: &Connection, lists: &mut [&mut [Value]]) -> rusqlite::Result<()> {
    let ids: Vec<i64> = lists
        .iter()
        .flat_map(|items| items.iter().filter_map(|item| item["task"].as_i64()))
        .collect();
    let facts = Facts::read(db, &ids, now())?;
    let reports = Reports::read(db, lists.iter().flat_map(|items| items.iter()))?;
    let swept = swept(db)?;
    for item in lists.iter_mut().flat_map(|items| items.iter_mut()) {
        if item.get("turn").is_none() {
            item["turn"] =
                desk_turn(&facts, &reports, &swept, item).map_or_else(unruled, |turn| turn.json());
        }
    }
    Ok(())
}

/// The open stalls whose sweeper task is still active: the room's to clear. Any other stall, with
/// no sweeper or one that ended, waits on a person.
fn swept(db: &Connection) -> rusqlite::Result<BTreeSet<i64>> {
    db.prepare_cached(
        "SELECT stalls.id FROM stalls JOIN tasks ON tasks.id = stalls.sweeper
         WHERE stalls.ended IS NULL AND tasks.state NOT IN ('done', 'failed', 'dropped')",
    )?
    .query_map([], |row| row.get(0))?
    .collect()
}

pub(super) fn desk_turn(
    facts: &Facts,
    reports: &Reports,
    swept: &BTreeSet<i64>,
    item: &Value,
) -> Result<Turn, Unruled> {
    let kind = item["kind"].as_str().unwrap_or_default();
    let task = item["task"].as_i64();
    let since = item["since"].as_str();
    match (kind, task) {
        ("ask", Some(task)) => {
            return facts
                .task_ask(task, &item["id"])
                .ok_or_else(|| Unruled(format!("ask {} is not open", item["id"])));
        }
        ("ask", None) => {
            if let Some(turn) = facts.outside(&item["id"]) {
                return Ok(turn);
            }
            let runner = item["runner"].as_str().unwrap_or("another runner");
            // The question alone: `what` ends with the options, for the command line.
            let question = item["question"]
                .as_str()
                .or(item["what"].as_str())
                .unwrap_or_default();
            let party = if item["routed_to"].is_string() {
                Party::Agent
            } else {
                Party::You
            };
            let why = format!("on {runner}: {}", first_line(question));
            return Ok(Turn::new(party, since, &why, Source::Ask, None));
        }
        ("report", _) => return Ok(reports.turn(item)),
        ("stall", _) => {
            let party = match item["id"].as_i64().is_some_and(|id| swept.contains(&id)) {
                true => Party::Room,
                false => Party::You,
            };
            let why = item["what"].as_str().unwrap_or(kind);
            return Ok(Turn::new(
                party,
                since,
                why,
                Source::Item,
                item["id"].as_i64(),
            ));
        }
        (
            "blocked" | "failed" | "held" | "queue" | "batch" | "retired" | "worktree",
            Some(task),
        ) => {
            return facts.task(task);
        }
        ("queue", None) => {
            let what = item["what"].as_str().unwrap_or_default();
            let reason = what.split_once(": ").map_or(what, |(_, reason)| reason);
            let party = match what.starts_with("claimed by ") {
                true => Party::You,
                false => queue_party(reason).unwrap_or(Party::Room),
            };
            return Ok(Turn::new(party, since, what, Source::Claim, None));
        }
        _ => {}
    }
    let party = desk_party(kind).ok_or_else(|| Unruled(format!("no rule for desk kind {kind}")))?;
    let why = match kind {
        "todo" | "stall" | "jam" | "review" | "worktree" => item["what"].as_str(),
        _ => item["title"].as_str().or(item["what"].as_str()),
    };
    Ok(Turn::new(
        party,
        since,
        why.unwrap_or(kind),
        Source::Item,
        item["id"].as_i64(),
    ))
}
