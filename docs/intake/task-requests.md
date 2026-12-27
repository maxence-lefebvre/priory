# Task requests

A `factory.task.requested` message asks the daemon for a task. Only this message creates a task.
Every other message only reaches a task that already exists.

Its fields and an example are in
[events.md](../reference/events.md#factorytaskrequested).

## When the intake publishes one

The intake publishes one task request per source event and matching trigger. A source event lists
the triggers it matched in its `triggers` field, and the intake publishes one request for each,
after the source event. So a consumer has already seen the source when it reads the request.
A trigger with a `pre` script can change the request or drop it, and a dropped request leaves a
`factory.intake.dropped` in its place (see [pre.md](pre.md)).

| Source | Matches as described in |
| ------ | ----------------------- |
| GitHub | the rule below; review requests as in [review-requests.md](review-requests.md#trigger) |
| Linear | [linear.md](linear.md#trigger) |
| Slack | [slack.md](slack.md#trigger) |
| Schedule | [schedule.md](schedule.md#when-it-fires) |
| Slack message shortcut | a submitted form: one request per thread, with `trigger` set to `cli` (see [slack.md](slack.md#message-shortcut)) |
| `priory request`, `priory add` | always: each publishes one request with `trigger` set to `cli` (see [cli.md](cli.md)) |

A GitHub trigger matches an event when all of these hold:

1. Its `repo` is the event's repository.
2. Its `on` names the event's type without the `github.` prefix: `pull_request.opened` names
   `github.pull_request.opened`.
3. Its `filter`, if it has one, names the event's `label`.
4. The event is not from a baseline, unless the trigger sets `backfill = true` (see
   [github-polling.md](github-polling.md#baseline)).

GitHub triggers start from `issues.labeled`, `issues.opened`, `pull_request.labeled`,
`pull_request.opened`, or a comment or review on a pull request (see [pull-requests.md](pull-requests.md#trigger)).

## An example

This trigger, `triggers/agent-label.toml`, starts the `implement` workflow when someone adds the
label `agent` to an issue of `cli/cli`:

```toml
source = "github"
repo = "cli/cli"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "implement"
key = "issue.number"
band = "today"
```

When someone adds `agent` to issue 15066, the intake publishes the `github.issues.labeled` event
with `"triggers": ["agent-label"]`, then this request:

```json
{
  "id": "8826a421-4031-5495-a6ed-dd2af83c6842",
  "type": "factory.task.requested",
  "subject": "github:cli/cli#15066",
  "time": "2026-11-17T15:18:55Z",
  "data": {
    "workflow": "implement",
    "key": "github:cli/cli#15066",
    "band": "today",
    "lane": null,
    "trigger": "agent-label",
    "source": "2674a560-8df6-5f05-b644-5ac1b1df8158",
    "subjects": ["github:cli/cli#15066"]
  },
  "links": []
}
```

## Keys and ids

| Source | Task key |
| ------ | -------- |
| GitHub issue or pull request | `github:owner/name#42`. GitHub numbers both from one sequence per repository |
| GitHub review request | `github:owner/name:pulls/42:review:<reviewer>` |
| Linear issue | `linear:ENG-7` |
| Slack message | `slack:<channel>:<ts>` |
| Slack message shortcut | `slack:<channel>:<thread ts>`, the thread of the message, or the message itself outside a thread |
| Schedule | `schedule:<key>`, or `schedule:<trigger>@<scheduled>` without a fixed key |
| `priory request` | `cli:<key>`, or the issue or pull request its key names, such as `github:owner/name#42` |
| `priory add` | the issue its text links to, such as `github:owner/name#42` or `linear:ENG-7`, else `cli:<YYYY-MM-DD>-<n>` |

The message id is the UUIDv5 of `factory.task.requested:{trigger}:{source}`, where `source` is the
source event's id.

## Subjects

A request's `subjects` name the tracker items its task is about, such as `linear:ENG-7`. The key
says which events are the same work; the subjects say which issue that work is for. So
`cli:ENG-7` and `linear:ENG-7` stay two keys, and their one subject joins them.
[ADR 0007](../adr/0007-a-tasks-subjects-join-its-requests-under-any-key.md) says why.

| Source | `subjects` |
| ------ | ---------- |
| GitHub or Linear trigger | the key, when it names an issue or pull request: `github:owner/name#42`, `linear:ENG-7` |
| `priory request` | the tracker item `--key` names: `github:owner/name#42`, `linear:ENG-7`, or a bare `ENG-7` or `cli:ENG-7` when a Linear trigger watches team `ENG`, or names no team. And `linear:<id>` for `--issue <id>` |
| `priory add` | the issue its text links |
| keep-busy pick | its item's request's, else the item's key |
| any other | none |

The daemon reads them in four places:

1. **Routing.** A request whose key no active task has joins the active task of its workflow
   about one of its subjects, as a second request of a key does. Its inbox row reads
   `joined: linear:ENG-7 is active as cli:ENG-7`. In a factory of several runners, the runner that
   holds the subject joins it (see [runners.md](../daemon/runners.md#claims)).
2. **Holding.** A request about a subject that an active task of another workflow holds, on any
   runner, starts nothing, unless an active task or claim of its own workflow joins it first. Its
   inbox row reads `skipped`, with the reason
   `skipped: linear:ENG-7 is held by cli:ENG-7 in workflow groom`. This applies to a trigger's
   request and a keep-busy pick too. A skipped trigger's request posts a report line to the desk
   that names the request, the subject and the holding task. When the holding task ends `failed`
   or `dropped`, the request is offered again and can start its task; when it ends `done`, the
   request stays skipped. `priory request` and `priory add` refuse such a request before they
   publish it, and exit non-zero with a line that names the holding task, its workflow, its step
   and its runner. They check the request as given, before the `pre` script of
   `triggers/cli.toml` runs; the daemon checks the request the script leaves. With
   `--alongside`, the request carries `alongside: true` and starts its task anyway.
   [ADR 0008](../adr/0008-a-request-about-an-issue-another-workflow-holds-starts-nothing.md) says
   why.
3. **Settling.** A repeat that brings nothing new settles: its task ends `done` as it is created,
   with no run, no ask and the reason `settled: linear:ENG-7 ended done as cli:ENG-7 on 2026-12-18`.
   The one such repeat is a keep-busy pick of an item that its pool trigger put back after the
   issue left the view, when the last task of its subjects in the pick's workflow ended done, here
   or on another runner. A trigger's task on a Linear issue that is already closed can also settle,
   before its first step, with the reason `settled: its issue ENG-7 is already Done` (see
   [linear.md](linear.md#closed-issues)).

   A trigger's own event, such as an issue that enters the view again, a label added again or an
   issue reopened, starts a task, which settles only as [Closed issues](linear.md#closed-issues)
   says, and so does a pick after one. So does a `priory request`:
   one with the key and text of an earlier request is that same request on the log, and starts
   nothing, unless `--again` sends it anew. So does a repeat whose last
   task failed, or was dropped by a person. A drop counts as a person's when its reason is
   `cancelled from the desk`, `dropped by a person`, `dropped: its issue …`, `duplicate: a person
   moved …` or `review request removed`.
4. **The keep-busy picker** passes over an item whose subject another key's task or claim holds,
   in any workflow (see [runs.md](../daemon/runs.md#keep-busy)).

A request without `subjects`, such as one from a build before them, joins and settles nothing.

## Fields the trigger sets

| Field | From |
| ----- | ---- |
| `workflow`, `band`, `lane` | the trigger; `band` and `lane` are null when it sets none |
| `team`, `project` | the Linear issue, for a Linear source only |
| `repo` | `priory request --repo`, or a review request's pull request; otherwise the daemon uses the trigger's `repo`. A GitHub `owner/name`: the intake drops a review request whose repository is not, and a task whose `repo` is not blocks before its first run |
| `hold` | the trigger's `hold`, or `priory request --hold` |
| `issue` | `priory request --issue`. The daemon ties the task to that Linear issue (see [linear.md](linear.md#closed-issues)) |
| `tldr` | `priory request --tldr`. The summarizer then skips the task (see [search.md](../daemon/search.md)) |
| `relates` | `priory request` or `priory add --relates`. The daemon records each relation when it creates the task (see [relations.md](../daemon/relations.md)) |
| `title`, `text`, `context`, `pre` | the trigger's `pre` script (see [pre.md](pre.md)) |
| `staged` | `priory trigger try`. No irreversible step of the task runs (see [Staged tasks](../daemon/tools.md#staged-tasks)) |

## `hold`

`hold` holds the new task before it can start, as `priory hold` does (see Holds in
[runs.md](../daemon/runs.md)). It has a `reason` and conditions, which release the task once all
of them are met. Its keys are in [triggers.md](../reference/triggers.md#hold).

| Condition | Met when |
| --------- | -------- |
| `until` | an RFC 3339 instant, or a duration such as `2 hours`, passes |
| `after` | another task, named by its id or its key such as `"cli:login"`, is done, failed or dropped; or a Linear issue, such as `"ENG-7"`, is Done or Canceled. One value or a list |
| `stack_on` | another task, named by its id or its key, waits on its open pull request. The task then starts from that task's branch (see [Stacking on another task](../daemon/runs.md#stacking-on-another-task)) |
| `after_merge` | every pull request of another task, named by its id, merged, or that task ended with none. One value or a list. `if_closed` says what a close without a merge does |
| `merge` | a pull request, `owner/name#42` or `42` in the task's repository, merges. One value or a list. `if_closed` says what a close without a merge does: `release`, `drop` or `ask`, the default |
| `blockers = true` | the task's Linear issue has no open blocker left (see [when a blocker closes](linear.md#blockers)) |
| `deployed` | a commit, or a pull request's merge commit, is live in a GitHub environment, and `then` has passed (see [Waiting for a deploy](../daemon/runs.md#waiting-for-a-deploy)) |
| `parked = true` | a comment or review trigger requests a task for the pull request that keys the task. The pull request's merge marks the task done and its close drops it first. It takes no other condition (see [Parked pull requests](../daemon/routing.md#parked-pull-requests)) |

A trigger sets it as a table:

```toml
hold = { reason = "triage first", blockers = true }
hold = { reason = "after the schema", after = ["ENG-7", "ENG-9"], merge = "owner/name#42" }
```

A condition the daemon cannot use, such as `blockers` on a GitHub issue, leaves the task held for a
person, with the error in its reason.
