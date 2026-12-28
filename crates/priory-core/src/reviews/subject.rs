//! What a review write is about: the pull request of a task's own branch, or a pull request no
//! task holds, such as a teammate's, which the endpoints under `/api/pulls/` name.

use super::{no_pull, pull_of, refused};
use rusqlite::Transaction;

/// A pull request no task holds, as `/api/pulls/{owner}/{name}/{number}/review` names it, in the
/// factory's own spelling.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Pull {
    pub repo: String,
    pub number: u64,
}

/// What a review sends to GitHub with its comments.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Event {
    #[default]
    Comment,
    Approve,
    RequestChanges,
}

impl Event {
    /// GitHub's name of it, which the `reviews.event` column holds.
    pub fn name(self) -> &'static str {
        match self {
            Event::Comment => "COMMENT",
            Event::Approve => "APPROVE",
            Event::RequestChanges => "REQUEST_CHANGES",
        }
    }

    pub fn of(name: &str) -> Option<Event> {
        [Event::Comment, Event::Approve, Event::RequestChanges]
            .into_iter()
            .find(|event| event.name() == name)
    }
}

/// The pull request a write is on, and the task that holds it, if a task does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Subject {
    pub(crate) repo: String,
    pub(crate) pull: u64,
    pub(crate) task: Option<i64>,
}

impl Subject {
    /// The subject a write names by `task`, or by `pull` when it names a pull request no task
    /// holds; the refusal when it names neither or both.
    pub(crate) fn of(
        tx: &Transaction,
        task: i64,
        pull: Option<&Pull>,
    ) -> rusqlite::Result<Result<Subject, String>> {
        let Some(pull) = pull else {
            return Ok(match pull_of(tx, task)? {
                Some((repo, pull)) => Ok(Subject {
                    repo,
                    pull,
                    task: Some(task),
                }),
                None => Err(no_pull(tx, task)?),
            });
        };
        if task != 0 {
            return Ok(Err(refused(
                422,
                "a review write names a task or a pull request, not both",
            )));
        }
        if priory_runtime::runtime::check_repo(&pull.repo).is_err() || pull.number == 0 {
            return Ok(Err(refused(
                422,
                format!("{}#{} is not a pull request", pull.repo, pull.number),
            )));
        }
        Ok(Ok(Subject {
            repo: pull.repo.clone(),
            pull: pull.number,
            task: None,
        }))
    }

    /// Whether the review stored with `task` on `repo#pull` is this subject's. An undo that came
    /// before its review stored one with no repository.
    pub(crate) fn sent(&self, task: Option<i64>, repo: &str, pull: i64) -> bool {
        match self.task {
            Some(own) => task == Some(own),
            None => {
                task.is_none() && (repo.is_empty() || repo == self.repo && pull == self.pull as i64)
            }
        }
    }

    /// How a refusal names it: `task 3`, or `owner/name#12`.
    pub(crate) fn name(&self) -> String {
        match self.task {
            Some(task) => format!("task {task}"),
            None => format!("{}#{}", self.repo, self.pull),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_event_reads_back_from_its_name_and_no_other_name_reads() {
        for event in [Event::Comment, Event::Approve, Event::RequestChanges] {
            assert_eq!(Event::of(event.name()), Some(event));
            let json = serde_json::to_string(&event).unwrap();
            assert_eq!(json, format!("\"{}\"", event.name()));
        }
        assert_eq!(Event::of("approve"), None);
        assert_eq!(Event::of("DISMISS"), None);
    }
}
