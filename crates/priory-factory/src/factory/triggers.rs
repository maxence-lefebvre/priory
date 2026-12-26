//! `triggers/<name>.toml`: an event source, its filter, holds and schedule.

use super::{ClosedIssues, Confidence, Intervention, Limits, Point, duration, max_running};
use schemars::JsonSchema;
use serde::de::{Deserializer, Error as _, IntoDeserializer};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

/// `triggers/<name>.toml` or `.yaml`: an event source, its filter and the workflow its events
/// start. The file name is the trigger's name.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "trigger")]
pub struct Trigger {
    /// `github`, `linear`, `linear.view`, `linear.project`, `sentry`, `honeycomb`, `intercom`, `cloudwatch`, `figma`, `slack` or `schedule`.
    pub source: String,
    /// The repository the trigger's tasks work in, a GitHub `owner/name` with no `.` or `..` name;
    /// the polled one for `github`.
    pub repo: Option<String>,
    /// The event that starts a task, such as `issues.labeled`; depends on `source`.
    #[serde(default)]
    pub on: String,
    /// The GitHub login whose review requests a `pull_request.review_requested` trigger polls.
    pub reviewer: Option<String>,
    /// The GitHub teams, as `org/team`, whose review requests start tasks for `reviewer` too.
    #[schemars(
        length(min = 1),
        inner(regex(pattern = r"^[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9_][A-Za-z0-9_-]*$"))
    )]
    pub teams: Option<Vec<String>>,
    /// The `[intake] github_tokens` entry whose token a `pull_request.review_requested` trigger
    /// searches with; the reviewer's own entry when unset.
    pub owner: Option<String>,
    /// The repositories, each `owner/name`, whose review requests a
    /// `pull_request.review_requested` trigger starts tasks for; every repository when unset.
    #[schemars(
        length(min = 1),
        inner(regex(
            pattern = r"^[A-Za-z0-9][A-Za-z0-9-]*/([A-Za-z0-9_][A-Za-z0-9_.-]*|\.[A-Za-z0-9_-][A-Za-z0-9_.-]*|\.\.[A-Za-z0-9_.-]+)$"
        ))
    )]
    pub repos: Option<Vec<String>>,
    /// The saved Linear view a `linear.view` trigger reads: its id, or the slug id ending its URL.
    pub view: Option<String>,
    /// The Linear project a `linear.project` trigger reads: its UUID or its slug id.
    pub project: Option<String>,
    /// The Slack channel id a `slack` trigger reads, such as `C0123`.
    pub channel: Option<String>,
    /// Values an event must have: `label` for GitHub, or `author` and `commenter` for a comment or
    /// review; `team`, `project` (its name or id), `label`, `state` for Linear; `assignee` (a user id or email)
    /// and `state` (a list of state types) for `linear.project`; `text` for Slack.
    pub filter: Option<BTreeMap<String, FilterValue>>,
    /// The workflow a matching event starts, by file name.
    pub workflow: String,
    /// Which events are the same work, such as `issue.number`; for a schedule, a fixed key.
    pub key: Option<String>,
    /// The band of its tasks.
    pub band: Option<String>,
    /// The lane of its tasks, `<team>/<theme>`; `lanes.toml` derives it when unset.
    pub lane: Option<String>,
    /// The labels of its tasks, such as `{ project = "oss" }`, which runner filters match.
    #[serde(default, deserialize_with = "crate::filters::labels")]
    #[schemars(
        with = "BTreeMap<String, String>",
        extend(
            "propertyNames" = { "pattern": "^[a-z0-9][a-z0-9_.-]*$" },
            "additionalProperties" = { "type": "string", "pattern": "^[A-Za-z0-9_.:/-]+$" }
        )
    )]
    pub labels: Option<BTreeMap<String, String>>,
    /// Whether the events of the first poll start tasks too.
    pub backfill: Option<bool>,
    /// Whether feedback on a merged or closed pull request starts a task too; a feedback trigger
    /// starts one only on an open pull request when unset.
    pub closed: Option<bool>,
    /// `run`: a task it starts on a Linear issue that is already completed or canceled runs; it
    /// settles before its first step when unset, unless the trigger admits closed issues.
    pub closed_issues: Option<ClosedIssues>,
    /// The local time of day a schedule fires, `HH:MM`.
    #[serde(default, deserialize_with = "time_of_day")]
    #[schemars(with = "String", regex(pattern = r"^([01]?[0-9]|2[0-3]):[0-5][0-9]$"))]
    pub at: Option<jiff::civil::Time>,
    /// The weekdays a schedule fires on; every day when unset.
    #[serde(default, deserialize_with = "weekdays")]
    #[schemars(
        with = "Vec<String>",
        length(min = 1),
        extend("items" = { "enum": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"] })
    )]
    pub days: Option<Vec<jiff::civil::Weekday>>,
    /// How often a schedule fires again after `at`, the same day; once a day when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub every: Option<Duration>,
    /// When a schedule's day of firings ends; the end of the day when unset.
    #[serde(default, deserialize_with = "until")]
    #[schemars(
        with = "String",
        regex(pattern = r"^(([01]?[0-9]|2[0-3]):[0-5][0-9]|0*[1-9][0-9]*[smhd])$")
    )]
    pub until: Option<Until>,
    /// The longest a schedule's firing may wait past its slot before it is skipped; never when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub late: Option<Duration>,
    /// The IANA zone `at` is read in, such as `Europe/Paris`; the machine's own when unset.
    #[serde(default, deserialize_with = "time_zone")]
    #[schemars(with = "String")]
    pub timezone: Option<jiff::tz::TimeZone>,
    /// What a schedule's firing tells the task it wakes.
    pub prompt: Option<String>,
    /// Files each task held, so it waits for a person or a condition before it starts.
    pub hold: Option<Hold>,
    /// Who answers its tasks' asks: `plan` or `hands-off`; a person when unset.
    pub intervention: Option<Intervention>,
    /// The agent that answers asks of a `hands-off` task: a `claude-code` agent with a `shared`
    /// session.
    pub lead: Option<String>,
    /// The lowest confidence at which the daemon answers an agent's ask with its own
    /// recommendation: `high` or `medium`; no ask is answered this way when unset.
    pub auto_answer: Option<Confidence>,
    /// Spend caps in dollars for the trigger's tasks.
    pub caps: Option<Limits>,
    /// Whether its tasks are a trial: each stops before its first irreversible step, records what
    /// that step would have done, and writes nothing.
    pub staged: Option<bool>,
    /// The most of its tasks that may have a live run at once; new starts past it wait.
    #[serde(default, deserialize_with = "max_running")]
    #[schemars(range(min = 1))]
    pub max_running: Option<u32>,
    /// A script of the factory that runs on each matching event before it becomes a task request,
    /// and can drop the request or change it.
    pub pre: Option<Pre>,
    /// One sentence on the outcome the trigger exists for. Its tasks' brief and the decision
    /// model at triage read it.
    #[schemars(length(min = 1))]
    pub intent: Option<String>,
    /// The cases that must create no ask and no write, each one line. Its tasks' brief and the
    /// decision model at triage read them.
    #[serde(default)]
    #[schemars(extend("items" = { "minLength": 1 }))]
    pub noop: Vec<String>,
    /// How long its journal keeps entries, and which other triggers' journals its runs may read.
    pub journal: Option<TriggerJournal>,
    /// The pool of `keep-busy.toml` its matching events fill, in place of requesting a task at once.
    pub pool: Option<String>,
    /// The decision point that may drop its requests as noise or set their band: `intake`.
    pub decision: Option<Point>,
    /// Folds a burst of its matching events into a leading start, a trailing start, or both.
    pub debounce: Option<crate::debounce::Debounce>,
}

impl Trigger {
    /// How long its journal keeps entries: 90 days when unset.
    pub fn keep(&self) -> Keep {
        self.journal
            .as_ref()
            .and_then(|journal| journal.keep)
            .unwrap_or(Keep::DEFAULT)
    }

    /// Whether a schedule's firing due at `scheduled` waited longer than `late` by `now`.
    pub fn expired(&self, scheduled: jiff::Timestamp, now: jiff::Timestamp) -> bool {
        self.late.is_some_and(|late| {
            now.as_second().saturating_sub(scheduled.as_second()) > late.as_secs() as i64
        })
    }

    /// Whether the trigger means to start tasks on closed Linear issues, given the issue's closed
    /// state `name`: it sets `closed_issues = "run"`, is a view, whose view decides, is a project
    /// trigger whose `state` filter is unset or names `completed` or `canceled`, or is a `linear`
    /// trigger whose `state` filter names `name`.
    pub fn admits_closed(&self, name: &str) -> bool {
        let state = self.filter.as_ref().and_then(|filter| filter.get("state"));
        let names = |wanted: &dyn Fn(&str) -> bool| match state {
            Some(FilterValue::One(value)) => wanted(value),
            Some(FilterValue::Any(values)) => values.iter().any(|value| wanted(value)),
            None => false,
        };
        self.closed_issues == Some(ClosedIssues::Run)
            || match self.source.as_str() {
                "linear.view" => true,
                "linear.project" => {
                    state.is_none() || names(&|kind| ["completed", "canceled"].contains(&kind))
                }
                "linear" => names(&|value| value == name),
                _ => false,
            }
    }

    /// The other triggers whose journals its runs may read.
    pub fn reads(&self) -> &[String] {
        self.journal
            .as_ref()
            .map_or(&[], |journal| journal.reads.as_slice())
    }
}

/// A trigger's `[journal]` table.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TriggerJournal {
    /// How many entries it keeps, such as `500`, or for how long, such as `90d`; `90d` when unset.
    /// A document keeps only its latest put.
    #[serde(default, deserialize_with = "keep")]
    #[schemars(with = "KeepSchema")]
    pub keep: Option<Keep>,
    /// Other triggers whose journals its runs may read, never write.
    #[serde(default)]
    pub reads: Vec<String>,
}

/// How long a journal keeps entries: the newest `Count`, or those written in the last `For`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Count(u32),
    For(Duration),
}

impl Keep {
    /// What a trigger keeps with no `keep`, and what a journal keeps before a write names one.
    pub const DEFAULT: Keep = Keep::For(Duration::from_secs(90 * 86_400));

    /// The keep a journal message carries: a count, or a duration such as `90d`.
    pub fn parse(value: &serde_json::Value) -> Option<Keep> {
        keep(value.clone()).ok().flatten()
    }

    /// The JSON a journal message carries, which `parse` reads back.
    pub fn to_value(self) -> serde_json::Value {
        match self {
            Keep::Count(count) => count.into(),
            Keep::For(kept) => format!("{}s", kept.as_secs()).into(),
        }
    }
}

#[derive(JsonSchema)]
#[serde(untagged)]
#[schemars(rename = "Keep")]
#[allow(dead_code)]
enum KeepSchema {
    Count(#[schemars(range(min = 1))] u32),
    For(#[schemars(regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))] String),
}

fn keep<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Keep>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Count(i64),
        Text(String),
    }
    match Raw::deserialize(input)? {
        Raw::Count(count) => u32::try_from(count)
            .ok()
            .filter(|count| *count >= 1)
            .map(|count| Some(Keep::Count(count)))
            .ok_or_else(|| {
                D::Error::custom(format!(
                    "`keep` is {count}: keep at least 1 entry, or give a duration such as 90d"
                ))
            }),
        Raw::Text(text) => duration(text.clone().into_deserializer())
            .map(|kept| kept.map(Keep::For))
            .map_err(|_: D::Error| {
                D::Error::custom(format!(
                    "`keep` is {text:?}: give a count of entries such as 500 or a duration such as 90d"
                ))
            }),
    }
}

/// What a trigger's filter takes for one key.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(untagged, expecting = "expected a string or a list of strings")]
pub enum FilterValue {
    One(String),
    /// Any of these. Only the `state` of a `linear.project` trigger takes a list.
    Any(Vec<String>),
}

impl FilterValue {
    /// The value, none for a list.
    pub fn one(&self) -> Option<&str> {
        match self {
            FilterValue::One(value) => Some(value),
            FilterValue::Any(_) => None,
        }
    }
}

impl PartialEq<FilterValue> for serde_json::Value {
    fn eq(&self, other: &FilterValue) -> bool {
        other.one().is_some_and(|value| self == value)
    }
}

/// A trigger's `[pre]` script. Priory execs `argv` with no shell, writes the event and the request
/// as JSON on its stdin, and reads its decision from its exit and stdout.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pre {
    /// The command and its arguments. The first is an executable file inside the factory folder.
    #[schemars(length(min = 1))]
    pub argv: Vec<String>,
    /// How long it may run, at most `60s`; 10 seconds when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub timeout: Option<Duration>,
    /// Environment variables copied from the process that runs it, beside `PATH`, `LANG` and
    /// `HOME`.
    #[serde(default)]
    pub env: Vec<String>,
    /// What a script that fails does with the request: `pass` publishes it unchanged, `drop`
    /// drops it. `pass` when unset.
    #[serde(default)]
    pub on_error: OnError,
}

impl Pre {
    /// The longest `timeout` a `pre` script may have.
    pub const MAX_TIMEOUT: Duration = Duration::from_secs(60);

    /// Its timeout, 10 seconds when unset.
    pub fn timeout(&self) -> Duration {
        self.timeout.unwrap_or(Duration::from_secs(10))
    }
}

/// What a failed `pre` script does with its request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OnError {
    /// The request is published unchanged, with `pre.failed`.
    #[default]
    Pass,
    /// The request is dropped.
    Drop,
}

/// Why a task is held, and the conditions that release it once all of them hold. With none, a
/// person does.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hold {
    /// Why the task waits, shown to a person.
    pub reason: String,
    /// An RFC 3339 instant, or a duration such as `2 hours` after the hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    /// Other tasks' ids, or Linear issues such as `ENG-7`: until each task ends and each issue is
    /// Done or Canceled. One value or a list.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "one_or_many"
    )]
    #[schemars(with = "Option<OneOrMany<After>>")]
    pub after: Vec<After>,
    /// Pull requests, `owner/name#42` or `42` in the task's repository: until each merges. One
    /// value or a list.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "one_or_many"
    )]
    #[schemars(with = "Option<OneOrMany<String>>")]
    pub merge: Vec<String>,
    /// Other tasks' ids: until every pull request of each merged, or it ended with none. A pull
    /// request closed without a merge does what `if_closed` says. One value or a list.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "one_or_many"
    )]
    #[schemars(with = "Option<OneOrMany<i64>>")]
    pub after_merge: Vec<i64>,
    /// What a pull request closed without a merge does: `release`, `drop` or `ask`, the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_closed: Option<String>,
    /// Until the task's Linear issue has no open blocker.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blockers: bool,
    /// Parks a task keyed by a pull request: a comment or review trigger's request for that pull
    /// request releases it, and the pull request's merge or close ends it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parked: bool,
    /// Until a commit is live in a GitHub environment, as its deployments say, then a delay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deployed: Option<Deployed>,
    /// Another task's id or key, such as `12` or `cli:login`: until that task waits on its open
    /// pull request. The task then starts from that task's branch, and its pull request goes into
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack_on: Option<After>,
}

/// A hold's `deployed`: until commit `commit`, or pull request `pull_request`'s merge commit, is
/// live in `environment` of `repo`, then `then` more.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Deployed {
    /// `owner/name`. The task's repository when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The commit, 7 to 40 hexadecimal digits. Give it or `pull_request`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// A pull request number in `repo`: its merge commit, once it merges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<u64>,
    /// The GitHub environment, such as `production`.
    pub environment: String,
    /// The delay after the deploy: none by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub then: Option<Then>,
    /// The days to wait for the deploy before a person is asked: 14 by default, at most 90.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub give_up_days: Option<u32>,
}

/// The delay after a deploy: a span such as `{ hours = 24 }`, or `"full_utc_day"`, which waits
/// until the next UTC day from 00:00 to 24:00 has passed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Then {
    Span(Span),
    Named(Named),
}

/// A delay by name.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Named {
    /// Until the next UTC day after the deploy, from 00:00 to 24:00, has passed.
    FullUtcDay,
}

/// A delay in days, hours and minutes, added together.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Span {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
}

impl std::str::FromStr for Then {
    type Err = String;

    /// `full_utc_day`, or a number with `m`, `h` or `d`, such as `24h`.
    fn from_str(text: &str) -> Result<Self, String> {
        if text == "full_utc_day" {
            return Ok(Self::Named(Named::FullUtcDay));
        }
        let refused =
            || format!("then takes full_utc_day or a span such as 30m, 24h or 2d, not {text:?}");
        let unit = text.chars().last().ok_or_else(refused)?;
        let value: u32 = text[..text.len() - unit.len_utf8()]
            .parse()
            .map_err(|_| refused())?;
        let mut span = Span::default();
        match unit {
            'm' => span.minutes = Some(value),
            'h' => span.hours = Some(value),
            'd' => span.days = Some(value),
            _ => return Err(refused()),
        }
        Ok(Self::Span(span))
    }
}

impl Deployed {
    /// The condition `--deployed REF --environment ENV [--then DELAY] [--give-up-days N]` names.
    /// `REF` is `owner/name@<sha>`, `owner/name#<number>`, `<sha>` or `#<number>`, the last two in
    /// the task's repository.
    pub fn from_flags(
        reference: &str,
        environment: String,
        then: Option<&str>,
        give_up_days: Option<&str>,
    ) -> Result<Self, String> {
        let (repo, what) = match reference.split_once(['@', '#']) {
            Some((repo, _)) if !repo.is_empty() => {
                (Some(repo.to_owned()), &reference[repo.len()..])
            }
            _ => (None, reference),
        };
        let mut deployed = Deployed {
            repo,
            environment,
            then: then.map(str::parse).transpose()?,
            give_up_days: give_up_days
                .map(|days| {
                    days.parse()
                        .map_err(|_| format!("--give-up-days takes a number of days, not {days:?}"))
                })
                .transpose()?,
            ..Deployed::default()
        };
        match what.strip_prefix('#') {
            Some(number) => {
                deployed.pull_request = Some(number.parse().map_err(|_| {
                    format!("--deployed takes owner/name@<sha> or owner/name#<number>, not {reference:?}")
                })?);
            }
            None => deployed.commit = Some(what.trim_start_matches('@').to_owned()),
        }
        Ok(deployed)
    }
}

impl Span {
    /// The whole span in minutes, saturating.
    pub fn minutes(&self) -> u64 {
        let part = |value: Option<u32>, scale: u64| u64::from(value.unwrap_or(0)) * scale;
        part(self.days, 1440) + part(self.hours, 60) + part(self.minutes, 1)
    }
}

/// What a hold's `after` waits for: another task to end, or a Linear issue to close. A task named
/// by its key, such as `cli:login`, deserializes as `Issue` and parses again as `Key`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum After {
    Task(i64),
    Issue(String),
    Key(String),
}

impl std::str::FromStr for After {
    type Err = String;

    /// A task id such as `12`, a task key such as `cli:login`, or a Linear issue key such as `ENG-7`.
    fn from_str(text: &str) -> Result<Self, String> {
        if let Ok(task) = text.parse() {
            return Ok(Self::Task(task));
        }
        if text.strip_prefix("cli:").is_some_and(|key| !key.is_empty()) {
            return Ok(Self::Key(text.to_owned()));
        }
        let issue = text
            .split_once('-')
            .filter(|(team, number)| {
                team.starts_with(|c: char| c.is_ascii_alphabetic())
                    && team.chars().all(|c| c.is_ascii_alphanumeric())
                    && !number.is_empty()
                    && number.chars().all(|c| c.is_ascii_digit())
            })
            .is_some();
        if !issue {
            return Err(format!(
                "after takes a task id, a task key such as cli:login or a Linear issue such as ENG-7, not {text:?}"
            ));
        }
        Ok(Self::Issue(text.to_ascii_uppercase()))
    }
}

/// One value, or a list of them; null reads as none, as the single values it replaced did.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
#[schemars(rename = "OneOrMany_{T}")]
enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

fn one_or_many<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(match Option::<OneOrMany<T>>::deserialize(deserializer)? {
        None => vec![],
        Some(OneOrMany::One(one)) => vec![one],
        Some(OneOrMany::Many(many)) => many,
    })
}

/// The end of a schedule's day of firings: a time of day, or a duration after `at`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Until {
    At(jiff::civil::Time),
    After(Duration),
}

fn until<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Until>, D::Error> {
    let text = String::deserialize(input)?;
    if let Ok(at) = jiff::civil::Time::strptime("%H:%M", &text) {
        return Ok(Some(Until::At(at)));
    }
    duration(text.clone().into_deserializer())
        .map(|after| after.map(Until::After))
        .map_err(|_: D::Error| {
            D::Error::custom(format!(
                "{text:?} is not a time of day such as \"18:00\" or a duration such as 8h"
            ))
        })
}

pub(crate) fn time_of_day<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<jiff::civil::Time>, D::Error> {
    let text = String::deserialize(input)?;
    jiff::civil::Time::strptime("%H:%M", &text)
        .map(Some)
        .map_err(|_| D::Error::custom(format!("{text:?} is not a time of day such as \"09:00\"")))
}

pub(crate) fn weekdays<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<Vec<jiff::civil::Weekday>>, D::Error> {
    use jiff::civil::Weekday::*;
    const NAMES: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let names = Vec::<String>::deserialize(input)
        .map_err(|_| D::Error::custom("`days` is not a list such as [\"mon\", \"fri\"]"))?;
    if names.is_empty() {
        return Err(D::Error::custom("`days` is empty, so it never fires"));
    }
    names
        .iter()
        .map(|name| match NAMES.iter().position(|day| day == name) {
            Some(index) => Ok([
                Monday, Tuesday, Wednesday, Thursday, Friday, Saturday, Sunday,
            ][index]),
            None => Err(D::Error::custom(format!(
                "{name:?} is not a day: use mon, tue, wed, thu, fri, sat or sun"
            ))),
        })
        .collect::<Result<_, _>>()
        .map(Some)
}

pub(crate) fn time_zone<'de, D: Deserializer<'de>>(
    input: D,
) -> Result<Option<jiff::tz::TimeZone>, D::Error> {
    let text = String::deserialize(input)?;
    jiff::tz::TimeZone::get(&text).map(Some).map_err(|_| {
        D::Error::custom(format!(
            "{text:?} is not a time zone such as \"Europe/Paris\""
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_firing_expires_only_past_late_counted_from_its_slot() {
        let trigger = |late: &str| -> Trigger {
            toml::from_str(&format!(
                "source = \"schedule\"\nat = \"09:00\"\nworkflow = \"w\"\n{late}"
            ))
            .unwrap()
        };
        let slot: jiff::Timestamp = "2026-11-19T08:00:00Z".parse().unwrap();
        let at = |now: &str| now.parse::<jiff::Timestamp>().unwrap();
        let late = trigger("late = \"1h\"\n");
        assert!(!late.expired(slot, at("2026-11-19T08:30:00Z")));
        assert!(!late.expired(slot, at("2026-11-19T09:00:00Z")));
        assert!(late.expired(slot, at("2026-11-19T10:00:00Z")));
        assert!(!trigger("").expired(slot, at("2026-11-26T08:00:00Z")));
    }
}
