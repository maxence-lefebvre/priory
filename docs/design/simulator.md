# A simulator of the whole daemon

This page explains a simulator. It runs the real daemon loop on a fake clock, with fake tmux, git,
GitHub and agents, and finds lost or stuck tasks from a seed before a release ships them. It
keeps the slices that are not built and the decisions they wait on.

Status: partly built. Two slices are built: `scripts/faults/` scores a search on past faults, and
the daemon reads one clock that a test sets per thread. The later slices are not built.

## What exists today

The shuffled test in `crates/priory-core/src/daemon/shuffled/` plays random orders of events
through the daemon's state functions. It runs on a fake GitHub and a fake clock, and checks rules
after each step ([CONTRIBUTING.md](../../CONTRIBUTING.md#verify) says how to run it). It is the
starting point, with two limits:

- Its `pass` in `driver.rs` is a hand copy of part of the daemon loop, not `serve`. A fault in the
  part it left out, or in code the copy calls in another order, never shows.
- It starts no process, so it never reaches the code that talks to tmux, git, `gh` or an agent.

Its clock is the daemon's. priory-core and priory-runtime read the time through
`priory_runtime::clock`, which holds one time per thread, and SQL's `'now'` reads the same time
through `priory_core::clock`, a copy of SQLite's default VFS. So two tests in one process can stand
at two times, and Rust and SQL agree within one. The module's doc says which read to use, and
clippy refuses a direct read in either crate. `PRIORY_NOW` still pins the Rust time for a whole
process, as the runtime tests need, and SQL ignores it.

Each case costs about 0.6 s on one CI core in a release build. Each test process copies one state
template that the first process of its schema made, so a test pays only for its own work.

## How a search is scored

A search is scored on real past faults, not on made-up ones. A set of fix commits of the task,
run, ask, wait, gate or prompt state machine is undone on the current tree, without their tests.
`scripts/faults/score.mjs` then runs the search on each, and stops at the first failure or at the
case cap:

```sh
node scripts/faults/score.mjs --patches DIR --commit SHA --out DIR --cap 100000 \
  --build-prefix "priory memory acquire --gb 4 -- timeout 590" \
  --search-prefix "priory memory acquire --gb 1 --"
```

Each patch gets one verdict in `OUT/verdicts.tsv`:

- `not reached: outside the test`: the patch changes only crates the test does not link.
- `not reached: no probe ran`: a probe at the top of each changed function never ran in the first
  `--probe` cases. A function that never runs cannot change the outcome, so the full search is
  skipped.
- `flagged`: a case failed or hung, and the unpatched tree passes the same seed and cases.
- `control failed`: the unpatched tree fails that seed too, so the flag is not the fault's.
- `not flagged`, `does not apply` and `does not build`.

`scripts/faults/probe.mjs` places the probes. A changed line outside any function, or in a
`const fn`, cannot get one. That patch then runs the full search. A brace in a string can end a
function early, and the probe then stands for the wrong function. The tests in `probe.test.mjs`
show which edits get a probe.

The fault set stays outside the repository, so that no one who builds the simulator reads the
faults it is scored on. When every agent runs as the same user, nothing on the machine refuses that
read. A real seal needs another user or another machine.

## The simulator and the TLA+ models

The models in `docs/daemon/` (`claims.tla`, `answers.tla`, `passes.tla` and `starts.tla`) check
every order of a protocol within small bounds. They check a model written by hand. The simulator
runs the real code at scale, and finds only what its schedules reach. The two meet in the traces:
`ClaimsTrace.tla` already checks the shuffled driver's runner traces against `claims.tla`. The
simulator writes traces for the other three models too. The models then act as its oracle, and
each trace checks that the code still matches its model.

## Later slices

Each slice is one pull request.

1. **Built: one clock.** The daemon's reads of the time go through one clock that a thread can
   set, and each test copies one shared state template.
2. **A host seam.** Add a trait for what the daemon starts: tmux, git, `gh` and the agent. The real
   host is its first adapter, and an in-process fake is its second. One contract suite runs both,
   against real tmux, git and Claude Code, so the fake stays as unkind as the tools.
3. **The real loop.** Make one step of `serve` callable on the clock and the host. The shuffled
   test then calls it in place of its hand-copied `pass`.
4. **Failpoints.** Add named crash and hang points to starts, launches and tending, which a
   schedule turns on from its seed.
5. **An oracle.** Record traces for the answers, passes and starts models. Add a rule that every
   task ends or waits on something that can end the wait.
6. **The nightly budget.** Split the nightly search so that it ends inside its limit, and grow
   it toward 1,000,000 schedules a night. Each reported failure replays from its seed.
7. **Ported tests.** Move runtime tests onto the fake host in batches, and keep a thin suite on
   real processes. This slice waits on a decision below.
8. **Replay before an upgrade.** Record a factory's inputs. The old and the new build then replay
   them before an upgrade installs, and each changed decision is reported. Whether a difference
   holds the upgrade waits on a decision below.

## Decisions a person makes

- May a test fake git and the agent? `CONTRIBUTING.md` lets a test substitute only the clock,
  filesystem, network and terminal host. Slice 7 needs this.
- May a replay difference hold an upgrade, or only report it? Slice 8 needs this.
