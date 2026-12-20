//! An abbot's `[projects]`: each a goal it runs to done, with its own journal, a `plan` document,
//! a daily wake and an optional `workers` cap.

use crate::factory::{Factory, Loaded, Problem, Trigger, Workflow};
use crate::lines::Lines;
use crate::rules::problem;
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;

/// The label every task of a project carries, with the project's key as its value.
pub const LABEL: &str = "project";

/// The document of a project's journal that holds its next issues in order.
pub const PLAN: &str = "plan";

/// `[projects.<key>]` of an abbot file.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// The name views show, such as `Admin redesign`.
    #[schemars(length(min = 1))]
    pub name: String,
    /// Where its work comes from: `{ linear = "PROJECT-ID" }`, the Linear project its triggers
    /// filter on, or `{ label = "k=v" }`, a label its triggers set.
    #[schemars(with = "SourceForm")]
    pub source: BTreeMap<String, String>,
    /// What done means, in one line.
    pub goal: String,
    /// How many of its workers run or sleep between turns at once, at most the abbot's `caps.workers`;
    /// the abbot's when unset.
    #[schemars(range(min = 1))]
    pub workers: Option<u32>,
    /// The local time of day its daily wake starts the next issue, `HH:MM`; 09:00 when unset.
    #[serde(default, deserialize_with = "crate::factory::time_of_day")]
    #[schemars(with = "String", regex(pattern = r"^([01]?[0-9]|2[0-3]):[0-5][0-9]$"))]
    pub wake_at: Option<jiff::civil::Time>,
}

/// The two forms of `source`, for the schema only: `check` reads the table.
#[allow(dead_code)]
#[derive(JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
enum SourceForm {
    Linear {
        /// The Linear project's id or slug id.
        linear: String,
    },
    Label {
        /// A label such as `team=admin`.
        label: String,
    },
}

/// A project's `source`, read.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Linear(String),
    Label(String, String),
}

impl Project {
    /// `source` read, or why it is no known form.
    pub fn source(&self) -> Result<Source, String> {
        let mut entries = self.source.iter();
        let refused = || {
            "`source` is neither `{ linear = \"PROJECT-ID\" }` nor `{ label = \"k=v\" }`".to_owned()
        };
        let (Some((form, value)), None) = (entries.next(), entries.next()) else {
            return Err(refused());
        };
        match form.as_str() {
            "linear" if !value.trim().is_empty() => Ok(Source::Linear(value.clone())),
            "label" => {
                let (key, value) = crate::filters::parse_label(value)
                    .map_err(|why| format!("`source.label`: {why}"))?;
                Ok(Source::Label(key, value))
            }
            _ => Err(refused()),
        }
    }

    /// `wake_at`, or its default.
    pub fn wake_at(&self) -> jiff::civil::Time {
        self.wake_at.unwrap_or(jiff::civil::time(9, 0, 0, 0))
    }
}

/// The name of the abbot `abbot`'s project `key`'s journal, and of its daily wake's trigger and
/// workflow. Neither an abbot id nor a project key holds a dot, so no other journal has it.
pub fn journal(abbot: &str, key: &str) -> String {
    format!("abbot-{abbot}.{key}")
}

/// The name of the project's compaction trigger.
pub fn compaction(abbot: &str, key: &str) -> String {
    format!("{}{COMPACT}", journal(abbot, key))
}

const COMPACT: &str = "-compact";

/// The project `trigger`'s tasks belong to, by key: the one whose Linear project its filter names,
/// or whose label it sets. None for no match or more than one.
fn of_trigger<'a>(projects: &'a BTreeMap<String, Project>, trigger: &Trigger) -> Vec<&'a str> {
    let filtered = match trigger.source.as_str() {
        "linear.project" => trigger.project.as_deref(),
        "linear" => trigger
            .filter
            .as_ref()
            .and_then(|filter| filter.get("project")?.one()),
        _ => None,
    };
    let labels = trigger.labels.as_ref();
    projects
        .iter()
        .filter(|(_, project)| match project.source() {
            Ok(Source::Linear(id)) => filtered == Some(id.as_str()),
            Ok(Source::Label(key, value)) => {
                labels.and_then(|labels| labels.get(&key)) == Some(&value)
            }
            Err(_) => false,
        })
        .map(|(key, _)| key.as_str())
        .collect()
}

/// Labels each trigger of an abbot with projects `project=<key>` when one project matches it, and
/// gives each project its daily wake and compaction triggers. Runs before `tag` labels the abbot.
pub(crate) fn tag(factory: &mut Factory) {
    let ids: Vec<String> = factory.abbots.keys().cloned().collect();
    for id in ids {
        let abbot = factory.abbots[&id].value.clone();
        for name in &abbot.triggers {
            let Some(trigger) = factory.triggers.get_mut(name) else {
                continue;
            };
            if let [key] = of_trigger(&abbot.projects, &trigger.value)[..] {
                let labels = trigger.value.labels.get_or_insert_with(BTreeMap::new);
                labels.entry(LABEL.to_owned()).or_insert(key.to_owned());
            }
        }
        let repo = abbot
            .triggers
            .iter()
            .filter_map(|trigger| factory.triggers.get(trigger)?.value.repo.clone())
            .next();
        let file = factory.abbots[&id].file.clone();
        let compact_at = abbot.compact_at.unwrap_or(jiff::civil::time(5, 0, 0, 0));
        let mut added = Vec::new();
        for (key, project) in &abbot.projects {
            let wake = journal(&id, key);
            let compact = compaction(&id, key);
            let schedules = [
                (
                    &wake,
                    &wake,
                    project.wake_at(),
                    "Start the project's next issue.",
                ),
                (
                    &compact,
                    &super::compaction(&id),
                    compact_at,
                    "Compact the project's journal into a new digest.",
                ),
            ];
            for (name, workflow, at, prompt) in schedules {
                let mut trigger = toml::Table::new();
                trigger.insert("source".into(), "schedule".into());
                trigger.insert("workflow".into(), workflow.clone().into());
                trigger.insert("at".into(), at.strftime("%H:%M").to_string().into());
                trigger.insert("key".into(), name.clone().into());
                trigger.insert("prompt".into(), prompt.into());
                let labels = toml::Table::from_iter([(LABEL.to_owned(), key.clone().into())]);
                trigger.insert("labels".into(), labels.into());
                if let Some(repo) = &repo {
                    trigger.insert("repo".into(), repo.clone().into());
                }
                let trigger: Trigger = toml::Value::Table(trigger)
                    .try_into()
                    .expect("a project's trigger parses");
                factory.triggers.insert(
                    name.clone(),
                    Loaded {
                        file: file.clone(),
                        value: trigger,
                        lines: Lines::default(),
                    },
                );
                added.push(name.clone());
            }
            let mut workflow: Workflow =
                toml::from_str(WAKE_WORKFLOW).expect("the daily wake's workflow parses");
            workflow.steps[0].agent = Some(abbot.agent.clone());
            factory.workflows.insert(
                wake,
                Loaded {
                    file: file.clone(),
                    value: workflow,
                    lines: Lines::default(),
                },
            );
        }
        let triggers = &mut factory.abbots.get_mut(&id).expect("listed").value.triggers;
        for name in added {
            if !triggers.contains(&name) {
                triggers.push(name);
            }
        }
    }
}

const WAKE_WORKFLOW: &str = r#"
start = "plan"
band = "today"

[[steps]]
id = "plan"
decides = "model"
prompt = """Run this project's day. Read its plan document with journal_get plan: a JSON object \
{"issues": [{"id": "ENG-7", "title": "...", "waits": "what it waits on, or null", "done": false}]}, \
in the order they should run. Mark the issues that are done since the last plan. Start the first \
issue that is not done and waits on nothing open, as one worker with priory add and one of your \
workflows: one issue only. Write the plan back with journal_put plan, and append what you started \
and why with journal_append. End with started, none when no issue is ready, or failed."""
effect = "reversible"
next = { started = "done", none = "done", failed = "stop" }
"#;

/// Whether `trigger` is one of the abbot `id`'s project built-ins, which start no triage.
pub fn built_in(abbot: &crate::abbots::Abbot, id: &str, trigger: &str) -> bool {
    abbot
        .projects
        .keys()
        .any(|key| trigger == journal(id, key) || trigger == compaction(id, key))
}

/// The problems of the abbot `abbot`'s projects.
pub(crate) fn check(
    factory: &Factory,
    abbot: &Loaded<crate::abbots::Abbot>,
    problems: &mut Vec<Problem>,
) {
    let at = abbot.lines.field("projects");
    let cap = abbot.value.caps.workers;
    for (key, project) in &abbot.value.projects {
        let mut refuse = |why: String| {
            problems.push(problem(abbot, at, format!("project `{key}`: {why}")));
        };
        let form = key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !form || key.is_empty() || key.starts_with('-') {
            refuse("the key is not lowercase letters, digits and hyphens".to_owned());
        } else if key.ends_with(COMPACT) {
            refuse(format!(
                "the key ends with `{COMPACT}`, which Priory keeps for projects' compactions"
            ));
        }
        match project.source() {
            Err(why) => refuse(why),
            Ok(Source::Label(label, _)) if [LABEL, super::LABEL].contains(&label.as_str()) => {
                refuse(format!(
                    "`source.label` uses the key `{label}`, which Priory sets itself"
                ))
            }
            Ok(_) => {}
        }
        match (project.workers, cap) {
            (Some(0), _) => refuse("`workers` is 0: give at least 1, or leave it out".to_owned()),
            (Some(workers), Some(cap)) if workers > cap => refuse(format!(
                "`workers` is {workers}, above the abbot's `caps.workers` of {cap}"
            )),
            _ => {}
        }
    }
    for name in &abbot.value.triggers {
        let Some(trigger) = factory.triggers.get(name) else {
            continue;
        };
        let matched = of_trigger(&abbot.value.projects, &trigger.value);
        if matched.len() > 1 {
            let message = format!(
                "the trigger `{name}` matches the projects {}: give each project its own trigger",
                matched.join(", ")
            );
            problems.push(problem(abbot, at, message));
        }
        let label = trigger
            .value
            .labels
            .as_ref()
            .and_then(|labels| labels.get(LABEL));
        if let Some(label) = label.filter(|label| !abbot.value.projects.contains_key(*label)) {
            let message = format!(
                "the trigger `{name}` sets the label `{LABEL}={label}`, which names none of the abbot's projects"
            );
            problems.push(problem(abbot, at, message));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trigger_on_a_projects_linear_project_is_labelled_and_each_project_gets_its_schedules() {
        let dir = std::env::temp_dir().join(format!("priory-projects-{}", std::process::id()));
        let wake = "start = \"triage\"\n\n[[steps]]\nid = \"triage\"\ndecides = \"model\"\nagent = \"triager\"\nprompt = \"Sort it.\"\neffect = \"read\"\nnext = { ignore = \"done\", note = \"done\", act = \"done\", ask = \"done\" }\n";
        let abbot = "name = \"Chief\"\nagent = \"chief\"\nlane = \"me/chief\"\ntriggers = [\"admin-issues\", \"other\"]\n".to_owned()
            + "\n[projects.admin]\nname = \"Admin\"\nsource = { linear = \"admin-1a2b\" }\ngoal = \"Ship it.\"\nwake_at = \"08:30\"\n";
        for (path, content) in [
            ("factory.toml", "name = \"demo\"\n".to_owned()),
            ("workflows/wake.toml", wake.to_owned()),
            (
                "triggers/admin-issues.toml",
                "source = \"linear.project\"\nproject = \"admin-1a2b\"\nworkflow = \"wake\"\n"
                    .to_owned(),
            ),
            (
                "triggers/other.toml",
                "source = \"linear.project\"\nproject = \"other-9z\"\nworkflow = \"wake\"\n"
                    .to_owned(),
            ),
            ("abbots/chief.toml", abbot),
        ] {
            std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
            std::fs::write(dir.join(path), content).unwrap();
        }
        let (factory, _) = crate::factory::load(&dir);
        let _ = std::fs::remove_dir_all(&dir);

        let label = |trigger: &str| {
            let labels = factory.triggers[trigger]
                .value
                .labels
                .clone()
                .unwrap_or_default();
            labels.get(LABEL).cloned()
        };
        assert_eq!(label("admin-issues").as_deref(), Some("admin"));
        assert_eq!(label("other"), None);
        let daily = &factory.triggers["abbot-chief.admin"].value;
        assert_eq!(
            (daily.workflow.as_str(), daily.at.map(|at| at.to_string())),
            ("abbot-chief.admin", Some("08:30:00".to_owned()))
        );
        assert_eq!(label("abbot-chief.admin").as_deref(), Some("admin"));
        assert_eq!(label("abbot-chief.admin-compact").as_deref(), Some("admin"));
        let owned = &factory.abbots["chief"].value.triggers;
        assert!(owned.contains(&"abbot-chief.admin".to_owned()), "{owned:?}");
    }
}
