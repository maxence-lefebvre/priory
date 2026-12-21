# The keep-busy picker in the intake

This page explains how one keep-busy picker, run by the intake, could pick for every runner of a
factory, so that one issue never gets two tasks. It answers where the picker runs, how it learns
each runner's room, how a pick reaches a runner, how it dedupes, what state moves, and what happens
on a failure. It holds the options it rejects, the slices in build order and the open questions.

Status: designed. No slice is on `main`.

## Why

Each runner's daemon runs its own picker ([runs.md](../daemon/runs.md#keep-busy)). A shared pool's
first pick of an item in the log wins
([Several runners and one pool](../daemon/runs.md#several-runners-and-one-pool)), so two runners
never pick the same item at once. But each picker decides what to skip from its own state file, and
an issue can reach two runners under two workflows.

Take an issue `ENG-7` in the backlog view. An intake trigger starts a `groom` task on runner A. The
groom labels the issue's zone and builds it. The label puts `linear:ENG-7` in a shared pool, and
runner B's picker requests `implement` for it. B finds no reason to skip:

- Subjects join requests only in one workflow
  ([ADR 0007](../adr/0007-a-tasks-subjects-join-its-requests-under-any-key.md)), so A's `groom`
  claim does not cover B's `implement`.
- B reads the active key, the open pull request, the cooldown and a person's drop from its own
  `tasks` table. A's task is in A's state file.
- B finds A's pull request only through the picker's own search on GitHub, which keeps a found
  pull request for an hour, and only once A has opened it.

Two builds and two pull requests follow. A fix of the picker's request key stops most of these
duplicates. It still leaves several pickers, each with a partial view, racing on the log. This note
designs one picker that reads every runner's claims, holds and posts.

## What exists today

The note builds on these, and changes none of their rules:

- **Pools and the picker.** [keep-busy.md](keep-busy.md) explains pools, zones, headroom, weights
  and the skips. [runs.md](../daemon/runs.md#keep-busy) explains what is built, and
  [keep-busy.md](../reference/keep-busy.md) lists the keys.
- **Claims and leases.** The first claim of a key in the log wins. A claim carries the request's
  subjects. A picked request names its runner, and only that runner claims its key. A runner's
  lease ends 30 minutes after its last `priory.runner.alive`
  ([runners.md](../daemon/runners.md#claims),
  [ADR 0003](../adr/0003-runners-own-tasks-through-claims-and-leases-on-the-shared-log.md)).
- **What crosses the log.** Every runner stores every claim, hold and alive message. An `ended`
  hold says how the task ended. Each task's post carries its pull request
  ([runners.md](../daemon/runners.md#every-runners-tasks)).
- **Runner filters.** A runner claims only the tasks its filters accept
  ([runners.md](../daemon/runners.md#placing-tasks-with-filters)).
- **The intake.** `priory intake` is its own process in every factory, on a runner or on the
  diocese ([intake/README.md](../intake/README.md), [diocese.md](diocese.md#what-runs-where)). It
  keeps no state file of its own and reads the log as its consumer `priory.intake`
  ([watches.md](../intake/watches.md)).

## Where the picker runs

In a factory of several runners, the picker runs in the intake, one per factory, and the daemons
stop walking pools. Each daemon keeps
what only its machine knows: its headroom, its filters, its claims and its tasks.

The split follows what each side can see. The intake reads every runner's messages and polls the
trackers with read-only tokens, so it can see every task of an issue and read who set a label. Only
the runner knows its machine room, its spend and usage caps, its review limits and its lanes'
`max_running` ([Headroom](keep-busy.md#headroom)). So the runner says when it has headroom, and the
intake says what it gets.

The intake picks only where ownership applies: in a factory of two or more runner files
([When ownership applies](../daemon/runners.md#when-ownership-applies)). Only there do tasks cross
the log as claims and holds, and only there can two pickers disagree.

A factory of one runner keeps its daemon's picker, with every pool, zone, weight and verb, whether
its intake runs beside the daemon or not. Its one picker already sees every task, since every task
is in its one state file, and it publishes no claim the intake could read. The walk stays one
function in `priory-core`, which the daemon calls with one runner and the `priory intake` command
calls with several, so the rules do not fork.

With `picker = "intake"`, a factory that adds its second runner file moves its picks to the intake
at the intake's next start, and the first runner's daemon stops its walk as it reads the new file. [Upgrading a running
factory](#upgrading-a-running-factory) covers a factory that already has several runners.

## Each runner's room

### The want

This note adds one term:

| Term | Meaning |
| ---- | ------- |
| Want | A runner's message that it can start one picked task now, with the lanes and triggers it cannot start |

A runner publishes a want, `priory.pool.wanted`, when its daemon passes the checks the picker passes
today before it walks: the queue started nothing, no queued task waits for room, fewer picked tasks
than `depth` have not started, no usage cap holds, the factory is not paused, and the machine has
room ([runs.md](../daemon/runs.md#keep-busy)). It names:

| Field | Meaning |
| ----- | ------- |
| `runner` | The runner that wants a pick |
| `full` | The lanes and triggers at their `max_running`, the lanes and batches at the review limit, and the lanes and triggers at a spend cap |
| `want` | The want's id, a UUID |

`full` carries the reasons of the would-be task's own that let the walk pass to the next item
([Order and starvation](keep-busy.md#order-and-starvation)). A reason that holds every task stops
the runner from sending a want at all, so the intake never sees it.

### How stale it can be

A runner keeps at most one open want. It sends a new one when its pick lands as a claim, when the
intake answers that no item fits, or 2 minutes after the last one, while its checks still pass.
The intake answers only the newest want of each runner, and only while it is less than 2 minutes old
in log time. So a want describes the runner's room as of at most 2 minutes ago, and the runner
checks again before its pick starts: a picked task passes the queue's start checks like any task.

The intake reads the log once a second for wants, picks and claims, apart from its 60-second source
polls. A want is answered within a few seconds of reaching the log.

### When the intake cannot tell

No want means no pick. A runner whose want is older than 2 minutes, whose lease ended, or whose
want names a pool or lane the intake's factory copy lacks gets nothing. Headroom fails closed, as it
does today ([Headroom](keep-busy.md#headroom)): a silent runner never reads as a runner with room.

Rejected: reading room from `priory.runner.alive` and claims. An alive message comes once a
minute and carries only the runner's jam. Adding headroom to it would put spend, usage and review
limit numbers on the log for the intake to recompute, and the intake would still guess wrong
between two alive messages.

## How a pick is published and claimed

### Targeted at the runner that wanted it

The intake answers a want with the picked task request that a runner's picker publishes today
([events.md](../reference/events.md)): `picked`, `pool_item`, the pool's band, the zone's
`intervention` and `workflow`, and `runner` set to the runner that wanted it. Only that runner
claims its key, as [Claims](../daemon/runners.md#claims) says. The claim rule does not change.

The pick's id derives from the want's id. Two intakes that answer one want, such as an old intake
not yet stopped during a move to the diocese, publish under one id, and the log keeps the first.

Rejected: a pick open to whichever runner claims first. The intake would have to pick before it
knew which runner could start the task, so a runner with no headroom could win the claim and queue
the task behind its own work, while another runner sits idle. A runner whose filters accept the
task but whose lane is full would win just as often. A want ties the pick to a runner that has room
for it now.

### Pools, labels and runner filters

- **Pinned pools.** A pool with `runner` answers only that runner's wants. A shared pool answers
  every runner's.
- **`pool=` and `zone=` labels.** The pick sets them as today
  ([How a picked item becomes a task](keep-busy.md#how-a-picked-item-becomes-a-task)), so
  `priory tasks --label pool=backlog` lists the same tasks.
- **Runner filters.** The intake reads each runner's filters from `runners/` in its copy of the
  factory, and skips an item whose labels the wanting runner's filters refuse now. The runner checks
  its filters again when it reads the pick, on its own clock and copy of the files.
- **`full`.** The walk passes over an item whose lane or trigger the want lists, and goes on to the
  next item and the lower pools.
- **Weights.** The window of the last 20 picks counts every pick the intake made, so weights split
  picks across the factory and not per runner.

### A runner that cannot take its pick

A runner can read a pick it can no longer start: its filters' window closed, a person paused it, or
its copy of the factory differs. It publishes `priory.pool.released` for the pick, with a new
`reason` field, instead of claiming the key. Every machine puts the item back in its pool, as after
a lease ends ([events.md](../reference/events.md#priorypoolreleased)). Its next want carries on.

## Dedupe

One issue never gets two tasks because one picker checks every task on the log before it picks, by
subject, across workflows. The intake passes over an item when any of these holds for one of the
item's subjects:

1. **An active task.** A claim of any key whose hold is not `ended`, on any runner, in any
   workflow. So A's `groom` of `linear:ENG-7` keeps the `implement` pick out until the groom ends.
   Today's rule compares subjects within one workflow; that rule stays for routing a request into a
   task, and the picker widens it.
2. **An open pull request.** A task post that lists an open pull request, on any runner, or the
   GitHub search the picker runs today, now run by the intake with its read-only token.
3. **A pick in flight.** A pick of the subject whose claim has not landed and that was not
   released.
4. **A recent failure.** An `ended` hold with outcome `failed` within the pool's `cooldown`.
5. **A person's no.** An `ended` hold with outcome `person`, until a person unskips the item or its
   zone changes, and a person's claim on the key ([events.md](../reference/events.md#priorykeyclaimed)).
6. **A skip.** A person's skip of the key ([What moves](#what-moves)).

Subjects tie keys of one issue together: a pick of `linear:ENG-7`, a `priory request --key
cli:ENG-7` and a trigger's `linear:ENG-7` share the subject `linear:ENG-7`
([Subjects](../intake/task-requests.md#subjects)). A request without subjects, from an older build,
has its key as its only subject for the picker, so `cli:ENG-7` from such a build still matches only
`cli:ENG-7`.

### Groom then implement

A widened rule must not stop a workflow that is meant to follow another. After A's `groom` ends
`done`, its claim's hold is `ended` and rule 1 no longer holds. The item, back in its pool with its
new zone, may be picked for `implement`. A groom that failed keeps the item out for the cooldown,
since rule 4 reads the hold of any key of the subject.

The settle rule stays as it is: a pick of an item whose issue's last task in the pick's workflow
ended `done` settles with no run.

## What moves

### From each daemon's state to the intake's

| Table | Today | With the picker in the intake |
| ----- | ----- | ----------------------------- |
| `pool_items` | each runner fills it | the intake |
| `pool_reads`, `pool_pick_zones` | each runner | the intake: it reads who set a green label |
| `pool_status` | each runner | the intake: it knows each pool trigger's poll health first-hand |
| `pick_windows` | each runner, counting every runner's picks | the intake |
| `pool_claims` | each runner, for shared pools | the intake: it releases picks |
| `pool_skips`, `pool_unskips`, `pool_off` | each runner, set by the CLI on that runner | the log, as messages; the intake keeps the current set |
| `pool_picks` | each runner | each runner keeps the picks it claimed, to count `depth` and to record a drop's zone |

The intake gets a state file of its own, `PRIORY_INTAKE_DB`. It holds a cache: the intake rebuilds
it from the log when it is missing, from the pool triggers' requests, `issue.left` events, picks,
releases and the pool verbs' messages. A green item's setter is read again after a rebuild.

### The pool verbs on the log

`priory pools skip`, `unskip`, `off` and `on` act only on the runner that runs them today. They
become log messages, `priory.pool.skipped` and `priory.pool.turned`, which the intake applies, so a
verb acts on the whole factory from any machine. `off` on a shared pool then stops it everywhere.

### Upgrading a running factory

Old and new builds share a log for a while. The move is a switch in `keep-busy.toml`,
`picker = "intake"`, that a person sets once every machine runs a build that knows it:

1. **Upgrade the intake.** With `picker` unset, it keeps its pools and runs its walk in shadow:
   it records what it would pick for each runner's pick, and publishes nothing.
2. **Upgrade every runner.** A new runner publishes its existing skips, unskips and offs once on
   its first tick, as runners publish their old settles
   ([runners.md](../daemon/runners.md#placing-tasks-with-filters)). Its alive message carries
   `wants = true`. It keeps its own picker while `picker` is unset.
3. **Set `picker = "intake"`.** Each new runner stops its own walk and sends wants. The intake
   answers them.

A runner left on an old build sends no wants and keeps picking by itself, with today's
duplicates and no worse. The intake lists it on the desk: `keep busy: runner b picks by
itself: upgrade it`. An old build refuses the unknown `picker` key, so its reload keeps its last good
`keep-busy.toml` and goes on picking; upgrading it ends that. Rolling back is unsetting `picker`:
the runners walk again from the pools they kept.

## Failure

- **The intake is down.** No item is picked. Started and queued tasks run on, since they never
  needed the intake. A runner whose wants go unanswered for 10 minutes shows `keep busy: the
  intake answers no want since 12:04` on its desk line. No runner falls back to its own picker:
  one that did would bring back the duplicates while the others wait. The pools fill only through
  the intake's polls anyway, so they stop changing too.
- **A runner is asleep.** It sends no want, so the intake picks nothing for it. A pick it received
  before it slept and did not claim is released once its lease ends, by the intake, as runners
  release it today ([Several runners and one pool](../daemon/runs.md#several-runners-and-one-pool)).
  A pick it claimed is its task, and moves only as a `waiting` task does.
- **A pick no runner claims.** The runner that wanted it either claims it, releases it with a
  reason, or loses its lease. The intake also releases a pick still unclaimed 10 minutes after it
  reached the log while its runner's alive messages go on, with the reason `not claimed`, and that
  runner's later wants get other items for an hour.
- **The intake and a runner disagree on the factory.** A pick that names a pool, lane or workflow the
  runner lacks is released with the reason, and the intake's desk line names the runner. [One
  factory record](factory-sync.md) would close the gap.

## Rejected options

- **Each daemon reads the other runners' tasks before it picks.** Each runner already stores every
  claim, hold and post, so each picker could skip by subject across workflows. It keeps several
  pickers racing: B's read of the log can come before A's claim lands, and both pick. It keeps the
  picker's state, skips and weights once per runner. The widened subject rule is still worth
  shipping as slice 1, since the intake needs the same rule.
- **One daemon picks for all, chosen by a lease.** The chosen daemon would still need every
  runner's headroom, so it needs wants too. Its lease takes 30 minutes to move, so a sleeping laptop
  that held it would stop every pick for that long. The intake already runs once per factory.
- **Pin every pool to one runner.** It works today with `runner`, and two pools of one tracker then
  never share capacity: one runner sits idle while the other's pool waits.
- **A lock in the log.** Postgres could serialize picks with an advisory lock, but herdr-bus has no
  lock ([ADR 0002](../adr/0002-a-factory-chooses-herdr-bus-or-postgres-for-its-event-log.md)), and
  a lock orders picks without giving any picker a full view.

## Later slices

Each slice ships alone, and rolling one back is a revert of its pull request.

1. **Pick by subject across workflows.** Not built. The daemon's picker passes over an item whose
   subject any active claim holds, in any workflow, on any runner, and reads cooldowns and drops
   from `ended` holds of any key of the subject. Tests: a `groom` claim on one runner keeps another
   runner's `implement` pick out until it ends; a failed `groom` keeps it out for the cooldown; a
   done `groom` lets the `implement` pick through.
2. **The pool verbs on the log.** Not built. `skip`, `unskip`, `off` and `on` publish messages that
   every runner applies, and an upgraded runner publishes its existing ones once. Tests: a skip on
   one runner keeps the item out on the other; `off` on a shared pool stops every runner's walk.
3. **The intake's pools in shadow.** Not built. `PRIORY_INTAKE_DB`, the rebuild from the log, the
   green setter read, the pull request search, and the walk run for each pick a runner makes,
   recording the intake's choice. `priory pools --intake` lists where the two differ. Tests: a
   rebuild from the log gives the same pools as a fresh fill; the shadow walk on two runners' picks
   names the same item.
4. **Wants and targeted picks.** Not built. `picker = "intake"`, `priory.pool.wanted`, `wants` on
   the alive message, the intake's answer, a runner's release with a reason, and the intake's
   release of an unclaimed pick. Tests: two runners' wants get distinct items; a want with a full
   lane gets a lower pool's item; a stale want gets none; a pinned pool answers only its runner;
   an old runner keeps its own picker and shows on the desk.
5. **The desk from the intake.** Not built. `priory pools` and the `keep_busy` line in
   `/api/desk` read the intake's view on every machine, with the silent intake and the old
   runner lines. The web view part waits for a reviewed design, as keep-busy slice 4 does.
6. **The intake picks by default with several runners.** Not built. `picker = "intake"` becomes
   the default in a factory of two or more runner files, and the daemon's pool tables there are
   deleted after a release that reads them for the move. A factory of one runner keeps its
   daemon's picker. Tests: the keep-busy CLI tests on two runners pass with the intake picking; a
   factory that adds a second runner file moves its pools to the intake.

## Open questions

1. **Should a factory of one runner use the intake's picker too?** It would leave one place that
   picks. It would also need its daemon to publish a claim and a hold for every task, which a
   factory of one runner does not do today. Recommendation: no, as [Where the picker
   runs](#where-the-picker-runs) says. Revisit if one runner ever publishes its holds for another
   reason, such as [task handoff](task-handoff.md).
2. **Where does `PRIORY_INTAKE_DB` live on the diocese?** Recommendation: beside the intake's
   service, as a cache only, so a lost file costs one rebuild and no data.
3. **How long is a want good for?** Recommendation: 2 minutes, twice the alive interval. A shorter
   life means more wants on the log; a longer one lets a pick land on a runner that filled up.
