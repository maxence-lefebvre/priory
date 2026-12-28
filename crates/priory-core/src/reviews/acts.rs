//! Which ends a review of a pull request no task holds may take, and why the others cannot: the
//! page shows the same reasons the server refuses with, so no button does nothing.

use super::Event;
use priory_intake::intake::pull_body::{Gates, PullBody};

/// `open`, `closed` or `merged`.
pub fn state_of(pull: &PullBody) -> &'static str {
    match (pull.merged, pull.state.as_deref()) {
        (true, _) => "merged",
        (false, Some("closed")) => "closed",
        _ => "open",
    }
}

/// What the ends of a review depend on.
pub struct Facts<'a> {
    pub repo: &'a str,
    pub number: u64,
    /// `open`, `closed` or `merged`.
    pub state: &'a str,
    pub author: Option<&'a str>,
    /// The login the runner's `gh` posts as.
    pub login: Option<&'a str>,
    /// GitHub's GraphQL read, or why it failed.
    pub gates: Result<&'a Gates, &'a str>,
}

/// Whether `event` may go, or why not.
pub fn open(facts: &Facts, event: Event) -> Result<(), String> {
    let pull = format!("{}#{}", facts.repo, facts.number);
    let Some(login) = facts.login else {
        return Err(
            "gh on this runner names no login: run gh auth login there, then read the page again"
                .to_owned(),
        );
    };
    if let Ok(gates) = facts.gates {
        if gates.archived {
            return Err(format!(
                "GitHub archived {}: it takes no review",
                facts.repo
            ));
        }
        let collaborator = matches!(
            gates.permission.as_deref(),
            Some("ADMIN" | "MAINTAIN" | "WRITE" | "TRIAGE")
        );
        if gates.locked && !collaborator {
            return Err(format!(
                "The conversation of {pull} is locked: only its collaborators may review it"
            ));
        }
    }
    if event == Event::Comment {
        return Ok(());
    }
    // Approve and Request changes share each sentence, so the page says it once for both.
    if let state @ ("merged" | "closed") = facts.state {
        return Err(format!(
            "{pull} is {state}: a verdict gates nothing now. Comment on it instead"
        ));
    }
    if facts
        .author
        .is_some_and(|author| author.eq_ignore_ascii_case(login))
    {
        return Err(format!(
            "{login} opened {pull}, and GitHub takes no verdict from its author. Comment on it instead"
        ));
    }
    Ok(())
}

/// Why a review of `pull` goes on the page of task `id`, keyed `key`, whose own branch opened it.
pub fn owned(pull: &str, id: i64, key: &str) -> String {
    format!("Task {id}, {key}, holds {pull}: review it on its page, /review/{id}")
}

/// Why a review that names `shown` cannot go as `login`, the one `gh` posts as now.
pub fn switched(login: &str, shown: &str) -> String {
    format!(
        "gh posts as {login} now, not as {shown}, the login the page named. Read the page again before you send it"
    )
}

/// Whether an approval may merge the pull request at once, and why: auto-merge or a merge queue,
/// or a read that failed, which counts as one that may.
pub fn merges(gates: Result<&Gates, &str>) -> Option<&'static str> {
    match gates {
        Ok(gates) if gates.auto_merge => Some("auto-merge is on"),
        Ok(gates) if gates.merge_queue => Some("it is in a merge queue"),
        Ok(_) => None,
        Err(_) => Some("GitHub did not say whether auto-merge is on"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>(state: &'a str, author: &'a str, gates: Result<&'a Gates, &'a str>) -> Facts<'a> {
        Facts {
            repo: "acme/shop",
            number: 12,
            state,
            author: Some(author),
            login: Some("octocat"),
            gates,
        }
    }

    const ENDS: [Event; 3] = [Event::Comment, Event::Approve, Event::RequestChanges];

    fn opened(facts: &Facts) -> Vec<bool> {
        ENDS.iter().map(|end| open(facts, *end).is_ok()).collect()
    }

    #[test]
    fn each_state_opens_the_ends_github_takes_and_names_why_for_the_others() {
        let plain = Gates::default();
        let locked = Gates {
            locked: true,
            permission: Some("READ".to_owned()),
            ..Gates::default()
        };
        let locked_member = Gates {
            permission: Some("WRITE".to_owned()),
            ..locked.clone()
        };
        let archived = Gates {
            archived: true,
            ..Gates::default()
        };
        for (facts, ends) in [
            (facts("open", "teammate", Ok(&plain)), [true, true, true]),
            (facts("open", "Octocat", Ok(&plain)), [true, false, false]),
            (
                facts("merged", "teammate", Ok(&plain)),
                [true, false, false],
            ),
            (
                facts("closed", "teammate", Ok(&plain)),
                [true, false, false],
            ),
            (
                facts("open", "teammate", Ok(&locked)),
                [false, false, false],
            ),
            (
                facts("open", "teammate", Ok(&locked_member)),
                [true, true, true],
            ),
            (
                facts("open", "teammate", Ok(&archived)),
                [false, false, false],
            ),
            (facts("open", "teammate", Err("502")), [true, true, true]),
        ] {
            assert_eq!(
                opened(&facts),
                ends,
                "{} by {:?}",
                facts.state,
                facts.author
            );
        }
        let unknown = Facts {
            login: None,
            ..facts("open", "teammate", Ok(&plain))
        };
        assert_eq!(opened(&unknown), [false, false, false]);
        let why = open(&unknown, Event::Comment).unwrap_err();
        assert!(why.contains("gh auth login"), "{why}");
        let own = open(&facts("open", "octocat", Ok(&plain)), Event::Approve).unwrap_err();
        assert!(own.contains("Comment on it instead"), "{own}");
    }

    #[test]
    fn an_approval_may_merge_with_auto_merge_a_queue_or_an_unread_gate() {
        let auto = Gates {
            auto_merge: true,
            ..Gates::default()
        };
        let queued = Gates {
            merge_queue: true,
            ..Gates::default()
        };
        assert!(merges(Ok(&auto)).is_some());
        assert!(merges(Ok(&queued)).is_some());
        assert!(merges(Err("timed out")).is_some());
        assert_eq!(merges(Ok(&Gates::default())), None);
    }
}
