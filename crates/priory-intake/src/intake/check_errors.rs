//! The first error line of a red check run, which the daemon's circuit breaker compares between two
//! fixes (docs/intake/pull-requests.md).

use super::gh::gh_within;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

/// The longest error line an event carries, in characters.
const LIMIT: usize = 200;

/// How many check runs' lines the intake keeps before it forgets them all.
const KEPT: usize = 10_000;

/// GitHub Actions' last annotation on any failed job, which tells nothing the conclusion does not.
const GENERIC: &str = "Process completed with exit code";

/// The line read for each check run id. A completed run's annotations do not change, so each red
/// run costs one call per intake process.
static READ: Mutex<BTreeMap<u64, Option<String>>> = Mutex::new(BTreeMap::new());

#[derive(Deserialize)]
struct Annotation {
    annotation_level: Option<String>,
    message: Option<String>,
}

/// The first error line of the red check run `id` of `repo`: its first failure annotation's,
/// else its output `title`'s. None when neither has one, or when GitHub does not answer.
pub(super) fn error(repo: &str, id: u64, title: Option<&str>) -> Option<String> {
    if let Some(known) = READ.lock().unwrap_or_else(PoisonError::into_inner).get(&id) {
        return known.clone();
    }
    let path = format!("repos/{repo}/check-runs/{id}/annotations?per_page=50");
    let annotations: Vec<Annotation> = gh_within(&path, &[], &[]).unwrap_or_default();
    let found = first_error(&annotations, title);
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    if read.len() >= KEPT {
        read.clear();
    }
    read.insert(id, found.clone());
    found
}

fn first_error(annotations: &[Annotation], title: Option<&str>) -> Option<String> {
    annotations
        .iter()
        .filter(|annotation| annotation.annotation_level.as_deref() == Some("failure"))
        .filter_map(|annotation| first_line(annotation.message.as_deref()?))
        .find(|line| !line.starts_with(GENERIC))
        .or_else(|| first_line(title?))
}

/// The first line of `text` that is not blank, trimmed and cut to `LIMIT`.
fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(LIMIT).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn annotation(level: &str, message: &str) -> Annotation {
        Annotation {
            annotation_level: Some(level.to_owned()),
            message: Some(message.to_owned()),
        }
    }

    #[test]
    fn the_first_failure_annotation_wins_over_a_warning_the_generic_line_and_the_title() {
        let annotations = [
            annotation("warning", "Node.js 16 actions are deprecated."),
            annotation("failure", "Process completed with exit code 101."),
            annotation("failure", "\n  test a::b panicked at src/a.rs:3  \nmore"),
        ];
        assert_eq!(
            first_error(&annotations, Some("Tests failed")),
            Some("test a::b panicked at src/a.rs:3".to_owned())
        );
    }

    #[test]
    fn a_run_with_only_the_generic_annotation_falls_back_to_its_title_or_nothing() {
        let annotations = [annotation("failure", "Process completed with exit code 1.")];
        assert_eq!(
            first_error(&annotations, Some("\n3 errors\n")),
            Some("3 errors".to_owned())
        );
        assert_eq!(first_error(&annotations, None), None);
        assert_eq!(first_error(&[], Some("  ")), None);
    }

    proptest! {
        #[test]
        fn any_annotation_json_parses_or_refuses_and_its_line_stays_within_the_limit(
            text in any::<String>(),
            message in any::<String>(),
        ) {
            let _ = serde_json::from_str::<Vec<Annotation>>(&text);
            if let Some(line) = first_error(&[annotation("failure", &message)], None) {
                prop_assert!(line.chars().count() <= LIMIT);
                prop_assert!(!line.contains('\n'));
            }
        }
    }
}
