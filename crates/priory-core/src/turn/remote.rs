//! The turn of each task row of a listing, another runner's included.

use super::*;

/// Gives each task row of `rows` its `turn`. A row of this runner's names its task in `field`;
/// another runner's row has a null one and its `runner`, `state` and `last_seen`, with `state`
/// taken as `state` when the row has none.
pub fn attach(
    db: &Connection,
    rows: &mut [Value],
    field: &str,
    state: Option<&str>,
) -> rusqlite::Result<()> {
    attach_lists(db, &mut [(rows, field, state)])
}

/// `attach` for a read with a time budget, as a search: a queued task with no reason says
/// `waits in the queue` instead of naming the task ahead, which would sort the whole queue.
pub fn attach_unplaced(db: &Connection, rows: &mut [Value], field: &str) -> rusqlite::Result<()> {
    let ids: Vec<i64> = rows.iter().filter_map(|row| row[field].as_i64()).collect();
    let facts = Facts::read_placed(db, &ids, now(), false)?;
    let mut leases = Leases::new(db, facts.now);
    for row in rows.iter_mut() {
        row["turn"] = match row[field].as_i64() {
            Some(id) => facts.task(id).map_or_else(unruled, |turn| turn.json()),
            None => remote(row, None, &mut leases)?.map_or_else(unruled, |turn| turn.json()),
        };
    }
    Ok(())
}

/// `attach` over several lists at once, as `/api/queue` has, reading the facts once for all.
pub fn attach_lists(
    db: &Connection,
    lists: &mut [(&mut [Value], &str, Option<&str>)],
) -> rusqlite::Result<()> {
    let ids: Vec<i64> = lists
        .iter()
        .flat_map(|(rows, field, _)| rows.iter().filter_map(|row| row[*field].as_i64()))
        .collect();
    let facts = Facts::read(db, &ids, now())?;
    let mut leases = Leases::new(db, facts.now);
    let others = |rows: &[Value], field: &str| {
        rows.iter()
            .any(|row| row[field].is_null() && row["runner"].is_string())
    };
    if lists.iter().any(|(rows, field, _)| others(rows, field)) {
        leases.read_asks()?;
    }
    for (rows, field, state) in lists.iter_mut() {
        for row in rows.iter_mut() {
            row["turn"] = match row[*field].as_i64() {
                Some(id) => facts.task(id).map_or_else(unruled, |turn| turn.json()),
                None => remote(row, *state, &mut leases)?.map_or_else(unruled, |turn| turn.json()),
            };
        }
    }
    Ok(())
}

/// Which runners' leases lapsed, read once per runner, and the other runners' open asks by
/// runner and key, read once per listing.
pub(super) struct Leases<'d> {
    db: &'d Connection,
    now: Timestamp,
    lost: BTreeMap<String, bool>,
    asks: BTreeMap<(String, String), Vec<Value>>,
}

impl<'d> Leases<'d> {
    pub(super) fn new(db: &'d Connection, now: Timestamp) -> Self {
        Leases {
            db,
            now,
            lost: BTreeMap::new(),
            asks: BTreeMap::new(),
        }
    }

    pub(super) fn read_asks(&mut self) -> rusqlite::Result<()> {
        let mut statement = self.db.prepare_cached(
            "SELECT runner, data ->> '$.key', data ->> '$.question', data ->> '$.routed_to',
               data ->> '$.since'
             FROM remote_asks WHERE data ->> '$.state' = 'open' ORDER BY runner, ask",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                json!({ "question": row.get::<_, Option<String>>(2)?,
                        "routed_to": row.get::<_, Option<String>>(3)?,
                        "since": row.get::<_, Option<String>>(4)? }),
            ))
        })?;
        for row in rows {
            let (runner, key, ask) = row?;
            if let Some(key) = key {
                self.asks.entry((runner, key)).or_default().push(ask);
            }
        }
        Ok(())
    }

    fn lost(&mut self, runner: &str) -> rusqlite::Result<bool> {
        if let Some(lost) = self.lost.get(runner) {
            return Ok(*lost);
        }
        let lost = crate::runners::lost(self.db, runner, self.now)?;
        self.lost.insert(runner.to_owned(), lost);
        Ok(lost)
    }
}

/// The turn of another runner's task, of a request no runner accepts yet, or of a person's claim.
pub(super) fn remote(
    row: &Value,
    assumed: Option<&str>,
    leases: &mut Leases,
) -> rusqlite::Result<Result<Turn, Unruled>> {
    let since = row["since"].as_str().or(row["started"].as_str());
    let state = row["state"].as_str().or(assumed);
    let Some(runner) = row["runner"].as_str() else {
        if state == Some("claimed") {
            let why = row["reason"].as_str().unwrap_or("a person claimed it");
            return Ok(Ok(Turn::new(Party::You, since, why, Source::Claim, None)));
        }
        let why = row["reason"]
            .as_str()
            .unwrap_or("waits for a runner to claim it");
        let party = queue_party(why).unwrap_or(Party::Room);
        return Ok(Ok(Turn::new(party, since, why, Source::Claim, None)));
    };
    let ended = matches!(state, Some("done" | "dropped"));
    if !ended && leases.lost(runner)? {
        let seen = row["last_seen"].as_str();
        let ago = seen.map_or_else(|| "long".to_owned(), |seen| span(seen, leases.now));
        let why = format!("{runner} was last seen {ago} ago; it may still run this task");
        return Ok(Ok(Turn::new(Party::You, seen, &why, Source::Lease, None)));
    }
    let key = (
        runner.to_owned(),
        row["key"].as_str().unwrap_or_default().to_owned(),
    );
    let asks = leases.asks.get(&key).filter(|_| !ended);
    if let Some(ask) = asks.and_then(|asks| asks.first()) {
        let question = first_line(ask["question"].as_str().unwrap_or_default());
        let (party, why) = match ask["routed_to"].as_str() {
            Some(lead) => (
                Party::Agent,
                format!("with lead {lead} on {runner}: {question}"),
            ),
            None => (Party::You, format!("on {runner}: {question}")),
        };
        return Ok(Ok(Turn::new(
            party,
            ask["since"].as_str(),
            &why,
            Source::Ask,
            None,
        )));
    }
    let party = match state {
        None | Some("queued" | "ready") => Party::Room,
        Some("running") => Party::Agent,
        Some("asleep") => Party::World,
        Some("held") => {
            let conditions = row["conditions"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let person =
                conditions.is_empty() || conditions.iter().any(|it| it["kind"] == "person");
            if person { Party::You } else { Party::World }
        }
        Some("blocked" | "failed") => Party::You,
        Some("done" | "dropped") => Party::Nobody,
        Some(state) => {
            return Ok(Err(Unruled(format!(
                "task on {runner} is in state {state}"
            ))));
        }
    };
    let why = match (state, row["reason"].as_str()) {
        (Some("held"), Some(reason)) => format!("{reason} on {runner}"),
        (Some(state), _) => format!("{state} on {runner}"),
        (None, _) => format!("claimed by {runner}"),
    };
    Ok(Ok(Turn::new(party, since, &why, Source::Claim, None)))
}
