use super::branch_checks::{branch_checks, red_bases};
use super::gh::{Login, gh, pages};
use super::mergeable::Merging;
use super::pulls::{
    comment, issue_comments, merge_checks, open_pulls, pull_requests, reviews_and_checks,
    thread_comment, thread_comments,
};
use super::{
    CHECKED, CLOSED_FEEDBACK_DAYS, Cursors, ISSUE_CLOSED, ISSUE_COMMENTED, LABELED, Merge, OPENED,
    Observed, PR_CLOSED, PR_LABELED, PR_OPENED, Polled, REVIEWED, THREAD_COMMENTED,
};
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Deserialize)]
struct Label {
    name: String,
}

#[derive(Deserialize)]
struct Issue {
    id: u64,
    #[serde(default)]
    state: String,
    number: u64,
    title: String,
    body: Option<String>,
    html_url: String,
    user: Option<Login>,
    created_at: String,
    pull_request: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct IssueEvent {
    id: u64,
    event: String,
    created_at: String,
    actor: Option<Login>,
    label: Option<Label>,
    issue: Issue,
}

/// One poll of `repo`'s streams. Pull request events need a GraphQL query for their branches.
/// `owned_closed` names the pull requests a task owned that closed lately, read with the others.
/// `unseen` names runbook pull requests to read by number once, since one that closed before its
/// repository was watched has no close in the newest page of events.
#[allow(clippy::too_many_arguments)]
pub(super) fn fetch_repo(
    repo: &str,
    cursors: &Cursors,
    merges: &[Merge],
    owned_closed: &BTreeSet<u64>,
    unseen: &BTreeSet<u64>,
    unchecked: &mut HashSet<String>,
    merging: &Merging,
) -> Result<Vec<Polled>, String> {
    let cursor = |kind| cursors.get(&(repo.to_string(), kind)).copied();
    let (mut events, events_top): (Vec<IssueEvent>, _) = pages(
        &format!("repos/{repo}/issues/events?"),
        cursor(LABELED),
        |event: &IssueEvent| event.id,
    )?;
    let (issues, issues_top): (Vec<Issue>, _) = pages(
        &format!("repos/{repo}/issues?state=all&sort=created&direction=desc&"),
        cursor(OPENED),
        |issue: &Issue| issue.number,
    )?;
    let open = open_pulls(repo)?;
    let shut: BTreeSet<u64> = unseen
        .iter()
        .copied()
        .filter(|number| !open.iter().any(|pull| pull.number == *number))
        .collect();
    // A close the page holds publishes as news, so a trigger on it still starts its workflow.
    let paged: BTreeSet<u64> = events.iter().map(|event| event.id).collect();
    let mut late_closes = closes(repo, &shut)?;
    late_closes.retain(|close| !paged.contains(&close.id));
    let late_ids: BTreeSet<u64> = late_closes.iter().map(|event| event.id).collect();
    events.extend(late_closes);
    let numbers: BTreeSet<u64> = events
        .iter()
        .map(|event| &event.issue)
        .chain(&issues)
        .filter(|issue| issue.pull_request.is_some())
        .map(|issue| issue.number)
        .collect();
    let mut pulls = pull_requests(repo, &numbers)?;
    let mut last_close = BTreeMap::new();
    for event in events.iter().filter(|event| event.event == "closed") {
        last_close.insert(event.issue.number, event.id);
    }
    let source = |kind, baseline, issue: &Issue, id: u64, actor: Option<&Login>, time: &str| {
        let mut data = json!({
            "repo": repo,
            "title": issue.title,
            "url": issue.html_url,
            "actor": actor.map(|actor| &actor.login),
            "time": time,
            "github_id": id,
        });
        let number = issue.number;
        if issue.pull_request.is_none() {
            data["issue"] = json!(number);
            super::description::set(&mut data, &json!(issue.body));
        } else {
            let pull = pulls.get(&number);
            data["pull_request"] = json!(number);
            data["head_branch"] = json!(pull.map(|pull| &pull.head_ref_name));
            data["head_sha"] = json!(pull.map(|pull| &pull.head_ref_oid));
            data["base_branch"] = json!(pull.map(|pull| &pull.base_ref_name));
            if let Some(pull) = pull {
                pull.head_repo(&mut data);
            }
        }
        Observed {
            kind,
            name: String::new(),
            repo: repo.to_string(),
            number,
            label: None,
            baseline,
            data,
        }
    };
    let mut labeled: Vec<Observed> = events
        .iter()
        .filter_map(|event| {
            let pull_request = event.issue.pull_request.is_some();
            let kind = match event.event.as_str() {
                "labeled" if pull_request => PR_LABELED,
                "labeled" => LABELED,
                "closed" if pull_request => PR_CLOSED,
                "closed" => ISSUE_CLOSED,
                _ => return None,
            };
            let mut observed = source(
                kind,
                cursor(LABELED).is_none(),
                &event.issue,
                event.id,
                event.actor.as_ref(),
                &event.created_at,
            );
            observed.name = format!("github:{repo}:issues/events:{}", event.id);
            // An old close read by number is history: it requests no task.
            observed.baseline |= late_ids.contains(&event.id);
            if kind == PR_CLOSED {
                // The pull request's state is today's: only its last close can be the merge.
                let last = last_close.get(&event.issue.number) == Some(&event.id);
                let pull = pulls.get(&event.issue.number);
                observed.data["merged"] = json!(pull.map(|pull| pull.merged && last));
                let merged = pull.filter(|pull| pull.merged && last);
                observed.data["merge_commit"] = json!(
                    merged.and_then(|pull| pull.merge_commit.as_ref().map(|commit| &commit.oid))
                );
                observed.data["body"] = json!(pull.map_or("", |pull| pull.body.as_str()));
            } else if kind != ISSUE_CLOSED {
                observed.label = event.label.as_ref().map(|label| label.name.clone());
                observed.data["label"] = json!(observed.label);
            }
            Some(observed)
        })
        .collect();
    let opened = issues
        .iter()
        .map(|issue| {
            let kind = if issue.pull_request.is_none() {
                OPENED
            } else {
                PR_OPENED
            };
            let mut observed = source(
                kind,
                cursor(OPENED).is_none(),
                issue,
                issue.id,
                issue.user.as_ref(),
                &issue.created_at,
            );
            observed.name = format!("github:{repo}:issues:{}:opened", issue.id);
            observed
        })
        .collect();
    let threads = thread_comments(repo)?;
    let comments = issue_comments(repo)?;
    let since = super::now()? - SignedDuration::from_hours(24 * i64::from(CLOSED_FEEDBACK_DAYS));
    // Feedback on a pull request that closed before this poll comes with that pull request's query,
    // when it could reach a task: someone with write access wrote it within the window.
    let late: BTreeSet<u64> = threads
        .iter()
        .filter(|found| reaches(repo, found, since))
        .filter_map(thread_pull)
        .chain(
            comments
                .iter()
                .filter(|found| reaches(repo, found, since))
                .filter_map(comment_pull),
        )
        .chain(owned_closed.iter().copied())
        .filter(|number| !pulls.contains_key(number))
        .filter(|number| !open.iter().any(|pull| pull.number == *number))
        .collect();
    pulls.extend(pull_requests(repo, &late)?);
    // The open list is the later snapshot of a pull request both queries read.
    let closed = pulls
        .values()
        .filter(|pull| !open.iter().any(|other| other.number == pull.number));
    let watched: BTreeMap<u64, _> = open
        .iter()
        .chain(closed)
        .map(|pull| (pull.number, pull))
        .collect();
    let (mut reviews, mut checks) =
        reviews_and_checks(repo, watched.values().copied(), cursor, merging);
    // Before the pull requests' checks, so the daemon judges a red one knowing its base's.
    let mut bases = Vec::new();
    for (base, below) in red_bases(repo, &open, &checks) {
        bases.extend(branch_checks(repo, base, below, cursor(CHECKED).is_none())?);
    }
    checks.splice(0..0, bases);
    checks.extend(merge_checks(repo, merges, unchecked, cursor)?);
    checks.sort_by_key(|check| check.data["github_id"].as_u64());
    for found in &threads {
        let Some(pull) = thread_pull(found).and_then(|number| watched.get(&number)) else {
            continue;
        };
        let Some(data) = thread_comment(found) else {
            continue;
        };
        let mut observed = comment(THREAD_COMMENTED, repo, pull.number, &pull.branches(), data);
        observed.baseline = cursor(REVIEWED).is_none();
        reviews.push(observed);
    }
    for found in comments {
        let number = found["issue_url"]
            .as_str()
            .and_then(|url| url.rsplit('/').next()?.parse::<u64>().ok());
        let on_pull = found["html_url"]
            .as_str()
            .is_some_and(|url| url.contains("/pull/"));
        let (Some(number), false) = (number, on_pull || found["user"]["type"] == "Bot") else {
            continue;
        };
        let mut data = json!({
            "repo": repo,
            "issue": number,
            "url": found["html_url"],
            "actor": found["user"]["login"],
            "body": found["body"],
            "time": found["created_at"],
            "github_id": found["id"],
        });
        super::pulls::associate(&mut data, &found["author_association"]);
        labeled.push(Observed {
            kind: ISSUE_COMMENTED,
            name: format!("github:{repo}:issues/comments:{}", found["id"]),
            repo: repo.to_string(),
            number,
            label: None,
            baseline: cursor(LABELED).is_none(),
            data,
        });
    }
    // With the issue events, oldest first: a close then a comment never publish the other way round.
    labeled.sort_by_key(|event| event.data["time"].as_str().unwrap_or_default().to_owned());
    let order = |event: &Observed| {
        let time = event.data["time"].as_str().unwrap_or_default().to_owned();
        (time, event.data["github_id"].as_u64())
    };
    // Older feedback on a pull request that closed before this poll reaches no task.
    reviews.retain(|event| {
        let named = event.data["pull_request"]
            .as_u64()
            .is_some_and(|number| numbers.contains(&number));
        event.data["pull_state"] == "open" || named || !older(&event.data["time"], since)
    });
    reviews.sort_by_key(order);
    let top = |events: &[Observed]| {
        events
            .iter()
            .filter_map(|event| event.data["github_id"].as_u64())
            .max()
    };
    // Reviews and checks first: a crash after a close would end their polling.
    Ok(vec![
        Polled {
            stream: (repo.to_string(), REVIEWED),
            top: top(&reviews),
            events: reviews,
        },
        Polled {
            stream: (repo.to_string(), CHECKED),
            top: top(&checks),
            events: checks,
        },
        Polled {
            stream: (repo.to_string(), LABELED),
            events: labeled,
            top: events_top,
        },
        Polled {
            stream: (repo.to_string(), OPENED),
            events: opened,
            top: issues_top,
        },
    ])
}

#[derive(Deserialize)]
struct Close {
    id: u64,
    event: String,
    created_at: String,
    actor: Option<Login>,
}

/// The newest close of each pull request of `repo` that `numbers` names and that is closed: its
/// issue, then its first 100 events, 2 REST requests. A number GitHub does not know, or one of an
/// issue, costs 1 and is skipped.
fn closes(repo: &str, numbers: &BTreeSet<u64>) -> Result<Vec<IssueEvent>, String> {
    let mut closes = Vec::new();
    for number in numbers {
        let issue: Issue = match gh(&format!("repos/{repo}/issues/{number}"), &[]) {
            Err(error) if error.contains("(HTTP 404)") || error.contains("(HTTP 410)") => continue,
            answer => answer?,
        };
        if issue.pull_request.is_none() || issue.state != "closed" {
            continue;
        }
        let events: Vec<Close> = gh(
            &format!("repos/{repo}/issues/{number}/events?per_page=100"),
            &[],
        )?;
        if let Some(close) = events.into_iter().rfind(|event| event.event == "closed") {
            closes.push(IssueEvent {
                id: close.id,
                event: close.event,
                created_at: close.created_at,
                actor: close.actor,
                label: None,
                issue,
            });
        }
    }
    Ok(closes)
}

/// Whether a comment from the REST API on `repo` could reach a task once its pull request closed:
/// someone with write access wrote it at `since` or later. An older comment asks GitHub nothing.
fn reaches(repo: &str, found: &serde_json::Value, since: Timestamp) -> bool {
    let (Some(login), Some(association)) = (
        found["user"]["login"].as_str(),
        found["author_association"].as_str(),
    ) else {
        return false;
    };
    !older(&found["created_at"], since) && super::permission::write_access(repo, login, association)
}

/// Whether `time` is an RFC 3339 time before `since`.
fn older(time: &serde_json::Value, since: Timestamp) -> bool {
    time.as_str()
        .and_then(|time| time.parse::<Timestamp>().ok())
        .is_some_and(|time| time < since)
}

/// The pull request a person's review thread comment from `pulls/comments` is on.
fn thread_pull(found: &serde_json::Value) -> Option<u64> {
    thread_comment(found)?;
    let url = found["pull_request_url"].as_str()?;
    url.rsplit('/').next()?.parse().ok()
}

/// The pull request a person's conversation comment from `issues/comments` is on; none for an
/// issue's.
fn comment_pull(found: &serde_json::Value) -> Option<u64> {
    let on_pull = found["html_url"]
        .as_str()
        .is_some_and(|url| url.contains("/pull/"));
    if !on_pull || found["user"]["type"] == "Bot" {
        return None;
    }
    let url = found["issue_url"].as_str()?;
    url.rsplit('/').next()?.parse().ok()
}
