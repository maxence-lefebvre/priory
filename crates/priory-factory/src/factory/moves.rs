//! `[moves]`: when a task that waits for room moves to another runner that has some.

use super::{duration, on};
use schemars::JsonSchema;
use serde::Deserialize;
use std::time::Duration;

/// How long a task waits for room before it is offered when `offer_after` is unset.
pub const OFFER_AFTER: Duration = Duration::from_secs(600);

/// `[moves]` in `factory.toml`, or in a runner file, whose table replaces the factory's for that
/// machine. A task waits for room on its runner, and nothing moves, while neither sets it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Moves {
    /// How long a task that never started waits for room without a break before its runner offers
    /// it to a runner with room; `"10m"` when unset.
    #[serde(default, deserialize_with = "duration")]
    #[schemars(with = "String", regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))]
    pub offer_after: Option<Duration>,
    /// Whether a runner that has a clone of the task's repository gets the offer before one that
    /// has none; true when unset.
    #[serde(default = "on")]
    pub prefer_clones: bool,
    /// Whether this runner offers its tasks at all; true when unset. Set it to false in a runner
    /// file to keep that machine's tasks where they are, while it still takes others' offers.
    #[serde(default = "on")]
    pub offer: bool,
}

impl super::Factory {
    /// The `[moves]` that applies on `runner`: its runner file's, else the factory's.
    pub fn moves(&self, runner: &str) -> Option<&Moves> {
        let file = self
            .runners
            .get(runner)
            .and_then(|file| file.value.moves.as_ref());
        file.or_else(|| self.settings.as_ref()?.value.moves.as_ref())
    }

    /// Whether any file of the factory sets `[moves]`, so its runners take part in moves.
    pub fn moves_set(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|settings| settings.value.moves.is_some())
            || self.runners.values().any(|file| file.value.moves.is_some())
    }
}

impl Moves {
    /// How long a task waits for room before it is offered.
    pub fn offer_after(&self) -> Duration {
        self.offer_after.unwrap_or(OFFER_AFTER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn factory(name: &str, files: &[(&str, &str)]) -> super::super::Factory {
        let dir = std::env::temp_dir().join(format!("priory-moves-{name}-{}", std::process::id()));
        let linux = "platform = { os = \"linux\" }\n";
        let base = [("runners/a.toml", linux), ("runners/b.toml", linux)];
        for (path, text) in base.iter().chain(files) {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let (factory, problems) = super::super::load(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(problems.is_empty(), "{problems:?}");
        factory
    }

    #[test]
    fn a_runner_files_moves_replace_the_factorys_on_that_machine() {
        let factory = factory(
            "override",
            &[
                (
                    "factory.toml",
                    "name = \"demo\"\n\n[moves]\noffer_after = \"30m\"\nprefer_clones = false\n",
                ),
                (
                    "runners/b.toml",
                    "platform = { os = \"linux\" }\n\n[moves]\noffer = false\n",
                ),
            ],
        );

        let a = factory.moves("a").unwrap();
        assert_eq!(a.offer_after(), Duration::from_secs(1800));
        assert!(!a.prefer_clones && a.offer);
        let b = factory.moves("b").unwrap();
        assert_eq!(b.offer_after(), OFFER_AFTER);
        assert!(b.prefer_clones && !b.offer);
        assert!(factory.moves_set());
    }

    #[test]
    fn without_moves_no_runner_moves_tasks() {
        let factory = factory("unset", &[("factory.toml", "name = \"demo\"\n")]);

        assert!(factory.moves("a").is_none());
        assert!(!factory.moves_set());
    }
}
