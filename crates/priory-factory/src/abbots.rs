//! `abbots/<name>.toml`: a named agent with a face that works one lane and owns its triggers.
//! [abbots.md](../../../docs/design/abbots.md) explains it.

use crate::factory::{Factory, Harness, Loaded, Problem, Session};
use crate::rules::problem;
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The label every task of an abbot carries, with the abbot's id as its value.
pub const LABEL: &str = "abbot";

/// The largest avatar, in bytes.
pub const AVATAR_LIMIT: u64 = 64 * 1024;

/// `abbots/<name>.toml` or `.yaml`: an abbot. The file name is its id.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "abbot")]
pub struct Abbot {
    /// The name views show, such as `Wren`.
    #[schemars(length(min = 1))]
    pub name: String,
    /// A square PNG or SVG in the factory folder, at most 64 KB, relative to the factory folder.
    /// Unset, views draw the name's first letter.
    pub avatar: Option<PathBuf>,
    /// What the abbot does, in one line.
    pub description: Option<String>,
    /// The `claude-code` agent with `session = "shared"` that speaks for the abbot.
    pub agent: String,
    /// The lane of every task its triggers start, `<team>/<theme>`.
    pub lane: String,
    /// The triggers it owns, by file name. A trigger belongs to one abbot at most.
    #[serde(default)]
    pub triggers: Vec<String>,
}

/// The kind of image an avatar file holds, from its first bytes, or none.
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    let head = head.trim_start_matches('\u{feff}').trim_start();
    (head.starts_with('<') && head.contains("<svg")).then_some("image/svg+xml")
}

/// The id of the abbot that owns `trigger`, if one does.
pub fn owner<'a>(factory: &'a Factory, trigger: &str) -> Option<&'a str> {
    factory
        .abbots
        .iter()
        .find(|(_, abbot)| abbot.value.triggers.iter().any(|name| name == trigger))
        .map(|(id, _)| id.as_str())
}

/// Gives each trigger an abbot owns the abbot's lane, when it names none, and the `abbot` label,
/// when it carries none, so every task it starts has both. `check` refuses the conflicts.
pub(crate) fn tag(factory: &mut Factory) {
    let owned: Vec<(String, String, String)> = factory
        .abbots
        .iter()
        .flat_map(|(id, abbot)| {
            abbot
                .value
                .triggers
                .iter()
                .map(|trigger| (trigger.clone(), id.clone(), abbot.value.lane.clone()))
        })
        .collect();
    for (trigger, id, lane) in owned {
        let Some(trigger) = factory.triggers.get_mut(&trigger) else {
            continue;
        };
        let value = &mut trigger.value;
        value.lane.get_or_insert(lane);
        value
            .labels
            .get_or_insert_with(BTreeMap::new)
            .entry(LABEL.to_owned())
            .or_insert(id);
    }
}

/// The problems of every abbot of `factory`.
pub(crate) fn check(factory: &Factory, problems: &mut Vec<Problem>) {
    let mut owners: BTreeMap<&str, usize> = BTreeMap::new();
    for abbot in factory.abbots.values() {
        for name in &abbot.value.triggers {
            *owners.entry(name).or_default() += 1;
        }
    }
    let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
    for (id, abbot) in &factory.abbots {
        let at = |field: &str| abbot.lines.field(field);
        if !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            || id.starts_with('-')
        {
            problems.push(problem(
                abbot,
                None,
                format!("the abbot's id `{id}` is not lowercase letters, digits and hyphens"),
            ));
        }
        check_agent(factory, abbot, problems);
        if !crate::lanes::well_formed(&abbot.value.lane) {
            let message = format!("`lane` is `{}`, not `<team>/<theme>`", abbot.value.lane);
            problems.push(problem(abbot, at("lane"), message));
        }
        for name in &abbot.value.triggers {
            let Some(trigger) = factory.triggers.get(name) else {
                let message = format!("`triggers` names `{name}`, which does not exist");
                problems.push(problem(abbot, at("triggers"), message));
                continue;
            };
            if let Some(other) = seen.insert(name, id) {
                let message = format!("the trigger `{name}` belongs to the abbot `{other}` too");
                problems.push(problem(abbot, at("triggers"), message));
            }
            // `tag` filled an unset lane with the abbot's, so a different lane is the trigger's own.
            let lane = trigger.value.lane.as_ref();
            if let Some(lane) =
                lane.filter(|lane| **lane != abbot.value.lane && owners[&**name] == 1)
            {
                let message = format!(
                    "the trigger `{name}` names lane `{lane}`, but its abbot works `{}`",
                    abbot.value.lane
                );
                problems.push(problem(abbot, at("triggers"), message));
            }
            let label = trigger
                .value
                .labels
                .as_ref()
                .and_then(|labels| labels.get(LABEL));
            // With two owners, `tag` labelled it for the first, and the line above reports that.
            if let Some(label) = label.filter(|label| *label != id && owners[&**name] == 1) {
                let message = format!(
                    "the trigger `{name}` sets the label `{LABEL}={label}`, which is not this abbot"
                );
                problems.push(problem(abbot, at("triggers"), message));
            }
        }
        if let Some(avatar) = &abbot.value.avatar
            && let Err(why) = avatar_file(&factory.dir, avatar)
        {
            problems.push(problem(abbot, at("avatar"), why));
        }
    }
}

fn check_agent(factory: &Factory, abbot: &Loaded<Abbot>, problems: &mut Vec<Problem>) {
    let name = &abbot.value.agent;
    let at = abbot.lines.field("agent");
    let why = match factory.agents.get(name).map(|agent| &agent.value) {
        None => format!("`agent` names `{name}`, which does not exist"),
        Some(agent) if !matches!(agent.harness, Harness::ClaudeCode) => format!(
            "`agent` names `{name}`, a {} agent: an abbot's agent runs Claude Code",
            agent.harness.name()
        ),
        Some(agent) if !matches!(agent.session, Session::Shared) => format!(
            "`agent` names `{name}`, whose session is per-task: an abbot's agent needs `session = \"shared\"`"
        ),
        Some(_) => return,
    };
    problems.push(problem(abbot, at, why));
}

/// The avatar's path on disk and its content type, once it is a PNG or SVG of at most 64 KB inside
/// `dir`, or why not.
pub fn avatar_file(dir: &Path, avatar: &Path) -> Result<(PathBuf, &'static str), String> {
    let shown = avatar.display();
    let outside = || format!("`avatar` is {shown}, which is outside the factory folder");
    if avatar.is_absolute() {
        return Err(outside());
    }
    let root = dir.canonicalize().map_err(|error| error.to_string())?;
    let file = dir
        .join(avatar)
        .canonicalize()
        .map_err(|_| format!("`avatar` is {shown}, which does not exist"))?;
    if !file.starts_with(&root) {
        return Err(outside());
    }
    let size = file.metadata().map_err(|error| error.to_string())?.len();
    if size > AVATAR_LIMIT {
        return Err(format!(
            "`avatar` is {shown}, {} KB, over the 64 KB limit",
            size.div_ceil(1024)
        ));
    }
    let bytes = std::fs::read(&file).map_err(|error| error.to_string())?;
    match image_type(&bytes) {
        Some(kind) => Ok((file, kind)),
        None => Err(format!(
            "`avatar` is {shown}, which is neither a PNG nor an SVG"
        )),
    }
}
