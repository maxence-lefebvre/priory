# Task handoff between runners

This page explains how a started task could move to another runner and go on from its current
step, instead of staying on a runner that sleeps or starting over from its request. It covers any
task. An abbot's wake is the simplest case, since its agent keeps its memory in its journal. The
note builds nothing: it holds the decisions, the options each one rejects, and the slices.

Status: designed. No slice is on `main`.

## Why

A person who runs Priory on a laptop and a desktop wants work to go on when the laptop closes. Today
a started task stays on its runner ([runners.md](../daemon/runners.md#holds-and-leases)). A task
asleep on an ask or a wait therefore stalls until that runner comes back, even though no process
runs and another runner is free. `priory give` can move it, but the new owner starts the task over
from its request ([runners.md](../daemon/runners.md#giving-a-task-to-another-runner)), so the plan,
the review findings and the commits of earlier steps are redone or lost.

[ADR 0003](../adr/0003-runners-own-tasks-through-claims-and-leases-on-the-shared-log.md) chose this
on purpose: only a task that never started may move by itself, so no task runs twice. This note
keeps that guarantee for a run in progress and relaxes it only between runs, when the task has no
process anywhere.

## What exists

- **Holds.** The owner publishes `priory.task.held` with `waiting`, `kept` or `ended`, the
  generation, the open hold's reason and conditions (`spec`), the state and the step
  ([events.md](../reference/events.md#prioritytaskheld)). Only `waiting` moves when a lease ends.
- **Takeover and gift.** A runner claims a lapsed `waiting` key, and `priory give` claims any key.
  The new owner creates the task from its request at the workflow's start, then holds it again as
  `spec` says. The old owner drops its copy with `moved to runner <name>: its lease ended` or
  `given to runner <name>`.
- **Task posts.** `priory.task.posted` carries a task's brief, plan, results, asks, steps, progress
  and pull request, for other machines' views. Each text is cut at 4 KB and the post stays under
  64 KB ([runners.md](../daemon/runners.md#every-runners-tasks)).
- **Asks across runners.** `priory.ask.posted` carries each ask's question, options and revision.
  `priory.ask.answered` names a runner and an ask, and only that runner applies it.
- **Watches.** `priory.watch.posted` lists a runner's open waits for the intake, by resource. A
  wait's reply comes back on the log and wakes only that runner.
- **Holding a running task.** `priory hold` marks a running task and parks it at its turn's end,
  with its worktree, files and session kept ([runs.md](../daemon/runs.md#holding-a-running-task)).
- **Journals.** A trigger's journal lives on the log, so every runner reads the same entries
  ([journals.md](journals.md)). An abbot's wake reads its digest and tail at every start.

## What must travel

A task resumes on another runner at its current step. The new owner needs the parts below. The
table says which ones the log carries today.

| Part | On the log today | What the handoff adds |
| ---- | ---------------- | --------------------- |
| Step, state, generation | Yes, in `priory.task.held` | Nothing: the new owner uses them instead of the workflow's start |
| The request and its later requests | Yes, in the inbox of every runner | Nothing |
| Open holds | Yes, `spec` in `priory.task.held` | Nothing |
| Earlier step results | In part: `priory.task.posted` holds the newest 40, each text cut at 4 KB, for views | A full copy in the handoff message, since a step's prompt reads its earlier results |
| The plan and brief | In part: in the task post, cut to fit 64 KB | The full plan and brief in the handoff message |
| Open asks | The question, options and revision, in `priory.ask.posted` | Each open ask's id on the old runner, so the new owner takes its answers |
| Answers already given | Yes, `priory.ask.answered` names the old runner's ask | The new owner applies an answer to a carried ask, whether it came before or after the handoff |
| Queued prompts, such as an answer or a `say` waiting for the next run | No | Their text, in order |
| Open waits | In part: `priory.watch.posted` names each resource for the intake | Each wait's kind and condition, so the new owner registers it again and the intake wakes the new runner |
| Approvals of the current generation | No | Each approval, so an irreversible step does not ask again |
| The branch and its commits | Only what an agent pushed | The old runner pushes the branch before release (below) |
| The session's transcript | No | Nothing: the new runner starts a fresh session (below) |

All the added parts go in one new message, `priory.task.handed`, which the old owner publishes
before the hold that lets the task move. A runner reads it before the claim, as it reads `spec`
today. It has the same 64 KB bound as a task post. A task whose handoff does not fit stays `kept`
and says why on the desk.

A runner from before handoffs ignores the new message and starts a moved task from its request, as
today. So a factory upgrades every runner before it relies on handoffs.

## The worktree

The old runner pushes the task's branch before it lets the task move, and the new runner checks it
out instead of making a new branch from the base.

1. When a task enters a between-run state, the old runner looks at its worktree. With uncommitted
   or untracked files, it commits them as one commit, `WIP: handoff of <key> from <runner>`, on the
   task's branch.
2. It pushes the branch to the task's remote, and records the pushed commit in
   `priory.task.handed`.
3. Only once the push succeeds and the message is on the log does it publish the hold that lets the
   task move.
4. The new owner fetches the branch at that commit, makes its worktree there, and keeps the WIP
   commit for the agent to reword or squash. The pull request flow already squashes.

A task with no changed files and no commit past the remote pushes nothing, which is the usual case
for an abbot's wake.

**When the old machine is already asleep with uncommitted work.** It cannot push, so nothing new
reaches the remote. Two options:

- **It cannot move.** The task stays `kept`, as today, until its runner wakes or a person gives it.
  Nothing is lost, and nothing runs twice.
- **It moves and restarts the step from the last pushed commit.** The work since that push is lost
  on the new runner, and the old copy is dropped when its runner wakes, with the WIP left in its
  worktree for a person.

Recommendation: the first, for automatic moves. A task moves by itself only when its last
between-run state was published together with a pushed commit, which steps 1 to 3 guarantee for
any task that went to sleep on a reachable log. A person may choose the second with `priory give
--from-pushed`, which says what it loses: `restarts step build from commit abc1234; changes after it
stay on laptop`.

Rejected: requiring no worktree. Most tasks write code, and an abbot's wake has a `repo` too, since
a trigger without one blocks its tasks.

## The session

The new runner starts a fresh session for the step's agent, never a resumed one. Its first prompt
is a handoff prompt, ahead of any queued prompt:

```
This task moved from runner laptop to runner desktop at step build. Your earlier session stayed on laptop.
Results so far: plan (approved), build attempt 1 (failed: checks red on the migration test).
Branch priory/42-split, at abc1234. git log since the base:
abc1234 WIP: handoff of linear:ENG-7 from laptop
9f8e7d6 Split migration 41 into two
Open ask 5 was answered: "keep the old column".
```

It names the step, each earlier step's outcome and summary, the branch with `git log --oneline`
since the base, and the open asks with their answers. The step's own prompt follows, as at any
step's first run.

What is lost compared to resuming the transcript:

- The agent's reasoning, the files it read and the commands it ran in earlier turns.
- Tool output it never wrote down, such as a test failure it was about to fix.
- A conversation with a person, such as an abbot's 30-minute window after a reply.

What is kept: every result, the plan, the commits, the asks and answers, the journal and the
memories. Copying the transcript was rejected: it can hold secrets and private terms that the log
must not carry, it can be hundreds of megabytes, and `--resume` from another machine's path depends
on the Claude version. An agent that needs more context reads its journal, which the context gauge
already asks it to fill before a step ends ([sessions.md](../daemon/sessions.md#the-context-gauge)).

An abbot's wake loses almost nothing: its agent is per-task and its memory is the journal.

## Three triggers

| Trigger | Who | Which tasks | When |
| ------- | --- | ----------- | ---- |
| By hand | A person runs `priory give KEY RUNNER` | Any started task, as today, now resumed at its step | At once, or with `--force` while the owner's lease is live |
| Automatic | The new runner, at a lapsed lease | A task between runs, with its handoff on the log | When its runner's lease ends, 30 minutes after its last alive message |
| Planned | A person runs `priory away [RUNNER]` before a laptop sleeps | Every task of this runner between runs | At once, while this runner can still push and publish |

**Between runs** means the task has no live process: `asleep` on an ask or a wait, or `queued` or `ready` for its next step after earlier runs. It excludes a
running task, a task inside a code step's command, a kept process ([kept-runs.md](../daemon/kept-runs.md)),
an open consult or debate, a lead or consult task, and a held batch entry whose edge stays behind.
Such a task publishes a new hold, `handed`, which moves like `waiting` once its lease ends.

**`priory away`.** It hands each between-run task to another runner whose filters accept it, by the
same choice a takeover makes, and publishes each handoff and gift before it returns. It prints one
line per task: `moved linear:ENG-7 to desktop at step build`, or
`kept github:owner/repo#3: running, checkpoint it with priory hold`. It exits 0 when every task
moved and 1 otherwise.

## Running tasks

A run in progress stays `kept`, and nothing moves it by itself, as ADR 0003 says. A runner cut off
from the log may still be running it, so a second runner would run it twice.

A person, or `priory away --checkpoint`, asks a running task to stop at a safe point with the
existing `priory hold`: the run settles at its turn's end, the task parks, and it is then between
runs. The handoff then pushes and publishes as above, and the hold travels in `spec`, so the new
owner releases it once the person says so. `priory away --checkpoint` waits for each marked task's
turn to end, up to a `--wait` time, and reports each one still running.

`priory give --force` stays the one way to move a running task. It still restarts the step on the
new runner, from the last pushed commit, and the old runner drops its copy when it reads the claim.

## Workers and abbots

An abbot's wake is the simplest case: it usually has no commits, its memory is the journal, and its
next run reads the digest anyway. So the first automatic slice turns handoffs on for tasks labelled
`abbot=<id>` that one of the abbot's own triggers started. An abbot's workers are ordinary code
tasks, and move under the same rules as any task once the general slice lands.

The lease stays 30 minutes for every task, abbots included. A shorter lease for abbots would shuffle
their tasks on every brief network cut.

## Slices

1. **The handoff message.** `priory.task.handed` with results, plan, brief, queued prompts, open
   asks and waits, and approvals. The new owner of a gift resumes at the step instead of the
   request. `priory give` of a task with no commits beyond its base. Tests: a given task asleep on
   an ask resumes at its step on the new runner; an answer given to the old runner's ask reaches it
   once; a task without a handoff message starts over as today.
2. **The worktree.** The WIP commit, the push before release, and the checkout on the new runner.
   `priory give --from-pushed`. Tests: a given task with uncommitted files resumes on the new runner
   with them in a WIP commit; a push that fails keeps the task `kept`.
3. **Automatic moves for abbot wakes.** The `handed` hold for between-run abbot wakes. Tests: an
   asleep wake moves when its runner's lease ends and its next run starts on the other runner; a
   running wake does not move; the old runner drops the moved task once back.
4. **Automatic moves for every task.** The `handed` hold for any between-run task. Tests: a code
   task asleep on a review wait moves with its branch, and the wait's reply wakes the new runner.
5. **`priory away`.** With `--checkpoint` and `--wait`, and its per-task report.

## Open questions

1. **Should a person turn automatic moves on per factory, per lane or per workflow?**
   Recommendation: a `[runners] handoff = "abbots" | "all" | "off"` key, default `"abbots"` after
   slice 3, so a factory opts into moving code tasks.
2. **Where does the WIP commit go when a task's step forbids pushes,** such as a `detached`
   checkout or a sandbox without network? Recommendation: such a task never moves by itself.
3. **Should the old runner's worktree be removed after a move?** Recommendation: keep it until the
   sweep finds the branch on the remote, as for any retired task.
4. **How big may a handoff be?** Recommendation: 64 KB, as a task post, with the full results
   texts. A task past it stays `kept`, and the desk says why.
5. **Should `priory away` also stop new claims on this runner until it is back?** Recommendation:
   yes, until its next daemon start or `priory back`, so a laptop that closes takes no new task in
   its last seconds.
