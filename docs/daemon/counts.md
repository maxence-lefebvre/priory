# Counts

A long migration moves a few hundred units of a codebase, such as operations, from one framework
to another, in groups, over weeks. A count answers "where are we?" on its standalone
[runbook](runbooks.md): "131 of 255 operations merged". The migration's own script gives the
count, since only the migration knows what "merged" means for a unit. Priory runs the script,
checks what it prints, and shows it on every machine.
[migration-progress.md](../design/migration-progress.md) holds the design and the slices still to
build. [counts.md](../reference/counts.md) lists the count file's keys and the script's output.

## Who names the script

Only the factory names a script: `counts/<slug>.toml` binds one to the runbook `runbook:<slug>`.
No run, runbook message, pull request or webhook has a field for one. A run that opens a runbook
of that slug starts nothing new, and a count runs only while the runbook is open. `priory check`
refuses a script outside the factory folder, a link that leads out of it included, and
`priory count run` resolves the path again before each run. Only a person runs `priory count run`:
in a run's shell it is refused, since the script gets the caller's `PATH` and `HOME`, and a run
would choose what the script starts and then publish its count.

## Where it runs

`priory count run [DIR] RUNBOOK` runs on the runbook's [holder](runbooks.md#the-holder) only, so
the factory runs each count once. On any other runner it names the holder and runs nothing. A
view-only machine runs none.

1. It keeps a checkout of the count file's `repo` at `PRIORY_HOME/counts/<slug>`, apart from the
   tasks' worktrees. It clones it once, then before each run fetches it, checks out the default
   branch's head, and removes every change of its own. Ignored files stay, so the packages the
   script installed stay installed between runs.
2. It starts the script in that checkout, with no shell, in its own process group. Stdin holds
   JSON: `repo`, the `commit` checked out, and `pull_requests`, the repository's open pull requests
   that the inbox holds, each with its `number`, `base_branch`, `head_branch` and `head_commit`. No
   title or body goes in.
3. The script gets `PATH`, `LANG`, `HOME`, `PRIORY_FACTORY`, `PRIORY_RUNBOOK` and the variables its
   `env` names, and no other. A token it needs goes in `env`.
4. It kills the process group at `timeout`, or once stdout or stderr passes 64 KiB. It keeps the
   last 2,000 bytes of stderr in `PRIORY_HOME/counts/<slug>.stderr`, on this machine only and
   readable by its owner only: stderr may hold what the script read.

When the count file names another `repo`, the next run clones the new repository in place of the
old checkout. One count of a runbook runs at a time: the run holds `PRIORY_HOME/counts/<slug>.lock`
while it lasts, so a person's run and cron's never share the checkout. A second run while one holds
it says "a count of runbook:<slug> is running", publishes nothing and exits 1. The lock belongs to
the open file, so a run that crashes frees it.

### Starting over from a broken checkout

A count whose checkout fails again and again, such as after a disk filled up mid-fetch, publishes
"Its checkout of owner/name failed." each time. To start over, delete the checkout while no count
runs. [home.md](home.md) says where `PRIORY_HOME` is when the variable is not set, by default
`~/.local/state/priory-oss`:

```sh
rm -rf "${PRIORY_HOME:-$HOME/.local/state/priory-oss}/counts/<slug>"
```

The next run clones it again. The packages the script installed in it go too, so that run takes
longer.

A person runs it by hand or from cron for now. The holder's own timer and the runs on merges and
pushes are a later slice.

## What it publishes

Priory records the count's time, when the run starts, and the commit it checked out. The script
gives neither, so no script can make an old count look new. It then publishes one message on the
log:

| Message | When |
| ------- | ---- |
| `priory.count.taken` | The count adds up, and its numbers, pull requests or names changed since the last one taken |
| `priory.count.same` | The count adds up and changed nothing |
| `priory.count.failed` | The checkout failed, the script exited with another code than 0, ran past its timeout or printed too much, or the count does not add up |

A failed count carries its reason in words, such as "It does not add up: Billing's parts make 41,
and its total is 40.", and the command exits 1. [events.md](../reference/events.md#counts) lists
each message's fields.

Each runner and view-only machine notes the messages as it reads the log. It refuses a message
that is malformed, names a runner with no runner file, or carries a count that does not add up,
with a pull request outside the `repo` the message names. It needs no count file of its own: each
machine's copy of the factory updates at its own time, and a machine whose copy lags still shows
the count. `GET /api/runbooks` reads the newest noted ones.

## How work joins a group

The script puts each pull request it counts in a group, and each group but `unknown` names an
issue. Priory joins the tasks to each group when `GET /api/runbooks` reads it, never from the
count, so a group's state stays live when the newest count failed:

- A task here joins a group when its key is the group's issue, such as `github:acme/api#401` or
  `linear:ENG-412`, or when it owns that issue or a pull request of the group. This is the same
  join the task page uses for its pull requests.
- Another runner's task joins when it claims the issue, or when its newest post on the log names a
  pull request of the group. Its state and step come from that runner's held messages. A post
  names only the task's own pull request, so a task on another runner that owns only a stack's
  lower pull requests joins through its issue alone.
- Each key shows once per runner, its newest task.

A group's pull requests make stacks: an open one whose base branch is the head of another open one
of the group stacks on it. Priory reads each pull request's branches from its own events, so the
read never scans the inbox, and a stack holds only the pull requests the script put in the group.
The top is the one that none stacks on, and the page links a stack to its top, never to GitHub's
page of the stack. A stack's status is its lowest open pull
request's, as a stack step's is on the Runbooks page, so a draft is never ready to review.

Each task of a group means what the [ladder](../../DESIGN.md#ladder) makes of its state: a failed
or blocked task is stopped, a held, queued or asleep one waits, a task that waits on the person's
answer is the person's turn, and a running one runs. A failed task never runs again: a newer task,
with another key, replaces it. So a failed or blocked task stops its group only while no other
task of the group works, and no newer task of the group ended done.

Each group then has one state:

| State | When |
| ----- | ---- |
| Done | Nothing is left to port and no pull request is open: every unit is merged or set aside |
| Stopped | The lowest pull request of a stack fails its checks, whatever the tasks say, or a task failed or is blocked and no other work replaced it |
| Your turn | A stack's lowest pull request is ready to review or to merge, or a task waits on the person |
| Running | A task runs, or CI runs on a stack |
| Next | No task runs on it, and units are left |

The groups go in that order: stopped, your turn, running, next, done, and `unknown` last as No
group.

## What the page shows

The runbook's header shows the count under the runbook's title: the answer, a bar of four parts,
its key in words, and "Counted at 14:05 on main 3f2a1c9, 12 min ago." A unit set aside stays out of
the answer and out of "left", so "131 of 255" counts 256 units less the one set aside.

When the newest run failed, a box over the numbers says so: "The count at 16:05 failed. It timed
out after 120 s. These numbers are from 14:05, 2 h ago." The bar turns grey, and no "Counted at"
line reads the old count as current.

Under the count, a banner names the first stopped group and what blocks it, such as "Billing is
stopped. cli:billing-2 failed at build 3 days ago. Its stack of 3 waits, top api#533." or
"cli:billing-2 is blocked at build 3 days ago.", with "and 1
more stuck" when there are more. Open group moves to that group's row. Then the groups: one rung
each on a phone, and a table from 1024 px. On a failed count their bars turn grey and their head
says "Counts from 14:05, states live". [DESIGN.md](../../DESIGN.md#runbook-count) gives the look.

## What is not built

- The holder's timer, and the counts on merges and pushes.
- The late state, "No count yet", "No runner counts this runbook", and See its error.
- The group's panel, units set aside past their date, the pace and the end date.
