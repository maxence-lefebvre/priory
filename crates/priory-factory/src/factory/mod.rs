//! The factory folder: its schema, one module per topic of its files, and its loader.

use crate::lanes::Lanes;
use crate::lines::Lines;
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

mod accounts;
mod agents;
mod asks;
mod caps;
mod counts;
mod load;
mod lookup;
mod moves;
mod queue;
mod repos;
mod runners;
mod scorers;
mod serve;
mod settings;
mod triggers;
mod views;
mod workflows;

pub use accounts::*;
pub use agents::*;
pub use asks::*;
pub use caps::*;
pub use counts::*;
pub use load::*;
pub use moves::*;
pub use queue::*;
pub use repos::*;
pub use runners::*;
pub use scorers::*;
pub use serve::*;
pub use settings::*;
pub use triggers::*;
pub use views::*;
pub use workflows::*;

#[derive(Debug)]
pub struct Problem {
    pub file: PathBuf,
    pub at: Option<String>,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.at {
            Some(at) => write!(f, "{}:{at}: {}", self.file.display(), self.message),
            None => write!(f, "{}: {}", self.file.display(), self.message),
        }
    }
}

#[derive(Clone)]
pub struct Loaded<T> {
    pub file: PathBuf,
    pub value: T,
    pub lines: Lines,
}

#[derive(Default)]
pub struct Factory {
    /// The folder the factory was loaded from.
    pub dir: PathBuf,
    pub name: String,
    pub agents: BTreeMap<String, Loaded<Agent>>,
    pub triggers: BTreeMap<String, Loaded<Trigger>>,
    pub workflows: BTreeMap<String, Loaded<Workflow>>,
    pub runners: BTreeMap<String, Loaded<Runner>>,
    pub views: BTreeMap<String, Loaded<View>>,
    pub scorers: BTreeMap<String, Loaded<Scorer>>,
    /// `benchmarks/<name>.toml`: each benchmark, by its file's name.
    pub benchmarks: BTreeMap<String, Loaded<Benchmark>>,
    /// `prices.toml`: each model's price.
    pub prices: BTreeMap<String, Price>,
    pub lanes: Option<Loaded<Lanes>>,
    /// `keep-busy.toml`: the pools the picker takes items from while the factory has headroom.
    pub keep_busy: Option<Loaded<crate::keep_busy::KeepBusy>>,
    pub settings: Option<Loaded<Settings>>,
    /// The text of the file `writing` names, as it is on disk.
    pub writing: Option<String>,
    /// `skills/<name>/`: each skill every Claude Code run gets, by its folder's name.
    pub skills: BTreeMap<String, Loaded<Skill>>,
    /// The text of `instructions.md`, which goes before every agent's own prompt.
    pub instructions: Option<String>,
    /// `memories/<name>.md`: each fact every run gets in its index, by the file's name.
    pub memories: BTreeMap<String, Loaded<Memory>>,
    /// `abbots/<name>.toml`: each abbot, by its file's name.
    pub abbots: BTreeMap<String, Loaded<crate::abbots::Abbot>>,
    /// `counts/<slug>.toml`: each standalone runbook's count script, by the runbook's slug.
    pub counts: BTreeMap<String, Loaded<Count>>,
}

/// A memory: `memories/<name>.md`, one fact with a description that tells an agent when to read it.
#[derive(Debug)]
pub struct Memory {
    pub description: String,
    /// The globs whose files bring the memory into a run's context when it reads or edits one.
    pub paths: Vec<String>,
    /// The approval step the memory is a lesson for, as `<workflow>/<step>`: a pre-review reads it
    /// before that step asks a person.
    pub step: Option<String>,
    /// The file as it is on disk.
    pub bytes: Vec<u8>,
}

impl Memory {
    /// The fact: the file's text after its frontmatter.
    pub fn text(&self) -> String {
        body(&String::from_utf8_lossy(&self.bytes))
    }
}

/// The frontmatter of `memories/<name>.md`: one fact every run gets in its index. Priory reads
/// these keys and ignores any other.
#[derive(Deserialize, JsonSchema)]
#[schemars(title = "memory")]
pub struct MemoryFrontmatter {
    /// The memory's name, the same as its file's, in lowercase letters, digits and hyphens.
    #[schemars(required, regex(pattern = r"^[a-z0-9][a-z0-9-]*$"))]
    pub name: Option<String>,
    /// When an agent should read the memory. The index shows it on one line.
    #[schemars(required, length(min = 1))]
    pub description: Option<String>,
    /// Globs relative to the repository root, such as `src/**/*.rs`: a run that reads, edits or
    /// creates a matching file gets the memory's file in its context, once per run.
    pub paths: Option<crate::paths::Globs>,
    /// The approval step the memory is a lesson for, as `<workflow>/<step>`: a human step with
    /// `approves`. The factory's pre-review reads its lessons before that step asks a person.
    pub step: Option<String>,
}

/// The size past which `priory check` refuses a memory, so the index stays one look.
pub const MEMORY_LIMIT: usize = 4096;

/// The folder each run's memory index names when `priory check` counts it, as Priory home holds it.
pub const MEMORY_FOLDER: &str = "$PRIORY_HOME/kit/<hash>/memories";

/// The folder a Codex run's skill index names when `priory check` counts it, as Priory home holds it.
pub const SKILL_FOLDER: &str = "$PRIORY_HOME/kit/<hash>/plugin/skills";

/// A skill: `skills/<name>/SKILL.md` and the files beside it.
#[derive(Debug)]
pub struct Skill {
    pub description: String,
    /// The globs whose files bring `SKILL.md` into a run's context when it reads or edits one.
    pub paths: Vec<String>,
    /// Every file of the skill's folder, by its path inside the folder, as bytes.
    pub files: BTreeMap<PathBuf, Vec<u8>>,
}

/// The fields of a `SKILL.md` frontmatter that Priory reads. The harness reads the others.
#[derive(Deserialize)]
struct SkillFrontmatter {
    name: Option<String>,
    description: Option<String>,
    paths: Option<crate::paths::Globs>,
}

/// The file whose text goes before every agent's own prompt.
pub const INSTRUCTIONS: &str = "instructions.md";

/// The index file a memories folder may hold, as Claude Code's own memory folders do, which is
/// never loaded as a memory.
pub const MEMORY_INDEX: &str = "MEMORY.md";

/// The size past which `priory check` refuses a Codex agent's instructions and prompt, which reach
/// Codex on its command line, under tmux's 16 KiB limit with Priory's hooks and tools.
pub const CODEX_PROMPT_LIMIT: usize = 8192;

/// The index of `memories`, whose files are in `folder`, or nothing without any.
pub fn memory_index<'a>(
    folder: &str,
    memories: impl IntoIterator<Item = (&'a str, &'a Memory)>,
) -> String {
    let mut memories = memories.into_iter().peekable();
    if memories.peek().is_none() {
        return String::new();
    }
    let mut index = format!(
        "# Memories\n\nThe factory's memories are in {folder}, one fact per file. Read a memory's \
         file when its description fits your task. Never edit these files: save a fact with the \
         remember tool, and remove a wrong one with forget.\n"
    );
    for (name, memory) in memories {
        let description = memory.description.split_whitespace();
        index.push_str(&format!(
            "\n- {name}.md: {}",
            description.collect::<Vec<_>>().join(" ")
        ));
    }
    index
}

/// The index of `skills`, whose folders are in `folder`, or nothing without any.
pub fn skill_index<'a>(
    folder: &str,
    skills: impl IntoIterator<Item = (&'a str, &'a Skill)>,
) -> String {
    let mut skills = skills.into_iter().peekable();
    if skills.peek().is_none() {
        return String::new();
    }
    let mut index = format!(
        "# Skills\n\nThe factory's skills are in {folder}, one folder per skill. Read a skill's \
         SKILL.md when its description fits your task, and follow it. Never edit these files.\n"
    );
    for (name, skill) in skills {
        let description = skill.description.split_whitespace();
        index.push_str(&format!(
            "\n- {name}/SKILL.md: {}",
            description.collect::<Vec<_>>().join(" ")
        ));
    }
    index
}

/// `instructions`, then the memory `index`, apart by a blank line, either left out when empty.
pub fn join_instructions(instructions: &str, index: &str) -> String {
    [instructions, index]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The factory folder a command reads: `given`, else `PRIORY_FACTORY` when it is set and not
/// empty, else the current folder.
pub fn folder(given: Option<&str>) -> PathBuf {
    named_folder(given).unwrap_or_else(|| PathBuf::from("."))
}

/// As `folder`, for a command that loads no factory when none is named: `given`, else
/// `PRIORY_FACTORY` when it is set and not empty, else none.
pub fn named_folder(given: Option<&str>) -> Option<PathBuf> {
    given.map(PathBuf::from).or_else(|| {
        std::env::var_os("PRIORY_FACTORY")
            .filter(|env| !env.is_empty())
            .map(PathBuf::from)
    })
}
