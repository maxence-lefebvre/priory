//! `priory report`: its views and the subcommands a run calls.

use crate::runs::{known_secrets, linked, with_links};
use crate::{exit, load, reply, send, usage};
use priory_core::{listing, report, risk, sections, state};
use priory_factory::factory;
use priory_intake::intake;
use serde_json::Value;
use std::path::PathBuf;
use std::process::ExitCode;

/// Prints `priory report attention [--since <window>] [--by <split>] [--json]`.
fn report_attention(args: Vec<String>) -> ExitCode {
    let (mut since, mut by, mut json) = (None, "workflow".to_owned(), false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = Some(window),
                None => return usage(),
            },
            "--by" => match args.next() {
                Some(split) if report::attention::BY.contains(&split.as_str()) => by = split,
                _ => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let window = report::window(&db, since.as_deref(), &now.to_string())?;
        let attention = report::attention::attention(&db, &window, &by)?;
        match json {
            true => state::emit(&attention.json().to_string()),
            false => attention.print(),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report asks [--since <window>] [--json]`.
fn report_asks(args: Vec<String>) -> ExitCode {
    let (mut since, mut json) = (report::SINCE.to_owned(), false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let start = report::start(&db, &since, &now.to_string())?;
        let rows = report::asks::asks(&db, &start)?;
        match json {
            true => state::emit(&report::asks::json(&start, &rows).to_string()),
            false => report::asks::print(&rows),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report intake [--since <window>] [--json]`.
fn report_intake(args: Vec<String>) -> ExitCode {
    let (mut since, mut json) = (report::SINCE.to_owned(), false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let start = report::start(&db, &since, &now.to_string())?;
        let rows = report::intake::intake(&db, &start)?;
        match json {
            true => state::emit(&report::intake::json(&start, &rows).to_string()),
            false => report::intake::print(&rows),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report consults [--since <window>] [--json]`.
fn report_consults(args: Vec<String>) -> ExitCode {
    let (mut since, mut json) = (report::SINCE.to_owned(), false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let start = report::start(&db, &since, &now.to_string())?;
        let rows = report::consults::consults(&db, &start)?;
        let steps = report::consults::steps(&db, &start)?;
        match json {
            true => state::emit(&report::consults::json(&start, &rows, &steps).to_string()),
            false => report::consults::print(&rows, &steps),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report debates [DIR] [--since <window>] [--json]`. It reads the factory for its
/// prices.
fn report_debates(args: Vec<String>) -> ExitCode {
    let (mut since, mut json) = (report::SINCE.to_owned(), false);
    let mut dirs = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => dirs.push(arg),
        }
    }
    let dir = match &dirs[..] {
        [] => factory::folder(None),
        [dir] => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let start = report::start(&db, &since, &now.to_string())?;
        let rows = report::debates::debates(&db, &factory.prices, &start)?;
        match json {
            true => state::emit(&report::debates::json(&start, &rows).to_string()),
            false => report::debates::print(&rows),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report risk [DIR] [--workflow <name>] [--since <window>] [--by lane] [--json]`.
/// It reads the factory for each irreversible step and the human steps that approve it.
fn report_risk(args: Vec<String>) -> ExitCode {
    let (mut workflow, mut since, mut json) = (None, risk::SINCE.to_owned(), false);
    let mut by_lane = false;
    let mut dirs = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--workflow" => match args.next() {
                Some(name) => workflow = Some(name),
                None => return usage(),
            },
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            "--by" => match args.next().as_deref() {
                Some("lane") => by_lane = true,
                _ => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => dirs.push(arg),
        }
    }
    let dir = match &dirs[..] {
        [] => factory::folder(None),
        [dir] => PathBuf::from(dir),
        _ => return usage(),
    };
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let start = report::start(&db, &since, &now.to_string())?;
        let gates = risk::Gates::of(&factory);
        let risk = risk::risk(
            &db,
            &gates,
            workflow.as_deref(),
            &since,
            &start,
            now,
            by_lane,
        )?;
        match json {
            true => state::emit(&risk.json().to_string()),
            false => risk.print(),
        }
        Ok(())
    });
    exit("report", printed)
}

/// Prints `priory report [DIR] --workflow <name> [--since <window>] [--cost]`. Only `--cost` reads
/// the factory, for its prices.
pub(crate) fn report(args: Vec<String>) -> ExitCode {
    match args.first().map(String::as_str) {
        Some("put") => return report_put(&args[1..]),
        Some("show") => return report_show(&args[1..]),
        Some("list") => return report_list(&args[1..]),
        Some("pick") => return report_pick(&args[1..]),
        Some("attention") => return report_attention(args[1..].to_vec()),
        Some("asks") => return report_asks(args[1..].to_vec()),
        Some("intake") => return report_intake(args[1..].to_vec()),
        Some("consults") => return report_consults(args[1..].to_vec()),
        Some("risk") => return report_risk(args[1..].to_vec()),
        Some("debates") => return report_debates(args[1..].to_vec()),
        Some("comment") if args.get(1).is_some_and(|flag| flag == "--batch") => {
            return report_comments(&args[2..]);
        }
        Some(verb @ ("comment" | "reply" | "resolve" | "reopen")) => {
            return report_comment(verb, &args[1..]);
        }
        _ => {}
    }
    let mut workflow = None;
    let mut since = report::SINCE.to_owned();
    let mut cost = false;
    let mut by_lane = false;
    let mut dirs = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--workflow" => workflow = args.next(),
            "--cost" => cost = true,
            "--by" if args.next().as_deref() == Some("lane") => by_lane = true,
            "--since" => match args.next() {
                Some(window) => since = window,
                None => return usage(),
            },
            "--by" => match args.next().as_deref() {
                Some("lane") => by_lane = true,
                _ => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => dirs.push(arg),
        }
    }
    if cost && by_lane {
        return usage();
    }
    let (Some(workflow), [] | [_]) = (workflow, &dirs[..]) else {
        return usage();
    };
    if !cost {
        let printed =
            state::open().and_then(|db| report::outcomes(&db, &workflow, &since, by_lane));
        return exit("report", printed);
    }
    let dir = factory::folder(dirs.first().map(String::as_str));
    let Some(factory) = load(&dir) else {
        return ExitCode::FAILURE;
    };
    let printed =
        state::open().and_then(|db| report::cost(&db, &workflow, &since, &factory.prices));
    exit("report", printed)
}

/// Stores a task's report from a file, or from stdin with `-`: `priory report put TASK FILE|-`.
fn report_put(args: &[String]) -> ExitCode {
    let Some((args, links)) = linked(args) else {
        return usage();
    };
    let [task, file] = args.as_slice() else {
        return usage();
    };
    let Ok(task) = task.parse() else {
        return usage();
    };
    let text = if file == "-" {
        std::io::read_to_string(std::io::stdin())
    } else {
        std::fs::read_to_string(file)
    };
    let put = text
        .map_err(|error| format!("{file}: {error}"))
        .and_then(|text| {
            serde_json::from_str(&text).map_err(|error| format!("the report is refused: {error}"))
        })
        .and_then(|report| with_links(report, &links))
        .and_then(|report| sections::checked(&report, &known_secrets("report put", &report)))
        .and_then(|report| {
            let named = factory::named_folder(None);
            let factory = named.and_then(|dir| priory_factory::rules::validated(&dir).ok());
            state::open().and_then(|mut db| sections::put(&mut db, task, report, factory.as_ref()))
        })
        .map(|done| println!("{done}"));
    exit("report put", put)
}

/// `args` without `--task TASK`, and the report `TASK` names: a number for this machine's,
/// `RUNNER:TASK` for another runner's. None when `--task` has no value.
fn report_named(args: &[String]) -> Option<(Vec<String>, Option<String>)> {
    let Some(at) = args.iter().position(|arg| arg == "--task") else {
        return Some((args.to_vec(), None));
    };
    let task = args.get(at + 1)?.clone();
    let mut rest = args.to_vec();
    rest.drain(at..at + 2);
    Some((rest, Some(task)))
}

/// Refuses a write on another runner from inside a run, as the daemon refuses `line` from one.
pub(crate) fn from_run(
    verb: &str,
    line: priory_factory::outside::SocketLine,
) -> Result<(), ExitCode> {
    sections::remote::from_run(line).map_err(|why| exit(verb, Err(why)))
}

/// Sends `priory report pick PICK OPTION --expected REVISION [--task TASK]` to the daemon, which
/// applies it, or to the runner whose report holds the pick.
fn report_pick(args: &[String]) -> ExitCode {
    let Some((args, report)) = report_named(args) else {
        return usage();
    };
    let [pick, option, flag, expected] = &args[..] else {
        return usage();
    };
    let (true, Ok(expected)) = (flag == "--expected", expected.parse()) else {
        return usage();
    };
    let choice = sections::Choice {
        pick: pick.clone(),
        option: option.clone(),
        expected,
        report,
    };
    let log = || {
        sections::remote::from_run(priory_factory::outside::SocketLine::Choice)?;
        report_log()
    };
    if let Some(db) = state::current()
        && let Some(sent) = sections::remote::pick(&db, log, &choice, "cli")
    {
        return report_sent("report pick", sent, |sent| {
            sections::remote::wait(&db, sent)
        });
    }
    send(
        "report pick",
        &serde_json::to_string(&choice).expect("a choice serializes"),
    )
}

/// The log of the factory that `PRIORY_FACTORY` or this folder holds, for a write on another
/// runner's report.
fn report_log() -> Result<factory::EventLog, String> {
    let dir = factory::folder(None);
    load(&dir)
        .map(|factory| factory.log().clone())
        .ok_or_else(|| format!("{}: no factory loads there to reach the log", dir.display()))
}

/// Waits a while for the outcome of a write sent to another runner's report, and prints what the
/// local verb prints, or its refusal.
fn report_sent(
    verb: &str,
    sent: Result<sections::remote::Sent, sections::remote::Refused>,
    wait: impl FnOnce(&sections::remote::Sent) -> Option<Result<String, String>>,
) -> ExitCode {
    use sections::remote::Refused;
    let sent = match sent {
        Ok(sent) => sent,
        Err(Refused::Gone(why) | Refused::Stale(why) | Refused::Other(why)) => {
            return exit(verb, Err(why));
        }
        Err(Refused::Unsent(why)) => return exit(verb, Err(why.said("report"))),
    };
    match wait(&sent) {
        Some(done) => reply(verb, done),
        None => reply(
            verb,
            Ok(format!(
                "{verb} sent to {} as submission {}: it applies when {} reads the log",
                sent.runner, sent.submission, sent.runner
            )),
        ),
    }
}

/// The anchor, revision and text of `KIND [--section SECTION] [--label LABEL] [--index N]
/// --expected REVISION TEXT`, after `comment --anchor`.
fn anchored(args: &[String]) -> Option<(sections::anchors::Anchor, i64, &String)> {
    let (kind, rest) = args.split_first()?;
    let (text, flags) = rest.split_last()?;
    let mut anchor = serde_json::json!({ "kind": kind });
    let mut expected = None;
    for pair in flags.chunks(2) {
        let [flag, value] = pair else { return None };
        match flag.as_str() {
            "--section" => anchor["section"] = value.as_str().into(),
            "--label" => anchor["label"] = value.as_str().into(),
            "--index" => anchor["index"] = value.parse::<u64>().ok()?.into(),
            "--expected" => expected = Some(value.parse().ok()?),
            _ => return None,
        }
    }
    Some((serde_json::from_value(anchor).ok()?, expected?, text))
}

/// Sends `priory report comment ROW --expected REVISION TEXT`, `comment --anchor KIND ...`,
/// `reply COMMENT TEXT`,
/// `resolve COMMENT` or `reopen COMMENT` to the daemon. A run's pane sets `PRIORY_SESSION`, which
/// tells the daemon an agent wrote it.
fn report_comment(verb: &str, args: &[String]) -> ExitCode {
    let Some((args, report)) = report_named(args) else {
        return usage();
    };
    let (mut anchor, none) = (None, String::new());
    let (remark, on, text, expected) = match (verb, &args[..]) {
        ("comment", [flag, ..]) if flag == "--anchor" => {
            let Some((parsed, expected, text)) = anchored(&args[1..]) else {
                return usage();
            };
            anchor = Some(parsed);
            (sections::Remark::Comment, &none, Some(text), Some(expected))
        }
        ("comment", [row, flag, expected, text]) if flag == "--expected" => {
            let Ok(expected) = expected.parse() else {
                return usage();
            };
            (sections::Remark::Comment, row, Some(text), Some(expected))
        }
        ("reply", [comment, text]) => (sections::Remark::Reply, comment, Some(text), None),
        ("resolve", [comment]) => (sections::Remark::Resolve, comment, None, None),
        ("reopen", [comment]) => (sections::Remark::Reopen, comment, None, None),
        _ => return usage(),
    };
    let comment = sections::Comment {
        comment: remark,
        on: on.clone(),
        anchor,
        text: text.cloned(),
        expected,
        session: std::env::var("PRIORY_SESSION")
            .ok()
            .filter(|id| !id.is_empty()),
        report,
    };
    let verb = format!("report {verb}");
    let log = || {
        sections::remote::from_run(priory_factory::outside::SocketLine::Comment)?;
        report_log()
    };
    // A run comments only on its own task's report, which is on its own runner.
    if comment.session.is_none()
        && let Some(db) = state::current()
        && let Some(sent) = sections::remote::comment(&db, log, &comment, "cli")
    {
        return report_sent(&verb, sent, |sent| sections::remote::wait(&db, sent));
    }
    send(
        &verb,
        &serde_json::to_string(&comment).expect("a comment serializes"),
    )
}

/// Sends `priory report comment --batch FILE`: the comments FILE holds, on one report, stored all
/// or none with one wake.
fn report_comments(args: &[String]) -> ExitCode {
    let verb = "report comment";
    let [file] = args else {
        return usage();
    };
    let body = std::fs::read_to_string(file)
        .map_err(|error| format!("{file}: {error}"))
        .and_then(|text| {
            serde_json::from_str::<sections::comments::Body>(&text)
                .map_err(|error| format!("{file}: {error}"))
        });
    let line = match body {
        Ok(body) => body.line(),
        Err(why) => return exit(verb, Err(why)),
    };
    let log = || {
        sections::remote::from_run(priory_factory::outside::SocketLine::ReportComments)?;
        report_log()
    };
    if let Some(db) = state::current()
        && let Some(sent) =
            sections::remote::comments(&db, log, &line.write.report_comments, line.call, "cli")
    {
        return report_sent(verb, sent, |sent| sections::remote::wait(&db, sent));
    }
    send(
        verb,
        &serde_json::to_string(&line).expect("comments serialize"),
    )
}

/// Prints a task's report, the one written last, or a series' report of a date:
/// `priory report show [TASK | --series SERIES [--date YYYY-MM-DD]] [--json]`.
fn report_show(args: &[String]) -> ExitCode {
    let (mut json, mut task, mut series, mut date) = (false, None, None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--json" => {
                json = true;
                continue;
            }
            "--series" => &mut series,
            "--date" => &mut date,
            _ if arg.starts_with("--") || task.is_some() => return usage(),
            _ => {
                task = Some(arg.as_str());
                continue;
            }
        };
        match args.next() {
            Some(value) => *slot = Some(value.as_str()),
            None => return usage(),
        }
    }
    if (series.is_none() && date.is_some()) || (series.is_some() && task.is_some()) {
        return usage();
    }
    if let Some(date) = date
        && date.parse::<jiff::civil::Date>().is_err()
    {
        return exit(
            "report show",
            Err(format!("{date} is not a YYYY-MM-DD date")),
        );
    }
    let shown = state::open().and_then(|db| {
        let mut gap = None;
        let report = listing::revised(&db, "report", |db| match series {
            None => sections::show(db, task),
            Some(series) => sections::show_dated(db, series, date)
                .map(|shown| shown.map_err(|why| gap = Some(why)).ok()),
        })
        .map_err(|error| error.to_string())?;
        let report = match (report, series) {
            (Some(report), _) => report,
            (None, Some(series)) => return Err(undated(series, date, gap)),
            (None, None) => {
                return Err(match task {
                    Some(task) => format!("task {task} has no report"),
                    None => "no task has a report".to_owned(),
                });
            }
        };
        if json {
            state::emit(&report.to_string());
            return Ok(());
        }
        let report = &report["report"];
        state::emit(&format!(
            "task {} revision {} {}: {}",
            named(&report["task"]),
            report["revision"],
            listing::shown(&report["date"]),
            listing::shown(&report["greeting"])
        ));
        if let Some(count) = report["on_date"].as_i64().filter(|count| *count > 1) {
            state::emit(&format!(
                "the run that began last of {count} reports of {} in its series",
                listing::shown(&report["date"])
            ));
        }
        if let Some(cut) = report["cut"].as_i64() {
            state::emit(&format!(
                "its {cut} bytes are over what the log carries: its sections are only on runner {}",
                named(&report["runner"])
            ));
        }
        for summary in [&report["headline"], &report["line"]] {
            if summary.is_string() {
                state::emit(&listing::shown(summary));
            }
        }
        for section in report["sections"].as_array().into_iter().flatten() {
            state::emit(&listing::shown(&section["title"]));
            let block = serde_json::from_value::<sections::Section>(section.clone()).ok();
            if let Some(lines) = block.as_ref().and_then(sections::blocks::lines) {
                for line in lines {
                    state::emit(&format!("  {}", listing::visible(&line)));
                }
                continue;
            }
            for row in section["rows"].as_array().into_iter().flatten() {
                let pick = &row["pick"];
                let choice = match &pick["chosen"] {
                    Value::Null if pick.is_object() => format!(
                        "  pick {}: {}",
                        listing::shown(&pick["id"]),
                        listing::shown(&pick["options"])
                    ),
                    Value::Null => String::new(),
                    chosen => format!(
                        "  pick {}: {}",
                        listing::shown(&pick["id"]),
                        listing::shown(chosen)
                    ),
                };
                state::emit(&format!("  {}{choice}", listing::shown(&row["text"])));
            }
        }
        let threads = report["comments"].as_array().into_iter().flatten();
        for (at, thread) in threads.enumerate() {
            if at == 0 {
                state::emit("Comments");
            }
            let resolved = if thread["resolved"] == true {
                ", resolved"
            } else {
                ""
            };
            state::emit(&format!(
                "  on {} ({}{resolved})",
                part(&thread["anchor"]),
                listing::shown(&thread["part"])
            ));
            if let Some(quote) = thread["quote"].as_str() {
                state::emit(&format!("    > {}", listing::visible(quote)));
            }
            let replies = thread["replies"].as_array().into_iter().flatten();
            for comment in std::iter::once(thread).chain(replies) {
                state::emit(&format!(
                    "    {} {}: {}",
                    listing::shown(&comment["id"]),
                    listing::shown(&comment["author"]),
                    listing::shown(&comment["text"])
                ));
            }
        }
        Ok(())
    });
    exit("report show", shown)
}

/// The part an anchor names, as `report show` prints it.
fn part(anchor: &Value) -> String {
    let field = |name: &str| listing::shown(&anchor[name]);
    let kind = field("kind");
    match (&anchor["row"], &anchor["label"], &anchor["index"]) {
        (Value::String(_), ..) => format!("row {}", field("row")),
        (_, Value::String(_), _) => format!("{kind} {} in {}", field("label"), field("section")),
        (_, _, Value::Number(index)) => format!("{kind} {index} in {}", field("section")),
        _ => kind,
    }
}

/// Why `series` has no report of `date`: it has none at all, or the nearest dates it has.
fn undated(series: &str, date: Option<&str>, gap: Option<sections::Dated>) -> String {
    let date = date.unwrap_or_default();
    let nearest = |found: Option<String>, side: &str| {
        format!("{} {side}", found.as_deref().unwrap_or("none"))
    };
    match gap {
        Some(sections::Dated::Gap { before, after }) => format!(
            "series {series} has no report of {date}: the nearest are {} and {}",
            nearest(before, "before"),
            nearest(after, "after")
        ),
        _ => format!("series {series} has no report"),
    }
}

/// A report's task as a person names it: a number of this machine, or `<runner>:<number>`.
fn named(task: &Value) -> String {
    listing::shown(task)
}

/// Prints every task's report, newest first, of one series or abbot:
/// `priory report list [--series SERIES] [--abbot ABBOT] [--json]`.
fn report_list(args: &[String]) -> ExitCode {
    let (mut json, mut filter) = (false, sections::Filter::default());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--json" => {
                json = true;
                continue;
            }
            "--series" => &mut filter.series,
            "--abbot" => &mut filter.abbot,
            _ => return usage(),
        };
        match args.next() {
            Some(value) => *slot = Some(value.clone()),
            None => return usage(),
        }
    }
    if let Some(abbot) = &filter.abbot {
        let named = factory::named_folder(None);
        let factory = named.and_then(|dir| priory_factory::rules::validated(&dir).ok());
        let owner = factory
            .as_ref()
            .and_then(|factory| factory.abbots.get(abbot));
        filter.owned = owner.map_or_else(Vec::new, |owner| owner.value.triggers.clone());
    }
    let listed = state::open().and_then(|db| {
        let listed = listing::revised(&db, "reports", |db| sections::listed(db, &filter).map(Some))
            .map_err(|error| error.to_string())?
            .expect("a list is always some");
        if json {
            state::emit(&listed.to_string());
            return Ok(());
        }
        for head in listed["reports"].as_array().into_iter().flatten() {
            let text =
                |key: &str| listing::visible(head[key].as_str().unwrap_or_default()).into_owned();
            state::emit(&format!(
                "task {} {}: {}",
                named(&head["task"]),
                text("date"),
                text("headline")
            ));
        }
        for run in listed["missing"].as_array().into_iter().flatten() {
            let task = match &run["task"] {
                Value::Null => String::new(),
                task => format!(" task {}", named(task)),
            };
            state::emit(&format!(
                "missing {}{task}: {}",
                listing::shown(&run["date"]),
                listing::visible(run["reason"].as_str().unwrap_or_default())
            ));
        }
        Ok(())
    });
    exit("report list", listed)
}
