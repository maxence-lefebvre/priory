# Delivering outside answers

An ask from a session Priory did not start (see [tools.md](../reference/tools.md#asks-from-outside-priory))
waits on a person like any ask. Its answer has no task to wake. Instead, the daemon hands it to a
command that the factory names, which brings it to the session that asked. Core knows nothing of
that session's terminal: the command does. [Autopilot](waits.md#autopilot) never answers one.

```toml
[asks]
deliver = "adapters/herdr/deliver"
```

The path is relative to the factory folder. Without `deliver`, an answer is only stored.

## When the command runs

`priory answer` or `priory dismiss` on an outside ask stores a delivery in the same transaction as
the answer, when the factory has `deliver` and the ask has a `session`. The daemon starts each due
delivery at its next tick, in the factory folder:

```sh
deliver ASK REVISION SESSION answered ANSWER
deliver ASK REVISION SESSION dismissed ""
```

Each value is one argument, never parsed by a shell, so an answer with quotes, `$(...)` or
newlines reaches the command as the person wrote it. The command's exit code says whether the
session got the text: 0 is delivered, anything else is a failed try.

## Retries and failure

A delivery moves through these states, which `priory asks --json` and `/api/asks` show in
`delivery`:

| State       | Meaning                                                            |
| ----------- | ------------------------------------------------------------------ |
| `queued`    | Waits for its due time                                             |
| `running`   | Its command runs                                                   |
| `delivered` | Its command exited 0                                               |
| `failed`    | Its last try failed. The desk shows it as a `delivery` item        |

A failed try is tried again 1, 2, 4, then 8 seconds later, so 5 tries in about 15 seconds. A try
that runs past 3 minutes is killed and counts as failed. The fifth failed try fails the delivery,
with its exit status and the tail of its output as `error`. The desk shows a failed delivery until
the asker asks the same ID again, or a person clears or retries it.

`priory deliver ASK --retry` queues the failed latest delivery of `ASK` again, with 5 fresh tries.
It refuses a delivery of an older revision than the ask has now, since that answer is stale:
answer the ask again instead. `priory deliver ASK --clear` takes it off the desk and keeps it `failed`; `delivery.cleared` holds
when. Both go to the daemon over its socket, and are refused with
`the delivery of <ask> has not failed` while it is queued, running or delivered.

## Daemon restarts

The daemon records each command's process as it starts it, and a small `sh` wrapper writes the
command's exit code to a file in `PRIORY_HOME/deliveries/`. A daemon that starts while a command
from before its restart still runs waits for that command, up to the same 3 minutes from its start,
and then reads its exit code. So a restart never runs a try twice. A command that left no exit
code, such as one a reboot killed, may have reached the session, so its delivery fails at once
instead of trying again.

A delivery keeps the session the ask had when it was answered. Asking again with another session
does not move an answer already stored.

Known limits:

- A daemon that stops between marking a try `running` and recording its process fails that
  delivery on restart, even when its command never started or delivered.
- A command that delivers, then exits with another code or runs past its timeout, is tried again.
  Exit 0 is the only proof of delivery that Priory reads.
- An answer to an old revision is still delivered, with that revision, after the ask changed.
- `priory check` refuses a `deliver` that is not an executable file in the factory folder, but it
  does not run the file. A script with a syntax error still fails each try.

## The plan an ask approves

A human step approves a plan when the task's latest result leads to it, and that result is from a
step named `groom`, `plan` or `plan-<something>`, or graded the task red, yellow or green. So does the
ask of a `plan` task's grading step, and the pick of a split debate whose outcomes are grades. An
ask after any other result, such as one before a merge or a deploy, approves no plan, and neither does
a batch's or any other debate's.

A step that only grades the plan, such as a grading step or any debate, is not its author. Priory
then takes the latest `groom`, `plan` or `plan-<something>` result of the task's current generation.
With none, the ask shows no plan and its text says so.

When the ask is raised, Priory stores the plan: `.priory/plan.md` and `.priory/brief.md` of the
task's worktree, each that is fresh, or else the summary of the author's result. A file is fresh when it
last changed after the second the author's runs began, so a file left by an earlier step or generation
does not show. That change time (`ctime`) is one an agent cannot set.
`priory task ID --json` and `/api/tasks/ID` serve the stored plan as `plan_file` (see
[serve.md](../reference/serve.md)). The web view and the Herdr Asks panel show it
in the ask's Plan section, as Markdown in the web view and as plain text in Herdr. For an open ask
that approves a plan, Plan comes before Why, and the options wait until the plan of that revision
is read. In the web view, Write an answer waits too.

An answer approves only the plan shown. With the plan, Priory stores a hash of each document's
content, and compares both when the ask is answered, whatever the files' times say. When either
changed, appeared or went, Priory refuses the answer and asks again as the next revision, which shows
each document that is fresh, changed or was shown before. A written answer is checked as an option is, and
a refused one voids no approval. A lead's, a session's and another runner's
answer are checked the same way. A lead that was refused ends with `skipped`, and the person answers
the new revision.

![The approve-plan ask of ENG-270 in the web view: the Plan section leads, with .priory/brief.md, its three decisions, acceptance criteria and plan.](../images/web-view-plan-ask-1440-light.png)

Priory reads only a regular file the worktree itself holds: it follows no symlink and waits on no
FIFO. It refuses a file over 1 MB. The ask's text names each document it refused, and why. Past 64 KB
a file's text is cut: the Plan section and a note beside the options say where to read the rest. An
edit past the cut still refuses an answer.

Known limits:

- Another runner's open ask shows the plan that runner posted with it, the one its revision shows,
  and its options wait the same way. That runner still checks the answer against the plan. A runner
  older than this posts no plan: its ask then says the plan is on that runner's view. An ask
  that was open when its runner was upgraded to schema 142 is posted again once, with its plan. The Herdr
  Asks panel shows no plan for another runner's ask.
- A retired task has no worktree to compare, so its stored plan is the one approved.
- An edit after the answer is not checked.
- An ask that was open when Priory was upgraded to schema 115 shows no plan and is answered
  unchecked.
- A task revived before that upgrade has no record of where its current generation began. An ask a
  grading step raises can then show the plan of an earlier generation.
- The [GitHub extension](../adapters/github.md) and `priory answer` show no plan and do not wait for one
  to be read. The answer is still refused when the plan changed.
- A plan written within a second of its run's start shows as the result's summary. Its content is
  still compared.
- Priory compares no content of a document it refuses to read, only that one is there.

## Comments on a plan

A person can comment on lines of the plan an open ask shows, on the runner that holds the ask. In
the web view, the Plan section of such an ask draws each part as numbered lines. A tap on a line
number selects it, a tap on another line extends the selection to a range, and "Comment" stores the
comment under its last line. [`POST /api/asks/{id}/comments`](../reference/serve.md#writes) does the
same.

A comment holds the ask's revision, the part, the line range and the text of those lines. The daemon
refuses it when the revision is not the ask's current one, the ask is closed, or the lines no longer
match the quote. One revision takes at most 20 comments. The plan Priory stores keeps only the ask's
latest revision, so the quote keeps the lines a comment was written on.

Comments reach the agent with the answer, in one prompt. When a person answers a step's ask, the
daemon adds one block with every comment of that revision, its file, its lines quoted and its text:

- After an option, the block is the answer's note, as in `approved: NOTE`. A note the person wrote
  comes first. So `approved` carries the comments to the next model step, and `rejected` to the
  dropped task's reason.
- After a written answer, the block follows the text, and goes back to the plan step with it.

An option whose next step reads no note refuses the answer with its comments, as it refuses any
note. Delete the comments, or write an answer instead.

A new revision of the ask keeps the comments of earlier ones. The web view shows each under its own
lines while they still hold its quote, else under the one place the quote now matches, as from its
revision. It shows one under "Resolved" when its quote is gone, matches more than once, or was on a
part the plan no longer holds. Only the comments of the revision answered go with the answer.

A comment carries no call id. When the connection drops before Priory confirms one, the web view
says to wait for the plan to refresh before sending it again, since a second send stores it twice.

Known limits:

- Another runner's ask takes no comments here, and the hub's view shows none.
- The Herdr Asks panel, the GitHub extension and `priory answer` neither show nor take comments. An
  answer from them still carries the comments of its revision.
- The agent answers the comments in its next plan, not under each one.

