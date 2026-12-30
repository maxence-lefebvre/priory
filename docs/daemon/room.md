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
`memory.stat` of its scope in the [agents slice](#agents-slice); `MemAvailable` already counts the
file cache as free. A run with no scope, or whose use cannot be read, keeps its whole promise. Disk
promises count in full, since no run reports its disk use.

A held [memory grant](#memory-gate) runs its command inside its run's scope. Once the command
takes the grant over, the room counts the grant on its own as `max(0, bytes - tree use)`, where tree
use is the anonymous memory of the command's process and its descendants. The run then counts
`max(0, memory - (use - its grants' tree use))`, so an agent above its `memory` takes nothing off a
grant. A grant counts in full when its command has not taken it over yet, when it belongs to a
person, or when its tree cannot be read. So two runs admitted in turn cannot take the same free
room, and no run starts into memory a build holds or is about to take.

A task that does not fit stays `queued` or `ready`, and `priory tasks` shows its reason, such as
`waits for room: load 7.50 on 8 CPUs, keeps it under 7.20`. A wait for disk also names the three
largest worktrees of ended tasks that the last [sweep](sweep.md) kept, with each size and reason, as
in `waits for room: 9.7 GB of disk free, keeps 20.0 GB free; most disk is held by task 7 (13.9 GiB,
a process runs in it: node 505656 (run 12 of task 7))`. The first task waiting for room is the
head of the queue. Each task behind it gets its own room check, so a load or a room that cannot be
measured shows the same reason on every task, since it holds them all. A task behind that fits
starts first only while the head waits for its own larger memory or disk, and only twice in one
wait. The third task that fits waits with the reason `waits behind task <id>, which waits for
room`, so a large task never starves behind smaller ones that keep taking its room. The cost is
idle room while it waits. The count survives a restart and starts again once the head starts, leaves
the queue or another task becomes the head. A head that waits a while for something else, such as a
pause, keeps its count, and the tasks behind it start freely meanwhile. A wait for one of the
queue's own probes, such as a fetch the sweep holds, a tmux that gives no answer or a check of an
agent's connectors, is different: a head that also lacks room stays the head and shows the probe's
reason, so the tasks behind it still take at most two starts. A probe can end between two tasks of
one pass, and the task read after it would otherwise start with no count. A head gives no such
start when a person placed it with `priory move`, or when its [urgent wake](#urgent-wakes) stops
runs to make its room. A task stopped for a head never starts ahead of it. A higher band only
starts earlier and never skips the room check.
Some tasks hold back no one: a task that can never fit, since its agent declares more memory than
the runner's share or more disk than the disk holds above its floor; a task waiting for a [shared
session](sessions.md#shared-sessions), a usage cap, a lane or a runner's filter; the sweeper; and a
cloud run, which takes no room here.

While the head of the queue waits for room it would lack even with no live run, the queue is
stalled. A head that waits only for live runs' promises to end is ordinary backpressure, which
becomes a [jam](#jams) when it lasts. The stall
is stored, so its start survives a restart, and `priory desk` lists it as a `stall` row:
`short of disk by 10.0 GB; task 3 waits for room`. The row is a warning, and an alarm once the
stall lasted 5 minutes ([desk.md](desk.md#the-next-thing)). Another head waiting for the same resource keeps
the stall; a different resource starts a new one. A task waiting because room cannot be measured
holds the queue without a stall. The [sweeper](sweep.md#sweep-scripts-and-the-sweeper) acts on
stalls. While the stall's sweeper task is active, the stall is the room's turn. With no sweeper, or
once its sweeper ended and the stall stays, it is the person's turn.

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
`priory desk` lists a `jam` row as an alarm. Its first sentence names the head by its key, how long
it waited and what it lacks, and the holders follow:
`The queue is full: ENG-12 has waited 31 min for 6.0 GB; held by ENG-7 Fix the login: a 10.0 GB
grant since 08:12, ENG-9: a run that promises 4.0 GB since 07:50`. Each holder is a live run with its
agent's declared `memory`, a held [memory grant](#memory-gate), or a person's grant, with its task's
key and title and the time it started, largest first. Two or more plain runs that each promise less
than 1 GB fold into one holder, `7 runs promise 3.5 GB`. A run marked for an urgent wake ends with
`, stops at its next turn end`. The sweeper's and the jam agent's own runs take room too, so they
show `(sweeper)` or `(jam agent)` after their task, never fold, and the holders add up to what the
head lacks. The push uses the first sentence alone. One Web Push goes out, under the browser's `jam`
choice, which is on by default. `priory ack jam <id>` turns the row into a warning.

A jam is the room's turn, not the person's: the web view keeps it out of the Desk's turns, its count
and its badge. The Desk lists it under Waiting on others, and Work By turn shows it above the queue, each with
what happens next, such as `It starts when a run ends.` or `The jam agent is on it.`, and the holders
as a list.

With several runners, each runner keeps its own jam. A runner posts its jam on the log, with its
head's title and its holders, when it turns an alarm and when it ends. A diocese shows it as
`The queue on <runner> is full` and sends its push ([serve.md](serve.md#several-runners)). A runner
of an older release posts no holders, so the diocese shows its first sentence alone. The diocese also
ends its copy when the runner's `priory.runner.alive` says `jam: false`, when the runner leaves the
factory, and when its lease ends.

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

A jam is its own row kind, in its own table, and not a wider stall. A stall means "short even with
no live run", and it runs the sweep scripts and the sweeper, which free disk or memory no run holds.
A jam's room is held by live runs that will give it back, so those scripts would not help.

### Known limits of jams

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

## Memory gate

`priory memory acquire [--gb N] [--timeout D] -- <command>` runs a heavy command, such as a build
or a test suite, only when the machine has room for it, so builds from several agents queue instead
of exhausting memory. N is 10 GB by default, and D 1 hour ([cli.md](../reference/cli.md)). The
MCP server's instructions tell every agent to wrap its heavy commands this way.

1. The command asks the daemon over its socket for a grant of N GB with its pid. Inside a run,
   the daemon reads the run's `PRIORY_SESSION` from the sending process, and that session names
   the grant's task and owns the grant (see [Who owns a grant](#who-owns-a-grant)).
2. Grants wait in one queue, in request order. The daemon grants the oldest waiting grant when the
   measured free memory, minus the memory live runs and their held grants promised and do not use
   yet, and minus N, stays at or above `(1 - memory share) × MemTotal`, as the room check for runs
   does (see [Room](room.md)). A grant leaves out the promise of its own task's run, which would
   otherwise wait for itself. That run's grants that already started still count, each for what
   its command does not use yet.
3. The command polls the daemon, and each poll asks the daemon to wait. The daemon answers it
   once the grant is held, or after 5 seconds, so a waiting build sends a line every 5 seconds,
   not every 250 ms. At most 64 polls wait at once; the next is answered at once. A daemon that
   stops answers every waiting poll first, so the stop does not wait for them. A command from
   before this, which sends no such ask, gets its answer at once and polls again 250 ms later. A
   poll that gets no reply, because the daemon is busy,
   restarting or gone, does not end the wait: the daemon keeps a waiting grant for as long as its
   `acquire` process lives, so the grant keeps its id and its place through a restart. An
   `acquire` that asks again after a lost reply gets the grant it already has. A poll stores no
   call id, since applying it twice changes nothing.
4. Once its grant is held, `acquire` starts a shell that waits for a go-ahead, hands the grant to
   that shell's process, and only then lets the shell run the command. The shell becomes the
   command, so the grant follows it, with `acquire`'s own folder, environment and terminal (see
   [sessions.md](sessions.md#with-trust_worktrees)). An `acquire` that dies before the hand-over
   closes the go-ahead pipe, and the command never runs.
5. When the command exits, however it exits, the grant is released. `acquire` exits with the
   command's code, or 128 plus the killing signal.

`acquire` exits 125 and never runs the command when no daemon reads its first request, when the
daemon cannot measure the room or refuses the grant, or when the grant still waits after
`--timeout`. It waits for a daemon that [stopped](home.md#socket-spool-and-lock) to restart, within
`--timeout`. A grant above the runner's share of the machine can never fit, so the daemon refuses
it at once, as `9.0 GB never fits: this runner's agents may take 7.2 GB`. `acquire` and `lease`
look a program name without `/` up on `PATH` before they ask. A missing one exits 127 at once and
takes no place in the queue, as `moon is not on PATH (/usr/bin:/bin); the command did not run`. A
command that cannot start exits 127, or 126 when it is not executable.

### Who owns a grant

A grant belongs to whoever acquired it. The daemon reads the sender of each gate line from its
process, as it does for a run's comment:

- A grant acquired inside a run belongs to that run's session, which the daemon reads from the
  run's pane: the process whose parent is the daemon's tmux server (see
  [tools.md](tools.md#who-calls-a-persons-tool)). The daemon asks tmux for its server at most once
  per tick, and reuses the answer only while that process still runs with the same start time.
- A grant acquired outside every run belongs to a person.

The daemon refuses a release, a hand-over or a poll of a grant from any other sender, and leaves
the grant as it was, as `grant 4 belongs to another run`. So a run that writes a raw line with a
guessed id, or from a child that sets another run's `PRIORY_SESSION`, cannot end, take or give up
another run's grant, or a person's. A line for a grant that no longer exists changes nothing, as
before. A process inside a run whose session the daemon cannot read owns no grant, so its
`acquire` fails at once, as `cannot tell which run asks: <reason>`. That covers a process whose
own `PRIORY_SESSION`, or a parent's, differs from its run's pane: its release, hand-over or poll
fails as `grant 4 is not yours: process 4120 sets PRIORY_SESSION to another session than its
run's pane, process 4096`. It also covers a process that sets `PRIORY_SESSION` outside every pane
of the daemon's tmux server, such as an orphan under init, and a process more than 64 levels
below its pane.

A run that starts a process outside both the daemon's tmux server and the agents slice, with no
`PRIORY_SESSION`, reads as a person, so that process can end a person's grant. An agent without a jail can do so, for example
with `systemd-run --user` that `setsid` detaches. A [jail](sandboxes.md) keeps every process under
the run's pane.

Off Linux, the daemon cannot read the sender. There every sender owns every grant, and the session
the command sends names its task.

### Order of the queue

A waiting grant that does not fit holds back every grant behind it, even a smaller one that fits,
so smaller grants do not starve a large build. The daemon relaxes that in three steps:

- **After 5 minutes**, later grants that fit go first, in order, and the head keeps its place for
  the next room. A build it waits for usually ends within 5 minutes.
- **After 15 minutes**, later grants stop going first while the end of the held grants would make
  the head fit, so the room drains towards it. To predict that room, the daemon adds back each held
  grant's GB and the anonymous memory its command's process tree uses, at most those GB, and takes
  off what the grant's task's run would promise again. The prediction only holds grants back: every
  grant still needs the measured room.
- **A grant held for 30 minutes or more** does not count in the prediction: it may be a hung test or
  a dev server's lease. So a head holds back the grants behind it for at most 30 minutes after the
  last grant given before it.

The queue's first task that waits for room, as its [jam](#jams) names it, takes its place among
the grants by start order. Freed memory goes to it before any grant of a task behind it, in a lower
band or later in its band; a person's grant and grants of tasks ahead of it keep their order. Held
grants still end, so the memory the head waits for comes back. A task that holds a grant given in the
last 30 minutes asks for a nested one, as a build that runs a test, so its grants keep the gate's
own order. An older lease, such as a dev server's, gives its task no such pass:

- **Short of memory**, the head holds back a grant of a task behind it that would leave the head
  without its agent's `memory`, with the grant counted in full beside its run's promise. A debate's
  head counts the agent whose turn comes next. After 5 minutes as the head, such a grant goes
  first only when the head would still not fit once the held grants ended, as a grant passes a
  grant. It never passes a head that would fit next.
- **Short of CPU**, the head holds back every grant of a task behind it while some grant given in
  the last 30 minutes is held, since builds make the load. With none, the load is not theirs to
  free, and holding grants back would gain nothing.
- **Short of disk**, the head holds back no grant: grants count only memory.
- **Waiting for the log** to clear its claim, the head holds back no grant, so a log outage does
  not stop the builds.

A grant that stops waiting inside a run, because it timed out, gave up or its `acquire` was
killed, leaves its request time behind for an hour. When the same task acquires the same command
with the same GB within that hour, the new grant takes the oldest such request time, so a retry
keeps its place.

### Holders

The daemon reads the room, each holder's start time and each run's and holder's memory once a
pass, at most once a second, and the gate lines of that pass share them. The grants and runs come
from the state file on each line, so a grant one line gives or ends counts for the next at once.
A grant handed to its command and a run that starts make the daemon read again, so the room and
the memory they take are read together.

The daemon removes a grant whose holder is gone, on each tick and each gate message. The holder is
the `acquire` process while the grant waits, then the command's process. The daemon identifies a
holder by pid and start time in `/proc/<pid>/stat`, so a zombie or reused pid counts as gone. A
killed `acquire` that waits frees its place within a second, and one whose command still runs
keeps its grant until that command ends.

On macOS, which has no `/proc`, the shell waits for a go-ahead file in a folder only its owner can
enter, and the daemon reads a start time from `ps`. When `ps` fails or takes more than 5 seconds,
the daemon keeps the grant and refuses a new grant or hand-over whose process it cannot check.

`priory memory lease` runs a server or stack that stays up, such as a dev server, with N GB
reserved for as long as it runs. It takes the same flags, waits in the same queue and exits with
the same codes as `acquire`. The `lease` process keeps the grant for the command's whole life, so
killing it, even with `SIGKILL`, frees its memory within a second. The command runs with no input,
in the process group of a small guard. Once the lease process ends, the guard sends that group
`SIGTERM`, then `SIGKILL` 5 seconds later, so a command that exits leaves no process behind.

### Giving up

Off by default, since Priory cannot know that a repository's CI runs the command. With
[`[memory] give_up_after`](../reference/factory.md#memory), an `acquire` without `--timeout` that
still waits at that limit exits 75, never runs its command, and prints one line the agent can act
on:

```text
priory memory: waited 10m for 8 GB behind 2 grants; the command did not run: let CI run it
```

- The count is the held grants and the waiting ones requested earlier, or `with no grant ahead`.
- The daemon decides on each poll, so a reloaded limit applies to commands that already wait. A
  grant that fits in the poll at the limit is held.
- The daemon ends the grant as it gives up, so it cannot be granted later. After a lost reply, the
  next poll gives up again, as `waited 10m` without the GB and the count.
- The limit counts the command's own wait, not its request time. `--timeout` wins over it, and
  `lease` has none: CI cannot replace a server.
- When a limit is set as a run starts, its MCP server's instructions tell the agent to push what it
  committed and send its result, without asking a person, when `acquire` exits 75 and prints
  `the command did not run`. An investigator, which never pushes, is not told.
- `priory gate` does not record a gate that failed because of a give-up (see
  [tools.md](tools.md#proofs)).
- A limit below 15 minutes ends a wait before later grants stop going first.

### What a person sees

`priory memory` prints each grant in request order: id, task, state (`held` or `waiting`), GB,
command, age, pid and flag. A held grant's age counts from its grant, a waiting one's from its
request. The flag is `long` on a grant held past an hour, leases included, while another waits.
`priory desk` shows each waiting grant as a `memory` row that names the longest held grant, and each
`long` grant as a row of its own (see [desk.md](desk.md)). The hour is fixed, since Priory keeps no
usual time of a command, and nothing stops a flagged grant.

### Known limits of the gate

- A held grant counts in full until its command takes it over. After that it counts the part its
  command's process tree does not use yet. A command that asks for more than its peak still holds
  the rest of that room for its whole life.
- The prediction misses shared memory, memory above the grant's GB and a process that left the
  tree, so smaller grants can still overtake a large head. Shared pages count once per process, so
  it can also hold grants back for a head that will not fit. It finds descendants only with the
  kernel's `CONFIG_PROC_CHILDREN`.
- A jailed run's `acquire` sends its pid inside the jail, which the daemon looks up on the host.
- A grant held across the upgrade that adds owners, or acquired by an older release, reads as a
  person's. Its run cannot poll or release it, so it ends when its holder ends.
- Only the queue's head waits among the grants: a later task that waits for room has no place
  among them. A run that fits starts even while a grant waits, and can take its room. Two runs'
  grants can each wait for the other run's promise until the timeout.
- The head's 5 minutes count from when the daemon first saw it become the head of the open jam,
  which it keeps while heads take turns. A daemon that starts counts them from the jam's start.
- The daemon's reads are at most a second old, so a grant given in a pass may count memory a run
  freed in that second as still used.
- The command's process holds the grant, not the processes it leaves behind: a daemonized child of
  a build runs on without a grant.
- A grant given in the last poll before `--timeout` still runs its command, and `--timeout` does
  not bound the hand-over.
- A command that waits while no daemon listens gives up at its first poll after the daemon is back.
- A leased command runs outside the terminal's foreground group. Ctrl-C reaches the lease, whose
  guard then sends the command `SIGTERM`, not `SIGINT`.

## Agents slice

On a host with a systemd user manager, each run gets its own scope inside one user slice,
`priory-agents.slice`. The run's tmux pane runs `systemd-run --user --scope --quiet --collect
--expand-environment=no --slice=priory-agents.slice -- <agent>`. A scope execs the agent in place,
so the pane's process is still the agent, and its children, such as builds and tests, stay in its
scope. `--expand-environment=no` keeps `${NAME}` in the agent's body, prompt and settings as
written. systemd 254 added the option, and older releases expand nothing, so the daemon omits it
there.

Each command the daemon starts in a task's folder, such as a recipe or a step's `record`
command, gets its own scope in the agents slice through the same `systemd-run` command. When the
command's environment lacks `XDG_RUNTIME_DIR` or `DBUS_SESSION_BUS_ADDRESS`, `systemd-run` gets the
daemon's to reach the user manager, and `env -u` drops them again before the command starts. See
[Who calls a person's tool](tools.md#who-calls-a-persons-tool) for why.

The tmux server gets a scope of its own, in the top-level slice `priory.slice`. tmux forks the
server from the first `tmux new-session`, so without it the server would stay in the daemon's
cgroup, and stopping the daemon's unit would end every run's pane. The daemon runs each `tmux
new-session` through the same `systemd-run` command with `--slice=priory.slice`. When a server is
already running, the client exits at once and its scope ends with it. The server stays outside the
agents slice, so the agents' CPU quota never slows the daemon's tmux calls. A `PRIORY_SLICE` with
no dash, such as `scratch.slice`, has no parent slice, so the server's scope gets no `--slice` and
lands in the user manager's default slice, `app.slice` on systemd 259.

When the daemon starts, it caps the slice from the runner's `agents` share (see
[runners.md](../reference/runners.md)) with `systemctl --user set-property --runtime`. A dash in a
slice name means nesting, so `CPUWeight=20` goes on `priory.slice`, beside the user's `app.slice`
(weight 100): agents yield the CPU to the user's apps when both want it. `CPUQuota`, the CPU share
times the CPUs, caps the agents together even on an idle machine. The daemon counts the online CPUs
in `/proc/stat`, so a quota or affinity on the daemon itself never lowers it. Past `MemoryHigh`, a
share of `MemTotal`, the kernel reclaims the agents' memory and throttles them. Priory sets no hard
limit such as `MemoryMax`, so a machine-wide out-of-memory kill can still end an agent.

`--runtime` keeps the limits under `$XDG_RUNTIME_DIR/systemd/user.control/`: they need no
`daemon-reload` and vanish at reboot, so each daemon start writes the current share again. Priory
touches no unit but its two slices; `systemctl --user revert priory.slice priory-agents.slice`
removes the limits. When the calls fail, the daemon logs `priory daemon: no systemd user manager, so
runs start outside priory-agents.slice and only the room check caps them: <error>`. The
[room check](room.md) is then the only cap, as on macOS and in the cloud.

### What each run used

At every tick, while it checks the room, the daemon reads each live run's scope and keeps its last
values and its highest memory: CPU time from `cpu.stat`, peak memory from `memory.peak` (or the
highest `anon + shmem` in `memory.stat` on a kernel without it), and IO from `io.stat`, summed over
devices. `memory.peak` also counts the file cache, so it reads higher than what the room check
counts. A user manager delegates only `cpu`, `memory` and `pids` by default, so IO stays `null`
until `Delegate=io` is added to `user@.service`. The daemon writes the values to the state file
every 15 seconds and when the run ends. The last values stay once the run ends. `--collect`
removes the scope only once its last process exits, so a dev server or a build the agent left in
the background keeps it.

When a run ends, a background thread sums the bytes of the task's worktree as `du -sb` does, on the
worktree's filesystem. It follows no link and enters no mount, such as a recipe's bind mount. An
entry the next run removes during the walk counts as absent, and a file with several hard links
counts once per link. A walk past 60 seconds, or one whose worktree is gone, stores no disk. A value
the daemon could not read, as for a run with no scope, is `null`. `priory runs --json` and `priory
task TASK --json` show the values (see [cli.md](../reference/cli.md)), and the
[metrics](../reference/metrics.md#runs) export one histogram value per ended run.

### Ending what a run left

The daemon records each run's scope at its first read, as the scope its pane's process is in, with
the boot, the daemon's home and the inode of the scope's cgroup folder. Once the task has ended,
`done`, `failed` or `dropped`, a process still in the scope of one of its runs is a leftover, such
as a `storybook dev` or an `esbuild` the agent started. A task that is asleep, ready, queued or held
keeps its processes, so a dev server that an ask points a person at stays up, and a script that
runs one `priory memory acquire` after another is not ended between its grants.

The daemon waits 5 seconds after it first sees the ended run, so an agent that is closing exits by
itself. Then it logs `run <id> of task <id> ended and left <name> <pid>, ... in <scope>: ending
them`, and sends `SIGTERM` to every process of the scope with `systemctl --user kill`. Once that
call succeeded, it sends `SIGKILL` 5 seconds later to what remains, and again every 30 seconds
while a process stays. A call that failed or timed out sent nothing: the daemon logs it and sends
the same signal again 30 seconds later. It forgets the scope once it is empty or gone.

The calls run on threads, at most 2 at once and one per scope, so a hung systemd user manager never
holds the daemon's tick.

It signals only a scope it recorded for one of its own runs, never a process found by its name or
its folder, so a person's process, another task's and another daemon's run in the same slice stay.
A scope recorded under another boot or another home, as a daemon on a copied state file finds, or
whose cgroup folder is a new one with the same name, is forgotten unsignalled. It also leaves the
scope alone while:

- the task holds a [memory grant](#memory-gate), waiting or held, since a grant's command runs in
  the scope of the run that acquired it and may outlive that run;
- a live run or a [kept run](sessions.md#kept-runs) has the same pane or the same scope, as a run
  carried into the next step does.

A process that moved itself out of the scope, as Chromium does into a scope of its own in
`app.slice`, is not ended. The sweep names it as `not a run's` (see
[sweep.md](sweep.md#which-reason-wins)). Without a systemd user manager, a run has no scope and
nothing is ended.

### Which daemon sets the limits

One daemon sets a slice's limits. Another starts its runs in the slice and leaves the limits alone,
logs `priory daemon: left the limits of priory-agents.slice alone: <why>` once per reason, and shows
the same on its desk's banner. It leaves them alone when:

- It runs inside the slice itself, as a daemon that an agent starts does.
- The daemon of another home took the slice and still holds that home's `daemon.lock`. The first
  daemon to set the limits writes its home to `$XDG_RUNTIME_DIR/priory/<slice>.owner`.
- `XDG_RUNTIME_DIR` is not set, so no owner can be recorded.
- `XDG_RUNTIME_DIR` is not `/run/user/<uid>`, and `DBUS_SESSION_BUS_ADDRESS` names a bus outside it,
  so `systemctl` would reach the real user manager while the owner file sat elsewhere.

A daemon checks this again at each sweep, and one that was refused sets its limits at the first
sweep that lets it. `PRIORY_SLICE` names another slice, so two daemons on one user manager, such as
a test daemon beside a real one, cap their agents apart.

### Restoring the limits

At each [sweep](sweep.md), the daemon that set the limits reads the slice's `cpu.max` and
`memory.high`. When the CPU quota differs, or the memory limit by more than 1 % of `MemTotal`, it
sets its limits again and logs `another process set priory-agents.slice to CPUQuota=90%
MemoryHigh=90%; the sweep restored its limits`. The desk's banner shows the last restore for 24
hours, kept in `$PRIORY_HOME/slice.json`. A slice in which nothing runs has no cgroup to read, so
the sweep sets its limits again silently. To change the limits, change the `agents` share and
restart the daemon; the sweep reverts a `systemctl set-property`.

A run that shows no `SessionStart` in time in a throttled slice blocks its task with that cause (see
[sessions.md](sessions.md#trusting-the-worktrees-and-the-clone)).

Known limits:

- The sweep runs every 10 minutes by default, so a changed limit can hold that long.
- A daemon that restarts can lose the slice to a refused daemon whose sweep runs in between, until
  that daemon stops.
- A process that an agent starts through a tmux server outside the slice runs in that server's
  cgroup, so a daemon there is refused only by a running owner.
- A user manager that stops after the daemon started fails each new run's `systemd-run`. Its pane
  exits and health blocks the task as an unexpected exit.

## Known limits

The daemon can export these measurements (see [metrics.md](metrics.md#the-room-group)).

- A run without a scope counts twice: its use lowers measured free memory, and its whole promise
  counts again on top. A grant whose tree cannot be read counts twice the same way. Both err
  toward starting fewer runs.
- An agent that grows past its declared `memory` can still crowd the machine. The
  [memory gate](#memory-gate) covers builds an agent wraps in it, and the agents slice slows the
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
