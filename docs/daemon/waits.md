# Asks, waits and checks

An ask is a question to a person, with options, a recommendation and a trade-off. A wait is the
conditions an agent names before it sleeps. Both let a task sleep with no process until an answer
or an event wakes it. The checks gate makes a task that reaches `done` wait on its pull request, so
its agent fixes what the checks find before the task ends.

## Asks and answers

The drawing follows one ask, from the agent's `ask` call to the prompt that carries the answer.
[Snoozing](desk.md#snooze) the ask is optional.

![The life of an ask, between the agent, the daemon and a person. The agent calls ask with a question, options and a recommendation, and the task sleeps with no process. The desk lists the ask in the web view, Herdr and priory desk. The person can snooze it, say for an hour, and it comes back when the time is up. The person answers with an option or a text at the ask's revision. The first answer stands, and the next run resumes the agent's session and types the answer as a prompt.](../images/diagrams/ask.svg)

`priory asks` prints each open ask: id, task, revision, question, options, then the fields of
[`ask`](../reference/tools.md#askquestion-options-recommendation-tradeoff-confidence-rationale-title-text-whatwaits-nextaction-command) and of an outside ask.
`priory answer <ask> <option-or-text> --revision <n>` sends the answer to the daemon. `--expected`
is the same flag, and `--` ends the flags, as in `priory answer --expected 2 -- cache.ship ship`.
The first answer to the ask's revision stands. Refused: an answer to another revision, a second
answer, or a text the ask does not take (see below). In a factory of several
runners, `priory answer <runner>:<ask>` answers another runner's ask through the log (see
[runners.md](runners.md#answering-another-runners-ask)).

`priory dismiss [--expected <n>] <ask>` closes an open ask with no answer. With `--expected`, a
changed question refuses it, as it refuses an answer. A dismissed ask is withdrawn: an answer to
it is refused with `ask <id> was dismissed`. An agent's ask wakes its task with one prompt:
`A person dismissed ask <id> without an answer. Continue your task.` A step's ask and a hold's
ask are refused, since they need an answer.
`priory dismiss --revision <n> [DIR] <runner>:<ask>` dismisses another runner's ask through the log
(see [runners.md](runners.md#answering-another-runners-ask)).

- A step's ask moves the task by `next[option]`, as in the table. A model step makes the task
  `ready` with that step's prompt queued.
- A step's ask also takes a note after its option, as `OPTION: NOTE`, such as
  `priory answer 12 'approved: skip the migration'`. The ask keeps the whole text as its answer, and
  the task moves by the option. The note reads `A person answered <option> on step <step>, with a
  note: <note>`, and goes where someone reads it. A model step gets it whole after its prompt. A
  human step's ask gets its first line after its question, and `stop` makes its first line the
  dropped task's reason, both with tabs as spaces. At a step with `approves`, a note on an option
  that stops the task or leads to a model step also proposes a lesson for that step (see
  [score.md](score.md#pre-review)). An option
  that leads anywhere else, such as `done`, a code step or a debate, or that runs a command, refuses a note:
  `ask 12 answered approved leads to done, which reads no note: answer approved alone`.
- A human step's ask also takes a written answer: text that is neither one of its options nor
  `OPTION: NOTE`. The ask keeps the text as its answer, and the task goes back to the
  model step it ran last in its current generation that is neither irreversible nor a debate, with `A person answered step <step> in writing: <text>` queued as that step's prompt.
  Its next run resumes that agent's session. The step's trace record has the outcome `written`.
  When the task ran no such step, the answer is refused:
  `ask 12 takes one of: approved, rejected; no earlier model step reads a written answer`.
  A written answer voids every approval of the task's current generation, so each irreversible step
  that is not `autonomous` asks again before it runs (see [tools.md](tools.md#approvals)).
- Every ask refuses a blank answer and one over 16 KiB. A human step's ask and a hold's
  ask also refuse text that looks like a mistyped option: the text, or its part before a colon,
  differs from an option only by case or whitespace, or is one word a letter or two away from an
  option of 5 letters or more.
  The error says which: `ask 12 takes one of: approved, rejected; did you mean approved?`. A plan's
  approval and a debate's pick take only their options.
- A hold's ask takes a written answer too. The hold and its ask stay open, and the text waits as
  the task's next prompt, `A person wrote on ask <id>: <text>`, which its first run after the
  release types. At a debate step, the step after the debate reads it. The text also voids the
  task's approvals, as a written answer to a step does, so a task held at an approved irreversible
  step asks again after the release. Release or drop the hold with one of its options. A dropped task never gets the
  text.
- An agent's ask queues the answer as the task's next prompt, after fixed words such as
  `Answer to ask 12 (revision 2): `, so an answer starting with `/` never runs as a slash command.
  An asleep task becomes `ready`. A task whose run has not stopped yet stays `running`, and the
  answer is typed after its `Stop`.

A `ready` task's next run resumes the session of the current step's agent and types its queued
prompts.

### Answered by auto

A task can have an `auto_answer` level, `high` or `medium`, from its trigger or its request (see
[triggers.md](../reference/triggers.md#auto_answer)). The task keeps the level it had when it was
created. The daemon answers an ask with its recommendation, in the transaction that stores it, when
all of these hold:

1. An agent's `ask` call made it, with a [`confidence`](../reference/tools.md#confidence) at or above the
   task's level. A human step's ask, a plan's ask, a hold's ask, an approval asked again at a new
   commit and an outside ask never qualify.
2. A `hands-off` lead could answer it: it runs no command, its step has no `approves`, and its
   answer cannot let an irreversible step run before a person decides again. An ask made inside an
   irreversible step also qualifies only when the step is `autonomous`: the factory grants that
   step, and a person approved any other, which an answer can steer. The workflow's shape decides
   this, never the confidence.

The answer is recorded as answered by `auto` and queued as the task's next prompt, as a person's
answer would be. The run's turn still ends, and the answer is typed after its `Stop`, so the task
holds its process for the length of a tick. The daemon appends a `factory.ask.auto_answered`
record to the trace (see [trace-schema.md](../trace-schema.md#factoryaskauto_answered)). The first
answer stands, so a person's later `priory answer` is refused.

An auto-answered ask sends no notification. It shows in `priory asks --all --json` and
`/api/asks` with `answered_by` `auto`, on the task page with its rationale, and in the desk's
[Since you looked](desk.md#since-you-looked) as `ask 14 answered "document --format" by auto
(high): the flag duplicates --format`. An ask below the level, or without a confidence, goes to the
desk as usual, and its desk item carries `confidence` and `rationale`.

The irreversible step still waits for a person, who can read the auto-answered asks before
approving it. The web view's task page lists every answered ask of the task, newest first, with
who answered it: `auto`, a session by its name, a lead agent or a person. An auto answer also shows
its confidence, its rationale, its trade-off and the question. The Herdr Task panel shows the same
answerer on each ask, and an auto answer's confidence and rationale. The first answer stands, so
a person who wants another course runs `priory overturn ASK TEXT`. It sends `TEXT` to the task as
`priory say` does, and appends a `factory.ask.overturned` record (see
[trace-schema.md](../trace-schema.md#factoryaskoverturned)), so the share of auto answers a person
overturned can be counted. The desk's Since you looked shows it as `ask 14 overturned "document
--format" by a person: keep the flag, scripts call it`. It refuses an open ask, an ask anyone but
`auto` answered, and a second overturn of one ask. `priory check --explain` lists the same
irreversible steps and paths with no human decision whatever the level.

### Autopilot

`priory autopilot on` lets the daemon answer for a while, such as a night. It covers the asks open
now and each new one. A task's own `auto_answer` acts first and stays recorded as `auto`, whatever
autopilot's level. Only a person turns it on: it is a [person verb](guard.md).

It always ends: after `--for`, at `--until`, or at the next 08:00 in `[autopilot] timezone`, and at
most 7 days later. The end is stored in the state file and read before each answer, so neither a
restart nor a stopped daemon extends it. A clock set back by more than a minute ends it. A second
`on` ends the first window and starts another.

The daemon answers an ask with its recommendation when all of these hold:

1. An agent's `ask` call made it, with a confidence at or above `--level`, `high` by default.
2. A `hands-off` lead could answer it, as [above](#answered-by-auto), at a step the workflow still has.
3. `--lane` names its task's lane, or no lane was named. A lane in use nowhere is
   [refused](../reference/cli.md).
4. Its task is not held, nor to be held after this turn.
5. It is neither snoozed nor with a lead. An ask comes back to autopilot when its snooze ends or its
   lead gives up. A new ask is answered before a lead is called.

Every other open ask stays for the person. The daemon judges each in a read transaction, and writes
only to answer it or to note a new reason. An ask whose answer is refused as it is given, such as a
batch's go, is judged again in a write transaction on each tick. Its desk row starts with `autopilot left this (<why>): `,
and its JSON carries the reason as `autopilot_left`. A pause changes nothing: an answered task goes
on as after a person's answer.

A factory can let autopilot approve plans with
[`approve_plans`](../reference/factory.md#autopilot). It then approves the plan of a task with
`intervention = "plan"`, in a workflow that the list names, when the plan is green and a person
decides again before any irreversible step. The factory's `critic` grades such a plan first, and
`priory check` refuses `approve_plans` without one. Autopilot leaves a plan the critic did not read, and one whose ask changed after it was graded.

An answer is recorded as answered by `autopilot`, with a
[`factory.ask.autopilot_answered`](../trace-schema.md#factoryaskautopilot_answered) trace record
that says why it was eligible. The first answer stands, with one exception. Until the agent gets
autopilot's answer, a person's `priory answer` on the same revision replaces it, from any machine,
and appends [`factory.ask.autopilot_replaced`](../trace-schema.md#factoryaskautopilot_replaced).
After that, the refusal names `priory say`.

`priory autopilot report` lists what a window answered and why, what it left and why, and the command
that reverses each answer. A done task with no open pull request has none, and the report says so. The report checks that a
revive's step still exists when `PRIORY_FACTORY`, or the current folder, holds the factory.
When a window ends, the daemon posts one report line to the desk.

While a window is on, the web view's Desk shows it in a banner with Turn off, which sends
[`POST /api/autopilot/off`](../reference/serve.md#writes). Off takes effect on that machine first.
When the other runners cannot be told, the banner says so and offers Tell them again.

## Waits

A wait ends with the first event that fires it. To hear every event on a resource without ending
the turn, a task subscribes instead (see `subscribe` in [tools.md](../reference/tools.md#subscribeon-and-unsubscribeon)).

`wait(on)` names one condition in `on.type`. `wait(any)` names a list of them, and the task wakes
on the first that fires. Each condition fires the wait on:

| `type`         | Fields                  | Fires on                                                                |
| -------------- | ----------------------- | ----------------------------------------------------------------------- |
| `pull_request` | `repo`, `pull_request`  | `github.pull_request.closed` for it, merged or not, or feedback on it (see below) |
| `checks`       | `repo`, `pull_request`, optional `head_sha` | `github.check_run.completed` for it, with `pending` 0, on `head_sha` if given |
| `review`       | `repo`, `pull_request`  | `github.pull_request_review.submitted` for it, or a comment on it (see below) |
| `time`         | `until`                 | the daemon's loop, once `until` has passed                              |
| `task`         | `task`                  | the daemon's loop, once that task is done, failed or dropped            |
| `linear_comment` | `issue`, such as `ENG-7` | `linear.comment.created` on that issue                               |
| `linear_state` | `issue`, `state`, such as `Done` | `linear.issue.state_changed` on that issue, with `to` equal to `state` |
| `slack_reply`  | `channel`, `thread_ts`, the `ts` of the thread's first message | `slack.thread.replied` in that thread, which the intake never publishes for its own bot |
| `disk`         | `gb`, a number above 0  | the daemon's loop, once the room's disk reading shows `gb` GB free (a GB is 1024³ bytes) |

```json
{ "on": { "type": "linear_state", "issue": "ENG-7", "state": "Done" } }
{ "on": { "type": "slack_reply", "channel": "C0123", "thread_ts": "1763500000.000100" } }
{ "any": [
  { "type": "pull_request", "repo": "owner/name", "pull_request": 57 },
  { "type": "linear_state", "issue": "ENG-7", "state": "Done" },
  { "type": "linear_state", "issue": "ENG-7", "state": "Canceled" }
] }
```

A wait on `any` stores one wait per condition, each with its own id, and replies
`waits <id>, <id> stored`. A condition that is refused refuses the whole call, and nothing is
stored. When one of them fires, the daemon withdraws the others, so a later event on their
resources fires no wait. The task still owns those resources, so a later event on one still reaches
the agent as a line of a prompt, as any event on a resource it owns does.

### Feedback on a pull request

Feedback is a review, a comment or a review thread comment on the pull request:
`github.pull_request_review.submitted`, `github.pull_request.comment` or
`github.pull_request_review_comment`. It fires a `pull_request` or `review` wait, and the checks
gate before `done`, with one line that names who said what and where. A review whose `state` is
`approved` or `dismissed` does not fire the checks gate, since it asks the agent for nothing:

```text
wait 3 fired: ana reviewed github:owner/name#57: changes_requested: Split the parser. https://github.com/owner/name/pull/57#pullrequestreview-301
wait 3 fired: ana commented on github:owner/name#57: Can you split this? https://github.com/owner/name/pull/57#issuecomment-701
wait 3 fired: ana commented on src/lib.rs:12 of github:owner/name#57: Rename this. https://github.com/owner/name/pull/57#discussion_r802
```

An item that a calibrated triage decision model sorted `nothing-to-do` fires no wait and no gate,
as an approval fires no gate. It reaches the agent with the next prompt (see
[decisions.md](decisions.md)).

The line quotes the first line of a comment or of a review's summary, when the review has one.
The event's own line follows with the whole body.

A comment on an issue or a Linear issue, or a Slack reply, that the task subscribes to fires the
checks gate the same way, so a request made while a stack waits to merge reaches the agent:

```text
wait 3 fired: Ana commented on linear:ENG-7: Also handle the empty case. https://linear.app/acme/issue/ENG-7#comment-1
```

A comment fires a wait only when its `time` is at or after the wait was stored, to the second. So
the agent's own comment, posted in the turn that stored the wait, fires nothing. An agent's review,
`agent: true`, obeys the same rule: GitHub wraps each reply in a thread in one. Any other review
fires at any time. The intake publishes no bot's comment (see [pull-requests.md](../intake/pull-requests.md)).

### An ask beside a wait

An agent can call `ask` and `wait` in the same turn, in either order. The task sleeps until the
answer or a condition comes:

- An answer or a dismiss withdraws the run's open waits.
- A wait that fires withdraws the run's other waits and wakes the task, but the ask stays open.
  The woken prompt adds `ask <id> is still open: a person's answer comes as a later prompt; call
  ask again to replace it`. The woken run takes the ask over when it calls `wait` or ends its turn,
  so a later `priory answer` wakes the task again.

Only these events withdraw an open ask: a person's answer or dismiss, a later run's `ask`,
`consult` or `position`, the task's end, and a revive. A run's `result`, `hand_over` or `compact`
is refused while the ask is open.

While an answer or a fired wait of the run sits in a queued prompt, a new `ask` or `wait` is
refused: the agent ends its turn and reads it first.

### Why an ask or wait was withdrawn

A withdrawn ask or wait keeps `withdrawn` set to 1, names why in `withdrawn_reason` and when in
`withdrawn_at`. `priory asks --json`, `/api/asks` and `priory task <id> --json` show both. An ask or
wait that is asked or set again clears all three. Schema 71 filled `withdrawn_at` for older asks
from their withdrawal log, and left it null for older waits, which have none. The reason is one of:

| Reason | On | What withdrew it |
| ------ | -- | ---------------- |
| `dismissed` | ask, wait | A person dismissed the ask. Its run's open waits go with it |
| `answered-elsewhere` | wait | A person answered the ask of the wait's run |
| `sibling-fired` | ask, wait | Another wait of the same run fired first, or another gate of the stack fired. Asks get it only on rows from before a firing kept the ask open |
| `moved-on` | ask, wait | A later run of the task called `ask`, `consult` or `position`, which withdraw earlier asks and agent waits, or `result`, `hand_over` or `compact`, which withdraw earlier agent waits and are refused while an earlier ask is open, or `wait`, which withdraws earlier agent waits and takes the earlier asks over. No other tool withdraws either |
| `task-ended` | ask | The task was dropped, done or failed. Schema 126 also withdraws the open asks of tasks that ended before it |
| `revived` | ask, wait | A person revived the task, or feedback reopened it, as its next generation. Since schema 126 only waits get it: an ask closes as `task-ended` when its task ends |
| `predecessor-revived` | ask | A person revived the task that a batch entry's condition waits on, so the condition waits again |
| `asked` | wait | The daemon asked a person about the task's stack, a fix that failed the same way or checks that stayed pending, which ends its gates |

State files before schema 58 kept the reason as a number in `withdrawn`. The upgrade names it: -1
is `dismissed`, -2 `sibling-fired`, 0 `moved-on` and a generation `revived`. A wait withdrawn by an
answer, a dismiss or a stack ask before then also held -2. Schema 64 corrects those where the state
shows it: a wait whose run had no fired wait becomes `dismissed` when its run's ask was dismissed,
else `answered-elsewhere` when that ask was answered. A checks gate of a task none of whose gates
ever fired becomes `asked`. Any other old -2 wait still reads `sibling-fired`.

A Linear or Slack condition makes the task own `linear:<issue>` or `slack:<channel>:<thread_ts>`, as
a pull request condition does, and is refused when another active task owns it. It stores the time
of the agent's last prompt. The wait also takes the events on its resource from then on that the
daemon ignored because no task owned it. A `linear_state` event at or after that time, to the
second, fires the wait. A `linear_comment` or `slack_reply` event fires it only when its `time` is
at or after the wait was stored, as a pull request comment does. So the agent's own question,
posted in the turn that stored the wait, neither fires it nor withdraws the ask beside it. A person's
reply posted in that same turn fires nothing either: the agent reads it in its next prompt. The
intake watches the issue or thread from then on, as `docs/intake/watches.md` describes.

`until` is an RFC 3339 instant, or a duration such as `30 seconds`, `5 minutes` or `2 hours`: an
SQLite date modifier that Priory adds to the time of the call. An unknown type or missing field is
refused, and nothing is stored. A pull request condition makes the task own the pull request, and is
refused when another active task already owns it.

The intake publishes one `github.check_run.completed` per check run, only once it completed, so the
daemon cannot count runs it has not seen. The intake reads every check run on the head commit in the
same poll, so each check event carries `pending`: how many of them had not completed then. "Every
check run has completed" is a check event with `pending` 0. Two runs that complete between two polls
both carry 0: the first fires the wait, and the second is kept. A check run GitHub has not created
yet is not counted. A pull request with no check runs never fires a checks wait. A checks wait
without `head_sha` takes a check event on any head, so a late event for an older head can fire it.
Over 100 check runs and statuses on a commit keep `pending` above 0, so such a pull request never
fires a checks wait.

When the wait is stored, the daemon checks the events the task kept since the agent's last prompt:
those not typed yet and on which no wait fired. The first one that satisfies the wait fires it at
once, and the time and task conditions are checked at once too. The daemon also reads the current
state of two conditions. Each read runs on a thread of its own once the wait is stored, so a slow
read never holds the daemon's loop or the tool call:

| Condition | Read | Fires when | Line |
| --------- | ---- | ---------- | ---- |
| `linear_state` | the issue's state, through the intake's Linear GraphQL transport (`curl`, 10 second connect and 60 second total timeout), only when the daemon has `LINEAR_API_KEY` | the state equals `state` | `wait <id> fired: <issue> is already <state>` |
| `pull_request` | `gh pr view <number> -R <repo> --json state`, under the factory's command timeout | the pull request is merged or closed | `wait <id> fired: <pull request> is already merged`, or `closed` |

So a wait on a Linear blocker that is already Done wakes the task within a second or two of the
call, and a person's answer or another condition that came first still wins. A read that fails
leaves the wait open and logs `cannot read the current state of wait <id>` on the daemon's stderr.
The daemon reads that wait again 30 seconds after the failed read started, until a read succeeds
or the wait ends. It starts no new read of a wait while one still runs. It reads each other open
wait once per start. The other conditions
are events, such as a comment or a review, with no current state to read. The run then does not sleep: the
event is typed after its `Stop`. A disk wait is checked at the next tick. Each tick measures the disk
with the room's reading, `df` on `PRIORY_HOME`, only while a disk wait is open.

A wait that fires queues one prompt ahead of the task's other queued prompts: the event's line. For
time, task and disk waits, it is `wait <id> fired: <until> passed`, `wait <id> fired: task <id> is <state>` or `wait <id> fired: <N> GB of disk free`. Then a line for each event the task kept while it slept. A wait fires in any active state. An asleep task becomes `ready`, and its next run resumes the session of its step's agent with that prompt. A ready, blocked or held task keeps its state, and its next run gets that prompt. An event that does not satisfy the wait stays kept until the wake.

A check event also carries `failing`: how many of the completed check runs on the head commit had a
conclusion other than `success`, `neutral` or `skipped` in the same poll. Neither count holds a run
that a newer run of the same check [superseded](../intake/pull-requests.md#superseded-runs).

`priory waits` prints each open wait: id, task, run, kind, what it waits on, such as `50.0 GB free`
for a disk wait, and when it was stored.

## Done and checks

A task owns a pull request when its `open-pr` opened it, when one of its waits named it, when an
event it kept or that woke it comes from a pull request on its branch, or when a pull request event
created it. An opened one comes first, then a waited one, then the latest from its branch. When such a task reaches
`done`, by a result, an answer or an action, it is not done yet. The daemon stores its own checks
wait on that pull request, pinned to the `commit` of the task's latest result, else to the commit
that `open-pr` pushed after that result. The task sleeps with no process, at that result's step, so
the agent that made it fixes what the checks find. A task with neither commit is blocked instead.
A task with no result at all changed nothing, such as a runbook a pull request label started, so it
is done with no gate.

A later run supersedes a red check at the same commit: one with a higher check run id, and the same
app, name and `origin`, unless it is `skipped` or `neutral`
([pull-requests.md](../intake/pull-requests.md#superseded-runs)).

The daemon judges this wait on every event the inbox kept, ignored or woke a task on about the pull
request. That includes events the agent already read, such as a check that woke it through a
subscription, and those an earlier task kept. It judges when it stores the
wait and at each new event:

| Condition                                                                           | Effect                                 |
| ----------------------------------------------------------------------------------- | -------------------------------------- |
| The new event is feedback on the pull request (see [Feedback on a pull request](#feedback-on-a-pull-request)) | wakes the agent with the feedback's line |
| The newest event is `github.pull_request.closed` with `merged` true                 | marks the task done and starts no run  |
| The newest event is `github.pull_request.closed` without `merged` true              | wakes the agent: `wait <id> fired: <pull request> closed without a merge`, or `closed, and GitHub no longer says whether it merged` when `merged` is null |
| Else, the newest event names another head and came after the result              | wakes the agent: `wait <id> fired: the head of <pull request> moved to <sha>, away from your result's commit <commit>` |
| Else, the newest event names another head and came before the result             | the task sleeps on, since a later event tells whether the head is the commit |
| Else, the newest check at the commit is red, or counts `failing` and a red check at the commit was seen, and no later run superseded that red one | wakes the agent with that red check: `wait <id> fired: check <name> at <commit> concluded <conclusion> <url>`, or asks a person when the fix failed the same way (see [A fix that fails the same way](#a-fix-that-fails-the-same-way)) |
| Else, the newest check at the commit has `pending` 0 and `failing` 0             | marks the task done and starts no run  |
| Else, no check at the commit, and the newest `github.pull_request.check_runs` snapshot at it has `runs` 0 | marks the task done and starts no run  |
| Otherwise                                                                           | the task sleeps on, until `ci_timeout` asks a person (see [Checks that stay pending](#checks-that-stay-pending)) |

Green checks wait for a person's `say`. The gate stays open while a run that a `say` was typed into
is in a turn, or while a `say` waits to be typed into a run the task has or is about to start. A
turn that no `say` started holds nothing. Once the hold ends, however the run's turn ended (a
`Stop`, a crash, a timeout or a hold), the daemon judges the gate again within one tick. That marks
the task done, ends any live run as `done` and kills its session.

A merge marks the task done at once. When a `say` was still unread then, the task's reason reads
`done with a say no run read: TEXT`, and TEXT stays queued.

Each wake line is followed by the event's own line, unless a queued prompt already carries it. The
woken agent can fix the failure and send a new result, which stores a new checks wait at its new
commit. Old-commit checks that finish before that result are history, so they do not count as a
moved head. One that the intake reports after the result does, since the daemon cannot tell it from
a head moved back.

The `result` tool refuses an outcome that leads to `done`, or to a step with `after = "merged"`,
without `commit` when the task owns a pull request that has not merged yet.

It also refuses a `commit` that belongs to another pull request. The intake must have seen the
commit as the head of another pull request and never as the head of the gated one, and it must know
another head for the gated one. A stack's gated pull request is its top. The refusal names the
commit, the gated pull request, its head and the other pull request. The agent then sends the commit
it pushed to the gated pull request, or sends the result again once the intake sees that push. The
inbox's head can be older than the push, so the refusal never tells the agent to copy it. Without
the refusal, the gate would wait for checks at a commit no event of its pull request carries, until
`ci_timeout` asks a person.

A commit the intake has not seen on any pull request passes, since the agent may have pushed it a
moment before the intake heard the push. The gate then waits for the head to reach it. The check
reads only the inbox, so the `result` tool needs no network.

A step with `after = "merged"` stores the same gates when the task reaches it. Green checks then
leave the task asleep, and the merge that would mark it done enters that step instead. When a
person's `say` started a run while the task slept, the merge moves that run as a result would: it
carries on into a model step of the same agent, and otherwise ends and its session is killed. See
[Steps after the merge](../reference/workflows.md#steps-after-the-merge).

### A fix that fails the same way

A red check that would wake the agent asks a person instead when the fix failed the same way as
the commit before it. A loop that changes nothing then stops after one wasted fix, not when a
[spend cap](spend.md) runs out.

The signature of a failure is the set of red checks at the commit, each as its name and
conclusion, such as `lint (failure)`. The daemon compares it with the signature of the red check
that fired the task's previous gate on the same pull request, counting only the events up to that
firing. When both match, the daemon does not wake the agent. It ends the task's gates and puts an
agent ask on the desk, named `ci-fix-exhausted-<task>-<wait>`, where `<wait>` is the gate that
turned red:

| Field | Value |
| ----- | ----- |
| `title` | `ci-fix-exhausted: lint (failure)` |
| `question` | `The worker's fix at fed0000 failed the same checks as def0000 before it: lint (failure). What should the worker do?` |
| `options` | `try again`, `stop` |

The task sleeps with no process. The answer wakes the agent as any answer does. Its next `done`
stores fresh gates, and a red check there wakes the agent again even with the same signature,
since the gate before it ended on the ask and fired on nothing. So each answer buys one more fix.

The rule holds for a fix at the same commit too. A result that names a commit whose checks already
failed would otherwise wake the agent again at once.

Known limits:

- A check event carries no error text, so a fix that changes which test fails inside one job still
  matches. The person answers `try again`.
- A gate that fired on feedback or a moved head breaks the streak, as does a revive.
- A failing `priory gate` in the agent's pane is not bounded this way. See the
  [circuit breaker note](../design/circuit-breaker.md).

### Checks that stay pending

A done gate whose checks are not green after the factory's `ci_timeout`, 1 hour by default, ends
and asks a person. A check that never finishes then costs one wait, not a task asleep forever.

The daemon measures the time from when it stored the gate. Each tick, it takes every open gate of
an active task that is older than `ci_timeout` and whose checks are not green. It ends the task's
gates and puts an agent ask on the desk, named `ci-timeout-<task>-<wait>`, as
[A fix that fails the same way](#a-fix-that-fails-the-same-way) does:

| Field | Value |
| ----- | ----- |
| `title` | `ci-timeout: github:owner/repo#7 at abc0000` |
| `question` | `The checks of github:owner/repo#7 at abc0000 are still pending after 1h. What should the worker do?` |
| `options` | `try again`, `stop` |

A gate with no check at all counts as pending. A gate that stays open on green checks while its
task waits for the merge does not time out. A daemon older than `ci_timeout` did not record that a
gate's checks were green, so the daemon judges such a gate again from its stored events before it
asks. The answer wakes the agent as any answer does. Its next
`done` stores a fresh gate, which waits `ci_timeout` again. So each answer buys one more wait.

Known limits:

- A stack's gates time out on their own. The first one to time out ends the task's other gates.
- A lower pull request of a stack has no pinned commit, so its ask names no commit.

### A stack of pull requests

When the task's [stack](routing.md#stacks) holds two or more pull requests, the daemon stores one
checks wait per open pull request of the stack instead. The top one is pinned to the commit as
above. A lower one is judged at its newest head, since a restack moves it, so its head never counts
as moved. A stack with a pull request closed without a merge that no person decided on asks first,
as below, and stores no gate. A stack with no open pull request left is done at once. Each wait is
judged only on events of its own pull request, as in the table above, with these differences:

| Condition | Effect |
| --------- | ------ |
| Green checks at the head | the task sleeps on: a stack is done only once every pull request merged. When this makes every open gate of the stack green, the daemon posts one report from `priory`: `the stack of task 1 (github:owner/repo#42) is green: merge #57 first`, naming the lowest open pull request |
| `github.pull_request.closed` with `merged` true, and every pull request of the stack merged | marks the task done and starts no run |
| `github.pull_request.closed` with `merged` true, and open pull requests above it | wakes the agent: `#57 merged; rebase #58 and #59 onto main`, where `main` is the merged pull request's base |
| `github.pull_request.closed` with `merged` true, and none open above it | the task sleeps on |
| Feedback on a pull request of the stack that already merged | fires the lowest open gate, with the feedback's line, such as `wait 3 fired: ana commented on github:owner/name#57 (#57, 1 of 3): This drops the BOM.`, since the merged pull request has no gate left to fire |
| `github.pull_request.closed` without `merged` true | asks a person, see below. Once they answered, it wakes the agent as in the table above |
| The bottom pull request's base is no longer the branch it was opened or claimed on | asks a person, see below. A stacked batch entry's bottom retargeted onto its parent's base is expected, and asks no one (see [batches.md](batches.md#the-waiting-condition-and-stacked-entries)) |

The two asks are a person's to answer, since only they know where the stack should land. Each is
an agent ask on the task with the options `restack onto <base>` and `stop`, where `<base>` is the
base of the closed or retargeted pull request. Each is named so that a repeated event never asks
twice: `stack-<task>-closed-<number>` and `stack-<task>-retargeted-<number>`. For example: `#57 (1
of 3) closed without a merge, and #58 and #59 are based on it. What should the worker do?` The ask
ends the task's gates. The answer wakes the agent as any answer does, and its next `done` stores
fresh gates. A person's answer stands: a later event about the same pull request asks nothing
again. A dismissal does not stand: when the same pull request still needs a decision at the next
`done` or gate event, the ask comes back as its next revision. So does an ask that a revive or
reopen withdrew.

A pull request that replaces a closed one on the same branch takes its place in the stack, and a
pull request that is open again after a close is open in the stack again.

When one gate wakes the agent, the task's other gates end with it. A lower pull request that merges
while the task runs or sleeps on its own wait reaches it as the close event's line, with its place in
the stack, not as the restack line.

Known limits:

- Priory reads no branch protection, so every check run reported for the head counts as required.
  Commit statuses are not check runs and do not count.
- A head with no check runs finishes the task only once the intake publishes its snapshot: at least
  5 minutes after the pull request's last update, and later when polls fail. A check run that appears
  after the task finished does not count.
- A head pushed again after it had a snapshot with `runs` 0 reuses that snapshot, so a result at
  that head can finish the task within the grace period.
- An agent's own checks wait does not fire on `github.pull_request.check_runs`. Only the done gate
  takes it.
- A check event from an intake older than `failing` cannot mark a task done.
- A check event from an intake older than `origin` names no workflow, so any later run of the same app
  and name that also has none supersedes it. Its `failing` may count superseded runs. Such a commit
  neither wakes the agent nor marks the task done, until a later check, a push or the merge.
- A later check with an `origin` supersedes no red check without one. When it counts `failing`, the
  agent wakes, and the wake can name a red check that a rerun already passed.
- The `origin` of a check can change at one commit (see
  [Superseded runs](../intake/pull-requests.md#superseded-runs)). The older red check then counts as not
  superseded, with the same effect.
- Two watched pull requests with one head keep waking their agents on a red check that a rerun in another
  check suite passed (see [Superseded runs](../intake/pull-requests.md#superseded-runs)).
- The task's page lists an old red check stored without an `origin` beside its new green, until the next push.
- Feedback after the task is done reopens it instead (see
  [routing.md](routing.md#feedback-reopens-a-done-task)).
