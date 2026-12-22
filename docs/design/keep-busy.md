# Keep busy

This page explains how a factory could keep working while its person is away. Whenever the factory
has headroom, a picker takes the next item from an ordered list of sources, requests a task for it,
and stops when the headroom is gone. It holds what exists, the model, the config and its checks,
what a person sees, the open questions with a recommendation for each, and the slices.

Status: partly built. Slices 1, 2, 3, 5, 6 and 8 are on `main`, and slice 4's CLI part. [Keep
busy](../daemon/runs.md#keep-busy) explains slices 1 to 4 and 8, [Focus](#focus) slice 5, and
`examples/errors/` with [Write caps](../daemon/guard.md#write-caps) slice 6.
[keep-busy.md](../reference/keep-busy.md) lists their keys. Slice 4's web view part, and slice 7,
are not built.

Today every task starts from something that happened: a trigger's event, a request a person typed, a
batch, or a report pick. Nothing asks "the factory has room, what should it do next?". A person who
wants the factory busy overnight files tasks by hand before leaving, or leaves capacity unused.

The person's order is:

1. **Focus**: the work they picked for today.
2. **Errors**: new error tracker issues that touch the focus or recent pull requests, triaged into
   the issue tracker with evidence first.
3. **Backlog**: the issue tracker's backlog, filtered to work an agent may take.

The examples use Sentry as the error tracker and Linear as the issue tracker, since Priory reads
both today. Neither name is part of the model.

## What exists today

The picker composes these. Each one keeps its current meaning.

- **Room.** The daemon admits a run only when the machine has memory, disk and CPU for it
  ([room.md](../daemon/room.md)). "Room" means that machine room only, so this note calls the
  factory's total capacity "headroom" ([below](#headroom)).
- **The queue.** Queued tasks start in band order, then in a person's order, then oldest first or
  in turns between lanes ([runs.md](../daemon/runs.md#queue),
  [fair-lanes.md](fair-lanes.md)).
- **Caps on starts.** A lane or trigger `max_running`
  ([runs.md](../daemon/runs.md#at-most-so-many-running)), `[queue] review_limit`
  ([runs.md](../daemon/runs.md#review-limit)), spend caps whose new runs wait
  ([spend.md](../daemon/spend.md#new-runs-wait)), holds ([runs.md](../daemon/runs.md#holds)) and
  `priory pause` ([desk.md](../daemon/desk.md#pause)). Each one leaves a queued task waiting with a
  reason that `priory tasks` shows.
- **Usage caps.** Partly built: new runs wait past a fixed percent of a Claude plan window
  ([spend.md](../daemon/spend.md#usage-caps)). Pacing to a deadline is not built
  ([usage-caps.md](usage-caps.md)).
- **Triggers and schedules.** A trigger turns an event into a task request
  ([triggers.md](../reference/triggers.md)). A `schedule` trigger fires at set times
  ([schedule.md](../intake/schedule.md)). A `linear.view` trigger publishes `issue.entered` and
  `issue.left` as issues enter and leave a saved view ([linear.md](../intake/linear.md#trigger)).
  `factory.toml` holds the daemon's settings ([factory.md](../reference/factory.md)).
- **Sentry.** Only Sentry's signed webhook reaches Priory, as `sentry.issue.created`, keyed
  `sentry:<issue id>` ([sentry.md](../intake/sentry.md)). Priory never polls Sentry.
- **Reports and picks.** A workflow writes a report whose rows carry picks. A pick's option can
  request a task at once, with a workflow, key, text, band, lane and repository
  ([reports.md](../daemon/reports.md#request-a-task-from-a-pick)). The picks of a morning report
  are how a person records today's choices. Priory has no word for them as a set.
- **Intervention and approvals.** `intervention = "plan"` makes a person approve each graded plan.
  `hands-off` lets a lead agent answer the task's asks, except an ask that lets an irreversible
  step run ([triggers.md](../reference/triggers.md#intervention-and-lead)). An `irreversible` step
  runs only after a person approved it, unless it is `autonomous` with a person's reason
  ([concepts.md](../concepts.md)). The tool guard denies guarded calls outside an approved step
  ([guard.md](../daemon/guard.md#what-the-guard-denies)).
- **Staged triggers and intent.** A `staged` trigger's tasks stop before any write
  ([staged-triggers.md](staged-triggers.md)). A trigger's `intent` and `noop` cases let a task end
  with no ask and no write when its item is not work ([trigger-intent.md](trigger-intent.md)).
- **Batches.** One planning task orders a set of issues into tasks under one ask
  ([batches.md](batches.md)).
- **The risk estimate.** It describes past tasks of a kind. It must never set queue order, room or
  routing ([risk-estimate.md](risk-estimate.md#what-it-must-never-be-used-for)).
- **Abbots.** Partly built: an unattended assistant that Priory wakes on its intakes
  ([abbots.md](abbots.md)).

## The model

### Headroom

The factory has **headroom** for an item when a new task of the item's lane and workflow would
start now. The picker asks the queue's own start checks for a task that does not exist yet: machine
room, the lane's and trigger's `max_running`, the review limit, spend caps, usage caps and the
pause. It adds no limit of its own beyond `depth` ([below](#config-and-checks)).

Headroom fails closed. A factory with a usage cap has no headroom while its reading is stale or
missing, as a queued task waits then ([usage-caps.md](usage-caps.md#stale-or-missing)). The picker
never reads "no reading" as "room to spend": a night of picks is exactly the spend the cap exists
to bound.

The picker fills only an idle queue. It requests a task when no queued or ready task could start
now, and the would-be task could. Queued work always goes first, so the picker never competes with
a person's tasks or a trigger's. A task the picker requested and that has not started yet counts
against `depth`, so one tick never requests a pile of tasks that then wait.

### Pools

A **pool** is a named, ordered list of items that may become tasks, kept by the daemon and not
yet tasks. An item is an issue tracker issue: its key, title, URL, labels and zone.

A trigger fills a pool instead of requesting a task. A trigger file with `pool = "backlog"` puts
each matching event's item in that pool. `issue.left` takes it out again. Everything else about
the trigger stays: its filter, `pre`, `intent`, `noop`, `labels`, `staged` and `intervention`
reach the task when the picker requests it. A zone's intervention replaces the trigger's
([Zones](#zones)). So the person filters with tools they already have,
such as a saved view in the issue tracker, and no new tracker query language exists.

`keep-busy.toml` lists the pools in the person's order. The picker walks them top to bottom and
takes the first item whose task would start.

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

A **zone** says how far an agent may take an item without a person. The person sorts their backlog
into three zones:

| Zone | Meaning | How the task runs |
| ---- | ------- | ----------------- |
| green | An agent may take it end to end | `intervention = "hands-off"`: the pool trigger's `lead` answers the asks |
| yellow | An agent may build it; a person approves the plan or the pull request | `intervention = "plan"`: a person approves the graded plan |
| red | A person drives it | Never picked |

The zone maps onto controls that exist. It changes no approval: an irreversible step still needs a
person's approval unless the workflow file marks it `autonomous`, and a merge or an approval
through `gh` always needs one ([guard.md](../daemon/guard.md#what-the-guard-denies)). A factory that
wants green items to open their pull requests unattended routes them to a workflow whose `open-pr`
step is `autonomous` with a reason a person wrote. The zone picks the workflow. It never edits one.

The picker reads the zone from a label by default: `zone:green`, `zone:yellow` or `zone:red`.
`[zones]` in `keep-busy.toml` may name another prefix, or an issue tracker field, for every pool.
An item with no zone, two zones or an unknown zone is red. By default, a green read from a field
counts as yellow, since who set a field cannot be read. With `trust = "any"`, a green read from a
field (`from = "field"`) is picked as green too.

By default, only a person makes an item green. The picker reads the issue's history for who set the
zone last. A zone that the factory's own login set counts as yellow at most, so a triage that files
an issue cannot also clear it to run end to end. A factory whose Linear key is its person's own
account, or whose grooming agent a person reviewed, sets `trust = "any"` in `[zones.green]`: the
picker then trusts every green label and reads no history. Whoever can add the label can then start
a hands-off task, so `priory check` warns when such a task reaches an `autonomous` irreversible
step.

Zones are not plan grades. A plan grade of green, yellow or red is an agent's verdict on one plan
([approve-by-confidence.md](approve-by-confidence.md)). A zone is a person's sorting of an issue
before any agent looks at it. The task carries the zone as a label, `zone=green`, so traces and
`priory report risk` can compare zones later. The risk estimate never sets a zone.

The pool reads the zone when the item enters it, and again when a person edits the issue's labels
while the item waits. So moving an issue from red to yellow makes it pickable at the next pick, with
no need to take it out of the view and put it back. The task copies the zone when it is requested.
A person who moves the issue to another zone later changes no running task, as editing a trigger
changes no running task.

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
and reads the focus once per run. Recommendation below.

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

Before it requests a task, the picker skips an item when:

- an active task has the item's key, or subscribes to it through a wait;
- an open pull request in the pool's repository covers the issue: its title or branch names the
  issue key, or a line of its body closes it, such as `Fixes ENG-5, ENG-6` or `Linear: ENG-6`
  ([runs.md](../daemon/runs.md#keep-busy) lists the keywords). A body that only
  mentions the key, such as a list of follow-ups, does not cover it;
- a task with the item's key ended `failed` within the pool's `cooldown`, 7 days by default, so a
  failing item does not loop;
- a person dropped a task with the item's key, until a person unskips the item or its zone
  changes: a drop is a person's no, and a clock does not overturn it;
- a person skipped it ([below](#what-a-person-sees)).

A picked item leaves its pool. Once its task ends `done`, the item comes back only on a new
`issue.entered`, such as the issue reopened into the saved view. A done task's issue that stays in
the view is never picked twice.

The task key is the one the pool's trigger makes, such as `linear:ENG-7` for
`key = "issue.identifier"` ([linear.md](../intake/linear.md#keys-and-ids)). The log keeps one
message per id, and the id holds the pool and the request that filled the item, so a restart or a
retry cannot request the same entry twice. An id by the hour would refuse a second, legitimate pick
of an issue that entered the view again within the hour.

### How a picked item becomes a task

The picker publishes the task request that the pool's trigger would have published for the item,
with these fields set or added:

| Field | From |
| ----- | ---- |
| key | the trigger's key, such as `linear:ENG-7` |
| workflow | the zone's `workflow` in `keep-busy.toml`, else the pool trigger's `workflow` |
| band | the pool's `band`, `later` by default |
| lane | the pool trigger's lane, else the lane `lanes.toml` derives |
| repo | the pool trigger's `repo` |
| intervention | the zone's |
| labels | the trigger's `labels`, plus `pool=<name>` and `zone=<zone>` |
| text | the issue's title and URL, and the trigger's `intent` and `noop` |

From there it is an ordinary task. A person moves it, holds it, answers it or drops it as any other.

### What is never picked

- An item in the red zone, with no zone, or with a zone the pool does not map.
- An item assigned to a person other than the factory's own login.
- An item with an open blocker in the issue tracker.
- An item the dedupe skips.
- Anything while the factory is paused, or outside the pools' `when` window.
- An item of a pool whose trigger failed its last poll for longer than `[intake] alarm_after`: the
  pool may hold closed issues.

A batch never forms from a pool. One item is one task.

### Failures

- **A tracker is down.** Pools fill from triggers, so a failed poll shows as the intake banner
  that exists ([desk.md](../daemon/desk.md#intake-banner)). The pool keeps its items. Past
  `alarm_after`, the picker skips that pool and the desk line says why.
- **The triage fails.** It is a task. It fails or blocks on the desk like any other task, and the
  circuit breaker stops a loop that fails the same way ([circuit-breaker.md](circuit-breaker.md)).
- **Bad config.** `priory check` refuses it with the line. A daemon reload that finds a bad
  `keep-busy.toml` keeps the last good one and posts one report from `keep-busy`, as a failed `pre`
  posts one.
- **A failed publish.** The picker retries on its next tick. The id makes a second publish of the
  same pick add nothing.

## Config and checks

```toml
# keep-busy.toml
depth = 1                       # picked tasks not yet started, at most
when = { days = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"], hours = "00:00-24:00" }

[[pools]]
name = "errors"
band = "today"
cooldown = "7d"

[[pools]]
name = "backlog"
band = "later"

[zones]
from = "label"                  # or "field"
prefix = "zone:"

[zones.green]
intervention = "hands-off"
workflow = "implement-green"    # optional

[zones.yellow]
intervention = "plan"
```

```toml
# triggers/backlog.toml
source = "linear.view"
view = "6b3c2f9a1d4e"
on = "issue.entered"
repo = "owner/name"
workflow = "implement"
key = "issue.identifier"
pool = "backlog"
intent = "Ship each backlog issue as a reviewed pull request."
```

Without `keep-busy.toml`, nothing changes. Without `pool`, a trigger requests tasks at once, as
today.

`priory check` refuses:

- a trigger `pool` that names no pool in `keep-busy.toml`, and a pool trigger without `key`;
- two pools with one name, a pool `band` the factory lacks, or a `cooldown` below `1h`;
- a `depth` below 1;
- a `[zones.red]` table, or a zone other than `green` and `yellow`;
- a zone `intervention` other than `plan` or `hands-off`, or a zone `workflow` the factory lacks;
- a `trust` other than `person` or `any`;
- a `hands-off` zone while a pool trigger has no `lead`;
- `from = "field"` without `field`, or with `prefix`, and `field` without `from = "field"`;
- a `when` that a lane's `when` would refuse;
- a step `max_per_run` or `max_per_day` below 1, or either key on a step that is not an
  irreversible model step with a `guard.allow`.

It warns for a pool no trigger fills, and for a pool trigger with `staged = true`, whose tasks stop
before writing.

## What a person sees

- `priory desk` prints one line while the picker has items and no headroom, and one per skipped
  pool:
  `keep busy: 14 items wait in 2 pools; idle: review limit, lane core/intake has 5 pull requests waiting`.
  `--json` carries them as `keep_busy`. The web view shows it as the spend caps'
  banner is shown.
- `priory pools` lists each pool with its items in pick order, each item's skip reason if any, and
  the item the picker takes next. `--json` and `GET /api/pools` return the same.
- `priory pools skip ITEM [--until TIME]` keeps an item out. `priory pools unskip ITEM` puts it
  back. `priory pools off NAME` and `on NAME` stop and restart one pool. `priory pause` stops the
  picker with everything else.
- A picked task carries `pool` and `zone` labels, so `priory tasks --label pool=backlog` lists them,
  and the person moves, holds or drops it as any task.
- An abbot that owns a pool's trigger shows the pool's next item under Watching in
  its panel ([abbots.md](abbots.md)).

## Open questions

1. **Pools or `later` tasks?** Requesting every backlog item as a queued task needs nothing new.
   Recommendation: pools, for the three reasons in [Pools](#pools).
2. **Who may set green?** The triage could propose green and pick its own issue end to end.
   Recommendation: only a person, as [Zones](#zones) states. Reading who set a label costs one
   history call per green item; a factory that cannot afford it can treat every green as yellow.
3. **Does green mean an autonomous pull request?** Recommendation: no. A zone selects intervention
   and a workflow. Only a workflow file, with a person's reason, makes a step `autonomous`.
4. **Triage on a schedule or on the webhook?** Recommendation: a schedule, every hour in work hours,
   since it reads the focus once and costs one task per run. Keep the webhook for an error that
   pages someone.
5. **Several runners?** Headroom is per runner, and each runner's state counts only its own runs.
   Answered by slice 8: a pool may name the one `runner` that picks from it. Without one, every
   runner picks from it, and the first pick of an item in the log claims it.
6. **When may the picker pick?** Recommendation: always, inside `when`, and a usage cap's ceiling
   and deadline bound what a night spends.

## Slices

Each slice ships alone and is useful alone. Rolling one back is a revert of its pull request.
Removing `keep-busy.toml` and the `pool` keys turns every slice off: triggers request at once again,
and the pools' items are dropped.

1. **Pools and the picker, yellow only.** Built. See [Keep busy](../daemon/runs.md#keep-busy). The
   trigger key `pool`, `keep-busy.toml` with `depth`, `pools` and `band`, the headroom test against
   the queue's start checks, and `priory pools`. The zone label is read, and only `zone:yellow`
   items are picked, with `intervention = "plan"`. Red, missing, double and unknown zones are never
   picked. The walk is strict: the first pool whose item cannot start stops it. A person's drop
   keeps the item out until `priory pools unskip`, and any usage cap that holds, a stale or missing
   reading included, stops the picker. In a factory of several runners, each pool names the one
   `runner` that fills and picks it. Tests: CLI tests where a pool event makes no task; an idle
   queue picks one yellow item; a red, an unzoned and a green item are not picked; a startable
   queued task, the pause, a review limit or a spend cap picks none; `depth` bounds unstarted picks;
   an active key and an open pull request skip an item; a picked item leaves its pool and a done
   task's item returns only on a new `issue.entered`; `issue.left` removes it; and the `priory
   check` rules; a missing or stale usage reading picks nothing; a dropped item is picked again only
   after `unskip`; a pool pinned to one of two runners fills and picks only there, and `priory
   check` refuses an unpinned pool with several runners.
2. **Green and the zone table.** Built. `[zones]` with its prefix or field, green's
   intervention, and each zone's `workflow`. Tests: each zone's request fields; a green label that
   the factory's own login set last is picked as yellow; a zone change after the pick changes no
   task.
3. **The walk past a full lane, cooldown and drops.** Built. See [Keep
   busy](../daemon/runs.md#keep-busy). A lower pool's item starts while a higher pool's items wait
   on their own lane, and `cooldown`. Tests: a full lane lets a lower pool's item start; a factory
   cap stops the walk; a failed item waits out its cooldown; a dropped item is picked again after a
   zone change.
4. **The desk.** Partly built: CLI. See [Keep busy](../daemon/runs.md#keep-busy). The `keep_busy`
   line, `skip`, `off` and `on`, the report a reload posts for a bad `keep-busy.toml`, from a web
   view design a person reviewed. The CLI part is on `main`: the verbs, the line in `priory desk`
   and its `keep_busy` field in `/api/desk` with an off pool and a down tracker, and the reload
   report. The field carries `green`, who green trusts, and the web view shows a banner while green
   trusts any setter. The web view's keep-busy line waits for a reviewed design. Tests: CLI tests
   on each verb and the line's reasons.
5. **Focus.** Built. See [Focus](#focus). `priory tasks --label KEY=VALUE`, and the errors triage's
   read of the focus tasks. Tests: a pick's task with `focus=<date>` lists under the filter, and
   another date's does not.
6. **The errors starter.** Built. See `examples/errors/` and [Write
   caps](../daemon/guard.md#write-caps). An `examples/` folder with the triage workflow, its
   schedule, the guard on tracker writes, `max_per_run`, `max_per_day` and the errors pool trigger.
   Tests: `priory check` on the folder; a fake agent that files one issue only in the filing step; a
   closed issue that names an error tracker issue stops its refiling; and a run with five matches
   files three, and a day's runs stop at ten. The caps apply only where a step sets them, as
   `max_prs` does, and the example sets 3 and 10. The example's `bin/filed` script does the dedupe,
   since Priory does not read the issue tracker's closed issues.
7. **Usage caps on the desk.** Not built. Slice 1 already stops the picker on any usage cap that
   holds. This slice names the stale reading in the desk's `keep_busy` line. Tests: a reading at the
   ceiling and a stale one show their reason on the line.
8. **Weights and several runners.** Built. See [Several runners and one
   pool](../daemon/runs.md#several-runners-and-one-pool). A `weight` per pool, its part of the last
   20 picks of the weighted pools, as [Order and starvation](#order-and-starvation) explains. It
   replaced a `share` per pool, a percent of recent picks. A pool without `runner` is shared: every
   runner fills it, the first pick of an item in the log wins, and a pick whose runner lost its
   lease before claiming its key is released back to the pool. Tests: two runners pick distinct
   items, on herdr-bus and on Postgres; a pick of a runner whose lease ended is released and picked
   by the other; a claim that lands after its release takes the item out again; a second pick of one
   item is dropped, on herdr-bus and on Postgres; a pinned pool still fills and picks on its one
   runner; weights of 2 and 1 give exactly 200 and 100 of 300 picks; weights of 1 and 1 alternate,
   and no weight gives the lower pool no pick; the window counts no pick of a pool turned off or
   pinned to another runner; an empty pool takes back at most its part of the window; weights of 1
   and 10 give the light pool about one pick in 11; `priory pools` names the pick of the weighted
   order; `check` refuses `share`, a weight outside 1 to 10 and a pool without weight between
   weighted pools.
