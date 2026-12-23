# Identity and ownership

This page explains how Priory knows that two requests are about one piece of work, and which runner
owns a task for it. The answer has three parts, in order: a task names its **subjects**; a subject
has **one active task in the whole factory** unless a request asks to run alongside it; and a task
**moves only when nothing of it runs anywhere**. The [v2 note](v2.md) leads on scope and order, and
links here for identity.

Status: partly built. Slices 1 and 2 are built: subjects and the rule of
[ADR 0008](../adr/0008-a-request-about-an-issue-another-workflow-holds-starts-nothing.md).
Slice 3, moves, is designed in [task-handoff.md](task-handoff.md) and
[runner-moves.md](runner-moves.md). Pull request aliases are an
[open problem](#open-problem-pull-request-aliases).

## Why

A started task stays on the runner that claimed it
([runners.md](../daemon/runners.md#holds-and-leases)). A task asleep on an ask stalls while that
runner is away, even when no process runs and another runner is free.

## The model

### A subject names the work, a key names the task

Built: [task-requests.md](../intake/task-requests.md#subjects) describes subjects, and
[ADR 0007](../adr/0007-a-tasks-subjects-join-its-requests-under-any-key.md) says why.

### One active task per subject

Built: [task-requests.md](../intake/task-requests.md#subjects) and
[runners.md](../daemon/runners.md#claims) describe it, and ADR 0008 says why.

### A task moves only when nothing of it runs anywhere

No task runs twice, so a task moves only when no process of it runs on any machine. That covers a
`waiting` task, a task asleep on an ask or a wait, and a started task between two steps.
[task-handoff.md](task-handoff.md#no-task-runs-twice) designs what travels with the task and the
`parked` hold. [runner-moves.md](runner-moves.md#how-the-other-runner-claims-it) designs a move by
the owner's consent on the log, for a waiting task and for a task
[at a step boundary](runner-moves.md#move-at-a-step-boundary). This page does not restate either.

`priory give --force` is the one exception today, and it stays one: a person moves a running task on
purpose.

A moved task keeps its subjects, so its claim on the new runner still holds them. The old copy ends
with the `moved` outcome.

## Slices

1. **Subjects.** Built: [task-requests.md](../intake/task-requests.md#subjects) describes it.
2. **One active task per subject across workflows.** Built:
   [task-requests.md](../intake/task-requests.md#subjects) describes it.
3. **Moves.** The slices of [task-handoff.md](task-handoff.md#slices) and
   [runner-moves.md](runner-moves.md#later-slices), in their own order.

## Open problem: pull request aliases

Today a pull request's key is its own subject (`crates/priory-intake/src/subjects.rs:7-14`). An
earlier draft made a pull request a task opened an alias of that task's subjects, so a review
request keyed by the pull request would carry the issue's subject too. Under ADR 0008 that request
would be `skipped` while the task that opened the pull request still holds the issue, which is
usually the case while the pull request is under review. So no slice plans aliases. A design must
answer three things first:

1. **Where the alias lives on the log.** Every runner must derive the same alias from the same log
   order, as it derives claims. A field on the task's `priory.task.held`, a message of its own, or
   the `open-pr` result are each candidates, and each changes what an older runner sees.
2. **An alias that arrives after a claim.** A review request can be claimed before any runner reads
   the alias. The design must say whether that claim stands, is moved, or ends, and how every runner
   agrees.
3. **A gate over live runners.** A runner on an older build ignores the alias, so it would claim and
   run a request that newer runners skip. The design needs a rule that turns aliases on only once
   every live runner reports a build that reads them.

It must also say how a request keyed by the pull request reaches its opener's task without the
ADR 0008 skip, such as by joining the holder when the holder opened the pull request.

## Open questions

Each question has a recommendation, and stays open for the maintainer.

1. **Does a subject's alias span repositories?** Recommendation: yes, since a Linear issue can lead
   to pull requests in two repositories.
2. **Should a key that names no tracker item get a subject?** Recommendation: no. A person's
   request about no tracker item is its own work, and its key already dedupes it.
