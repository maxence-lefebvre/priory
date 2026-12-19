//! Which `[intake] github_tokens` entry searches a review request trigger's requests.

use crate::factory::{Factory, Problem, Trigger};
use crate::rules::{REVIEW_REQUESTED, problem};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

/// The `github_tokens` key whose token searches `trigger`'s review requests: its `owner`, else its
/// reviewer's own entry. Keys match without case, as GitHub logins do.
pub fn token_owner<'a>(tokens: &'a BTreeMap<String, String>, trigger: &Trigger) -> Option<&'a str> {
    let wanted = trigger.owner.as_deref().or(trigger.reviewer.as_deref())?;
    tokens
        .keys()
        .find(|key| key.eq_ignore_ascii_case(wanted))
        .map(String::as_str)
}

/// With `[intake] github_tokens` set, the search has no repository to pick a token by, so each
/// review request trigger must resolve one, and every trigger of a reviewer the same one.
pub(crate) fn check(factory: &Factory, problems: &mut Vec<Problem>) {
    let tokens = factory.github_tokens().filter(|tokens| !tokens.is_empty());
    let mut chosen: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
    for (name, trigger) in &factory.triggers {
        let value = &trigger.value;
        let Some(reviewer) = value.reviewer.as_deref() else {
            continue;
        };
        if value.source != "github" || value.on != REVIEW_REQUESTED {
            continue;
        }
        let owner = tokens.and_then(|tokens| token_owner(tokens, value));
        let (field, message) = match (owner, value.owner.as_deref()) {
            (None, Some(named)) => (
                "owner",
                format!("`owner` is `{named}`, which `[intake] github_tokens` does not name"),
            ),
            (None, None) if tokens.is_some() => (
                "reviewer",
                format!(
                    "`[intake] github_tokens` has no entry for `{reviewer}`: add one, or set `owner` to the entry whose token searches `{reviewer}`'s review requests"
                ),
            ),
            (None, None) => continue,
            (Some(owner), _) => match chosen.entry(reviewer) {
                Entry::Vacant(entry) => {
                    entry.insert((name, owner));
                    continue;
                }
                Entry::Occupied(entry) if entry.get().1 == owner => continue,
                Entry::Occupied(entry) => {
                    let (first, theirs) = entry.get();
                    (
                        "owner",
                        format!(
                            "`owner` is `{}`, but the trigger `{first}` searches `{reviewer}`'s review requests with the token of `{theirs}`: one search reads each reviewer's requests",
                            value.owner.as_deref().unwrap_or(reviewer)
                        ),
                    )
                }
            },
        };
        let line = trigger
            .lines
            .field(field)
            .or(trigger.lines.field("reviewer"));
        problems.push(problem(trigger, line, message));
    }
}
