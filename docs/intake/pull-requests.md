# Pull requests

The intake publishes eight pull request events. Each names the pull request and its branches, so a
consumer can route it to the task that owns the pull request or branch. The daemon also reads its
`base_branch` to claim a stack a worker opened itself, and to tell when a stack's bottom pull
request was retargeted (see [Stacks in routing.md](../daemon/routing.md#stacks)).

## What it watches

| Event | Read from | Stream |
| ----- | --------- | ------ |
| opened | the repository's `issues` list | `github.issues.opened` |
| label added, closed | the repository's `issues/events` | `github.issues.labeled` |
| reviews and comments | a GraphQL query of every open pull request, every pull request that a new event above or a comment among the repository's newest 100 names, and every closed pull request a task owned in the last 7 days | `github.pull_request_review.submitted` |
| review thread comments | the repository's `pulls/comments`, newest 100, kept for the pull requests the query read | `github.pull_request_review.submitted` |
| check runs and snapshots | the same query, on each pull request's head commit | `github.check_run.completed` |
| check runs at a merge | the commit's `check-runs`, for each task pull request merged in the last 7 days | `github.check_run.completed` |

An open wait, a `--merge` hold, a subscription or an active task's branch adds its repository to the
polled ones (see [watches.md](watches.md)). Polling and API cost are in [github-polling.md](github-polling.md).

## Trigger

A `github` trigger can start a task from five pull request events. Its keys are in
[triggers.md](../reference/triggers.md#github).

| `on` | `filter` | `key` |
| ---- | -------- | ----- |
| `pull_request.labeled` | `label`, optional | `pull_request.number` |
| `pull_request.opened` | none | `pull_request.number` |
| `pull_request.comment`, `pull_request_review_comment`, `pull_request_review.submitted` | `author`, and `commenter`, optional | `pull_request.number` |

A comment or review matches a trigger when its pull request is open, or the trigger sets
`closed = true`, and the pull request's `author` is the filter's `author`.
With `commenter`, the comment's `actor` must be that login too. Without it, a bot's review matches
no trigger. A comment or review by someone without write access, published with `write_access: false`,
matches no trigger either, and neither does one marked `agent`.
Its task request starts a task only
when no active task owns the pull request (see
[routing.md](../daemon/routing.md#comments-on-a-pull-request-no-task-owns)).

No trigger starts a task from a close or a check. Their `triggers` is always empty.

## Events

Their fields and examples are in [events.md](../reference/events.md#github).

| Type | One message per |
| ---- | --------------- |
| `github.pull_request.opened` | pull request opened |
| `github.pull_request.labeled` | label added to a pull request |
| `github.pull_request.closed` | pull request closed, merged or not |
| `github.pull_request_review.submitted` | review submitted; pending reviews are skipped |
| `github.pull_request.comment` | comment on the conversation; bots' comments are skipped |
| `github.pull_request_review_comment` | comment in a review thread; bots' comments are skipped |
| `github.check_run.completed` | completed check run on a pull request's head commit, or on its merge commit, per pull request |
| `github.pull_request.check_runs` | head whose check runs first appeared, or that has none past the grace period |
| `github.pull_request.conflicted` | open pull request that starts to conflict with its base, or conflicts at a new head |
| `github.pull_request.conflict_ended` | conflict the intake published that ended: the pull request reads mergeable again, or has another base |

A review, a comment and a review thread comment carry `author`, the login that opened the pull
request, when GitHub names one. A review by a bot also carries `bot: true`.

They carry `own: true` when the login `gh` runs as wrote them, and `agent: true` when their body
also holds the line `<!-- agent-comment -->`. Agents post as the person's own login, so the marker
tells an agent's comment from the person's. The marker alone, from another login, proves nothing.
A person's review that Priory copied to GitHub ends its body and each comment with the line
`<!-- priory-review:CALL -->`. From the same login, it carries `copy: true` and `agent: true`, so
it comes back as nothing new. See [reviews.md](../daemon/reviews.md#no-echo).
See [routing.md](../daemon/routing.md#an-agents-own-comments).

GitHub wraps each reply in a review thread in a `COMMENTED` review with an empty body. The marker is
in the thread comment, so the intake judges such a review by its comments when `gh`'s login wrote it:

| Its thread comments | The review |
| ------------------- | ---------- |
| all marked | `agent: true`, so it starts no task |
| all marked, and each is already on `factory.intake` | not published, except in a first poll that has an unread review: there it is `agent: true`, so the next poll need not look it up |
| some unmarked, or none | the person's: `agent: false` |

A review with a body is judged by its body. So is another login's review, which is never `agent`.
The comments take one REST call per review (see [github-polling.md](github-polling.md#calls-and-cost)).

An empty list for a review under a minute old is unread: GitHub can report a review before it lists
the review's comments. A later poll reads it again.

`merged` on a close is true only when the pull request is merged and this is its last `closed`
event the poll read.
A close also carries `merge_commit`, the commit the merge made on the base branch, or null unless
`merged`, and `body`, the description. [Outcome labels](../daemon/trace.md#outcome-labels) read both
to find a revert.

### Check runs, not suites

The intake reads check runs, not check suites. Branch protection and R6.6 name required checks by
check run, such as `test (ubuntu)`, while a suite folds every run of one app into one conclusion.
Commit statuses are not published. A re-run gets a new check run id, so it publishes again.

### A red check's error line

A red check's event carries `error`, its first error line, so the daemon's
[breaker](../daemon/waits.md#a-fix-that-fails-the-same-way) can tell two failures of one job apart.
For each completed check run whose conclusion is not `success`, `neutral` or `skipped`, the intake
reads the run's annotations once, with `repos/{repo}/check-runs/{id}/annotations`. It keeps the
first line of the first `failure` annotation, skipping GitHub Actions' `Process completed with exit
code N.`, which every failed job has. Without one, it keeps the first line of the run's output
title, which the open pull request query reads beside the run. A fork's CI writes these, so the
intake drops their terminal escape sequences and control and format characters, such as BEL or a
zero-width space. The line is then trimmed and cut to 200 characters.

GitHub Actions leaves a job's output title empty and puts the errors a problem matcher or an
`::error` command finds in its annotations, so the annotations come first. A completed run's
annotations do not change, so the intake keeps what it read for each run id until it restarts. A
read that fails, a rate limit among them, keeps the output title's line for that event and is not
kept, so the next poll reads the annotations again.

GitHub Actions concludes `cancelled` for a job that ran past its time limit, and writes a `failure`
annotation such as `The job has exceeded the maximum execution time of 6h0m0s`. So on a pull
request's head the intake reads a cancelled run's annotations before it counts the checks. A run
with such an annotation publishes with the conclusion `timed_out`, GitHub's own conclusion for a
check that ran out of time, and that line as its `error`. It counts as failing, never as cancelled,
and it stands for its check over a later run that was cancelled. A run a poll published as
cancelled, before its annotations could be read, publishes again under its own name once a later
poll reads that it timed out, and the daemon takes the second event over the first.

A cancelled run publishes an `error` only when each of its `failure` annotations is one GitHub
Actions writes for a cancel: `The operation was canceled.`, `Canceling since a higher priority
waiting request for ... exists`, `The run was canceled by ...` or `The job was canceled because
... failed.` A run whose annotations GitHub did not give, or whose job wrote an error of its own,
publishes none, so the daemon never tells it as a cancel with no code failed.

### Superseded runs

One commit can hold several runs of a check: a re-run, or a second workflow run that GitHub started
for the same commit. The intake counts each check once.

- A check is the runs of one app, workflow, workflow event and name on one commit. The newest, with
  the highest id, stands for it, except for a `skipped` or `neutral` run. `pending`, `failing` and the snapshot's `runs` count only that one,
  and only that one publishes.
- A completed `skipped` or `neutral` run stands for a check only when nothing else ran. So it hides no
  failure, and a success does. `gh pr checks` differs: it keeps the run that started last, whatever its
  conclusion, so a skipped run hides a failure there.
- A cancelled newest run stays red. On a pull request's head, the events count each check whose
  runs were all cancelled, with no other completed run, as `cancelled`, and a run that timed out as
  failing (see [A red check's error line](#a-red-checks-error-line)). Such a check needs a
  rerun, and the daemon asks the owner for one (see
  [waits.md](../daemon/waits.md#red-checks-with-no-wait)).
- Two workflows with a job of the same name stay apart, and so do a `push` and a `pull_request` run of
  one workflow.
- Two pull requests can share one head with different bases, and GitHub does not say which of them a run
  is for. Their checks count by check suite instead of by workflow. A closed pull request the poll does
  not read, or a tag or second branch without a pull request, at that head is not seen, so its newer run of
  the same workflow, event and job can supersede.
- Two watched pull requests with one head keep the wake loop: a red run that another suite's rerun passed
  still counts in `failing`, so each later check wakes the agent again. A push that moves the head of one
  ends it for that one.
- The GraphQL query names the workflow run of each check's suite, so this adds no request. A token that
  may not read Actions gets `Resource not accessible`, and the intake asks again without the workflows.
- On a merge commit, only a `push` run counts by its workflow. Any other event, such as `workflow_run`,
  `issue_comment`, `workflow_dispatch`, `repository_dispatch` or `schedule`, can start unrelated runs of one
  workflow there, so those count by check suite. A rerun in the same suite still supersedes.
- The intake also reads the branch of each push run, since a tag or second branch at that commit starts the
  same workflow. A run there supersedes none of the base branch's.
  It reads `repos/{repo}/actions/runs?head_sha={sha}` once per poll while the commit is read, when it
  has a GitHub Actions check. The first 100 runs count. The `Actions` permission (read) covers it too.
- With no workflow, as for another app, a workflow or branch GitHub does not name, or a refused token,
  the check suite takes the place of the workflow. Without a suite, the run is a check of its own.

The event's `origin` holds the workflow, event and any branch, or the suite, or the run, so that the
daemon applies the same rule to the events it stored ([waits.md](../daemon/waits.md#done-and-checks)).

The origin of a check can change at one commit: the token gains or loses `Actions`, or a second pull
request starts or stops sharing the head. The older runs then keep their old origin in the stored events,
and no new run supersedes them there. The counts follow the latest poll.

### Check runs at a merge

A check that fails on the base branch after a merge is how a task turns out red
([`red-after-merge`](../daemon/trace.md#outcome-labels)). A pull request's own query stops at its
head commit, so the intake also reads the merge commit. The same `github.check_run.completed` event
carries the merge commit as `head_sha` and the branch it merged into as `base_branch`. A failing one
also raises a `landed wrong` alarm on the desk, once per merge commit (see
[trace.md](../daemon/trace.md#outcome-labels)).

- It reads the pull requests that a task owns, by its stack or its head branch, and that merged in the
  last 7 days, in a repository it polls. It learns them from the state file, so without `PRIORY_DB` it reads none.
- It makes one call per merge commit and poll, `repos/{repo}/commits/{sha}/check-runs`, up to 100 runs.
- It stops reading a commit once a poll saw every run completed and the daemon stored every failing event of it. A stored red run that a later one superseded stands for no failing event. It also stops, until the next start, when the commit has no run 5 minutes after the merge.
- A restart reads once more only a commit that had no run, since the daemon's record of the others persists.
- A merge into a branch other than the default counts too: the event names the pull request's base branch as it is.
- Past 100 runs on a commit, the first 100 are read and `pending` stays above 0, so the commit is read until the 7 days end.
- A `cancelled` run, as a workflow's concurrency group leaves one when a newer push supersedes it,
  counts as red only when no later run of the same name succeeded. The intake reads that name's run
  on the tip of the base branch, `repos/{repo}/commits/heads/{base}/check-runs?check_name={name}`
  with `{base}` percent-encoded, and checks with `repos/{repo}/compare/{merge}...{tip}` that the
  tip descends from the merge commit. A success there publishes the cancelled run with
  `superseded_by` set to the tip. It then counts as passing and is left out of `failing`. A tip run
  that is still running or was cancelled too keeps the cancelled run pending, so the commit is read
  again on the next poll. So does a tip with no run of that name, for 5 minutes after the cancel,
  while a newer push's run may not exist yet. A cancelled run after a failed run of the same check is
  published as it is, so a later pass does not hide that failure. Any other answer, and any failed read, such as a 404
  for a base branch deleted after the merge, publishes the cancelled run as it is.

### When the base branch recovers

On each poll, the intake marks an unread `landed wrong` report of a red merge read once every check
that failed on the merge commit passed on a commit of the base branch that contains the merge.

- A check is a run of the same name and app. Two workflows can name a job alike, so a GitHub Actions run
  must also be of the same workflow, which `repos/{repo}/actions/runs/{run}` names. When several workflows
  failed under one name, each of them must pass on the same commit. An Actions run whose URL holds no run
  id, and a check with no app, clear nothing.
- A fine-grained token needs the `Actions` repository permission (read) for `actions/runs/{run}`. Without it,
  GitHub's 403 keeps the report and does not count as a failed poll.
- A pass is `success`: `skipped` and `neutral` are none. It is a run with a higher id than the red one.
- The intake looks at the tip of the base branch, where every run of that name and app must be a later
  success. Then it looks at the 5 newest other task merges into that branch whose checks all completed,
  where each run of that name and app with a higher id than the red one must be a success.
- A re-run on the merge commit counts only while that commit is the tip.
- A third party's re-run that keeps its check run's id never counts, since the id is not higher.
- `repos/{repo}/compare/{merge}...{sha}` must say `ahead`, so a commit without the merge clears nothing.
- It waits until the merge commit's own checks all completed, since the one report stands for all of them.
- It reads the merges of the last 7 days. An older report stays until a person marks it read, and so does
  one with a failing run that has no id. A poll that could not read the merges clears nothing.
- GitHub's 404 or 422, as for a deleted base branch, keeps the report. Any other failed read, such as a rate
  limit, keeps it too and counts as a failed poll in the intake's health.
- A run the tip [superseded](#superseded-runs) does not count. When two check suites there hold one name, it
  makes one more call per failed check and poll, `repos/{repo}/actions/runs?head_sha={tip}`, for the
  workflow and branch of each suite.
- It makes one call per failed check and poll while the report is unread. It makes one call per Actions run
  and one per commit compared, and keeps their answers until the next start.
- The report of a revert stays. The [`red-after-merge`](../daemon/trace.md#outcome-labels) label stays too.

### Check run snapshots

A repository that runs no checks never produces a `github.check_run.completed` event, and a queued
or running check produces none yet. So the intake publishes `github.pull_request.check_runs`, a
snapshot of a head's check runs, at most twice per pull request and head:

| When | `runs` |
| ---- | ------ |
| The first poll that finds any check run on the head, completed or not | above 0 |
| The first poll that finds none, with the pull request not updated for 5 minutes | 0 |

The 5 minutes are the grace period, `GRACE_SECONDS` in `crates/priory-intake/src/intake/pulls.rs`.
GitHub creates check runs a few seconds after a push, and a push updates the pull request, so the
grace period counts from the last push or later.

- Commit statuses do not count as check runs, but contexts past the first 100 do.
- When an event names a pull request that is also open, the poll takes the snapshot from the open
  list, the later of its two reads.

### Merge conflicts

GitHub starts no `pull_request` workflow while a pull request conflicts with its base, so no check
event ever says so. The query that reads each pull request's reviews and checks also reads its
`mergeable` and its base branch's tip, `baseRef { target { oid } }`, at no extra request.
`baseRefOid` would not do: it is the base commit GitHub last computed the pull request against,
often one the branch already holds.

| `mergeable` at a poll | Published |
| --------------------- | --------- |
| `CONFLICTING`, when it did not conflict or had another head | `github.pull_request.conflicted`, with the tip as `base_sha` |
| `CONFLICTING`, at the same head as the conflict | nothing, however the base's tip moves |
| `MERGEABLE`, after a conflict the intake published | `github.pull_request.conflict_ended`, once |
| Any, on a base branch other than the conflict's | `github.pull_request.conflict_ended`, once, before any new conflict |
| `UNKNOWN` | nothing: GitHub has no answer yet, and a later poll reads it |

The intake publishes on a change of state only, so a base that moves while the pull request
still conflicts publishes nothing more. The daemon wakes the worker once per head (see
[waits.md](../daemon/waits.md#a-pull-request-that-conflicts-with-its-base)). A first poll publishes
a conflict too, with `baseline` true.

The intake knows each pull request's state by the newest of the two types on its output, which it
reads back at each start, 7 days or 5,000 messages back. It takes a state as known only once its
event is on the output, so a poll that fails before it publishes leaves the next poll to publish
it. Each event's name holds the id of the event before it on that pull request, so a conflict that
returns at the same head and tip after an end, as after a retarget away and back, publishes again,
and a restart reads the same names.

In one poll the conflict news comes before the head's check run snapshot, so the daemon never takes
a conflicting head with no check run as green. While `mergeable` reads `UNKNOWN`, a head with no
check run publishes no snapshot of none, for up to 15 minutes after the pull request's last update.
A repository where it stays `UNKNOWN` then finishes as before. An answer from an older query, with
no `mergeable`, behaves as before too.

A pull request that is closed publishes no conflict news, and a draft is treated as open here.

On a Postgres log whose intake connects as a role of its own, rerun the SQL that
[`priory log intake-role ROLE`](../reference/factory.md#the-intakes-role) prints before the
upgrade. A role made by an older version may not publish these two types. The intake then goes on
without them and prints `publish github.pull_request.conflicted on factory.intake: the log's
Postgres role may not publish it, ...; it goes on without github.pull_request.conflicted events`
once per type, and no gate wakes on a conflict. The refused event does not count as published, so
once the role is fixed, the next poll publishes it.

A daemon that knows these types acts on them only through a checks gate: a task that subscribes to
the pull request, or sleeps on another wait or an ask, is not woken by them. A daemon from before
them routes them as any event on the pull request. It wakes a task that subscribes to the pull
request and sleeps with no gate of its own, once per event, so upgrade the runners before the
intake (see [upgrades.md](../daemon/upgrades.md#limits)).

### Drafts

The same query reads each open pull request's `isDraft`, at no extra request: one more field of
an answer it already fetches. The intake publishes `github.pull_request.draft_state` on a change of
that state only:

| `isDraft` at a poll | Published |
| ------------------- | --------- |
| true, for a pull request the intake never published about | `draft` true, so a pull request that opens as a draft says so on its first poll |
| false, for a pull request the intake never published about | nothing: an open pull request is ready unless it says otherwise |
| Different from the last one it published | `draft` with the new value, once |
| The same as the last one it published | nothing |

The intake reads its last draft news back at each start, as it reads the conflict news, and records
it only once it is on the output. Each name holds the id of the news before it and the pull
request's `updatedAt`. So a restart reads the same names, and a state that returns after the
intake stopped reading that far back publishes again. A closed pull request publishes none.

A change shows at the next poll, a minute at most, with webhooks too: the webhook publishes no
draft news, since it cannot know the name's news before it. A runbook reads the state from the
newest of these events (see [runbooks.md](../daemon/runbooks.md#pull-request-steps)). The daemon
starts and wakes no task on one. A role that refuses this type leaves drafts read as ready, as
before, and the intake goes on without them as it does for the conflict types.

### Check runs on the base branch

When the base branch is red, every pull request into it fails the same checks. The daemon tells
that failure from the pull request's own by the checks at the base branch's tip (see
[A red base branch](../daemon/waits.md#a-red-base-branch)). So the intake publishes
`github.branch.check_runs`, the newest run of each check name there.

- It reads the base branch of each open pull request whose head has a failing check, once per
  branch and poll: `repos/{repo}/commits/heads/{base}/check-runs?per_page=100`, with `{base}`
  percent-encoded, then `&page=2` and on until it holds `total_count` runs, up to 10 pages. It
  stops once no open pull request into that branch is red.
- When an open pull request of the same repository heads that base branch, as in a stack, it reads
  that pull request's base too, and so on down to the trunk: the first branch that no open pull
  request heads. A fork's branch of the same name does not count, and a cycle of bases reads each
  branch once. The event of each branch above the trunk names the branch under it in `base_branch`.
- It publishes the event before the poll's pull request checks, so the daemon reads the base first.
- It publishes once per tip and set of red and pending checks, so an unchanged tip publishes nothing.
- A check counts by its name. A cancelled run counts as red: a newer push gives the branch a new tip
  and a new event.
- Each red check carries its first error line, read as for the pull request's own checks.
- A branch with no check run publishes nothing. So does any failed read, such as a 404 or a rate
  limit, and a read whose pages end short of `total_count`. Neither fails the poll: the daemon then
  judges the pull request's checks as before.

## Keys and ids

| What | Value |
| ---- | ----- |
| Task key | `github:owner/name#43`. GitHub numbers issues and pull requests from one sequence |
| Subject | `owner/name#43` |

Each message id is the UUIDv5 of a name:

| Type | Name |
| ---- | ---- |
| `github.pull_request.opened` | `github:{repo}:issues:{github_id}:opened` |
| `github.pull_request.labeled`, `github.pull_request.closed` | `github:{repo}:issues/events:{github_id}` |
| `github.pull_request_review.submitted` | `github:{repo}:pulls/reviews:{github_id}` |
| `github.pull_request.comment` | `github:{repo}:issues/comments:{github_id}` |
| `github.pull_request_review_comment` | `github:{repo}:pulls/comments:{github_id}` |
| `github.check_run.completed` | `github:{repo}:check-runs:{github_id}:pulls/{pull_request}`, since one check run can sit on the head of two pull requests |
| `github.pull_request.check_runs` | `github:{repo}:pulls/{pull_request}:check-runs:{head_sha}:{some or none}` |
| `github.pull_request.conflicted` | `github:{repo}:pulls/{pull_request}:conflicts:{head_sha}:after:{id}`, where `id` is the id of the pull request's newest conflict news before it, or `none` |
| `github.pull_request.conflict_ended` | `github:{repo}:pulls/{pull_request}:conflict-ended:{id}`, where `id` is the id of the conflict it ends |
| `github.pull_request.draft_state` | `github:{repo}:pulls/{pull_request}:draft:{draft}:at:{updated_at}:after:{id}`, where `id` is the id of the pull request's newest draft news before it, or `none` |

## Limits

- A check run that starts after every run on a merge commit completed is not read.
- Head and base fields come from the pull request when the intake polls, not when the event
  happened. They are null when GitHub no longer returns the pull request.
- Reviews and checks are read for open pull requests and for any pull request a new issue event
  names, such as its `closed` event. A check that completes after its pull request closed and a
  poll passed is missed.
- After a close, a pull request's comments are read while they are among the repository's newest
  100. Its reviews with no comment are read for 7 days after its owning task was done, and later
  only by webhook. A repository nothing else names stops being polled after those 7 days.
- A comment on a closed pull request makes each poll read that pull request again until the comment
  leaves the newest 100: up to one more GraphQL request per poll, for 25 pull requests.
- The query reads the last 50 reviews, the last 50 comments and the first 100 checks of the head
  commit per pull request.
- A poll reads the repository's newest 100 review thread comments. More than 100 between two polls
  loses the oldest, unless a webhook delivered them.
- Of the thread comments a review wraps, the first 100 are read.
- A review whose thread comments cannot be read is not published. The next poll tries again, if it
  still reads the pull request. After 10 failed tries it counts as the person's, so an agent's reply
  can then start a task. `priory intake --once` keeps no tries, so a lookup that fails for ever
  fails each run and keeps a first poll a baseline.
- While `gh` cannot name its login, no review is judged by its comments.
- A review dropped as a repeat is not on `factory.intake`, so each restart looks it up again.
- A comment's or review's author is a bot when GitHub types the account `Bot`. A person or an
  agent that comments through a personal access token is not one.
