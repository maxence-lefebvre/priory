//! `priory score` and `priory calibrate`.

use crate::{exit, load, usage};
use priory_core::{listing, state};
use priory_factory::factory;
use priory_runtime::runtime;
use serde_json::json;
use std::path::Path;
use std::process::ExitCode;

/// Prints `priory costs [DIR] [--since <window>] [--by <split>] [--json]`, priced from the factory's
/// `prices.toml`.
/// `priory score [DIR] TASK [--scorer NAME] [--budget USD] [--json]`: grades the latest finished
/// run of each step of the task with the factory's scorers, one row per run and scorer.
/// `priory score [DIR] --trigger NAME [--scorer NAME] [--budget USD] [--limit N] [--json]` grades
/// each ended task of the trigger that is left to grade, up to N tasks that call a model. `priory score [DIR] --calibrate SCORER [--budget USD]
/// [--json]` measures a judge or an intent scorer on its labeled cases instead.
pub(crate) fn score(args: Vec<String>) -> ExitCode {
    let (mut only, mut json, mut positional) = (None, false, Vec::new());
    let (mut budget, mut calibrate, mut trigger, mut limit) = (None, None, None, None);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => json = true,
            "--scorer" => match args.next() {
                Some(name) => only = Some(name),
                None => return usage(),
            },
            "--calibrate" => match args.next() {
                Some(name) => calibrate = Some(name),
                None => return usage(),
            },
            "--trigger" => match args.next() {
                Some(name) => trigger = Some(name),
                None => return usage(),
            },
            "--limit" => match args.next().and_then(|value| value.parse::<usize>().ok()) {
                Some(value) if value > 0 => limit = Some(value),
                _ => return usage(),
            },
            "--budget" => match args.next().and_then(|value| value.parse::<f64>().ok()) {
                Some(value) if value > 0.0 && value.is_finite() => budget = Some(value),
                _ => return usage(),
            },
            _ if arg.starts_with("--") => return usage(),
            _ => positional.push(arg),
        }
    }
    if let Some(name) = calibrate {
        let dir = match &positional[..] {
            [] => None,
            [dir] => Some(dir.as_str()),
            _ => return usage(),
        };
        if only.is_some() || trigger.is_some() || limit.is_some() {
            return usage();
        }
        return calibrate_judge(&factory::folder(dir), &name, budget, json);
    }
    if let Some(trigger) = trigger {
        let dir = match &positional[..] {
            [] => None,
            [dir] => Some(dir.as_str()),
            _ => return usage(),
        };
        return score_trigger(
            &factory::folder(dir),
            &trigger,
            only.as_deref(),
            budget,
            limit.unwrap_or(SCORE_LIMIT),
            json,
        );
    }
    if limit.is_some() {
        return usage();
    }
    let (dir, task) = match &positional[..] {
        [task] => (None, task),
        [dir, task] => (Some(dir.as_str()), task),
        _ => return usage(),
    };
    let Ok(task) = task.parse() else {
        return usage();
    };
    let Some(factory) = load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    let scored = state::open().and_then(|mut db| {
        let scores = priory_core::score::score(
            &mut db,
            &factory,
            &runtime::home(),
            task,
            only.as_deref(),
            budget,
        )?;
        let rows = serde_json::Value::Array(scores.iter().map(|score| score.json()).collect());
        let mut columns = vec!["run", "step", "scorer", "verdict", "reason"];
        if scores.iter().any(|score| score.judged.is_some()) {
            columns.push("agreement");
        }
        if json {
            println!("{}", serde_json::json!({ "scores": rows }));
        } else {
            listing::print(&columns, &rows);
        }
        let spent: f64 = scores.iter().map(|score| score.cost).sum();
        if spent > 0.0 {
            eprintln!("the judges spent ${spent:.4}");
        }
        Ok(())
    });
    exit("score", scored)
}

/// How many tasks that call a model `priory score --trigger` grades when `--limit` is not given.
const SCORE_LIMIT: usize = 10;

/// `priory score [DIR] --trigger NAME [--scorer NAME] [--budget USD] [--limit N] [--json]`, one
/// row per task, run and scorer.
fn score_trigger(
    dir: &Path,
    trigger: &str,
    only: Option<&str>,
    budget: Option<f64>,
    limit: usize,
    json: bool,
) -> ExitCode {
    let Some(factory) = load(dir) else {
        return ExitCode::FAILURE;
    };
    let scored = state::open().and_then(|mut db| {
        let priory_core::score::Bulk { scored, left } = priory_core::score::score_trigger(
            &mut db,
            &factory,
            &runtime::home(),
            trigger,
            only,
            budget,
            limit,
        )?;
        let scores = || {
            scored
                .iter()
                .flat_map(|(task, scores)| scores.iter().map(move |score| (task, score)))
        };
        let rows = serde_json::Value::Array(
            scores()
                .map(|(task, score)| {
                    let mut row = score.json();
                    row["task"] = json!(task);
                    row
                })
                .collect(),
        );
        if json {
            println!("{}", json!({ "scores": rows, "left": left }));
        } else if scored.is_empty() && left == 0 {
            eprintln!("no ended task of trigger {trigger} is left to score");
        } else {
            let mut columns = vec!["task", "run", "step", "scorer", "verdict", "reason"];
            if scores().any(|(_, score)| score.judged.is_some()) {
                columns.push("agreement");
            }
            listing::print(&columns, &rows);
        }
        let spent: f64 = scores().map(|(_, score)| score.cost).sum();
        if spent > 0.0 {
            eprintln!("the judges spent ${spent:.4}");
        }
        if left > 0 {
            eprintln!(
                "{left} ended tasks of trigger {trigger} are left to score: run it again to score more"
            );
        }
        Ok(())
    });
    exit("score", scored)
}

/// `priory score [DIR] --calibrate SCORER [--budget USD] [--json]`: a judge needs the budget, an
/// intent scorer does not.
fn calibrate_judge(dir: &Path, name: &str, budget: Option<f64>, json: bool) -> ExitCode {
    let Some(factory) = load(dir) else {
        return ExitCode::FAILURE;
    };
    let kind = factory.scorers.get(name).map(|scorer| scorer.value.kind);
    if kind == Some(factory::ScoreKind::Intent) {
        return calibrate_intent(&factory, name, json);
    }
    if kind == Some(factory::ScoreKind::Decision) {
        return calibrate_decision(&factory, name, json);
    }
    let Some(budget) = budget else {
        eprintln!("priory score: give --budget USD, the most the calibration may spend");
        return ExitCode::FAILURE;
    };
    let calibrated = state::open().and_then(|mut db| {
        let calibrated =
            priory_core::judge::calibrate(&mut db, &factory, &runtime::home(), name, budget)?;
        let rows: Vec<serde_json::Value> = calibrated.rows.iter().map(|row| row.json()).collect();
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "scorer": name,
                    "cases": rows,
                    "agreed": calibrated.agreed(),
                    "of": calibrated.cases,
                    "needs": calibrated.needs,
                    "spent": (calibrated.spent * 10_000.0).round() / 10_000.0,
                    "complete": calibrated.complete,
                })
            );
        } else {
            listing::print(
                &["case", "label", "verdict", "agreed", "reason"],
                &serde_json::Value::Array(rows),
            );
            println!("{}", calibrated.line());
        }
        match calibrated.complete {
            true => Ok(()),
            false => Err(
                "the budget ran out before every labeled case ran, so nothing was stored: give a larger --budget"
                    .to_owned(),
            ),
        }
    });
    exit("score", calibrated)
}

/// `priory score [DIR] --calibrate SCORER [--json]` on an intent scorer.
fn calibrate_intent(factory: &factory::Factory, name: &str, json: bool) -> ExitCode {
    let calibrated = state::open().and_then(|mut db| {
        let measured = priory_core::intent::calibrate(&mut db, factory, name)?;
        let rows: Vec<serde_json::Value> = measured.rows.iter().map(|row| row.json()).collect();
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "scorer": name,
                    "cases": rows,
                    "agreed": measured.agreed(),
                    "of": measured.cases,
                    "needs": measured.needs,
                    "complete": measured.refused.is_none(),
                })
            );
        } else {
            listing::print(
                &["case", "label", "verdict", "agreed", "reason"],
                &serde_json::Value::Array(rows),
            );
            println!("{}", measured.line());
        }
        match &measured.refused {
            None => Ok(()),
            Some(refused) => Err(format!("{refused}, so nothing was stored")),
        }
    });
    exit("score", calibrated)
}

/// `priory score [DIR] --calibrate SCORER [--json]` on a decision scorer.
fn calibrate_decision(factory: &factory::Factory, name: &str, json: bool) -> ExitCode {
    let calibrated = state::open().and_then(|mut db| {
        let measured = priory_core::decision::scorer::calibrate(&mut db, factory, name)?;
        let rows: Vec<serde_json::Value> = measured.rows.iter().map(|row| row.json()).collect();
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "scorer": name,
                    "cases": rows,
                    "agreed": measured.agreed(),
                    "of": measured.rows.len(),
                    "needs": measured.needs,
                    "misses": measured.misses(),
                    "calibrated": measured.counts(),
                })
            );
        } else {
            listing::print(
                &["case", "label", "verdict", "agreed", "reason"],
                &serde_json::Value::Array(rows),
            );
            println!("{}", measured.line());
        }
        match &measured.refused {
            None => Ok(()),
            Some(refused) => Err(format!("{refused}, so nothing was stored")),
        }
    });
    exit("score", calibrated)
}

/// `priory calibrate triage|intake [DIR] [--json]` measures a decision model on its labeled
/// cases.
pub(crate) fn calibrate(args: Vec<String>) -> ExitCode {
    let json = args.iter().any(|arg| arg == "--json");
    let positional: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|arg| *arg != "--json")
        .collect();
    let (point, dir) = match positional[..] {
        [point @ ("triage" | "intake" | "asks")] => (point, None),
        [point @ ("triage" | "intake" | "asks"), dir] if !dir.starts_with("--") => {
            (point, Some(dir))
        }
        _ => return usage(),
    };
    let Some(factory) = load(&factory::folder(dir)) else {
        return ExitCode::FAILURE;
    };
    if point == "intake" {
        return exit("calibrate", calibrate_intake(&factory, json));
    }
    if point == "asks" {
        return exit("calibrate", calibrate_asks(&factory, json));
    }
    let calibrated = state::open().and_then(|mut db| {
        let calibrated = priory_core::decision::calibrate(&mut db, &factory)?;
        let rows: Vec<serde_json::Value> = calibrated.rows.iter().map(|row| row.json()).collect();
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "point": "triage",
                    "cases": rows,
                    "agreed": calibrated.agreed(),
                    "of": calibrated.rows.len(),
                    "needs": calibrated.needs,
                    "misses": calibrated.misses(),
                    "calibrated": calibrated.counts(),
                })
            );
        } else {
            listing::print(
                &["case", "label", "choice", "probability", "agreed", "error"],
                &serde_json::Value::Array(rows),
            );
            println!("{}", calibrated.line());
        }
        match &calibrated.refused {
            None => Ok(()),
            Some(refused) => Err(format!("{refused}, so nothing was stored")),
        }
    });
    exit("calibrate", calibrated)
}

/// `priory calibrate intake`: prints one row per labeled request and the agreement.
fn calibrate_intake(factory: &factory::Factory, json: bool) -> Result<(), String> {
    let mut db = state::open()?;
    let calibrated = priory_core::decision::intake::calibrate(&mut db, factory)?;
    if json {
        println!("{}", calibrated.json());
    } else {
        let rows = calibrated.rows.iter().map(|row| row.json()).collect();
        listing::print(
            &["case", "label", "noise", "band", "agreed", "error"],
            &serde_json::Value::Array(rows),
        );
        println!("{}", calibrated.line());
    }
    match &calibrated.refused {
        None => Ok(()),
        Some(refused) => Err(format!("{refused}, so nothing was stored")),
    }
}

/// `priory calibrate asks`: prints one row per labeled ask and the agreement.
fn calibrate_asks(factory: &factory::Factory, json: bool) -> Result<(), String> {
    let mut db = state::open()?;
    let calibrated = priory_core::decision::asks::calibrate(&mut db, factory)?;
    if json {
        println!("{}", calibrated.json());
    } else {
        let rows = calibrated.rows.iter().map(|row| row.json()).collect();
        listing::print(
            &["case", "picked", "choice", "probability", "agreed", "error"],
            &serde_json::Value::Array(rows),
        );
        println!("{}", calibrated.line());
    }
    match &calibrated.refused {
        None => Ok(()),
        Some(refused) => Err(format!("{refused}, so nothing was stored")),
    }
}
