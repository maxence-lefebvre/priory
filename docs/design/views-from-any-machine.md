# Views from any machine

This page explains how R8.5 works: "Any machine of the factory can serve the views and act on the
factory's state." It keeps the part of later slice 4 that is not built and the model it depends on.

Status: partly built. The first slice and later slices 1 to 3 are built, and later slice 4 is
partly built. A task's detail page across machines is not built.

## The model

### Reads: each runner mirrors what the others publish

Built: [Every runner's asks](../daemon/runners.md#every-runners-asks) and [Every runner's
tasks](../daemon/runners.md#every-runners-tasks) describe the mirrors.

Only asks cross in full. Tasks cross as their owner, hold, state, runs and merges. A task's detail
page, a run's screen and its terminal stay on its runner: a person opens that runner's own
web view for them, since no runner knows another's view address, and R5.6's attach needs a shell on
that machine anyway.

Two other ways were weighed:

| Way | For | Against |
| --- | --- | ------- |
| A serve asks the other runners' serves over the network | Always fresh; no new message | A cut-off runner's asks vanish from every view; each serve must listen beyond loopback; a page load waits on the slowest machine |
| One shared state database | One truth | Breaks R9.2: a runner must keep its tasks going with the others away. ADR 0003 kept each state file private |

The log already carries what a cut-off runner needs when it comes back, and every runner reads it.
Mirrors keep that: a runner away still shows its last asks everywhere, with how long ago it was last
seen.

### Writes: routed to the owner through the log

Built: [Answering another runner's ask](../daemon/runners.md#answering-another-runners-ask) and
[Acting on another runner's task](../daemon/runners.md#acting-on-another-runners-task) describe
them.

### A machine that only serves

Built: [A machine that only views](../daemon/runners.md#a-machine-that-only-views) describes
`priory daemon --view-only`.

## The first slice: every runner's asks on every desk

Built: [runners.md](../daemon/runners.md#every-runners-asks) describes it.

## Later slices

1. Built: every runner's tasks. [runners.md](../daemon/runners.md#every-runners-tasks) describes
   them.
2. Built: actions on another runner's task.
   [runners.md](../daemon/runners.md#acting-on-another-runners-task) describes them.
3. Built: `priory daemon --view-only`.
   [runners.md](../daemon/runners.md#a-machine-that-only-views) describes it.
4. Partly built. Each task's state, its runs, its merges and the person's acts on its asks show on
   every machine, from `priory.task.held`'s `state`, `priory.run.posted` and `priory.pr.merged`
   ([runners.md](../daemon/runners.md#a-machine-that-only-views)). Not built: a task's detail page,
   a run's screen and its terminal stay on its runner, and a remote row links to no other machine's
   view yet.

## Open questions

1. **Do asks cost too much log space?** One post per ask change, and an ask changes a few times.
   Recommendation: no limit in the first slice. Measure the log's growth on the maintainer's factory for a
   week before adding one.
2. **Should `serve` on a runner be reachable from the other machines?** Not needed: each machine
   serves its own mirror. Recommendation: keep `listen` on loopback, and keep `tailscale serve` as
   the way a phone reaches one machine.
