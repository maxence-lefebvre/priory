//! The checks of a trigger that apply to every source.

use super::{check_repo, problem};
use crate::factory::{Confidence, Factory, Loaded, Problem, Trigger, Until};
use std::path::Path;

/// `auto_answer = "low"` would accept every ask an agent makes, which is `hands-off` with no reader.
pub(super) fn check_auto_answer(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    if trigger.value.auto_answer == Some(Confidence::Low) {
        problems.push(problem(
            trigger,
            trigger.lines.field("auto_answer"),
            "`auto_answer = \"low\"` would answer every ask an agent makes: use `high` or `medium`, or leave it unset".into(),
        ));
    }
}

/// An `intent` is one sentence on one line, and each `noop` case says something.
pub(super) fn check_intent(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    if let Some(intent) = &trigger.value.intent {
        let lines = intent.trim().lines().count();
        let message = match lines {
            0 => Some(
                "`intent` is empty: say in one sentence the outcome the trigger exists for"
                    .to_owned(),
            ),
            1 => None,
            n => Some(format!(
                "`intent` is one sentence on one line, not {n} lines"
            )),
        };
        if let Some(message) = message {
            problems.push(problem(trigger, trigger.lines.field("intent"), message));
        }
    }
    for (at, case) in trigger.value.noop.iter().enumerate() {
        if case.trim().is_empty() {
            problems.push(problem(
                trigger,
                trigger.lines.field("noop"),
                format!(
                    "`noop` case {} is empty: say which case must create no ask and no write",
                    at + 1
                ),
            ));
        }
    }
}

/// A schedule's run works in `repo`, as a GitHub trigger's does.
pub(super) fn check_schedule(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let value = &trigger.value;
    check_repo(trigger, "schedule", problems);
    let Some(at) = value.at else {
        problems.push(problem(
            trigger,
            trigger.lines.field("source"),
            "a schedule trigger needs `at = \"HH:MM\"`".into(),
        ));
        return;
    };
    if value.every.is_some_and(|every| every.as_secs() < 60) {
        problems.push(problem(
            trigger,
            trigger.lines.field("every"),
            "`every` is shorter than the intake's 1-minute poll".into(),
        ));
    }
    // The intake polls each minute plus its tick's work, so a slot can be first seen two polls on.
    if value.late.is_some_and(|late| late.as_secs() < 5 * 60) {
        problems.push(problem(
            trigger,
            trigger.lines.field("late"),
            "`late` is under 5 minutes, so a firing the intake sees a poll late is skipped".into(),
        ));
    }
    if matches!(value.until, Some(Until::At(until)) if until < at) {
        problems.push(problem(
            trigger,
            trigger.lines.field("until"),
            "`until` is before `at`, so it never fires".into(),
        ));
    }
}

/// A `[pre]` script is an executable file inside the factory folder, with a timeout of at most 60
/// seconds and `env` names that are variable names.
pub(super) fn check_pre(factory: &Factory, trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let Some(pre) = &trigger.value.pre else {
        return;
    };
    let mut report = |message: String| {
        problems.push(problem(trigger, trigger.lines.field("pre"), message));
    };
    match pre.argv.first() {
        None => report("`[pre] argv` needs a program".into()),
        Some(program) => {
            if let Some(refused) = inside(&factory.dir, program) {
                report(format!("`[pre] argv`: {refused}"));
            }
        }
    }
    if pre.timeout() > crate::factory::Pre::MAX_TIMEOUT {
        report(format!(
            "`[pre] timeout` is {}s: a pre script runs at most 60s",
            pre.timeout().as_secs()
        ));
    }
    for name in pre.env.iter().filter(|name| !variable(name)) {
        report(format!("`[pre] env`: `{name}` is not a variable name"));
    }
}

/// A `debounce` table needs events to fold, and a `max_wait` from `quiet` to 7 days.
pub(super) fn check_debounce(trigger: &Loaded<Trigger>, problems: &mut Vec<Problem>) {
    let Some(debounce) = &trigger.value.debounce else {
        return;
    };
    let mut report = |message: String| {
        problems.push(problem(trigger, trigger.lines.field("debounce"), message));
    };
    if ["schedule", "cli"].contains(&trigger.value.source.as_str()) {
        report(
            "a schedule or `priory request` has no burst to fold, so it takes no `debounce`".into(),
        );
    }
    let (quiet, max_wait) = (debounce.quiet(), debounce.max_wait());
    if max_wait < quiet {
        report(format!(
            "`debounce.max_wait` is {}s, shorter than its `quiet` of {}s",
            max_wait.as_secs(),
            quiet.as_secs()
        ));
    }
    if max_wait > crate::debounce::Debounce::MAX_WAIT_LIMIT {
        report(format!(
            "`debounce.max_wait` is {}s: the intake reads back a group at most 7 days",
            max_wait.as_secs()
        ));
    }
}

/// Why `program` is not an executable file inside `dir`, if it is not.
pub(super) fn inside(dir: &Path, program: &str) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;
    let path = Path::new(program);
    let leaves = path.is_absolute()
        || path
            .components()
            .any(|part| part == std::path::Component::ParentDir);
    let resolved = dir.join(path).canonicalize();
    let folder = dir.canonicalize();
    match (resolved, folder) {
        _ if leaves => Some(format!("{program} leaves the factory folder")),
        (Ok(resolved), Ok(folder)) if !resolved.starts_with(&folder) => {
            Some(format!("{program} leaves the factory folder"))
        }
        (Ok(resolved), _) => match std::fs::metadata(&resolved) {
            Ok(file) if file.is_file() && file.permissions().mode() & 0o111 == 0 => {
                Some(format!("{program} is not executable: chmod +x it"))
            }
            Ok(file) if file.is_file() => None,
            _ => Some(format!("{program} is not a file in the factory folder")),
        },
        (Err(_), _) => Some(format!("{program} is not a file in the factory folder")),
    }
}

/// Whether `name` can name an environment variable.
pub(super) fn variable(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}
