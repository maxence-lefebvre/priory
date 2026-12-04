# Priory home

Priory home is the folder where Priory keeps its clones and worktrees. The daemon's socket is
named by it but lives elsewhere (see [Socket, spool and lock](#socket-spool-and-lock)).
`PRIORY_HOME` names it. When `PRIORY_HOME` is unset or empty, Priory uses
`$XDG_STATE_HOME/priory-oss`, else `~/.local/state/priory-oss`.

The state database is not in Priory home. `PRIORY_DB` names it (see [README.md](README.md)).

## What it holds

For a factory that works in `owner/name`, Priory home looks like this:

```
$PRIORY_HOME/
  daemon.lock                  one daemon per home
  signals.spool                signals sent while no daemon listened
  spools/<session>/            a jailed run's own spool (see sandboxes.md)
  news/<session>/news          news waits for the run's hook, removed with the run (see routing.md)
  repos/owner/name/            Priory's clone of owner/name, with no checkout
  partial/owner/name/          a clone in progress, renamed into repos/ once complete
  worktrees/owner/name/3/      the worktree of task 3, on branch priory/3
  checkouts/<session>/         a detached checkout of a live run, removed once the run ends
  prompts/                     Codex first prompts (see codex.md)
  handlers/                    where stall handler calls run (see health.md)
  summaries/                   where summarizer calls run (see search.md)
  models/                      the embedding model's files (see search.md)
  push/                        the Web Push key pair and the requests in flight (see serve.md)
  moved.json                   the last removal that left files elsewhere (see sweep.md)
  slice.json                   the agents slice's last restore or refusal (see agents-slice.md)
  tick.json                    the last loop tick over 10 seconds (see Long ticks)
  fetches/owner/name.json      the failing fetch of owner/name's clone (see sweep.md)
```

### Clones

`repos/<owner>/<name>` is a clone of `https://github.com/<owner>/<name>.git`, made with no checkout.
Priory clones each repository once and adds one worktree per task from it.

To clone from somewhere else, such as an SSH remote or a local mirror, use git's own
`url.<base>.insteadOf` setting. For example:

```sh
git config --global url."git@github.com:".insteadOf "https://github.com/"
```

### Worktrees

`worktrees/<owner>/<name>/<task id>` is the task's worktree. It is on the branch
`priory/<task id>`, made from the remote's default branch. The task's `worktree` field names the
folder only when Priory created it. With several runners, each numbers its own tasks, so the folder
and branch take the runner's name first: `<runner>-<task id>` on `priory/<runner>-<task id>`. A task
that had a branch before keeps it.

A start reuses a worktree only when it belongs to Priory's clone. A folder that is not a worktree of
that clone blocks the task.

An agent can leave the worktree off its branch: on a detached HEAD after `git checkout
origin/<branch>`, or on a branch it made. The next start then puts the worktree back on the task's
branch when no work can be lost, and blocks when some could:

- An operation in progress (a rebase, merge, cherry-pick, revert or bisect) blocks the task. So
  does a `sequencer` folder a sequence of picks or reverts left behind. The reason names the
  operation and the commands that finish it or drop it.
- Uncommitted changes, staged, unstaged or untracked, block the task. Ignored files do not count.
  The reason counts the files and gives the commands that keep them on a branch or drop them.
- Otherwise Priory switches the worktree back to its branch. Before that, it looks for commits on
  the old HEAD that are neither on the task's branch nor on a remote-tracking branch, and not on one
  as a rebased copy either. Priory compares patches with `git patch-id --verbatim`, so a commit that
  the agent rebased and pushed counts as pushed, while one amended after its push, even only in
  whitespace, does not. It compares only remote commits made since the oldest such commit was
  written, at most 2,000 of them. Past that, every such commit counts as not pushed. A merge commit
  always counts as not pushed.
- When the HEAD was detached and holds such commits, Priory first keeps them on a new branch,
  `priory/<task id>-kept-<short sha>`. When the HEAD was on a branch, that branch keeps them, and
  Priory makes no new one.

Each switch writes a `factory.worktree.recovered` record to the trace. It names the old HEAD, the
branch it was on, the branch it went back to, any kept branch and how many commits were kept (see
[trace-schema.md](../trace-schema.md#factoryworktreerecovered)). After a person cleans up a blocked
worktree, `priory resume <task>` lets the next start put it back.

The folder can be gone while the branch remains. That happens to a revived task whose worktree the
sweep removed, and to a retired task. The next start then adds the worktree back on that branch. A
code step does the same before its action runs. Before it adds the worktree back, Priory runs
`git worktree prune`, because git refuses to re-add a folder that a person deleted while the clone
still lists it.

### Socket, spool and lock

Hooks report to the daemon's socket (see [signals.md](signals.md)). The MCP tools and commands such
as `priory answer` use it too.

The socket is not in Priory home. A Unix socket path of more than 108 bytes cannot be bound, and
`PRIORY_HOME` can be as long as a worktree path. So the socket is at a short path that every client
derives from `PRIORY_HOME` the same way:

- `$XDG_RUNTIME_DIR/priory/<hash>.sock` when `XDG_RUNTIME_DIR` is set and not empty, and that path
  is under 108 bytes.
- `/tmp/priory-<uid>/<hash>.sock` otherwise.

`<hash>` is 16 hex digits of the FNV-1a hash of the canonical path of `PRIORY_HOME`, so two homes
never share a socket. The daemon makes the folder with mode `0700`. When the folder exists and is
yours but its mode lets anyone else in, the daemon sets it to `0700`. It refuses to start when
another user owns the folder or it is not a folder. The error names the folder and, for the `/tmp`
fallback, says why the fallback was used. Remove the folder, or set `XDG_RUNTIME_DIR` to a short
folder of your own. A socket left by a dead daemon is
replaced at the next start. The daemon binds the socket as `<hash>.new` and renames it to
`<hash>.sock` once it listens, so a client that finds `<hash>.sock` is never refused by a starting
daemon.

The daemon passes its `XDG_RUNTIME_DIR` to the agents' panes and MCP servers, so a tmux server
started elsewhere does not change it. A command you run yourself must see the same `PRIORY_HOME` and
`XDG_RUNTIME_DIR` as the daemon, or it looks at another socket and reports
`no priory daemon listens on <path>`. The path is in that error. The daemon reads one connection at a time, and drops one that sends no
full line within 2 seconds, so a silent client cannot stop the others.

On `SIGTERM` the daemon finishes the step of its tick in progress, then takes no more connections,
answers those it has within 20 seconds, and ends by that signal. It checks for the stop between the
phases of a tick, and between the live runs it tends, and starts no run after it. A step can take as
long as its command's timeout, such as a tmux call that hangs, so the stop takes that plus 20 seconds.
systemd kills the daemon after `TimeoutStopSec`, 90 seconds by default: raise it when a factory's
command timeout is longer than about 60 seconds. The daemon does not cut a command short at a stop,
since it reads a tmux call that timed out as a run that ended. A second `SIGTERM` ends the daemon at
once.

The stop writes `<socket>.stopping` beside the socket, and the next daemon removes it. While that file
is under 50 seconds old, a command that writes and `priory memory` wait up to 30 seconds for the next
daemon, with a line on stderr. `priory memory acquire --timeout` caps that wait. Without it, as after a
crash, with no daemon or with another `PRIORY_HOME`, they fail at once. An MCP server waits up to 30
seconds for any socket that refuses it, as after a crash that systemd restarts. `priory attach`, a web
server's write and the tool guard do not wait.

A runner that has not read the whole log yet applies no line of the socket, so its stop applies none
either. It answers each one that the daemon stopped before applying it. The command then sends it to
the next daemon, and a hook spools it.

Each client sends its line as `{"call": ID, "line": LINE}`, with a new UUID for each call. The
daemon notes the id before it applies the line, and stores the reply. A hook's signal notes its id
in the same transaction as the signal. A daemon killed before that transaction commits notes
neither, so the next daemon applies the spooled signal. A client whose
reply was lost, by a reset or a stop, sends the line again with the same id within its 30 seconds,
and gets the stored reply instead of a second apply. When the daemon stopped between the two, it
answers that it may have applied the call. A daemon of 1.3.8 or before refuses the envelope as an
unreadable line, and the client then sends the plain line once, unless an earlier send was lost.

`signals.spool` holds the signals sent while no daemon listened or no reply came, each with its
call id. The next daemon applies them first, and each once. A hook can spool a signal that the
running daemon already applied, and a spool can wait days for the next start. So a start forgets
an id only after it replayed the spools, and only when the id is over an hour older than that
start. A client stops sending a line again after 30 seconds, and a hook writes its spool within a
minute, so no line can carry the id any more. A running daemon also forgets, once a minute, each id
over an hour old that no spool holds, so the ids of a daemon that runs for days do not pile up.

`daemon.lock` allows one daemon per home. A second daemon waits up to 5 seconds for the lock, then
refuses to start.

### Push keys

The daemon, and a view-only daemon too, makes `push/`, readable by its owner only, with the VAPID key pair that signs Web Push
notifications. `vapid.key` holds the private key, mode `0600`, written once and whole; `vapid.pub`
holds the public key that `GET /api/push/key` serves, written again from it on every start. Delete both files
to make a new pair: every browser then has to turn notifications on again. The private key never
leaves the file: it is not logged, printed or sent. While a notification goes out, `push/` also
holds its request's header and body files, which the daemon removes once `curl` ends.

## Command timeout

Every `git`, `gh` and `tmux` command that Priory runs gets its own process group. After 5 minutes,
Priory sends KILL to that whole group. Killing the group, not only the command, matters because a
helper that ignores TERM could keep the command's output open.

The daemon has one thread, so a hung fetch would stop every hook, tool call and answer. The timeout
prevents that. A timed-out command fails like any other, with `timed out after <n>s`.

`command_timeout` in `factory.toml` changes the limit. Raise it for a first clone of a large
repository:

```toml
name = "example"
command_timeout = "20m"
```

Some commands on the daemon's one thread wait 30 seconds at most, or `command_timeout` when that is
shorter: the fetch and `ls-remote` before a new worktree, `systemctl`, and the check whether a commit
is another's ancestor. `git clone`, `git worktree add`, `git push` and `gh` keep `command_timeout`,
since one cut short can leave its work half done. The sweep's git runs on threads, with the limits in
[sweep.md](sweep.md#off-the-tick).

A task whose fetch times out stays `queued` or `ready` with `waits to fetch <owner>/<name>: timed out
after 30s`. The daemon fetches again after 1 minute, then waits twice as long after each timeout, up
to 10 minutes.

## Long ticks

When one tick of the daemon's loop takes over 10 seconds, the log says what it runs, such as `a tick
runs for over 10s: sweep, git fetch`, and when it ends, what took longest: `a tick took 42s: sweep for
40s, git fetch for 30s`. The line names the program and its subcommand, never an argument. The desk
shows the last one for 24 hours, also while the tick holds the loop (see
[desk.md](desk.md#intake-banner)).

The passes of the loop that [hold work until the log is read to its end](README.md) count as one
tick, so a long hold is reported even when each pass is short.
