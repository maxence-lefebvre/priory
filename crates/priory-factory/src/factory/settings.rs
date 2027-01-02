//! The top-level keys of `factory.toml` and its `[patterns]`, `[upgrade]`, `[telemetry]`,
//! `[notify]`, `[desk]`, `[sessions]`, `[search]` and `[log]` tables.

use super::{
    Asks, AutoAnswer, Autopilot, BatchDefaults, Caps, Cloud, Consult, Decisions, IntakeSettings,
    KeepRuns, Kit, Link, McpServer, MemoriesRepo, MemoryGate, Preview, Queue, Repo,
    RequestDefaults, Runs, Sandbox, Serve, Slack, Sweep, Webhooks, duration, links, time_of_day,
    time_zone, weekdays,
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
    /// The bands, highest first; `["blocker", "now", "today", "later"]` when unset.
    pub bands: Option<Vec<String>>,
    /// How the daemon frees room; the built-in worktree sweep alone when unset.
    #[serde(default)]
    pub sweep: Sweep,
    /// How the queue orders and holds tasks.
    #[serde(default)]
    pub queue: Queue,
    /// How the intake treats a failing poll; it reports one after 15 minutes when unset.
    #[serde(default)]
    pub intake: IntakeSettings,
    /// How long a gated command waits for memory; no limit when unset.
    #[serde(default)]
    pub memory: MemoryGate,
    /// The agent whose model reads a stalled run's screen; no handler runs without one. It needs
    /// `harness = "claude-code"`.
    pub handler: Option<String>,
    /// How long a run goes without a hook event or a change on its pane before it counts as
    /// stalled; `"10m"` when unset. A stalled run gets a `stall` report on the desk, with or
    /// without `handler`.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub stalled: Option<Duration>,
    /// How long a done gate's checks may stay pending at one head before the daemon ends the gate
    /// and asks a person; `"1h"` when unset, and at least `"10m"`. Three times its value bounds
    /// their pending time across all heads.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub ci_timeout: Option<Duration>,
    /// How long a done gate may wait for its red base branch to turn green before the daemon ends
    /// the gate and asks a person; `"4h"` when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub red_base_timeout: Option<Duration>,
    /// How long one `git`, `gh` or `tmux` command may run before Priory kills it; `"5m"` when
    /// unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub command_timeout: Option<Duration>,
    /// The project's check, such as its tests: the command `priory gate` runs with `sh -c` in a
    /// task's worktree. Without it, no step can name the `gate-passed` proof.
    pub gate: Option<String>,
    /// The scorer on `result` that grades a plan no person reads: a `red`, `yellow` or `green`
    /// outcome that leads to a model or code step, of a task without `intervention = "plan"`. It
    /// can only refuse the plan. Without it, such a plan moves on unread.
    pub critic: Option<String>,
    /// The judge scorer that reads the lessons kept for an approval step before that step asks a
    /// person: a result that repeats one goes back to the agent once, with the lessons. It never
    /// approves anything. Without it, an approval ask reaches the desk unreviewed.
    pub pre_review: Option<String>,
    /// A writing guide, as a path relative to the factory folder. Priory appends its text to the
    /// system prompt of every agent it starts; agents get only their own prompt when unset.
    /// `priory check` refuses a missing file and warns past 4096 bytes.
    pub writing: Option<String>,
    /// How tasks are found; keyword search with no summarizer when unset.
    #[serde(default)]
    pub search: Search,
    /// What a review in the web view uses; guides written by `haiku` when unset.
    #[serde(default)]
    pub review: Review,
    /// Where the event log lives; herdr-bus's file on this machine when unset.
    #[serde(default)]
    pub log: EventLog,
    /// Where trace records go; no export when unset.
    pub telemetry: Option<Telemetry>,
    /// Notifications besides Web Push; no desktop notification when unset.
    pub notify: Option<Notify>,
    /// How the desk tells a person again about what still waits on them.
    #[serde(default)]
    pub desk: Desk,
    /// Which parts of its passes the daemon skips while they have nothing new to read; each pass
    /// runs every part when unset.
    #[serde(default)]
    pub daemon: Daemon,
    /// How the daemon answers a dialog that holds a run's prompts back; a resume from the summary
    /// and a 1 hour hold when unset.
    #[serde(default)]
    pub sessions: Sessions,
    /// The HTTP server over the factory's state; nothing listens when unset.
    pub serve: Option<Serve>,
    /// A person's preview of a task's app; none runs when unset.
    pub preview: Option<Preview>,
    /// The signed webhooks the server takes, which need `[serve]`; no webhook is taken when unset.
    pub webhooks: Option<Webhooks>,
    /// The Slack message shortcut; none when unset.
    pub slack: Option<Slack>,
    /// What happens to the answer of an ask from outside Priory; answers are only stored when
    /// unset.
    #[serde(default)]
    pub asks: Asks,
    /// What `priory autopilot` may approve, and the zone of its end; no plan is approved, in the
    /// machine's zone, when unset.
    #[serde(default)]
    pub autopilot: Autopilot,
    /// How the daemon checks the asks it answers by a task's `auto_answer` level; one eligible ask
    /// in 10 goes to a person when unset.
    #[serde(default)]
    pub auto_answer: AutoAnswer,
    /// What the daemon runs when a run starts; no command when unset.
    #[serde(default)]
    pub runs: Runs,
    /// How many kept runs a runner holds, and for how long; 2 kept runs, each for 8 hours, when
    /// unset.
    #[serde(default)]
    pub keep: KeepRuns,
    /// When a task that waits for room moves to a runner that has some; no task moves when unset.
    /// A runner file's own `[moves]` replaces it for that machine. Set it only once every machine
    /// of the factory runs this release, view-only ones too: an older release refuses the unknown
    /// key and so the whole factory.
    pub moves: Option<super::Moves>,
    /// The defaults of `priory add` and `POST /api/request`; `priory add` needs `--workflow` when
    /// unset.
    pub request: Option<RequestDefaults>,
    /// How `priory batch add` plans batches; `priory batch add` is refused when unset.
    pub batch: Option<BatchDefaults>,
    /// Irreversible commands and MCP tools the tool guard denies on top of the built-in ones; the
    /// built-in guards alone when unset.
    #[serde(default)]
    pub guard: crate::guard::Guards,
    /// Terms no run may publish to the repositories it lists; no term is private when unset.
    #[serde(default, deserialize_with = "crate::private::private")]
    pub private: crate::private::Private,
    /// Autolinks, in order: each key a regex, each value an `https://` URL template whose `$1`
    /// names the regex's first group. An entry with a built-in link's regex replaces it; the
    /// built-in `#n` link alone when unset.
    #[serde(default, deserialize_with = "links")]
    #[schemars(with = "BTreeMap<String, String>", extend("default" = {}))]
    pub links: Vec<Link>,
    /// The kit repository whose skills, instructions and memories every run gets, before the
    /// factory's own.
    pub kit: Option<Kit>,
    /// The memories repository whose memories every run gets, after the kit's and before the
    /// factory's own.
    pub memories: Option<MemoriesRepo>,
    /// Spend caps in dollars for every task and for each lane by its name, and usage caps in
    /// percent of the Claude plan; no cap when unset.
    pub caps: Option<Caps>,
    /// Which Claude account of its runner each run starts on; the daemon's own when unset.
    #[serde(default)]
    pub accounts: super::Accounts,
    /// The bounds of cloud runs; 4 cloud runs at once and 10 sessions per task when unset.
    #[serde(default)]
    pub cloud: Cloud,
    /// Recipes by repository, each key a GitHub `owner/name`: the commands the daemon runs in a
    /// task's worktree of that repository, with its cloud opt-in and cloud setup script; no recipe
    /// runs when unset.
    #[serde(default)]
    pub repos: BTreeMap<String, Repo>,
    /// A decision model for each decision point that names one; no decision model when unset.
    #[serde(default)]
    pub decisions: Decisions,
    /// Who may consult which investigator, and the bounds of one consult; no agent consults when
    /// unset.
    pub consult: Option<Consult>,
    /// What a person states about each MCP server or connector an investigator names, by its name.
    #[serde(default)]
    pub mcp: BTreeMap<String, McpServer>,
    /// Each sandbox, a jail a workflow can turn on with `sandbox` to start its agents in, by its
    /// name; no sandbox when unset.
    #[serde(default)]
    pub sandboxes: BTreeMap<String, Sandbox>,
    /// Each secret an agent or a step can get, by its name. The factory names the variable that
    /// holds it, never its value. No secret when unset.
    #[serde(default)]
    pub secrets: BTreeMap<String, crate::secrets::Secret>,
    /// The secrets a staged task's irreversible run gets in place of its agent's own credentials;
    /// it holds its agent's credentials when unset.
    pub staged: Option<crate::secrets::Staged>,
    /// Priory records Claude Code's, Codex's and direnv's folder trust for the worktrees and clones
    /// it creates for the repositories the factory names, so no run stops on a trust dialog. When
    /// the worktree has an `.envrc` that passes the check against the commit the task started from
    /// or the default branch, and `direnv` is installed, the run starts in its environment. False
    /// when unset: a person trusts each folder by hand.
    #[serde(default)]
    pub trust_worktrees: bool,
    /// The daemon installs newer releases by itself; nothing is looked up or installed when unset.
    pub upgrade: Option<Upgrade>,
    /// When a failure pattern shows on the desk, and whether review comments judge steps; from 2
    /// tasks, and no comment verdicts, when unset.
    #[serde(default)]
    pub patterns: Patterns,
    /// When the daemon tells a person what a trigger's tasks cost them.
    #[serde(default)]
    pub attention: Attention,
}

/// `[patterns]`: when a failure pattern shows on the desk, and whether review comments judge steps.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Patterns {
    /// The fewest tasks an open pattern holds before the desk and `priory patterns` show it; 2 when
    /// unset. One task is already its own `failed` or `blocked` row, so `priory check` refuses 0
    /// and 1.
    #[serde(default, deserialize_with = "least")]
    #[schemars(range(min = 2))]
    pub least: Option<u32>,
    /// A person's review comment that says a task's work was wrong labels the step that wrote it
    /// `commented-wrong`, which `find`, `priory draw --since` and `priory improve evidence` read;
    /// false when unset: comments judge no step.
    #[serde(default)]
    pub comments: bool,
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
    /// The share of the week's person-minutes past which the tasks of one trigger that should have
    /// been no-ops post one `attention` report, once per trigger and week, such as `0.1`; no report
    /// when unset.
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
    /// running major version. Neither takes a pre-release or an older version.
    pub channel: Channel,
    /// How often the daemon looks for a release; every hour when unset, and at least 10 minutes.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smh]$"))]
    pub every: Option<Duration>,
    /// When the daemon never upgrades, such as working hours; it may at any time when unset.
    pub not_during: Option<Quiet>,
    /// The systemd user units of the daemon and the intake, in that order;
    /// `["priory-daemon.service", "priory-intake.service"]` when unset.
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
    /// The weekdays it starts on, from `mon` to `sun`; every day when unset.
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
    /// as `key1=value1,key2=value2` with URL-encoded values; no headers when unset. Never the
    /// headers themselves. The daemon refuses to start when it is unset, empty or malformed.
    /// `priory check` refuses a value that is not a variable name. No run, hook, `.envrc` or
    /// command the daemon starts gets the variable, even under its standard name. An agent gets it
    /// only through a secret it names whose `env` and `as` both name the variable. Screens hide its
    /// value.
    pub headers_env: Option<String>,
    /// The metric groups each process sends to the endpoint's `/v1/metrics`: `process`, `log`,
    /// `runs`, `intake`, `work` and `room`. None when unset: no metric is sent. `PRIORY_METRICS`
    /// replaces it for one process.
    #[serde(default)]
    #[schemars(extend("items" = { "enum": ["process", "log", "runs", "intake", "work", "room"] }))]
    pub metrics: Vec<String>,
    /// How often a process samples its groups and sends one request, at least 10s; 60s when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub metrics_every: Option<Duration>,
    /// The data points a process sends per minute at most, over a rolling minute, at least 1; 1000
    /// when unset.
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
    /// Whether the daemon runs `notify-send` with the title of each new next item on the desk that
    /// is an ask or an alarm; false when unset.
    #[serde(default)]
    pub desktop: bool,
}

/// How the desk tells a person again about what still waits on them.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Desk {
    /// How long an unacknowledged alarm waits before it notifies again, each time, and an
    /// unacknowledged ask
    /// before its one repeat; 30 minutes when unset, and at least 1 minute.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub repeat: Option<Duration>,
}

/// Which parts of its passes the daemon skips while they have nothing new to read.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Daemon {
    /// Whether a pass skips each part, such as the repeats of the desk's items, while no table it
    /// read changed since it last ran and its next due time has not come. Every 30 seconds a pass
    /// runs every part, and logs each one that found work the passes before it skipped. False
    /// when unset.
    #[serde(default)]
    pub skip_quiet: bool,
}

/// How the daemon answers a dialog that holds a run's prompts back.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sessions {
    /// How Claude Code resumes a session it offers to resume from a summary: from the summary, or
    /// the full session as it was; `summary` when unset.
    pub resume: Option<Resume>,
    /// How long a dialog may hold a run's prompts back before the daemon ends the run and blocks
    /// its task; `"1h"` when unset.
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
    /// The agent whose model writes a new task's TL;DR; no summarizer runs without one. It needs
    /// `harness = "claude-code"`.
    pub tldr: Option<String>,
    /// Whether search compares embeddings of TL;DRs as well as keywords; false when unset.
    #[serde(default)]
    pub embeddings: bool,
    /// The embedding model Priory runs in process, a Hugging Face repository;
    /// `sentence-transformers/all-MiniLM-L6-v2` when unset.
    pub model: Option<String>,
    /// A command that reads text on stdin and prints a JSON array of floats, instead of `model`.
    pub command: Option<String>,
}

/// What a review in the web view uses.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Review {
    /// The agent whose `model` and `effort` write a pull request's review guide; `haiku` with the
    /// harness's default effort when unset. It needs `harness = "claude-code"`. Its other keys are
    /// unused: the run has no tools, no MCP server and no secret.
    pub guide: Option<String>,
}

/// Where the event log lives: herdr-bus's file on this machine, or a Postgres database that
/// several machines share.
#[derive(Debug, Default, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventLog {
    /// The store; `herdr-bus` when unset. `herdr-bus` is the SQLite file `HERDR_BUS_DB` names.
    /// `postgres` is a database several machines share, and needs a `priory` built with
    /// `--features postgres`.
    #[serde(default)]
    pub backend: Backend,
    /// The environment variable that holds the Postgres connection string, a libpq URL such as
    /// `postgresql://user:password@host/db`; `PRIORY_LOG_URL` when unset. The file never holds the
    /// string itself.
    pub url_env: Option<String>,
    /// How long one Postgres call may wait on the database before the log counts as unreachable;
    /// 10 seconds when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub timeout: Option<Duration>,
    /// Whether a page of another runner's task reads that task's prompts, scores, compactions
    /// and costs from its runner over the log, while a person has the page open; false when
    /// unset. A runner answers only when its own factory sets it. An older release refuses a
    /// factory that sets it, so set it once every machine runs this one.
    #[serde(default)]
    pub task_details: bool,
    /// Whether a page of another runner's task shows that runner's live screen, read over the
    /// log with its secrets hidden as `[serve] terminal = "watch"` hides them, while a person has
    /// the page open; false when unset. The log keeps each screen it carries. An older release
    /// refuses a factory that sets it, so set it once every machine runs this one.
    #[serde(default)]
    pub task_screens: bool,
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
