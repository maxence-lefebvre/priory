use super::Window;
use priory_factory::factory::Factory;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A gap between two of the person's acts this long or longer counts as away.
const AWAY_MS: i64 = 2 * 60 * 60 * 1000;

/// `x`, an SQLite time, in milliseconds since the Julian epoch, so times of either format compare.
fn ms(x: &str) -> String {
    format!("CAST(round(julianday({x}) * 86400000) AS INTEGER)")
}

/// A person's act longer than this after their previous one costs only this much attention.
const ACT_MS: i64 = 5 * 60 * 1000;

/// What `priory report attention` can split by.
pub const BY: [&str; 3] = ["workflow", "lane", "kind"];

/// The wait of one revision of an ask, from when it was asked to the person's first act on it.
struct Wait {
    key: String,
    asked: i64,
    acted: Option<i64>,
}

/// A person's act: when, the split's value for it, and the task it was on, if any.
struct Act {
    at: i64,
    key: String,
    task: Option<i64>,
}

/// A task's current generation, from its creation to its end or the window's end, split by what
/// it waited on.
struct Task {
    id: i64,
    key: String,
    trigger: String,
    workflow: String,
    lane: Option<String>,
    state: String,
    since: String,
    until: Option<String>,
    wall: i64,
    split: [i64; 4],
}

/// What a task's time went to, in order of precedence: an interval of a higher one hides the
/// lower ones it overlaps. The time no interval covers is queued. A live run outranks a wait, since
/// a wait withdrawn while its run went on has no end of its own.
const PERSON: usize = 0;
const WORKING: usize = 1;
const WORLD: usize = 2;
const QUEUED: usize = 3;

/// Where a person's attention went in a window: how long asks waited on them, and how each task's
/// time split.
pub struct Attention {
    since: String,
    until: String,
    start: i64,
    by: String,
    acts: Vec<Act>,
    waits: Vec<Wait>,
    tasks: Vec<Task>,
    merges: i64,
    noop: Vec<Noop>,
}

/// The tasks of one trigger that ended in the window: how many ended as a no-op, with no ask and
/// no write, and how many a calibrated intent scorer found a no-op case for although they asked or
/// wrote, with what they weigh.
struct Noop {
    trigger: String,
    ended: usize,
    noop: usize,
    should: Vec<i64>,
    weight: i64,
}

/// What a should-have task weighs per ask it raised, and per pull request it opened: a review
/// costs a person more than an answer. A commit with no pull request weighs as an ask.
const ASK_WEIGHT: i64 = 1;
const PULL_REQUEST_WEIGHT: i64 = 2;

/// What the task `task` made a person look at, by [`ASK_WEIGHT`] and [`PULL_REQUEST_WEIGHT`].
fn weight(db: &Connection, task: i64) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT ?2 * (SELECT count(*) FROM asks WHERE task = ?1)
           + CASE WHEN EXISTS (SELECT 1 FROM pull_requests WHERE task = ?1)
               THEN ?3 * (SELECT count(*) FROM pull_requests WHERE task = ?1)
             WHEN EXISTS (SELECT 1 FROM results WHERE task = ?1 AND commit_sha IS NOT NULL)
               THEN ?2 ELSE 0 END",
        [task, ASK_WEIGHT, PULL_REQUEST_WEIGHT],
        |row| row.get(0),
    )
}

/// The tasks that ended in the window, by trigger.
fn noops(db: &Connection, tasks: &[Task]) -> rusqlite::Result<Vec<Noop>> {
    let ended: Vec<&Task> = tasks
        .iter()
        .filter(|task| ["done", "failed", "dropped"].contains(&task.state.as_str()))
        .collect();
    // Whether each task asked and wrote, as `intent::attention` reads them, and whether its latest
    // intent score is calibrated and found a no-op case.
    let mut statement = db.prepare(
        "SELECT ended.value,
           EXISTS (SELECT 1 FROM asks WHERE task = ended.value),
           EXISTS (SELECT 1 FROM results WHERE task = ended.value AND commit_sha IS NOT NULL)
             OR EXISTS (SELECT 1 FROM pull_requests WHERE task = ended.value),
           coalesce((SELECT json_extract(event, '$.data.noop_case') IS NOT NULL
               AND coalesce(json_extract(event, '$.data.calibrated'), 0) = 1
             FROM trace WHERE type = 'factory.run.scored'
             AND json_extract(event, '$.data.kind') = 'intent'
             AND json_extract(event, '$.data.task') = CAST(ended.value AS TEXT)
             AND json_extract(event, '$.data.evaluated') = 1
             ORDER BY seq DESC LIMIT 1), 0)
         FROM json_each(?1) AS ended",
    )?;
    let ids = json!(ended.iter().map(|task| task.id).collect::<Vec<_>>()).to_string();
    let facts: BTreeMap<i64, (bool, bool, bool)> = statement
        .query_map([ids], |row| {
            Ok((row.get(0)?, (row.get(1)?, row.get(2)?, row.get(3)?)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut by: BTreeMap<&str, Noop> = BTreeMap::new();
    for task in ended {
        let (asked, wrote, should) = facts[&task.id];
        let row = by.entry(&task.trigger).or_insert_with(|| Noop {
            trigger: task.trigger.clone(),
            ended: 0,
            noop: 0,
            should: Vec::new(),
            weight: 0,
        });
        row.ended += 1;
        if !asked && !wrote {
            row.noop += 1;
        } else if should {
            row.should.push(task.id);
            row.weight += weight(db, task.id)?;
        }
    }
    Ok(by.into_values().collect())
}

/// The SQL value of the split `by` for a row joined to `asks` and `tasks`, `-` for none.
fn key(by: &str) -> Result<&'static str, String> {
    match by {
        "workflow" => Ok("coalesce(tasks.workflow, '-')"),
        "lane" => Ok("coalesce(tasks.lane, '-')"),
        "kind" => Ok("coalesce(asks.kind, '-')"),
        _ => Err(format!("--by {by:?} is none of {}", BY.join(", "))),
    }
}

/// Whether the answerer in the column `by` is a person, as `tools::by_person` reads it. Null is.
fn person(by: &str) -> String {
    format!(
        "(coalesce({by}, '') NOT IN ('auto', 'autopilot') AND coalesce({by}, '') NOT LIKE 'agent:%'
          AND coalesce({by}, '') NOT LIKE 'session:%')"
    )
}

/// The person's acts up to `until`, oldest first: answers, dismissals, refused answers, snoozes and
/// unsnoozes.
fn acts(db: &Connection, until: &str, key: &str) -> rusqlite::Result<Vec<Act>> {
    let mut statement = db.prepare(&format!(
        "WITH acts AS (
           SELECT ask_revisions.answered AS time, ask_revisions.ask, NULL AS task FROM ask_revisions
             LEFT JOIN ask_answerers AS who ON who.ask = ask_revisions.ask
               AND who.revision = ask_revisions.revision
             WHERE ask_revisions.answered IS NOT NULL AND {answerer}
           UNION ALL SELECT created, ask, NULL FROM ask_withdrawals WHERE reason = 'dismissed'
           UNION ALL SELECT created, ask, NULL FROM ask_refusals WHERE {refused}
           UNION ALL SELECT time, CASE json_extract(event, '$.data.item.kind') WHEN 'ask'
               THEN CAST(json_extract(event, '$.data.item.id') AS INTEGER) END,
             CAST(json_extract(event, '$.data.task') AS INTEGER) FROM trace
             WHERE type IN ('factory.task.snoozed', 'factory.task.unsnoozed'))
         SELECT {time}, {key}, tasks.id FROM acts LEFT JOIN asks ON asks.id = acts.ask
         LEFT JOIN tasks ON tasks.id = coalesce(asks.task, acts.task)
         WHERE julianday(acts.time) <= julianday(?1) ORDER BY 1",
        time = ms("acts.time"),
        answerer = person("who.by"),
        refused = person("ask_refusals.by"),
    ))?;
    statement
        .query_map([until], |row| {
            Ok(Act {
                at: row.get(0)?,
                key: row.get(1)?,
                task: row.get(2)?,
            })
        })?
        .collect()
}

/// The split's value of another runner's ask, from its mirrored post in `remote_asks.data`: its
/// task's workflow from the claim's request, its lane or its kind.
fn remote_key(by: &str) -> &'static str {
    match by {
        "workflow" => {
            "coalesce((SELECT json_extract(request.data, '$.workflow') FROM claims
               JOIN inbox AS request ON request.id = claims.request
               WHERE claims.key = json_extract(remote_asks.data, '$.key')), '-')"
        }
        "lane" => "coalesce(json_extract(remote_asks.data, '$.lane'), '-')",
        _ => "coalesce(json_extract(remote_asks.data, '$.kind'), '-')",
    }
}

/// The other runners' asks that this machine mirrors, each revision once: when it was asked, the
/// person's answer to it, whether it is the ask's open revision, and whether it is the last one.
const REMOTE_REVISIONS: &str = "SELECT remote_asks.data,
       json_extract(revision.value, '$.at') AS asked,
       CASE WHEN {answerer} THEN json_extract(revision.value, '$.answered_at') END AS answered,
       revision.key = json_array_length(remote_asks.data, '$.revisions') - 1 AS last
     FROM remote_asks, json_each(remote_asks.data, '$.revisions') AS revision
     WHERE remote_asks.runner IS NOT (SELECT name FROM runner)";

/// The person's answers and dismissals on other runners' asks up to `until`, from their posts.
fn remote_acts(db: &Connection, until: &str, by: &str) -> rusqlite::Result<Vec<Act>> {
    let revisions = REMOTE_REVISIONS.replace(
        "{answerer}",
        &person("json_extract(remote_asks.data, '$.answered_by')"),
    );
    let mut statement = db.prepare(&format!(
        "WITH revisions AS ({revisions}),
         acts AS (
           SELECT answered AS time, data FROM revisions WHERE answered IS NOT NULL
           UNION ALL SELECT json_extract(data, '$.withdrawn_at'), data FROM revisions
             WHERE last AND json_extract(data, '$.withdrawn_reason') = 'dismissed')
         SELECT {time}, {key} FROM acts AS remote_asks
         WHERE julianday(remote_asks.time) <= julianday(?1) ORDER BY 1",
        time = ms("remote_asks.time"),
        key = remote_key(by),
    ))?;
    statement
        .query_map([until], |row| {
            Ok(Act {
                at: row.get(0)?,
                key: row.get(1)?,
                task: None,
            })
        })?
        .collect()
}

/// Each revision of another runner's ask asked in `window`, and the person's answer to it, or the
/// dismissal of its last revision, up to `until`. One no act ended is kept only while it is open.
fn remote_waits(db: &Connection, window: &Window, by: &str) -> rusqlite::Result<Vec<Wait>> {
    let revisions = REMOTE_REVISIONS.replace(
        "{answerer}",
        &person("json_extract(remote_asks.data, '$.answered_by')"),
    );
    let mut statement = db.prepare(&format!(
        "WITH revisions AS ({revisions})
         SELECT {asked}, CASE WHEN julianday(acted) <= julianday(?2) THEN {acted} END, open, {key}
         FROM (SELECT data, asked, coalesce(answered, CASE WHEN last
             AND json_extract(data, '$.withdrawn_reason') = 'dismissed'
             THEN json_extract(data, '$.withdrawn_at') END) AS acted,
           last AND json_extract(data, '$.state') = 'open' AS open
           FROM revisions) AS remote_asks
         WHERE julianday(asked) >= julianday(?1) AND julianday(asked) < julianday(?2)
         ORDER BY 1",
        asked = ms("asked"),
        acted = ms("acted"),
        key = remote_key(by),
    ))?;
    let rows = statement.query_map([&window.start, &window.until], |row| {
        Ok((
            Wait {
                asked: row.get(0)?,
                acted: row.get(1)?,
                key: row.get(3)?,
            },
            row.get::<_, bool>(2)?,
        ))
    })?;
    let mut waits = Vec::new();
    for row in rows {
        let (wait, open) = row?;
        if wait.acted.is_some() || open {
            waits.push(wait);
        }
    }
    Ok(waits)
}

/// Each revision of an ask asked in `window`, and the person's first act on it up to `until`: its
/// answer, its dismissal, or a snooze before the next revision. A revision that no act ended is
/// kept only while it is the ask's open revision.
fn waits(db: &Connection, window: &Window, key: &str) -> rusqlite::Result<Vec<Wait>> {
    let mut statement = db.prepare(&format!(
        "WITH revisions AS (
           SELECT ask_revisions.ask, ask_revisions.revision, created,
             CASE WHEN {answerer} THEN answered END AS answered, (SELECT min(later.created)
             FROM ask_revisions AS later WHERE later.ask = ask_revisions.ask
             AND later.revision > ask_revisions.revision) AS next
           FROM ask_revisions LEFT JOIN ask_answerers AS who ON who.ask = ask_revisions.ask
             AND who.revision = ask_revisions.revision)
         SELECT {asked}, (SELECT min({time}) FROM (
             SELECT revisions.answered AS time
             UNION ALL SELECT created FROM ask_withdrawals WHERE ask_withdrawals.ask = asks.id
               AND ask_withdrawals.revision = revisions.revision AND reason = 'dismissed'
             UNION ALL SELECT trace.time FROM trace WHERE trace.type = 'factory.task.snoozed'
               AND json_extract(trace.event, '$.data.item.kind') = 'ask'
               AND json_extract(trace.event, '$.data.item.id') = CAST(asks.id AS TEXT)
               AND julianday(trace.time) >= julianday(revisions.created)
               AND (revisions.next IS NULL
                 OR julianday(trace.time) < julianday(revisions.next)))
             WHERE julianday(time) <= julianday(?2)) AS acted,
           asks.revision = revisions.revision AND asks.answer IS NULL AND asks.withdrawn IS NULL,
           {key}
         FROM revisions JOIN asks ON asks.id = revisions.ask
         LEFT JOIN tasks ON tasks.id = asks.task
         WHERE julianday(revisions.created) >= julianday(?1)
         AND julianday(revisions.created) < julianday(?2)
         ORDER BY 1",
        answerer = person("who.by"),
        asked = ms("revisions.created"),
        time = ms("time"),
    ))?;
    let rows = statement.query_map([&window.start, &window.until], |row| {
        Ok((
            Wait {
                asked: row.get(0)?,
                acted: row.get(1)?,
                key: row.get(3)?,
            },
            row.get::<_, bool>(2)?,
        ))
    })?;
    let mut waits = Vec::new();
    for row in rows {
        let (wait, open) = row?;
        if wait.acted.is_some() || open {
            waits.push(wait);
        }
    }
    Ok(waits)
}

/// The tasks whose current generation overlaps `window`, each split by the intervals of its runs,
/// open asks, waits and holds. An interval with no stored end ends at the task's next run, else at
/// the task's end.
fn tasks(db: &Connection, window: &Window) -> rusqlite::Result<Vec<Task>> {
    let mut statement = db.prepare(&format!(
        "SELECT id, key, workflow, lane, state, created, ended, {since}, {until}, trigger FROM (
           SELECT *, CASE WHEN state IN ('done', 'failed', 'dropped') THEN coalesce((SELECT max(ended)
             FROM task_ends WHERE task = tasks.id AND generation = tasks.generation), changed)
             END AS ended
           FROM tasks)
         WHERE julianday(created) < julianday(?2)
         AND (ended IS NULL OR julianday(ended) >= julianday(?1))
         ORDER BY id",
        since = ms("created"),
        until = ms("coalesce(ended, ?2)"),
    ))?;
    let rows = statement.query_map([&window.start, &window.until], |row| {
        Ok((
            Task {
                id: row.get(0)?,
                key: row.get(1)?,
                trigger: row.get(9)?,
                workflow: row.get(2)?,
                lane: row.get(3)?,
                state: row.get(4)?,
                since: row.get(5)?,
                until: row.get(6)?,
                wall: 0,
                split: [0; 4],
            },
            row.get::<_, i64>(7)?,
            row.get::<_, i64>(8)?,
        ))
    })?;
    let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let ids: Vec<i64> = rows.iter().map(|(task, ..)| task.id).collect();
    let mut intervals = intervals(db, &ids)?;
    let mut tasks = Vec::new();
    for (mut task, since, until) in rows {
        let spans: Vec<_> = intervals
            .remove(&task.id)
            .unwrap_or_default()
            .into_iter()
            .map(|(kind, from, to)| (kind, from, to.unwrap_or(until)))
            .collect();
        task.wall = (until - since).max(0);
        task.split = split(since, until, &spans);
        tasks.push(task);
    }
    Ok(tasks)
}

/// An interval's kind, start and end, with no end when none is stored and no run came next.
type Interval = (usize, i64, Option<i64>);

/// The intervals of the runs, open asks, waits and holds of each task of `ids`, read once for all.
fn intervals(db: &Connection, ids: &[i64]) -> rusqlite::Result<BTreeMap<i64, Vec<Interval>>> {
    let next_run = |task: &str, created: &str| {
        format!(
            "(SELECT min(started) FROM runs WHERE runs.task = {task}
              AND julianday(runs.started) > julianday({created}))"
        )
    };
    let mut statement = db.prepare(&format!(
        "WITH wanted AS (SELECT value AS task FROM json_each(?1))
         SELECT task, kind, {from}, {to} FROM (
           SELECT task, {WORKING} AS kind, started AS start, ended AS end FROM runs
             WHERE task IN wanted
           UNION ALL SELECT asks.task, {PERSON}, revision.created, coalesce(revision.answered,
             (SELECT min(created) FROM ask_withdrawals WHERE ask_withdrawals.ask = revision.ask
               AND ask_withdrawals.revision = revision.revision),
             (SELECT min(later.created) FROM ask_revisions AS later
               WHERE later.ask = revision.ask AND later.revision > revision.revision),
             {ask_run})
             FROM ask_revisions AS revision JOIN asks ON asks.id = revision.ask
             WHERE asks.task IN wanted
           UNION ALL SELECT task, {WORLD}, created, coalesce(fired, {wait_run}, CASE WHEN withdrawn
             IS NOT NULL THEN (SELECT ended FROM runs WHERE runs.id = waits.run) END)
             FROM waits WHERE task IN wanted
           UNION ALL SELECT task, CASE kind WHEN 'person' THEN {PERSON} ELSE {WORLD} END, created,
             released FROM holds WHERE task IN wanted)",
        from = ms("start"),
        to = ms("end"),
        ask_run = next_run("asks.task", "revision.created"),
        wait_run = next_run("waits.task", "waits.created"),
    ))?;
    let mut intervals: BTreeMap<i64, Vec<_>> = BTreeMap::new();
    let rows = statement.query_map([json!(ids).to_string()], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            (
                row.get::<_, i64>(1)? as usize,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<i64>>(3)?,
            ),
        ))
    })?;
    for row in rows {
        let (task, interval) = row?;
        intervals.entry(task).or_default().push(interval);
    }
    Ok(intervals)
}

/// The time from `since` to `until` that each kind of interval in `spans` covers, the kind of
/// highest precedence winning where they overlap.
fn split(since: i64, until: i64, spans: &[(usize, i64, i64)]) -> [i64; 4] {
    let mut cuts: Vec<i64> = spans
        .iter()
        .flat_map(|&(_, from, to)| [from, to])
        .chain([since, until])
        .filter(|cut| (since..=until).contains(cut))
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut split = [0; 4];
    for pair in cuts.windows(2) {
        let kind = spans
            .iter()
            .filter(|&&(_, from, to)| from <= pair[0] && to >= pair[1])
            .map(|&(kind, ..)| kind)
            .min()
            .unwrap_or(QUEUED);
        split[kind] += pair[1] - pair[0];
    }
    split
}

/// The attention report over the current window of `window`, split by `by`, one of `BY`.
pub fn attention(db: &Connection, window: &Window, by: &str) -> Result<Attention, String> {
    let key = key(by)?;
    let error = |error: rusqlite::Error| error.to_string();
    let (start, merges) = db
        .query_row(
            &format!(
                "{MERGED} SELECT {start}, (SELECT count(*) FROM merged
                   WHERE julianday(time) >= julianday(?1) AND julianday(time) < julianday(?2))",
                MERGED = crate::merge_lines::MERGED,
                start = ms("?1"),
            ),
            [&window.start, &window.until],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(error)?;
    let tasks = tasks(db, window).map_err(error)?;
    Ok(Attention {
        since: window.start.clone(),
        until: window.until.clone(),
        start,
        by: by.to_owned(),
        acts: acts(db, &window.until, key)
            .and_then(|mut acts| {
                acts.extend(remote_acts(db, &window.until, by)?);
                acts.sort_by_key(|act| act.at);
                Ok(acts)
            })
            .map_err(error)?,
        waits: waits(db, window, key)
            .and_then(|mut waits| {
                waits.extend(remote_waits(db, window, by)?);
                waits.sort_by_key(|wait| wait.asked);
                Ok(waits)
            })
            .map_err(error)?,
        noop: noops(db, &tasks).map_err(error)?,
        tasks,
        merges,
    })
}

/// The part of `from..to` that falls in gaps of `AWAY_MS` or more between consecutive `acts`.
fn away(acts: &[Act], from: i64, to: i64) -> i64 {
    acts.windows(2)
        .filter(|pair| pair[1].at - pair[0].at >= AWAY_MS)
        .map(|pair| (to.min(pair[1].at) - from.max(pair[0].at)).max(0))
        .sum()
}

/// A summary of the window's acts and waits, or of those of one value of the split.
struct Summary {
    acts: usize,
    person_minutes: f64,
    acted: usize,
    open: usize,
    /// The median and p90 of the acted waits, with the away time, then without it.
    figures: [Option<f64>; 4],
}

impl Summary {
    fn json(&self) -> Value {
        let [median, p90, median_present, p90_present] = self.figures;
        json!({
            "acted": self.acted, "open": self.open, "median_minutes": median, "p90_minutes": p90,
            "median_present_minutes": median_present, "p90_present_minutes": p90_present,
        })
    }

    /// The acted and open waits and the figures, as text cells.
    fn cells(&self) -> String {
        let figures = self
            .figures
            .map(|figure| figure.map_or_else(|| "-".to_owned(), |minutes| format!("{minutes:.1}")));
        format!("{}\t{}\t{}", self.acted, self.open, figures.join("\t"))
    }
}

/// The nearest-rank `percent` percentile of `sorted`, which is not empty.
fn percentile(sorted: &[f64], percent: f64) -> f64 {
    let rank = (percent / 100.0 * sorted.len() as f64).ceil() as usize;
    sorted[rank.max(1) - 1]
}

fn minutes(ms: i64) -> f64 {
    ms as f64 / 60_000.0
}

/// The median and the nearest-rank p90 of `minutes`, or none when it is empty.
fn spread(mut minutes: Vec<f64>) -> [Option<f64>; 2] {
    minutes.sort_by(f64::total_cmp);
    if minutes.is_empty() {
        return [None, None];
    }
    let middle = minutes.len() / 2;
    let median = match minutes.len() % 2 {
        0 => (minutes[middle - 1] + minutes[middle]) / 2.0,
        _ => minutes[middle],
    };
    [Some(median), Some(percentile(&minutes, 90.0))]
}

impl Attention {
    /// Each act in the window with its cost: the time since the person's previous act, up to
    /// `ACT_MS`.
    fn costs(&self) -> impl Iterator<Item = (&Act, i64)> {
        self.acts
            .iter()
            .enumerate()
            .filter(|(_, act)| act.at >= self.start)
            .map(|(at, act)| match at {
                0 => (act, ACT_MS),
                _ => (act, (act.at - self.acts[at - 1].at).min(ACT_MS)),
            })
    }

    /// The person-minutes of the window's acts on `tasks`.
    fn minutes_on(&self, tasks: &[i64]) -> f64 {
        minutes(
            self.costs()
                .filter(|(act, _)| act.task.is_some_and(|task| tasks.contains(&task)))
                .map(|(_, cost)| cost)
                .sum(),
        )
    }

    /// The summary of the acts in the window and the waits, of the split's value `key`, or of all.
    /// Each act costs the time since the person's previous act, up to `ACT_MS`.
    fn summary(&self, key: Option<&str>) -> Summary {
        let of = |other: &str| key.is_none_or(|key| key == other);
        let costs: Vec<_> = self
            .costs()
            .filter(|(act, _)| of(&act.key))
            .map(|(_, cost)| cost)
            .collect();
        let acted: Vec<_> = self
            .waits
            .iter()
            .filter(|wait| of(&wait.key))
            .filter_map(|wait| wait.acted.map(|acted| (wait.asked, acted)))
            .collect();
        let whole = spread(
            acted
                .iter()
                .map(|(asked, acted)| minutes(acted - asked))
                .collect(),
        );
        let present = spread(
            acted
                .iter()
                .map(|&(asked, acted)| minutes(acted - asked - away(&self.acts, asked, acted)))
                .collect(),
        );
        Summary {
            acts: costs.len(),
            person_minutes: minutes(costs.iter().sum()),
            acted: acted.len(),
            open: self.waits.iter().filter(|wait| of(&wait.key)).count() - acted.len(),
            figures: [whole[0], whole[1], present[0], present[1]],
        }
    }

    /// Each value of the split that an act or a wait has, sorted, with its summary.
    fn split(&self) -> Vec<(&str, Summary)> {
        let mut keys: Vec<&str> = self
            .acts
            .iter()
            .filter(|act| act.at >= self.start)
            .map(|act| act.key.as_str())
            .chain(self.waits.iter().map(|wait| wait.key.as_str()))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys.into_iter()
            .map(|key| (key, self.summary(Some(key))))
            .collect()
    }

    /// The person-minutes of the window per merge in it, or none without a merge.
    fn per_merge(&self, all: &Summary) -> Option<f64> {
        (self.merges > 0).then(|| all.person_minutes / self.merges as f64)
    }

    pub fn json(&self) -> Value {
        let all = self.summary(None);
        json!({
            "since": self.since, "until": self.until, "by": self.by, "acts": all.acts,
            "person_minutes": all.person_minutes, "merges": self.merges,
            "person_minutes_per_merge": self.per_merge(&all),
            "waits": all.json(),
            "split": self.split().into_iter().map(|(key, summary)| json!({
                &self.by: key, "acts": summary.acts, "person_minutes": summary.person_minutes,
                "waits": summary.json(),
            })).collect::<Vec<_>>(),
            "tasks": self.tasks.iter().map(|task| json!({
                "id": task.id, "key": task.key, "workflow": task.workflow, "lane": task.lane,
                "state": task.state, "since": task.since, "until": task.until,
                "wall_minutes": minutes(task.wall),
                "working_minutes": minutes(task.split[WORKING]),
                "person_wait_minutes": minutes(task.split[PERSON]),
                "world_wait_minutes": minutes(task.split[WORLD]),
                "queued_minutes": minutes(task.split[QUEUED]),
            })).collect::<Vec<_>>(),
            "noop": self.noop.iter().map(|row| json!({
                "trigger": row.trigger, "ended": row.ended, "noop": row.noop,
                "share": row.noop as f64 / row.ended as f64,
                "should_have": row.should.len(),
                "should_have_weight": row.weight,
                "should_have_person_minutes": self.minutes_on(&row.should),
            })).collect::<Vec<_>>(),
        })
    }

    pub fn print(&self) {
        let all = self.summary(None);
        let per_merge = self
            .per_merge(&all)
            .map_or_else(|| "-".to_owned(), |minutes| format!("{minutes:.1}"));
        crate::state::emit("since\tuntil\tacts\tperson minutes\tmerges\tper merge");
        crate::state::emit(&format!(
            "{}\t{}\t{}\t{:.1}\t{}\t{per_merge}",
            self.since, self.until, all.acts, all.person_minutes, self.merges
        ));
        crate::state::emit("");
        crate::state::emit("asks\tacted\topen\tmedian\tp90\tmedian present\tp90 present");
        crate::state::emit(&format!("all\t{}", all.cells()));
        crate::state::emit("");
        crate::state::emit(&format!(
            "{}\tacts\tperson minutes\tacted\topen\tmedian\tp90\tmedian present\tp90 present",
            self.by
        ));
        let cell = crate::listing::visible;
        for (key, summary) in self.split() {
            crate::state::emit(&format!(
                "{}\t{}\t{:.1}\t{}",
                cell(key),
                summary.acts,
                summary.person_minutes,
                summary.cells()
            ));
        }
        crate::state::emit("");
        crate::state::emit(
            "task\tkey\tworkflow\tlane\tstate\twall\tworking\twaiting on person\twaiting on world\tqueued",
        );
        for task in &self.tasks {
            let times = [
                task.wall,
                task.split[WORKING],
                task.split[PERSON],
                task.split[WORLD],
            ]
            .into_iter()
            .chain([task.split[QUEUED]])
            .map(|time| format!("{:.1}", minutes(time)))
            .collect::<Vec<_>>()
            .join("\t");
            crate::state::emit(&format!(
                "{}\t{}\t{}\t{}\t{}\t{times}",
                task.id,
                cell(&task.key),
                cell(&task.workflow),
                cell(task.lane.as_deref().unwrap_or("-")),
                cell(&task.state)
            ));
        }
        if self.noop.is_empty() {
            return;
        }
        crate::state::emit("");
        crate::state::emit("trigger\tended\tno-op\tshare\tshould have\tweight\tperson minutes");
        for row in &self.noop {
            crate::state::emit(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{:.1}",
                cell(&row.trigger),
                row.ended,
                row.noop,
                crate::judge::percent(row.noop as f64 / row.ended as f64),
                row.should.len(),
                row.weight,
                self.minutes_on(&row.should)
            ));
        }
    }
}

/// The source of the reports the daemon posts when a trigger's tasks that should have been no-ops
/// cost past `[attention] notice`.
const NOTICE: &str = "attention";

/// The person-minutes a week must total before a notice posts, when `notice_minutes` is unset.
const NOTICE_MINUTES: f64 = 60.0;

/// Posts one `attention` report for each trigger whose tasks that should have been no-ops cost
/// more than `[attention] notice` of this week's person-minutes up to `now`, once per trigger and
/// week, once the week totals `[attention] notice_minutes`. Returns how many it posted.
pub(crate) fn notice(db: &Connection, factory: &Factory, now: &str) -> Result<usize, String> {
    let settings = factory
        .settings
        .as_ref()
        .map(|settings| &settings.value.attention);
    let Some(share) = settings.and_then(|attention| attention.notice) else {
        return Ok(0);
    };
    let least = settings
        .and_then(|attention| attention.notice_minutes)
        .unwrap_or(NOTICE_MINUTES);
    let window = super::window(db, None, now)?;
    let attention = attention(db, &window, "workflow")?;
    let total = attention.summary(None).person_minutes;
    if total < least {
        return Ok(0);
    }
    let mut posted = 0;
    for row in &attention.noop {
        let minutes = attention.minutes_on(&row.should);
        if total <= 0.0 || minutes <= share * total {
            continue;
        }
        let head = format!("trigger {}: ", row.trigger);
        let told: bool = db
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM inbox WHERE type = ?1 AND subject = ?2
                   AND substr(json_extract(data, '$.line'), 1, length(?3)) = ?3
                   AND julianday(time) >= julianday(?4))",
                [crate::post::REPORT, NOTICE, &head, &window.start],
                |row| row.get(0),
            )
            .map_err(|error| error.to_string())?;
        if told {
            continue;
        }
        let line = format!(
            "{head}tasks that should have been no-ops cost {minutes:.1} of {total:.1} person minutes this week ({}), past the notice at {}",
            crate::judge::percent(minutes / total),
            crate::judge::percent(share),
        );
        crate::post::report(db, NOTICE, &line)?;
        posted += 1;
    }
    Ok(posted)
}
