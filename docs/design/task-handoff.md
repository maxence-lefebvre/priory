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
keeps that guarantee for a run in progress and relaxes it only for a task that sleeps, when the
task has no process anywhere.

## What exists

[runners.md](../daemon/runners.md) describes the parts this note builds on: the
[holds and leases](../daemon/runners.md#holds-and-leases) a takeover reads,
[giving a task](../daemon/runners.md#giving-a-task-to-another-runner),
[every runner's tasks](../daemon/runners.md#every-runners-tasks) and their 64 KB post,
[every runner's asks](../daemon/runners.md#every-runners-asks), and
[why no task runs twice](../daemon/runners.md#why-no-task-runs-twice). A claim carries the task's
`subjects`, and an `ended` hold says how the task ended
([ADR 0007](../adr/0007-a-tasks-subjects-join-its-requests-under-any-key.md)). Two more parts live
elsewhere: `priory hold` parks a running task at its turn's end
([runs.md](../daemon/runs.md#holding-a-running-task)), and a trigger's journal lives on the log
([journals.md](../daemon/journals.md)).

## What must travel

A task resumes on another runner at its current step. The new owner needs the parts below. The
table says which ones the log carries today.

| Part | On the log today | What the handoff adds |
| ---- | ---------------- | --------------------- |
| Step, state, generation | Yes, in `priory.task.held` | Nothing: the new owner uses them instead of the workflow's start |
| The request and its later requests | Yes, in the inbox of every runner | Nothing |
| Subjects | Yes, in `priory.task.claimed` | Nothing: the takeover's claim carries them, so a request under another key still joins the task |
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

All the added parts go in one new message, `priory.task.handoff`, which the old owner publishes
before the hold that lets the task move. A runner reads it before the claim, as it reads `spec`
today. It has the same 64 KB bound as a task post. A task whose handoff does not fit stays `kept`
and says why on the desk.

A task that may move publishes a new hold, `parked`. A runner from before handoffs never takes it:
`Hold::parse` reads a hold it does not know as `kept`, and a takeover never wins a `kept` task. So
an old runner leaves a parked task with its owner, as today. A factory upgrades every runner before
its parked tasks can move to all of them.

## No task runs twice

A runner cut off from the log keeps running its own tasks, and answers its own asks locally
([runners.md](../daemon/runners.md#a-runner-cut-off-from-the-log)). Once it published `parked`,
another runner may take the task while the cut lasts. So the old owner must not wake a parked task
on what it sees locally.

- **Before any run of a parked task, its owner reads back `kept`.** Every `parked` task goes through
  `cleared()`, as a `waiting` task does before its first run today. The owner publishes `kept` and
  starts the run only once it read that hold back from the log. A takeover published before it
  wins, and the owner drops its copy.
- **A takeover treats `parked` like `waiting`.** `wins()` lets a claim take a parked key once its
  owner's lease lapsed, or at once for a gift, and never a `kept` key.
- **A cut-off runner never wakes a parked task.** A local answer, a wait's reply or a `say` queues
  its prompt and leaves the task asleep, since the runner cannot read `kept` back. Once the log is
  back, either its `kept` lands first and the task runs there, or a takeover landed first and the
  task is dropped with the `moved` outcome.

The old copy of a moved task ends with an `ended` hold whose outcome is `moved`, as ADR 0007
defines it. The reason stays `moved to runner <name>: its lease ended` or `given to runner <name>`.

## The worktree

The old runner pushes the task's branch before it lets the task move, and the new runner checks it
out instead of making a new branch from the base.

1. When a task falls asleep, the old runner looks at its worktree. With uncommitted or untracked
   files, it commits them as one commit, `WIP: handoff of <key> from <runner>`, on the task's
   branch.
2. It pushes the branch to the task's remote, and records the pushed commit in
   `priory.task.handoff`.
3. Only once the push succeeds and the message is on the log does it publish `parked`.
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

Recommendation: the first, for automatic moves. A task moves by itself only when it published
`parked` after a pushed commit, which steps 1 to 3 guarantee for any task that went to sleep on a
reachable log. A person may choose the second with `priory give --from-pushed`, which says what it
loses: `restarts step build from commit abc1234; changes after it stay on laptop`.

Rejected: requiring no worktree. Most tasks write code, and an abbot's wake has a `repo` too, since
a trigger without one blocks its tasks.

## The outbox

A task moves only when its outbox holds no `uncertain` prompt
([outbox.md](../daemon/outbox.md#prompt-states)). Such a prompt may or may not have reached the
agent, and a fresh session on the new runner could not tell either. The task stays `kept` and the
desk shows the outbox's reason, `a prompt was typed but never confirmed: <text>`, until a person
settles the prompt. A prompt that was never typed travels as a queued prompt.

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
| Automatic | The new runner, at a lapsed lease | A parked task, with its handoff on the log | When its runner's lease ends, 30 minutes after its last alive message |
| Planned | A person runs `priory away [RUNNER]` before a laptop sleeps | Every task of this runner that may park | At once, while this runner can still push and publish |

**A task that may park** is `asleep` on an ask or a wait, or one that `priory away` parks. It has no
live process. A `queued` or `ready` task between steps does not park: it starts its next run within
seconds, and parking it would publish a hold at every step boundary. A task never parks while it
runs, while a code step's command runs, while it has a kept process
([sessions.md](../daemon/sessions.md#kept-runs)) or an open consult or debate, or while it is a lead or
consult task, or a held batch entry whose edge stays behind.

**`priory away`.** It hands each task that may park to another runner whose filters accept it, by
the same choice a takeover makes, and publishes each handoff and gift before it returns. It prints
one line per task: `moved linear:ENG-7 to desktop at step build`, or
`kept github:owner/repo#3: running, checkpoint it with priory hold`. It exits 0 when every task
moved and 1 otherwise.

## Running tasks

A run in progress stays `kept`, and nothing moves it by itself, as ADR 0003 says. A runner cut off
from the log may still be running it, so a second runner would run it twice.

A person, or `priory away --checkpoint`, asks a running task to stop at a safe point with the
existing `priory hold`: the run settles at its turn's end, the task parks, and it may then move.
The handoff then pushes and publishes as above, and the hold travels in `spec`, so the new owner
releases it once the person says so. `priory away --checkpoint` waits for each marked task's turn
to end, up to a `--wait` time, and reports each one still running.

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

1. **The handoff message.** `priory.task.handoff` with results, plan, brief, queued prompts, open
   asks and waits, and approvals. The new owner of a gift resumes at the step instead of the
   request, and its claim carries the task's subjects. `priory give` of a task with no commits
   beyond its base. Tests: a given task asleep on an ask resumes at its step on the new runner; an
   answer given to the old runner's ask reaches it once; a task without a handoff message starts
   over as today; the old copy ends with the `moved` outcome.
2. **The worktree.** The WIP commit, the push before release, and the checkout on the new runner.
   `priory give --from-pushed`. Tests: a given task with uncommitted files resumes on the new runner
   with them in a WIP commit; a push that fails keeps the task `kept`.
3. **Automatic moves for abbot wakes.** The `parked` hold for asleep abbot wakes, with every run of
   a parked task behind `cleared()`. Tests: an asleep wake moves when its runner's lease ends and
   its next run starts on the other runner; a running wake does not move; a cut-off old owner that
   gets a local answer does not run the wake; the old runner drops the moved task once back; a task
   with an `uncertain` prompt stays `kept`; a runner from before handoffs does not take a parked
   task.
4. **Automatic moves for every task.** The `parked` hold for any asleep task. Tests: a code task
   asleep on a review wait moves with its branch, and the wait's reply wakes the new runner.
5. **`priory away`.** With `--checkpoint` and `--wait`, and its per-task report.

## Open questions

Each question has a recommendation, and stays open for the maintainer.

1. **Where does a person turn automatic moves on?** Recommendation: per runner, with a `roam` key in
   `runners/<host>.toml`, off by default. Its values are `"off"`, `"abbots"` and `"all"`, so each
   machine opts in, and opts into code tasks apart from abbot wakes.
2. **Where does the WIP commit go when a task's step forbids pushes,** such as a `detached`
   checkout or a sandbox without network? Recommendation: such a task never moves by itself. A
   person may still give it.
3. **Should the old runner's worktree be removed after a move?** Recommendation: keep it until the
   sweep finds its branch on the remote, as for any retired task.
4. **How big may a handoff be?** Recommendation: keep the 64 KB cap of a task post, with the full
   results texts. Past it the task stays `kept`, and the desk says why. Measure how often real tasks
   pass it before slice 4.
5. **Should `priory away` also stop new claims on this runner?** Recommendation: yes, so a laptop
   that closes takes no new task in its last seconds. The stop clears itself when the runner comes
   back after its own lease lapsed, and `priory back` clears it at once.
