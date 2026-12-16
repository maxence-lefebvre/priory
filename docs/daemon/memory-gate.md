# Memory gate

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
3. The command polls the daemon every 250 ms. A poll that gets no reply, because the daemon is busy,
   restarting or gone, does not end the wait: the daemon keeps a waiting grant for as long as its
   `acquire` process lives, so the grant keeps its id and its place through a restart. An
   `acquire` that asks again after a lost reply gets the grant it already has.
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

## Who owns a grant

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

## Order of the queue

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

A grant that stops waiting inside a run, because it timed out, gave up or its `acquire` was
killed, leaves its request time behind for an hour. When the same task acquires the same command
with the same GB within that hour, the new grant takes the oldest such request time, so a retry
keeps its place.

## Holders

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

## Giving up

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
  committed and wait for CI, without asking a person, when `acquire` exits 75 and prints
  `the command did not run`. An investigator, which never pushes, is not told.
- `priory gate` does not record a gate that failed because of a give-up (see
  [tools.md](tools.md#proofs)).
- A limit below 15 minutes ends a wait before later grants stop going first.

## What a person sees

`priory memory` prints each grant in request order: id, task, state (`held` or `waiting`), GB,
command, age, pid and flag. A held grant's age counts from its grant, a waiting one's from its
request. The flag is `long` on a grant held past an hour, leases included, while another waits.
`priory desk` shows each waiting grant as a `memory` row that names the longest held grant, and each
`long` grant as a row of its own (see [desk.md](desk.md)). The hour is fixed, since Priory keeps no
usual time of a command, and nothing stops a flagged grant.

## Known limits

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
- Grants ignore bands, and runs and grants queue apart: a run that fits starts even while a grant
  waits, and can take its room. Two runs' grants can each wait for the other run's promise until the
  timeout.
- The command's process holds the grant, not the processes it leaves behind: a daemonized child of
  a build runs on without a grant.
- A grant given in the last poll before `--timeout` still runs its command, and `--timeout` does
  not bound the hand-over.
- A command that waits while no daemon listens gives up at its first poll after the daemon is back.
- A leased command runs outside the terminal's foreground group. Ctrl-C reaches the lease, whose
  guard then sends the command `SIGTERM`, not `SIGINT`.
