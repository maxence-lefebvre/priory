//! The messages the intake publishes on `factory.intake`, as the schemas in `docs/schemas/events/`
//! describe them. The publishers build the same fields with `json!`; the intake tests validate
//! what they publish against these schemas.

use priory_factory::factory::Hold;
use schemars::JsonSchema;

/// A message on `factory.intake`: a herdr-bus message shaped like a CloudEvent.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Envelope<Data> {
    /// A UUIDv5 of the message's name, so a retried publish keeps its id.
    #[schemars(extend("format" = "uuid"))]
    pub id: String,
    /// The message type, such as `github.issues.labeled`.
    #[serde(rename = "type")]
    pub kind: String,
    /// A short line for listings, such as `owner/name#42`.
    pub subject: String,
    /// When the event happened, RFC 3339.
    #[schemars(extend("format" = "date-time"))]
    pub time: String,
    pub data: Data,
    /// GitHub and Linear events carry one link to the event's page.
    pub links: Vec<Link>,
}

/// A link for people.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// `issue` or `pull_request`.
    pub label: String,
    pub url: String,
}

/// The fields every GitHub, Linear and Slack event ends with.
#[derive(JsonSchema)]
pub struct Source {
    /// When the event happened, RFC 3339.
    #[schemars(extend("format" = "date-time"))]
    pub time: String,
    /// True when the event came from the first poll of its stream.
    pub baseline: bool,
    /// The triggers the event matched, so the triggers it requests tasks for; may be empty.
    pub triggers: Vec<String>,
    /// True on the copy `priory trigger try` publishes. The intake keeps no position from it,
    /// and the daemon routes it to no task. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trial: Option<bool>,
}

/// A GitHub issue labeled, from the repository's issue events.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueLabeled {
    /// `owner/name`.
    pub repo: String,
    /// The issue number.
    pub issue: u64,
    /// The issue title when the intake saw the event.
    pub title: String,
    /// The issue's page on GitHub.
    pub url: String,
    /// The issue's description in Markdown, trimmed and cut at 20,000 characters with a note;
    /// absent when it has none. Untrusted text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_description: Option<String>,
    /// The label added.
    pub label: Option<String>,
    /// The GitHub login who added the label; null for a deleted user.
    pub actor: Option<String>,
    /// GitHub's issue event id; null from a webhook, whose payload lacks it.
    pub github_id: Option<u64>,
    /// The `X-GitHub-Delivery` of the webhook delivery that reported it; absent when a poll did.
    /// GitHub does not sign it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A GitHub issue opened, from the repository's issues list.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueOpened {
    /// `owner/name`.
    pub repo: String,
    /// The issue number.
    pub issue: u64,
    /// The issue title when the intake polled, which may differ from the title it opened with.
    pub title: String,
    /// The issue's page on GitHub.
    pub url: String,
    /// The issue's description in Markdown, trimmed and cut at 20,000 characters with a note;
    /// absent when it has none. Untrusted text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_description: Option<String>,
    /// The GitHub login who opened it; null for a deleted user.
    pub actor: Option<String>,
    /// GitHub's issue id.
    pub github_id: u64,
    /// The `X-GitHub-Delivery` of the webhook delivery that reported it; absent when a poll did.
    /// GitHub does not sign it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A GitHub issue closed, from the repository's issue events.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueClosed {
    /// `owner/name`.
    pub repo: String,
    /// The issue number.
    pub issue: u64,
    /// The issue title when the intake polled.
    pub title: String,
    /// The issue's page on GitHub.
    pub url: String,
    /// The issue's description in Markdown, trimmed and cut at 20,000 characters with a note;
    /// absent when it has none. Untrusted text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_description: Option<String>,
    /// The GitHub login who closed it; null for a deleted user.
    pub actor: Option<String>,
    /// GitHub's issue event id.
    pub github_id: u64,
    #[serde(flatten)]
    pub source: Source,
}

/// A comment on a GitHub issue, from the repository's issue comments; bots' comments are skipped.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueComment {
    /// `owner/name`.
    pub repo: String,
    /// The issue number.
    pub issue: u64,
    /// The comment's page on GitHub.
    pub url: String,
    /// The GitHub login who commented; null for a deleted user.
    pub actor: Option<String>,
    /// The comment's Markdown, as written.
    pub body: String,
    /// GitHub's comment id.
    pub github_id: u64,
    /// GitHub's `author_association` of the author, such as `OWNER`, `COLLABORATOR` or `NONE`.
    /// It depends on the token that read it: `write_access` says who may reach a task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub association: Option<String>,
    /// Whether the author has write access to the repository: the association is `OWNER`,
    /// `MEMBER` or `COLLABORATOR`, or GitHub gives the login `admin` or `write` permission. Absent
    /// when `association` is, and from an older intake's events. `false` reaches no task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub write_access: Option<bool>,
    /// Whether the login `gh api user` names wrote it, the login a worker posts as; absent while
    /// `gh` cannot say. A comment another login wrote wakes its task even when it was written
    /// during the agent's turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<bool>,
    /// Whether an agent wrote it: `own`, and its body holds `<!-- agent-comment -->`; absent while
    /// `gh` cannot say. An agent's comment starts no task. The person's unmarked one wakes its task
    /// even when it was written during the agent's turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<bool>,
    /// Whether it is a person's review that Priory copied to GitHub: `own`, and its body, or each
    /// thread comment it wraps, holds `<!-- priory-review:`. Then `agent` is true too, so it starts
    /// and wakes nothing. Absent unless true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy: Option<bool>,
    #[serde(flatten)]
    pub source: Source,
}

/// The pull request every pull request event names, read when the intake polled.
#[derive(JsonSchema)]
pub struct PullRequest {
    /// `owner/name`.
    pub repo: String,
    /// The pull request number.
    pub pull_request: u64,
    /// The pull request's page; the review's for a review, the check run's for a check.
    pub url: String,
    /// The head branch; null when GitHub no longer returns the pull request.
    pub head_branch: Option<String>,
    /// The head commit; for a check, the commit it ran on.
    pub head_sha: Option<String>,
    /// The branch the pull request merges into.
    pub base_branch: Option<String>,
    /// The head branch's repository, `owner/name`, which differs from `repo` for a fork; absent
    /// when the event does not say, as for a check run or a deleted fork.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_repo: Option<String>,
}

/// A pull request opened.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PullRequestOpened {
    #[serde(flatten)]
    pub pull: PullRequest,
    /// The pull request title when the intake polled.
    pub title: String,
    /// The GitHub login who opened it.
    pub actor: Option<String>,
    /// GitHub's issue id of the pull request; null from a webhook, whose payload lacks it.
    pub github_id: Option<u64>,
    /// The `X-GitHub-Delivery` of the webhook delivery that reported it; absent when a poll did.
    /// GitHub does not sign it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A label added to a pull request.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PullRequestLabeled {
    #[serde(flatten)]
    pub pull: PullRequest,
    /// The pull request title when the intake polled.
    pub title: String,
    /// The label added.
    pub label: Option<String>,
    /// The GitHub login who added the label.
    pub actor: Option<String>,
    /// GitHub's issue event id; null from a webhook, whose payload lacks it.
    pub github_id: Option<u64>,
    /// The `X-GitHub-Delivery` of the webhook delivery that reported it; absent when a poll did.
    /// GitHub does not sign it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A pull request closed, merged or not. No trigger starts a task from it.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PullRequestClosed {
    #[serde(flatten)]
    pub pull: PullRequest,
    /// The pull request title when the intake polled.
    pub title: String,
    /// Whether this close merged it: the pull request is merged and this is its last close.
    pub merged: Option<bool>,
    /// The commit the merge made on the base branch; null unless `merged`.
    pub merge_commit: Option<String>,
    /// The pull request description when the intake read it; empty when it has none.
    pub body: String,
    /// The GitHub login who closed it.
    pub actor: Option<String>,
    /// GitHub's issue event id; null from a webhook, whose payload lacks it.
    pub github_id: Option<u64>,
    /// The `X-GitHub-Delivery` of the webhook delivery that reported it; absent when a poll did.
    /// GitHub does not sign it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    /// True when the daemon recorded the close itself, after a read of its checks gate found the
    /// pull request merged or closed; absent otherwise. Its `merge_commit`, `actor` and `github_id`
    /// are null then, its `body` is empty, and its `head_branch` and `base_branch` come from the
    /// task's stack, else from the newest pull request event. It writes no outcome label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reread: Option<bool>,
    #[serde(flatten)]
    pub source: Source,
}

/// A deployment of an environment that a deploy hold watches reached a settled state. One per
/// environment, deployment, state and status time, so a deployment active again is one more. No
/// trigger starts a task from it.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeploymentStatus {
    /// `owner/name`.
    pub repo: String,
    /// The GitHub environment, such as `production`.
    pub environment: String,
    /// GitHub's deployment id.
    pub deployment: i64,
    /// What was deployed: a branch, a tag or a sha.
    #[serde(rename = "ref")]
    pub reference: String,
    /// The commit GitHub resolved `ref` to.
    pub sha: String,
    /// `success`, `failure`, `error` or `inactive`, its newest status.
    pub state: String,
    /// When it reached `state`, RFC 3339.
    #[schemars(extend("format" = "date-time"))]
    pub time: String,
    /// When it succeeded, RFC 3339; null when it never did.
    pub succeeded: Option<String>,
    /// The watched commits that `sha` contains, as GitHub's compare says `ahead` or `identical`;
    /// empty unless `state` is `success` or `inactive`.
    pub contains: Vec<String>,
}

/// A watched commit was already live in its environment when the intake first read it.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeploymentLive {
    /// `owner/name`.
    pub repo: String,
    /// The GitHub environment.
    pub environment: String,
    /// The watched commit.
    pub commit: String,
    /// The environment's newest successful deployment, which contains `commit`.
    pub deployment: i64,
    /// What that deployment deployed.
    #[serde(rename = "ref")]
    pub reference: String,
    /// The commit GitHub resolved `ref` to.
    pub sha: String,
    /// When `commit` went live: the success of the oldest deployment in the run of newest ones that
    /// each contain it, RFC 3339.
    #[schemars(extend("format" = "date-time"))]
    pub time: String,
}

/// The intake could not read the deployments of an environment: a missing repository or
/// environment, or a token that may not read them. At most one a UTC day for each.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeploymentUnreadable {
    /// `owner/name`.
    pub repo: String,
    /// The GitHub environment.
    pub environment: String,
    /// What GitHub or the intake said.
    pub error: String,
    /// Why: `permission` for a 403, `repository` for a 404 on the repository, `token` for a 401,
    /// or `environment` when the repository has no environment of that name.
    pub cause: DeploymentCause,
    /// With `permission`: the permission the refused call needs, such as `Deployments: read`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission: Option<String>,
    /// With `environment`: the repository's environments, at most 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environments: Option<Vec<String>>,
    /// With `environments`: how many the repository has, more than listed when it has over 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment_count: Option<u64>,
    /// When the environment turned unreadable, RFC 3339. A restart continues the outage.
    #[schemars(extend("format" = "date-time"))]
    pub since: String,
    /// When the intake read it, RFC 3339.
    #[schemars(extend("format" = "date-time"))]
    pub time: String,
}

/// Why the intake could not read an environment's deployments.
#[derive(JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DeploymentCause {
    Permission,
    Repository,
    Token,
    Environment,
}

/// The intake read an environment that a deploy hold watches: on its first good read, the first
/// after it was unreadable, and whenever the watched commits GitHub does not
/// know change. It ends what an unreadable environment said.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeploymentRead {
    /// `owner/name`.
    pub repo: String,
    /// The GitHub environment.
    pub environment: String,
    /// The watched commits GitHub's compare answered 404 or 422 for, such as a branch commit
    /// lost in a squash merge.
    pub unknown: Vec<String>,
    /// The repository's environments, at most 100, read at most once an hour. Absent when GitHub
    /// refused them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environments: Option<Vec<String>>,
    /// With `environments`: how many the repository has, more than listed when it has over 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment_count: Option<u64>,
    /// When the intake read it, RFC 3339.
    #[schemars(extend("format" = "date-time"))]
    pub time: String,
}

/// A review submitted on a pull request; pending reviews are skipped.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewSubmitted {
    #[serde(flatten)]
    pub pull: PullRequest,
    /// `approved`, `changes_requested`, `commented` or `dismissed`, at poll time.
    pub state: String,
    /// The review's summary Markdown, as written; empty when the reviewer wrote none.
    pub body: String,
    /// The commit the review was written on, which `head_sha` passes once a commit is pushed after it.
    pub commit: Option<String>,
    /// The GitHub login who reviewed.
    pub actor: Option<String>,
    /// True when a bot reviewed; absent otherwise. A trigger starts a task from a bot's review
    /// only when its `commenter` filter names the bot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot: Option<bool>,
    /// The GitHub login who opened the pull request; absent when GitHub does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Whether the pull request was open when the intake read it.
    pub open: bool,
    /// `open`, `merged` or `closed`: the pull request's state when the intake read it. Feedback on
    /// a merged or closed pull request still reaches the task that owned it, for 7 days after that
    /// task ended. An older intake leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull_state: Option<String>,
    /// GitHub's review id.
    pub github_id: u64,
    /// GitHub's `author_association` of the author, such as `OWNER`, `COLLABORATOR` or `NONE`.
    /// It depends on the token that read it: `write_access` says who may reach a task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub association: Option<String>,
    /// Whether the author has write access to the repository: the association is `OWNER`,
    /// `MEMBER` or `COLLABORATOR`, or GitHub gives the login `admin` or `write` permission. Absent
    /// when `association` is, and from an older intake's events. `false` reaches no task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub write_access: Option<bool>,
    /// Whether the login `gh api user` names wrote it, the login a worker posts as; absent while
    /// `gh` cannot say. A comment another login wrote wakes its task even when it was written
    /// during the agent's turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<bool>,
    /// Whether an agent wrote it: `own`, and its body holds `<!-- agent-comment -->`, or its body is
    /// empty and every thread comment it wraps holds that; absent while `gh` cannot say. An agent's
    /// review starts no task. The person's wakes its task even when it was written during the
    /// agent's turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<bool>,
    /// Whether it is a person's review that Priory copied to GitHub: `own`, and its body, or each
    /// thread comment it wraps, holds `<!-- priory-review:`. Then `agent` is true too, so it starts
    /// and wakes nothing. Absent unless true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy: Option<bool>,
    /// The `X-GitHub-Delivery` of the webhook delivery that reported it; absent when a poll did.
    /// GitHub does not sign it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A comment on a pull request's conversation; bots' comments are skipped.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PullRequestComment {
    #[serde(flatten)]
    pub pull: PullRequest,
    /// The GitHub login who commented; null for a deleted user.
    pub actor: Option<String>,
    /// The GitHub login who opened the pull request; absent when GitHub does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Whether the pull request was open when the intake read it.
    pub open: bool,
    /// `open`, `merged` or `closed`: the pull request's state when the intake read it. Feedback on
    /// a merged or closed pull request still reaches the task that owned it, for 7 days after that
    /// task ended. An older intake leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull_state: Option<String>,
    /// The comment's Markdown, as written.
    pub body: String,
    /// GitHub's comment id.
    pub github_id: u64,
    /// GitHub's `author_association` of the author, such as `OWNER`, `COLLABORATOR` or `NONE`.
    /// It depends on the token that read it: `write_access` says who may reach a task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub association: Option<String>,
    /// Whether the author has write access to the repository: the association is `OWNER`,
    /// `MEMBER` or `COLLABORATOR`, or GitHub gives the login `admin` or `write` permission. Absent
    /// when `association` is, and from an older intake's events. `false` reaches no task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub write_access: Option<bool>,
    /// Whether the login `gh api user` names wrote it, the login a worker posts as; absent while
    /// `gh` cannot say. A comment another login wrote wakes its task even when it was written
    /// during the agent's turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<bool>,
    /// Whether an agent wrote it: `own`, and its body holds `<!-- agent-comment -->`; absent while
    /// `gh` cannot say. An agent's comment starts no task. The person's unmarked one wakes its task
    /// even when it was written during the agent's turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<bool>,
    /// Whether it is a person's review that Priory copied to GitHub: `own`, and its body, or each
    /// thread comment it wraps, holds `<!-- priory-review:`. Then `agent` is true too, so it starts
    /// and wakes nothing. Absent unless true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy: Option<bool>,
    /// The `X-GitHub-Delivery` of the webhook delivery that reported it; absent when a poll did.
    /// GitHub does not sign it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A comment in a review thread on a pull request's diff; bots' comments are skipped.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewThreadComment {
    #[serde(flatten)]
    pub pull: PullRequest,
    /// The GitHub login who commented; null for a deleted user.
    pub actor: Option<String>,
    /// The GitHub login who opened the pull request; absent when GitHub does not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Whether the pull request was open when the intake read it.
    pub open: bool,
    /// `open`, `merged` or `closed`: the pull request's state when the intake read it. Feedback on
    /// a merged or closed pull request still reaches the task that owned it, for 7 days after that
    /// task ended. An older intake leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull_state: Option<String>,
    /// The comment's Markdown, as written.
    pub body: String,
    /// The file the thread is on.
    pub path: String,
    /// The line of the diff's new side the comment is on; null once the line is outdated.
    pub line: Option<u64>,
    /// The thread: the id of its first comment.
    pub thread: u64,
    /// GitHub's comment id.
    pub github_id: u64,
    /// GitHub's `author_association` of the author, such as `OWNER`, `COLLABORATOR` or `NONE`.
    /// It depends on the token that read it: `write_access` says who may reach a task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub association: Option<String>,
    /// Whether the author has write access to the repository: the association is `OWNER`,
    /// `MEMBER` or `COLLABORATOR`, or GitHub gives the login `admin` or `write` permission. Absent
    /// when `association` is, and from an older intake's events. `false` reaches no task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub write_access: Option<bool>,
    /// Whether the login `gh api user` names wrote it, the login a worker posts as; absent while
    /// `gh` cannot say. A comment another login wrote wakes its task even when it was written
    /// during the agent's turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<bool>,
    /// Whether an agent wrote it: `own`, and its body holds `<!-- agent-comment -->`; absent while
    /// `gh` cannot say. An agent's comment starts no task. The person's unmarked one wakes its task
    /// even when it was written during the agent's turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<bool>,
    /// Whether it is a person's review that Priory copied to GitHub: `own`, and its body, or each
    /// thread comment it wraps, holds `<!-- priory-review:`. Then `agent` is true too, so it starts
    /// and wakes nothing. Absent unless true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy: Option<bool>,
    /// The `X-GitHub-Delivery` of the webhook delivery that reported it; absent when a poll did.
    /// GitHub does not sign it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A check run completed on a pull request's head commit, once per pull request.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckRunCompleted {
    #[serde(flatten)]
    pub pull: PullRequest,
    /// The check run's name, as branch protection names a required check.
    pub name: Option<String>,
    /// `success`, `failure`, `neutral`, `cancelled`, `skipped`, `timed_out`, `action_required`,
    /// `stale` or `startup_failure`.
    pub conclusion: Option<String>,
    /// The slug of the GitHub App that ran the check.
    pub app: Option<String>,
    /// What started the run: `workflow:<id>:<event>` for a GitHub Actions workflow, with `:<branch>`
    /// on a merge commit, or else `suite:<id>`, its check suite, or else `run:<id>`. A run with a
    /// higher id of the same app, name and origin on the same commit supersedes it, unless it says
    /// less about the commit: a cancelled run says least, then a skipped or neutral one, then any
    /// other. Absent from an older intake's event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Check runs on the same commit not completed at the poll, counting those past the first 100
    /// and leaving out superseded ones. On a pull request's head, a check whose runs of its app and
    /// name were all cancelled counts too, unless `failing` is above 0.
    pub pending: u64,
    /// Check runs on the same commit completed with a conclusion other than success, neutral or
    /// skipped, leaving out superseded ones and a cancelled run that `superseded_by` passed. On a
    /// pull request's head, a cancelled run never counts.
    pub failing: u64,
    /// On a pull request's head: the checks whose runs of their app and name were all cancelled,
    /// with no other completed run, at the poll. Such a check needs a rerun. Absent on a merge
    /// commit and from an older intake's event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<u64>,
    /// GitHub's check run id.
    pub github_id: u64,
    /// For a cancelled run on a merge commit: the later commit of the base branch whose run of the
    /// same name succeeded, so the cancelled run counts as passing. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    /// For a red check: its first error line, from its first failure annotation other than GitHub
    /// Actions' `Process completed with exit code N.`, else from its output's title, trimmed and
    /// cut to 200 characters. Absent when neither has one, or when GitHub did not answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A snapshot of a pull request head's check runs: the first time a poll finds any, or none past
/// the 5-minute grace period.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckRuns {
    #[serde(flatten)]
    pub pull: PullRequest,
    /// How many check runs the head had at the poll.
    pub runs: u64,
    /// The checks whose runs were all cancelled, with no other completed run, at the poll. Absent
    /// from an older intake's event.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<u64>,
    /// When GitHub last updated the pull request, before the poll.
    #[schemars(extend("format" = "date-time"))]
    pub updated_at: String,
    #[serde(flatten)]
    pub source: Source,
}

/// An open pull request that conflicts with its base, as GitHub's `mergeable` reads
/// `CONFLICTING`: once per head and base tip.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PullRequestConflicted {
    #[serde(flatten)]
    pub pull: PullRequest,
    /// The tip of the base branch the head conflicts with.
    pub base_sha: String,
    #[serde(flatten)]
    pub source: Source,
}

/// A pull request whose conflict the intake published reads `MERGEABLE` again, or has another
/// base: once per conflict it ends.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PullRequestConflictEnded {
    #[serde(flatten)]
    pub pull: PullRequest,
    /// The tip of the base branch at the poll; null when GitHub names none.
    pub base_sha: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// An open pull request whose draft state differs from the one the intake last published: a
/// draft the first time the intake sees it, then at each change either way.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PullRequestDraftState {
    #[serde(flatten)]
    pub pull: PullRequest,
    /// Whether GitHub marks it a draft.
    pub draft: bool,
    #[serde(flatten)]
    pub source: Source,
}

/// The check runs at the tip of a base branch that an open pull request with a red check merges
/// into, or of a branch under it in a stack, once per tip and set of red and pending checks.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BranchCheckRuns {
    /// `owner/name`.
    pub repo: String,
    /// The base branch, such as `main`.
    pub branch: String,
    /// The tip commit the check runs ran on.
    pub head_sha: String,
    /// The tip commit's page.
    pub url: String,
    /// The names of the checks whose newest run at the tip failed or was cancelled, sorted.
    pub red: Vec<String>,
    /// The names of the checks whose newest run at the tip has not concluded.
    pub pending: Vec<String>,
    /// The names of the checks whose newest run at the tip succeeded, was neutral or skipped.
    pub passed: Vec<String>,
    /// The first error line of each red check that has one, by name. The daemon compares it with
    /// the pull request's line for the same check.
    #[serde(default)]
    pub errors: std::collections::BTreeMap<String, String>,
    /// The base of the open pull request that heads `branch`, as in a stack; absent when none
    /// does. The daemon follows it down to the trunk.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// An open pull request that asks a person for a review, as GitHub's search lists it.
#[derive(JsonSchema)]
pub struct RequestedPull {
    /// `owner/name`.
    pub repo: String,
    /// The pull request number.
    pub pull_request: u64,
    /// The pull request title when the intake polled.
    pub title: String,
    /// The pull request's page on GitHub.
    pub url: String,
    /// The GitHub login who opened it; null for a deleted user.
    pub author: Option<String>,
    /// When the intake first found the request: the time of that poll.
    #[schemars(extend("format" = "date-time"))]
    pub since: String,
}

/// A pull request that asks a person for a review and did not at the previous poll.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewRequested {
    #[serde(flatten)]
    pub pull: RequestedPull,
    /// The GitHub login asked for the review, as the trigger names it.
    pub reviewer: String,
    #[serde(flatten)]
    pub source: Source,
}

/// A pull request that left a person's review requests since the previous poll: they reviewed it,
/// someone removed the request, or it closed.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewRequestRemoved {
    #[serde(flatten)]
    pub pull: RequestedPull,
    /// The GitHub login asked for the review, as the trigger names it.
    pub reviewer: String,
    /// Whether the reviewer submitted a review since `since`. False means the request ended some
    /// other way: someone removed it, or the pull request closed.
    pub reviewed: bool,
    #[serde(flatten)]
    pub source: Source,
}

/// The fields of a Linear issue every Linear event carries, as the intake saw it.
#[derive(JsonSchema)]
pub struct LinearIssue {
    /// The issue identifier, such as `ENG-7`.
    pub issue: String,
    /// Linear's id of what the event is about: the issue, history entry or comment. A webhook's
    /// state change has no history entry, so it holds the issue's id.
    pub linear_id: String,
    /// The issue title.
    pub title: String,
    /// The issue's page, or the comment's for a comment.
    pub url: String,
    /// The issue's team key.
    pub team: String,
    /// The issue's project name; null without one.
    pub project: Option<String>,
    /// Linear's id of the issue's project; null without one.
    pub project_id: Option<String>,
    /// The issue's state name.
    pub state: String,
    /// The issue's label names.
    pub labels: Vec<String>,
    /// The issue's description in Markdown, trimmed and cut at 20,000 characters with a note;
    /// absent when it has none, when the issue left a view, and from `linear.issue.updated` and
    /// `linear.comment.created`, which wake a task that already has it. Untrusted text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_description: Option<String>,
}

/// Where a Linear issue stands in its project, as the intake saw it.
#[derive(JsonSchema)]
pub struct IssueOrder {
    /// Linear's id of the project.
    pub project_id: String,
    /// The issue's milestone; null without one.
    pub milestone: Option<MilestoneOrder>,
    /// The issue's manual order in Linear. Lower comes first.
    pub sort_order: f64,
}

/// Where a milestone stands in its project.
#[derive(JsonSchema)]
pub struct MilestoneOrder {
    /// Linear's id of the milestone.
    pub id: String,
    /// The milestone's manual order in its project. Lower comes first.
    pub sort_order: f64,
    /// The milestone's target date, `YYYY-MM-DD`; null without one.
    pub target_date: Option<String>,
}

/// An issue that entered or left a saved Linear view, or a Linear project's issues that a trigger's
/// filter keeps, since the previous poll.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewChanged {
    #[serde(flatten)]
    pub issue: LinearIssue,
    /// The view, as the trigger names it. View events only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    /// The stream, `linear.project:<project>`, then `:` and the trigger's filter as JSON when it has
    /// one. Project events only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    /// Where the issue stands in its project; null without a project, and absent from an issue the
    /// intake last read before it kept the order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<IssueOrder>,
    #[serde(flatten)]
    pub source: Source,
}

/// A saved Linear view whose filter changed since the previous poll. The issues the change brought
/// in or took out publish `linear.issue.entered` and `linear.issue.left` only when a pool trigger
/// with `backfill` watches the view, and then reach only those triggers' pools.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewFilterChanged {
    /// The view, as the trigger names it.
    pub view: String,
    /// The identifiers of the issues now in the view that were not in it at the previous poll.
    pub entered: Vec<String>,
    /// The identifiers of the issues in the view at the previous poll that are not in it now.
    pub left: Vec<String>,
    /// The pools of the view's `backfill` pool triggers, which the change fed; empty when no
    /// trigger heard it. Absent from events published before the field existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pools: Vec<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A Linear issue created.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinearIssueCreated {
    #[serde(flatten)]
    pub issue: LinearIssue,
    /// The Linear display name of who created it.
    pub actor: Option<String>,
    /// The identifiers of the open issues that block it; null past 20 relations.
    pub blockers: Option<Vec<String>>,
    /// The identifiers of the completed issues in `blockers` that wait for a release; absent
    /// unless `linear_blocker_closes` is `released`, or when `blockers` is null.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unreleased: Option<Vec<String>>,
    /// The `Linear-Delivery` of the webhook delivery that reported it; absent when a poll did.
    /// Linear does not sign it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// An entry of a Linear issue's history that moves it from one state to another.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinearStateChanged {
    #[serde(flatten)]
    pub issue: LinearIssue,
    /// The state it moved from; null from a webhook, whose payload names only its id.
    pub from: Option<String>,
    /// The state it moved to.
    pub to: String,
    /// The type of the state it moved to: `triage`, `backlog`, `unstarted`, `started`,
    /// `completed` or `canceled`. Linear's Duplicate state is of type `canceled`.
    pub to_type: Option<String>,
    /// The identifier of the issue it duplicates, as its `duplicate` relation names it; null
    /// without one and from a webhook.
    pub duplicate_of: Option<String>,
    /// The Linear display name of who moved it.
    pub actor: Option<String>,
    /// The identifiers of the open issues that block it; null past 20 relations.
    pub blockers: Option<Vec<String>>,
    /// The identifiers of the completed issues in `blockers` that wait for a release; absent
    /// unless `linear_blocker_closes` is `released`, or when `blockers` is null.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unreleased: Option<Vec<String>>,
    /// The `Linear-Delivery` of the webhook delivery that reported it; absent when a poll did.
    /// Linear does not sign it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// An entry of a Linear issue's history that edits its title, description, labels, assignee or
/// priority, or moves it to another team, for an issue a task owns or subscribes to. It never
/// names a trigger.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinearIssueUpdated {
    #[serde(flatten)]
    pub issue: LinearIssue,
    /// The fields the entry changed, of `title`, `description`, `labels`, `assignee` and
    /// `priority`, or `identifier` alone when it moved the issue to another team.
    pub changed: Vec<String>,
    /// The identifier the issue had before it moved to another team, which a task watched it by,
    /// when `changed` is `identifier`; absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_issue: Option<String>,
    /// The first 200 characters of the issue's description when the entry changed it, as the
    /// intake read it, not as the entry left it: Linear records no description text in history.
    /// Null otherwise.
    pub description: Option<String>,
    /// The Linear display name of who edited it.
    pub actor: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A Linear issue whose blocker changed, since Linear does not update an issue when its blocker
/// closes.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinearBlockers {
    #[serde(flatten)]
    pub issue: LinearIssue,
    /// The identifiers of the open issues that block it; null past 20 relations.
    pub blockers: Option<Vec<String>>,
    /// The identifiers of the completed issues in `blockers` that wait for a release; absent
    /// unless `linear_blocker_closes` is `released`, or when `blockers` is null.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unreleased: Option<Vec<String>>,
    /// The identifier of the blocker whose change published the event.
    pub blocker: String,
    #[serde(flatten)]
    pub source: Source,
}

/// A comment on a Linear issue.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinearCommentCreated {
    #[serde(flatten)]
    pub issue: LinearIssue,
    /// The comment, in Markdown.
    pub body: String,
    /// The Linear display name of who commented.
    pub actor: Option<String>,
    /// The `Linear-Delivery` of the webhook delivery that reported it; absent when a poll did.
    /// Linear does not sign it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A Sentry issue created, from a signed webhook delivery.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SentryIssueCreated {
    /// Sentry's issue id, such as `1234567890`.
    pub issue: String,
    /// The issue's short id, such as `PYTHON-Y`.
    pub short_id: String,
    /// The issue title.
    pub title: String,
    /// Where the error happened, such as a function; null when Sentry names none.
    pub culprit: Option<String>,
    /// The issue's page on Sentry.
    pub url: String,
    /// The slug of the issue's project.
    pub project: String,
    /// The issue's level, such as `error` or `fatal`; null when Sentry names none.
    pub level: Option<String>,
    /// The issue's category, such as `error`, `outage` or `feedback`; null when Sentry names none.
    pub category: Option<String>,
    /// Who created it: a user's name, an integration's, or `Sentry`.
    pub actor: Option<String>,
    /// The `Request-ID` of the delivery. Sentry does not sign it.
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A comment on a Figma file, from a webhook delivery with the right passcode.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FigmaFileCommentCreated {
    /// The file key, such as `zH44k2FUM629Fa4EMShiHL`.
    pub file: String,
    /// The file name; null when Figma names none.
    pub file_name: Option<String>,
    /// Figma's comment id.
    pub comment: String,
    /// The comment's text, each mention written as `@<handle>`.
    pub text: String,
    /// The id of the comment this one replies to; null for a top-level comment.
    pub parent: Option<String>,
    /// The handle of the person who commented; null when Figma names none.
    pub author: Option<String>,
    /// The handles of the people the comment mentions.
    pub mentions: Vec<String>,
    /// The file's page on Figma.
    pub url: String,
    /// The id of the webhook that delivered it.
    pub webhook: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A CloudWatch alarm's state change, from an EventBridge API destination.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CloudwatchAlarmStateChanged {
    /// The alarm's ARN, such as `arn:aws:cloudwatch:us-east-1:123456789012:alarm:ServerCpuTooHigh`.
    pub alarm: String,
    /// The alarm's name.
    pub name: String,
    /// The alarm's description; null when it has none.
    pub description: Option<String>,
    /// The new state: `ALARM`, `OK` or `INSUFFICIENT_DATA`.
    pub state: String,
    /// The state before; null when the event names none.
    pub previous_state: Option<String>,
    /// Why the state changed, in CloudWatch's words; null when the event gives none.
    pub reason: Option<String>,
    /// The AWS account id.
    pub account: Option<String>,
    /// The AWS region, such as `us-east-1`.
    pub region: Option<String>,
    /// The EventBridge event id, which stays the same across EventBridge's retries.
    pub delivery: String,
    #[serde(flatten)]
    pub source: Source,
}

/// A contact started an Intercom conversation, from a signed webhook delivery.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntercomConversationCreated {
    /// Intercom's conversation id, such as `1295`.
    pub conversation: String,
    /// The workspace id, the notification's `app_id`.
    pub workspace: String,
    /// The conversation's title; null when it has none.
    pub title: Option<String>,
    /// The first message's subject, as on an email; null when it has none.
    pub subject: Option<String>,
    /// The first message's text: plain text from API version 2.15, HTML before it.
    pub body: Option<String>,
    /// The name of whoever wrote the first message.
    pub author: Option<String>,
    /// The author's type, such as `user` or `lead`.
    pub author_type: Option<String>,
    /// The page where the contact started the conversation; null for email and bots.
    pub page: Option<String>,
    /// The notification's id, which starts with `notif_`. Intercom signs it with the body.
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A Honeycomb Trigger fired, from a webhook delivery that carried the Shared Secret.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoneycombTriggerFired {
    /// Honeycomb's Trigger id, such as `JwwZxfcP5kH`.
    pub trigger: String,
    /// The Trigger's name.
    pub name: String,
    /// The Trigger's description; null when it has none.
    pub description: Option<String>,
    /// The Trigger's page on Honeycomb.
    pub url: String,
    /// The Honeycomb environment the Trigger belongs to; null when the payload names none.
    pub environment: Option<String>,
    /// Honeycomb's one-line summary of the alert.
    pub summary: Option<String>,
    /// The id of this firing, the same across Honeycomb's retries.
    pub instance: String,
    /// The query result that fired the Trigger.
    pub result_url: Option<String>,
    /// The `X-Honeycomb-Webhook-Delivery-ID` of the delivery.
    pub delivery: Option<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A message posted in a Slack trigger's channel, outside a thread.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlackPosted {
    /// The channel id.
    pub channel: String,
    /// Slack's id of the message: seconds since the epoch, with microseconds.
    pub ts: String,
    /// The Slack user id of the author.
    pub user: Option<String>,
    /// The message, in Slack's markup.
    pub text: String,
    /// The names of the files uploaded with it; empty when none.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A reply in a thread an open `slack_reply` wait names. It never names a trigger.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlackReplied {
    /// The channel id.
    pub channel: String,
    /// The `ts` of the thread's first message.
    pub thread_ts: String,
    /// Slack's id of the reply.
    pub ts: String,
    /// The Slack user id of the author.
    pub user: Option<String>,
    /// The author's display name, from Slack's `users.info`; the user id when Slack does not
    /// answer, as without the `users:read` scope; null with no user id.
    pub actor: Option<String>,
    /// The reply, in Slack's markup.
    pub text: String,
    /// The names of the files uploaded with it; empty when none.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(flatten)]
    pub source: Source,
}

/// A schedule trigger's firing.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScheduleFired {
    /// The trigger's name.
    pub trigger: String,
    /// When the firing was due, RFC 3339 in UTC.
    #[schemars(extend("format" = "date-time"))]
    pub scheduled: String,
}

/// A task asked for by hand with `priory request`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CliRequested {
    /// The request, as typed.
    pub text: String,
    /// `$USER`, or the Slack user who sent the shortcut's form as `<username> (<user id>)`; null when
    /// `$USER` is unset. Absent when `by` is set.
    #[serde(default)]
    pub person: Option<String>,
    /// `daemon` when the daemon published it for a run of `task`: a `priory add` or `priory
    /// request` inside the run, a later check or a finding's fix task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// When the command ran, RFC 3339.
    #[schemars(extend("format" = "date-time"))]
    pub time: String,
    /// `--repo`, a GitHub `owner/name`: `priory request` refuses any other shape.
    pub repo: Option<String>,
    /// The task whose run asked for it, by its number on `runner`, when `by` is `daemon`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<i64>,
    /// The runner that holds `task`, in a factory with runners.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    /// For a person's message to an abbot: the abbot's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abbot: Option<String>,
    /// For a message to an abbot about a report: the report, with its headline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<crate::abbot::About>,
}

/// A request for a task. Only this message creates a task.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskRequested {
    /// The workflow the task starts.
    pub workflow: String,
    /// Which events are the same work, such as `github:owner/name#42` or `linear:ENG-7`.
    pub key: String,
    /// The tracker items the task is about, such as `linear:ENG-7`: a second request of the same
    /// workflow that shares one joins the active task, a request of another workflow starts nothing
    /// while one is active, and a pool's refill settles against the last one. Absent from older
    /// binaries, and for a key that names no tracker item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subjects: Option<Vec<String>>,
    /// True from `priory request --again`: the request was sent anew, though an earlier one had
    /// its key and text. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub again: Option<bool>,
    /// True from `priory request --alongside` or `priory add --alongside`: the task starts though
    /// an active task of another workflow holds one of its subjects. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alongside: Option<bool>,
    /// From `priory request --approved-by` or the outside `add` tool's `approvedBy`: the ask in
    /// which a person approved the task's plan, which its approval step may take. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_by: Option<crate::request::ApprovedBy>,
    /// The trigger's or the request's band.
    pub band: Option<String>,
    /// The trigger's or the request's lane; null when `lanes.toml` derives it.
    pub lane: Option<String>,
    /// The trigger's name, or `cli`.
    pub trigger: String,
    /// The `id` of the source event's message.
    #[schemars(extend("format" = "uuid"))]
    pub source: String,
    /// The Linear issue's team key. Linear sources only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    /// The Linear issue's project name, or null without one. Linear sources only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<Option<String>>,
    /// Where the Linear issue stands in its project, which orders the task in the queue; null
    /// without a project. Linear view and project sources only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<IssueOrder>,
    /// The repository the task works in: `priory request --repo` for a CLI request, the pull
    /// request's for a review request. Those sources only. A task whose `repo` is not a GitHub
    /// `owner/name` blocks before its first run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<Option<String>>,
    /// Files the task held: the trigger's `hold`, or `priory request --hold`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<Hold>,
    /// The task's TL;DR, from `priory request --tldr`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tldr: Option<String>,
    /// How the new task relates to existing ones, from `priory request --relates`. The daemon skips
    /// a relation to a task that does not exist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relates: Option<Vec<crate::request::Relation>>,
    /// Who answers the task's asks, from `priory request` or `priory add --intervention`; the
    /// trigger's when unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intervention: Option<priory_factory::factory::Intervention>,
    /// The lowest confidence at which the daemon answers the task's asks with their
    /// recommendation, from `priory request` or `priory add --auto-answer`: `high` or `medium`;
    /// the trigger's when unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_answer: Option<priory_factory::factory::Confidence>,
    /// The task's labels, which runner filters match: the trigger's `labels`, or `priory request`
    /// or `priory add --label`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend(
        "propertyNames" = { "pattern": "^[a-z0-9][a-z0-9_.-]*$" },
        "additionalProperties" = { "type": "string", "pattern": "^[A-Za-z0-9_.:/-]+$" }
    ))]
    pub labels: Option<std::collections::BTreeMap<String, String>>,
    /// The batch a planning task plans, from `priory batch add`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<BatchRequest>,
    /// The outside session that added the task through `priory mcp --outside`: its hc terminal,
    /// then its Claude session id, or `outside` without an hc terminal. CLI sources only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// When the firing was due. Schedule sources only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "date-time"))]
    pub scheduled: Option<String>,
    /// When the firing was due as the civil time of the trigger's zone, such as
    /// `2026-11-19T10:00:00`. Schedule sources only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    /// The trigger's `prompt`, or null without one. Schedule sources only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<Option<String>>,
    /// The group of a debounced trigger that started the task. Debounced triggers only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub debounce: Option<RequestDebounce>,
    /// The task's title, in place of the source event's, from the trigger's `pre` script.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 200))]
    pub title: Option<String>,
    /// The task's request text, in place of the source event's, from the trigger's `pre` script.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Text the trigger's `pre` script adds after the request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// What the trigger's `pre` script did. Triggers with one only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pre: Option<PreRan>,
    /// True from `priory trigger try`: no irreversible step of the task runs, whatever its
    /// trigger says. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staged: Option<bool>,
    /// True when the keep-busy picker requests the task for an item of a pool: the daemon creates
    /// the task instead of keeping the request in the pool again. Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picked: Option<bool>,
    /// The runner whose pool the picker took the item from, in a factory of several runners. Only
    /// that runner claims the task. Picked requests only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runner: Option<String>,
    /// The `id` of the trigger's request that put the item in its pool. Every runner of a shared
    /// pool takes the item out when it reads the pick, and puts it back from this request when the
    /// pick is released. Picked requests only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "uuid"))]
    pub pool_item: Option<String>,
}

/// What a trigger's `pre` script did to a request: its name alone when it changed nothing.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreRan {
    /// The script, `argv[0]` of the trigger's `[pre]`.
    pub script: String,
    /// The fields it changed: `title`, `text`, `context`, `band`, `lane` or `key`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<Vec<String>>,
    /// The band before and after.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub band: Option<FromTo<Option<String>>>,
    /// The lane before and after.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lane: Option<FromTo<Option<String>>>,
    /// The key before and after.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<FromTo<String>>,
    /// The title's length in characters before and after; null for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<FromTo<Option<u64>>>,
    /// The request text's length in characters before and after; null for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<FromTo<Option<u64>>>,
    /// The context's length in characters before and after; null for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<FromTo<Option<u64>>>,
    /// How long it ran. With `changed` or `failed` only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// How it failed, such as `exit 2: <stderr tail>`, on the request the trigger built.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// The question it asks a person, when it exited 3: the task is created held until they
    /// answer `release` or `drop`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
}

/// A value before and after a `pre` script.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FromTo<T> {
    pub from: T,
    pub to: T,
}

/// A trigger's `pre` script dropped a request: it exited 1, or failed with `on_error = "drop"`.
/// It takes the id the request would have had, so one decision stands per event and trigger.
/// The source event is still published.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntakeDropped {
    /// The trigger's name.
    pub trigger: String,
    /// The `id` of the source event's message.
    #[schemars(extend("format" = "uuid"))]
    pub source: String,
    /// The key the request had.
    pub key: String,
    /// The script, `argv[0]` of the trigger's `[pre]`.
    pub script: String,
    /// Its exit code; null when it was killed, timed out or could not start.
    pub exit: Option<i32>,
    /// The first line it printed on stdout when it exited 1, if any.
    pub reason: Option<String>,
    /// How long it ran.
    pub seconds: f64,
    /// How it failed, when `on_error = "drop"` dropped the request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// The held request's id, when the intake decision model called it noise.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "uuid"))]
    pub request: Option<String>,
    /// The intake model's `factory.decision.answered` record, with `request`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<serde_json::Value>,
}

/// The runner that held a task request for the intake decision model says what became of it, when
/// the model did not call it noise. Every runner routes the held request when it reads it. Its id
/// comes from the request's, so the log keeps one outcome per request.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntakeDecided {
    /// The held request's id.
    #[schemars(extend("format" = "uuid"))]
    pub request: String,
    /// The request's trigger.
    pub trigger: String,
    /// The request's key.
    pub key: String,
    /// The band the model set; absent when the request keeps its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub band: Option<String>,
    /// With `band`: `band` (`from` and `to`), `probability` and `model`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decided: Option<serde_json::Value>,
    /// The `factory.decision.answered` record: `called`, `acted`, `why` and the answers.
    pub decision: serde_json::Value,
}

/// The intake polled its sources, once per tick on a Postgres log. Each runner records it as its
/// intake's health, which the desk's intake banner shows.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntakePolled {
    /// The host name of the machine whose intake polled. A message without it, from an intake before
    /// 1.3.26, records under `?`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Each source the tick polled, `github`, `linear` or `slack`, and its error; null when the
    /// poll succeeded.
    pub sources: std::collections::BTreeMap<String, Option<String>>,
    /// Each repository the GitHub poll fetched, as `owner/name`, and its fetch error; null when
    /// the fetch succeeded. Errors that name no repository, such as a review poll's, stay out. A
    /// message without it, from an intake before this field, records no repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repos: Option<std::collections::BTreeMap<String, Option<String>>>,
}

/// A runner claims a task's key: for a request no runner holds, to take over a waiting task of a
/// runner whose lease ended, or because a person gave it the task with `priory give`. The first
/// claim in log order that wins a key makes its runner the owner. Published by daemons of a factory
/// with several runners, and by `priory give`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskClaimed {
    /// The task's key, such as `github:owner/name#42`.
    pub key: String,
    /// The runner that claims it.
    pub runner: String,
    /// The `id` of the task request the owner creates the task from.
    #[schemars(extend("format" = "uuid"))]
    pub request: String,
    /// The runner it takes the key from, for a takeover or a gift.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// True when a person gave the task with `priory give` or the web view.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub given: Option<bool>,
    /// For a gift: `cli` for `priory give`, `serve` for the web view.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// True when the runner's task of the key ended before the factory had runners, so the claim
    /// only marks its request as handled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<bool>,
    /// The request's `subjects`. A fresh claim loses when an earlier claim of another key that has
    /// not ended holds one of them. Absent from older binaries, and for a request without subjects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subjects: Option<Vec<String>>,
    /// The `id` of the `priory.task.offered` it answers, from the runner the offer names. The key
    /// moves only at the owner's consent, an `ended` hold with outcome `moved`; until then the
    /// claim wins only as a takeover would. Absent on every other claim.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "uuid"))]
    pub offer: Option<String>,
}

/// The owner of a task that has waited for room offers it to a runner whose live want says it has
/// some. Only that runner answers, with a claim that names the offer or a decline. A hold or
/// another claim of the key before that answer voids the offer. Subject: the key.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskOffered {
    /// The task's key.
    pub key: String,
    /// The runner that owns it and offers it.
    pub runner: String,
    /// The runner whose want it answers, and the only one that may claim it.
    pub to: String,
    /// The `want` of that runner's `priory.runner.wanted`.
    pub want: String,
    /// The task's generation.
    pub generation: i64,
    /// The `id` of the task request its new owner creates the task from.
    #[schemars(extend("format" = "uuid"))]
    pub request: String,
    /// What the owner lacks, such as `load 108.00 on 22 CPUs`.
    pub reason: String,
    /// How long the task has waited for room, in seconds.
    pub waited: u64,
    /// The task's band, which a person may have changed since its request.
    pub band: Option<String>,
    /// Whether a person placed it in its band, so it starts before the tasks no person ordered.
    pub placed: bool,
    /// When it entered the queue, RFC 3339, so its new runner keeps its age.
    #[schemars(extend("format" = "date-time"))]
    pub queued: String,
}

/// The runner an offer names refuses it, with why, so its owner offers the task to the next want.
/// Subject: the key.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskDeclined {
    /// The task's key.
    pub key: String,
    /// The runner that declines.
    pub runner: String,
    /// The runner that offered it.
    pub from: String,
    /// The `id` of the `priory.task.offered` it declines.
    #[schemars(extend("format" = "uuid"))]
    pub offer: String,
    /// Why, such as `want taken` or a filter's refusal.
    pub reason: String,
}

/// What another runner may do with a task, as its owner says it each time it changes: `waiting`
/// (no run of it started, so it moves once its runner's lease ends), `kept` (started or asleep, so
/// it stays) or `ended` (done, failed or dropped).
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskHeld {
    /// The task's key.
    pub key: String,
    /// The runner that owns it.
    pub runner: String,
    /// `waiting`, `kept` or `ended`.
    pub hold: String,
    /// The task's generation: 1, then one more at each revive or reopen. A write from another
    /// machine names it, so the owner refuses one meant for an earlier generation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation: Option<i64>,
    /// The task's open hold, null when it has none. A runner given the task holds it so. A build
    /// before it sends none, and the runner given its task then holds it as its request says.
    pub spec: Option<HeldSpec>,
    /// The task's state, such as `running`, `asleep` or `done`. A build before it sends none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// The task's step. Left out before its first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// When the task's state last changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "date-time"))]
    pub changed: Option<String>,
    /// How an `ended` task ended: `done`, `failed`, `workflow` (dropped by its workflow), `person`
    /// (dropped by a person) or `moved` (dropped because another runner took its key). Ended holds
    /// only; a build before it sends none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    /// Who decided the end: `person` for a person's drop, else the task's workflow and step as
    /// `<workflow>/<step>`. Ended holds only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// The person's says the task keeps for its next run, at most the newest 20, oldest first. The
    /// runner that takes the task over keeps them for its first run. A build before it sends none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub says: Option<Vec<HeldSay>>,
    /// On the owner's consent to a move, an `ended` hold with outcome `moved`: the runner whose
    /// claim answered its offer, which owns the key from this message on. A build before offers
    /// reads the consent as the task's end.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// On the owner's consent: the `id` of the `priory.task.offered` that claim answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "uuid"))]
    pub offer: Option<String>,
    /// On the owner's consent: the task's band then, which it keeps on its new runner.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub band: Option<String>,
    /// On the owner's consent: whether a person had placed it in its band then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placed: Option<bool>,
    /// On the owner's consent: when it entered its owner's queue, RFC 3339.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queued: Option<String>,
    /// Why the owner would refuse a person's say to the task because no agent runs its step, else
    /// null. Not ended holds only. Another runner's page then draws no Say. A build before it
    /// sends none, and its task keeps Say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub say_refusal: Option<String>,
}

/// A person's say a task keeps for its next run, as the runner it moves to takes it.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HeldSay {
    /// The say's name on every runner, `<runner>:<prompt>`, after the runner that first kept it.
    pub id: String,
    /// The person's words, without the `A person says: ` its prompt adds.
    pub said: String,
}

/// A task's open hold, as the runner it moves to takes it.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HeldSpec {
    /// Why the task waits, shown to a person.
    pub reason: String,
    /// Its conditions not met yet. A batch entry's edge on another task stays with its runner, so a
    /// hold left with none waits for a person.
    pub conditions: Vec<HeldCondition>,
}

/// One condition of a held task.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HeldCondition {
    /// `person`, `time`, `task`, `merge`, `blockers`, `issue` or `parked`.
    pub kind: String,
    /// For `time`: the instant it passes, RFC 3339.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    /// For `task`: the key of the task it waits on, met once no runner holds it unended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// For `merge`, the pull request; for `blockers` and `issue`, the Linear issue; for `parked`,
    /// the pull request that keys the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    /// For `merge`: `release`, `drop` or `ask`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub if_closed: Option<String>,
}

/// A runner made a run grant: it binds a cloud run's session at the diocese's gateway. Published by a
/// runner once a cloud run's session started, or by `priory gateway grant`, whose token never
/// reaches the log.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunGranted {
    /// The grant's id.
    #[schemars(extend("format" = "uuid"))]
    pub grant: String,
    /// The token's SHA-256, in lowercase hex, on a grant made by hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// The cloud session the grant binds, `session_<id>`, on a cloud run's grant. The session
    /// signs in with the cloud key and `X-Priory-Session: cse_<id>`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// How long the grant lasts, in seconds from when the log took this message.
    pub seconds: u64,
    /// The key of the task whose cloud run the grant signs in; none on a grant made by hand.
    pub task: Option<String>,
    /// The cloud run's id on its runner; none on a grant made by hand.
    pub run: Option<i64>,
    /// The runner that made the grant and applies its calls; none on a grant made by hand, and on
    /// a factory with no runner files.
    pub runner: Option<String>,
}

/// The diocese's gateway hands a cloud session's tool call to the runner that made its grant.
/// Published by `priory gateway`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunCalled {
    /// The call's id. A session that calls again with the same arguments before it got a reply
    /// makes the same call, so the runner applies it once.
    #[schemars(extend("format" = "uuid"))]
    pub call: String,
    /// The grant the session signed in with.
    pub grant: String,
    /// The cloud run the grant names.
    pub run: i64,
    /// The runner the grant names; none on a factory with no runner files.
    pub runner: Option<String>,
    /// `ask`, `wait` or `result`.
    pub tool: String,
    /// The tool's arguments, as the session sent them.
    pub arguments: serde_json::Value,
}

/// A runner applied a call the gateway handed over, once, and replies with the tool's text.
/// Published by the runner's daemon.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunReplied {
    /// The call's id.
    pub call: String,
    /// The grant the call came with.
    pub grant: String,
    /// What the tool said.
    pub text: String,
    /// Whether the tool refused the call.
    pub error: bool,
}

/// A run grant stops working: the gateway refuses its token from its next read of the log on.
/// Published by `priory gateway revoke`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunRevoked {
    /// The grant's id.
    pub grant: String,
}

/// A runner releases a pick of a shared pool: the runner that picked it lost its lease before its
/// claim of the item's key reached the log. Every runner puts the item back in its pool.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PoolReleased {
    /// The `id` of the picked task request it releases.
    #[schemars(extend("format" = "uuid"))]
    pub pick: String,
    /// The item's key, such as `linear:ENG-7`.
    pub key: String,
    /// The runner that picked it, whose lease ended.
    pub from: String,
    /// The runner that releases it.
    pub runner: String,
}

/// A runner served task requests itself, with no claim: it joined or coalesced them into a task of
/// its own, or kept them in a pool it picks. Every other machine stops listing them as waiting.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestSettled {
    /// The runner that served them.
    pub runner: String,
    /// The `id` of each task request it served.
    pub requests: Vec<String>,
}

/// A runner says what one priced record of its trace spent: a model step's end, a debate turn, or
/// a handler, summarizer, guide or subagent call. Every machine keeps it, and prices it with its own
/// `prices.toml`, so `priory costs` counts every runner.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StepCost {
    /// The runner that wrote the record.
    pub runner: String,
    /// The record's type, such as `factory.step.ended`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The record's `time`.
    #[schemars(extend("format" = "date-time"))]
    pub time: String,
    /// The task's key.
    pub key: Option<String>,
    /// The task's workflow.
    pub workflow: Option<String>,
    /// The task's step.
    pub step: Option<String>,
    /// The run's agent, or `handler`, `summarizer` or `guide` for those calls.
    pub agent: Option<String>,
    /// The record's model.
    pub model: Option<String>,
    /// The record's machine.
    pub machine: Option<String>,
    /// The task's repository when the record committed.
    pub repo: Option<String>,
    /// The task's lane when the record committed.
    pub lane: Option<String>,
    /// The record's tokens, or null when it has none.
    pub tokens: Option<CostTokens>,
}

/// A runner posts one of its runs as it starts and again as it ends, so every machine lists it.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunPosted {
    /// The runner that started the run.
    pub runner: String,
    /// The run's id on that runner.
    pub run: i64,
    /// The task's key.
    pub key: String,
    /// The task's title.
    pub title: Option<String>,
    /// The step the run works on.
    pub step: String,
    /// The run's agent.
    pub agent: Option<String>,
    /// When the run started.
    #[schemars(extend("format" = "date-time"))]
    pub started: String,
    /// When the run ended, null while it is live.
    pub ended: Option<String>,
    /// How the run ended, such as `exited`, null while it is live.
    pub end: Option<String>,
    /// Its result's outcome.
    pub outcome: Option<String>,
    /// The model its step's end recorded.
    pub model: Option<String>,
    /// The tokens its step's end recorded.
    pub tokens: Option<CostTokens>,
}

/// A runner says a pull request that one of its tasks owned merged, so every machine counts the
/// merge.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrMerged {
    /// The runner whose task owned the pull request.
    pub runner: String,
    /// The task's key.
    pub key: Option<String>,
    /// The pull request, such as `owner/name#7`.
    pub pull_request: String,
    /// When it merged.
    #[schemars(extend("format" = "date-time"))]
    pub time: String,
}

/// The tokens of a priced record.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CostTokens {
    pub input: Option<i64>,
    pub output: Option<i64>,
    pub cache_read: Option<i64>,
    pub cache_write: Option<i64>,
    /// The part of `cache_write` the cache keeps for 1 hour; absent when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_1h: Option<i64>,
}

/// A person holds a task key, with `priory claim` or a session's `claim` tool: keep-busy passes over
/// it and no task of it starts its first step until `until`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyClaimed {
    /// The task key it holds, such as `linear:ENG-7`.
    pub key: String,
    /// Who holds it: a person's name, or `session:<session>` for a session's claim.
    pub by: String,
    /// When the claim lapses, at most 7 days after the message's `time`.
    #[schemars(extend("format" = "date-time"))]
    pub until: String,
    /// The session that claimed it, whose end releases it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// A person, or the end of the session that claimed it, lets go of a task key.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeyReleased {
    /// The task key it releases.
    pub key: String,
    /// Who releases it.
    pub by: String,
    /// The session whose claim it releases: a later claim by anyone else holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// A runner renews its lease, once a minute while its daemon runs. Its lease ends 30 minutes after
/// this message's `time`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunnerAlive {
    /// The runner, named by its hostname.
    pub runner: String,
    /// Whether the runner's queue is jammed, with its jam an alarm. A diocese ends its copy of the
    /// runner's jam when it is false. Absent means unknown: an older runner sends none.
    #[serde(default)]
    pub jam: Option<bool>,
    /// What the runner's build knows beyond the older ones, such as a message type it reads.
    /// Absent means none: an older runner sends no list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
}

/// A runner says it can start one more task now, with what it cannot start. It sends a new want 2
/// minutes after its last while its checks still pass. A reader keeps only each runner's newest
/// want, and only while it is less than 3 minutes old in log time. Subject: the runner.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunnerWanted {
    /// The runner that has room, named by its runner file.
    pub runner: String,
    /// The want's id, a UUID.
    pub want: String,
    /// Its room past its floors.
    pub room: WantedRoom,
    /// What it cannot start now.
    pub full: WantedFull,
    /// The repositories it has a clone of, as `owner/name`.
    pub clones: Vec<String>,
}

/// A want's room, rounded to a GB and a tenth of the load.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantedRoom {
    /// Free memory past its floor, in GB.
    pub memory_gb: u64,
    /// Free disk past its floor, in GB.
    pub disk_gb: u64,
    /// The 1-minute load.
    pub load: f64,
    /// The load it keeps under.
    pub ceiling: f64,
}

/// The lanes, triggers and batches a want's runner cannot start a task of now.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WantedFull {
    /// The lanes at their `max_running`.
    pub lanes: Vec<String>,
    /// The triggers at their `max_running`.
    pub triggers: Vec<String>,
    /// The lanes at the review limit.
    pub review_lanes: Vec<String>,
    /// Whether the review limit holds the tasks with no lane.
    pub review_no_lane: bool,
    /// The batches at the review limit or the rollout window, each by its key.
    pub review_batches: Vec<String>,
    /// The lanes at a spend cap.
    pub spend_lanes: Vec<String>,
    /// The triggers at a spend cap.
    pub spend_triggers: Vec<String>,
}

/// A runner lists what its intake would watch: its open waits, holds, subscriptions and task
/// branches. Its daemon posts the list on start, when it changes and once a day. An intake keeps
/// each runner's newest list, for 7 days after its `time`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchPosted {
    /// The runner, named by its runner file, or by its hostname in a factory of one runner.
    pub runner: String,
    /// Every resource it watches. An empty list stops every watch of the runner.
    pub watches: Vec<Watched>,
}

/// One resource a runner watches.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Watched {
    /// `github:<owner/name>#<number>`, `github:<owner/name>@<branch>`, `linear:<issue>` or
    /// `slack:<channel>:<thread ts>`.
    pub resource: String,
    /// The time the intake reads it from, RFC 3339.
    pub since: String,
    /// Which the intake reads first when a source limits its reads: 0 for an open wait or hold, 1
    /// for an active task, 2 for a task that ended, 3 for a pull request a task owned that closed in
    /// the last 7 days, whose reviews and comments the intake still reads.
    pub rank: u8,
    /// True for a pull request step of a runbook the runner holds. A failed read of a repository
    /// that only such watches name stays out of the GitHub source's health, and the intake reads
    /// such a pull request by number once when it is not open. Absent on any other watch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runbook: Option<bool>,
    /// True for an open wait or hold on a pull request no active task of the runner works on, so
    /// another runner may start a task for a comment on it. Absent on any other watch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only_waits: Option<bool>,
}

/// The diocese's view daemon says the log is up, once a minute. A runner's lease does not run
/// across a gap of more than 3 minutes between two of these, which means the log was down.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DioceseAlive {
    /// The diocese's machine, named by its hostname.
    pub diocese: String,
    /// The diocese serves the web view, a browser subscribes there, and it sends ask
    /// notifications, so runners send none for asks while it is heard. Absent means false.
    #[serde(default)]
    pub pushes: bool,
    /// The diocese also sends the notifications of runners' notes, so a runner sends none for
    /// its own notes while it is heard. Absent means false: an older diocese sends none.
    #[serde(default)]
    pub pushes_notes: bool,
    /// The diocese also sends the notifications of runners' queue jams, so a runner sends none for
    /// its own jam while it is heard. Absent means false: an older diocese sends none.
    #[serde(default)]
    pub pushes_jams: bool,
}

/// A person answers an ask of another runner, with `priory answer RUNNER:ASK`. Only that runner
/// applies it, with the revision check of a local answer.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskAnswered {
    /// The runner whose ask it answers.
    pub runner: String,
    /// The ask's id on that runner.
    pub ask: i64,
    /// The question revision the person read.
    pub revision: i64,
    /// The answer.
    pub text: String,
    /// True when the person confirmed that the answer runs the ask's command.
    pub run: bool,
    /// Where the answer came from: `cli` or `serve`.
    pub by: String,
    /// Comments on lines of the plan the answered revision shows, stored with the answer: each a
    /// part's path or its end, such as `.priory/plan.md`, or null for the result's summary, a line
    /// range and a text.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<AnswerComment>,
    /// The answer's own message id, which the runner's `priory.ask.applied` names.
    #[schemars(extend("format" = "uuid"))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submission: Option<String>,
}

/// A comment that rides an answer to another runner's ask.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnswerComment {
    /// The part's path, or its end such as `.priory/plan.md`; null for the result's summary.
    pub file: Option<String>,
    /// The first line, from 1.
    pub first: u64,
    /// The last line.
    pub last: u64,
    /// What the person wrote.
    pub body: String,
}

/// A person dismisses an ask of another runner, with `priory dismiss RUNNER:ASK` or its endpoint.
/// Only that runner applies it, with the checks of a local dismiss.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskDismissed {
    /// The runner whose ask it dismisses.
    pub runner: String,
    /// The ask's id on that runner.
    pub ask: i64,
    /// The question revision the person read.
    pub revision: i64,
    /// The dismiss's own message id, which the runner's `priory.ask.applied` names.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
}

/// A runner posts one of its asks each time any part of it that a view shows changes: asked,
/// revised, answered, refused, dismissed or withdrawn. Every other runner keeps the post with the
/// highest `version` and lists the ask as `<runner>:<ask>`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskPosted {
    /// The runner that owns the ask.
    pub runner: String,
    /// The ask's id on that runner.
    pub ask: i64,
    /// Raised by every change the post shows. A refused answer raises it, never the question's
    /// `revision`.
    pub version: i64,
    /// `step`, `agent` or `outside`: who asked.
    pub kind: String,
    /// The ask as the runner's own `priory asks --json` lists it, with its `state`, `revision`,
    /// `revisions` and `refused`.
    pub listed: serde_json::Value,
    /// The plan an open ask's current revision shows, as the owner's task detail serves it in
    /// `plan_file`, or null. An older runner leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_file: Option<serde_json::Value>,
    /// The pictures and videos the ask shows, without their bytes: each with its `n`, `path`,
    /// `alt`, `kind`, `media`, `bytes`, `width`, `height`, `duration_ms`, and its `sha256` or the
    /// `reason` it shows none. An older runner leaves it out, and an older reader ignores it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pictures: Option<Vec<serde_json::Value>>,
}

/// A machine whose page shows another runner's ask wants the bytes of one of its pictures, once a
/// minute at most while the page waits. Only that runner answers, with `priory.ask.picture.sent`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PictureWanted {
    /// The runner that owns the ask.
    pub runner: String,
    /// The ask's id on that runner.
    pub ask: i64,
    /// The picture's place in the ask, from 0.
    pub n: i64,
    /// The hash of the bytes the ask's post names.
    pub sha256: String,
    /// The log consumer of the machine that wants them, which alone keeps the parts.
    pub from: String,
    /// The message's own id.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
}

/// A runner sends one part of a picture's bytes to a desk that wanted it, at most 8 parts a second
/// and after every other message it sends. The machine that wanted it joins the parts and checks
/// them against the post. A runner that no longer keeps the bytes sends `reason` and no part.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PictureSent {
    /// The runner that owns the ask.
    pub runner: String,
    /// The ask's id on that runner.
    pub ask: i64,
    /// The picture's place in the ask, from 0.
    pub n: i64,
    /// The hash of the bytes, as the ask's post names it.
    pub sha256: String,
    /// This part's place among the parts, from 0. Absent with `reason`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<i64>,
    /// How many parts the bytes take. Absent with `reason`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<i64>,
    /// This part of the bytes in standard base64, at most 16 KB. The parts, joined in order and
    /// decoded, are the file. Absent with `reason`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Why the runner sends no bytes, such as `a no longer keeps this picture`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A machine whose page shows another runner's task wants the parts of its page that its post
/// leaves out, once a minute at most while the page is open. Only that runner answers, with
/// `priory.task.detail.sent`, and only when its factory sets `[log] task_details`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DetailWanted {
    /// The runner that holds the task.
    pub runner: String,
    /// The task's key.
    pub key: String,
    /// The log consumer of the machine that wants it, which alone keeps the reply.
    pub from: String,
    /// The message's own id.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
}

/// A runner sends the parts of a task's page that its post leaves out to the machine that wanted
/// them, as far as the web view draws them: its queued and held prompts, its scores, its
/// compactions and what it spent. Each string is cut at 4 KB, each list keeps its newest 40, the
/// whole stays under 64 KB, and a string that holds a secret's value or shape crosses as null with
/// `withheld`. A runner that holds no task of the key sends `reason`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DetailSent {
    /// The runner that holds the task.
    pub runner: String,
    /// The task's key.
    pub key: String,
    /// The log consumer of the machine that wanted it.
    pub to: String,
    /// When the runner read the task.
    pub read: String,
    /// The task's parts: `prompts`, `scores`, `context` and `spent_usd`, as `GET /api/tasks/{id}`
    /// names them, and `dropped`, the count of each list's items left out. Absent with `reason`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
    /// Why the runner sends no detail, such as `a holds no task of key cli:7`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A machine whose page shows another runner's live run wants its screen, every 10 seconds at
/// most while the page shows it. Only that runner answers, with `priory.run.screen.sent`, and only
/// when its factory sets `[log] task_screens`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScreenWanted {
    /// The runner that holds the run.
    pub runner: String,
    /// The run's id on that runner.
    pub run: i64,
    /// The log consumer of the machine that wants it, which alone keeps the reply.
    pub from: String,
    /// The message's own id.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
}

/// A runner sends a live run's screen to the machine that wanted it, with no scrollback and with
/// its secrets hidden as its own server hides them. A screen the same as the last one it sent to
/// that machine goes as `same` and its hash. A screen it cannot read, or whose secrets redaction
/// cannot hide, goes as `reason`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScreenSent {
    /// The runner that holds the run.
    pub runner: String,
    /// The run's id on that runner.
    pub run: i64,
    /// The log consumer of the machine that wanted it.
    pub to: String,
    /// When the runner read the screen.
    pub taken: String,
    /// The screen's hash, as `GET /api/runs/{id}/screen` gives it. Absent with `reason`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// The screen: `width`, `height`, `cursor`, `lines`, `cut` and `redacted`, as
    /// `GET /api/runs/{id}/screen` gives them. Absent with `same` and with `reason`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<serde_json::Value>,
    /// True when the screen is the one last sent to that machine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same: Option<bool>,
    /// Why the runner sends no screen, such as `the run ended`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A runner posts one of its tasks each time a part its page shows changes, while it is active and
/// once more when it ends. Every other machine keeps the post with the highest `version` and serves
/// it as `/api/tasks/<runner>:<key>`. Between those posts, a runner posts an active task's `doing`
/// alone, with no `task`, at most every 5 minutes and only when its sentence or time changed. Every
/// other machine puts it on the task post it follows, when it is newer than the one it has.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskPosted {
    /// The runner that holds the task.
    pub runner: String,
    /// The task's key.
    pub key: String,
    /// Raised by every task post of the runner, so a later post of the key wins. A post of `doing`
    /// alone repeats the version of the task's last post.
    pub version: i64,
    /// The task as the runner's own `/api/tasks/{id}` serves it, with only `key`, `workflow`,
    /// `step`, `stage`, `state`, `band`, `lane`, `reason`, `tldr`, `since`, `generation`, `progress`, `brief`,
    /// `plan`, `results`, `asks`, `steps` and `pull_request`. Each text is cut at 4 KB and a brief's
    /// request and description at 20 KB, each list keeps its newest 40, and a result's attachments
    /// keep only their `kind` and `caption`. The whole stays under 64 KB: past that, the oldest
    /// results, then asks, then steps go, and `dropped` counts what each list lost. Then the
    /// plan's and the brief result's `data` go, then their texts are cut to 512 bytes, and
    /// `dropped` names what each lost, such as `{"plan": ["data"]}`. An older runner's task has
    /// no `stage`. The task's `doing` comes with it, when it has one. Absent in a post of `doing`
    /// alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<serde_json::Value>,
    /// What the task's agent is doing, in a post that carries no `task`: its `text`, at most 140
    /// characters on one line, its `source`, `tool`, `message` or `progress`, and its `time`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doing: Option<Doing>,
}

/// What a task's agent is doing, as the task view's `doing` serves it.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Doing {
    /// One sentence, at most 140 characters, on one line with no control character. For `tool`,
    /// Priory's own words, such as "Running `cargo test`": a shell call names a program and a
    /// subcommand only from Priory's own list. For `message` and `progress`, the first sentence of
    /// the agent's text, each word that is not a plain word, a short number, a file or an issue
    /// number shown as `…`. A receiver keeps only a sentence it would write itself.
    pub text: String,
    /// `tool`: the agent's last tool call. `message`: its last message. `progress`: the
    /// `latestChange` of its last `progress` call.
    pub source: String,
    /// When the source said it, to the second.
    pub time: String,
}

/// A runner posts a note one of its tasks sent with the `notify` tool. Only a view-only machine
/// keeps it, as a report on its desk, and notifies for it as it does for another runner's ask.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotifyPosted {
    /// The runner whose task sent the note.
    pub runner: String,
    /// The key of the task that sent it.
    pub key: String,
    /// The note's one-line title, at most 80 characters: the desk row and the notification show only this.
    pub title: String,
    /// The note's detail, for the desk only, or null: at most 4,000 characters.
    pub text: Option<String>,
    /// The note's inbox sequence number on its runner, which a read names. An older runner leaves
    /// it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seq: Option<i64>,
}

/// A person read a note on some machine. The note's runner marks its own copy read, and every
/// view-only machine marks its copy read, so each desk drops it.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotifyRead {
    /// The runner whose task sent the note.
    pub runner: String,
    /// The note's inbox sequence number on that runner.
    pub seq: i64,
}

/// A runner posts its queue's jam when the jam turns an alarm, and again when it ends. Only a
/// view-only machine keeps it, on its desk, and notifies for a fresh one.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JamPosted {
    /// The runner whose queue jammed.
    pub runner: String,
    /// `opened` when the jam turned an alarm, `ended` when no head waits for room any more.
    pub state: JamState,
    /// The key of the task at the head of the queue.
    pub key: String,
    /// The resource the head lacks, or `unmeasured`.
    pub resource: String,
    /// How much of it the head lacks, such as `3.2 GB`, or null.
    pub missing: Option<String>,
    /// The runner's desk line for the jam: the head, what it lacks and what holds the room.
    pub line: String,
    /// When the head started to wait.
    pub since: String,
    /// The head's title. An older runner sends none, and neither does a head without a title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// What holds the room, oldest first. An older runner sends none, and its jam then shows its
    /// title alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holders: Option<Vec<JamHolder>>,
}

/// A live run's memory promise or a held memory grant that holds a jammed queue's room.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JamHolder {
    /// `run` for a live run's promise, `grant` for a held memory grant.
    pub holds: String,
    /// The task's id on the runner, or null for a grant a person holds.
    pub task: Option<i64>,
    /// The task's key, or null.
    pub key: Option<String>,
    /// The task's title, or null.
    pub title: Option<String>,
    /// The memory it holds, in bytes.
    pub bytes: u64,
    /// The memory it holds, such as `4.0 GB`.
    pub memory: String,
    /// When the run started or the grant was granted.
    pub since: String,
    /// `sweeper` or `jam agent` for a run of that task, else null.
    pub is: Option<String>,
    /// Whether an urgent wake stops the run at its next turn end.
    pub marked: Option<bool>,
}

/// Whether a posted jam opened or ended.
#[derive(JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum JamState {
    Opened,
    Ended,
}

/// A person comments on lines of the plan an ask of another runner shows, with
/// `POST /api/asks/RUNNER:ASK/comments`. Only that runner applies it, with the checks of a local
/// comment.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskCommented {
    /// The runner whose ask it comments on.
    pub runner: String,
    /// The ask's id on that runner.
    pub ask: i64,
    /// The question revision the person read.
    pub revision: i64,
    /// The part's path as the posted plan lists it; null for the result's summary.
    pub file: Option<String>,
    /// The first line, from 1.
    pub first: u64,
    /// The last line.
    pub last: u64,
    /// The text of those lines, joined by newlines.
    pub quote: String,
    /// What the person wrote.
    pub body: String,
    /// The message's own id, which the runner's `priory.ask.applied` names.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
}

/// A person removes a comment on the plan an ask of another runner shows, with
/// `POST /api/asks/RUNNER:ASK/comments/COMMENT/delete`. Only that runner applies it.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskUncommented {
    /// The runner whose ask the comment is on.
    pub runner: String,
    /// The ask's id on that runner.
    pub ask: i64,
    /// The question revision the person read.
    pub revision: i64,
    /// The comment's id on that runner.
    pub comment: i64,
    /// The message's own id, which the runner's `priory.ask.applied` names.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
}

/// A runner applied or refused an answer, dismiss or comment that another machine sent to one of
/// its asks.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AskApplied {
    /// The runner that owns the ask.
    pub runner: String,
    /// The ask's id on that runner.
    pub ask: i64,
    /// The `id` of the `priory.ask.answered`, `priory.ask.dismissed`, `priory.ask.commented` or
    /// `priory.ask.uncommented` message.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
    /// `answered`, `dismissed`, `commented`, `uncommented` or `refused`.
    pub outcome: String,
    /// Why it was refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A person on one runner resumes, revives, cancels, releases or says to a task of another, with
/// `priory resume RUNNER:KEY` and its siblings or their endpoints. Only that runner applies it, with
/// the checks of a local action, and only while it holds the key at that generation.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskActed {
    /// The runner the person sent it to.
    pub runner: String,
    /// The task's key.
    pub key: String,
    /// The task's generation the person saw.
    pub generation: i64,
    /// `resume`, `revive`, `cancel`, `release`, `say` or `unsay`.
    pub act: String,
    /// What `say` tells the task's agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The say `unsay` takes back, by its id in `priory.task.held`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
    /// The step `revive` restarts at, instead of the one the task ended on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// Where the action came from: `cli` or `serve`.
    pub by: String,
    /// The action's own message id, which the runner's `priory.task.applied` names.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
}

/// A runner applied or refused an action that another machine sent to one of its tasks.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskApplied {
    /// The runner the action was sent to.
    pub runner: String,
    /// The task's key.
    pub key: String,
    /// The generation the action named.
    pub generation: i64,
    /// The `id` of the `priory.task.acted` message.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
    /// `applied` or `refused`.
    pub outcome: String,
    /// Why it was refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A runner posts one of its tasks' reports each time the report's revision moves: a write by its
/// agent, a pick or a comment verb. Every other machine keeps the post with the highest `revision`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportPosted {
    /// The runner that holds the report.
    pub runner: String,
    /// The report's task, by its number on that runner.
    pub task: i64,
    /// The task's key.
    pub key: String,
    /// The report's revision, raised by each write, pick and comment verb.
    pub revision: i64,
    /// The revision its agent wrote last, which a pick on an open option may name.
    pub written: i64,
    /// When its agent wrote it last.
    pub put: String,
    /// The report as `priory report show --json` prints it on that runner, with each row's
    /// threads. Its `sections` are empty when `cut` is set. A report over 60 KB comes in parts
    /// instead, in `body`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<serde_json::Value>,
    /// The report's size in bytes, when it is over 512 KB: the post then carries no sections.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cut: Option<i64>,
    /// This post's place among the report's parts, from 0, when the report is over 60 KB.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<i64>,
    /// How many parts the report's revision takes. A machine shows the revision once it has
    /// them all, and the older revision until then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<i64>,
    /// This part of the report's JSON text. The parts, joined in order, are the report.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

/// A person on another machine picks an option on a runner's report. Only that runner applies it,
/// with the checks of `priory report pick`, and says what became of it in `priory.report.applied`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportPicked {
    /// The runner that holds the report.
    pub runner: String,
    /// The report's task, by its number on that runner.
    pub task: i64,
    /// The pick's id.
    pub pick: String,
    /// The option picked.
    pub option: String,
    /// The report's revision the person saw.
    pub expected: i64,
    /// Where it came from: `cli` or `serve`.
    pub by: String,
    /// The message's own id, which `priory.report.applied` names.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
}

/// A person on another machine comments on a part of a runner's report, sends several comments
/// on it at once, or replies in, resolves or reopens one of its threads. Only that runner applies it, with the checks of the same
/// `priory report` verb, and says what became of it in `priory.report.applied`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportCommented {
    /// The runner that holds the report.
    pub runner: String,
    /// The report's task, by its number on that runner.
    pub task: i64,
    /// `comment`, `reply`, `resolve` or `reopen`, `anchor` for a comment on a part that is no row
    /// named by its id or key, which a runner on a release before anchors refuses, or `several`
    /// for `comments`, which a runner on a release before them refuses whole.
    pub comment: String,
    /// The row's id or key for `comment`, the comment's number on that runner for the others, and
    /// empty for `anchor` and `several`.
    pub on: String,
    /// With `several`: up to 20 comments, each a `text` and a `row` or an `anchor`, as
    /// `POST /api/reports/comments` takes them. The runner stores all of them or none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comments: Option<Vec<serde_json::Value>>,
    /// With `anchor`: the part, as `POST /api/reports/comment` takes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<serde_json::Value>,
    /// The text of a comment or a reply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The report's revision the person saw, for `comment`, `anchor` and `several`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<i64>,
    /// Where it came from: `cli` or `serve`.
    pub by: String,
    /// The message's own id, which `priory.report.applied` names.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
}

/// A runner applied or refused a pick or comment verb that another machine sent to one of its
/// reports.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReportApplied {
    /// The runner that holds the report.
    pub runner: String,
    /// The report's task the write named, by its number on that runner.
    pub task: i64,
    /// The `submission` of the pick or comment verb.
    #[schemars(extend("format" = "uuid"))]
    pub submission: String,
    /// `applied` or `refused`.
    pub outcome: String,
    /// What the local verb prints, once applied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    /// Why it was refused, as the local verb says it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A person drops the requests of a key that no runner claimed, with `priory cancel KEY`. Every
/// machine drops the ones it holds as `unaccepted`. A claim on its way still wins.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskDropped {
    /// The key.
    pub key: String,
    /// Where the drop came from: `cli`.
    pub by: String,
}

/// An agent saves a memory with the `remember` tool, or removes one with `forget`. Each message is
/// one candidate, known by its `id`: its own task's later runs get it at once, and other tasks'
/// runs only once a person accepts it. A later write of the same name is a new candidate.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryWritten {
    /// The memory's name, in lowercase letters, digits and hyphens.
    pub name: String,
    /// When an agent should read the memory. Absent for a forget.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The fact. Absent for a forget.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// True for a forget: the candidate removes the memory of its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forget: Option<bool>,
    /// The key of the task whose run wrote it.
    pub task: String,
    /// The runner that wrote it, or null in a factory of one runner.
    pub runner: Option<String>,
    /// A lesson's approval step, as `<workflow>/<step>`. Present only on a lesson, which the daemon
    /// proposes when a person rejects an approval with a note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
}

/// A person accepts a memory candidate with `priory memories accept`. Every runner gives it to
/// every task's later runs. Between two accepted candidates of one name, the later accept in log
/// order wins.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryAccepted {
    /// The `id` of the `priory.memory.written` message.
    #[schemars(extend("format" = "uuid"))]
    pub candidate: String,
}

/// A person drops a memory candidate with `priory memories drop`. No run gets it, not even its own
/// task's. A drop of an accepted candidate retires it.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryDropped {
    /// The `id` of the `priory.memory.written` message.
    #[schemars(extend("format" = "uuid"))]
    pub candidate: String,
    /// True when a person drops a candidate already accepted, which retires it. A drop without it
    /// applies only to a candidate no one decided yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retire: Option<bool>,
}

/// A run appends an entry to its trigger's journal with `journal_append` or
/// `priory journal append`. Each message is one entry, known by its `id`. Every runner keeps it for
/// the trigger's later runs, unless the entry is over 16 KB, would take the journal past 8 MB, or
/// its `task` came from another trigger. `priory journal import` publishes it with a `person` and
/// no `task`.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JournalAppended {
    /// The trigger that requested the task whose run wrote it.
    pub trigger: String,
    /// The journal that holds it, `abbot-<id>` for an abbot's wake; the trigger's own when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub journal: Option<String>,
    /// What the entry is, such as `run`, `note` or `handover`.
    pub kind: String,
    /// The entry: a JSON value, or a string of Markdown.
    pub body: serde_json::Value,
    /// The key of the task whose run wrote it. A person's import has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The person who wrote it with `priory journal import`, when no task did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// The runner that wrote it, or null in a factory of one runner or a person's import.
    pub runner: Option<String>,
    /// The trigger's `keep` in its writer's factory, which every runner then prunes the journal by.
    /// Absent from a message older than retention.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep: Option<JournalKeep>,
    /// On a person's `heard` message to an abbot: the report it is about, without its headline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<crate::abbot::About>,
}

/// A run replaces a document of its trigger's journal with `journal_put` or `priory journal put`.
/// Between two puts of one name, the later in log order wins. A body over 256 KB, or one that would
/// take the journal past 8 MB, is refused.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JournalPut {
    /// The trigger that requested the task whose run wrote it.
    pub trigger: String,
    /// The journal that holds it, `abbot-<id>` for an abbot's wake; the trigger's own when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub journal: Option<String>,
    /// The document's name.
    pub name: String,
    /// The document: a JSON value, or a string of Markdown.
    pub body: serde_json::Value,
    /// The key of the task whose run wrote it. A person's import has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The person who wrote it with `priory journal import`, when no task did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// The runner that wrote it, or null in a factory of one runner or a person's import.
    pub runner: Option<String>,
    /// The trigger's `keep` in its writer's factory, which every runner then prunes the journal by.
    /// Absent from a message older than retention.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep: Option<JournalKeep>,
    /// For the `digest` of an abbot's journal: the log position of the newest entry its writer had
    /// read, or -1 for none. A wake reads the entries after it. Absent, the digest covers every
    /// entry before its own position.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub covers: Option<i64>,
}

/// An abbot's wake saw again an alert its journal holds, so it adds one to that entry's count and
/// starts no triage. Every runner applies it when a task the trigger requested sent it and the
/// entry is in the task's journal.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JournalCounted {
    /// The trigger that requested the wake.
    pub trigger: String,
    /// The abbot's journal, `abbot-<id>`.
    pub journal: String,
    /// The wake's task key.
    pub task: String,
    /// The id of the entry whose count goes up by one.
    pub entry: String,
}

/// A person applies a trigger's `keep` at once with `priory journal prune`. Every runner applies it
/// in log order, unless it names no person.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JournalPruned {
    /// The trigger whose journal it prunes.
    pub trigger: String,
    /// Entries written before this time go. Absent when `keep` is a count.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "date-time"))]
    pub before: Option<String>,
    /// The person who ran `priory journal prune`.
    pub person: String,
    /// The trigger's `keep` in the person's factory, which every runner then prunes the journal by.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep: Option<JournalKeep>,
}

/// A trigger's `keep`: how many entries its journal keeps, or for how long, such as `90d`.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub enum JournalKeep {
    Count(#[schemars(range(min = 1))] u32),
    For(#[schemars(regex(pattern = r"^0*[1-9][0-9]*[smhd]$"))] String),
}

/// A person turns autopilot on or off with `priory autopilot`. Every runner applies it in log order.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AutopilotSet {
    /// When it ends by itself; absent when it is turned off.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "date-time"))]
    pub until: Option<String>,
    /// The lowest confidence it acts on: `high` or `medium`. Absent when it is turned off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<priory_factory::factory::Confidence>,
    /// The lanes it covers; every lane when empty or absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lanes: Option<Vec<String>>,
}

/// A person retires or resumes an abbot with `priory abbot retire` or `resume`. Every runner
/// applies it in log order, and the last one wins.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AbbotSet {
    /// The abbot's id.
    pub abbot: String,
    /// `true` to retire it, `false` to resume it.
    pub retired: bool,
    /// Who ran the command, from `USER`.
    pub person: Option<String>,
}

/// The runner that runs an abbot's wakes posts what its panel shows of them, when it changes and
/// at most once every 30 seconds, once as it starts, and again 5 minutes after its last post. Every
/// other machine keeps the post with the highest `epoch` and `version` per runner and abbot, and
/// serves the one whose wakes are newest.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AbbotStatus {
    /// The runner that posts it.
    pub runner: String,
    /// The abbot's id.
    pub abbot: String,
    /// When, in Unix seconds, that runner's state file first posted this abbot. A newer epoch
    /// replaces any version, so a recreated state file that starts again at version 1 is kept.
    pub epoch: i64,
    /// Raised by each post of this abbot on that runner, within its epoch.
    pub version: i64,
    /// When the runner read it.
    pub at: String,
    /// `paused`, `capped`, `awake`, `retired` or `asleep`.
    pub state: String,
    /// When its state started, or null.
    pub state_since: Option<String>,
    /// When its state ends by itself, or null.
    pub state_until: Option<String>,
    /// The breaker's ask that waits on a person, as `{ask, task}` with `ask` as `<runner>:<ask>`
    /// and `task` as `<runner>:<key>`, or null.
    pub breaker: Option<serde_json::Value>,
    /// What its caps count, in dollars, as `/api/abbots/{id}` serves it.
    pub spend: serde_json::Value,
    /// Its workers, at most 20, each with `id` as `<runner>:<key>`.
    pub workers: Vec<serde_json::Value>,
    /// Its newest wakes, at most 10, each with `id` as `<runner>:<key>`.
    pub wakes: Vec<serde_json::Value>,
}

/// A person adds, edits or removes an operational step of a runbook, with `priory runbook`.
/// An add names no `step`: its id is `s` and the last 6 hex digits of the message's id. An edit names
/// `step` and no `after`. A removal names `step` with `remove` true, and removes its gates too.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunbookStep {
    /// The batch's key, such as `batch:2026-11-21-1`. Absent with `runbook`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
    /// The key of a runbook that belongs to no batch, such as `runbook:invoice-review`. Absent with
    /// `batch`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runbook: Option<String>,
    /// The step's id in the runbook, such as `s3f9a1c`. Absent from an add.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// What it is: `command`, `apply`, `migration`, `flag`, `deploy`, `watch` or `pull_request`.
    /// Absent from a removal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Its title, at most 200 bytes. Absent from a removal, and optional on a `pull_request` step,
    /// which then shows its pull request's title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The pull request a `pull_request` step names, such as `github:acme/shop#301`. Absent from
    /// every other step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<String>,
    /// Where it runs, such as `prod`, `infra` or `logs`, at most 32 bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// The command a person or agent runs, at most 4,000 bytes. Untrusted text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// An add's place: the step it goes after, or null for first. Absent puts it last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// True removes the step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove: Option<bool>,
    /// Who wrote it.
    pub by: String,
    /// The runner that published it; null from a view-only machine or in a factory of one runner.
    pub runner: Option<String>,
}

/// A person makes one step of a runbook wait on another, or removes that gate.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunbookGate {
    /// The batch's key, such as `batch:2026-11-21-1`. Absent with `runbook`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
    /// The key of a runbook that belongs to no batch, such as `runbook:invoice-review`. Absent with
    /// `batch`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runbook: Option<String>,
    /// The step that waits: an operational step's id, or a stack step's, its bottom entry's id.
    pub step: String,
    /// The step it waits on.
    pub after: String,
    /// What the gate holds: `start` or `merge`. Absent from a removal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moment: Option<String>,
    /// True removes the gate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove: Option<bool>,
    /// Who wrote it.
    pub by: String,
    /// The runner that published it; null from a view-only machine or in a factory of one runner.
    pub runner: Option<String>,
}

/// A person marks an operational step of a runbook done, or with `undo` unmarks it. The message's
/// `time` is when.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunbookDone {
    /// The batch's key, such as `batch:2026-11-21-1`. Absent with `runbook`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
    /// The key of a runbook that belongs to no batch, such as `runbook:invoice-review`. Absent with
    /// `batch`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runbook: Option<String>,
    /// The operational step's id.
    pub step: String,
    /// The version a deploy shipped, at most 64 bytes. Absent from an undo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// True unmarks the step: it clears who marked it done, when, and its version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undo: Option<bool>,
    /// Who did it.
    pub by: String,
    /// The runner that published it; null from a view-only machine or in a factory of one runner.
    pub runner: Option<String>,
}

/// A person writes or removes a note of a runbook. A new note names no `note`: its id is
/// `n` and the last 6 hex digits of the message's id.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunbookNote {
    /// The batch's key, such as `batch:2026-11-21-1`. Absent with `runbook`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
    /// The key of a runbook that belongs to no batch, such as `runbook:invoice-review`. Absent with
    /// `batch`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runbook: Option<String>,
    /// The note's id, such as `n7c20e4`. Absent from a new note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Its text, at most 4,000 bytes. Absent from a removal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// True removes note `note`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove: Option<bool>,
    /// Who wrote it.
    pub by: String,
    /// The runner that published it; null from a view-only machine or in a factory of one runner.
    pub runner: Option<String>,
}

/// A person moves a step of a runbook: the one `step`, or without it a list that replaces the order.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunbookOrder {
    /// The batch's key, such as `batch:2026-11-21-1`. Absent with `runbook`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
    /// The key of a runbook that belongs to no batch, such as `runbook:invoice-review`. Absent with
    /// `batch`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runbook: Option<String>,
    /// Every step's id in order, at most 500, as the publisher saw it with the move made. Without
    /// `step`, the list replaces the runbook's order.
    pub steps: Vec<String>,
    /// The one step a person moved. Each machine places it in the order it holds, at `top`, `before`
    /// or `after`, so two moves made at once both keep their place.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// True moves `step` first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top: Option<bool>,
    /// The step that `step` moves before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// The step that `step` moves after.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// Who moved them.
    pub by: String,
    /// The runner that published it; null from a view-only machine or in a factory of one runner.
    pub runner: Option<String>,
}

/// A person opens a runbook that belongs to no batch, with its first steps, or with `known`
/// retitles or reopens one. A first step's id is `s`, the last 6 hex digits of the message's id, `-`
/// and its 1-based place. Without `known` it is refused on a key that exists; with it, it changes
/// the title and reopens the runbook with the steps it had, ignoring `steps`, and it is refused on a
/// key that does not exist.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunbookOpened {
    /// The runbook's key, such as `runbook:invoice-review`.
    pub runbook: String,
    /// Its title, at most 200 bytes.
    pub title: String,
    /// True retitles or reopens a runbook that exists; absent or false opens a new one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known: Option<bool>,
    /// The issue it works on, such as `linear:ENG-412`, at most 200 bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    /// The key of the agent's task that opened it, at most 200 bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Its first steps in order, at most 500, each with the `kind`, `title`, `environment`,
    /// `command` and `pull_request` of a step add.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<serde_json::Value>>,
    /// Who opened it.
    pub by: String,
    /// The runner that published it; null from a view-only machine or in a factory of one runner.
    pub runner: Option<String>,
}

/// A person closes a runbook that belongs to no batch.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunbookClosed {
    /// The runbook's key, such as `runbook:invoice-review`.
    pub runbook: String,
    /// Why it closed, at most 4,000 bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Who closed it.
    pub by: String,
    /// The runner that published it; null from a view-only machine or in a factory of one runner.
    pub runner: Option<String>,
}

/// A runbook's holder ran the count that `counts/<slug>.toml` names, and the count changed since
/// the last one it took: its numbers, pull requests or names.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CountTaken {
    /// The runbook's key, such as `runbook:framework-move`.
    pub runbook: String,
    /// When the run started, which is the count's time. Priory records it, never the script.
    pub started: String,
    /// The commit of the default branch that the script read, 40 hex digits.
    pub commit: String,
    /// The default branch's name, such as `main`.
    pub branch: String,
    /// The repository the count file names, `owner/name`. Each pull request in `count` is one of
    /// its pull requests.
    pub repo: String,
    /// The unit's singular, from the count file, such as `operation`.
    pub unit: String,
    /// The unit's plural, from the count file, such as `operations`.
    pub units: String,
    /// What the script printed, once it added up: `version`, `total` and `groups`.
    pub count: serde_json::Value,
    /// The runner that published it; null in a factory of one runner.
    pub runner: Option<String>,
}

/// A runbook's holder ran its count, and it printed the same count as the last one it took.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CountSame {
    /// The runbook's key, such as `runbook:framework-move`.
    pub runbook: String,
    /// When the run started, which is the count's time.
    pub started: String,
    /// The commit of the default branch that the script read, 40 hex digits.
    pub commit: String,
    /// The default branch's name, such as `main`.
    pub branch: String,
    /// The runner that published it; null in a factory of one runner.
    pub runner: Option<String>,
}

/// A runbook's holder ran its count, and the run failed, or printed a count that does not add up.
/// The script's stderr stays on the holder.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CountFailed {
    /// The runbook's key, such as `runbook:framework-move`.
    pub runbook: String,
    /// When the run started.
    pub started: String,
    /// The commit of the default branch that the script read; null when the checkout failed.
    pub commit: Option<String>,
    /// The default branch's name; null when the checkout failed.
    pub branch: Option<String>,
    /// Why it failed, in one sentence, at most 500 bytes, such as `It timed out after 120 s.`
    pub reason: String,
    /// The runner that published it; null in a factory of one runner.
    pub runner: Option<String>,
}

/// Where a stream stands after a poll that moved it; a missing marker means the stream is still
/// in its baseline.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    /// `owner/name`. GitHub streams only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The stream, such as `github.issues.labeled`, `github.review_requests:octocat`, `linear.comments`
    /// or `slack.channel:C0123`.
    pub stream: String,
    pub position: Position,
    /// Every issue in the view or the project, or every pull request asking the reviewer for a
    /// review. Linear view, Linear project and review request streams only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub members: Option<Members>,
    /// The ids of the events at or after the position's instant, which the next poll skips. Linear issue and comment streams only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen: Option<Vec<String>>,
    /// The view's filter, as Linear reported it at the poll, or the project trigger's filter.
    /// Linear view and project streams only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<serde_json::Value>,
}

/// An issue of a Linear view or project.
#[derive(JsonSchema)]
pub struct Member {
    #[serde(flatten)]
    pub issue: LinearIssue,
    /// Where the issue stands in its project; null without a project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<IssueOrder>,
}

/// The members of a set stream.
#[derive(JsonSchema)]
#[serde(untagged)]
pub enum Members {
    Issues(Vec<Member>),
    Pulls(Vec<RequestedPull>),
}

/// A GitHub id or number, a count of set changes, a Linear time or a Slack `ts`.
#[derive(JsonSchema)]
#[serde(untagged)]
pub enum Position {
    Number(u64),
    Text(String),
}

/// How a debounced trigger's group started a task: on its first event, or once it closed.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestDebounce {
    /// The id of the group's first source event.
    #[schemars(extend("format" = "uuid"))]
    pub group: String,
    /// `leading` for the first event, `trailing` once the group closed.
    #[schemars(regex(pattern = "^(leading|trailing)$"))]
    pub edge: String,
    /// Whether the group may still start a trailing task. Leading requests only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trailing: Option<bool>,
    /// How many events the trailing task folds: every event of the group but a leading one.
    /// Trailing requests only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub folded: Option<u32>,
    /// The `id` of the group's latest source event, which the trailing task starts from.
    /// Trailing requests only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "uuid"))]
    pub latest: Option<String>,
}

/// A debounced trigger's `pre` script kept an event, and the trigger took it into a group. Its id
/// comes from the trigger and the source event's, so an event joins one group once. Each record
/// copies the group's `first`, `last` and `folded`, so the group outlives its first records. A
/// `carried` record copies a whole group, so a quiet group outlives every record of its events.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct IntakeDebounced {
    /// The trigger's name.
    pub trigger: String,
    /// The group's key, from the trigger's `debounce.key`, else the task key.
    pub key: String,
    /// The id of the group's first source event.
    #[schemars(extend("format" = "uuid"))]
    pub group: String,
    /// `leading` when the event opened the group and started a task, `folded` when it joined an
    /// open group or opened one without a leading task, `carried` for a copy of the group.
    #[schemars(regex(pattern = "^(leading|folded|carried)$"))]
    pub edge: String,
    /// The source event's whole message: the group's latest event, on a `carried` record.
    pub source: serde_json::Value,
    /// The task request the trigger and its `pre` script decided for `source`, whole. A leading
    /// record's is the leading task's request; a trailing task starts from the latest one's.
    pub request: serde_json::Value,
    /// When the group's first event arrived. Absent on a leading or folded record from an older
    /// version.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "date-time"))]
    pub first: Option<String>,
    /// When the group's latest event arrived. Absent on a leading or folded record from an older
    /// version.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(extend("format" = "date-time"))]
    pub last: Option<String>,
    /// How many events the group's trailing task folds so far. Absent on a leading or folded
    /// record from an older version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folded: Option<u32>,
}

/// The issues a batch's planning task plans, as task keys, and the workflow of its entries' tasks.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchRequest {
    /// Each issue, `linear:ENG-7` or `github:owner/name#42`.
    pub issues: Vec<String>,
    /// The workflow each entry's task runs.
    pub entries: String,
}
