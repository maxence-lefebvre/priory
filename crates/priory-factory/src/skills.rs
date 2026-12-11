//! Which skills an agent or a step gets, as `priory check` and `priory flows` see them: the
//! factory's, and the kit's when a checkout of it is loaded.

use crate::factory::{
    Factory, KitFiles, MEMORY_FOLDER, Memory, SKILL_FOLDER, Skill, join_instructions, memory_index,
    skill_index,
};
use serde::Serialize;
use std::collections::BTreeMap;

/// Where a skill a run gets comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Factory,
    Kit,
}

/// The factory, and the kit files of a checkout when one is loaded.
#[derive(Clone, Copy)]
pub struct Known<'a> {
    pub factory: &'a Factory,
    pub kit: Option<&'a KitFiles>,
}

impl<'a> Known<'a> {
    pub fn new(factory: &'a Factory, kit: Option<&'a KitFiles>) -> Known<'a> {
        Known { factory, kit }
    }

    /// Whether the factory has `[kit]` and no checkout of it is loaded, so any name may be the
    /// kit's.
    pub fn kit_unseen(&self) -> bool {
        self.kit.is_none()
            && self
                .factory
                .settings
                .as_ref()
                .is_some_and(|settings| settings.value.kit.is_some())
    }

    /// Every skill a run may get, by name, the factory's hiding the kit's.
    fn all(&self) -> BTreeMap<&'a str, (&'a Skill, Source)> {
        let mut all = BTreeMap::new();
        if let Some(kit) = self.kit {
            all.extend(
                kit.skills
                    .iter()
                    .map(|(name, skill)| (name.as_str(), (&skill.value, Source::Kit))),
            );
        }
        all.extend(
            self.factory
                .skills
                .iter()
                .map(|(name, skill)| (name.as_str(), (&skill.value, Source::Factory))),
        );
        all
    }

    /// The names a `skills` list may hold that some loaded source has, in name order.
    pub fn names(&self) -> Vec<&'a str> {
        self.all().into_keys().collect()
    }

    /// Where the skill `name` comes from, or none when no loaded source holds it.
    pub fn source(&self, name: &str) -> Option<Source> {
        self.all().get(name).map(|(_, source)| *source)
    }

    /// The skills a run gets under the list `named`, or every one without a list, in name order:
    /// each with its source, or none for a named skill no loaded source holds.
    pub fn gets(&self, named: Option<&[String]>) -> Vec<(String, Option<Source>)> {
        let all = self.all();
        let Some(named) = named else {
            return all
                .into_iter()
                .map(|(name, (_, source))| (name.to_owned(), Some(source)))
                .collect();
        };
        let mut gets: Vec<_> = named
            .iter()
            .map(|name| (name.clone(), all.get(name.as_str()).map(|(_, s)| *s)))
            .collect();
        gets.sort();
        gets.dedup();
        gets
    }

    /// The instructions, the memory index and the index of the skills the list `named` gives, as
    /// a Codex run gets them in `developer_instructions` before its own prompt.
    pub fn codex_instructions(&self, named: Option<&[String]>) -> String {
        let kit = self
            .kit
            .and_then(|kit| kit.instructions.as_deref())
            .unwrap_or("")
            .trim();
        let instructions = join_instructions(kit, self.factory.instructions());
        let mut memories: BTreeMap<&str, &Memory> = BTreeMap::new();
        if let Some(kit) = self.kit {
            memories.extend(kit.memories.iter().map(|(n, m)| (n.as_str(), &m.value)));
        }
        memories.extend(
            self.factory
                .memories
                .iter()
                .map(|(n, m)| (n.as_str(), &m.value)),
        );
        let all = self.all();
        let skills = all
            .iter()
            .filter(|(name, _)| named.is_none_or(|named| named.iter().any(|n| n == *name)))
            .map(|(name, (skill, _))| (*name, *skill));
        join_instructions(
            &join_instructions(&instructions, &memory_index(MEMORY_FOLDER, memories)),
            &skill_index(SKILL_FOLDER, skills),
        )
    }

    /// Whether a run gets instructions, memories or skills from the kit or the factory.
    pub fn parts(&self, named: Option<&[String]>) -> (bool, bool, bool) {
        let kit = self.kit;
        let instructions = !self.factory.instructions().is_empty()
            || kit
                .and_then(|kit| kit.instructions.as_deref())
                .is_some_and(|text| !text.trim().is_empty());
        let memories =
            !self.factory.memories.is_empty() || kit.is_some_and(|kit| !kit.memories.is_empty());
        let skills = self.gets(named).iter().any(|(_, source)| source.is_some());
        (instructions, memories, skills)
    }

    /// `the factory's skill <name> hides the kit's`, for each skill and memory the factory and the
    /// loaded kit both hold, as the daemon logs it.
    pub fn hides(&self) -> Vec<String> {
        let Some(kit) = self.kit else {
            return Vec::new();
        };
        let skills = self
            .factory
            .skills
            .keys()
            .filter(|name| kit.skills.contains_key(*name))
            .map(|name| format!("the factory's skill {name} hides the kit's"));
        let memories = self
            .factory
            .memories
            .keys()
            .filter(|name| kit.memories.contains_key(*name))
            .map(|name| format!("the factory's memory {name} hides the kit's"));
        skills.chain(memories).collect()
    }
}
