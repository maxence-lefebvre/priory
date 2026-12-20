//! A task request's subjects: the tracker items it is about, such as `linear:ENG-7`. Two requests
//! under different keys that share a subject are about the same work.

use priory_factory::factory::{Factory, FilterValue};

/// The tracker item `key` names when it is one: `linear:ENG-7` or `github:owner/name#42`.
pub fn of_key(key: &str) -> Option<String> {
    if let Some(issue) = key.strip_prefix("linear:") {
        return linear_issue(issue).then(|| key.to_owned());
    }
    let (repo, number) = key.strip_prefix("github:")?.split_once('#')?;
    let github = priory_runtime::runtime::check_repo(repo).is_ok() && number.parse::<u64>().is_ok();
    github.then(|| key.to_owned())
}

/// The tracker item a person's key names, with or without `cli:`: a tracker item key itself, or a
/// bare Linear identifier such as `ENG-7` of a team a Linear trigger of `factory` watches.
pub fn resolve(factory: &Factory, key: &str) -> Option<String> {
    let bare = key.strip_prefix("cli:").unwrap_or(key);
    if let Some(subject) = of_key(bare) {
        return Some(subject);
    }
    let (team, _) = bare.split_once('-').filter(|_| linear_issue(bare))?;
    let watched = factory.triggers.values().any(|trigger| {
        let trigger = &trigger.value;
        let named = trigger
            .filter
            .as_ref()
            .and_then(|filter| filter.get("team"))
            .and_then(FilterValue::one);
        // A view or project trigger names no team, so it may hold any team's issue.
        trigger.source.starts_with("linear") && named.is_none_or(|named| named == team)
    });
    watched.then(|| format!("linear:{bare}"))
}

/// Whether `issue` is a Linear identifier as Linear writes it: `ENG-7`.
fn linear_issue(issue: &str) -> bool {
    issue.split_once('-').is_some_and(|(team, number)| {
        team.starts_with(|c: char| c.is_ascii_uppercase())
            && team
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            && !number.is_empty()
            && number.chars().all(|c| c.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_tracker_item_key_is_its_own_subject() {
        assert_eq!(of_key("linear:ENG-7").as_deref(), Some("linear:ENG-7"));
        assert_eq!(
            of_key("github:owner/name#42").as_deref(),
            Some("github:owner/name#42")
        );
        assert_eq!(of_key("github:owner/name:pulls/42:review:bot"), None);
        assert_eq!(of_key("github:owner/name@main"), None);
        assert_eq!(of_key("cli:ENG-7"), None);
        assert_eq!(of_key("linear:eng-7"), None);
        assert_eq!(of_key("schedule:daily"), None);
    }

    proptest! {
        #[test]
        fn the_subject_of_any_key_is_none_or_the_key(key in "\\PC{0,40}", suffix in "[A-Z]{1,4}-[0-9]{1,5}") {
            for key in [key.clone(), format!("linear:{suffix}"), format!("github:{key}#{suffix}")] {
                if let Some(subject) = of_key(&key) {
                    prop_assert_eq!(subject, key);
                }
            }
        }
    }
}
