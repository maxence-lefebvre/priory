# Checking the shuffled test against the claims model

[The claims model](claims-model.md) proves its rules for the model, not for the code. This page
says how to check that the code does what the model allows: the shuffled test records what its
daemon did on a runner as the model's actions, and TLC looks for a behavior of the model that
matches every record. [`ClaimsTrace.tla`](ClaimsTrace.tla) holds the check.

## What a trace holds

`crates/priory-core/src/daemon/shuffled/claims_trace.rs` writes one record a step the model has:

- `Request`, as a request reaches the log, and `ReadRequest`, `ReadClaim`, `ReadHeld` and
  `ReadAlive`, as the runner first reads a message of these kinds.
- `Tick` and `Adopt`, for `runners::tick`, which adopts each unclaimed task and queues its alive
  message. `Flush`, for `runners::flush`.
- `Reserve`, when `runners::cleared` queues a claim before a start, and `StartRun`.
- `Crash` and `Restart`, for a stop of the daemon, and `Advance`, one a minute of its clock.
- `Outside`, for a change of a task's state that code the model leaves out made: a result, a
  merge, a revive or a hold. It changes no claim, lease or message.

A `held` message that repeats the hold its claim published, sent since the task's state or step
changed, has no action in the model. The trace leaves it out: its send, its place on the log and
its read.

A trace's config sets the switches of moves as the code has them, with `MaxOffers = 0`. A trace
holds one runner, so it holds no move: the moves' orders are in `runners/moves/tests/races.rs` and
the offer configs of [the claims model](claims-model.md). Its flush may land after messages the
runner did not read, as the model allows since it holds a late flush.

Each record also holds what the state file held after it, for each key: the claim's owner, its
hold and what was published, and the state of the task that holds the key, as
`ownership::HOLDER` picks it, and whether it ran. It holds the
number of the model's messages on the log, and how many the runner read.

## What it found

The model allows every trace of the 24 fixed orders. With the model's offers and its late flush,
12 of them ran on a runner, with 1,050 records in all, the longest 277. TLC checks each in
seconds on one worker.
A trace with one record changed by hand, a claim's owner at its sixth record, is refused there.

No fault. The repeated `held` messages are the one behavior of the runner that the model has no
action for.

## How to run it

With Nix and a Rust toolchain, from the repository's root:

```sh
scripts/shuffled/claims-traces.sh
```

It runs the shuffled test's fixed orders, writes a module and a config for each one that ran on a
runner, and checks each with TLC. `PRIORY_SHUFFLE_SEED` and `PRIORY_SHUFFLE_CASES` choose other
orders, as [CONTRIBUTING.md](../../CONTRIBUTING.md) says. A line names each trace the model
allows. A refused trace names how many records matched: the next one is where the code and the
model part. Name a folder as its argument to keep the traces.

## When to change it

A change to an action of `claims.tla` that the recorder names changes the recorder's hook in
`shuffled/driver.rs` and runs the script again. A new message kind the model reads gets its read
action in `read_of`.
