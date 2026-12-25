//! The checks of `[scorers]` and `[benchmarks]`.

use super::{problem, variable};
use crate::factory::{
    ASK_SHAPE, Benchmark, Factory, HELD_SIGNALS, Loaded, Problem, ScoreKind, ScoreOn, Scorer,
};
use crate::labels;
use std::path::{Path, PathBuf};

pub(super) fn check_benchmark(
    factory: &Factory,
    benchmark: &Loaded<Benchmark>,
    problems: &mut Vec<Problem>,
) {
    let value = &benchmark.value;
    if !factory.workflows.contains_key(&value.workflow) {
        problems.push(problem(
            benchmark,
            benchmark.lines.field("workflow"),
            format!("no workflow `{}` in workflows/", value.workflow),
        ));
    }
    match factory.scorers.get(&value.primary) {
        None => problems.push(problem(
            benchmark,
            benchmark.lines.field("primary"),
            format!("no scorer `{}` in scorers/", value.primary),
        )),
        Some(scorer) if scorer.value.on == ScoreOn::Ask => problems.push(problem(
            benchmark,
            benchmark.lines.field("primary"),
            format!(
                "the primary scorer `{}` reads asks, which not every replay makes: use one on result or diff",
                value.primary
            ),
        )),
        Some(_) => {}
    }
    // A replay ends before its first irreversible step, so it never merges.
    let named = std::iter::once(("primary", &value.primary))
        .chain(value.scorers.iter().map(|name| ("scorers", name)));
    for (field, name) in named {
        if factory
            .scorers
            .get(name)
            .is_some_and(|scorer| scorer.value.on == ScoreOn::Merge)
        {
            problems.push(problem(
                benchmark,
                benchmark.lines.field(field),
                format!("the scorer `{name}` reads what followed a merge, and a replay never merges: use one on result, diff or ask"),
            ));
        }
    }
    for name in value
        .scorers
        .iter()
        .filter(|name| !factory.scorers.contains_key(*name))
    {
        problems.push(problem(
            benchmark,
            benchmark.lines.field("scorers"),
            format!("no scorer `{name}` in scorers/"),
        ));
    }
    if value.cases.is_empty() {
        problems.push(problem(
            benchmark,
            benchmark.lines.field("cases"),
            "a benchmark needs `cases`: folders that priory bench capture wrote".to_owned(),
        ));
    }
    for case in &value.cases {
        if case.is_absolute() || case.components().any(|part| part.as_os_str() == "..") {
            problems.push(problem(
                benchmark,
                benchmark.lines.field("cases"),
                format!(
                    "the case {} is not inside the benchmarks folder",
                    case.display()
                ),
            ));
        }
    }
}

pub(super) fn check_scorer(
    factory: &Factory,
    scorer: &Loaded<Scorer>,
    problems: &mut Vec<Problem>,
) {
    let value = &scorer.value;
    let kind = value.kind.name();
    let reads = match value.kind {
        ScoreKind::Outcome => ScoreOn::Result,
        ScoreKind::Command => ScoreOn::Diff,
        ScoreKind::AskShape => ScoreOn::Ask,
        ScoreKind::Judge => ScoreOn::Diff,
        ScoreKind::Held => ScoreOn::Merge,
        ScoreKind::Intent => ScoreOn::Result,
        ScoreKind::Decision => ScoreOn::Diff,
    };
    // A judge reads the result alone, as a plan's critic does, or the result and its diff.
    let judged =
        matches!(value.kind, ScoreKind::Judge | ScoreKind::Decision) && value.on == ScoreOn::Result;
    if value.on != reads && !judged {
        problems.push(problem(
            scorer,
            scorer.lines.field("on"),
            match value.kind {
                ScoreKind::Judge | ScoreKind::Decision => format!(
                    "kind `{kind}` reads on = \"result\" or \"diff\", not \"{}\"",
                    value.on.name()
                ),
                _ => format!(
                    "kind `{kind}` reads on = \"{}\", not \"{}\"",
                    reads.name(),
                    value.on.name()
                ),
            },
        ));
    }
    let expect = scorer.lines.field("expect");
    match value.kind {
        ScoreKind::Outcome if value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "an `outcome` scorer needs `expect`: the outcomes that pass".to_owned(),
        )),
        ScoreKind::AskShape if value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            format!(
                "an `ask-shape` scorer needs `expect`: some of {}",
                ASK_SHAPE.join(", ")
            ),
        )),
        ScoreKind::AskShape => {
            for part in value
                .expect
                .iter()
                .filter(|part| !ASK_SHAPE.contains(&part.as_str()))
            {
                problems.push(problem(
                    scorer,
                    expect,
                    format!(
                        "`{part}` is not part of an ask's shape: use {}",
                        ASK_SHAPE.join(", ")
                    ),
                ));
            }
        }
        ScoreKind::Command if !value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "a `command` scorer takes no `expect`: its exit code is its answer".to_owned(),
        )),
        ScoreKind::Judge if !value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "a `judge` scorer takes no `expect`: its answer is pass or fail".to_owned(),
        )),
        ScoreKind::Held if !value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "a `held` scorer takes no `expect`: name what fails it in `fails`".to_owned(),
        )),
        ScoreKind::Intent if !value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "an `intent` scorer takes no `expect`: its questions come from the trigger".to_owned(),
        )),
        ScoreKind::Decision if !value.expect.is_empty() => problems.push(problem(
            scorer,
            expect,
            "a `decision` scorer takes no `expect`: its answer is pass or fail".to_owned(),
        )),
        _ => {}
    }
    check_held(scorer, problems);
    check_decision(scorer, problems);
    if value.kind == ScoreKind::Judge {
        check_judge(factory, scorer, problems);
    } else {
        let intent = matches!(value.kind, ScoreKind::Intent | ScoreKind::Decision);
        if intent {
            check_cases(factory, scorer, problems);
        }
        for (field, set, kinds) in [
            ("model", value.model.is_some(), "`judge`"),
            ("prompt", value.prompt.is_some(), "`judge`"),
            (
                "evaluation",
                value.evaluation.is_some() && !intent,
                "`judge`, `intent` or `decision`",
            ),
            (
                "agreement",
                value.agreement.is_some() && !intent,
                "`judge`, `intent` or `decision`",
            ),
        ] {
            if set {
                problems.push(problem(
                    scorer,
                    scorer.lines.field(field),
                    format!("`{field}` is for kind {kinds}, not `{kind}`"),
                ));
            }
        }
    }
    match (&value.key_env, value.kind) {
        (Some(_), kind) if !matches!(kind, ScoreKind::Intent | ScoreKind::Decision) => {
            problems.push(problem(
                scorer,
                scorer.lines.field("key_env"),
                format!(
                    "`key_env` is for kind `intent` or `decision`, not `{kind}`",
                    kind = kind.name()
                ),
            ))
        }
        (Some(name), _) if !variable(name) => problems.push(problem(
            scorer,
            scorer.lines.field("key_env"),
            "`key_env` names the environment variable that holds the model's key, such as TYPESAFE_API_KEY, never the key itself".to_owned(),
        )),
        _ => {}
    }
    if !matches!(
        value.kind,
        ScoreKind::Command | ScoreKind::Intent | ScoreKind::Decision
    ) {
        for (field, set) in [
            ("run", value.run.is_some()),
            ("timeout", value.timeout.is_some()),
        ] {
            if set {
                problems.push(problem(
                    scorer,
                    scorer.lines.field(field),
                    format!(
                        "`{field}` is for kind `command`, `intent` or `decision`, not `{kind}`"
                    ),
                ));
            }
        }
        return;
    }
    let Some(run) = &value.run else {
        let message = match value.kind {
            ScoreKind::Intent => {
                "an `intent` scorer needs `run`: a decision model in the factory folder"
            }
            ScoreKind::Decision => {
                "a `decision` scorer needs `run`: a decision model in the factory folder"
            }
            _ => "a `command` scorer needs `run`: an executable in the factory folder",
        };
        problems.push(problem(
            scorer,
            scorer.lines.field("kind"),
            message.to_owned(),
        ));
        return;
    };
    use std::os::unix::fs::PermissionsExt;
    let named = run.display();
    let refused = match std::fs::metadata(factory.dir.join(run)) {
        _ if run.is_absolute() || run.components().any(|part| part.as_os_str() == "..") => Some(
            format!("`run` names {named}, which is not in the factory folder"),
        ),
        Ok(file) if file.is_file() && file.permissions().mode() & 0o111 == 0 => Some(format!(
            "`run` names {named}, which is not executable: chmod +x it"
        )),
        Ok(file) if file.is_file() => None,
        _ => Some(format!(
            "`run` names {named}, which is missing from the factory folder"
        )),
    };
    if let Some(refused) = refused {
        problems.push(problem(scorer, scorer.lines.field("run"), refused));
    }
}

/// A `decision` scorer needs `key_env` and `evaluation`, a `threshold` from 0.5 to 1, a `timeout`
/// of at most 30s and `daily_calls` of at least 1; no other kind takes `threshold` or `daily_calls`.
fn check_decision(scorer: &Loaded<Scorer>, problems: &mut Vec<Problem>) {
    let value = &scorer.value;
    let at = |field| scorer.lines.field(field).or(scorer.lines.field("kind"));
    if value.kind != ScoreKind::Decision {
        for (field, set) in [
            ("threshold", value.threshold.is_some()),
            ("daily_calls", value.daily_calls.is_some()),
        ] {
            if set {
                problems.push(problem(
                    scorer,
                    scorer.lines.field(field),
                    format!(
                        "`{field}` is for kind `decision`, not `{}`",
                        value.kind.name()
                    ),
                ));
            }
        }
        return;
    }
    let mut refuse = |field, message: String| problems.push(problem(scorer, at(field), message));
    if value.key_env.is_none() {
        refuse(
            "kind",
            "a `decision` scorer needs `key_env`: the variable that holds the model's key"
                .to_owned(),
        );
    }
    if value.evaluation.is_none() {
        refuse(
            "kind",
            "a `decision` scorer needs `evaluation`: a file beside it with its labeled cases"
                .to_owned(),
        );
    }
    if let Some(threshold) = value
        .threshold
        .filter(|threshold| !(0.5..=1.0).contains(threshold))
    {
        refuse(
            "threshold",
            format!("`threshold` is {threshold}: give a share from 0.5 to 1, such as 0.9"),
        );
    }
    if value.timeout().as_secs() > 30 {
        refuse(
            "timeout",
            format!(
                "`timeout` is {}s: a `decision` scorer gets at most 30s",
                value.timeout().as_secs()
            ),
        );
    }
    if value.daily_calls == Some(0) {
        refuse(
            "daily_calls",
            "`daily_calls` is 0: give at least 1".to_owned(),
        );
    }
}

/// A `held` scorer needs `after` and `fails`, each signal one it can read; no other kind takes them.
fn check_held(scorer: &Loaded<Scorer>, problems: &mut Vec<Problem>) {
    let value = &scorer.value;
    if value.kind != ScoreKind::Held {
        for (field, set) in [
            ("after", value.after.is_some()),
            ("fails", !value.fails.is_empty()),
        ] {
            if set {
                problems.push(problem(
                    scorer,
                    scorer.lines.field(field),
                    format!("`{field}` is for kind `held`, not `{}`", value.kind.name()),
                ));
            }
        }
        return;
    }
    if value.after.is_none() {
        problems.push(problem(
            scorer,
            scorer.lines.field("kind"),
            "a `held` scorer needs `after`: when to grade, such as \"merged + 7d\"".to_owned(),
        ));
    }
    let signals = HELD_SIGNALS.join(", ");
    if value.fails.is_empty() {
        problems.push(problem(
            scorer,
            scorer.lines.field("kind"),
            format!("a `held` scorer needs `fails`: some of {signals}"),
        ));
    }
    for signal in value
        .fails
        .iter()
        .filter(|signal| !HELD_SIGNALS.contains(&signal.as_str()))
    {
        problems.push(problem(
            scorer,
            scorer.lines.field("fails"),
            format!("`{signal}` is no signal a `held` scorer reads: use {signals}"),
        ));
    }
}

/// Why the scorer `name` cannot be part of a step's `gate`, if it cannot.
pub(super) fn gate_refused(factory: &Factory, name: &str) -> Option<String> {
    match factory.scorers.get(name) {
        None => Some(format!("`{name}`, which is no scorer in scorers/")),
        Some(scorer) if scorer.value.on == ScoreOn::Ask => Some(format!(
            "`{name}`, which reads asks: a gate grades a result, so use a scorer on result or diff"
        )),
        Some(scorer) if scorer.value.on == ScoreOn::Merge => Some(format!(
            "`{name}`, which reads what followed a merge: a gate grades a result, so use a scorer on result or diff"
        )),
        Some(_) => None,
    }
}

/// A judge's file beside its scorer: `file` resolved from the scorer's folder, or why it cannot be.
pub fn beside(factory: &Factory, scorer: &Loaded<Scorer>, file: &Path) -> Result<PathBuf, String> {
    let named = file.display();
    if file.is_absolute() || file.components().any(|part| part.as_os_str() == "..") {
        return Err(format!("{named}, which is not beside the scorer"));
    }
    let folder = scorer.file.parent().unwrap_or(Path::new(""));
    let path = factory.dir.join(folder).join(file);
    match path.is_file() {
        true => Ok(path),
        false => Err(format!(
            "{named}, which is missing from {}",
            folder.join("").display()
        )),
    }
}

fn check_judge(factory: &Factory, scorer: &Loaded<Scorer>, problems: &mut Vec<Problem>) {
    let value = &scorer.value;
    let at = |field| scorer.lines.field(field).or(scorer.lines.field("kind"));
    if value
        .model
        .as_deref()
        .is_none_or(|model| model.trim().is_empty())
    {
        problems.push(problem(
            scorer,
            at("model"),
            "a `judge` scorer needs `model`: the model that grades".to_owned(),
        ));
    }
    match &value.prompt {
        None => problems.push(problem(
            scorer,
            at("kind"),
            "a `judge` scorer needs `prompt`: a file beside it with the judge's whole prompt"
                .to_owned(),
        )),
        Some(file) => {
            if let Err(why) = beside(factory, scorer, file) {
                problems.push(problem(
                    scorer,
                    at("prompt"),
                    format!("`prompt` names {why}"),
                ));
            }
        }
    }
    if value.evaluation.is_none() {
        problems.push(problem(
            scorer,
            at("kind"),
            "a `judge` scorer needs `evaluation`: a file beside it with its labeled cases"
                .to_owned(),
        ));
    }
    check_cases(factory, scorer, problems);
}

/// Checks a judge's or an intent scorer's `evaluation` file, when it names one, and `agreement`.
fn check_cases(factory: &Factory, scorer: &Loaded<Scorer>, problems: &mut Vec<Problem>) {
    let value = &scorer.value;
    let at = |field| scorer.lines.field(field).or(scorer.lines.field("kind"));
    if let Some(file) = &value.evaluation {
        match beside(factory, scorer, file) {
            Err(why) => problems.push(problem(
                scorer,
                at("evaluation"),
                format!("`evaluation` names {why}"),
            )),
            Ok(path) => match labels::load(&path) {
                Err(why) => problems.push(problem(
                    scorer,
                    at("evaluation"),
                    format!("`evaluation` {}: {why}", file.display()),
                )),
                Ok(labels) if value.kind == ScoreKind::Intent => {
                    let bare = labels
                        .cases
                        .iter()
                        .find(|case| case.intent.is_none() && case.noop.is_empty());
                    if let Some(case) = bare {
                        problems.push(problem(
                            scorer,
                            at("evaluation"),
                            format!(
                                "`evaluation` {}: case {} names no `intent` and no `noop`: an intent scorer grades nothing without them",
                                file.display(),
                                case.name
                            ),
                        ));
                    }
                }
                Ok(_) => {}
            },
        }
    }
    if let Some(agreement) = value.agreement
        && !(agreement > 0.0 && agreement <= 1.0)
    {
        problems.push(problem(
            scorer,
            at("agreement"),
            format!("`agreement` is {agreement}: give a share above 0 and at most 1, such as 0.8"),
        ));
    }
}
