# Room

The daemon admits a run only when the machine has room for it, measured live before each admission:

| Measure | Read from | Admits when |
| ------- | --------- | ----------- |
| Memory | `MemAvailable` and `MemTotal` in `/proc/meminfo` | free memory, minus the memory live runs and their held grants promised and do not use yet, minus the agent's `memory`, stays at or above `(1 - memory share) × MemTotal` |
| Disk | `df -Pk` on `PRIORY_HOME` | free disk, minus the disk promised to live runs, minus the agent's `disk`, stays above 10 % of the disk, and at most 20 GB |
| CPU | the 1-minute load in `/proc/loadavg`, and the online CPUs in `/proc/stat` | the load stays below `cpu share × CPUs` |

The shares come from `agents` in the runner's file, named by `/proc/sys/kernel/hostname`, and
default to 90 % (see [runners.md](../reference/runners.md)). `agents` has no disk part. An agent
declares the `memory` and `disk` it needs (see [agents.md](../reference/agents.md)); with no
`memory` it declares 4 GB, since Claude Code takes about 0.5 GB and an agent runs builds and tests
beside it. Declaring too much only delays a start. Declaring too little lets agents run the machine
out of memory.

A live run promises its agent's `memory` and `disk` from start to end. What a run already uses is
missing from measured free memory, so the room subtracts only the part of each memory promise the
run does not use yet: `max(0, memory - use)`. A run's use is the `anon` plus `shmem` in the
`memory.stat` of its scope in the [agents slice](agents-slice.md); `MemAvailable` already counts the
file cache as free. A run with no scope, or whose use cannot be read, keeps its whole promise. Disk
promises count in full, since no run reports its disk use.

A held [memory grant](memory-gate.md) runs its command inside its run's scope. Once the command
takes the grant over, the room counts the grant on its own as `max(0, bytes - tree use)`, where tree
use is the anonymous memory of the command's process and its descendants. The run then counts
`max(0, memory - (use - its grants' tree use))`, so an agent above its `memory` takes nothing off a
grant. A grant counts in full when its command has not taken it over yet, when it belongs to a
person, or when its tree cannot be read. So two runs admitted in turn cannot take the same free
room, and no run starts into memory a build holds or is about to take.

A task that does not fit stays `queued` or `ready`, and `priory tasks` shows its reason, such as
`waits for room: load 7.50 on 8 CPUs, keeps it under 7.20`. The first task waiting for room holds
back every task behind it in the queue, even a smaller one that fits, with the reason `waits behind
task <id>, which waits for room`. A higher band only starts earlier and never skips the room check,
so a large task never starves behind smaller ones that keep taking its room. The cost is idle room
while it waits. Some tasks hold back no one: a task that can never fit, since its agent declares
more memory than the runner's share or more disk than the disk holds above its floor; a task waiting
for a [shared session](sessions.md#shared-sessions); the sweeper; and a cloud run, which takes no
room here.

While the head of the queue waits for room it would lack even with no live run, the queue is
stalled. A head that waits only for live runs' promises to end is ordinary backpressure, which
becomes a [jam](#jams) when it lasts. The stall
is stored, so its start survives a restart, and `priory desk` lists it as a `stall` row:
`short of disk by 10.0 GB; task 3 waits for room`. The row is a warning, and an alarm once the
stall lasted 5 minutes ([desk.md](desk.md#the-next-thing)). Another head waiting for the same resource keeps
the stall; a different resource starts a new one. A task waiting because room cannot be measured
holds the queue without a stall. The [sweeper](sweep.md#sweep-scripts-and-the-sweeper) acts on
stalls.

## Urgent wakes

By default a `blocker` task that finds the machine full waits for a run to end.
[`[queue] preempt`](../reference/factory.md#queue) names the bands whose waiting task may stop a run
of a lower band; none may by default.

On each tick, the daemon marks runs when the head of the queue waits for room, its band is in
`preempt`, it lacks memory or declared disk, and it would fit if some unprotected live runs of a
lower band were gone. A stopped run gives back the memory it uses and the part of its promise it
does not use yet. A head that waits for load, a shared agent, a pause or a failed measurement marks
nothing.

The daemon picks runs in reverse start order (the lowest band, then the last in a person's order,
then the youngest task) until the head fits by the room's own check, or picks none. Each tick works
the stored marks out again, so a mark is withdrawn once the head starts, is held or cancelled, or
stops being the head.

A mark changes nothing until the run's turn ends. The head then goes through the room check like
any task: a stop never admits a run into room the machine lacks. A turn can run up to its step's
`timeout`, so the head may still wait that long.

### What is never stopped

The daemon never marks these runs, and withdraws a mark it finds on one at the turn end. A
[spend cap](spend.md#held-with-one-ask) never ends a run of the first four rows either:

| The run | Why |
| ------- | --- |
| Is at a step whose effect is `irreversible` | A stop between two of its calls could leave a push without its pull request |
| Has an open keyboard grant | A person is typing in it |
| Has a tmux client attached that can type | A person may type. A read-only client does not count. A `tmux list-clients` that fails counts as a client |
| Runs in a shared session | It serves several tasks |
| Holds after its turn | A [hold](runs.md#holding-a-running-task) ends it already |
| Belongs to the sweeper | It frees the room the queue waits for |
| Belongs to a task in the head's band or a higher one | A band never stops itself. `priory move --band` protects a task |
| Belongs to a task already stopped since its last `result`, `ask` or `wait` | Each resume gets one whole turn |
| Is a cloud run | It takes no room here |

The daemon reads `tmux list-clients` on the tick that marks and again at the turn end, so a person
who attaches in the milliseconds before the kill still loses the pane.

### What happens at the turn end

At a marked run's `Stop`, the settlement reads the mark before it decides whether the process goes
on, in the transaction that stores the result:

| The turn ended with | Without a mark | With a mark |
| ------------------- | -------------- | ----------- |
| `ask` or `wait`, with no answer or `say` queued | The run ends and the task sleeps | The same |
| `ask` or `wait`, with an answer or a `say` already queued | The run goes on, with that prompt next | The run ends as `preempted`, and the answer or `say` stays queued behind the stop prompt |
| A `result` that leads to another agent's step, a human or code step, `done` or `stop` | The run ends | The same |
| A `result` that leads to a model step of the same agent | The process carries on into the next run | The run ends as `preempted`, and the task is `ready` at the next step with that step's prompt |
| No tool | One nudge | The run ends as `preempted`, with no nudge |

A step over its `budget` fails as it would without a mark. A marked run idle between turns, with no
prompt attempted, ends on the tick that marks it. A run with a prompt the outbox attempted and has
not confirmed keeps its mark until its next turn end, since a stop there would leave the prompt
`uncertain`. A compaction due at this `Stop` gives way: the resumed session compacts after its first
turn, as a session past `compactAt` does (see [sessions.md](sessions.md#compacting-a-long-session)).

The daemon then kills the tmux session, as for a run that sleeps. The task keeps its worktree,
branch, uncommitted files and session, and is `ready` in its own band at its own place. Its next run
resumes the session with this prompt ahead of any other queued prompt:

```text
Priory stopped your last run at the end of your turn to make room for task 12, in band blocker.
Your session and worktree are as you left them. Continue.
```

### What the desk shows

An urgent wake is backpressure with a plan, so it opens no stall. The head's reason in `priory
tasks` and `priory queue` ends with the runs that stop, such as `; task 7 (later) stops at its next
turn end`, or why none can, such as `; stops no run: task 3 is at irreversible step open-pr, the
runs it may stop free too little`. A marked task reads `stops at its next turn end for task 12
(blocker)`, and a stopped one `stopped for task 12 (blocker); resumes when there is room`. Each
stop appends a [`factory.run.preempted`](../trace-schema.md#factoryrunpreempted) record.

## Jams

While any task heads the queue and waits for room, for any cause, the queue is jammed. Backpressure
counts: a head that waits only for live runs' promises and held grants opens no stall, but it opens a
jam. The jam keeps its start while some head waits, even when another task becomes the head, so a
`priory move` does not reset it. It ends on the first tick where no head waits for room. Its start is
stored, so it survives a restart.

Once the head waited [`[queue] jam_after`](../reference/factory.md#queue), 30 minutes by default,
`priory desk` lists a `jam` row as an alarm:
`task 3 waits for memory, short 6.0 GB; held by task 7's run promises 4.0 GB since 07:50, task 7
holds a 10.0 GB grant since 08:12`. Each holder is a live run with its agent's declared `memory`, a
held [memory grant](memory-gate.md), or a person's grant, with the time it started. A run marked for
an urgent wake ends with `, stops at its next turn end`. The sweeper's and the jam agent's own runs
take room too, so the line names them with `(sweeper)` or `(jam agent)` after their task, and the
holders add up to what the head lacks. One Web Push goes out, under the browser's `jam` choice, which
is on by default. `priory ack jam <id>` turns the row into a warning.

With several runners, each runner keeps its own jam. A runner posts its jam on the log when it turns
an alarm and when it ends, and a diocese shows it as `the queue on <runner> is jammed` and sends its
push ([serve.md](serve.md#several-runners)). The diocese also ends its copy when the runner's
`priory.runner.alive` says `jam: false`, when the runner leaves the factory, and when its lease ends.

While a stall is open, the jam shows no row, sends no push and starts no agent: the stall has its
own alarm and sweeper. A stall that ends into backpressure shows the jam at once when it is past
`jam_after`.

When `[queue] jam_agent` names an agent, the alarmed jam creates one task with the key
`priory:jam:<runner>`, or `priory:jam` on a factory of one runner, and the trigger `priory/jam` on the
built-in `jam` workflow, in the highest band and the lane `priory/jam`. A key has at most one active
task, so a new jam waits for an earlier jam agent of its runner to end.
Each jam starts its agent once. Like the sweeper, the jam agent skips the room check, works in the
`[sweep] repo`, and is never stopped by an urgent wake. Give it a small `memory`, since it takes room
from the queue it unjams. Its source event, `priory.queue.jammed`, carries the head task, the
resource, the missing amount, the start, the seconds waited, the desk line and each holder.

Unless the factory defines its own `jam` workflow, the agent runs one model step, `decide`. It is
`reversible` and `autonomous`. Its run gets two tools that no other run gets: `queue_move` moves a
queued task to a band or a place in its band, with the rules of `priory move`, and `ask_release`
asks the live run of a task that holds a grant to finish or release it, as a person's `say` does.
Each action posts a [note](../reference/tools.md#notifytitle-text), so a person sees it. It never
cancels, holds or kills a run. It ends `acted` or `waited` with a summary that lists each action and
its reason. The daemon refuses both tools to every other run, and to a process outside the jam agent's pane that
names its session. It offers no tool that cancels.

## Known limits

The daemon can export these measurements (see [metrics.md](metrics.md#the-room-group)).

- A run without a scope counts twice: its use lowers measured free memory, and its whole promise
  counts again on top. A grant whose tree cannot be read counts twice the same way. Both err
  toward starting fewer runs.
- An agent that grows past its declared `memory` can still crowd the machine. The
  [memory gate](memory-gate.md) covers builds an agent wraps in it, and the agents slice slows the
  rest down.
- Load is not declared per agent, so when load leaves no room, no task fits anyway.

## On macOS

macOS has no `/proc`, so the daemon reads the same measures from the system's own tools, each in the
C locale with 5 seconds to answer. A measure of the room is used again for 1 second.

| Measure | Read from |
| ------- | --------- |
| Memory | `hw.memsize` in `sysctl` for the total, and the free, speculative and inactive pages of `vm_stat` for free memory |
| CPU | the 1-minute load in `vm.loadavg` in `sysctl` |
| Host name | `hostname -s` |
| A process's start time, the daemon's own use, a held grant's command | `ps`; resident memory counts shared pages once per process |

Free memory counts inactive pages, which the kernel may have to compress or swap before it hands
them out. Setting `PRIORY_PROC` on macOS reads its directory in place of the tools, except for a
process's start time. The agents slice needs systemd, so on macOS the room check is the only cap.
