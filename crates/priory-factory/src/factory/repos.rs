//! The `[repos]`, `[kit]`, `[memories]` and `[links]` tables.

use super::{INSTRUCTIONS, Loaded, Memory, Skill, duration};
use schemars::JsonSchema;
use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

/// `[repos."owner/name"]`: what the daemon runs in a worktree of the repository, so no run has to
/// find out how to install and build it.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Repo {
    /// Runs after the daemon adds a task's new worktree, before its agent starts. A failure blocks
    /// the task. Nothing runs when unset.
    pub setup: Option<Recipe>,
    /// Runs after the daemon adds back the worktree a retirement removed, before its agent
    /// starts. A failure blocks the task. Nothing runs when unset.
    pub resume: Option<Recipe>,
    /// Runs before the sweep or a retirement removes the worktree. A failure keeps the worktree.
    /// Nothing runs when unset.
    pub teardown: Option<Recipe>,
    /// The folders, relative to the worktree, that a build regenerates; `["target"]` in a worktree
    /// with a `Cargo.toml` when unset, else none. The sweep deletes them in idle worktrees when
    /// disk runs low, except a folder that holds a tracked file, a mount or a git repository. `[]`
    /// opts the repository out. `priory check` refuses an empty or absolute path, or one with `.`
    /// or `..`.
    pub build: Option<Vec<String>>,
    /// A script in the repository that installs what its checks need in a Claude cloud session.
    /// `priory cloud setup-script` copies it, from the default branch of Priory's clone, into the
    /// cloud environment's setup script. It holds
    /// no secret: anyone who uses the environment can read it.
    pub cloud_setup: Option<String>,
    /// Whether a task of the repository may start Claude cloud sessions, which push its branch to
    /// GitHub before a person approves `open-pr`; false when unset. Without it, such a task blocks.
    #[serde(default)]
    pub cloud: bool,
    /// Which checks of the trunk, the branch under a pull request's base that no open pull request
    /// heads, stand for which pull request checks: each key is a trunk check, and its list the pull
    /// request checks that fail when it fails. A red base branch then holds a pull request's gate
    /// on those checks, whatever their error lines. `priory check` refuses an empty list. Checks
    /// compare by name when unset.
    #[serde(default)]
    pub base_checks: BTreeMap<String, Vec<String>>,
}

/// One command of a repository's recipe: `argv`, which Priory execs as it is, or `shell`, which it
/// runs with `sh -c`.
#[derive(Debug, Clone, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// The program and its arguments. Priory execs them as they are, with no shell. A recipe
    /// needs one of `argv` and `shell`.
    #[schemars(length(min = 1))]
    pub argv: Option<Vec<String>>,
    /// A shell command, run with `sh -c`, in place of `argv`.
    #[schemars(length(min = 1))]
    pub shell: Option<String>,
    /// How long it may run before Priory kills it with its process group; `command_timeout` when
    /// unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub timeout: Option<Duration>,
}

/// When a repository's recipe runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    Setup,
    Resume,
    Teardown,
}

impl Moment {
    pub const ALL: [Moment; 3] = [Moment::Setup, Moment::Resume, Moment::Teardown];

    pub fn name(self) -> &'static str {
        match self {
            Moment::Setup => "setup",
            Moment::Resume => "resume",
            Moment::Teardown => "teardown",
        }
    }
}

impl Repo {
    pub fn recipe(&self, moment: Moment) -> Option<&Recipe> {
        match moment {
            Moment::Setup => self.setup.as_ref(),
            Moment::Resume => self.resume.as_ref(),
            Moment::Teardown => self.teardown.as_ref(),
        }
    }
}

impl Recipe {
    /// What the daemon execs: `argv` as it is, or `sh -c <shell>`.
    pub fn exec(&self) -> Vec<String> {
        match (&self.argv, &self.shell) {
            (Some(argv), _) => argv.clone(),
            (None, Some(shell)) => vec!["sh".into(), "-c".into(), shell.clone(), "sh".into()],
            (None, None) => Vec::new(),
        }
    }

    /// The command as a shell reads it, for the guard and for messages.
    pub fn command(&self) -> String {
        match (&self.argv, &self.shell) {
            (Some(argv), _) => argv
                .iter()
                .map(|word| {
                    if !word.is_empty()
                        && word
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c))
                    {
                        word.clone()
                    } else {
                        format!("'{}'", word.replace('\'', "'\\''"))
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
            (None, Some(shell)) => shell.clone(),
            (None, None) => String::new(),
        }
    }
}

/// A kit repository whose skills, instructions and memories every run gets, before the factory's
/// own. Each runner fetches it with git's own credentials.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Kit {
    /// The repository, as `git fetch` takes it: a URL, or a path, which a relative one takes from
    /// the factory folder.
    #[schemars(length(min = 1))]
    pub repo: String,
    /// The branch, tag or commit to fetch; the repository's default branch when unset.
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    /// The skills folder inside the repository; `skills` when unset.
    pub skills: Option<String>,
    /// The instructions file inside the repository; `instructions.md` when unset.
    pub instructions: Option<String>,
    /// The memories folder inside the repository; `memories` when unset.
    pub memories: Option<String>,
    /// Without `[memories]`: the index file of the memories that each `open-memories-pr` pull
    /// request writes, for an interactive session to import; none when unset.
    pub index: Option<String>,
    /// How often a runner fetches the ref again; every 5 minutes when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub every: Option<Duration>,
}

/// A memories repository whose memories every run gets, after the kit's and before the factory's
/// own, and where the daily pull request of accepted memories goes in place of the kit. Each runner
/// fetches it with git's own credentials.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoriesRepo {
    /// The repository, as `git fetch` takes it: a URL, or a path, which a relative one takes from
    /// the factory folder.
    #[schemars(length(min = 1))]
    pub repo: String,
    /// The branch, tag or commit to fetch; the repository's default branch when unset.
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    /// The memories folder inside the repository; `memories` when unset.
    pub path: Option<String>,
    /// The index file of the memories that each `open-memories-pr` pull request writes, for an
    /// interactive session to import; none when unset.
    pub index: Option<String>,
    /// How often a runner fetches the ref again; every 5 minutes when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub every: Option<Duration>,
}

impl MemoriesRepo {
    /// The ref to fetch: `HEAD`, the remote's default branch, when unset.
    pub fn reference(&self) -> &str {
        self.reference.as_deref().unwrap_or("HEAD")
    }

    /// The memories folder inside the repository.
    pub fn path(&self) -> &str {
        self.path.as_deref().unwrap_or("memories")
    }

    pub fn every(&self) -> Duration {
        self.every.unwrap_or(KIT_EVERY)
    }
}

/// The code step action that opens the pull request of accepted memories to the memories
/// repository, or to the kit repository without one.
pub const OPEN_MEMORIES_PR: &str = "open-memories-pr";

/// How often a runner fetches the kit when `[kit]` sets no `every`.
pub const KIT_EVERY: Duration = Duration::from_secs(300);

impl Kit {
    /// The ref to fetch: `HEAD`, the remote's default branch, when unset.
    pub fn reference(&self) -> &str {
        self.reference.as_deref().unwrap_or("HEAD")
    }

    /// The skills folder, instructions file and memories folder inside the repository, as
    /// `(key, path)`.
    pub fn paths(&self) -> [(&'static str, &str); 3] {
        [
            ("skills", self.skills.as_deref().unwrap_or("skills")),
            (
                "instructions",
                self.instructions.as_deref().unwrap_or(INSTRUCTIONS),
            ),
            ("memories", self.memories.as_deref().unwrap_or("memories")),
        ]
    }

    pub fn every(&self) -> Duration {
        self.every.unwrap_or(KIT_EVERY)
    }
}

/// What a kit commit gives every run: its skills, instructions and memories.
#[derive(Default)]
pub struct KitFiles {
    pub skills: BTreeMap<String, Loaded<Skill>>,
    pub instructions: Option<String>,
    pub memories: BTreeMap<String, Loaded<Memory>>,
}

/// Text that `pattern` matches links to `url`, its `$1`-style groups filled in and `{repo}` the
/// task's repository.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Link {
    pub pattern: String,
    pub url: String,
}

/// The built-in links: `#42` to the issue or pull request 42 in the task's repository.
pub(super) const LINKS: &[(&str, &str)] = &[(r"\B#(\d+)\b", "https://github.com/{repo}/issues/$1")];

impl Link {
    /// Refuses a pattern that is not a regex, a URL that is not `https:`, and a group the regex
    /// lacks.
    pub fn check(&self) -> Result<(), String> {
        let Link { pattern, url } = self;
        let regex = regex::Regex::new(pattern).map_err(|error| {
            let error = error.to_string();
            let reason = error.lines().last().unwrap_or_default();
            format!("`[links]` `{pattern}` is not a regex: {reason}")
        })?;
        if !url.starts_with("https://") {
            return Err(format!(
                "`[links]` `{pattern}` links to `{url}`: a link starts with `https://`"
            ));
        }
        let rest = &url["https://".len()..];
        let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
        // A group in the host would let the linked text pick the site.
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':');
        if host.is_empty() || !host.chars().all(plain) {
            return Err(format!(
                "`[links]` `{pattern}` links to `{url}`: a link's host is fixed, with no group or `{{repo}}` in it"
            ));
        }
        let groups = regex.captures_len() - 1;
        let missing = url
            .split('$')
            .skip(1)
            .map(|after| {
                &after[..after
                    .find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(after.len())]
            })
            .find(|digits| {
                !digits.is_empty() && digits.parse::<usize>().map_or(true, |group| group > groups)
            });
        match missing {
            Some(group) => Err(format!(
                "`[links]` `{pattern}` names group ${group}, but the regex has {}",
                crate::plural(groups, "group", "groups")
            )),
            None => Ok(()),
        }
    }
}

/// A table in file order, which a map would lose.
pub(super) fn links<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<Link>, D::Error> {
    struct Ordered;
    impl<'de> serde::de::Visitor<'de> for Ordered {
        type Value = Vec<Link>;
        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("a table of regexes and URL templates")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Vec<Link>, A::Error> {
            let mut links = Vec::new();
            while let Some((pattern, url)) = map.next_entry()? {
                links.push(Link { pattern, url });
            }
            Ok(links)
        }
    }
    input.deserialize_map(Ordered)
}
