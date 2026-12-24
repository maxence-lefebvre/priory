//! The deployments of each environment that a deploy hold watches: one conditional request a poll
//! per environment, a status read per deployment that changed, and a compare per watched commit
//! and deployed commit. It publishes one event per deployment and state, and one when a commit is
//! first watched while it is already live.

use super::gh::{self, Conditional};
use super::{Watch, id, publish};
use crate::log::Log;
use herdr_bus::{Message, Timestamp};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub const STATUS: &str = "github.deployment.status";
pub const LIVE: &str = "github.deployment.live";
pub const UNREADABLE: &str = "github.deployment.unreadable";

/// The newest deployments of an environment each poll reads.
const PAGE: &str = "per_page=10";
/// A deployment's statuses, newest first: enough to find its success under a later `inactive`.
const STATUSES: &str = "per_page=10";
/// The states a deployment can end in; any other is still on its way.
const SETTLED: [&str; 4] = ["success", "failure", "error", "inactive"];

/// One deployment as the list gives it.
#[derive(Clone, Deserialize)]
pub(super) struct Listed {
    id: i64,
    sha: String,
    #[serde(rename = "ref")]
    reference: String,
    updated_at: String,
}

#[derive(Deserialize)]
pub(super) struct Status {
    state: String,
    created_at: String,
}

#[derive(Deserialize)]
struct Compare {
    status: String,
}

/// GitHub's answers the poll needs. `Gh` asks `gh`; a test answers from a script.
pub(super) trait Api {
    /// The newest deployments of `environment`, or GitHub's 304 for `etag`.
    fn deployments(
        &mut self,
        repo: &str,
        environment: &str,
        etag: Option<&str>,
    ) -> Result<Conditional<Vec<Listed>>, String>;
    /// A deployment's statuses, newest first.
    fn statuses(&mut self, repo: &str, deployment: i64) -> Result<Vec<Status>, String>;
    /// The compare status of `base...head`: `ahead`, `identical`, `behind` or `diverged`.
    fn compare(&mut self, repo: &str, base: &str, head: &str) -> Result<String, String>;
    /// Reads the environment, failing with GitHub's 404 when it does not exist.
    fn environment(&mut self, repo: &str, environment: &str) -> Result<(), String>;
}

/// The `Api` of `gh api`.
pub(super) struct Gh;

impl Api for Gh {
    fn deployments(
        &mut self,
        repo: &str,
        environment: &str,
        etag: Option<&str>,
    ) -> Result<Conditional<Vec<Listed>>, String> {
        let filter = format!("environment={environment}");
        let fields = ["-X", "GET", "-f", &filter, "-f", PAGE];
        gh::conditional(&format!("repos/{repo}/deployments"), &fields, etag)
    }

    fn statuses(&mut self, repo: &str, deployment: i64) -> Result<Vec<Status>, String> {
        let path = format!("repos/{repo}/deployments/{deployment}/statuses");
        gh::gh(&path, &["-X", "GET", "-f", STATUSES])
    }

    fn compare(&mut self, repo: &str, base: &str, head: &str) -> Result<String, String> {
        let path = format!("repos/{repo}/compare/{base}...{head}");
        gh::gh::<Compare>(&path, &["-X", "GET", "-f", "per_page=1"]).map(|compare| compare.status)
    }

    fn environment(&mut self, repo: &str, environment: &str) -> Result<(), String> {
        let path = format!(
            "repos/{repo}/environments/{}",
            super::pulls::encoded(environment)
        );
        gh::gh::<serde_json::Value>(&path, &[]).map(drop)
    }
}

/// A deployment's newest state, the time of that state and of its success, if it had one.
#[derive(Clone)]
struct State {
    state: String,
    time: String,
    succeeded: Option<String>,
}

/// What the intake remembers between polls, for the life of the process.
#[derive(Default)]
pub(super) struct Deployments {
    /// The `ETag` and deployments of each repository and environment's last fresh list.
    lists: HashMap<(String, String), (Option<String>, Vec<Listed>)>,
    /// Each deployment's state, by repository and id, with the `updated_at` it was read at.
    states: HashMap<(String, i64), (String, State)>,
    /// Whether a deployed commit contains a watched one, by repository, watched and deployed sha.
    contains: HashMap<(String, String, String), bool>,
    /// The watched commits already asked whether they were live when first watched.
    asked: HashSet<(String, String, String)>,
    /// Whether an environment exists, once an empty list made the intake ask.
    exists: HashMap<(String, String), bool>,
    /// The deployment states published while the intake runs.
    published: HashSet<String>,
}

/// The repository, environment and commit of a deploy hold's watch,
/// `github:<owner/name>@deploy:<environment>:<sha>`.
pub(super) fn parse(resource: &str) -> Option<(&str, &str, &str)> {
    let (repo, rest) = resource.strip_prefix("github:")?.split_once("@deploy:")?;
    let (environment, sha) = rest.rsplit_once(':')?;
    let hex = (7..=40).contains(&sha.len()) && sha.chars().all(|c| c.is_ascii_hexdigit());
    (repo.contains('/') && !environment.is_empty() && hex).then_some((repo, environment, sha))
}

impl Deployments {
    /// Polls every environment `watching` names and publishes what changed. Returns the errors of
    /// the environments that failed for another reason than access.
    pub(super) fn poll(
        &mut self,
        bus: &dyn Log,
        api: &mut dyn Api,
        watching: &[Watch],
        now: Timestamp,
    ) -> Result<Vec<String>, String> {
        let mut environments: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
        for watch in watching {
            if let Some((repo, environment, sha)) = parse(&watch.resource) {
                environments
                    .entry((repo.to_owned(), environment.to_owned()))
                    .or_default()
                    .insert(sha.to_ascii_lowercase());
            }
        }
        let mut errors = Vec::new();
        for ((repo, environment), shas) in environments {
            match self.environment(bus, api, &repo, &environment, &shas, now) {
                Ok(()) => {}
                Err(Read::Unreadable(why)) => {
                    publish(bus, &unreadable(&repo, &environment, &why, now))?
                }
                Err(Read::Failed(error)) => errors.push(error),
                Err(Read::Publish(error)) => return Err(error),
            }
        }
        Ok(errors)
    }

    fn environment(
        &mut self,
        bus: &dyn Log,
        api: &mut dyn Api,
        repo: &str,
        environment: &str,
        shas: &BTreeSet<String>,
        now: Timestamp,
    ) -> Result<(), Read> {
        let key = (repo.to_owned(), environment.to_owned());
        let etag = self.lists.get(&key).and_then(|(etag, _)| etag.clone());
        match api
            .deployments(repo, environment, etag.as_deref())
            .map_err(Read::of)?
        {
            Conditional::Fresh { etag, body } => {
                self.lists.insert(key.clone(), (etag, body));
            }
            Conditional::NotModified => {}
        }
        let listed = self
            .lists
            .get(&key)
            .map(|(_, listed)| listed.clone())
            .unwrap_or_default();
        if listed.is_empty() && !self.exist(api, repo, environment)? {
            return Err(Read::Unreadable(format!(
                "{repo} has no environment {environment}"
            )));
        }
        let mut read: Vec<(Listed, State)> = Vec::new();
        for deployment in &listed {
            if let Some(state) = self.state(api, repo, deployment)? {
                read.push((deployment.clone(), state));
            }
        }
        // Oldest first, so the inbox holds them in the order they happened.
        for (deployment, state) in read.iter().rev() {
            let name = format!("{STATUS}:{repo}:{}:{}", deployment.id, state.state);
            if self.published.contains(&name) {
                continue;
            }
            let mut contains = Vec::new();
            if matches!(state.state.as_str(), "success" | "inactive") {
                for sha in shas {
                    if self.contains(api, repo, sha, &deployment.sha)? {
                        contains.push(sha.clone());
                    }
                }
            }
            let data = json!({
                "repo": repo, "environment": environment, "deployment": deployment.id,
                "ref": deployment.reference, "sha": deployment.sha, "state": state.state,
                "time": state.time, "succeeded": state.succeeded, "contains": contains,
            });
            publish(
                bus,
                &message(STATUS, &name, repo, environment, data, &state.time, now),
            )
            .map_err(Read::Publish)?;
            self.published.insert(name);
        }
        for sha in shas {
            let asked = (repo.to_owned(), environment.to_owned(), sha.clone());
            if !self.asked.insert(asked) {
                continue;
            }
            self.live(bus, api, repo, environment, sha, &read, now)?;
        }
        Ok(())
    }

    /// Publishes that `sha` is live, when the newest success of `read` contains it, since the
    /// oldest success of the run of newest ones that each contain it.
    #[allow(clippy::too_many_arguments)]
    fn live(
        &mut self,
        bus: &dyn Log,
        api: &mut dyn Api,
        repo: &str,
        environment: &str,
        sha: &str,
        read: &[(Listed, State)],
        now: Timestamp,
    ) -> Result<(), Read> {
        let candidates: Vec<&(Listed, State)> = read
            .iter()
            .filter(|(_, state)| matches!(state.state.as_str(), "success" | "inactive"))
            .collect();
        let Some((top, top_state)) = candidates.first() else {
            return Ok(());
        };
        if top_state.state != "success" {
            return Ok(());
        }
        let mut since = None;
        for (deployment, state) in &candidates {
            if !self.contains(api, repo, sha, &deployment.sha)? {
                break;
            }
            since = state.succeeded.clone().or(since);
        }
        let Some(since) = since else {
            return Ok(());
        };
        let name = format!("{LIVE}:{repo}:{environment}:{sha}:{}", top.id);
        let data = json!({
            "repo": repo, "environment": environment, "commit": sha, "deployment": top.id,
            "ref": top.reference, "sha": top.sha, "time": since,
        });
        publish(
            bus,
            &message(LIVE, &name, repo, environment, data, &since, now),
        )
        .map_err(Read::Publish)
    }

    /// The settled state of `deployment`, read again only when its `updated_at` moved.
    fn state(
        &mut self,
        api: &mut dyn Api,
        repo: &str,
        deployment: &Listed,
    ) -> Result<Option<State>, Read> {
        let key = (repo.to_owned(), deployment.id);
        if let Some((updated, state)) = self.states.get(&key)
            && *updated == deployment.updated_at
        {
            return Ok(Some(state.clone()));
        }
        let statuses = api.statuses(repo, deployment.id).map_err(Read::of)?;
        let Some(newest) = statuses.first() else {
            return Ok(None);
        };
        if !SETTLED.contains(&newest.state.as_str()) {
            return Ok(None);
        }
        let state = State {
            state: newest.state.clone(),
            time: newest.created_at.clone(),
            succeeded: statuses
                .iter()
                .find(|status| status.state == "success")
                .map(|status| status.created_at.clone()),
        };
        self.states
            .insert(key, (deployment.updated_at.clone(), state.clone()));
        Ok(Some(state))
    }

    /// Whether the deployed commit `deployed` contains `sha`. A commit GitHub does not know
    /// contains nothing.
    fn contains(
        &mut self,
        api: &mut dyn Api,
        repo: &str,
        sha: &str,
        deployed: &str,
    ) -> Result<bool, Read> {
        let key = (repo.to_owned(), sha.to_owned(), deployed.to_owned());
        if let Some(known) = self.contains.get(&key) {
            return Ok(*known);
        }
        let held = if deployed.to_ascii_lowercase().starts_with(sha) {
            true
        } else {
            match api.compare(repo, sha, deployed) {
                Ok(status) => ["ahead", "identical"].contains(&status.as_str()),
                Err(error) if error.contains("(HTTP 404)") || error.contains("(HTTP 422)") => false,
                Err(error) => return Err(Read::of(error)),
            }
        };
        self.contains.insert(key, held);
        Ok(held)
    }

    /// Whether `environment` exists in `repo`, asked once while the intake runs.
    fn exist(&mut self, api: &mut dyn Api, repo: &str, environment: &str) -> Result<bool, Read> {
        let key = (repo.to_owned(), environment.to_owned());
        if let Some(known) = self.exists.get(&key) {
            return Ok(*known);
        }
        let exists = match api.environment(repo, environment) {
            Ok(()) => true,
            Err(error) if error.contains("(HTTP 404)") => false,
            Err(error) => return Err(Read::of(error)),
        };
        self.exists.insert(key, exists);
        Ok(exists)
    }
}

/// Why an environment's read stopped.
enum Read {
    /// GitHub refused it: a missing repository or a token that may not read deployments.
    Unreadable(String),
    /// Any other failure, which the next poll tries again.
    Failed(String),
    /// A publish failed, which ends the intake.
    Publish(String),
}

impl Read {
    fn of(error: String) -> Read {
        if ["(HTTP 403)", "(HTTP 404)", "(HTTP 401)"]
            .iter()
            .any(|code| error.contains(code))
        {
            Read::Unreadable(error)
        } else {
            Read::Failed(error)
        }
    }
}

fn message(
    kind: &str,
    name: &str,
    repo: &str,
    environment: &str,
    data: serde_json::Value,
    time: &str,
    now: Timestamp,
) -> Message {
    let time = time.parse().unwrap_or(now);
    Message::new(kind, data)
        .id(id(name))
        .subject(format!("{repo}@{environment}"))
        .time(time)
        .link(
            "deployments",
            format!("https://github.com/{repo}/deployments"),
        )
}

/// Says that `environment` of `repo` cannot be read, once a UTC day while it stays so.
fn unreadable(repo: &str, environment: &str, why: &str, now: Timestamp) -> Message {
    let day = now.strftime("%Y-%m-%d").to_string();
    let name = format!("{UNREADABLE}:{repo}:{environment}:{day}");
    let at = now.to_string();
    let data = json!({ "repo": repo, "environment": environment, "error": why, "time": at });
    message(UNREADABLE, &name, repo, environment, data, &at, now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use herdr_bus::Bus;
    use proptest::prelude::*;

    /// GitHub as a test scripts it, counting each call.
    #[derive(Default)]
    struct Fake {
        /// The list, its ETag, and an error to answer instead.
        listed: Vec<serde_json::Value>,
        etag: Option<String>,
        list_error: Option<String>,
        /// Each deployment's statuses, newest first.
        statuses: HashMap<i64, Vec<(String, String)>>,
        /// The deployed shas that contain the watched commit.
        holding: HashSet<String>,
        environment_exists: bool,
        calls: BTreeMap<&'static str, u32>,
    }

    impl Api for Fake {
        fn deployments(
            &mut self,
            _: &str,
            _: &str,
            etag: Option<&str>,
        ) -> Result<Conditional<Vec<Listed>>, String> {
            *self.calls.entry("deployments").or_default() += 1;
            if let Some(error) = &self.list_error {
                return Err(error.clone());
            }
            if etag.is_some() && etag == self.etag.as_deref() {
                return Ok(Conditional::NotModified);
            }
            let body = serde_json::from_value(json!(self.listed)).unwrap();
            Ok(Conditional::Fresh {
                etag: self.etag.clone(),
                body,
            })
        }

        fn statuses(&mut self, _: &str, deployment: i64) -> Result<Vec<Status>, String> {
            *self.calls.entry("statuses").or_default() += 1;
            Ok(self
                .statuses
                .get(&deployment)
                .into_iter()
                .flatten()
                .map(|(state, at)| Status {
                    state: state.clone(),
                    created_at: at.clone(),
                })
                .collect())
        }

        fn compare(&mut self, _: &str, _: &str, head: &str) -> Result<String, String> {
            *self.calls.entry("compare").or_default() += 1;
            Ok(if self.holding.contains(head) {
                "ahead"
            } else {
                "behind"
            }
            .to_owned())
        }

        fn environment(&mut self, repo: &str, environment: &str) -> Result<(), String> {
            *self.calls.entry("environment").or_default() += 1;
            match self.environment_exists {
                true => Ok(()),
                false => Err(format!(
                    "gh api repos/{repo}/environments/{environment} failed: Not Found (HTTP 404)"
                )),
            }
        }
    }

    const C: &str = "18e5f79";

    fn deployment(id: i64, reference: &str, sha: &str, updated: &str) -> serde_json::Value {
        json!({ "id": id, "sha": sha, "ref": reference, "updated_at": updated, "environment": "production" })
    }

    fn watching(shas: &[&str]) -> Vec<Watch> {
        shas.iter()
            .map(|sha| Watch {
                resource: format!("github:acme/shop@deploy:production:{sha}"),
                since: "2026-12-20T00:00:00Z".parse().unwrap(),
                rank: 0,
                runbook: false,
            })
            .collect()
    }

    struct Poller {
        dir: std::path::PathBuf,
        bus: Bus,
        deployments: Deployments,
    }

    impl Poller {
        fn new(name: &str) -> Poller {
            let dir = std::env::temp_dir()
                .join(format!("priory-deployments-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let bus = Bus::open(&dir.join("bus.db")).unwrap();
            bus.declare(&super::super::output()).unwrap();
            Poller {
                dir,
                bus,
                deployments: Deployments::default(),
            }
        }

        fn poll(&mut self, fake: &mut Fake, shas: &[&str]) -> Vec<String> {
            let now = "2026-12-24T12:00:00Z".parse().unwrap();
            self.deployments
                .poll(&self.bus, fake, &watching(shas), now)
                .unwrap()
        }

        /// The published messages, oldest first, as `type state contains` or `type commit time`.
        fn published(&self) -> Vec<String> {
            let mut messages = Log::messages(&self.bus, super::super::OUTPUT, None, 100).unwrap();
            messages.reverse();
            messages
                .into_iter()
                .map(|stored| {
                    let data = stored.message.data;
                    match stored.message.kind.as_str() {
                        STATUS => format!(
                            "status {} {} {} {}",
                            data["deployment"],
                            data["state"].as_str().unwrap(),
                            data["ref"].as_str().unwrap(),
                            data["contains"]
                        ),
                        LIVE => format!(
                            "live {} {} {}",
                            data["commit"].as_str().unwrap(),
                            data["deployment"],
                            data["time"].as_str().unwrap()
                        ),
                        kind => format!("{kind} {}", data["error"].as_str().unwrap_or_default()),
                    }
                })
                .collect()
        }
    }

    impl Drop for Poller {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn fake() -> Fake {
        Fake {
            listed: vec![
                deployment(13, "v2.0.0", "ccc", "2026-12-23T10:00:05Z"),
                deployment(12, "main", "bbb", "2026-12-22T10:00:05Z"),
                deployment(11, "aaa", "aaa", "2026-12-21T10:00:05Z"),
            ],
            etag: Some("W/\"1\"".to_owned()),
            statuses: HashMap::from([
                (
                    13,
                    vec![("failure".to_owned(), "2026-12-23T10:00:05Z".to_owned())],
                ),
                (
                    12,
                    vec![("success".to_owned(), "2026-12-22T10:00:05Z".to_owned())],
                ),
                (
                    11,
                    vec![
                        ("inactive".to_owned(), "2026-12-22T10:00:06Z".to_owned()),
                        ("success".to_owned(), "2026-12-21T10:00:05Z".to_owned()),
                    ],
                ),
            ]),
            holding: HashSet::from(["bbb".to_owned()]),
            environment_exists: true,
            ..Fake::default()
        }
    }

    #[test]
    fn each_settled_deployment_publishes_once_and_a_commit_already_live_says_since_when() {
        let mut poller = Poller::new("settled");
        let mut fake = fake();

        poller.poll(&mut fake, &[C]);
        poller.poll(&mut fake, &[C]);

        assert_eq!(
            poller.published(),
            [
                "status 11 inactive aaa []",
                "status 12 success main [\"18e5f79\"]",
                "status 13 failure v2.0.0 []",
                "live 18e5f79 12 2026-12-22T10:00:05Z",
            ]
        );
        // The second poll's list is a 304, so it reads no status and compares nothing again.
        assert_eq!(fake.calls["deployments"], 2);
        assert_eq!(fake.calls["statuses"], 3);
        assert_eq!(fake.calls["compare"], 2);
    }

    #[test]
    fn a_changed_list_reads_only_the_deployments_whose_updated_at_moved() {
        let mut poller = Poller::new("changed");
        let mut fake = fake();
        poller.poll(&mut fake, &[C]);
        fake.etag = Some("W/\"2\"".to_owned());
        fake.listed
            .insert(0, deployment(14, "v2.0.1", "ddd", "2026-12-24T09:00:05Z"));
        fake.statuses.insert(
            14,
            vec![("success".to_owned(), "2026-12-24T09:00:05Z".to_owned())],
        );
        fake.listed[2] = deployment(12, "main", "bbb", "2026-12-24T09:00:06Z");
        fake.statuses.get_mut(&12).unwrap().insert(
            0,
            ("inactive".to_owned(), "2026-12-24T09:00:06Z".to_owned()),
        );

        poller.poll(&mut fake, &[C]);

        let published = poller.published();
        assert_eq!(
            published[4..],
            [
                "status 12 inactive main [\"18e5f79\"]",
                "status 14 success v2.0.1 []"
            ]
        );
        assert_eq!(fake.calls["statuses"], 5);
    }

    #[test]
    fn a_pending_deployment_publishes_nothing_until_it_settles() {
        let mut poller = Poller::new("pending");
        let mut fake = Fake {
            listed: vec![deployment(20, "main", "bbb", "2026-12-24T09:00:00Z")],
            statuses: HashMap::from([(
                20,
                vec![("in_progress".to_owned(), "2026-12-24T09:00:00Z".to_owned())],
            )]),
            holding: HashSet::from(["bbb".to_owned()]),
            ..Fake::default()
        };
        poller.poll(&mut fake, &[C]);
        assert!(poller.published().is_empty());
    }

    #[test]
    fn an_environment_that_cannot_be_read_says_why_once_a_day() {
        let mut poller = Poller::new("unreadable");
        let mut missing = Fake::default();
        poller.poll(&mut missing, &[C]);
        poller.poll(&mut missing, &[C]);
        let mut refused = Fake {
            list_error: Some("gh api repos/acme/shop/deployments failed: Resource not accessible by personal access token (HTTP 403)".to_owned()),
            ..Fake::default()
        };
        let mut other = Poller::new("refused");
        other.poll(&mut refused, &[C]);
        let mut failing = Fake {
            list_error: Some("gh api repos/acme/shop/deployments timed out after 300s".to_owned()),
            ..Fake::default()
        };
        let errors = Poller::new("failing").poll(&mut failing, &[C]);

        assert_eq!(
            poller.published(),
            ["github.deployment.unreadable acme/shop has no environment production"]
        );
        assert_eq!(missing.calls["environment"], 1);
        assert!(
            other.published()[0].contains("(HTTP 403)"),
            "{:?}",
            other.published()
        );
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn a_deploy_watch_names_its_repository_environment_and_commit() {
        assert_eq!(
            parse("github:acme/shop@deploy:production:18e5f79"),
            Some(("acme/shop", "production", "18e5f79"))
        );
        assert_eq!(
            parse("github:acme/shop@deploy:eu:west:18e5f79"),
            Some(("acme/shop", "eu:west", "18e5f79"))
        );
        assert_eq!(parse("github:acme/shop@priory/7"), None);
        assert_eq!(parse("github:acme/shop#7"), None);
        assert_eq!(parse("github:acme/shop@deploy:production:main"), None);
    }

    proptest! {
        #[test]
        fn any_resource_parses_or_refuses_without_panicking(resource in ".{0,80}") {
            let _ = parse(&resource);
            let _ = parse(&format!("github:{resource}"));
            let _ = parse(&format!("github:o/n@deploy:{resource}"));
        }

        #[test]
        fn any_deployments_page_parses_or_refuses_without_panicking(page in crate::intake::fuzz::json_value()) {
            let _ = serde_json::from_value::<Vec<Listed>>(page.clone());
            let _ = serde_json::from_value::<Vec<Status>>(page.clone());
            let _ = serde_json::from_value::<Compare>(page);
        }
    }
}
