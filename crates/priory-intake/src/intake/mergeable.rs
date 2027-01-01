use super::drafts::Drafts;
use super::pulls::Pull;
use super::{CONFLICT_ENDED, CONFLICTED, DRAFT_STATE, Log, OPTIONAL as PULL_STATE};
use herdr_bus::Uuid;
use serde_json::{Value, json};
use std::collections::HashMap;

/// The newest conflict news the intake published for one pull request.
struct Last {
    conflict: bool,
    head: String,
    base_branch: String,
    id: Uuid,
}

/// The newest conflict and draft news the intake published for each pull request, across polls.
#[derive(Default)]
pub(super) struct Merging {
    last: HashMap<(String, u64), Last>,
    drafts: Drafts,
}

/// One conflict or draft event to publish: its type, name and the fields beside the pull request's.
pub(super) struct News {
    pub(super) kind: &'static str,
    pub(super) name: String,
    pub(super) base_sha: Option<String>,
    pub(super) draft: Option<bool>,
}

impl Merging {
    /// The newest conflict and draft news on the output, back as far as the intake reads it at a
    /// start.
    pub(super) fn read(bus: &dyn Log) -> Result<Self, String> {
        let mut merging = Merging::default();
        let news = super::lately(bus, |message| PULL_STATE.contains(&message.kind.as_str()))?;
        // Newest first, so the first of each pull request stands.
        for message in news.iter().rev() {
            merging.record(message.id, &message.kind, &message.data);
        }
        Ok(merging)
    }

    /// Takes the news `id` of `kind` with `data` as published.
    pub(super) fn record(&mut self, id: Uuid, kind: &str, data: &Value) {
        if kind == DRAFT_STATE {
            self.drafts.record(id, data);
            return;
        }
        let text = |field: &str| data[field].as_str().unwrap_or_default().to_owned();
        let (Some(repo), Some(number)) = (data["repo"].as_str(), data["pull_request"].as_u64())
        else {
            return;
        };
        let last = Last {
            conflict: kind == CONFLICTED,
            head: text("head_sha"),
            base_branch: text("base_branch"),
            id,
        };
        self.last.insert((repo.to_owned(), number), last);
    }

    /// The news `pull` of `repo` makes now, oldest first: the end of a conflict once it
    /// reads `MERGEABLE` or has another base, then a conflict when one starts or moves to a new
    /// head. Each name holds the id of the news before it, so a conflict that returns after an end
    /// publishes again, under the same id after a restart. Then a change of its draft state.
    pub(super) fn news(&self, repo: &str, pull: &Pull) -> Vec<News> {
        let mut news = Vec::new();
        if !pull.is_open() {
            return news;
        }
        news.extend(self.drafts.news(repo, pull));
        let last = self.last.get(&(repo.to_owned(), pull.number));
        let mut before = last.map_or_else(|| "none".to_owned(), |last| last.id.to_string());
        let mut conflict = last.filter(|last| last.conflict);
        let tip = pull.base_tip().map(str::to_owned);
        let mergeable = pull.mergeable();
        if conflict.is_some_and(|last| {
            mergeable == Some("MERGEABLE") || last.base_branch != pull.base_ref_name
        }) {
            let name = format!(
                "github:{repo}:pulls/{}:conflict-ended:{before}",
                pull.number
            );
            before = super::id(&name).to_string();
            news.push(News {
                kind: CONFLICT_ENDED,
                name,
                base_sha: tip.clone(),
                draft: None,
            });
            conflict = None;
        }
        let moved = conflict.is_none_or(|last| last.head != pull.head_ref_oid);
        if let (Some("CONFLICTING"), Some(tip), true) = (mergeable, tip, moved) {
            news.push(News {
                kind: CONFLICTED,
                name: format!(
                    "github:{repo}:pulls/{}:conflicts:{}:after:{before}",
                    pull.number, pull.head_ref_oid
                ),
                base_sha: Some(tip),
                draft: None,
            });
        }
        news
    }
}

impl News {
    /// Sets the news's own fields on `data`, an event on its pull request.
    pub(super) fn fields(&self, data: &mut Value) {
        match self.draft {
            Some(draft) => data["draft"] = json!(draft),
            None => data["base_sha"] = json!(self.base_sha),
        }
    }
}
