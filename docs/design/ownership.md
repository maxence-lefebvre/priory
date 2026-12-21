# Identity and ownership

This page explains how Priory knows that two requests are about one piece of work, and which runner
owns a task for it. The answer has three parts, in order: a task names its **subjects**; a factory
holds **one claim per subject per workflow**; and only a **sleeping task moves** between runners,
through a `parked` hold. The [v2 note](v2.md) leads on scope and order, and links here for identity.

Status: partly built. Slice 1, subjects, is on `main`. Slices 2 and 3 are designed.

## Why

A task's key names its work, and every dedupe once compared keys: the claim, the router's join and
the keep-busy picker's skip. One issue can reach a factory under two keys. A person's
`priory request --key ENG-7` makes `cli:ENG-7`, and a pool pick of the same issue makes
`linear:ENG-7`. Both tasks ran, and a factory of two runners built some issues twice, with two pull
requests each ([ADR 0007](../adr/0007-a-tasks-subjects-join-its-requests-under-any-key.md)).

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
  (`crates/priory-core/src/subjects.rs:41-59`). A pool's refill of an issue whose last task ended
  done settles with no run (`crates/priory-core/src/subjects.rs:339`).
- **Claims.** A fresh claim loses to an earlier claim of another key, in the same workflow, that
  holds one of its subjects and has not ended (`crates/priory-core/src/subjects.rs:128-131`,
  [runners.md](../daemon/runners.md#claims)). Every runner reads one log order, so all agree.
- **Holds.** A task that never started may move to another runner by itself, and a started task
  stays (`crates/priory-core/src/runners.rs:2982`,
  [ADR 0003](../adr/0003-runners-own-tasks-through-claims-and-leases-on-the-shared-log.md)).

## The model

### A subject names the work, a key names the task

The key stays the task's identity: `priory cancel cli:ENG-7` still names its task, and a key says
which events are the same work. The subject says which tracker item that work is for. Two keys with
one subject are two names for one piece of work. "Subject" is the one term for this identity in the
docs, help and views. A key that names no tracker item, such as `cli:docs-1`, has no subject and
joins only its own key.

### One claim per subject per workflow

While a task about a subject is active, a second request about it in the same workflow joins that
task. A request of another workflow, such as a ship after a triage, starts its own task: one subject
can have one active task per workflow at once. In a factory of several runners, the claim carries
the subjects, so the rule holds across runners with no extra message. A request that no runner
joined is offered again once the claim that held its subject ends, so none is lost.

An `ended` hold says how the task ended (`done`, `failed`, `workflow`, `person`, `moved`) and who
decided. That outcome is what lets a repeat settle on any runner.

### Only a sleeping task moves

A task with a run in progress never moves, so no task runs twice. A task asleep on an ask or a wait
has no process anywhere, and it may move. It says so with a new hold, `parked`. A takeover treats a
parked task like a waiting one, and the owner reads `kept` back from the log before any run of a
parked task. [task-handoff.md](task-handoff.md#no-task-runs-twice) holds the full design, with what
travels with the task.

A moved task keeps its subjects, so its claim on the new runner still holds them. The old copy ends
with the `moved` outcome.

## Slices

1. **Subjects.** On `main`: the `subjects` field, joins by subject and workflow, settling, and
   claims that carry subjects (ADR 0007).
2. **The `parked` hold.** First for abbot wakes, then for every asleep task, as slices 3 and 4 of
   [task-handoff.md](task-handoff.md#slices) describe.
3. **Aliases for pull requests.** A pull request a task opened becomes an alias of that task's
   subjects, so a request keyed by the pull request carries the issue's subject too. This is
   slice 4 of the [v2 note](v2.md#recommendation-rebuild-in-place).

## Open questions

Each question has a recommendation, and stays open for the maintainer.

1. **Does a subject's alias span repositories?** Recommendation: yes, since a Linear issue can lead
   to pull requests in two repositories.
2. **Should a key that names no tracker item get a subject?** Recommendation: no. A person's
   request about no tracker item is its own work, and its key already dedupes it.
