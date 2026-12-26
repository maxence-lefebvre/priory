//! Two hints for a plan a person may never see: an ask that names a local Markdown file it does
//! not attach, and a result that ends its task while it says a plan waits for approval.

use regex::Regex;
use std::sync::LazyLock;

/// A local Markdown file, named by absolute path, `~/` or `.priory/`, after a space, quote or
/// bracket, so the path part of a link is not one.
static DOCUMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:^|[\s`"'(\[<])((?:~/|\.priory/|/)[^\s`"'()\[\]<>]*\.md)\b"#)
        .expect("the pattern compiles")
});

/// A plan or decision that waits for a person, as a summary states it in lowercase.
static WAITING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(?:plan|decision|design|brief|proposal|spec)s? (?:is |are )?(?:now )?",
        r"(?:ready|waits?|waiting|awaits?|awaiting|pending|needs?)(?: for)? (?:[a-z-]+ )?",
        r"(?:approval|sign-off|decision)\b",
    ))
    .expect("the pattern compiles")
});

/// The first local Markdown file `texts` name.
pub(crate) fn named_document<'a>(texts: impl IntoIterator<Item = &'a str>) -> Option<String> {
    texts
        .into_iter()
        .find_map(|text| Some(DOCUMENT.captures(text)?[1].to_owned()))
}

/// Whether `summary` says that a plan or a decision waits for approval.
pub(crate) fn waits_for_approval(summary: &str) -> bool {
    WAITING.is_match(&summary.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn an_ask_names_a_document_by_absolute_path_home_or_priory_folder_and_never_by_link() {
        let named = |text: &str| named_document([text]);
        assert_eq!(
            named("The plan is in `.priory/plan.md`."),
            Some(".priory/plan.md".to_owned())
        );
        assert_eq!(
            named("Draft at ~/shared/body.md, read it"),
            Some("~/shared/body.md".to_owned())
        );
        assert_eq!(
            named("See /work/repo/docs/spec.md."),
            Some("/work/repo/docs/spec.md".to_owned())
        );
        for text in [
            "https://example.com/docs/spec.md",
            "docs/spec.md",
            "/work/notes.mdx",
            "the README.md",
        ] {
            assert_eq!(named(text), None, "{text}");
        }
    }

    /// Ending results of a seeded history, rewritten from a real one: one says a plan waits for
    /// approval, and the others name a plan or an approval without waiting on one.
    const HISTORY: [&str; 10] = [
        "Billing plan ready for red-zone approval\n\nThe brief is red zone and ends at the plan.",
        "Post an approval ask open before the upgrade again with its plan",
        "Let a written answer to a plan approval redirect the task",
        "Approve confident plans, sample auto answers and report on them",
        "Download the chart code only when a page shows a chart\n\nA person approved the screenshots.",
        "Fold done: the work ships in the other pull request, closed with the person's approval",
        "No change to ship: the pull request was approved with no comments",
        "Plan: serve web view files compressed\n\nThe plan is in .priory/plan.md.",
        "Comments noted: the person approved the groom's yes for all three lanes",
        "Sweep done, no ask: nothing needs the person before Monday",
    ];

    #[test]
    fn of_a_seeded_history_only_the_result_whose_plan_waits_for_approval_matches() {
        let matched: Vec<usize> = (0..HISTORY.len())
            .filter(|at| waits_for_approval(HISTORY[*at]))
            .collect();
        assert_eq!(matched, [0]);
        assert!(waits_for_approval("The decision awaits your sign-off."));
        assert!(waits_for_approval(
            "Design needs approval before the build."
        ));
    }

    proptest! {
        #[test]
        fn a_named_document_is_a_markdown_part_of_the_text(text in ".{0,80}", path in "[a-z/]{0,12}") {
            let text = format!("{text} ~/{path}.md {text}");
            let named = named_document([text.as_str()]);
            prop_assert!(named.as_ref().is_some_and(|named| named.ends_with(".md") && text.contains(named.as_str())));
            let _ = waits_for_approval(&text);
        }
    }
}
