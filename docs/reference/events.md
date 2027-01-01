# Events

The intake publishes every message on the herdr-bus output `factory.intake`, as a CloudEvent-shaped
[envelope](#envelope). Each entry gives when its type is published, its subject, its `data` fields
and an example: the `data` of [`examples/events/<type>.json`](examples/events/), without `baseline`
and `triggers`. [`github.issues.labeled`](#githubissueslabeled) shows a whole message. The intake's
tests check every message against its type's JSON Schema in
[`docs/schemas/events/`](../schemas/events/).

## Envelope

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `id` | UUID string | A UUIDv5 of the message's name, so a retried publish keeps its id. See [envelope.md](../intake/envelope.md) |
| `type` | string | The type, such as `github.issues.labeled` |
| `subject` | string | A short line for listings; each type below gives its own |
| `time` | RFC 3339 | When the event happened |
| `data` | object | The fields below, by type |
| `links` | array | GitHub, Linear, Sentry, Honeycomb and Figma events carry one `{ "label", "url" }` to the event's page; others carry none |

Every GitHub, Linear, Slack and webhook event also carries these in `data`:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `time` | RFC 3339 | When the event happened; for a view or review request event, when the intake polled |
| `baseline` | boolean | True when it came from the first poll of its stream |
| `triggers` | array of strings | The triggers it matched, so the triggers it requests tasks for; may be empty |
| `delivery` | string or null, optional | The id of the webhook delivery that published it, on the types its section names; absent when a poll did |
| `trial` | boolean, optional | True on the copy [`priory trigger try`](cli.md#priory-trigger) publishes, under its own id. The intake keeps no stream position from it, and the daemon routes it to no task |

A field typed "or null" is always present. A field marked optional may be absent.

## GitHub

Subject: `owner/name#<number>`. The pull request types, from `github.pull_request.opened` to
`github.pull_request.draft_state`, carry these. Head and base fields are null when GitHub no longer
returns the pull request, and in a webhook's `github.pull_request.comment`, whose payload names no
branch.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string | `owner/name` |
| `pull_request` | integer | The pull request number |
| `url` | string | The pull request's page; the review's for a review, the check run's for a check |
| `head_branch` | string or null | The head branch when the intake polled |
| `head_sha` | string or null | The head commit when the intake polled; for a check, the commit it ran on |
| `base_branch` | string or null | The branch it merges into |
| `head_repo` | string, optional | The head branch's repository, `owner/name`; it differs from `repo` for a fork. Absent when the event does not say, as for a check run or a deleted fork. A fork's pull request joins no task's stack |

Pull request feedback, a review or a comment, carries these:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `author` | string, optional | The login that opened the pull request; absent when GitHub does not say |
| `open` | boolean | Whether the pull request was open when the intake read it |
| `pull_state` | string, optional | `open`, `merged` or `closed`, when the intake read it; absent from an older intake's events. Feedback on a merged or closed pull request still reaches the task that owned it (see [routing.md](../daemon/routing.md#feedback-on-a-merged-or-closed-pull-request)) |

Feedback, on an issue too, carries these:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `association` | string, optional | GitHub's `author_association`, such as `OWNER`, `COLLABORATOR` or `NONE`, as the intake's token sees it |
| `write_access` | boolean, optional | Whether the author has write access to the repository: the association is `OWNER`, `MEMBER` or `COLLABORATOR`, or GitHub gives the login `admin` or `write` permission. Absent when `association` is, and from an older intake's events, whose `association` decides. `false` reaches no task (see [routing.md](../daemon/routing.md#outcomes)) |
| `own` | boolean, optional | Whether the login `gh api user` names wrote it; absent while `gh` cannot say. `false` wakes a task even when written during its agent's turn (see [Subscriptions](../daemon/tools.md#subscriptions)) |
| `agent` | boolean, optional | Whether an agent wrote it: `own`, and its body holds `<!-- agent-comment -->`; for a review, also when its body is empty and every thread comment it wraps holds that. Absent while `gh` cannot say. `true` starts no task, and `false` wakes a task even when written during its agent's turn (see [routing.md](../daemon/routing.md#an-agents-own-comments)) |
| `copy` | boolean, optional | `true` when it is a person's review that Priory copied to GitHub: `own`, and its body, or every thread comment it wraps, holds `<!-- priory-review:`. It is `agent` too, so it starts and wakes nothing. Absent otherwise (see [reviews.md](../daemon/reviews.md#no-echo)) |

The two review request types carry these:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string | `owner/name` |
| `pull_request` | integer | The pull request number |
| `title` | string | The title when the intake polled |
| `url` | string | The pull request's page |
| `author` | string or null | The GitHub login who opened it; null for a deleted user |
| `since` | RFC 3339 | When the intake first found the request: the time of that poll |
| `reviewer` | string | The GitHub login asked for the review, as the trigger names it |

A message that a webhook delivery published carries `delivery`, its `X-GitHub-Delivery` (see
[webhooks.md](../intake/webhooks.md)), on every type but `github.issues.closed`,
`github.issues.comment`, the check run types and the review request types.

### `github.issues.labeled`

One message per label added to an issue.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string | `owner/name` |
| `issue` | integer | The issue number |
| `title` | string | The issue title when the intake saw the event |
| `url` | string | The issue's page |
| `issue_description` | string, absent | The issue's Markdown body, trimmed and cut at 20,000 characters with a note; absent when it is empty. Untrusted text |
| `label` | string or null | The label added |
| `actor` | string or null | Who added it; null for a deleted user |
| `github_id` | integer or null | GitHub's issue event id; null from a webhook |

<!-- example: events/github.issues.labeled.json -->
```json
{
  "id": "98c30eca-6e69-591d-b9ab-d4731abf371a",
  "type": "github.issues.labeled",
  "subject": "acme/widgets#42",
  "time": "2026-11-17T15:18:55Z",
  "data": {
    "repo": "acme/widgets",
    "issue": 42,
    "title": "Export fails on an empty project",
    "url": "https://github.com/acme/widgets/issues/42",
    "label": "agent",
    "actor": "octocat",
    "time": "2026-11-17T15:18:55Z",
    "github_id": 36421224333,
    "baseline": false,
    "triggers": ["agent-label"]
  },
  "links": [{ "label": "issue", "url": "https://github.com/acme/widgets/issues/42" }]
}
```

### `github.issues.opened`

One message per issue opened.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string | `owner/name` |
| `issue` | integer | The issue number |
| `title` | string | The title when the intake polled, which may differ from the title it opened with |
| `url` | string | The issue's page |
| `issue_description` | string, absent | The issue's Markdown body, trimmed and cut at 20,000 characters with a note; absent when it is empty. Untrusted text |
| `actor` | string or null | Who opened it |
| `github_id` | integer | GitHub's issue id |

```json
{
  "repo": "acme/widgets",
  "issue": 42,
  "title": "Export fails on an empty project",
  "url": "https://github.com/acme/widgets/issues/42",
  "actor": "octocat",
  "time": "2026-11-17T14:02:10Z",
  "github_id": 3651177204
}
```

### `github.issues.closed`

One message per issue closed, read from the issue events. A closed pull request is
[`github.pull_request.closed`](#githubpull_requestclosed).

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string | `owner/name` |
| `issue` | integer | The issue number |
| `title` | string | The title when the intake polled |
| `url` | string | The issue's page |
| `issue_description` | string, absent | The issue's Markdown body, trimmed and cut at 20,000 characters with a note; absent when it is empty. Untrusted text |
| `actor` | string or null | Who closed it |
| `github_id` | integer | GitHub's issue event id |

```json
{
  "repo": "acme/widgets",
  "issue": 42,
  "title": "Export fails on an empty project",
  "url": "https://github.com/acme/widgets/issues/42",
  "actor": "octocat",
  "time": "2026-11-18T09:12:40Z",
  "github_id": 36433318021
}
```

### `github.issues.comment`

One message per comment on an issue, from a person; bots' comments are skipped. A comment on a pull
request is [`github.pull_request.comment`](#githubpull_requestcomment). It carries `association`,
`write_access`, `own`, `agent` and `copy`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string | `owner/name` |
| `issue` | integer | The issue number |
| `url` | string | The comment's page |
| `actor` | string or null | Who commented; null for a deleted user |
| `body` | string | The comment's Markdown, as written |
| `github_id` | integer | GitHub's comment id |

```json
{
  "repo": "acme/widgets",
  "issue": 42,
  "url": "https://github.com/acme/widgets/issues/42#issuecomment-2483019477",
  "actor": "octocat",
  "body": "It also fails when the project has one empty layer.",
  "time": "2026-11-17T17:05:31Z",
  "github_id": 2483019477
}
```

### `github.pull_request.opened`

One message per pull request opened. The pull request fields, and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `title` | string | The title when the intake polled |
| `actor` | string or null | Who opened it |
| `github_id` | integer or null | GitHub's issue id of the pull request; null from a webhook |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "url": "https://github.com/acme/widgets/pull/43",
  "head_branch": "fix-empty-export",
  "head_sha": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "base_branch": "main",
  "title": "Handle an empty project in export",
  "actor": "priory-bot",
  "time": "2026-11-17T16:05:00Z",
  "github_id": 3651302871
}
```

### `github.pull_request.labeled`

One message per label added to a pull request. The pull request fields, and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `title` | string | The title when the intake polled |
| `label` | string or null | The label added |
| `actor` | string or null | Who added it |
| `github_id` | integer or null | GitHub's issue event id; null from a webhook |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "url": "https://github.com/acme/widgets/pull/43",
  "head_branch": "fix-empty-export",
  "head_sha": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "base_branch": "main",
  "title": "Handle an empty project in export",
  "label": "agent",
  "actor": "octocat",
  "time": "2026-11-17T16:07:12Z",
  "github_id": 36425510102
}
```

### `github.pull_request.closed`

One message per close, merged or not. No trigger starts a task from it. The pull request fields,
and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `title` | string | The title when the intake polled |
| `merged` | boolean or null | Whether this close merged it: it is merged and this is its last close the poll read |
| `merge_commit` | string or null | The commit the merge made on the base branch; null unless `merged` |
| `body` | string | The description when the intake read it; empty when it has none |
| `actor` | string or null | Who closed it |
| `github_id` | integer or null | GitHub's issue event id; null from a webhook |
| `reread` | boolean, absent | True when the daemon recorded the close itself, after a read of its checks gate found the pull request merged or closed (see [waits.md](../daemon/waits.md#waits)); absent otherwise. Its `merge_commit`, `actor` and `github_id` are null then, its `body` is empty, and its `head_branch` and `base_branch` come from the task's stack, else from the newest pull request event. It writes no outcome label |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "url": "https://github.com/acme/widgets/pull/43",
  "head_branch": "fix-empty-export",
  "head_sha": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "base_branch": "main",
  "title": "Handle an empty project in export",
  "merged": true,
  "merge_commit": "9c1d0e7a52b4f3e8d6a1c0b9f2e4d7a8b3c6e1f0",
  "body": "An export of a project with no layers wrote nothing. It now writes an empty file.",
  "actor": "octocat",
  "time": "2026-11-17T17:36:14Z",
  "github_id": 36429719781
}
```

### `github.pull_request_review.submitted`

One message per review submitted; pending reviews are skipped. The pull request and feedback fields,
and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `state` | string | `approved`, `changes_requested`, `commented` or `dismissed`, at poll time |
| `body` | string | The review's summary Markdown, as written; empty when the reviewer wrote none |
| `commit` | string or null | The commit the review was written on; `head_sha` passes it once a commit is pushed after the review |
| `actor` | string or null | Who reviewed |
| `bot` | boolean, optional | `true` when a bot reviewed, absent otherwise. A trigger starts a task from it only when its `commenter` names the bot |
| `github_id` | integer | GitHub's review id |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "url": "https://github.com/acme/widgets/pull/43#pullrequestreview-2561579718",
  "head_branch": "fix-empty-export",
  "head_sha": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "base_branch": "main",
  "state": "approved",
  "body": "Looks good. One nit inline.",
  "commit": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "actor": "octocat",
  "open": true,
  "pull_state": "open",
  "time": "2026-11-17T16:40:03Z",
  "github_id": 2561579718
}
```

### `github.pull_request.comment`

One message per comment on a pull request's conversation, from a person; bots' comments are skipped.
The pull request and feedback fields, and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `actor` | string or null | Who commented; null for a deleted user |
| `body` | string | The comment's Markdown, as written |
| `github_id` | integer | GitHub's comment id |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "url": "https://github.com/acme/widgets/pull/43#issuecomment-2561579801",
  "head_branch": "fix-empty-export",
  "head_sha": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "base_branch": "main",
  "actor": "octocat",
  "open": true,
  "pull_state": "open",
  "body": "Can you split the export fix from the rename?",
  "time": "2026-11-17T16:45:10Z",
  "github_id": 2561579801
}
```

### `github.pull_request_review_comment`

One message per comment in a review thread on a pull request's diff, from a person; bots' comments
are skipped. The pull request and feedback fields, and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `actor` | string or null | Who commented; null for a deleted user |
| `body` | string | The comment's Markdown, as written |
| `path` | string | The file the thread is on |
| `line` | integer or null | The line of the diff's new side; null once the line is outdated |
| `thread` | integer | The thread: the id of its first comment |
| `github_id` | integer | GitHub's comment id |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "url": "https://github.com/acme/widgets/pull/43#discussion_r1890000002",
  "head_branch": "fix-empty-export",
  "head_sha": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "base_branch": "main",
  "actor": "octocat",
  "open": true,
  "pull_state": "open",
  "body": "This returns early on an empty sheet. Keep the header row?",
  "path": "src/export.rs",
  "line": 42,
  "thread": 1890000001,
  "time": "2026-11-17T16:47:30Z",
  "github_id": 1890000002
}
```

### `github.check_run.completed`

One message per pull request and check run completed on its head commit that no newer run superseded
at the poll, or on its merge commit when a task's pull request merged. On a merge commit, `head_sha`
is that commit and `base_branch` the branch it merged into. The pull request fields, and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `name` | string or null | The check run's name, as branch protection names a required check |
| `conclusion` | string or null | `success`, `failure`, `neutral`, `cancelled`, `skipped`, `timed_out`, `action_required`, `stale` or `startup_failure`. On a pull request's head, a GitHub Actions job cancelled past its time limit is `timed_out` |
| `app` | string or null | The slug of the GitHub App that ran it |
| `origin` | string, optional | What started the run: `workflow:<id>:<event>` for a GitHub Actions workflow, on a merge commit only for a `push` run, with `:<branch>`, or else `suite:<id>`, its check suite, or else `run:<id>`. A run with a higher id of the same app, name and origin on the same commit supersedes it, unless it says less about the commit: a cancelled run says least, then a skipped or neutral one, then any other |
| `pending` | integer | Check runs on the same commit not completed at the poll, counting those past the first 100 and leaving out superseded ones. On a pull request's head, a check whose runs of its app and name were all cancelled counts too, unless `failing` is above 0 |
| `failing` | integer | Check runs on the same commit completed with a conclusion other than success, neutral or skipped, leaving out superseded ones and a cancelled run that `superseded_by` passed. On a pull request's head, a cancelled run never counts, and a run that timed out always does |
| `cancelled` | integer, optional | On a pull request's head: the checks whose runs of their app and name were all cancelled, with no other completed run, at the poll. Such a check needs a rerun. Absent on a merge commit |
| `github_id` | integer | GitHub's check run id |
| `superseded_by` | string, optional | For a cancelled run on a merge commit: the later commit of the base branch whose run of the same name succeeded, so the cancelled run counts as passing |
| `error` | string, optional | For a red check: its first error line, from its first failure annotation other than GitHub Actions' `Process completed with exit code N.`, else from its output's title, trimmed and cut to 200 characters. A run that timed out gives its time limit line. Absent when neither has one, or when GitHub did not answer, and for a cancelled run unless each of its failure annotations is GitHub Actions' own line for a cancel. See [pull-requests.md](../intake/pull-requests.md) |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "url": "https://github.com/acme/widgets/runs/63598796976",
  "head_branch": "fix-empty-export",
  "head_sha": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "base_branch": "main",
  "name": "test (ubuntu)",
  "conclusion": "success",
  "app": "github-actions",
  "origin": "workflow:161335:pull_request",
  "pending": 1,
  "failing": 0,
  "time": "2026-11-17T16:12:37Z",
  "github_id": 63598796976
}
```

### `github.pull_request.check_runs`

A snapshot of a pull request head's check runs: the first time a poll finds any, or none past the
5-minute grace period. See [pull-requests.md](../intake/pull-requests.md). The pull request fields,
and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runs` | integer | How many check runs the head had at the poll |
| `cancelled` | integer, optional | The checks whose runs were all cancelled, with no other completed run, at the poll |
| `updated_at` | RFC 3339 | When GitHub last updated the pull request, before the poll |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "url": "https://github.com/acme/widgets/pull/43",
  "head_branch": "fix-empty-export",
  "head_sha": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "base_branch": "main",
  "runs": 3,
  "updated_at": "2026-11-17T16:05:00Z",
  "time": "2026-11-17T16:06:01.482913Z"
}
```

### `github.pull_request.conflicted`

An open pull request whose `mergeable` GitHub reads as `CONFLICTING`: once when it starts to
conflict, and again at a new head. A base that moves meanwhile publishes nothing more.
See [pull-requests.md](../intake/pull-requests.md#merge-conflicts). The pull request fields, and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `base_sha` | string | The tip of the base branch the head conflicts with |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "url": "https://github.com/acme/widgets/pull/43",
  "head_branch": "fix-empty-export",
  "head_sha": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "base_branch": "main",
  "base_sha": "9c1d0e5a7f3b2c4d6e8f0a1b3c5d7e9f1a2b3c4d",
  "time": "2026-11-17T16:06:01.482913Z"
}
```

### `github.pull_request.conflict_ended`

A pull request whose conflict the intake published reads `MERGEABLE` again, or has another base:
once per conflict it ends. See [pull-requests.md](../intake/pull-requests.md#merge-conflicts). The
pull request fields, at the poll, and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `base_sha` | string or null | The tip of the base branch at the poll; null when GitHub names none |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "url": "https://github.com/acme/widgets/pull/43",
  "head_branch": "fix-empty-export",
  "head_sha": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "base_branch": "main",
  "base_sha": "2d4f6a8c0e1b3d5f7a9c1e3b5d7f9a1c3e5b7d9f",
  "time": "2026-11-17T16:21:04.117302Z"
}
```

### `github.pull_request.draft_state`

An open pull request whose draft state differs from the one the intake last published: `draft`
true the first time a poll sees it as a draft, then once at each change either way. A pull request
that was never a draft publishes nothing. See
[pull-requests.md](../intake/pull-requests.md#drafts). The pull request fields, at the poll, and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `draft` | boolean | Whether GitHub marks it a draft |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "url": "https://github.com/acme/widgets/pull/43",
  "head_branch": "fix-empty-export",
  "head_sha": "4b2ee8eb670ba9f77d54d59ab97ced618f024fb9",
  "base_branch": "main",
  "draft": true,
  "time": "2026-11-17T16:06:01.482913Z"
}
```

### `github.branch.check_runs`

The newest run of each check at the tip of a base branch that an open pull request with a red check
merges into, or of a branch under that base in a stack. A poll publishes it once per tip and set of red and pending checks. Subject:
`owner/name@<branch>`. It carries no pull request fields. See
[pull-requests.md](../intake/pull-requests.md#check-runs-on-the-base-branch).

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string | `owner/name` |
| `branch` | string | The base branch, such as `main` |
| `head_sha` | string | The tip commit the runs ran on |
| `url` | string | The tip commit's page |
| `red` | array of strings | The checks whose newest run there failed or was cancelled, by name, sorted |
| `pending` | array of strings | The checks whose newest run there has not concluded |
| `passed` | array of strings | The checks whose newest run there succeeded, was neutral or skipped |
| `errors` | object | The first error line of each red check that has one, by name |
| `base_branch` | string | Only when an open pull request heads `branch`, as in a stack: that pull request's base |

```json
{
  "repo": "acme/widgets",
  "branch": "main",
  "head_sha": "e97900240ba9f77d54d59ab97ced618f024fb9aa",
  "url": "https://github.com/acme/widgets/commit/e97900240ba9f77d54d59ab97ced618f024fb9aa",
  "red": ["lint", "test"],
  "pending": [],
  "passed": ["build"],
  "errors": { "test": "test checks::red_base panicked at src/lib.rs:12:5" },
  "time": "2026-11-17T16:06:01.482913Z"
}
```

### `github.pull_request.review_requested`

One message per open pull request, in any repository, that asks a reviewer for a review and did not
at the previous poll. See [review-requests.md](../intake/review-requests.md). It carries the review
request fields.

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "title": "Fix the empty export",
  "url": "https://github.com/acme/widgets/pull/43",
  "author": "hubot",
  "since": "2026-11-20T09:01:00.214Z",
  "reviewer": "octocat",
  "time": "2026-11-20T09:01:00.214Z"
}
```

### `github.pull_request.review_request_removed`

One message per pull request gone from a reviewer's requests since the previous poll. The review
request fields, from that earlier poll, and:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `reviewed` | boolean | Whether the reviewer submitted a review since `since`. False means the request ended some other way: someone removed it, or the pull request closed |

```json
{
  "repo": "acme/widgets",
  "pull_request": 43,
  "title": "Fix the empty export",
  "url": "https://github.com/acme/widgets/pull/43",
  "author": "hubot",
  "since": "2026-11-20T09:01:00.214Z",
  "reviewer": "octocat",
  "reviewed": false,
  "time": "2026-11-20T10:12:00.530Z"
}
```

### `github.deployment.status`

One message per deployment, state and status time, for each environment that an open
[deploy hold](../daemon/runs.md#waiting-for-a-deploy) watches, once the deployment settles. A
deployment that turns active again is one more. Each spelling of an environment gets its own. Subject:
`owner/name@<environment>`. No trigger starts a task from it. Its fields:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string | `owner/name` |
| `environment` | string | The GitHub environment |
| `deployment` | integer | GitHub's deployment id |
| `ref` | string | What was deployed: a branch, a tag or a sha |
| `sha` | string | The commit GitHub resolved `ref` to |
| `state` | string | Its newest status: `success`, `failure`, `error` or `inactive`. A newer success makes the one before it `inactive` |
| `time` | RFC 3339 | When it reached `state` |
| `succeeded` | RFC 3339 or null | When it succeeded; null when it never did |
| `contains` | array of strings | The watched commits `sha` contains, as GitHub's compare says `ahead` or `identical`. Empty unless `state` is `success` or `inactive` |

```json
{
  "repo": "acme/shop",
  "environment": "production",
  "deployment": 8761966114,
  "ref": "v2.4.0",
  "sha": "9c1d0e7a52b4f3e8d6a1c0b9f2e4d7a8b3c6e1f0",
  "state": "success",
  "time": "2026-12-24T10:02:41Z",
  "succeeded": "2026-12-24T10:02:41Z",
  "contains": ["18e5f79"]
}
```

### `github.deployment.live`

One message when the intake first reads a watched commit that the environment's newest successful
deployment already contains, such as a commit deployed before its hold, or before the merge event
of the pull request that stands for it. Subject: `owner/name@<environment>`. Its fields:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string | `owner/name` |
| `environment` | string | The GitHub environment |
| `commit` | string | The watched commit |
| `deployment` | integer | The newest successful deployment, which contains `commit` |
| `ref` | string | What that deployment deployed |
| `sha` | string | The commit GitHub resolved `ref` to |
| `time` | RFC 3339 | When `commit` went live: the success of the oldest deployment in the run of newest ones that each contain it |

```json
{
  "repo": "acme/shop",
  "environment": "production",
  "commit": "18e5f79",
  "deployment": 8761966114,
  "ref": "main",
  "sha": "9c1d0e7a52b4f3e8d6a1c0b9f2e4d7a8b3c6e1f0",
  "time": "2026-12-23T15:20:07Z"
}
```

### `github.deployment.unreadable`

One message when a watched environment turns unreadable, then one a UTC day while it stays so, even
across intake restarts, and one when its cause changes: GitHub answered 401, 403 or 404, but not for a
rate limit, or the list was empty and the environment does not exist. Subject:
`owner/name@<environment>`. Its fields:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string | `owner/name` |
| `environment` | string | The GitHub environment |
| `error` | string | What GitHub or the intake said |
| `cause` | string | `token` for a 401, `permission` for a 403, `repository` for a 404, or `environment` when the repository has no environment of that name |
| `permission` | string | With `permission`: what the refused call needs, `Deployments: read`, `Contents: read` or `Actions: read` |
| `environments` | array of strings | With `environment`: the repository's environments, at most 100. Absent when GitHub refused them |
| `environment_count` | integer | With `environments`: how many the repository has, more than listed past 100 |
| `since` | RFC 3339 | When the environment turned unreadable |
| `time` | RFC 3339 | When the intake read it |

```json
{
  "repo": "acme/shop",
  "environment": "production",
  "error": "acme/shop has no environment production",
  "cause": "environment",
  "environments": ["production-eu", "staging"],
  "environment_count": 2,
  "since": "2026-12-24T11:00:00Z",
  "time": "2026-12-24T11:00:00Z"
}
```

### `github.deployment.read`

One message when the intake read a watched environment: its first good read, the first after the
environment was unreadable, and each time the watched commits GitHub does not
know or the repository's environments change. It comes after the statuses of that read. Only it ends what a
[`github.deployment.unreadable`](#githubdeploymentunreadable) said, since a status may be an old
one. Subject:
`owner/name@<environment>`. Its fields:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string | `owner/name` |
| `environment` | string | The GitHub environment |
| `unknown` | array of strings | The watched commits that GitHub's compare answered 404 or 422 for, such as a branch commit lost in a squash merge |
| `environments` | array of strings | The repository's environments, at most 100, read at most once an hour. Absent when GitHub refused them |
| `environment_count` | integer | With `environments`: how many the repository has, more than listed past 100 |
| `time` | RFC 3339 | When the intake read it |

```json
{
  "repo": "acme/shop",
  "environment": "production",
  "unknown": ["4b2ee8e"],
  "environments": ["production", "staging"],
  "environment_count": 2,
  "time": "2026-12-24T11:01:00Z"
}
```

## Linear

Subject: the issue identifier, such as `ENG-7`. Every Linear event but `linear.view.changed` carries
the issue's fields, as the intake saw them:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `issue` | string | The identifier, such as `ENG-7` |
| `linear_id` | string | Linear's id of what the event is about: the issue, the history entry or the comment |
| `title` | string | The issue title |
| `url` | string | The issue's page, or the comment's for a comment |
| `team` | string | The team key |
| `project` | string or null | The project name; null without one |
| `project_id` | string or null | Linear's id of the project; null without one |
| `state` | string | The state name |
| `labels` | array of strings | The label names |
| `issue_description` | string, absent | The issue's Markdown description, trimmed and cut at 20,000 characters with a note; absent when it has none, when the issue left a view or project, and from `linear.issue.updated` and `linear.comment.created`, which wake a task that already has it. Untrusted text |

`linear.issue.entered` and `linear.issue.left` also carry:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `view` | string, optional | The view, as the trigger names it. View events only |
| `stream` | string, optional | `linear.project:<project>`, then `:` and the trigger's filter as JSON when it has one. Project events only |
| `order` | object or null, optional | The issue's place in its project: `project_id`, `milestone` (its `id`, `sort_order` and `target_date`, or null) and `sort_order`. Lower orders come first. Null without a project |

`blockers` lists the identifiers of the open issues that block the issue, as
[`[intake] linear_blocker_closes`](factory.md#intake) counts them (see
[linear.md](../intake/linear.md#blockers)). It is null when the issue has more than 20 relations. `linear.issue.created`, `linear.issue.state_changed` and
`linear.comment.created` carry `delivery`, its `Linear-Delivery`, when a webhook delivery published
them (see [webhooks.md](../intake/webhooks.md#linear)).

### `linear.issue.entered`

One message per issue found in a view or project that was not in it at the previous poll.

```json
{
  "issue": "ENG-7",
  "linear_id": "9f2c4b1e-7d3a-4c55-8e21-0b6f3a9d1c47",
  "title": "Export fails on an empty project",
  "url": "https://linear.app/acme/issue/ENG-7/export-fails-on-an-empty-project",
  "team": "ENG",
  "project": "Desktop",
  "project_id": "c1d5e0a2-3b4f-4e8a-9a61-7f20d4b8e913",
  "state": "Todo",
  "labels": ["agent", "bug"],
  "view": "6b3c2f9a1d4e",
  "order": {
    "project_id": "c1d5e0a2-3b4f-4e8a-9a61-7f20d4b8e913",
    "milestone": { "id": "7a0c2f64-1f0e-4f5f-8a35-3f1d5f0f2b11", "sort_order": 1.0, "target_date": "2026-12-01" },
    "sort_order": -412.5
  },
  "time": "2026-11-17T11:00:02.512Z"
}
```

### `linear.issue.left`

One message per issue gone from a view or project that was in it at the previous poll. Its issue
fields come from that earlier poll.

```json
{
  "issue": "ENG-7",
  "linear_id": "9f2c4b1e-7d3a-4c55-8e21-0b6f3a9d1c47",
  "title": "Export fails on an empty project",
  "url": "https://linear.app/acme/issue/ENG-7/export-fails-on-an-empty-project",
  "team": "ENG",
  "project": "Desktop",
  "project_id": "c1d5e0a2-3b4f-4e8a-9a61-7f20d4b8e913",
  "state": "In Progress",
  "labels": ["agent", "bug"],
  "view": "6b3c2f9a1d4e",
  "order": {
    "project_id": "c1d5e0a2-3b4f-4e8a-9a61-7f20d4b8e913",
    "milestone": { "id": "7a0c2f64-1f0e-4f5f-8a35-3f1d5f0f2b11", "sort_order": 1.0, "target_date": "2026-12-01" },
    "sort_order": -412.5
  },
  "time": "2026-11-17T12:31:40.077Z"
}
```

### `linear.view.changed`

One message per poll that finds a view's filter changed since the previous poll. The issues the
change brought in or took out publish no `linear.issue.entered` or `linear.issue.left` and request
no task, unless a trigger with `pool` and `backfill = true` watches the view (see
[Filter changes](../intake/linear.md#filter-changes)). Subject: the view. It carries no issue fields and no link.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `view` | string | The view, as the trigger names it |
| `entered` | array of strings | The identifiers of the issues now in the view that were not in it at the previous poll |
| `left` | array of strings | The identifiers of the issues in the view at the previous poll that are not in it now |
| `pools` | array of strings | The pools of the view's `backfill` pool triggers, which the change fed; empty when none did. Absent from events published before the field existed |

```json
{
  "view": "6b3c2f9a1d4e",
  "entered": ["ENG-12", "ENG-15"],
  "left": ["ENG-7"],
  "pools": [],
  "time": "2026-11-17T13:05:12.340Z"
}
```

### `linear.issue.created`

One message per issue created.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `actor` | string or null | Who created it, by display name |
| `blockers` | array of strings or null | Its open blockers |
| `unreleased` | array of strings, optional | The completed issues in `blockers` that wait for a release. Only with `linear_blocker_closes = "released"`, and absent when `blockers` is null |

```json
{
  "issue": "ENG-7",
  "linear_id": "9f2c4b1e-7d3a-4c55-8e21-0b6f3a9d1c47",
  "title": "Export fails on an empty project",
  "url": "https://linear.app/acme/issue/ENG-7/export-fails-on-an-empty-project",
  "team": "ENG",
  "project": "Desktop",
  "project_id": "c1d5e0a2-3b4f-4e8a-9a61-7f20d4b8e913",
  "state": "Todo",
  "labels": ["agent", "bug"],
  "actor": "Ada Lovelace",
  "blockers": [],
  "time": "2026-11-17T10:58:21.904Z"
}
```

### `linear.issue.state_changed`

One message per history entry that moves an issue from one state to another. `linear_id` is the
history entry, or the issue from a webhook, which sees no history entry.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `from` | string or null | The state it moved from; null from a webhook, whose payload names only its id |
| `to` | string | The state it moved to |
| `to_type` | string or null | The type of the state it moved to: `triage`, `backlog`, `unstarted`, `started`, `completed` or `canceled`. Linear's Duplicate state is `canceled` |
| `duplicate_of` | string or null | The issue it duplicates, from its `duplicate` relation; null without one, and from a webhook |
| `actor` | string or null | Who moved it |
| `blockers` | array of strings or null | Its open blockers |
| `unreleased` | array of strings, optional | The completed issues in `blockers` that wait for a release. Only with `linear_blocker_closes = "released"`, and absent when `blockers` is null |

```json
{
  "issue": "ENG-7",
  "linear_id": "c1d8e0a4-5b6f-4f2a-9d3e-7a8b9c0d1e2f",
  "title": "Export fails on an empty project",
  "url": "https://linear.app/acme/issue/ENG-7/export-fails-on-an-empty-project",
  "team": "ENG",
  "project": "Desktop",
  "project_id": "c1d5e0a2-3b4f-4e8a-9a61-7f20d4b8e913",
  "state": "In Progress",
  "labels": ["agent", "bug"],
  "from": "Todo",
  "to": "In Progress",
  "to_type": "started",
  "duplicate_of": null,
  "actor": "Ada Lovelace",
  "blockers": ["ENG-3"],
  "time": "2026-11-17T12:31:12.330Z"
}
```

### `linear.issue.updated`

One message per history entry that edits an issue's title, description, labels, assignee or
priority, or moves it to another team, for an issue a task owns or subscribes to. `linear_id` is the
history entry. `title` is the title the entry set when it changed the title. It never names a
trigger.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `changed` | array of strings | The fields the entry changed, of `title`, `description`, `labels`, `assignee` and `priority`, or `identifier` alone for a team move |
| `previous_issue` | string, absent unless `changed` is `identifier` | The identifier the issue had before the move, which a task watched it by. `issue` is the new one |
| `description` | string or null | The first 200 characters of the issue's description when `changed` holds `description`; null otherwise. Linear's history records that the description changed, not its text, so this is the description when the intake read it |
| `actor` | string or null | Who edited it |

```json
{
  "issue": "ENG-7",
  "linear_id": "e4a7b2c9-3f1d-4a6e-8b5c-9d0e1f2a3b4c",
  "title": "Export fails on an empty project",
  "url": "https://linear.app/acme/issue/ENG-7/export-fails-on-an-empty-project",
  "team": "ENG",
  "project": "Desktop",
  "project_id": "c1d5e0a2-3b4f-4e8a-9a61-7f20d4b8e913",
  "state": "In Progress",
  "labels": ["agent", "bug"],
  "changed": ["title", "description"],
  "description": "Exporting a project with no files crashes the app. Steps: create a project, open Export, press Save.",
  "actor": "Ada Lovelace",
  "time": "2026-11-17T12:40:05.210Z"
}
```

### `linear.issue.blockers`

One message per issue that another issue blocks, each time the blocker changes, and with
`linear_blocker_closes = "released"`, each time one of the blocker's releases reaches a completed
stage. Linear does not update an issue when its blocker closes, so this event carries the news.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `blockers` | array of strings or null | Its open blockers |
| `unreleased` | array of strings, optional | The completed issues in `blockers` that wait for a release. Only with `linear_blocker_closes = "released"`, and absent when `blockers` is null |
| `blocker` | string | The blocker whose change, or whose release, published the event |

```json
{
  "issue": "ENG-7",
  "linear_id": "9f2c4b1e-7d3a-4c55-8e21-0b6f3a9d1c47",
  "title": "Export fails on an empty project",
  "url": "https://linear.app/acme/issue/ENG-7/export-fails-on-an-empty-project",
  "team": "ENG",
  "project": "Desktop",
  "project_id": "c1d5e0a2-3b4f-4e8a-9a61-7f20d4b8e913",
  "state": "In Progress",
  "labels": ["agent", "bug"],
  "blockers": [],
  "blocker": "ENG-3",
  "time": "2026-11-17T13:05:44.120Z"
}
```

### `linear.comment.created`

One message per comment on an issue. `linear_id` and `url` are the comment's.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `body` | string | The comment, in Markdown |
| `actor` | string or null | Who commented |

```json
{
  "issue": "ENG-7",
  "linear_id": "6f1c1c9e-2b7a-4d39-9a43-2d6a3e1b8f10",
  "title": "Export fails on an empty project",
  "url": "https://linear.app/acme/issue/ENG-7/export-fails-on-an-empty-project#comment-6f1c1c9e",
  "team": "ENG",
  "project": "Desktop",
  "project_id": "c1d5e0a2-3b4f-4e8a-9a61-7f20d4b8e913",
  "state": "In Progress",
  "labels": ["agent", "bug"],
  "body": "Please also cover the empty case.",
  "actor": "Ada Lovelace",
  "time": "2026-11-17T13:20:00.000Z"
}
```

## Webhooks

Only a webhook delivery publishes these, and only when some trigger of the source matches.

### `sentry.issue.created`

One message per issue Sentry creates. See [sentry.md](../intake/sentry.md). Subject: the issue's
short id, such as `API-3F`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `issue` | string | Sentry's issue id. The task key is `sentry:<issue>` |
| `short_id` | string | The issue's short id |
| `title` | string | The issue title |
| `culprit` | string or null | Where the error happened, such as a function |
| `url` | string | The issue's page on Sentry |
| `project` | string | The project's slug |
| `level` | string or null | The issue's level, such as `error` or `fatal` |
| `category` | string or null | The issue's category: `error`, `outage` or `feedback` |
| `actor` | string or null | Who created it: a user, an integration, or `Sentry` |
| `delivery` | string or null | The delivery's `Request-ID`, which Sentry does not sign |
| `time` | string | The issue's `firstSeen` |

```json
{
  "issue": "1234567890",
  "short_id": "API-3F",
  "title": "ZeroDivisionError: division by zero",
  "culprit": "app.views in divide",
  "url": "https://acme.sentry.io/issues/1234567890/",
  "project": "api",
  "level": "error",
  "category": "error",
  "actor": "Sentry",
  "delivery": "b1f2a3c4-5d6e-4f70-8a9b-0c1d2e3f4a5b",
  "time": "2026-11-17T10:58:21.679000+00:00"
}
```

### `cloudwatch.alarm.state_changed`

One message per alarm state change that an EventBridge API destination delivers to `POST
/hooks/cloudwatch`. See [cloudwatch.md](../intake/cloudwatch.md). Subject: the alarm name.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `alarm` | string | The alarm's ARN, from `resources[0]`. The task key is `cloudwatch:<alarm>` |
| `name` | string | The alarm name |
| `description` | string or null | The alarm's description |
| `state` | string | The new state: `OK`, `ALARM` or `INSUFFICIENT_DATA` |
| `previous_state` | string or null | The state before |
| `reason` | string or null | Why the state changed, in CloudWatch's words |
| `account` | string or null | The AWS account id |
| `region` | string or null | The AWS region |
| `delivery` | string | The EventBridge event id, the same across EventBridge's retries |
| `time` | string | The event's `time` |

```json
{
  "alarm": "arn:aws:cloudwatch:us-east-1:123456789012:alarm:ServerCpuTooHigh",
  "name": "ServerCpuTooHigh",
  "description": "Goes into alarm when server CPU utilization is too high!",
  "state": "ALARM",
  "previous_state": "OK",
  "reason": "Threshold Crossed: 1 out of the last 1 datapoints [99.5] was greater than the threshold (50.0).",
  "account": "123456789012",
  "region": "us-east-1",
  "delivery": "c4c1c1c9-6542-e61b-6ef0-8c4d36933a92",
  "time": "2026-11-17T17:04:40Z"
}
```

### `honeycomb.trigger.fired`

One message per Honeycomb Trigger firing, sent with Priory's payload template. See
[honeycomb.md](../intake/honeycomb.md). Subject: the Trigger's name.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `trigger` | string | Honeycomb's Trigger id. The task key is `honeycomb:<trigger>` |
| `name` | string | The Trigger's name |
| `description` | string or null | The Trigger's description |
| `url` | string | The Trigger's page on Honeycomb |
| `environment` | string or null | The Honeycomb environment's name |
| `summary` | string or null | Honeycomb's one-line summary of the alert |
| `instance` | string | The id of this firing, the same across retries |
| `result_url` | string or null | The query result that fired the Trigger |
| `delivery` | string or null | The delivery's `X-Honeycomb-Webhook-Delivery-ID` |
| `time` | string | When Honeycomb evaluated the Trigger |

```json
{
  "trigger": "JwwZxfcP5kH",
  "name": "Checkout errors",
  "description": "More than 10 checkout errors in 15 minutes.",
  "url": "https://ui.honeycomb.io/acme/environments/production/datasets/checkout/triggers/JwwZxfcP5kH",
  "environment": "production",
  "summary": "Triggered: Checkout errors",
  "instance": "c0fd570f-e920-4022-96d2-39e7df3e0621",
  "result_url": "https://ui.honeycomb.io/acme/environments/production/datasets/checkout/result/4656626d79",
  "delivery": "4b9a6e2c-1f3d-4c5e-8a7b-9d0e1f2a3b4c",
  "time": "2026-11-21T16:40:22.896871538Z"
}
```

### `figma.file.comment_created`

One message per comment on a Figma file that a Figma webhook delivers to `POST /hooks/figma` with
the right passcode. See [figma.md](../intake/figma.md). Subject: the file name, else its key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `file` | string | The file key. The task key is `figma:<file>` |
| `file_name` | string or null | The file name |
| `comment` | string | Figma's comment id, which makes the message id |
| `text` | string | The comment's text, each mention written as `@<handle>`. Untrusted: anyone with the passcode can send it |
| `parent` | string or null | The id of the comment it replies to |
| `author` | string or null | The commenter's handle |
| `mentions` | list of strings | The handles the comment mentions |
| `url` | string | The file's page on Figma |
| `webhook` | string or null | The id of the webhook that sent it |
| `time` | string | The comment's `created_at`, else the delivery's `timestamp` |

```json
{
  "file": "zH44k2FUM629Fa4EMShiHL",
  "file_name": "Mockup library",
  "comment": "32",
  "text": "TODO: \n@Evan Wallace Change selection colors",
  "parent": null,
  "author": "Dylan Field",
  "mentions": ["Evan Wallace"],
  "url": "https://www.figma.com/file/zH44k2FUM629Fa4EMShiHL",
  "webhook": "22",
  "time": "2026-11-17T20:27:16Z"
}
```

### `intercom.conversation.created`

One message per conversation a contact starts in the workspace that
[`[webhooks.intercom]`](factory.md#webhooksintercom) names. See
[intercom.md](../intake/intercom.md). Subject: the conversation's title, else `conversation <id>`.
It carries no link.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `conversation` | string | Intercom's conversation id. The task key is `intercom:<conversation>` |
| `workspace` | string | The workspace id, the notification's `app_id` |
| `title` | string or null | The conversation's title |
| `subject` | string or null | The first message's subject, as on an email |
| `body` | string or null | The first message's text, written by the customer: untrusted |
| `author` | string or null | The name of whoever wrote the first message |
| `author_type` | string or null | The author's type, such as `user` or `lead` |
| `page` | string or null | The page where the conversation started |
| `delivery` | string or null | The notification's `id`, which Intercom signs with the body |
| `time` | string | The conversation's `created_at` |

```json
{
  "conversation": "1295",
  "workspace": "a86dr8yl",
  "title": null,
  "subject": null,
  "body": "The export button does nothing on Firefox.",
  "author": "Jane Doe",
  "author_type": "user",
  "page": "https://app.example.com/settings",
  "delivery": "notif_78c122d0-23ba-11e4-9464-79b01267cc2e",
  "time": "2026-11-22T13:21:38Z"
}
```

## Slack

Both Slack types carry these:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `channel` | string | The channel id |
| `ts` | string | Slack's id of the message: seconds since the epoch, with microseconds |
| `user` | string or null | The author's Slack user id |
| `text` | string | The message, in Slack's markup |
| `files` | array of strings | The names of the files uploaded with the message; empty when none |

### `slack.message.posted`

One message per message posted in a trigger's channel, outside a thread. Subject: `<channel>:<ts>`.

```json
{
  "channel": "C0123",
  "ts": "1795036000.000100",
  "user": "U0PERSON",
  "text": "@priory the export is broken again",
  "files": ["export.log"],
  "time": "2026-11-18T21:06:40.000100Z"
}
```

### `slack.thread.replied`

One message per reply in a thread that an open `slack_reply` wait or a subscription names, a reply
also sent to the channel included. It never names a trigger, and `baseline` is always false.
Subject: `<channel>:<thread ts>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `thread_ts` | string | The `ts` of the thread's first message |
| `actor` | string or null | The author's display name, from `users.info`; the user id without the `users:read` scope; null with no user id. See [slack.md](../intake/slack.md#events) |

```json
{
  "channel": "C0123",
  "thread_ts": "1795036000.000100",
  "ts": "1795036001.000200",
  "user": "U0PERSON",
  "actor": "Ana",
  "text": "Looks good, ship it.",
  "files": [],
  "time": "2026-11-18T21:06:41.000200Z"
}
```

## Requests

### `schedule.fired`

One message per firing of a schedule trigger. Subject: `schedule:<trigger>@<scheduled>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `trigger` | string | The trigger's name |
| `scheduled` | RFC 3339 | When the firing was due, in UTC |

```json
{ "trigger": "support-day", "scheduled": "2026-11-19T08:00:00Z" }
```

### `priory.task.requested.cli`

One message per `priory request`, and one per report pick whose option requests a task (see
[reports.md](../daemon/reports.md)). Subject: the task key, `cli:<key>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `text` | string | The request, as typed |
| `person` | string or null | `$USER`, or for the Slack shortcut the user who sent the form, as `<username> (<user id>)`. Absent when `by` is set |
| `by` | string, optional | `daemon` when the daemon published it for a run of `task`: a `priory add` or `priory request` inside the run, a later check or a finding's fix task |
| `time` | RFC 3339 | When the command ran |
| `repo` | string or null | `--repo` |
| `task` | integer, optional | The task whose run asked for it, by its number on `runner`, when `by` is `daemon` |
| `runner` | string, optional | The runner that holds `task`, in a factory with runners |
| `abbot` | string, optional | For a person's message to an abbot: its id |
| `about` | object, optional | For a message to an abbot about a report: its `task` and `runner`, as the `heard` entry has them, with `series`, `date` and `headline`. See [abbots.md](abbots.md#messages) |

```json
{ "text": "Fix the docs", "person": "sam", "time": "2026-11-17T18:00:00Z", "repo": "acme/widgets" }
```

### `factory.task.requested`

One message per source event and matching trigger, one per `priory request`, and one per item the
keep-busy picker takes from a pool. Only this message creates a task. Subject: the task key. See
[task-requests.md](../intake/task-requests.md).

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `workflow` | string | The workflow the task starts |
| `key` | string | Which events are the same work, such as `github:owner/name#42` or `linear:ENG-7` |
| `subjects` | array of strings, optional | The tracker items the task is about, such as `linear:ENG-7`. A second request of the same workflow that shares one joins the active task, and a pool's refill after its issue left the view settles with no run when the subject's last task in that workflow ended done. Absent means no join. See [Subjects](../intake/task-requests.md#subjects) |
| `again` | boolean, optional | True from `priory request --again`: the request was sent anew, though an earlier one had its key and text |
| `alongside` | boolean, optional | True from `priory request --alongside` or `priory add --alongside`: the task starts though an active task of another workflow holds one of its subjects |
| `approved_by` | object, optional | From `priory request --approved-by` or the outside `add` tool's `approvedBy`: `ask`, the number of the ask in which a person approved the task's plan, and `runner`, the runner that holds it in a factory of several. See [A plan approved before its task](../daemon/asks.md#a-plan-approved-before-its-task) |
| `band` | string or null | The trigger's or request's band |
| `lane` | string or null | The trigger's or request's lane; null when `lanes.toml` derives it |
| `trigger` | string | The trigger's name, or `cli` |
| `source` | UUID string | The `id` of the source event's message |
| `team` | string or null, optional | The Linear issue's team. Linear sources only |
| `project` | string or null, optional | The Linear issue's project. Linear sources only |
| `order` | object or null, optional | The Linear issue's place in its project, as for [`linear.issue.entered`](#linearissueentered). Linear view and project sources only |
| `repo` | string or null, optional | `priory request --repo` for a CLI request; the pull request's repository for a review request. Those sources only |
| `hold` | object, optional | The trigger's `hold` or `priory request --hold`. See [triggers.md](triggers.md#hold) |
| `tldr` | string, optional | `priory request --tldr` |
| `relates` | array, optional | `priory request` or `priory add --relates`: each `{ "kind", "task" }`, the relation's kind and the other task's id. See [relations.md](../daemon/relations.md) |
| `intervention` | `plan` or `hands-off`, optional | `priory request` or `priory add --intervention`; the task takes its trigger's when absent |
| `session` | string, optional | The outside session that added the task through [`priory mcp --outside`](../daemon/tools.md#the-outside-server): its hc terminal, then a space and its Claude session id, or `outside` without an hc terminal. The task keeps it as `added_by` |
| `labels` | object, optional | The trigger's `labels`, or `priory request` or `priory add --label`: each key and value a string. [Runner filters](runners.md#filters) match them |
| `auto_answer` | `high` or `medium`, optional | `priory request` or `priory add --auto-answer`; the task takes its trigger's when absent. See [triggers.md](triggers.md#auto_answer) |
| `batch` | object, optional | `priory batch add`: `issues`, the batch's issues as task keys, and `entries`, the workflow of each entry's task. The task it creates plans that batch. See [batches.md](../daemon/batches.md) |
| `scheduled` | RFC 3339, optional | When the firing was due. Schedule sources only |
| `due` | string, optional | When the firing was due as the civil time of the trigger's zone, such as `2026-11-19T10:00:00`. Schedule sources only |
| `prompt` | string or null, optional | The trigger's `prompt`. Schedule sources only |
| `title` | string, optional | The task's title in place of the source event's, at most 200 characters. From the trigger's `pre` script |
| `text` | string, optional | The task's request text in place of the source event's, at most 16 KiB. From the trigger's `pre` script |
| `context` | string, optional | Text the task reads after its request, under a line that names the script, at most 16 KiB. From the trigger's `pre` script |
| `pre` | object, optional | What the trigger's `pre` script did, below. A trigger with one only. See [pre.md](../intake/pre.md) |
| `staged` | boolean, optional | True from [`priory trigger try`](cli.md#priory-trigger): no irreversible step of the task runs, whatever its trigger says. See [tools.md](../daemon/tools.md#staged-tasks) |
| `picked` | boolean, optional | True when the keep-busy picker requests the task for an item of a pool: the daemon creates the task instead of keeping the request in the pool again |
| `runner` | string, optional | The runner whose pool the picker took the item from, in a factory of several runners. Only that runner claims the task. Picked requests only |
| `debounce` | object, optional | How a [debounced trigger](triggers.md#debounce)'s group started the task, below. Debounced triggers only |
| `pool_item` | UUID string, optional | The `id` of the trigger's request that put the item in its pool. Every runner of a shared pool takes the item out when it reads the pick, and puts it back from this request when a [`priory.pool.released`](#priorypoolreleased) releases the pick. Picked requests only |

`pre` holds `script`, the trigger's `argv[0]`, and nothing else when the script changed nothing and
asked nothing.
Otherwise it adds:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `changed` | array of strings | The fields the script changed, of `title`, `text`, `context`, `band`, `lane` and `key` |
| `band`, `lane`, `key` | object | `{ "from", "to" }`: the value before and after, for each of these it changed |
| `title`, `text`, `context` | object | `{ "from", "to" }`: the length in characters before and after, null for none, for each of these it changed |
| `seconds` | number | How long the script ran |
| `failed` | string | How the script failed, such as `exit 2: <stderr tail>` or `timed out`. The request is then the one the trigger built, held on an ask when the script exited 3 |
| `asked` | string | The question the script asks a person, when it exited 3. The task is created held on an ask with `release` and `drop`. See [pre.md](../intake/pre.md#asking-a-person) |

`debounce` holds:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `group` | UUID string | The `id` of the group's first source event |
| `edge` | `leading` or `trailing` | `leading` for the group's first event, `trailing` once the group closed |
| `trailing` | boolean, optional | Whether later events of the group may fold into a trailing task. Leading requests only |
| `folded` | integer, optional | How many events the trailing task folds: every event of the group but a leading one. Trailing requests only |
| `latest` | UUID string, optional | The `id` of the group's latest source event, which is the trailing request's `source`. Trailing requests only |

```json
{
  "workflow": "implement",
  "key": "github:acme/widgets#42",
  "subjects": ["github:acme/widgets#42"],
  "band": "today",
  "lane": "core/intake",
  "trigger": "agent-label",
  "source": "98c30eca-6e69-591d-b9ab-d4731abf371a"
}
```

### `factory.intake.debounced`

A [debounced trigger](triggers.md#debounce) took a source event that its `pre` script kept into a
group. Its id comes from the trigger and the source event's id, so an event joins one group once.
Each record copies the group's `first`, `last` and `folded`, so a group outlives its first records
in the window the intake reads back. A `carried` record copies a whole group, so a group that is
still open, or still owes its trailing task, outlives every record of its events. Its `time` is when the group
took the event, which the group's `quiet` and `max_wait` count from. Subject: the group's key. See
[debounce.md](../intake/debounce.md).

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `trigger` | string | The trigger's name |
| `key` | string | The group's key: the trigger's `debounce.key`, else the task key |
| `group` | UUID string | The `id` of the group's first source event |
| `edge` | `leading`, `folded` or `carried` | `leading` when the event opened the group and started a task at once, `folded` when it joined an open group or opened one without a leading task, `carried` for a copy of the group |
| `source` | object | The source event's whole message. On a `carried` record, the group's latest event |
| `request` | object | The task request the trigger and its `pre` script decided for `source`, whole. A leading record's is the leading task's request, which a restart publishes if a stop lost it. A trailing task starts from the latest record's |
| `first`, `last` | timestamp string, optional | When the group's first and latest events arrived. Absent on a leading or folded record from an older version |
| `folded` | integer, optional | How many events the group's trailing task folds so far, this record's event included. Absent on a leading or folded record from an older version |

```json
{
  "id": "0b6f7e2d-8c4a-5d19-a3e7-41c2f9b8d605",
  "type": "factory.intake.debounced",
  "subject": "ServerCpuTooHigh",
  "time": "2026-11-17T17:09:12Z",
  "data": {
    "trigger": "cloudwatch-alarms",
    "key": "ServerCpuTooHigh",
    "group": "5f0e8c1a-3b7d-5c2e-9a41-6d8b0f2e7c13",
    "edge": "folded",
    "source": {
      "id": "7a1d3c5e-9b2f-5e48-8c60-2f4a6b8d0e19",
      "type": "cloudwatch.alarm.state_changed",
      "subject": "ServerCpuTooHigh",
      "time": "2026-11-17T17:09:10Z",
      "data": {
        "alarm": "arn:aws:cloudwatch:us-east-1:123456789012:alarm:ServerCpuTooHigh",
        "name": "ServerCpuTooHigh",
        "state": "ALARM",
        "previous_state": "OK",
        "delivery": "d81e5a7b-2c94-4f03-b6e1-9a7c3d5f8b20",
        "baseline": false,
        "triggers": [
          "cloudwatch-alarms"
        ]
      },
      "links": []
    },
    "request": {
      "id": "3c9b2e71-5d0a-5f86-b4c2-8e1f6a7d9b30",
      "type": "factory.task.requested",
      "subject": "ServerCpuTooHigh",
      "time": "2026-11-17T17:09:11Z",
      "data": {
        "workflow": "triage",
        "key": "cloudwatch:ServerCpuTooHigh",
        "band": "today",
        "trigger": "cloudwatch-alarms",
        "source": "7a1d3c5e-9b2f-5e48-8c60-2f4a6b8d0e19"
      },
      "links": []
    },
    "first": "2026-11-17T17:02:40Z",
    "last": "2026-11-17T17:09:12Z",
    "folded": 3
  },
  "links": []
}
```

### `factory.intake.dropped`

A trigger's `pre` script dropped a task request: it exited 1, or it failed with `on_error = "drop"`.
It takes the id the request would have had, so the log holds one decision per source event and
trigger. The source event is still published before it. Subject: the request's key. See
[pre.md](../intake/pre.md).

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `trigger` | string | The trigger's name |
| `source` | UUID string | The `id` of the source event's message |
| `key` | string | The key the request had |
| `script` | string | The trigger's `argv[0]` |
| `exit` | integer or null | The script's exit code; null when it was killed, timed out or could not start |
| `reason` | string or null | The first line the script printed on stdout when it exited 1, if any |
| `seconds` | number | How long the script ran |
| `failed` | string, optional | How the script failed, when `on_error = "drop"` dropped the request |
| `request` | UUID string, optional | The held request's id, when the [intake model](../daemon/decisions.md#intake) called it noise |
| `decision` | object, optional | The intake model's `factory.decision.answered` record, with `request` |

```json
{
  "trigger": "sentry-api",
  "source": "98c30eca-6e69-591d-b9ab-d4731abf371a",
  "key": "sentry:4812",
  "script": "scripts/sentry-pre",
  "exit": 1,
  "reason": "level warning is below error",
  "seconds": 0.042
}
```

The [intake decision](../daemon/decisions.md#intake) publishes the same type when the model calls
a held request noise. That drop has its own id, derived from the request's, a `request` field, and
`script` `decision model <model>`, `exit` null, `reason` `noise at <p>` and `seconds` 0.

### `priory.intake.decided`

The runner that held a task request for the [intake model](../daemon/decisions.md#intake) says what
became of it, when the model did not call it noise. Each runner routes the held request when it
reads this message. Its id is derived from the request's, so the log keeps one outcome per request.
Subject: the request's key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `request` | UUID string | The held request's id |
| `trigger` | string | The request's trigger |
| `key` | string | The request's key |
| `band` | string, optional | The band the model set; absent when the request keeps its own |
| `decided` | object, optional | With `band`: `band` (`from` and `to`), `probability` and `model` |
| `decision` | object | The `factory.decision.answered` record: `called`, `acted`, `why` and the answers |

```json
{
  "request": "0190b6f2-3c55-7a10-9d4e-2f6a1b7c8d90",
  "trigger": "sentry-api",
  "key": "sentry:4812",
  "band": "now",
  "decided": { "band": { "from": "today", "to": "now" }, "probability": 0.95, "model": "jev-1.14.0" },
  "decision": { "point": "intake", "item": "0190b6f2-3c55-7a10-9d4e-2f6a1b7c8d90", "acted": true,
                "action": "banded", "called": true, "millis": 840 }
}
```

### `factory.intake.baseline`

A marker of where a stream stands. A GitHub issue or pull request stream publishes one at its
first poll, and again when a poll skips its copy of a change that a webhook reported first. Other
streams publish one after a poll that moved them. The daemon reads the
`order` of a Linear view's or project's members; other consumers can ignore it. See
[github-polling.md](../intake/github-polling.md). Subject: `owner/name <stream>` for GitHub, the
stream otherwise.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `repo` | string, optional | `owner/name`. GitHub streams only |
| `stream` | string | The stream, such as `github.issues.labeled`, `github.review_requests:octocat`, `linear.comments` or `slack.channel:C0123` |
| `position` | integer or string | A GitHub id or number, a count of set changes, a Linear time or a Slack `ts` |
| `members` | array, optional | The issue fields and `order` of every issue in the view or project, or the pull request fields of every review request. Linear view, Linear project and review request streams only |
| `filter` | any JSON value, optional | The view's filter, as Linear reported it at the poll, or the project trigger's filter. Linear view and project streams only |
| `seen` | array of strings, optional | The ids of the events at or after the position's instant, which the next poll skips. Linear issue and comment streams only |

```json
{ "repo": "acme/widgets", "stream": "github.issues.labeled", "position": 36430795541 }
```

### `factory.intake.polled`

The intake polled its sources: one per tick, on a Postgres log only. Each daemon that reads it
records it as its intake's health, which the desk's [intake banner](../daemon/desk.md#intake-banner)
shows. Subject: `intake`. Id: the UUIDv5 of `factory.intake.polled:<host>:<time>`, with the tick's
time to the second.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `host` | string, optional | The host name of the machine whose intake polled. A message without it records under `?` |
| `sources` | object | Each source the tick polled, `github`, `linear` or `slack`, and its error; null when its poll succeeded |
| `repos` | object, optional | Each repository the GitHub poll fetched, as `owner/name`, and its fetch error; null when the fetch succeeded. Errors that name no repository, such as a review poll's, stay out. A message without it records no repository |

```json
{ "host": "diocese", "sources": {"github": "HTTP 404", "slack": "not_authed"}, "repos": {"acme/gears": "HTTP 404", "acme/widgets": null} }
```

## Runners

A factory with two or more runner files has its daemons publish these on `factory.intake`. Every
runner reads them all, and records one whose `runner` has no file in `runners/` as `refused`. See
[runners.md](../daemon/runners.md).

### `priory.task.claimed`

A runner claims a task's key: for a request no runner holds, to take over a waiting task of a runner
whose lease ended, or because a person gave it the task with `priory give`. The first claim in log
order that wins a key makes its runner the owner. Subject: the key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `key` | string | The task's key |
| `runner` | string | The runner that claims it |
| `request` | UUID string | The `id` of the task request the owner creates the task from |
| `from` | string, optional | The runner it takes the key from, for a takeover or a gift |
| `given` | boolean, optional | True when a person gave the task with `priory give` or the web view |
| `by` | string, optional | For a gift: `cli` for `priory give`, `serve` for `POST /api/tasks/{runner}:{key}/give` |
| `ended` | boolean, optional | True when the runner's task of the key ended before the factory had runners, so the claim only marks its request as handled |
| `subjects` | array of strings, optional | The request's `subjects`. A fresh claim loses when an earlier claim of another key, whose task has not ended, holds one of them |
| `offer` | UUID string, optional | The `id` of the [`priory.task.offered`](#priorytaskoffered) this claim answers. Such a claim takes the key only at its owner's `moved` hold, unless it wins a takeover |

```json
{
  "key": "github:acme/widgets#42",
  "runner": "workstation",
  "request": "ef68a451-bc80-5a71-820f-2fb320bb3a8d",
  "from": "desktop"
}
```

### `priory.task.held`

What another runner may do with a task, published by its owner each time it changes. Subject: the
key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `key` | string | The task's key |
| `runner` | string | The runner that owns it |
| `hold` | `waiting`, `kept` or `ended` | `waiting`: no run of it started, so it moves once its runner's lease ends. `kept`: started or asleep, so it stays. `ended`: done, failed or dropped |
| `generation` | integer, optional | The task's generation: 1, then one more at each revive or reopen. The owner publishes it again when it moves. A write from another machine names it |
| `spec` | object or null | The task's open hold, null when it has none. The owner publishes it again when it changes. A runner given the task holds it so; a message without it leaves the hold to the task's request |
| `spec.reason` | string | Why the task waits |
| `spec.conditions` | array | Its unmet conditions, each with `kind`: `person`, `time` with `until`, `task` with the other task's `key`, `merge` with `resource` and `if_closed`, `blockers`, `issue` or `parked` with `resource`. A batch entry's edge and an `after_merge` condition stay behind, and a hold left with none waits for a person |
| `spec.conditions[].deploy` | object, optional | On a `person` condition, the [deploy hold](../daemon/runs.md#waiting-for-a-deploy) it stands for: `repo`, `environment`, `pull_request` and `sha` (either may be null), `then` in minutes or `full_utc_day`, `give_up_days`, `give_up`, and its phase: `deployed`, `until` and `rolled_back` (RFC 3339 or null), `unreadable` (the intake's error or null) and `unknown` (whether GitHub does not know the commit). The owner publishes the hold again when the phase changes. A build before it, or a field it cannot read, leaves a person's hold |
| `state` | string, optional | The task's state, such as `queued`, `running`, `asleep`, `done` or `dropped`. The owner publishes it again when the state or the step changes. Every other machine shows the task in this state, and lists it as ended once it is `done`, `failed` or `dropped`. A build before it sends none |
| `step` | string, optional | The task's step. Left out before its first |
| `changed` | string, optional | When the task's state last changed, RFC 3339. An ended task counts as ended at this time |
| `outcome` | string, optional | How an `ended` task ended: `done`, `failed`, `workflow` (dropped by its workflow), `person` (dropped by a person) or `moved` (dropped because another runner took its key). Ended holds only |
| `by` | string, optional | Who decided the end: `person`, `settled` for a [settled repeat](../intake/task-requests.md#subjects), else the task's workflow and step as `<workflow>/<step>`. Ended holds only |
| `says` | array, optional | The person's says the task keeps for its next run, at most the newest 20, oldest first. Only a person's own say, never another task's message. A `done`, `failed` or `dropped` task lists only its late says. The owner publishes it again when it changes. A runner that takes the task over keeps them for its first run, as [runners.md](../daemon/runners.md#a-say-moves-with-its-task) says. A build before it sends none, and a held without it clears the says before it |
| `say_refusal` | string or null, optional | Why the owner would refuse a person's say to the task because no agent runs its step, else null. Absent from an `ended` hold. The owner publishes it again when it changes. Another runner keeps it for the task's page, which then draws no Say. A held without it, from a build before it, clears the kept one |
| `says[].id` | string | The say's name on every runner: `<runner>:<prompt>`, after the runner that first kept it. A say kept for a done task is `<runner>:late/<n>` |
| `says[].said` | string | The person's words, without the `A person says: ` the prompt adds |
| `to` | string, optional | The runner a move gives the task to. With `offer` and outcome `moved`, the held is the owner's consent: every runner moves the key to `to` |
| `offer` | UUID string, optional | The `id` of the offer the consent answers |
| `band` | string or null, optional | On a consent: the task's band then, which it keeps on its new runner |
| `placed` | boolean, optional | On a consent: whether a person had placed it in its band then |
| `queued` | string, optional | On a consent: when it entered its owner's queue, RFC 3339 |

```json
{
  "key": "github:acme/widgets#42",
  "runner": "desktop",
  "hold": "kept",
  "generation": 1,
  "spec": {
    "reason": "waits for the design review",
    "conditions": [
      { "kind": "time", "until": "2026-11-22T09:00:00.000Z" },
      { "kind": "task", "key": "github:acme/widgets#41" }
    ]
  }
}
```

### `priory.task.offered`

A runner offers a queued task that never started, and that waited for room there for
`offer_after`, to another runner's live want. Only a runner with [`[moves]`](factory.md#moves)
sends it, and only while every runner with a live lease names the `offers` feature. Every runner
keeps the offer while its owner holds the key `waiting`. The runner it names answers with a claim
that names the offer, or with [`priory.task.declined`](#priorytaskdeclined).
[runners.md](../daemon/runners.md#moving-a-task-to-a-runner-with-room) describes the exchange.
Subject: the key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `key` | string | The task's key |
| `runner` | string | The runner that owns it |
| `to` | string | The runner the offer goes to |
| `want` | UUID string | The `want` of the [`priory.runner.wanted`](#prioryrunnerwanted) it answers |
| `generation` | integer | The task's generation |
| `request` | UUID string | The `id` of the task request the new owner creates the task from |
| `reason` | string | Why the task waits for room on its owner |
| `waited` | integer | How long it waited for room without a break, in seconds |
| `band` | string or null | The task's band, which it keeps on its new runner |
| `placed` | boolean | Whether a person placed it in its band: its new runner places it after its own placed tasks |
| `queued` | string | When it entered its owner's queue, RFC 3339: its new runner orders it by this time |

```json
{
  "key": "github:acme/widgets#42",
  "runner": "desktop",
  "to": "laptop",
  "want": "6f1d2c3b-4a59-5e8f-9a0b-1c2d3e4f5a6b",
  "generation": 1,
  "request": "0196f1c2-7a3e-7c41-9b2d-5e8f0a1b2c11",
  "reason": "load 108.00 on 22 CPUs, keeps it under 19.80",
  "waited": 720,
  "band": "today",
  "placed": false,
  "queued": "2026-11-21T09:58:00Z"
}
```

### `priory.task.declined`

The runner an offer names cannot take the task: it already answered that want, its want lapsed, a
task of its own waits for room, its filters refuse the task, or it lacks the task's workflow or a
secret's variable. The owner offers that task to that runner no more for an hour. Subject: the key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `key` | string | The task's key |
| `runner` | string | The runner that declines it |
| `from` | string | The runner that offered it |
| `offer` | UUID string | The `id` of the offer |
| `reason` | string | Why it declines, as `runner laptop has no workflow implement` |

```json
{
  "key": "github:acme/widgets#42",
  "runner": "laptop",
  "from": "desktop",
  "offer": "0196f1c2-7a3e-7c41-9b2d-5e8f0a1b2c40",
  "reason": "runner laptop's filters refuse it: zone=red"
}
```

### `priory.pool.released`

A runner releases a pick of a shared pool: the runner that picked the item lost its lease before
its claim of the item's key reached the log. Every runner puts the item back in its pool. Every
runner sends it under one id, so the log keeps one. Subject: the item's key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `pick` | UUID string | The `id` of the picked task request it releases |
| `key` | string | The item's key |
| `from` | string | The runner that picked it, whose lease ended |
| `runner` | string | The runner that releases it |

```json
{
  "pick": "3c1e9a52-7d4b-5e86-9f20-a1b2c3d4e5f6",
  "key": "linear:ENG-7",
  "from": "desktop",
  "runner": "server"
}
```

### `priory.request.settled`

A runner served task requests itself, with no claim: it joined or coalesced them into a task of its
own, or kept them in a pool pinned to it. Every other machine records each of those requests that
waits there as `elsewhere`, so no desk lists it as waiting for a claim. A runner sends one for each
request as it serves it, under one id per request. After the upgrade that brought this message, it
also sends, once, the requests it served before, 200 to a message. Subject: the request's key, or
the runner's name for that one-time list.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that served them |
| `requests` | array of UUID strings | The `id` of each task request it served |

```json
{
  "runner": "server",
  "requests": [
    "5f0c3a28-1b9d-5e47-8a6c-0d1e2f3a4b5c"
  ]
}
```

### `priory.step.cost`

A runner says what one priced record of its trace spent: a model step's end, a debate turn, or a
handler, summarizer, guide or subagent call. Only a factory with runner files sends it. Every machine keeps
it, and `priory costs` prices it with that machine's `prices.toml`
([trace.md](../daemon/trace.md#costs)). Its id is the record's own id, so a repeat adds nothing.
After the upgrade that brought this message, a runner also sends its earlier records, 200 a tick.
Subject: the task's key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that wrote the record |
| `type` | string | The record's type: `factory.step.ended`, `factory.debate.turn_ended`, `factory.handler.called`, `factory.summarizer.called`, `factory.guide.called` or `factory.subagent.called` |
| `time` | string | The record's `time`, RFC 3339 |
| `key` | string or null | The task's key |
| `workflow`, `step` | string or null | As the record names them |
| `agent` | string or null | The run's agent, or `handler`, `summarizer` or `guide` for those calls |
| `model` | string or null | The record's model |
| `machine` | string or null | The record's machine |
| `repo`, `lane` | string or null | The task's repository and lane when the record committed |
| `tokens` | object or null | `input`, `output`, `cache_read` and `cache_write`, and `cache_write_1h` when the record holds it, as the record holds them. Null when the record has none |

```json
{
  "runner": "server",
  "type": "factory.step.ended",
  "time": "2026-12-15T09:12:00.000Z",
  "key": "github:owner/name#42",
  "workflow": "implement",
  "step": "build",
  "agent": "implementer",
  "model": "claude-opus-5-5",
  "machine": "server",
  "repo": "owner/name",
  "lane": null,
  "tokens": { "input": 1200, "output": 300, "cache_read": 40000, "cache_write": 2000 }
}
```

### `priory.run.posted`

A runner posts one of its runs when it starts, when it ends and when its result or its tokens are
recorded. Only a factory with runner files sends it. Every other machine keeps the newest post of
each run and lists it in `/api/runs` and, while it is live, in `/api/queue`'s `running`, with its
runner. A live run of a runner that left the factory or whose lease is over shows nowhere, since
that runner can post no end. A runner posts a run's end whenever the run started. After the upgrade
that brought this message, a runner also posts its live runs and the runs that ended in the last 8
days, 200 a tick. Subject: the task's key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that started the run |
| `run` | integer | The run's id on that runner |
| `key` | string | The task's key |
| `title` | string or null | The task's title |
| `step` | string | The step the run works on |
| `agent` | string or null | The run's agent |
| `started` | string | When the run started, RFC 3339 |
| `ended` | string or null | When it ended, null while it is live |
| `end` | string or null | How it ended, such as `exited`, null while it is live |
| `outcome` | string or null | Its result's outcome |
| `model` | string or null | The model its step's end recorded |
| `tokens` | object or null | `input`, `output`, `cache_read` and `cache_write`, as its step's end recorded them |

```json
{
  "runner": "server",
  "run": 1276,
  "key": "github:owner/name#42",
  "title": "Fix the login redirect",
  "step": "build",
  "agent": "implementer",
  "started": "2026-12-15T09:00:00Z",
  "ended": "2026-12-15T09:12:00Z",
  "end": "exited",
  "outcome": "passed",
  "model": "m1",
  "tokens": { "input": 1200, "output": 300, "cache_read": 40000, "cache_write": 2000 }
}
```

### `priory.pr.merged`

A runner says that a pull request one of its tasks owned merged. Only a factory with runner files
sends it. Every machine keeps one per pull request, and `priory costs`, `/api/costs` and the
attention report count it with the merges of its own tasks, once per pull request. After the
upgrade that brought this message, a runner also says each merge its inbox got in the last 8 days,
200 a tick.
Its id derives from the pull request, so a repeat adds nothing. Subject: the pull request.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner whose task owned the pull request |
| `key` | string or null | The task's key |
| `pull_request` | string | The pull request, such as `owner/name#7` |
| `time` | string | When it merged, RFC 3339 |

```json
{
  "runner": "server",
  "key": "github:owner/name#42",
  "pull_request": "owner/name#43",
  "time": "2026-12-15T10:02:00.000Z"
}
```

### `priory.key.claimed`

A person holds a task key, with `priory claim` or a session's `claim` tool. Every factory publishes
it, with one runner too. Every runner and view-only machine keeps the newest claim or release of
each key, in log order. While the claim holds, keep-busy passes over the key and no task of it
starts its first step. It holds nothing after `until`. A runner refuses a message without a key
such as `linear:ENG-7`, without `by`, or whose `until` is more than 7 days after its `time`.
Subject: the key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `key` | string | The task key it holds |
| `by` | string | Who holds it: a person's name, or `session:<session>` for a session's claim |
| `until` | RFC 3339 string | When the claim lapses |
| `session` | string, optional | The session that claimed it, whose end releases it |

```json
{
  "key": "linear:ENG-7",
  "by": "session:t9 8f3c2a10",
  "until": "2026-12-12T14:20:00Z",
  "session": "t9 8f3c2a10"
}
```

### `priory.key.released`

A person, or the end of the session that claimed it, lets go of a key. With `session`, it releases
the claim only while that session made the newest claim of the key, so a later claim by someone
else holds. Subject: the key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `key` | string | The task key it releases |
| `by` | string | Who releases it |
| `session` | string, optional | The session whose claim it releases |

```json
{ "key": "linear:ENG-7", "by": "a-person" }
```

### `priory.runner.alive`

A runner renews its lease, once a minute while its daemon runs. Its lease ends 30 minutes after this
message's `time`. Subject: the runner.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner, named by its hostname |
| `jam` | boolean, optional | Whether its queue is jammed, with the jam an alarm. A diocese ends its copy of the runner's jam when it is `false`. An older runner sends none |
| `features` | array of strings, optional | What its build knows beyond older builds. `carried-says`: it keeps the `says` of a task it takes over. `report-abbot-comments`: it sends comments on its ended tasks' reports to their abbot ([reports.md](../daemon/reports.md#another-runners-report)). `task-details`: it answers [`priory.task.detail.wanted`](#priorytaskdetailwanted), named only while its factory sets `[log] task_details`. `run-screens`: it answers [`priory.run.screen.wanted`](#prioryrunscreenwanted), named only while its factory sets `[log] task_screens`. A message without it names none. `priory runners` shows the newest list |

```json
{ "runner": "desktop", "jam": false }
```

### `priory.runner.wanted`

A runner says it can start one more task now. It sends one when its queue's last pass started
nothing, no queued task waits for room, no pause, usage cap or factory spend cap holds, and the
machine has room for an agent's default `memory`. It sends the next one 2 minutes after the last
while those checks still pass. Only a factory of several runner files sends wants. Each reader keeps
the runner's newest want in one row, and only while it is less than 3 minutes old in log time
([runners.md](../daemon/runners.md#room-on-the-log)). A [`priory.task.offered`](#priorytaskoffered)
answers it. Subject: the
runner.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that has room, named by its runner file |
| `want` | string | The want's id, a UUID |
| `room` | object | Its room past its floors, as `priory runners` shows it |
| `room.memory_gb` | integer | Free memory past the share its agents leave free, in whole GB, rounded down |
| `room.disk_gb` | integer | Free disk past its floor, in whole GB, rounded down |
| `room.load` | number | The 1-minute load, to a tenth |
| `room.ceiling` | number | The load it keeps under, to a tenth |
| `full` | object | What it cannot start now. Each list is empty when nothing holds |
| `full.lanes`, `full.triggers` | arrays of strings | The lanes and triggers at their `max_running` |
| `full.review_lanes` | array of strings | The lanes at the review limit, a lane `lanes.toml` lacks included |
| `full.review_no_lane` | boolean | Whether the review limit holds the tasks with no lane |
| `full.review_batches` | array of strings | The batches at the review limit or the rollout window, each by its key, which every runner shares |
| `full.spend_lanes`, `full.spend_triggers` | arrays of strings | The lanes and triggers at a day or week spend cap |
| `clones` | array of strings | The repositories it has a clone of, as `owner/name` |

```json
{
  "runner": "desktop",
  "want": "6a1e4c2b-3d5f-5a7b-8c9d-0e1f2a3b4c5d",
  "room": {
    "memory_gb": 21,
    "disk_gb": 140,
    "load": 3.2,
    "ceiling": 19.8
  },
  "full": {
    "lanes": ["owner/name"],
    "triggers": [],
    "review_lanes": [],
    "review_no_lane": false,
    "review_batches": [],
    "spend_lanes": [],
    "spend_triggers": []
  },
  "clones": ["owner/name"]
}
```

### `priory.watch.posted`

A runner lists what its intake would watch: its open waits, holds, subscriptions and task branches.
Its daemon posts the list on start, when it changes and once a day. An intake keeps each runner's
newest list for 7 days after its `time` ([watches.md](../intake/watches.md)). Subject: the runner.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner, named by its runner file, or by its hostname in a factory of one runner |
| `watches` | array | Every resource it watches. An empty list stops every watch of the runner |
| `watches[].resource` | string | `github:<owner/name>#<number>`, `github:<owner/name>@<branch>`, `linear:<issue>` or `slack:<channel>:<thread ts>` |
| `watches[].since` | string | The time the intake reads it from, RFC 3339 |
| `watches[].rank` | integer | Which the intake reads first when a source limits its reads: 0 for an open wait or hold, 1 for an active task, 2 for a task that ended, 3 for a pull request a task owned that closed in the last 7 days, whose reviews and comments the intake still reads |
| `watches[].runbook` | boolean, optional | True for a `pull_request` step of a runbook the runner holds; absent on any other watch. A failed read of a repository that only such watches name stays out of the GitHub source's health, and the intake reads such a pull request by number once when it is not open ([github-polling.md](../intake/github-polling.md#runbook-pull-requests)) |
| `watches[].only_waits` | boolean, optional | True for an open wait or hold on a pull request no active task of the runner works on, so another runner may start a task for a comment on it; absent on any other watch ([runners.md](../daemon/runners.md#comments-on-pull-requests)) |

```json
{
  "runner": "desktop",
  "watches": [
    {
      "resource": "github:owner/name#42",
      "since": "2026-11-21T09:58:00Z",
      "rank": 0
    },
    {
      "resource": "github:owner/name@priory/7",
      "since": "2026-11-21T09:30:00Z",
      "rank": 1
    }
  ]
}
```

### `priory.diocese.alive`

The diocese's view daemon, `priory daemon --view-only --diocese`, says the log is up, once a minute.
Runners hold their leases across a gap in these, as
[runners.md](../daemon/runners.md#a-log-outage-with-a-diocese) says. Subject: the diocese's machine.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `diocese` | string | The diocese's machine, named by its hostname |
| `pushes` | boolean | The diocese serves the web view, a browser subscribes there, and it sends ask notifications, so a runner sends none for its asks while it hears the diocese. A reader takes a message without it as false |
| `pushes_notes` | boolean | The diocese also sends the notifications of runners' notes, so a runner sends none for its own notes while it hears the diocese. A reader takes a message without it as false, and keeps sending its notes |
| `pushes_jams` | boolean | The diocese also sends the notifications of runners' queue jams, so a runner sends none for its own jam while it hears the diocese. A reader takes a message without it as false, and keeps sending its jams |

```json
{ "diocese": "diocese", "pushes": true, "pushes_notes": true, "pushes_jams": true }
```

### `priory.ask.answered`

One message per answer to another runner's ask, from `priory answer RUNNER:ASK` or `POST
/api/asks/RUNNER:ASK/answer`. Only that runner applies it, with the revision check of a local
answer, and says what became of it in `priory.ask.applied`. Subject: `<runner>:<ask>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner whose ask it answers |
| `ask` | integer | The ask's id on that runner |
| `revision` | integer | The question revision the person read |
| `text` | string | The answer |
| `run` | boolean | `--run` or `run: true`: the person confirmed that the answer runs the ask's command, on that runner |
| `by` | string | `cli` or `serve` |
| `comments` | array, optional | The comments of `priory answer --comment`, stored with the answer: each with `file`, a part's path or its end such as `.priory/plan.md`, or null for the result's summary, `first` and `last`, its line range, and `body`. See [Comments on a plan](../daemon/asks.md#comments-on-a-plan) |
| `submission` | UUID string, optional | The message's own `id`, which `priory.ask.applied` names. A message without it is known by its `id` |

```json
{
  "runner": "desktop",
  "ask": 7,
  "revision": 1,
  "text": "approved",
  "run": false,
  "by": "serve",
  "submission": "0196f1c3-1b2c-7d4e-8f9a-0b1c2d3e4f5a"
}
```

### `priory.ask.dismissed`

One message per dismiss of another runner's ask, from `priory dismiss --revision N RUNNER:ASK` or
`POST /api/asks/RUNNER:ASK/dismiss`. Only that runner applies it, with the checks of a local
dismiss. Subject: `<runner>:<ask>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner whose ask it dismisses |
| `ask` | integer | The ask's id on that runner |
| `revision` | integer | The question revision the person read |
| `submission` | UUID string | The message's own `id`, which `priory.ask.applied` names |

```json
{
  "runner": "desktop",
  "ask": 8,
  "revision": 2,
  "submission": "0196f1c4-2c3d-7e5f-9a0b-1c2d3e4f5a6b"
}
```

### `priory.ask.commented`

One message per comment on the plan of another runner's ask, from `POST
/api/asks/RUNNER:ASK/comments`. Only that runner applies it, with the checks of a local comment,
and says what became of it in `priory.ask.applied`. Subject: `<runner>:<ask>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner whose ask it comments on |
| `ask` | integer | The ask's id on that runner |
| `revision` | integer | The question revision the person read |
| `file` | string or null | The part's path as the posted plan lists it; null for the result's summary |
| `first`, `last` | integer | The 1-based line range |
| `quote` | string | The text of those lines, joined by newlines |
| `body` | string | What the person wrote, at most 4 KB |
| `submission` | UUID string | The message's own `id`, which `priory.ask.applied` names |

```json
{
  "runner": "desktop",
  "ask": 7,
  "revision": 1,
  "file": "/w/7/.priory/plan.md",
  "first": 14,
  "last": 15,
  "quote": "- Add an ask_comments table.\n- One schema bump.",
  "body": "Why a new table?",
  "submission": "0196f1c5-3d4e-7f60-8a1b-2c3d4e5f6a7b"
}
```

### `priory.ask.uncommented`

One message per removal of a comment on the plan of another runner's ask, from `POST
/api/asks/RUNNER:ASK/comments/COMMENT/delete`. Only that runner applies it. Subject:
`<runner>:<ask>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner whose ask the comment is on |
| `ask` | integer | The ask's id on that runner |
| `revision` | integer | The question revision the person read |
| `comment` | integer | The comment's id on that runner |
| `submission` | UUID string | The message's own `id`, which `priory.ask.applied` names |

```json
{
  "runner": "desktop",
  "ask": 7,
  "revision": 1,
  "comment": 3,
  "submission": "0196f1c6-4e5f-7061-9b2c-3d4e5f6a7b8c"
}
```

### `priory.ask.posted`

A runner posts one of its asks each time any part of it that a view shows changes: asked, revised,
answered, refused, dismissed or withdrawn. Every other runner keeps the post with the highest
`version` and lists the ask as `<runner>:<ask>`. An ask closed before the runner first posted is
never posted. Subject: `<runner>:<ask>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that owns the ask |
| `ask` | integer | The ask's id on that runner |
| `version` | integer | Raised by every change the post shows. A refused answer raises it, never the question's `revision` |
| `kind` | `step`, `agent` or `outside` | Who asked: a human step, an agent, or a session Priory did not start |
| `listed` | object | The ask as the runner's own `priory asks --json` lists it. See [serve.md](serve.md#asks) |
| `plan_file` | object or null, optional | The plan an open ask's revision shows, as the owner's [task detail](serve.md#task-in-detail) serves it in `plan_file`. Null for a closed ask or one that approves no plan |
| `pictures` | array, optional | The ask's [pictures](serve.md#an-asks-pictures), without their bytes or `url`: each with `n`, its place in the ask, and `sha256`, the hash of its bytes, null when it shows none. An older runner leaves it out |

```json
{
  "runner": "desktop",
  "ask": 7,
  "version": 1,
  "kind": "step",
  "listed": {
    "id": 7,
    "task": 3,
    "key": "github:acme/widgets#42",
    "step": "approve",
    "state": "open",
    "revision": 1,
    "question": "approve",
    "options": [
      "approved",
      "rejected"
    ],
    "since": "2026-11-21T10:00:01Z",
    "revisions": [],
    "refused": []
  }
}
```

### `priory.ask.picture.wanted`

A machine whose page reads a picture of another runner's ask, and holds no copy of it, wants its
bytes. It sends one want a minute at most while the page waits. A view-only machine also wants the
images of each open ask as soon as it reads the ask's post. Only the runner that owns the ask
answers, with [`priory.ask.picture.sent`](#prioryaskpicturesent), and only the machine named in
`from` keeps the parts. The owner answers only another runner's consumer or a view-only machine's,
`priory.view.<host>`. See [asks.md](../daemon/asks.md#another-runners-pictures). Subject:
`<runner>:<ask>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that owns the ask |
| `ask` | integer | The ask's id on that runner |
| `n` | integer | The picture's place in the ask, from 0 |
| `sha256` | string | The hash of the bytes, as the ask's post names it |
| `from` | string | The log consumer of the machine that wants them, such as `priory.server` |
| `submission` | string | The message's own id |

```json
{
  "runner": "desktop",
  "ask": 7,
  "n": 0,
  "sha256": "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
  "from": "priory.server",
  "submission": "5b2e7c1a-8d4f-5e60-9a1b-2c3d4e5f6a7b"
}
```

### `priory.ask.picture.sent`

The runner that owns an ask sends a picture's bytes to each desk that wanted it, in parts of at most
16 KB of base64. It queues at most 8 parts a second, after every other message it sends. A desk
that wants the same picture again within 2 minutes of its send ending gets nothing more. The
machine that wanted it joins the parts, checks them against the post and keeps a copy, or why it
shows none. A machine that wanted nothing drops them. An owner that no longer keeps the bytes
sends `reason` and no part. Subject: `<runner>:<ask>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that owns the ask |
| `ask` | integer | The ask's id on that runner |
| `n` | integer | The picture's place in the ask, from 0 |
| `sha256` | string | The hash of the bytes, as the ask's post names it |
| `part` | integer, optional | This part's place among the parts, from 0. Absent with `reason` |
| `parts` | integer, optional | How many parts the bytes take. Absent with `reason` |
| `body` | string, optional | This part of the bytes in standard base64. The parts, joined in order and decoded, are the file. Absent with `reason` |
| `reason` | string, optional | Why the runner sends no bytes, such as `desktop no longer keeps this picture` |

```json
{
  "runner": "desktop",
  "ask": 7,
  "n": 0,
  "sha256": "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
  "part": 0,
  "parts": 1,
  "body": "iVBORw0KGgoAAAANSUhEUgAAAoAAAAGQCAYAAAAAAAA="
}
```

### `priory.task.detail.wanted`

A machine whose page reads another runner's task wants the parts of the page that the task's post
leaves out. It sends one want a minute at most while the page is open, and none to a runner whose
alive message names no `task-details` or that is quiet past 3 minutes. Only the runner that holds
the task answers, with [`priory.task.detail.sent`](#priorytaskdetailsent), and only when its
factory sets `[log] task_details`. See [runners.md](../daemon/runners.md#a-tasks-detail-on-request).
Subject: `<runner>:<key>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that holds the task |
| `key` | string | The task's key |
| `from` | string | The log consumer of the machine that wants it, such as `priory.laptop` |
| `submission` | string | The message's own id |

```json
{
  "key": "github:acme/shop#212",
  "from": "priory.laptop",
  "runner": "desktop",
  "submission": "3c0d8a5e-9b1f-5d27-8e46-1a2b3c4d5e6f"
}
```

### `priory.task.detail.sent`

The runner that holds a task sends the parts of its page that its post leaves out to the machine
that wanted them, which alone keeps them: what the web view draws of them, its queued and held
prompts, its scores, its compactions and what it spent. Each string is cut at 4 KB, each list keeps
its newest 40, and the whole stays under 64 KB. A string that holds one of the factory's secret
values or a secret's shape crosses as null, with `withheld` on its item. A runner that holds no task of the key sends `reason`. Subject:
`<runner>:<key>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that holds the task |
| `key` | string | The task's key |
| `to` | string | The log consumer of the machine that wanted it |
| `read` | string | When the runner read the task |
| `detail` | object, optional | `prompts`, `scores`, `context` and `spent_usd`, as `GET /api/tasks/{id}` names them, and `dropped`, the count of each list's items left out. Absent with `reason` |
| `reason` | string, optional | Why the runner sends no detail, such as `desktop holds no task of key cli:7` |

```json
{
  "runner": "desktop",
  "key": "github:acme/shop#212",
  "to": "priory.laptop",
  "read": "2026-12-28T10:05:00Z",
  "detail": {
    "prompts": [
      { "id": 41, "state": "held", "created": "2026-12-28T10:04:00Z", "said": "Read the design note first.", "text": "A person says: Read the design note first." }
    ],
    "scores": [],
    "context": [],
    "spent_usd": 0.42
  }
}
```

### `priory.run.screen.wanted`

A machine whose page shows another runner's live run wants its screen. It sends one want every 10
seconds at most while the page shows the run, and none to a runner whose alive message names no
`run-screens` or that is quiet past 3 minutes. Only the runner that holds the run answers, with
[`priory.run.screen.sent`](#prioryrunscreensent), and only when its factory sets
`[log] task_screens`. See [runners.md](../daemon/runners.md#another-runners-screen). Subject:
`<runner>:<run>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that holds the run |
| `run` | integer | The run's id on that runner |
| `from` | string | The log consumer of the machine that wants it, such as `priory.laptop` |
| `submission` | string | The message's own id |

```json
{
  "run": 3,
  "from": "priory.laptop",
  "runner": "desktop",
  "submission": "7f1e2d3c-4b5a-5968-8776-a5b4c3d2e1f0"
}
```

### `priory.run.screen.sent`

The runner that holds a live run reads its screen as its own server does, with no scrollback and
its secrets hidden, and sends it to the machine that wanted it, which alone keeps it. Its lines
stay under 48 KB: past that its top rows go. A screen the same as the last one sent to that
machine goes as `same` and its hash. A screen it cannot read, or one with a secret that redaction
cannot hide, goes as `reason`. Subject: `<runner>:<run>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that holds the run |
| `run` | integer | The run's id on that runner |
| `to` | string | The log consumer of the machine that wanted it |
| `taken` | string | When the runner read the screen |
| `hash` | string, optional | The screen's hash. Absent with `reason` |
| `screen` | object, optional | `width`, `height`, `cursor`, `lines`, `cut` and `redacted`, as [`GET /api/runs/{id}/screen`](serve.md) gives them. Absent with `same` and with `reason` |
| `same` | boolean, optional | True when the screen is the one last sent to that machine |
| `reason` | string, optional | Why the runner sends no screen, such as `the run ended` |

```json
{
  "runner": "desktop",
  "run": 3,
  "to": "priory.laptop",
  "taken": "2026-12-28T10:05:10Z",
  "hash": "5d41402abc4b2a76",
  "screen": {
    "width": 80,
    "height": 2,
    "cursor": { "x": 2, "y": 1 },
    "lines": ["cargo test", "> "],
    "cut": 0,
    "redacted": 0
  }
}
```

### `priory.task.posted`

A runner posts one of its tasks each time a part its page shows changes, while it is active and
once more when it ends. Every other machine keeps the post with the highest `version` and serves it
as [`/api/tasks/<runner>:<key>`](serve.md#another-runners-task-in-detail). Subject: the task's key.
Between those posts, a runner posts an active task's `doing` alone, with no `task`, at most every 5
minutes and only when its sentence or time changed. Every other machine puts it on the task post
it follows, when it is newer than the one it has. A release before `doing` skips such a post. See
[doing.md](../daemon/doing.md).

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that holds the task |
| `key` | string | The task's key |
| `version` | integer | Raised by every task post of the runner, so a later post of the key wins. A post of `doing` alone repeats the version of the task's last post |
| `task` | object, absent | The task as the runner's [task detail](serve.md#task-in-detail) serves it, with only `key`, `workflow`, `step`, `stage`, `state`, `band`, `lane`, `reason`, `tldr`, `since`, `generation`, `progress`, `brief`, `plan`, `results`, `asks`, `steps`, `pull_request` and `doing`, the last only when the task has one. Absent in a post of `doing` alone. Each text is cut at 4 KB, a request or issue description at 20 KB, each list keeps its newest 40, and a result's attachments keep only their `kind` and `caption`. The whole stays under 64 KB: past that, the oldest results, then asks, then steps go, and `dropped` counts what each list lost, such as `{"results": 3}`, and under `links` the links of the results it dropped. A link is never cut. Then the plan's and the brief result's `data` go, then their texts are cut to 512 bytes, and `dropped` names what each lost, such as `{"plan": ["data"]}`. An older runner's task has no `stage`, and a reader shows none rather than work it out |
| `doing` | object, absent | In a post of `doing` alone: `text`, one sentence of at most 140 characters, `source`, `tool`, `message` or `progress`, and `time`. Absent in a task post, whose `task` carries it |

```json
{
  "runner": "desktop",
  "key": "linear:ENG-7",
  "version": 12,
  "task": {
    "key": "linear:ENG-7",
    "workflow": "implement",
    "step": "build",
    "stage": "build",
    "state": "running",
    "band": "now",
    "lane": "web",
    "reason": null,
    "tldr": "Split the migration in two",
    "since": "2026-11-21T10:00:00Z",
    "generation": 1,
    "progress": null,
    "brief": { "title": "Split the migration", "request": "Split migration 41.", "description": null, "url": null, "result": null, "intent": null, "noop": [], "issue_state": { "name": "In Progress", "at": "2026-11-21T09:00:00Z" } },
    "plan": null,
    "results": [],
    "asks": [],
    "steps": [],
    "pull_request": null
  }
}
```

### `priory.notify.posted`

A runner posts a note one of its tasks sent with the [`notify` tool](tools.md#notifytitle-text).
Only a view-only machine keeps it, as a report on its desk, and notifies for it once, as it does
for another runner's ask. Subject: `<runner>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner whose task sent the note |
| `key` | string | The key of the task that sent it |
| `title` | string | The note's title, at most 80 characters: the desk row and the notification show only this. A view-only machine cuts a longer title from an older runner at a word |
| `text` | string or null | The note's detail, for the desk only: at most 4,000 characters |
| `seq` | integer | The note's inbox seq on its runner, which [`priory.notify.read`](#priorynotifyread) names. An older runner leaves it out |

```json
{
  "runner": "desktop",
  "key": "github:acme/widgets#42",
  "title": "Pull request #43 is green and ready for review",
  "text": null,
  "seq": 812
}
```

### `priory.notify.read`

A person read a note: on a view-only machine, with the web Desk's Read, or on its runner, with Read
or `priory inbox read`. The runner marks its own note read, and each view-only machine marks its
copy read, so the note leaves every desk. The outcome is `noted`. Subject: `<runner>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner whose task sent the note |
| `seq` | integer | The note's inbox seq on that runner |

```json
{
  "runner": "desktop",
  "seq": 812
}
```

### `priory.jam.posted`

A runner posts its queue's [jam](../daemon/room.md#jams) when it turns an alarm, and again when it
ends. Only a view-only machine keeps it, on its desk, and notifies for one that reaches it within 3
minutes. Subject: `<runner>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner whose queue jammed |
| `state` | string | `opened` when the jam turned an alarm, `ended` when no head waits for room |
| `key` | string | The key of the task at the head of the queue |
| `resource` | string | The resource the head lacks, or `unmeasured` |
| `missing` | string or null | How much of it the head lacks |
| `line` | string | The runner's desk line for the jam |
| `since` | RFC 3339 | When the head started to wait |
| `title` | string, optional | The head's title. An older runner sends none, and neither does a head without a title |
| `holders` | array, optional | What holds the room, oldest first: each with `holds` (`run` or `grant`), `task`, `key`, `title`, `bytes`, `memory`, `since`, `is` (`sweeper`, `jam agent` or null) and `marked`. An older runner sends none, and the diocese shows the jam's first sentence alone |

```json
{
  "runner": "desktop",
  "state": "opened",
  "key": "github:acme/widgets#42",
  "title": "Speed up the build",
  "resource": "memory",
  "missing": "6.0 GB",
  "line": "task 3 waits for memory, short 6.0 GB; held by task 7 holds a 10.0 GB grant since 08:12",
  "since": "2026-11-21T09:30:00Z",
  "holders": [
    { "holds": "grant", "task": 7, "key": "github:acme/widgets#40", "title": "Fix the login", "bytes": 10737418240, "memory": "10.0 GB", "since": "2026-11-21T08:12:00Z", "is": null, "marked": false }
  ]
}
```

### `priory.ask.applied`

The owner of an ask applied or refused an answer, dismiss or comment another machine sent.
Subject: `<runner>:<ask>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that owns the ask |
| `ask` | integer | The ask's id on that runner |
| `submission` | UUID string | The `submission` of the answer, dismiss or comment |
| `outcome` | `answered`, `dismissed`, `commented`, `uncommented` or `refused` | What became of it |
| `why` | string, optional | Why it was refused, as the local CLI would say it |

```json
{
  "runner": "desktop",
  "ask": 7,
  "submission": "0196f1c3-1b2c-7d4e-8f9a-0b1c2d3e4f5a",
  "outcome": "answered"
}
```

### `priory.task.acted`

One message per resume, revive, cancel, release, say or unsay of another runner's task, from
`priory ACT [DIR] RUNNER:KEY` or `POST /api/tasks/RUNNER:KEY/ACT`. Only that runner applies it, with the checks
of the same local action, and only while it holds the key and the task is at `generation`. It says
what became of it in `priory.task.applied`. Subject: `<runner>:<key>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner it is sent to |
| `key` | string | The task's key |
| `generation` | integer | The task's generation the person saw |
| `act` | `resume`, `revive`, `cancel`, `release`, `say` or `unsay` | The action. A build before `unsay` refuses it as malformed |
| `text` | string, optional | What `say` tells the task's agent |
| `say` | string, optional | The say `unsay` takes back, by its `id` in [`priory.task.held`](#priorytaskheld). A runner that takes the task over leaves the say out only when `generation` is that held's |
| `step` | string, optional | The step `revive` restarts at |
| `by` | string | `cli` or `serve` |
| `submission` | UUID string | The message's own `id`, which `priory.task.applied` names |

```json
{
  "runner": "desktop",
  "key": "github:acme/widgets#42",
  "generation": 1,
  "act": "say",
  "text": "Run the integration tests too.",
  "by": "serve",
  "submission": "0196f1c5-3d4e-7f60-8b1c-2d3e4f5a6b7c"
}
```

### `priory.task.applied`

A runner applied or refused an action that another machine sent to one of its tasks. Subject:
`<runner>:<key>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner the action was sent to |
| `key` | string | The task's key |
| `generation` | integer | The generation the action named |
| `submission` | UUID string | The `submission` of the action |
| `outcome` | `applied` or `refused` | What became of it |
| `why` | string, optional | Why it was refused: the key is held by another runner, the task moved to another generation, or the local action refused, as the local CLI would say it |

```json
{
  "runner": "desktop",
  "key": "github:acme/widgets#42",
  "generation": 1,
  "submission": "0196f1c5-3d4e-7f60-8b1c-2d3e4f5a6b7c",
  "outcome": "applied"
}
```

### `priory.report.posted`

A runner posts one of its tasks' [reports](../daemon/reports.md) each time the report's revision
moves: a write by its agent, a pick or a comment verb. Every other machine keeps the post with the
highest `revision` per runner and task, and lists it as `<runner>:<task>`. On a first tick after
the upgrade, a runner posts each report written in the last 30 days. See
[runners.md](../daemon/runners.md#every-runners-reports). Subject: the task's key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that holds the report |
| `task` | integer | The report's task, by its number on that runner |
| `key` | string | The task's key |
| `revision` | integer | The report's revision, raised by each write, pick and comment verb |
| `written` | integer | The revision its agent wrote last, which a pick on an open option may name |
| `put` | string | When its agent wrote it last |
| `report` | object, optional | The report as `priory report show --json` prints it on that runner, with each row's threads. Its `sections` are empty when `cut` is set. A report over 60 KB comes in parts instead |
| `cut` | integer, optional | The report's size in bytes, when it is over 512 KB: the post then carries no sections |
| `part` | integer, optional | For a report over 60 KB: this post's place among its parts, from 0 |
| `parts` | integer, optional | For a report over 60 KB: how many posts its revision takes. A machine shows the revision once it has them all, and the older revision until then |
| `body` | string, optional | For a report over 60 KB: this part of the report's JSON text. The parts, joined in order, are the report |

```json
{
  "runner": "desktop",
  "task": 41,
  "key": "schedule:bonjour",
  "revision": 3,
  "written": 1,
  "put": "2026-11-21T07:00:40.512Z",
  "report": {
    "date": "2026-11-21",
    "since": "2026-11-20T18:00:00+01:00",
    "greeting": "Good morning",
    "sections": [],
    "task": 41,
    "revision": 3
  }
}
```

### `priory.report.picked`

A person on another machine picked an option on a runner's report, with `priory report pick` or
`POST /api/reports/pick`. Only that runner applies it, with the checks of the local pick, and says
what became of it in `priory.report.applied`. Subject: `<runner>:<task>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that holds the report |
| `task` | integer | The report's task, by its number on that runner |
| `pick` | string | The pick's id |
| `option` | string | The option picked |
| `expected` | integer | The report's revision the person saw |
| `by` | string | `cli` or `serve` |
| `submission` | UUID string | The message's own `id`, which `priory.report.applied` names |

```json
{
  "runner": "desktop",
  "task": 41,
  "pick": "2026-11-21_errors_err-101",
  "option": "Take",
  "expected": 3,
  "by": "serve",
  "submission": "0196f1c7-5f60-7182-9d3e-4f5a6b7c8d9e"
}
```

### `priory.report.commented`

A person on another machine commented on a part of a runner's report, sent several comments on
it at once, or replied in, resolved or reopened one of its threads. Only that runner applies it, with the checks of the same local verb,
and says what became of it in `priory.report.applied`. Subject: `<runner>:<task>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that holds the report |
| `task` | integer | The report's task, by its number on that runner |
| `comment` | `comment`, `reply`, `resolve`, `reopen`, `anchor` or `several` | The verb. `anchor` is a comment on a part that is no row named by its id or key, which a runner on a release before anchors refuses. `several` carries `comments`, which a runner on a release before them refuses whole |
| `on` | string | The row's id or key for `comment`, the comment's number on that runner for the others, and empty for `anchor` and `several` |
| `anchor` | object, optional | With `anchor`: the part, as [`POST /api/reports/comment`](serve-writes.md#writes) takes it |
| `comments` | array, optional | With `several`: up to 20 comments, each a `text` and a `row` or an `anchor`, as [`POST /api/reports/comments`](serve-writes.md#writes) takes them. The runner stores all of them or none |
| `text` | string, optional | The text of a comment or a reply |
| `expected` | integer, optional | The report's revision the person saw, for `comment`, `anchor` and `several` |
| `by` | string | `cli` or `serve` |
| `submission` | UUID string | The message's own `id`, which `priory.report.applied` names |

```json
{
  "runner": "desktop",
  "task": 41,
  "comment": "comment",
  "on": "err-101",
  "text": "Check the release branch first",
  "expected": 4,
  "by": "cli",
  "submission": "0196f1c8-6071-7293-ae4f-5a6b7c8d9e0f"
}
```

### `priory.report.applied`

A runner applied or refused a pick or comment verb that another machine sent to one of its
reports. Subject: `<runner>:<task>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that holds the report |
| `task` | integer | The report's task the write named |
| `submission` | UUID string | The `submission` of the pick or comment verb |
| `outcome` | `applied` or `refused` | What became of it |
| `line` | string, optional | What the local verb prints, once applied |
| `why` | string, optional | Why it was refused, as the local verb says it |

```json
{
  "runner": "desktop",
  "task": 41,
  "submission": "0196f1c7-5f60-7182-9d3e-4f5a6b7c8d9e",
  "outcome": "applied",
  "line": "pick 2026-11-21_errors_err-101 is Take at revision 4"
}
```

### `priory.task.dropped`

A person dropped the requests of a key that no runner claimed, with `priory cancel [DIR] KEY`. Every
machine drops the ones it holds as `unaccepted`, or as `claiming` with a claim it has not published,
and refuses the message when it holds none. A claim on the log still wins. See
[runners.md](../daemon/runners.md#placing-tasks-with-filters). Subject: the key.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `key` | string | The key |
| `by` | string | `cli` |

```json
{ "key": "github:acme/widgets#42", "by": "cli" }
```

### `priory.autopilot.set`

A person turns autopilot on or off, in a factory of several runners. Each runner applies it in log
order. It is recorded as `refused` in a factory of one runner, and when `until` is more than 7 days
away, `level` is not `high` or `medium`, or `lanes` is missing. An empty `data` turns it off. An
`on` dated at or before the last `off` is recorded as `ignored`, as is a setting the runner skips
while its own is unread. Subject: `autopilot`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `until` | RFC 3339, absent to turn it off | When it ends by itself |
| `level` | string, absent to turn it off | The lowest confidence it acts on |
| `lanes` | array of strings, absent to turn it off | The lanes it covers; every lane when empty |

```json
{ "until": "2026-11-25T07:00:00Z", "level": "high", "lanes": [] }
```

### `priory.abbot.set`

A person retires or resumes an abbot with `priory abbot retire` or `resume`. Each runner applies
it in log order, and the last one wins. It is recorded as `refused` when `abbot` is missing or
empty, or `retired` is not a boolean. Subject: `abbot:<id>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `abbot` | string | The abbot's id |
| `retired` | boolean | `true` to retire it, `false` to resume it |
| `person` | string or null | Who ran the command |

```json
{ "abbot": "lookout", "retired": true, "person": null }
```

### `priory.abbot.status`

The runner that runs an abbot's wakes posts what the abbot's panel shows of them: when its state,
spend, workers or wakes change, at most once every 30 seconds, once as it starts, and again 5
minutes after its last post. A runner posts only for an abbot with a task on it. Every other
machine, runner or view-only, keeps the post with the highest `epoch`, then `version`, per runner
and abbot, and `/api/abbots/{id}` serves the one whose wakes are newest. It drops a post of the
wrong shape, or with a time more than 5 minutes ahead of its clock. The inbox keeps none. See
[runners.md](../daemon/runners.md#every-runners-abbots). Subject: `abbot:<id>`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that posts it |
| `abbot` | string | The abbot's id |
| `epoch` | integer | When, in Unix seconds, that runner's state file first posted this abbot. A newer epoch replaces any version |
| `version` | integer | Raised by each post of this abbot on that runner, within its epoch |
| `at` | string | When the runner read it |
| `state` | string | `paused`, `capped`, `awake`, `retired` or `asleep` |
| `state_since` | string or null | When its state started |
| `state_until` | string or null | When its state ends by itself |
| `breaker` | object or null | The breaker's ask that waits on a person, as `{ask, task}`, with `ask` as `<runner>:<ask>` and `task` as `<runner>:<key>` |
| `spend` | object | What its caps count, in dollars, as `/api/abbots/{id}` serves it |
| `workers` | array | Its workers, at most 20, each with `id` as `<runner>:<key>` |
| `wakes` | array | Its newest wakes, at most 10, each with `id` as `<runner>:<key>` and `report` as `<runner>:<number>`, the report the wake wrote, or `null`. A runner of an older release sends no `report`, and its wakes show no report card |

```json
{
  "runner": "desktop",
  "abbot": "lookout",
  "epoch": 1796112000,
  "version": 12,
  "at": "2026-12-20T09:14:30Z",
  "state": "awake",
  "state_since": "2026-12-20T09:12:04Z",
  "state_until": null,
  "breaker": null,
  "spend": {
    "today": 1.2,
    "day": 3.0,
    "hour": 0.4,
    "burn": 1.0,
    "rate": null,
    "workers": 1,
    "unpriced": false
  },
  "workers": [
    {
      "id": "desktop:cli:rollback-api",
      "key": "cli:rollback-api",
      "title": "Roll back the API deploy",
      "workflow": "implement",
      "state": "running",
      "since": "2026-12-20T09:14:00Z",
      "cost": 0.62
    }
  ],
  "wakes": [
    {
      "id": "desktop:slack:alerts-981",
      "key": "slack:alerts-981",
      "at": "2026-12-20T09:12:04Z",
      "state": "running",
      "trigger": "alerts",
      "source": "slack",
      "what": "API 5xx rate over 2%",
      "verdict": "act",
      "cost": 0.21
    }
  ]
}
```

## Run grants

A runner publishes a grant once a cloud run's session starts with `[cloud] gateway = true`, and
revokes it once the run ends. `priory gateway grant` and `priory gateway revoke` publish them by
hand. The gateway reads them all as the consumer `priory.gateway`. See
[cloud.md](../daemon/cloud.md#through-the-gateway) and [the diocese
design](../design/diocese.md#sign-in-and-tokens).

### `priory.run.granted`

A runner made a run grant. A cloud run's grant binds its session, which signs in at the gateway with
the cloud key. A grant made by hand has a token, which never reaches the log. Subject: the grant's
id.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `grant` | UUID string | The grant's id |
| `hash` | string, absent on a cloud run's grant | The token's SHA-256, in lowercase hex, on a grant made by hand |
| `session` | string, absent on a grant made by hand | The cloud session the grant binds, `session_<id>`. The session sends its id as `X-Priory-Session: cse_<id>` |
| `seconds` | integer | How long the grant lasts, in seconds from when the log took this message |
| `task` | string or null | The key of the task whose cloud run the grant signs in; null on a grant made by hand |
| `run` | integer or null | The cloud run's id on its runner; null on a grant made by hand |
| `runner` | string or null | The runner that made the grant and applies its calls; null on a grant made by hand or with no runner files |

```json
{
  "grant": "0196c0a2-7f3e-7b41-9a5d-2e6f8c1b4d6f",
  "session": "session_01V4gkH9mqpEsjU8W2rLZcQm",
  "seconds": 7200,
  "task": "github:owner/repo#42",
  "run": 12,
  "runner": "desktop"
}
```

### `priory.run.revoked`

A run grant stops working: the gateway refuses its session or token from its next read of the log
on. Subject: the grant's id.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `grant` | string | The grant's id |

```json
{ "grant": "0196c0a2-7f3e-7b41-9a5d-2e6f8c1b4d6f" }
```

### `priory.run.called`

The gateway hands a cloud session's `ask`, `wait` or `result` to the runner its grant names.
Subject: the call's id.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `call` | UUID string | The call's id. The same arguments, sent again before a reply reached the session, make the same call |
| `grant` | string | The grant the session signed in with |
| `run` | integer | The cloud run the grant names |
| `runner` | string or null | The runner the grant names; null on a factory with no runner files |
| `tool` | string | `ask`, `wait` or `result` |
| `arguments` | object | The tool's arguments, as the session sent them |

```json
{
  "call": "0196c0a4-2b1c-7d3e-9f40-6a7b8c9d0e1e",
  "grant": "0196c0a2-7f3e-7b41-9a5d-2e6f8c1b4d6f",
  "run": 12,
  "runner": "desktop",
  "tool": "ask",
  "arguments": {
    "question": "Ship the widget?",
    "options": ["yes", "no"],
    "recommendation": "yes",
    "tradeoff": "It adds a box."
  }
}
```

### `priory.run.replied`

The runner applied a call once, and replies with the tool's text. Subject: the call's id.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `call` | string | The call's id |
| `grant` | string | The grant the call came with |
| `text` | string | What the tool said |
| `error` | boolean | Whether the tool refused the call |

```json
{
  "call": "0196c0a4-2b1c-7d3e-9f40-6a7b8c9d0e1e",
  "grant": "0196c0a2-7f3e-7b41-9a5d-2e6f8c1b4d6f",
  "text": "ask 7 stored: end your turn now; Priory wakes you with its answer",
  "error": false
}
```

## Memories

Every daemon publishes `priory.memory.written` when an agent calls `remember` or `forget`, in a
factory of one runner too. `priory memories accept` and `priory memories drop` publish the other
two. Every runner reads them all in log order. See
[skills.md](../daemon/skills.md#memories-agents-write) and [memories.md](memories.md#candidates).
Subject: the memory's name.

### `priory.memory.written`

One candidate: an agent saves a memory with `remember`, or removes one with `forget`. The message's
`id` is the candidate's id. Its own task's later runs get it at once, and other tasks' runs only
once a person accepts it. A later write of the same name is a new candidate. A runner records a
message that breaks the rules of `remember` as `refused`, and no run gets it.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `name` | string | The memory's name, in lowercase letters, digits and hyphens |
| `description` | string, optional | When an agent should read the memory. Absent for a forget |
| `text` | string, optional | The fact. Absent for a forget |
| `forget` | boolean, optional | True for a forget: the candidate removes the memory of its name |
| `task` | string | The key of the task whose run wrote it |
| `runner` | string or null | The runner that wrote it, or null in a factory of one runner |
| `step` | string, optional | A lesson's approval step, as `<workflow>/<step>`. Present only on a lesson, which the daemon proposes when a person rejects an approval with a note (see [memories.md](memories.md#lessons)). A runner records a `step` that is not `<workflow>/<step>` on one line as `refused` |

```json
{
  "name": "release-day",
  "description": "When releases go out. Read it before you plan or merge a change near a release.",
  "text": "Releases go out on Tuesdays. Merge nothing risky on a Monday afternoon.",
  "task": "github:acme/widgets#42",
  "runner": "desktop"
}
```

### `priory.memory.accepted`

A person accepts a candidate. Every runner gives it to every task's later runs. Between two accepted
candidates of one name, the later accept in log order wins. A runner records an accept of a
candidate it never read, or one already accepted or dropped, as `refused`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `candidate` | UUID string | The `id` of the `priory.memory.written` message |

```json
{ "candidate": "0196f1d0-4a5b-7c6d-8e9f-0a1b2c3d4e5f" }
```

### `priory.memory.dropped`

A person drops a candidate. No run gets it, not even its own task's. With `retire: true`, a person
retires a candidate they accepted before. A runner records a drop of a candidate it never read, a
drop without `retire` of one already accepted, or a drop of one already dropped, as `refused`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `candidate` | UUID string | The `id` of the `priory.memory.written` message |
| `retire` | boolean, absent unless true | The candidate was accepted, and this retires it |

```json
{ "candidate": "0196f1d0-9a8b-7c6d-8e9f-0a1b2c3d4e5f" }
```

## Journals

Every daemon publishes `priory.journal.appended` and `priory.journal.put` when a run calls
`journal_append`, `journal_put` or `note`, in a factory of one runner too. `priory journal import`
publishes them with a `person` and no `task`, and `priory journal prune` publishes
`priory.journal.pruned`. A daemon publishes `priory.journal.counted` when an abbot's wake saw an
alert its journal holds. Subject: the journal.

Every runner reads them in log order into its tables of the trigger's journal. A runner records as
`refused` a write with no trigger or body, one over its size limit, one that would take its
trigger's journal past 8 MB, one whose `keep` is no count or duration, or one whose `task` no
earlier `factory.task.requested` of its `trigger` names. Each check reads only the message and the
log before it, so every runner applies the same messages. A write with a `journal` other than its
`trigger` applies only when that request carried the label `abbot=<id>` and the journal is
`abbot-<id>`. A daemon that recorded journal messages
before it could read them applies them, in log order, when it upgrades.

Each runner deletes the entries past their trigger's [`keep`](triggers.md#journal), as the trigger's
last applied journal message carried it, or `90d` before one does. A count keeps the newest entries
in log order. A duration compares each entry's time with the journal clock, which each applied
journal message moves to its `time`, by at most one day, and never back. The first one sets it to
its `time`, at most one day after the latest `factory.task.requested` before it in the log. Before
any request, the clock stays unset and a duration deletes nothing. See
[tools.md](tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger).

The two writes carry these:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `trigger` | string | The trigger that requested the task whose run wrote it |
| `journal` | string, optional | The journal that holds it, `abbot-<id>` for an abbot's wake; the trigger's own when absent |
| `body` | any JSON value | A JSON value, or a string of Markdown |
| `task` | string, absent from an import | The key of the task whose run wrote it |
| `person` | string, absent from a run's write | The person who wrote it with `priory journal import` |
| `runner` | string or null | The runner that wrote it, or null in a factory of one runner or an import |
| `keep` | integer or duration string, optional | The trigger's `keep` in the writer's factory, which every runner then prunes by |

### `priory.journal.appended`

One entry of a trigger's journal. The message's `id` is the entry's id. A runner refuses a body over
16 KB as JSON, or a `kind` that is not one line of at most 200 bytes.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `kind` | string | What the entry is, such as `run`, `note` or `handover` |
| `about` | object, optional | On a person's `heard` message to an abbot: the report it is about, as `task`, its number on `runner`, `runner` (null for a machine with no runner name), `series` and `date`. See [abbots.md](abbots.md#messages) |

```json
{
  "trigger": "daily-report",
  "kind": "run",
  "body": { "date": "2026-11-26", "items": 14 },
  "task": "schedule:daily-report@2026-11-26T07:00:00Z",
  "runner": "desktop",
  "keep": "90d"
}
```

### `priory.journal.put`

One document of a trigger's journal, which replaces the document of its name. Between two puts of
one name, the later in log order wins. A runner refuses a body over 256 KB as JSON, or a `name` that
is not one line of at most 200 bytes.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `name` | string | The document's name |
| `covers` | integer, optional | For the `digest` of an abbot's journal: the log position of the newest entry its writer had read, or -1 for none. A wake reads the entries after it. Absent, the digest covers every entry before its own position |

```json
{
  "trigger": "daily-report",
  "name": "history",
  "body": { "runs": ["2026-11-25", "2026-11-26"] },
  "task": "schedule:daily-report@2026-11-26T07:00:00Z",
  "runner": "desktop",
  "keep": "90d"
}
```

### `priory.journal.pruned`

A person applies a trigger's `keep` at once. Every runner applies it in log order: the trigger's
journal keeps by its `keep` from then on, and loses the entries written before `before`. A runner
records as `refused` one with no `trigger` or `person`, a `before` that is no RFC 3339 time, or a
`keep` that is no count or duration.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `trigger` | string | The trigger whose journal it prunes |
| `before` | date-time string, absent for a count | Entries written before this time go |
| `person` | string | The person who ran `priory journal prune` |
| `keep` | integer or duration string, optional | The trigger's `keep` in the person's factory |

```json
{ "trigger": "daily-report", "before": "2026-08-28T09:00:00Z", "person": "a-person", "keep": "90d" }
```

### `priory.journal.counted`

An abbot's wake saw again an alert whose `triage` entry its journal holds since the digest, so it
started no triage. Every runner adds one to that entry's `count`, when a `factory.task.requested`
of `trigger` names `task` with the label of the journal's abbot, and the entry is in the journal.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `trigger` | string | The trigger that requested the wake |
| `journal` | string | The abbot's journal, `abbot-<id>` |
| `task` | string | The wake's task key |
| `entry` | string | The id of the entry whose count goes up |

```json
{
  "trigger": "alerts-slack",
  "journal": "abbot-lookout",
  "task": "slack:C0123:1766130000.000100",
  "entry": "0193f1c2-7a4e-7cc1-9b1e-2f6d1c0a9e11"
}
```

## Runbooks

`priory runbook` publishes these when a person writes a runbook: a batch's, or one that belongs to
no batch. They carry its operational steps, the gates between steps, notes, and the order of its
steps, and open and close a runbook that belongs to no batch. Every runner and view-only machine
applies them in log order, whether or not it holds the batch. A runner records one as `refused` when
it is malformed, names a runner with no file in `runners/`, names a step, gate or note that does not
exist, or adds a gate that closes a loop. A write to a runbook that belongs to no batch is `refused`
too unless that runbook is open. `GET /api/runbooks` and `priory runbook show` read the result (see
[serve.md](serve.md#runbooks) and [cli.md](cli.md#priory-runbook)). Subject: the runbook's key.

A release before state schema 222 records `opened` and `closed` as `ignored`, and refuses every other
write to a runbook that belongs to no batch. A release with that schema keeps a mark: the inbox seq
of the last runbook message it applied, and the fold version of the release that last started. On
each start, a runbook with a message above the mark is rebuilt, whatever that message's outcome:
its rows are deleted, then every message of it is applied again in log order, in one transaction
with the mark. An older release may have applied a message and left out a part it does not know,
such as a step's pull request. A message that was once `noted` applies though its runner's file is
gone since. After an upgrade to a higher fold version, every message counts, since the older
release moved the mark past the ones it folded. So the writes a rolled-back release refused or
applied in part apply in full on the next upgrade, in their place in the log. A release before
schema 223 refuses a `pull_request` step, as a step write or among an `opened`'s steps. A release
with that schema has a higher fold version, so its first start rebuilds each runbook with a
message in the inbox.
A release before schema 224 opens a runbook without recording the runner of its first `opened`,
which names its holder. A release with that schema has fold version 3, so its first start rebuilds
each runbook and records it. Fold version 4 reads an order's one-step move and a `done`'s `undo`.
An older release applies the order's `steps` and marks an undone step done, and the first start of
a release with fold version 4 rebuilds each runbook the same way.

A stack step is never stored. Its id is its bottom entry's id, such as `e1`, so a gate or an order
can name it. Every message carries these fields, with exactly one of `batch` and `runbook`:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `batch` | string, or absent with `runbook` | The batch's key, such as `batch:2026-11-21-1` |
| `runbook` | string, or absent with `batch` | The key of a runbook that belongs to no batch: `runbook:` and a slug of lowercase letters, digits and hyphens that starts with a letter, at most 64 bytes, such as `runbook:invoice-review` |
| `by` | string | The person who wrote it |
| `runner` | string or null | The runner that published it; null from a view-only machine or in a factory of one runner |

### `priory.runbook.step`

A person adds, edits or removes an operational step. Each runner and view-only machine does the
following in log order:

- An add carries no `step`. Its id is `s` and the last 6 hex digits of the message's id, such as
  `s3f9a1c`. Every machine reads the same id from the same message. An add whose id already exists is
  `refused` and changes nothing.
- An edit names `step` and carries no `after`. It replaces the kind, title, environment and command,
  and keeps the step's place and when it was done. An edit of a step that does not exist is `refused`.
- A removal names `step` with `remove` true. It removes the step and its gates.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `step` | string, absent from an add | The step's id, such as `s3f9a1c`, or `s3f9a1c-2` for a step an [`opened`](#prioryrunbookopened) brought: up to 64 visible characters |
| `kind` | string, absent from a removal | `command`, `apply`, `migration`, `flag`, `deploy`, `watch` or `pull_request` |
| `title` | string, absent from a removal | The title, at most 200 bytes. Optional on a `pull_request` step, which then shows its pull request's title |
| `pull_request` | string, `pull_request` steps only | The pull request it names: `github:`, `owner/name`, `#` and its number, such as `github:acme/shop#301`. Its status comes from the inbox's events (see [serve.md](serve.md#runbook-steps)) |
| `environment` | string or null, optional | Where it runs, such as `prod`, `infra` or `logs`, at most 32 bytes |
| `command` | string or null, optional | The command a person or agent runs, at most 4,000 bytes. Untrusted text |
| `after` | string or null, add only | The step it goes after, or null for first. Absent puts it last. A step id no runbook holds puts it last |
| `remove` | boolean, optional | True removes the step |

```json
{
  "batch": "batch:2026-11-21-1",
  "kind": "apply",
  "title": "Apply the quota table",
  "environment": "infra",
  "command": "terraform apply",
  "after": "e1",
  "by": "ana",
  "runner": "desktop"
}
```

### `priory.runbook.gate`

A person makes one step wait on another, or removes that gate. A gate holds the waiting step's start
or its merge until the step it waits on is done or merged. It never blocks an agent yet: the runbook
only shows it.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `step` | string | The step that waits |
| `after` | string | The step it waits on. Each operational step it names must exist, or the gate is `refused`. On a runbook that belongs to no batch, both steps must exist |
| `moment` | string, absent from a removal | `start` or `merge` |
| `remove` | boolean, optional | True removes the gate |

```json
{ "batch": "batch:2026-11-21-1", "step": "e2", "after": "s3f9a1c", "moment": "merge", "by": "ana", "runner": "desktop" }
```

### `priory.runbook.done`

A person marks an operational step done, or with `undo` unmarks it. The message's `time` is when.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `step` | string | The operational step's id |
| `version` | string or null, optional | The version a deploy shipped, at most 64 bytes. An undo takes none |
| `undo` | boolean, optional | True clears who marked the step done, when and its version, so it is to do again |

```json
{ "batch": "batch:2026-11-21-1", "step": "s3f9a1c", "version": null, "by": "ana", "runner": null }
```

### `priory.runbook.note`

A person writes a note under the steps, or removes one. A new note carries no `note`: its id is `n`
and the last 6 hex digits of the message's id, such as `n7c20e4`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `note` | string, absent from a new note | The note's id |
| `text` | string, absent from a removal | The note, at most 4,000 bytes |
| `remove` | boolean, optional | True removes note `note` |

```json
{ "batch": "batch:2026-11-21-1", "text": "Apply the table in the morning, before the traffic peak.", "by": "ana", "runner": "desktop" }
```

### `priory.runbook.order`

A person moves a step. With `step`, each machine places that one step in the order it holds when it
folds the message, so two people who move different steps at once both keep their move. From
`steps` it takes only a stack step the order it holds lacks, after the step the publisher saw
before it. An operational step it lacks was removed, so a move of it or next to it is `refused`.
Without `step`, the list replaces the runbook's order. A stack step the list leaves out keeps its
place among the stack steps it names, and an operational step it leaves out goes last. A release
before fold version 4 reads only `steps`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `steps` | array of strings | Every step's id in order, at most 500, each once, as the publisher saw it with the move made |
| `step` | string, optional | The one step moved. It needs one of `top`, `before` or `after`. A moved step or anchor that is neither in the order held nor a stack step of `steps` makes it `refused` |
| `top` | boolean, optional | True moves `step` first |
| `before` | string, optional | The step that `step` moves before |
| `after` | string, optional | The step that `step` moves after |

```json
{ "batch": "batch:2026-11-21-1", "steps": ["e1", "s3f9a1c", "e2"], "step": "s3f9a1c", "after": "e1", "by": "ana", "runner": "desktop" }
```

### `priory.runbook.opened`

A person, or an agent with the [`runbook` tool](tools.md#runbooktitle-key-issue-repo-lines-close-reason), opens a runbook that belongs to no batch, with its first steps. It carries `runbook`, never
`batch`: an `opened` with `batch` is `refused`. A first step's id is `s`, the last 6 hex digits of the
message's id, `-` and its 1-based place, such as `s3f9a1c-2`. Without `known`, it opens a new
runbook, and on a key that exists it is `refused`. With `known` true, on a key that is open it
changes the title only, and on a key that is closed it reopens the runbook with the steps it had and
changes the title. Both ignore `steps`, and on a key that does not exist it is `refused`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `title` | string | The title, at most 200 bytes |
| `known` | boolean, optional | True retitles or reopens a runbook that exists. Absent or false opens a new one |
| `issue` | string or null, optional | The issue it works on, such as `linear:ENG-412` or `github:acme/shop#90`, at most 200 bytes |
| `task` | string or null, optional | The key of the agent's task that opened it, at most 200 bytes |
| `steps` | array, optional | At most 500 first steps in order, each with the `kind`, `title`, `environment`, `command` and `pull_request` of a [step](#prioryrunbookstep) add |
| `runbook` | string | The runbook's key |
| `by` | string | The person who opened it. From the `runbook` tool, the person whose request created the task, or the task's key. The first steps are signed with `task` when it is set |
| `runner` | string or null | The runner that published it; null from a view-only machine or in a factory of one runner. The first `opened` of a key names the runbook's holder (see [watches.md](../intake/watches.md#what-it-watches)) |

```json
{
  "runbook": "runbook:invoice-review",
  "title": "Review the invoice API",
  "issue": "linear:ENG-412",
  "steps": [{ "kind": "command", "title": "Run the backfill", "command": "make backfill" }],
  "by": "ana",
  "runner": null
}
```

### `priory.runbook.closed`

A person, or an agent with the [`runbook` tool](tools.md#runbooktitle-key-issue-repo-lines-close-reason), closes a runbook that belongs to no batch. A closed runbook leaves `GET /api/runbooks`, and
any write to it but an `opened` is `refused`. A `closed` of a runbook that is not open is `refused`.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `reason` | string or null, optional | Why it closed, at most 4,000 bytes |
| `runbook` | string | The runbook's key |
| `by` | string | The person who closed it, or from the `runbook` tool the task's key |
| `runner` | string or null | The runner that published it; null from a view-only machine or in a factory of one runner |

```json
{ "runbook": "runbook:invoice-review", "reason": "all reviewed", "by": "ana", "runner": null }
```

## Counts

The holder of a standalone runbook publishes one of these after each run of its count, the script
that the factory's [`counts/<slug>.toml`](counts.md) names. `priory count run` runs it (see
[counts.md](../daemon/counts.md)). Every runner and view-only machine records one as `noted`, or as
`refused` when it is malformed, names a runner with no file in `runners/`, names a runbook the
factory has no count file for, or carries a count that does not add up. No message names a script.
`GET /api/runbooks` reads the newest noted ones (see [serve.md](serve.md#runbook-count)). Subject:
the runbook's key. A release before this one records them as `ignored`, so after an upgrade the page
shows a count from the next run.

Every message carries these fields:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runbook` | string | The runbook's key, such as `runbook:framework-move` |
| `started` | RFC 3339 | When the run started, which is the count's time. Priory records it, never the script |
| `runner` | string or null | The runner that published it; null in a factory of one runner |

### `priory.count.taken`

A count that added up, whose numbers, pull requests or names changed since the last one taken.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `commit` | string | The default branch's commit the script read, 40 hex digits |
| `branch` | string | The default branch's name, such as `main` |
| `repo` | string | The repository the count file names, `owner/name`, which each pull request in `count` belongs to |
| `unit` | string | The unit's singular, from the count file |
| `units` | string | The unit's plural, from the count file |
| `count` | object | What the script printed, as [counts.md](counts.md#the-scripts-output) gives it, each pull request as `github:owner/name#N` |

```json
{
  "runbook": "runbook:framework-move",
  "started": "2027-01-21T14:05:00Z",
  "commit": "3f2a1c9e8d7b6a5f4e3d2c1b0a9f8e7d6c5b4a39",
  "branch": "main",
  "repo": "acme/api",
  "unit": "operation",
  "units": "operations",
  "count": {
    "version": 1,
    "total": 40,
    "groups": [
      { "key": "billing", "title": "Billing", "issue": "linear:ENG-412", "total": 40, "merged": 22,
        "in_pull_request": 12, "left": 6, "set_aside": [],
        "pull_requests": [{ "pull_request": "github:acme/api#531", "count": 12 }] }
    ]
  },
  "runner": null
}
```

### `priory.count.same`

A count that added up and changed nothing since the last one taken. It moves the count's time and
commit on.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `commit` | string | The default branch's commit the script read |
| `branch` | string | The default branch's name |

```json
{ "runbook": "runbook:framework-move", "started": "2027-01-21T14:20:00Z", "commit": "3f2a1c9e8d7b6a5f4e3d2c1b0a9f8e7d6c5b4a39", "branch": "main", "runner": null }
```

### `priory.count.failed`

A run that failed: its checkout failed, the script exited with another code than 0, ran past its
timeout or printed over 64 KiB, or it printed a count that does not add up. The page then says so
over the last numbers, which it never shows as current. The script's stderr stays on the holder.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `commit` | string or null | The commit the script read; null when the checkout failed |
| `branch` | string or null | The default branch's name; null when the checkout failed |
| `reason` | string | Why, in one or two sentences, at most 500 bytes, such as `It timed out after 120 s.` or `It does not add up: Billing's parts make 41, and its total is 40.` |

```json
{ "runbook": "runbook:framework-move", "started": "2027-01-21T16:05:00Z", "commit": "3f2a1c9e8d7b6a5f4e3d2c1b0a9f8e7d6c5b4a39", "branch": "main", "reason": "It timed out after 120 s.", "runner": null }
```
