# GitHub polling

This page explains how the intake polls a GitHub repository: its streams, the baseline of a first
poll, the API cost, and how a restart resumes. The events themselves are in
[github-issues.md](github-issues.md) and [pull-requests.md](pull-requests.md).

## What it watches

A repository is polled when a trigger names it, whatever the trigger's source, or when one of these
names a pull request or branch in it (see [watches.md](watches.md)):

- an open wait or `--merge` hold;
- a subscription of a task that has not failed or been dropped, done tasks included, so feedback
  after done reaches it. `open-pr` and the branch claim subscribe too (see
  [routing.md](../daemon/routing.md#resources-what-a-task-owns));
- the branch of an active task, or of a task done in the last 10 minutes whose branch no event
  named yet, so the intake sees a pull request its worker opened with `gh pr create`;
- a `pull_request` step of an open standalone runbook, on its holder's list, until 7 days after
  the pull request merged or closed (see [watches.md](watches.md#what-it-watches)).

A closed or merged pull request ends its subscriptions. Its repository stays polled while a task
whose subscription the close ended is active, or done for less than 8 days, so feedback after a
merge still reaches that task (see [routing.md](../daemon/routing.md#feedback-on-a-merged-or-closed-pull-request)).
Feedback reopens the task only when written less than 7 days after it was done. The extra day lets a
poll that runs after day 7 still read feedback written just before it.
After that, the repository stops being polled once nothing else names it, and only a webhook
delivers that feedback. An active task's branch still names it until the task is done.

A comment among the newest 100 that names a pull request no other query reads makes the poll read
that pull request too. The poll skips a comment written 7 days or more before the poll, or one
whose author lacks write access to the repository, since neither reaches a task. It decides write
access as for every comment (see [routing.md](../daemon/routing.md)), so a member whose membership
is private still counts. Feedback
on a pull request that closed before the poll, written 7 days or more before it, publishes nothing.

A polled repository has four streams, each named after a type:

| Stream | Reads | Holds | Position |
| ------ | ----- | ----- | -------- |
| `github.issues.labeled` | `issues/events`, newest first; REST: `issues/comments`, newest 100 | issue and pull request `labeled` and `closed`, issue comments | issue event id |
| `github.issues.opened` | `issues`, newest first by creation | issue and pull request `opened` | number |
| `github.pull_request_review.submitted` | GraphQL: every open pull request, and every pull request a new event above names; REST: `pulls/comments`, newest 100 | reviews, comments and review thread comments | review id |
| `github.check_run.completed` | the same query | check runs on each pull request's head commit, and their snapshots | check run id |

## Baseline

The first poll of a stream is a baseline. It reads GitHub's first page: up to 100 recent issue
events, up to 100 recent issues, or every open pull request's reviews and checks. Then:

1. It publishes each event with `baseline: true`.
2. It requests no task, except for a `backfill = true` trigger, which gets one for each event it
   matches.
3. It publishes one `factory.intake.baseline` message for the stream, even when the page held no
   event. Consumers can ignore it.

```json
{
  "id": "40b37648-1c78-5b20-afb0-fd16d84af39e",
  "type": "factory.intake.baseline",
  "subject": "cli/cli github.issues.labeled",
  "time": "2026-11-17T16:58:50.369119964Z",
  "data": { "repo": "cli/cli", "stream": "github.issues.labeled", "position": 36430795541 },
  "links": []
}
```

`position` is the highest position on that page, or 0 when it is empty. Its fields are in
[events.md](../reference/events.md#factoryintakebaseline).

Until that message is on the output, the stream stays in its baseline. A crash in the baseline makes
the next start read the first page again as a baseline. The review stream's message also waits while a
review's thread comments are [unread](pull-requests.md#events), so an old review never starts a task.

## Keys and ids

| Message | Id name |
| ------- | ------- |
| `factory.intake.baseline` | `factory.intake.baseline:{repo}:{stream}` at the baseline, `factory.intake.baseline:{repo}:{stream}:{position}` after a later move |

The events' ids are on their own pages.

## Calls and cost

| Poll | Calls |
| ---- | ----- |
| A repository with N open pull requests and nothing new | 5 `gh` calls: 4 REST requests (`issues/events`, `issues`, `pulls/comments` and `issues/comments`, one page each) and 1 GraphQL query |
| N over 25 | 1 GraphQL request per page: ceil(N/25), or ceil(N/size) at a [smaller size](#page-size) |
| New pull request events | 1 more GraphQL query per 25 pull requests they name, or per the smaller size |
| A task's or an open runbook's pull request merged in the last 7 days | 1 more REST request per merge commit whose checks have not all completed ([why](pull-requests.md#check-runs-at-a-merge)), and another when it has a GitHub Actions check ([why](pull-requests.md#superseded-runs)) |
| A runbook pull request that is not open, once while the intake runs | 2 REST requests when it closed, 1 when GitHub does not know it ([why](#runbook-pull-requests)) |
| An unread report of a red merge | the requests of [the recovery](pull-requests.md#when-the-base-branch-recovers) |
| A token that may not read Actions | each GraphQL query above twice ([why](pull-requests.md#superseded-runs)) |
| A review by `gh`'s login that is `COMMENTED` with an empty body | 1 more REST request for its thread comments, at most 20 per poll, newest first within equal failed tries, and none for a review already on `factory.intake` ([why](pull-requests.md#events)) |
| Over 100 new events in a stream since the last poll | 1 more REST page per 100 |

A subscription, a task branch or a runbook's pull request adds no call for a repository a trigger
already names. For one no trigger names, it adds that repository's 5 `gh` calls per poll, however
many subscriptions, branches and runbook steps name it. A runbook of 19 pull requests in such a
repository adds those 5, since its 19 fit in one GraphQL page.

At one poll a minute, that is 240 REST requests and at least 60 GraphQL requests an hour per
repository, each against GitHub's 5,000 an hour. A [very large repository](#page-size) can spend the GraphQL limit.

One GraphQL request reads 25 pull requests. Each brings its last 50 reviews, its last 50 comments
and the first 100 check runs of its head commit, so a request returns at most 5,050 nodes. At 100
pull requests a request, it returned up to 20,200, and GitHub answered a busy repository's query
with a 504. Review thread comments come from REST because the query would
pay for every thread of every open pull request: about 20 more points per poll at 20 threads each.

### Page size

A large repository can fail at 25: GitHub answers 502 or 504, times out or cuts the answer short. The
intake then asks for the same page again with half as many pull requests, down to 3: 25, 12, 6, 3. Only
at 3 does it wait and retry as [Failures](#failures) says. A page that fails there fails the repository's
poll, which publishes nothing.

The repository keeps the size that answered, in memory. After 20 more pages that answer, it tries a larger
one: from 3, that is 7, 15, then 25. A larger page that fails shrinks again and waits for 20 more, so the
tries add at most 1 request in 20 at 3 a page. A restart or an `--once` run starts at 25. The query for pull
requests by number starts at the kept size too, but when it fails, it shrinks only for the rest of that query.

A step down costs at most 3 failed requests, then 2 retries at 3. A page at 3 asks for at most 606 nodes and
one at 25 for 5,050, but each request costs 1 point of the GraphQL rate limit at either size. So at 3 a page,
N open pull requests cost about ceil(N/3) points a poll, up to 8.3 times as many as at 25.

On a very large repository, the rate limit is the bound. With 3,000 open pull requests, one page at 25 and
the rest at 3 are 993 requests a poll, so about 5 polls spend the 5,000 points of an hour. Even at 25 a page,
120 requests a poll spend them in 41 polls. Poll such a repository less often. An outage of GitHub shrinks
the page too when a smaller one happens to answer.

Each `gh api` call runs in its own process group. Past `command_timeout` in `factory.toml`, 5
minutes by default, the call is killed and the poll fails with `timed out after <n>s`.

## Deployments

An open [deploy hold](../daemon/runs.md#waiting-for-a-deploy) adds a watch
`github:<owner/name>@deploy:<environment>:<sha>` to its runner's list once its commit is known (see
[watches.md](watches.md)). A deploy watch polls only that environment's deployments, never the
repository's four streams. Each environment is read once a poll, however many holds and runners
wait on it:

1. The newest 10 deployments of the environment, with the `ETag` of the last answer as
   `If-None-Match`. GitHub answers 304 while nothing changed, and a 304 costs nothing of the rate
   limit. A new status changes a deployment's `updated_at`, so it changes the list.
2. The statuses of each deployment whose `updated_at` moved, newest first. A deployment that is
   still queued, pending, waiting for approval or in progress publishes nothing yet, and is read
   again only once its `updated_at` moves.
3. A compare of each watched commit with each deployed commit of a successful or inactive
   deployment, once while the intake runs, since a commit's history never changes. A 404 or 422
   means GitHub does not know the watched commit.

It publishes [`github.deployment.status`](../reference/events.md#githubdeploymentstatus) once per
environment, deployment, state and status time. It publishes the newest success first, ordered by
success time as the daemon orders them, so an older success that holds the commit never comes before
the newer one that rolled it back. Each spelling of an environment is
its own watch with its own events, since GitHub ignores the case of the name.
[`github.deployment.live`](../reference/events.md#githubdeploymentlive) says a commit is live at the
first good read of its watch, and again when the commit is watched anew.
[`github.deployment.read`](../reference/events.md#githubdeploymentread) comes on the first good read
of an environment, on the first after it was unreadable, and when the watched commits GitHub does
not know change, after the statuses of that read. A commit leaves that list once a compare of it
succeeds, and a commit that one compare found never joins it, since a 404 may mean that the
deployed commit is gone. A list that is empty asks whether the environment exists: once while
the intake runs, and again an hour after GitHub said it does not.
A 401, 403 or 404, or no such environment, publishes
[`github.deployment.unreadable`](../reference/events.md#githubdeploymentunreadable) when the
environment turns unreadable, then once a UTC day while it stays so, and again when its cause
changes. It fails nothing else. Its `cause` comes from GitHub's answer: `token` for a 401,
`permission` for a 403, with the permission the refused call needs, `repository` for a 404, and
`environment` when the environment does not exist. The `read` event, and the `unreadable` event of
the `environment` cause, list the repository's environments: one page of
`repos/<owner>/<name>/environments`, 100 names at most, read at most once an hour per repository.
A refused list leaves them out and fails nothing. At a
start, the intake reads back the newest `read` or `unreadable` event of each environment, 7 days at
most. A restart, or a run with `--once`, during an outage continues it and publishes nothing new
that day. A rate limit, primary or secondary, and any other failure fail the
poll's GitHub health, and the next poll tries again.

| Read | Requests |
| ---- | -------- |
| A watched environment where nothing changed | 1 list request a poll, answered 304: 60 an hour at one poll a minute, none of them counted |
| The first read, as after a start | 1 list request, up to 10 status requests and up to 10 compares per watched commit |
| A new deployment or status | 1 status request for each deployment it changed, and 1 compare per watched commit when it succeeded |
| An empty list | 1 environment request, once while the intake runs |
| A deployment that waits for approval | 1 status request, then none until its `updated_at` moves |

The `ETag`, the states and the compares live in memory, so a restart, or each `--once` run, reads
the first time again. herdr-bus drops the events it already holds.

## Tokens

A fine-grained GitHub token or a GitHub App installation token covers one resource owner.
`[intake] github_tokens` in `factory.toml` names the environment variable that holds each owner's
token ([factory.md](../reference/factory.md#intake)). Each `gh` call reads one repository, so one
owner: the intake finds it in the `repos/<owner>/<name>` path or the GraphQL `owner` field. It sets
`GH_TOKEN` from that owner's variable on that call alone. The token is the same for a trigger's
repository and for a repository that only a runner's wait, hold, subscription or task branch names.
The review-request search reads no repository, so it runs with its trigger's token instead (see
[review-requests.md](review-requests.md#token)). A repository whose owner is not listed, but that a
review request trigger's `repos` lists, uses that trigger's entry: the first trigger by name when
several list it. A trigger's reviews query keeps its own search's token over that entry, since that
search found the pull request. Other calls that read no repository, and the other repositories of owners not
listed, use the intake's own `GH_TOKEN`.

An intake can have no token of its own: no `GH_TOKEN`, no `GITHUB_TOKEN` and no stored `gh` login.
It checks this once, at the first call that would borrow, by asking `gh auth token`. Such an intake still
reads the public repository of an owner it does not list, such as the one a `--merge` hold names in
another person's repository. GitHub lets any installation token read a public repository, so the
call borrows the token of the first listed owner by name. No setting names it. The borrowed token:

- reads only: a GET request, or a GraphQL query with no mutation;
- goes only to github.com: with `GH_HOST` set to any other host, nothing is borrowed;
- spends its owner's rate limit: a repository adds its 5 calls a poll, 300 an hour at one poll a
  minute, against the 5,000 of that owner.

A private repository of an owner not listed still fails, and the held task says so (see
[desk.md](../daemon/desk.md#planned-holds)). A login stored after that check takes effect only after
a restart.

No `gh` call gets another owner's variable: the intake removes every variable that
`github_tokens` names from each call. A call with an owner's token also loses `GITHUB_TOKEN`,
`GH_ENTERPRISE_TOKEN` and `GITHUB_ENTERPRISE_TOKEN`, so `GH_TOKEN` is its only token. On a
GitHub Enterprise Server host, `gh` reads only `GH_ENTERPRISE_TOKEN`, so when `GH_HOST` is neither
github.com nor a `*.ghe.com` host, the call gets the owner's token under that name too. `PATH`,
`HOME` and the `gh` config directory stay. `priory check` refuses an entry that names one of these
four variables, since every other call would then run with that owner's token.

When the variable's value is `@<path>`, such as
`@/etc/priory/gh/acme.token`, the intake reads the token from that file at each call. That is how a
GitHub App installation token, which expires after an hour, is rotated without restarting the
intake: a timer writes a new token to the file before the old one expires.

When the variable is unset or empty, or its file cannot be read or is empty, that call fails
without running `gh`. The poll's error, and so the intake's health, names the variable or the
path, never a token.

A GitHub App token reads as the app's bot, not as the login the runners post as. So an intake that
reads as an app must set `[intake] github_login` to that login. Otherwise an agent's comment is not
marked `own` and starts a feedback task on itself.

### Permissions

A GitHub App, or a fine-grained token, needs these repository permissions for each feature. Most
reads of a public repository work without them, so a missing read permission shows only on a
private one: GitHub answers 403, `Resource not accessible by integration` for an app or `by
personal access token` for a token. A repository the token cannot see answers 404.

| Permission | Feature | Without it |
| ---------- | ------- | ---------- |
| Metadata: read | every call, and a commenter's write access | nothing reads a private repository, and every comment reads as an outsider's |
| Pull requests: read | the pull request poll, its comments and reviews, the review requests, a runner's own pull request | no pull request event, comment or review |
| Issues: read | the issue poll, and the close of a pull request | no issue event, and no close |
| Checks: read | the checks of a branch tip and their first error line, a merge commit's checks | branch checks stay unknown, and a red check names no error. A fine-grained token cannot hold it, so only an app reads them on a private repository |
| Actions: read | the workflow of each check suite, and a deploy hold's environments | suites count apart. A deploy hold on an environment with no deployment yet is unreadable, and no refusal names the real environments |
| Deployments: read | deploy holds | every deploy hold on the repository is unreadable, and asks after an hour |
| Contents: read | a deploy hold's compare of commits, and the merge and red-tip checks | no deploy hold sees its commit live |
| Contents: write | a runner's push | no branch, so no pull request |
| Pull requests: write | a runner's pull request, comments and reviews | the runner cannot open or comment |
| Issues: write | the `open-issue` action | no issue opens |
| Commit statuses: write | the commit status Priory sets | no status |
| Workflows: write | a push that changes `.github/workflows/` | that push is refused |

`GET /user`, which tells the intake its own login, needs no permission, and an installation token
cannot call it: set `[intake] github_login`, as the section above says. The review request search needs no
permission either. Each row comes from the call's page of GitHub's REST reference. GitHub documents
no permission per GraphQL field, so the rows for the pull request poll follow the REST call that
reads the same data.

An installation token keeps the permissions it was made with. After a person grants a permission
to the app, the token made before the grant still lacks it, for up to an hour: make a new one.

## Where polling stops

The intake keeps no state file. On start, it reads `factory.intake` back, newest first, to each
stream's newest `factory.intake.baseline` message. Where polling stopped is the higher of:

- that message's `position`;
- the position of the stream's newest source event.

If the stream's newest source event is not a baseline, the intake republishes its task requests for
the triggers in its `triggers` that the factory still defines. So a crash between a source event and
its task requests loses nothing, and herdr-bus drops the repeats. A trigger added since gets no such
task, because it is not in the list. Each poll then publishes, oldest first, the events after that
point.

A webhook delivery does not count as a source event here, since it can arrive out of order. So when
a poll skips its copy of a change a [webhook](webhooks.md#duplicates) reported first, and no newer
poll copy follows it, the stream publishes another `factory.intake.baseline` message with the new
position. Without it, a start would read every event since the last poll copy again. A change older
than the webhook duplicate check's reach (7 days or 5,000 messages) would then publish a second time
and request its task again.

The review and check streams have no such point. Each poll reads the current reviews, comments and
checks and publishes those not on the output yet. The intake remembers the ids it published, and herdr-bus
drops the rest, so after a restart the first poll offers every current review and check again.

A poll publishes reviews and checks before the issue streams. So a crash after a pull request's
`closed` event cannot skip the reviews and checks that only that event made the poll read.

## Runbook pull requests

A first poll reads only the newest page of `issues/events`, so a pull request that closed before
its repository was watched has no close there. The intake reads each runbook pull request that is
not open by number, once while it runs: its issue, then, when the issue is a closed pull request,
its first 100 events, whose newest `closed` it publishes as `github.pull_request.closed` with
`baseline: true`, so it starts no task. A close that the newest page holds too, such as one
made while the intake was down, publishes from the page as news. That costs 2 REST requests per closed pull request and 1
per number GitHub does not know, plus the pull request's GraphQL query that any close brings. An
open pull request costs nothing more, since the open query reads it. A restart of the intake asks
once again.

## Failures

| What fails | Then |
| ---------- | ---- |
| `gh` with a 5xx, GitHub's GraphQL timeout or an answer cut short | the pull request query asks for a [smaller page](#page-size) first. Otherwise the call is tried again after 1 second, then after 3 seconds. If the third try fails too, it fails like any other `gh` error |
| `gh` for one repository | that repository publishes nothing; the others still publish. When only runbook steps name it, such as a mistyped `missing/repo#1`, its error shows on those steps and stays out of the source's health: no banner, no alarm, and `--once` exits 0 |
| `gh` for a review's thread comments | that review is not published, and the next poll tries again; the rest publishes. A rate limit or a timeout ends the poll's other such calls. The tenth failed try of a review, rate limits aside, publishes it as the person's |
| `gh`, without `--once` | the error is logged and retried on the next poll. With `PRIORY_DB` set, it shows as a banner on the desk until a poll succeeds, and as an alarm once it has failed for `[intake] alarm_after`: see [desk.md](../daemon/desk.md#intake-banner). A merge hold on that repository then gets its own row, which names the error (see [desk.md](../daemon/desk.md#planned-holds)) |
| `gh`, with `--once` | the intake polls the other sources, records the failure, then exits non-zero |
| a publish | the intake ends, so its restart recovers what it left out |

The intake logs each error on one line, the first poll it fails. While the error repeats, it logs it
again at most once an hour, with the count of polls that failed since the last line. An error that
a poll does not repeat is forgotten, so its next failure logs at once. Under journald, which sets
`JOURNAL_STREAM`, each line starts with `<3>`, so the journal records it at the `err` priority and
`journalctl -p err` shows it.

## Limits

- The point is kept per repository and type, not per trigger. A trigger added later for an already
  polled repository starts where that repository stands, so `backfill` has no effect.
- A crash between a baseline event and the `backfill` trigger's task request loses that request.
  Start-up recovery never dispatches a baseline event.
- A trigger removed after a crash, before the restart, gets no recovered task request.
- An event during a crash-interrupted baseline, before the restart, lands on the replayed first page
  and is published as a baseline. Only a `backfill` trigger gives it a task.
- While a first poll has an unread review, newer reviews and comments of its repository are published
  as a baseline too.
- A poll that has over 20 reviews to look up shows it in the
  [intake banner](../daemon/desk.md#intake-banner), and `--once` still exits zero. A dropped repeat is
  looked up again by each `--once` run, so over 20 of them keep the banner and starve older reviews.
- Each start reads the output back to the baseline markers, which grows with the output.
- `opened` pages follow creation time and stop at issue numbers. An issue transferred or imported
  into the repository with an older creation time can be missed.
