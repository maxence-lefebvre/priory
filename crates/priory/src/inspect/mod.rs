//! The inspect commands: trace, recap, costs, grades, runs, eval and evidence.

pub(super) mod bench;
pub(super) mod cases;
pub(super) mod improve;
pub(super) mod reports;
pub(super) mod score;

use crate::{exit, load, reply, usage};
use priory_core::{evidence, grades, listing, relate, report, state};
use priory_factory::factory;
use priory_intake::intake;
use priory_runtime::{eval, runtime};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Every trace record, oldest first, one CloudEvents JSON object per line.
pub(crate) fn trace() -> ExitCode {
    let printed = state::open().and_then(|db| {
        let events = state::events(&db).map_err(|error| error.to_string())?;
        events.iter().for_each(|event| state::emit(event));
        Ok(())
    });
    exit("trace", printed)
}

/// Prints `priory recap [--since <window>] [--max-bytes N] [--outcome]`: the window's results,
/// answers, says, step ends, failed or blocked tasks and candidate names, redacted and bounded, for
/// a dream to read. With `--outcome`, one line: `empty` when nothing in it is worth a dream, else
/// `day`.
pub(crate) fn recap(args: Vec<String>) -> ExitCode {
    let (mut since, mut max_bytes) = (
        priory_core::recap::SINCE.to_owned(),
        priory_core::recap::MAX_BYTES,
    );
    let mut outcome = false;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--outcome" {
            outcome = true;
            continue;
        }
        match (arg.as_str(), args.next()) {
            ("--since", Some(window)) => since = window,
            ("--max-bytes", Some(bytes)) => match bytes.parse() {
                Ok(bytes) => max_bytes = bytes,
                Err(_) => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let now = now.to_string();
        let db = state::open()?;
        let start = report::start(&db, &since, &now)?;
        if outcome {
            let except = priory_core::recap::own_key(&db, std::env::var("PRIORY_TASK").ok())
                .map_err(|error| error.to_string())?;
            let empty = priory_core::recap::empty(&db, &start, &now, except.as_deref())
                .map_err(|error| error.to_string())?;
            println!("{}", if empty { "empty" } else { "day" });
            return Ok(());
        }
        let recap = priory_core::recap::recap(&db, &start, &now, max_bytes)
            .map_err(|error| error.to_string())?;
        print!("{}", listing::lines(&recap));
        Ok(())
    });
    exit("recap", printed)
}

pub(crate) fn costs(args: Vec<String>) -> ExitCode {
    let (mut since, mut by, mut json, mut dirs) = (None, "workflow".to_owned(), false, Vec::new());
    let mut machine = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--since" => match args.next() {
                Some(window) => since = Some(window),
                None => return usage(),
            },
            "--machine" => match args.next() {
                Some(runner) => machine = Some(runner),
                None => return usage(),
            },
            "--by" => match args.next() {
                Some(split) if report::BY.contains(&split.as_str()) => by = split,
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
    let runners = factory.runners.keys().cloned().collect::<Vec<_>>();
    let printed = intake::now().and_then(|now| {
        if let Some(machine) = machine
            .as_ref()
            .filter(|machine| !runners.contains(machine))
        {
            return Err(format!(
                "--machine {machine:?} is none of the runners {}",
                runners.join(", ")
            ));
        }
        let now = now.to_string();
        let db = state::open()?;
        let window = report::window(&db, since.as_deref(), &now)?;
        let caps = priory_core::spend::report(&db, &priory_core::spend::Book::new(&factory), &now)
            .map_err(|error| error.to_string())?;
        let held = priory_core::spend::held(&db).map_err(|error| error.to_string())?;
        let costs = report::costs(
            &db,
            &factory.prices,
            &runners,
            &window,
            &by,
            machine.as_deref(),
        )?
        .with_caps(caps, held);
        match json {
            true => state::emit(&costs.json().to_string()),
            false => costs.print(),
        }
        Ok(())
    });
    exit("costs", printed)
}

/// Prints `priory grades [--since <window>] [--by lane] [--json]`: each grade against its tasks'
/// outcomes.
pub(crate) fn grades(args: Vec<String>) -> ExitCode {
    let (mut since, mut json, mut by_lane) = (None, false, false);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--by" => match args.next().as_deref() {
                Some("lane") => by_lane = true,
                _ => return usage(),
            },
            "--since" => match args.next() {
                Some(window) => since = Some(window),
                None => return usage(),
            },
            _ => return usage(),
        }
    }
    let printed = intake::now().and_then(|now| {
        let db = state::open()?;
        let since = since
            .map(|since| report::start(&db, &since, &now.to_string()))
            .transpose()?;
        let grades = grades::grades(&db, since, by_lane)?;
        match json {
            true => state::emit(&grades.json().to_string()),
            false => grades.print(),
        }
        Ok(())
    });
    exit("grades", printed)
}

pub(crate) fn list(header: &str, query: &str) -> ExitCode {
    let printed = state::open()
        .and_then(|db| state::print(&db, header, query, []).map_err(|error| error.to_string()));
    match printed {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("priory: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `priory eval FILE --budget USD`: runs a prompt evaluation against a real model, prints its table,
/// and rewrites the doc's table when every case ran within the budget.
pub(crate) fn prompt_eval(args: Vec<String>) -> ExitCode {
    let Some((file, flags)) = args.split_first() else {
        return usage();
    };
    let (mut case, mut runs, mut model, mut budget) = (None, 5, "haiku".to_owned(), None);
    for pair in flags.chunks(2) {
        match pair {
            [flag, value] if flag == "--case" => case = Some(value.clone()),
            [flag, value] if flag == "--model" => model = value.clone(),
            [flag, value] if flag == "--runs" => match value.parse() {
                Ok(value) if value > 0 => runs = value,
                _ => return usage(),
            },
            [flag, value] if flag == "--budget" => match value.parse::<f64>() {
                Ok(value) if value > 0.0 && value.is_finite() => budget = Some(value),
                _ => return usage(),
            },
            _ => return usage(),
        }
    }
    let Some(budget) = budget else {
        eprintln!("priory eval: give --budget USD, the most the evaluation may spend");
        return ExitCode::FAILURE;
    };
    let path = Path::new(file);
    let done = eval::load(path).and_then(|loaded| {
        let scratch = std::env::temp_dir().join(format!("priory-eval-{}", std::process::id()));
        let options = eval::Options {
            runs,
            budget,
            case: case.as_deref(),
        };
        let report = eval::run(
            &loaded,
            &scratch,
            &options,
            &mut eval::Claude { model: &model },
        );
        let _ = std::fs::remove_dir_all(&scratch);
        let report = report?;
        let table = eval::table(&report, &model, runs);
        print!("{}", listing::lines(&table));
        match &loaded.doc {
            Some(doc) if case.is_none() && report.complete => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                eval::rewrite(doc, &name, &table)
            }
            _ => Ok(()),
        }
    });
    exit("eval", done)
}

/// `priory evidence add FILE --caption TEXT [--viewport WxH] [--scheme light|dark] [--replaces ID]`,
/// from a run's pane, sends a cast to the daemon, which checks and stores it.
/// `priory evidence TASK [--json]` lists a task's items.
pub(crate) fn evidence(args: Vec<String>) -> ExitCode {
    match &args[..] {
        [add, rest @ ..] if add == "add" => match added(rest) {
            Some(add) => evidence_add(add),
            None => usage(),
        },
        [task] | [task, _] if args.len() == 1 || args[1] == "--json" => {
            let Ok(id) = task.parse::<i64>() else {
                return usage();
            };
            let listed = state::open().and_then(|db| {
                let found: bool = db
                    .query_row(
                        "SELECT EXISTS (SELECT 1 FROM tasks WHERE id = ?1)",
                        [id],
                        |row| row.get(0),
                    )
                    .map_err(|error| error.to_string())?;
                if !found {
                    return Err(format!("no task {id}"));
                }
                evidence::list(&db, id).map_err(|error| error.to_string())
            });
            let items = match listed {
                Ok(items) => items,
                Err(error) => return exit("evidence", Err(error)),
            };
            if args.len() == 2 {
                state::emit(&json!({ "evidence": items }).to_string());
                return ExitCode::SUCCESS;
            }
            state::emit("id\trun\tkind\tcaption\tcommit\tbytes\tsha256\tcreated\tapproved");
            for item in items.as_array().into_iter().flatten() {
                let cell = |name: &str| match &item[name] {
                    Value::String(text) => listing::visible(text).into_owned(),
                    Value::Bool(true) => "yes".to_owned(),
                    Value::Bool(false) | Value::Null => "-".to_owned(),
                    other => other.to_string(),
                };
                let row = [
                    "id",
                    "run",
                    "kind",
                    "caption",
                    "commit_sha",
                    "bytes",
                    "sha256",
                    "created",
                    "approved",
                ]
                .map(cell);
                state::emit(&row.join("\t"));
            }
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}

/// The file, caption and shot `priory evidence add` names, with an empty session; none when an
/// argument is unknown, repeated or missing its value.
fn added(args: &[String]) -> Option<evidence::Add> {
    let (mut file, mut caption, mut viewport, mut scheme, mut replaces) =
        (None, None, None, None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned();
        let slot = match arg.as_str() {
            "--caption" => &mut caption,
            "--viewport" => &mut viewport,
            "--scheme" => &mut scheme,
            "--replaces" => &mut replaces,
            flag if flag.starts_with("--") => return None,
            _ if file.is_none() => {
                file = Some(arg.clone());
                continue;
            }
            _ => return None,
        };
        if slot.replace(value()?).is_some() {
            return None;
        }
    }
    let viewport = match viewport {
        Some(viewport) => {
            let (width, height) = viewport.split_once('x')?;
            Some(evidence::Viewport {
                width: width.parse().ok()?,
                height: height.parse().ok()?,
            })
        }
        None => None,
    };
    Some(evidence::Add {
        session: String::new(),
        file: file?,
        caption: caption?,
        viewport,
        scheme,
        replaces: match replaces {
            Some(id) => Some(id.parse().ok()?),
            None => None,
        },
    })
}

/// Sends `add`'s cast to the daemon for the run whose pane this is.
fn evidence_add(mut add: evidence::Add) -> ExitCode {
    let Some(session) = std::env::var("PRIORY_SESSION")
        .ok()
        .filter(|id| !id.is_empty())
    else {
        eprintln!("priory evidence add: PRIORY_SESSION is unset; run it from a run's pane");
        return ExitCode::FAILURE;
    };
    add.file = match std::path::absolute(&add.file) {
        Ok(file) => file.to_string_lossy().into_owned(),
        Err(error) => return exit("evidence add", Err(format!("{}: {error}", add.file))),
    };
    add.session = session;
    let line = json!({ "evidence": add });
    let sent = runtime::call_through_restart(&runtime::home(), &line.to_string(), runtime::REPLY)
        .and_then(|reply| {
            serde_json::from_str::<Result<String, String>>(&reply)
                .map_err(|error| format!("unreadable reply {reply:?}: {error}"))?
        });
    reply("evidence add", sent)
}

/// `priory runs --json`: every run with its task, outcome, model and tokens, as `/api/runs?all=1`.
pub(crate) fn runs_json() -> ExitCode {
    let shown = state::open().and_then(|db| {
        let runs = listing::revised(&db, "runs", |db| {
            listing::recent_runs(db, None, None).map(Some)
        })
        .map_err(|error| error.to_string())?
        .expect("a listing always reads");
        state::emit(&runs.to_string());
        Ok(())
    });
    exit("runs", shown)
}

/// `priory tasks --graph [TASK] [--mermaid]`.
pub(crate) fn graph(args: &[String]) -> ExitCode {
    let (mermaid, rest): (Vec<_>, Vec<_>) = args.iter().partition(|arg| *arg == "--mermaid");
    let root = match &rest[..] {
        [] => None,
        [task] => match task.parse() {
            Ok(task) => Some(task),
            Err(_) => return usage(),
        },
        _ => return usage(),
    };
    let shown = state::open().and_then(|db| {
        relate::graph(&db, root, !mermaid.is_empty())
            .map_err(|error| error.to_string())?
            .map(|graph| print!("{graph}"))
    });
    exit("tasks", shown)
}
