//! The `[serve]`, `[webhooks.*]` and `[slack.shortcut]` tables.

use schemars::JsonSchema;
use serde::Deserialize;
use std::net::SocketAddr;

/// The HTTP server over the factory's state, in the daemon and in `priory serve`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Serve {
    /// The IP address and port to listen on, a loopback address unless `public` is set;
    /// `127.0.0.1:7340` when unset. A host name is refused.
    #[serde(default = "listen")]
    #[schemars(with = "String")]
    pub listen: SocketAddr,
    /// The environment variable that holds the token clients send, never the token itself;
    /// `PRIORY_TOKEN` when unset.
    #[serde(default = "token_env")]
    pub token_env: String,
    /// Whether to serve the web view's files as well as `/api`; true when unset. `false` serves
    /// only `/api`.
    #[serde(default = "web")]
    pub web: bool,
    /// Whether `listen` may be an address beyond this machine; false when unset.
    #[serde(default)]
    pub public: bool,
    /// The browser extensions whose pages may write, each an exact origin: `chrome-extension://`
    /// and the extension's 32-letter id, such as the GitHub extension's. They still send the token.
    /// `priory check` refuses any other value. None when unset.
    #[serde(default)]
    pub extension_origins: Vec<String>,
    /// What a token holder may do with a run's terminal; `watch` when unset. `watch` serves its
    /// screen, with known secrets hidden, at `/api/runs/{id}/screen`; `type` also lets a token
    /// holder take its keyboard and type into it, past the tool guard; `off` serves none.
    #[serde(default)]
    pub terminal: Terminal,
    /// More environment variables whose values the screen hides, besides the token and the
    /// factory's other secrets; none when unset. Evidence is also searched for their values.
    #[serde(default)]
    pub redact_env: Vec<String>,
    /// The address a person opens the server at, `http://` or `https://` and a host, such as
    /// `https://runner.example.ts.net:7340`. The Evidence section of a pull request body links each
    /// item to the task page under it; without it, the section holds captions alone. `priory check`
    /// refuses another shape with `` `[serve] url` "<url>" is not an address: write it as
    /// https://host:port ``.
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
    /// GitHub webhooks, at `POST /hooks/github`.
    pub github: Option<GithubWebhook>,
    /// Linear webhooks, at `POST /hooks/linear`.
    pub linear: Option<LinearWebhook>,
    /// Sentry issue webhooks, at `POST /hooks/sentry`.
    pub sentry: Option<SentryWebhook>,
    /// Figma v2 webhooks, at `POST /hooks/figma`.
    pub figma: Option<FigmaWebhook>,
    /// CloudWatch alarm state changes, at `POST /hooks/cloudwatch`.
    pub cloudwatch: Option<CloudwatchWebhook>,
    /// Honeycomb alert webhooks, at `POST /hooks/honeycomb`.
    pub honeycomb: Option<HoneycombWebhook>,
    /// Intercom conversation webhooks, at `POST /hooks/intercom`.
    pub intercom: Option<IntercomWebhook>,
}

/// GitHub webhooks, at `POST /hooks/github`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GithubWebhook {
    /// The environment variable that holds the webhook's secret, never the secret itself;
    /// `PRIORY_GITHUB_WEBHOOK_SECRET` when unset.
    #[serde(default = "secret_env")]
    pub secret_env: String,
}

/// Linear webhooks, at `POST /hooks/linear`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinearWebhook {
    /// The environment variable that holds the webhook's signing secret, never the secret itself;
    /// `PRIORY_LINEAR_WEBHOOK_SECRET` when unset.
    #[serde(default = "linear_secret_env")]
    pub secret_env: String,
}

/// Sentry issue webhooks, at `POST /hooks/sentry`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SentryWebhook {
    /// The environment variable that holds the Sentry integration's Client Secret, never the secret
    /// itself; `SENTRY_CLIENT_SECRET` when unset.
    #[serde(default = "sentry_secret_env")]
    pub secret_env: String,
}

/// Figma v2 webhooks, at `POST /hooks/figma`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FigmaWebhook {
    /// The environment variable that holds the passcode the Figma webhook was created with, never
    /// the passcode itself; `FIGMA_WEBHOOK_PASSCODE` when unset.
    #[serde(default = "figma_secret_env")]
    pub secret_env: String,
}

/// CloudWatch alarm state changes, from an EventBridge API destination at `POST /hooks/cloudwatch`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CloudwatchWebhook {
    /// The environment variable that holds the value of the EventBridge connection's API key,
    /// `X-Priory-Webhook-Token`, never the value itself; `CLOUDWATCH_WEBHOOK_SECRET` when unset.
    #[serde(default = "cloudwatch_secret_env")]
    pub secret_env: String,
}

/// Honeycomb alert webhooks, at `POST /hooks/honeycomb`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoneycombWebhook {
    /// The environment variable that holds the Honeycomb webhook recipient's Shared Secret, never
    /// the secret itself; `HONEYCOMB_WEBHOOK_SECRET` when unset.
    #[serde(default = "honeycomb_secret_env")]
    pub secret_env: String,
}

/// Intercom conversation webhooks, at `POST /hooks/intercom`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntercomWebhook {
    /// The environment variable that holds the Intercom app's client secret, never the secret
    /// itself; `INTERCOM_CLIENT_SECRET` when unset.
    #[serde(default = "intercom_secret_env")]
    pub secret_env: String,
    /// The workspace id, such as `a86dr8yl`, whose notifications Priory takes: a notification's
    /// `app_id`. Intercom sends an app's notifications from every workspace that installed it;
    /// notifications from other workspaces get `202` and publish nothing.
    pub workspace: String,
}

/// Slack features beyond its triggers.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Slack {
    /// The "Queue in Priory" message shortcut.
    pub shortcut: Option<SlackShortcut>,
}

/// The "Queue in Priory" message shortcut, which the intake receives over Slack's Socket Mode.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlackShortcut {
    /// The environment variable that holds the app-level token (`xapp-`), never the token itself;
    /// `SLACK_APP_TOKEN` when unset.
    #[serde(default = "app_token_env")]
    pub token_env: String,
    /// The Slack user ids, such as `U0123ABCD`, allowed to queue a task; the shortcut refuses
    /// everyone else. Slack's profile menu shows yours under "Copy member ID".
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

/// A person's preview of a task's app, which `priory preview TASK` starts. No preview runs when
/// unset.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    /// The factory's command that starts the app, relative to the factory folder. It must be an
    /// executable file inside the folder. It runs in the task's worktree and serves the app on
    /// loopback, on the port `PORT` names.
    #[schemars(with = "String")]
    pub command: std::path::PathBuf,
    /// The IP address and port the preview listens on: a loopback address, or a tailnet one in
    /// 100.64.0.0/10 or fd7a:115c:a1e0::/48, never `[serve] listen`. A host name and port 0 are
    /// refused.
    #[schemars(with = "String")]
    pub listen: SocketAddr,
    /// The secrets of `factory.toml` that the command gets, by name, each under its `as` variable.
    /// None when unset.
    pub secrets: Option<Vec<String>>,
}

impl Preview {
    /// Refuses `listen` beyond loopback and the tailnet, port 0, and the server's own address.
    pub fn allows(&self, serve: Option<&Serve>) -> Result<(), String> {
        let listen = self.listen;
        let tailnet = match listen.ip() {
            std::net::IpAddr::V4(ip) => {
                let [a, b, ..] = ip.octets();
                a == 100 && (64..128).contains(&b)
            }
            std::net::IpAddr::V6(ip) => ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
        };
        if !listen.ip().is_loopback() && !tailnet {
            return Err(format!(
                "`[preview] listen` {listen} is neither a loopback nor a tailnet address"
            ));
        }
        if listen.port() == 0 {
            return Err(format!(
                "`[preview] listen` {listen} names no port: a person opens it at a fixed one"
            ));
        }
        if serve.is_some_and(|serve| serve.listen.port() == listen.port()) {
            return Err(format!(
                "`[preview] listen` {listen} shares its port with `[serve] listen`: the app would share the web view's origin"
            ));
        }
        Ok(())
    }
}
