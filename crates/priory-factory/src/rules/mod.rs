//! The checks `priory check` runs on a factory, one file per topic.

mod accounts;
mod agents;
mod bands;
mod caps;
mod check;
mod cloud;
mod counts;
mod github;
mod scorers;
mod settings;
mod sources;
mod triggers;
mod warnings;
mod workflows;

use accounts::*;
use agents::*;
use bands::*;
use caps::*;
use check::*;
pub use cloud::*;
use counts::*;
pub use github::*;
pub use scorers::*;
pub use settings::*;
use sources::*;
use triggers::*;
pub use warnings::*;
pub use workflows::*;

use crate::factory::{Decider, Factory, KitFiles, Loaded, Problem};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The factory in `dir` once it loads and passes every rule, or its problems.
pub fn validated(dir: &Path) -> Result<Factory, Vec<Problem>> {
    let (factory, mut problems) = crate::factory::load(dir);
    // Rules on a partly loaded factory would report references to the files that failed to parse.
    if problems.is_empty() {
        problems = check(&factory);
    }
    if problems.is_empty() {
        Ok(factory)
    } else {
        Err(problems)
    }
}

/// The gate's default timeout, which `[memory] give_up_after` stays below.
const GIVE_UP_LIMIT: Duration = Duration::from_secs(60 * 60);

fn check_give_up<T>(
    loaded: &Loaded<T>,
    give_up_after: Option<Duration>,
    problems: &mut Vec<Problem>,
) {
    if give_up_after.is_some_and(|after| after >= GIVE_UP_LIMIT) {
        problems.push(problem(
            loaded,
            loaded.lines.field("memory"),
            "`[memory] give_up_after` is below 1h, the default timeout of a gated command".into(),
        ));
    }
}

/// Loads the factory in `dir` and the kit checked out in `kit`, as `[kit]` places its files, and
/// checks both: a skill name nobody holds is then an error, and the kit's files count toward a
/// Codex agent's limit.
pub fn validated_with_kit(dir: &Path, kit: &Path) -> Result<(Factory, KitFiles), Vec<Problem>> {
    let (factory, problems) = crate::factory::load(dir);
    if !problems.is_empty() {
        return Err(problems);
    }
    let Some(settings) = factory.settings.as_ref().and_then(|s| s.value.kit.as_ref()) else {
        return Err(vec![Problem {
            file: PathBuf::from("factory.toml"),
            at: None,
            message: "`--kit` needs `[kit]`, which names the paths of the kit to read".into(),
        }]);
    };
    if !kit.is_dir() {
        return Err(vec![Problem {
            file: kit.to_path_buf(),
            at: None,
            message: "is not a folder, so `--kit` has no kit to read".into(),
        }]);
    }
    let (files, problems) = crate::factory::load_kit(kit, settings);
    if !problems.is_empty() {
        return Err(problems
            .into_iter()
            .map(|problem| Problem {
                file: kit.join(problem.file),
                ..problem
            })
            .collect());
    }
    let problems = check_with(&factory, Some(&files));
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok((factory, files))
}

pub fn check(factory: &Factory) -> Vec<Problem> {
    check_with(factory, None)
}

/// Whether `scope`, as `<workflow>/<step>`, names a human step with `approves`, which a lesson
/// is for.
pub fn approval_step(factory: &Factory, scope: &str) -> bool {
    scope
        .split_once('/')
        .and_then(|(workflow, step)| factory.workflows.get(workflow)?.value.step(step))
        .is_some_and(|step| step.decides == Decider::Human && !step.approves.is_empty())
}

pub(crate) fn problem<T>(loaded: &Loaded<T>, line: Option<usize>, message: String) -> Problem {
    Problem {
        file: loaded.file.clone(),
        at: line.map(|line| line.to_string()),
        message,
    }
}
