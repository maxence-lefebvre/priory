//! The deployments of each environment that a deploy hold watches: one conditional request a poll
//! per environment, a status read per deployment that changed, and a compare per watched commit
//! and deployed commit. It publishes one event per deployment, state and status time, one when a
//! commit is first watched while it is already live, and one when what it read of an environment
//! changed: its first good read, a read after it was unreadable, or a new set of unknown commits.

mod causes;

use super::gh::{self, Conditional};
use super::{Watch, id, publish};
use crate::log::Log;
use causes::{Cause, Environments};
use herdr_bus::{Message, Timestamp};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub const STATUS: &str = "github.deployment.status";
pub const LIVE: &str = "github.deployment.live";
pub const UNREADABLE: &str = "github.deployment.unreadable";
pub const READ: &str = "github.deployment.read";

/// The newest deployments of an environment each poll reads.
const PAGE: &str = "per_page=10";
/// A deployment's statuses, newest first: enough to find its success under a later `inactive`.
const STATUSES: &str = "per_page=10";
/// A repository's environments: one page, so an event names at most 100.
const ENVIRONMENTS_PAGE: &str = "per_page=100";
/// How long the intake trusts what it read of a repository's environments.
const ENVIRONMENTS_SECONDS: i64 = 3600;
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
    /// The first page of the repository's environments.
    fn environments(&mut self, repo: &str) -> Result<Environments, String>;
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

    fn environments(&mut self, repo: &str) -> Result<Environments, String> {
        let path = format!("repos/{repo}/environments");
        gh::gh(&path, &["-X", "GET", "-f", ENVIRONMENTS_PAGE])
    }
}

/// An environment that turned unreadable: since when, whether it still is, how many times it
/// turned so while the intake runs, and the UTC day and cause it last said. A restart continues
/// the outage the output's newest event of the environment says.
#[derive(Default)]
struct Outage {
    since: String,
    open: bool,
    turns: u32,
    said: String,
    cause: String,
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
    /// Each deployment's settled state, or `None` while it is on its way, by repository and id,
    /// with the `updated_at` it was read at.
    states: HashMap<(String, i64), (String, Option<State>)>,
    /// Whether a deployed commit contains a watched one, by repository, watched and deployed sha.
    contains: HashMap<(String, String, String), bool>,
    /// The watched commits already asked whether they were live when first watched.
    asked: HashSet<(String, String, String)>,
    /// Whether an environment exists, once an empty list made the intake ask, and when it asked.
    exists: HashMap<(String, String), (bool, Timestamp)>,
    /// Each repository's environments, or `None` when GitHub refused them, and when it read them.
    environments: HashMap<String, (Timestamp, Option<Environments>)>,
    /// The watched commits GitHub's compare does not know, by repository.
    unknown: HashSet<(String, String)>,
    /// The watched commits a compare answered, by repository: GitHub knows them.
    known: HashSet<(String, String)>,
    /// The unknown commits and the repository's environments each environment's last `read`
    /// event named; absent until a good read, and again once the environment was unreadable.
    reads: HashMap<(String, String), (BTreeSet<String>, Option<Environments>)>,
    /// Each environment's outages while the intake runs.
    outages: HashMap<(String, String), Outage>,
    /// The `read` events published while the intake runs, so two in one second stay two.
    reads_published: u64,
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
    /// What the output's newest `unreadable` or `read` event of each environment says, back as
    /// far as the intake reads it at a start: an outage to continue, or the unknown commits read.
    pub(super) fn read_back(bus: &dyn Log) -> Result<Self, String> {
        let mut deployments = Deployments::default();
        let news = super::lately(bus, |message| {
            [UNREADABLE, READ].contains(&message.kind.as_str())
        })?;
        for message in news {
            let data = &message.data;
            let (Some(repo), Some(environment)) =
                (data["repo"].as_str(), data["environment"].as_str())
            else {
                continue;
            };
            let key = (repo.to_owned(), environment.to_owned());
            if deployments.outages.contains_key(&key) || deployments.reads.contains_key(&key) {
                continue;
            }
            let text = |field: &str| data[field].as_str().unwrap_or_default().to_owned();
            if message.kind == READ {
                let unknown = data["unknown"].as_array().into_iter().flatten();
                let unknown = unknown.filter_map(|sha| sha.as_str().map(str::to_owned));
                let said = (unknown.collect(), Environments::said(data));
                deployments.reads.insert(key, said);
                continue;
            }
            let said = text("time").get(..10).unwrap_or_default().to_owned();
            let since = data["since"]
                .as_str()
                .map_or_else(|| text("time"), str::to_owned);
            let outage = Outage {
                since,
                open: true,
                turns: 0,
                said,
                cause: text("cause"),
            };
            deployments.outages.insert(key, outage);
        }
        Ok(deployments)
    }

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
        // A commit watched again later is asked again whether it is live.
        self.asked.retain(|(repo, environment, sha)| {
            environments
                .get(&(repo.clone(), environment.clone()))
                .is_some_and(|shas| shas.contains(sha))
        });
        let mut errors = Vec::new();
        for ((repo, environment), shas) in environments {
            match self.environment(bus, api, &repo, &environment, &shas, now) {
                Ok(()) => {
                    if let Some(outage) = self.outages.get_mut(&(repo.clone(), environment.clone()))
                    {
                        outage.open = false;
                    }
                    let environments = self.environments_of(api, &repo, now);
                    self.read(bus, &repo, &environment, &shas, environments, now)
                        .map_err(|error| error.to_string())?
                }
                Err(Read::Unreadable(cause, why)) => {
                    let key = (repo.clone(), environment.clone());
                    self.reads.remove(&key);
                    let environments = match cause {
                        Cause::Environment => self.environments_of(api, &repo, now),
                        _ => None,
                    };
                    let outage = self.outages.entry(key).or_default();
                    if !outage.open {
                        outage.open = true;
                        outage.since = now.to_string();
                        outage.turns += 1;
                        outage.said.clear();
                    }
                    let day = now.strftime("%Y-%m-%d").to_string();
                    if outage.said == day && outage.cause == cause.name() {
                        continue;
                    }
                    let name = format!(
                        "{UNREADABLE}:{repo}:{environment}:{}:{}:{day}:{}",
                        outage.since,
                        outage.turns,
                        cause.name()
                    );
                    let mut message =
                        unreadable(&repo, &environment, &why, &outage.since, &name, now);
                    cause.fields(&mut message.data);
                    if let Some(environments) = &environments {
                        environments.fields(&mut message.data);
                    }
                    outage.said = day;
                    outage.cause = cause.name().to_owned();
                    publish(bus, &message)?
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
            .map_err(|error| Read::of(error, causes::DEPLOYMENTS))?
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
        if listed.is_empty() && !self.exist(api, repo, environment, now)? {
            return Err(Read::Unreadable(
                Cause::Environment,
                format!("{repo} has no environment {environment}"),
            ));
        }
        let mut read: Vec<(Listed, State)> = Vec::new();
        for deployment in &listed {
            if let Some(state) = self.state(api, repo, deployment)? {
                read.push((deployment.clone(), state));
            }
        }
        // The current deployment first, then older ones, by success as `live` orders them: the
        // daemon judges after each event, so an older success that holds the commit must never
        // come before the newer one that rolled it back.
        let mut ordered: Vec<&(Listed, State)> = read.iter().collect();
        ordered.sort_by(|(a, a_state), (b, b_state)| {
            let at = |state: &State| {
                state
                    .succeeded
                    .clone()
                    .unwrap_or_else(|| state.time.clone())
            };
            (at(b_state), b.id).cmp(&(at(a_state), a.id))
        });
        for (deployment, state) in ordered {
            let name = format!(
                "{STATUS}:{repo}:{environment}:{}:{}:{}",
                deployment.id, state.state, state.time
            );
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
            if self.asked.contains(&asked) {
                continue;
            }
            self.live(bus, api, repo, environment, sha, &read, now)?;
            self.asked.insert(asked);
        }
        Ok(())
    }

    /// Publishes that the intake read `environment`, on its first good read, the first after it
    /// was unreadable, and whenever the watched commits GitHub does not know or the repository's
    /// environments change.
    fn read(
        &mut self,
        bus: &dyn Log,
        repo: &str,
        environment: &str,
        shas: &BTreeSet<String>,
        environments: Option<Environments>,
        now: Timestamp,
    ) -> Result<(), String> {
        let unknown: BTreeSet<String> = shas
            .iter()
            .filter(|sha| self.unknown.contains(&(repo.to_owned(), (*sha).clone())))
            .cloned()
            .collect();
        let key = (repo.to_owned(), environment.to_owned());
        let said = (unknown, environments);
        if self.reads.get(&key) == Some(&said) {
            return Ok(());
        }
        let at = now.to_string();
        self.reads_published += 1;
        let name = format!("{READ}:{repo}:{environment}:{at}:{}", self.reads_published);
        let mut data =
            json!({ "repo": repo, "environment": environment, "unknown": said.0, "time": at });
        if let Some(environments) = &said.1 {
            environments.fields(&mut data);
        }
        publish(
            bus,
            &message(READ, &name, repo, environment, data, &at, now),
        )?;
        self.reads.insert(key, said);
        Ok(())
    }

    /// Publishes that `sha` is live, when the current deployment of `read` contains it, since the
    /// oldest success of the run of newest ones that each contain it. Deployments count by when
    /// they succeeded, then by id: two jobs of one release can finish in either order. The current
    /// one is the newest whose state is still `success`.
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
        let mut candidates: Vec<&(Listed, State)> = read
            .iter()
            .filter(|(_, state)| matches!(state.state.as_str(), "success" | "inactive"))
            .collect();
        candidates.sort_by(|(a, a_state), (b, b_state)| {
            let at = |state: &State| {
                state
                    .succeeded
                    .clone()
                    .unwrap_or_else(|| state.time.clone())
            };
            (at(b_state), b.id).cmp(&(at(a_state), a.id))
        });
        let Some(current) = candidates
            .iter()
            .position(|(_, state)| state.state == "success")
        else {
            return Ok(());
        };
        let (top, _) = candidates[current];
        let mut since = None;
        for (deployment, state) in &candidates[current..] {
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

    /// The settled state of `deployment`, or `None` while it is on its way, read again only when
    /// its `updated_at` moved.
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
            return Ok(state.clone());
        }
        let statuses = api
            .statuses(repo, deployment.id)
            .map_err(|error| Read::of(error, causes::DEPLOYMENTS))?;
        let state = statuses
            .first()
            .filter(|newest| SETTLED.contains(&newest.state.as_str()))
            .map(|newest| State {
                state: newest.state.clone(),
                time: newest.created_at.clone(),
                succeeded: statuses
                    .iter()
                    .find(|status| status.state == "success")
                    .map(|status| status.created_at.clone()),
            });
        // A deployment that waits for approval keeps its `updated_at`, so it costs one read.
        self.states
            .insert(key, (deployment.updated_at.clone(), state.clone()));
        Ok(state)
    }

    /// Whether the deployed commit `deployed` contains `sha`. A commit GitHub's compare does not
    /// know, as after a squash merge, contains nothing, and the next `read` event names it.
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
                Ok(status) => {
                    let watched = (repo.to_owned(), sha.to_owned());
                    self.unknown.remove(&watched);
                    self.known.insert(watched);
                    ["ahead", "identical"].contains(&status.as_str())
                }
                // A 404 may mean the deployed commit is gone, so a commit once found stays known.
                Err(error) if error.contains("(HTTP 404)") || error.contains("(HTTP 422)") => {
                    let watched = (repo.to_owned(), sha.to_owned());
                    if !self.known.contains(&watched) {
                        self.unknown.insert(watched);
                    }
                    false
                }
                Err(error) => return Err(Read::of(error, causes::CONTENTS)),
            }
        };
        self.contains.insert(key, held);
        Ok(held)
    }

    /// Whether `environment` exists in `repo`: asked once while the intake runs, and again an
    /// hour after it did not, since a person may create it.
    fn exist(
        &mut self,
        api: &mut dyn Api,
        repo: &str,
        environment: &str,
        now: Timestamp,
    ) -> Result<bool, Read> {
        let key = (repo.to_owned(), environment.to_owned());
        if let Some((known, at)) = self.exists.get(&key)
            && (*known || now.as_second() - at.as_second() < ENVIRONMENTS_SECONDS)
        {
            return Ok(*known);
        }
        let exists = match api.environment(repo, environment) {
            Ok(()) => true,
            Err(error) if error.contains("(HTTP 404)") => false,
            Err(error) => return Err(Read::of(error, causes::ENVIRONMENTS)),
        };
        self.exists.insert(key, (exists, now));
        Ok(exists)
    }

    /// The environments of `repo`, read at most once an hour. A refusal leaves them unsaid and
    /// never fails the read.
    fn environments_of(
        &mut self,
        api: &mut dyn Api,
        repo: &str,
        now: Timestamp,
    ) -> Option<Environments> {
        if let Some((at, known)) = self.environments.get(repo)
            && now.as_second() - at.as_second() < ENVIRONMENTS_SECONDS
        {
            return known.clone();
        }
        let known = api.environments(repo).ok();
        self.environments
            .insert(repo.to_owned(), (now, known.clone()));
        known
    }
}

/// Why an environment's read stopped.
enum Read {
    /// GitHub refused it, for this cause. A rate limit is a failure, since a later poll reads it.
    Unreadable(Cause, String),
    /// Any other failure, which the next poll tries again.
    Failed(String),
    /// A publish failed, which ends the intake.
    Publish(String),
}

impl Read {
    /// The read stopped by `error` of a call that needs `permission`.
    fn of(error: String, permission: &'static str) -> Read {
        match Cause::of(&error, permission) {
            Some(cause) => Read::Unreadable(cause, error),
            None => Read::Failed(error),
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

/// Says that `environment` of `repo` cannot be read since `since`, under `name`: once when it
/// turns so, then once a UTC day while it stays so.
fn unreadable(
    repo: &str,
    environment: &str,
    why: &str,
    since: &str,
    name: &str,
    now: Timestamp,
) -> Message {
    let at = now.to_string();
    let data = json!({
        "repo": repo, "environment": environment, "error": why, "since": since, "time": at,
    });
    message(UNREADABLE, name, repo, environment, data, &at, now)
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
        compare_error: Option<String>,
        /// The repository's environments.
        environments: Vec<String>,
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
            if let Some(error) = &self.compare_error {
                return Err(error.clone());
            }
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

        fn environments(&mut self, _: &str) -> Result<Environments, String> {
            *self.calls.entry("environments").or_default() += 1;
            let environments = self.environments.clone();
            Ok(Environments {
                total: environments.len() as u64,
                environments,
            })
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
                        READ => format!("read {}", data["unknown"]),
                        kind => format!("{kind} {}", data["error"].as_str().unwrap_or_default()),
                    }
                })
                .collect()
        }
    }

    impl Poller {
        /// The data of the newest published message.
        fn newest(&self) -> serde_json::Value {
            let messages = Log::messages(&self.bus, super::super::OUTPUT, None, 1).unwrap();
            messages[0].message.data.clone()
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
                "status 13 failure v2.0.0 []",
                "status 12 success main [\"18e5f79\"]",
                "status 11 inactive aaa []",
                "live 18e5f79 12 2026-12-22T10:00:05Z",
                "read []",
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
            published[5..],
            [
                "status 14 success v2.0.1 []",
                "status 12 inactive main [\"18e5f79\"]"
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
        assert_eq!(poller.published(), ["read []"]);
    }

    #[test]
    fn a_commit_github_does_not_know_is_named_by_the_next_read_and_once() {
        let mut poller = Poller::new("unknown");
        let mut fake = fake();
        fake.compare_error = Some(
            "gh api repos/acme/shop/compare/18e5f79...bbb failed: Not Found (HTTP 404)".to_owned(),
        );
        assert!(poller.poll(&mut fake, &[C]).is_empty());
        poller.poll(&mut fake, &[C]);
        let published = poller.published();
        assert_eq!(
            published
                .iter()
                .filter(|one| one.starts_with("read"))
                .collect::<Vec<_>>(),
            ["read [\"18e5f79\"]"]
        );
        assert!(
            !published.iter().any(|one| one.starts_with("live")),
            "{published:?}"
        );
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
        let said = other.newest();
        assert_eq!(
            (&said["cause"], &said["permission"]),
            (&json!("permission"), &json!("Deployments: read"))
        );
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn a_wrong_name_names_the_real_environments_and_is_asked_again_an_hour_later() {
        let mut poller = Poller::new("wrong-name");
        let mut fake = Fake {
            environments: vec!["production-eu".to_owned(), "staging".to_owned()],
            ..Fake::default()
        };
        for minute in [0, 30] {
            poller
                .deployments
                .poll(&poller.bus, &mut fake, &watching(&[C]), at_minute(minute))
                .unwrap();
        }
        let said = poller.newest();
        assert_eq!(said["cause"], "environment");
        assert_eq!(said["environments"], json!(["production-eu", "staging"]));
        assert_eq!(said["environment_count"], 2);
        assert_eq!(fake.calls["environment"], 1);

        fake.environment_exists = true;
        poller
            .deployments
            .poll(&poller.bus, &mut fake, &watching(&[C]), at_minute(61))
            .unwrap();
        assert_eq!(fake.calls["environment"], 2);
        assert_eq!(poller.published().last().unwrap(), "read []");
        assert_eq!(
            poller.newest()["environments"],
            json!(["production-eu", "staging"])
        );
        assert_eq!(fake.calls["environments"], 2, "read once an hour");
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

    fn one(id: i64, sha: &str) -> (serde_json::Value, (i64, Vec<(String, String)>)) {
        let at = format!("2026-12-24T0{}:00:00Z", id % 10);
        (
            deployment(id, "main", sha, &at),
            (id, vec![("success".to_owned(), at)]),
        )
    }

    const B: &str = "bbbbbb1";

    #[test]
    fn a_commit_whose_first_compare_failed_is_asked_again_and_said_live() {
        let mut poller = Poller::new("p-compare");
        let mut fake = fake();
        poller.poll(&mut fake, &[C]);
        fake.compare_error = Some("gh api x timed out after 300s".to_owned());
        let errors = poller.poll(&mut fake, &[C, B]);
        assert_eq!(errors.len(), 1);
        fake.compare_error = None;
        for _ in 0..5 {
            poller.poll(&mut fake, &[C, B]);
        }
        let published = poller.published();
        assert!(
            published.iter().any(|one| one.starts_with("live bbbbbb1")),
            "{published:?}"
        );
    }

    #[test]
    fn a_commit_watched_again_after_a_deploy_is_said_live_from_that_deploy() {
        let mut poller = Poller::new("p-again");
        let mut fake = fake();
        poller.poll(&mut fake, &[C, B]); // both live from 12
        // The hold on B is met; C's hold goes on. 14 deploys, and contains both.
        let (listed, statuses) = one(14, "bbb2");
        fake.holding.insert("bbb2".to_owned());
        fake.listed.insert(0, listed);
        fake.statuses.insert(statuses.0, statuses.1);
        fake.etag = Some("2".to_owned());
        poller.poll(&mut fake, &[C]);
        // A second hold on B.
        for _ in 0..3 {
            poller.poll(&mut fake, &[C, B]);
        }
        let published = poller.published();
        assert!(
            published
                .iter()
                .any(|one| one.contains(" 14 ") && one.contains(B)),
            "{published:#?}"
        );
    }

    #[test]
    fn two_spellings_of_one_environment_each_get_their_events() {
        let mut poller = Poller::new("p-case");
        let mut fake = fake();
        let mut both = watching(&[C]);
        both.extend(watching(&[C]).into_iter().map(|mut one| {
            one.resource = one.resource.replace("production", "Production");
            one
        }));
        let now = "2026-12-24T12:00:00Z".parse().unwrap();
        poller
            .deployments
            .poll(&poller.bus, &mut fake, &both, now)
            .unwrap();
        let (listed, statuses) = one(14, "bbb2");
        fake.holding.insert("bbb2".to_owned());
        fake.listed.insert(0, listed);
        fake.statuses.insert(statuses.0, statuses.1);
        fake.etag = Some("2".to_owned());
        poller
            .deployments
            .poll(&poller.bus, &mut fake, &both, now)
            .unwrap();
        let mut envs: Vec<String> = Log::messages(&poller.bus, super::super::OUTPUT, None, 100)
            .unwrap()
            .into_iter()
            .filter(|one| one.message.data["deployment"] == 14)
            .map(|one| one.message.data["environment"].to_string())
            .collect();
        envs.sort();
        assert_eq!(envs.len(), 2, "{envs:?}");
    }

    #[test]
    fn a_rate_limit_or_a_5xx_fails_the_health_and_never_says_unreadable() {
        let mut poller = Poller::new("p-limit");
        let mut fake = fake();
        poller.poll(&mut fake, &[C]);
        fake.list_error = Some(
            "gh api x failed: gh: API rate limit exceeded for installation (HTTP 403)".to_owned(),
        );
        let errors = poller.poll(&mut fake, &[C]);
        assert_eq!(errors.len(), 1, "a rate limit fails the poll's health");
        fake.list_error =
            Some("gh api x failed: You have exceeded a secondary rate limit (HTTP 403)".to_owned());
        assert_eq!(poller.poll(&mut fake, &[C]).len(), 1);
        fake.list_error = Some("gh api x failed: Bad Gateway (HTTP 502)".to_owned());
        assert_eq!(poller.poll(&mut fake, &[C]).len(), 1);
        fake.list_error = None;
        for _ in 0..5 {
            poller.poll(&mut fake, &[C]);
        }
        let published = poller.published();
        assert!(
            !published.iter().any(|one| one.contains("unreadable")),
            "{published:#?}"
        );
    }

    #[test]
    fn a_deployment_that_waits_for_approval_costs_one_status_read() {
        let mut poller = Poller::new("p-pending");
        let mut fake = Fake {
            etag: Some("1".to_owned()),
            ..Fake::default()
        };
        for id in 20..30 {
            fake.listed
                .push(deployment(id, "main", "bbb", "2026-12-24T09:00:00Z"));
            fake.statuses.insert(
                id,
                vec![("waiting".to_owned(), "2026-12-24T09:00:00Z".to_owned())],
            );
        }
        for _ in 0..60 {
            poller.poll(&mut fake, &[C]);
        }
        assert_eq!(fake.calls["statuses"], 10);
    }

    #[test]
    fn a_deployment_that_turns_active_again_is_published_again() {
        let mut poller = Poller::new("p-react");
        let mut fake = fake();
        poller.poll(&mut fake, &[C]);
        for (n, state) in ["inactive", "success"].iter().enumerate() {
            let at = format!("2026-12-24T09:0{n}:00Z");
            fake.listed[1] = deployment(12, "main", "bbb", &at);
            fake.statuses
                .get_mut(&12)
                .unwrap()
                .insert(0, ((*state).to_owned(), at));
            fake.etag = Some(format!("r{n}"));
            poller.poll(&mut fake, &[C]);
        }
        let published = poller.published();
        assert!(
            published.last().unwrap().contains("12 success"),
            "{published:#?}"
        );
    }

    #[test]
    fn probe2_unreadable_twice_in_a_day() {
        let mut poller = Poller::new("p2-twice");
        let mut fake = fake();
        poller.poll(&mut fake, &[C]);
        for _ in 0..2 {
            fake.list_error = Some("gh api x failed: gh: Bad credentials (HTTP 401)".to_owned());
            poller
                .deployments
                .poll(
                    &poller.bus,
                    &mut fake,
                    &watching(&[C]),
                    "2026-12-24T12:10:00Z".parse().unwrap(),
                )
                .unwrap();
            let published = poller.published();
            assert!(
                published.last().unwrap().contains("unreadable"),
                "{published:#?}"
            );
            fake.list_error = None;
            poller
                .deployments
                .poll(
                    &poller.bus,
                    &mut fake,
                    &watching(&[C]),
                    "2026-12-24T12:20:00Z".parse().unwrap(),
                )
                .unwrap();
        }
    }

    #[test]
    fn probe2_requests_in_an_hour() {
        let mut poller = Poller::new("p2-hour");
        let mut fake = Fake {
            etag: Some("1".to_owned()),
            ..Fake::default()
        };
        for id in 20..30 {
            fake.listed
                .push(deployment(id, "main", "bbb", "2026-12-24T09:00:00Z"));
            fake.statuses.insert(
                id,
                vec![("waiting".to_owned(), "2026-12-24T09:00:00Z".to_owned())],
            );
        }
        for _ in 0..60 {
            poller.poll(&mut fake, &[C]);
        }
        // 60 lists, each a 304 after the first, and one status read per waiting deployment.
        assert_eq!(fake.calls["deployments"], 60);
        assert_eq!(fake.calls["statuses"], 10);
        fake.calls.clear();
        fake.list_error =
            Some("gh: You have exceeded a secondary rate limit (HTTP 403)".to_owned());
        let mut errors = 0;
        for _ in 0..60 {
            errors += poller.poll(&mut fake, &[C]).len();
        }
        assert_eq!(errors, 60, "each limited poll fails the health");
        assert_eq!(fake.calls.get("statuses"), None);
        assert!(
            !poller
                .published()
                .iter()
                .any(|one| one.contains("unreadable")),
            "{:?}",
            poller.published()
        );
        fake.list_error = None;
        fake.calls.clear();
        for _ in 0..60 {
            poller.poll(&mut fake, &[C]);
        }
        assert_eq!(fake.calls["deployments"], 60);
        assert_eq!(fake.calls.get("statuses"), None, "the states stay cached");
    }

    #[test]
    fn probe2_active_inactive_active() {
        let mut poller = Poller::new("p2-aia");
        let mut fake = fake();
        for _ in 0..3 {
            poller.poll(&mut fake, &[C]);
        }
        for (n, state) in ["inactive", "success"].iter().enumerate() {
            let at = format!("2026-12-24T09:0{n}:00Z");
            fake.listed[1] = deployment(12, "main", "bbb", &at);
            fake.statuses
                .get_mut(&12)
                .unwrap()
                .insert(0, ((*state).to_owned(), at));
            fake.etag = Some(format!("r{n}"));
            for _ in 0..3 {
                poller.poll(&mut fake, &[C]);
            }
        }
        // A restart reads everything again, and the bus drops what it already holds.
        poller.deployments = Deployments::default();
        poller.poll(&mut fake, &[C]);
        let twelve: Vec<String> = poller
            .published()
            .into_iter()
            .filter(|one| one.starts_with("status 12 "))
            .collect();
        assert_eq!(twelve.len(), 3, "{twelve:#?}");
        assert!(twelve[2].starts_with("status 12 success"), "{twelve:#?}");
    }

    /// The newest success lacks the commit, and the older one stays `success`, as many
    /// repositories have it.
    #[test]
    fn probe2_first_read_says_the_current_deployment_first() {
        let mut poller = Poller::new("p2-order");
        let mut fake = fake();
        let (listed, statuses) = one(14, "zzz");
        fake.listed.insert(0, listed);
        fake.statuses.insert(statuses.0, statuses.1);
        poller.poll(&mut fake, &[C]);
        let published = poller.published();
        let at = |what: &str| {
            published
                .iter()
                .position(|one| one.starts_with(what))
                .unwrap()
        };
        assert!(at("status 14") < at("status 12"), "{published:#?}");
    }

    /// Three jobs deploy one commit and stay `success`; a second commit is watched afterwards.
    #[test]
    fn probe2_new_commit_watched_among_several_successes() {
        let mut poller = Poller::new("p2-several");
        let mut fake = Fake {
            etag: Some("1".to_owned()),
            ..Fake::default()
        };
        for id in [13, 12, 11] {
            let (listed, statuses) = one(id, "ccc");
            fake.listed.push(listed);
            fake.statuses.insert(statuses.0, statuses.1);
        }
        fake.holding.insert("ccc".to_owned());
        poller.poll(&mut fake, &[C]);
        poller.poll(&mut fake, &[C, "bbbbbb1"]);
        let published = poller.published();
        assert!(
            published
                .iter()
                .any(|one| one == "live bbbbbb1 13 2026-12-24T01:00:00Z"),
            "{published:#?}"
        );
    }

    /// The deployed commit is gone, not the watched one, which a later compare finds.
    #[test]
    fn probe2_unknown_is_withdrawn_once_a_compare_answers() {
        let mut poller = Poller::new("p2-unknown");
        let mut fake = fake();
        fake.compare_error = Some("gh: Not Found (HTTP 404)".to_owned());
        poller.poll(&mut fake, &[C]);
        fake.compare_error = None;
        let (listed, statuses) = one(14, "zzz");
        fake.listed.insert(0, listed);
        fake.statuses.insert(statuses.0, statuses.1);
        fake.etag = Some("2".to_owned());
        poller.poll(&mut fake, &[C]);
        let last = Log::messages(&poller.bus, super::super::OUTPUT, None, 100)
            .unwrap()
            .into_iter()
            .find(|one| one.message.kind == READ)
            .unwrap();
        assert_eq!(last.message.data["unknown"], json!([]));
    }

    fn at_minute(minute: i64) -> Timestamp {
        let start: Timestamp = "2026-12-24T00:00:00Z".parse().unwrap();
        Timestamp::from_second(start.as_second() + minute * 60).unwrap()
    }

    fn count(poller: &Poller, kind: &str) -> usize {
        let mut before = None;
        let mut found = 0;
        loop {
            let page = Log::messages(&poller.bus, super::super::OUTPUT, before, 500).unwrap();
            let Some(oldest) = page.last() else {
                return found;
            };
            before = Some(oldest.seq);
            found += page.iter().filter(|one| one.message.kind == kind).count();
        }
    }

    /// The `unreadable` and `read` events of 240 polls a minute apart, each failing with a 401
    /// unless `flap` makes every second one read, and with a start before each when `restart`.
    fn polled(name: &str, restart: bool, flap: bool) -> (usize, usize) {
        let mut poller = Poller::new(name);
        let mut fake = fake();
        for minute in 0..240 {
            if restart {
                poller.deployments = Deployments::read_back(&poller.bus).unwrap();
            }
            let bad = !flap || minute % 2 == 0;
            fake.list_error = bad.then(|| "gh: Bad credentials (HTTP 401)".to_owned());
            poller
                .deployments
                .poll(&poller.bus, &mut fake, &watching(&[C]), at_minute(minute))
                .unwrap();
        }
        (count(&poller, UNREADABLE), count(&poller, READ))
    }

    #[test]
    fn a_restart_in_an_outage_continues_it_and_a_flapping_one_says_each_turn() {
        assert_eq!(polled("steady", false, false), (1, 0));
        assert_eq!(polled("restarts", true, false), (1, 0));
        assert_eq!(polled("flap", false, true), (120, 120));
        assert_eq!(polled("flap-restarts", true, true), (120, 120));
    }

    #[test]
    fn a_restart_after_a_good_read_says_nothing_new() {
        let mut poller = Poller::new("read-restarts");
        let mut fake = fake();
        for minute in 0..3 {
            poller.deployments = Deployments::read_back(&poller.bus).unwrap();
            poller
                .deployments
                .poll(&poller.bus, &mut fake, &watching(&[C]), at_minute(minute))
                .unwrap();
        }
        assert_eq!(count(&poller, READ), 1);
    }

    #[test]
    fn an_outage_says_so_once_a_utc_day_across_restarts() {
        let mut poller = Poller::new("days");
        let mut fake = fake();
        fake.list_error = Some("gh: Bad credentials (HTTP 401)".to_owned());
        for minute in (0..3 * 1440).step_by(10) {
            if minute % 60 == 0 {
                poller.deployments = Deployments::read_back(&poller.bus).unwrap();
            }
            poller
                .deployments
                .poll(&poller.bus, &mut fake, &watching(&[C]), at_minute(minute))
                .unwrap();
        }
        let messages = Log::messages(&poller.bus, super::super::OUTPUT, None, 100).unwrap();
        let since: Vec<_> = messages
            .iter()
            .map(|one| one.message.data["since"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(since, ["2026-12-24T00:00:00Z"; 3]);
    }

    /// The newest deployed commit compares; an older one is gone.
    #[test]
    fn a_commit_one_compare_found_stays_known_when_an_older_deployed_commit_is_gone() {
        struct Gone(Fake);
        impl Api for Gone {
            fn deployments(
                &mut self,
                repo: &str,
                environment: &str,
                etag: Option<&str>,
            ) -> Result<Conditional<Vec<Listed>>, String> {
                self.0.deployments(repo, environment, etag)
            }
            fn statuses(&mut self, repo: &str, deployment: i64) -> Result<Vec<Status>, String> {
                self.0.statuses(repo, deployment)
            }
            fn compare(&mut self, repo: &str, base: &str, head: &str) -> Result<String, String> {
                if head == "aaa" {
                    return Err("gh: Not Found (HTTP 404)".to_owned());
                }
                self.0.compare(repo, base, head)
            }
            fn environment(&mut self, repo: &str, environment: &str) -> Result<(), String> {
                self.0.environment(repo, environment)
            }
            fn environments(&mut self, repo: &str) -> Result<Environments, String> {
                self.0.environments(repo)
            }
        }
        let mut poller = Poller::new("gone");
        let mut inner = fake();
        inner.holding.clear();
        let mut gone = Gone(inner);
        poller
            .deployments
            .poll(&poller.bus, &mut gone, &watching(&[C]), at_minute(0))
            .unwrap();
        assert_eq!(poller.published().last().unwrap(), "read []");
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
