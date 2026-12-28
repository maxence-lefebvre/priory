//! What was done for a person since a time, newest first, one page at a time: answers that a
//! person, autopilot, auto-answer or a lead gave, Seen presses, merges, failures, reports and
//! journal entries.

use crate::merge_lines::{first_close, first_remote_merge, owned_close};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// The kinds of item, in the order a tie on `at` lists them, last first.
pub const KINDS: [&str; 9] = [
    "answer",
    "auto",
    "autopilot",
    "failed",
    "journal",
    "lead",
    "merge",
    "report",
    "seen",
];

const LIMIT: usize = 50;
/// The most failures the first page lists: past it, `failed` still counts them all.
const FAILURES: usize = 100;
const MOST: usize = 200;
/// The cursor of the first page: later than any item.
const TOP: &str = "9999-12-31T23:59:59.999Z";
/// An item's time, as every kind formats it, so times compare as text.
const AT: &str = "'%Y-%m-%dT%H:%M:%fZ'";

/// Where a page stops: the newest-first position of its last item, by `at`, then `kind`, then
/// `order`, each descending.
#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    at: String,
    kind: String,
    order: String,
}

impl Cursor {
    fn parse(text: &str) -> Option<Cursor> {
        let mut parts = text.splitn(3, '|');
        let (at, kind, order) = (parts.next()?, parts.next()?, parts.next()?);
        (KINDS.contains(&kind) && !order.is_empty()).then_some(())?;
        Some(Cursor {
            at: time(at)?,
            kind: kind.to_owned(),
            order: order.to_owned(),
        })
    }

    fn text(&self) -> String {
        format!("{}|{}|{}", self.at, self.kind, self.order)
    }
}

/// What a request asks for: the time the history starts at, the page's cursor and its length.
#[derive(Debug, PartialEq)]
pub struct Asked {
    since: Option<String>,
    before: Option<Cursor>,
    limit: usize,
}

impl Asked {
    /// Reads `since=TIME`, `before=CURSOR` and `limit=N`, each optional and percent-encoded.
    pub fn of(query: &str) -> Result<Asked, String> {
        let mut asked = Asked {
            since: None,
            before: None,
            limit: LIMIT,
        };
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = crate::serve::decode(value)
                .ok_or_else(|| format!("{name} is not percent-encoded UTF-8"))?;
            match name {
                "since" => {
                    asked.since =
                        Some(time(&value).ok_or("since is a time such as 2026-12-24T18:00:00Z")?);
                }
                "before" => {
                    asked.before =
                        Some(Cursor::parse(&value).ok_or("before is the `next` of a page")?);
                }
                "limit" => {
                    asked.limit = value
                        .parse()
                        .ok()
                        .filter(|limit| (1..=MOST).contains(limit))
                        .ok_or(format!("limit is a whole number from 1 to {MOST}"))?;
                }
                _ => return Err("history takes since=TIME, before=CURSOR and limit=N".to_owned()),
            }
        }
        Ok(asked)
    }
}

/// `time` as every item's `at` is written, or none when it is no RFC 3339 time.
fn time(time: &str) -> Option<String> {
    let at: jiff::Timestamp = time.parse().ok()?;
    Some(at.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}

/// Whether the row whose time, kind and order are these SQL expressions comes after the cursor
/// `?2`, `?3`, `?4` in the newest-first order.
fn after(at: &str, kind: &str, order: &str) -> String {
    format!("({at} < ?2 OR ({at} = ?2 AND ({kind} < ?3 OR ({kind} = ?3 AND {order} < ?4))))")
}

/// The range's failures, newest first, at most [`FAILURES`], each as JSON. A task that failed,
/// was revived and failed again is one item, at its last failure. `state` is the task's state
/// now: its reason is the line only while it is still failed, since a later one names something
/// else, so a failure that is over says "failed, now done".
fn failures() -> String {
    format!(
        "SELECT json_object('kind', 'failed', 'at', at, 'task', task, 'key', tasks.key,
           'state', tasks.state,
           'line', CASE WHEN tasks.state = 'failed' THEN coalesce(tasks.reason, 'failed')
             ELSE 'failed, now ' || coalesce(tasks.state, 'gone') END,
           'times', times)
         FROM (SELECT strftime({AT}, max(julianday(ended))) AS at, task, count(*) AS times
           FROM task_ends WHERE state = 'failed' AND julianday(ended) >= julianday(?1)
           GROUP BY task)
         LEFT JOIN tasks ON tasks.id = task
         ORDER BY at DESC, task DESC LIMIT {FAILURES}"
    )
}

/// The task of this machine that owns the merged close `inbox`.
const MERGE_OWNER: &str = "(SELECT min(owns.task) FROM owns WHERE owns.resource IN
      ('github:' || inbox.subject, 'github:' || json_extract(inbox.data, '$.repo') || '@'
        || json_extract(inbox.data, '$.head_branch')))";

/// A merged close's title over `inbox`: its close event's, else its owner task's as the lists name
/// it, so a row says what landed.
pub(crate) fn merge_title() -> String {
    format!(
        "coalesce(nullif(json_extract(inbox.data, '$.title'), ''),
           (SELECT nullif({title}, '') FROM tasks WHERE tasks.id = {MERGE_OWNER}))",
        title = crate::listing::TITLE.trim_end_matches(" AS title")
    )
}

/// The title of another runner's merge over `remote_merges`, which has no close event here: its
/// claimed request's.
pub(crate) fn remote_merge_title() -> String {
    format!(
        "(SELECT {title} FROM claims LEFT JOIN inbox AS request ON request.id = claims.request
          WHERE claims.key = remote_merges.key AND claims.runner = remote_merges.runner)",
        title = crate::runners::request_title("request")
    )
}

/// Why the answer of `asks` cannot be overturned, as `priory overturn` refuses it, or null when it
/// can: only an auto answer of a task that still runs, once.
const OVERTURN_REFUSAL: &str = "CASE
      WHEN asks.withdrawn IS NOT NULL THEN 'ask ' || asks.id || ' was withdrawn'
      WHEN asks.answered_by IS NOT 'auto' THEN 'ask ' || asks.id || ' was answered by '
        || coalesce(asks.answered_by, 'a person') || ', not auto: only an auto answer can be overturned'
      WHEN asks.task IS NULL THEN 'ask ' || asks.id || ' belongs to no task'
      WHEN EXISTS (SELECT 1 FROM trace WHERE type = 'factory.ask.overturned'
        AND json_extract(event, '$.data.ask') = CAST(asks.id AS TEXT))
        THEN 'ask ' || asks.id || ' is already overturned'
      WHEN tasks.state IN ('failed', 'dropped') THEN 'task ' || asks.task || ' is ' || tasks.state
    END";

/// One query per source, each giving `at`, `kind`, `ord` and the item as JSON for the items from
/// `?1` on that come after the cursor, newest first, at most `?5`. The two that read `inbox` walk
/// `inbox_by_day` down from the cursor, so a page stops as soon as it is full.
fn statements() -> [String; 6] {
    let merge_owner = MERGE_OWNER;
    let report_line =
        "subject || ': ' || CASE WHEN subject = 'notify' AND data ->> '$.text' IS NOT NULL
      THEN coalesce('task ' || (data ->> '$.key') || ' on ' || (data ->> '$.runner') || ': ', '')
        || (data ->> '$.title') || ': '
        || replace(replace(data ->> '$.text', char(13), ' '), char(10), ' ')
      ELSE json_extract(data, '$.line') END";
    let merge_title = merge_title();
    let remote_title = remote_merge_title();
    let inbox_at = format!("strftime({AT}, inbox.time)");
    let inbox_order = "printf('%020d', inbox.seq)";
    [
        format!(
            "SELECT {inbox_at}, 'merge', {inbox_order}, json_object('kind', 'merge',
               'at', {inbox_at}, 'task', {merge_owner},
               'key', (SELECT key FROM tasks WHERE id = {merge_owner}),
               'line', inbox.subject || ' merged' || coalesce(': ' || {merge_title}, ''),
               'title', {merge_title}, 'pull_request', inbox.subject, 'runner', NULL)
             FROM inbox
             WHERE julianday(inbox.time) >= julianday(?1) AND julianday(inbox.time) <= julianday(?2)
               AND {owned} AND {first} AND {after}
             ORDER BY julianday(inbox.time) DESC, inbox.seq DESC LIMIT ?5",
            owned = owned_close("inbox"),
            first = first_close("inbox"),
            after = after(&inbox_at, "'merge'", inbox_order),
        ),
        format!(
            "SELECT at, 'merge', ord, json_object('kind', 'merge', 'at', at, 'task', NULL,
               'key', key, 'line', pull_request || ' merged' || coalesce(': ' || title, ''),
               'title', title, 'pull_request', pull_request, 'runner', runner)
             FROM (SELECT strftime({AT}, time) AS at, 'r' || pull_request AS ord, pull_request,
                 key, runner, {remote_title} AS title FROM remote_merges
               WHERE julianday(time) >= julianday(?1) AND {first})
             WHERE {after} ORDER BY at DESC, ord DESC LIMIT ?5",
            first = first_remote_merge("remote_merges"),
            after = after("at", "'merge'", "ord"),
        ),
        format!(
            "SELECT {inbox_at}, 'report', {inbox_order}, json_object('kind', 'report',
               'at', {inbox_at}, 'task', json_extract(data, '$.task'), 'key', data ->> '$.key',
               'line', {report_line}, 'report', inbox.seq,
               'read', CASE WHEN read IS NULL THEN json('false') ELSE json('true') END)
             FROM inbox
             WHERE julianday(inbox.time) >= julianday(?1) AND julianday(inbox.time) <= julianday(?2)
               AND type = 'priory.report' AND {after}
             ORDER BY julianday(inbox.time) DESC, inbox.seq DESC LIMIT ?5",
            after = after(&inbox_at, "'report'", inbox_order),
        ),
        format!(
            "SELECT at, kind, ord, json_object('kind', kind, 'at', at, 'task', task, 'key', key,
               'line', line, 'ask', ask, 'answer', answer, 'by', by, 'why', why,
               'person', NULL, 'overturn_refusal', overturn_refusal)
             FROM (SELECT strftime({AT}, asks.answered) AS at,
                 CASE WHEN asks.answered_by IN ('autopilot', 'auto') THEN asks.answered_by
                   WHEN asks.answered_by LIKE 'agent:%' THEN 'lead' ELSE 'answer' END AS kind,
                 {overturn} AS overturn_refusal,
                 printf('%020d', asks.id) AS ord, asks.id AS ask, asks.task, tasks.key,
                 coalesce(asks.title, asks.question) AS line, asks.answer, asks.answered_by AS by,
                 (SELECT why FROM autopilot_asks WHERE autopilot_asks.ask = asks.id
                   AND verdict = 'answered' ORDER BY window DESC LIMIT 1) AS why
               FROM asks LEFT JOIN tasks ON tasks.id = asks.task
               WHERE asks.answer IS NOT NULL AND asks.answered IS NOT NULL
                 AND julianday(asks.answered) >= julianday(?1))
             WHERE {after} ORDER BY at DESC, kind DESC, ord DESC LIMIT ?5",
            overturn = OVERTURN_REFUSAL,
            after = after("at", "kind", "ord"),
        ),
        format!(
            "SELECT at, 'seen', ord, json_object('kind', 'seen', 'at', at,
               'task', CAST(event ->> '$.data.task' AS INTEGER), 'key', event ->> '$.data.key',
               'line', (event ->> '$.data.item.kind') || ' ' || (event ->> '$.data.item.id'),
               'item', event -> '$.data.item', 'priority', event ->> '$.data.priority',
               'person', event ->> '$.data.by')
             FROM (SELECT strftime({AT}, time) AS at, printf('%020d', seq) AS ord, event
               FROM trace WHERE type = 'factory.desk.acknowledged' AND time >= ?1)
             WHERE {after} ORDER BY at DESC, ord DESC LIMIT ?5",
            after = after("at", "'seen'", "ord"),
        ),
        format!(
            "SELECT at, 'journal', ord, json_object('kind', 'journal', 'at', at, 'task', NULL,
               'key', task, 'line', entry_kind, 'body', body, 'trigger', trigger, 'entry', id)
             FROM (SELECT strftime({AT}, at / 1000.0, 'unixepoch') AS at, id AS ord, id, task,
                 trigger, kind AS entry_kind, body
               FROM journal_entries WHERE julianday(at / 1000.0, 'unixepoch') >= julianday(?1))
             WHERE {after} ORDER BY at DESC, ord DESC LIMIT ?5",
            after = after("at", "'journal'", "ord"),
        ),
    ]
}

/// The page `asked` names, read at `now`, with what the factory spent since its start and its
/// caps. With no `since`, it starts at the `me` line, the end of the visit before this one, or a
/// day before `now` with none. It reads the line and never moves it: `priory seen` and
/// `POST /api/seen` do. Failures are never paged: the first page lists the range's newest
/// [`FAILURES`] and `failed` counts them all, so none hides past a page.
pub fn page(
    db: &Connection,
    book: &crate::spend::Book,
    asked: &Asked,
    now: jiff::Timestamp,
) -> rusqlite::Result<Value> {
    let visit: Option<String> = db
        .query_row(
            "SELECT seen FROM visits WHERE person = ?1",
            [crate::listing::ME],
            |row| row.get(0),
        )
        .optional()?;
    // Null until the person's second visit.
    let line: Option<String> = db
        .query_row(
            "SELECT line FROM visit_lines WHERE person = ?1",
            [crate::listing::ME],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let day_ago = now - jiff::SignedDuration::from_hours(24);
    let since = asked
        .since
        .clone()
        .or_else(|| line.as_deref().and_then(time))
        .unwrap_or_else(|| day_ago.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string());
    let (at, kind, order) = match &asked.before {
        Some(cursor) => (
            cursor.at.as_str(),
            cursor.kind.as_str(),
            cursor.order.as_str(),
        ),
        None => (TOP, "", ""),
    };
    let mut rows = Vec::new();
    for statement in statements() {
        let mut statement = db.prepare_cached(&statement)?;
        let found = statement.query_map(
            params![since, at, kind, order, asked.limit as i64 + 1],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )?;
        rows.extend(found.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    rows.sort_by(|a, b| (&b.0, &b.1, &b.2).cmp(&(&a.0, &a.1, &a.2)));
    let more = rows.len() > asked.limit;
    rows.truncate(asked.limit);
    let next = rows.last().filter(|_| more).map(|(at, kind, order, _)| {
        Cursor {
            at: at.clone(),
            kind: kind.clone(),
            order: order.clone(),
        }
        .text()
    });
    let items: Vec<Value> = rows
        .into_iter()
        .map(|(.., item)| {
            let mut item: Value = serde_json::from_str(&item).unwrap_or(Value::Null);
            if let Some(Value::String(body)) =
                item.as_object_mut().and_then(|item| item.remove("body"))
            {
                let body = serde_json::from_str(&body).unwrap_or(Value::String(body));
                let summary = crate::journals::summary(&body);
                item["line"] = json!(format!(
                    "{}: {summary}",
                    item["line"].as_str().unwrap_or_default()
                ));
            }
            item
        })
        .collect();
    let first = asked.before.is_none();
    let failures: Vec<Value> = match first {
        true => db
            .prepare_cached(&failures())?
            .query_map([&since], |row| row.get::<_, String>(0))?
            .map(|item| item.map(|item| serde_json::from_str(&item).unwrap_or(Value::Null)))
            .collect::<rusqlite::Result<_>>()?,
        false => Vec::new(),
    };
    let failed: Option<i64> = match first {
        true => Some(db.query_row(
            "SELECT count(DISTINCT task) FROM task_ends
             WHERE state = 'failed' AND julianday(ended) >= julianday(?1)",
            [&since],
            |row| row.get(0),
        )?),
        false => None,
    };
    let now = now.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    Ok(json!({
        "since": since,
        "visit": visit,
        "failures": failures,
        "failed": failed,
        "items": items,
        "more": more,
        "next": next,
        "spend": {
            "usd": crate::spend::spent_between(db, book, &since, &now)?,
            "caps": crate::spend::report(db, book, &now)?,
        },
    }))
}

#[cfg(test)]
mod tests;
