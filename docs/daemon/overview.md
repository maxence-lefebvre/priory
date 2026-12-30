# How the daemon works

The daemon turns the intake's events into tasks and carries each task through its workflow. It
starts agents in tmux, types their prompts, hears their hooks and tool calls, and moves each task
from step to step.

```sh
priory daemon [DIR] [--once]
```

`DIR` is the factory folder, `.` by default. The daemon checks the factory as `priory check` does,
and refuses to start while it has problems. It then follows edits of the factory's files without a
restart ([reload.md](reload.md)).

It reads the output `factory.intake` of the event log, herdr-bus by default or Postgres with
[`[log] backend = "postgres"`](../reference/factory.md#log), as the consumer `priory`, or
`priory.<runner>` in a factory of several runners ([runners.md](runners.md)). It records each event
in the inbox and routes it to a task ([routing.md](routing.md)). Without `--once`, it reads new
events every second and starts runs ([runs.md](runs.md)).

A new event also starts a pass at once, at most one every 100 ms, so a burst of 1,000 events costs
about 10 passes. On a Postgres log each publish notifies a connection the daemon holds for it. On a
herdr-bus log a thread checks the file every 100 ms for a new event. A notice can be lost, such as
behind a connection pooler that drops them, so the pass each second still reads the log. When the
Postgres connection fails, the daemon logs `the log's notices are off: <why>` once, tries again
after 2 seconds and then at most once a minute, and logs `the log's notices are back` when it
returns. `--once` holds no such connection.

One pass reads at most 100 events, and on a Postgres log at most 1 MB of them past the first, so
a slow link still moves. It stops after the event that brings it past 1 second, or at the end
of what it read when that event is a picture's part, which costs little to handle. While
events are left, the next pass follows at once, so a burst does not hold the hooks and calls that
wait on the loop.

A pass acknowledges what it handled of each read once, at its last handled event, so a read of 100
events costs two calls on the log. That holds when the pass stops at a bound, on an error, or for
a shutdown, as long as the log still answers. After a crash before that acknowledgement, the
log hands the whole read again. The state file keeps the id of each event the daemon handled since
then, so an event read again changes nothing and runs no triage again.

Two cases hold work until the log is read to its end:

- After a start, or after a lost log answers again, the daemon starts no run before its first
  catch-up, since the rest of the log may withdraw a task. Hooks and calls still apply.
- A runner that is behind its runner file starts nothing and applies no hook, call or answer, since
  another runner may have taken the task ([runners.md](runners.md)).

Between two passes the daemon applies each line on its socket, a hook, a call or a person's write,
and answers it at once. A line starts the next pass no sooner than 1 second after the last pass
began, so a busy minute of hooks costs about one pass a second. A pass that took longer starts the
next one at the first line. Six things start a pass without that wait: a person's line, including
an answer, dismiss or claim through the outside tools, a turn's `Stop` hook, a line that ends a run
and so frees room, a pasted prompt's Enter that is due, events left in the log, and a new event,
100 ms after the last pass began.
A pass that meets a locked state file keeps that pace for its next try
([home.md](home.md#socket-spool-and-lock)).

A [triage decision](decisions.md) runs its command inside the event's handling, so one pass can last
1 second plus that command's `timeout`. An [intake decision](decisions.md#intake) runs on a thread
of its own and holds no pass.

`--once` routes what is pending and exits. It starts no runs, since no daemon would stay to hear
their hooks. `priory daemon --view-only [DIR]` mirrors every runner's asks and tasks and runs
nothing ([runners.md](runners.md#a-machine-that-only-views)).

## Quiet parts of a pass

A pass runs about 50 parts, each a check such as "is a snooze over" or "is a repeat due". With
[`[daemon] skip_quiet = true`](../reference/factory.md#daemon), a pass skips each part that has
nothing new to read, so a quiet factory costs little.

A part records the tables its statements read, with each table's count of changes, as the
server's kept listings do ([serve.md](serve.md)). A later pass skips the part while those counts
stand and its next due time has not come. The pass checks that time against the clock the part
itself reads, not the pass's start, so a part that comes due while the pass runs still runs in it.
A write from any process moves a count, so a hook, a
command or an older release's write makes the part run again. A part with work in flight, such as
a summary call, runs on every pass, as does a part that reads a table without counts. The daemon
logs such a part once: `<part> reads <tables> without counts of changes, so it runs on every pass`.
A reload of the factory runs every part again.

The parts it skips:

- The repeats of the desk's items. Its next due time is the earliest of an item's repeat, the end
  of a quiet or of a snooze, the time a stall turns an alarm, and the time a held prompt or a
  claim wait joins the desk.
- The catch-up that marks the TL;DR of each task, or calls the summarizer for it. It has no due
  time: only a write gives it work.

Every 30 seconds a pass runs every part. When a part that the passes before it skipped writes
something then, while no due time it kept came during its run, the daemon logs `a full pass found
work in <part> that the passes before it skipped; it was next due at <time>`, or `it had no due
time`. That line names a part whose due time misses a case.

## The pieces

The drawing shows the intake, the log, the daemon, the agents and the views on one runner. Under
them, it shows several runners that share one log, which [runners.md](runners.md) explains.

![Priory's pieces. On one machine, the intake polls GitHub, Linear, Slack and schedules and publishes on the log, one SQLite file. The daemon reads the log, takes webhooks and starts agents, Claude Code or Codex, in tmux and a git worktree. Three views read the state and send answers: the web view, the GitHub extension and the command line. On several machines, runner a and runner b each hold a daemon, its agents and its own state file, and share one Postgres log with a view-only machine that runs nothing.](../images/diagrams/pieces.svg)

## State

The daemon keeps its state in one SQLite file, which `PRIORY_DB` names: the inbox, tasks, runs,
prompts, asks, waits, results and trace records. The listing commands, such as `priory tasks`, read
the same file. The daemon refuses to start without `PRIORY_DB`, and refuses an empty name,
`:memory:` or a `file:` URI, because SQLite may not keep those on disk.

Clones and worktrees live in a separate folder, Priory home ([home.md](home.md)).

## A task's life

For a task that a labelled issue starts, on a workflow whose first step is a model step:

1. The intake publishes the issue event and a task request. The daemon creates the task, `queued`
   at the workflow's start step ([routing.md](routing.md)).
2. When the runner has room ([room.md](room.md)), the daemon adds a worktree and starts the step's
   agent in tmux. The task is `running` ([runs.md](runs.md)).
3. The daemon types the step's prompt through the outbox ([outbox.md](outbox.md)). Hooks tell it
   when the agent is idle or busy ([signals.md](signals.md)).
4. The agent ends its turn with a tool: `result`, `ask` or `wait` ([tools.md](tools.md)). A result
   moves the task to the next step. An ask or a wait puts the task to sleep with no process, until
   an answer or an event wakes it ([waits.md](waits.md)).
5. Every second, the daemon checks each live run's health. A crash, a timeout or a permission
   prompt fails or blocks the task, and the desk shows it ([health.md](health.md),
   [desk.md](desk.md)).
6. At `done`, a task with a pull request waits for its checks before it is done
   ([waits.md](waits.md)). Later, the sweep removes its worktree ([sweep.md](sweep.md)).
