//! Reports of ordered sections that a workflow writes for a person, such as Bonjour's, and the
//! picks a person makes on their rows.

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

mod abbot;
pub mod about;
pub mod anchors;
pub mod blocks;
pub mod changes;
pub mod comments;
pub mod due;
mod heads;
mod missing;
pub mod readers;
pub mod reads;
pub mod remote;
mod threads;

pub use heads::{Dated, Filter};
use readers::Reader;

/// A report a workflow writes for its task: ordered sections of rows. The latest one per task is
/// kept, with a revision that each write and each pick raises.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// The day the report is for, such as 2026-11-20.
    pub date: String,
    /// The RFC 3339 instant the report covers changes from.
    pub since: String,
    /// The line the report opens with.
    pub greeting: String,
    /// The report's title in a list, of at most 120 characters. The list falls back to `greeting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headline: Option<String>,
    /// One line that sums the report up, of at most 280 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// The sections, in the order a front end draws them.
    pub sections: Vec<Section>,
    /// Up to 10 links to what the report's agent made for a person to read, drawn under the
    /// header.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<crate::links::Link>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Section {
    /// Unique in the report.
    pub id: String,
    pub title: String,
    /// The number a front end shows beside the title, when it is not the number of rows.
    #[serde(default)]
    pub count: Option<u64>,
    /// What the section holds in place of rows. Without one it holds rows. With one, `rows` is
    /// empty in a write, and Priory fills it with rows that stand in for the block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<blocks::Kind>,
    #[serde(default)]
    pub rows: Vec<Row>,
    /// A stats section's numbers, at most 8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<Vec<blocks::Stat>>,
    /// A chart section's bars or line, at most 60 points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart: Option<blocks::Chart>,
    /// A table section's columns and cells: at most 12 columns and 2,000 cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<blocks::Table>,
    /// A prose section's Markdown, at most 20,000 characters, untrusted like all agent text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Row {
    #[serde(default)]
    pub id: Option<String>,
    /// An issue or pull request key, such as ENG-2409.
    #[serde(default)]
    pub key: Option<String>,
    pub text: String,
    /// A second line, such as 41 events since 18:00.
    #[serde(default)]
    pub meta: Option<String>,
    /// A task state for the row's tile.
    #[serde(default)]
    pub state: Option<String>,
    /// Who the row waits on, such as "on Sam".
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub time: Option<String>,
    #[serde(default)]
    pub pick: Option<Pick>,
    /// Empty in a write: Priory fills it with the row's comment threads, oldest first. Only a
    /// row with an `id` lists its threads here; the report's `comments` lists every part's.
    #[serde(default)]
    #[schemars(length(max = 0))]
    pub comments: Vec<Value>,
}

impl Row {
    /// Whether the row holds only `text`, as the rows that stand in for a block do.
    fn stands_in(&self) -> bool {
        let others = [
            &self.id,
            &self.key,
            &self.meta,
            &self.state,
            &self.owner,
            &self.time,
        ];
        others.iter().all(|other| other.is_none())
            && self.pick.is_none()
            && self.comments.is_empty()
    }

    /// A row with only `text`, as one that stands in for a block.
    fn stand_in(text: String) -> Row {
        Row {
            id: None,
            key: None,
            text,
            meta: None,
            state: None,
            owner: None,
            time: None,
            pick: None,
            comments: Vec::new(),
        }
    }
}

/// A choice a person makes with `priory report pick`.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pick {
    /// Unique in the report, such as 2026-11-20_sentry_eng-2409.
    pub id: String,
    pub options: Vec<String>,
    #[serde(default)]
    pub recommended: Option<String>,
    /// The person's choice. Only `priory report pick` sets it: a write keeps the stored one.
    #[serde(default)]
    pub chosen: Option<String>,
    /// What the workflow did with the choice.
    #[serde(default)]
    pub applied: Option<String>,
    /// Options that request a task instead of waking the report's task, by option.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requests: BTreeMap<String, priory_intake::request::Request>,
    /// Options that dismiss or snooze an ask instead of waking the report's task, by option.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub asks: BTreeMap<String, AskAct>,
}

/// What a pick's option does to an open ask, named by the id `priory asks` lists.
#[derive(Serialize, Deserialize, JsonSchema, Clone)]
#[serde(tag = "act", rename_all = "lowercase", deny_unknown_fields)]
pub enum AskAct {
    /// Closes the ask with no answer, as `priory dismiss` does.
    Dismiss { ask: String },
    /// Hides the ask from the desk until `until`, an RFC 3339 UTC time, as `priory snooze` does.
    Snooze { ask: String, until: String },
}

/// The report in `text`, or why its shape is refused.
pub fn parse(text: &str) -> Result<Report, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|error| format!("the report is refused: {error}"))?;
    checked(&value, &[])
}

/// The report in `value`, with its links' kinds, or why it is refused, as when a link holds one of
/// `secrets`.
pub fn checked(value: &Value, secrets: &[crate::evidence::Secret]) -> Result<Report, String> {
    let refused = |error: String| format!("the report is refused: {error}");
    let mut report: Report =
        serde_json::from_value(value.clone()).map_err(|error| refused(error.to_string()))?;
    check(&report).map_err(refused)?;
    report.links = crate::links::check(&value["links"], secrets).map_err(refused)?;
    Ok(report)
}

fn check(report: &Report) -> Result<(), String> {
    report
        .date
        .parse::<jiff::civil::Date>()
        .map_err(|error| format!("date {:?}: {error}", report.date))?;
    report
        .since
        .parse::<jiff::Timestamp>()
        .map_err(|error| format!("since {:?}: {error}", report.since))?;
    if let Some(headline) = &report.headline {
        blocks::most("headline", headline, 120)?;
    }
    if let Some(line) = &report.line {
        blocks::most("line", line, 280)?;
    }
    let (mut sections, mut picks) = (HashSet::new(), HashSet::new());
    for section in &report.sections {
        if !sections.insert(&section.id) {
            return Err(format!("two sections have the id {:?}", section.id));
        }
        blocks::check(section)?;
        for row in &section.rows {
            if !row.comments.is_empty() {
                return Err(format!(
                    "section {:?}: comments must be empty; Priory fills them with the row's threads",
                    section.id
                ));
            }
            let Some(pick) = &row.pick else { continue };
            if !picks.insert(&pick.id) {
                return Err(format!("two picks have the id {:?}", pick.id));
            }
            if pick.options.is_empty() {
                return Err(format!("pick {:?} has no options", pick.id));
            }
            if let Some(both) = pick
                .asks
                .keys()
                .find(|option| pick.requests.contains_key(*option))
            {
                return Err(format!(
                    "pick {:?}: {both:?} both requests a task and acts on an ask",
                    pick.id
                ));
            }
            let named = pick
                .recommended
                .iter()
                .chain(pick.requests.keys())
                .chain(pick.asks.keys());
            if let Some(stray) = named.into_iter().find(|name| !pick.options.contains(name)) {
                return Err(format!(
                    "pick {:?}: {stray:?} is not one of its options {:?}",
                    pick.id, pick.options
                ));
            }
        }
    }
    Ok(())
}

fn picks(report: &mut Report) -> impl Iterator<Item = &mut Pick> {
    report
        .sections
        .iter_mut()
        .flat_map(|section| section.rows.iter_mut())
        .filter_map(|row| row.pick.as_mut())
}

/// Stores `report` as `task`'s, keeping the choices already made on its picks and what the workflow
/// did with them when the write says nothing. The report's first write takes its writer and series
/// from `factory`, and later writes keep them.
pub fn put(
    db: &mut Connection,
    task: i64,
    mut report: Report,
    factory: Option<&priory_factory::factory::Factory>,
) -> Result<String, String> {
    let at = |error: rusqlite::Error| error.to_string();
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(at)?;
    let exists = tx
        .query_row("SELECT 1 FROM tasks WHERE id = ?1", [task], |_| Ok(()))
        .optional()
        .map_err(at)?;
    if exists.is_none() {
        return Err(format!("there is no task {task}"));
    }
    let stored: Option<String> = tx
        .query_row(
            "SELECT report FROM reports WHERE task = ?1",
            [task],
            |row| row.get(0),
        )
        .optional()
        .map_err(at)?;
    let mut chosen = HashMap::new();
    if let Some(mut old) = stored.and_then(|text| serde_json::from_str::<Report>(&text).ok()) {
        chosen.extend(
            picks(&mut old)
                .map(|pick| (pick.id.clone(), (pick.chosen.take(), pick.applied.take()))),
        );
    }
    for pick in picks(&mut report) {
        let (kept, applied) = chosen.remove(&pick.id).unwrap_or_default();
        pick.chosen = kept;
        // An applied choice stands, so a write that leaves `applied` empty keeps it.
        if pick.chosen.is_some() && pick.applied.is_none() {
            pick.applied = applied;
        }
        if let Some(kept) = pick
            .chosen
            .as_ref()
            .filter(|kept| !pick.options.contains(kept))
        {
            return Err(format!(
                "the report is refused: pick {:?} was chosen as {kept:?}, which its options drop",
                pick.id
            ));
        }
        let owner: Option<i64> = tx
            .query_row(
                "SELECT task FROM reports WHERE task != ?1 AND EXISTS (
                   SELECT 1 FROM json_each(report, '$.sections') AS section,
                     json_each(section.value, '$.rows') AS row
                   WHERE json_extract(row.value, '$.pick.id') = ?2)",
                params![task, pick.id],
                |row| row.get(0),
            )
            .optional()
            .map_err(at)?;
        if let Some(owner) = owner {
            return Err(format!(
                "the report is refused: task {owner}'s report already has the pick {:?}",
                pick.id
            ));
        }
    }
    for section in &mut report.sections {
        if section.kind.is_some() {
            section.rows = blocks::stand_ins(section);
        }
    }
    let text = serde_json::to_string(&report).expect("a report serializes");
    let revision: i64 = tx
        .query_row(
            "INSERT INTO reports (task, revision, report, put)
             VALUES (?1, 1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             ON CONFLICT (task) DO UPDATE SET revision = revision + 1, report = excluded.report,
               put = excluded.put
             RETURNING revision",
            params![task, text],
            |row| row.get(0),
        )
        .map_err(at)?;
    tx.execute(
        "INSERT OR REPLACE INTO report_writes (task, revision) VALUES (?1, ?2)",
        params![task, revision],
    )
    .map_err(at)?;
    heads::stamp(&tx, factory, task).map_err(at)?;
    tx.commit().map_err(at)?;
    Ok(format!("task {task}'s report is at revision {revision}"))
}

/// The report `task` names, or the one written last on any runner, with its task and revision;
/// none when there is none. `task` is a task number of this machine, or `<runner>:<number>` for a
/// report another runner posted.
/// It carries `older` and `newer`, its neighbours in its series, and `changes`, what is new and
/// gone since `older`.
pub fn show(db: &Connection, task: Option<&str>) -> rusqlite::Result<Option<Value>> {
    let shown = shown(db, task)?;
    shown
        .map(|report| changes::since(db, heads::neighbours(db, report)?))
        .transpose()
}

fn shown(db: &Connection, task: Option<&str>) -> rusqlite::Result<Option<Value>> {
    let Some(task) = task else {
        return match remote::newest(db)? {
            Some((runner, task)) => remote::show(db, &runner, task),
            None => show_local(db, None),
        };
    };
    if let Ok(task) = task.parse() {
        return show_local(db, Some(task));
    }
    match task
        .split_once(':')
        .map(|(runner, task)| (runner, task.parse()))
    {
        Some((runner, Ok(task))) => remote::show(db, runner, task),
        _ => Ok(None),
    }
}

/// `task`'s report of this machine, or the one it wrote last, with its task, revision and head.
pub(crate) fn show_local(db: &Connection, task: Option<i64>) -> rusqlite::Result<Option<Value>> {
    let found = db
        .query_row(
            "SELECT task, revision, report FROM reports WHERE ?1 IS NULL OR task = ?1
             ORDER BY put DESC, task DESC LIMIT 1",
            [task],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?;
    found
        .map(|(task, revision, text)| {
            let mut report: Value =
                serde_json::from_str(&text).expect("a report is stored as JSON");
            report["task"] = task.into();
            report["revision"] = revision.into();
            heads::headed(db, None, task, threads::threads(db, report)?)
        })
        .transpose()
}

/// Every task's report on any runner that `filter` keeps, newest first in the order `show` picks
/// the latest: its task, date, greeting, headline and line, when it was written, its writer,
/// series and counts.
/// Another runner's report has the task `<runner>:<number>`, and its `runner` and `key`.
pub fn list(db: &Connection, filter: &Filter) -> rusqlite::Result<Value> {
    heads::list(db, filter)
}

/// The list as `priory report list` and `/api/reports` serve it: `reports`, and with a series,
/// `missing`, the runs of the series that wrote no report.
pub fn listed(db: &Connection, filter: &Filter) -> rusqlite::Result<Value> {
    let reports = list(db, filter)?;
    Ok(match &filter.series {
        Some(series) => serde_json::json!({
            "reports": reports,
            "missing": missing::missing(db, series)?,
        }),
        None => reports,
    })
}

/// The report of `series` dated `date`, or its newest with none, as `show` serves it, with
/// `on_date`, how many reports of the series share its date. Else why there is none.
pub fn show_dated(
    db: &Connection,
    series: &str,
    date: Option<&str>,
) -> rusqlite::Result<Result<Value, Dated>> {
    let (task, on_date) = match heads::dated(db, series, date)? {
        Dated::Found { task, on_date } => (task, on_date),
        other => return Ok(Err(other)),
    };
    Ok(show(db, Some(&task))?
        .map(|mut report| {
            report["on_date"] = on_date.into();
            report
        })
        .ok_or(Dated::Empty))
}

/// The `report` tool: stores the report in `arguments` as the task's of the live run with harness
/// session `session`.
pub(crate) fn tool(
    db: &mut Connection,
    session: &str,
    arguments: &Value,
    secrets: &[crate::evidence::Secret],
    factory: &priory_factory::factory::Factory,
) -> Result<String, String> {
    checked(arguments, secrets).and_then(|report| {
        let task = db
            .query_row(
                "SELECT task FROM runs WHERE ended IS NULL AND session = ?1",
                [session],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("no live run has session {session}"))?;
        put(db, task, report, Some(factory))
    })
}

/// A person's choice on a pick, as `priory report pick` sends it on the socket.
#[derive(Serialize, Deserialize)]
pub struct Choice {
    pub pick: String,
    pub option: String,
    /// The report's revision the person saw.
    pub expected: i64,
    /// The report that holds the pick, as `report show` names its task: a number for this
    /// machine's, `RUNNER:TASK` for another runner's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
}

/// The task of this machine's report that `report` names, which a number names.
pub(crate) fn local_task(report: &Option<String>) -> Option<i64> {
    report.as_deref()?.parse().ok()
}

/// How long a task's agent waits after a pick for the next one, so a burst of picks wakes it once.
const PICKS: &str = "5 seconds";

/// Records a person's choice on the report that holds its pick, which one report at most holds. A
/// choice changes until the workflow applies it. An option with a request publishes it and fills
/// `applied`; any other tells the report's agent, as `priory say` does.
pub(crate) fn pick(
    db: &mut Connection,
    choice: &Choice,
    trace: &crate::trace::Trace,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let recorded = match pick_in(&tx, choice, trace)? {
        Ok(recorded) => recorded,
        Err(refused) => return Ok(Err(refused)),
    };
    tx.commit()?;
    Ok(
        match dispatch(db, trace.factory, Some(&choice.pick))?.pop() {
            None => Ok(recorded),
            Some(error) => Err(format!(
                "{recorded}, but {error}; the daemon publishes it again once the log takes it"
            )),
        },
    )
}

/// Records the choice in `tx` and returns the line that says so. A refusal may leave writes in
/// `tx`, which the caller rolls back.
pub(crate) fn pick_in(
    tx: &Transaction,
    choice: &Choice,
    trace: &crate::trace::Trace,
) -> rusqlite::Result<Result<String, String>> {
    let factory = trace.factory;
    let found = tx
        .query_row(
            "SELECT reports.task, reports.revision, reports.report, tasks.state,
               coalesce(report_writes.revision, reports.revision),
               json_extract(tasks.labels, '$.abbot')
             FROM reports JOIN tasks ON tasks.id = reports.task
             LEFT JOIN report_writes ON report_writes.task = reports.task
             WHERE EXISTS (SELECT 1 FROM json_each(reports.report, '$.sections') AS section,
               json_each(section.value, '$.rows') AS row
               WHERE json_extract(row.value, '$.pick.id') = ?1)
               AND (?2 IS NULL OR reports.task = ?2)
             LIMIT 1",
            params![choice.pick, local_task(&choice.report)],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            },
        )
        .optional()?;
    let Some((task, revision, text, state, written, owner)) = found else {
        return Ok(Err(format!("no report has the pick {}", choice.pick)));
    };
    let mut report: Report = serde_json::from_str(&text).expect("a stored report parses");
    let pick = picks(&mut report)
        .find(|pick| pick.id == choice.pick)
        .expect("the query found the pick");
    if let Some(refused) = refused(task, pick, revision, written, choice) {
        return Ok(Err(refused));
    }
    if let Some(act) = pick.asks.get(&choice.option).cloned() {
        let applied = match on_ask(tx, &act, trace)? {
            Ok(applied) => applied,
            Err(error) => return Ok(Err(format!("pick {}: {error}", pick.id))),
        };
        if let Some(before) = &pick.chosen {
            let text = format!(
                "The person changed their pick on {} in your report from {before} to {}: do not apply {before}. Priory applied {} and filled the pick's applied.",
                pick.id, choice.option, choice.option
            );
            if let Err(error) = crate::tools::say(tx, task, &text, &state, &factory.workflows)? {
                return Ok(Err(format!("pick {}: {error}", pick.id)));
            }
        }
        pick.applied = Some(applied);
    }
    match pick.requests.get(&choice.option) {
        _ if pick.asks.contains_key(&choice.option) => {}
        Some(request) => {
            if let Err(error) = abbot_label(request, owner.as_deref())
                .and_then(|()| priory_intake::request::check(factory, request))
            {
                return Ok(Err(format!("pick {}: {error}", pick.id)));
            }
            // The agent was told to apply the first choice, and may still be at it.
            if let Some(before) = &pick.chosen {
                let text = format!(
                    "The person changed their pick on {} in your report from {before} to {}: do not apply {before}. Priory requested {}'s task and filled the pick's applied.",
                    pick.id, choice.option, choice.option
                );
                if let Err(error) = crate::tools::say(tx, task, &text, &state, &factory.workflows)?
                {
                    return Ok(Err(format!("pick {}: {error}", pick.id)));
                }
            }
            tx.execute(
                "INSERT INTO dispatches (pick, request) VALUES (?1, ?2)",
                params![
                    pick.id,
                    serde_json::to_string(request).expect("a request serializes")
                ],
            )?;
            pick.applied = Some(format!("requested {}", request.summary()));
        }
        None => {
            let text = match &pick.chosen {
                Some(before) => format!(
                    "The person changed their pick on {} in your report from {before} to {}: apply {} instead, then write the report again with the pick's applied filled.",
                    pick.id, choice.option, choice.option
                ),
                None => format!(
                    "The person picked {} on {} in your report: apply it, then write the report again with the pick's applied filled.",
                    choice.option, pick.id
                ),
            };
            if let Err(error) = crate::tools::say(tx, task, &text, &state, &factory.workflows)? {
                return Ok(Err(format!("pick {}: {error}", pick.id)));
            }
        }
    }
    pick.chosen = Some(choice.option.clone());
    tx.execute(
        &format!(
            "INSERT OR REPLACE INTO pick_windows (task, until)
             VALUES (?1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+{PICKS}'))"
        ),
        [task],
    )?;
    tx.execute(
        "UPDATE reports SET revision = revision + 1, report = ?2 WHERE task = ?1",
        params![
            task,
            serde_json::to_string(&report).expect("a report serializes")
        ],
    )?;
    Ok(Ok(format!(
        "pick {} is {} at revision {}",
        choice.pick,
        choice.option,
        revision + 1
    )))
}

/// Why `choice` on `pick`, in task `task`'s report at `revision`, whose agent wrote it last at
/// `written`, is refused, if it is. A machine that mirrors another runner's report checks it so too.
pub(crate) fn refused(
    task: i64,
    pick: &Pick,
    revision: i64,
    written: i64,
    choice: &Choice,
) -> Option<String> {
    // Other picks raise the revision too, so a read stays good for an open pick until the agent
    // writes the report again.
    let read = if pick.chosen.is_some() {
        revision
    } else {
        written
    };
    if !(read..=revision).contains(&choice.expected) {
        return Some(format!(
            "task {task}'s report is at revision {revision}, not {}",
            choice.expected
        ));
    }
    // A choice stands once the workflow applied it; before that a person can change it.
    if let Some(chosen) = pick
        .chosen
        .as_ref()
        .filter(|chosen| pick.applied.is_some() || **chosen == choice.option)
    {
        return Some(format!("pick {} is already {chosen}", pick.id));
    }
    if !pick.options.contains(&choice.option) {
        return Some(format!(
            "pick {} takes one of: {}",
            pick.id,
            pick.options.join(", ")
        ));
    }
    None
}

/// Applies `act` to its ask in `tx`, and returns what goes in the pick's `applied`.
fn on_ask(
    tx: &rusqlite::Transaction,
    act: &AskAct,
    trace: &crate::trace::Trace,
) -> rusqlite::Result<Result<String, String>> {
    let (AskAct::Dismiss { ask } | AskAct::Snooze { ask, .. }) = act;
    let id = match crate::tools::ask_named(tx, ask) {
        Ok(id) => id,
        Err(_) => match ask.parse::<i64>() {
            Ok(id) => id,
            Err(_) => return Ok(Err(format!("there is no ask {ask}"))),
        },
    };
    Ok(match act {
        AskAct::Dismiss { .. } => {
            let dismiss = crate::tools::Dismiss {
                dismiss: id,
                revision: None,
            };
            crate::tools::dismiss_in_tx(tx, &dismiss, trace.factory, None)?
                .map(|_| "dismissed".to_owned())
        }
        AskAct::Snooze { until, .. } => {
            // A pick made after the report's time snoozes until the next 06:00 UTC instead.
            let until: String = tx.query_row(
                "SELECT CASE WHEN ?1 > strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
                   OR strftime('%Y-%m-%dT%H:%M:%SZ', ?1) IS NOT ?1 THEN ?1
                   ELSE strftime('%Y-%m-%dT06:00:00Z', 'now', '-6 hours', '+1 day') END",
                [until],
                |row| row.get(0),
            )?;
            let snooze = crate::snooze::Snooze {
                snooze: crate::snooze::Item {
                    kind: "ask".to_owned(),
                    id,
                },
                until: Some(until.clone()),
            };
            crate::snooze::snooze_in_tx(tx, &snooze, trace)?
                .map(|_| format!("snoozed until {until}"))
        }
    })
}

/// What a comment line does: a new thread on a row, a reply in a thread, or a thread's resolve or
/// reopen.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Remark {
    Comment,
    Reply,
    Resolve,
    Reopen,
}

/// A comment line, as `priory report comment|reply|resolve|reopen` sends it on the socket.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comment {
    pub comment: Remark,
    /// The row's id or key for a new thread on a row, else a comment's id. Empty with `anchor`.
    pub on: String,
    /// The part a new thread is on, when it is no row named by its id or key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<anchors::Anchor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The report's revision the person saw, when they send one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<i64>,
    /// The run session of the agent that sends it, from `PRIORY_SESSION`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The report that holds the row or comment, named as for a `Choice`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
}

/// Applies a comment line to the report that holds its row: the written last of those that have
/// a row with that id or key. `run` is the session of the run that sent it, which the daemon read
/// from its process, and None for a person. A run's comment or reply is stored as the agent's, and
/// only on its own task's report while it is live. A person's tells the report's agent, as
/// `priory say` does, and is refused when `say` would refuse it.
pub(crate) fn comment(
    db: &mut Connection,
    comment: &Comment,
    run: Option<&str>,
    factory: &priory_factory::factory::Factory,
) -> rusqlite::Result<Result<String, String>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let done = match comment_in(&tx, comment, run, factory)? {
        Ok(done) => done,
        Err(refused) => return Ok(Err(refused)),
    };
    tx.commit()?;
    Ok(Ok(done))
}

/// Applies a comment line in `tx` and returns the line that says so. A refusal may leave writes in
/// `tx`, which the caller rolls back.
pub(crate) fn comment_in(
    tx: &Transaction,
    comment: &Comment,
    run: Option<&str>,
    factory: &priory_factory::factory::Factory,
) -> rusqlite::Result<Result<String, String>> {
    // A row named in an anchor takes the row form, which finds it on any report.
    let named = comment.anchor.as_ref().and_then(anchors::Anchor::row_named);
    let on = named.unwrap_or(comment.on.as_str());
    let anchor = comment.anchor.as_ref().filter(|_| named.is_none());
    let found = match (comment.comment, anchor) {
        (Remark::Comment, None) => tx
            .query_row(
                // A row is named by its id, or by its key when it has an id to take comments.
                "SELECT reports.task, reports.revision, tasks.state, NULL, 0,
                   json_extract(row.value, '$.id')
                 FROM reports JOIN tasks ON tasks.id = reports.task,
                   json_each(reports.report, '$.sections') AS section,
                   json_each(section.value, '$.rows') AS row
                 WHERE json_extract(row.value, '$.id') IS NOT NULL
                   AND ?1 IN (json_extract(row.value, '$.id'), json_extract(row.value, '$.key'))
                   AND (?2 IS NULL OR reports.task = ?2)
                 ORDER BY json_extract(row.value, '$.id') = ?1 DESC, reports.put DESC,
                   reports.task DESC LIMIT 1",
                params![on, local_task(&comment.report)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
            )
            .optional()?
            .ok_or_else(|| format!("no report has the row {on}")),
        (Remark::Comment, Some(anchor)) => match local_task(&comment.report) {
            None => Err(format!(
                "a comment on {} names its report: send the report's task",
                anchor.kind.named()
            )),
            Some(task) => tx
                .query_row(
                    "SELECT reports.task, reports.revision, tasks.state, NULL, 0, ''
                     FROM reports JOIN tasks ON tasks.id = reports.task WHERE reports.task = ?1",
                    [task],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
                )
                .optional()?
                .ok_or_else(|| format!("task {task} has no report")),
        },
        _ => tx
            .query_row(
                "SELECT reports.task, reports.revision, tasks.state, root.id, root.resolved, root.row
                 FROM row_comments AS remark
                 JOIN row_comments AS root ON root.id = coalesce(remark.reply_to, remark.id)
                 JOIN reports ON reports.task = remark.task JOIN tasks ON tasks.id = remark.task
                 WHERE remark.id = ?1 AND (?2 IS NULL OR remark.task = ?2)",
                params![
                    comment.on.parse::<i64>().unwrap_or(-1),
                    local_task(&comment.report)
                ],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
            )
            .optional()?
            .ok_or_else(|| format!("there is no comment {}", comment.on)),
    };
    let (task, revision, state, root, resolved, row): (
        i64,
        i64,
        String,
        Option<i64>,
        bool,
        String,
    ) = match found {
        Ok(found) => found,
        Err(error) => return Ok(Err(error)),
    };
    if anchor.is_some() && comment.expected.is_none() {
        return Ok(Err(
            "a comment on a part needs the report's revision the person read".to_owned(),
        ));
    }
    if let Some(expected) = comment.expected.filter(|expected| *expected != revision) {
        return Ok(Err(format!(
            "task {task}'s report is at revision {revision}, not {expected}"
        )));
    }
    if let Some(session) = run
        && let Some(refused) = readers::run_refused(tx, factory, comment.comment, session, task)?
    {
        return Ok(Err(refused));
    }
    let reader = readers::local(tx, factory, task, &state)?;
    // Resolve and Reopen stay: they store the thread's state and wake nobody.
    if let (None, Reader::Nobody(why), Remark::Comment | Remark::Reply) =
        (run, &reader, comment.comment)
    {
        return Ok(Err(format!("comments are closed: {why}")));
    }
    let revised = revision + 1;
    let done = match (comment.comment, root) {
        (Remark::Resolve | Remark::Reopen, Some(root)) => {
            let resolve = comment.comment == Remark::Resolve;
            tx.execute(
                "UPDATE row_comments SET resolved = ?2 WHERE id = ?1",
                params![root, resolve],
            )?;
            let now = if resolve { "resolved" } else { "open" };
            let mut to = String::new();
            if let (Reader::Abbot(id), false) = (&reader, resolve) {
                let (kind, place, quote) = threads::part_of(tx, root, &row)?;
                let named = abbot::named(tx, task, &state)?;
                let line = threads::reopen_line(kind, &place, quote.as_deref(), root, &named);
                abbot::queue(tx, id, &line)?;
                to = format!(", for abbot {id}");
            }
            format!("thread {root} is {now} at revision {revised}{to}")
        }
        (Remark::Resolve | Remark::Reopen, None) => unreachable!("a new thread is a comment"),
        (_, root) => {
            let Some(text) = comment
                .text
                .as_deref()
                .filter(|text| !text.trim().is_empty())
            else {
                return Ok(Err("a comment needs a text".to_owned()));
            };
            if resolved {
                return Ok(Err(format!(
                    "thread {} is resolved: reopen it to reply",
                    root.unwrap_or_default()
                )));
            }
            let located = match root {
                None => {
                    let text: String = tx.query_row(
                        "SELECT report FROM reports WHERE task = ?1",
                        [task],
                        |found| found.get(0),
                    )?;
                    let located = match anchor {
                        None => Ok(anchors::row(
                            &serde_json::from_str(&text).unwrap_or_default(),
                            &row,
                        )),
                        Some(anchor) => serde_json::from_str::<Report>(&text)
                            .map_err(|error| format!("task {task}'s report: {error}"))
                            .and_then(|report| anchors::locate(&report, anchor)),
                    };
                    match located {
                        Ok(located) => Some(located),
                        Err(refused) => return Ok(Err(refused)),
                    }
                }
                Some(_) => None,
            };
            let agent = run.is_some();
            let id: i64 = tx.query_row(
                "INSERT INTO row_comments (task, row, reply_to, author, text)
                 VALUES (?1, ?2, ?3, ?4, ?5) RETURNING id",
                params![
                    task,
                    located
                        .as_ref()
                        .map_or(row.as_str(), |located| located.row()),
                    root,
                    if agent { "agent" } else { "person" },
                    text
                ],
                |row| row.get(0),
            )?;
            if let Some(located) = &located {
                threads::store(tx, id, located)?;
            }
            let thread = root.unwrap_or(id);
            let (kind, place, quote) = match &located {
                Some(located) => (located.kind, located.place(), Some(located.quote.clone())),
                None => threads::part_of(tx, thread, &row)?,
            };
            let mut to = String::new();
            if !agent {
                let wrote = match root {
                    None => "commented".to_owned(),
                    Some(root) => format!("replied in thread {root}"),
                };
                let quote = quote.as_deref();
                if let Reader::Abbot(abbot) = &reader {
                    let named = abbot::named(tx, task, &state)?;
                    let line =
                        threads::wake_line(&wrote, kind, &place, quote, (thread, &named), text);
                    if let Some(why) = abbot::refused(line.len()) {
                        return Ok(Err(format!("{place}: {why}")));
                    }
                    abbot::queue(tx, abbot, &line)?;
                    to = format!(", for abbot {abbot}");
                } else {
                    let yours = threads::Named::yours();
                    let line =
                        threads::wake_line(&wrote, kind, &place, quote, (thread, &yours), text);
                    if let Err(error) =
                        crate::tools::say(tx, task, &line, &state, &factory.workflows)?
                    {
                        return Ok(Err(format!("{place}: {error}")));
                    }
                }
            }
            match root {
                None => format!("comment {id} on {place} at revision {revised}{to}"),
                Some(root) => format!("reply {id} in thread {root} at revision {revised}{to}"),
            }
        }
    };
    tx.execute(
        "UPDATE reports SET revision = revision + 1 WHERE task = ?1",
        [task],
    )?;
    Ok(Ok(done))
}

/// Refuses a request whose `abbot` label is not `owner`, the abbot of the report's own task, so a
/// report puts tasks on its own abbot's page only.
fn abbot_label(
    request: &priory_intake::request::Request,
    owner: Option<&str>,
) -> Result<(), String> {
    let labels = priory_intake::request::labels(request.labels())?;
    let Some(asked) = labels.get(priory_factory::abbots::LABEL) else {
        return Ok(());
    };
    if Some(asked.as_str()) == owner {
        return Ok(());
    }
    let label = priory_factory::abbots::LABEL;
    Err(match owner {
        Some(owner) => format!(
            "its request sets {label}={asked}, but this report's task belongs to the abbot {owner}"
        ),
        None => {
            format!("its request sets {label}={asked}, but this report's task belongs to no abbot")
        }
    })
}

/// Publishes the pending dispatch of `only`, or every one and every queued message to an abbot,
/// under its pick's id or its key, so publishing one twice adds nothing. The daemon publishes those a crash or a failed publish left at its start and
/// after each good try on its log. Returns why each one that failed is not published.
pub(crate) fn dispatch(
    db: &Connection,
    factory: &priory_factory::factory::Factory,
    only: Option<&str>,
) -> rusqlite::Result<Vec<String>> {
    let pending = db
        .prepare(
            "SELECT pick, request FROM dispatches WHERE ?1 IS NULL OR pick = ?1 ORDER BY rowid",
        )?
        .query_map([only], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut failed = Vec::new();
    for (pick, text) in pending {
        let request: priory_intake::request::Request =
            serde_json::from_str(&text).expect("a stored request parses");
        match priory_intake::request::run(factory, &request, Some(&pick)) {
            Ok(()) => {
                db.execute("DELETE FROM dispatches WHERE pick = ?1", [&pick])?;
            }
            Err(error) => failed.push(format!("pick {pick}'s request is not published: {error}")),
        }
    }
    if only.is_none() {
        failed.extend(abbot::publish(db, factory)?);
    }
    Ok(failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const VALID: &str = r#"{"date":"2026-11-21","since":"2026-11-20T00:00:00Z","greeting":"hi","sections":[{"id":"s","title":"t","rows":[{"id":"r","text":"x","pick":{"id":"p","options":["a","b"],"recommended":"a"}}]}]}"#;

    #[test]
    fn the_valid_report_is_accepted() {
        assert!(parse(VALID).is_ok());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn text_of_any_shape_is_parsed_or_refused_without_panicking(
            text in prop_oneof![
                "\\PC{0,300}",
                (0..VALID.len(), "\\PC{0,20}").prop_map(|(at, junk)| {
                    let at = (0..=at).rev().find(|at| VALID.is_char_boundary(*at)).unwrap();
                    format!("{}{junk}{}", &VALID[..at], &VALID[at..])
                }),
                (0..VALID.len()).prop_map(|at| {
                    let at = (0..=at).rev().find(|at| VALID.is_char_boundary(*at)).unwrap();
                    VALID[..at].to_owned()
                }),
                (1..20_000usize).prop_map(|depth| "[".repeat(depth)),
                (1..20_000usize).prop_map(|depth| format!("{}1{}", "{\"a\":".repeat(depth), "}".repeat(depth))),
            ],
        ) {
            let _ = parse(&text);
        }
    }
}
