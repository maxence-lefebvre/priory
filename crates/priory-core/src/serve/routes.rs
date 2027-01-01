//! What the server reads from the factory, and the route of each request to its handler.

use super::{
    NOT_TYPING, Typing, Write, abbot, abbots, abbots_order, ask_picture, attention, batches, costs,
    decode, evidence, grades, journal, journals, live_runs, pull_request, remote_picture,
    remote_task, runbooks, since, terminal, web_file, week_ago,
};
use crate::shared::Kept;
use crate::{listing, push, screen, sections, state};
use priory_factory::factory::{Factory, Price, Terminal, Trigger};
use priory_intake::intake::{self};
use priory_runtime::http::{Lane, Reply, Request};
use rusqlite::Connection;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

/// Where a write to another runner's ask goes: the factory's log, and the runners it knows, as the
/// last reload read them.
pub(super) struct Remote {
    pub(super) log: priory_factory::factory::EventLog,
    pub(super) runners: Vec<String>,
    /// Each runner's filters, which a give honours.
    pub(super) filters: BTreeMap<String, Vec<priory_factory::filters::Filter>>,
}

/// What every server thread reads from the factory, when the server starts and on each reload.
pub(super) struct Served {
    views: String,
    links: String,
    flows: serde_json::Value,
    /// The gates of each irreversible step, for the flows' `risk_estimate`.
    gates: crate::risk::Gates,
    schedules: Vec<(String, Trigger)>,
    /// The schedules that may write reports, for `GET /api/reports/due`.
    writers: Vec<crate::sections::due::Writer>,
    /// The requestable workflows: the Add controls' choices.
    workflows: Vec<String>,
    /// The workflows `POST /api/request` refuses.
    pub(super) opted_out: Vec<String>,
    default_workflow: Option<String>,
    lanes: BTreeMap<String, priory_factory::lanes::Lane>,
    /// `GET /api/request`: what the Add control prefills and offers.
    request: String,
    pub(super) prices: BTreeMap<String, Price>,
    /// The spend caps and what prices them, for `GET /api/costs`.
    pub(super) book: crate::spend::Book,
    /// The factory's runners, whose costs `GET /api/costs` counts.
    pub(super) runners: Vec<String>,
    /// The usage caps, for `GET /api/usage`.
    usage: BTreeMap<priory_factory::usage::PlanWindow, priory_factory::usage::UsageCap>,
    /// This machine's other Claude accounts, each name with its folder, for `GET /api/usage`.
    accounts: Vec<priory_factory::factory::Account>,
    pub(super) terminal: Terminal,
    /// Whether another runner's task page reads its detail, and its run's screen, over the log.
    pub(super) task_details: bool,
    pub(super) task_screens: bool,
    /// The secret values the terminal hides, read when the server starts.
    pub(super) secrets: Vec<String>,
    /// Screens being read now, kept across reloads.
    pub(super) snapshots: Arc<AtomicUsize>,
    /// The live runs' last terminal lines, kept across reloads.
    pub(super) tails: Arc<super::Tails>,
    /// The factory's `[kit]`, for the memories a candidate on the desk replaces.
    kit: Option<priory_factory::factory::Kit>,
    /// The factory's `[memories]`, for the same.
    memories_repo: Option<priory_factory::factory::MemoriesRepo>,
    /// The factory's own memories, each name's text.
    memories: BTreeMap<String, String>,
    /// Each trigger's journal `keep` and `reads`, for `GET /api/journals`.
    pub(super) journals: BTreeMap<String, serde_json::Value>,
    /// The factory's abbots, for `GET /api/abbots/{id}`.
    pub(super) abbots: crate::abbots::Abbots,
    /// Each abbot's message trigger, if it has one, for `POST /api/abbots/{id}/say`.
    pub(super) messages: BTreeMap<String, Option<Trigger>>,
    /// The log and runner files the writes to another runner check.
    pub(super) remote: Remote,
    /// The repositories the factory names, which a pull request's review page may read.
    pub(super) repos: Vec<String>,
    /// The factory's workflows, which decide whether a lead may take each ask on the desk, and
    /// whether a task's page offers Say.
    pub(super) leads: crate::handover::Workflows,
    /// The model a review guide's run uses, which a read with no guide names.
    guide_model: String,
}

impl Served {
    pub(super) fn of(
        factory: &Factory,
        terminal: Terminal,
        snapshots: Arc<AtomicUsize>,
        tails: Arc<super::Tails>,
    ) -> Served {
        Served {
            views: listing::views(factory).to_string(),
            links: listing::links(factory).to_string(),
            flows: listing::flows(factory, None),
            gates: crate::risk::Gates::of(factory),
            schedules: listing::schedule_triggers(factory),
            writers: crate::sections::due::writers(factory),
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
                "repos": repos(factory),
            })
            .to_string(),
            prices: factory.prices.clone(),
            book: crate::spend::Book::new(factory),
            runners: factory.runners.keys().cloned().collect(),
            remote: Remote {
                log: factory.log().clone(),
                runners: factory.runners.keys().cloned().collect(),
                filters: factory
                    .runners
                    .iter()
                    .map(|(name, file)| (name.clone(), file.value.filters.clone()))
                    .collect(),
            },
            usage: crate::plan_usage::caps(factory),
            accounts: crate::plan_usage::accounts::named(factory),
            repos: repos(factory),
            leads: factory.workflows.clone(),
            guide_model: crate::guide::model(factory).0.to_owned(),
            terminal,
            task_details: crate::runners::details::on(factory),
            task_screens: factory.log().task_screens,
            secrets: screen::secrets(&factory.secret_envs()),
            snapshots,
            tails,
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

/// The repositories `factory` names, each once, as it writes them.
fn repos(factory: &Factory) -> Vec<String> {
    let mut repos: Vec<String> = Vec::new();
    for repo in factory.named_repos() {
        if !repos.iter().any(|named| named.eq_ignore_ascii_case(repo)) {
            repos.push(repo.to_owned());
        }
    }
    repos
}

/// The listings `http` computes in their own lane.
const LISTED: [&str; 16] = [
    "/api/desk",
    "/api/asks",
    "/api/inbox",
    "/api/queue",
    "/api/tasks",
    "/api/runs",
    "/api/reports",
    "/api/reports/latest",
    "/api/reports/unread",
    "/api/reports/due",
    "/api/costs",
    "/api/grades",
    "/api/attention",
    "/api/flows",
    "/api/runbooks",
    "/api/history",
];

/// The lane a request waits in. Webhooks stay beside the reads: each publishes on the log.
pub(super) fn lane(request: &Request) -> Lane {
    let (path, query) = request.path.split_once('?').unwrap_or((request.path, ""));
    match path {
        _ if matches!(request.method, "POST" | "DELETE") && path.starts_with("/api/") => {
            Lane::Write
        }
        "/api/events" => Lane::Wait,
        _ if path.starts_with("/api/tasks/")
            && (path.ends_with("/files")
                || path.ends_with("/diff")
                || path.ends_with("/review")
                || path.ends_with("/description")
                || path.ends_with("/guide")) =>
        {
            Lane::Diff
        }
        _ if path.starts_with("/api/pulls/") => Lane::Diff,
        "/api/tasks" if query.starts_with("pr=") => Lane::Read,
        _ if LISTED.contains(&path) => Lane::Listing,
        _ => Lane::Read,
    }
}

/// The listings whose kept body stands until a table their read used changes. Their bodies follow
/// the clock too, so their key names the minute.
const BY_TABLES: [&str; 3] = ["/api/desk", "/api/asks", "/api/tasks"];

/// The key under which requests share one computed body, and what that body stands on, or none
/// for a request that computes its own: the listings and one task's detail by path, and the
/// abbots and `BY_TABLES` by path and minute of `now`, since their schedules, ages and day's
/// spend follow the clock.
pub(crate) fn shared_key(request: &Request, now: jiff::Timestamp) -> Option<(String, Kept)> {
    if request.method != "GET" {
        return None;
    }
    let path = request.path.split('?').next().unwrap_or_default();
    let minute = || format!("{}@{}", request.path, now.as_second().div_euclid(60));
    if BY_TABLES.contains(&path) {
        return Some((minute(), Kept::Tables));
    }
    if path == "/api/reports/due" {
        return Some((minute(), Kept::Revision));
    }
    let detail = |rest: &str| rest.parse::<i64>().is_ok();
    if LISTED.contains(&path) || path.strip_prefix("/api/tasks/").is_some_and(detail) {
        return Some((request.path.to_owned(), Kept::Revision));
    }
    let abbot = |id: &str| !id.contains('/') && Write::of(path).is_none();
    if path == "/api/abbots" || path.strip_prefix("/api/abbots/").is_some_and(abbot) {
        return Some((minute(), Kept::Revision));
    }
    None
}

pub(super) fn route(
    db: &Result<Connection, String>,
    home: &Path,
    served: &Served,
    web: bool,
    request: &Request,
) -> Reply {
    let method = request.method;
    let (path, query) = request.path.split_once('?').unwrap_or((request.path, ""));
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
    // The abbots' order, the runbooks and a guide are read and written on one path.
    let written = Write::of(path).is_some_and(|write| {
        !matches!(
            write,
            Write::AbbotOrder
                | Write::Runbook(runbooks::Act::New)
                | Write::Review(_, super::reviews::Act::Send | super::reviews::Act::Merges)
                | Write::Guide(_, super::guides::Act::Start)
        )
    });
    if matches!(
        Write::of(path),
        Some(
            Write::WithdrawAnswer(..)
                | Write::WithdrawHandover(..)
                | Write::WithdrawAck(_)
                | Write::Review(_, super::reviews::Act::Withdraw(_))
        )
    ) {
        return Reply {
            headers: Cow::Borrowed("Allow: DELETE\r\n"),
            ..Reply::error(405, "only DELETE is served")
        };
    }
    if written || Typing::of(path).is_some() {
        return Reply {
            headers: Cow::Borrowed("Allow: POST\r\n"),
            ..Reply::error(405, "only POST is served")
        };
    }
    if web && !path.starts_with("/api") && !path.starts_with("/hooks") {
        return web_file(request, path);
    }
    match path {
        "/api/views" => return Reply::json(200, served.views.clone()),
        "/api/usage" => {
            return match intake::now() {
                Ok(now) => {
                    let usage =
                        crate::plan_usage::meters::read(home, &served.usage, &served.accounts, now);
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
        if let Some((runner, run)) = run.split_once(':') {
            return super::screens::remote(db, served, runner, run, query);
        }
        return terminal(db, served, run, query);
    }
    if let Some(id) = path.strip_prefix("/api/evidence/") {
        return evidence(db, home, id);
    }
    if let Some((ask, n)) = path
        .strip_prefix("/api/asks/")
        .and_then(|rest| rest.split_once("/pictures/"))
    {
        if let Some((runner, ask)) = ask.split_once(':') {
            return remote_picture(db, served, runner, ask, n, query);
        }
        return ask_picture(db, ask, n, query);
    }
    if matches!(Write::of(path), Some(Write::AbbotOrder)) {
        return abbots_order(db, served);
    }
    if path == "/api/abbots" {
        return abbots(db, home, served);
    }
    if let Some(id) = path.strip_prefix("/api/abbots/") {
        return abbot(db, home, served, id);
    }
    if let Some((owner, act @ (super::reviews::Act::Send | super::reviews::Act::Merges))) =
        super::reviews::Act::of(path)
    {
        return super::reviews::read(db, home, &served.repos, &owner, &act, query);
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
                desk["abbots"] = served.abbots.waiting(db, &desk)?;
                crate::handover::desk_leads(db, &mut desk, &served.leads)?;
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
                // The desk's 24 hours, so the filter lists what its chip and the desk count.
                listing::revised(db, "unrouted", |db| {
                    listing::unrouted_today(db, now).map(Some)
                })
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
        "/api/runs" if query == "live=1" => {
            listing::revised(db, "runs", |db| live_runs(db, served).map(Some))
        }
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
        "/api/reports" => {
            let mut filter = sections::Filter::default();
            for pair in query.split('&').filter(|pair| !pair.is_empty()) {
                let (slot, value) = match pair.split_once('=') {
                    Some(("series", value)) => (&mut filter.series, value),
                    Some(("abbot", value)) => (&mut filter.abbot, value),
                    _ => return Reply::error(400, "reports takes series=SERIES and abbot=ABBOT"),
                };
                let Some(value) = decode(value) else {
                    return Reply::error(400, "reports takes series=SERIES and abbot=ABBOT");
                };
                *slot = Some(value);
            }
            if let Some(abbot) = &filter.abbot {
                filter.owned = served.abbots.owned(abbot);
            }
            listing::revised(db, "reports", |db| sections::listed(db, &filter).map(Some))
        }
        "/api/reports/unread" => listing::revised(db, "unread", |db| {
            sections::reads::any_unread(db).map(|unread| Some(unread.into()))
        }),
        "/api/reports/due" => match intake::now() {
            Ok(now) => listing::revised(db, "due", |db| {
                sections::due::due(db, &served.writers, now).map(Some)
            }),
            Err(error) => return Reply::error(500, &error),
        },
        "/api/reports/compare" => return compare(db, query),
        "/api/reports/latest" => listing::revised(db, "report", |db| {
            let shown = sections::show(db, None)?.map(|report| read_by(db, served, report));
            Ok(Some(shown.transpose()?.unwrap_or(serde_json::Value::Null)))
        }),
        "/api/runbooks" => match runbooks::asked(query) {
            Ok(asked) => {
                listing::revised(db, "runbooks", |db| runbooks::listed(db, &asked).map(Some))
            }
            Err(reply) => return reply,
        },
        "/api/history" => match (crate::history::Asked::of(query), intake::now()) {
            (Ok(asked), Ok(now)) => listing::revised(db, "history", |db| {
                crate::history::page(db, &served.book, &served.leads, &asked, now).map(Some)
            }),
            (Err(refusal), _) => return Reply::error(400, &refusal),
            (_, Err(error)) => return Reply::error(500, &error),
        },
        "/api/search" => return search(db, served, query),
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
            return remote_task(db, home, served, &path["/api/tasks/".len()..]);
        }
        _ if let Some((owner, super::guides::Act::Start)) = super::guides::Act::under(path) => {
            let model = &served.guide_model;
            return super::guides::read(db, home, &served.repos, &owner, query, model);
        }
        _ if let Some(rest) = path.strip_prefix("/api/pulls/") => {
            return super::pulls::route(db, home, &served.repos, rest, query);
        }
        _ if let Some((task, read)) = path
            .strip_prefix("/api/tasks/")
            .and_then(|rest| rest.split_once('/'))
            && let Some(reply) = super::diffs::read(db, home, task, read, query) =>
        {
            return reply;
        }
        _ if let Some(task) = path
            .strip_prefix("/api/tasks/")
            .and_then(|rest| rest.strip_suffix("/description")) =>
        {
            return super::description::read(db, task, query);
        }
        _ => match (
            path.strip_prefix("/api/tasks/").map(str::parse),
            path.strip_prefix("/api/reports/").and_then(decode),
        ) {
            (Some(Ok(id)), _) => listing::revised(db, "task", |db| {
                let Some(mut task) = listing::task(db, id)? else {
                    return Ok(None);
                };
                task["spent_usd"] = crate::spend::spent_usd(db, &served.book, id)?.into();
                task["say_refusal"] = crate::tools::say_refusal(db, &served.leads, id)?.into();
                Ok(Some(task))
            })
            .and_then(|task| crate::diff::attach(db, home, id, task)),
            (_, Some(task)) => listing::revised(db, "report", |db| {
                let shown = sections::show(db, Some(&task))?;
                shown.map(|report| read_by(db, served, report)).transpose()
            }),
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

/// `report` with `reader`, who reads a new comment on it, and of an abbot what its panel shows,
/// and `read_at`, when `me` first opened it, or null.
fn read_by(
    db: &Connection,
    served: &Served,
    report: serde_json::Value,
) -> rusqlite::Result<serde_json::Value> {
    let takes = |id: &str| served.messages.get(id).map(Option::is_some);
    let now = intake::now().unwrap_or_else(|_| priory_runtime::clock::wall());
    let abbot = |id: &str| served.abbots.state(db, id, now);
    let mut report = sections::readers::attach(db, report, &takes, &abbot)?;
    let task = match &report["task"] {
        serde_json::Value::String(task) => task.clone(),
        task => task.to_string(),
    };
    report["read_at"] = sections::reads::read_at(db, listing::ME, &task)?.into();
    Ok(report)
}

/// Two reports of one series side by side, `report=A&against=B`: `404` names a report no machine
/// here holds, and `422` refuses two series or a one-off report.
fn compare(db: &Connection, query: &str) -> Reply {
    const USAGE: &str = "compare takes report=TASK&against=TASK";
    let (mut report, mut against) = (None, None);
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (slot, value) = match pair.split_once('=') {
            Some(("report", value)) => (&mut report, value),
            Some(("against", value)) => (&mut against, value),
            _ => return Reply::error(400, USAGE),
        };
        *slot = decode(value).filter(|value| !value.is_empty());
    }
    let (Some(report), Some(against)) = (report, against) else {
        return Reply::error(400, USAGE);
    };
    let mut refused = None;
    let read = listing::revised(db, "compare", |db| {
        Ok(match sections::changes::compare(db, &report, &against)? {
            Ok(compared) => Some(compared),
            Err(why) => {
                refused = Some(why);
                None
            }
        })
    });
    match (read, refused) {
        (Ok(Some(body)), _) => crate::shared::tagged(body),
        (Ok(None), Some(sections::changes::Refused::Gone(why))) => Reply::error(404, &why),
        (Ok(None), Some(sections::changes::Refused::Apart(why))) => Reply::error(422, &why),
        (Ok(None), None) => Reply::error(404, "no such report"),
        (Err(error), _) => Reply::error(500, &error.to_string()),
    }
}

/// `GET /api/search?q=TEXT&limit=N`: what the text names, best first.
fn search(db: &Connection, served: &Served, query: &str) -> Reply {
    use crate::search::http::{self, Asked, Names, Refused};
    let asked = match Asked::of(query) {
        Ok(asked) => asked,
        Err(error) => return Reply::error(400, &error),
    };
    let workflows = served.flows["workflows"].as_array().into_iter().flatten();
    let names = Names {
        abbots: served
            .abbots
            .names()
            .map(|(id, name)| (id.to_owned(), name.to_owned()))
            .collect(),
        workflows: workflows
            .filter_map(|workflow| workflow["name"].as_str().map(str::to_owned))
            .collect(),
    };
    match http::search(db, &asked, &names) {
        Ok(found) => Reply::json(200, found.to_string()),
        Err(Refused::Slow) => Reply::error(503, "the search ran out of time: type more of it"),
        Err(Refused::Failed(error)) => Reply::error(500, &error),
    }
}
