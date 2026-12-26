# Batches

A batch is a set of issues that one planning task turns into ordered tasks under one ask. Each
entry starts once the entries it needs have merged, or, at a `waiting` edge, once its stacking
parent waits on its open pull request. [Open questions](#open-questions) lists what is still
undecided.

## A batch's life

1. `priory batch add ./factory ENG-40 ENG-41 ENG-43` publishes a request for a planning task on the
   factory's [`[batch] workflow`](../reference/factory.md#batch), keyed `batch:<YYYY-MM-DD>-<n>`
   (see [cli.md](../intake/cli.md#priory-batch-add)). The daemon creates the task and its batch,
   `planning`.
2. The planning agent reads the issues and the code, then sends its plan with `result(batch)`. The
   daemon checks the plan and stores it as plan revision 1.
3. The human step after it asks the go, such as `Start batch 1: 2 tasks from 3 issues, and close
   1?`, with the entries in order, each with its edges, files and brief, then the closes. The batch
   is `asked`. Until the go, a person can [edit the plan](#editing-a-plan).
4. `go` marks the batch `going` in the transaction that stores the answer, and the `start-batch`
   code step creates the entries' tasks. `drop` ends the planning task at `stop`, the batch
   `dropped`, with no task.
5. In `examples/batches/`, a `close` model step then closes the issues the plan lists as done.
6. The batch is `ended` once its planning task and every entry ended. While it is `going`, the desk
   shows it as one `batch` row in place of its entries' held rows (see [desk.md](desk.md#batches)).

The go approves the batch: its tasks, their order and the closes. It approves no entry's pull
request: each entry still meets its own workflow's gates.

A factory of several runners refuses batches, at `priory batch add` and at `start-batch`:
`batches need one runner; this factory has <n>`. One runner's transaction cannot stop another
runner from claiming a request on an entry's issue.

## The plan

The planning agent sends the plan in `result`'s `batch` field. The entries' order is their start
order:

```json
{
  "title": "Invoice exports",
  "entries": [
    { "id": "e1", "issue": "ENG-40", "title": "Add the invoices table", "brief": "...",
      "files": ["migrations/"], "after": [] },
    { "id": "e2", "issue": "ENG-41", "title": "Export invoices as CSV", "brief": "...",
      "after": [{ "entry": "e1", "moment": "merged", "why": "it reads the new table" }] }
  ],
  "close": [{ "issue": "ENG-43", "why": "Fixed by #198", "evidence": "https://github.com/acme/shop/pull/198" }]
}
```

An issue compares by its key, `linear:ENG-7` or `github:owner/name#42`, however the plan writes
it. The daemon refuses a plan, and the agent reads why, unless:

- every issue of the batch is in exactly one entry, one close or `held`, and the plan names no other
  issue;
- an issue in two entries gives each a different `part`;
- entry ids are unique, and each edge names an earlier entry, with no loop;
- each edge's moment is `merged` or `waiting`, and an entry has at most one `waiting` edge, its
  stacking parent;
- no entry or close names an issue that an active task other than the planning task is keyed on. A
  task that only subscribes to the issue or waits on it does not count;
- each `held` issue names the oldest active task keyed on it. `held` is
  `[{ "issue": "ENG-44", "task": 51 }]`, and an issue no active task holds is refused there.

A refusal for an issue another task holds names that task, so the agent can list it in `held`. The
go ask's question counts the held issues, and its text lists each one under "Held by other tasks"
with its task and that task's state.

A `batch` from a task that no batch request created is refused, and so is one after the go.

## Split issues

An issue can be split across several entries, each with its own `part`, a number. The plan may say
why in `splits`: `[{ "issue": "ENG-41", "why": "..." }]`. At the go, each part's task is keyed
`<issue>.<part>`, such as `linear:ENG-41.1`. An event on the issue itself, such as a comment on
`linear:ENG-41`, reaches only the oldest part still active, and once it ends, the next. A task
request on the issue joins that part instead of starting a second task.

## Editing a plan

While the go ask is open, `priory batch edit` changes the plan, on the plan revision the person saw
(see [cli.md](../reference/cli.md)). `POST /api/batches/{id}/edit` is its twin (see
[serve-writes.md](../reference/serve-writes.md#writes)). One edit does one of:

- `--drop` an entry. An issue that no entry, close or `held` names any more leaves the batch. A drop of an
  entry that others start after is refused unless `--with-successors` drops them too.
- `--move` an entry in the start order. It cannot move before an entry it starts after, nor after an
  entry that starts after it.
- `--moment` sets an existing edge's moment, `merged` or `waiting`.

The edited plan passes the same checks as a planner's plan. The edit stores the next plan revision
and asks the go again as the ask's next revision. An edit with a stale `--expected`, or on a batch
that is not `asked`, is refused and changes nothing.

## The go and the start

The go is bound to the plan revision its ask showed. A go on a plan whose revision moved is refused:
`the plan of batch <id> is at revision <n>, not <m>; answer its new ask`.

`start-batch` creates, in one transaction with its own action record:

1. One task per entry, in plan order, keyed by its issue or its part key, on the batch's entries
   workflow, in the planning task's band, lane and repository. Its request text is the entry's
   brief, from a `priory.batch.entry` source event.
2. One hold condition per edge, of the edge's moment, on the other entry's task. A `waiting` edge
   also records that task as the entry's base task. An entry with no edge is `queued`.
3. One `builds-on` relation per edge (see [relations.md](relations.md)).
4. Positions in the band after its other active tasks, in plan order, as `priory move` numbers them.

An issue that an active task took since the plan fails the whole start, and nothing is created:
`linear:ENG-41 has task 51 (running) since the plan; drop the entry or the batch`. The task goes
back to the go, whose question starts with that error, and the batch is `asked` again.

A `held` issue whose task ended since the plan does not stop the start. No task takes it, and the
start action's stdout names it: `linear:ENG-44 is in no task: task 51 ended since the plan`.

With [`[queue] review_limit`](runs.md#review-limit), an entry ready to start waits while that many
of the batch's pull requests wait for a person. With [`[batch] rollout`](runs.md#rollout-window), it
waits while the batch opened that many pull requests in the last day.

## The `merged` condition

An entry's `merged` condition on another task is met when every pull request the other task owns
has merged, when the other task entered a step with `after = "merged"`, or when it is `done` and
owns no pull request. `done` alone never meets it: a task with a pull request is `done` once its
checks pass, while its pull request is still open (see [waits.md](waits.md)).

When the other task fails or is dropped, or one of its pull requests closes without a merge, the
condition gets its own ask on the desk, such as `Task 34 (linear:ENG-41) of batch 4 dropped, and
task 36 waits on it. Release the task, or drop it?`. `release` meets that one condition, so the
entry still waits for its others. `drop` drops the entry, and the entries that wait on it get their
own asks in turn. A person who revives the lost task makes each unmet condition on it wait again,
and withdraws their asks as `predecessor-revived`. If the task is lost again, each condition asks
again.

When an entry's Linear issue goes Done or Canceled before the entry ran, the issue changed under the
plan, and its state is no proof of merged code. The daemon holds the entry and asks once, with
`drop` and `keep`: `ENG-42 is Done outside batch 4. Drop the entry?`. `keep` lets the entry wait
for its other conditions. The issue's state meets no condition of the entry's successors.

## The `waiting` condition and stacked entries

An entry's `waiting` condition on its stacking parent is met when the parent owns an open pull
request and is `done` or sleeps on the gates that `done` or a step with `after = "merged"` stores:
its work is finished, and it waits on review, checks or the merge. Anything that meets `merged`
meets `waiting` too. A `waiting` edge makes a stack across two tasks:

- When the condition is met, the daemon records the parent's open pull request, branch and head on
  the entry.
- The entry's worktree starts from the parent's branch, such as `priory/31`. If that branch is
  gone, the start is refused. If it moved since the `waiting` moment, the entry is held and asks
  `Task 31 moved priory/31 from <old> to <new> before task 32 started on it. Release the task to
  start from <new>, or drop it?`. `release` starts it from where the branch is now.
- The entry's `open-pr` bases its bottom pull request on the parent's branch while the parent has a
  pull request open from it. Its own stack still fits its workflow's `max_prs`.
- When the parent pushes its branch again, a started entry gets the line `task 31 pushed priory/31
  to <sha>; rebase onto it` while the parent's pull request is open. The daemon reads the push from
  the remote-tracking branch in Priory's clone. A push of a commit the entry already started from,
  or of an older one, tells nothing.
- When the parent's pull request merges, the entry gets the line a task's own stack gets, `#7
  merged; rebase #8 onto main`. It fires the entry's gate, reaches its run, reopens it when its
  checks made it `done`, or waits in its queue while it sleeps on an ask or is held. The daemon
  records the merged one's base as the base of the entry's bottom pull request, so GitHub's
  retarget asks no person (see [waits.md](waits.md#a-stack-of-pull-requests)).

Once the parent's pull request merged, a stacked entry that has not started yet starts from the
default branch. `priory request --stack-on` makes the same stack for tasks requested one by one
(see [runs.md](runs.md#stacking-on-another-task)). A person can move, hold, release or cancel an entry like any task: the batch reads
its tasks' states and keeps no copy.

## `priory batch show`

`priory batch show` lists every batch, newest first. `priory batch show BATCH --json`, where `BATCH`
is a batch id or its key, prints one batch, as `GET /api/batches/{id}` returns it:

```json
{
  "revision": 812,
  "id": 1, "key": "batch:2026-11-21-1", "task": 1, "title": "Invoice exports", "state": "going",
  "repo": "acme/shop", "band": "today", "lane": "billing/exports", "plan_revision": 1, "ask": 1,
  "went": "2026-11-21T09:12:00Z", "went_by": "cli",
  "counts": { "planned": 1, "queued": 1, "blocked": 0, "started": 0, "waiting": 0, "merged": 0, "failed": 0, "dropped": 0 },
  "entries": [
    { "entry": "e2", "position": 2, "issue": "ENG-41", "part": null, "title": "Export invoices as CSV",
      "files": [], "task": 3, "key": "linear:ENG-41", "state": "held", "stage": "planned",
      "after": [{ "entry": "e1", "task": 2, "moment": "merged", "met": null }] }
  ],
  "closes": [{ "issue": "ENG-43", "why": "Fixed by #198", "evidence": "https://github.com/acme/shop/pull/198", "closed": null }],
  "held": [],
  "splits": []
}
```

The list has `revision` and `batches`, each without `entries`, `closes`, `held` and `splits`. `state` is
`planning`, `asked`, `going`, `ended` or `dropped`. An entry's `stage` is the batch's word for its
task: `planned` (no task yet, or held), `queued`, `blocked`, `started`, `waiting` (its task owns an
open pull request and waits on it), `merged`, `failed` or `dropped`. `closed` is when the `close`
step's result reported the issue closed, by an evidence line such as `ENG-43: closed`. `files` is
the planner's guess at the files an entry changes.

## In the web view

The batch page, `/batches/<id>`, shows the batch, a stage bar that counts the entries per stage,
then the lane graph: one row per entry in start order, with its issue, task, state, title, when it
starts, and its task's reason or step. A single line between two rows is `merged`, a double line
`waiting`. The desk's `batch` row and each entry's task page link to it.

A go ask opens with a Plan section, then Closes and Splits, before Why. The plan is the same lane
graph with numbered circles in place of state tiles. While the batch is `asked`, each row has a
menu: Move up, Move down and Drop, each sent as an edit on the plan revision the page drew. A Drop
of an entry that others start after asks for a second tap that names them, then drops them too.

## Open questions

- **Add an issue to a going batch?** Start a second batch for now. `priory batch add --after TASK`
  could later make the new batch's roots wait on a task of the first.
- **Cancel a going batch in one verb?** `priory cancel` per task works. Add `priory batch cancel`
  if the desk line needs a Cancel button.
- **Several runners?** Batches stay refused in a factory of several runners until runners can claim
  an issue across machines.
- **Cap a chain of stacked entries?** `max_prs` caps one task's own stack, and no cap spans tasks.
  Add one if long chains of stacked entries prove hard to review.
