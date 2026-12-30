//! The HTTP server over the state: `/api` as JSON, with `web` the web view's files, and with a
//! GitHub webhook its signed deliveries.

use crate::{grades, state};
use priory_factory::factory::{Factory, Terminal};
use priory_intake::intake::{
    CloudwatchWebhook, FigmaWebhook, Github, HoneycombWebhook, IntercomWebhook, LinearWebhook,
    SentryWebhook,
};
use priory_intake::log;
use priory_runtime::http::{self, Reply, Request};
use priory_runtime::runtime;
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, PoisonError, RwLock};
use std::thread::JoinHandle;

mod abbots;
mod description;
mod diffs;
mod files;
mod guides;
mod handovers;
mod lines;
mod pull_reviews;
mod pulls;
mod relay;
mod remote;
mod reports;
mod reviews;
mod routes;
mod runbooks;
mod screens;
mod typing;
mod views;
mod waiting;
mod wants;
mod writes;

use abbots::*;
use lines::*;
use remote::*;
use routes::*;
use typing::*;
pub(crate) use views::*;
use waiting::*;
use writes::*;

const GITHUB: &str = "/hooks/github";
const LINEAR: &str = "/hooks/linear";
const SENTRY: &str = "/hooks/sentry";
const FIGMA: &str = "/hooks/figma";
const CLOUDWATCH: &str = "/hooks/cloudwatch";
const HONEYCOMB: &str = "/hooks/honeycomb";
const INTERCOM: &str = "/hooks/intercom";
/// How long `/api/events` holds a request without a change, at most and by default.
const WAIT: u64 = 25;
/// Requests `/api/events` holds at once: half the connections `http` takes.
const WAITERS: usize = 128;
/// Screens read at once, so a hung tmux server holds at most this many workers.
const SNAPSHOTS: usize = 2;

/// A web view file at `$path`, read from `$source`. With `brotli`, its Brotli form too, which
/// `build.rs` writes.
macro_rules! asset {
    ($path:literal, $kind:expr, $source:literal) => {
        files::File {
            key: $path,
            kind: $kind,
            plain: include_bytes!(concat!("../../../", $source)).as_slice(),
            brotli: None,
        }
    };
    ($path:literal, $kind:expr, $source:literal, brotli) => {
        files::File {
            key: $path,
            kind: $kind,
            plain: include_bytes!(concat!("../../../", $source)).as_slice(),
            brotli: Some(include_bytes!(concat!(env!("OUT_DIR"), "/", $source, ".br")).as_slice()),
        }
    };
}

const JS: &str = "text/javascript; charset=utf-8";
const INDEX: files::File = asset!(
    "/index.html",
    "text/html; charset=utf-8",
    "crates/priory-core/web/index.html"
);

/// Mermaid, which the page imports only when it shows a chart, at `/chart.<CHART_HASH>.js` alone, so
/// a page of one build never draws with another's. `corepack pnpm web:build` writes both files.
const CHART: files::File = asset!(
    "/chart.js",
    JS,
    "crates/priory-core/web/dist/chart.js",
    brotli
);
const CHART_HASH: &str = include_str!("../web/dist/chart.hash");

/// The review page's own code, its diff library, the library's worker and one grammar a language,
/// under `/diff.<DIFF_HASH>/` alone, which app.js imports only when a review opens.
const DIFF: &[files::File] = &[
    asset!(
        "/page.js",
        JS,
        "crates/priory-core/web/dist/diff/page.js",
        brotli
    ),
    asset!(
        "/view.js",
        JS,
        "crates/priory-core/web/dist/diff/view.js",
        brotli
    ),
    asset!(
        "/worker.js",
        JS,
        "crates/priory-core/web/dist/diff/worker.js",
        brotli
    ),
    asset!(
        "/rust.js",
        JS,
        "crates/priory-core/web/dist/diff/rust.js",
        brotli
    ),
    asset!(
        "/typescript.js",
        JS,
        "crates/priory-core/web/dist/diff/typescript.js",
        brotli
    ),
    asset!(
        "/tsx.js",
        JS,
        "crates/priory-core/web/dist/diff/tsx.js",
        brotli
    ),
    asset!(
        "/javascript.js",
        JS,
        "crates/priory-core/web/dist/diff/javascript.js",
        brotli
    ),
    asset!(
        "/jsx.js",
        JS,
        "crates/priory-core/web/dist/diff/jsx.js",
        brotli
    ),
    asset!(
        "/css.js",
        JS,
        "crates/priory-core/web/dist/diff/css.js",
        brotli
    ),
    asset!(
        "/html.js",
        JS,
        "crates/priory-core/web/dist/diff/html.js",
        brotli
    ),
    asset!(
        "/json.js",
        JS,
        "crates/priory-core/web/dist/diff/json.js",
        brotli
    ),
    asset!(
        "/toml.js",
        JS,
        "crates/priory-core/web/dist/diff/toml.js",
        brotli
    ),
    asset!(
        "/yaml.js",
        JS,
        "crates/priory-core/web/dist/diff/yaml.js",
        brotli
    ),
    asset!(
        "/sql.js",
        JS,
        "crates/priory-core/web/dist/diff/sql.js",
        brotli
    ),
    asset!(
        "/python.js",
        JS,
        "crates/priory-core/web/dist/diff/python.js",
        brotli
    ),
    asset!(
        "/shellscript.js",
        JS,
        "crates/priory-core/web/dist/diff/shellscript.js",
        brotli
    ),
    asset!(
        "/nix.js",
        JS,
        "crates/priory-core/web/dist/diff/nix.js",
        brotli
    ),
    asset!(
        "/terraform.js",
        JS,
        "crates/priory-core/web/dist/diff/terraform.js",
        brotli
    ),
    asset!(
        "/markdown.js",
        JS,
        "crates/priory-core/web/dist/diff/markdown.js",
        brotli
    ),
];
const DIFF_HASH: &str = include_str!("../web/dist/diff.hash");
const CSS: &str = "text/css; charset=utf-8";
const WOFF2: &str = "font/woff2";

/// The web view's files, each under the path it is served at.
const WEB: &[files::File] = &[
    asset!("/boot.js", JS, "crates/priory-core/web/boot.js"),
    // The bundle of app.js and its view models; corepack pnpm web:build writes it.
    asset!("/app.js", JS, "crates/priory-core/web/dist/app.js", brotli),
    // The worker that parses long agent markdown off the page's thread.
    asset!(
        "/md-worker.js",
        JS,
        "crates/priory-core/web/dist/md-worker.js",
        brotli
    ),
    // The license texts of the packages app.js, md-worker.js and chart.js hold; web:build writes it too.
    asset!(
        "/licenses.txt",
        "text/plain; charset=utf-8",
        "crates/priory-core/web/dist/LICENSES.txt",
        brotli
    ),
    asset!("/sw.js", JS, "crates/priory-core/web/sw.js", brotli),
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
    asset!("/app.css", CSS, "crates/priory-core/web/app.css", brotli),
    asset!(
        "/tokens/structure.css",
        CSS,
        "design/tokens/structure.css",
        brotli
    ),
    asset!(
        "/tokens/themes.css",
        CSS,
        "design/tokens/themes.css",
        brotli
    ),
    asset!("/favicon.ico", "image/x-icon", "design/logo/favicon.ico"),
    asset!("/favicon.svg", "image/svg+xml", "design/logo/favicon.svg"),
    asset!(
        "/apple-touch-icon.png",
        "image/png",
        "design/logo/apple-touch-icon.png"
    ),
    asset!(
        "/fonts/geist-400-700.woff2",
        WOFF2,
        "design/fonts/geist-400-700.woff2"
    ),
    asset!(
        "/fonts/geist-mono-400-600.woff2",
        WOFF2,
        "design/fonts/geist-mono-400-600.woff2"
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
/// are the avatars and an ask's pictures, and `blob:` media its videos, that the page reads with
/// its token.
const WEB_HEADERS: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; \
    style-src 'self'; font-src 'self'; img-src 'self' blob:; media-src blob:; connect-src 'self'; manifest-src 'self'; \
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
    priory_intake::intake::pull_body::configure(factory);
    drop(state::read_only()?);
    crate::pending::start(factory);
    let listener =
        TcpListener::bind(listen).map_err(|error| format!("listen on {listen}: {error}"))?;
    let bound = listener
        .local_addr()
        .map_err(|error| format!("listen on {listen}: {error}"))?;
    let web = config.web;
    let snapshots = Arc::new(AtomicUsize::new(0));
    let tails = Tails::new(snapshots.clone());
    let live = Arc::new(RwLock::new(Arc::new(Served::of(
        factory,
        config.terminal,
        snapshots.clone(),
        tails.clone(),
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
    let origins = config.extension_origins.clone();
    let wait = move |request: &Request| waiting.events(request);
    let make = move || {
        let db = state::read_only();
        let shared = Arc::clone(&shared);
        let home = runtime::home();
        let live = served.clone();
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
                _ if matches!(request.method, "POST" | "DELETE") => {
                    write(&db, &home, &served, request)
                }
                _ => {
                    let read = || route(&db, &home, &served, web, request);
                    let key = priory_intake::intake::now()
                        .ok()
                        .and_then(|now| shared_key(request, now));
                    match (&db, key) {
                        (Ok(db), Some((key, kept))) => {
                            shared.read(db, &served, (&key, kept), request, read)
                        }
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
        tails,
    })
}

/// A running server: its threads, and what they read from the factory.
pub struct Server {
    pub workers: Vec<JoinHandle<()>>,
    live: Arc<RwLock<Arc<Served>>>,
    terminal: Terminal,
    snapshots: Arc<AtomicUsize>,
    tails: Arc<Tails>,
}

impl Server {
    /// Serves what `factory` holds from the next request on. `[serve]` itself waits for a restart.
    pub fn update(&self, factory: &Factory) {
        let served = Served::of(
            factory,
            self.terminal,
            self.snapshots.clone(),
            self.tails.clone(),
        );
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

/// 128 random bits as hex, from the kernel.
pub(crate) fn new_secret() -> Result<String, String> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut bytes))
        .map_err(|error| format!("read /dev/urandom: {error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// A web view file, or the page itself for any other path, such as `/asks/42`.
fn web_file(request: &Request, path: &str) -> Reply {
    let chart = path
        .strip_prefix("/chart.")
        .and_then(|rest| rest.strip_suffix(".js"))
        == Some(CHART_HASH);
    let diff = path
        .strip_prefix("/diff.")
        .and_then(|rest| rest.strip_prefix(DIFF_HASH))
        .and_then(|name| DIFF.iter().find(|file| file.key == name));
    let found = WEB
        .iter()
        .find(|file| file.key == path)
        .or(chart.then_some(&CHART))
        .or(diff);
    let file = match found {
        Some(found) => found,
        None if path.starts_with("/fonts/")
            || path.starts_with("/tokens/")
            || path.starts_with("/diff.")
            || (path
                .strip_prefix('/')
                .is_some_and(|name| !name.contains('/') && name.contains('.'))
                && path != "/index.html") =>
        {
            return Reply::error(404, "no such file");
        }
        None => &INDEX,
    };
    files::reply(request, file, WEB_HEADERS)
}

// Outside `serve/`, whose files the reference tests read for the paths the server serves.
#[cfg(test)]
#[path = "serve_kept_tests.rs"]
mod kept_tests;
