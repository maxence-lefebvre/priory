use super::pulls::Pull;
use super::{CONFLICT_ENDED, CONFLICTED, Log};
use serde_json::{Value, json};
use std::collections::HashMap;

/// The newest conflict news the intake published for one pull request.
struct Last {
    conflict: bool,
    head: String,
    base_branch: String,
    base_sha: String,
}

/// The newest conflict news the intake published for each pull request, across polls.
#[derive(Default)]
pub(super) struct Merging {
    last: HashMap<(String, u64), Last>,
}

/// One conflict event to publish: its type, name and the fields beside the pull request's.
pub(super) struct News {
    pub(super) kind: &'static str,
    pub(super) name: String,
    pub(super) base_sha: Option<String>,
}

impl Merging {
    /// The newest conflict news on the output, back as far as the intake reads it at a start.
    pub(super) fn read(bus: &dyn Log) -> Result<Self, String> {
        let mut merging = Merging::default();
        let news = super::lately(bus, |message| {
            [CONFLICTED, CONFLICT_ENDED].contains(&message.kind.as_str())
        })?;
        for message in news {
            let data = &message.data;
            let text = |field: &str| data[field].as_str().unwrap_or_default().to_owned();
            let (Some(repo), Some(number)) = (data["repo"].as_str(), data["pull_request"].as_u64())
            else {
                continue;
            };
            merging
                .last
                .entry((repo.to_owned(), number))
                .or_insert(Last {
                    conflict: message.kind == CONFLICTED,
                    head: text("head_sha"),
                    base_branch: text("base_branch"),
                    base_sha: text("base_sha"),
                });
        }
        Ok(merging)
    }

    /// The conflict news `pull` of `repo` makes now, oldest first: the end of a conflict once it
    /// reads `MERGEABLE` or has another base, then a conflict at its head and base tip.
    pub(super) fn news(&mut self, repo: &str, pull: &Pull) -> Vec<News> {
        let key = (repo.to_owned(), pull.number);
        let mut news = Vec::new();
        if !pull.is_open() {
            return news;
        }
        let tip = pull.base_tip().map(str::to_owned);
        let mergeable = pull.mergeable();
        if let Some(last) = self.last.get_mut(&key).filter(|last| last.conflict)
            && (mergeable == Some("MERGEABLE") || last.base_branch != pull.base_ref_name)
        {
            news.push(News {
                kind: CONFLICT_ENDED,
                name: format!(
                    "github:{repo}:pulls/{}:conflict-ended:{}:{}",
                    pull.number, last.head, last.base_sha
                ),
                base_sha: tip.clone(),
            });
            last.conflict = false;
        }
        if let (Some("CONFLICTING"), Some(tip)) = (mergeable, tip) {
            news.push(News {
                kind: CONFLICTED,
                name: format!(
                    "github:{repo}:pulls/{}:conflicts:{}:{tip}",
                    pull.number, pull.head_ref_oid
                ),
                base_sha: Some(tip.clone()),
            });
            self.last.insert(
                key,
                Last {
                    conflict: true,
                    head: pull.head_ref_oid.clone(),
                    base_branch: pull.base_ref_name.clone(),
                    base_sha: tip,
                },
            );
        }
        news
    }
}

impl News {
    /// Sets the news's own fields on `data`, an event on its pull request.
    pub(super) fn fields(&self, data: &mut Value) {
        data["base_sha"] = json!(self.base_sha);
    }
}
