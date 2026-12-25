# Kept runs

This page explains how an agent could stay open after its step sleeps, so a person can type to it
and a wake reaches the same process. It also covers a person's own Claude Code session started and
kept by Priory, which is the same feature. It holds the decisions, each with the options it
rejects, and the slices. A person approved every decision and
the slice cut on 2026-11-26.

Status: partly built. The first slice, slice 3 and the PRD amendment are built.
[sessions.md](../daemon/sessions.md#kept-runs) says how kept runs work now. Slices 2, 4 and 5, a
person typing into a kept run, compaction on demand and `priory session`, are not built.

A **kept run** is a run that ended asleep while Priory keeps its agent process and tmux session.
The run that its task's next wake starts uses that same process.

Two requests start it:

1. An agent such as the morning bonjour stays in Herdr after its report, idle, so a person can pick
   up the work at the keyboard, and a pick still reaches it.
2. A person's own session runs as a child of Priory, for example through `priory session`, instead
   of in a terminal Priory does not own. Priory then owns the pane and knows when the prompt is
   idle, so it can compact on demand. The session survives daemon upgrades and reboots, counts in
   the agents slice and the costs, and gets asks, says and memory grants without the plugin's hooks.

## The model

### A kept run belongs to a task

| Option | What it gives | What it costs |
| ------ | ------------- | ------------- |
| **A task.** A kept run is a run of a task whose step keeps its process. A person's own session is a task of a `session` workflow with one model step | The Desk, Costs, `priory tasks`, asks, says, waits, memory grants, the trace and the queue all work as they do, since each one keys on a task | A person's session shows in task listings, so it needs a lane, such as `none/session`, and a title |
| A run with no task | A person's session stays out of task listings | Every reader of runs assumes a task: the outbox, spend caps, the room, the trace, asks and `say`. Each would need a second path |

Decided: a task. The second request then becomes a workflow, not a new kind of thing.

### A step opts in with `keep`

Built: [sessions.md](../daemon/sessions.md#what-keeps-a-process) describes `keep`. It is a step key
because the step is where a run sleeps: a workflow key would keep every step, and an agent serves
several workflows.

### The data model: a kept run ends, and a wake starts a new run in its process

Built: [sessions.md](../daemon/sessions.md#a-wake) describes a wake into a kept run. A kept run ends
`asleep` and the `kept_runs` table marks it, so every reader of a live run stays right with no
change. Each wake inserts a new run row, so Costs and the trace split by wake.

The readers that learn the kept process in the second slice, which lets a person type:

- `tools::run` (`crates/priory-core/src/tools.rs`) finds a hook's run by
  `runs.ended IS NULL AND runs.session = ?`. Every hook from a kept process between wakes finds no
  run: a person's `UserPromptSubmit` and `Stop`, and the `SessionStart` that follows an
  auto-compaction. It learns to find the kept run of the session, so the person's turn below can
  start a run.
- `state::live_run` (`state.rs:3705`) refuses an ended run, so the web view's Terminal read
  (`screen.rs:276`) and the grant's reply (`type_in` in `serve/typing.rs`) fail on a kept run. It accepts a kept
  run.
- The grant sweep (`keyboard.rs:344`) ends every open grant whose run has `ended` set. It spares a
  kept run's grant.
- `keyboard::take` accepts a kept run.
- A person's turn makes a new run, as the next section says.

### Which sleep paths change

Built: [sessions.md](../daemon/sessions.md#what-keeps-a-process) describes which sleeps keep the
process.

In the second slice, a person's turn typed into a kept run, through a keyboard grant, makes a new
run as a wake does, when its `UserPromptSubmit` arrives and `tools::run` finds the kept run. Its
`Stop` with no result goes through `settle` again, so the run is kept once more, with no nudge. A result the agent stores in that turn moves the task as
usual.

### Who holds the keyboard

The keyboard grant is the one lock on a kept run's input, for the web view and `priory attach`. A
grant exists only with `[serve] terminal = "type"`, and lasts 15 minutes
([serve.md](../daemon/serve.md#a-runs-keyboard)). In the first slice no one takes a grant on a kept
run: people only watch it, and `priory attach` on a kept run
refuses read-write. The second slice ships the grant and its renewal together, so a grant never
lapses at 15 minutes while its read-write client stays attached, and a wake never types into a
half-typed line.

- `adapters/herdr/attach` keeps opening a read-only terminal for a kept process, and reuses it
  across wakes, since the tmux session stays the same.
- To type, a person takes the keyboard, in the web view or with `priory attach`. Detaching or the
  grant's end returns it. A grant on a kept run renews while its client stays attached, instead of ending at 15 minutes. When renewal
  stops, the read-write attach ends with the grant.
- While a grant is open, the outbox waits, as it does today. A wake or a `say` queues and is typed
  at the first idle point after the grant ends. The desk shows `waits for the keyboard` on it.
- `priory attach` without `--read-only` on a kept run takes a grant too, so a tmux client that can
  type is always visible to the outbox.

Without `[serve] terminal = "type"`, no one can take a grant. A kept run then stays read-only to
people: `adapters/herdr/attach` opens only read-only terminals, and `priory attach` on a kept run refuses
read-write. Wakes still type into it. `priory check` warns when a step has `keep` and `attach` in a
factory without that setting.

| Option | Why rejected |
| ------ | ------------ |
| Read-write terminals with no grant | The outbox cannot tell a person is mid-sentence, so a wake lands in their prompt box |
| Priory always wins, typing into a held session | A person's half-typed line would be submitted with the wake |
| A person always wins, dropping wakes while they type | Loses picks and wait firings, which the outbox exists to keep |

### Room, caps and spend

Built: [sessions.md](../daemon/sessions.md#room-for-a-kept-run) and
[sessions.md](../daemon/sessions.md#when-a-kept-process-stops) describe the room, the caps, `[keep]
max` and `[keep] idle`. A person's turn in a kept run counts toward the same spend caps as any
turn.

### Daemon restarts, upgrades and reboots

Built: [sessions.md](../daemon/sessions.md#when-a-kept-process-stops) describes what a restart, an
upgrade and a reboot do to a kept process. Slice 5 adds one rule: for a person's own session, the
daemon restarts it at once with `--resume` after a reboot, so it is back in Herdr.

### Compaction on demand

A kept run compacts on demand through the existing `compact` tool (`tools/compaction.rs`) and a
person's `/priory:compact`. Both queue `/compact <focus>` in the outbox, which types it at the next
idle point with no grant open ([outbox.md](../daemon/outbox.md#compact)). It is safe here, and was
not through hc, which typed into a terminal Priory does not own, for three reasons:

1. Priory owns the pane. It resolves it from the run's tag and types by pane id, so no other
   program can receive the text.
2. Priory knows the prompt is idle. The run's `Stop` and `UserPromptSubmit` hooks mark it, and an
   open grant marks a person at the keyboard. hc could only report `idle` or `done`.
3. The outbox stores the prompt before it types, confirms it on `UserPromptSubmit`, and never types
   it twice across a restart.

The outbox keys a prompt by task, and a kept run's task has no live run to type into. So a compact
queued for a kept run's task first starts a run on the kept process, as a wake does, and the outbox
types `/compact` into that run.

`idleCompactAt` then compacts a kept run in place, without the `priory-idle-<agent>` resume, since
the process is already live and its cache is warm.

### Security

- **A jailed run lasts days.** A kept jailed process keeps its declared read-write paths, the
  daemon's socket and its spool open between wakes, and its in-memory writes stay until the
  process stops. The room counts those writes, and `[keep] idle` bounds how long they last.
- **A task's end stops its process.** Cancel, drop and done stop a task's kept process, as they
  stop its live run today. A kept process never outlives its task.
- **A person steering a task's agent.** A person who holds the grant can type anything into a kept
  run. The agent still has only its step's tool list and sandbox, a result still goes through its
  step's gates, and the trace records each turn with who held the keyboard. It is the same trust
  the web view's Terminal gives a person over a live run today, for longer.
- **`priory session` and the jail.** A `session` task runs with its agent's sandbox, as any step
  does. The built-in `session` workflow's default agent has none, so a person's own session runs
  as that person, as it does in their own terminal today. A factory can give it a jailed agent.

### Herdr

Built: [sessions.md](../daemon/sessions.md#watching-a-kept-run) describes the terminal a kept
process keeps.

### The PRD's Run

Built: the [PRD](../prd.md)'s Concepts table defines Run and kept run.

## The first slice: bonjour's process stays alive after its report

Built: [sessions.md](../daemon/sessions.md#kept-runs) describes it.

## Later slices

2. Not built. A person types: the keyboard grant from the web view and `priory attach`, its renewal
   while attached, the desk's `waits for the keyboard`, and the person's turn that starts a run. The
   readers it needs: `tools::run`, `state::live_run` for the Terminal read and the grant's reply,
   and the grant sweep.
3. Built: runner filters stop excluded kept processes. See
   [When a kept process stops](../daemon/sessions.md#when-a-kept-process-stops).
4. Not built. Compaction on demand for kept runs: a compact queued for a kept run's task first
   starts a run on its process. `idleCompactAt` compacts in place.
5. Not built. `priory session [--agent NAME] [TITLE]`: a task of a built-in `session` workflow whose
   one step keeps its process, opens a read-write attach with a grant, and restarts after a reboot.
6. Dropped. The Priory bar's kept line in Herdr: Priory no longer ships Herdr panels.
7. Built: the PRD amendment. See the [PRD](../prd.md)'s Concepts table.

## Decided questions

- **Does `[keep] max` count a person's own sessions?** No: a person starts those by hand, so a
  separate `[keep] sessions` cap, 4 by default, keeps an agent's kept runs from stopping them.
- **What does `keep` do for a Codex agent?** Codex sends no `SessionStart` on resume, so idle
  compaction cannot work. `keep` is allowed, and only compaction is refused, as `idleCompactAt`
  does.
