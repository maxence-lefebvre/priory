use jiff::Timestamp;
use jiff::tz::TimeZone;
use priory_core::plan_usage::accounts;
use priory_core::plan_usage::overrides::{self, Override};
use priory_core::plan_usage::{self, Status, Verdict};
use priory_factory::factory;
use priory_factory::usage::PlanWindow;
use priory_runtime::runtime;
use std::path::PathBuf;
use std::process::ExitCode;

/// `priory budget [DIR] [--json]` shows each usage cap's ceiling today, its reading and whether it
/// holds new runs. `priory budget set [DIR] PERCENT [--window WINDOW]` sets today's ceiling until
/// the next budget day.
pub(crate) fn budget(args: Vec<String>) -> ExitCode {
    let (set, args) = match args.split_first() {
        Some((verb, rest)) if verb == "set" => (true, rest.to_vec()),
        _ => (false, args),
    };
    let (mut json, mut window, mut words) = (false, None, Vec::new());
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" if !set && !json => json = true,
            "--window" if set && window.is_none() => {
                match args.next().as_deref().and_then(PlanWindow::named) {
                    Some(named) => window = Some(named),
                    None => return super::usage(),
                }
            }
            _ if arg.starts_with("--") => return super::usage(),
            _ => words.push(arg),
        }
    }
    let (dir, percent) = match (set, &words[..]) {
        (false, []) => (None, None),
        (false, [dir]) => (Some(dir), None),
        (true, [percent]) => (None, Some(percent)),
        (true, [dir, percent]) => (Some(dir), Some(percent)),
        _ => return super::usage(),
    };
    let dir = dir.map_or_else(|| factory::folder(None), PathBuf::from);
    let Some(factory) = super::load(&dir) else {
        return ExitCode::FAILURE;
    };
    let caps = plan_usage::caps(&factory);
    let (home, now, zone) = (runtime::home(), Timestamp::now(), TimeZone::system());
    let shown = |at: Timestamp| at.to_zoned(zone.clone()).strftime("%a %H:%M").to_string();
    let Some(percent) = percent else {
        if caps.is_empty() {
            return super::exit(
                "budget",
                Err(
                    "the factory has no usage cap: add [caps.usage.seven_day] to factory.toml"
                        .into(),
                ),
            );
        }
        let named = accounts::named(&factory);
        if named.is_empty() {
            let statuses = plan_usage::statuses(&caps, &home, now, &zone);
            if json {
                let all: Vec<_> = statuses.iter().map(Status::json).collect();
                println!("{}", serde_json::Value::from(all));
                return ExitCode::SUCCESS;
            }
            for status in &statuses {
                let applies = caps[&status.window].applies(now);
                println!("{}", line(status, applies, &shown));
            }
            return ExitCode::SUCCESS;
        }
        let mut all = accounts::resolve(&named);
        let token = accounts::token();
        if token.is_some() {
            all.truncate(1);
        }
        let (mut listed, mut notices) = (Vec::new(), Vec::new());
        for account in &all {
            if let Some(notice) = accounts::same_notice(account) {
                notices.push(notice);
                continue;
            }
            let Some(id) = account.readings() else {
                notices.push(format!(
                    "{}: {} names no account: sign it in with CLAUDE_CONFIG_DIR={} claude auth login",
                    account.name, account.folder, account.folder
                ));
                continue;
            };
            let statuses = plan_usage::statuses_of(&caps, &home, id, account.main(), now, &zone);
            if !json {
                println!("{}:", account.name);
            }
            for status in &statuses {
                if json {
                    let mut entry = status.json();
                    entry["account"] = account.name.clone().into();
                    listed.push(entry);
                    continue;
                }
                let applies = caps[&status.window].applies(now);
                println!("  {}", line(status, applies, &shown));
            }
        }
        notices.extend(token.map(accounts::token_notice));
        if json {
            println!("{}", serde_json::Value::from(listed));
            return ExitCode::SUCCESS;
        }
        for notice in notices {
            println!("{notice}");
        }
        return ExitCode::SUCCESS;
    };
    let window = window.unwrap_or(PlanWindow::SevenDay);
    let done = (|| {
        let ceiling = percent
            .parse::<f64>()
            .ok()
            .filter(|ceiling| (1.0..=100.0).contains(ceiling))
            .ok_or_else(|| format!("{percent:?} is not a ceiling: give a percent from 1 to 100"))?;
        let cap = caps
            .get(&window)
            .ok_or_else(|| format!("the factory has no usage cap on {window}"))?;
        let (_, until) = cap.day(now, &zone);
        overrides::set(&home, window, Override { ceiling, until })?;
        let next = cap.ceiling.on(cap.day(until, &zone).0);
        println!(
            "{window}: today's ceiling is {ceiling}% until {}, then {next}%",
            shown(until)
        );
        Ok(())
    })();
    super::exit("budget", done)
}

/// One cap's line: its reading against today's ceiling, then what it does to new runs.
fn line(status: &Status, applies: bool, shown: &dyn Fn(Timestamp) -> String) -> String {
    let window = status.window;
    let used = match &status.reading {
        Ok((_, reading)) => format!("{}% used", reading.used),
        Err(why) => format!(
            "no fresh reading ({})",
            why.strip_prefix("usage cap: ").unwrap_or(why)
        ),
    };
    let set = status
        .today
        .set_until
        .map(|until| format!(", set until {}", shown(until)))
        .unwrap_or_default();
    let state = match &status.verdict {
        Verdict::Holds { .. } => "new runs wait",
        Verdict::Unbilled { .. } => "holds nothing: the account is billed by use",
        Verdict::Open if !applies => "holds nothing outside its when",
        Verdict::Open => status.starts.as_deref().unwrap_or("new runs start"),
    };
    let mut line = format!(
        "{window}: {used} of today's ceiling of {}%{set}; {state}",
        status.today.ceiling
    );
    let Some(seen) = &status.shown else {
        return line;
    };
    let by = seen
        .origin
        .map(|origin| format!(" by {}", origin.shown()))
        .unwrap_or_default();
    line += &format!("; read{by} at {}", shown(seen.taken));
    if let Some(reset) = seen.reset
        && let Ok(at) = Timestamp::from_second(reset.at)
    {
        line += &format!(
            "; a reset was seen at {}, from {}% to {}%",
            shown(at),
            reset.from,
            reset.to
        );
    }
    if let Some(failed) = &seen.failed
        && let Ok(since) = Timestamp::from_second(failed.since)
    {
        line += &format!("; the probe fails since {}: {}", shown(since), failed.why);
    }
    match seen.pending.as_slice() {
        [] => {}
        [pending] => {
            line += &format!(
                "; {}% from {} waits for a probe",
                pending.used,
                pending.from.shown()
            );
        }
        many => {
            let used = many.iter().map(|pending| pending.used);
            let low = used.clone().fold(f64::INFINITY, f64::min);
            let high = used.fold(f64::NEG_INFINITY, f64::max);
            line += &format!(
                "; {} numbers from {low}% to {high}% wait for a probe",
                many.len()
            );
        }
    }
    line
}
