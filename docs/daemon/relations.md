# Relations

A relation records how one task relates to another. It changes no routing: it tells a person, or
an agent that reads the task, where the work came from. The task JSON lists each task's relations,
on either side, as `relations` (see [serve.md](../reference/serve.md#tasks)).

## Kinds

Each relation reads `TASK KIND OTHER`, such as `5 fixes 3`:

| Kind | `TASK` ... `OTHER` |
| ---- | ------------------ |
| `builds-on` | builds on the other's work |
| `fixes` | fixes what the other merged |
| `takes-up` | takes up the other after it was dropped, failed or handed over |
| `relates` | relates to the other in another way, with no direction: `5 relates 3` and `3 relates 5` are one relation |

A task never relates to itself, and a pair holds each kind once. Each relation stores who recorded
it, as `by`, and when, as `created`.

## Recording a relation

| Way | Records | `by` |
| --- | ------- | ---- |
| `priory relate TASK KIND OTHER` | that relation | `$USER`, or `person` when it is unset |
| The [`relate`](../reference/tools.md#relatekind-task) tool | that the caller's own task relates to `task` | `agent` |
| `--relates KIND:TASK` on `priory request` or `priory add` | that the new task relates to `TASK` | `request` |
| A new task on the key of a dropped or failed task | that it `takes-up` the latest such task | `priory` |
| A new task whose request links a merged pull request | that it `fixes` each other task that owns it | `priory` |
| A batch's go | that an entry `builds-on` each entry it waits on (see [batches.md](batches.md)) | `priory` |
| A duplicate's event that pairs two tasks | that the duplicate's task `relates` to the other (see [routing.md](routing.md#two-tasks-on-the-same-work)) | `priory` |
| A `hand_over` | that the receiving task `takes-up` the one that handed over | `agent` |

`priory relate` writes the state file directly, as `priory subscribe` does. It records nothing,
and exits 1, for an unknown kind, a task that does not exist, or a task related to itself.
`--remove` removes the relation. `priory request` and `priory add` refuse a malformed `--relates`,
or one whose task the state file lacks, before they publish anything. The web view's Add control
gets the same refusal for a missing task. The daemon skips such a relation in a request that
reaches it. The `relate` tool does not end the turn, and records relations of the caller's own
task only.

## Relations of a new task

The daemon records these two in the transaction that creates the task:

- `takes-up`: a key frees up when its task ends, so a new request on it starts a new task, which
  takes up the old one. `priory revive` brings back the same task instead, and records nothing.
- `fixes`: the new task's request text, an issue body included, links a pull request whose merged
  close the inbox holds. Each other task that owns that pull request, by key, stack or wait, gets
  the relation. A `fixes` relation does not say the fixed work was wrong: `priory report risk`
  lists it as a candidate, and a person decides with `priory label` (see [trace.md](trace.md#risk)).

## `priory tasks --graph`

`priory tasks --graph [TASK]` prints the tasks related to `TASK` as an indented tree, each line the
task's id, key and state, then the relation that reached it. Without `TASK`, it prints one tree per
group of linked tasks, each from its lowest id:

```text
1 cli:login done
  2 cli:login-ui running (2 builds-on 1)
    3 cli:login-ui-fix queued (3 fixes 2)
  4 cli:docs done (4 relates 1)
```

A tree shows each task once, so it leaves out a relation that closes a loop. `--mermaid` prints a
Mermaid flowchart, as `priory draw` does, with every relation between the tasks as a link.
