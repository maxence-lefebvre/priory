//! The HTTP server over the state: `/api` as JSON, with `web` the web view's files, and with a
//! GitHub webhook its signed deliveries.

use crate::{
    autopilot, grades, keyboard, listing, push, report, runners, screen, sections, snooze, state,
    todo, tools,
};
use priory_factory::factory::{Factory, Price, Terminal, Trigger};
use priory_intake::intake::{
    self, ASK_ANSWERED, ASK_DISMISSED, CloudwatchWebhook, FigmaWebhook, Github, HoneycombWebhook,
    IntercomWebhook, LinearWebhook, SentryWebhook,
};
use priory_intake::log;
use priory_runtime::http::{self, Lane, Reply, Request};
use priory_runtime::runtime;
use rusqlite::{Connection, OptionalExtension};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::net::{SocketAddr, TcpListener};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

mod relay;
mod reports;
mod runbooks;

const GITHUB: &str = "/hooks/github";
const LINEAR: &str = "/hooks/linear";
const SENTRY: &str = "/hooks/sentry";
const FIGMA: &str = "/hooks/figma";
const CLOUDWATCH: &str = "/hooks/cloudwatch";
const HONEYCOMB: &str = "/hooks/honeycomb";
const INTERCOM: &str = "/hooks/intercom";
const INDEX: &[u8] = include_bytes!("../web/index.html");
/// How long `/api/events` holds a request without a change, at most and by default.
const WAIT: u64 = 25;
/// Requests `/api/events` holds at once: half the connections `http` takes.
const WAITERS: usize = 128;
/// Screens read at once, so a hung tmux server holds at most this many workers.
const SNAPSHOTS: usize = 2;

macro_rules! asset {
    ($path:literal, $kind:expr, $source:literal) => {
        (
            $path,
            $kind,
            include_bytes!(concat!("../../../", $source)).as_slice(),
        )
    };
}

const JS: &str = "text/javascript; charset=utf-8";

/// Mermaid, which the page imports only when it shows a chart, at `/chart.<CHART_HASH>.js` alone, so
/// a page of one build never draws with another's. `corepack pnpm web:build` writes both files.
const CHART: &[u8] = include_bytes!("../web/dist/chart.js");
const CHART_HASH: &str = include_str!("../web/dist/chart.hash");
const CSS: &str = "text/css; charset=utf-8";
const WOFF2: &str = "font/woff2";

/// The web view's files: the path each is served at, its type and its bytes.
const WEB: &[(&str, &str, &[u8])] = &[
    asset!("/boot.js", JS, "crates/priory-core/web/boot.js"),
    // The bundle of app.js and its view models; corepack pnpm web:build writes it.
    asset!("/app.js", JS, "crates/priory-core/web/dist/app.js"),
    // The worker that parses long agent markdown off the page's thread.
    asset!(
        "/md-worker.js",
        JS,
        "crates/priory-core/web/dist/md-worker.js"
    ),
    // The license texts of the packages app.js, md-worker.js and chart.js hold; web:build writes it too.
    asset!(
        "/licenses.txt",
        "text/plain; charset=utf-8",
        "crates/priory-core/web/dist/LICENSES.txt"
    ),
    asset!("/sw.js", JS, "crates/priory-core/web/sw.js"),
    asset!(
        "/manifest.webmanifest",
        "application/manifest+json",
        "crates/priory-core/web/manifest.webmanifest"
    ),
    asset!("/icon-192.png", "image/png", "design/logo/icon-192.png"),
    asset!("/icon-512.png", "image/png", "design/logo/icon-512.png"),
    asset!(
        "/icon-maskable-192.png",
        "image/png",
        "design/logo/icon-maskable-192.png"
    ),
    asset!(
        "/icon-maskable-512.png",
        "image/png",
        "design/logo/icon-maskable-512.png"
    ),
    asset!("/app.css", CSS, "crates/priory-core/web/app.css"),
    asset!("/tokens/structure.css", CSS, "design/tokens/structure.css"),
    asset!("/tokens/themes.css", CSS, "design/tokens/themes.css"),
    asset!("/favicon.ico", "image/x-icon", "design/logo/favicon.ico"),
    asset!("/favicon.svg", "image/svg+xml", "design/logo/favicon.svg"),
    asset!(
        "/apple-touch-icon.png",
        "image/png",
        "design/logo/apple-touch-icon.png"
    ),
    asset!(
        "/fonts/instrument-sans-400-700.woff2",
        WOFF2,
        "design/fonts/instrument-sans-400-700.woff2"
    ),
    asset!(
        "/fonts/mona-sans-200-900.woff2",
        WOFF2,
        "design/fonts/mona-sans-200-900.woff2"
    ),
    asset!(
        "/fonts/jetbrains-mono-400-500.woff2",
        WOFF2,
        "design/fonts/jetbrains-mono-400-500.woff2"
    ),
    asset!(
        "/fonts/eb-garamond-400-800.woff2",
        WOFF2,
        "design/fonts/eb-garamond-400-800.woff2"
    ),
    asset!(
        "/fonts/ibm-plex-sans-400-700.woff2",
        WOFF2,
        "design/fonts/ibm-plex-sans-400-700.woff2"
    ),
    asset!(
        "/fonts/ibm-plex-mono-400.woff2",
        WOFF2,
        "design/fonts/ibm-plex-mono-400.woff2"
    ),
    asset!(
        "/fonts/ibm-plex-mono-500.woff2",
        WOFF2,
        "design/fonts/ibm-plex-mono-500.woff2"
    ),
    asset!(
        "/fonts/alegreya-400-900.woff2",
        WOFF2,
        "design/fonts/alegreya-400-900.woff2"
    ),
    asset!(
        "/fonts/alegreya-sans-400.woff2",
        WOFF2,
        "design/fonts/alegreya-sans-400.woff2"
    ),
    asset!(
        "/fonts/alegreya-sans-500.woff2",
        WOFF2,
        "design/fonts/alegreya-sans-500.woff2"
    ),
    asset!(
        "/fonts/alegreya-sans-700.woff2",
        WOFF2,
        "design/fonts/alegreya-sans-700.woff2"
    ),
    asset!(
        "/fonts/alegreya-sans-800.woff2",
        WOFF2,
        "design/fonts/alegreya-sans-800.woff2"
    ),
];

/// Agent text reaches the page, so the page runs and loads only its own files. `blob:` images
/// are the avatars the page reads with its token.
const WEB_HEADERS: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; \
    style-src 'self'; font-src 'self'; img-src 'self' blob:; connect-src 'self'; manifest-src 'self'; \
    worker-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\nX-Content-Type-Options: nosniff\r\n\
    Referrer-Policy: no-referrer\r\n";

/// What the server reads from the environment when it starts.
struct Secrets {
    token: String,
    github: Option<Arc<Github>>,
    linear: Option<Arc<LinearWebhook>>,
    sentry: Option<Arc<SentryWebhook>>,
    figma: Option<Arc<FigmaWebhook>>,
    cloudwatch: Option<Arc<CloudwatchWebhook>>,
    honeycomb: Option<Arc<HoneycombWebhook>>,
    intercom: Option<Arc<IntercomWebhook>>,
}

impl Secrets {
    fn read(factory: &Factory, config: &priory_factory::factory::Serve) -> Result<Secrets, String> {
        let token = env(&config.token_env, "the token clients send")?;
        let github = factory
            .github_webhook()
            .map(|hook| env(&hook.secret_env, "the GitHub webhook's secret"))
            .transpose()?
            .map(|secret| Github::new(secret, factory))
            .transpose()?
            .map(Arc::new);
        let linear = factory
            .linear_webhook()
            .map(|hook| env(&hook.secret_env, "the Linear webhook's signing secret"))
            .transpose()?
            .map(|secret| LinearWebhook::new(secret, factory))
            .transpose()?
            .map(Arc::new);
        let sentry = factory
            .sentry_webhook()
            .map(|hook| env(&hook.secret_env, "the Sentry integration's Client Secret"))
            .transpose()?
            .map(|secret| SentryWebhook::new(secret, factory))
            .transpose()?
            .map(Arc::new);
        let figma = factory
            .figma_webhook()
            .map(|hook| env(&hook.secret_env, "the Figma webhook's passcode"))
            .transpose()?
            .map(|passcode| FigmaWebhook::new(passcode, factory))
            .transpose()?
            .map(Arc::new);
        let cloudwatch = factory
            .cloudwatch_webhook()
            .map(|hook| {
                env(
                    &hook.secret_env,
                    "the EventBridge connection's API key value",
                )
            })
            .transpose()?
            .map(|secret| CloudwatchWebhook::new(secret, factory))
            .transpose()?
            .map(Arc::new);
        let honeycomb = factory
            .honeycomb_webhook()
            .map(|hook| env(&hook.secret_env, "the Honeycomb webhook's Shared Secret"))
            .transpose()?
            .map(|secret| HoneycombWebhook::new(secret, factory))
            .transpose()?
            .map(Arc::new);
        let intercom = factory
            .intercom_webhook()
            .map(|hook| {
                env(&hook.secret_env, "the Intercom app's client secret").and_then(|secret| {
                    IntercomWebhook::new(secret, hook.workspace.clone(), factory)
                })
            })
            .transpose()?
            .map(Arc::new);
        Ok(Secrets {
            token,
            github,
            linear,
            sentry,
            figma,
            cloudwatch,
            honeycomb,
            intercom,
        })
    }
}

/// Whether a daemon could start in this environment, where the one that runs holds `bound`.
pub fn startable(factory: &Factory, bound: Option<SocketAddr>) -> Result<(), String> {
    crate::metrics::groups(factory)?;
    crate::otlp::headers(factory)?;
    let Some(config) = factory.serve() else {
        return Ok(());
    };
    config.allows(config.listen)?;
    Secrets::read(factory, config)?;
    if bound == Some(config.listen) {
        return Ok(());
    }
    TcpListener::bind(config.listen)
        .map(drop)
        .map_err(|error| format!("listen on {}: {error}", config.listen))
}

/// Listens on `listen` and serves the state from a pool of threads, each with its own read-only
/// connection. Refuses to start without the token or a state file it can read.
pub fn start(factory: &Factory, listen: SocketAddr) -> Result<Server, String> {
    let config = factory
        .serve()
        .ok_or("factory.toml has no [serve] table, so nothing listens")?;
    config.allows(listen)?;
    let Secrets {
        token,
        github,
        linear,
        sentry,
        figma,
        cloudwatch,
        honeycomb,
        intercom,
    } = Secrets::read(factory, config)?;
    drop(state::read_only()?);
    crate::pending::start(factory);
    let listener =
        TcpListener::bind(listen).map_err(|error| format!("listen on {listen}: {error}"))?;
    let bound = listener
        .local_addr()
        .map_err(|error| format!("listen on {listen}: {error}"))?;
    let web = config.web;
    let snapshots = Arc::new(AtomicUsize::new(0));
    let live = Arc::new(RwLock::new(Arc::new(Served::of(
        factory,
        config.terminal,
        snapshots.clone(),
    ))));
    let served = live.clone();
    let hooks: &'static [&'static str] = [
        (github.is_some(), GITHUB),
        (linear.is_some(), LINEAR),
        (sentry.is_some(), SENTRY),
        (figma.is_some(), FIGMA),
        (cloudwatch.is_some(), CLOUDWATCH),
        (honeycomb.is_some(), HONEYCOMB),
        (intercom.is_some(), INTERCOM),
    ]
    .into_iter()
    .filter_map(|(on, path)| on.then_some(path))
    .collect::<Vec<_>>()
    // One small list per server, which lives as long as the process.
    .leak();
    let waiting = Waiting::new();
    let shared = Arc::new(crate::shared::Shared::default());
    let public = |path: &str| !path.starts_with("/api") && !path.starts_with("/hooks");
    let event_log = factory.log().clone();
    let remote = Arc::new(Remote {
        log: factory.log().clone(),
        runners: factory.runners.keys().cloned().collect(),
    });
    let origins = config.extension_origins.clone();
    let wait = move |request: &Request| waiting.events(request);
    let make = move || {
        let db = state::read_only();
        let shared = Arc::clone(&shared);
        let home = runtime::home();
        let live = served.clone();
        let remote = remote.clone();
        let mut github = github.clone().map(|github| {
            (
                github,
                log::open(&event_log).map_err(|error| error.to_string()),
            )
        });
        let mut linear = linear.clone().map(|linear| {
            (
                linear,
                log::open(&event_log).map_err(|error| error.to_string()),
            )
        });
        let mut sentry = sentry.clone().map(|sentry| {
            (
                sentry,
                log::open(&event_log).map_err(|error| error.to_string()),
            )
        });
        let mut figma = figma.clone().map(|figma| {
            (
                figma,
                log::open(&event_log).map_err(|error| error.to_string()),
            )
        });
        let mut cloudwatch = cloudwatch.clone().map(|cloudwatch| {
            (
                cloudwatch,
                log::open(&event_log).map_err(|error| error.to_string()),
            )
        });
        let mut honeycomb = honeycomb.clone().map(|honeycomb| {
            (
                honeycomb,
                log::open(&event_log).map_err(|error| error.to_string()),
            )
        });
        let mut intercom = intercom.clone().map(|intercom| {
            (
                intercom,
                log::open(&event_log).map_err(|error| error.to_string()),
            )
        });
        move |request: &Request| {
            let served = live.read().unwrap_or_else(PoisonError::into_inner).clone();
            match (
                request.method == "POST",
                request.path.split('?').next(),
                &mut github,
                &mut linear,
                &mut sentry,
                &mut figma,
                &mut cloudwatch,
                &mut honeycomb,
                &mut intercom,
            ) {
                (true, Some(GITHUB), Some((github, bus)), _, _, _, _, _, _) => {
                    github.receive(bus, request)
                }
                (true, Some(LINEAR), _, Some((linear, bus)), _, _, _, _, _) => {
                    linear.receive(bus, request)
                }
                (true, Some(SENTRY), _, _, Some((sentry, bus)), _, _, _, _) => {
                    sentry.receive(bus, request)
                }
                (true, Some(FIGMA), _, _, _, Some((figma, bus)), _, _, _) => {
                    figma.receive(bus, request)
                }
                (true, Some(CLOUDWATCH), _, _, _, _, Some((cloudwatch, bus)), _, _) => {
                    cloudwatch.receive(bus, request)
                }
                (true, Some(HONEYCOMB), _, _, _, _, _, Some((honeycomb, bus)), _) => {
                    honeycomb.receive(bus, request)
                }
                (true, Some(INTERCOM), _, _, _, _, _, _, Some((intercom, bus))) => {
                    intercom.receive(bus, request)
                }
                _ if request.method == "POST" => write(&db, &home, &served, &remote, request),
                _ => {
                    let read = || route(&db, &home, &served, web, request.method, request.path);
                    match (&db, shares(request)) {
                        (Ok(db), true) => shared.read(db, &served, request, read),
                        _ => read(),
                    }
                }
            }
        }
    };
    let workers = http::serve(
        listener,
        token,
        origins,
        hooks,
        http::BODY,
        write_body,
        public,
        lane,
        wait,
        make,
    )
    .map_err(|error| format!("start the server threads: {error}"))?;
    eprintln!("priory: serving on http://{bound}");
    Ok(Server {
        workers,
        live,
        terminal: config.terminal,
        snapshots,
    })
}

/// A running server: its threads, and what they read from the factory.
pub struct Server {
    pub workers: Vec<JoinHandle<()>>,
    live: Arc<RwLock<Arc<Served>>>,
    terminal: Terminal,
    snapshots: Arc<AtomicUsize>,
}

impl Server {
    /// Serves what `factory` holds from the next request on. `[serve]` itself waits for a restart.
    pub fn update(&self, factory: &Factory) {
        let served = Served::of(factory, self.terminal, self.snapshots.clone());
        *self.live.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(served);
    }
}

/// The largest body a write to `path` reads: a new runbook's list of 500 lines needs more than
/// the 16 KiB of every other write.
fn write_body(path: &str) -> usize {
    match path {
        "/api/runbooks" => 256 * 1024,
        _ => http::WRITE,
    }
}

/// The value of the environment variable `name`, refused when unset or empty.
pub(crate) fn env(name: &str, what: &str) -> Result<String, String> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{name} is unset or empty: set it to {what}"))
}

/// Where a write to another runner's ask goes: the factory's log, and the runners it knows.
struct Remote {
    log: priory_factory::factory::EventLog,
    runners: Vec<String>,
}

/// What every server thread reads from the factory, when the server starts and on each reload.
struct Served {
    views: String,
    links: String,
    flows: serde_json::Value,
    /// The gates of each irreversible step, for the flows' `risk_estimate`.
    gates: crate::risk::Gates,
    schedules: Vec<(String, Trigger)>,
    /// The requestable workflows: the Add controls' choices.
    workflows: Vec<String>,
    /// The workflows `POST /api/request` refuses.
    opted_out: Vec<String>,
    default_workflow: Option<String>,
    lanes: BTreeMap<String, priory_factory::lanes::Lane>,
    /// `GET /api/request`: what the Add control prefills and offers.
    request: String,
    prices: BTreeMap<String, Price>,
    /// The spend caps and what prices them, for `GET /api/costs`.
    book: crate::spend::Book,
    /// The factory's runners, whose costs `GET /api/costs` counts.
    runners: Vec<String>,
    /// The usage caps, for `GET /api/usage`.
    usage: BTreeMap<priory_factory::usage::PlanWindow, priory_factory::usage::UsageCap>,
    terminal: Terminal,
    /// The secret values the terminal hides, read when the server starts.
    secrets: Vec<String>,
    /// Screens being read now, kept across reloads.
    snapshots: Arc<AtomicUsize>,
    /// The factory's `[kit]`, for the memories a candidate on the desk replaces.
    kit: Option<priory_factory::factory::Kit>,
    /// The factory's `[memories]`, for the same.
    memories_repo: Option<priory_factory::factory::MemoriesRepo>,
    /// The factory's own memories, each name's text.
    memories: BTreeMap<String, String>,
    /// Each trigger's journal `keep` and `reads`, for `GET /api/journals`.
    journals: BTreeMap<String, serde_json::Value>,
    /// The factory's abbots, for `GET /api/abbots/{id}`.
    abbots: crate::abbots::Abbots,
    /// Each abbot's message trigger, if it has one, for `POST /api/abbots/{id}/say`.
    messages: BTreeMap<String, Option<Trigger>>,
}

impl Served {
    fn of(factory: &Factory, terminal: Terminal, snapshots: Arc<AtomicUsize>) -> Served {
        Served {
            views: listing::views(factory).to_string(),
            links: listing::links(factory).to_string(),
            flows: listing::flows(factory, None),
            gates: crate::risk::Gates::of(factory),
            schedules: listing::schedule_triggers(factory),
            workflows: factory.requestable(),
            opted_out: factory.not_requestable(),
            default_workflow: factory.request().map(|defaults| defaults.workflow.clone()),
            lanes: factory.lanes().lane.clone(),
            request: serde_json::json!({
                "workflow": factory.request().map(|defaults| &defaults.workflow),
                "band": factory.request().and_then(|defaults| defaults.band.as_ref()),
                "workflows": factory.requestable(),
                "opted_out": factory.not_requestable(),
                "bands": factory.bands(),
            })
            .to_string(),
            prices: factory.prices.clone(),
            book: crate::spend::Book::new(factory),
            runners: factory.runners.keys().cloned().collect(),
            usage: crate::plan_usage::caps(factory),
            terminal,
            secrets: screen::secrets(&factory.secret_envs()),
            snapshots,
            kit: factory.settings.as_ref().and_then(|s| s.value.kit.clone()),
            memories_repo: factory
                .settings
                .as_ref()
                .and_then(|s| s.value.memories.clone()),
            memories: crate::memories::Held::of(factory).factory,
            journals: factory
                .triggers
                .iter()
                .map(|(name, trigger)| {
                    let journal = serde_json::json!({
                        "keep": trigger.value.keep().to_value(),
                        "reads": trigger.value.reads(),
                    });
                    (name.clone(), journal)
                })
                .collect(),
            abbots: crate::abbots::Abbots::of(factory),
            messages: factory
                .abbots
                .keys()
                .map(|id| {
                    let trigger = factory.triggers.get(&priory_factory::abbots::messages(id));
                    (id.clone(), trigger.map(|trigger| trigger.value.clone()))
                })
                .collect(),
        }
    }
}

/// The listings `http` computes in their own lane.
const LISTED: [&str; 13] = [
    "/api/desk",
    "/api/asks",
    "/api/inbox",
    "/api/queue",
    "/api/tasks",
    "/api/runs",
    "/api/reports",
    "/api/reports/latest",
    "/api/costs",
    "/api/grades",
    "/api/attention",
    "/api/flows",
    "/api/runbooks",
];

/// The lane a request waits in. Webhooks stay beside the reads: each publishes on the log.
fn lane(request: &Request) -> Lane {
    let (path, query) = request.path.split_once('?').unwrap_or((request.path, ""));
    match path {
        _ if request.method == "POST" && path.starts_with("/api/") => Lane::Write,
        "/api/events" => Lane::Wait,
        "/api/tasks" if query.starts_with("pr=") => Lane::Read,
        _ if LISTED.contains(&path) => Lane::Listing,
        _ => Lane::Read,
    }
}

/// Whether requests for the same path share one computed body: the listings, and one task's detail.
fn shares(request: &Request) -> bool {
    let path = request.path.split('?').next().unwrap_or_default();
    let detail = |rest: &str| rest.parse::<i64>().is_ok();
    request.method == "GET"
        && (LISTED.contains(&path) || path.strip_prefix("/api/tasks/").is_some_and(detail))
}

fn route(
    db: &Result<Connection, String>,
    home: &Path,
    served: &Served,
    web: bool,
    method: &str,
    path: &str,
) -> Reply {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    if Typing::of(path).is_some() && served.terminal != Terminal::Type {
        return Reply::error(404, NOT_TYPING);
    }
    if method != "GET" {
        return Reply::error(405, "only GET is served");
    }
    if path == "/api/request" {
        return Reply::json(200, served.request.clone());
    }
    if path == "/api/push/key" {
        return match push::public_key(home) {
            Some(key) => Reply::json(200, serde_json::json!({ "key": key }).to_string()),
            None => Reply::error(503, "no key yet: start `priory daemon` once to make it"),
        };
    }
    // The abbots' order and the runbooks are read and written on one path.
    let written = Write::of(path).is_some_and(|write| {
        !matches!(
            write,
            Write::AbbotOrder | Write::Runbook(runbooks::Act::New)
        )
    });
    if written || Typing::of(path).is_some() {
        return Reply {
            headers: Cow::Borrowed("Allow: POST\r\n"),
            ..Reply::error(405, "only POST is served")
        };
    }
    if web && !path.starts_with("/api") && !path.starts_with("/hooks") {
        return web_file(path);
    }
    match path {
        "/api/views" => return Reply::json(200, served.views.clone()),
        "/api/usage" => {
            return match intake::now() {
                Ok(now) => {
                    let usage = crate::plan_usage::meters::read(home, &served.usage, now);
                    Reply::json(200, usage.to_string())
                }
                Err(error) => Reply::error(500, &error),
            };
        }
        "/api/links" => return Reply::json(200, served.links.clone()),
        "/api/flows" => {
            let risk = db.as_ref().ok().and_then(|db| {
                let now = intake::now().ok()?;
                crate::risk::recent(db, &served.gates, now).ok()
            });
            let mut flows = served.flows.clone();
            listing::with_risk_estimates(&mut flows, risk.as_ref());
            return Reply::json(200, flows.to_string());
        }
        _ => {}
    }
    let db = match db {
        Ok(db) => db,
        Err(error) => return Reply::error(500, error),
    };
    if let Some(run) = path
        .strip_prefix("/api/runs/")
        .and_then(|rest| rest.strip_suffix("/screen"))
    {
        return terminal(db, served, run, query);
    }
    if let Some(id) = path.strip_prefix("/api/evidence/") {
        return evidence(db, home, id);
    }
    if matches!(Write::of(path), Some(Write::AbbotOrder)) {
        return abbots_order(db, served);
    }
    if let Some(id) = path.strip_prefix("/api/abbots/") {
        return abbot(db, home, served, id);
    }
    let read = match path {
        "/api/batches" => return batches(db, None),
        "/api/desk" => {
            if !query.is_empty() {
                return Reply::error(400, "desk takes no parameter");
            }
            let now = match intake::now() {
                Ok(now) => now,
                Err(error) => return Reply::error(500, &error),
            };
            listing::revised(db, "desk", |db| {
                let mut desk = listing::desk(db, home, false, now)?;
                let held = crate::memories::Held {
                    kit: served.kit.as_ref(),
                    memories: served.memories_repo.as_ref(),
                    factory: served.memories.clone(),
                };
                let item = desk["items"].as_array_mut().into_iter().flatten();
                for item in item.filter(|item| item["kind"] == "memories") {
                    if let Some(candidates) = item["candidates"].as_array_mut() {
                        held.mark(db, home, candidates)?;
                    }
                }
                Ok(Some(desk))
            })
        }
        "/api/inbox" => match query {
            "" => listing::revised(db, "inbox", |db| listing::inbox(db, 0).map(Some)),
            "unrouted=1" => {
                let now = match intake::now() {
                    Ok(now) => now,
                    Err(error) => return Reply::error(500, &error),
                };
                listing::revised(db, "unrouted", |db| listing::unrouted(db, 0, now).map(Some))
            }
            _ => return Reply::error(400, "inbox takes one parameter: unrouted=1"),
        },
        "/api/asks" => {
            let (mut bands, mut risks, mut all) = (Vec::new(), Vec::new(), false);
            for pair in query.split('&').filter(|pair| !pair.is_empty()) {
                let (list, name, value) = match pair.split_once('=') {
                    Some(("all", "1")) => {
                        all = true;
                        continue;
                    }
                    Some(("band", value)) => (&mut bands, "band", value),
                    Some(("risk", value)) => (&mut risks, "risk", value),
                    _ => {
                        return Reply::error(
                            400,
                            "asks takes band=BAND[,BAND...], risk=RISK[,RISK...] and all=1",
                        );
                    }
                };
                let Some(value) = decode(value) else {
                    return Reply::error(400, &format!("{name} is not percent-encoded UTF-8"));
                };
                list.extend(value.split(',').map(str::to_owned));
            }
            for band in &bands {
                if let Err(refusal) = state::check_band(db, band) {
                    return Reply::error(400, &refusal);
                }
            }
            for risk in &risks {
                if let Err(refusal) = listing::check_risk(risk) {
                    return Reply::error(400, &refusal);
                }
            }
            let since = match week_ago() {
                _ if all => None,
                Ok(since) => since,
                Err(reply) => return reply,
            };
            let bands: Vec<&str> = bands.iter().map(String::as_str).collect();
            let risks: Vec<&str> = risks.iter().map(String::as_str).collect();
            listing::revised(db, "asks", |db| {
                listing::recent_asks(db, &bands, &risks, since.as_deref()).map(Some)
            })
        }
        "/api/tasks" if query.starts_with("pr=") => {
            let Some((repo, number)) = decode(&query[3..]).as_deref().and_then(pull_request) else {
                return Reply::error(400, "pr is a pull request such as github:owner/repo#7");
            };
            listing::revised(db, "tasks", |db| {
                listing::holding(db, &repo, number).map(Some)
            })
        }
        "/api/tasks" => match since(query) {
            Ok(since) => listing::revised(db, "tasks", |db| {
                listing::recent_tasks(db, since.as_deref()).map(Some)
            }),
            Err(reply) => return reply,
        },
        "/api/runs" if query == "live=1" => listing::revised(db, "runs", |db| {
            listing::live_runs(db, Some(&served.runners)).map(Some)
        }),
        "/api/runs" => match since(query) {
            Ok(since) => listing::revised(db, "runs", |db| {
                listing::recent_runs(db, since.as_deref(), Some(&served.runners)).map(Some)
            }),
            Err(reply) => return reply,
        },
        "/api/queue" => match intake::now() {
            Ok(now) => listing::revised(db, "queue", |db| {
                let offered = Some((&served.workflows[..], &served.opted_out[..]));
                let default_workflow = served.default_workflow.as_deref();
                listing::queue(
                    db,
                    &served.schedules,
                    offered,
                    default_workflow,
                    &served.lanes,
                    Some(&served.runners),
                    now,
                )
                .map(|mut queue| {
                    queue["usage_caps"] = crate::plan_usage::shown(&served.usage, home, now);
                    Some(queue)
                })
            }),
            Err(error) => return Reply::error(500, &error),
        },
        "/api/reports" => listing::revised(db, "reports", |db| sections::list(db).map(Some)),
        "/api/reports/latest" => listing::revised(db, "report", |db| {
            Ok(Some(
                sections::show(db, None)?.unwrap_or(serde_json::Value::Null),
            ))
        }),
        "/api/runbooks" => match runbooks::asked(query) {
            Ok(asked) => {
                listing::revised(db, "runbooks", |db| runbooks::listed(db, &asked).map(Some))
            }
            Err(reply) => return reply,
        },
        "/api/costs" => return costs(db, served, query),
        "/api/grades" => return grades(db, query),
        "/api/attention" => return attention(db, query),
        "/api/journals" => return journals(db, served),
        _ if path.starts_with("/api/journals/") => {
            return journal(db, &path["/api/journals/".len()..], query);
        }
        _ if path.starts_with("/api/batches/") => {
            return batches(db, path.strip_prefix("/api/batches/"));
        }
        _ if path
            .strip_prefix("/api/tasks/")
            .is_some_and(|rest| rest.contains(':') && !rest.contains('/')) =>
        {
            return remote_task(db, &path["/api/tasks/".len()..]);
        }
        _ => match (
            path.strip_prefix("/api/tasks/").map(str::parse),
            path.strip_prefix("/api/reports/").and_then(decode),
        ) {
            (Some(Ok(id)), _) => listing::revised(db, "task", |db| listing::task(db, id)),
            (_, Some(task)) => listing::revised(db, "report", |db| sections::show(db, Some(&task))),
            _ => return Reply::error(404, "no such path"),
        },
    };
    match read {
        Ok(Some(body)) => crate::shared::tagged(body),
        Ok(None) if path.starts_with("/api/reports/") => Reply::error(404, "no such report"),
        Ok(None) => Reply::error(404, "no such task"),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// What every evidence file is served with: never sniffed, and sandboxed when opened alone.
const EVIDENCE: &str = "X-Content-Type-Options: nosniff\r\nContent-Security-Policy: sandbox\r\n";
/// The same, for an image or a video, which a browser shows in place.
const EVIDENCE_INLINE: &str = "Content-Disposition: inline\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: sandbox\r\n";

/// `GET /api/evidence/{id}`: the item's bytes with the fixed content type of its kind.
fn evidence(db: &Connection, home: &Path, id: &str) -> Reply {
    let Ok(id) = id.parse() else {
        return Reply::error(404, "no such path");
    };
    match crate::evidence::served(db, home, id) {
        Ok(Some((sniffed, body))) => Reply {
            status: 200,
            kind: sniffed.media,
            headers: Cow::Borrowed(match sniffed.kind {
                "cast" => EVIDENCE,
                _ => EVIDENCE_INLINE,
            }),
            body: body.into(),
        },
        Ok(None) => Reply::error(404, "no such evidence"),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// An avatar is an image, never a page: it runs no script, even opened alone.
const AVATAR: &str = "X-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; sandbox\r\n";

/// `GET /api/abbots/{id}`, the abbot's panel, and `GET /api/abbots/{id}/avatar`, its image.
fn abbot(db: &Connection, home: &Path, served: &Served, rest: &str) -> Reply {
    if let Some(id) = rest.strip_suffix("/avatar") {
        return match served.abbots.avatar(id) {
            None => Reply::error(404, "no such avatar"),
            Some(Ok((body, kind))) => Reply {
                status: 200,
                kind,
                headers: Cow::Borrowed(AVATAR),
                body: body.into(),
            },
            Some(Err(why)) => Reply::error(404, &why),
        };
    }
    let now = match intake::now() {
        Ok(now) => now,
        Err(error) => return Reply::error(500, &error),
    };
    let read = listing::revised(db, "abbot", |db| served.abbots.show(db, home, rest, now));
    match read {
        Ok(Some(body)) => crate::shared::tagged(body),
        Ok(None) => Reply::error(404, "no such abbot"),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SayBody {
    text: String,
    #[serde(default)]
    key: Option<uuid::Uuid>,
}

/// `POST /api/abbots/{id}/say`: publishes a person's message to the abbot `id`, as
/// `priory abbot say` does. A `key` this machine already holds publishes nothing again.
fn abbot_say(db: &Connection, served: &Served, remote: &Remote, id: &str, body: &[u8]) -> Reply {
    let Some(trigger) = served.messages.get(id) else {
        return Reply::error(404, "no such abbot");
    };
    let body: SayBody = match serde_json::from_slice(body) {
        Ok(body) => body,
        Err(error) => return Reply::error(400, &error.to_string()),
    };
    // Other messages derive their ids by name (v5), so a key of another version could take one.
    if body
        .key
        .is_some_and(|key| key.get_version() != Some(uuid::Version::Random))
    {
        return Reply::error(400, "the key must be a random (version 4) UUID");
    }
    if let Some(key) = body.key {
        match heard_before(db, &key.to_string()) {
            Ok(false) => {}
            Ok(true) => {
                let line = format!(
                    "said to abbot {id}, on task key {}",
                    priory_factory::abbots::message_key(id)
                );
                return Reply::json(
                    200,
                    serde_json::json!({ "ok": line, "heard": key.to_string() }).to_string(),
                );
            }
            Err(error) => return Reply::error(500, &error.to_string()),
        }
    }
    match priory_intake::abbot::say_on(&remote.log, id, trigger.as_ref(), &body.text, body.key) {
        Ok(said) => Reply::json(
            200,
            serde_json::json!({ "ok": said.line, "heard": said.heard }).to_string(),
        ),
        Err(why) if body.text.trim().is_empty() || trigger.is_none() => Reply::error(400, &why),
        Err(why) => Reply::error(500, &why),
    }
}

/// Whether the message `id` reached this machine: in the inbox, or applied to a journal.
fn heard_before(db: &Connection, id: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM inbox WHERE id = ?1)
           OR EXISTS (SELECT 1 FROM journal_entries WHERE id = ?1)",
        [id],
        |row| row.get(0),
    )
}

/// `POST /api/abbots/order`'s body: the abbot ids in the order the person keeps them.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OrderBody {
    order: Vec<String>,
}

/// The line that saves `me`'s abbots in `body`'s order, with the ids the factory lacks and the
/// repeats dropped.
fn abbot_order(served: &Served, body: &[u8]) -> Result<String, Reply> {
    let body: OrderBody =
        serde_json::from_slice(body).map_err(|error| Reply::error(400, &error.to_string()))?;
    let order = crate::abbots::order::Order {
        person: listing::ME.to_owned(),
        ids: crate::abbots::order::known(body.order, |id| served.abbots.knows(id)),
    };
    Ok(line(&crate::abbots::order::Line { abbot_order: order }))
}

/// `GET /api/abbots/order`: the ids `me` saved that the factory still has, `[]` for none.
fn abbots_order(db: &Connection, served: &Served) -> Reply {
    match crate::abbots::order::get(db, listing::ME) {
        Ok(ids) => {
            let order = crate::abbots::order::known(ids, |id| served.abbots.knows(id));
            Reply::json(200, serde_json::json!({ "order": order }).to_string())
        }
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// Every batch, or the one `which` names, as `priory batch show --json` prints it.
/// `GET /api/runs/{id}/screen`: the run's screen, read by at most `SNAPSHOTS` requests at once.
fn terminal(db: &Connection, served: &Served, run: &str, query: &str) -> Reply {
    let Ok(run) = run.parse() else {
        return Reply::error(404, "no such path");
    };
    if served.terminal == Terminal::Off {
        return Reply::error(404, "[serve] terminal = \"off\" serves no screen");
    }
    let taken = served.snapshots.fetch_add(1, Ordering::SeqCst);
    let _slot = Slot(&served.snapshots);
    if taken >= SNAPSHOTS {
        return Reply::error(503, "too many screens are being read; retry in a second");
    }
    let have = query.split('&').find_map(|pair| pair.strip_prefix("have="));
    let history = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("history="));
    let history = match history.map(str::parse::<usize>) {
        None => 0,
        Some(Ok(rows)) => rows.min(screen::HISTORY),
        Some(Err(_)) => return Reply::error(400, "history is a number of rows"),
    };
    match screen::read(db, &state::Attach::Run(run), &served.secrets, history) {
        Ok(mut shown) => {
            // Outside the hash, as the setting is not the screen's: the page offers keys only then.
            if served.terminal == Terminal::Type {
                shown["keyboard"] = serde_json::json!(true);
            }
            Reply::json(200, screen::reply(shown, have).to_string())
        }
        Err(screen::Unread::Gone(error)) => Reply::error(404, &error),
        // The run is live, so a later read may show it, or the daemon ends the run.
        Err(screen::Unread::Unreadable(error)) => Reply::error(503, &error),
    }
}

/// A place among those counted, such as a screen being read, given back when its request ends, even by a panic.
struct Slot<'a>(&'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn batches(db: &Connection, which: Option<&str>) -> Reply {
    let _snapshot =
        rusqlite::Transaction::new_unchecked(db, rusqlite::TransactionBehavior::Deferred);
    match crate::batch::show(db, which) {
        Ok(shown) => Reply::json(200, shown.to_string()),
        Err(error) if error.starts_with("there is no batch") => Reply::error(404, &error),
        Err(error) => Reply::error(500, &error),
    }
}

/// A path that writes, each the twin of a CLI verb. An ask is named by its number or, for an
/// outside ask, its name. `Act` is a desk action on a task: `resume`, `revive`, `cancel`, `release`
/// or `say`. `Read` marks a report read.
enum Write<'a> {
    // The ask's id, percent-decoded: a web view encodes the `:` of `<runner>:<ask>`.
    Answer(String),
    Dismiss(String),
    Handover(String),
    /// A comment on the plan an ask shows, and the removal of one, by its id.
    PlanComment(String),
    PlanUncomment(String, &'a str),
    Snooze,
    Ack,
    Add,
    Comment(sections::Remark),
    Pick,
    Act(&'a str, &'a str),
    Subscribe,
    Unsubscribe,
    Follow,
    Unfollow,
    Label(&'a str),
    TodoAdd,
    TodoDone(i64),
    Seen,
    AutopilotOff,
    Read(i64),
    BatchEdit(&'a str),
    Move(&'a str),
    /// A person's accept (`true`) or drop of a memory candidate.
    Memory(&'a str, bool),
    /// A person's message to an abbot, by its id.
    AbbotSay(&'a str),
    /// The order a person keeps the abbots in.
    AbbotOrder,
    /// A person's write to a runbook.
    Runbook(runbooks::Act<'a>),
}

impl<'a> Write<'a> {
    fn of(path: &'a str) -> Option<Self> {
        match path {
            "/api/snooze" => return Some(Write::Snooze),
            "/api/ack" => return Some(Write::Ack),
            "/api/request" => return Some(Write::Add),
            "/api/reports/pick" => return Some(Write::Pick),
            "/api/reports/comment" => return Some(Write::Comment(sections::Remark::Comment)),
            "/api/reports/reply" => return Some(Write::Comment(sections::Remark::Reply)),
            "/api/reports/resolve" => return Some(Write::Comment(sections::Remark::Resolve)),
            "/api/reports/reopen" => return Some(Write::Comment(sections::Remark::Reopen)),
            "/api/push/subscribe" => return Some(Write::Subscribe),
            "/api/push/unsubscribe" => return Some(Write::Unsubscribe),
            "/api/subscribe" => return Some(Write::Follow),
            "/api/unsubscribe" => return Some(Write::Unfollow),
            "/api/todos" => return Some(Write::TodoAdd),
            "/api/seen" => return Some(Write::Seen),
            "/api/abbots/order" => return Some(Write::AbbotOrder),
            "/api/autopilot/off" => return Some(Write::AutopilotOff),
            _ => {}
        }
        if path.starts_with("/api/runbooks") {
            return runbooks::Act::of(path).map(Write::Runbook);
        }
        if let Some(id) = path
            .strip_prefix("/api/abbots/")
            .and_then(|rest| rest.strip_suffix("/say"))
        {
            return Some(Write::AbbotSay(id));
        }
        if let Some(id) = path
            .strip_prefix("/api/todos/")
            .and_then(|rest| rest.strip_suffix("/done"))
        {
            return id.parse().ok().map(Write::TodoDone);
        }
        if let Some(seq) = path
            .strip_prefix("/api/inbox/")
            .and_then(|rest| rest.strip_suffix("/read"))
        {
            return seq.parse().ok().map(Write::Read);
        }
        if let Some((id, verdict)) = path
            .strip_prefix("/api/memories/")
            .and_then(|rest| rest.split_once('/'))
        {
            return match verdict {
                "accept" => Some(Write::Memory(id, true)),
                "drop" => Some(Write::Memory(id, false)),
                _ => None,
            };
        }
        if let Some(batch) = path
            .strip_prefix("/api/batches/")
            .and_then(|rest| rest.strip_suffix("/edit"))
        {
            return Some(Write::BatchEdit(batch));
        }
        if let Some(task) = path
            .strip_prefix("/api/tasks/")
            .and_then(|rest| rest.strip_suffix("/move"))
        {
            return Some(Write::Move(task));
        }
        if let Some(task) = path
            .strip_prefix("/api/tasks/")
            .and_then(|rest| rest.strip_suffix("/label"))
        {
            return Some(Write::Label(task));
        }
        // The last part names the action, so another runner's key may hold an encoded `/`.
        if let Some((task, act)) = path
            .strip_prefix("/api/tasks/")
            .and_then(|rest| rest.rsplit_once('/'))
            .filter(|(_, act)| ["resume", "revive", "cancel", "release", "say"].contains(act))
        {
            return Some(Write::Act(task, act));
        }
        match path.strip_prefix("/api/asks/")?.split_once('/')? {
            (ask, "answer") => Some(Write::Answer(decode(ask)?)),
            (ask, "dismiss") => Some(Write::Dismiss(decode(ask)?)),
            (ask, "handover") => Some(Write::Handover(decode(ask)?)),
            (ask, "comments") => Some(Write::PlanComment(decode(ask)?)),
            (ask, rest) => {
                let comment = rest.strip_prefix("comments/")?.strip_suffix("/delete")?;
                Some(Write::PlanUncomment(decode(ask)?, comment))
            }
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerBody {
    option: Option<String>,
    text: Option<String>,
    revision: i64,
    #[serde(default)]
    run: bool,
    /// The same for each send of one press, so a resend applies once.
    call: Option<uuid::Uuid>,
}

/// A comment on lines of the plan an ask shows, on the revision the page drew.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanCommentBody {
    revision: i64,
    file: Option<String>,
    first: usize,
    last: usize,
    quote: String,
    body: String,
    /// The same for each send of one press, so a resend stores one comment.
    call: Option<uuid::Uuid>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DismissBody {
    revision: i64,
    call: Option<uuid::Uuid>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HandoverBody {
    revision: i64,
    person: Option<String>,
}

/// What a desk action takes: `say` its text, `revive` an optional step and `cancel` the optional
/// revision it was made on, as the CLI's `--step` and `--expected`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ActBody {
    text: Option<String>,
    pull_request: Option<String>,
    step: Option<String>,
    revision: Option<i64>,
}

/// What a move takes: the revision the page drew, a band, and at most one place.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveBody {
    revision: i64,
    band: Option<String>,
    #[serde(default)]
    top: bool,
    before: Option<i64>,
    after: Option<i64>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SnoozeBody {
    kind: String,
    id: SnoozeId,
    #[serde(rename = "for")]
    span: Option<String>,
    until: Option<String>,
    #[serde(default)]
    clear: bool,
}

/// The ack endpoint's body: the item as the desk lists it, and who saw it, `me` by default.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AckBody {
    kind: String,
    id: SnoozeId,
    person: Option<String>,
}

/// A snooze's item: a number, or for an ask also the name a daemon-made or outside ask lists.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum SnoozeId {
    Number(i64),
    Name(String),
}

/// The pick endpoint's body: `revision` is the report's revision the client showed.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PickBody {
    pick: String,
    option: String,
    revision: i64,
    report: Option<String>,
}

/// A comment endpoint's body: `row` for a new thread, else `comment`; `revision` as `--expected`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CommentBody {
    row: Option<String>,
    comment: Option<SnoozeId>,
    text: Option<String>,
    revision: Option<i64>,
    report: Option<String>,
}

/// The comment line a comment endpoint's body sends: `comment` is a number of this machine, or
/// `<runner>:<number>` on another runner's report.
fn remark_of(remark: sections::Remark, body: &[u8]) -> Result<sections::Comment, Reply> {
    let body: CommentBody =
        serde_json::from_slice(body).map_err(|error| Reply::error(400, &error.to_string()))?;
    let new = remark == sections::Remark::Comment;
    let on = match (new, body.row, body.comment) {
        (true, Some(row), None) => row,
        (false, None, Some(SnoozeId::Number(comment))) => comment.to_string(),
        (false, None, Some(SnoozeId::Name(comment))) => comment,
        (true, ..) => return Err(Reply::error(400, "send the row, not a comment")),
        (false, ..) => return Err(Reply::error(400, "send the comment, not a row")),
    };
    if new != body.revision.is_some() {
        return Err(Reply::error(400, "send revision with a new comment only"));
    }
    let writes = matches!(remark, sections::Remark::Comment | sections::Remark::Reply);
    if writes != body.text.is_some() {
        return Err(Reply::error(
            400,
            "send text with a comment or a reply only",
        ));
    }
    Ok(sections::Comment {
        comment: remark,
        on,
        text: body.text,
        expected: body.revision,
        session: None,
        report: body.report,
    })
}

/// The choice the pick endpoint's body sends.
fn choice_of(body: &[u8]) -> Result<sections::Choice, Reply> {
    let body: PickBody =
        serde_json::from_slice(body).map_err(|error| Reply::error(400, &error.to_string()))?;
    Ok(sections::Choice {
        pick: body.pick,
        option: body.option,
        expected: body.revision,
        report: body.report,
    })
}

/// The body of `POST /api/todos/{id}/done`: nothing.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

/// `POST /api/seen`'s body: when the page read the desk it drew, as `priory seen --at`, or the
/// task it opened, as `--task`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SeenBody {
    at: jiff::Timestamp,
    task: Option<i64>,
}

/// `POST /api/subscribe`'s body: `revision` as `--expected`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FollowBody {
    task: i64,
    resource: String,
    revision: Option<i64>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Unsubscribe {
    endpoint: String,
}

/// `POST /api/unsubscribe`'s body. It takes no revision, as `priory unsubscribe` takes no
/// `--expected`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct UnfollowBody {
    task: i64,
    resource: String,
}

/// `POST /api/tasks/{id}/label`'s body: `evidence` and an optional `happened` to mark the task
/// wrong, or `clear: true`, as `priory label TASK wrong`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LabelBody {
    evidence: Option<String>,
    happened: Option<String>,
    #[serde(default)]
    clear: bool,
}

/// Sends a write to the daemon on its socket, as the CLI verb does; this thread never writes the
/// state. A refusal re-reads the ask to tell a stale or closed ask (`409`) from a refused one.
fn write(
    db: &Result<Connection, String>,
    home: &Path,
    served: &Served,
    remote: &Remote,
    request: &Request,
) -> Reply {
    let path = request.path.split('?').next().unwrap_or_default();
    let typing = Typing::of(path);
    if typing.is_some() && served.terminal != Terminal::Type {
        return Reply::error(404, NOT_TYPING);
    }
    let write = Write::of(path);
    if write.is_none() && typing.is_none() {
        return Reply::error(405, "only GET is served");
    }
    let json = request
        .header("content-type")
        .and_then(|value| std::str::from_utf8(value).ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"));
    if !json {
        return Reply::error(415, "send the body as Content-Type: application/json");
    }
    let db = match db {
        Ok(db) => db,
        Err(error) => return Reply::error(500, error),
    };
    if let Some((run, typing)) = typing {
        return type_in(db, home, request, run, typing);
    }
    let Some(write) = write else {
        return Reply::error(405, "only GET is served");
    };
    if let Some(reply) = remote_write(db, remote, &write, request.body)
        .or_else(|| relay::remote_comment(db, remote, &write, request.body))
        .or_else(|| reports::remote(db, remote, &write, request.body))
    {
        return reply;
    }
    if let Write::Memory(id, accept) = write {
        return decide_memory(db, remote, id, accept, request.body);
    }
    if let Write::AbbotSay(id) = write {
        return abbot_say(db, served, remote, id, request.body);
    }
    if let Write::Runbook(act) = &write {
        return runbooks::write(db, remote, act, request.body);
    }
    let line = match write {
        Write::AbbotOrder => abbot_order(served, request.body).map(|line| (line, Sent::Nothing)),
        _ => write_line(db, &write, request.body, &served.opted_out),
    };
    let (line, sent) = match line {
        Ok(line) => line,
        Err(reply) => return reply,
    };
    let reply = match send(home, &line) {
        Ok(reply) => reply,
        Err(reply) => return reply,
    };
    match serde_json::from_str::<Result<String, String>>(&reply) {
        // A repeated text names the task it reached, with the reason nothing was added.
        Ok(Ok(added)) if matches!(write, Write::Add) => {
            let repeated = serde_json::from_str::<serde_json::Value>(&added)
                .is_ok_and(|reply| reply.get("error").is_some());
            Reply::json(if repeated { 409 } else { 200 }, added)
        }
        Ok(Ok(subscribed)) if matches!(write, Write::Subscribe) => Reply::json(200, subscribed),
        Ok(Ok(off)) if matches!(write, Write::AutopilotOff) => Reply::json(200, off),
        Ok(Ok(done)) => {
            let mut body = serde_json::json!({ "ok": done });
            // The stored ask, so the client shows it without reading a listing again.
            if let Sent::Ask(id, _) = sent
                && let Ok(Some(ask)) = listing::listed_ask(db, id)
            {
                body["ask"] = ask;
            }
            Reply::json(200, body.to_string())
        }
        Ok(Err(refused)) => refusal(db, sent, &refused),
        Err(error) => Reply::error(500, &format!("unreadable reply {reply:?}: {error}")),
    }
}

/// Sends `line` to the daemon on its socket and returns its reply: `503` when no daemon listens,
/// `504` when the reply never came.
fn send(home: &Path, line: &str) -> Result<String, Reply> {
    match runtime::call(home, line, runtime::REPLY) {
        Ok(reply) => Ok(reply),
        // Only a refused connection proves the line never reached the daemon.
        Err(error) if error.starts_with(runtime::NO_DAEMON) => Err(Reply::error(
            503,
            &format!("{error}. Start `priory daemon` to write; reads still work"),
        )),
        Err(error) => Err(Reply::error(
            504,
            &format!("{error}. The daemon may have applied it: read the state before you retry"),
        )),
    }
}

const NOT_TYPING: &str = "[serve] terminal is not \"type\", so no one takes a run's keyboard";

/// A path that types into a run's pane, served only under `[serve] terminal = "type"`.
#[derive(Clone, Copy)]
enum Typing {
    Take,
    Return,
    Keys,
}

impl Typing {
    fn of(path: &str) -> Option<(&str, Typing)> {
        let (run, rest) = path.strip_prefix("/api/runs/")?.split_once('/')?;
        let typing = match rest {
            "keyboard" => Typing::Take,
            "keyboard/return" => Typing::Return,
            "keys" => Typing::Keys,
            _ => return None,
        };
        Some((run, typing))
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TakeBody {
    /// Sent by an older page, and not checked.
    #[serde(default)]
    #[allow(dead_code)]
    revision: Option<i64>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReturnBody {
    secret: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct KeysBody {
    secret: String,
    request: String,
    text: Option<String>,
    key: Option<String>,
}

/// Takes or gives back run `run`'s keyboard, or sends it keys, through the daemon. The page's
/// secret is made and hashed here, so the daemon, its socket and the state only see the hash.
fn type_in(db: &Connection, home: &Path, request: &Request, run: &str, typing: Typing) -> Reply {
    let Ok(run) = run.parse::<i64>() else {
        return Reply::error(404, "no such path");
    };
    let bad = |error: serde_json::Error| Reply::error(400, &error.to_string());
    let mut secret = None;
    let line = match typing {
        Typing::Take => {
            if let Err(error) = serde_json::from_slice::<TakeBody>(request.body) {
                return bad(error);
            }
            let made = match new_secret() {
                Ok(made) => made,
                Err(error) => return Reply::error(500, &error),
            };
            let label = request
                .header("user-agent")
                .map(|agent| String::from_utf8_lossy(agent).into_owned())
                .unwrap_or_default();
            let mut end = label.len().min(64);
            while !label.is_char_boundary(end) {
                end -= 1;
            }
            let take = keyboard::Take {
                run,
                label: label[..end].to_owned(),
                hash: keyboard::hash(&made),
            };
            secret = Some(made);
            line(&keyboard::TakeLine { keyboard: take })
        }
        Typing::Return => {
            let body: ReturnBody = match serde_json::from_slice(request.body) {
                Ok(body) => body,
                Err(error) => return bad(error),
            };
            let held = keyboard::Held {
                run,
                hash: keyboard::hash(&body.secret),
            };
            line(&keyboard::ReturnLine {
                keyboard_return: held,
            })
        }
        Typing::Keys => {
            let body: KeysBody = match serde_json::from_slice(request.body) {
                Ok(body) => body,
                Err(error) => return bad(error),
            };
            let input = match (body.text, body.key) {
                (Some(text), None) => keyboard::Input::Text(text),
                (None, Some(key)) => keyboard::Input::Key(key),
                _ => return Reply::error(400, "send one of text and key"),
            };
            if let Err(refused) =
                keyboard::check(&input).and_then(|()| keyboard::check_request(&body.request))
            {
                return Reply::error(400, &refused);
            }
            let keys = keyboard::Keys {
                run,
                hash: keyboard::hash(&body.secret),
                request: body.request,
                input,
            };
            line(&keyboard::KeysLine { keys })
        }
    };
    let reply = match send(home, &line) {
        Ok(reply) => reply,
        Err(reply) => return reply,
    };
    match serde_json::from_str::<Result<String, String>>(&reply) {
        Ok(Ok(done)) => match (typing, secret) {
            (Typing::Take, Some(secret)) => {
                let mut grant: serde_json::Value = serde_json::from_str(&done).unwrap_or_default();
                grant["secret"] = serde_json::json!(secret);
                Reply::json(200, grant.to_string())
            }
            (Typing::Keys, _) => Reply::json(200, done),
            _ => Reply::json(200, serde_json::json!({ "ok": done }).to_string()),
        },
        Ok(Err(refused)) => match state::live_run(db, &state::Attach::Run(run)) {
            Err(_) => Reply::error(404, &refused),
            Ok(_) => Reply::error(403, &refused),
        },
        Err(error) => Reply::error(500, &format!("unreadable reply {reply:?}: {error}")),
    }
}

/// 128 random bits as hex, from the kernel.
pub(crate) fn new_secret() -> Result<String, String> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut bytes))
        .map_err(|error| format!("read /dev/urandom: {error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// An answer or dismiss of `<runner>:<ask>`, another runner's ask, which this machine does not
/// apply: it checks the ask against its mirror, publishes the write on the log for that runner and
/// answers `202` with the submission. `None` for a write to this machine's own ask.
fn remote_write(db: &Connection, remote: &Remote, write: &Write, body: &[u8]) -> Option<Reply> {
    if let Write::Act(task, act) = write {
        return remote_act(db, remote, task, act, body);
    }
    let (Write::Answer(ask) | Write::Dismiss(ask)) = write else {
        return None;
    };
    let (runner, id) = ask.split_once(':')?;
    if tools::ask_named(db, ask).is_ok() {
        return None;
    }
    let bad = |error: serde_json::Error| Reply::error(400, &error.to_string());
    let reply = (|| {
        if !remote.runners.iter().any(|known| known == runner) {
            let refused = format!("runner {runner} has no runner file in runners/");
            return Err(Reply::error(404, &refused));
        }
        let gone = || Reply::error(404, &format!("there is no ask {ask}"));
        let id: i64 = id.parse().map_err(|_| gone())?;
        let (kind, revision, data, call) = match write {
            Write::Answer(_) => {
                let body: AnswerBody = serde_json::from_slice(body).map_err(bad)?;
                let text = match (body.option, body.text) {
                    (Some(text), None) | (None, Some(text)) => text,
                    _ => return Err(Reply::error(400, "send one of option and text")),
                };
                let answer = tools::Answer {
                    ask: id,
                    revision: body.revision,
                    text,
                    run: body.run,
                    by: "serve".to_owned(),
                    comments: Vec::new(),
                };
                let data = serde_json::to_value(&answer).expect("an answer serializes");
                (ASK_ANSWERED, body.revision, data, body.call)
            }
            _ => {
                let body: DismissBody = serde_json::from_slice(body).map_err(bad)?;
                let data = serde_json::json!({ "ask": id, "revision": body.revision });
                (ASK_DISMISSED, body.revision, data, body.call)
            }
        };
        // A resend of a write this machine already sent gets the first reply, whatever the ask says now.
        if let Some(call) = call {
            let submission =
                runners::called(call, kind, &format!("{runner}:{id}"), &data).to_string();
            let sent = db
                .query_row(
                    "SELECT 1 FROM remote_submissions WHERE submission = ?1",
                    [&submission],
                    |_| Ok(()),
                )
                .optional()
                .map_err(|error| Reply::error(500, &error.to_string()))?;
            if sent.is_some() {
                let sent = serde_json::json!({ "sent": runner, "submission": submission });
                return Ok(Reply::json(202, sent.to_string()));
            }
        }
        let mirrored = runners::mirrored(db, runner, id)
            .map_err(|error| Reply::error(500, &error.to_string()))?
            .ok_or_else(gone)?;
        if let Some(stale) = runners::stale(&mirrored, revision, kind == ASK_ANSWERED) {
            let body = serde_json::json!({ "error": stale, "ask": mirrored });
            return Err(Reply::json(409, body.to_string()));
        }
        let runs = mirrored["command"]["runs"]
            .as_array()
            .is_some_and(|runs| runs.contains(&data["text"]));
        if kind == ASK_ANSWERED && runs && data["run"] != true {
            let refused = format!(
                "ask {ask} runs its command when answered {}. Runs on {runner}: send run: true to run it",
                data["text"]
            );
            return Err(Reply::error(422, &refused));
        }
        let submission = runners::submit(&remote.log, kind, runner, id, data, call)
            .map_err(|why| unsent(why, "ask"))?;
        let sent = serde_json::json!({ "sent": runner, "submission": submission });
        Ok(Reply::json(202, sent.to_string()))
    })();
    Some(reply.unwrap_or_else(|reply| reply))
}

/// What an action on another runner's task takes: the generation the page drew, and the text or
/// step the action takes as a local one does.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoteActBody {
    generation: i64,
    text: Option<String>,
    step: Option<String>,
}

/// An action on `<runner>:<key>`, another runner's task, with the key percent-encoded. It checks
/// the key's owner and generation against this runner's claims, publishes the action on the log
/// for that runner and answers `202` with the submission. `None` for a task of this machine, named
/// by its number.
/// `GET /api/tasks/<runner>:<key>`, with the key percent-encoded: that task as its page shows it.
fn remote_task(db: &Connection, named: &str) -> Reply {
    let Some(named) = decode(named) else {
        return Reply::error(400, "the task is not percent-encoded UTF-8");
    };
    let Some((runner, key)) = named.split_once(':') else {
        return Reply::error(404, &format!("there is no task {named}"));
    };
    match runners::remote_task(db, runner, key) {
        Ok(Some(task)) => Reply::json(200, task.to_string()),
        Ok(None) => Reply::error(404, &format!("there is no task {named}")),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

fn remote_act(
    db: &Connection,
    remote: &Remote,
    task: &str,
    act: &str,
    body: &[u8],
) -> Option<Reply> {
    if task.parse::<i64>().is_ok() {
        return None;
    }
    let reply = (|| {
        let named = decode(task)
            .ok_or_else(|| Reply::error(400, "the task is not percent-encoded UTF-8"))?;
        let Some((runner, key)) = named.split_once(':') else {
            return Err(Reply::error(404, &format!("there is no task {named}")));
        };
        if !remote.runners.iter().any(|known| known == runner) {
            let refused = format!("runner {runner} has no runner file in runners/");
            return Err(Reply::error(404, &refused));
        }
        let body: RemoteActBody =
            serde_json::from_slice(body).map_err(|error| Reply::error(400, &error.to_string()))?;
        let takes = match act {
            "say" => body.text.is_some() && body.step.is_none(),
            "revive" => body.text.is_none(),
            _ => body.text.is_none() && body.step.is_none(),
        };
        if !takes {
            let fields = match act {
                "say" => "a generation and text",
                "revive" => "a generation and an optional step",
                _ => "a generation",
            };
            return Err(Reply::error(
                400,
                &format!("{act} on another runner's task takes {fields}"),
            ));
        }
        let generation = runners::task_generation(db, runner, key, Some(body.generation))
            .map_err(|error| Reply::error(500, &error.to_string()))?
            .map_err(|refused| match refused {
                runners::Refused::Unknown(why) => Reply::error(404, &why),
                runners::Refused::Stale(why) => Reply::error(409, &why),
            })?;
        let sent = runners::TaskAct {
            act,
            runner,
            key,
            generation,
            text: body.text.as_deref(),
            step: body.step.as_deref(),
            by: "serve",
        };
        let submission = runners::act(&remote.log, &sent).map_err(|why| unsent(why, "task"))?;
        let sent = serde_json::json!({ "sent": runner, "submission": submission });
        Ok(Reply::json(202, sent.to_string()))
    })();
    Some(reply.unwrap_or_else(|reply| reply))
}

/// The answer to a write for another runner that may not be on the log: `503` when nothing was
/// sent, so a retry is safe, else `504`, since a retry would be a second write if the log holds the
/// first. `what` is what to read before a retry.
fn unsent(why: runners::Unsent, what: &str) -> Reply {
    match why {
        runners::Unsent::Nothing(why) => {
            Reply::error(503, &format!("{why}. Nothing was sent: try again"))
        }
        unconfirmed => Reply::error(504, &unconfirmed.said(what)),
    }
}

/// A person's accept or drop of memory candidate `id`, which `priory memories accept|drop` does too:
/// it publishes the verdict on the log, and every runner's daemon applies it as it reads the log.
fn decide_memory(db: &Connection, remote: &Remote, id: &str, accept: bool, body: &[u8]) -> Reply {
    if let Err(error) = serde_json::from_slice::<Empty>(body) {
        return Reply::error(400, &error.to_string());
    }
    let Some(id) = decode(id) else {
        return Reply::error(400, "the candidate is not percent-encoded UTF-8");
    };
    match crate::memories::decide(&remote.log, db, accept, &id) {
        Ok(done) => Reply::json(200, serde_json::json!({ "ok": done }).to_string()),
        Err(crate::memories::Refused::Unknown(why)) => Reply::error(404, &why),
        Err(crate::memories::Refused::Stale(why)) => Reply::error(409, &why),
        Err(crate::memories::Refused::Unsent(why)) => {
            Reply::error(503, &format!("{why}. Nothing was sent: try again"))
        }
        Err(crate::memories::Refused::Unconfirmed(why)) => Reply::error(
            504,
            &format!("{why}. The log may hold it: read the candidates before you retry"),
        ),
    }
}

/// The revision a write was made on, which tells a stale write from a refused one.
enum Sent {
    /// The ask and the ask's revision the body sent.
    Ask(i64, i64),
    /// The task of a desk action, and the state's revision it was made on, if any.
    Task(i64, Option<i64>),
    /// The pick, the option and the report's revision the body sent.
    Pick(String, String, i64),
    /// The batch and the plan revision the body sent.
    Batch(String, i64),
    Nothing,
}

/// The socket line of `write`, and the revision it was made on.
fn write_line(
    db: &Connection,
    write: &Write,
    body: &[u8],
    opted_out: &[String],
) -> Result<(String, Sent), Reply> {
    let bad = |error: serde_json::Error| Reply::error(400, &error.to_string());
    match write {
        Write::Answer(ask) => {
            let body: AnswerBody = serde_json::from_slice(body).map_err(bad)?;
            let text = match (body.option, body.text) {
                (Some(text), None) | (None, Some(text)) => text,
                _ => return Err(Reply::error(400, "send one of option and text")),
            };
            let ask = ask_id(db, ask)?;
            let revision = body.revision;
            let answer = tools::Answer {
                ask,
                revision,
                text,
                run: body.run,
                by: "serve".to_owned(),
                comments: Vec::new(),
            };
            let answer = tools::Called {
                write: answer,
                call: body.call,
            };
            Ok((line(&answer), Sent::Ask(ask, revision)))
        }
        Write::Dismiss(ask) => {
            let body: DismissBody = serde_json::from_slice(body).map_err(bad)?;
            let ask = ask_id(db, ask)?;
            let dismiss = tools::Dismiss {
                dismiss: ask,
                revision: Some(body.revision),
            };
            let dismiss = tools::Called {
                write: dismiss,
                call: body.call,
            };
            Ok((line(&dismiss), Sent::Ask(ask, body.revision)))
        }
        Write::Handover(ask) => {
            let body: HandoverBody = serde_json::from_slice(body).map_err(bad)?;
            let ask = ask_id(db, ask)?;
            let handover = crate::handover::Handover {
                handover: ask,
                revision: Some(body.revision),
                person: body.person.unwrap_or_else(|| listing::ME.to_owned()),
            };
            Ok((line(&handover), Sent::Ask(ask, body.revision)))
        }
        Write::PlanComment(ask) => {
            let body: PlanCommentBody = serde_json::from_slice(body).map_err(bad)?;
            let ask = ask_id(db, ask)?;
            let comment = crate::plan::CommentLine {
                plan_comment: ask,
                revision: body.revision,
                file: body.file,
                first: body.first,
                last: body.last,
                quote: body.quote,
                body: body.body,
            };
            let revision = comment.revision;
            let comment = tools::Called {
                write: comment,
                call: body.call,
            };
            Ok((line(&comment), Sent::Ask(ask, revision)))
        }
        Write::PlanUncomment(ask, comment) => {
            let body: DismissBody = serde_json::from_slice(body).map_err(bad)?;
            let ask = ask_id(db, ask)?;
            let comment = comment
                .parse()
                .map_err(|_| Reply::error(404, &format!("there is no comment {comment}")))?;
            let removal = tools::Called {
                write: crate::plan::UncommentLine {
                    plan_uncomment: comment,
                    ask,
                    revision: body.revision,
                },
                call: body.call,
            };
            Ok((line(&removal), Sent::Ask(ask, body.revision)))
        }
        Write::Snooze => {
            let body: SnoozeBody = serde_json::from_slice(body).map_err(bad)?;
            let until = match (&body.span, &body.until, body.clear) {
                (Some(span), None, false) => snooze::until(Some(span), None),
                (None, Some(at), false) => snooze::until(None, Some(at)),
                (None, None, true) => Ok(None),
                _ => return Err(Reply::error(400, "send one of for, until and clear: true")),
            }
            .map_err(|error| Reply::error(400, &error))?;
            let id = match (&body.id, body.kind.as_str()) {
                (SnoozeId::Number(id), _) => *id,
                (SnoozeId::Name(name), "ask") => ask_id(db, name)?,
                (SnoozeId::Name(_), kind) => {
                    return Err(Reply::error(400, &format!("a {kind} id is a number")));
                }
            };
            let snooze = snooze::Snooze {
                snooze: snooze::Item {
                    kind: body.kind,
                    id,
                },
                until,
            };
            Ok((line(&snooze), Sent::Nothing))
        }
        Write::Ack => {
            let body: AckBody = serde_json::from_slice(body).map_err(bad)?;
            let id = match body.id {
                SnoozeId::Number(id) => serde_json::Value::from(id),
                SnoozeId::Name(name) => serde_json::Value::from(name),
            };
            let ack = crate::ack::Ack {
                ack: crate::ack::Item {
                    kind: body.kind,
                    id,
                },
                person: body.person.unwrap_or_else(|| listing::ME.to_owned()),
            };
            Ok((line(&ack), Sent::Nothing))
        }
        Write::Comment(remark) => Ok((line(&remark_of(*remark, body)?), Sent::Nothing)),
        Write::Pick => {
            let choice = choice_of(body)?;
            let sent = Sent::Pick(choice.pick.clone(), choice.option.clone(), choice.expected);
            Ok((line(&choice), sent))
        }
        Write::Add => {
            let add: priory_intake::request::Add = serde_json::from_slice(body).map_err(bad)?;
            if let Some(workflow) = add.workflow.as_ref().filter(|w| opted_out.contains(w)) {
                let message = format!(
                    "workflow `{workflow}` is not requestable: its file under workflows/ sets `requestable = false`"
                );
                return Err(Reply::error(400, &message));
            }
            Ok((line(&serde_json::json!({ "add": add })), Sent::Nothing))
        }
        Write::Act(task, act) => {
            let body: ActBody = serde_json::from_slice(body).map_err(bad)?;
            let takes = match *act {
                "say" => body.text.is_some() && body.step.is_none() && body.revision.is_none(),
                _ if body.pull_request.is_some() => false,
                "revive" => body.text.is_none() && body.revision.is_none(),
                "cancel" | "release" => body.text.is_none() && body.step.is_none(),
                _ => body.text.is_none() && body.step.is_none() && body.revision.is_none(),
            };
            if !takes {
                let fields = match *act {
                    "say" => "text and an optional pull_request",
                    "revive" => "an optional step",
                    "cancel" | "release" => "an optional revision",
                    _ => "no field",
                };
                return Err(Reply::error(400, &format!("{act} takes {fields}")));
            }
            let task = task
                .parse()
                .map_err(|_| Reply::error(404, &format!("there is no task {task}")))?;
            let act = tools::Act {
                act: (*act).to_owned(),
                task,
                step: body.step,
                hold: None,
                text: body.text,
                pull_request: body.pull_request,
                expected: body.revision,
                now: false,
            };
            Ok((line(&act), Sent::Task(act.task, act.expected)))
        }
        Write::Memory(..) => unreachable!("write publishes a memory verdict on the log itself"),
        Write::AbbotSay(_) => unreachable!("write publishes an abbot's message on the log itself"),
        Write::AbbotOrder => unreachable!("write checks the abbots' order against the factory"),
        Write::Runbook(_) => unreachable!("write publishes a runbook's write on the log itself"),
        Write::Move(task) => {
            let body: MoveBody = serde_json::from_slice(body).map_err(bad)?;
            let place = match (body.top, body.before, body.after) {
                (false, None, None) => None,
                (true, None, None) => Some(state::Place::Top),
                (false, Some(other), None) => Some(state::Place::Before(other)),
                (false, None, Some(other)) => Some(state::Place::After(other)),
                _ => return Err(Reply::error(400, "move takes one of top, before and after")),
            };
            if place.is_none() && body.band.is_none() {
                return Err(Reply::error(400, "move takes a band, a place or both"));
            }
            let task = task
                .parse()
                .map_err(|_| Reply::error(404, &format!("there is no task {task}")))?;
            let moved = state::Move {
                task,
                band: body.band,
                place,
                expected: body.revision,
            };
            let sent = Sent::Task(task, Some(body.revision));
            Ok((line(&state::MoveLine { r#move: moved }), sent))
        }
        Write::Subscribe => {
            let subscription: push::Subscription = serde_json::from_slice(body).map_err(bad)?;
            let change = push::Change::Subscribe(subscription);
            Ok((line(&push::Line { push: change }), Sent::Nothing))
        }
        Write::Unsubscribe => {
            let gone: Unsubscribe = serde_json::from_slice(body).map_err(bad)?;
            let change = push::Change::Unsubscribe {
                endpoint: gone.endpoint,
            };
            Ok((line(&push::Line { push: change }), Sent::Nothing))
        }
        Write::Follow => {
            let body: FollowBody = serde_json::from_slice(body).map_err(bad)?;
            let Some(resource) = crate::subscribe::resource(&body.resource) else {
                return Err(not_a_resource(&body.resource));
            };
            let request = crate::subscribe::Request {
                task: body.task,
                resource,
                expected: body.revision,
            };
            let sent = Sent::Task(request.task, request.expected);
            Ok((line(&crate::subscribe::Line { subscribe: request }), sent))
        }
        Write::Unfollow => {
            let body: UnfollowBody = serde_json::from_slice(body).map_err(bad)?;
            let Some(resource) = crate::subscribe::resource(&body.resource) else {
                return Err(not_a_resource(&body.resource));
            };
            let end = crate::subscribe::End {
                task: body.task,
                resource,
            };
            let sent = Sent::Task(end.task, None);
            Ok((line(&crate::subscribe::EndLine { unsubscribe: end }), sent))
        }
        Write::Label(task) => {
            let body: LabelBody = serde_json::from_slice(body).map_err(bad)?;
            if body.clear != body.evidence.is_none() || (body.clear && body.happened.is_some()) {
                return Err(Reply::error(
                    400,
                    "send evidence and an optional happened to mark, or clear: true alone",
                ));
            }
            let task = task
                .parse()
                .map_err(|_| Reply::error(404, &format!("there is no task {task}")))?;
            let request = crate::label::Request {
                task,
                evidence: body.evidence,
                happened: body.happened,
                clear: body.clear,
            };
            Ok((
                line(&crate::label::Line { label: request }),
                Sent::Task(task, None),
            ))
        }
        Write::TodoAdd => {
            let add: todo::Add = serde_json::from_slice(body).map_err(bad)?;
            let change = todo::Change::Add(add);
            Ok((line(&todo::Line { todo: change }), Sent::Nothing))
        }
        Write::TodoDone(id) => {
            let Empty {} = serde_json::from_slice(body).map_err(bad)?;
            let change = todo::Change::Done(*id);
            Ok((line(&todo::Line { todo: change }), Sent::Nothing))
        }
        Write::Read(seq) => {
            let Empty {} = serde_json::from_slice(body).map_err(bad)?;
            Ok((line(&crate::post::ReadLine { read: *seq }), Sent::Nothing))
        }
        Write::BatchEdit(batch) => {
            let body: serde_json::Value = serde_json::from_slice(body).map_err(bad)?;
            let (revision, _) =
                crate::batch::edit_of(&body).map_err(|error| Reply::error(400, &error))?;
            let edit = crate::batch::EditLine {
                batch_edit: crate::batch::EditRequest {
                    batch: (*batch).to_owned(),
                    body,
                },
            };
            Ok((line(&edit), Sent::Batch((*batch).to_owned(), revision)))
        }
        Write::Seen => {
            let body: SeenBody = serde_json::from_slice(body).map_err(bad)?;
            // A browser clock ahead would hide the changes until it, so a visit is now at most.
            let at = body.at.min(jiff::Timestamp::now());
            let seen = state::Visit {
                person: listing::ME.to_owned(),
                at,
                task: body.task,
            };
            Ok((line(&state::SeenLine { seen }), Sent::Nothing))
        }
        Write::AutopilotOff => {
            let Empty {} = serde_json::from_slice(body).map_err(bad)?;
            let off = autopilot::OffLine {
                autopilot: autopilot::OffVerb::Off,
            };
            Ok((line(&off), Sent::Nothing))
        }
    }
}

fn not_a_resource(resource: &str) -> Reply {
    Reply::error(
        400,
        &format!(
            "`{resource}` is not a resource: name github:owner/name#7, linear:ENG-7 or slack:C0123:1763500000.000100"
        ),
    )
}

fn line(message: &impl serde::Serialize) -> String {
    serde_json::to_string(message).expect("a socket line serializes")
}

/// The ask's number, from its number or the name of an outside ask, as `priory answer` reads it.
fn ask_id(db: &Connection, ask: &str) -> Result<i64, Reply> {
    if !ask.is_empty() && ask.bytes().all(|byte| byte.is_ascii_digit()) {
        return ask
            .parse()
            .map_err(|_| Reply::error(404, &format!("there is no ask {ask}")));
    }
    tools::ask_named(db, ask).map_err(|error| Reply::error(404, &error))
}

/// The reply to a write the daemon refused. For an ask: `404` once it is gone, `409` with the ask
/// when its revision moved or it closed. For a desk action: `404` without the task, `409` once the
/// state moved past the revision it was made on. `422` otherwise, such as an option a step does not
/// take.
fn refusal(db: &Connection, sent: Sent, refused: &str) -> Reply {
    let (id, sent) = match sent {
        Sent::Ask(id, sent) => (id, sent),
        Sent::Task(task, expected) => {
            let found = db
                .query_row("SELECT 1 FROM tasks WHERE id = ?1", [task], |_| Ok(()))
                .optional()
                .and_then(|found| Ok((found, state::revision(db)?)));
            return match found {
                Ok((None, _)) => Reply::error(404, refused),
                Ok((_, at)) if expected.is_some_and(|expected| expected != at) => {
                    Reply::error(409, refused)
                }
                Ok(_) => Reply::error(422, refused),
                Err(error) => Reply::error(500, &error.to_string()),
            };
        }
        Sent::Pick(pick, option, sent) => return pick_refusal(db, &pick, &option, sent, refused),
        Sent::Batch(batch, sent) => {
            let at = db
                .query_row(
                    "SELECT plan_revision FROM batches WHERE CAST(id AS TEXT) = ?1 OR key = ?1",
                    [&batch],
                    |row| row.get::<_, i64>(0),
                )
                .optional();
            return match at {
                Ok(None) => Reply::error(404, refused),
                Ok(Some(at)) if at != sent => Reply::error(409, refused),
                Ok(Some(_)) => Reply::error(422, refused),
                Err(error) => Reply::error(500, &error.to_string()),
            };
        }
        Sent::Nothing => return Reply::error(422, refused),
    };
    match listing::listed_ask(db, id) {
        Ok(None) => Reply::error(404, refused),
        Ok(Some(ask)) if ask["state"] != "open" || ask["revision"] != sent => Reply::json(
            409,
            serde_json::json!({ "error": refused, "ask": ask }).to_string(),
        ),
        Ok(Some(_)) => Reply::error(422, refused),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// The reply to a pick the daemon refused: `404` once no report holds it, `409` once its report
/// moved past the revision sent, or the pick holds this choice or an applied one. A pick this write recorded, whose request
/// then failed to publish, gets `422`, as does any other refusal.
fn pick_refusal(db: &Connection, pick: &str, option: &str, sent: i64, refused: &str) -> Reply {
    // `sections::pick` words a recorded pick so, whatever followed it.
    if refused.starts_with(&format!("pick {pick} is {option} at revision ")) {
        return Reply::error(422, refused);
    }
    let found = db
        .query_row(
            "SELECT reports.revision, json_extract(row.value, '$.pick.chosen'),
               json_extract(row.value, '$.pick.applied') IS NOT NULL
             FROM reports, json_each(reports.report, '$.sections') AS section,
               json_each(section.value, '$.rows') AS row
             WHERE json_extract(row.value, '$.pick.id') = ?1 LIMIT 1",
            [pick],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        )
        .optional();
    match found {
        Ok(None) => Reply::error(404, refused),
        Ok(Some((at, chosen, applied)))
            if at != sent
                || (chosen.is_some() && (applied || chosen.as_deref() == Some(option))) =>
        {
            Reply::error(409, refused)
        }
        Ok(Some(_)) => Reply::error(422, refused),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// A report's `since=WINDOW&by=SPLIT` query: its window, and its split, one of `splits`, the
/// first by default.
fn window_by(
    db: &Connection,
    report: &str,
    query: &str,
    splits: &[&str],
) -> Result<(report::Window, String), Reply> {
    let (mut since, mut by) = (None, splits[0].to_owned());
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let Some((name @ ("since" | "by"), value)) = pair.split_once('=') else {
            return Err(Reply::error(
                400,
                &format!("{report} takes since=WINDOW and by=SPLIT"),
            ));
        };
        let Some(value) = decode(value) else {
            return Err(Reply::error(
                400,
                &format!("{name} is not percent-encoded UTF-8"),
            ));
        };
        match name {
            "since" => since = Some(value),
            _ => by = value,
        }
    }
    if !splits.contains(&by.as_str()) {
        return Err(Reply::error(
            400,
            &format!("by is none of {}", splits.join(", ")),
        ));
    }
    let now = intake::now().map_err(|error| Reply::error(500, &error))?;
    let window = report::window(db, since.as_deref(), &now.to_string())
        .map_err(|refusal| Reply::error(400, &refusal))?;
    Ok((window, by))
}

/// `GET /api/costs?since=WINDOW&by=SPLIT`: what `priory costs --json` prints.
fn costs(db: &Connection, served: &Served, query: &str) -> Reply {
    let (window, by) = match window_by(db, "costs", query, &report::BY) {
        Ok(window_by) => window_by,
        Err(reply) => return reply,
    };
    let now = match intake::now() {
        Ok(now) => now.to_string(),
        Err(error) => return Reply::error(500, &error),
    };
    let spend = crate::spend::report(db, &served.book, &now)
        .and_then(|caps| crate::spend::held(db).map(|held| (caps, held)));
    let (caps, held) = match spend {
        Ok(spend) => spend,
        Err(error) => return Reply::error(500, &error.to_string()),
    };
    match report::costs(db, &served.prices, &served.runners, &window, &by) {
        Ok(costs) => Reply::json(200, costs.with_caps(caps, held).json().to_string()),
        Err(error) => Reply::error(500, &error),
    }
}

/// `GET /api/grades?since=WINDOW`: what `priory grades --json` prints.
fn grades(db: &Connection, query: &str) -> Reply {
    let mut since = None;
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let Some(("since", value)) = pair.split_once('=') else {
            return Reply::error(400, "grades takes since=WINDOW");
        };
        let Some(value) = decode(value) else {
            return Reply::error(400, "since is not percent-encoded UTF-8");
        };
        since = Some(value);
    }
    let now = match intake::now() {
        Ok(now) => now.to_string(),
        Err(error) => return Reply::error(500, &error),
    };
    let since = match since
        .map(|since| report::start(db, &since, &now))
        .transpose()
    {
        Ok(since) => since,
        Err(refusal) => return Reply::error(400, &refusal),
    };
    match grades::grades(db, since, false) {
        Ok(grades) => Reply::json(200, grades.json().to_string()),
        Err(error) => Reply::error(500, &error),
    }
}

/// `GET /api/attention?since=WINDOW&by=SPLIT`: what `priory report attention --json` prints.
fn attention(db: &Connection, query: &str) -> Reply {
    let (window, by) = match window_by(db, "attention", query, &report::attention::BY) {
        Ok(window_by) => window_by,
        Err(reply) => return reply,
    };
    match report::attention::attention(db, &window, &by) {
        Ok(attention) => Reply::json(200, attention.json().to_string()),
        Err(error) => Reply::error(500, &error),
    }
}

/// `GET /api/journals`: each trigger with a journal, with its trigger's `keep` and `reads`.
fn journals(db: &Connection, served: &Served) -> Reply {
    match crate::journals::listed(db) {
        Ok(mut listed) => {
            for journal in &mut listed {
                let trigger = journal["trigger"].as_str().unwrap_or_default();
                let kept = served.journals.get(trigger);
                journal["keep"] = kept.map_or(serde_json::Value::Null, |kept| kept["keep"].clone());
                journal["reads"] = kept.map_or(serde_json::json!([]), |kept| kept["reads"].clone());
            }
            Reply::json(200, serde_json::json!({ "journals": listed }).to_string())
        }
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// `GET /api/journals/{trigger}?before=SEQ&kind=KIND`: a page of its entries, newest first;
/// `GET /api/journals/{trigger}/documents`: its documents without their bodies; and
/// `GET /api/journals/{trigger}/documents/{name}`: one document with its body.
fn journal(db: &Connection, rest: &str, query: &str) -> Reply {
    // Each part is percent-encoded, so a `/` inside a trigger or document name never splits it.
    let parts: Vec<Option<String>> = rest.split('/').map(decode).collect();
    let (trigger, documents, name) = match &parts[..] {
        [Some(trigger)] => (trigger, false, None),
        [Some(trigger), Some(part)] if part == "documents" => (trigger, true, None),
        [Some(trigger), Some(part), Some(name)] if part == "documents" => {
            (trigger, true, Some(name))
        }
        _ => return Reply::error(404, "no such path"),
    };
    if trigger.is_empty() || name.is_some_and(String::is_empty) {
        return Reply::error(404, "no such path");
    }
    let read = if documents {
        if !query.is_empty() {
            return Reply::error(400, "documents take no parameter");
        }
        match name {
            None => crate::journals::listed_documents(db, trigger),
            Some(name) => match crate::journals::opened_document(db, trigger, name) {
                Ok(Some(document)) => Ok(document),
                Ok(None) => return Reply::error(404, "no such document"),
                Err(error) => Err(error),
            },
        }
    } else {
        let (mut before, mut kind) = (None, None);
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            match pair.split_once('=') {
                Some(("before", value)) => match value.parse::<i64>() {
                    Ok(seq) => before = Some(seq),
                    Err(_) => return Reply::error(400, "before is a log position"),
                },
                Some(("kind", value)) => match decode(value) {
                    Some(value) => kind = Some(value),
                    None => return Reply::error(400, "kind is not percent-encoded UTF-8"),
                },
                _ => return Reply::error(400, "a journal takes before=SEQ and kind=KIND"),
            }
        }
        crate::journals::page(db, trigger, before, kind.as_deref())
    };
    match read {
        Ok(read) => Reply::json(200, read.to_string()),
        Err(error) => Reply::error(500, &error.to_string()),
    }
}

/// The time from which `/api/tasks` keeps ended tasks: a week ago, or none for `all=1`.
fn since(query: &str) -> Result<Option<String>, Reply> {
    match query {
        "all=1" => Ok(None),
        "" => week_ago(),
        _ => Err(Reply::error(400, "this listing takes one parameter: all=1")),
    }
}

/// The repository and number of `github:OWNER/REPO#N`.
fn pull_request(resource: &str) -> Option<(String, u64)> {
    let (repo, number) = resource.strip_prefix("github:")?.split_once('#')?;
    let (owner, name) = repo.split_once('/')?;
    let part = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    (part(owner) && part(name))
        .then(|| Some((repo.to_owned(), number.parse().ok()?)))
        .flatten()
}

/// The time a week ago, from which a listing keeps closed rows.
fn week_ago() -> Result<Option<String>, Reply> {
    let now = intake::now().map_err(|error| Reply::error(500, &error))?;
    let week = now
        .checked_sub(jiff::SignedDuration::from_hours(7 * 24))
        .map_err(|error| Reply::error(500, &error.to_string()))?;
    Ok(Some(week.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()))
}

/// A query value with its `%XX` escapes and `+` decoded; none when an escape or the UTF-8 is broken.
pub(crate) fn decode(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        bytes.push(match byte {
            b'+' => b' ',
            b'%' => {
                let hex = std::str::from_utf8(rest.get(..2)?)
                    .ok()
                    .filter(|hex| hex.bytes().all(|digit| digit.is_ascii_hexdigit()))?;
                rest = &rest[2..];
                u8::from_str_radix(hex, 16).ok()?
            }
            byte => byte,
        });
    }
    String::from_utf8(bytes).ok()
}

/// A web view file, or the page itself for any other path, such as `/asks/42`.
fn web_file(path: &str) -> Reply {
    let chart = path
        .strip_prefix("/chart.")
        .and_then(|rest| rest.strip_suffix(".js"))
        == Some(CHART_HASH);
    let found = WEB
        .iter()
        .find(|(served, _, _)| *served == path)
        .map(|(_, kind, body)| (*kind, *body))
        .or(chart.then_some((JS, CHART)));
    let (kind, body) = match found {
        Some(found) => found,
        None if path.starts_with("/fonts/")
            || path.starts_with("/tokens/")
            || (path
                .strip_prefix('/')
                .is_some_and(|name| !name.contains('/') && name.contains('.'))
                && path != "/index.html") =>
        {
            return Reply::error(404, "no such file");
        }
        None => ("text/html; charset=utf-8", INDEX),
    };
    Reply {
        status: 200,
        kind,
        headers: Cow::Borrowed(WEB_HEADERS),
        body: body.into(),
    }
}

/// The requests `/api/events` holds, which share one connection: each reads the revision alone.
struct Waiting {
    db: Mutex<Result<Connection, String>>,
    /// The last revision read, and when: a read serves every request that waits.
    last: Mutex<Option<(Instant, i64)>>,
    held: AtomicUsize,
}

/// How often the requests that wait read the revision.
const LOOK: Duration = Duration::from_millis(100);

impl Waiting {
    fn new() -> Self {
        Waiting {
            db: Mutex::new(state::read_only()),
            last: Mutex::new(None),
            held: AtomicUsize::new(0),
        }
    }

    /// The revision, as read at `after` or later.
    fn revision(&self, after: Instant) -> Result<i64, String> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, revision)) = last.filter(|(at, _)| *at >= after) {
            return Ok(revision);
        }
        let now = Instant::now();
        let db = self.db.lock().unwrap_or_else(PoisonError::into_inner);
        let db = db.as_ref().map_err(Clone::clone)?;
        let revision = state::revision(db).map_err(|error| error.to_string())?;
        *last = Some((now, revision));
        Ok(revision)
    }

    /// `/api/events?since=REV[&timeout=SECONDS]`: the revision once it differs from `since`, or the
    /// same one after the timeout. Refuses a request that would wait past `WAITERS` held at once
    /// with `503`.
    fn events(&self, request: &Request) -> Reply {
        if request.method != "GET" {
            return Reply::error(405, "only GET is served");
        }
        let query = request.path.split_once('?').map_or("", |(_, query)| query);
        let (mut since, mut timeout) = (None, Some(WAIT));
        for pair in query.split('&').filter(|pair| !pair.is_empty()) {
            match pair.split_once('=') {
                Some(("since", value)) => since = value.parse::<i64>().ok(),
                Some(("timeout", value)) => {
                    timeout = value.parse().ok().filter(|seconds| *seconds <= WAIT)
                }
                _ => return Reply::error(400, "events takes since=REV and timeout=SECONDS"),
            }
        }
        let (Some(since), Some(timeout)) = (since, timeout) else {
            return Reply::error(
                400,
                "events needs since=REV, and timeout=SECONDS of at most 25",
            );
        };
        let answer = |revision: Result<i64, String>| match revision {
            Ok(revision) => {
                Reply::json(200, serde_json::json!({ "revision": revision }).to_string())
            }
            Err(error) => Reply::error(500, &error),
        };
        let deadline = Instant::now() + Duration::from_secs(timeout);
        match self.revision(request.arrived) {
            Ok(revision) if revision == since && timeout > 0 => {}
            ready => return answer(ready),
        }
        let held = self
            .held
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |held| {
                (held < WAITERS).then_some(held + 1)
            });
        if held.is_err() {
            return Reply::error(503, "too many requests wait on events: retry in a second");
        }
        let _slot = Slot(&self.held);
        loop {
            std::thread::sleep(LOOK);
            match self.revision(Instant::now() - LOOK / 2) {
                Ok(revision) if revision == since && Instant::now() < deadline => {}
                ready => return answer(ready),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Write, pull_request, write_line};
    use proptest::prelude::*;

    thread_local! {
        static DB: rusqlite::Connection = crate::state::memory();
    }

    proptest! {
        #[test]
        fn a_move_body_becomes_one_move_line_or_is_refused(
            body in r#"\{("revision": ?[0-9]{1,3}|"band": ?"[a-z]{0,6}"|"top": ?(true|false)|"before": ?[0-9]|"after": ?[0-9]|"x": ?1)(, ?("band": ?"[a-z]{0,6}"|"top": ?(true|false)|"before": ?[0-9]|"after": ?[0-9])){0,3}\}|.{0,40}"#
        ) {
            // A move reads nothing, so one migrated state serves every case.
            let written = DB.with(|db| write_line(db, &Write::Move("2"), body.as_bytes(), &[]));
            if let Ok((line, _)) = written {
                let line: crate::state::MoveLine = serde_json::from_str(&line).unwrap();
                prop_assert!(line.r#move.band.is_some() || line.r#move.place.is_some());
                prop_assert_eq!(line.r#move.task, 2);
            }
        }

        #[test]
        fn an_answer_body_keeps_the_id_of_its_call_or_is_refused(
            call in "[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-8[0-9a-f]{3}-[0-9a-f]{12}|.{0,60}"
        ) {
            let body = serde_json::json!({ "option": "a", "revision": 1, "call": call }).to_string();
            let written = DB.with(|db| {
                db.execute("INSERT OR IGNORE INTO asks (id, kind, name, question, options)
                    VALUES (1, 'outside', '1', 'q', '[]')", []).unwrap();
                write_line(db, &Write::Answer("1".to_owned()), body.as_bytes(), &[])
            });
            if let Ok((line, _)) = written {
                let line: crate::tools::Called<crate::tools::Answer> = serde_json::from_str(&line).unwrap();
                prop_assert_eq!(line.call, Some(call.parse::<uuid::Uuid>().unwrap()));
                prop_assert_eq!(line.write.ask, 1);
            }
        }

        #[test]
        fn a_plan_comment_body_becomes_one_comment_line_or_is_refused(
            body in r#"\{("revision": ?-?[0-9]{1,20}|"file": ?(null|"[a-z/.]{0,8}")|"first": ?-?[0-9]{1,22}|"last": ?-?[0-9]{1,22}|"quote": ?"[a-z\\]{0,4}"|"body": ?"[a-z ]{0,6}"|"x": ?1)(, ?("revision": ?-?[0-9]{1,20}|"file": ?(null|"[a-z/.]{0,8}")|"first": ?-?[0-9]{1,22}|"last": ?-?[0-9]{1,22}|"quote": ?"[a-z]{0,4}"|"body": ?"[a-z ]{0,6}")){0,6}\}|.{0,60}"#
        ) {
            let written = DB.with(|db| {
                db.execute("INSERT OR IGNORE INTO asks (id, kind, name, question, options)
                    VALUES (1, 'outside', '1', 'q', '[]')", []).unwrap();
                write_line(db, &Write::PlanComment("1".to_owned()), body.as_bytes(), &[])
            });
            if let Ok((line, _)) = written {
                let sent: serde_json::Value = serde_json::from_str(&body).unwrap();
                let line: crate::plan::CommentLine = serde_json::from_str(&line).unwrap();
                prop_assert_eq!(line.plan_comment, 1);
                prop_assert_eq!(Some(line.first as u64), sent["first"].as_u64());
                prop_assert_eq!(Some(line.last as u64), sent["last"].as_u64());
                prop_assert_eq!(Some(line.revision), sent["revision"].as_i64());
            }
        }

        #[test]
        fn a_plan_uncomment_names_one_comment_or_is_refused(
            comment in "-?[0-9]{1,22}|.{0,12}",
            body in r#"\{"revision": ?-?[0-9]{1,20}\}|\{"revision": ?1, ?"x": ?1\}|.{0,30}"#
        ) {
            let written = DB.with(|db| {
                db.execute("INSERT OR IGNORE INTO asks (id, kind, name, question, options)
                    VALUES (1, 'outside', '1', 'q', '[]')", []).unwrap();
                write_line(db, &Write::PlanUncomment("1".to_owned(), &comment), body.as_bytes(), &[])
            });
            if let Ok((line, _)) = written {
                let line: crate::plan::UncommentLine = serde_json::from_str(&line).unwrap();
                prop_assert_eq!(line.plan_uncomment, comment.parse::<i64>().unwrap());
                prop_assert_eq!(line.ask, 1);
            }
        }

        #[test]
        fn a_label_body_becomes_one_mark_or_one_clear_or_is_refused(
            body in r#"\{("evidence": ?"[a-z:/.]{0,12}"|"happened": ?"[0-9-]{0,10}"|"clear": ?(true|false)|"x": ?1)(, ?("evidence": ?"[a-z:/]{0,8}"|"happened": ?"[0-9-]{0,10}"|"clear": ?(true|false))){0,2}\}|.{0,40}"#
        ) {
            let written = DB.with(|db| write_line(db, &Write::Label("3"), body.as_bytes(), &[]));
            if let Ok((line, _)) = written {
                let line: crate::label::Line = serde_json::from_str(&line).unwrap();
                prop_assert_eq!(line.label.clear, line.label.evidence.is_none());
                prop_assert!(!line.label.clear || line.label.happened.is_none());
                prop_assert_eq!(line.label.task, 3);
            }
        }

        #[test]
        fn a_pr_parameter_parses_to_the_resource_it_names_or_is_refused(
            text in "(github:)?[a-z./#0-9+-]{0,30}|.{0,40}"
        ) {
            if let Some((repo, number)) = pull_request(&text) {
                let resource = format!("github:{repo}#{number}");
                prop_assert_eq!(pull_request(&resource), Some((repo, number)));
            }
        }
    }

    #[test]
    fn a_pr_parameter_names_a_github_pull_request() {
        assert_eq!(
            pull_request("github:o-1/r.s#7"),
            Some(("o-1/r.s".to_owned(), 7))
        );
        for bad in [
            "github:o/r",
            "github:o#7",
            "github:/r#7",
            "github:o/r/x#7",
            "linear:E-7",
        ] {
            assert_eq!(pull_request(bad), None, "{bad}");
        }
    }
}
