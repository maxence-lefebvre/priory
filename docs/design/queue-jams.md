# Queue jams

This page explains why Priory signals a queue whose head has waited for room too long, and how an
agent decides what to do about it. Before this, a head that waited on live runs' promises and held
grants was ordinary backpressure: it opened no stall, no alarm and no push, however long it lasted.
A server showed the cost: the head of its queue waited five hours behind one run's 10 GB memory
grant, and nothing told a person.

Status: partly built. The signal and the agent with its non-destructive actions are built:
[room.md](../daemon/room.md#jams) describes them. Later slices 1 to 3 are not built.

## Decisions

Built: [room.md](../daemon/room.md#jams) describes the name, the 30 minute `jam_after`, the clock,
stalls and urgent wakes, what a person sees, the agent with its tools, and one agent per jam. The
slices below rely on three of those rules:

- The jam agent has one active task per runner, under the key `priory:jam:<runner>`, and each jam
  starts its agent once. A new jam waits until an earlier jam agent ends.
- Its one step, `decide`, is `reversible` and `autonomous`, since waiting for a person would keep
  the queue jammed.
- Its tools are served only to a run whose task has the trigger `priory/jam`, from a process in that
  run's pane. It never cancels, holds or kills a run, and never removes files.

## Later slices

1. Not built. Cancelling a run: `[queue] jam_cancel`, off by default, and a `cancel-holder` code
   step that the agent's `cancel` outcome leads to. The step reads the task in the result's
   evidence, refuses a task in the `now` or `blocker` band and every run that an urgent wake never
   stops, such as one at an irreversible step, then cancels as `priory cancel` does and notifies.
2. Not built. Re-escalate a jam that outlives its agent by another `jam_after`.
3. Not built. Refuse a direct `priory cancel` from a jam agent's run, so the daemon enforces the
   limits that the prompt sets today.
