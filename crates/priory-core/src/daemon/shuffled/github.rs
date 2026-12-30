//! A fake GitHub: branch heads, pull requests, their checks at each head, and the events the intake
//! would publish about them.

use herdr_bus::Message;
use serde_json::json;
use std::collections::BTreeMap;

pub(super) const REPO: &str = "owner/repo";

/// The checks every head runs.
pub(super) const CHECKS: [&str; 2] = ["build", "test"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum State {
    Open,
    Merged,
    Closed,
}

pub(super) struct Pull {
    pub(super) number: u64,
    pub(super) task: i64,
    pub(super) branch: String,
    pub(super) base: String,
    /// Every head it had, oldest first; the last is its head.
    pub(super) heads: Vec<String>,
    pub(super) state: State,
}

impl Pull {
    pub(super) fn head(&self) -> &str {
        self.heads.last().expect("a pull request has a head")
    }

    pub(super) fn resource(&self) -> String {
        crate::route::pull_request(REPO, self.number)
    }
}

#[derive(Default)]
pub(super) struct GitHub {
    pub(super) branches: BTreeMap<String, String>,
    pub(super) pulls: Vec<Pull>,
    /// The newest conclusion of each check at each commit.
    pub(super) checks: BTreeMap<String, BTreeMap<&'static str, &'static str>>,
    shas: u64,
    ids: u64,
}

impl GitHub {
    /// A new commit on `branch`, which moves its open pull request's head too.
    pub(super) fn push(&mut self, branch: &str) -> String {
        let sha = self.commit();
        self.branches.insert(branch.to_owned(), sha.clone());
        for pull in &mut self.pulls {
            if pull.branch == branch && pull.state == State::Open {
                pull.heads.push(sha.clone());
            }
        }
        sha
    }

    /// A new commit that no branch on GitHub holds yet.
    pub(super) fn commit(&mut self) -> String {
        self.shas += 1;
        format!("{:07x}{:033x}", self.shas, 0xc0ffee_u64)
    }

    /// The open pull request of `branch`, or a new one on `base`, at the branch's head.
    pub(super) fn open(&mut self, task: i64, branch: &str, base: &str) -> Option<&Pull> {
        let head = self.branches.get(branch)?.clone();
        let at = match self
            .pulls
            .iter()
            .position(|pull| pull.branch == branch && pull.state == State::Open)
        {
            Some(at) => at,
            None => {
                let number = 7 + self.pulls.len() as u64;
                self.pulls.push(Pull {
                    number,
                    task,
                    branch: branch.to_owned(),
                    base: base.to_owned(),
                    heads: vec![head.clone()],
                    state: State::Open,
                });
                self.pulls.len() - 1
            }
        };
        let pull = &mut self.pulls[at];
        if pull.head() != head {
            pull.heads.push(head);
        }
        Some(&self.pulls[at])
    }

    /// The `pull`-th open pull request of `task`, modulo how many it has open, else its newest.
    pub(super) fn pick(&self, task: i64, pull: u8) -> Option<usize> {
        let of: Vec<usize> = (0..self.pulls.len())
            .filter(|&at| self.pulls[at].task == task && self.pulls[at].state == State::Open)
            .collect();
        if of.is_empty() {
            return (0..self.pulls.len())
                .rev()
                .find(|&at| self.pulls[at].task == task);
        }
        (!of.is_empty()).then(|| of[usize::from(pull) % of.len()])
    }

    /// Whether every check at `sha` passed.
    pub(super) fn green(&self, sha: &str) -> bool {
        let checks = self.checks.get(sha);
        CHECKS.iter().all(|name| {
            checks
                .and_then(|checks| checks.get(name))
                .is_some_and(|conclusion| priory_intake::intake::PASSING.contains(conclusion))
        })
    }

    /// Check `name` of pull request `at` concludes at `sha`, and the event the intake publishes.
    pub(super) fn conclude(
        &mut self,
        at: usize,
        sha: &str,
        name: &'static str,
        conclusion: &'static str,
    ) -> Message {
        let checks = self.checks.entry(sha.to_owned()).or_default();
        checks.insert(name, conclusion);
        let failing = checks.values().filter(|&&found| found == "failure").count();
        // As the intake counts them: a check whose only run was cancelled is pending too.
        let cancelled = checks
            .values()
            .filter(|&&found| found == "cancelled")
            .count();
        let pending = CHECKS
            .iter()
            .filter(|name| !checks.contains_key(*name))
            .count()
            + cancelled;
        let id = self.id();
        let mut message = self.event(
            at,
            priory_intake::intake::CHECKED,
            json!({ "name": name, "conclusion": conclusion, "status": "completed",
                "pending": pending, "failing": failing, "cancelled": cancelled,
                "app": "github-actions", "origin": "ci.yml",
                "url": format!("https://github.com/{REPO}/runs/{id}"), "github_id": id }),
        );
        message.data["head_sha"] = json!(sha);
        message
    }

    pub(super) fn comment(&mut self, at: usize) -> Message {
        let id = self.id();
        self.event(
            at,
            priory_intake::intake::COMMENTED,
            json!({ "actor": "ana", "body": "One more thing.", "github_id": id,
                "url": format!("https://github.com/{REPO}/pull/1#issuecomment-{id}") }),
        )
    }

    pub(super) fn close(&mut self, at: usize, merged: bool) -> Message {
        self.pulls[at].state = match merged {
            true => State::Merged,
            false => State::Closed,
        };
        let id = self.id();
        self.event(
            at,
            priory_intake::intake::PR_CLOSED,
            json!({ "merged": merged, "github_id": id }),
        )
    }

    /// A new id, as GitHub gives each event.
    pub(super) fn id(&mut self) -> u64 {
        self.ids += 1;
        self.ids
    }

    /// An event of pull request `at` at its head, with `extra` fields.
    fn event(&self, at: usize, kind: &str, extra: serde_json::Value) -> Message {
        let pull = &self.pulls[at];
        let mut data = json!({
            "repo": REPO,
            "pull_request": pull.number,
            "head_branch": pull.branch,
            "head_sha": pull.head(),
            "base_branch": pull.base,
        });
        data.as_object_mut()
            .expect("an object")
            .extend(extra.as_object().expect("an object").clone());
        Message::new(kind, data).subject(format!("{REPO}#{}", pull.number))
    }
}
