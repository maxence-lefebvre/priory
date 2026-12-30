//! `priory pools`, `runners` and the listings behind `tasks`, `inbox`, `asks`, `desk` and `queue`.

use crate::inspect::graph;
use crate::watch::{print_outsider, print_unrouted};
use crate::{exit, load, runner_list, send, usage};
use priory_core::{autopilot, listing, post, snooze, state, tools};
use priory_factory::factory;
use priory_intake::intake;
use priory_runtime::runtime;
use serde_json::Value;
use std::process::ExitCode;

/// `priory pools [DIR] [--json]` lists each pool's items in pick order. `skip KEY [--until TIME]`
/// and `unskip KEY` keep an item out and put it back, and `off NAME [DIR]` and `on NAME [DIR]` stop
/// and restart one pool.
pub(crate) fn pools(mut args: Vec<String>) -> ExitCode {
    let keep_busy = |verb: &str, done: Result<String, String>| {
        exit(
            &format!("pools {verb}"),
            done.map(|text| println!("{text}")),
        )
    };
    match &args[..] {
        [verb, key] if verb == "unskip" => {
            let done = state::open().and_then(|db| {
                priory_core::keep_busy::unskip(&db, key).map_err(|error| error.to_string())
            });
            return keep_busy(verb, done);
        }
        [verb, key, rest @ ..] if verb == "skip" => {
            let until = match rest {
                [] => None,
                [flag, time] if flag == "--until" => match snooze::until(None, Some(time)) {
                    Ok(until) => until,
                    Err(error) => return keep_busy(verb, Err(error)),
                },
                _ => return usage(),
            };
            let done = state::open().and_then(|db| {
                priory_core::keep_busy::skip(&db, key, until.as_deref())
                    .map_err(|error| error.to_string())
            });
            return keep_busy(verb, done);
        }
        [verb, name, rest @ ..] if verb == "off" || verb == "on" => {
            let dir = match rest {
                [] => None,
                [dir] if !dir.starts_with("--") => Some(dir.as_str()),
                _ => return usage(),
            };
            let Some(dir) = factory::named_folder(dir) else {
                return keep_busy(
                    verb,
                    Err("name the factory folder, or set PRIORY_FACTORY".into()),
                );
            };
            let Some(factory) = load(&dir) else {
                return ExitCode::FAILURE;
            };
            let done = state::open()
                .and_then(|db| priory_core::keep_busy::switch(&db, &factory, name, verb == "on"));
            return keep_busy(verb, done);
        }
        _ => {}
    }
    let json = args
        .iter()
        .position(|arg| arg == "--json")
        .map(|at| args.remove(at))
        .is_some();
    let dir = match &args[..] {
        [] => None,
        [dir] if !dir.starts_with("--") => Some(dir.as_str()),
        _ => return usage(),
    };
    let Some(dir) = factory::named_folder(dir) else {
        return exit(
            "pools",
            Err("name the factory folder, or set PRIORY_FACTORY".into()),
        );
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let listed = state::read_only().and_then(|db| {
        priory_core::keep_busy::listing(&db, &factory).map_err(|error| error.to_string())
    });
    let listed = match listed {
        Ok(listed) => listed,
        Err(error) => return exit("pools", Err(error)),
    };
    if json {
        println!("{listed}");
        return ExitCode::SUCCESS;
    }
    println!("pool\tkey\tzone\tskipped\ttitle");
    for pool in listed["pools"].as_array().into_iter().flatten() {
        for item in pool["items"].as_array().into_iter().flatten() {
            println!(
                "{}\t{}\t{}\t{}\t{}",
                pool["name"].as_str().unwrap_or_default(),
                listing::visible(item["key"].as_str().unwrap_or_default()),
                item["zone"].as_str().unwrap_or_default(),
                item["skipped"].as_str().unwrap_or("-"),
                listing::visible(item["title"].as_str().unwrap_or_default()),
            );
        }
    }
    if listed["green"] == "any" {
        println!("green: picked as green whoever set its label");
    }
    match listed["next"]["key"].as_str() {
        Some(key) => println!("next: {}", listing::visible(key)),
        None => println!("next: none"),
    }
    ExitCode::SUCCESS
}

pub(crate) fn runners(mut args: Vec<String>) -> ExitCode {
    let json = args
        .iter()
        .position(|arg| arg == "--json")
        .map(|at| args.remove(at))
        .is_some();
    let dir = match &args[..] {
        [] => None,
        [dir] if !dir.starts_with("--") => Some(dir.as_str()),
        _ => return usage(),
    };
    let Some(dir) = factory::named_folder(dir) else {
        return exit(
            "runners",
            Err("name the factory folder, or set PRIORY_FACTORY".into()),
        );
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let host = priory_runtime::room::hostname();
    let daemon = matches!(
        priory_runtime::slice::daemon(&runtime::home()),
        priory_runtime::slice::Daemon::Running
    );
    let here = priory_core::runners::wants::Here {
        runner: host.as_deref(),
        daemon,
        now: intake::now().unwrap_or_else(|_| jiff::Timestamp::now()),
    };
    let listed = state::read_only().and_then(|db| {
        priory_core::runners::wants::listing(&db, &factory, &here)
            .map_err(|error| error.to_string())
    });
    match listed {
        Ok(listed) if json => println!("{listed}"),
        Ok(listed) => print!("{}", runner_list::text(&listed)),
        Err(error) => return exit("runners", Err(error)),
    }
    ExitCode::SUCCESS
}

/// A desk line before the rows, with the count of the queued tasks its `cause` folds.
fn with_folded(line: &str, cause: &serde_json::Value) -> String {
    match cause["folded"].as_array().map_or(0, Vec::len) {
        0 => line.to_owned(),
        1 => format!("{line}; 1 queued task waits for it; see it with `priory queue`"),
        n => format!("{line}; {n} queued tasks wait for it; see them with `priory queue`"),
    }
}

/// The intake banner, with the count of the queued tasks folded under its log line while this
/// runner is cut off from the log.
fn with_log_folded(intake: &str, log: &serde_json::Value) -> String {
    let (Some(line), Some(folded)) = (log["line"].as_str(), log["folded"].as_array()) else {
        return intake.to_owned();
    };
    let tasks = match folded.len() {
        0 => return intake.to_owned(),
        1 => "1 queued task".to_owned(),
        n => format!("{n} queued tasks"),
    };
    intake.replacen(line, &format!("{line}; it folds {tasks}"), 1)
}

/// Prints `priory inbox|tasks|asks|desk|queue`, as a table or, with `--json`, as the JSON that
/// `serve` returns. `priory inbox read SEQ` marks a report read instead.
pub(crate) fn listed(verb: &str, mut args: Vec<String>) -> ExitCode {
    if verb == "tasks" && args.first().is_some_and(|arg| arg == "--graph") {
        return graph(&args[1..]);
    }
    if verb == "inbox" && args.first().is_some_and(|arg| arg == "read") {
        let [_, seq] = &args[..] else {
            return usage();
        };
        let Ok(seq) = seq.parse() else {
            return usage();
        };
        let mut db = match state::open() {
            Ok(db) => db,
            Err(error) => return exit("inbox read", Err(error)),
        };
        return match post::view_only(&db) {
            Ok(true) => send(
                "inbox read",
                &serde_json::to_string(&post::ReadLine { read: seq }).expect("a read serializes"),
            ),
            Ok(false) => exit("inbox read", post::read_by_person(&mut db, seq).map(drop)),
            Err(error) => exit("inbox read", Err(error)),
        };
    }
    let json = args
        .iter()
        .position(|arg| arg == "--json")
        .map(|at| args.remove(at));
    let all = args
        .iter()
        .position(|arg| arg == "--all" && ["asks", "desk", "tasks"].contains(&verb))
        .map(|at| args.remove(at))
        .is_some();
    let unrouted = verb == "inbox"
        && args
            .iter()
            .position(|arg| arg == "--unrouted")
            .map(|at| args.remove(at))
            .is_some();
    // Without the factory folder, the queue knows no schedules or workflows, so up next lists none.
    let (mut schedules, mut offered, mut now) = (Vec::new(), None, jiff::Timestamp::now());
    let mut default_workflow = None;
    let mut lanes = std::collections::BTreeMap::new();
    let mut runners: Option<Vec<String>> = None;
    let mut usage_caps = std::collections::BTreeMap::new();
    if ["queue", "desk"].contains(&verb) || unrouted {
        now = match intake::now() {
            Ok(now) => now,
            Err(error) => return exit(verb, Err(error)),
        };
    }
    if verb == "queue" {
        let dir = match &args[..] {
            [] => None,
            [dir] if !dir.starts_with("--") => Some(dir.as_str()),
            _ => return usage(),
        };
        if let Some(dir) = factory::named_folder(dir) {
            let Some(factory) = load(&dir) else {
                return ExitCode::FAILURE;
            };
            schedules = listing::schedule_triggers(&factory);
            default_workflow = factory.request().map(|defaults| defaults.workflow.clone());
            offered = Some((factory.requestable(), factory.not_requestable()));
            lanes = factory.lanes().lane.clone();
            runners = Some(factory.runners.keys().cloned().collect());
            usage_caps = priory_core::plan_usage::caps(&factory);
        }
        args.clear();
    }
    let (mut lane, mut grade, mut since) = (None, None, None);
    let (mut bands, mut risks, mut labels) = (Vec::new(), Vec::new(), Vec::new());
    for pair in args.chunks(2) {
        match (verb, pair) {
            ("asks", [flag, value]) if flag == "--band" => bands.extend(value.split(',')),
            ("asks", [flag, value]) if flag == "--risk" => risks.extend(value.split(',')),
            ("inbox", [flag, value]) if flag == "--since" && since.is_none() => {
                let Ok(value) = value.parse() else {
                    return usage();
                };
                since = Some(value)
            }
            ("tasks", [flag, value]) if flag == "--lane" && lane.is_none() => {
                lane = Some(value.as_str())
            }
            ("tasks", [flag, value]) if flag == "--label" => {
                let Ok(label) = priory_factory::filters::parse_label(value) else {
                    return usage();
                };
                labels.push(label)
            }
            ("tasks", [flag, value])
                if flag == "--grade"
                    && grade.is_none()
                    && tools::GRADES.contains(&value.as_str()) =>
            {
                grade = Some(value.as_str())
            }
            _ => return usage(),
        }
    }
    let home = runtime::home();
    let shown = state::open().and_then(|db| {
        for band in &bands {
            state::check_band(&db, band)?;
        }
        for risk in &risks {
            listing::check_risk(risk)?;
        }
        let name = if unrouted { "unrouted" } else { verb };
        let value = listing::revised(&db, name, |db| {
            match verb {
                "inbox" if unrouted => listing::unrouted(db, since.unwrap_or(0), now),
                "inbox" => listing::inbox(db, since.unwrap_or(0)),
                "tasks" => listing::tasks(db, lane, grade, &labels, all),
                "asks" => listing::asks(db, &bands, &risks),
                "desk" => listing::desk(db, &home, all, now),
                _ => {
                    let offered = offered.as_ref().map(|(yes, no)| (&yes[..], &no[..]));
                    let runners = runners.as_deref();
                    let default_workflow = default_workflow.as_deref();
                    listing::queue(db, &schedules, offered, default_workflow, &lanes, runners, now)
                        .map(|mut queue| {
                            queue["usage_caps"] =
                                priory_core::plan_usage::shown(&usage_caps, &home, now);
                            queue
                        })
                }
            }
            .map(Some)
        })
        .map_err(|error| error.to_string())?
        .expect("a listing always reads");
        if json.is_some() {
            state::emit(&value.to_string());
            return Ok(());
        }
        if unrouted {
            print_unrouted(&value[name]);
            print_outsider(&value["outsider"]);
            return Ok(());
        }
        let rows = &value[verb];
        match verb {
            "inbox" => listing::print(&["seq", "type", "subject", "task", "outcome", "line"], rows),
            "tasks" => {
                let mut columns = vec![
                    "id",
                    "key",
                    "workflow",
                    "step",
                    "state",
                    "band",
                    "lane",
                    "reason",
                    "position",
                    "generation",
                    "retired",
                    "grade",
                    "grade_reason",
                ];
                // In a factory of several runners, each task names its runner, hold and when that
                // runner was last alive.
                if priory_core::runners::me(&db)
                    .map_err(|error| error.to_string())?
                    .is_some()
                {
                    columns.extend(["runner", "hold", "last_seen"]);
                }
                listing::print(&columns, rows)
            }
            "asks" => {
                let open = rows
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|ask| ask["state"] == "open" && (all || ask["snoozed_until"].is_null()))
                    .map(|ask| {
                        let mut ask = ask.clone();
                        if ask["merge_risk"].is_object() {
                            let lines = tools::RISK_DIMENSIONS.map(|dimension| {
                                ask["merge_risk"][dimension].as_str().unwrap_or_default()
                            });
                            ask["merge_risk"] = lines.join("; ").into();
                        }
                        if let Some(estimate) = ask.get_mut("risk_estimate") {
                            *estimate = estimate["line"].clone();
                        }
                        // An option that approves the plan says so before a person picks it, after
                        // its quotes, so the option typed back is the option itself.
                        let marked = ask["plan_options"].as_array().cloned().unwrap_or_default();
                        if let Some(options) = ask["options"].as_array().filter(|_| !marked.is_empty())
                        {
                            let shown: Vec<String> = options
                                .iter()
                                .map(|option| match marked.contains(option) {
                                    true => format!("{option}{}", priory_core::APPROVES_MARK),
                                    false => option.to_string(),
                                })
                                .collect();
                            ask["options"] = format!("[{}]", shown.join(",")).into();
                        }
                        ask
                    })
                    .collect();
                listing::print(
                    &[
                        "id",
                        "task",
                        "revision",
                        "question",
                        "options",
                        "snoozed_until",
                        "back_early",
                        "title",
                        "text",
                        "what_waits",
                        "next_action",
                        "command",
                        "coordinator",
                        "key",
                        "run_id",
                        "session",
                        "merge_risk",
                        "risk_estimate",
                    ],
                    &serde_json::Value::Array(open),
                );
            }
            "desk" => {
                let banner = |line: &str| state::emit(&listing::visible(line));
                if let Some(paused) = value["paused"].as_str() {
                    banner(&with_folded(paused, &value["pause"]));
                }
                if let Some(until) = value["quiet_until"].as_str() {
                    banner(&format!("notifications are quiet until {until}"));
                }
                if let Some(line) = autopilot::line(&value["autopilot"]) {
                    banner(&line);
                }
                let spend_caps = value["spend_caps"].as_array().cloned().unwrap_or_default();
                for cap in value["caps"].as_array().into_iter().flatten() {
                    let line = cap.as_str().unwrap_or_default();
                    match spend_caps.iter().find(|spend| spend["line"] == *cap) {
                        Some(spend) => banner(&with_folded(line, spend)),
                        None => banner(line),
                    }
                }
                for review in value["reviews"].as_array().into_iter().flatten() {
                    banner(review.as_str().unwrap_or_default());
                }
                for moved in value["moves"].as_array().into_iter().flatten() {
                    banner(moved.as_str().unwrap_or_default());
                }
                for line in value["keep_busy"]["lines"].as_array().into_iter().flatten() {
                    banner(line.as_str().unwrap_or_default());
                }
                if let Some(intake) = value["intake"].as_str() {
                    banner(&with_log_folded(intake, &value["log"]));
                }
                if let Some(reclaim) = value["reclaim"].as_str() {
                    banner(reclaim);
                }
                if let Some(unrouted) = value["counts"]["unrouted"].as_u64().filter(|n| *n > 0) {
                    let events = if unrouted == 1 { "event" } else { "events" };
                    state::emit(&format!(
                        "{unrouted} {events} reached no task in the last 24 hours. See them with `priory inbox --unrouted`."
                    ));
                }
                if let Some(dropped) = value["counts"]["dropped"].as_u64().filter(|n| *n > 0) {
                    let (requests, it) = if dropped == 1 {
                        ("request", "it")
                    } else {
                        ("requests", "them")
                    };
                    state::emit(&format!(
                        "{dropped} {requests} a pre script dropped in the last 24 hours. See {it} with `priory inbox --unrouted`."
                    ));
                }
                if let Some(unheard) = value["counts"]["unheard"].as_u64().filter(|n| *n > 0) {
                    let (events, it) = if unheard == 1 {
                        ("event", "it")
                    } else {
                        ("events", "them")
                    };
                    state::emit(&format!(
                        "{unheard} {events} kept by a sleeping task reached no agent. See {it} with `priory inbox --unrouted`."
                    ));
                }
                if let Some(outsider) = value["counts"]["outsider"].as_u64().filter(|n| *n > 0) {
                    let (comments, them) = if outsider == 1 {
                        ("comment", "it")
                    } else {
                        ("comments", "them")
                    };
                    state::emit(&format!(
                        "{outsider} {comments} from outside the repository came in the last 24 hours. See {them} with `priory inbox --unrouted`."
                    ));
                }
                listing::print(
                    &[
                        "since",
                        "priority",
                        "kind",
                        "id",
                        "task",
                        "lane",
                        "what",
                        "generation",
                        "snoozed_until",
                        "back_early",
                        "acknowledged_by",
                    ],
                    &priory_core::aggregate::desk_rows(&value),
                );
            }
            _ => {
                listing::print(
                    &[
                        "position",
                        "band_position",
                        "id",
                        "key",
                        "workflow",
                        "step",
                        "state",
                        "band",
                        "aged",
                        "lane",
                        "reason",
                    ],
                    &value["waiting"],
                );
                print_asleep(&value["asleep"]);
                print_lanes(&value["lanes"]);
            }
        }
        Ok(())
    });
    exit(verb, shown)
}

/// After a blank line, each capped lane's live runs against its cap, then the cap and its window.
fn print_lanes(lanes: &Value) {
    let Some(lanes) = lanes.as_array().filter(|lanes| !lanes.is_empty()) else {
        return;
    };
    state::emit("");
    for lane in lanes {
        let now = match lane["cap"].as_u64() {
            Some(cap) => format!("{} of {cap} running", lane["running"]),
            None => format!("{} running, no cap now", lane["running"]),
        };
        let mut cap = format!("max_running {}", lane["max_running"]);
        if let Some(window) = lane["window"].as_str() {
            let outside = lane["max_running_outside"]
                .as_u64()
                .map_or("no cap outside".to_owned(), |max| format!("{max} outside"));
            cap = format!("{cap} {window}, {outside}");
        }
        state::emit(&format!(
            "lane {}: {now}; {cap}",
            lane["lane"].as_str().unwrap_or("-")
        ));
    }
}

/// What the asleep `task` waits on: its `waits`, or else an ask. Another runner's task carries no
/// waits, so it says an ask only when its turn is on an open one.
fn asleep_on(task: &Value, waits: &[String]) -> String {
    if !waits.is_empty() {
        return waits.join("; ");
    }
    let Some(runner) = task["runner"].as_str() else {
        return "an ask".to_owned();
    };
    let runner = listing::visible(runner);
    match task["turn"]["on"]["kind"].as_str() {
        Some("ask") => format!("an ask on {runner}"),
        _ => format!("asleep on {runner}"),
    }
}

/// After a blank line, each asleep task with what its waits wait on and since when, when one is.
fn print_asleep(asleep: &Value) {
    let Some(tasks) = asleep.as_array().filter(|tasks| !tasks.is_empty()) else {
        return;
    };
    state::emit("");
    state::emit("asleep\tkey\tsince\twaits on");
    for task in tasks {
        let waits: Vec<String> = task["waits"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|wait| {
                let text = |field: &str| wait[field].as_str().unwrap_or("-").to_owned();
                format!(
                    "{} {} since {}",
                    text("kind"),
                    listing::visible(&text("on")),
                    text("since")
                )
            })
            .collect();
        let cell = |field: &str| listing::visible(task[field].as_str().unwrap_or("-")).into_owned();
        state::emit(&format!(
            "{}\t{}\t{}\t{}",
            task["id"],
            cell("key"),
            cell("since"),
            asleep_on(task, &waits)
        ));
    }
}
