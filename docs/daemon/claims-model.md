# A model of claims and leases

[`claims.tla`](claims.tla) is a TLA+ model of how runners claim, keep, lose and hand over tasks on
one shared log, as [runners.md](runners.md) and
[ADR 0003](../adr/0003-runners-own-tasks-through-claims-and-leases-on-the-shared-log.md) describe
them. TLC checks it against every order in which two runners can read, write, stop and lose the
log, within small bounds. This page says what it proves, what it leaves out, how to run it and when
to change it.

## What it models

Two runners share a log. Each reads it late, at its own pace, and keeps what it read in its state
file. Each action names the Rust function it stands for:

- A request, a claim, a hold, an alive message, a say and an unsay, each read by
  `runners::messages::handle`. `ownership::wins` decides a claim, and `ownership::lapsed` a lease.
- The says each held message carries, which `runners::carried::heard` keeps from the key's owner,
  `carried::carry` hands to the runner that wins the claim, and `carried::left` compares on the
  runner that loses it, noting each say that stayed behind.
- `outbox::tick` queues the alive message and each changed hold, and `outbox::flush` publishes
  the queue, only once the runner read the log to its end. That end may be the one its last tick
  found: other runners' messages can land between that read and the flush.
- `outbox::cleared` publishes `kept` and holds a first run until that hold comes back.
- `claims::take_over` claims a `waiting` key when the runner reads its own alive message.
- `runners::acts::give`, with and without `--force`.
- A move of a waiting task to a runner with room (`runners::moves`): the owner's offer, the
  destination's claim that names it or its decline, and the owner's `moved` hold as its consent.
  The key moves only at the consent, and a hold or a claim before the answering claim voids the
  offer. The consent finds that claim among the claims each runner recorded `answered`, as
  `moves::consented` does, so a hold read after the claim changes nothing. A claim that takes the
  key before the consent leaves the consent's says to a note (`moves::overtaken`).
- A crash, a stop or an upgrade's swap, between any two transactions. The state file and the
  runs' tmux panes stay, and the sessions the daemon meant to kill are forgotten.
  `reconcile::kill_ended` kills them when the daemon starts again.
- A cut link to the log, and its return.
- A clock offset of up to `Skew` ticks per runner. With `LogStamps` the log stamps runner messages,
  as on Postgres; without it each sender does, as on herdr-bus.

## What it proves

TLC checks nine configs, each on two runners and one key. The times are with 4 workers on a busy
shared machine:

- `claims.cfg`: a takeover racing a first run, with skewed clocks and a crash or a cut link.
  14,289,141 distinct states, depth 30, about 45 min over five runs from checkpoints.
- `claims-give.cfg`: a person's give, with and without `--force`, and a later request of the key.
  2,541,670 distinct states, depth 28, 11 min 46 s.
- `claims-live.cfg`: liveness. 318,182 distinct states, depth 32, 7 min 32 s.
- `claims-say.cfg`: a say and an unsay to a task that a takeover moves, with a crash or a cut link.
  36,867,034 distinct states, depth 30, about 50 min over six runs from checkpoints.
- `claims-carry.cfg`: a say the owner published in a held message before a takeover, with no
  fault, on a log of 8 messages. 24,547,489 distinct states, depth 35, about 51 min over six runs.
- `claims-offer.cfg`: an offer, its claim or decline and the consent, racing the owner's own start
  and a crash or a cut link, on a log of 8 messages. 2,591,680 distinct states, depth 34, about
  18 min over two runs from checkpoints.
- `claims-offer-lease.cfg`: the same with a lease that can end, so a takeover races the offer, and
  no fault. 15,688,867 distinct states, depth 35, about 62 min over six runs.

- `claims-offer-say.cfg`: a say to a task an offer moves, with a flush that lands after a claim
  its runner did not read, no fault, no lease that ends, and no alive messages (`Beats = FALSE`).
  83,953 distinct states, depth 31, 38 s.
- `claims-offer-give.cfg`: the same with a person's give. 1,066,989 distinct states, depth 34,
  5 min 2 s.

The offer configs keep a fault and a lease that ends apart: with both, TLC passed 10.3 million
distinct states in 19 minutes with its queue still growing.

In every state they reach, these properties hold:

- `NoDoubleRun`: at most one runner runs a key. The one exception follows a person's give: the
  old owner runs on until it reads the claim with its daemon up and its kill done.
- `NoStartAfterLoss`: no runner starts a run of a key the log already gave another runner,
  except by a give.
- `StopsOnceRead`: a runner back from a crash or a cut runs nothing of a key it lost once it has
  read the claim. It reads the log before it ticks, starts or publishes.
- `NoLostRequest`: each later request of a key reaches the task that owns the key, also after a
  takeover or a give.
- `NoLostSay`: each say a runner applied reaches a run on some runner, is still kept for the next
  run of an active task, is on its way to the runner whose claim of the key it has yet to read, was
  taken back, or its runner told the person it stayed behind.
- `SayOnce`: no say reaches the runs of two runners, unless a person gave the key.
- `NoUnsaidRun`: a say a runner took back reaches no run.
- `SayOutcome`: each say its target reads is applied or refused.
- `NoLostTask`: a key the log gives an owner, and that has not ended, has an active task on that
  owner, or the owner has yet to read the message that made it the owner, or its consent to a
  move waits in its queue. And no owner's consent reaches the log that the log then refuses: its
  owner already dropped the task.
- `AcceptedEventuallyClaimed`: once crashes and cuts stop, every runner learns an owner for each
  requested key.

Clock skew changes only when a `waiting` key moves, never whether a run starts twice: the start
waits for `kept` to come back in log order, whatever the clocks say. A claim that lands before its
runner's first alive message can be taken over at once, since a lease never read counts as over.
That costs nothing, as the task has not started.

Setting `ReadBack` to `FALSE` in `claims.cfg` removes the read-back gate, and TLC breaks
`NoDoubleRun` in 10 s with a trace of 15 states. One runner wins the key, is cut off before its
first alive message, and starts the run. The other runner's takeover had already won, and it
starts the same run.

Removing the give exception from `NoDoubleRun` breaks `claims-give.cfg` too, so that exception is
reached and not vacuous.

Two changes to the says break `NoLostSay`, so neither part is vacuous. Their numbers are from the
model before its late flush:

- The taker starts its task without the carried says: `claims-carry.cfg` breaks it after
  2,237,839 distinct states, 2 min 53 s, with a trace of 26 states.
- The runner that loses the key notes nothing: `claims-say.cfg` breaks it after 1,093,888
  distinct states, 57 s, with a trace of 18 states. That is the trace TLC found before says
  travelled on the log.

Six switches change the move, each on a log of 8 messages. A log of 7 messages reaches no move, so
each check runs at 8. The first two run on `claims-offer.cfg` with no fault:

- `Eager = TRUE`: the claim that answers an offer takes the key at once, without the consent. TLC
  breaks `NoStartAfterLoss` after 122,250 distinct states, 38 s, with a trace of 21 states.
- `OwnerCheck = FALSE`: the owner consents even with a `kept` hold queued. It broke `NoLostTask`
  while the consent looked for its claim in the open offer, since the `kept` voided it. Found by
  id, it breaks nothing in 395,573 distinct states: the task never started, so it moves whole.
- `ById = FALSE` in `claims-offer-say.cfg`: the consent looks for its claim in the open offer, as
  the first version of `moves::consented` did. TLC breaks `NoLostTask` after 23,982 distinct
  states, 22 s, with a trace of 20 states: the owner flushes a held message after the claim landed,
  the held voids the offer, and the log then refuses the consent of an owner that already dropped
  its task.
- `Overtaken = FALSE` in `claims-offer-give.cfg`: the owner notes nothing when a give takes the key
  before its consent. TLC breaks `NoLostSay`, part of `NoLostMessage`, after 597,658 distinct
  states, 1 min 47 s, with a trace of 25 states. A log of 7 messages reaches no such give.
- `Consent = FALSE` or `Void = FALSE` broke nothing before the late flush. The check that the key
  is still `waiting` at the answering claim alone keeps the task from running twice. The consent
  gives the owner its veto and carries the newest says, and the voiding frees the want.

## What it found

A review of the moves found two orders that lose a task or a say, and the model as it stood
passed both: its flush needed the runner at the end of the log, and no config held an offer and a
say together. With the late flush and `claims-offer-say.cfg`, the first returns as the `ById`
trace above. With `claims-offer-give.cfg`, the second returns as the `Overtaken` trace. The tests
in `runners/moves/tests/races.rs` replay both in the real code.

`NoLostSay` failed in the first version of the model. A say to a task that has not started was kept
for its first run on its own runner only (`tools::says::queue_say`), and its outcome said it was
applied. When that runner went silent for a lease, another runner took the task over and started it
without the say, and nobody was told. Says now travel in `priory.task.held`, as
[runners.md](runners.md#a-say-moves-with-its-task) says. The test
`a_say_kept_for_a_first_run_moves_with_the_task_when_another_runner_takes_it_over` in
`crates/priory/tests/runtime/carried_says.rs` replays the trace in the real code.

## What it leaves out

The model is simpler than the code in these ways:

- Two runners and one key: a third runner or a second key multiplies the states past what a
  desktop checks in minutes.
- One run per task, and no task ends. Feedback that reopens an ended key, subjects, filters,
  keep-busy pools and the diocese heartbeat are left out. So the model holds no says of an ended
  task: the code publishes none of its held prompts and carries only a done task's late says,
  which the carry test in `carried/tests.rs` checks.
- Times are whole ticks, and a lease is a few ticks long, not 30 minutes.
- A flush publishes the whole queue in one step. The log keeps each message id once, so a crash
  partway through only publishes a prefix twice.
- Answers to asks are left out: an ask exists only on a started task, which never moves on its
  own, and a given task starts over by design.
- An unsay comes only over the log. A local `priory unsay` just before its runner stops can still
  reach the new runner, as runners.md says. No config holds both an unsay and a published say
  before the takeover: that needs a log of 9 messages, past what a desktop checks in minutes.
- A held message carries every kept say, not only the newest 20, and an older build is left out.
  The code notes each say past the 20 when its task moves, as one the log did not carry.
- A running task's agent gets a say at once, in `ReadSay`. The code queues it, and a tool call of
  the turn may show it first ([routing.md](routing.md#a-persons-say-during-a-turn)). Until a call
  showed it, an unsay on the owner takes it out of the queued prompt in the same transaction that
  any carry reads. So the model's `delivered` holds every say the code may type, and the spec
  stands: the code types fewer when a person takes one back.
- Every say is a person's. The code records who spoke each kept prompt, and an agent's message
  never moves: its sender's task gets a note instead.
- An unsay always names the generation its target holds. The code counts one at another
  generation as its owner does: refused, so the say still moves.
- Gives and says are never in one config: `claims-give.cfg` has no say, and `claims-say.cfg` and
  `claims-carry.cfg` have no give. A given task starts over, so `SayOnce` excepts it.
- An upgrade's swap is the same step as a crash here: the daemon stops between two transactions
  and its runs' panes stay.
- One offer per key, and every runner reads offers. A second offer that the owner sends before it
  reads the first one's claim is left out; `races.rs` tests it. An older build never sees one: the
  owner offers only while every runner whose last alive message lacks the `offers` feature is gone
  from the runner files. An offer offered
  again after a want's life, and a claim read after its want lapsed, are left out. The code
  refuses both: the claim names an offer that is no longer open, or the owner says its hold again.
- A person's other decisions on a task are left out: its band, its place, an answered ask or `pre`
  question, a stack on another task and the intake's decision. So are a pause, a usage cap or a
  spend cap since a want, the want an offer takes, and a pick of a shared pool. `races.rs` tests
  each.
- Since no task ends here, an `ended` hold in flight as the owner reads the claim is left out: a
  cancel the owner flushes after the claim landed, then a revive or a new request of the key
  before the consent. The code refuses the consent while its last hold says `ended`, and a task
  that comes back after the consent keeps the says the consent did not carry as a note.
  `races.rs` tests both.
- A config with `Beats = FALSE` has no alive messages, so no lease ends there: a person's forced
  give is its one takeover. Its states stay within minutes with an offer, a say and a give.
- A message delivered twice is the same message here. The code records each inbox id once, which
  the shuffled events test checks with a claim the log hands twice.

## How to run it

With Nix, from `docs/daemon`:

```sh
nix shell nixpkgs#tlaplus -c tlc -workers 4 -config claims.cfg claims.tla
```

Name another config to check it. TLC needs about 3 GB of heap for `claims.cfg`. Pass
`-checkpoint 2` to split a long run such as `claims-say.cfg`, and `-recover <folder>` to go on from
its last checkpoint. Raise `MaxLog`,
`MaxTime` or `MaxFaults` for a longer search: each step up multiplies the states. The model is not
in CI, since its main config runs for more than a minute.

## When to change it

A change to the claims code, in `crates/priory-core/src/runners/` or the start's claims test in
`state/admission.rs`, names this model in its review: either the model still stands for the code,
or the change updates the action that stands for the function it changed, and runs TLC again.
