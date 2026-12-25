//! The `[serve]`, `[webhooks.*]` and `[slack.shortcut]` tables.

use schemars::JsonSchema;
use serde::Deserialize;
use std::net::SocketAddr;

/// The HTTP server over the factory's state, in the daemon and in `priory serve`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Serve {
    /// The address and port to listen on; a loopback address unless `public` is set.
    #[serde(default = "listen")]
    #[schemars(with = "String")]
    pub listen: SocketAddr,
    /// The environment variable that holds the token clients send, never the token itself.
    #[serde(default = "token_env")]
    pub token_env: String,
    /// Whether to serve the web view's files as well as `/api`.
    #[serde(default = "web")]
    pub web: bool,
    /// Whether `listen` may be an address beyond this machine.
    #[serde(default)]
    pub public: bool,
    /// The browser extensions whose pages may write, by exact origin, such as
    /// `chrome-extension://<id>`. They still send the token.
    #[serde(default)]
    pub extension_origins: Vec<String>,
    /// Whether a token holder may watch a run's terminal, its screen with known secrets hidden, and
    /// type into it.
    #[serde(default)]
    pub terminal: Terminal,
    /// More environment variables whose values the terminal hides, besides the factory's secrets.
    #[serde(default)]
    pub redact_env: Vec<String>,
    /// The address a person opens the server at, such as `https://runner.example.ts.net:7390`,
    /// which links in a pull request body start with.
    pub url: Option<String>,
}

/// What the HTTP server lets a token holder do with a run's terminal.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Terminal {
    /// Read its screen at `GET /api/runs/{id}/screen`.
    #[default]
    Watch,
    /// Serve no screen.
    Off,
    /// Watch, and let a person take a run's keyboard and type into its pane.
    Type,
}

fn listen() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 7340))
}

pub(super) fn token_env() -> String {
    "PRIORY_TOKEN".to_owned()
}

fn web() -> bool {
    true
}

pub(super) fn yes() -> bool {
    true
}

impl Serve {
    /// Refuses `listen` beyond this machine unless the factory says `public = true`, and an
    /// extension origin that is not exactly a Chromium extension's.
    pub fn allows(&self, listen: SocketAddr) -> Result<(), String> {
        let id = |origin: &str| {
            origin
                .strip_prefix("chrome-extension://")
                .is_some_and(|id| {
                    id.len() == 32 && id.bytes().all(|byte| (b'a'..=b'p').contains(&byte))
                })
        };
        if let Some(url) = &self.url {
            let host = url
                .strip_prefix("https://")
                .or_else(|| url.strip_prefix("http://"));
            if host.is_none_or(|host| {
                host.is_empty()
                    || host.contains(|c: char| c.is_whitespace() || "?#\"<>".contains(c))
            }) {
                return Err(format!(
                    "`[serve] url` {url:?} is not an address: write it as https://host:port"
                ));
            }
        }
        if let Some(bad) = self.extension_origins.iter().find(|origin| !id(origin)) {
            return Err(format!(
                "`[serve] extension_origins` {bad} is not a Chromium extension's origin, \
                 `chrome-extension://` and its 32-letter id"
            ));
        }
        if listen.ip().is_loopback() || self.public {
            return Ok(());
        }
        Err(format!(
            "`[serve] listen` {listen} is beyond this machine: set `public = true` to serve it"
        ))
    }
}

/// The signed webhooks the HTTP server accepts, by source.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Webhooks {
    pub github: Option<GithubWebhook>,
    pub linear: Option<LinearWebhook>,
    pub sentry: Option<SentryWebhook>,
    pub figma: Option<FigmaWebhook>,
    pub cloudwatch: Option<CloudwatchWebhook>,
    pub honeycomb: Option<HoneycombWebhook>,
    pub intercom: Option<IntercomWebhook>,
}

/// GitHub webhooks, at `POST /hooks/github`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GithubWebhook {
    /// The environment variable that holds the webhook's secret, never the secret itself.
    #[serde(default = "secret_env")]
    pub secret_env: String,
}

/// Linear webhooks, at `POST /hooks/linear`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinearWebhook {
    /// The environment variable that holds the webhook's signing secret, never the secret itself.
    #[serde(default = "linear_secret_env")]
    pub secret_env: String,
}

/// Sentry issue webhooks, at `POST /hooks/sentry`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SentryWebhook {
    /// The environment variable that holds the integration's Client Secret, never the secret itself.
    #[serde(default = "sentry_secret_env")]
    pub secret_env: String,
}

/// Figma v2 webhooks, at `POST /hooks/figma`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FigmaWebhook {
    /// The environment variable that holds the passcode the webhook was created with, never the
    /// passcode itself.
    #[serde(default = "figma_secret_env")]
    pub secret_env: String,
}

/// CloudWatch alarm state changes, from an EventBridge API destination at `POST /hooks/cloudwatch`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CloudwatchWebhook {
    /// The environment variable that holds the API key value of the EventBridge connection, never
    /// the value itself.
    #[serde(default = "cloudwatch_secret_env")]
    pub secret_env: String,
}

/// Honeycomb alert webhooks, at `POST /hooks/honeycomb`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoneycombWebhook {
    /// The environment variable that holds the webhook recipient's Shared Secret, never the secret
    /// itself.
    #[serde(default = "honeycomb_secret_env")]
    pub secret_env: String,
}

/// Intercom conversation webhooks, at `POST /hooks/intercom`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntercomWebhook {
    /// The environment variable that holds the app's client secret, never the secret itself.
    #[serde(default = "intercom_secret_env")]
    pub secret_env: String,
    /// The workspace id, such as `a86dr8yl`, whose notifications Priory takes. Intercom sends an
    /// app's notifications from every workspace that installed it.
    pub workspace: String,
}

/// Slack features beyond its triggers.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Slack {
    pub shortcut: Option<SlackShortcut>,
}

/// The "Queue in Priory" message shortcut, which the intake receives over Slack's Socket Mode.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlackShortcut {
    /// The environment variable that holds the app-level token (`xapp-`), never the token itself.
    #[serde(default = "app_token_env")]
    pub token_env: String,
    /// The Slack user ids, such as `U0123ABCD`, allowed to queue a task; the shortcut refuses
    /// everyone else.
    pub users: Vec<String>,
}

pub(super) fn app_token_env() -> String {
    "SLACK_APP_TOKEN".to_owned()
}

pub(super) fn figma_secret_env() -> String {
    "FIGMA_WEBHOOK_PASSCODE".to_owned()
}

pub(super) fn cloudwatch_secret_env() -> String {
    "CLOUDWATCH_WEBHOOK_SECRET".to_owned()
}

pub(super) fn intercom_secret_env() -> String {
    "INTERCOM_CLIENT_SECRET".to_owned()
}

pub(super) fn honeycomb_secret_env() -> String {
    "HONEYCOMB_WEBHOOK_SECRET".to_owned()
}

pub(super) fn sentry_secret_env() -> String {
    "SENTRY_CLIENT_SECRET".to_owned()
}

pub(super) fn linear_secret_env() -> String {
    "PRIORY_LINEAR_WEBHOOK_SECRET".to_owned()
}

pub(super) fn secret_env() -> String {
    "PRIORY_GITHUB_WEBHOOK_SECRET".to_owned()
}
