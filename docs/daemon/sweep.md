# Sweep

The daemon removes worktrees of ended tasks. It sweeps when it starts, when a stall short of disk
starts, and every `[sweep] every` after ([factory.md](../reference/factory.md#sweep)). A sweep
fetches `origin` into each clone with a worktree, refreshes `origin/HEAD`, then checks each folder
`worktrees/<owner>/<name>/<id>`, or `<runner>-<id>` with several runners. A clone whose fetch
failed keeps its worktrees (see [A clone that fails to fetch](#a-clone-that-fails-to-fetch)). A
thread does the work, so a sweep takes several ticks (see [Off the tick](#off-the-tick)), and a new
sweep starts only once the last one, and the retirement after it, ended.

It removes a folder and its branch `priory/<id>` only when all checks hold:

- Task `<id>` is `done`, `failed` or `dropped`, and its recorded `worktree` is this folder.
- It is a worktree of Priory's clone `repos/<owner>/<name>`. It may be on branch `priory/<id>`,
  on another branch, or on a detached `HEAD` (see [Off its branch](#off-its-branch)).
- Nothing is uncommitted or untracked, whatever `status.showUntrackedFiles` says.
- No process has its working directory inside it, read from `/proc`. Priory's own git commands do
  not count: each carries `PRIORY_GIT=<pid>`, and a process counts as Priory's only when that pid
  runs Priory's program, is its ancestor, and each child on the way carries the same value. On
  macOS, `lsof` lists the working directories but no environment, so Priory's own git counts too,
  and a worktree stays when `lsof` fails, takes more than 5 seconds or escapes its path.
- Its task has no live run and no [memory grant](room.md#memory-gate), waiting or held.
- No mount is at or under it, and it holds no repository of its own (see
  [What a removal never takes](#what-a-removal-never-takes)).
- The branch tip is in `origin/HEAD`, or is the head commit of a merged pull request for the branch
  (a `github.pull_request.closed` event with `merged` true). Otherwise it stays as
  `unpushed commits` when a commit is on no remote branch, else as `not merged`.

The checks run in a fixed order and stop at the first that fails, so the desk shows one reason, even
when several apply (see [Which reason wins](#which-reason-wins)).

A `done` task whose branch did not merge loses only its worktree when every commit of the branch is
on a remote branch. A task that works on a person's pull request pushes to that person's branch, so
its own branch never merges. A commit also counts as pushed when a remote branch holds a commit
with the same patch (`git patch-id --verbatim`), as a rebase leaves. When more than 2000 remote
commits could match, or their patches take more than 64 MB, the sweep compares none and keeps the
worktree. Each answer is kept until `HEAD` or a remote ref changes, and a sweep runs at most 2 new
comparisons, oldest first; the others stay as `its patch check waits for the next sweep`. A merge
or empty commit has no patch, so it counts only when it is on a remote branch itself.

The sweep keeps `priory/<id>`, since it fetches without `--prune`. A review round that reopens the
task adds the worktree back from that branch at the same path and runs the repository's `resume`
recipe, not `setup` (see [runs.md](runs.md#recipes)). Ignored files, such as `target/`, and the
reflog of `HEAD` are gone, so the first build after a reopen relies on a compiler cache to stay
cheap. No sweep deletes that branch once the pull request merges, since the sweep walks folders. A
`failed` or `dropped` task keeps its worktree as `not merged`, since a person revives it in place.

When the repository has a [`teardown` recipe](runs.md#recipes), the sweep runs it in the worktree
once all checks hold, and removes the worktree at the sweep after it succeeds. It first looks for
what certainly keeps the worktree: a repository, a submodule or a lock, and then runs no teardown.
What it could not learn, such as a mount, does not hold the teardown back, since the teardown may
remove the cause; the walk after it decides. A failed teardown keeps the worktree as
`teardown failed: <status>. Its output ended with: <lines>`, and no sweep runs it again until the
factory's teardown changes.

The sweep moves the folder aside, deletes its entry in the clone, then runs `git branch -d`, without
force. A squash-merged branch is not in the default branch, so `git branch -d` refuses it: the
worktree goes, the branch stays, and no sweep looks again. A git command that cannot run keeps the
worktree as `cannot check: <error>`.

The thread waits at most 30 seconds for the git commands of one check, or `command_timeout` when
shorter (see [home.md](home.md#command-timeout)). A check or fetch that runs past it leaves the
worktrees and clones after it for the next sweep, which takes what waited longest first.

When a task's folder lost its entry in the clone, as a `git worktree remove` stopped halfway leaves
it, the task's next run moves the folder to `PRIORY_HOME/reclaim/`, deletes it on a thread, and
adds the worktree back from its branch.

`priory desk` lists each kept folder with its reason and size, such as `not merged, 7.4 GiB`. It
runs no git: it reads `sweep/sizes.json`, which each sweep writes once it has judged every worktree
and once it ends. A thread measures the sizes after each periodic sweep.

## Off its branch

A task that works on an existing pull request checks out that pull request's branch, or ends on a
detached `HEAD`. The sweep removes such a worktree when the checks above hold and its `HEAD` is in
`origin/HEAD`, is the head commit of any merged pull request of the repository, or, for a `done`
task, is on a remote branch. Here only a commit on a remote branch itself counts. The patch
comparison above runs only on `priory/<id>`. A `failed` or `dropped` task whose `HEAD` did not merge
keeps its worktree as `not merged`.

Only the worktree goes. The sweep deletes no branch other than `priory/<id>`, and keeps
`priory/<id>` too when the worktree was off it. A review round that reopens the task adds the
worktree back from `priory/<id>`, so its agent checks the pull request's branch out again.

A retirement still keeps a worktree off its branch, as `not on branch priory/<id>`. The
[build-output reclaim](#reclaiming-build-output) takes build output on any branch, since a task that
works on a stack of pull requests sleeps on one of their branches.

## Which reason wins

The sweep checks a worktree in this order, and the first check that fails gives the reason the desk
and the log show. The later checks do not run, so a worktree with an untracked file and unpushed
commits shows `untracked files` until the file goes, then `unpushed commits`.

1. The task: `no task <id>`, then `not recorded as the worktree of task <id>`, then
   `kept while task <id> is <state>`. A worktree of a task that has not ended gets no git check.
2. The thread's turn: `its checks wait for the next sweep` when the thread did not reach the
   worktree, such as after a check that ran past its limit.
3. The clone: `not a worktree of <clone>`. A git command that fails to name the clone gives it too,
   unless it timed out. The sweep checks no branch here (see [Off its branch](#off-its-branch)).
4. The files: `uncommitted changes`, then `untracked files`. A worktree with both shows
   `uncommitted changes`.
5. The processes: `a process runs in it`, with the first one's name and pid and whose it is, such
   as `a process runs in it: node 505656 (run 12 of task 7)`. A process outside any run's scope
   shows `(not a run's)`, and one in a scope of the agents slice that no run of this daemon
   recorded shows `(in <scope>, of no run Priory recorded)`. The daemon ends an ended task's own
   leftovers (see [room.md](room.md#ending-what-a-run-left)), so a reason that names a run lasts
   until they exit, about 10 seconds.
   On macOS the reason names no process.
6. The merge: a branch in `origin/HEAD`, or the head of its merged pull request, passes. Off its
   branch, the head of any merged pull request of the repository passes too. Otherwise
   a `done` task waits with `its patch check waits for the next sweep` when it has no patch answer
   yet, then the worktree stays as `unpushed commits`, else as `not merged`. A task revived and
   dropped since the check gets `its checks wait for the next sweep`.
7. The walk of its files: a mount, a repository or a folder it cannot read (see
   [What a removal never takes](#what-a-removal-never-takes)).
8. The teardown: `teardown runs`, or `teardown failed: <status>...`.
9. On the tick, just before the move: a live run or a memory grant, as
   `task <id> has a live run or a memory grant, or left its state`. Then a teardown still owed
   starts, and the move waits for the next sweep. Then a mount, then `a process runs in it`.

Any other git command that fails or runs past its limit in steps 3 to 6 gives
`cannot check: <error>` in place of the reasons after it. A clone whose fetch failed is still judged
against its last `origin/HEAD`, but none of its worktrees goes (see
[A clone that fails to fetch](#a-clone-that-fails-to-fetch)).

## Off the tick

The daemon's loop starts runs and delivers answers, so a sweep must not hold it:

1. The loop lists the worktrees of ended tasks and starts one thread. The thread fetches, checks
   each worktree, and walks the ignored files of one that may go. A walk has no time limit, so a
   large worktree can go too.
2. Each tick takes one worktree and runs no git, except `mount` and `lsof` on macOS, which share 5
   seconds. It checks that the task's state is the same, with no live run and no memory grant, and
   that no process runs in the folder and no mount is in it. Then it renames the folder to
   `PRIORY_HOME/reclaim/`, or beside it on another filesystem. Only the tick starts runs, so no run
   starts between those checks and the move.
3. A second thread checks the moved folder, where a change by the old path no longer reaches it:
   `HEAD` and the branch are those the first thread judged, nothing is uncommitted or untracked, no
   process runs in it, no mount is in it, and git holds no lock on it and no submodule in it. Its
   git reads the entry in the clone, not the folder's `.git`, which a move breaks when its path is
   relative. Then it deletes the entry, and the branch. When a check fails, the folder moves back,
   and a later tick records why. These checks share 30 seconds, and one that times out keeps only
   its own worktree.
4. The thread looks for mounts and repositories in the moved folder once more. One that holds
   either moves to `PRIORY_HOME/trash/`, and the daemon logs it. Otherwise the thread makes every
   folder writable by its owner, since a test run can seal one under `target/`, and deletes it. The
   next worktree waits for that.

The thread runs no `git worktree remove`, since git would delete what is at the old path by then.
It keeps the entry's folder open during the checks and renames it in `.git/worktrees/`. It deletes
the renamed folder only when that is the folder it checked, unlocked, still naming the worktree, and
the old path is free. Otherwise it puts the entry back. A daemon that stops in between leaves the
renamed entry, which the next start's `git worktree prune` drops.

When a worktree of the clone takes the old path while the folder is away, the moved folder goes to
`PRIORY_HOME/trash/`. Anything else there moves to the trash, and the folder moves back. The log
and the desk's banner say for 24 hours what moved where, from `PRIORY_HOME/moved.json`.

Until the entry and the branch are gone, or the folder is back, a start that adds a worktree of
that clone waits with `waits to fetch <owner>/<name>: the sweep removes a worktree of it`, since
its `git worktree prune` would drop the entry of the moved folder. A thread that hangs, such as on
a hung network disk, holds these starts until a restart: a limit would let a prune drop the entry
of a folder still away. Likewise, while the thread fetches
a clone, a start that needs a fetch of it waits with `waits to fetch <owner>/<name>: the sweep
fetches it`, since two fetches of one ref would make one fail.

A branch whose delete runs past 30 seconds goes at a later sweep, unless its task woke. A walk that
found a repository is kept until `HEAD`, the index, or a folder on the way to it changes.

A thread that runs for over 10 minutes is logged once. After a delete that slow, the sweep goes on
with the next worktree. A check or walk that slow lets one reclaim start, then no new sweep, reclaim
or retirement starts until it ends, even on a full disk. A thread cannot be cancelled, and a time
limit would keep a large worktree for good.

A daemon that stops during a delete leaves the folder in `reclaim/`, and the next sweep deletes it.
One that stops before the entry goes leaves a worktree there, which the next daemon moves back to
its task's place before it starts a run. On another filesystem, what a stopped daemon leaves stays
beside the worktrees, listed on the desk as `no task`.

## What a removal never takes

A delete takes the files of a folder mounted under the worktree too. So the sweep and a retirement
check, after any teardown:

- No mount is at or under the worktree, as `/proc/self/mountinfo` shows, or `mount` on macOS. A
  table that cannot be read keeps the worktree.
- No ignored file or folder is part of a repository: a `.git` entry, or a `HEAD` beside `objects`
  and `refs`. Nor is a `.git` in a folder of tracked files. Its commits can be nowhere else. A
  repository in the `tmp` folder of a cargo target does not count, nor does a tracked folder that
  looks like a repository, since the branch holds it. A cargo target is a folder with cargo's
  `CACHEDIR.TAG`, or the ignored `target` beside the worktree's own `Cargo.toml`. That second
  form covers a `target` whose tag went in a delete that failed on read-only files. A repository
  in any other ignored folder, such as `vendor/`, and a submodule still keep the worktree, unless
  it is a downloaded copy (see below).
- A downloaded copy, such as the clone that mix leaves in `deps/<name>`, goes with the worktree.
  A clone counts as one only when the sweep can prove that nothing of it would be lost:
  - It is in an ignored folder, and its `.git` is a folder, so it is no submodule and no linked
    worktree. Its `.git` holds only what a clone holds: no `MERGE_HEAD`, rebase, cherry-pick or
    bisect state, no `worktrees`, `modules` or alternates, no stash and no hook other than git's
    samples.
  - Its configuration sets only `core` keys that name no program, remotes and branches. It may
    also set `core.sparseCheckout` and `core.sparseCheckoutCone` to `true` or `false`, as mix
    does for a dependency with `sparse:`. Any other key, such as `core.fsmonitor`,
    `core.hooksPath`, a filter, an include, `index.sparse` or an `extensions` key, keeps the
    worktree. So does a `config.worktree` file.
  - `git status` shows no change and no untracked file. Status passes over an edit of a file that
    the index marks assume-unchanged or skip-worktree, so a file marked assume-unchanged keeps the
    worktree. A file marked skip-worktree is fine only when nothing is at its path: no file,
    folder or link there, and no file or link in place of a folder above it. The sweep checks each
    part of the path without following a link, and any error other than "not found" keeps the
    worktree. Git reads a sparse index in full, since the scratch git folder below does not enable
    it.
  - Every object that its refs, its `HEAD`, `ORIG_HEAD` and its reflogs reach, tags, blobs and
    notes included, is reachable from one of its remote-tracking refs, or from what `FETCH_HEAD`
    says came from the URL of one of its remotes. A package manager that fetches one commit by its
    id, with the remote's tags, leaves only `FETCH_HEAD`. A plain clone with annotated tags stays,
    since nothing shows that its tags came from the remote. A remote at a local path does not
    count, since the path can be in the folder that goes, nor does a remote helper such as `ext::`.

  The sweep reads the clone's configuration with `git config --file`, which runs nothing. It runs
  `git status`, `git ls-files` and `git rev-list` on a scratch git folder of its own, with copies
  of the clone's refs, reflogs and `FETCH_HEAD`, at most 64 MB of regular files, its objects and
  index read in place, no replace refs and no system or global configuration. So git runs no
  hook, monitor or filter that the clone or its attributes name. An error or a time limit keeps
  the worktree. A bare repository without a remote, such as a test's demo under a build folder,
  still keeps it: nothing proves that its commits are anywhere else.
- Every folder in it can be read, since git lists no file in a folder it cannot read. The daemon
  first adds the owner's read, write and search bits to each folder of its own user it cannot
  read, after it checks that no process runs in the worktree and no mount is there. On Linux it
  changes the mode through a handle, so a symlink that takes the folder's place leads nowhere else.
  A folder of another user keeps the worktree as `cannot read <path>: <error>`: give the daemon's
  user access, or delete that folder.
- The checks above still hold: the task's state, its runs and grants, uncommitted and untracked
  files, and processes.

A worktree that fails one before the move stays, with the reason on the desk or the task, and the
next sweep tries again. A clone that is not a downloaded copy says why, such as
`<path> holds a git repository: its configuration sets core.fsmonitor`. Unmount the mount (`findmnt -R <path>`) or move the repository out. A mount
in a private namespace, such as a jail's, does not show in the daemon's table, and git does not
enter it. A folder without its entry in the clone waits the same way: its task stays `queued` or
`ready` with `waits to add its worktree back: <path> is a mount`. After the move, a folder that
holds a repository other than a downloaded copy, which the sweep proves again there, or one it
cannot read, moves to `PRIORY_HOME/trash/` instead of going.

The checkouts of a `record` command and of a `command` scorer also stay, logged, when a mount is in
them.

## The trash

Nothing empties `PRIORY_HOME/trash/`, since what is there can hold the only copy of a commit. The
desk lists each entry as `in the trash until a person empties it`, with its size once a sweep
measured it. To empty it:

1. Read in the daemon's log why it moved there.
2. Look for mounts: `findmnt -l | grep <path>`. Unmount each one first: `chmod -R` and `rm -rf` go
   through it.
3. Run `chmod -R u+rwx <path>`, then look for repositories: `find <path> -name .git -o -name HEAD`.
   Push or copy the commits you want. A `.git` file in `<path>` itself may name an entry that is
   gone, so git may not work there.
4. Run `rm -rf <path>`, with `sudo` for another user's files. It leaves the desk at once.

## Reclaiming build output

While free disk is under [`[sweep] reclaim`](../reference/factory.md#sweep), each sweep that ended
starts a walk that lists the build output of idle tasks, and the daemon deletes it one folder per
tick at most. A threshold under the room's disk floor (see [room.md](room.md)) acts as the floor, so
build output goes before the floor stops new runs, and before a whole worktree retires.

A task is idle when it is `done`, `dropped`, `held` or `asleep`, with no live run and no memory
grant, so a gated build that outlives its run keeps its output.

[`[repos."owner/name"] build`](../reference/factory.md#repos) names the build folders. A worktree
keeps all its build output when a retirement check fails, except that its branch and untracked
files inside the build folders do not count, nor does a process elsewhere in the worktree. On
Linux, a build folder stays when a process has its working folder, its program or an open file in
it, read from `/proc`, so a build that still runs keeps its output. A process elsewhere in the
worktree, such as a dev server left at its root, does not hold the build output back. A process of
another user, whose `/proc` entries cannot be read, does not count. On macOS any process in the
worktree keeps all its build output. A build folder also stays, alone, when it holds a tracked file, a
mount, or a repository outside a cargo target's `tmp` folder, or sits inside a submodule or nested
repository. A [downloaded copy](#what-a-removal-never-takes) does not hold an ignored build folder
back. A symlink is never followed.

A thread lists and sizes each folder as `du` does. Then each tick takes the largest folder, checks
again that the task is idle and every check passes, and moves the folder to `PRIORY_HOME/reclaim/`,
where a thread deletes it. A run that starts during the delete makes a new build folder. The tick
measures the disk before each folder and stops once free disk is back at the threshold. The
worktree, its branch and its session stay, so the task's next run rebuilds what it needs.

Each deletion appends a `factory.worktree.reclaimed` record
([trace-schema.md](../trace-schema.md#factoryworktreereclaimed)), and the desk shows how much build
output went in the last 24 hours. Before the delete, the thread looks for mounts and repositories
once more and moves the folder back if it finds one.

A daemon that stops during a delete leaves files in `reclaim/`, and the next sweep deletes only
folders with a name it gave, a task's id and 18 or more digits of nanoseconds, such as
`304-1763926202412000000`. When `reclaim` is not a real folder, such as a symlink, nothing moves.

The daemon logs a folder it cannot delete once, such as one with a mount, an immutable file or a
file of another user, and tries it again each sweep. A worktree on another filesystem than
`PRIORY_HOME` fails the move, and the daemon does not try that folder again until it restarts.

## Retiring asleep tasks

After each sweep, once the reclaim has nothing left to take, while free disk is at or under the
room's disk floor (see [room.md](room.md)), the daemon retires asleep tasks, longest asleep first,
one at a time, until the floor is met again. While a retirement waits, no sweep starts a walk or a
delete of leftover files, so frequent sweeps cannot postpone it. A delete that runs for 10 minutes
does not hold it up: the daemon logs the folder once and retires.

Retiring removes the worktree, while the branch `priory/<id>` and the task's sessions stay. A task
retires only when its worktree passes the sweep's checks other than the merge: Priory's, on its
branch, clean, with no process, no memory grant, and nothing a removal never takes. The daemon marks
the task before it moves the worktree, so a crash in between leaves a mark on a folder that the
next sweep checks again.

The daemon ends no process of an asleep task (see [room.md](room.md#ending-what-a-run-left)). A
process whose working folder is in the worktree, such as a dev server, keeps the task from
retiring, with the reason `cannot retire: a process runs in it: ...`, and stays running. The
[build-output reclaim](#reclaiming-build-output) can still take a build folder that no process
works in, runs from or holds a file in, while that process runs.

Its commits need not be pushed: the branch stays in Priory's clone on the same disk, and no sweep
deletes an active task's branch. Requiring a push would keep most asleep tasks, since an agent
pushes only at `open-pr`, and Priory does not push on its own.

With a `teardown` recipe, the task's teardown runs first, and the retirement measures the disk
again before the next task. A failed teardown keeps the worktree, with the reason
`cannot retire: teardown failed: ...`, and the next task is tried.

A retired task stays `asleep` with its `retired` time set. It keeps every wait, ask and event, so
routing, holds and waits treat it as any asleep task. When it wakes, its next run re-adds the
worktree from the branch at the same path and runs the `resume` recipe, so `claude --resume` finds
the session stored for that folder. Starting the run, or an `open-pr` or `run` action that adds the
worktree back, clears `retired`. An approval and the action it approves read the branch's commit
from Priory's clone while the task is retired.

A code step skips the room check, except `open-pr` or `run` on a retired task, since each must add
the worktree back. While free disk is at or under the floor, that task stays `ready` with
`waits for room to add back its worktree`, and the daemon goes on to the next task, so the code
steps behind it still run.

A task that cannot retire gets the reason `cannot retire: <why>`, with the sweep's reasons, such as
`untracked files`, set and logged only when it changes. A wake clears it. Retiring runs only at a
sweep, so a disk that runs short with nothing waiting for room waits for the next one.

## A clone that fails to fetch

A repository whose remote is gone, or that the network cannot reach, fails every fetch. On its
first failure, the daemon logs `fetching <owner>/<name>: <error>` once and records it in
`fetches/<owner>/<name>.json` under Priory home. The sweep then skips that clone, and keeps its
worktrees, until an hour has passed since its last try. A fetch that works again removes the record
and logs `fetching <owner>/<name> works again`.

Another process can fetch the same clone at the same time, such as a sweep script or an agent in
one of its worktrees. git then refuses the slower fetch with `cannot lock ref '<ref>': is at <commit>
but expected <commit>`, though nothing is wrong. When every `error:` line of a failed fetch says
that, the daemon fetches once more at once. If that fails the same way, the daemon logs it, writes
no record, and leaves the clone to the next sweep. Its worktrees wait for that sweep too. The
daemon runs each fetch with `LC_ALL=C`, so git's messages are in English.

While the repository still has worktrees, the desk's banner names it, with git's error (see
[desk.md](desk.md#intake-banner)). When git says the remote repository is missing, such as
`repository not found`, the banner also names the two folders to remove if the remote is gone for
good. A repository with no worktree left is not fetched, and the sweep forgets its record.

## Sweep scripts and the sweeper

[`[sweep]`](../reference/factory.md#sweep) can add scripts and a sweeper agent. When a stall starts,
the daemon runs each script whose `when` names its resource, once per stall, through `sh -c` in
`PRIORY_HOME`, in its own process group. A script past its `timeout` is killed with its children,
and so are children it leaves in the background when it ends. The daemon keeps the last 2000 bytes
of output and the status, `exit <code>` or `timed out after <n>s`, and the desk lists each script of
the open stall as a `sweep` row. A script that fails never stops the daemon. A restarted daemon
kills its predecessor's running scripts, after it checks each process group's start time so a
reused pid is left alone, and records them as `interrupted by a daemon restart`.

A script with `every` also runs on a schedule, counted from its last start, which the state database
keeps across restarts. A script never runs twice at once: a stall that opens during a scheduled run
of a matching script takes that run as its own. The desk lists a scheduled run as a `sweep` row with
no task while it runs, and a failed one until the script runs again.

After the stall's scripts end, or at its start when none matches, the stall waits `after`. If it
still holds and `agent` names an agent, the daemon creates a task with the key `priory:sweep` and
the trigger `priory/sweep` on the `sweep` workflow, in the highest band and the lane `priory/sweep`.
A key has at most one active task, so a new stall waits for an earlier sweeper to end. A sweeper
skips the room check, since it frees the room the queue waits for. Its source event,
`priory.queue.stalled`, carries the stall, `PRIORY_HOME` and each script's command, status and
output, so its first prompt names them.

Unless the factory defines its own `sweep` workflow, the sweeper runs this built-in one:

1. `clean`, a model step with the sweeper agent. It removes only what Priory or the scripts manage,
   never a worktree with unpushed, uncommitted or untracked work. It is `irreversible` and
   `autonomous`, since waiting for a person would keep the queue stalled. It ends `cleaned`, with a
   summary whose first line titles an issue, or `nothing`, which ends the task.
2. `approve-issue`, a human step with the options `open` and `skip`, which approves `open-issue`.
3. `open-issue`, a code step that runs `gh issue create -R <repo>` with the latest result's summary
   and evidence. The body ends with `Filed by Priory for event <id>`; before it creates one, it
   reuses an issue in any state whose body holds that line, which a crash after creation leaves.
   It needs that approval, since it posts an agent's text where other people read it.

Known limits:

- The sweeper's worktree is a clone of `repo`, which takes some disk on a disk stall.
- What the sweeper may remove is set by its prompt, not enforced on paths.
- A crash between starting a script and recording its pid leaves that script unbounded.
- A restarted daemon cannot kill background children of a lost script whose shell already exited.
- A stall that alternates between two resources starts a new stall, and new scripts, at each change.
- A script's history is keyed by its `run` text: editing the command runs it at the next tick, and
  two entries with the same `run` share one schedule.
- A scheduled run that a restart interrupts counts as a run, and the desk lists it as failed until
  the script runs again.
- Schedules read the wall clock: setting it back delays every script until the clock passes its
  last start by `every` again.
