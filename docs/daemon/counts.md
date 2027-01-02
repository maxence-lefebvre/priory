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

## What the page shows

The runbook's header shows the count under the runbook's title: the answer, a bar of four parts,
its key in words, and "Counted at 14:05 on main 3f2a1c9, 12 min ago." A unit set aside stays out of
the answer and out of "left", so "131 of 255" counts 256 units less the one set aside.

When the newest run failed, a box over the numbers says so: "The count at 16:05 failed. It timed
out after 120 s. These numbers are from 14:05, 2 h ago." The bar turns grey, and no "Counted at"
line reads the old count as current. [DESIGN.md](../../DESIGN.md#runbook-count) gives the look.

## What is not built

- The holder's timer, and the counts on merges and pushes.
- The late state, "No count yet", "No runner counts this runbook", and See its error.
- The groups, their panel, the banner for a stuck group, units set aside past their date, the pace
  and the end date.
