//! `priory improve evidence`: the weakest step of a workflow, as a report and as evidence.json.

use crate::inspect::bench::person_trace;
use crate::{exit, load, usage};
use priory_core::{improve, report, state};
use priory_intake::intake;
use std::path::Path;
use std::process::ExitCode;

/// `priory improve evidence [DIR] --workflow W [--since WINDOW] [--task TASK] [--out FILE]`: prints
/// the report, writes the evidence to `FILE`, and with `--task` holds the chosen step for that task.
pub(crate) fn improve(args: Vec<String>) -> ExitCode {
    let (mut workflow, mut since, mut task, mut out) = (None, None, None, None);
    let mut words = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "--workflow" => &mut workflow,
            "--since" => &mut since,
            "--task" => &mut task,
            "--out" => &mut out,
            _ if arg.starts_with("--") => return usage(),
            _ => {
                words.push(arg);
                continue;
            }
        };
        match args.next() {
            Some(value) => *slot = Some(value),
            None => return usage(),
        }
    }
    let (Some("evidence"), Some(workflow)) = (words.first().map(String::as_str), workflow) else {
        return usage();
    };
    let dir = match &words[1..] {
        [] => ".",
        [dir] => dir.as_str(),
        _ => return usage(),
    };
    let task = match task.map(|task| task.parse::<i64>()) {
        None => None,
        Some(Ok(task)) => Some(task),
        Some(Err(_)) => return usage(),
    };
    let Some(factory) = load(Path::new(dir)) else {
        return ExitCode::FAILURE;
    };
    if !factory.workflows.contains_key(&workflow) {
        return exit("improve", Err(format!("unknown workflow `{workflow}`")));
    }
    let done = intake::now().and_then(|now| {
        let mut db = state::open()?;
        let since = since.as_deref().unwrap_or(improve::SINCE);
        let start = report::start(&db, since, &now.to_string())?;
        let found = improve::evidence(&db, &workflow, &start, task).map_err(|e| e.to_string())?;
        if let Some(out) = &out {
            let text = serde_json::to_string_pretty(&found).map_err(|e| e.to_string())?;
            std::fs::write(out, text + "\n").map_err(|error| format!("{out}: {error}"))?;
        }
        if let Some(task) = task {
            improve::record(&mut db, &person_trace(&factory), task, &found)?;
        }
        let today = now.to_zoned(jiff::tz::TimeZone::UTC).date().to_string();
        println!("{}", improve::report(&found, &today));
        Ok(())
    });
    exit("improve", done)
}
