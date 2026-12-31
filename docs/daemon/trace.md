# Trace

The trace is the factory's history of what each step did and cost. The reports, costs, grades and
labels on this page read it, and the daemon can export its step records as OpenTelemetry spans.

The daemon appends one `factory.step.ended` record per step end, in the transaction that moves the
task on. A model step ends with its run's result, a human step with its answer, a code step with
its action's status (the record's `outcome`). A run that ends otherwise, such as blocked, lost or
cancelled, ends no step and appends no record. Other records mark a repair
([health.md](health.md#repair)), a reopen
([routing.md](routing.md#feedback-reopens-a-done-task)), an outcome label, a gate
([tools.md](tools.md#proofs)), a score ([score.md](score.md)) and a debate turn
([debates.md](debates.md#cost)). [The trace schema](../trace-schema.md) defines every record and
field. `priory report` reads only `factory.step.ended`.

Records live in the `trace` table of the state file, one CloudEvents JSON object per row, and
`priory trace` prints them oldest first. The event log is herdr-bus's, but a bus write could not
commit with the state change it describes, so a crash between them would lose a record or write it
twice. A row commits with the move, and the exporter publishes rows later.

A record's `started` is when the task entered the step, so it includes the time the task waited
for a run. `factory_revision` names the last commit that changed the factory's folder, even with
uncommitted changes.

## Tokens

A model step's `tokens` come from the harness's session file, the file that the hooks'
`transcript_path` names. A run records the file and its length at `SessionStart`, since a resumed
session's file already holds earlier runs' turns. At each `Stop`, the daemon reads the lines added
since and adds each assistant message's usage to the task's current step. Claude writes a message
once per content block, so a message id counts once. A run the daemon blocks or finds lost is read
as it ends, since a resume carries on the same step. Entering a step starts its count again. No
assistant message read means no `tokens`. An unreadable transcript keeps its offset, so the next
read counts its turns once.

Claude names how many of a message's cache writes the cache keeps for 1 hour, not 5 minutes.
Those count in `cache_write` and again in `cache_write_1h`, which a step's `tokens` holds only when
it is above zero, so a price can tell the two apart.

Claude Code writes each subagent's turns to its own file, `agent-<id>.jsonl` in the folder
`<session>/subagents/` beside the transcript. It writes the agents of a Workflow one level deeper,
in `<session>/subagents/workflows/<workflow-run-id>/`. Each read reads the files of both folders
too, and no deeper, each from its own offset. The run keeps that offset by file name for a direct
file, and by `workflows/<workflow-run-id>/<file name>` for a Workflow's file, so two Workflows'
files of the same name keep apart. The files there at `SessionStart` belong to earlier runs,
so the run starts each one at its end. A subagent's turns on the step's model add to the step's
`tokens`. Turns on another model go into a
[`factory.subagent.called`](../trace-schema.md#factorysubagentcalled) record, one per model each
read, so each is priced at its own model. A `subagents`, `workflows` or Workflow folder that is a
symlink, and a file in one that is a symlink, count nothing. A run that started before Priory read
subagent files counts the turns written after its next read. So does a run that started before
Priory read a Workflow's files: its first read after the upgrade starts each of them at its end.

Claude Code also calls its model outside any turn: to compact the session, to write a recap, and
to read a page for its web tools. A recent Claude Code writes those side calls to
`<session>/subagents/model-calls/calls.jsonl.record`, a format it does not document. A call is a
`model_call` attachment line with `sent`, which names the call's model in `sent.model`, then a
line below it, then one with `came`, which holds the call's `requestId`. Each line's
`parentUuid` names the line above it. Each read reads that file too, from the offset the run keeps
under `model-calls/calls.jsonl.record`, and counts each `came` with a `usage` once by its
`requestId`, at the model of its `sent`. Only a compaction's `came` holds a `usage` today: a
recap's and a web read's hold a `requestId` and a `stop_reason` and no `usage`, so they count
nothing and stay out of spend. They will count once Claude Code writes their usage. Any `came`
answers its `sent`, and a read stops before a `sent` that no `came` follows yet, so the next read
finds the call whole. A `sent` that never gets its `came` counts nothing, and a
`came` whose `sent` lies before the read counts on the step's model. A line of another shape
counts nothing and stops nothing. Side calls on the step's model add to the step's `tokens`, and
those on another model go into a `factory.subagent.called` record, as a subagent's turns do. They
never change the session's context or the step's model. A `model-calls` folder or file that is a
symlink counts nothing. A run that started before Priory read side calls starts that file at its
end on its first read after the upgrade.

A Codex session file holds a `token_count` event after each model call. The daemon adds each
event's `last_token_usage`, and counts an event that repeats the previous cumulative usage once.
Codex counts cached input inside `input_tokens`, so Priory records `input_tokens` less
`cached_input_tokens` as `input`, and `cached_input_tokens` as `cache_read`. The model is the
latest `turn_context` line's `model`. The shape of Codex's lines comes from Codex's source, not from
a run of real Codex.

A step using two models, such as an agent whose model changed between runs, records the last one,
and `--cost` prices all its tokens at that model's price. A debate is the exception: each turn's
record carries its own model.

## OpenTelemetry export

The daemon can send its `factory.step.ended` and reload records to an OTLP/HTTP endpoint as spans.
It is off until [`[telemetry] otlp`](../reference/factory.md#telemetry) names the endpoint. A
backend's key goes in the headers that `headers_env` names. The daemon reads them once when it
starts and writes them to `otlp-headers` in its home, readable by its user only, so no value shows
in the process list, the daemon's log or the trace. To set up a backend, see
[How to send traces to an OpenTelemetry backend](../sending-traces-to-opentelemetry.md).

A task is one trace. Each generation has a root span named `task <key>`, from its creation to its
end, and a revive or a reopen starts the next root span in the same trace. A model step's run is a
span named `invoke_agent <agent>` under the root, from the run's start to the step's end, and the
step is a span under it. A human or code step has no run, so its span is a child of the root. A run
that ended with no step is a span under the root, with `priory.run.ended_as` naming how it ended.
A [consult](tools.md#consulting-an-investigator) is a span named `consult <investigator>` under the
span of the step that asked, from the question to the report. It is sent with that step's span:
the step cannot end while its consult is open, so the consult has ended by then. A step visited
twice gets only the consults asked during its own visit. A step that ends twice in one visit, as a
blocked task that stays at its step can, sends each consult once, under the first record after it
was asked.
An OTLP span is immutable once sent, so the root span, and the spans of runs that ended no step,
are sent when the task reaches `done`, `failed` or `dropped`. The ids derive from the record's
`source` and the task, run or record id, so sending a record again gives the same ids. Each
`factory.config.reloaded` and `factory.config.refused` record ([reload.md](reload.md)) is a span
alone in a trace of its own, at the record's time.

| Span | Attributes |
| ---- | ---------- |
| root | `priory.task.id`, `priory.key`, `priory.workflow`, `priory.lane`, `priory.band`, `priory.grade`, `priory.state` (the final state) and `priory.generation`, as they stand when it is sent |
| run | `priory.task.id`, `priory.run.id`, `priory.step`, `priory.lane`, `gen_ai.operation.name` (`invoke_agent`), `gen_ai.agent.name` and `gen_ai.request.model`; `priory.run.ended_as` (`cancelled`, `lost` or `blocked`) instead of the model for a run of no step |
| step | `priory.task.id`, `priory.run.id`, `priory.step`, `priory.lane`, `priory.outcome`, `priory.grade`, `priory.workflow`, `priory.key`, `priory.generation`, `priory.decider`, `priory.effect` and `priory.harness`, the record's fields of the same name; `gen_ai.request.model`; `gen_ai.usage.input_tokens` (`input`, `cache_read` and `cache_write` together), `gen_ai.usage.output_tokens`, `gen_ai.usage.cache_read.input_tokens` and `gen_ai.usage.cache_creation.input_tokens` |
| consult | `priory.task.id`, `priory.run.id` and `priory.step` of the step that asked; `priory.consult.id`, `priory.consult.investigator`, `priory.consult.outcome`, `priory.consult.investigation` (the investigator's task id), `priory.consult.reused` (`true` when it reused a stored report, and then it has no `priory.consult.investigation`) and `priory.cost_usd` when the consult has a cost |
| reload | `priory.factory.revision`, `priory.reload.restart_only` and `priory.reload.problems`, one item per line, absent when empty |
| resource | `service.name` (`priory`), `priory.factory` and `host.name` |

Each tick, the daemon sends up to 200 records and 200 task ends past the endpoint's cursors in one
request, through `curl`, and moves on without waiting. `curl` gives up after `command_timeout`. The
cursors, in the state file's `exports` table, move once the endpoint answers with a 2xx status, so
a restart resends nothing it saw accepted. Any other answer, or no answer, is logged and the batch
is tried again 5 seconds later. A 4xx other than 408 and 429 is the exception: OTLP says such a
request will never be accepted, so the daemon logs it and skips the batch. A new endpoint starts
from the first record.

Before each send starts, the daemon records the batch's upper cursors and counts the send, in the
`export_sends` table. A daemon that stops while `curl` runs never sees the send end, so its next start sends
that same batch again, with no records that landed since. A send whose failure the daemon saw does
not count, so ordinary failures retry for as long as they last. After 3 sends that no daemon saw
end, the daemon logs that it gave up and skips the batch. In the same transaction it posts a
`priory` report on the [desk](desk.md#reports) that names the endpoint and the last trace record
skipped, since the collector now lacks those spans. While that report is unread, a later skip to
the same endpoint posts no other, and the next batch the endpoint accepts marks it read. A daemon that restarts in a loop then sends
each batch at most 3 times, where it used to send it once per restart.

Each harness process gets `OTEL_RESOURCE_ATTRIBUTES` with `priory.task.id` and `priory.run.id`,
after the daemon's own value when it has one. A harness that exports its own telemetry, such as
Claude Code with `CLAUDE_CODE_ENABLE_TELEMETRY`, then tags it with the same ids. A run does not get
the variable `headers_env` names, so such a harness gets its headers through a secret its agent
names ([secrets.md](secrets.md#the-factorys-own-secrets)). A process lives as
long as its first run's agent keeps the task, so a run carried into the next step keeps the id of
the run that started it.

Known limits: a daemon that stops after `curl` succeeded but before its next tick sends that batch
again, with the same ids, up to 3 times in all. A daemon that stops 3 times after it recorded a
send but before `curl` started skips a batch it never sent. A 2xx whose body names rejected spans
counts as accepted.
`factory.task.repaired` and `factory.handler.called` records are not exported. A consult whose
asking step never writes `factory.step.ended`, such as one withdrawn when its task was cancelled,
makes no span, and neither does a person's consult, which has no asking step. An active task's
spans name a root that arrives later. A root span's id uses the daemon's current factory name and
host name, so renaming either during a task leaves the root with another id than its children name.

## Reports

`priory report --workflow <name>` prints, per step, each outcome with its count, the visits that
reached the step, and its rate:

```
step	outcome	count	reached	rate
review	approved	1	2	50.0%
review	changes	1	2	50.0%
```

A visit reaches its step when it ends there or while an active task sits at it, so outcome rates for
a step with tasks in progress add up to under 100 %. `--since` takes an RFC 3339 instant or a
duration such as `7 days` (the default), `36h` or `P2W`, counted back from now; it refuses any other
text. `--by lane` splits counts by the task's current lane, and does not combine with `--cost`.

When the factory's [pre-review](score.md#pre-review) sent results back in the window, a second
table follows after a blank line, per approval step:

```
step	sent_back	approved_unchanged
approve-pr	3	1
```

- `sent_back` counts the results the pre-review sent back, each an ask the person did not get.
- `approved_unchanged` counts those whose task's next approval at that step named the commit the
  branch had at the refusal: the person approved what the pre-review refused. A refusal with no
  known commit never counts here.

It reads `factory.result.sent_back` records, and `--by lane` splits it too.

`--cost` prints each task's tokens and cost instead, per step, then in total. It counts model
steps, debate turns, subagent calls (under their step and model), handler calls (step `handler`)
and summarizer calls (step `summarizer`).
Prices come from `prices.toml` in the factory folder: one table per model, named as the records
name it, with dollars per million tokens of `input`, `output`, `cache_read` and `cache_write`, and
optionally `cache_write_1h` ([factory.md](../reference/factory.md#caps)).
A model with no price keeps its tokens, and its cost and its task's total read
`price missing for <model>`. A model step with no `tokens` reads `tokens unknown`. Prices apply at
report time, so a changed price changes past costs too.

## Costs

`priory costs` prints what the factory spent in the current window against the window before it,
then each day, then the current window split by one dimension, then each scorer's verdicts by the
same split:

```
period	since	until	cost	notes	merges
current	2026-11-15T23:00:00.000Z	2026-11-17T11:00:00.000Z	$2.000000	-	1
previous	2026-11-08T23:00:00.000Z	2026-11-15T23:00:00.000Z	$5.000000	-	1

day	cost	notes	merges	added	deleted	done	dropped	requested	per_1k_added
2026-11-16	$2.000000	lines unknown for 1 merge	2	200	40	2	1	3	$10.000000

workflow	cost	notes
implement	$2.000000	-

workflow	scorer	pass	fail	error	not_applicable
implement	gate	11	3	1	0
```

It reads and prices the same records as `report --cost`, plus the costs other runners sent.

- In a factory with [runner files](runners.md), each runner sends a `priory.step.cost` message for
  each priced record it writes, under the record's own id
  ([events.md](../reference/events.md#priorystepcost)). Every machine keeps it in its `inbox`, and
  `priory costs` counts those rows with its own trace, priced with its own `prices.toml`. So a
  [view-only machine](runners.md#a-machine-that-only-views) counts every runner, and a runner
  counts each of its own records once, since it skips each row whose id is in its trace.
- A cost message counts at its record's `time`, for its window and its day, not when it was sent.
- The first ticks of a daemon that runs as a runner on a build with cost messages send each
  earlier priced record, 200 a tick, oldest first. That covers the records a lone daemon wrote
  before a second runner joined, since it sends no cost while its factory has one runner. A machine that upgrades after another runner sent them counts them
  too: a build before cost messages kept each one in its `inbox` as `ignored`.
- A runner on a build before cost messages sends none, so its costs show on its own machine only.
- A runner that is away, its lease over, may hold costs it has not sent. So each local day after
  the day of its `last_cost`, up to today, is unknown, not zero: the day names it in `missing`, and
  each window names it too. A runner with no `last_cost` lacks every day while it is away. This
  machine's runner, and a runner whose lease holds, lack no day. A day before `last_cost` with no
  record from the runner is a real zero. Once the runner is back and its messages arrive, its
  days fill in. A runner on a build before cost messages reads unknown while away and zero while
  live.
- `--machine RUNNER` counts only that runner's records: this machine's trace for its own runner,
  else the runner's cost messages. It counts the merges of that runner's tasks too. Only this
  machine knows its tasks ended and requested, so another runner's `done`, `dropped` and
  `requested` read `-`, and `null` in `--json`. An unknown day of one machine has a null cost,
  never `$0`.

- Without `--since`, the current window starts this Monday at 00:00 local time (`TZ`) and ends
  now, and the previous window is the week before. With `--since`, which must start before now,
  the previous window has the current one's length and ends where it starts.
- Days are local dates. A day appears once it has a record, a merge, or a task that ended or was requested.
- `--by` defaults to `workflow`. `task` reads the task's key, so a task that ran on two runners
  sums into one row, and the split keeps the 20 costliest tasks by dollars, costliest first, with
  each one's title and runners, then one row for the other tasks. `agent` reads `handler` or `summarizer` for those calls, and
  `lane` is the lane the task has now. Another runner's record keeps the lane its task had when
  the record committed. A record with no `machine` reads its runner's name, and any other record
  with no value reads `-`.
- A `notes` cell names what has no cost, such as `price missing for m2: 1500 tokens` or
  `tokens unknown for 1 record`. A row whose records were all unpriced or had no tokens costs `-`,
  never `$0`.
- `merges` counts the pull requests whose stored `github.pull_request.closed` event says they
  merged, when a task owns the pull request or its head branch. A pull request counts once, on the
  local day of its first merged close, and only once its webhook or poll stored that event. A pull
  request a task only subscribed to does not count. The split has no merges.
- A day's `added` and `deleted` sum the lines of its merges, as [the sweep](#lines-merged) counted
  them. A day whose merges all have unknown lines reads `-`, and `null` in `--json`, never 0.
  When only some are unknown, the day sums the others, and its `notes` cell says
  `lines unknown for N merges`.
- A day lists its first 3 merges with their titles in `--json`, and counts the others. A merge's
  title is its close event's, else its task's, else the request another runner claimed, as
  History names it.
- A title is agent or issue text. The server sends its first line, without control characters,
  cut to 120 characters.
- `per_1k_added` divides the day's cost by its known lines added, per 1,000. It reads `-` when the
  day has no known line added or no cost. Its cost covers every merge of the day, so a day with
  unknown lines reads high: the note says so.
- `done` and `dropped` count this machine's tasks that ended so that day, once per time each
  ended. `requested` counts the tasks this machine created or restarted that day. Another
  runner's tasks count on that runner only.
- Nothing records the queue at the end of a day, so the table shows none. It would take a sweep
  that writes the runnable and held tasks at its first tick of each local day.
- The scores table counts each run's latest score by each scorer in the window. A score takes its
  run's agent and model.

### Lines merged

Each sweep counts the lines of up to 200 merged pull requests, newest first, in Priory's clone of
their repository, after it fetches the clones of the worktrees it judges. It costs no API call. It
counts for at most 2 minutes after its first merge, stores what it counted in one write, and the
next sweep goes on from there.

- It counts a merge `merges` counts, from the `merge_commit` of its stored close event. It
  diffs that commit against its first parent, so it counts a squash merge or a merge commit whole.
  A rebase merge counts only its last commit.
- It leaves out each file the `.gitattributes` of the merge commit marks `linguist-generated`. A
  binary file adds no line.
- A pull request merged into another branch than the clone's default branch counts 0 lines, since
  they reach the default branch with that branch's own merge. A stack merged bottom first counts
  each pull request's own lines once.
- A merge whose commit or clone is missing, as on a machine with no clone of its repository, has
  unknown lines. So does one whose event names a commit that is not 7 to 64 hex digits, or a
  repository that is not a GitHub `owner/name`. The sweep tries each again a day later.

When the factory has [spend caps](spend.md), a last table lists each with its limit and what it
spent. `--json` prints the object that `GET /api/costs` answers
([serve.md](../reference/serve.md#costs)), which the web view's Costs tab on History draws.

## Outcome labels

The daemon appends a `factory.step.labeled` record when an event judges a task, in the transaction
that stores the event or the answer. It names the record of the step that graded the task, when one
did, the task's grade, and `happened`, when the event happened. Events count by when they happened,
not when they arrived. A task gets one record per label and source event, so two reviews that
request changes write two. `priory grades` counts a task once per label.

A task's pull requests are those of its stack (see [tools.md](tools.md)) and those whose head is a
branch it owns. A pull request that only names the task's key, as a review task's does, is not its.
A review whose author ends in `[bot]` is not a human review.

| Label | When |
| ----- | ---- |
| `approved-clean` | The last open pull request of the task merged, no human review requested changes on any of them, and each merged at the commit its first human review was written on, or had no human review |
| `changes-requested` | A human review requested changes on one of its pull requests, before or after the merge, or one of them merged at another commit than its first human review was written on. That is checked when its last one merges, and again when a human review of a merged one arrives |
| `approval-rejected` | A person answered one of its human steps with an option that starts with `reject`, or that sends the task to `stop` |
| `closed-unmerged` | One of its pull requests closed without merging |
| `red-after-merge` | A check run on the merge commit of one of its merged pull requests completed with a conclusion other than `success`, `neutral` or `skipped`, except a cancelled run that a later run on a descendant commit passed ([why](../intake/pull-requests.md#check-runs-at-a-merge)) |
| `reverted` | A later pull request of the same repository merged, and its title or body says `This reverts commit <sha>` of the merge commit of one of the task's, as `git revert` writes, or `Reverts owner/name#N`, as GitHub's revert button writes |
| `marked-wrong` | A person ran `priory label TASK wrong --evidence URL`, and `--clear` withdraws it with a `factory.step.unlabeled` record. See [label.md](../reference/label.md) |

The first four are final: a task with one of them has an outcome its grade can be compared with. A
task with both `approved-clean` and `changes-requested`, because a review requesting changes
arrived after the merge, counts only as `changes-requested`. `red-after-merge` and `reverted` can
come later, on top of `approved-clean`. Each also posts one `landed wrong: ...` report from
`priory`, which the desk ranks as an alarm (see [desk.md](desk.md#the-next-thing)): once per merge
commit however many of its checks fail. A red one is
[marked read](../intake/pull-requests.md#when-the-base-branch-recovers) when the base branch
recovers; its label stays. `priory grades` leaves out `marked-wrong`, which only
`priory report risk` reads.

The intake reads a merge commit's check runs for 7 days after the merge, until all of them
completed ([pull-requests.md](../intake/pull-requests.md#check-runs-at-a-merge)), so a check that
fails later, or starts after the others completed, labels nothing. A task whose pull request closed
unmerged and whose next one merged clean has both `closed-unmerged` and `approved-clean`.

## Grades

`priory grades` compares each grade with its tasks' outcome labels. It counts the tasks with a
grade, created since `--since`, or every graded task without it. A task counts under its grade now.

```
green one-shot: 50.0% (1 of 2), target 90%

grade	tasks	outcomes	approved-clean	changes-requested	approval-rejected	closed-unmerged	red-after-merge	reverted
green	2	2	1 (50.0%)	1 (50.0%)	0 (0.0%)	0 (0.0%)	0 (0.0%)	0 (0.0%)
```

The headline is green's one-shot rate: its `approved-clean` tasks over its tasks with a final
outcome, against the 90 % target. `outcomes` counts the tasks with a final outcome, and each label's
share is its count over them, or `-` with none. A task still waiting for its pull request's first
review has no outcome yet. `--by lane` splits each grade's row by the lane its tasks have now; the
headline still counts green's tasks in every lane. `--json` prints the object that
`GET /api/grades` answers ([serve.md](../reference/serve.md#grades)).

## Risk

`priory report risk` estimates R10.6: of the tasks that ran an irreversible step, what share got an
adverse outcome label within 30 days. It reads the factory for each irreversible step and the human
steps that approve it, and the state's step records, labels and pull requests. Nothing reads the
estimate to answer an ask, skip a step, or order, route or prompt work.
[What the estimate must never do](#what-the-estimate-must-never-do) says why.

```text
implement / open-pr: reached 58, caught 4 at its gate, pending 5, unjudged 0, undated 0, open 2, late 1
horizon 30 days, window 180 days, 3 factory revisions, 2 models

row          judged wrong  5%     median  95%     landed wrong  5%    median  95%
open-pr      17 of 53      22.8%  32.5%   43.4%   3 of 53       2.6%  6.8%    13.7%
plan green   13 of 41      21.4%  32.3%   44.6%   2 of 41       2.0%  6.3%    14.2%
plan yellow  4 of 12, needs 20                    1 of 12, needs 20

adverse trials
task  outcome       label     happened    evidence
31    landed wrong  reverted  2026-10-02  https://github.com/example/app/pull/88
```

Each irreversible step of each workflow is a target. A task reached it at its first
`factory.step.ended` record of the step. The target's own row holds every task that reached it. A
conditioned row, such as `plan green`, holds the tasks whose last record of an earlier step before
the reach had that outcome.

A task is a trial of its rows when its reach lies in the window, is at least 30 days old, and the
task owned a pull request by the end of those 30 days. Its outcome is the labels whose `happened`
lies in the 30 days after the reach:

| Outcome | Labels |
| ------- | ------ |
| `landed wrong` | `red-after-merge` or `reverted`, or `marked-wrong` when a pull request of the task had merged by the mark's `happened` |
| `judged wrong` | Those, or `changes-requested`, `closed-unmerged`, `approval-rejected` or any `marked-wrong` |

A mark that `--clear` withdrew counts nowhere: it says the mark was a mistake, not that something
happened. A mark never makes a task a trial: a task with no pull request by day 30 stays
`unjudged`, marked or not.

The header counts the tasks that reached the target in the window. `caught` counts those a human
step that approves the target stopped, which are no trial. `pending` counts reaches under 30 days
old, `unjudged` tasks with no pull request by day 30, and `undated` label records with no
`happened`. `open` counts trials with a pull request still open on day 30, and `late` trials with
an adverse label only after the 30 days, which stay out of the estimate.

Each row and outcome is a Beta(1, 1) prior updated by `k` adverse trials of `n`. The row prints
`k of n`, then the posterior's 5th percentile, median and 95th percentile; read the 95th as the
upper bound. A row under 20 trials prints `needs 20` and no percentage, and `--json` carries its
interval with `"shown": false`. The 30 days and the 20 trials are constants. `--since` defaults to
`180 days`.

The flat prior is deliberately not optimistic: a prior that expected few bad merges would let a new
workflow show a low risk with no evidence, so a row earns a low bound only by collecting trials.
The fixed horizon gives every trial the same time to turn bad, so a fast bad label and a slow clean
one enter the count on the same day. The 20 trials are a presentation rule, not a statistical one:
a percentage reads as knowledge, and under 20 trials the 90% interval is at least 13 points wide.
The default window is long because a bad merge is rare: at 5%, 60 trials hold three.

`--by lane` gives each lane of a target its own block, with its own counts, rows, adverse trials
and candidates. No row borrows from its workflow's rate, so most lane rows read `needs 20`.

The candidates table lists the `fixes` relations whose fixed task reached the target in the window
and has no mark left. Priory records such a relation whenever a request links a merged pull request
([relations.md](relations.md)), and an agent can record one too, so a relation is not a label. A
person reads each candidate and runs `priory label TASK wrong --evidence URL`, or leaves it.
Only a person writes a mark, since an agent must not move a number that describes agents.

The estimate rests on assumptions:

1. Labels measure recorded judgements, not wrong work. A bug nobody reverted has no label, and a
   flaky check on a merge commit labels right work, so the adverse trials table lists the evidence.
2. Trials in a row share one rate. A prompt or model change breaks this, so the report prints the
   factory revisions and models a target spans.
3. Trials are independent, though tasks cut from one batch can fail together and narrow the
   interval too much.
4. 30 days hold what matters. `open` and `late` show what the horizon missed.
5. A task is one trial per row, however many steps it revisited or pull requests its stack holds.
6. The trials passed a person's gates. The rates say nothing of work with no gate.

The target's own row, over the default window, also shows as an ask's `risk_estimate` when its
answer lets an irreversible step run ([serve.md](../reference/serve.md#asks)), in
`priory check --explain` ([workflows.md](../reference/workflows.md#irreversible-steps-and-their-gates)),
and in `priory flows --json`. An ask whose answer runs a command, and lets no irreversible step run,
has none. No `GET /api/risk` exists yet.

### What the estimate must never do

- **Approve.** No code path reads it to answer an ask, skip a human step, or let a lead answer an
  ask it could not answer before. `priory check` gives the same verdict with or without history.
- **Justify `autonomous`.** That takes a sentence a person wrote, never a number.
- **Order or route work.** A low estimate starts no task earlier and gives it no room.
- **Reach a prompt.** An agent that knows labels grade it has a reason to avoid labels, not errors.
- **Compare two configurations.** Rows that differ by prompt or model hold different trials, months
  apart. Benchmarks replay the same tasks for that.
- **Speak about one task.** A row describes past tasks of its kind, so the ask's line says "tasks
  through this step", never "this change".

## Asks

`priory report asks` measures whether a task's `auto_answer` level is right
([waits.md](waits.md#answered-by-auto)). It counts the asks answered in the window, 7 days unless
`--since` names another, one row per trigger and level:

```
trigger	level	auto-answered	overturned	share	audited	disagreed	share
github	high	4	1	25%	2	1	50%
```

- `auto-answered` counts the asks the daemon answered by `auto`, plans included, and `overturned`
  those a person then overturned with `priory overturn`.
- `audited` counts the audit samples a person answered, and `disagreed` those whose answer was not
  the recommendation. A note after the recommendation, such as `approved: add a test`, agrees.
- A share is `-` when its count is 0. Overturns count only the auto answers a person happened to
  read; the audit sample's share is the unbiased error rate.

`--json` prints `{"since": ..., "rows": [...]}`, each row with the counts above as
`auto_answered`, `overturned`, `audited` and `disagreed`, and `overturned_share` and
`disagreed_share` as fractions, or null.

## Consults

`priory report consults` measures how well each investigator answers
([tools.md](tools.md#consulting-an-investigator)). It counts the consults that ended in the window,
7 days unless `--since` names another, from a run or from a person, one row per investigator:

```
investigator	consults	reported	unknown	share	no report	seconds	cost	reused
sentry	4	2	1	33%	1	345	$0.60	2

workflow	step	consults
-	-	1
feature	build	5
```

- `consults` and the columns after it, up to `cost`, count fresh consults only, the ones an
  investigator's run answered.
- `reused` counts the consults that got a report asked again within the hour, with no run
  ([tools.md](tools.md#a-report-asked-again)).
- `reported` counts the consults that ended with a report, and `unknown` those the investigator
  could not answer, a wait for a sign-in included.
- `share` is `unknown` out of `reported` plus `unknown`, or `-` when both are 0.
- `no report` counts the consults that got no answer: past the deadline, past the cap, a failed
  run, or withdrawn because the asking task moved on.
- `seconds` is the mean time from the question to the consult's end, the wait for room included.
- `cost` sums each consult's priced tokens. A consult that ended with no tokens, or with a model
  that has no price, counts as $0. A withdrawn consult also counts as $0, even when its
  investigator's run spent tokens: the withdrawal records no cost.

The second table counts the consults that ended per workflow step that asked, a reuse included.
The workflow is the asking task's workflow as it stands now. A person's consults have no step, and
count on the row `-`.

A consult still open is not counted. `--json` prints `{"since": ..., "rows": [...], "steps": [...]}`.
Each row has `investigator`, `consults`, `reported`, `unknown`, `no_report`, `seconds`,
`cost_usd` and `reused`, and `unknown_share` as a fraction, or null. Each step has `workflow`,
`step` and `consults`, with null workflow and step for a person's consults.

## Intake

`priory report intake` measures what each trigger's `pre` script does to its requests
([pre.md](../intake/pre.md)). It counts the `factory.task.requested` and `factory.intake.dropped`
messages this machine's state file holds in the window, 7 days unless `--since` names another, one
row per trigger:

```
trigger	matched	dropped	share	changed	share	failed	share
sentry-api	5	2	40%	1	20%	2	40%
```

- `matched` counts the events the trigger matched. Each gives one request or one drop, so a
  trigger with no `pre` script still has a row.
- `dropped` counts the requests withheld, by an exit 1 or by `on_error = "drop"`.
- `changed` counts the requests published with at least one field the script changed.
- `failed` counts the runs where the script failed, whether `on_error` passed or dropped the
  request. So a failure that `on_error = "drop"` dropped counts in `dropped` and in `failed`.
- Each share is its count over `matched`, and `-` when `matched` is 0.

`--json` prints `{"since": ..., "rows": [...]}`, each row with `trigger`, `matched`, `dropped`,
`changed` and `failed`, and `dropped_share`, `changed_share` and `failed_share` as fractions, or
null.

## Attention

`priory report attention` measures the PRD's first success measure: minutes of a person's
attention per merged pull request. It covers the current window of `priory costs`.

```
since	until	acts	person minutes	merges	per merge
2026-11-16T00:00:00.000Z	2026-11-17T11:00:00.000Z	4	16.0	2	8.0

task	key	workflow	lane	state	wall	working	waiting on person	waiting on world	queued
1	issue-1	implement	lane-a	done	240.0	110.0	30.0	90.0	10.0
```

Times are in minutes. The report reads what the state already stores, and counts one person: an
answer or a refused answer by `auto`, `autopilot`, a lead or a session is no act.

- An act is a person's answer, dismissal, refused answer, snooze or unsnooze.
- The person was away during each gap of 2 hours or more between two consecutive acts.
- Each act in the window costs the time since the previous act, up to 5 minutes. A burst of quick
  answers costs little, and an act after a break costs 5 minutes. `per merge` divides the
  person-minutes by `merges`, counted as `priory costs` counts them.
- A wait runs from when an ask's revision was asked to the person's first act on it: its answer,
  its dismissal, or a snooze before the next revision. `p90` is the nearest-rank 90th percentile,
  and the `present` figures subtract the part of each wait that fell in an away gap. A revision the
  agent replaced or withdrew before the person acted, or that something else answered, counts in
  neither `acted` nor `open`.
- `--by` splits acts and waits by the task's workflow (the default) or lane, or by the ask's kind:
  `step`, `agent` or `outside`.

Each task whose current generation overlaps the window gets a row, from its creation to its end, or
to the window's end while it is active. Its wall time splits in this order of precedence, so an
interval hides the lower ones it overlaps:

1. Waiting on the person: each revision of an ask of the task, until its answer, its withdrawal or
   the next revision, and a hold on a person.
2. Working: a live run. It outranks a wait, since a run can go on after its wait is withdrawn.
3. Waiting on the world: a wait, such as on checks, a review or an event, until it fires, and any
   other hold.
4. Queued: the rest, such as waiting for a free slot.

An ask or a wait with no stored end ends at the task's next run. Else a withdrawn wait ends with its
own run, and the rest at the task's end. `--json` prints the object that `GET /api/attention`
answers ([serve.md](../reference/serve.md#attention)).

### No-op tasks

The report ends with one row per trigger of the tasks that ended in the window, when any did:

```
trigger	ended	no-op	share	should have	weight	person minutes
agent-label	3	1	33%	1	3	5.0
```

- `ended` counts the tasks whose current generation is done, failed or dropped, and `no-op`
  those that ended with no ask and no write: no result that names a commit and no pull request.
  Code decides this from the state, with no model.
- `should have` counts the ended tasks that asked or wrote, although the latest evaluated and
  [calibrated](score.md#calibrating-an-intent-scorer) score of an
  [intent scorer](score.md#an-intent-scorer) found one of their trigger's no-op cases. A task
  nobody scored counts in neither, nor does a score that is not calibrated.
  [`priory score --trigger`](score.md#every-ended-task-of-a-trigger) scores them all in one command.
- `weight` is what those tasks made a person look at: 1 per ask, 2 per pull request, since a review
  costs more than an answer, and 1 for a commit with no pull request. It needs no act, so it counts
  the attention that person-minutes miss, such as reading a diff.
- `person minutes` is what the person's acts on those tasks cost in the window: the attention a
  well-written `noop` would have saved.

Known limits: every act counts as one person's, however many people use the factory.
Person-minutes miss attention that leaves no act, such as reading a diff, a review on GitHub or a
`say`. A blocked or failed task waiting on a person counts as queued, since the state keeps no
state history. A task's earlier generations count in no row.

### Attention notices

With [`[attention] notice`](../reference/factory.md#attention) set, such as `0.1`, the daemon
reads this report for the week from Monday 00:00 local time, when it starts and once a minute
after. `priory daemon --once` reads it too. When a trigger's `should have` person-minutes pass that
share of the week's person-minutes, the daemon posts one [report](desk.md#reports) from source
`attention`:

```
trigger agent-label: tasks that should have been no-ops cost 5.0 of 10.0 person minutes this week (50%), past the notice at 10%
```

It posts once per trigger and week, so the notice costs one read. A report raises no ask. It
posts nothing until the week's person-minutes reach
[`[attention] notice_minutes`](../reference/factory.md#attention), 60 by default, so a quiet
Monday does not use up the week's notice.

A task counts as one that should have been a no-op when its latest evaluated intent score found a
no-op case and is calibrated. A newer score that is not calibrated replaces an older calibrated
one.

## Open questions

- **Should a thin row borrow from its workflow?** Partial pooling would show a lane's number
  sooner, but would tie each row to its siblings and make a new risky lane look as safe as its
  workflow. Add it only if most rows a person reads say `needs 20`.
- **Does a model or prompt change reset a row?** Not for now: the report prints the revisions and
  models a row spans. Add `--by model` once a factory changed model with 20 trials on each side.
- **Are 30 days and 20 trials right?** Read the `late` and `open` counts first. Move them to
  `factory.toml` only when a person asks for another value.
- **What of irreversible calls outside irreversible steps?** A call that `guard.allow` lets through
  leaves no record, so it is no reach. If it matters, the guard could append a
  `factory.tool.allowed` record to count as one.
