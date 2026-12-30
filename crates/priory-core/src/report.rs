use priory_factory::factory::Price;
use priory_intake::intake::STEP_COST;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub mod asks;
pub mod attention;
pub mod consults;
pub(crate) mod costs;
pub mod debates;
pub mod intake;

/// The window a report covers when it names none.
pub const SINCE: &str = "7 days";

/// The start of the window `since`: an RFC 3339 instant, or a duration back from `now` such as
/// `7 days`, in jiff's friendly or ISO 8601 form. `now` is an RFC 3339 instant or `now`. Calendar
/// units count back in UTC.
pub fn start(db: &Connection, since: &str, now: &str) -> Result<String, String> {
    let refused = || {
        format!("--since {since:?} is neither an RFC 3339 instant nor a duration such as 7 days")
    };
    let instant = match since.parse::<jiff::Timestamp>() {
        Ok(instant) => instant,
        Err(_) => {
            let span = since.parse::<jiff::Span>().map_err(|_| refused())?;
            if span.is_negative() {
                return Err(refused());
            }
            let now = match now {
                "now" => priory_runtime::clock::wall(),
                now => now
                    .parse()
                    .map_err(|error| format!("now {now:?}: {error}"))?,
            };
            now.to_zoned(jiff::tz::TimeZone::UTC)
                .checked_sub(span)
                .map_err(|_| refused())?
                .timestamp()
        }
    };
    db.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1)",
        [instant.to_string()],
        |row| row.get::<_, Option<String>>(0),
    )
    .map_err(|error| error.to_string())?
    .ok_or_else(refused)
}

/// Prints each step's outcome counts for `workflow` since `since`, then the pre-review's. Each
/// rate's denominator is the visits that reached the step: those that ended it, and active tasks
/// still at it. With `by_lane`, each lane is counted apart, by the lane its task has now.
pub fn outcomes(db: &Connection, workflow: &str, since: &str, by_lane: bool) -> Result<(), String> {
    let start = start(db, since, "now")?;
    let lane = |table: &str| {
        if by_lane {
            format!("coalesce({table}.lane, '-')")
        } else {
            "''".to_owned()
        }
    };
    let mut statement = db
        .prepare(&format!(
            "WITH ended AS (
               SELECT json_extract(trace.event, '$.data.step') AS step,
                 json_extract(trace.event, '$.data.outcome') AS outcome, {lane} AS lane
               FROM trace LEFT JOIN tasks
                 ON tasks.id = CAST(json_extract(trace.event, '$.data.task') AS INTEGER)
               WHERE trace.type = 'factory.step.ended'
               AND json_extract(trace.event, '$.data.workflow') = ?1 AND trace.time >= ?2)
             SELECT lane, step, outcome, count(*), (SELECT count(*) FROM ended AS reached
               WHERE reached.step = ended.step AND reached.lane = ended.lane)
               + (SELECT count(*) FROM tasks AS active
               WHERE active.workflow = ?1 AND active.step = ended.step AND active.entered >= ?2
               AND {active} = ended.lane
               AND active.state NOT IN ('done', 'failed', 'dropped'))
             FROM ended GROUP BY lane, step, outcome ORDER BY lane, step, outcome",
            lane = lane("tasks"),
            active = lane("active"),
        ))
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([workflow, &start], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })
        .and_then(Iterator::collect::<rusqlite::Result<Vec<_>>>)
        .map_err(|error| error.to_string())?;
    let lane_column = if by_lane { "lane\t" } else { "" };
    crate::state::emit(&format!("{lane_column}step\toutcome\tcount\treached\trate"));
    for (lane, step, outcome, count, reached) in rows {
        let rate = 100.0 * count as f64 / reached as f64;
        let lane = if by_lane { format!("{lane}\t") } else { lane };
        crate::state::emit(&format!(
            "{lane}{step}\t{outcome}\t{count}\t{reached}\t{rate:.1}%"
        ));
    }
    pre_review(db, workflow, &start, by_lane)
}

/// Prints, per approval step of `workflow`, the results the pre-review sent back since `start`, and
/// how many of them a person then approved at the commit the pre-review refused. Prints nothing
/// when the pre-review sent none back.
fn pre_review(db: &Connection, workflow: &str, start: &str, by_lane: bool) -> Result<(), String> {
    let lane = if by_lane {
        "coalesce(tasks.lane, '-')"
    } else {
        "''"
    };
    let mut statement = db
        .prepare(&format!(
            "WITH sent AS (
               SELECT CAST(json_extract(trace.event, '$.data.task') AS INTEGER) AS task,
                 json_extract(trace.event, '$.data.target') AS target,
                 json_extract(trace.event, '$.data.commit') AS sha, trace.time AS time, {lane} AS lane
               FROM trace LEFT JOIN tasks
                 ON tasks.id = CAST(json_extract(trace.event, '$.data.task') AS INTEGER)
               WHERE trace.type = 'factory.result.sent_back'
               AND json_extract(trace.event, '$.data.workflow') = ?1 AND trace.time >= ?2)
             SELECT lane, target, count(*), coalesce(sum(sha IS NOT NULL AND sha IS (
               SELECT approvals.commit_sha FROM approvals JOIN asks ON asks.id = approvals.ask
               WHERE approvals.task = sent.task AND asks.step = sent.target
               AND approvals.created >= strftime('%Y-%m-%dT%H:%M:%SZ', sent.time)
               ORDER BY approvals.id LIMIT 1)), 0)
             FROM sent GROUP BY lane, target ORDER BY lane, target"
        ))
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([workflow, start], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .and_then(Iterator::collect::<rusqlite::Result<Vec<_>>>)
        .map_err(|error| error.to_string())?;
    if rows.is_empty() {
        return Ok(());
    }
    let lane_column = if by_lane { "lane\t" } else { "" };
    crate::state::emit(&format!(
        "\n{lane_column}step\tsent_back\tapproved_unchanged"
    ));
    for (lane, step, sent, unchanged) in rows {
        let lane = if by_lane { format!("{lane}\t") } else { lane };
        crate::state::emit(&format!("{lane}{step}\t{sent}\t{unchanged}"));
    }
    Ok(())
}

/// Tokens of each kind, as a step record counts them.
#[derive(Default)]
struct Tokens([i64; 5]);

impl Tokens {
    fn add(&mut self, other: &Tokens) {
        for (sum, more) in self.0.iter_mut().zip(other.0) {
            *sum += more;
        }
    }

    fn dollars(&self, price: &Price) -> f64 {
        price.dollars(self.0)
    }

    /// The four kinds a report shows: the 1 hour cache writes count inside `cache_write`.
    fn cells(&self) -> String {
        self.0[..4]
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join("\t")
    }
}

/// Prints the tokens and cost of each task of `workflow` since `since`, per model step, then in
/// total. A model missing from `prices` keeps its tokens and names the missing price instead of a
/// cost. A step whose tokens are unknown says so, and so does its task's total.
pub fn cost(
    db: &Connection,
    workflow: &str,
    since: &str,
    prices: &BTreeMap<String, Price>,
) -> Result<(), String> {
    let start = start(db, since, "now")?;
    let mut statement = db
        .prepare(
            "SELECT json_extract(event, '$.data.task') AS task,
               CASE type WHEN 'factory.handler.called' THEN 'handler'
                 WHEN 'factory.summarizer.called' THEN 'summarizer'
                 WHEN 'factory.guide.called' THEN 'guide'
                 ELSE json_extract(event, '$.data.step') END AS step,
               coalesce(json_extract(event, '$.data.model'), '-') AS model,
               sum(json_extract(event, '$.data.tokens.input')),
               sum(json_extract(event, '$.data.tokens.output')),
               sum(json_extract(event, '$.data.tokens.cache_read')),
               sum(json_extract(event, '$.data.tokens.cache_write')),
               sum(coalesce(json_extract(event, '$.data.tokens.cache_write_1h'), 0)),
               count(json_extract(event, '$.data.tokens')) = count(*)
             FROM trace WHERE json_extract(event, '$.data.workflow') = ?1 AND time >= ?2
             AND (type IN ('factory.handler.called', 'factory.summarizer.called',
                 'factory.guide.called', 'factory.debate.turn_ended', 'factory.subagent.called')
               OR (type = 'factory.step.ended'
               AND json_extract(event, '$.data.decider') = 'model'
               AND json_extract(event, '$.data.debate') IS NULL))
             GROUP BY task, step, model ORDER BY CAST(task AS INTEGER), min(seq)",
        )
        .map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([workflow, &start], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(8)?
                    .then(|| {
                        Ok::<_, rusqlite::Error>(Tokens([
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                            row.get(6)?,
                            row.get(7)?,
                        ]))
                    })
                    .transpose()?,
            ))
        })
        .and_then(Iterator::collect::<rusqlite::Result<Vec<_>>>)
        .map_err(|error| error.to_string())?;
    crate::state::emit("task\tstep\tmodel\tinput\toutput\tcache_read\tcache_write\tcost");
    let mut rows = rows.into_iter().peekable();
    while let Some((task, ..)) = rows.peek() {
        let task = task.clone();
        let mut total = Tokens::default();
        let mut dollars = 0.0;
        let mut missing = Vec::new();
        let mut unknown = Vec::new();
        while let Some((_, step, model, tokens)) = rows.next_if(|row| row.0 == task) {
            let Some(tokens) = tokens else {
                crate::state::emit(&format!(
                    "{task}\t{step}\t{model}\t-\t-\t-\t-\ttokens unknown"
                ));
                unknown.push(step);
                continue;
            };
            let cost = match prices.get(&model) {
                Some(price) => {
                    dollars += tokens.dollars(price);
                    format!("${:.6}", tokens.dollars(price))
                }
                None => {
                    if !missing.contains(&model) {
                        missing.push(model.clone());
                    }
                    format!("price missing for {model}")
                }
            };
            crate::state::emit(&format!(
                "{task}\t{step}\t{model}\t{}\t{cost}",
                tokens.cells()
            ));
            total.add(&tokens);
        }
        let cost = if !unknown.is_empty() {
            format!("tokens unknown for {}", unknown.join(", "))
        } else if !missing.is_empty() {
            format!("price missing for {}", missing.join(", "))
        } else {
            format!("${dollars:.6}")
        };
        crate::state::emit(&format!("{task}\ttotal\t-\t{}\t{cost}", total.cells()));
    }
    Ok(())
}

/// What `tokens`, as input, output, cache read, cache write and 1 hour cache write, cost at
/// `price`.
pub(crate) fn dollars(tokens: &[i64; 5], price: &Price) -> f64 {
    price.dollars(*tokens)
}

/// What `priory costs` can split the current window's cost by.
pub const BY: [&str; 7] = [
    "workflow", "agent", "model", "machine", "repo", "lane", "task",
];

/// The cost of a set of records: priced tokens in dollars, the tokens of models without a price
/// apart, and the records whose tokens are unknown.
#[derive(Default)]
struct Total {
    priced: bool,
    dollars: f64,
    tokens: Tokens,
    unpriced: BTreeMap<String, Tokens>,
    unknown: i64,
    merges: i64,
    /// The lines the merges whose lines are known added and deleted, and the merges whose lines
    /// are unknown. Only days count lines.
    added: i64,
    deleted: i64,
    lines_unknown: i64,
    /// This machine's tasks that ended done or dropped, and the tasks requested. Only days count them.
    done: i64,
    dropped: i64,
    requested: i64,
    /// The runners whose costs of these days have not reached this machine.
    missing: BTreeSet<String>,
    /// Up to `costs::LANDED` of a day's merges, as pull request and title, and how many more.
    landed: Vec<(String, Option<String>)>,
    landed_more: i64,
}

impl Total {
    /// Adds the records of `other`.
    fn absorb(&mut self, other: Total) {
        self.priced |= other.priced;
        self.dollars += other.dollars;
        self.tokens.add(&other.tokens);
        for (model, tokens) in other.unpriced {
            self.unpriced.entry(model).or_default().add(&tokens);
        }
        self.unknown += other.unknown;
    }

    fn add(&mut self, model: &str, tokens: Option<&Tokens>, prices: &BTreeMap<String, Price>) {
        let Some(tokens) = tokens else {
            self.unknown += 1;
            return;
        };
        self.tokens.add(tokens);
        match prices.get(model) {
            Some(price) => {
                self.priced = true;
                self.dollars += tokens.dollars(price);
            }
            None => self
                .unpriced
                .entry(model.to_owned())
                .or_default()
                .add(tokens),
        }
    }

    /// The dollars, or none when no record was priced and some were not, so unpriced tokens never
    /// read as a zero cost.
    fn cost(&self) -> Option<f64> {
        (self.priced || (self.unpriced.is_empty() && self.unknown == 0)).then_some(self.dollars)
    }

    /// The lines added, or none when every merge's lines are unknown, so they never read as 0.
    fn added(&self) -> Option<i64> {
        (self.lines_unknown == 0 || self.lines_unknown < self.merges).then_some(self.added)
    }

    fn deleted(&self) -> Option<i64> {
        self.added().map(|_| self.deleted)
    }

    /// The cost per 1,000 lines added, of the lines known; none with no line or no cost.
    fn per_1k_added(&self) -> Option<f64> {
        let added = self.added().filter(|added| *added > 0)?;
        Some(self.cost()? * 1000.0 / added as f64)
    }

    /// A day's entry of `--json`: its total, the runners it lacks and the work merged. Its cost is
    /// null when every runner it counts, `counted`, is missing, and its tasks when they are another
    /// machine's, not `own`.
    fn day_json(&self, day: &str, counted: usize, own: bool) -> Value {
        let mut json = self.json();
        let unknown = self.unknown_day(counted);
        if unknown {
            json["cost_usd"] = Value::Null;
        }
        let per_1k_added = self.per_1k_added().filter(|_| !unknown);
        let own = |count: i64| own.then_some(count);
        json["day"] = json!(day);
        json["missing"] = json!(self.missing);
        json["merges"] = json!(self.merges);
        json["added"] = json!(self.added());
        json["deleted"] = json!(self.deleted());
        json["lines_unknown"] = json!(self.lines_unknown);
        json["landed"] = self
            .landed
            .iter()
            .map(|(pull_request, title)| json!({ "pull_request": pull_request, "title": title }))
            .collect();
        json["landed_more"] = json!(self.landed_more);
        json["done"] = json!(own(self.done));
        json["dropped"] = json!(own(self.dropped));
        json["requested"] = json!(own(self.requested));
        json["cost_per_1k_added_usd"] = json!(per_1k_added);
        json
    }

    /// A day's row of the text table.
    fn day_row(&self, day: &str, counted: usize, own: bool) -> String {
        let count = |count: Option<i64>| count.map_or_else(|| "-".to_owned(), |n| n.to_string());
        let unknown = self.unknown_day(counted);
        let ratio = self
            .per_1k_added()
            .filter(|_| !unknown)
            .map_or_else(|| "-".to_owned(), |usd| format!("${usd:.6}"));
        let cells = self.cells();
        let cells = match cells.split_once('\t') {
            Some((_, notes)) if unknown => format!("-\t{notes}"),
            _ => cells,
        };
        let own = |tasks: i64| count(own.then_some(tasks));
        format!(
            "{day}\t{cells}\t{}\t{}\t{}\t{}\t{}\t{}\t{ratio}",
            self.merges,
            count(self.added()),
            count(self.deleted()),
            own(self.done),
            own(self.dropped),
            own(self.requested),
        )
    }

    /// Whether the day lacks every one of the `counted` runners, so its cost is unknown.
    fn unknown_day(&self, counted: usize) -> bool {
        counted > 0 && self.missing.len() == counted
    }

    fn json(&self) -> Value {
        json!({
            "cost_usd": self.cost(),
            "tokens": self.tokens.json(),
            "unpriced": self.unpriced.iter()
                .map(|(model, tokens)| json!({ "model": model, "tokens": tokens.json() }))
                .collect::<Vec<_>>(),
            "unknown": self.unknown,
        })
    }

    /// The cost cell and the notes cell of a text row.
    fn cells(&self) -> String {
        let cost = self
            .cost()
            .map_or_else(|| "-".to_owned(), |dollars| format!("${dollars:.6}"));
        let mut notes: Vec<_> = self
            .unpriced
            .iter()
            .map(|(model, tokens)| {
                format!(
                    "price missing for {model}: {}",
                    priory_factory::plural(
                        tokens.0.iter().sum::<i64>() as usize,
                        "token",
                        "tokens"
                    )
                )
            })
            .collect();
        if self.unknown > 0 {
            notes.push(format!(
                "tokens unknown for {}",
                priory_factory::plural(self.unknown as usize, "record", "records")
            ));
        }
        if !self.missing.is_empty() {
            let missing = self.missing.iter().cloned().collect::<Vec<_>>();
            notes.push(format!("no costs here yet from {}", missing.join(", ")));
        }
        if self.lines_unknown > 0 {
            notes.push(format!(
                "lines unknown for {}",
                priory_factory::plural(self.lines_unknown as usize, "merge", "merges")
            ));
        }
        let notes = if notes.is_empty() {
            "-".to_owned()
        } else {
            notes.join("; ")
        };
        format!("{cost}\t{notes}")
    }
}

impl Tokens {
    fn json(&self) -> Value {
        let [input, output, cache_read, cache_write, _] = self.0;
        json!({ "input": input, "output": output, "cache_read": cache_read,
                "cache_write": cache_write })
    }
}

/// The current window against the one before it, day by day, and the current window split by one
/// of `BY`.
pub struct Costs {
    by: String,
    windows: [(String, String, Total); 2],
    /// The local date each window starts on, as the days are keyed.
    since_days: [String; 2],
    days: BTreeMap<String, Total>,
    split: BTreeMap<String, Total>,
    /// With the split by task: each task's title and runners, and the tasks past `costs::COSTLIEST`.
    tasks: BTreeMap<String, (Option<String>, BTreeSet<String>)>,
    rest: Option<(usize, Total)>,
    /// Whether the tasks ended and requested are this report's: false for another runner's.
    own: bool,
    /// How many runners the report counts, so a day that lacks every one of them is unknown.
    counted: usize,
    /// Each split value and scorer with its runs' latest verdicts in the current window: pass, fail,
    /// error and not applicable.
    scores: Vec<(String, String, [i64; 4])>,
    /// Each spend cap, with what its window spent or the most an active task under it spent.
    caps: Vec<Value>,
    /// Each task held at a spend cap now.
    held: Vec<Value>,
    /// Each runner of the factory, when it was last seen and the time of its newest cost here.
    runners: Vec<Value>,
}

/// The current window, from `start` to `until`, and the previous one, from `previous` to `start`.
pub struct Window {
    until: String,
    start: String,
    previous: String,
}

/// The windows up to `now`. With no `since`, the current window starts this Monday at 00:00 local
/// time and the previous one is last week; otherwise the previous window has the current one's
/// length. Refuses a `since` that does not parse or does not start before `now`.
pub fn window(db: &Connection, since: Option<&str>, now: &str) -> Result<Window, String> {
    let row = |row: &rusqlite::Row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    };
    let (until, start, previous) = match since {
        None => db.query_row(
            "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1),
               strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'localtime', 'start of day', '-6 days',
                 'weekday 1', 'utc'),
               strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'localtime', 'start of day', '-6 days',
                 'weekday 1', '-7 days', 'utc')",
            [now],
            row,
        ),
        Some(since) => {
            let start = start(db, since, now)?;
            db.query_row(
                "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1), ?2,
                   strftime('%Y-%m-%dT%H:%M:%fZ', 2 * julianday(?2) - julianday(?1))",
                [now, &start],
                row,
            )
        }
    }
    .map_err(|error| error.to_string())?;
    match previous {
        Some(previous) if start < until || since.is_none() => Ok(Window {
            until,
            start,
            previous,
        }),
        _ => Err(format!(
            "--since {:?} does not start before now, or its previous window is out of range",
            since.unwrap_or_default()
        )),
    }
}

/// The priced records from `?1` to `?3`: each one's local day, whether it is from `?2` on, its
/// split value by `key` or, for another runner's, by `sent`, its model, whether it has tokens, its
/// five token counts and its runner, `?4` for this machine's own. Another runner's cost counts at
/// its record's own time: `inbox.time` is when it was sent.
pub(crate) fn priced(key: &str, sent: &str) -> String {
    format!(
        "SELECT date(trace.time, 'localtime'), trace.time >= ?2, {key},
           coalesce(json_extract(trace.event, '$.data.model'), '-'),
           json_extract(trace.event, '$.data.tokens') IS NOT NULL,
           coalesce(json_extract(trace.event, '$.data.tokens.input'), 0),
           coalesce(json_extract(trace.event, '$.data.tokens.output'), 0),
           coalesce(json_extract(trace.event, '$.data.tokens.cache_read'), 0),
           coalesce(json_extract(trace.event, '$.data.tokens.cache_write'), 0),
           coalesce(json_extract(trace.event, '$.data.tokens.cache_write_1h'), 0), ?4
         FROM trace
         LEFT JOIN tasks ON tasks.id = CAST(json_extract(trace.event, '$.data.task') AS INTEGER)
         LEFT JOIN runs ON runs.id = CAST(json_extract(trace.event, '$.data.run') AS INTEGER)
         WHERE trace.time >= ?1 AND trace.time < ?3
         AND (trace.type IN ('factory.handler.called', 'factory.summarizer.called',
             'factory.guide.called', 'factory.debate.turn_ended', 'factory.subagent.called')
           OR (trace.type = 'factory.step.ended'
           AND json_extract(trace.event, '$.data.decider') = 'model'
           AND json_extract(trace.event, '$.data.debate') IS NULL))
         UNION ALL
         SELECT date(json_extract(data, '$.time'), 'localtime'),
           json_extract(data, '$.time') >= ?2, {sent},
           coalesce(json_extract(data, '$.model'), '-'),
           json_extract(data, '$.tokens') IS NOT NULL,
           coalesce(json_extract(data, '$.tokens.input'), 0),
           coalesce(json_extract(data, '$.tokens.output'), 0),
           coalesce(json_extract(data, '$.tokens.cache_read'), 0),
           coalesce(json_extract(data, '$.tokens.cache_write'), 0),
           coalesce(json_extract(data, '$.tokens.cache_write_1h'), 0), json_extract(data, '$.runner')
         FROM inbox WHERE type = '{STEP_COST}'
         AND json_extract(data, '$.time') >= ?1 AND json_extract(data, '$.time') < ?3
         AND id NOT IN (SELECT id FROM trace)"
    )
}

/// The costs of model steps, handler calls and summarizer calls in `window` and the one before
/// it, priced from `prices`, with the merges of owned pull requests. Days are local, and also
/// count the lines merged and this machine's tasks ended and requested. With `machine`, one of
/// `runners`, only that runner's records and merges count.
pub fn costs(
    db: &Connection,
    prices: &BTreeMap<String, Price>,
    runners: &[String],
    window: &Window,
    by: &str,
    machine: Option<&str>,
) -> Result<Costs, String> {
    let key = match by {
        "workflow" => "coalesce(json_extract(trace.event, '$.data.workflow'), '-')",
        "agent" => {
            "CASE trace.type WHEN 'factory.handler.called' THEN 'handler'
               WHEN 'factory.summarizer.called' THEN 'summarizer'
               WHEN 'factory.guide.called' THEN 'guide'
               ELSE coalesce(runs.agent, '-') END"
        }
        "model" => "coalesce(json_extract(trace.event, '$.data.model'), '-')",
        "machine" => {
            "coalesce(json_extract(trace.event, '$.data.machine'),
               (SELECT name FROM runner WHERE id = 1), '-')"
        }
        // A guide of a pull request no task holds names its repository itself.
        "repo" => "coalesce(tasks.repo, json_extract(trace.event, '$.data.repo'), '-')",
        "lane" => "coalesce(tasks.lane, '-')",
        "task" => "coalesce(tasks.key, '-')",
        _ => return Err(format!("--by {by:?} is none of {}", BY.join(", "))),
    };
    // A cost message names its split values itself, and a machine it lacks by its runner.
    let sent = match by {
        "machine" => {
            "coalesce(json_extract(data, '$.machine'), json_extract(data, '$.runner'), '-')"
                .to_owned()
        }
        "task" => "coalesce(json_extract(data, '$.key'), '-')".to_owned(),
        _ => format!("coalesce(json_extract(data, '$.{by}'), '-')"),
    };
    let error = |error: rusqlite::Error| error.to_string();
    let Window {
        until,
        start,
        previous,
    } = window;
    let local_date = |at: &str| {
        db.query_row("SELECT date(?1, 'localtime')", [at], |row| row.get(0))
            .map_err(error)
    };
    let me = crate::runners::me(db).map_err(error)?;
    let runners = costs::runners(db, runners).map_err(error)?;
    let missing = costs::missing(db, &runners, machine, previous, until)?;
    let mut costs = Costs {
        by: by.to_owned(),
        windows: [
            (start.clone(), until.clone(), Total::default()),
            (previous.clone(), start.clone(), Total::default()),
        ],
        since_days: [local_date(start)?, local_date(previous)?],
        days: BTreeMap::new(),
        split: BTreeMap::new(),
        tasks: BTreeMap::new(),
        rest: None,
        own: machine.is_none() || machine == me.as_deref(),
        counted: machine.map_or(runners.len(), |_| 1),
        scores: Vec::new(),
        caps: Vec::new(),
        held: Vec::new(),
        runners,
    };
    for (day, runners) in missing {
        let at = usize::from(day < costs.since_days[0]);
        costs.windows[at].2.missing.extend(runners.iter().cloned());
        costs.days.entry(day).or_default().missing = runners;
    }
    let mut statement = db.prepare(&priced(key, &sent)).map_err(error)?;
    let mut rows = statement
        .query(params![previous, start, until, me])
        .map_err(error)?;
    while let Some(row) = rows.next().map_err(error)? {
        let (day, current, key, model, runner): (String, bool, String, String, Option<String>) = (
            row.get(0).map_err(error)?,
            row.get(1).map_err(error)?,
            row.get(2).map_err(error)?,
            row.get(3).map_err(error)?,
            row.get(10).map_err(error)?,
        );
        if machine.is_some_and(|machine| runner.as_deref() != Some(machine)) {
            continue;
        }
        let tokens = match row.get::<_, bool>(4).map_err(error)? {
            true => Some(Tokens([
                row.get(5).map_err(error)?,
                row.get(6).map_err(error)?,
                row.get(7).map_err(error)?,
                row.get(8).map_err(error)?,
                row.get(9).map_err(error)?,
            ])),
            false => None,
        };
        let tokens = tokens.as_ref();
        costs.windows[usize::from(!current)]
            .2
            .add(&model, tokens, prices);
        costs
            .days
            .entry(day)
            .or_default()
            .add(&model, tokens, prices);
        if current {
            if by == "task" {
                let machines = &mut costs.tasks.entry(key.clone()).or_default().1;
                machines.extend(runner);
            }
            costs
                .split
                .entry(key)
                .or_default()
                .add(&model, tokens, prices);
        }
    }
    if by == "task" {
        costs.costliest(db).map_err(error)?;
    }
    let merges = costs::landed(db, me.as_deref(), previous, until).map_err(error)?;
    for merge in merges {
        if machine.is_some_and(|machine| merge.runner.as_deref() != Some(machine)) {
            continue;
        }
        let current = merge.time >= *start;
        costs.windows[usize::from(!current)].2.merges += 1;
        let day = costs.days.entry(merge.day).or_default();
        day.merges += 1;
        match merge.lines {
            Some((added, deleted)) => {
                day.added += added;
                day.deleted += deleted;
            }
            None => day.lines_unknown += 1,
        }
        match day.landed.len() < costs::LANDED {
            true => day.landed.push((merge.pull_request, merge.title)),
            false => day.landed_more += 1,
        }
    }
    // A task counts once per generation: when it was requested, and when it ended.
    let mut statement = db
        .prepare(
            "SELECT date(at, 'localtime'), sum(kind = 'done'), sum(kind = 'dropped'),
               sum(kind = 'requested')
             FROM (SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ended) AS at, state AS kind FROM task_ends
               UNION ALL SELECT strftime('%Y-%m-%dT%H:%M:%fZ', created), 'requested' FROM task_ends
               UNION ALL SELECT strftime('%Y-%m-%dT%H:%M:%fZ', created), 'requested' FROM tasks
                 WHERE state NOT IN ('done', 'failed', 'dropped'))
             WHERE at >= ?1 AND at < ?2 GROUP BY 1",
        )
        .map_err(error)?;
    let tasks = statement
        .query_map([previous, until], |row| {
            Ok((
                row.get::<_, String>(0)?,
                [row.get::<_, i64>(1)?, row.get(2)?, row.get(3)?],
            ))
        })
        .and_then(Iterator::collect::<rusqlite::Result<Vec<_>>>)
        .map_err(error)?;
    for (day, [done, dropped, requested]) in tasks {
        let day = costs.days.entry(day).or_default();
        (day.done, day.dropped, day.requested) = (done, dropped, requested);
    }
    // A score names no model, so it takes its run's.
    let key = match by {
        "model" => {
            "coalesce((SELECT json_extract(step.event, '$.data.model') FROM trace AS step
               WHERE step.type = 'factory.step.ended'
                 AND json_extract(step.event, '$.data.run') = json_extract(trace.event, '$.data.run')
               ORDER BY step.seq DESC LIMIT 1), '-')"
        }
        _ => key,
    };
    let mut statement = db
        .prepare(&format!(
            "SELECT key, scorer, sum(verdict = 'pass'), sum(verdict = 'fail'),
               sum(verdict = 'error'), sum(verdict = 'not applicable')
             FROM (SELECT {key} AS key, json_extract(trace.event, '$.data.scorer') AS scorer,
               json_extract(trace.event, '$.data.verdict') AS verdict,
               row_number() OVER (PARTITION BY json_extract(trace.event, '$.data.run'),
                 json_extract(trace.event, '$.data.scorer') ORDER BY trace.seq DESC) AS latest
             FROM trace
             LEFT JOIN tasks ON tasks.id = CAST(json_extract(trace.event, '$.data.task') AS INTEGER)
             LEFT JOIN runs ON runs.id = CAST(json_extract(trace.event, '$.data.run') AS INTEGER)
             WHERE trace.type = 'factory.run.scored' AND trace.time >= ?1 AND trace.time < ?2)
             WHERE latest = 1 GROUP BY 1, 2 ORDER BY 1, 2"
        ))
        .map_err(error)?;
    costs.scores = statement
        .query_map([start, until], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                [row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?],
            ))
        })
        .and_then(Iterator::collect)
        .map_err(error)?;
    if by == "task" {
        let kept = &costs.split;
        costs.scores.retain(|(key, _, _)| kept.contains_key(key));
    }
    Ok(costs)
}

impl Costs {
    /// Adds each spend cap with what it spent, and each task held at one, as `spend::report` and
    /// `spend::held` read them.
    pub fn with_caps(mut self, caps: Vec<Value>, held: Vec<Value>) -> Self {
        self.caps = caps;
        self.held = held;
        self
    }

    /// Keeps the `costs::COSTLIEST` costliest tasks of the split, with their titles, and sums the
    /// others into `rest`.
    fn costliest(&mut self, db: &Connection) -> rusqlite::Result<()> {
        let ranked: Vec<String> = self
            .ranked()
            .into_iter()
            .map(|(key, _)| key.clone())
            .collect();
        let mut rest = (0, Total::default());
        for key in ranked.iter().skip(costs::COSTLIEST) {
            if let Some(total) = self.split.remove(key) {
                rest.0 += 1;
                rest.1.absorb(total);
            }
            self.tasks.remove(key);
        }
        self.rest = Some(rest);
        for (key, (title, _)) in &mut self.tasks {
            *title = costs::task_title(db, key)?;
        }
        Ok(())
    }

    /// The split's values in order: costliest first by task, else sorted.
    fn ranked(&self) -> Vec<(&String, &Total)> {
        let mut ranked: Vec<_> = self.split.iter().collect();
        if self.by == "task" {
            let dollars = |total: &Total| total.cost().unwrap_or(0.0);
            ranked.sort_by(|(_, a), (_, b)| dollars(b).total_cmp(&dollars(a)));
        }
        ranked
    }

    pub fn json(&self) -> Value {
        let window = |at: usize| {
            let (since, until, total) = &self.windows[at];
            let mut json = total.json();
            json["missing"] = json!(total.missing);
            json["since"] = json!(since);
            json["since_day"] = json!(self.since_days[at]);
            json["until"] = json!(until);
            json["merges"] = json!(total.merges);
            json
        };
        json!({
            "by": self.by,
            "current": window(0),
            "previous": window(1),
            "days": self.days.iter()
                .map(|(day, total)| total.day_json(day, self.counted, self.own))
                .collect::<Vec<_>>(),
            "split": self.ranked().into_iter().map(|(key, total)| {
                let mut json = total.json();
                json[&self.by] = json!(key);
                if let Some((title, machines)) = self.tasks.get(key) {
                    json["title"] = json!(title);
                    json["machines"] = json!(machines);
                }
                json
            }).collect::<Vec<_>>(),
            "split_rest": self.rest.as_ref().map(|(tasks, total)| {
                let mut json = total.json();
                json["tasks"] = json!(tasks);
                json
            }),
            "scores": self.scores.iter().map(|(key, scorer, [pass, fail, error, not_applicable])| {
                json!({ (&self.by): key, "scorer": scorer, "pass": pass, "fail": fail,
                        "error": error, "not_applicable": not_applicable })
            }).collect::<Vec<_>>(),
            "caps": self.caps,
            "held": self.held,
            "runners": self.runners,
        })
    }

    pub fn print(&self) {
        crate::state::emit("period\tsince\tuntil\tcost\tnotes\tmerges");
        for ((since, until, total), period) in self.windows.iter().zip(["current", "previous"]) {
            crate::state::emit(&format!(
                "{period}\t{since}\t{until}\t{}\t{}",
                total.cells(),
                total.merges
            ));
        }
        crate::state::emit("");
        crate::state::emit(
            "day\tcost\tnotes\tmerges\tadded\tdeleted\tdone\tdropped\trequested\tper_1k_added",
        );
        for (day, total) in &self.days {
            crate::state::emit(&total.day_row(day, self.counted, self.own));
        }
        crate::state::emit("");
        crate::state::emit(&format!("{}\tcost\tnotes", self.by));
        for (key, total) in self.ranked() {
            crate::state::emit(&format!("{key}\t{}", total.cells()));
        }
        if let Some((tasks, total)) = self.rest.as_ref().filter(|(tasks, _)| *tasks > 0) {
            let others = priory_factory::plural(*tasks, "other task", "other tasks");
            crate::state::emit(&format!("{others}\t{}", total.cells()));
        }
        crate::state::emit("");
        crate::state::emit(&format!(
            "{}\tscorer\tpass\tfail\terror\tnot_applicable",
            self.by
        ));
        for (key, scorer, [pass, fail, error, not_applicable]) in &self.scores {
            crate::state::emit(&format!(
                "{key}\t{scorer}\t{pass}\t{fail}\t{error}\t{not_applicable}"
            ));
        }
        if self.caps.is_empty() {
            return;
        }
        crate::state::emit("");
        crate::state::emit("cap\tperiod\tlimit\tspent");
        let usd = |value: &Value| {
            value
                .as_f64()
                .map_or("-".to_owned(), |usd| format!("${usd:.2}"))
        };
        for cap in &self.caps {
            let spent = match cap["task"].as_i64() {
                Some(task) => format!("{} by task {task}", usd(&cap["spent_usd"])),
                None => usd(&cap["spent_usd"]),
            };
            crate::state::emit(&format!(
                "{}\t{}\t{}\t{spent}",
                cap["scope"].as_str().unwrap_or_default(),
                cap["period"].as_str().unwrap_or_default(),
                usd(&cap["cap_usd"]),
            ));
        }
    }
}
