# Moving tasks to a runner with room

This page explains how a task that waits for room on a busy runner could move to a runner of the
same factory that has room, through the claims the log already orders. It also explains how the
keep-busy picker could move from each daemon to the intake, so one picker places each pick on the
runner that has room. Both share one model of a runner's room. The note builds nothing: it holds
the decisions, the options each one rejects, and the slices.

Status: slices 1 and 2 are on `main`: runners send wants and `priory runners` shows them. Nothing
answers a want yet.

## Why

A task stays on the runner that claimed it. A `waiting` task moves only when its owner's lease
ends, 30 minutes after the owner's last `priory.runner.alive`, and a `kept` task moves only when a
person runs `priory give` ([runners.md](../daemon/runners.md#holds-and-leases)). A runner that is
up but overloaded sends an alive message every minute, so its lease never ends. Its queue shows
`waits for room: load 108.00 on 22 CPUs, keeps it under 19.80`, and every task behind the head
waits behind it ([room.md](../daemon/room.md)), while another runner of the factory sits idle. The
wait has no bound but the load itself.

Keep busy has the same blind spot. Each daemon's picker requests a task only when its own machine
has headroom ([runs.md](../daemon/runs.md#keep-busy)). The shared log already resolves two picks of
one item, since the first claim of a key wins. What no picker can do is place a pick: each one sees
only its own room, so the factory's picks go to whichever runner happened to look first, not to the
runner with the most room.

## What exists

- **Claims, holds and leases.** The first claim of a key in log order wins. An owner publishes
  `kept` and starts a task's first run only once it reads that hold back, so a takeover that lands
  first wins and no task runs twice
  ([runners.md](../daemon/runners.md#why-no-task-runs-twice),
  [ADR 0003](../adr/0003-runners-own-tasks-through-claims-and-leases-on-the-shared-log.md)).
- **Room.** Each runner measures memory, disk and CPU load live before each admission, and the
  reasons are local. `priory.runner.alive` carries `runner`, `jam` and `features`
  ([events.md](../reference/events.md#prioryrunneralive)), and the want below carries room
  ([runners.md](../daemon/runners.md#room-on-the-log)).
- **Task handoff.** [task-handoff.md](task-handoff.md) designs how a started task moves at its
  current step: the `priory.task.handoff` message, the `parked` hold, the push before release, and
  a fresh session with a handoff prompt. This note reuses it and does not repeat it.
- **Cloud runs.** An agent with `harness = "claude-cloud"` takes no room on the runner
  ([cloud.md](../daemon/cloud.md), [cloud-runs.md](cloud-runs.md)).
- **The picker in the intake.** A closed note on running the picker in the intake proposed a
  runner's *want* and targeted picks. Its premise, that several pickers make duplicate tasks, was
  wrong: the log already merges duplicate picks. Its room model is kept here, for placement.

## Non-goals

The design takes the smallest step past today: a busy runner offers waiting work, a task can move
at a step boundary, and the intake picks for room. It leaves out what a general scheduler does,
since a factory runs on a few machines a person owns, laptops sleep, and an agent session holds
state that does not travel.

- **Preemption.** No task stops another to take its room. A stopped agent loses its turn's work
  and its prompt cache, and the factory has no task whose deadline is worth that. An [urgent
  wake](urgent-wakes.md) already stops runs at a turn end on one machine when a person needs it.
- **Bin packing by resources.** No placement fits tasks to machines by their declared memory, disk
  and CPU. Agents' `memory` is an estimate, a build's peak is unknown until it runs, and the
  [memory gate](../daemon/memory-gate.md) admits each heavy command on its own machine. A want only
  says that one more task fits now, which is all a few machines need.
- **Live migration of a running session.** A running turn never moves. Its process, transcript,
  open files and environment belong to one machine, and a step boundary carries what matters
  through the log and git ([Options rejected](#options-rejected)).
- **Autoscaling.** No runner is started or stopped to meet the queue. The machines are a person's
  own: a laptop sleeps when its owner closes it, and a desktop is on when its owner wants it.
  Extra capacity on demand is a [cloud run](#cloud-overflow), which needs no machine at all.

## New terms

| Term | Meaning |
| ---- | ------- |
| Want | A runner's message that it can start one more task now, with what it cannot start |
| Offer | An owner's message that releases one of its tasks to a runner whose want it answers |
| Overflow agent | A cloud agent that runs a step the task's runner has no room for, instead of a move |

Each is proposed for the [Concepts](../prd.md#concepts) table once its slice lands.

## A runner's room on the log

Both offers and the intake's picker need to know which runner has room. They read it from one
message, the want, so the factory has one room model.

### The want

A runner publishes `priory.runner.wanted` when it could start one more task now: its queue started
nothing on its last pass, no queued task waits for room, no usage cap holds, the factory is not
paused, and the machine has room for its agents' default `memory`. The want names:

| Field | Meaning |
| ----- | ------- |
| `runner` | The runner that has room |
| `want` | The want's id, a UUID |
| `room` | Its free memory and disk past its floors, and its CPU load against its ceiling, as numbers |
| `full` | The lanes and triggers at their `max_running`, the lanes and batches at the review limit, and the lanes and triggers at a spend cap |
| `clones` | The repositories it already has a clone of, for the [cost rule](#cost) |

A runner sends a new want when its last one was answered, or 2 minutes after its last one while its
checks still pass. Every reader keeps only each runner's newest want, and only while it is less than
3 minutes old in log time. The life is longer than the renewal period, so a runner whose room holds
never reads as full between two wants. A want can wait up to 3 minutes queued before its runner
publishes it, and log time moves once a minute with the alive messages. So a want describes a
runner's room as of up to about 7 minutes ago. The runner checks its room again before it starts
anything a want brought it: a moved or picked task passes the queue's start checks like any task.

On herdr-bus, a message keeps its sender's time, so a want's age compares the wanting runner's
clock with the reader's ([runners.md](../daemon/runners.md#holds-and-leases)). Clock skew only
lengthens or shortens a want's life. It costs a decline at worst, never a double run, since the
runner checks its room again and the claim rules below read log order, not times.

### One answer per want

A want is answered by an offer or by a pick. Each names the want's id. The first answer in log
order takes the want, and every machine computes the same. The runner releases a later answer to
the same want with the reason `want taken`, and its next want carries on. So an offer and a pick
that race for one runner's room never land on it together.

### When room is unknown

No live want means no room. A runner whose want is 3 minutes old or older, whose lease ended, or that
sends no wants because its build predates them gets no offer and no pick. Room fails closed, as
[headroom](keep-busy.md#headroom) does today: a silent runner never reads as a runner with room.

Rejected: room on the alive message. It comes once a minute, so a reader would guess wrong between
two of them, and every reader would recompute spend, usage and review limits it cannot see. A want
is the runner's own verdict, sent only when it is true.

## Offer on no room

### When an owner offers

An owner offers a `waiting` task when all of these hold:

1. The task waits for machine room, memory, disk or CPU, or waits behind a task that does, and has
   waited so without a break for `offer_after`, 10 minutes by default. A lane's `max_running`, a
   review limit, a spend or usage cap, a filter or a shared session is not a lack of room, and
   another runner would hit the same limit.
2. Another runner has a live want, and that runner's filters, read from the owner's copy of
   `runners/`, accept the task's labels now.
3. Nothing pins the task to its runner ([Never offered](#never-offered)).

The owner offers its queue's tasks in queue order, one per live want, so the head that waits longest
moves first.

### Never offered

- A task picked from a pool with `runner` set, which a person pinned to this runner.
- A task a person gave to this runner with `priory give`: the person chose the runner.
- A lead, consult, investigator or sweeper task, which stays on the runner of the ask, consult or
  stall it serves.
- A held batch entry whose edge to another entry stays on this runner.
- A started task, unless it meets [Move at a step boundary](#move-at-a-step-boundary).

### What it publishes

`priory.task.offered` names the key, the task's generation, the want it answers, the runner `to`
that sent the want, and the room reason, such as `load 108.00 on 22 CPUs`. For a started task it
follows the task's `priory.task.handoff` and `parked` hold, as [task
handoff](task-handoff.md#what-must-travel) describes.

### How the other runner claims it

The offer is targeted. Only `to` claims, as only the named runner claims a targeted pick today
([runners.md](../daemon/runners.md#claims)). Before it claims, `to` checks its filters on its own
clock, its room, and that it would start the task at once. If any check fails, it publishes
`priory.task.declined` with the reason, and the owner may offer the task to the next want.

A claim that answers an offer does not move the key by itself. The owner's consent, on the log,
hands the task over:

1. **The claim.** `to` claims the key, naming the offer. The claim is valid when the key is still
   `waiting` or `parked` at the offer's generation at the claim's place in the log, and no message
   that voids the offer comes between them.
2. **The owner's consent.** The owner reads the claim. If no `kept` of its own comes before the
   claim in the log, it publishes an `ended` hold for that generation, outcome `moved`, with the
   reason `moved to runner b: no room on a for 10 minutes`, and drops its copy. If its `kept` came
   first, the claim loses and the owner keeps the task.
3. **The destination's first run.** `to` owns the key from the owner's `moved` hold on. It publishes
   its own `kept` after that hold, and starts the first run only once it reads that `kept` back, as
   for any task.

These messages void an offer: any `priory.task.held` of the key, from any runner, and any other
`priory.task.claimed` of the key, such as a takeover, a gift or another runner's claim of a new
request. A later offer of the key replaces it. Other messages about the key never void it: a
`priory.task.requested` of the same key joins the task wherever it ends up, and task posts, asks and
answers change no ownership.

Why no task runs twice: a run starts only after its runner reads its own `kept` back, and the
destination publishes `kept` only after the owner's `moved`. An owner that published `ended` never
runs the task again, so the owner's consent on the log takes the place of the lapsed lease in
[Why no task runs twice](../daemon/runners.md#why-no-task-runs-twice). That page names one way for
a waiting key to change hands, a takeover after a lapsed lease. A move adds a second: the owner's
own `moved` hold, which the new owner reads before its first `kept`. A runner cut off from the log
cannot read the hold it waits for, so it starts nothing in the meantime, whichever side of the move
it is on.

## Move at a step boundary

A started task may move only between two steps, when its next step starts a fresh session and
nothing of it runs anywhere. That is when it is `queued` or `ready` for its next step and:

- its branch is pushed, with the WIP commit and push of [task
  handoff](task-handoff.md#the-worktree) done before the offer;
- its next step's agent has no session in this task yet, such as a `review` step after a `build`
  step, so the destination loses no conversation and only adds the handoff prompt
  ([task handoff](task-handoff.md#the-session));
- its outbox holds no `uncertain` prompt ([outbox.md](../daemon/outbox.md#prompt-states));
- its handoff message fits in 64 KB.

A started task never moves while:

- a turn runs, or a code step's command runs;
- it has a [kept run](../daemon/kept-runs.md), whose process its next wake resumes;
- its next step resumes a session, a per-task one of the same agent or a `shared` one;
- it has an open ask or wait. An asleep task moves only through task handoff's lease and `priory
  away` rules, since nothing waits for room there;
- an [agent terminal](agent-terminals.md) of it is open;
- it is one of the tasks that are [never offered](#never-offered).

A started task becomes offerable only with `started` turned on ([Cost](#cost)), since its move
costs a cold worktree and a lost conversation.

## What a move carries

A never-started task carries nothing new: the destination creates it from its request, as a
takeover does today. Its later requests, labels and subjects are on every runner already.

A started task carries what [task handoff's table](task-handoff.md#what-must-travel) lists: step,
state and generation, the request and later requests, subjects, open holds, every earlier result,
the plan and brief, queued prompts, approvals, and the pushed branch. Two parts are worth naming:

- **The journal.** A trigger's journal already lives on the log ([journals.md](journals.md)), so it
  needs nothing.
- **The task's history.** Its runs, traces and events stay in the old runner's state, as they do
  for any moved task. The destination's task links the old one by key and runner, and the task
  page on either machine shows both through [every runner's
  tasks](../daemon/runners.md#every-runners-tasks).

What stays behind on the old runner: the session's transcript, the worktree with its build output
and dependency caches, any kept process, snoozes, and the runs' traces. The old worktree is
removed by the sweep once its branch is on the remote, as for any retired task.

## Destination fit

A destination sends no claim unless all of these hold. Each check runs on the destination, since
only it knows its own environment, and an owner's check before its offer only saves a decline.

- **Runner filters.** Every filter of `runners/<destination>.toml` whose window is open accepts the
  task's labels, as for any claim ([runners.md](../daemon/runners.md#placing-tasks-with-filters)).
- **Pools.** A task picked from a pool with `runner` set is never offered: the person pinned it.
  `pool=` and `zone=` labels travel as labels, so `priory tasks --label pool=backlog` still finds
  the task on its new runner.
- **`match` rules.** A filter's `match` is read from the destination's own copy of `runners/`, so
  two copies that differ decide on the destination's side, and the owner's read only chooses whom
  to offer.
- **Repositories.** The destination has the factory's checkout, and a clone of the task's
  repository or the access to make one. A clone it cannot make is a decline with the git error.
- **Secrets.** Each secret the task's steps name resolves on the destination at runtime, from its
  own environment ([`[secrets.<name>]`](../reference/factory.md#secretsname)). The destination
  checks that each `env` is set, and never puts a value on the log. A missing one is a decline
  that names the secret.
- **`trust_worktrees`.** It is a factory key, so it is the same on every runner. A destination
  without `direnv` starts the run without the worktree's environment, as it does for its own tasks.

## Cost

A move is not free. On the destination, the task's repository may have no clone, the worktree has
no dependency install or build output, and a started task's agent starts a new conversation. The
setup recipe of [`[repos]`](../reference/factory.md#repos) runs again.

The rule a person tunes lives in a `[moves]` table of `factory.toml`, and a runner file may replace
it for its own machine:

| Key | Default | Meaning |
| --- | ------- | ------- |
| `offer_after` | `"10m"` | How long a never-started task waits for room before it is offered |
| `started` | `false` | Whether a started task may be offered at a step boundary |
| `started_after` | `"30m"` | How long a started task waits for room before it is offered |
| `prefer_clones` | `true` | Whether a want whose `clones` has the task's repository goes first |

Moving is worth it when the wait is longer than the cold start. The cold start for a never-started
task is a clone and a setup recipe, a few minutes; for a started task it is that plus a build and
the agent's lost context, so its default is longer. With `prefer_clones`, the owner offers to a
runner that has a clone first, and to another only when none does.

The desk shows each move with its wait, so a person can see whether `offer_after` is too short:
`moved linear:ENG-7 to b after 12 minutes waiting for room on a`.

## Cloud overflow

The same moment can send a step to a cloud run instead of another machine. An agent names an
overflow agent with `overflow = "<agent>"`, whose `harness` is `claude-cloud`. When an owner would
offer a task and no runner has a live want for `overflow_after`, 20 minutes by default, the owner
runs the task's next step on the overflow agent instead.

- It is not a move. The task stays on its runner, which starts the cloud session and polls its
  branch as for any cloud run. No claim and no offer go on the log.
- It needs what a cloud run needs: the repository's `cloud = true`, a clean worktree on the task's
  branch, and a step that starts a fresh session ([cloud.md](../daemon/cloud.md)).
- A cloud run takes no room on the runner, so it holds back no one in the queue
  ([room.md](../daemon/room.md)).
- Another runner goes first by default, since a cloud run gives up the overlap hold and asks
  without the gateway. A person who prefers the cloud sets `overflow_after` below `offer_after`.

## The keep-busy picker in the intake

### Why the intake

The intake runs once per factory, on a runner or on the [diocese](diocese.md), and reads every
runner's messages. With wants on the log, it sees every runner's room in one place, so it can place
each pick on a runner that can start it now. The daemons stop walking pools. Each daemon keeps what
only its machine knows: its room, its filters, its claims and its tasks.

### What the intake learns about room

The intake reads the same wants that offers read ([A runner's room on the
log](#a-runners-room-on-the-log)). It answers only the newest want of each runner, and only while it
is less than 3 minutes old in log time, so a pick rests on room up to about 7 minutes old, as [The
want](#the-want) counts it. It reads the
log once a second for wants and claims, apart from its source polls, so a want is answered within a
few seconds. A runner that sends no want gets no pick.

When several runners want, the intake walks the pools once per want, in log order of the wants. A
pool item goes to the first want whose `full` and filters let it start, so a lower pool's item can
go to a runner whose lane for the higher pool is full.

### Targeted picks

A pick names the runner of the want it answers, in the picked request's `runner` field, and only
that runner claims its key. The claim rule does not change. A pick's id derives from the want's id,
so two intakes that answer one want during a move publish one pick.

Rejected: a pick open to the first claim. The intake would pick before it knew which runner could
start the task, so a runner with a full lane or no room could win the claim and queue the task
behind its own work while another runner sits idle. That is the placement problem this section
exists to solve.

### Pool labels and runner match rules

- **Pinned pools.** A pool with `runner` answers only that runner's wants. A shared pool answers
  every runner's.
- **`pool=` and `zone=` labels.** The pick sets them as today
  ([keep-busy.md](keep-busy.md#how-a-picked-item-becomes-a-task)).
- **Runner filters.** The intake reads each runner's `filters` and their `match` rules from
  `runners/` in its copy of the factory, and skips an item the wanting runner's filters refuse now.
  The runner checks its filters again when it reads the pick, on its own clock and its own copy, and
  releases a pick it refuses with `priory.pool.released` and a reason.
- **Weights.** The last 20 picks count every pick the intake made, so weights split picks across the
  factory.
- **Skips.** The intake reads every runner's claims and holds from the log, so its skips by subject,
  open pull request, cooldown and a person's drop see every runner's tasks.

### A factory of one runner

A factory of one runner file, or none, keeps its daemon's picker, whether or not a separate
`priory intake` runs beside it. Ownership does not apply there, so no claims, holds or wants cross
the log ([runners.md](../daemon/runners.md#when-ownership-applies)), and its one picker already sees
its only machine's room. It also never offers, since it has no one to offer to. Cloud overflow
works there unchanged.

### The intake is down

No item is picked. Started and queued tasks run on, and offers go on, since an offer passes from
runner to runner and needs no intake. A runner whose wants go unanswered by any pick for 10 minutes
shows `keep busy: the intake answers no want since 12:04` on its desk line. No runner falls back to
its own picker: the pools fill only through the intake's polls, so they stop changing too, and a
fallback would bring back pickers that cannot see each other's room.

### Upgrade path

The move is a switch, `picker = "intake"` in `keep-busy.toml`, that a person sets once the intake
and the runners meant to take its picks run a build that knows it:

1. **Upgrade the intake.** With `picker` unset, it fills its pools and walks them in shadow for each
   pick a runner makes, and publishes nothing. `priory pools --intake` lists where the two differ.
2. **Upgrade every runner.** A new runner names `wants` in its alive message's `features` and
   publishes its existing pool skips once, as messages the intake applies. It keeps its own picker
   while `picker` is unset.
3. **Set `picker = "intake"`.** Each new runner stops its own walk. It already sends wants, since
   slice 2.

A runner still on an old build when the switch is set sends no wants and keeps picking by itself,
as today, so the switch never stops a runner's work. The intake's desk
line names it: `keep busy: runner b picks by itself: upgrade it`. Rolling back is unsetting
`picker`.

## Failure

- **Both runners busy.** No runner sends a want, so no task is offered and nothing is picked. The
  task waits where it is, and its reason says why it did not move: `waits for room: load 108.00 on
  22 CPUs, keeps it under 19.80; no other runner has room since 12:04`.
- **A destination declines.** It publishes `priory.task.declined` with its reason, and the owner
  offers the task to the next live want. The same destination's wants get no offer of that task for
  an hour.
- **A destination goes away after the owner's `moved`.** It owns the key `waiting` and never started
  it, so the [lapsed-lease takeover](../daemon/runners.md#holds-and-leases) moves it 30 minutes
  after the destination's last alive message, as for any waiting task. A started task's handoff
  message is still on the log, so its next owner resumes at the step. A destination cut off from the
  log cannot read its `kept` back, so it never starts the task meanwhile.
- **A destination goes away after its first run.** The task is `kept` there, as any started task
  on a runner that stopped, and moves only through task handoff or `priory give`.
- **An owner goes away after its offer.** The destination may still claim, and then waits for the
  owner's `moved`. If the owner comes back and reads the claim before any `kept` of its own, it
  publishes `moved`, and the move goes on. If its lease ends first, the destination takes the key
  over by the lapsed-lease rule, as any runner would.
- **An old build that does not know offers.** An old build never sends `moved`, so a task it owns
  never moves, whatever claims it reads. A destination whose claim gets no `moved` drops the claim
  once it reads the owner's `kept` after it, with the reason `runner a kept linear:ENG-7`, or takes
  the key over once the owner's lease ends. So the safety of a move needs no gate.
- **Agreement while both versions run.** An old build reads a claim after an offer as a loss and
  the `moved` hold as the task's end, so its views show the task as ended on its old runner, and
  it runs none of it. To keep every view in step, an owner offers only while every runner whose
  lease is live lists `offers` in the `features` of its newest alive message. A runner file whose
  machine sends no alive message, or whose lease ended, does not hold offers off, so a machine that
  was retired without its file being removed does not turn moves off for good. When a live runner
  lacks `offers`, the desk says `moves are off: runner b runs a build without offers`.
- **A rollback.** A runner that rolls back to an old build stops sending `offers`, and owners stop
  offering from its next alive message. An offer it made before the rollback moves nothing: the
  rolled back owner never sends `moved`, so the destination never starts the task, and the old
  build runs it alone once it reads its own `kept` back. A view-only machine sends no alive message
  and runs nothing, so an old one only shows the old owner until it upgrades.

## Options rejected

- **A central scheduler in the intake.** The intake would assign every task, not only picks, and
  every runner would wait for it. A runner cut off from the intake could start nothing, against
  R9.2: a runner keeps its tasks going while the other machines are offline. The owner's consent,
  given through the log, keeps placement where the knowledge of the queue is.
- **Running the runners as a Kubernetes or Nomad cluster.** A cluster scheduler would place each
  run by its resources and restart it elsewhere when a node goes away. It needs a control plane
  that is always reachable, and a node that sleeps or loses the network reads as failed, so its
  work is rescheduled while the agent may still run there, which is the double run ADR 0003
  exists to prevent. Each run would be a container, so a person's own tools, logins, Claude Code
  trust and `direnv` environments on their machine would move into images. A rescheduled pod
  starts over, and an agent session's state is lost the same way it is in a move. Priory's runners
  already agree on owners through the log, with no coordinator, and keep working while cut off.
  The want and the offer add placement to that without a control plane.
- **Moving a running process.** Freezing a tmux session and its process tree on one machine and
  restoring it on another would carry open files, sockets, a transcript path, credentials in the
  environment and build output of a different size. It needs the same kernel and the same paths on
  both machines. A step boundary carries what matters through the log and git.
- **A destination that takes tasks without an offer.** A runner with room could claim another's
  waiting tasks while the owner's lease is live. The `kept` read back would still stop a double
  run, but the destination would need every other runner's queue order, and it could take a task
  the owner was about to start the moment its load fell. Only the owner knows which task is next
  and whether its branch is pushed.
- **An open offer to the first claimer.** Any runner whose filters accept the task could claim it,
  including one with no room. A targeted offer goes only to a runner that said it has room.
- **A shorter lease.** It would move a busy runner's waiting tasks sooner, but it would also move
  them on every network cut, and it moves nothing while the busy runner stays alive.
- **Room on the alive message.** See [When room is unknown](#when-room-is-unknown).

## Later slices

Each slice ships alone, and rolling one back is a revert of its pull request.

1. **Features on the alive message.** Built. `priory.runner.alive` gets an optional `features`
   list, empty for now, and `priory runners` shows each runner's list. Tests: an alive message
   without the field reads as no features; an old runner's message still passes its schema.
2. **Wants.** Built. `priory.runner.wanted` with `room`, `full` and `clones`, sent and renewed
   as [The want](#the-want) says, and shown in `priory runners`. Nothing answers it yet. Tests: a
   runner with room sends a want; a runner with a task waiting for room sends none; a want 3
   minutes old reads as no room.
3. **Offers of never-started tasks.** Not built. `priory.task.offered`, `priory.task.declined`, the
   claim that answers an offer, the owner's `moved` hold as its consent, `offer_after`, and the
   `offers` feature gate over live runners. Tests: a task that waits for room for 10 minutes moves
   to a runner with a live want and runs there once; a `kept` that lands before the claim keeps the
   task on its owner; a destination whose claim gets no `moved` never starts the task; a held
   message between the offer and the claim voids the offer, and a task request does not; a runner
   whose filters refuse the task declines it; a live runner without `offers` keeps every task in
   place, and a runner file with no alive message does not; a pinned pool's task is never offered.
4. **The cost rule.** Not built. The `[moves]` table and its runner-file override, `prefer_clones`,
   and the desk line of each move with its wait. Tests: a want with a clone gets the offer before
   one without; `offer_after = "30m"` keeps a task 30 minutes.
5. **The intake's pools in shadow.** Not built. The pool verbs as log messages, the intake's pool
   state rebuilt from the log, and the shadow walk with `priory pools --intake`. Tests: a skip on
   one runner keeps the item out on the other; the shadow walk on two runners' picks names the same
   item.
6. **Targeted picks.** Not built. The `wants` feature on the alive message, `picker = "intake"`,
   the intake's answer to each want, one answer per want, a runner's release with a reason, and
   the desk lines for a silent intake and an old runner. Tests: two runners' wants get distinct
   items; a want with a full lane gets a lower pool's item; an offer and a pick for one want leave
   one of them released; an old runner keeps its own picker.
7. **Cloud overflow.** Not built. `overflow` on an agent and `overflow_after`. Tests: a step with no
   room and no want runs on the overflow agent after 20 minutes; a repository without `cloud = true`
   waits as today; a step that resumes a session never overflows.
8. **Offers at a step boundary.** Not built. Needs [task handoff](task-handoff.md#slices) slices 1
   and 2. `started` and `started_after`. Tests: a task queued for its `review` step with a pushed
   branch moves and resumes at `review`; a task whose next step resumes its session stays; a task
   with an `uncertain` prompt stays.

## Open questions

Each open question has a recommendation, and stays open for the maintainer.

1. **Should a want carry numbers, or only a yes?** Settled: numbers, rounded to a GB and a tenth of
   the load, so the log carries no more than `priory runners` shows. They let the owner prefer the
   runner with the most room and let the desk show it.
2. **Should a destination that claimed and went away hand the key back sooner than its lease?**
   Recommendation: no. A faster return needs the destination's consent or a second lease rule, and
   30 minutes bounds it already.
3. **Should a picked task that waits for room on its runner be offered like any other?**
   Recommendation: yes. Targeted picks make it rare, since a pick answers a live want, but room can
   fill between the want and the start.
4. **Should cloud overflow be a pick target too,** so the intake picks for a runner that has no
   machine room but has an overflow agent? Recommendation: not yet. Measure overflow on queued tasks
   first, since a pick for the cloud spends the person's cloud usage without a person's request.
5. **Where does `[moves]` live,** in `factory.toml` or only in runner files? Recommendation: both,
   as `[memory]` does, so a factory sets one default and a laptop keeps its tasks.
