# Scripts before and after a task

This page explains how a trigger names two scripts of the factory. `pre` runs before an
event becomes a task request, and can drop the request or change it. `post` runs when the task
ends, to notify, move an issue or label a pull request, with no change to the workflow. It holds
the model, the slices, and the open questions with a recommendation for each.

Status: partly built. The first slice, `pre`, is built, as [pre.md](../intake/pre.md) describes,
and so are later slices 1, 3, 4 and 5. The second slice, `post`, and later slice 2, declared
secrets in `env`, are not built.

Both scripts are code a person wrote and merged into the factory. That is Principle 2 of the
[PRD](../prd.md#principles): code decides what code can decide. A filter on a Sentry level needs
no model.

## The model

### The two keys

```toml
source = "sentry"
on = "issue.created"
repo = "owner/name"
filter = { project = "api" }
workflow = "bug-investigation"
key = "issue.id"

[pre]
argv = ["scripts/sentry-pre", "--min-level", "error"]
timeout = "10s"
env = ["AMPLITUDE_READ_TOKEN"]

[post]
argv = ["scripts/notify-slack", "#api-alerts"]
timeout = "30s"
autonomous = "Posts the task's outcome to #api-alerts and labels its pull request."
```

### Rules both scripts share

1. **`argv` comes from the factory only.** It is an array in the trigger file. Priory execs it as
   it is, never through a shell. `argv[0]` is a path inside the factory folder, and `priory
   check` refuses one that leaves it or is not an executable file, as it does for `deliver`.
2. **Event and task text arrive on stdin only.** No field of an event, a request or a task is
   ever put in an argument, an environment variable or a shell line. An issue title that holds
   `$(...)` reaches the script as bytes of a JSON string.
3. **The environment is a short list**: `PATH`, `LANG`, `HOME`, the Priory variables named
   below, and the names in `env`, copied from the process that runs the script. A script that
   needs a token to read another system names it there. Once
   [agent-credentials.md](agent-credentials.md) is built, `env` takes declared secrets.
4. **A timeout and an output cap.** `timeout` defaults to 10 seconds for `pre` and 30 for `post`,
   and `priory check` refuses more than 60 seconds for `pre` and 10 minutes for `post`. It counts
   from the start, the writing of stdin included, so a script that never reads its input is
   killed like any other. Past it, the script and its process group are killed. Priory reads
   both streams as they come and stores at most 64 KiB of stdout and 64 KiB of stderr. A script
   that prints more on either is killed and counts as failed. Priory keeps the last 2000 bytes
   of stderr.
5. **The working folder is the factory folder**, with stdin closed after the JSON.
6. **What a script prints is still untrusted text.** It was computed from an event an outsider
   wrote. It reaches an agent's prompt as the event's own text does, and no part of it is ever a
   command.

### `pre`: before the request

Built: [pre.md](../intake/pre.md) describes what the script gets, what its exit decides, when it
fails, the one decision per event, and where it runs. A `pre` script must be safe to run twice, so
effects belong to `post` or to a step.

### `post`: after the task

The daemon runs `post` when a task ends: `done`, `failed` or `dropped`, a cancel included. `done`
means done: for a task that waits on its checks gate, after the gate.

Stdin is the task as `priory task ID --json` prints it. The environment adds `PRIORY_TASK`,
`PRIORY_STATE` (`done`, `failed` or `dropped`), `PRIORY_HOME`, `PRIORY_DB` and `PRIORY_FACTORY`,
as a `run` action's does. Those values are Priory's own, never event text.

The daemon treats it as it treats a command an answer runs
([tools.md](../reference/tools.md#commands-an-answer-runs)):

- It stores the script as an action, with the task's generation, in the transaction that ends
  the task, and starts it at its next tick.
- It runs at most once per task and generation. A daemon that restarts while it runs kills it
  and ends the action `uncertain`. It never runs it again by itself.
- Its exit changes nothing about the task. A `failed` or `uncertain` action adds a desk item with
  the tail of its output, and `priory actions retry ID`, a person's verb, runs it again.
- A revived task that ends again runs `post` again, for its new generation.
- `priory actions` lists it with its status, exit and tails.

#### `post` and Principle 4

A `post` script posts to Slack, labels a pull request or moves an issue. Those are effects
nobody can take back, and no person approves each one. Principle 4 allows that in one way: the
factory marks it autonomous with a reason.

So `post` needs `autonomous = "<reason>"`, a sentence a person wrote. `priory check` refuses a
`post` without it, and `priory check --explain` lists each trigger's `post` script and its reason
in its table of what runs with no human decision. A factory that wants a person before the
effect uses a workflow step with an approving human step, which is what steps are for.

The tool guard does not read a `post` script: it guards agents. The script is the factory's code,
reviewed in the pull request that added it, as the `gate` and `deliver` are.

#### Where `post` runs

On the runner that owns the task when it ends, by that runner's daemon, from its checkout of the
factory. A machine that only views runs nothing.

#### How `post` differs from a workflow's last code step

| | `post` on a trigger | A last `run` step in the workflow |
| --- | --- | --- |
| Runs when | the task ends, however it ends: `done`, `failed`, `dropped`, cancelled | the task reaches that step |
| Runs for a failed or cancelled task | yes | no |
| Runs relative to the checks gate | after it | before it, unless the step sets `after = "merged"` |
| Can change the task | no | yes: its outcome moves the task |
| Its failure | a desk item; the task stays as it ended | the step's `failed` outcome |
| Can wait for a person's approval | no: it is `autonomous` with a reason | yes: a human step `approves` it |
| Belongs to | the trigger: two triggers of one workflow notify differently | the workflow: every trigger gets it |
| Recorded as | an action, and a `factory.task.post` record | a step, with `factory.step.ended` |
| Input | the task's JSON on stdin | `PRIORY_TASK`, and the worktree |

Use a step when the effect is part of the work, needs an approval, or decides what happens next.
Use `post` to tell the world how a task ended.

### What the trace records

| Record | Written by | When | Fields |
| ------ | ---------- | ---- | ------ |
| `factory.task.post` | the daemon | a `post` action ends | task, generation, attempt, state, script, status, exit, seconds |

[events.md](../reference/events.md) lists the records `pre` writes. A `factory.task.post`
record's id derives from its task, generation and attempt, so a retry is its own record.

## The first slice: `pre`

Built: [pre.md](../intake/pre.md) describes it, and
[How to filter and enrich events with a script](../filtering-and-enriching-events.md) shows how to
write one.

## The second slice: `post`

Not built.

1. `[post]` on a trigger, with `argv`, `timeout`, `env` and the required `autonomous`, and its
   check rules.
2. The action stored when a task ends, its run, and the `uncertain` end after a restart.
3. The desk item for a failed or uncertain action, and `priory actions retry ID` in the
   `priory-person` guard.
4. The `factory.task.post` record, and the `--explain` table's rows.
5. [triggers.md](../reference/triggers.md), [desk.md](../daemon/desk.md),
   [cli.md](../reference/cli.md) and the how-to guide.

Tests, through the CLI:

- A task that reaches `done` runs the script once, with the task's JSON on stdin and
  `PRIORY_STATE=done`. The same for a task that failed, one a result sent to `stop`, and one a
  person cancelled, each with its state.
- A task with a pull request runs `post` after its checks turn green, and not when its workflow
  reaches `done` before them.
- A task whose summary holds `$(...)` and quotes reaches stdin byte for byte and appears in no
  argument.
- A script that exits 1 leaves the task `done`, adds a desk item with its stderr tail, and
  `priory actions retry` runs it again. The verb is refused in a run's pane.
- A daemon stopped while the script runs ends the action `uncertain` at its next start and does
  not run it again.
- A revived task that ends again runs the script a second time, and the first generation's
  action stays as it was.
- A task of a factory of two runners runs `post` on the runner that owns it, once.
- A trigger with `post` and no `autonomous` fails `priory check` with its line, and
  `priory check --explain` lists the script with its reason.
- A script past its timeout is killed with its children and ends `failed`.

## Later slices

1. Built: `pre` for `priory add` and `priory request`. See
   [cli.md](../intake/cli.md#the-pre-script).
2. Not built. Declared secrets in `env`, from [agent-credentials.md](agent-credentials.md).
3. Built: `priory report intake`. See [trace.md](../daemon/trace.md#intake).
4. Built: a `pre` that asks. See [pre.md](../intake/pre.md#asking-a-person).
5. Built: scripts beside the poll. See [pre.md](../intake/pre.md#scripts-at-once).

## Open questions

The maintainer approved every recommendation below on 2026-11-22.

1. **Does `post` need `autonomous`?** It adds a line to every trigger that only posts to a
   channel. Without it, a trigger file could label and close things with nothing in
   `--explain` saying so. Recommendation: require it. One sentence is cheap, and it keeps
   Principle 4 without an exception.
2. **Should `post` run for a task that was dropped before any run?** A request dropped by a
   person on the desk never did work. Recommendation: yes, with `PRIORY_STATE=dropped`. The
   script has the task's JSON and can exit early when it holds no result. One rule is easier to
   explain than two.
3. **Is `post` retried by itself?** A notification sent twice is a small harm, and an issue moved
   twice can be a large one. Recommendation: never. It runs at most once, and a person retries
   from the desk, as for a command an answer runs.
