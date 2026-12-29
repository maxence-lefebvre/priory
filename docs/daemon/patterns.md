# Failure patterns

A failure pattern is a set of tasks that stopped at one step for the same reason. One failed task
is a `failed` row on the desk. Nine tasks that failed at `implement` this week for the same reason
are a pattern: a fault in the factory rather than in one task. Priory groups them so a person sees
the fault once, fixes the factory, and checks the fix on the tasks that showed it. The design note,
[failure-patterns.md](../design/failure-patterns.md), explains why.

[cli.md](../reference/cli.md) lists the `priory patterns` commands and their flags.

## Finding patterns

`priory patterns find` reads five kinds of evidence from a window, the last `24h` by default:

| Kind | Evidence | Step | Text |
| ---- | -------- | ---- | ---- |
| `failed` | A task that stopped as `failed` in the window | The step it stopped at | Its reason |
| `blocked` | A task that stopped as `blocked` in the window, even if it was resumed since | The step it stopped at | Its reason |
| `repaired` | A `factory.task.repaired` record of the window | The record's step | Its cause |
| `marked-wrong` | A `priory label TASK wrong` mark of the window that no `--clear` withdrew | The step that graded the task, else the step it sits at | `marked wrong by a person` |
| `commented-wrong` | A comment verdict of the window that no `--clear` withdrew ([verdicts.md](verdicts.md)) | The step the verdict judges, else the step it sits at | `commented wrong by a person` |

It groups the evidence by workflow, step and signature. The signature is the text's first line in
lower case, with each number and each hex word of 7 or more characters with a digit replaced by
`#`, runs of space collapsed, and at most 120 characters. So `cargo test failed: 3 tests failed in
41s` and `cargo test failed: 12 tests failed in 9s` are one pattern. A pattern's id is the first 8
hex digits of the SHA-256 of its workflow, step and signature, so the same failure next week joins
the same pattern.

For each piece of evidence that no earlier record holds, it appends one `factory.pattern.matched`
record to the trace ([trace-schema.md](../trace-schema.md#factorypatternmatched)). A pattern is the
records of its id, so it needs no table, and a second run over one window records nothing new. A
stopped task counts once per generation and reason. The text is redacted of credential shapes
before it is recorded.

The state logs each stop when it happens: each time a task becomes `failed` or `blocked`, a
trigger adds a row to `task_stops` with the step, the reason and the time. A reason written after
the stop fills an empty one. A note appended to the reason later, such as the daemon's word on a
cloud session, leaves the row as it is, so the task counts once. `find` reads that log, so a task
that blocked and was resumed before `find` ran is still found.

The [`dreaming`](../../examples/dreaming/README.md) starter runs `find` each night from a schedule
trigger, in a workflow of one code step that costs no model.

## On the desk

The desk shows one `pattern` row for each open pattern of at least 2 tasks, titled `tasks stopped
for one reason`. The factory's [`[patterns] least`](../reference/factory.md#patterns) raises that
number:

```text
implement/implement: 5 tasks stopped for one reason: cargo test failed: 12 tests failed in 9s; see it with `priory patterns show 3fa2b1c0`
```

It has no task and no snooze. See [desk.md](desk.md). `priory patterns` lists the same patterns,
and `--all` adds those of a single task, closed or dismissed.

## Closing and dismissing

A pattern's state is `open`, `closed` or `dismissed`.

- `priory patterns close` closes a pattern once a fix merged, and it leaves the desk. A task that
  stops after the close and matches it opens it again, with its whole count: the fix did not hold.
  A task found after the close that stopped before it leaves it closed.
- `priory patterns dismiss` says it is no pattern. It never opens again, though `find` still
  records its matches.

Each appends a `factory.pattern.closed` record. Closing a closed pattern, or closing or dismissing
a dismissed one, fails. Only a person runs them: the guard refuses both inside a run.

## Capturing a pattern's tasks

`priory patterns capture ID --into FOLDER` captures each task of the pattern into
`FOLDER/task-<id>`, as [`priory bench capture`](bench.md#capture) does. It skips, with a line, a
task that cannot be captured or whose folder exists, and fails when it captured none. A `failed` or
`blocked` task that reached no irreversible step is captured up to the step it stopped at. Only a
person runs it.

Add the folders to a benchmark's `cases`, then compare the fix on them with `priory bench FILE
--base main --head <fix>` ([bench.md](bench.md#compare)) before a person merges it.

## Limits

- `find` reads the state file of the runner that runs it. In a factory of several runners, it
  covers that runner's tasks.
- A signature groups texts that differ only in numbers and hashes. Two reasons that name different
  files or branches are two patterns.
- Nothing proposes the fix yet. See the design note's later slices.
