//! `abbots/<name>.toml`: a named agent with a face that works one lane and owns its triggers.
//! [abbots.md](../../../docs/design/abbots.md) explains it.

use crate::factory::{
    Decider, Factory, Harness, Loaded, Problem, Session, Step, Trigger, Workflow,
};
use crate::lines::Lines;
use crate::rules::problem;
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub mod caps;
pub mod projects;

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
    /// The `claude-code` agent with `session = "per-task"` that speaks for the abbot.
    pub agent: String,
    /// The lane of every task its triggers start, `<team>/<theme>`.
    pub lane: String,
    /// The triggers it owns, by file name. A trigger belongs to one abbot at most.
    #[serde(default)]
    pub triggers: Vec<String>,
    /// The workflows its wakes may start workers with, by file name.
    #[serde(default)]
    pub workflows: Vec<String>,
    /// The local time of day its journal is compacted into a new digest, `HH:MM`; 05:00 when unset.
    #[serde(default, deserialize_with = "crate::factory::time_of_day")]
    #[schemars(with = "String", regex(pattern = r"^([01]?[0-9]|2[0-3]):[0-5][0-9]$"))]
    pub compact_at: Option<jiff::civil::Time>,
    /// How long an alert its journal holds, whose act or worker is still open, ends a new wake
    /// with no triage, such as `30m` or `6h`; 6 hours when unset.
    #[serde(default, deserialize_with = "crate::factory::duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub dedupe_for: Option<Duration>,
    /// What its wakes and workers may spend and run at once.
    #[serde(default)]
    pub caps: caps::Caps,
    /// The projects it runs to done, by key: lowercase letters, digits and hyphens.
    #[serde(default)]
    pub projects: BTreeMap<String, projects::Project>,
}

impl Abbot {
    /// `dedupe_for`, or its default.
    pub fn dedupe_for(&self) -> Duration {
        self.dedupe_for.unwrap_or(Duration::from_secs(6 * 3600))
    }
}

/// The outcomes of a wake's triage step, in the order its prompt names them.
pub const TRIAGE: [&str; 4] = ["ignore", "note", "act", "ask"];

/// The name of the abbot `id`'s journal, which every wake of it writes.
pub fn journal(id: &str) -> String {
    format!("abbot-{id}")
}

/// The name of the abbot `id`'s built-in compaction trigger, and of its workflow.
pub fn compaction(id: &str) -> String {
    format!("abbot-{id}{COMPACT}")
}

/// The name of the abbot `id`'s built-in message trigger, which `priory abbot say` publishes on.
pub fn messages(id: &str) -> String {
    format!("abbot-{id}")
}

/// The key of every message wake of the abbot `id`, so a message reaches an active one.
pub fn message_key(id: &str) -> String {
    format!("abbot:{id}")
}

/// The id of the abbot whose message trigger is `trigger`, if it is one.
pub fn message_abbot<'a>(factory: &'a Factory, trigger: &str) -> Option<&'a str> {
    let id = owner(factory, trigger)?;
    (messages(id) == trigger).then_some(id)
}

/// Whether `step` is a triage step: a model step whose outcomes are exactly `TRIAGE`.
pub fn is_triage(step: &Step) -> bool {
    matches!(step.decides, Decider::Model)
        && step.next.len() == TRIAGE.len()
        && TRIAGE
            .iter()
            .all(|outcome| step.next.contains_key(*outcome))
}

const COMPACT_WORKFLOW: &str = r#"
start = "compact"
band = "later"

[[steps]]
id = "compact"
decides = "model"
prompt = """Compact your journal. Read the digest and the entries since it above, and journal_read \
for any you need in full. Write a new document named digest with journal_put: the open items, the \
decisions taken, what you have already seen, and the person's standing preferences, so a wake that \
reads only the digest knows what matters. End with compacted, or failed when you could not."""
effect = "reversible"
next = { compacted = "done", failed = "stop" }
"#;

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
pub(crate) fn tag(factory: &mut Factory, problems: &mut Vec<Problem>) {
    reserve(factory, problems);
    compactions(factory);
    message_triggers(factory);
    projects::tag(factory);
    let owned: Vec<(String, String, String, Option<f64>)> = factory
        .abbots
        .iter()
        .flat_map(|(id, abbot)| {
            abbot.value.triggers.iter().map(|trigger| {
                let wake = abbot.value.caps.wake;
                (trigger.clone(), id.clone(), abbot.value.lane.clone(), wake)
            })
        })
        .collect();
    for (trigger, id, lane, wake) in owned {
        let Some(trigger) = factory.triggers.get_mut(&trigger) else {
            continue;
        };
        let value = &mut trigger.value;
        value.lane.get_or_insert(lane);
        if let Some(wake) = wake {
            let caps = value.caps.get_or_insert_with(Default::default);
            caps.task.get_or_insert(wake);
        }
        value
            .labels
            .get_or_insert_with(BTreeMap::new)
            .entry(LABEL.to_owned())
            .or_insert(id);
    }
}

/// The prefix of every abbot's journal and of its compaction's trigger and workflow.
const RESERVED: &str = "abbot-";

/// Drops each trigger and workflow file named `abbot-...`, each abbot whose id ends with
/// `-compact`, and the abbot `order`, with a problem, so none writes an abbot's journal, stands in
/// for its compaction or hides behind an endpoint.
fn reserve(factory: &mut Factory, problems: &mut Vec<Problem>) {
    let mut kept = |name: &String, file: &Path, kind: &str| {
        let keep = !name.starts_with(RESERVED);
        if !keep {
            problems.push(Problem {
                file: file.to_owned(),
                at: None,
                message: format!(
                    "the {kind} `{name}` starts with `{RESERVED}`, which Priory keeps for abbots' journals and compactions: rename the file"
                ),
            });
        }
        keep
    };
    factory
        .triggers
        .retain(|name, trigger| kept(name, &trigger.file, "trigger"));
    factory
        .workflows
        .retain(|name, workflow| kept(name, &workflow.file, "workflow"));
    // `abbot-<x>-compact` is both abbot x's compaction and abbot x-compact's message trigger.
    factory.abbots.retain(|id, abbot| {
        let message = if id.ends_with(COMPACT) {
            format!(
                "the abbot `{id}` ends with `{COMPACT}`, which Priory keeps for abbots' compaction triggers: rename the file"
            )
        } else if id == ORDER {
            format!(
                "the abbot id `{ORDER}` names the endpoint `/api/abbots/{ORDER}`, so its panel could not load: rename the file"
            )
        } else {
            return true;
        };
        problems.push(Problem {
            file: abbot.file.clone(),
            at: None,
            message,
        });
        false
    });
}

/// The suffix of every abbot's compaction trigger, which no abbot id may end with.
const COMPACT: &str = "-compact";

/// The id the web view's `/api/abbots/order` takes from under `/api/abbots/{id}`.
const ORDER: &str = "order";

/// Gives each abbot its daily compaction: a schedule trigger at `compact_at`, which it owns, with a
/// one-step workflow its own agent runs, in the repository of its first trigger that names one.
fn compactions(factory: &mut Factory) {
    let ids: Vec<String> = factory.abbots.keys().cloned().collect();
    for id in ids {
        let name = compaction(&id);
        let abbot = &factory.abbots[&id];
        let at = abbot
            .value
            .compact_at
            .unwrap_or(jiff::civil::time(5, 0, 0, 0));
        let repo = abbot
            .value
            .triggers
            .iter()
            .filter_map(|trigger| factory.triggers.get(trigger)?.value.repo.clone())
            .next();
        let mut trigger = toml::Table::new();
        trigger.insert("source".into(), "schedule".into());
        trigger.insert("workflow".into(), name.clone().into());
        trigger.insert("at".into(), at.strftime("%H:%M").to_string().into());
        trigger.insert(
            "prompt".into(),
            "Compact the journal into a new digest.".into(),
        );
        if let Some(repo) = repo {
            trigger.insert("repo".into(), repo.into());
        }
        let trigger: Trigger = toml::Value::Table(trigger)
            .try_into()
            .expect("the compaction trigger parses");
        let mut workflow: Workflow =
            toml::from_str(COMPACT_WORKFLOW).expect("the compaction workflow parses");
        workflow.steps[0].agent = Some(abbot.value.agent.clone());
        let file = abbot.file.clone();
        factory.triggers.insert(
            name.clone(),
            Loaded {
                file: file.clone(),
                value: trigger,
                lines: Lines::default(),
            },
        );
        factory.workflows.insert(
            name.clone(),
            Loaded {
                file,
                value: workflow,
                lines: Lines::default(),
            },
        );
        let triggers = &mut factory.abbots.get_mut(&id).expect("listed").value.triggers;
        if !triggers.contains(&name) {
            triggers.push(name);
        }
    }
}

/// Gives each abbot its message trigger, `abbot-<id>`, which it owns: the workflow and repository
/// of its first trigger whose workflow starts with triage, so a message goes through the same
/// triage as any wake. An abbot with no such trigger gets none, and `priory abbot say` refuses it.
fn message_triggers(factory: &mut Factory) {
    let ids: Vec<String> = factory.abbots.keys().cloned().collect();
    for id in ids {
        let name = messages(&id);
        let abbot = &factory.abbots[&id];
        let woken = abbot.value.triggers.iter().find_map(|trigger| {
            let trigger = &factory.triggers.get(trigger)?.value;
            let workflow = &factory.workflows.get(&trigger.workflow)?.value;
            workflow
                .step(&workflow.start)
                .is_some_and(is_triage)
                .then_some(trigger)
        });
        let Some(woken) = woken else {
            continue;
        };
        let mut trigger = toml::Table::new();
        trigger.insert("source".into(), "cli".into());
        trigger.insert("workflow".into(), woken.workflow.clone().into());
        if let Some(repo) = &woken.repo {
            trigger.insert("repo".into(), repo.clone().into());
        }
        let trigger: Trigger = toml::Value::Table(trigger)
            .try_into()
            .expect("the message trigger parses");
        let file = abbot.file.clone();
        factory.triggers.insert(
            name.clone(),
            Loaded {
                file,
                value: trigger,
                lines: Lines::default(),
            },
        );
        let triggers = &mut factory.abbots.get_mut(&id).expect("listed").value.triggers;
        if !triggers.contains(&name) {
            triggers.push(name);
        }
    }
}

/// The problems of every abbot of `factory`.
pub(crate) fn check(factory: &Factory, problems: &mut Vec<Problem>) {
    // How many abbots list each trigger, each abbot once however often it lists it.
    let mut owners: BTreeMap<&str, usize> = BTreeMap::new();
    for abbot in factory.abbots.values() {
        let listed: std::collections::BTreeSet<&str> =
            abbot.value.triggers.iter().map(String::as_str).collect();
        for name in listed {
            *owners.entry(name).or_default() += 1;
        }
    }
    for (name, trigger) in &factory.triggers {
        let labelled = trigger
            .value
            .labels
            .as_ref()
            .is_some_and(|labels| labels.contains_key(LABEL));
        if labelled && !owners.contains_key(name.as_str()) {
            let message = format!(
                "the trigger sets the label `{LABEL}`, which only an abbot's own triggers carry: list it in the abbot's `triggers` instead"
            );
            problems.push(problem(trigger, trigger.lines.field("labels"), message));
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
        for name in &abbot.value.workflows {
            if !factory.workflows.contains_key(name) {
                let message = format!("`workflows` names `{name}`, which does not exist");
                problems.push(problem(abbot, at("workflows"), message));
            }
        }
        if !crate::lanes::well_formed(&abbot.value.lane) {
            let message = format!("`lane` is `{}`, not `<team>/<theme>`", abbot.value.lane);
            problems.push(problem(abbot, at("lane"), message));
        }
        let mut listed = std::collections::BTreeSet::new();
        for name in &abbot.value.triggers {
            if !listed.insert(name.as_str()) {
                let message = format!("`triggers` lists `{name}` twice");
                problems.push(problem(abbot, at("triggers"), message));
                continue;
            }
            let Some(trigger) = factory.triggers.get(name) else {
                let message = format!("`triggers` names `{name}`, which does not exist");
                problems.push(problem(abbot, at("triggers"), message));
                continue;
            };
            if *name != compaction(id)
                && !projects::built_in(&abbot.value, id, name)
                && let Some(why) = check_triage(factory, &abbot.value, &trigger.value)
            {
                problems.push(problem(
                    abbot,
                    at("triggers"),
                    format!("the trigger `{name}` {why}"),
                ));
            }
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
            && let Err(why) = read_avatar(&factory.dir, avatar)
        {
            problems.push(problem(abbot, at("avatar"), why));
        }
        check_caps(factory, abbot, problems);
        projects::check(factory, abbot, problems);
    }
}

fn check_caps(factory: &Factory, abbot: &Loaded<Abbot>, problems: &mut Vec<Problem>) {
    let caps = &abbot.value.caps;
    let at = abbot.lines.field("caps");
    if caps.workers == Some(0) {
        let message = "`caps.workers` is 0: give at least 1, or leave it out".to_owned();
        problems.push(problem(abbot, at, message));
    }
    let spends = caps.wake.is_some() || caps.day.is_some() || caps.burn.is_some();
    if spends && factory.prices.is_empty() {
        let message = "`caps` counts dollars, which prices.toml turns tokens into: add prices.toml"
            .to_owned();
        problems.push(problem(abbot, at, message));
    }
    let read = factory
        .settings
        .as_ref()
        .and_then(|settings| settings.value.caps.as_ref())
        .is_some_and(|caps| caps.usage.contains_key(&crate::usage::PlanWindow::SevenDay));
    let percents = [
        ("day", caps.day.map(|day| day.0)),
        ("burn", caps.burn.map(|burn| burn.0)),
    ];
    for (key, amount) in percents {
        if matches!(amount, Some(caps::Amount::Percent(_))) && !read {
            let message = format!(
                "`caps.{key}` is a percent of the week, which needs a seven-day reading: add `[caps.usage.seven_day]` to factory.toml, or give dollars"
            );
            problems.push(problem(abbot, at, message));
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
        Some(agent) if matches!(agent.session, Session::Shared) => format!(
            "`agent` names `{name}`, whose session is shared: an abbot's agent needs `session = \"per-task\"`, since each wake starts fresh"
        ),
        Some(_) => return,
    };
    problems.push(problem(abbot, at, why));
}

/// Why the workflow `trigger` starts is no wake's workflow, if it is not: its first step must be a
/// triage step, by an agent with its own `model` other than the abbot's, whose `ignore` and `note`
/// end the task.
fn check_triage(factory: &Factory, abbot: &Abbot, trigger: &Trigger) -> Option<String> {
    let workflow = &factory.workflows.get(&trigger.workflow)?.value;
    let flow = &trigger.workflow;
    let Some(step) = workflow
        .step(&workflow.start)
        .filter(|step| is_triage(step))
    else {
        return Some(format!(
            "starts workflow `{flow}`, whose first step is no triage: a model step with exactly the outcomes {}",
            TRIAGE.join(", ")
        ));
    };
    let agent = step.agent.as_deref().unwrap_or_default();
    if agent == abbot.agent {
        return Some(format!(
            "starts workflow `{flow}`, whose triage step runs the abbot's own agent `{agent}`: triage runs on a small model's agent"
        ));
    }
    if factory
        .agents
        .get(agent)
        .is_some_and(|found| found.value.model.is_none())
    {
        return Some(format!(
            "starts workflow `{flow}`, whose triage agent `{agent}` sets no `model`: name the small model triage runs on"
        ));
    }
    for outcome in ["ignore", "note"] {
        if step.next[outcome] != "done" {
            return Some(format!(
                "starts workflow `{flow}`, whose triage outcome `{outcome}` leads to `{}`: it must end the wake with `done`",
                step.next[outcome]
            ));
        }
    }
    None
}

/// The avatar's bytes and content type, or why not. The path must be relative, its last part must
/// not be a symlink, and the file it opened must sit under `dir`'s canonical path, read back from
/// the open handle so a folder swapped for a symlink after the path check is caught. The file must
/// be regular, at most 64 KB, and a PNG or SVG. Serve calls it on every read, so a file swapped
/// since load is checked. Off Linux and macOS, where the handle's path cannot be read, it refuses.
pub fn read_avatar(dir: &Path, avatar: &Path) -> Result<(Vec<u8>, &'static str), String> {
    use std::io::Read;
    let shown = avatar.display();
    let outside = || format!("`avatar` is {shown}, which is outside the factory folder");
    if avatar.is_absolute() {
        return Err(outside());
    }
    let root = dir.canonicalize().map_err(|error| error.to_string())?;
    let path = dir
        .join(avatar)
        .canonicalize()
        .map_err(|_| format!("`avatar` is {shown}, which does not exist"))?;
    if !path.starts_with(&root) {
        return Err(outside());
    }
    let file = open_inside(&root, &path)
        .map_err(|error| format!("`avatar` is {shown}: {error}"))?
        .ok_or_else(outside)?;
    if !file.metadata().is_ok_and(|meta| meta.is_file()) {
        return Err(format!("`avatar` is {shown}, which is not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(AVATAR_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("`avatar` is {shown}: {error}"))?;
    if bytes.len() as u64 > AVATAR_LIMIT {
        let size = std::fs::metadata(&path).map_or(AVATAR_LIMIT + 1, |meta| meta.len());
        return Err(format!(
            "`avatar` is {shown}, {} KB, over the 64 KB limit",
            size.div_ceil(1024)
        ));
    }
    match image_type(&bytes) {
        Some(kind) => Ok((bytes, kind)),
        None => Err(format!(
            "`avatar` is {shown}, which is neither a PNG nor an SVG"
        )),
    }
}

/// Opens `path` as `open_plain` does, or none when the opened file is not under `root`.
fn open_inside(root: &Path, path: &Path) -> std::io::Result<Option<std::fs::File>> {
    let file = open_plain(path)?;
    Ok(opened_path(&file)?.starts_with(root).then_some(file))
}

/// Where the open `file` is, from the handle rather than the path it was opened by.
#[cfg(target_os = "linux")]
fn opened_path(file: &std::fs::File) -> std::io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(target_os = "macos")]
fn opened_path(file: &std::fs::File) -> std::io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStringExt;
    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes at most PATH_MAX bytes, NUL included, into `buf`.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    buf.truncate(buf.iter().position(|byte| *byte == 0).unwrap_or(buf.len()));
    Ok(PathBuf::from(std::ffi::OsString::from_vec(buf)))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn opened_path(_: &std::fs::File) -> std::io::Result<PathBuf> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "this platform cannot tell where an opened file is, so the avatar is refused",
    ))
}

/// Opens `path` for reading without following a final symlink, and without waiting on a FIFO.
#[cfg(unix)]
fn open_plain(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(not(unix))]
fn open_plain(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(path)
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn each_abbot_gets_a_message_trigger_with_its_first_triage_triggers_workflow() {
        let dir = std::env::temp_dir().join(format!("priory-messages-{}", std::process::id()));
        let triage = "start = \"triage\"\n\n[[steps]]\nid = \"triage\"\ndecides = \"model\"\nagent = \"triager\"\nprompt = \"Sort it.\"\neffect = \"read\"\nnext = { ignore = \"done\", note = \"done\", act = \"done\", ask = \"done\" }\n";
        let plain = "start = \"go\"\n\n[[steps]]\nid = \"go\"\ndecides = \"model\"\nprompt = \"Go.\"\neffect = \"read\"\nnext = { done = \"done\" }\n";
        for (path, content) in [
            ("factory.toml", "name = \"demo\"\n"),
            ("workflows/wake.toml", triage),
            ("workflows/plain.toml", plain),
            (
                "triggers/sweep.toml",
                "source = \"schedule\"\nat = \"07:00\"\nworkflow = \"plain\"\n",
            ),
            (
                "triggers/alerts.toml",
                "source = \"schedule\"\nrepo = \"owner/repo\"\nat = \"08:00\"\nworkflow = \"wake\"\n",
            ),
            (
                "abbots/lookout.toml",
                "name = \"Lookout\"\nagent = \"lookout\"\nlane = \"me/lookout\"\ntriggers = [\"sweep\", \"alerts\"]\n",
            ),
            (
                "abbots/quiet.toml",
                "name = \"Quiet\"\nagent = \"lookout\"\nlane = \"me/quiet\"\n",
            ),
        ] {
            std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
            std::fs::write(dir.join(path), content).unwrap();
        }
        let (factory, _) = crate::factory::load(&dir);
        let _ = std::fs::remove_dir_all(&dir);

        let trigger = &factory.triggers["abbot-lookout"].value;
        assert_eq!(
            (
                trigger.workflow.as_str(),
                trigger.repo.as_deref(),
                trigger.lane.as_deref()
            ),
            ("wake", Some("owner/repo"), Some("me/lookout"))
        );
        assert_eq!(trigger.labels.as_ref().unwrap()[LABEL], "lookout");
        assert_eq!(message_abbot(&factory, "abbot-lookout"), Some("lookout"));
        assert_eq!(message_abbot(&factory, "abbot-lookout-compact"), None);
        assert!(!factory.triggers.contains_key("abbot-quiet"));
    }

    #[test]
    fn a_folder_swapped_for_a_symlink_after_the_path_check_is_refused() {
        let base = std::env::temp_dir().join(format!("priory-avatar-{}", std::process::id()));
        let (factory, outside) = (base.join("factory"), base.join("outside"));
        std::fs::create_dir_all(factory.join("abbots")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("face.svg"), "<svg/>").unwrap();
        let root = factory.canonicalize().unwrap();
        // The path `read_avatar` checked: inside, until `abbots/` becomes a symlink.
        let checked = root.join("abbots/face.svg");
        std::fs::write(&checked, "<svg/>").unwrap();
        let inside = open_inside(&root, &checked).unwrap();

        std::fs::remove_dir_all(factory.join("abbots")).unwrap();
        std::os::unix::fs::symlink(&outside, factory.join("abbots")).unwrap();
        let swapped = open_inside(&root, &checked).unwrap();

        std::fs::remove_dir_all(&base).unwrap();
        assert!(inside.is_some());
        assert!(swapped.is_none());
    }
}
