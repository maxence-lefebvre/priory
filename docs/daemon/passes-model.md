# A model of the daemon's passes

[`passes.tla`](passes.tla) is a TLA+ model of the daemon's loop: a pass woken by a message on the
log, paced by its clock, and a phase that keeps what it computed while the tables it read count the
same, as [overview.md](overview.md) and `watches.rs` describe it. TLC checks how long a message, a
written row and work that falls due wait before a pass handles them, against every order of
messages, writes by any process, slow passes and failed ones. This page gives those waits as
bounds, says what the model leaves out, how to run it and when to change it. It follows
[the claims model](claims-model.md) in its way of working.

## What it models

Time moves in ticks. Each action names the Rust function it stands for, in
`crates/priory-core/src`:

- `daemon/pacing.rs`: a pass starts `EVERY` after the last one began, or `WOKEN` after it when a
  wake line arrived. `daemon/wake.rs` sets its flag for each log notice.
- A message reaching the log, and a row written to a table by any process, maybe with a time its
  work falls due later.
- The pass's drain, which reads the log to its end, or fails and ends the pass.
- `shared/tables.rs` `Marks::read`, before the phase reads its table.
- A phase that keeps its result while `Marks::stand` and `RECOMPUTE` allow, as `watches.rs` keeps
  its lists, or computes again, or fails.

## What it proves

Every tick is half a second: `Every = 2` stands for `EVERY`'s 1 s, and `Woken = 1` for `WOKEN`'s
100 ms, rounded up. A pass takes 1 tick at most, and one pass in a row fails. With 4 workers:

| Config | What it holds | Distinct states | Depth | Time |
| ------ | ------------- | --------------- | ----- | ---- |
| `passes.cfg` | a message and a write, 10 ticks | 75,917 | 42 | 11 s |
| `passes-due.cfg` | a write whose work falls due later, kept lists, 12 ticks | 19,239 | 48 | 9 s |
| `passes-aware.cfg` | the same, for a phase that keeps its next due time | 13,639 | 48 | 8 s |

`Waits` holds in every state they reach, with the bounds below. TLC breaks each bound one tick
lower, so each is the longest wait:

| Wait | Bound in ticks | As a formula | In the daemon |
| ---- | -------------- | ------------ | ------------- |
| a message until a pass reads it | 4 | (fails + 1) × Every | 2 s, 1 s with no failed pass |
| a written row until a phase sees it | 5 | (fails + 1) × Every + pass | 2 s and a pass |
| work that falls due, with kept lists | 7 | Recompute + Every + pass | 61 s and a pass |
| work that falls due, with a kept due time | 4 | (fails + 1) × Every | 2 s |

The write's bound holds because `Marks::read` comes before the lists: a write between the two
makes the next pass compute again. A phase that kept its lists with no `RECOMPUTE` leaves the work
that falls due waiting for the whole run: with `Recompute = 0` in `passes-due.cfg`, TLC breaks
`DueWait` at 10 ticks, the whole horizon. With the log's notices off, a message waits longer than
4 ticks.

## What it found

No fault. `watches.rs` keeps its lists for 60 s while their tables count the same, and its comment
says why: their time windows only drop entries, so a late compute costs the intake one extra poll.
That 61 s and a pass is the longest such a list stays stale. A phase that kept a list whose entries
a time adds, not drops, would need its next due time, as `passes-aware.cfg` shows, or a shorter
`RECOMPUTE`.

## What it leaves out

- One table and one phase. Each phase that keeps a result checks its own marks, so more phases
  repeat the same proof.
- A pass longer than 1 tick: the bounds grow by its length. A pass that the memory gate or a long
  git call slows counts here as one that takes longer.
- More than one failed pass in a row: each adds `Every` to each bound.
- The bus's own delays before a message reaches the log.

## How to run it

With Nix, from `docs/daemon`:

```sh
nix shell nixpkgs#tlaplus -c tlc -workers 4 -config passes.cfg passes.tla
```

Name another config to check it. Lower a bound in a config by one to see TLC break it. Delete the
`states` folder TLC leaves behind.

## When to change it

A change to `daemon/pacing.rs`, `daemon/wake.rs`, `shared/tables.rs`, or a phase that keeps what
it computed names this model in its review: either the model still stands for the code, or the
change updates the action that stands for the function it changed, and runs TLC again.
