# Triggers

A trigger names an event source, a filter and the workflow its events start. Each file
`triggers/<name>.toml`, `.yaml` or `.yml` defines one trigger, named after the file. The intake
reads the triggers, polls their sources and publishes one task request per matching event (see
[task-requests.md](../intake/task-requests.md)).

Schema: [`config/trigger.json`](../schemas/config/trigger.json). It covers every source, so it
cannot tell which keys a source refuses; `priory check` does.

- [Keys every trigger takes](#keys-every-trigger-takes)
- [`github`](#github)
- [`linear`](#linear)
- [`linear.view`](#linearview)
- [`linear.project`](#linearproject)
- [`sentry`](#sentry)
- [`cloudwatch`](#cloudwatch)
- [`honeycomb`](#honeycomb)
- [`figma`](#figma)
- [`intercom`](#intercom)
- [`slack`](#slack)
- [`schedule`](#schedule)
- [Task requests: `triggers/cli.toml` and `hold`](#task-requests-triggersclitoml-and-hold)
- [`intervention` and `lead`](#intervention-and-lead)
- [`auto_answer`](#auto_answer)
- [`pre`](#pre)
- [`intent` and `noop`](#intent-and-noop)
- [`journal`](#journal)
- [Errors from `priory check`](#errors-from-priory-check)

## Keys every trigger takes

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `source` | string | yes | | `github`, `linear`, `linear.view`, `linear.project`, `sentry`, `honeycomb`, `intercom`, `cloudwatch`, `figma`, `slack` or `schedule` | `"github"` |
| `workflow` | string | yes | | The workflow a matching event starts, by file name | `"implement"` |
| `repo` | string | per source | | The repository the trigger's tasks work in, a GitHub `owner/name`. `priory check` refuses any other shape, such as `..` or a path | `"owner/name"` |
| `key` | string | no | per source | Which events are the same work. A factory holds at most one active task per key | `"issue.number"` |
| `band` | string | no | the workflow's `band`, else the last band | The band of its tasks | `"today"` |
| `lane` | string | no | derived by `lanes.toml` | The lane of its tasks, `<team>/<theme>` | `"core/intake"` |
| `labels` | table of strings | no | none | The labels of its tasks, which [runner filters](runners.md#filters) match. A key is lower case letters, digits, `_`, `.` and `-`. A value is letters, digits, `_`, `.`, `:`, `/` and `-` | `{ project = "oss" }` |
| `hold` | table | no | | Files each task held. See [`hold`](#hold) | `{ reason = "triage first" }` |
| `intervention` | `plan` or `hands-off` | no | a person answers every ask | Who answers its tasks' asks. See [`intervention` and `lead`](#intervention-and-lead) | `"plan"` |
| `lead` | string | with `hands-off` | | The agent that answers asks of a `hands-off` task | `"lead"` |
| `auto_answer` | `high` or `medium` | no | no ask is answered this way | The lowest confidence at which the daemon answers its tasks' asks with their recommendation. See [`auto_answer`](#auto_answer) | `"high"` |
| `max_running` | integer | no | no cap | The most of its tasks that may have a live run at once, 1 or more. New starts past it wait, in every band. See [runs.md](../daemon/runs.md#at-most-so-many-running) | `3` |
| `caps` | table | no | no cap | Spend caps in dollars for its tasks: `task`, `day` and `week`, each above zero. See [spend.md](../daemon/spend.md) | `{ task = 2.0, day = 10.0 }` |
| `pre` | table | no | | A script that runs on each matching event before its task request, and can drop or change it. See [`pre`](#pre) | `{ argv = ["scripts/sentry-pre"] }` |
| `debounce` | table | no | every event starts a task | Folds a burst of matching events into a leading start, a trailing start, or both. Not on a `schedule` or `cli` trigger. See [`debounce`](#debounce) | `{ key = "name", quiet = "10m" }` |
| `staged` | boolean | no | `false` | Whether its tasks are a trial: model steps run, and each task blocks at its first irreversible step with what that step would have done. An irreversible model step runs, and the guard records its writes instead of making them. See [Staged tasks](../daemon/tools.md#staged-tasks) | `true` |
| `intent` | string | no | | One sentence, on one line, on the outcome the trigger exists for. See [`intent` and `noop`](#intent-and-noop) | `"Fix each labeled bug with a reviewed pull request."` |
| `noop` | list of strings | no | `[]` | The cases that must create no ask and no write. See [`intent` and `noop`](#intent-and-noop) | `["The issue is a question, not a bug."]` |
| `decision` | `intake` | no | | The decision point that may drop its requests as noise or set their band, after `pre`. Needs [`[decisions.intake]`](factory.md#decisionsintake). `triggers/cli.toml` takes none. See [decisions.md](../daemon/decisions.md#intake) | `"intake"` |
| `pool` | string | no | | The pool of [`keep-busy.toml`](keep-busy.md) its matching events fill. Each event's item waits there until the picker requests its task. Needs `key` | `"backlog"` |
| `closed_issues` | `run` | no | a task on a closed Linear issue settles | `run`: a task it starts on a Linear issue that is already `completed` or `canceled` runs anyway. See [Closed issues](../intake/linear.md#closed-issues) | `"run"` |
| `journal` | table | no | `keep = "90d"`, no `reads` | How long its journal keeps entries, and which other triggers' journals its runs may read. See [`journal`](#journal) | `{ keep = 500, reads = ["daily-report"] }` |

Without a `repo`, a Linear, Sentry, Honeycomb, Intercom or Slack trigger's tasks block before their first run.

## `github`

Starts a task when an issue or pull request of `repo` is opened or labeled, or when someone
comments on or reviews a pull request that no task owns. See
[github-issues.md](../intake/github-issues.md) and [pull-requests.md](../intake/pull-requests.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `repo` | string | yes | | The repository the intake polls, `owner/name` | `"owner/name"` |
| `on` | string | yes | | `issues.labeled`, `issues.opened`, `pull_request.labeled` or `pull_request.opened`. For `pull_request.comment`, `pull_request_review_comment` and `pull_request_review.submitted`, see [Comments and reviews](#comments-and-reviews). For `pull_request.review_requested`, see [Review requests](#review-requests) | `"issues.labeled"` |
| `filter` | table | no | | `label`: only events that add this label. `*.labeled` only | `{ label = "agent" }` |
| `key` | string | no | the number | `issue.number`, or `pull_request.number` for a `pull_request.*` event. The task key is `github:owner/name#42` | `"issue.number"` |
| `backfill` | boolean | no | `false` | Whether the first poll's events start tasks too | `true` |

<!-- example: factory/triggers/agent-label.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "github"
repo = "owner/name"            # the repository the intake polls
on = "issues.labeled"          # or issues.opened, pull_request.labeled, pull_request.opened
filter = { label = "agent" }   # *.labeled only
workflow = "implement"
key = "issue.number"           # pull_request.number for a pull_request event
band = "today"
lane = "core/intake"           # otherwise lanes.toml derives it
backfill = false               # true: the first poll's events start tasks too
```

### Comments and reviews

A `github` trigger with `on = "pull_request.comment"`, `"pull_request_review_comment"` or
`"pull_request_review.submitted"` starts a task when someone comments on or reviews an open pull
request of `repo` that `author` opened. With `closed = true`, a merged or closed pull request
counts too, once an owner, member or collaborator of `repo` commented on it in the last 7 days.
Its task is keyed to the pull request and subscribes to it, so later comments reach that task.
A pull request that an active task already owns gets no new task: its comments go to that task (see
[routing.md](../daemon/routing.md#comments-on-a-pull-request-no-task-owns)). A bot's review starts
a task only when `commenter` names the bot. A comment from someone without write access starts no
task (see [routing.md](../daemon/routing.md#feedback-reopens-a-done-task)). Neither does an agent's comment, one by the login `gh` runs as whose body holds
`<!-- agent-comment -->`, marked `agent` (see
[routing.md](../daemon/routing.md#an-agents-own-comments)). Your own comments on your pull requests
carry no marker, so they start a task like anyone else's. A pull request whose newest task failed
or was dropped gets no new task either: `priory revive` brings that task back. In a factory of
several runners, a comment reaches the task that owns its pull request on whichever runner holds it
(see [runners.md](../daemon/runners.md#comments-on-pull-requests)).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `on` | string | yes | | `pull_request.comment` for a comment on the conversation, `pull_request_review_comment` for a comment in a review thread, `pull_request_review.submitted` for a review | `"pull_request.comment"` |
| `filter` | table | yes | | `author`: the GitHub login that opened the pull request. `commenter`, optional: the login that wrote the comment or review | `{ author = "octocat" }` |
| `key` | string | no | the number | `pull_request.number`. The task key is `github:owner/name#42` | `"pull_request.number"` |
| `closed` | boolean | no | `false` | Whether feedback on a merged or closed pull request starts a task too. Feedback on a pull request a task owned reaches that task without it, for 7 days after the task is done | `true` |

One trigger takes one `on`, so comments, thread comments and reviews take a file each. This one
starts a task for each conversation comment on a pull request that `octocat` opened. Save it as
`triggers/my-pull-request-comments.toml`:

```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "github"
repo = "owner/name"
on = "pull_request.comment"    # or pull_request_review_comment, pull_request_review.submitted
filter = { author = "octocat" } # add commenter = "<login>" to take only that login's comments
workflow = "implement"
band = "today"
```

### Review requests

A `github` trigger with `on = "pull_request.review_requested"` starts a task when someone asks
`reviewer`, or one of its `teams`, for a review of an open pull request, in any repository its token can read, or only in
its `repos`. It polls no repository and takes no `repo`, `filter` or `key`: its tasks work in the
pull request's repository. `priory check` refuses `reviewer`, `teams`, `owner` and `repos` on any
other trigger. See [review-requests.md](../intake/review-requests.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `on` | string | yes | | `pull_request.review_requested` | `"pull_request.review_requested"` |
| `reviewer` | string | yes | | The GitHub login asked for reviews. The task key is `github:owner/name:pulls/43:review:octocat` | `"octocat"` |
| `teams` | list of strings | no | | GitHub teams, as `org/team`, whose review requests start a task for `reviewer` too, keyed by `reviewer` as a direct request is. `priory check` refuses an empty list and a team that is not an organization login and a team slug | `["acme/core"]` |
| `owner` | string | no | the `reviewer`'s entry | The `[intake] github_tokens` entry whose token searches the requests. `priory check` refuses one that `github_tokens` does not name. With `github_tokens` set, it refuses a trigger with neither `owner` nor an entry for `reviewer`. See [review-requests.md](../intake/review-requests.md#token) | `"acme"` |
| `repos` | list of strings | no | every repository | The repositories, each `owner/name`, whose requests start tasks, matched without case. A request elsewhere still publishes its event and starts no task. The intake reads a listed repository whose owner has no `github_tokens` entry with the trigger's entry. `priory check` refuses an empty list and an entry that is not `owner/name` | `["acme/widgets"]` |
| `backfill` | boolean | no | `false` | Whether the requests open at the first poll start tasks too | `true` |

<!-- example: factory/triggers/review-requests.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "github"
on = "pull_request.review_requested"
reviewer = "octocat"           # the GitHub login asked for reviews, in any repository
workflow = "implement"
band = "today"
```

## `linear`

Starts a task when a Linear issue is created, changes state or gets a comment, anywhere in the
workspace. The intake reads the key from `LINEAR_API_KEY`. See [linear.md](../intake/linear.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `on` | string | yes | | `issue.created`, `issue.state_changed` or `comment.created` | `"issue.created"` |
| `filter` | table | no | | `team` (a team key), `project` (the project's name or id), `label` (one of the issue's labels) and `state` (the state it moved to, or its state). Every key must match | `{ project = "Mobile" }` |
| `key` | string | no | the identifier | `issue.identifier`. The task key is `linear:ENG-7` | `"issue.identifier"` |
| `backfill` | boolean | no | `false` | Whether the first poll's events start tasks too | `true` |

<!-- example: factory/triggers/triage.yaml -->
```yaml
# yaml-language-server: $schema=https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source: linear
on: issue.created              # or issue.state_changed, comment.created
filter:                        # every key must match
  team: ENG                    # the issue's team key
  project: Desktop             # the project's name or id
  label: bug                   # one of the issue's labels
repo: owner/name
workflow: implement
key: issue.identifier
hold:                          # file each task held until a person releases it
  reason: triage first
```

## `linear.view`

Starts a task when an issue enters or leaves a saved Linear view. See
[linear.md](../intake/linear.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `view` | string | yes | | The saved view: its id, or the slug id ending its URL | `"6b3c2f9a1d4e"` |
| `on` | string | yes | | `issue.entered` or `issue.left` | `"issue.entered"` |
| `key` | string | no | the identifier | `issue.identifier`. The task key is `linear:ENG-7` | `"issue.identifier"` |
| `backfill` | boolean | no | `false` | Whether the issues in the view at the first poll start tasks. With `pool`, also whether a change of the view's filter fills and empties the pool (see [Filter changes](../intake/linear.md#filter-changes)) | `true` |

A `linear.view` trigger takes no `filter`: the view filters.

<!-- example: factory/triggers/agent-ready.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "linear.view"
view = "6b3c2f9a1d4e"          # a saved view: its id, or the slug id ending its URL
on = "issue.entered"           # or issue.left
repo = "owner/name"            # where its tasks work; without it they block
workflow = "implement"
key = "issue.identifier"       # the task key is linear:ENG-7
band = "now"
```

## `linear.project`

Starts a task when an issue enters or leaves a Linear project. An issue counts as in the project
only while it matches the whole `filter`, so an issue assigned to the filter's `assignee` enters,
and one assigned to someone else leaves. See [linear.md](../intake/linear.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `project` | string | yes | | The project: its UUID, or its slug id. The name and the URL are not taken | `"3f0c9a52-6d1b-4e8f-a7c4-b1d2e3f40516"` |
| `on` | string | yes | | `issue.entered` or `issue.left` | `"issue.entered"` |
| `filter` | table | no | | `assignee` (a Linear user's id or email, in any case) and `state` (one state type or a list of them: `triage`, `backlog`, `unstarted`, `started`, `completed`, `canceled`, `duplicate`). Every key must match, and a list matches any of its types. Set `state`: without it each poll reads every issue of the project (see [Complexity](../intake/linear.md#complexity)) | `{ state = ["backlog", "unstarted"] }` |
| `key` | string | no | the identifier | `issue.identifier`. The task key is `linear:ENG-7` | `"issue.identifier"` |
| `backfill` | boolean | no | `false` | Whether the issues in the project at the first poll start tasks. A changed `filter` or `project` has its own first poll (see [Filter changes](../intake/linear.md#filter-changes)) | `true` |

<!-- example: factory/triggers/my-project.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "linear.project"
project = "3f0c9a52-6d1b-4e8f-a7c4-b1d2e3f40516" # the project's UUID, or its slug id
on = "issue.entered"           # or issue.left
repo = "owner/name"            # where its tasks work; without it they block
workflow = "implement"
key = "issue.identifier"       # the task key is linear:ENG-7
band = "today"

[filter]                       # every key must match
assignee = "ada@example.com"   # a Linear user's email or id
state = ["triage", "backlog", "unstarted"]
```

Tasks of a `linear.view` or `linear.project` trigger start in milestone order. See
[runs.md](../daemon/runs.md#milestone-order).

## `sentry`

Starts a task when Sentry creates an issue. Sentry pushes it to `POST /hooks/sentry`, so the
trigger needs [`[webhooks.sentry]`](factory.md#webhookssentry). See
[sentry.md](../intake/sentry.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `on` | string | yes | | `issue.created` | `"issue.created"` |
| `filter` | table | no | | `project` (the project's slug) and `level` (such as `error` or `fatal`). Every key must match | `{ project = "api" }` |
| `key` | string | no | the issue id | `issue.id`. The task key is `sentry:1234567890` | `"issue.id"` |

A `sentry` trigger takes no `backfill`: Sentry sends only new issues.

<!-- example: factory/triggers/sentry-errors.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "sentry"
on = "issue.created"
filter = { project = "api", level = "error" }   # the project's slug, and the issue's level
repo = "owner/name"            # where its tasks work; without it they block
workflow = "implement"
key = "issue.id"               # the task key is sentry:1234567890
```

## `cloudwatch`

Starts a task when a CloudWatch alarm changes state. An EventBridge API destination pushes the
change to `POST /hooks/cloudwatch`, so the trigger needs
[`[webhooks.cloudwatch]`](factory.md#webhookscloudwatch). See
[cloudwatch.md](../intake/cloudwatch.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `on` | string | yes | | `alarm.state_changed` | `"alarm.state_changed"` |
| `filter` | table | no | | `name` (the alarm name), `state` (the new state: `OK`, `ALARM` or `INSUFFICIENT_DATA`) and `previous_state` (the state before). Every key must match | `{ state = "ALARM" }` |
| `key` | string | no | the alarm ARN | `alarm.arn`. The task key is `cloudwatch:<alarm ARN>` | `"alarm.arn"` |

A `cloudwatch` trigger takes no `backfill`: EventBridge sends only new changes.

<!-- example: factory/triggers/cloudwatch-alarms.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "cloudwatch"
on = "alarm.state_changed"
filter = { state = "ALARM", previous_state = "OK" }   # the alarm fired after it was OK
repo = "owner/name"            # where its tasks work; without it they block
workflow = "implement"
key = "alarm.arn"              # the task key is cloudwatch:<alarm ARN>
```

## `honeycomb`

Starts a task when a Honeycomb Trigger fires. Honeycomb pushes the alert to
`POST /hooks/honeycomb`, so the trigger needs
[`[webhooks.honeycomb]`](factory.md#webhookshoneycomb) and the payload template in
[honeycomb.md](../intake/honeycomb.md#the-payload-template).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `on` | string | yes | | `trigger.fired` | `"trigger.fired"` |
| `filter` | table | no | | `environment` (the Honeycomb environment's name) and `trigger` (the Honeycomb Trigger's id). Every key must match | `{ environment = "production" }` |
| `key` | string | no | the Trigger id | `trigger.id`. The task key is `honeycomb:JwwZxfcP5kH` | `"trigger.id"` |

A `honeycomb` trigger takes no `backfill`: Honeycomb sends only new alerts.

<!-- example: factory/triggers/honeycomb-alerts.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "honeycomb"
on = "trigger.fired"
filter = { environment = "production" }   # the Honeycomb environment's name
repo = "owner/name"            # where its tasks work; without it they block
workflow = "implement"
key = "trigger.id"             # the task key is honeycomb:JwwZxfcP5kH
```

## `figma`

Starts a task when someone comments on a Figma file. Figma pushes the comment to
`POST /hooks/figma`, so the trigger needs [`[webhooks.figma]`](factory.md#webhooksfigma) and a
webhook you create for `FILE_COMMENT`. See [figma.md](../intake/figma.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `on` | string | yes | | `file.comment_created` | `"file.comment_created"` |
| `filter` | table | no | | `file` (the file's key). Every key must match | `{ file = "zH44k2FUM629Fa4EMShiHL" }` |
| `key` | string | no | the file key | `file.key`. The task key is `figma:zH44k2FUM629Fa4EMShiHL` | `"file.key"` |

A `figma` trigger takes no `backfill`: Figma sends only new comments.

<!-- example: factory/triggers/figma-comments.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "figma"
on = "file.comment_created"
filter = { file = "zH44k2FUM629Fa4EMShiHL" }   # the file's key
repo = "owner/name"            # where its tasks work; without it they block
workflow = "implement"
key = "file.key"               # the task key is figma:zH44k2FUM629Fa4EMShiHL
```

## `intercom`

Starts a task when a customer starts an Intercom conversation. Intercom pushes it to
`POST /hooks/intercom`, so the trigger needs [`[webhooks.intercom]`](factory.md#webhooksintercom),
whose `workspace` picks the workspace. See [intercom.md](../intake/intercom.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `on` | string | yes | | `conversation.created` | `"conversation.created"` |
| `key` | string | no | the conversation id | `conversation.id`. The task key is `intercom:1295` | `"conversation.id"` |

An `intercom` trigger takes no `filter` and no `backfill`: every conversation of the workspace
matches, and Intercom sends only new ones.

<!-- example: factory/triggers/intercom-conversations.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "intercom"
on = "conversation.created"    # a customer started a conversation
repo = "owner/name"            # where its tasks work; without it they block
workflow = "implement"
key = "conversation.id"        # the task key is intercom:1295
```

## `slack`

Starts a task when someone posts in a channel, outside a thread. The intake reads a bot token from
`SLACK_BOT_TOKEN`. See [slack.md](../intake/slack.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `channel` | string | yes | | The channel id, not its name | `"C0123"` |
| `on` | string | yes | | `message.posted` | `"message.posted"` |
| `filter` | table | no | | `text`: only messages that contain it, ignoring case | `{ text = "@priory" }` |
| `key` | string | no | the message | `message.ts`. The task key is `slack:<channel>:<ts>` | `"message.ts"` |
| `backfill` | boolean | no | `false` | Whether the 50 messages of the first poll start tasks too | `true` |

<!-- example: factory/triggers/support-channel.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "slack"
channel = "C0123"              # the channel id, not its name
on = "message.posted"
filter = { text = "@priory" }  # the message contains it, ignoring case
repo = "owner/name"
workflow = "implement"
key = "message.ts"             # the task key is slack:C0123:<ts>
backfill = false
```

## `schedule`

Starts or wakes a task at a time of day. See [schedule.md](../intake/schedule.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `repo` | string | yes | | The repository its runs work in | `"owner/name"` |
| `at` | `HH:MM` | yes | | The local time of day it fires | `"09:00"` |
| `days` | array of `mon` to `sun` | no | every day | The weekdays it fires on | `["mon", "fri"]` |
| `every` | duration | no | once a day | How often it fires again after `at`, the same day. At least `1m` | `"1h"` |
| `until` | `HH:MM` or duration | no | the end of the day | When its day of firings ends: a time of day, or a duration after `at` | `"18:00"`, `"9h"` |
| `late` | duration | no | never | The longest a firing may wait past its slot before it is skipped. At least `5m` | `"3h"` |
| `timezone` | string | no | the machine's zone | The IANA zone `at` is read in | `"Europe/Paris"` |
| `key` | string | no | one task per firing | A fixed key: every firing names the same task, `schedule:<key>` | `"support-day"` |
| `prompt` | string | no | | What a firing tells the asleep task it wakes | `"Sweep the support queue."` |

<!-- example: factory/triggers/support-day.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "schedule"
repo = "owner/name"            # the repository its runs work in
at = "09:00"                   # local time of day
days = ["mon", "tue", "wed", "thu", "fri"]   # every day when unset
every = "1h"                   # fire again every hour after at, the same day
until = "18:00"                # a time of day, or a duration after at such as "9h"
timezone = "Europe/Paris"      # the machine's zone when unset
key = "support-day"            # every firing names the same task
prompt = "Sweep the support queue."
workflow = "implement"
```

## Task requests: `triggers/cli.toml` and `hold`

`priory request` starts a task by hand, without a matching trigger (see
[cli.md](../intake/cli.md)). Its tasks name the trigger `cli`, so they take these keys of
`triggers/cli.toml`:

| Key | When a request reads it |
| --- | ----------------------- |
| `repo` | When the request names none |
| `band` | When the request names none, before the workflow's `band` |
| `intervention` | When the request names none |
| `lead` | Always: it answers the asks of a `hands-off` task |
| `auto_answer` | When the request names none |
| `intent` and `noop` | Always |
| `max_running` | Always: it caps the live runs of every `cli` task |
| `caps` | Always: they count toward every `cli` task |
| `staged` | Always: every `cli` task blocks at its first irreversible step, which writes nothing |
| `pre` | Always, for `priory request` and `priory add` only: its script can change or drop the request before it is published (see [cli.md](../intake/cli.md#the-pre-script)) |

A request ignores `source`, `workflow`, `key`, `lane`, `labels` and `hold`: its labels are its `--label` flags. Like every trigger's
`repo`, that repository is polled for GitHub events.

<!-- example: factory/triggers/cli.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "cli"                 # read by priory request
repo = "owner/name"            # the repository when a request names none
workflow = "implement"
```

### `hold`

A trigger can file its tasks held, so each waits for a person or a condition before it starts.
`priory request` ignores the `hold` of `triggers/cli.toml`; `priory request --hold` holds one
request. See Holds in
[runs.md](../daemon/runs.md).

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `reason` | string | yes | | Why the task waits, shown to a person | `"triage first"` |
| `until` | string | no | | An RFC 3339 instant, or a duration such as `2 hours` after the hold | `"2 hours"` |
| `after` | integer, string, or a list of them | no | | Other tasks' ids or keys, until each ends, or Linear issues, until each is Done or Canceled | `[12, "cli:login", "ENG-7"]` |
| `stack_on` | integer or string | no | | Another task's id or key: until it waits on its open pull request, then the task starts from its branch (see [runs.md](../daemon/runs.md#stacking-on-another-task)) | `"cli:login"` |
| `after_merge` | integer, or a list of them | no | | Other tasks' ids: until every pull request of each merged, or it ended with none | `12` |
| `merge` | string, or a list of them | no | | Pull requests, `owner/name#42` or `42` in the task's repository: until each merges | `"owner/name#42"` |
| `if_closed` | `release`, `drop` or `ask` | no | `ask` | What a pull request closed without a merge does. With `merge` or `after_merge` only | `"drop"` |
| `blockers` | boolean | no | `false` | Until the task's Linear issue has no open blocker, as [`[intake] linear_blocker_closes`](factory.md#intake) counts it | `true` |
| `deployed` | table | no | | Until a commit is live in a GitHub environment, then a delay. Its keys are below | `{ commit = "18e5f79", environment = "production" }` |
| `parked` | boolean | no | `false` | Until a comment or review trigger's request for the pull request that keys the task. Takes no other condition. The pull request's merge marks the task done, and its close drops it. `priory adopt` sets it | `true` |

The task is released once every condition is met. With none, a person releases it.

`deployed` takes these keys. [Waiting for a deploy](../daemon/runs.md#waiting-for-a-deploy) says
how the daemon judges it.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `repo` | string | no | the task's repository | `owner/name` | `"acme/shop"` |
| `commit` | string | one of `commit` and `pull_request` | | The commit, 7 to 40 hexadecimal digits | `"18e5f79"` |
| `pull_request` | integer | one of `commit` and `pull_request` | | A pull request in `repo`, which stands for its merge commit once it merges | `42` |
| `environment` | string | yes | | The GitHub environment | `"production"` |
| `then` | table or string | no | no delay | The delay after the deploy: `{ days, hours, minutes }`, added together, or `"full_utc_day"`, the next UTC day from 00:00 to 24:00. At most 90 days | `{ hours = 24 }` |
| `give_up_days` | integer | no | `14` | The days to wait for the deploy before one ask to a person, 1 to 90 | `30` |

`deployed.then`, as a table, takes these keys, added together:

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `days` | integer | no | `0` | Days after the deploy | `1` |
| `hours` | integer | no | `0` | Hours after the deploy | `24` |
| `minutes` | integer | no | `0` | Minutes after the deploy | `30` |

## `intervention` and `lead`

`intervention` sets how much a person steps in on the trigger's tasks. `priory request
--intervention` and `priory add --intervention` set it for one task, and otherwise a CLI request
takes the one in `triggers/cli.toml`. [tools.md](../daemon/tools.md#intervention) describes what
each level does.

| Value | Effect |
| ----- | ------ |
| unset | Every ask goes to a person |
| `plan` | A step that grades the task waits for a person to approve its plan before the task moves on, even for a green grade |
| `hands-off` | The `lead` agent answers the task's asks in the person's place, except an ask whose answer lets an irreversible step run and an ask whose answer runs a command |

`lead` names a `claude-code` agent whose `session` is `shared`, so one conversation answers every
ask. A CLI request's lead is the `lead` of `triggers/cli.toml`.

```toml
source = "github"
repo = "owner/name"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "implement"
intervention = "hands-off"
lead = "lead"                  # agents/lead/agent.md, with session = "shared"
```

## `auto_answer`

`auto_answer` is the lowest confidence an agent's ask must state for the daemon to answer it with
its recommendation. `priory request --auto-answer` and `priory add --auto-answer` set it for one
task, and otherwise a CLI request takes the one in `triggers/cli.toml`. A task keeps the level its
trigger had when it was created. [waits.md](../daemon/waits.md#answered-by-auto) describes which
asks qualify.

| Value | Effect |
| ----- | ------ |
| unset | No ask is answered this way |
| `high` | An eligible ask stated at `high` is answered by `auto` |
| `medium` | An eligible ask stated at `high` or `medium` is answered by `auto` |

`low` is refused: a level that accepts every ask is `hands-off` with no reader. A task can have
both `auto_answer` and `intervention = "hands-off"`: the daemon answers first when the ask is
eligible, and the lead gets the rest, except a `low` ask, which goes to the person.

```toml
source = "github"
repo = "owner/name"
on = "issues.labeled"
workflow = "implement"
auto_answer = "high"
```

## `pre`

`[pre]` names a script of the factory that runs on each event the trigger matches, before the
request is published. Its exit passes the request (0), drops it (1) or files it held on an ask to a
person (3), as [pre.md](../intake/pre.md#what-its-exit-decides) describes. Every source takes it. On `triggers/cli.toml`, `priory request` and
`priory add` run it, as [cli.md](../intake/cli.md#the-pre-script) describes. `POST /api/request`,
the MCP `add` tool, the web Add control, report picks, the Slack shortcut and
`priory batch add` publish a `cli` request without it.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `argv` | list of strings | yes | | The command and its arguments, run with no shell. The first is an executable file inside the factory folder | `["scripts/sentry-pre", "--min-level", "error"]` |
| `timeout` | duration | no | `10s` | How long it may run, at most `60s`, counted from its start | `"10s"` |
| `env` | list of strings | no | `[]` | Variables copied from the process that runs it, beside `PATH`, `LANG`, `HOME`, `PRIORY_FACTORY` and `PRIORY_TRIGGER` | `["AMPLITUDE_READ_TOKEN"]` |
| `on_error` | `pass` or `drop` | no | `pass` | What a script that fails does with the request: `pass` publishes it unchanged, `drop` drops it | `"drop"` |

```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "sentry"
on = "issue.created"
repo = "owner/name"
filter = { project = "api" }
workflow = "bug-investigation"
key = "issue.id"

[pre]
argv = ["scripts/sentry-pre", "--min-level", "error"]
timeout = "10s"
env = ["AMPLITUDE_READ_TOKEN"]
```

## `debounce`

`[debounce]` groups the trigger's matching events by a key, and starts tasks on a group's edges
instead of on each event. Every source but `schedule` and `cli` takes it. Only an event the
trigger's `pre` script keeps joins a group. A group closes once no
event arrived for `quiet`, or `max_wait` after its first event. [debounce.md](../intake/debounce.md)
explains how groups open, fold, close and survive a restart.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `key` | string | no | the task key | Which events are one group: a dotted field path of the event's `data`, or a template of paths in braces. An event whose path is missing or null starts its task at once | `"name"`, `"{channel}:{thread}"` |
| `quiet` | duration | no | `10m` | How long a group waits with no new event before it closes | `"10m"` |
| `edges` | `leading`, `trailing` or `both` | no | `both` | `leading`: the first event starts a task, the rest start none. `trailing`: the group starts one task when it closes. `both`: the first event starts a task, and the group starts one more when it closes if another event arrived | `"both"` |
| `max_wait` | duration | no | `1h` | The longest a group stays open from its first event, so a group that never goes quiet still starts its trailing task. At least `quiet`, at most `7d` | `"1h"` |

The field paths are those of the source's type in [events.md](events.md), such as `name` for
`cloudwatch.alarm.state_changed`, `trigger` for `honeycomb.trigger.fired`, `channel` and `thread`
for a Slack event, or `issue` for a Linear one.

```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "cloudwatch"
on = "alarm.state_changed"
filter = { state = "ALARM" }
repo = "owner/name"
workflow = "ops-watch"

[debounce]
key = "name"
quiet = "10m"
edges = "both"
max_wait = "1h"
```

## `intent` and `noop`

`intent` says what the trigger's tasks are for, in terms that stay true if the trigger's filter or
workflow changes. `noop` lists the requests the trigger matches that must end with no ask and no
write. A filter or a `pre` script decides on an event's fields; these two describe its meaning, for
a model to read.

A task keeps both as its trigger had them when it was created. They reach:

- the task's first prompt, after its source event (see [routing.md](../daemon/routing.md#the-first-prompt));
- the task's `brief` in `priory task ID --json` and `GET /api/tasks/{id}` (see
  [serve.md](serve.md#task-in-detail));
- the decision model at triage, as `intent` and `noop` in the state it reads (see
  [decisions.md](../daemon/decisions.md#what-priory-sends-and-reads));
- an `intent` scorer, which asks a decision model about them (see
  [score.md](../daemon/score.md#an-intent-scorer)).

```toml
source = "github"
repo = "owner/name"
on = "issues.labeled"
filter = { label = "agent" }
workflow = "implement"
intent = "Fix each labeled bug with a reviewed pull request."
noop = [
  "The issue is a question, not a bug.",
  "A pull request already fixes it.",
]
```

## `journal`

A trigger's journal is the state its runs keep from one run to the next, on the log every runner
reads (see [tools.md](tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger)).
The `[journal]` table sets how long it keeps entries, and which other journals its runs may read.

| Key | Type | Default | Meaning | Example |
| --- | ---- | ------- | ------- | ------- |
| `keep` | integer or duration | `"90d"` | How many entries it keeps, 1 or more, or for how long, such as `90d`. A document keeps only its latest put | `500` |
| `reads` | list of strings | `[]` | Other triggers whose journals its runs may read with `journal_read` and `journal_get`, never write | `["daily-report"]` |

Each write carries its trigger's `keep`, and every runner prunes a journal by the keep its last
write carried, so a changed `keep` takes effect at the trigger's next write. `priory journal prune`
applies it at once (see [cli.md](cli.md#commands-a-run-calls)). Every runner deletes the entries
past `keep` from its own tables on its tick, and before and after it applies each write. A count
keeps the newest entries in log order. A duration compares each entry's time with the journal
clock, which every applied journal message moves to its time, by at most one day. No runner reads
its own factory or clock for this, so every runner deletes the same entries (see
[events.md](events.md#journals)).

```toml
source = "schedule"
repo = "owner/name"
at = "07:00"
workflow = "weekly-retro"

[journal]
keep = 52
reads = ["daily-report"]
```

## Errors from `priory check`

| Message | Cause |
| ------- | ----- |
| `` unknown field `<key>`, expected one of ... `` | A key no table above lists |
| `` missing field `workflow` `` | No `workflow` |
| `` label key "<key>" is not lower case letters, digits, `_`, `.` or `-` `` | A `labels` key with another character |
| `` label <key> has value "<value>": use letters, digits, `_`, `.`, `:`, `/` or `-` `` | A `labels` value that is empty or has another character |
| `<n> is not a spend cap: give dollars above zero` | A `caps` value of zero or less, or not finite |
| `` `caps` needs prices.toml, which turns the steps' tokens into dollars `` | `caps` in a factory without `prices.toml` |
| `` `max_running` is 0: give at least 1, or hold the tasks instead `` | `max_running = 0` |
| `` workflow `<name>` does not exist `` | `workflow` names no file under `workflows/` |
| `` band `<band>` is not one of <bands> `` | `band` is not a band of the factory |
| `` lane `<lane>` is not `<team>/<theme>` `` | A malformed `lane` |
| `` `decision = "intake"` needs a `[decisions.intake]` table in factory.toml `` | `decision` in a factory with no intake decision model |
| `` a person types each `priory request`, so the `cli` trigger takes no `decision` `` | `decision` in `triggers/cli.toml` |
| `` `<name>` is also defined in triggers/<name>.toml `` | `<name>.toml` and `<name>.yaml` both exist |
| `` a GitHub trigger needs `repo = "owner/name"` `` | A `github` trigger without a valid `repo`. A `schedule` trigger gets the same with `schedule` |
| `` a GitHub trigger handles `issues.labeled`, `issues.opened`, `pull_request.labeled`, `pull_request.opened`, `pull_request.comment`, `pull_request_review_comment`, `pull_request_review.submitted` or `pull_request.review_requested`, not `<on>` `` | A bad `on` |
| `` a `<on>` trigger needs `filter = { author = "<GitHub login>" }`, and takes `commenter` too `` | A comment or review trigger without `author` in its `filter`, or with another key there |
| `` a `pull_request.review_requested` trigger needs `reviewer = "<GitHub login>"` `` | No `reviewer`, or one that is not letters, digits and dashes |
| `` a `pull_request.review_requested` trigger takes no `<key>`: ... `` | `repo`, `filter` or `key` on a review request trigger. For `repo`, it adds `` ; list repositories in `repos` to start tasks only there `` |
| `` `teams` is empty: list an `org/team`, or leave `teams` out for the reviewer's own requests `` | `teams = []` on a review request trigger |
| `` `repos` is empty, so the trigger starts no task: ... `` | `repos = []` on a review request trigger |
| `` `repos` names `<repo>`: a GitHub `owner/name` `` | An entry of `repos` that is not `owner/name` |
| `` team `<team>` is not `org/team`, a GitHub organization and team slug `` | An entry of `teams` that is not an organization, a `/` and a team slug |
| `` `owner` is `<owner>`, which `[intake] github_tokens` does not name `` | An `owner` with no `github_tokens` entry, case aside |
| `` `[intake] github_tokens` has no entry for `<reviewer>`: add one, or set `owner` to the entry whose token searches `<reviewer>`'s review requests `` | A review request trigger with no token to search with, while `github_tokens` is set |
| `` `owner` is `<owner>`, but the trigger `<name>` searches `<reviewer>`'s review requests with the token of `<other>`: ... `` | Two review request triggers for one reviewer that resolve different entries |
| `` only a GitHub `pull_request.review_requested` trigger names a `reviewer` `` | `reviewer` on another trigger. `teams` gets the same with `` names `teams` ``, `owner` with `` names an `owner` ``, and `repos` with `` names `repos` `` |
| `` `filter` works only with `on = "*.labeled"`, on `label` `` | A GitHub `filter` on another event or key, except a comment or review trigger's |
| `` a GitHub trigger's `key` is `issue.number` `` | Another `key`. `pull_request.number` for a pull request event |
| `` a `linear.view` trigger, and only it, names a `view` `` | `view` missing on `linear.view`, or set on `linear` |
| `` a `linear` trigger handles `issue.created`, `issue.state_changed`, `comment.created`, not `<on>` `` | A bad `on`. `linear.view` and `linear.project` list `issue.entered`, `issue.left` |
| `` a `linear` trigger filters on `team`, `project`, `label` or `state` `` | Another `filter` key |
| `` a `linear.view` trigger takes no `filter`: its view filters `` | A `filter` on a view trigger |
| `` a `linear.project` trigger filters on `assignee` or `state` `` | Another `filter` key |
| `` a `linear.project` trigger names a `project`: its UUID or its slug id `` | No `project`, or one that is not letters, digits, `-` and `_` |
| `` only a `linear.project` trigger names a `project` `` | `project` on another source |
| `` filter `assignee` is a Linear user's id or email `` | A `linear.project` `assignee` that is neither a UUID nor an email |
| `` filter `state` lists state types: ... `` | A `linear.project` `state` that is empty or names something other than a state type |
| `` a Linear trigger's `repo` is `owner/name` `` | A malformed `repo`. Slack gets the same with `a Slack trigger's` |
| `` a Linear trigger's `key` is `issue.identifier` `` | Another `key` |
| `` a Slack trigger handles `message.posted`, not `<on>` `` | A bad `on` |
| `` a Slack trigger needs `channel = "<channel id>"` `` | No `channel` |
| `` a Slack trigger filters on `text` only `` | Another `filter` key |
| `` a Slack trigger names no `view` `` | `view` on a Slack trigger |
| `` a Slack trigger's `key` is `message.ts` `` | Another `key` |
| `` a `cloudwatch` trigger needs `[webhooks.cloudwatch]` in factory.toml: CloudWatch alarm state changes arrive only by webhook `` | A `cloudwatch` trigger in a factory without `[webhooks.cloudwatch]` |
| `` a `cloudwatch` trigger handles `alarm.state_changed`, not `<on>` `` | A bad `on` |
| `` a `cloudwatch` trigger filters on `name` or `state` or `previous_state` `` | Another `filter` key |
| `` a CloudWatch trigger's `repo` is `owner/name` `` | A malformed `repo` |
| `` a CloudWatch trigger's `key` is `alarm.arn` `` | Another `key` |
| `` a `figma` trigger needs `[webhooks.figma]` in factory.toml: Figma comments arrive only by webhook `` | A `figma` trigger in a factory without `[webhooks.figma]` |
| `` a `figma` trigger handles `file.comment_created`, not `<on>` `` | A bad `on` |
| `` a `figma` trigger filters on `file` `` | Another `filter` key |
| `` a Figma trigger's `repo` is `owner/name` `` | A malformed `repo` |
| `` a Figma trigger's `key` is `file.key` `` | Another `key` |
| `` a `sentry` trigger needs `[webhooks.sentry]` in factory.toml: Sentry events arrive only by webhook `` | A `sentry` trigger in a factory without `[webhooks.sentry]`. `honeycomb` and `intercom` get the same with their own table, and `alerts` or `conversations` |
| `` a `sentry` trigger handles `issue.created`, not `<on>` `` | A bad `on`. `honeycomb` takes `trigger.fired`, and `intercom` takes `conversation.created` |
| `` a `sentry` trigger filters on `project` or `level` `` | Another `filter` key. `honeycomb` takes `environment` or `trigger` |
| `` an `intercom` trigger takes no `filter` `` | A `filter` on an `intercom` trigger |
| `` a Sentry trigger's `repo` is `owner/name` `` | A malformed `repo`. Honeycomb and Intercom get the same with their own name |
| `` a Sentry trigger's `key` is `issue.id` `` | Another `key`. `trigger.id` for Honeycomb, `conversation.id` for Intercom |
| `` a trigger's `repo` is `owner/name` `` | A malformed `repo` on a source with no check of its own, such as `cli` |
| `` only a GitHub, Linear or Slack trigger has `backfill` `` | `backfill` on a schedule, `cli`, `sentry`, `honeycomb`, `intercom`, `cloudwatch` or `figma` trigger |
| `` only a Slack trigger names a `channel` `` | `channel` on another source |
| `` only a schedule trigger has `<key>` `` | `at`, `days`, `every`, `until`, `late`, `timezone` or `prompt` on another source |
| `` a schedule trigger needs `at = "HH:MM"` `` | A schedule without `at` |
| `` `every` is shorter than the intake's 1-minute poll `` | `every` under `1m` |
| `` `late` is under 5 minutes, so a firing the intake sees a poll late is skipped `` | `late` under `5m` |
| `` `until` is before `at`, so it never fires `` | A time-of-day `until` earlier than `at` |
| `"<text>" is not a time of day such as "09:00"` | A bad `at` |
| `"<text>" is not a day: use mon, tue, wed, thu, fri, sat or sun` | A bad entry in `days` |
| `` `days` is empty, so it never fires `` | `days = []` |
| `"<text>" is not a duration such as 90s, 15m or 2h` | A bad `every` or `late` |
| `"<text>" is not a time of day such as "18:00" or a duration such as 8h` | A bad `until` |
| `"<text>" is not a time zone such as "Europe/Paris"` | A `timezone` that is not an IANA name |
| `` `intervention = "hands-off"` needs a `lead`: the agent that answers asks in the person's place `` | `hands-off` without `lead` |
| `` `auto_answer = "low"` would answer every ask an agent makes: use `high` or `medium`, or leave it unset `` | `auto_answer = "low"` |
| `` lead `<agent>` does not exist `` | `lead` names no file under `agents/` |
| `` lead `<agent>` needs harness = "claude-code" and session = "shared" `` | A `lead` that is a Codex agent or has a `per-task` session |
| `` `[pre] argv`: <program> leaves the factory folder `` | An absolute `argv[0]`, one with `..`, or a symbolic link that resolves outside the factory folder |
| `` `[pre] argv`: <program> is not a file in the factory folder `` | `argv[0]` names no file |
| `` `[pre] argv`: <program> is not executable: chmod +x it `` | `argv[0]` is a file without an execute bit |
| `` `[pre] argv` needs a program `` | `argv = []` |
| `` `[pre] timeout` is <n>s: a pre script runs at most 60s `` | A `timeout` over `60s` |
| `` `[pre] env`: `<name>` is not a variable name `` | An `env` entry that is not letters, digits and `_`, starting with a letter or `_` |
| `` unknown variant `<value>`, expected `pass` or `drop` `` | Another `on_error` |
| `` `intent` is empty: say in one sentence the outcome the trigger exists for `` | An `intent` of only spaces |
| `` `intent` is one sentence on one line, not <n> lines `` | An `intent` that spans lines |
| `` `noop` case <n> is empty: say which case must create no ask and no write `` | An empty entry in `noop` |
| `` `keep` is <n>: keep at least 1 entry, or give a duration such as 90d `` | A `keep` count below 1 |
| `` `keep` is "<text>": give a count of entries such as 500 or a duration such as 90d `` | A `keep` string that is not a duration |
| `` `[journal] reads` lists `<name>`, which is no trigger of the factory `` | A `reads` name with no file in `triggers/` |
| `` `[journal] reads` lists `<name>` itself: its runs read their own journal already `` | A trigger that lists itself in `reads` |
