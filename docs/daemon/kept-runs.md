# Kept runs

A run that ends asleep usually takes its agent process with it: the daemon kills its tmux session,
and the task's next wake resumes the session with `--resume` in a new process. A step with
`keep = true` keeps the process instead. Its run ends asleep, as any sleep does, and Priory records it
as the task's **kept run**. The tmux session, the agent and its prompt box stay as they were.

```toml
[[steps]]
id = "report"
decides = "model"
agent = "bonjour"
prompt = "Write the morning report."
effect = "read"
keep = true
attach = true
```

[docs/design/kept-sessions.md](../design/kept-sessions.md) holds the decisions behind it and the
slices still to come.

## What keeps a process

Every way a run ends asleep keeps the process of a `keep` step: an ask, a wait or a consult at its
`Stop`, an answer whose command still runs, a plan gate's ask, a gate's ask about a result, a stack's
closed pull request, a done gate's checks and a human step's ask. The step whose run ends decides.

`priory check` refuses `keep` on a human step, a code step, a debate step, a cloud step, and a step
whose agent has `session = "shared"`, since another task resumes that session in its own process.
A task has at most one kept run.

## A wake

When an answer, an event or a fired wait makes the task `ready`, the queue starts its run in the kept
process when the task's step can carry on there:

- the same agent as the kept run's,
- not an irreversible step, and no debate,
- both steps in the task's worktree, with no `checkout = "detached"`,
- both steps with the same [`skills`](skills.md#skills-per-step).

The new run is a new row of `runs`, on the kept run's tmux and harness sessions, as a run carried into
the next step is ([tools.md](tools.md)). The [outbox](outbox.md) types the wake's prompt, with every
event no prompt carried yet, at the process's idle prompt. No harness starts.

A wake waits, with the same reason as any start, on:

- a reached `day` or `week` [spend cap](spend.md#new-runs-wait);
- a [usage cap](spend.md#usage-caps), when the kept run's agent runs on Claude;
- a check of the agent's claude.ai connectors still running in the background;
- a mount in the task's worktree folder, or a fetch of its repository still running.

It skips the lane's and the trigger's `max_running` and the room check, since the process already
exists and the room already measures it. It skips the pause and the
[review limit](runs.md#review-limit), which hold new work only. It skips the runner's
[filters](runners.md#placing-tasks-with-filters) too, which hold only a task that never ran. The
daemon stops an excluded kept process between wakes instead, as the next section says.

Any other step starts a new process, as without `keep`: its start kills the kept process, whose tmux
session it reuses.

## When a kept process stops

The daemon stops a kept process and forgets the kept run when:

- its task leaves its sleep for anything but a wake: cancel, drop, done, a hold or a block;
- it stayed idle past `[keep] idle`, 8 hours by default;
- the runner holds more than `[keep] max` kept runs, 2 by default: the longest idle stops first;
- a queued task waits for memory: the longest idle kept process stops, one per tick, before any
  [urgent wake](room.md#urgent-wakes) stops a live run;
- this runner's [filters](runners.md#placing-tasks-with-filters) exclude its task now, after an edit
  of its runner file or when a filter's window opens. A lead's, an investigator's or a sweeper's task
  stays, as it does for the filters' start check;
- at the daemon's start, its pane is gone, as after a reboot, or it started with another kit than a
  new run of its agent would get now ([skills.md](skills.md)).

The task stays asleep with its waits, and its next wake resumes the session in a new process.

The daemon checks these once a tick, and only a kept run counts. A wake's run takes the kept run with
it until its turn ends, so no stop lands in the middle of a turn: the process stops at the first
tick after the turn's `Stop` keeps it again.

Each stop appends a [`factory.kept.stopped`](../trace-schema.md#factorykeptstopped) record, with
the reason and the words that say it, such as `runner desktop's filter !project=oss holds it`.
`priory task` prints it as `kept process of run 1 stopped at <time>: <why>`, and its `--json` lists
it in `kept_stops`.

## Watching a kept run

A kept run's process stays in its tmux session, so a terminal that `[runs] attach` opened keeps
showing the agent. `priory attach --read-only` attaches to a kept run, by task or by `--run`, and
wakes nothing. Without `--read-only`, `priory attach` refuses a kept run: no one types into it, so a
wake never lands in a half-typed line.

## Room

An idle kept process holds memory and no tokens. Its run has ended, so it reserves no unused promise,
and the room's measured free memory already counts what it uses ([room.md](room.md)). It stays in the
[agents slice](agents-slice.md), whose limits cover it.
