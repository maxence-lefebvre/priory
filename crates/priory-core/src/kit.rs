//! The factory's skills, instructions and memories, and those of its kit repository and memories
//! repository, as each run gets them (R11.1).

use priory_factory::factory::{self, Factory, KitFiles, Memory, Skill};
use priory_factory::paths::Scoped;
use priory_runtime::runtime;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

type Error = Box<dyn std::error::Error>;

/// A hex digest of `parts`, each prefixed with its length so no two lists of parts hash alike.
fn digest<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part);
    }
    hasher.finalize()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// A commit of the kit or the memories repository, checked out under Priory home and loaded.
pub(crate) struct Fetched {
    pub(crate) commit: String,
    files: KitFiles,
    /// Each memory file its memories folder held in the commit's history, by name, once per text,
    /// with the Unix time of the newest commit that wrote it.
    history: BTreeMap<String, Vec<(Vec<u8>, i64)>>,
}

impl Fetched {
    /// Whether the memories folder holds `bytes` as the file of memory `name` now, or a commit at
    /// or after the Unix time `since` wrote it there.
    pub(crate) fn held(&self, name: &str, bytes: &[u8], since: i64) -> bool {
        self.files
            .memories
            .get(name)
            .is_some_and(|memory| memory.value.bytes == bytes)
            || self.history.get(name).is_some_and(|versions| {
                versions
                    .iter()
                    .any(|(version, time)| version == bytes && *time >= since)
            })
    }
}

/// The commits runs get now: the kit's and the memories repository's, each when the runner has one.
#[derive(Clone, Copy, Default)]
pub(crate) struct Current<'a> {
    pub(crate) kit: Option<&'a Fetched>,
    pub(crate) memories: Option<&'a Fetched>,
}

/// What a run gets: the kit's skills, instructions and memories, then the memories repository's
/// memories, then the factory's own, a later one winning on a name two hold, then the memory
/// candidates the run sees, in order. The skills are those its list names, or every one.
pub(crate) struct Sources<'a> {
    skills: BTreeMap<&'a str, &'a Skill>,
    /// The skills the agent names that neither the factory nor the kit holds.
    pub(crate) missing: Vec<&'a str>,
    instructions: String,
    memories: BTreeMap<&'a str, &'a Memory>,
    /// The factory's name, which the plugin's manifest shows.
    name: &'a str,
    /// The kit commit, when the runner has one.
    pub(crate) commit: Option<&'a str>,
    /// The memories repository's commit, when the runner has one.
    pub(crate) memories_commit: Option<&'a str>,
}

pub(crate) fn sources<'a>(
    factory: &'a Factory,
    current: Current<'a>,
    candidates: &'a [(String, Option<Memory>)],
    named: Option<&'a [String]>,
) -> Sources<'a> {
    let mut skills = BTreeMap::new();
    let mut memories = BTreeMap::new();
    let mut instructions = "";
    if let Some(kit) = current.kit {
        skills.extend(kit.files.skills.iter().map(|(n, s)| (n.as_str(), &s.value)));
        instructions = kit.files.instructions.as_deref().unwrap_or("").trim();
    }
    for fetched in [current.kit, current.memories].into_iter().flatten() {
        memories.extend(
            fetched
                .files
                .memories
                .iter()
                .map(|(n, m)| (n.as_str(), &m.value)),
        );
    }
    skills.extend(factory.skills.iter().map(|(n, s)| (n.as_str(), &s.value)));
    let mut missing = Vec::new();
    if let Some(named) = named {
        skills.retain(|name, _| named.iter().any(|skill| skill == name));
        missing.extend(
            named
                .iter()
                .map(String::as_str)
                .filter(|name| !skills.contains_key(name)),
        );
    }
    memories.extend(factory.memories.iter().map(|(n, m)| (n.as_str(), &m.value)));
    for (name, memory) in candidates {
        match memory {
            Some(memory) => memories.insert(name.as_str(), memory),
            None => memories.remove(name.as_str()),
        };
    }
    Sources {
        skills,
        missing,
        instructions: factory::join_instructions(instructions, factory.instructions()),
        memories,
        name: &factory.name,
        commit: current.kit.map(|kit| kit.commit.as_str()),
        memories_commit: current.memories.map(|memories| memories.commit.as_str()),
    }
}

impl Sources<'_> {
    /// The memory `name` a run gets, if any.
    pub(crate) fn memory(&self, name: &str) -> Option<&Memory> {
        self.memories.get(name).copied()
    }

    /// The lessons kept for the approval step `scope`, `<workflow>/<step>`: each as its name and
    /// its text on one line, in name order.
    pub(crate) fn lessons(&self, scope: &str) -> Vec<String> {
        self.memories
            .iter()
            .filter(|(_, memory)| memory.step.as_deref() == Some(scope))
            .map(|(name, memory)| {
                let text = memory.text();
                format!(
                    "{name}: {}",
                    text.split_whitespace().collect::<Vec<_>>().join(" ")
                )
            })
            .collect()
    }

    /// The instructions, then the index of the memories in `folder`, as every run gets them.
    pub(crate) fn run_instructions(&self, folder: &str) -> String {
        let index = factory::memory_index(folder, self.memories.iter().map(|(n, m)| (*n, *m)));
        factory::join_instructions(&self.instructions, &index)
    }

    /// The index of the skills, whose folders are in `folder`, as a Codex run gets it.
    pub(crate) fn skill_index(&self, folder: &str) -> String {
        factory::skill_index(folder, self.skills.iter().map(|(n, s)| (*n, *s)))
    }

    /// Each skill's name, then each of its files' paths and bytes, in order.
    fn skill_parts(&self) -> Vec<&[u8]> {
        let mut parts = Vec::new();
        for (name, skill) in &self.skills {
            parts.push(name.as_bytes());
            for (path, bytes) in &skill.files {
                parts.extend([path.as_os_str().as_bytes(), bytes.as_slice()]);
            }
        }
        parts
    }

    /// Each memory's name and bytes, in order.
    fn memory_parts(&self) -> Vec<&[u8]> {
        let mut parts = Vec::new();
        for (name, memory) in &self.memories {
            parts.extend([name.as_bytes(), memory.bytes.as_slice()]);
        }
        parts
    }

    /// A hash of the skills, instructions and memories that a run gets, or none when it gets none
    /// of them.
    pub(crate) fn hash(&self) -> Option<String> {
        let skills = !self.skills.is_empty();
        let memories = !self.memories.is_empty();
        if self.instructions.is_empty() && !skills && !memories {
            return None;
        }
        let mut parts: Vec<&[u8]> = vec![b"instructions", self.instructions.as_bytes()];
        if skills {
            parts.push(b"skills");
            parts.extend(self.skill_parts());
        }
        // Without memories, the hash is the one runs recorded before them.
        if memories {
            parts.push(b"memories");
            parts.extend(self.memory_parts());
        }
        Some(digest(parts))
    }

    /// The folder that holds the memories, `<home>/kit/<hash>/memories`, written once per content,
    /// or none without memories.
    pub(crate) fn memories(&self, home: &Path) -> Result<Option<PathBuf>, String> {
        if self.memories.is_empty() {
            return Ok(None);
        }
        // The tag keeps this folder's hash apart from a plugin folder's.
        let hash = digest([&b"memories"[..]].into_iter().chain(self.memory_parts()));
        let files: Vec<(PathBuf, &[u8])> = self
            .memories
            .iter()
            .map(|(name, memory)| (PathBuf::from(format!("{name}.md")), memory.bytes.as_slice()))
            .collect();
        runtime::write_once(&home.join("kit").join(hash), "memories", &files).map(Some)
    }

    /// The file that lists each skill and memory with `paths`, `<home>/kit/<hash>/paths/paths.json`,
    /// for a run whose skills are in `plugin` and memories in `memories`, or none when none has them.
    pub(crate) fn scoped(
        &self,
        home: &Path,
        plugin: Option<&Path>,
        memories: Option<&Path>,
    ) -> Result<Option<PathBuf>, String> {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let mut scoped = Vec::new();
        if let Some(plugin) = plugin {
            for (name, skill) in self.skills.iter().filter(|(_, s)| !s.paths.is_empty()) {
                let file = plugin.join("skills").join(name).join("SKILL.md");
                scoped.push(Scoped {
                    kind: "skill".into(),
                    name: (*name).to_owned(),
                    file: file.display().to_string(),
                    globs: skill.paths.clone(),
                    text: text(
                        skill
                            .files
                            .get(Path::new("SKILL.md"))
                            .map_or(&[][..], Vec::as_slice),
                    ),
                });
            }
        }
        if let Some(memories) = memories {
            for (name, memory) in self.memories.iter().filter(|(_, m)| !m.paths.is_empty()) {
                scoped.push(Scoped {
                    kind: "memory".into(),
                    name: (*name).to_owned(),
                    file: memories.join(format!("{name}.md")).display().to_string(),
                    globs: memory.paths.clone(),
                    text: text(&memory.bytes),
                });
            }
        }
        if scoped.is_empty() {
            return Ok(None);
        }
        let json = serde_json::to_vec(&scoped).expect("scoped files serialize");
        let hash = digest([&b"paths"[..], &json]);
        let folder = runtime::write_once(
            &home.join("kit").join(hash),
            "paths",
            &[(PathBuf::from("paths.json"), json.as_slice())],
        )?;
        Ok(Some(folder.join("paths.json")))
    }

    /// The files a Claude user folder holds for these sources: `CLAUDE.md` with the instructions,
    /// then each skill's files under `skills/<name>/`.
    pub(crate) fn user_files(&self) -> Vec<(PathBuf, &[u8])> {
        let mut files = Vec::new();
        if !self.instructions.is_empty() {
            files.push((PathBuf::from("CLAUDE.md"), self.instructions.as_bytes()));
        }
        for (name, skill) in &self.skills {
            for (path, bytes) in &skill.files {
                files.push((Path::new("skills").join(name).join(path), bytes.as_slice()));
            }
        }
        files
    }

    /// The plugin folder that holds the skills, `<home>/kit/<hash>/plugin`, written once per
    /// content, or none without skills.
    pub(crate) fn plugin(&self, home: &Path) -> Result<Option<PathBuf>, String> {
        if self.skills.is_empty() {
            return Ok(None);
        }
        let hash = digest(self.skill_parts());
        let manifest = serde_json::json!({
            "name": "priory",
            "description": format!("The skills of the Priory factory {}", self.name),
        })
        .to_string();
        let mut files: Vec<(PathBuf, &[u8])> = vec![(
            PathBuf::from(".claude-plugin/plugin.json"),
            manifest.as_bytes(),
        )];
        for (name, skill) in &self.skills {
            for (path, bytes) in &skill.files {
                files.push((Path::new("skills").join(name).join(path), bytes));
            }
        }
        runtime::plugin(&home.join("kit").join(hash), &files).map(Some)
    }
}

/// A repository a runner fetches: the kit that `[kit]` names, or the memories repository that
/// `[memories]` names.
#[derive(Clone)]
enum Settings {
    Kit(factory::Kit),
    Memories(factory::MemoriesRepo),
}

impl Settings {
    fn repo(&self) -> &str {
        match self {
            Settings::Kit(kit) => &kit.repo,
            Settings::Memories(memories) => &memories.repo,
        }
    }

    fn reference(&self) -> &str {
        match self {
            Settings::Kit(kit) => kit.reference(),
            Settings::Memories(memories) => memories.reference(),
        }
    }

    fn every(&self) -> Duration {
        match self {
            Settings::Kit(kit) => kit.every(),
            Settings::Memories(memories) => memories.every(),
        }
    }

    /// What the daemon's log and the desk call it.
    fn name(&self) -> &'static str {
        match self {
            Settings::Kit(_) => "the kit",
            Settings::Memories(_) => "the memories repository",
        }
    }

    /// The state file's table of its commit and last failure, and that commit's column, which the
    /// runs table shares.
    fn table(&self) -> (&'static str, &'static str) {
        match self {
            Settings::Kit(_) => ("kit", "kit_commit"),
            Settings::Memories(_) => ("memories_repo", "memories_commit"),
        }
    }

    /// The paths of the repository that runs read: the kit's skills folder, instructions file and
    /// memories folder, or the memories repository's memories folder.
    fn paths(&self) -> Vec<&str> {
        match self {
            Settings::Kit(kit) => kit.paths().iter().map(|(_, path)| *path).collect(),
            Settings::Memories(memories) => vec![memories.path()],
        }
    }

    /// The files of the commit checked out in `dir`.
    fn load(&self, dir: &Path) -> (KitFiles, Vec<factory::Problem>) {
        match self {
            Settings::Kit(kit) => factory::load_kit(dir, kit),
            Settings::Memories(memories) => factory::load_memories_repo(dir, memories),
        }
    }

    /// The memories folder inside the repository, without `./` or a trailing `/`.
    fn memories_folder(&self) -> &str {
        let folder = match self {
            Settings::Kit(kit) => kit.paths()[2].1,
            Settings::Memories(memories) => memories.path(),
        };
        folder.trim_start_matches("./").trim_end_matches('/')
    }

    fn place(&self, factory: &Factory, home: &Path) -> std::io::Result<(String, PathBuf)> {
        place(
            self.repo(),
            matches!(self, Settings::Memories(_)),
            factory,
            home,
        )
    }
}

/// How a runner keeps the kit and the memories repository: the commits its runs get, and their
/// next fetches.
pub(crate) struct Fetchers {
    kit: Option<Fetcher>,
    memories: Option<Fetcher>,
}

impl Fetchers {
    /// The fetchers of the factory's `[kit]` and `[memories]`. Without one, it forgets that
    /// repository's earlier banner.
    pub(crate) fn new(db: &Connection, factory: &Factory, home: &Path) -> Result<Fetchers, Error> {
        let settings = factory.settings.as_ref().map(|s| &s.value);
        let kit = settings.and_then(|s| s.kit.clone()).map(Settings::Kit);
        let memories = settings
            .and_then(|s| s.memories.clone())
            .map(Settings::Memories);
        Ok(Fetchers {
            kit: Fetcher::new(db, factory, home, kit, "kit")?,
            memories: Fetcher::new(db, factory, home, memories, "memories_repo")?,
        })
    }

    /// The commits runs get now.
    pub(crate) fn current(&self) -> Current<'_> {
        Current {
            kit: self.kit.as_ref().and_then(Fetcher::current),
            memories: self.memories.as_ref().and_then(Fetcher::current),
        }
    }

    /// Fetches each before any run starts.
    pub(crate) fn start(&mut self, db: &Connection) -> Result<(), Error> {
        for fetcher in [&mut self.kit, &mut self.memories].into_iter().flatten() {
            fetcher.start(db)?;
        }
        Ok(())
    }

    /// Fetches each again every `every`, off the daemon's thread.
    pub(crate) fn tick(&mut self, db: &Connection) -> Result<(), Error> {
        for fetcher in [&mut self.kit, &mut self.memories].into_iter().flatten() {
            fetcher.tick(db)?;
        }
        Ok(())
    }
}

/// How a runner keeps one repository: the commit its runs get, and its next fetch.
struct Fetcher {
    settings: Settings,
    /// The repository as `git fetch` takes it, a relative path made absolute.
    repo: String,
    mirror: PathBuf,
    home: PathBuf,
    current: Option<Arc<Fetched>>,
    tried: Instant,
    fetching: Option<JoinHandle<Result<Fetched, String>>>,
    /// The names of the factory's own skills and memories, which hide the repository's.
    own: Vec<String>,
}

impl Fetcher {
    /// The fetcher of `settings`, or none without them. Without them, it empties `table`, which
    /// forgets any earlier banner.
    fn new(
        db: &Connection,
        factory: &Factory,
        home: &Path,
        settings: Option<Settings>,
        table: &str,
    ) -> Result<Option<Fetcher>, Error> {
        let Some(settings) = settings else {
            db.execute(&format!("DELETE FROM {table}"), [])?;
            return Ok(None);
        };
        let (repo, mirror) = settings.place(factory, home)?;
        let own = factory
            .skills
            .keys()
            .map(|name| format!("skill {name}"))
            .chain(factory.memories.keys().map(|name| format!("memory {name}")))
            .collect();
        Ok(Some(Fetcher {
            settings,
            repo,
            mirror,
            home: home.to_path_buf(),
            current: None,
            tried: priory_runtime::clock::instant(),
            fetching: None,
            own,
        }))
    }

    /// The commit runs get now, if any.
    fn current(&self) -> Option<&Fetched> {
        self.current.as_deref()
    }

    /// Fetches the ref before any run starts. A failed fetch keeps the last good commit, which the
    /// state file holds, and says so on the desk.
    fn start(&mut self, db: &Connection) -> Result<(), Error> {
        self.tried = priory_runtime::clock::instant();
        let fetched = fetch(&self.settings, &self.repo, &self.mirror, &self.home);
        if fetched.is_err() {
            let (table, column) = self.settings.table();
            let last: Option<String> = db
                .query_row(&format!("SELECT {column} FROM {table}"), [], |row| {
                    row.get(0)
                })
                .optional()?
                .flatten();
            if let Some(last) = last {
                match load(&self.settings, &self.mirror, &self.home, last) {
                    Ok(kit) => self.current = Some(Arc::new(kit)),
                    Err(error) => eprintln!(
                        "priory daemon: the last commit of {}: {error}",
                        self.settings.name()
                    ),
                }
            }
        }
        self.record(db, fetched)
    }

    /// Fetches again every `every`, off the daemon's thread, and applies a fetch that finished.
    fn tick(&mut self, db: &Connection) -> Result<(), Error> {
        if self.fetching.as_ref().is_some_and(JoinHandle::is_finished) {
            let fetched = self
                .fetching
                .take()
                .expect("a fetch runs")
                .join()
                .unwrap_or_else(|_| Err(format!("{}'s fetch panicked", self.settings.name())));
            return self.record(db, fetched);
        }
        if self.fetching.is_none()
            && priory_runtime::clock::since(self.tried) >= self.settings.every()
        {
            self.tried = priory_runtime::clock::instant();
            let (settings, repo) = (self.settings.clone(), self.repo.clone());
            let (mirror, home) = (self.mirror.clone(), self.home.clone());
            self.fetching = Some(priory_runtime::clock::spawn(move || {
                fetch(&settings, &repo, &mirror, &home)
            }));
        }
        Ok(())
    }

    /// Applies a fetch: a new commit applies to runs that start after it, and a failure keeps the
    /// commit runs had.
    fn record(&mut self, db: &Connection, fetched: Result<Fetched, String>) -> Result<(), Error> {
        let name = self.settings.name();
        let error = match fetched {
            Ok(kit) => {
                if self
                    .current()
                    .is_none_or(|current| current.commit != kit.commit)
                {
                    eprintln!("priory daemon: runs now get {name} commit {}", kit.commit);
                    for hidden in self.own.iter().filter(|own| match own.split_once(' ') {
                        Some(("skill", name)) => kit.files.skills.contains_key(name),
                        Some((_, name)) => kit.files.memories.contains_key(name),
                        None => false,
                    }) {
                        eprintln!("priory daemon: the factory's {hidden} hides {name}'s");
                    }
                    self.current = Some(Arc::new(kit));
                }
                None
            }
            Err(error) => {
                eprintln!("priory daemon: {name}: {error}");
                Some(error)
            }
        };
        let commit = self.current().map(|kit| kit.commit.as_str());
        let (table, column) = self.settings.table();
        db.execute(
            &format!(
                "INSERT INTO {table} (id, {column}, failing_since, error)
                 VALUES (1, ?1, CASE WHEN ?2 IS NOT NULL THEN strftime('%Y-%m-%dT%H:%M:%SZ', 'now') END, ?2)
                 ON CONFLICT (id) DO UPDATE SET {column} = excluded.{column},
                   failing_since = CASE WHEN excluded.error IS NULL THEN NULL
                     ELSE coalesce({table}.failing_since, excluded.failing_since) END,
                   error = excluded.error"
            ),
            params![commit, error],
        )?;
        if let Some(current) = self.current() {
            crate::memories::take_over(db, current)?;
        }
        Ok(())
    }
}

/// The description of each memory in the memories folder of commit `base` of the mirror `mirror`:
/// the memories repository's when `memories`, else the kit's.
pub(crate) fn base_memories(
    factory: &Factory,
    home: &Path,
    mirror: &Path,
    base: &str,
    memories: bool,
) -> Result<BTreeMap<String, String>, String> {
    let settings = factory.settings.as_ref().map(|s| &s.value);
    let settings = if memories {
        settings
            .and_then(|s| s.memories.clone())
            .map(Settings::Memories)
    } else {
        settings.and_then(|s| s.kit.clone()).map(Settings::Kit)
    }
    .ok_or("the factory names no repository for the memories")?;
    let fetched = load(&settings, mirror, home, base.to_owned())?;
    Ok(fetched
        .files
        .memories
        .iter()
        .map(|(name, memory)| (name.clone(), memory.value.description.clone()))
        .collect())
}

/// The folder under Priory home that holds the checkout of `commit`: `kit/<commit>` for the kit, and
/// `kit/<commit>-memories` for the memories repository, whose checkout holds other paths.
pub(crate) fn checkout(home: &Path, commit: &str, memories: bool) -> PathBuf {
    let suffix = if memories { "-memories" } else { "" };
    home.join("kit").join(format!("{commit}{suffix}"))
}

/// A repository as `git fetch` takes it, a relative path made absolute, and its bare mirror under
/// Priory home. The memories repository's mirror is its own, even at the kit's URL, so the two
/// fetches never share one.
pub(crate) fn place(
    repo: &str,
    memories: bool,
    factory: &Factory,
    home: &Path,
) -> std::io::Result<(String, PathBuf)> {
    let repo = repo.trim();
    let local = !repo.contains("://") && !repo.contains(':');
    let repo = if local && Path::new(repo).is_relative() {
        std::path::absolute(factory.dir.join(repo))?
            .display()
            .to_string()
    } else {
        repo.to_owned()
    };
    let hash = if memories {
        digest([&b"memories"[..], repo.as_bytes()])
    } else {
        digest([repo.as_bytes()])
    };
    let mirror = home.join("kit/repos").join(format!("{hash}.git"));
    Ok((repo, mirror))
}

/// Fetches the ref, then checks out and loads the commit it names.
fn fetch(settings: &Settings, repo: &str, mirror: &Path, home: &Path) -> Result<Fetched, String> {
    let commit = runtime::kit_fetch(mirror, repo, settings.reference())?;
    load(settings, mirror, home, commit)
}

/// Checks `commit` out into `<home>/kit/<commit>`, once, and loads it. A commit whose files
/// `priory check` would refuse is refused whole.
fn load(
    settings: &Settings,
    mirror: &Path,
    home: &Path,
    commit: String,
) -> Result<Fetched, String> {
    let target = checkout(home, &commit, matches!(settings, Settings::Memories(_)));
    let dir = runtime::kit_checkout(mirror, &target, &commit, &settings.paths())?;
    let (files, problems) = settings.load(&dir);
    if let Some(first) = problems.first() {
        let at = first
            .at
            .as_deref()
            .map(|at| format!(":{at}"))
            .unwrap_or_default();
        return Err(format!(
            "commit {} has {} problem(s), the first in {}{at}: {}",
            &commit[..commit.len().min(12)],
            problems.len(),
            first.file.display(),
            first.message
        ));
    }
    let folder = settings.memories_folder();
    let mut history: BTreeMap<String, Vec<(Vec<u8>, i64)>> = BTreeMap::new();
    for (path, bytes, time) in runtime::kit_history(mirror, &commit, folder)? {
        let name = match folder {
            "" | "." => Some(path.as_str()),
            folder => path
                .strip_prefix(folder)
                .and_then(|rest| rest.strip_prefix('/')),
        }
        .and_then(|rest| rest.strip_suffix(".md"))
        .filter(|name| !name.contains('/'));
        if let Some(name) = name {
            history
                .entry(name.to_owned())
                .or_default()
                .push((bytes, time));
        }
    }
    Ok(Fetched {
        commit,
        files,
        history,
    })
}

/// `the kit fails to fetch since <time>: <error>; runs ...` while the kit's last fetch failed, and
/// the same for the memories repository, joined by `; `.
pub fn banner(db: &Connection) -> rusqlite::Result<Option<String>> {
    let mut lines = Vec::new();
    for (name, table, column) in [
        ("the kit", "kit", "kit_commit"),
        (
            "the memories repository",
            "memories_repo",
            "memories_commit",
        ),
    ] {
        let line: Option<String> = db
            .query_row(
                &format!(
                    "SELECT '{name} fails to fetch since ' || failing_since || ': ' || error || '; '
                       || CASE WHEN {column} IS NULL THEN 'runs start without {name}'
                          ELSE 'runs keep commit ' || substr({column}, 1, 12) END
                     FROM {table} WHERE error IS NOT NULL"
                ),
                [],
                |row| row.get(0),
            )
            .optional()?;
        lines.extend(line);
    }
    Ok((!lines.is_empty()).then(|| lines.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCEPT: i64 = 1_000;

    /// A fetched commit whose memories folder holds `head` as `fact.md`, with `history` its
    /// earlier texts, each with the time of the newest commit that wrote it.
    fn fetched(head: &[u8], history: &[(&[u8], i64)]) -> Fetched {
        let mut files = KitFiles::default();
        files.memories.insert(
            "fact".to_owned(),
            factory::Loaded {
                file: PathBuf::from("memories/fact.md"),
                value: Memory {
                    description: "What fact says.".to_owned(),
                    paths: Vec::new(),
                    step: None,
                    bytes: head.to_vec(),
                },
                lines: Default::default(),
            },
        );
        let versions = history
            .iter()
            .map(|(bytes, time)| (bytes.to_vec(), *time))
            .collect();
        Fetched {
            commit: "c0ffee".to_owned(),
            files,
            history: BTreeMap::from([("fact".to_owned(), versions)]),
        }
    }

    #[test]
    fn held_when_only_the_head_holds_the_accepted_file() {
        let commit = fetched(b"accepted", &[(b"accepted", ACCEPT - 1)]);
        assert!(commit.held("fact", b"accepted", ACCEPT));
    }

    #[test]
    fn held_when_only_a_commit_at_or_after_the_accept_wrote_the_file() {
        let commit = fetched(b"edited", &[(b"accepted", ACCEPT), (b"edited", ACCEPT + 1)]);
        assert!(commit.held("fact", b"accepted", ACCEPT));
    }

    #[test]
    fn held_not_when_the_head_differs_and_only_an_older_commit_wrote_the_file() {
        let commit = fetched(
            b"edited",
            &[(b"accepted", ACCEPT - 1), (b"edited", ACCEPT + 1)],
        );
        assert!(!commit.held("fact", b"accepted", ACCEPT));
        assert!(!commit.held("other", b"accepted", ACCEPT));
    }
}
