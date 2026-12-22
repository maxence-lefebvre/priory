# Identity and ownership

This page explains how Priory knows that two requests are about one piece of work, and which runner
owns a task for it. The answer has three parts, in order: a task names its **subjects**; a subject
has **one active task in the whole factory** unless a request asks to run alongside it; and a task
**moves only when nothing of it runs anywhere**. The [v2 note](v2.md) leads on scope and order, and
links here for identity.

Status: partly built. Subjects and the rule of
[ADR 0008](../adr/0008-a-request-about-an-issue-another-workflow-holds-starts-nothing.md) are on
`main`. Moves are designed in [task-handoff.md](task-handoff.md) and
[runner-moves.md](runner-moves.md). Pull request aliases are an
[open problem](#open-problem-pull-request-aliases).

## Why

A task's key names its work, and every dedupe once compared keys: the claim, the router's join and
the keep-busy picker's skip. One issue can reach a factory under two keys. A person's
`priory request --key ENG-7` makes `cli:ENG-7`, and a pool pick of the same issue makes
`linear:ENG-7`. Both tasks ran, and a factory of two runners built some issues twice, with two pull
requests each ([ADR 0007](../adr/0007-a-tasks-subjects-join-its-requests-under-any-key.md)). The
same happened across workflows: an `implement` request built an issue that a `groom` task on another
runner was about to build (ADR 0008).

A started task also stays on the runner that claimed it
([runners.md](../daemon/runners.md#holds-and-leases)). A task asleep on an ask stalls while that
runner is away, even when no process runs and another runner is free.

## What exists

- **Subjects.** A task request carries `subjects`, the tracker items it is about
  (`crates/priory-core/src/route.rs:77-79`). A GitHub or Linear key is its own subject, and
  `priory request` resolves `ENG-7` or `cli:ENG-7` to `linear:ENG-7` when a Linear trigger may hold
  team `ENG` (`crates/priory-intake/src/subjects.rs:7-35`). The table of what sets them is in
  [task-requests.md](../intake/task-requests.md#subjects).
- **Joins and settles.** A request finds the active task of its workflow about one of its subjects
  (`crates/priory-core/src/subjects.rs:41-57`). A pool's refill of an issue whose last task ended
  done settles with no run (`crates/priory-core/src/subjects.rs:596`).
- **Claims.** A fresh claim loses to an earlier claim of another key, in the same workflow, that
  holds one of its subjects and has not ended (`crates/priory-core/src/subjects.rs:328`,
  [runners.md](../daemon/runners.md#claims)). Every runner reads one log order, so all agree.
- **Other workflows.** A request about a subject that an active task of another workflow holds, on
  any runner, starts nothing unless it carries `alongside`. The CLI refuses it before it publishes,
  and the daemon records it `skipped` and reoffers it only after the holder ends `failed` or
  `dropped` (`crates/priory-core/src/subjects.rs:149`, ADR 0008).
- **Holds.** A task that never started may move to another runner by itself once its owner's lease
  ends, and a started task stays (`crates/priory-core/src/runners.rs:2912-2918`,
  [ADR 0003](../adr/0003-runners-own-tasks-through-claims-and-leases-on-the-shared-log.md)).
  `priory give --force` moves any task, a running one too, when a person accepts that it may run on
  two runners until the old one reads the claim
  ([runners.md](../daemon/runners.md#giving-a-task-to-another-runner)).

## The model

### A subject names the work, a key names the task

The key stays the task's identity: `priory cancel cli:ENG-7` still names its task, and a key says
which events are the same work. The subject says which tracker item that work is for. Two keys with
one subject are two names for one piece of work. "Subject" is the one term for this identity in the
docs, help and views. A key that names no tracker item, such as `cli:docs-1`, has no subject and
joins only its own key.

### One active task per subject

While a task about a subject is active, a second request about it in the same workflow joins that
task. A request of another workflow, such as a ship after a triage, starts nothing: it is
`skipped`, and it runs only once the holder ends `failed` or `dropped`, or when the person asks for
it with `--alongside` (ADR 0008). In a factory of several runners, the claim carries the subjects,
so the rule holds across runners with no extra message.

An `ended` hold says how the task ended (`done`, `failed`, `workflow`, `person`, `moved`) and who
decided. That outcome is what lets a repeat settle, and a skipped request be reoffered, on any
runner.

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

1. **Subjects.** On `main`: the `subjects` field, joins by subject and workflow, settling, and
   claims that carry subjects (ADR 0007).
2. **One active task per subject across workflows.** On `main`: `alongside`, the CLI's refusal and
   the daemon's `skipped` record (ADR 0008).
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
