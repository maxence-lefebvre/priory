//! Reads a factory folder into a `Factory` and the problems it found.

use super::{
    Agent, Benchmark, CONSULT_WORKFLOW, Count, Factory, INSTRUCTIONS, JAM, JAM_WORKFLOW, Kit,
    KitFiles, LEAD_WORKFLOW, Loaded, MEMORY_INDEX, MEMORY_LIMIT, MemoriesRepo, Memory,
    MemoryFrontmatter, Problem, Runner, SWEEP, SWEEP_WORKFLOW, Scorer, Settings, Skill,
    SkillFrontmatter, Trigger, View, Workflow, consult_workflow, lead_workflow,
};
use crate::lanes::Lanes;
use crate::lines::{self, Lines};
use serde::de::DeserializeOwned;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Loads the memories of the memories repository checked out in `dir`, with the problems
/// `priory check` would report for the same files in a factory.
pub fn load_memories_repo(dir: &Path, repo: &MemoriesRepo) -> (KitFiles, Vec<Problem>) {
    let mut files = KitFiles::default();
    let mut problems = Vec::new();
    let mut found = Loader {
        dir,
        problems: &mut problems,
    };
    found.memories(repo.path(), &mut files.memories);
    (files, problems)
}

/// Loads the skills, instructions and memories of the kit checked out in `dir`, as `kit` places
/// them, with the problems `priory check` would report for the same files in a factory.
pub fn load_kit(dir: &Path, kit: &Kit) -> (KitFiles, Vec<Problem>) {
    let mut files = KitFiles::default();
    let mut problems = Vec::new();
    let mut found = Loader {
        dir,
        problems: &mut problems,
    };
    let [(_, skills), (_, instructions), (_, memories)] = kit.paths();
    match fs::read_to_string(dir.join(instructions)) {
        Ok(text) => files.instructions = Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => found.problems.push(Problem {
            file: instructions.into(),
            at: None,
            message: format!("cannot be read: {error}"),
        }),
    }
    found.skills(skills, &mut files.skills);
    found.memories(memories, &mut files.memories);
    (files, problems)
}

pub fn load(dir: &Path) -> (Factory, Vec<Problem>) {
    let mut factory = Factory {
        dir: dir.to_path_buf(),
        ..Factory::default()
    };
    let mut problems = Vec::new();
    let mut found = Loader {
        dir,
        problems: &mut problems,
    };

    let mut settings = BTreeMap::new();
    for file in ["factory.toml", "factory.yaml", "factory.yml"].map(|name| dir.join(name)) {
        if let Some((value, lines)) = file
            .is_file()
            .then(|| found.parse::<Settings>(&file))
            .flatten()
        {
            found.define(&mut settings, "factory".into(), &file, value, lines);
        }
    }
    if let Some(settings) = settings.get("factory") {
        factory.name.clone_from(&settings.value.name);
    }
    if !dir.is_dir() {
        found.problems.push(Problem {
            file: dir.to_path_buf(),
            at: None,
            message: "missing: no such folder".into(),
        });
    } else if settings.is_empty() && found.problems.is_empty() {
        found.problems.push(Problem {
            file: PathBuf::from("factory.toml"),
            at: None,
            message: "missing: a factory needs factory.toml or factory.yaml".into(),
        });
    }

    let mut lanes = BTreeMap::new();
    for file in ["lanes.toml", "lanes.yaml", "lanes.yml"].map(|name| dir.join(name)) {
        if let Some((value, lines)) = file
            .is_file()
            .then(|| found.parse::<Lanes>(&file))
            .flatten()
        {
            found.define(&mut lanes, "lanes".into(), &file, value, lines);
        }
    }
    factory.lanes = lanes.remove("lanes");

    let mut keep_busy = BTreeMap::new();
    for file in ["keep-busy.toml", "keep-busy.yaml", "keep-busy.yml"].map(|name| dir.join(name)) {
        if let Some((value, lines)) = file
            .is_file()
            .then(|| found.parse::<crate::keep_busy::KeepBusy>(&file))
            .flatten()
        {
            found.define(&mut keep_busy, "keep-busy".into(), &file, value, lines);
        }
    }
    factory.keep_busy = keep_busy.remove("keep-busy");

    factory.settings = settings.remove("factory");
    if let Some(settings) = &factory.settings
        && let Some(name) = &settings.value.writing
    {
        match fs::read_to_string(dir.join(name)) {
            Ok(text) => factory.writing = Some(text),
            Err(error) => found.problems.push(Problem {
                file: settings.file.clone(),
                at: settings.lines.field("writing").map(|line| line.to_string()),
                message: format!("`writing` names {name}, which {}", unreadable(&error)),
            }),
        }
    }
    match fs::read_to_string(dir.join(INSTRUCTIONS)) {
        Ok(text) => factory.instructions = Some(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => found.problems.push(Problem {
            file: INSTRUCTIONS.into(),
            at: None,
            message: format!("cannot be read: {error}"),
        }),
    }
    found.skills("skills", &mut factory.skills);
    found.memories("memories", &mut factory.memories);
    for path in found
        .entries("agents")
        .into_iter()
        .filter(|path| path.is_dir())
    {
        let file = path.join("agent.md");
        let Some(source) = found.read(&file) else {
            continue;
        };
        if let Some((mut value, lines)) = found.parse_source::<Agent>(&file, &source) {
            value.body = body(&source);
            found.define(&mut factory.agents, file_name(&path), &file, value, lines);
        }
    }
    for file in found.config_files("triggers") {
        if let Some((value, lines)) = found.parse::<Trigger>(&file) {
            found.define(&mut factory.triggers, stem(&file), &file, value, lines);
        }
    }
    for file in found.config_files("workflows") {
        if let Some((value, lines)) = found.parse::<Workflow>(&file) {
            found.define(&mut factory.workflows, stem(&file), &file, value, lines);
        }
    }
    for file in found.config_files("views") {
        if let Some((value, lines)) = found.parse::<View>(&file) {
            found.define(&mut factory.views, stem(&file), &file, value, lines);
        }
    }
    // A judge's labeled cases sit beside it as `<name>.eval.toml`, and are no scorer.
    let scorers = found.config_files("scorers").into_iter().filter(|file| {
        !file
            .file_stem()
            .is_some_and(|stem| stem.to_string_lossy().ends_with(".eval"))
    });
    for file in scorers.collect::<Vec<_>>() {
        if let Some((value, lines)) = found.parse::<Scorer>(&file) {
            found.define(&mut factory.scorers, stem(&file), &file, value, lines);
        }
    }
    for file in found.config_files("benchmarks") {
        if let Some((value, lines)) = found.parse::<Benchmark>(&file) {
            found.define(&mut factory.benchmarks, stem(&file), &file, value, lines);
        }
    }
    for file in found.config_files("abbots") {
        if let Some((value, lines)) = found.parse::<crate::abbots::Abbot>(&file) {
            found.define(&mut factory.abbots, stem(&file), &file, value, lines);
        }
    }
    crate::abbots::tag(&mut factory, found.problems);
    for file in found.config_files("counts") {
        if let Some((value, lines)) = found.parse::<Count>(&file) {
            found.define(&mut factory.counts, stem(&file), &file, value, lines);
        }
    }
    for file in found.config_files("runners") {
        if let Some((value, lines)) = found.parse::<Runner>(&file) {
            found.define(&mut factory.runners, stem(&file), &file, value, lines);
        }
    }
    if let Some(agent) = factory.sweep().agent.clone()
        && factory.agents.contains_key(&agent)
        && !factory.workflows.contains_key(SWEEP)
    {
        let mut workflow: Workflow =
            toml::from_str(SWEEP_WORKFLOW).expect("the sweep workflow parses");
        workflow.steps[0].agent = Some(agent);
        let file = factory.settings.as_ref().map_or_else(
            || PathBuf::from("factory.toml"),
            |settings| settings.file.clone(),
        );
        let lines = Lines::default();
        factory.workflows.insert(
            SWEEP.to_owned(),
            Loaded {
                file,
                value: workflow,
                lines,
            },
        );
    }
    if let Some(agent) = factory.jam_agent().map(str::to_owned)
        && factory.agents.contains_key(&agent)
        && !factory.workflows.contains_key(JAM)
    {
        let mut workflow: Workflow = toml::from_str(JAM_WORKFLOW).expect("the jam workflow parses");
        workflow.steps[0].agent = Some(agent);
        let file = factory.settings.as_ref().map_or_else(
            || PathBuf::from("factory.toml"),
            |settings| settings.file.clone(),
        );
        let lines = Lines::default();
        factory.workflows.insert(
            JAM.to_owned(),
            Loaded {
                file,
                value: workflow,
                lines,
            },
        );
    }
    let leads: BTreeSet<(String, PathBuf)> = factory
        .triggers
        .values()
        .filter_map(|trigger| Some((trigger.value.lead.clone()?, trigger.file.clone())))
        .filter(|(lead, _)| factory.agents.contains_key(lead))
        .collect();
    for (lead, file) in leads {
        let mut workflow: Workflow =
            toml::from_str(LEAD_WORKFLOW).expect("the lead workflow parses");
        workflow.steps[0].agent = Some(lead.clone());
        factory
            .workflows
            .entry(lead_workflow(&lead))
            .or_insert(Loaded {
                file,
                value: workflow,
                lines: Lines::default(),
            });
    }
    let investigators: Vec<(String, PathBuf)> = factory
        .agents
        .iter()
        .filter(|(_, agent)| agent.value.investigator)
        .map(|(name, agent)| (name.clone(), agent.file.clone()))
        .collect();
    for (investigator, file) in investigators {
        let mut workflow: Workflow =
            toml::from_str(CONSULT_WORKFLOW).expect("the consult workflow parses");
        workflow.steps[0].agent = Some(investigator.clone());
        factory
            .workflows
            .entry(consult_workflow(&investigator))
            .or_insert(Loaded {
                file,
                value: workflow,
                lines: Lines::default(),
            });
    }
    if let Some(file) = ["prices.toml", "prices.yaml", "prices.yml"]
        .map(|name| dir.join(name))
        .into_iter()
        .find(|file| file.is_file())
        && let Some((prices, _)) = found.parse(&file)
    {
        factory.prices = prices;
    }
    (factory, problems)
}

/// The size past which `priory check` warns that a writing guide crowds every agent's prompt.
pub const WRITING_LIMIT: usize = 4096;

fn unreadable(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "does not exist".to_owned(),
        _ => format!("cannot be read: {error}"),
    }
}

struct Loader<'a> {
    dir: &'a Path,
    problems: &'a mut Vec<Problem>,
}

impl Loader<'_> {
    fn relative(&self, file: &Path) -> PathBuf {
        file.strip_prefix(self.dir).unwrap_or(file).to_path_buf()
    }

    fn define<T>(
        &mut self,
        map: &mut BTreeMap<String, Loaded<T>>,
        name: String,
        file: &Path,
        value: T,
        lines: Lines,
    ) {
        let file = self.relative(file);
        if let Some(existing) = map.get(&name) {
            let message = format!("`{name}` is also defined in {}", existing.file.display());
            self.problems.push(Problem {
                file,
                at: None,
                message,
            });
            return;
        }
        map.insert(name, Loaded { file, value, lines });
    }

    /// Each skill of the folder `folder`, by its own folder's name.
    fn skills(&mut self, folder: &str, skills: &mut BTreeMap<String, Loaded<Skill>>) {
        for path in self
            .entries(folder)
            .into_iter()
            .filter(|path| path.is_dir())
        {
            if let Some((skill, lines)) = self.skill(&path) {
                let file = path.join("SKILL.md");
                self.define(skills, file_name(&path), &file, skill, lines);
            }
        }
    }

    /// Each memory of the folder `folder`, by its file's name without `.md`.
    fn memories(&mut self, folder: &str, memories: &mut BTreeMap<String, Loaded<Memory>>) {
        for path in self.entries(folder).into_iter().filter(|path| {
            // A dotfile such as .gitkeep keeps an empty folder in git, and MEMORY.md is the index
            // that Claude Code's own memory folders hold.
            let name = file_name(path);
            !name.starts_with('.') && name != MEMORY_INDEX
        }) {
            if let Some((memory, lines)) = self.memory(&path) {
                let name = file_name(&path);
                let name = name.trim_end_matches(".md").to_owned();
                self.define(memories, name, &path, memory, lines);
            }
        }
    }

    /// The entries of a factory folder; a missing folder has none.
    fn entries(&mut self, folder: &str) -> Vec<PathBuf> {
        let read = match fs::read_dir(self.dir.join(folder)) {
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => {
                self.problems.push(Problem {
                    file: folder.into(),
                    at: None,
                    message: error.to_string(),
                });
                return Vec::new();
            }
        };
        let mut paths = Vec::new();
        for entry in read {
            match entry {
                Ok(entry) => paths.push(entry.path()),
                Err(error) => self.problems.push(Problem {
                    file: folder.into(),
                    at: None,
                    message: error.to_string(),
                }),
            }
        }
        paths.sort();
        paths
    }

    fn config_files(&mut self, folder: &str) -> Vec<PathBuf> {
        self.entries(folder)
            .into_iter()
            .filter(|path| {
                matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("toml" | "yaml" | "yml")
                )
            })
            .collect()
    }

    fn read(&mut self, file: &Path) -> Option<String> {
        match fs::read_to_string(file) {
            Ok(source) => Some(source),
            Err(error) => {
                self.problems.push(Problem {
                    file: self.relative(file),
                    at: None,
                    message: error.to_string(),
                });
                None
            }
        }
    }

    /// The skill in `folder`, once its `SKILL.md` names it after the folder and describes it.
    fn skill(&mut self, folder: &Path) -> Option<(Skill, Lines)> {
        let file = folder.join("SKILL.md");
        let source = self.read(&file)?;
        let (front, lines) = self.parse_source::<SkillFrontmatter>(&file, &source)?;
        let relative = self.relative(&file);
        let problems = &mut *self.problems;
        let mut missing = |message: String| {
            problems.push(Problem {
                file: relative.clone(),
                at: Some("1".into()),
                message,
            });
        };
        let folder_name = file_name(folder);
        match front.name.as_deref().map(str::trim) {
            None | Some("") => missing("a skill's frontmatter needs a `name`".into()),
            Some(name) if name != folder_name => missing(format!(
                "`name` is `{name}`, but the skill's folder is skills/{folder_name}"
            )),
            Some(_) => {}
        }
        let description = match front.description.map(|text| text.trim().to_owned()) {
            Some(text) if !text.is_empty() => text,
            _ => {
                missing("a skill's frontmatter needs a `description`, which tells the agent when to use it".into());
                return None;
            }
        };
        let mut files = BTreeMap::new();
        if let Err(error) = read_tree(folder, Path::new(""), &mut files) {
            self.problems.push(Problem {
                file: self.relative(folder),
                at: None,
                message: format!("cannot be read: {error}"),
            });
            return None;
        }
        let paths = self.globs(&relative, front.paths, &lines);
        Some((
            Skill {
                description,
                paths,
                files,
            },
            lines,
        ))
    }

    /// The memory in `file`, once it is a `<name>.md` file under the limit whose frontmatter names
    /// it after the file and describes it.
    fn memory(&mut self, file: &Path) -> Option<(Memory, Lines)> {
        let relative = self.relative(file);
        let stem = file_name(file)
            .strip_suffix(".md")
            .filter(|_| file.is_file())
            .map(str::to_owned);
        let Some(stem) = stem else {
            self.problems.push(Problem {
                file: relative,
                at: None,
                message: "memories/ holds only <name>.md files, one memory each".into(),
            });
            return None;
        };
        let at = |line: Option<usize>| Some(line.unwrap_or(1).to_string());
        let named = stem.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && stem
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !named {
            self.problems.push(Problem {
                file: relative,
                at: at(None),
                message:
                    "a memory's file is named <name>.md, with lowercase letters, digits and hyphens"
                        .into(),
            });
            return None;
        }
        let source = self.read(file)?;
        if source.len() > MEMORY_LIMIT {
            self.problems.push(Problem {
                file: relative,
                at: at(None),
                message: format!(
                    "a memory holds one fact in at most {MEMORY_LIMIT} bytes: this file is {} bytes",
                    source.len()
                ),
            });
            return None;
        }
        let (front, lines) = self.parse_source::<MemoryFrontmatter>(file, &source)?;
        let mut problem = |line: Option<usize>, message: String| {
            self.problems.push(Problem {
                file: relative.clone(),
                at: at(line),
                message,
            });
        };
        match front.name.as_deref().map(str::trim) {
            None | Some("") => problem(None, "a memory's frontmatter needs a `name`".into()),
            Some(name) if name != stem => problem(
                lines.field("name"),
                format!("`name` is `{name}`, but the memory's file is memories/{stem}.md"),
            ),
            Some(_) => {}
        }
        let description = match front.description.map(|text| text.trim().to_owned()) {
            Some(text) if !text.is_empty() => text,
            _ => {
                problem(
                    None,
                    "a memory's frontmatter needs a `description`, which tells the agent when to read it".into(),
                );
                return None;
            }
        };
        let paths = self.globs(&relative, front.paths, &lines);
        let memory = Memory {
            description,
            paths,
            step: front.step.map(|step| step.trim().to_owned()),
            bytes: source.into_bytes(),
        };
        Some((memory, lines))
    }

    /// The globs of a frontmatter's `paths`, each one the hook cannot match reported on its line.
    fn globs(
        &mut self,
        file: &Path,
        globs: Option<crate::paths::Globs>,
        lines: &Lines,
    ) -> Vec<String> {
        let globs = globs.map(crate::paths::Globs::into_vec).unwrap_or_default();
        for glob in &globs {
            if let Some(message) = crate::paths::problem(glob) {
                self.problems.push(Problem {
                    file: file.to_path_buf(),
                    at: Some(lines.field("paths").unwrap_or(1).to_string()),
                    message,
                });
            }
        }
        globs
    }

    fn parse<T: DeserializeOwned>(&mut self, file: &Path) -> Option<(T, Lines)> {
        let source = self.read(file)?;
        self.parse_source(file, &source)
    }

    fn parse_source<T: DeserializeOwned>(
        &mut self,
        file: &Path,
        source: &str,
    ) -> Option<(T, Lines)> {
        let relative = self.relative(file);
        let parsed = match file.extension().and_then(|ext| ext.to_str()) {
            Some("md") => frontmatter(source),
            Some("toml") => Ok(Document {
                format: Format::Toml,
                text: source,
                first_line: 1,
            }),
            _ => Ok(Document {
                format: Format::Yaml,
                text: source,
                first_line: 1,
            }),
        }
        .and_then(|document| {
            let value = document.deserialize()?;
            Ok((value, document.lines()))
        });
        match parsed {
            Ok(parsed) => Some(parsed),
            Err((at, message)) => {
                self.problems.push(Problem {
                    file: relative,
                    at,
                    message,
                });
                None
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Format {
    Toml,
    Yaml,
}

#[derive(Clone, Copy)]
struct Document<'a> {
    format: Format,
    text: &'a str,
    first_line: usize,
}

type ParseError = (Option<String>, String);

impl Document<'_> {
    fn lines(self) -> Lines {
        match self.format {
            Format::Toml => lines::toml(self.text, self.first_line),
            Format::Yaml => lines::yaml(self.text, self.first_line),
        }
        .unwrap_or_default()
    }

    fn deserialize<T: DeserializeOwned>(self) -> Result<T, ParseError> {
        let offset = self.first_line - 1;
        match self.format {
            Format::Toml => toml::from_str(self.text).map_err(|error| {
                let at = error.span().map(|span| {
                    let (line, column) = line_column(self.text, span.start);
                    format!("{}:{column}", line + offset)
                });
                (at, error.message().trim().to_string())
            }),
            Format::Yaml => serde_saphyr::from_str(self.text).map_err(|error| {
                let at = error.location().map(|location| {
                    format!(
                        "{}:{}",
                        location.line() as usize + offset,
                        location.column()
                    )
                });
                let message = error.without_snippet().to_string();
                // saphyr always suffixes its plain message with the location we already print.
                let message = message
                    .rsplit_once(" at line ")
                    .map_or(message.as_str(), |(text, _)| text);
                (at, message.to_string())
            }),
        }
    }
}

fn frontmatter(source: &str) -> Result<Document<'_>, ParseError> {
    let (first, body) = source.split_once('\n').unwrap_or((source, ""));
    let (format, fence) = match first.trim_end() {
        "+++" => (Format::Toml, "+++"),
        "---" => (Format::Yaml, "---"),
        _ => {
            return Err((
                Some("1:1".into()),
                "expected frontmatter fenced by +++ (TOML) or --- (YAML)".into(),
            ));
        }
    };
    let mut end = 0;
    for line in body.split_inclusive('\n') {
        if line.trim_end() == fence {
            return Ok(Document {
                format,
                text: &body[..end],
                first_line: 2,
            });
        }
        end += line.len();
    }
    Err((
        Some("1:1".into()),
        format!("frontmatter is not closed by {fence}"),
    ))
}

/// The text after a frontmatter that `frontmatter` accepted.
pub(super) fn body(source: &str) -> String {
    let (fence, rest) = source.split_once('\n').unwrap_or((source, ""));
    rest.split_inclusive('\n')
        .skip_while(|line| line.trim_end() != fence.trim_end())
        .skip(1)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(crate) fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(0, |last| last.chars().count())
        + 1;
    (line, column)
}

/// Reads every file under `root/inside` into `files`, by its path under `root`. A linked folder is
/// skipped, so a link cycle cannot loop.
fn read_tree(root: &Path, inside: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) -> io::Result<()> {
    for entry in fs::read_dir(root.join(inside))? {
        let entry = entry?;
        let path = inside.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            read_tree(root, &path, files)?;
        } else if kind.is_file() || (kind.is_symlink() && root.join(&path).is_file()) {
            files.insert(path.clone(), fs::read(root.join(&path))?);
        }
    }
    Ok(())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}
