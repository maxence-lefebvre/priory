# A model of a start on a thread

[`starts.tla`](starts.tla) is a TLA+ model of a start that makes its task's worktree on a thread,
as [runs.md](runs.md#making-the-worktree) describes it. TLC checks it against every order of the
thread's git, the daemon's passes and stops, a person's hold, release and cancel, an edit of the
folder while no daemon runs, and a release before 264 on the same state file. This page says what
it proves, what it leaves out, how to run it and when to change it. It follows
[the claims model](claims-model.md) in its way of working.

## What it models

One task and its worktree folder. Each action names the Rust function it stands for, in
`crates/priory-core/src/daemon`:

- `making::Making::begin`: a start that finds no folder writes the `starts` row and starts the
  thread, whose git writes the folder, then ends. A failed add leaves no folder. Git outlives a
  daemon that stopped.
- `Making::collect`: a finished thread's worktree is recorded with `making::found`, which owes
  its setup, and its row goes in the same transaction. A thread's failure waits in memory for
  the start.
- The start, `starts.rs` `worktree_of`: admission skips the task while its row is there. A start
  takes a folder that is there as kept, with no setup, and starts the run.
- `Making::recover` as a daemon starts, and `Making::clear` for each row a stopped daemon left:
  a row whose task ran since only goes; one whose task ended goes, and its folder too when it
  would for a waiting task; git still at work keeps the row for a retry; a folder that holds more than the unfinished add stays and blocks the task;
  anything else goes to the trash, and the next start makes it again.
- A person's cancel or give, which ends the task here, and a hold and its release.
- A daemon that stops between two transactions, losing its threads and its memory.
- Someone changing the half-made folder while no daemon runs, as a commit on a detached HEAD.
- A release before 264, which knows no row: it makes a worktree inside its tick, setup and all,
  or takes a folder that is there.

## What it proves

TLC checks three configs, with 2 stops, an edit, a hold and a cancel. With 4 workers:

| Config | What it holds | Distinct states | Depth | Time |
| ------ | ------------- | --------------- | ----- | ---- |
| `starts.cfg` | this release only | 763 | 17 | 4 s |
| `starts-old.cfg` | and one start of a release before 264 | 1,420 | 17 | 6 s |
| `starts-memory.cfg` | the code before the fix below | breaks `NoHalfRun` | 13 | 4 s |

In every state that `starts.cfg` and `starts-old.cfg` reach:

- `OneRun`: the task runs once at most.
- `NoHalfRun`: this release starts no run on a folder that no add of it recorded, so none without
  its setup.
- `KeepsUsed`: no folder that a run used goes to the trash, also after a release before 264 ran
  in it.

On every behavior of `starts.cfg`, `StartsOrBlocks`: a task that waits for its start runs, blocks,
is held or ends. No row strands it.

A release before 264 breaks `OldNoHalfRun`, which `starts-old.cfg` does not check: it starts its
run in the folder a stopped daemon's thread was making. That is the limit
[runs.md](runs.md#making-the-worktree) names.

## What it found

`NoHalfRun` failed on the code as it was, with a trace of 11 states:

1. A thread makes the task's worktree, and a person holds the task.
2. The daemon stops before it collects the thread.
3. Someone commits in the folder on a detached HEAD.
4. The daemon starts again. Its `recover` finds the row, and the folder holds a commit no other
   ref holds, so the folder stays. It dropped the row and kept the block only in memory.
5. Its next pass forgot the block, since the task did not wait in the queue.
6. The person releases the task, and its start takes the folder as its worktree, with no setup.

A stop between the drop of the row and the task's start lost the block the same way, for a task
that waited in a paused or full queue. Now `clear` blocks the task in the state file, in the same
transaction as the row's drop, and leaves the row of a task that does not wait, such as a held
one. Each pass judges such a row once its task waits. The test
`held_starts_a_folder_that_stays_while_its_task_is_held_blocks_the_task_once_released` in
`crates/priory/tests/runtime/held_starts.rs` replays the trace in the real code.

`starts-memory.cfg` keeps the old code behind `Mutation = "kept in memory"`, so the fault stays
one config away, and TLC breaks the model with it.

## What it leaves out

- One task, one step, and no revive: a second run would be a second task here.
- A detached checkout's row, which names no folder: its folder is new for each session, so no
  start takes a half-made one.
- The disk and memory checks, `max_running`, shared sessions and stacked branches, which a row
  counts as a live run.
- What a folder holds beyond "half-made", "whole" or "something else": `clear_unmade`'s checks of
  symlinks, git's entry and the branch's tip are one choice here.
- The 30 retries of a folder git still writes: here a retry can come at any later pass.

## How to run it

With Nix, from `docs/daemon`:

```sh
nix shell nixpkgs#tlaplus -c tlc -workers 4 -config starts.cfg starts.tla
```

Name another config to check it. Delete the `states` folder TLC leaves behind.

## When to change it

A change to `daemon/making.rs`, the start's worktree in `daemon/starts.rs`, the queue's skip of a
task with a row in `state/admission.rs`, or `worktrees/unmade.rs` names this model in its review:
either the model still stands for the code, or the change updates the action that stands for the
function it changed, and runs TLC again.
