# Priory home

Priory home is the folder where Priory keeps its clones and worktrees. `PRIORY_HOME` names it. When
it is unset or empty, Priory uses `$XDG_STATE_HOME/priory-oss`, else `~/.local/state/priory-oss`.
The state database is elsewhere, named by `PRIORY_DB` (see [State](overview.md#state)), and so is the
daemon's socket (see [Socket, spool and lock](#socket-spool-and-lock)).

## What it holds

For a factory that works in `owner/name`:

```
$PRIORY_HOME/
  daemon.lock                  one daemon per home
  signals.spool                signals sent while no daemon listened
  spools/<session>/            a jailed run's own spool (see sandboxes.md)
  news/<session>/news          news waits for the run's hook, removed with the run (see routing.md)
  repos/owner/name/            Priory's clone of owner/name, with no checkout
  partial/owner/name/          a clone in progress, renamed into repos/ once complete
  diffs/owner/name.git/        the commits of task diffs, fetched from GitHub (see reference/serve.md#diff)
  worktrees/owner/name/3/      the worktree of task 3, on branch priory/3
  checkouts/<session>/         a detached checkout of a live run, removed once the run ends
  prompts/                     Codex first prompts (see codex.md)
  handlers/                    where stall handler calls run (see health.md)
  summaries/                   where summarizer calls run (see search.md)
  guides/<id>/                 the empty folder a review guide's run works in (see guides.md)
  models/                      the embedding model's files (see search.md)
  push/                        the Web Push key pair and the requests in flight (see serve.md)
  usage/<account>.json         the latest plan usage reading of runs and probes (see spend.md)
  moved.json                   the last removal that left files elsewhere (see sweep.md)
  slice.json                   the agents slice's last restore or refusal (see room.md#agents-slice)
  tick.json                    the last loop tick over 10 seconds (see Long ticks)
  unit.json                    why a stop of the daemon's unit would end live runs (see desk.md)
  fetches/owner/name.json      the failing fetch of owner/name's clone (see sweep.md)
```

Priory clones `https://github.com/<owner>/<name>.git` once and adds one worktree per task from it.
To clone from an SSH remote or a mirror, set git's own `url.<base>.insteadOf`.

### Worktrees

`worktrees/<owner>/<name>/<task id>` is the task's worktree, on the branch `priory/<task id>` made
from the remote's default branch. With several runners, each numbers its own tasks, so the folder
and branch take the runner's name first: `<runner>-<task id>` on `priory/<runner>-<task id>`. A
start reuses a worktree only when it belongs to Priory's clone. Any other folder there blocks the
task.

An agent can leave the worktree off its branch: on a detached HEAD after `git checkout
origin/<branch>`, or on a branch it made. The next start puts the worktree back on the task's branch
when no work can be lost, and blocks when some could:

- An operation in progress (a rebase, merge, cherry-pick, revert, bisect or leftover `sequencer`
  folder), or uncommitted changes other than ignored files, block the task. The reason gives the
  commands that finish, keep or drop them.
- Otherwise Priory switches back. It first looks for commits on the old HEAD that are on neither
  the task's branch nor a remote-tracking branch, as is or rebased. It compares patches with `git
  patch-id --verbatim`, so a rebased and pushed commit counts as pushed, while one amended after
  its push, even in whitespace, does not. It compares at most 2,000 remote commits made since the
  oldest such commit; past that, and for a merge commit, a commit counts as not pushed.
- A detached HEAD's unpushed commits go first to a new branch, `<branch>-kept-<short sha>`. When the
  HEAD was on a branch, that branch keeps them.

Each switch writes a [`factory.worktree.recovered`](../trace-schema.md#factoryworktreerecovered)
record. After a person cleans up a blocked worktree, `priory resume <task>` lets the next start put
it back.

When the folder is gone but the branch remains, as for a revived task whose worktree the sweep
removed or a retired task, the next start or code step adds the worktree back on that branch. It
runs `git worktree prune` first, because git refuses to re-add a folder a person deleted while the
clone still lists it.

### Socket, spool and lock

Hooks report to the daemon's socket (see [signals.md](signals.md)), and the MCP tools and commands
such as `priory answer` use it too. A Unix socket path over 108 bytes cannot be bound, and
`PRIORY_HOME` can be as long as a worktree path, so every client derives a short path from it:
`$XDG_RUNTIME_DIR/priory/<hash>.sock` when `XDG_RUNTIME_DIR` is set and that path is under 108
bytes, else `/tmp/priory-<uid>/<hash>.sock`. `<hash>` is 16 hex digits of the FNV-1a hash of the
canonical `PRIORY_HOME`, so two homes never share a socket.

The daemon makes the folder with mode `0700`, and refuses to start when another user owns it. The
daemon binds `<hash>.new` and renames it to
`<hash>.sock` once it listens, so a client never finds a socket that refuses it, and a dead daemon's
socket is replaced. The daemon passes its `XDG_RUNTIME_DIR` to the agents' panes and MCP servers. A
command you run yourself must see the same `PRIORY_HOME` and `XDG_RUNTIME_DIR`, or it reports `no
priory daemon listens on <path>`. The daemon reads one connection at a time and drops one that sends
no full line within 2 seconds, so a silent client cannot stop the others. It also drops a
connection whose line passes 1 MiB, newline included, without a reply, so a client cannot fill its
memory.

On `SIGTERM` the daemon finishes the step of its tick in progress, takes no more connections,
answers those it has within 20 seconds, and starts no run after it. A stop during the start's
checks of live panes ends the check in progress and leaves the rest to the next start. A step can take as long as its
command's timeout. The stop then waits up to 10 seconds for the adds that run, up to 32 seconds
for the [reviews](reviews.md#to-github) it posts to GitHub, and up to 20 seconds for the
connections. So a stop takes at worst the step in progress plus 62 seconds. systemd kills the
daemon after `TimeoutStopSec`, 90 seconds by default: raise it once a step may take over about
28 seconds.
The daemon does not cut a command short, since it reads a tmux call that timed out as a run that
ended. A second `SIGTERM` ends it at once.

The stop writes `<hash>.stopping` beside the socket. While that file is under 50 seconds old, a
command that writes and `priory memory` wait up to 30 seconds for the next daemon; with no such file
they fail at once. An MCP server waits up to 30 seconds for any socket that refuses it. A runner
that has not read the whole log yet applies no line of the socket: it answers each line unapplied,
and the command sends it to the next daemon, or a hook spools it.

Another connection can hold the state's write lock past the 5-second busy timeout. Each write
transaction takes that lock when it begins, so only a long writer, such as a stuck command or a
migration, causes this. A listing only reads, so it never holds that lock. A pass with nothing to
do reads before each write, so it takes no lock either. A debug build with `PRIORY_PROBE_WRITES`
set logs each write of the loop with its phase and function, and a test fails on any write in idle
passes. When the lock meets a
step of the loop that keeps no work in memory, such as a person's answer or the runner's tick, the
log says `database is locked: another process held the state file past the busy timeout` once, and
the next pass tries again 1 second after that pass began, even with events left in the log, and
applies no line before it. A line of the socket that met it goes back to the front of the queue,
so it applies once the lock is free, and the log then says `the state file is free again`. An add
or request line goes back too when the lock meets its call id. A line whose call id the daemon
noted before the lock met it gets the stored-id reply below instead. A line that applied, but whose
reply the lock kept out of the state, still gets its reply, and a run it ended is still killed. Any
other step that meets the lock, and a lock that lasts 2 minutes, end the daemon with `database is
locked`. The next start replays the spooled hook signals and ends the scripts the old daemon left
running, so run the daemon under a service manager that restarts it, as the units in
[running-as-services.md](../running-as-services.md) do.

Each client sends `{"call": ID, "line": LINE}`, with a new UUID per call. The daemon notes the id
before it applies the line and stores the reply; a hook's signal notes its id in the same
transaction as the signal. A client whose reply was lost sends the line again with the same id
within its 30 seconds and gets the stored reply instead of a second apply. When the daemon stopped
between the two, it answers that it may have applied the call.

`signals.spool` holds the signals sent while no daemon listened or no reply came, each with its call
id. The next daemon applies them first, each once. A start forgets an id only after it replayed the
spools, and only when the id is over an hour older than that start: a client stops resending after
30 seconds and a hook writes its spool within a minute. A running daemon also forgets, once a
minute, each id over an hour old that no spool holds, so a daemon that runs for days keeps few ids.

`daemon.lock` allows one daemon per home: a second waits up to 5 seconds for it, then refuses.
Each daemon, view-only too, records its factory folder and its home in the state file once it
holds the lock. A `priory daemon --once` reads that record. While a daemon holds the lock of the
recorded home, `--once` leaves that daemon's factory settings alone, and refuses a factory folder
other than the recorded one. A state file with no record yet uses the lock of the shell's own
`PRIORY_HOME`.

### Push keys

Every daemon, view-only too, keeps the VAPID key pair that signs Web Push notifications in `push/`,
readable by its owner only. `vapid.key` holds the private key, mode `0600`, which is never logged,
printed or sent. `vapid.pub` holds the public key that `GET /api/push/key` serves. Delete both to
make a new pair; every browser then has to turn notifications on again.

## Command timeout

Every `git`, `gh` and `tmux` command gets its own process group, and after
[`command_timeout`](../reference/factory.md#top-level-keys) Priory kills the whole group, since a
helper that ignores TERM could keep the command's output open. The daemon has one thread, so a hung
fetch would otherwise stop every hook, tool call and answer. A timed-out command fails with `timed
out after <n>s`. Raise the limit for a first clone of a large repository.

Some commands on the daemon's thread wait at most 30 seconds, or `command_timeout` when shorter: the
fetch and `ls-remote` before a new worktree, `systemctl`, and the ancestor check of a commit. `git
clone`, `git worktree add`, `git push` and `gh` keep `command_timeout`, since one cut short can
leave its work half done. The sweep's git runs on threads (see [sweep.md](sweep.md#off-the-tick)).

Before a new worktree, the daemon fetches only the default branch that `origin/HEAD` names, or the
one GitHub named when the start reads the trunk's head there. It asks origin for its default branch
only when `origin/HEAD` names no branch, or when that fetch fails, as after a rename. When asking
fails too, the task's reason names both errors. A start that does not read GitHub trusts the
clone's `origin/HEAD` until the next sweep runs `git remote set-head origin --auto`. The sweep
fetches every branch and refreshes `origin/HEAD` (see [sweep.md](sweep.md)).

A task whose fetch times out waits with `waits to fetch <owner>/<name>: timed out after 30s`. The
daemon fetches again after 1 minute, doubling the wait after each timeout up to 10 minutes.

## Long ticks

When one tick of the daemon's loop takes over 10 seconds, the log says what it runs, such as `a tick
runs for over 10s: sweep, git fetch`, and when it ends, what took longest: `a tick took 13s:
messages for 13s (watches 7.2s, drain 0.9s for 100 messages, SELECT inbox 0.4s), tmux
list-panes for 0s; waited 0.0s for the write lock, 8.6s in COMMIT for 120 pages, 0.1s in a
checkpoint, 1.5s in the log`.

- The parenthesis names the three slowest parts of the longest phase that took 0.1 s or more: a
  call such as `watches` or `flush`, the drain with the messages it handled, or a statement that
  took 100 ms or more. A statement is named by its verb and first table, never by a value. A part
  can hold another, so the drain's time holds its `triage` and its statements.
- The command is the slowest the tick ran, named by its program and subcommand, never an argument.
- The times after the semicolon are the loop's waits for another connection's lock, its COMMITs,
  its checkpoints, and its calls to the log. The pages are what the WAL grew by over those commits, which can count another
  process's commits too. The COMMIT time leaves out a write outside a transaction.

SQLite copies the WAL into the state file once it holds 1,000 pages, in a checkpoint right after
the commit that crossed it, on the loop's thread. That checkpoint is not part of the COMMIT time:
the line gives it apart, as `0.1s in a checkpoint`, when one ran in the tick. The pages tell a
commit that wrote much from a sync that waited on a busy disk.

A long pass that a lock ends logs the same line. The desk shows the last one for 24 hours (see
[desk.md](desk.md#intake-banner)). The passes of the loop that [hold work until the log is read
to its end](overview.md) count as one tick.
