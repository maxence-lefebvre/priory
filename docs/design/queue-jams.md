# Queue jams

This page explains why Priory signals a queue whose head has waited for room too long, and how an
agent decides what to do about it. Before this, a head that waited on live runs' promises and held
grants was ordinary backpressure: it opened no stall, no alarm and no push, however long it lasted.
A server showed the cost: the head of its queue waited five hours behind one run's 10 GB memory
grant, and nothing told a person.

Status: partly built. The signal and the agent with its non-destructive actions are built:
[room.md](../daemon/room.md#jams) describes them. Later slices 1 to 3 are not built.

## What existed when this note was written

- A [stall](../daemon/room.md) opens only when the head would lack room even with no live run. It
  turns an alarm after 5 minutes, runs the sweep scripts whose `when` names its resource, and then
  starts the [sweeper](../daemon/sweep.md#sweep-scripts-and-the-sweeper).
- On the server above, the state database held 65 stalls, 55 for CPU and 10 for memory, and the
  longest lasted 7.1 minutes. The five-hour wait left no row at all.
- An [urgent wake](../daemon/room.md#urgent-wakes) lets a `preempt` band stop a lower run at its
  turn end. It opens no stall either.

## Decisions

### The name

"Held" is already a task state, and `priory hold` holds a task. A "held queue" would read as a
queue of held tasks. So the signal is a jam: the queue is jammed. Its keys are `[queue] jam_after`
and `[queue] jam_agent`, its desk row kind is `jam`, and its event is `priory.queue.jammed`.

### The threshold

`[queue] jam_after` defaults to 30 minutes. The signal is on by default, since it only adds a row
and one push. An agent starts only when `jam_agent` names one.

The default comes from the `priory_room_tasks_waiting` gauge over 4 weeks on two runners. An
episode is a run of consecutive minutes with a task waiting for room.

| Runner | Episodes | Median | p90 | p95 | p99 | Max | Reached 30 min | Reached 60 min |
| ------ | -------- | ------ | --- | --- | --- | --- | -------------- | -------------- |
| Busiest | 145 | 2 min | 9 min | 21 min | 78 min | 284 min | 4 | 2 |
| Second | | | | 8 min | | 13 min | 0 | 0 |

30 minutes sits above the busiest runner's p95, so a jam fires about once a week there, and never on
the second runner.

### A new row kind, not a wider stall

A stall means "short even with no live run". It drives the sweep scripts, which free disk or
memory a run does not hold, and the sweeper, which removes files. Folding backpressure into stalls
would run those scripts against room that a live run holds and will give back. So a jam is its own
table, `jams`, with one open row at most.

### Its clock

A jam opens on the first tick whose head waits for room, for any cause: backpressure, a stall, load
or a room it cannot measure. It keeps its start while some head waits, even when the head changes,
so re-banding tasks cannot hide a jam. It ends on the first tick where no head waits.

### Stalls and urgent wakes

While a stall is open, the jam shows nothing, sends nothing and starts no agent. The stall already
alarms after 5 minutes, and its sweeper owns the problem. The jam's clock keeps running, so a stall
that ends into backpressure shows the jam at once when it is past `jam_after`.

An urgent wake is backpressure with a plan, and a jam still opens. A run marked to stop is listed
with `, stops at its next turn end`, and the agent's prompt tells it to wait for such a run. The jam
agent's own run is never stopped by an urgent wake, as the sweeper's is not.

### What a person sees

At `jam_after`, `priory desk` and the web Desk show one `jam` alarm. It names the head, the
resource and how much is missing, and each holder with its task and start: a live run with its
agent's declared `memory`, or a held grant. The row's start is the jam's, so its age is how long the
head waited. One Web Push goes out, under the browser's `jam` choice, on by default, so a person who
never opened the notification settings hears of it. `priory ack jam <id>` turns the row into a
warning. Each action of the agent posts a note, and its result lists them.

With several runners, a person usually subscribes on the diocese only. A runner posts its jam as
`priory.jam.posted` when it turns an alarm and when it ends. The diocese keeps it on its desk, sends
its push, and its heartbeat says `pushes_jams`, so a runner that hears it sends no push of its own.
A runner's own heartbeat says `jam`, whether it has a jam that turned an alarm. The diocese ends
its copy when that heartbeat says `false`, when the runner leaves the factory, and when its lease
ends, so a jam whose end was lost, or whose runner went away, never stays an alarm.

### The agent and its actions

The agent reuses the sweeper's machinery: one active task per runner for the key
`priory:jam:<runner>`, the highest band, and no room check. Its built-in workflow has one model step,
`decide`, which is `reversible` and `autonomous`, since waiting for a person would keep the queue
jammed. A run is refused `priory move` and `priory say`, which only a person runs, so the jam agent's
run gets tools of its own on its MCP server:

- waiting, when a holder is about to end or a marked run stops at its turn end;
- `queue_move`, to move or re-band a queued task, with the rules of `priory move`;
- `ask_release`, to ask the live run of a task that holds a grant to finish or release it.

Each tool posts a note. The daemon serves them only to a run whose task has the trigger
`priory/jam`. The jam agent's session is on its MCP server's command line, which any process can
read, so the daemon also checks that the process that sends a call runs in that run's pane. It never cancels, holds or kills a run, and never removes files.

### Acting once

`jams.agent` records the agent task a jam started, so each jam starts one agent. A new jam waits
until an earlier jam agent ends.

## Later slices

1. Cancelling a run: `[queue] jam_cancel`, off by default, and a `cancel-holder` code step that the
   agent's `cancel` outcome leads to. The step reads the task in the result's evidence, refuses a
   task in the `now` or `blocker` band and every run that an urgent wake never stops, such as one at
   an irreversible step, then cancels as `priory cancel` does and notifies.
2. Re-escalate a jam that outlives its agent by another `jam_after`.
3. Refuse a direct `priory cancel` from a jam agent's run, so the daemon enforces the limits that
   the prompt sets today.

## Known limits

- The prompt keeps the agent from cancelling through `priory cancel`, which a run is refused anyway.
- A pass that admits a task ahead of the waiting head, such as the jam agent itself, leaves the jam
  as it was until the next pass that reads the head.
- A holder's memory is its agent's declared `memory`, not what the run still does not use.
- A head that waits and starts on alternate ticks restarts the clock each time.
- The agent works in the `[sweep] repo`, so its worktree takes some disk.
- A jam can lose its push when the log goes down just before it turns an alarm. Its runner heard
  the diocese within the 3 minute gap, so it sends no push. Its post reaches the diocese after
  that gap, so the diocese takes it for a backlog and sends none either. The desk still shows it.
- The diocese's line is the one the runner posted when its jam turned an alarm. It is not updated
  while the jam stays open, even when the holders change.
- A diocese that restarts within 3 minutes of a jam's post may send that jam's push a second time.
