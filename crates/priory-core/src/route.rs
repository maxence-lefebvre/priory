use crate::state::Task;
use herdr_bus::Message;
use priory_factory::factory::Factory;
use priory_factory::lanes::Subject;
use priory_intake::intake::review_key;
use serde::Deserialize;

pub(crate) const TASK_REQUESTED: &str = "factory.task.requested";
const REVIEW_REQUEST_REMOVED: &str = "github.pull_request.review_request_removed";

/// What the daemon does with one inbox entry.
#[derive(Debug, PartialEq)]
pub(crate) enum Decision {
    Create(Box<NewTask>),
    Keep(i64),
    Ignore,
}

#[derive(Debug, PartialEq, Deserialize)]
pub(crate) struct NewTask {
    pub workflow: String,
    #[serde(skip)]
    pub step: String,
    pub key: String,
    pub band: Option<String>,
    pub lane: Option<String>,
    pub team: Option<String>,
    pub project: Option<String>,
    /// Where its Linear issue stands in its project, as the intake saw it.
    #[serde(default)]
    pub order: serde_json::Value,
    #[serde(skip)]
    pub lane_derived: bool,
    pub trigger: String,
    pub source: String,
    pub repo: Option<String>,
    #[serde(default)]
    pub hold: Option<priory_factory::factory::Hold>,
    #[serde(default)]
    pub tldr: Option<String>,
    /// The Linear issue a CLI request named with `--issue`, such as `ENG-7`.
    #[serde(default)]
    pub issue: Option<String>,
    #[serde(default)]
    pub relates: Vec<priory_intake::request::Relation>,
    #[serde(default)]
    pub intervention: Option<priory_factory::factory::Intervention>,
    #[serde(skip)]
    pub lead: Option<String>,
    /// The trigger's intent and no-op cases, which the task keeps for its brief and triage.
    #[serde(skip)]
    pub intent: Option<String>,
    #[serde(skip)]
    pub noop: Vec<String>,
    #[serde(default)]
    pub auto_answer: Option<priory_factory::factory::Confidence>,
    #[serde(default)]
    pub batch: Option<priory_intake::events::BatchRequest>,
    /// From the trigger's `pre` script: the title and text in place of the source event's, and
    /// text added after the request.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub pre: Option<PreScript>,
    #[serde(default)]
    pub session: Option<String>,
    /// Which runner filters accept the task.
    #[serde(default)]
    pub labels: priory_factory::filters::Labels,
    /// From `priory trigger try`: no irreversible step runs, whatever the trigger says.
    #[serde(default)]
    pub staged: bool,
    /// The tracker items the task is about.
    #[serde(default)]
    pub subjects: Vec<String>,
    /// From `priory request --again`: no settle against the subject's last task.
    #[serde(default)]
    pub again: bool,
    /// From `priory request --approved-by`: the ask whose approved plan the task may carry over.
    #[serde(default)]
    pub approved_by: Option<priory_intake::request::ApprovedBy>,
}

/// The `pre` object of a request, as far as a task keeps it.
#[derive(Debug, PartialEq, Deserialize)]
pub(crate) struct PreScript {
    pub script: String,
    /// The question the script asked a person by exiting 3.
    #[serde(default)]
    pub asked: Option<String>,
}

/// The script and question of a task request whose `pre` script asked a person.
pub(crate) fn asked(message: &Message) -> Option<(String, String)> {
    let pre = PreScript::deserialize(&message.data["pre"]).ok()?;
    Some((pre.script, pre.asked?))
}

/// The resources a message names, which a task may own: a task request's key, a CLI request's
/// subject, a Linear event's issue, a Slack event's thread, or for a GitHub event its issue or pull
/// request and its pull request's head branch.
pub(crate) fn resources(message: &Message) -> Vec<String> {
    let data = &message.data;
    if message.kind == TASK_REQUESTED {
        return data["key"]
            .as_str()
            .map(str::to_owned)
            .into_iter()
            .collect();
    }
    if message.kind == priory_intake::request::REQUESTED {
        return message.subject.clone().into_iter().collect();
    }
    if message.kind.starts_with("linear.") {
        let issue = data["issue"].as_str();
        return issue
            .map(|issue| format!("linear:{issue}"))
            .into_iter()
            .collect();
    }
    if message.kind.starts_with("slack.") {
        let (Some(channel), Some(thread)) = (
            data["channel"].as_str(),
            data.get("thread_ts").unwrap_or(&data["ts"]).as_str(),
        ) else {
            return Vec::new();
        };
        return vec![format!("slack:{channel}:{thread}")];
    }
    let Some(repo) = data["repo"]
        .as_str()
        .filter(|_| message.kind.starts_with("github."))
    else {
        return Vec::new();
    };
    if message.kind.starts_with("github.deployment.") {
        return data["environment"]
            .as_str()
            .map(|environment| crate::deployed::resource(repo, environment))
            .into_iter()
            .collect();
    }
    let number = data.get("issue").unwrap_or(&data["pull_request"]).as_u64();
    // A fork's branch is not the task's, whatever its name.
    let head = data["head_branch"]
        .as_str()
        .filter(|_| data.get("head_repo").is_none_or(|head| head == repo));
    number
        .map(|number| pull_request(repo, number))
        .into_iter()
        .chain(head.map(|head| branch(repo, head)))
        .chain(review(message))
        .collect()
}

/// Whether `message` is a GitHub comment or review by someone without write access to the
/// repository, as `write_access` says. Such text wakes, reopens and reaches no task. An event
/// without an answer, as `priory publish` sends one, is a person's.
pub(crate) fn outsider(message: &Message) -> bool {
    message.kind.starts_with("github.") && write_access(&message.data) == Some(false)
}

/// Whether the author of the GitHub comment or review in `data` has write access to its
/// repository: the intake's `write_access`, or for an event from before that field, whether its
/// `association` names the owner, a member or a collaborator. `None` when the event has neither.
pub(crate) fn write_access(data: &serde_json::Value) -> Option<bool> {
    data["write_access"].as_bool().or_else(|| {
        let association = data["association"].as_str()?;
        Some(["OWNER", "MEMBER", "COLLABORATOR"].contains(&association))
    })
}

/// The key of the review task a review request event is about.
pub(crate) fn review(message: &Message) -> Option<String> {
    let data = &message.data;
    let reviewer = data["reviewer"].as_str().filter(|_| {
        message
            .kind
            .starts_with("github.pull_request.review_request")
    })?;
    let number = data["pull_request"].as_u64()?;
    Some(review_key(data["repo"].as_str()?, number, reviewer))
}

/// Whether `message` withdraws its review task: a removed request the reviewer did not answer
/// with a review.
pub(crate) fn withdraws(message: &Message) -> bool {
    message.kind == REVIEW_REQUEST_REMOVED && message.data["reviewed"] == false
}

/// An issue or pull request, as a resource: GitHub numbers both from one sequence per repository.
pub(crate) fn pull_request(repo: &str, number: u64) -> String {
    format!("github:{repo}#{number}")
}

pub(crate) fn branch(repo: &str, branch: &str) -> String {
    format!("github:{repo}@{branch}")
}

/// Whether `message` requests a task.
pub(crate) fn requests(message: &Message) -> bool {
    message.kind == TASK_REQUESTED
}

/// Whether `message` is a schedule's firing or a review re-request, which wakes or is coalesced
/// into the task it finds.
pub(crate) fn tick(message: &Message, factory: &Factory) -> bool {
    let data = &message.data;
    let review = || {
        let trigger = data["trigger"].as_str().unwrap_or_default();
        factory
            .triggers
            .get(trigger)
            .is_some_and(|trigger| trigger.value.reviewer.is_some())
    };
    message.kind == TASK_REQUESTED && (data.get("scheduled").is_some() || review())
}

/// Whether `message` is a schedule's task request whose slot waited longer than its trigger's
/// `late` by `now`.
pub(crate) fn late(message: &Message, factory: &Factory, now: jiff::Timestamp) -> bool {
    let data = &message.data;
    let Some(scheduled) = data["scheduled"]
        .as_str()
        .and_then(|scheduled| scheduled.parse().ok())
    else {
        return false;
    };
    message.kind == TASK_REQUESTED
        && factory
            .triggers
            .get(data["trigger"].as_str().unwrap_or_default())
            .is_some_and(|trigger| trigger.value.expired(scheduled, now))
}

/// Whether `message` is a task request that a comment or review on a pull request made, which
/// starts a task only when no active task owns that pull request.
pub(crate) fn feedback(message: &Message, factory: &Factory) -> bool {
    let trigger = message.data["trigger"].as_str().unwrap_or_default();
    message.kind == TASK_REQUESTED
        && factory.triggers.get(trigger).is_some_and(|trigger| {
            priory_factory::rules::FEEDBACK.contains(&trigger.value.on.as_str())
        })
}

/// Routes `message`, given the active task that owns its key, if any. A task request for a
/// workflow the factory lacks creates its task with no step, which waits until the workflow is back.
/// A request with no lane gets the one `lanes.toml` derives; no branch exists yet to match.
/// A new task's band is its request's, else its trigger's, else its workflow's, else the last one.
/// Its intervention and `auto_answer` level are its request's, else its trigger's, and its lead,
/// intent and no-op cases its trigger's.
pub(crate) fn route(message: &Message, owner: Option<&Task>, factory: &Factory) -> Decision {
    // A trial joins no task that could write.
    if owner.is_some() && message.kind == TASK_REQUESTED && message.data["staged"] == true {
        return Decision::Ignore;
    }
    if let Some(task) = owner {
        return Decision::Keep(task.id);
    }
    if message.kind != TASK_REQUESTED {
        return Decision::Ignore;
    }
    let Ok(mut task) = NewTask::deserialize(&message.data) else {
        return Decision::Ignore;
    };
    let workflow = factory.workflows.get(&task.workflow);
    if let Some(workflow) = workflow {
        task.step.clone_from(&workflow.value.start);
    }
    let trigger = factory.triggers.get(&task.trigger);
    task.repo = task
        .repo
        .or_else(|| trigger.and_then(|trigger| trigger.value.repo.clone()));
    let bands = factory.bands();
    // A message published before a band was renamed can carry a band the factory lacks.
    task.band = task
        .band
        .filter(|band| bands.contains(&band.as_str()))
        .or_else(|| trigger.and_then(|trigger| trigger.value.band.clone()))
        .or_else(|| workflow.and_then(|workflow| workflow.value.band.clone()))
        .or_else(|| bands.last().map(|band| (*band).to_owned()));
    task.intervention = task
        .intervention
        .or_else(|| trigger.and_then(|trigger| trigger.value.intervention));
    task.lead = trigger.and_then(|trigger| trigger.value.lead.clone());
    // `low` would answer every ask; `priory check` and the CLI refuse it, and a message never sets it.
    task.auto_answer = task
        .auto_answer
        .or_else(|| trigger.and_then(|trigger| trigger.value.auto_answer))
        .filter(|level| *level != priory_factory::factory::Confidence::Low);
    task.intent = trigger.and_then(|trigger| trigger.value.intent.clone());
    task.noop = trigger.map_or_else(Vec::new, |trigger| trigger.value.noop.clone());
    if task.lane.is_none() {
        task.lane = Some(factory.lanes().lane(&Subject {
            key: &task.key,
            team: task.team.as_deref(),
            project: task.project.as_deref(),
            branch: None,
        }));
        task.lane_derived = true;
    }
    Decision::Create(Box::new(task))
}

/// Whether an event satisfies a resource wait. `wanted` is a checks wait's head, which needs no
/// check run still pending, or a Linear state wait's state. A pull request's close, merged or not,
/// satisfies each wait on it, since no check or review follows it.
pub(crate) fn satisfies(
    wait: &str,
    resource: &str,
    wanted: Option<&str>,
    kind: &str,
    data: &serde_json::Value,
) -> bool {
    let text = |field: &str| data[field].as_str().unwrap_or_default();
    let (expected, names) = match wait {
        "pull_request" | "review" | "checks" => (
            match wait {
                "pull_request" => "github.pull_request.closed",
                "review" => "github.pull_request_review.submitted",
                _ => "github.check_run.completed",
            },
            data["repo"]
                .as_str()
                .zip(data["pull_request"].as_u64())
                .is_some_and(|(repo, number)| pull_request(repo, number) == resource),
        ),
        "linear_comment" | "linear_state" => (
            if wait == "linear_comment" {
                "linear.comment.created"
            } else {
                "linear.issue.state_changed"
            },
            format!("linear:{}", text("issue")) == resource,
        ),
        "slack_reply" => (
            "slack.thread.replied",
            format!("slack:{}:{}", text("channel"), text("thread_ts")) == resource,
        ),
        _ => return false,
    };
    if kind == "github.pull_request.closed" && ["checks", "review"].contains(&wait) {
        return names;
    }
    let checked = match wait {
        "checks" => {
            data["pending"].as_u64() == Some(0)
                && wanted.is_none_or(|head| data["head_sha"].as_str() == Some(head))
        }
        "linear_state" => wanted == Some(text("to")),
        _ => true,
    };
    kind == expected && names && checked
}

/// Whether the check event `later` is a newer run of the check of `event`, at the same commit: the
/// same app, name and origin. A run of a lower `weight` supersedes none of a higher one. An
/// older intake's event holds no origin, so only another such one supersedes it. Each comes with its
/// seq, which orders events without a run id.
pub(crate) fn supersedes(
    later: (i64, &serde_json::Value),
    event: (i64, &serde_json::Value),
) -> bool {
    let ((later_seq, later), (seq, event)) = (later, event);
    let same = |field: &str| later[field] == event[field];
    let newer = match (later["github_id"].as_u64(), event["github_id"].as_u64()) {
        (Some(later), Some(id)) => later.cmp(&id),
        _ => later_seq.cmp(&seq),
    };
    let weight =
        |data: &serde_json::Value| priory_intake::intake::weight(data["conclusion"].as_str());
    weight(later).cmp(&weight(event)).then(newer).is_gt()
        && ["repo", "head_sha", "app", "name", "origin"]
            .into_iter()
            .all(same)
}

/// Whether the inbox row `red` is a red check that counts in its `failing`: no stored run of a known
/// origin superseded it, as `supersedes` tells by `weight` and run id. The pull request's expression
/// is the one of the index `inbox_by_pull`.
pub(crate) const COUNTED_RED: &str = "(coalesce(json_extract(red.data, '$.conclusion'), '')
      NOT IN ('success', 'neutral', 'skipped')
  AND json_extract(red.data, '$.superseded_by') IS NULL
  AND NOT EXISTS (SELECT 1 FROM inbox AS later
    WHERE 'github:' || json_extract(later.data, '$.repo') || '#'
        || coalesce(json_extract(later.data, '$.pull_request'), json_extract(later.data, '$.issue'))
      = 'github:' || json_extract(red.data, '$.repo') || '#'
        || coalesce(json_extract(red.data, '$.pull_request'), json_extract(red.data, '$.issue'))
    AND later.type = red.type
    AND json_extract(later.data, '$.head_sha') = json_extract(red.data, '$.head_sha')
    AND json_extract(later.data, '$.name') IS json_extract(red.data, '$.name')
    AND json_extract(later.data, '$.app') IS json_extract(red.data, '$.app')
    AND json_extract(later.data, '$.origin') = json_extract(red.data, '$.origin')
    AND (CASE json_extract(later.data, '$.conclusion') WHEN 'cancelled' THEN 0
        WHEN 'neutral' THEN 1 WHEN 'skipped' THEN 1 ELSE 2 END, json_extract(later.data, '$.github_id'))
      > (CASE json_extract(red.data, '$.conclusion') WHEN 'cancelled' THEN 0
        WHEN 'neutral' THEN 1 WHEN 'skipped' THEN 1 ELSE 2 END, json_extract(red.data, '$.github_id'))))";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn write_access_decides_an_outsider_and_an_older_event_falls_back_to_its_association() {
        let comment = |data| outsider(&Message::new("github.pull_request.comment", data));
        assert!(!comment(
            json!({ "association": "NONE", "write_access": true })
        ));
        assert!(comment(
            json!({ "association": "MEMBER", "write_access": false })
        ));
        assert!(comment(json!({ "association": "CONTRIBUTOR" })));
        assert!(!comment(json!({ "association": "COLLABORATOR" })));
        assert!(!comment(json!({})));
        let published = Message::new("priory.note", json!({ "write_access": false }));
        assert!(!outsider(&published));
        assert_eq!(write_access(&json!({ "association": "NONE" })), Some(false));
        assert_eq!(write_access(&json!({ "association": null })), None);
    }
}
