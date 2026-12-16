# Costs across every runner

This note designs how `priory costs`, `/api/costs` and the web Costs page show what the whole
factory spent, on every machine, including a view-only machine that runs nothing. It holds what
exists, two routes with their costs and failure modes, the recommended message, what each machine
stores, the backfill, the `machine` split, the Costs page's design change, the slices and the open
questions with a recommendation each. The note builds nothing.

Status: slices 1 to 3 are on main: each runner sends `priory.step.cost`, backfills its earlier
records once, and `priory costs` and `/api/costs` count every runner
([trace.md](../daemon/trace.md#costs)). Slice 4, the Costs page, is not built.

## Why

A person who runs one factory on several machines reads its costs on one desk. Today each runner's
Costs page shows that runner's spend only, and the desk of a
[view-only machine](../daemon/runners.md#a-machine-that-only-views), such as the diocese VM
([diocese.md](diocese.md)), shows none. To know what the factory spent this week, the person opens
every runner's view and adds the totals by hand.

## What exists today

- **Costs read the local trace.** `priory costs`, `/api/costs` and the Costs page price
  `factory.step.ended` records of a model step, debate turns, handler calls and summarizer calls
  from the `trace` table of the state file, with the factory's `prices.toml`
  ([trace.md](../daemon/trace.md#costs), [serve.md](../reference/serve.md#costs)). Prices apply at
  report time, so a changed price changes past costs too.
- **Records stay on their runner.** A trace record commits with the move it describes, in that
  runner's state file. Only asks, claims, holds, alive messages and a few others cross the log, and
  "a task's other detail and its runs still show only on its runner"
  ([diocese.md](diocese.md#what-exists-today),
  [views-from-any-machine.md](views-from-any-machine.md#reads-each-runner-mirrors-what-the-others-publish)).
- **The `machine` split exists.** `--by machine` and the Costs page's Split by already offer
  `machine`, read from each record's `machine` field
  ([trace-schema.md](../trace-schema.md)). Since a machine holds only its own records, the split
  has one row on a runner and none on a view-only machine.
- **Spans already leave each runner.** With `[telemetry] otlp`, the daemon sends step records as
  spans to an OTLP endpoint, OpenObserve on the diocese. A step span carries the model and the
  tokens, never a price. Handler calls are not exported
  ([trace.md](../daemon/trace.md#opentelemetry-export)).
- **The log keeps every message.** Nothing prunes the shared log except `priory log compact`, which
  deletes only journal messages ([journals.md](journals.md#retention-and-pruning)). A machine that
  reads the log for the first time reads it from the start.
- **Spend caps count one runner.** "With several runners, each daemon counts only the records of
  its own state file, so a `day` or `week` cap applies to each runner apart"
  ([spend.md](../daemon/spend.md)).

Measured on one runner of the maintainer's factory over 7 days: 413 priced records, about 59 a
day. A `factory.step.ended` row averages 864 bytes in the state file, and at most 897.
`priory costs --by machine` printed one row, that runner.

## Two routes

| | A. A cost message on the log | B. The hub reads OpenObserve |
| - | - | - |
| How | Each runner publishes `priory.step.cost` when a priced record commits. Every machine keeps it in its `inbox` and prices it with `prices.toml` | The view-only daemon queries OpenObserve's search API for step spans and prices their tokens with `prices.toml` |
| New parts | One message type, one backfill, a second source in the costs query: the `inbox` rows of that type | An HTTP client and a credential for OpenObserve on the hub, a query in OpenObserve's dialect, a second costs code path |
| Volume | One message per priced record, about 60 a day per runner on the measured factory, an estimated 600 bytes each: about 13 MB a year per runner on the log and in each machine's `inbox` | None on the log. OpenObserve already stores the spans |
| Works without the diocese | Yes. A factory on herdr-bus or a Postgres log on a desktop works the same | No. It needs OpenObserve, and `[telemetry] otlp` on every runner |
| Records it misses | None: it reads the same rows `priory costs` reads | Handler calls and debate turns, which are not exported. Batches the exporter skipped after 3 unseen sends. Every runner whose export is off |
| A runner cut off | Its messages wait in its `sends` table and arrive when the link is back. Views show the runner's last seen time | Its spans wait in its export cursor. The hub cannot tell late spans from none |
| History | A runner publishes its earlier records once, on its first tick with the slice | Only what reached OpenObserve, whatever its retention keeps |
| Same numbers everywhere | Every machine runs the same query on the same rows, priced with its own `prices.toml`. That file prices by model name only, so a viewer whose factory copy lacks a runner's model, or names it by another alias, shows "price missing" for those rows | The hub's numbers come from another query than a runner's own page, so they can disagree |

Recommendation: route A. It reuses rows every machine already keeps, the `inbox` copy of each
log message
([views-from-any-machine.md](views-from-any-machine.md#reads-each-runner-mirrors-what-the-others-publish)),
keeps `prices.toml` as the one price source, and gives every machine the same numbers from the same
query. Route B adds a credential and a dependency on the diocese for a view that the log can already
carry, and it would still miss handler calls and debate turns.

## The message

`priory.step.cost`, published by the runner whose trace holds the record. Subject: the task's key.
Every priced record has a task: handler and summarizer calls carry the task of their run.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `runner` | string | The runner that wrote the record |
| `type` | string | The record's type: `factory.step.ended`, `factory.debate.turn_ended`, `factory.handler.called` or `factory.summarizer.called` |
| `time` | string | The record's `time`, RFC 3339 |
| `key` | string or null | The task's key |
| `workflow`, `step` | string or null | As the record names them |
| `agent` | string or null | The run's agent, or `handler` or `summarizer` for those calls, as `--by agent` reads it |
| `model` | string or null | The record's `model` |
| `machine` | string or null | The record's `machine` |
| `repo`, `lane` | string or null | The task's repository and lane when the record committed |
| `tokens` | object or null | `input`, `output`, `cache_read` and `cache_write`, as the record holds them. Null when the record has no `tokens` |

- The message id is the trace record's own `id`, the v4 UUID that `trace::append` sets. A repeat
  adds nothing. Ids do not derive from `runner` and the record's `seq`: `seq` restarts when a
  state file is rebuilt, so such ids would collide and drop new records as repeats.
- It carries no price, no prompt, no output and no task text. A price is applied where the cost is
  read.
- The runner stores the message in its `sends` table in the transaction that appends the record, as
  it does an ask post, so a crash publishes it at the next start.
- Only priced record types and only `factory.step.ended` of a model step that is no debate are
  sent: the same filter the costs query applies today.

`lane` is copied from the step record, which holds the task's lane when it committed. It is the one
value that differs from a runner's own page: `--by lane` reads the lane a task has now, and the
message carries the lane at the record's time. A viewer keeps it, since it does not know the
task's later lanes.

## What each machine stores

Nothing new. Every machine, runner or view-only, already writes each log message it reads to the
`inbox` table of its state file, once per message id, with its data. A build that does not know a
message type still keeps the row, with the outcome `ignored`
([runners.md](../daemon/runners.md)). The costs query reads the rows of
`inbox WHERE type = 'priory.step.cost'`, whatever their outcome. No copy table holds them.

- A runner reads its own records from `trace`, as today, and the others' from `inbox`. It skips
  every `inbox` row whose id is already in its `trace`: those are its own messages, read back
  from the log. The skip goes by id, not by runner name, so a renamed runner or a rebuilt state
  file counts each record once.
- A view-only machine reads `inbox` only. It holds no `trace` record with a cost, since it runs
  nothing.
- A new cost row in `inbox` raises the state revision through the `revision_inbox_insert`
  trigger, which every `inbox` insert fires. So `/api/events` wakes an open Costs page when another
  runner's cost arrives. The fold records the row as `noted` (slice 1) and adds no bump of its own.
- `priory.step.cost` stays out of `NAMED`, the list of messages a machine refuses from a runner
  without a runner file ([runners.md](../daemon/runners.md)). So a machine that joins after a
  runner left still counts the spend that runner published.

Retention follows the log and the trace: the log keeps every message, `inbox` keeps every cost
row, and `trace` keeps every record. The one `inbox` prune today deletes only alive and diocese
heartbeats. At about 13 MB a year per runner, no pruning is needed in the first slices. A later
`priory log compact` rule can drop cost messages older than a horizon, once a factory measures the
growth.

## Backfill

Three cases differ:

- **A machine that joins.** A new runner or view-only machine reads the log from the start, so it
  reads every cost message ever published. It needs no backfill of its own.
- **A runner that upgrades.** Records written before its build had the slice never went to the log.
  On its first tick as a runner with the slice, it publishes every earlier priced record, oldest
  first, 200 per tick, and keeps a cursor in its state file. That first tick, not the upgrade,
  fixes where the cursor stops: a lone daemon sends no cost, so the records it wrote before a
  second runner joined count as earlier too. The cursor may reach a few records the live hook
  already sent. A restart carries on from the cursor, and a repeat adds nothing, since a message's
  id is its record's id.
  `priory.request.settled` uses the same first-tick rule ([runners.md](../daemon/runners.md)).
- **A machine that upgrades after another runner's backfill.** Its older build read those cost
  messages and kept them in `inbox` as `ignored`. The new build counts them at once, since the
  query reads every outcome. Machines can upgrade in any order. A copy table would not: an older
  build moves its log cursor past a message it ignored, so the copy would stay empty, the bug that
  `settled::replay` fixes for settles.

A runner still on an older build publishes nothing. Its costs show on its own page only, and other
machines list it as a runner with no cost reported. See the Costs page below.

## The `machine` split and `/api/costs`

`priory costs` and `/api/costs` count the rows of `trace` and the `priory.step.cost` rows of
`inbox` together, through the same windows, days, splits and pricing. An `inbox` row counts at the
record's own time, `json_extract(data, '$.time')`, for both its window and its day. `inbox.time`
is the send time, so a backfilled row would otherwise land on the day its runner upgraded.

- `--by machine` reads each row's `machine`. A null `machine` reads `-` today. A cost row with no
  `machine` reads its runner's name instead. On a factory with one runner per machine, the split
  shows one row per runner.
- `--by workflow`, `agent`, `model`, `repo` and `lane` count every runner's rows too. `repo` and
  `lane` of an `inbox` row come from the message.
- `/api/costs` gains `runners`: one entry per runner of the factory, with `runner`, `last_seen`
  from `leases`, and `last_cost`, the `time` of its newest row this machine holds, or null. A view
  uses it to say whose costs may be late.
- `scores`, `caps`, `held` and `merges` stay local in the first slices. See the open questions.
- `priory report --cost` stays per task and local: a task's detail stays on its runner.

## The Costs page

The page needs a small design change, so a person reviews a design before the UI slice. The split
picker, tiles, day chart and tables keep their shape. What changes:

1. A line under the tiles names the runners counted, and each runner whose costs may be late: one
   away past its lease, or one with no cost reported. For example "2 runners counted. laptop last
   seen 3 h ago: its later costs arrive when it is back."
2. On a view-only machine, the page opens with `machine` as its first split, since a person there
   wants to see who spent what.
3. The spend caps and held tasks section says it shows this machine's caps only, or hides on a
   view-only machine, which has none.

Before the UI slice, a person reviews a Claude Design artifact that shows:

- The page on a runner of a 2-runner factory, both reporting.
- The page on a view-only machine, split by `machine`.
- One runner away past its lease, and one runner with no cost reported.
- The caps section on a runner and on a view-only machine.
- A phone width, and dark mode, per `DESIGN.md`.

## Failure modes

| Failure | What happens |
| ------- | ------------ |
| A runner is cut off from the log | Its messages wait in `sends`. Views count what arrived and name the runner as late |
| A viewer's `prices.toml` lacks a model | The cost reads `price missing for <model>`, as today. Prices match by model name only, so runners with different factory copies or model aliases show this on a viewer. A machine whose factory folder is behind prices with its own copy until it pulls ([factory-sync.md](factory-sync.md)) |
| Two runners share one hostname | `--by machine` merges their rows. Rows stay apart in `inbox`, each with its runner |
| A message is published twice | Its id repeats, so the log and each `inbox` keep one |
| A runner's clock is off | A record keeps its runner's `time`, so a day can shift. The same holds today on that runner's own page |
| A runner leaves the factory | Its rows stay, so past windows keep its spend. A machine that joins later counts them too, since `priory.step.cost` is not in `NAMED`. It no longer appears in `runners` once its runner file is gone |

## Slices

Each slice ships alone.

### 1. Publish

- **Code.**
  - A state schema bump for the backfill cursor of slice 2.
  - The `STEP_COST` constant for `priory.step.cost`, and its entry in the known types of
    `priory-intake/src/intake.rs`.
  - `docs/schemas/events/priory.step.cost.json`, its example under
    `docs/reference/examples/events/`, and its row in `events.md`.
  - A hook in `trace::append` that queues the message in `sends` for each priced record. It
    publishes only when `trace.runner` is set, so a factory with no runner files publishes nothing.
  - The hook and the backfill set the message id to the trace record's UUID. They do not use
    `stamped()`, which assigns a v5 id.
  - The intake fold handles `priory.step.cost`: it records the row in `inbox` as `noted`. The
    existing `revision_inbox_insert` trigger raises the revision, so an open Costs page wakes. No
    schema change to `inbox`, and no read change.
  - The `compact_role` SQL a later compaction rule would need: its `DELETE` policy lists
    `priory.step.cost` with the journal types. This slice adds no such rule.
  - No row-policy change: runners publish with their own role, and the intake and gateway roles
    never publish this type.
- **Tests.** A record on a runner yields one message with the fields above and the record's id. A
  factory with no runner files sends none. A second runner and a view-only machine keep one
  `inbox` row each, and a repeat keeps none.

### 2. Backfill on upgrade

- **Code.** The first-tick publish of earlier records, 200 per tick. Its cursor stops at the first
  record the live hook sent.
- **Tests.** A state file with records from before the slice publishes each once, across a restart
  in the middle, and sends no record the hook already sent.

### 3. Count every runner in `priory costs` and `/api/costs`

- **Code.** The costs query reads `trace` and the `priory.step.cost` rows of `inbox`, whatever their
  outcome, minus the ids already in `trace`. It windows and buckets days for those rows by
  `json_extract(data, '$.time')`, the record's own time. `/api/costs` gains `runners`.
  `trace.md` and `serve.md` describe both.
- **Tests.** A view-only machine's `priory costs --by machine --json` lists each runner's spend, with
  the same totals as the sum of each runner's own page. A receiver that upgrades last, after it
  kept a runner's backfill as `ignored`, counts that backfill. A runner counts its own record once.
  A backfilled row lands on its record's original day, not on the day it was sent.

### 4. The Costs page

- **Code.** The reviewed design: the runners line, the default split on a view-only machine and the
  caps scope.
- **Tests.** The page's component tests for each state the design shows.

## Open questions

1. **Should spend caps count every runner?** A factory-wide `week` cap would then hold tasks on
   every runner from one total. Recommendation: not in these slices. Once slice 3 is built, a cap
   can read the same rows, but a runner cut off from the log would then hold or free tasks on stale
   numbers. Design that apart.
2. **Should merges and scores cross too?** A view-only machine owns no task, so it counts no merge
   and no score. Recommendation: a later slice adds the merged pull requests and the scores each
   runner counts as two small messages of the same kind, once a person asks for them on the hub.
3. **Should the message carry a price?** It would freeze what the runner charged. Recommendation:
   no. `prices.toml` stays the one source, and a changed price changes past costs everywhere, as it
   does on one runner today.
4. **Should the hub's own number be checked against OpenObserve?** Recommendation: no. The two
   count different sets, since OpenObserve has no handler calls, so a check would flag a gap that
   is expected.
