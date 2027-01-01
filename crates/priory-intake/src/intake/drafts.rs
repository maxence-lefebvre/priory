use super::DRAFT_STATE;
use super::mergeable::News;
use super::pulls::Pull;
use herdr_bus::Uuid;
use serde_json::Value;
use std::collections::HashMap;

/// The newest draft state the intake published for each pull request, across polls.
#[derive(Default)]
pub(super) struct Drafts {
    last: HashMap<(String, u64), (bool, Uuid)>,
}

impl Drafts {
    /// Takes the draft news `id` with `data` as published.
    pub(super) fn record(&mut self, id: Uuid, data: &Value) {
        let (Some(repo), Some(number), Some(draft)) = (
            data["repo"].as_str(),
            data["pull_request"].as_u64(),
            data["draft"].as_bool(),
        ) else {
            return;
        };
        self.last.insert((repo.to_owned(), number), (draft, id));
    }

    /// The news open pull request `pull` of `repo` makes now: its draft state, when it differs
    /// from the last one published, or from ready for one the intake never published about. The
    /// name holds the news before it, and the pull request's last update for when the intake no
    /// longer reads that far back, so a state that returns publishes again.
    pub(super) fn news(&self, repo: &str, pull: &Pull) -> Option<News> {
        if !pull.is_open() {
            return None;
        }
        let last = self.last.get(&(repo.to_owned(), pull.number));
        if last.is_some_and(|(draft, _)| *draft) == pull.is_draft {
            return None;
        }
        let before = last.map_or_else(|| "none".to_owned(), |(_, id)| id.to_string());
        Some(News {
            kind: DRAFT_STATE,
            name: format!(
                "github:{repo}:pulls/{}:draft:{}:at:{}:after:{before}",
                pull.number, pull.is_draft, pull.updated_at
            ),
            base_sha: None,
            draft: Some(pull.is_draft),
        })
    }
}
