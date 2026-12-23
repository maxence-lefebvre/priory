# Keep busy

This page explains how a factory keeps working while its person is away. Whenever the factory
has headroom, a picker takes the next item from an ordered list of sources, requests a task for it,
and stops when the headroom is gone. It holds the model, what a person sees, the open
questions with a recommendation for each, and the slices.

Status: partly built. Slices 1, 2, 3, 5, 6 and 8 are on `main`, and slice 4's CLI part. [Keep
busy](../daemon/runs.md#keep-busy) explains slices 1 to 4 and 8, [Focus](#focus) slice 5, and
`examples/errors/` with [Write caps](../daemon/guard.md#write-caps) slice 6.
[keep-busy.md](../reference/keep-busy.md) lists their keys. Slice 4's web view part, and slice 7,
are not built.

Without keep busy, every task starts from something that happened: a trigger's event, a request a
person typed, a batch, or a report pick. Nothing asks "the factory has room, what should it do
next?". A person who
wants the factory busy overnight files tasks by hand before leaving, or leaves capacity unused.

The person's order is:

1. **Focus**: the work they picked for today.
2. **Errors**: new error tracker issues that touch the focus or recent pull requests, triaged into
   the issue tracker with evidence first.
3. **Backlog**: the issue tracker's backlog, filtered to work an agent may take.

The examples use Sentry as the error tracker and Linear as the issue tracker, since Priory reads
both today. Neither name is part of the model.

## The model

### Headroom

The factory has **headroom** for an item when a new task of the item's lane and workflow would
start now. The picker asks the queue's own start checks for a task that does not exist yet: machine
room, the lane's and trigger's `max_running`, the review limit, spend caps, usage caps and the
pause. It adds no limit of its own beyond `depth`
([keep-busy.md](../reference/keep-busy.md#top-level-keys)).

Headroom fails closed. A factory with a usage cap has no headroom while its reading is stale or
missing, as a queued task waits then ([usage-caps.md](usage-caps.md#stale-or-missing)). The picker
never reads "no reading" as "room to spend": a night of picks is exactly the spend the cap exists
to bound.

The picker fills only an idle queue. It requests a task when no queued or ready task could start
now, and the would-be task could. Queued work always goes first, so the picker never competes with
a person's tasks or a trigger's. A task the picker requested and that has not started yet counts
against `depth`, so one tick never requests a pile of tasks that then wait.

### Pools

Built: [runs.md](../daemon/runs.md#keep-busy) describes pools and the picker.

Why not request every backlog issue as a task in the `later` band and let the queue wait? Three
reasons. A backlog of 300 issues becomes 300 queued tasks in every view. A task created in March
for an issue closed in April runs anyway unless something drops it. And a request under the key
of an active task joins that task and wakes it ([cli.md](../intake/cli.md)), so a re-sync of the
backlog would wake tasks. A pool keeps items as data until the moment headroom exists.

### Focus

**Focus** is the set of items a person picked for today. A pick records it: the person chose an
option that requests a task, in today's report. Those tasks exist at once and sit in the queue in
the pick's band, `now` or `today` in a usual factory, so the queue runs them before any pool item.
The picker requests nothing for focus.

A pick's request already takes `labels` (`docs/schemas/report.json`). Two things are new:

1. A convention: a morning report sets the label `focus=<date>` on each task it requests, and
   `priory tasks --label focus=2026-12-04` lists the day's focus.
2. Focus defines what "related" means for the errors pool: the files the focus tasks' branches
   change, and their lanes. The triage reads them with
   `priory tasks --label focus=<date> --json`: each task's `lane`, and the `branch` of each pull
   request in its `stack`. A focus task with no pull request yet adds only its lane.
   A focus task on another runner adds only its lane.

A focus task that waits on an ask or a review does not block the pools. The picker looks only for
a startable task, and an asleep task is not one.

### Zones

Built: [keep-busy.md](../reference/keep-busy.md#zones) lists the zones and their keys, and
[runs.md](../daemon/runs.md#keep-busy) how the picker reads them. Why they work this way:

The zone maps onto controls that exist. It changes no approval: an irreversible step still needs a
person's approval unless the workflow file marks it `autonomous`, and a merge or an approval
through `gh` always needs one ([guard.md](../daemon/guard.md#what-the-guard-denies)). A factory that
wants green items to open their pull requests unattended routes them to a workflow whose `open-pr`
step is `autonomous` with a reason a person wrote. The zone picks the workflow. It never edits one.

Zones are not plan grades. A plan grade of green, yellow or red is an agent's verdict on one plan
([approve-by-confidence.md](approve-by-confidence.md)). A zone is a person's sorting of an issue
before any agent looks at it. The task carries the zone as a label, `zone=green`, so traces and
`priory report risk` can compare zones later. The risk estimate never sets a zone.

### The errors pool

The errors pool holds issue tracker issues that a triage task filed from the error tracker. Two
parts make it, and only the second one is new:

1. **A triage workflow on a schedule.** A `schedule` trigger runs `triage-errors` every hour in work
   hours. Its model step reads the error tracker's new issues, read only, and matches each to the
   focus tasks' files and the pull requests merged in the last 7 days, by stack frame file and by
   feature. For each match it writes the evidence: event count, users, first seen, the stack frame,
   the file or pull request it touches, and a link. It ends with a list of issues to file, or a
   no-op.
2. **A filing step.** An `irreversible` step creates each issue tracker issue with that evidence,
   a `found-by:errors` label and a proposed zone, at most `yellow`. A `linear` trigger on that label
   fills the `errors` pool.

The triage stays read only on both trackers until the filing step. Its run holds an error tracker
token with read scope only. The built-in `linear-write` and `mcp-write` guards deny the issue
tracker's write calls in every step but the filing step, whose `guard.allow` lists them
([guard.md](../daemon/guard.md#built-in-guards)). The filing step runs after a
person approves it, or unattended when the workflow marks it `autonomous` with a reason. Each issue
names the error tracker issue it came from. Triage skips an error tracker issue that any issue
tracker issue already names, open or closed, so a person who closes a filed issue to reject it
never sees it filed again.

Two limits bound the filing, as keys of the filing step: `max_per_run`, 3 by default, and
`max_per_day`, 10 by default, counted over the trigger's tasks since local midnight. The guard
counts each issue tracker write the step makes and denies the one past either limit, as the write
caps of [staged-triggers.md](staged-triggers.md#later-slices) plan. The step's result lists what it
held back, and the next run reconsiders it against the same dedupe.

An item qualifies for the pool only after it is filed and a trigger's filter matches it. The person
can reject an issue in the tracker by closing it or setting `zone:red`, before any agent builds it.

The webhook alternative: a `sentry` trigger starts one triage task per new error tracker issue. It
reacts faster and costs one task per issue, including the unrelated ones. The schedule batches them
and reads the focus once per run, so the starter runs on a schedule. Keep the webhook for an error
that pages someone.

### Order and starvation

The picker walks the pools in their order. A lower pool's item gets a task while a higher pool has
items only when every higher item's would-be task cannot start for a reason of its own: its lane or
trigger is at `max_running`, its lane or batch is at the review limit, or its lane's or trigger's
spend cap is reached. A reason that holds every task, such as the machine's room, a factory spend
cap, a usage cap, a runner's filter or the pause, stops the walk.

So a backlog item in an idle lane runs while the errors pool waits on a full lane, and no capacity
sits unused for order's sake. A higher pool never waits on a lower one. Starvation of the backlog is
the intended outcome when focus and errors fill every hour: the person's order says so. Pools
with a `weight` split the picks between them instead.

Decision: a pool takes a `weight`, a whole number from 1 to 10, and no longer a `share`, a percent of recent
picks. The owner prefers weights. A weight reads relative to the other weights, which is how fair
lanes plan their lanes too, so one concept serves both. Adding a weighted pool changes every
weighted pool's part, which is what a person who adds one asks for.

The weighted pools form one group that takes the place of the first weighted pool in
`keep-busy.toml`. A pool without weight above the group goes before it, and the pools without
weight below it wait until no weighted pool can pick. `priory check` refuses a pool without weight
between two weighted pools, so a pool without weight still only waits for the pools above it. The
first pool may take a weight, since a weight needs no pool above it.

Inside the group, the picker reads the last 20 picks of the weighted pools this runner walks, by
every runner. A pool turned off, a pool pinned to another runner and a pool without weight add no
pick to it. Each pick counts the same, and the pool furthest behind its weighted part after one
more pick goes first. A tie goes to the pool whose last pick is oldest, then to the file's order.
That is smooth weighted round robin over the window. A pool with no pickable item passes its turn to the next pool.

A weight is at most 10. The 20 picks must hold at least one pick of the lightest pool: at 1:10,
the light pool gets about one pick in 11, while at 1:19 and above its part rounds to no pick of the
window. A pool that was empty banks no turns beyond the window: once it fills, it catches up at most
its part of the last 20 picks. Two pools of weight 1 give the refilled pool 10 picks in a row.

A plain count keeps the split but not the spacing. After a refill, the window holds one block of
each pool's picks, and each pick pushes out an old pick, which tips the counts toward a run. The
tie-break turns the runs shorter each time two equal pools tie. After 200 picks with one pool
empty, two pools of weight 1 alternate again from about 93 picks after the refill. Pools of
unequal weight rarely tie, so after a refill 2:1 keeps runs of 7 picks of the light pool and 14 of
the heavy one. Each 20 picks still hold the parts.

With no recent pick, no pool goes first: a fresh start walks the file's order. A weighted pool
alone has the group to itself, so it keeps its place in the file as a pool without weight would.

Inside a pool, items keep the source's order: a saved view's sort, or the issue tracker's priority
then age.

### Dedupe

Built: [runs.md](../daemon/runs.md#keep-busy) lists what the picker passes over.

### How a picked item becomes a task

Built: [runs.md](../daemon/runs.md#keep-busy) lists the fields of a picked task.

### What is never picked

Built: [runs.md](../daemon/runs.md#keep-busy) lists what the picker passes over.

### Failures

Built: [runs.md](../daemon/runs.md#keep-busy) describes a pool that is down and a bad
`keep-busy.toml`.

## Config and checks

Built: [keep-busy.md](../reference/keep-busy.md) lists every key and each `priory check` error.

## What a person sees

Built in the CLI: [runs.md](../daemon/runs.md#keep-busy) describes the `keep busy` desk line,
`priory pools` and its verbs. The web view's Desk does not draw the `keep_busy` line yet: slice 4
shows it as the spend caps' banner is shown.

## Open questions

1. **When may the picker pick?** Recommendation: always, inside `when`, and a usage cap's ceiling
   and deadline bound what a night spends.

## Slices

Each slice ships alone and is useful alone. Rolling one back is a revert of its pull request.
Removing `keep-busy.toml` and the `pool` keys turns every slice off: triggers request at once again,
and the pools' items are dropped.

1. **Pools and the picker, yellow only.** Built. See [Keep busy](../daemon/runs.md#keep-busy).
2. **Green and the zone table.** Built. See [keep-busy.md](../reference/keep-busy.md#zones).
3. **The walk past a full lane, cooldown and drops.** Built. See
   [Keep busy](../daemon/runs.md#keep-busy).
4. **The desk.** Partly built. The CLI part is built: the verbs, the line in `priory desk`, its
   `keep_busy` field in `/api/desk`, and the reload report. See
   [Keep busy](../daemon/runs.md#keep-busy). Not built: the web view's keep-busy line, from a web
   view design a person reviewed. The field carries `green`, who green trusts, and the web view
   already shows a banner while green trusts any setter.
5. **Focus.** Built. See [Focus](#focus).
6. **The errors starter.** Built. See `examples/errors/` and
   [Write caps](../daemon/guard.md#write-caps).
7. **Usage caps on the desk.** Not built. Slice 1 already stops the picker on any usage cap that
   holds. This slice names the stale reading in the desk's `keep_busy` line. Tests: a reading at the
   ceiling and a stale one show their reason on the line.
8. **Weights and several runners.** Built. See [Several runners and one
   pool](../daemon/runs.md#several-runners-and-one-pool) and
   [Order and starvation](#order-and-starvation).
