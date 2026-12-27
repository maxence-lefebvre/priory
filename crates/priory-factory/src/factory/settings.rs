//! The top-level keys of `factory.toml` and its `[patterns]`, `[upgrade]`, `[telemetry]`,
//! `[notify]`, `[desk]`, `[sessions]`, `[search]` and `[log]` tables.

use super::{
    Asks, AutoAnswer, Autopilot, BatchDefaults, Caps, Cloud, Consult, Decisions, IntakeSettings,
    KeepRuns, Kit, Link, McpServer, MemoriesRepo, MemoryGate, Queue, Repo, RequestDefaults, Runs,
    Sandbox, Serve, Slack, Sweep, Webhooks, duration, links, time_of_day, time_zone, weekdays,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::{Deserializer, Error as _};
use std::collections::BTreeMap;
use std::time::Duration;

/// `factory.toml` or `factory.yaml`: the factory's name and the daemon's settings.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "factory.toml")]
pub struct Settings {
    /// The factory's name.
    pub name: String,
    /// The bands, highest first, when they are not the default ones.
    pub bands: Option<Vec<String>>,
    #[serde(default)]
    pub sweep: Sweep,
    #[serde(default)]
    pub queue: Queue,
    #[serde(default)]
    pub intake: IntakeSettings,
    #[serde(default)]
    pub memory: MemoryGate,
    /// The agent whose model reads a stalled run's screen; no handler runs without one.
    pub handler: Option<String>,
    /// How long a run goes without a hook event or a change on its pane before it counts as stalled.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub stalled: Option<Duration>,
    /// How long a done gate's checks may stay pending before the daemon asks a person.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub ci_timeout: Option<Duration>,
    /// How long a done gate may wait for its red base branch to turn green before the daemon asks
    /// a person.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub red_base_timeout: Option<Duration>,
    /// How long one git, gh or tmux command may run before Priory kills it.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub command_timeout: Option<Duration>,
    /// The project's gate: the command `priory gate` runs with `sh -c` in a task's worktree.
    pub gate: Option<String>,
    /// The scorer that grades a plan no person reads: a grade that leads to a model or code step
    /// of a task without `intervention = "plan"`. It can only refuse the grade.
    pub critic: Option<String>,
    /// The judge that reads a step's lessons before an approval step asks a person: a result that
    /// repeats one goes back to the agent once. It can only send the result back.
    pub pre_review: Option<String>,
    /// A writing guide, as a path relative to the factory folder. Priory appends its text to the
    /// system prompt of every agent it starts.
    pub writing: Option<String>,
    #[serde(default)]
    pub search: Search,
    #[serde(default)]
    pub review: Review,
    #[serde(default)]
    pub log: EventLog,
    pub telemetry: Option<Telemetry>,
    pub notify: Option<Notify>,
    #[serde(default)]
    pub desk: Desk,
    #[serde(default)]
    pub sessions: Sessions,
    pub serve: Option<Serve>,
    pub webhooks: Option<Webhooks>,
    pub slack: Option<Slack>,
    #[serde(default)]
    pub asks: Asks,
    #[serde(default)]
    pub autopilot: Autopilot,
    #[serde(default)]
    pub auto_answer: AutoAnswer,
    #[serde(default)]
    pub runs: Runs,
    #[serde(default)]
    pub keep: KeepRuns,
    pub request: Option<RequestDefaults>,
    pub batch: Option<BatchDefaults>,
    /// Irreversible commands and MCP tools on top of the built-in ones.
    #[serde(default)]
    pub guard: crate::guard::Guards,
    /// Terms no run may publish to the repositories it lists.
    #[serde(default, deserialize_with = "crate::private::private")]
    pub private: crate::private::Private,
    /// Autolinks, in order: each key a regex, each value an `https://` URL template whose `$1`
    /// names the regex's first group. An entry with a built-in link's regex replaces it.
    #[serde(default, deserialize_with = "links")]
    #[schemars(with = "BTreeMap<String, String>", extend("default" = {}))]
    pub links: Vec<Link>,
    pub kit: Option<Kit>,
    pub memories: Option<MemoriesRepo>,
    /// Spend caps in dollars for every task, and for each lane by its name.
    pub caps: Option<Caps>,
    #[serde(default)]
    pub cloud: Cloud,
    /// Recipes by repository, each key a GitHub `owner/name`: the commands the daemon runs in a
    /// task's worktree of that repository.
    #[serde(default)]
    pub repos: BTreeMap<String, Repo>,
    /// A decision model for each decision point that names one.
    #[serde(default)]
    pub decisions: Decisions,
    /// Who may consult which investigator, and the bounds of one consult.
    pub consult: Option<Consult>,
    /// What a person states about each MCP server an investigator names, by the server's name.
    #[serde(default)]
    pub mcp: BTreeMap<String, McpServer>,
    /// Each sandbox a workflow can turn on with `sandbox`, by its name.
    #[serde(default)]
    pub sandboxes: BTreeMap<String, Sandbox>,
    /// Each secret an agent or a step can get, by its name. The factory names the variable that
    /// holds it, never its value.
    #[serde(default)]
    pub secrets: BTreeMap<String, crate::secrets::Secret>,
    /// What a staged task's irreversible run holds in place of its agent's own credentials.
    pub staged: Option<crate::secrets::Staged>,
    /// Priory records Claude Code's and Codex's folder trust for the worktrees and clones it
    /// creates for the repositories the factory names, so no run stops on a trust dialog.
    #[serde(default)]
    pub trust_worktrees: bool,
    /// The daemon installs newer releases by itself; nothing is looked up or installed when unset.
    pub upgrade: Option<Upgrade>,
    #[serde(default)]
    pub patterns: Patterns,
    #[serde(default)]
    pub attention: Attention,
}

/// `[patterns]`: when a failure pattern shows on the desk.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Patterns {
    /// The fewest tasks an open pattern holds before the desk shows it; 2 when unset.
    #[serde(default, deserialize_with = "least")]
    #[schemars(range(min = 2))]
    pub least: Option<u32>,
}

/// The fewest tasks a pattern needs on the desk when `[patterns] least` is unset.
pub const PATTERN_LEAST: u32 = 2;

/// A `least` of at least two: one task is already its own `failed` or `blocked` row.
fn least<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u32>, D::Error> {
    match u32::deserialize(deserializer)? {
        count @ 0..=1 => Err(D::Error::custom(format!(
            "`least` is {count}: give at least 2, since one task is already its own desk row"
        ))),
        count => Ok(Some(count)),
    }
}

/// `[attention]`: when the daemon tells a person what a trigger's tasks cost them.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Attention {
    /// The share of the week's person-minutes past which a trigger's tasks that should have been
    /// no-ops post a report, once per trigger and week, such as `0.1`; no report when unset.
    #[schemars(range(min = 0.0, max = 1.0))]
    pub notice: Option<f64>,
    /// The person-minutes the week must total before a notice posts, so a quiet start of the week
    /// does not use it up; 60 when unset.
    #[schemars(range(min = 0.0))]
    pub notice_minutes: Option<f64>,
}

/// `[upgrade]`: which releases the daemon installs by itself, and when.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Upgrade {
    /// `patch` takes releases of the running major and minor version; `minor` takes releases of the
    /// running major version.
    pub channel: Channel,
    /// How often the daemon looks for a release; every hour when unset, and at least 10 minutes.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smh]$"))]
    pub every: Option<Duration>,
    /// When the daemon never upgrades, such as working hours; it may at any time when unset.
    pub not_during: Option<Quiet>,
    /// The systemd user units of the daemon and the intake, in that order.
    #[serde(default = "units")]
    pub units: [String; 2],
}

/// The units of the daemon and the intake that `contrib/systemd/` installs.
pub fn units() -> [String; 2] {
    ["priory-daemon", "priory-intake"].map(|unit| format!("{unit}.service"))
}

/// The releases the daemon installs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Patch,
    Minor,
}

/// The days and hours the daemon never upgrades in.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Quiet {
    /// When it starts, `HH:MM`.
    #[serde(deserialize_with = "time_of_day")]
    #[schemars(with = "String", regex(pattern = r"^([01]?[0-9]|2[0-3]):[0-5][0-9]$"))]
    pub from: Option<jiff::civil::Time>,
    /// When it ends, `HH:MM`; the next day when it is not after `from`.
    #[serde(deserialize_with = "time_of_day")]
    #[schemars(with = "String", regex(pattern = r"^([01]?[0-9]|2[0-3]):[0-5][0-9]$"))]
    pub until: Option<jiff::civil::Time>,
    /// The weekdays it starts on; every day when unset.
    #[serde(default, deserialize_with = "weekdays")]
    #[schemars(
        with = "Vec<String>",
        length(min = 1),
        extend("items" = { "enum": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"] })
    )]
    pub days: Option<Vec<jiff::civil::Weekday>>,
    /// The IANA zone of the hours, such as `Europe/Paris`; the machine's own when unset.
    #[serde(default, deserialize_with = "time_zone")]
    #[schemars(with = "String")]
    pub timezone: Option<jiff::tz::TimeZone>,
}

impl Quiet {
    /// Whether the daemon must not upgrade at `at`.
    pub fn hold(&self, at: jiff::Timestamp) -> bool {
        let zone = self
            .timezone
            .clone()
            .unwrap_or_else(jiff::tz::TimeZone::system);
        let now = at.to_zoned(zone);
        let on = |date: jiff::civil::Date| {
            self.days
                .as_ref()
                .is_none_or(|days| days.contains(&date.weekday()))
        };
        // Serde refuses hours without either.
        let (Some(from), Some(until)) = (self.from, self.until) else {
            return true;
        };
        let (date, time) = (now.date(), now.time());
        if from < until {
            return on(date) && from <= time && time < until;
        }
        (time >= from && on(date)) || (time < until && date.yesterday().is_ok_and(on))
    }
}

/// Where the daemon exports its trace records as OpenTelemetry spans.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Telemetry {
    /// The OTLP/HTTP base URL, such as `http://127.0.0.1:4318`; spans go to its `/v1/traces`.
    pub otlp: String,
    /// The environment variable that holds the headers each request carries, such as an API key,
    /// as `key1=value1,key2=value2` with URL-encoded values. Never the headers themselves.
    pub headers_env: Option<String>,
    /// The metric groups each process sends to the endpoint's `/v1/metrics`; none sends no metric.
    #[serde(default)]
    #[schemars(extend("items" = { "enum": ["process", "log", "runs", "intake", "work", "room"] }))]
    pub metrics: Vec<String>,
    /// How often a process samples its groups and sends one request, at least 10s; 60s when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub metrics_every: Option<Duration>,
    /// The data points a process sends per minute at most, over a rolling minute; 1000 when unset.
    #[schemars(range(min = 1))]
    pub metrics_cap: Option<u64>,
}

/// The metric groups a process can send, by name.
pub const METRIC_GROUPS: &[&str] = &["process", "log", "runs", "intake", "work", "room"];

/// The least `metrics_every`.
pub const METRICS_EVERY_LEAST: Duration = Duration::from_secs(10);

/// The least `every` of a sweep script.
pub const SCRIPT_EVERY_LEAST: Duration = Duration::from_secs(10);

/// The most days of a sweep script's `every`. SQLite's dates turn null far above it.
pub const SCRIPT_EVERY_MOST_DAYS: u64 = 36500;

/// Where the daemon tells a person that the desk's next item changed, besides Web Push.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Notify {
    /// Whether the daemon runs `notify-send` with the title of each new next item that is an ask
    /// or an alarm.
    #[serde(default)]
    pub desktop: bool,
}

/// How the desk tells a person again about what still waits on them.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Desk {
    /// How long an unacknowledged alarm waits before it notifies again, and an unacknowledged ask
    /// before its one repeat; 30 minutes when unset, and at least 1 minute.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub repeat: Option<Duration>,
}

/// How the daemon answers a dialog that holds a run's prompts back.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sessions {
    /// How Claude Code resumes a session it offers to resume from a summary; `summary` when unset.
    pub resume: Option<Resume>,
    /// How long a dialog may hold a run's prompts back before the daemon ends the run and blocks
    /// its task; 1 hour when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub dialog_timeout: Option<Duration>,
}

/// How a resumed Claude Code session that is old and large starts again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Resume {
    /// From a summary of the session, which costs far fewer tokens.
    #[default]
    Summary,
    /// The full session as it was, which keeps every file and output the agent read.
    Full,
}

/// How long a dialog may hold a run's prompts back when `[sessions] dialog_timeout` is unset.
pub const DIALOG_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// How long a review limit holds before the desk shows it, when `[queue] review_limit_notice` is
/// unset.
pub const REVIEW_LIMIT_NOTICE: Duration = Duration::from_secs(24 * 60 * 60);

/// The repeat time of the desk when `[desk] repeat` is unset.
pub const DESK_REPEAT: Duration = Duration::from_secs(30 * 60);

/// How tasks are found: who writes their TL;DR, and whether search compares embeddings too.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Search {
    /// The agent whose model writes a new task's TL;DR; no summarizer runs without one.
    pub tldr: Option<String>,
    /// Whether search compares embeddings of TL;DRs as well as keywords.
    #[serde(default)]
    pub embeddings: bool,
    /// The embedding model Priory runs in process, a Hugging Face repository.
    pub model: Option<String>,
    /// A command that reads text on stdin and prints a JSON array of floats, instead of `model`.
    pub command: Option<String>,
}

/// What a review in the web view uses.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Review {
    /// The agent whose model and effort write a pull request's review guide, `haiku` when unset.
    pub guide: Option<String>,
}

/// Where the event log lives: herdr-bus's file on this machine, or a Postgres database that
/// several machines share.
#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventLog {
    #[serde(default)]
    pub backend: Backend,
    /// The environment variable that holds the Postgres connection string, `PRIORY_LOG_URL`
    /// unless named: the file never holds the string itself.
    pub url_env: Option<String>,
    /// How long one Postgres call may wait on the database before the log counts as unreachable;
    /// 10 seconds when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub timeout: Option<Duration>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Backend {
    #[default]
    HerdrBus,
    Postgres,
}

impl EventLog {
    /// The environment variable that holds the Postgres connection string.
    pub fn url_env(&self) -> &str {
        self.url_env.as_deref().unwrap_or("PRIORY_LOG_URL")
    }

    /// Whether this process cannot reach the log for want of its connection string, as in a run,
    /// which starts without `url_env`.
    pub fn url_unset(&self) -> bool {
        self.backend == Backend::Postgres && std::env::var_os(self.url_env()).is_none()
    }

    /// How long one Postgres call may wait on the database.
    pub fn timeout(&self) -> Duration {
        self.timeout.unwrap_or(Duration::from_secs(10))
    }
}

/// The embedding model when `[search]` names neither a model nor a command.
pub const MODEL: &str = "sentence-transformers/all-MiniLM-L6-v2";

/// What embeds a TL;DR.
#[derive(Debug, Clone, PartialEq)]
pub enum Embedder {
    Model(String),
    Command(String),
}

impl Search {
    /// The embedder, when embeddings are on.
    pub fn embedder(&self) -> Option<Embedder> {
        if !self.embeddings {
            return None;
        }
        Some(match (&self.command, &self.model) {
            (Some(command), _) => Embedder::Command(command.clone()),
            (None, model) => Embedder::Model(model.as_deref().unwrap_or(MODEL).to_owned()),
        })
    }
}
