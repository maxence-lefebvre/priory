# Trace schema

Status: draft, 2026-11-17. Proposed as a shared format, so any factory can emit it and any
measurement tool can read it.

A factory appends one record each time a workflow step ends. A later judgement about that step, such
as a revert, arrives as a second record that points at the first. Each record is a [CloudEvents
1.0](https://cloudevents.io) event in JSON, and the fields below live in `data`.
[`factory.step.ended`](#factorystepended) shows a whole record; the other examples show only the
fields a record adds to the shared ones.

## Shared fields

A record carries those of these that its entry names. "The task fields" means `factory`,
`factory_revision`, `workflow`, `task`, `key`, `generation`, `step` and `machine`.

| Field              | Meaning |
| ------------------ | ------- |
| `factory`          | The factory's name |
| `factory_revision` | The commit of the factory's files, so runs of two configs can be compared. Absent, or null, when no commit holds the factory folder |
| `workflow`         | The workflow the task runs |
| `task`             | The task's id |
| `key`              | What the task works on, prefixed by its source |
| `lane`             | A `<team>/<theme>` grouping; absent without one |
| `run`              | The agent run the record is about |
| `generation`       | Starts at 1 and grows each time the task is revived |
| `step`             | A step's id in the workflow: the task's, or the run's where the entry says so |
| `machine`          | Where it happened. Absent, or null, when unknown |
| `harness`, `model` | The run's harness and model |
| `tokens`           | `input`, `output`, `cache_read`, `cache_write`, summed over the turns the record covers, and `cache_write_1h`, the part of `cache_write` the cache keeps for 1 hour, when above zero |

## `factory.step.ended`

A workflow step ended. A step missing from the loaded workflow appends none. Carries the task
fields, and `lane` and `run` when it has them.

```json
{
  "specversion": "1.0",
  "id": "0196f1c2-7a3e-7c41-9b2d-5e8f0a1b2c3d",
  "source": "factory://example/desktop",
  "type": "factory.step.ended",
  "time": "2026-11-17T16:20:05Z",
  "datacontenttype": "application/json",
  "data": {
    "factory": "example",
    "factory_revision": "999daf0",
    "workflow": "implement",
    "task": "0196f1b0-0000-7000-8000-000000000001",
    "key": "github:example/app#42",
    "lane": "3D/mobile",
    "run": "0196f1b0-0000-7000-8000-000000000002",
    "generation": 1,
    "step": "plan",
    "decider": "model",
    "effect": "reversible",
    "outcome": "green",
    "harness": "claude-code",
    "model": "claude-opus-5-5",
    "machine": "desktop",
    "started": "2026-11-17T16:12:41Z",
    "duration_ms": 444000,
    "tokens": { "input": 51234, "output": 3120, "cache_read": 402113, "cache_write": 20480 }
  }
}
```

| Field              | Required | Meaning |
| ------------------ | -------- | ------- |
| `run`              | no       | The agent run that produced the step; absent for `human` and `code` |
| `decider`          | yes      | `code`, `model` or `human` |
| `effect`           | yes      | `none`, `read`, `reversible` or `irreversible` |
| `outcome`          | yes      | The label that chose the next step, such as `approved` or `failed`. `written` for a person's written answer to a human step, which sends the task back to the model step it ran last that is neither irreversible nor a debate. `redirected` for a written answer to a `plan` task's approval, which sends the task back to its grading step, or to a score gate's ask, which sends each task it holds back to its gated step |
| `grade`            | no       | For a `model` step whose outcome is `red`, `yellow` or `green`: that outcome |
| `harness`, `model`, `tokens` | no | For `model` steps |
| `kit_hash`         | no       | For `model` steps: a hash of the factory's skills, instructions and memories the run got; absent when it got none of them. See [skills.md](daemon/skills.md) |
| `kit_commit`       | no       | For `model` steps: the commit of the factory's `[kit]` repository the run got; absent without one. See [skills.md](daemon/skills.md#a-kit-repository) |
| `memories_commit`  | no       | For `model` steps: the commit of the factory's `[memories]` repository the run got; absent without one. See [skills.md](daemon/skills.md#a-memories-repository) |
| `sandbox`          | no       | For `model` steps: the sandbox the run's agent started in; absent without one. See [sandboxes.md](daemon/sandboxes.md) |
| `session_start_ms` | no       | For `model` steps: the time from the run's launch to its harness's `SessionStart`, jailed or not; absent when it never started |
| `started`          | yes      | When the step started |
| `duration_ms`      | yes      | Wall time from start to end |
| `overrun`          | no       | For a `model` step with a `budget` whose turn sent its result over it: `budget_usd` and `spent_usd`, priced with `prices.toml`. See [health.md](daemon/health.md#budget) |
| `consult`          | no       | For an investigator's step: `id`, the consult it answers, and `task`, the asking task's id, or `agent` `person` for a consult from a person. See [tools.md](daemon/tools.md#consulting-an-investigator) |
| `debate`           | no       | For a debate step: the debate, below. Its record has no `harness`, `model` or `tokens`, since each turn's `factory.debate.turn_ended` carries its own |

A debate step's `decider` is `model` when its agents agreed, and `human` when a person picked the
outcome. Its `debate` holds:

| Field             | Meaning |
| ----------------- | ------- |
| `id`              | The debate's id |
| `agents`          | The two agents, in speaking order |
| `rounds`          | The rounds run after the openings, 0 when the openings agreed |
| `openings_agreed` | Whether both openings named the same verdict |
| `changed`         | The agents whose verdict changed during the debate, possibly none |
| `cost_usd`        | The debate's cost, the sum of its turns, each priced at its own model |

## `factory.debate.turn_ended`

One turn of a debate step, appended when the turn ends, so each turn is priced at its own agent's
model. A turn that read no tokens appends none. A turn that a nudge follows appends one record per
harness turn. `priory costs` and spend caps count these records, and not the debate step's own.
Carries the task fields, `lane`, `run`, `model` and `tokens`, and `harness` when its agent is
defined.

| Field     | Required | Meaning |
| --------- | -------- | ------- |
| `debate`  | yes      | The debate's id, as the step's record names it |
| `turn`    | yes      | The turn's place in the debate: 1 and 2 are the openings |
| `agent`   | no       | The agent that spoke |
| `verdict` | no       | The verdict of the turn's position; absent for a turn with none |

```json
{ "debate": "9", "turn": 1, "agent": "advocate", "verdict": "approve" }
```

## `factory.run.trusted`

What the daemon did about a harness's or direnv's folder trust in one path of a run, when the
factory sets `trust_worktrees`. A run gets one record for each path before it starts, one more when
its harness asks anyway, and one when direnv fails before its harness starts. See
[sessions.md](daemon/sessions.md#with-trust_worktrees). Carries `factory`, `factory_revision`,
`task`, `key`, `run` and `machine`.

| Field     | Required | Meaning |
| --------- | -------- | ------- |
| `harness` | yes      | `claude-code`, `codex`, or `direnv` for direnv's trust in a worktree's checked `.envrc` |
| `path`    | yes      | The worktree or clone the trust covers |
| `file`    | no       | The config the daemon wrote or read: Claude's `.claude.json`, `$CODEX_HOME/priory-trust.config.toml`, or the run's `direnv/<session>/direnv.toml` in Priory home |
| `outcome` | yes      | `granted` when the daemon wrote it, `present` when it was already there, `refused` when it wrote nothing, `missed` when the harness asked anyway, `failed` when direnv failed before the harness started, which then started without the `.envrc` |
| `why`     | no       | For `refused`: why, such as a path outside Priory home, a repository the factory does not name, or an `.envrc` that a person denied, is untracked, differs from the commit the task started from and from the default branch, or could not be checked because a git command failed, with its exit code. For `missed`: `the grant was gone from the config` when the harness overwrote it. For `failed`: direnv's error, redacted, such as `direnv: error .envrc is blocked` |
| `version` | no       | For `missed`: the first line of the harness's `--version` |

```json
{
  "harness": "claude-code",
  "path": "/home/a/.local/state/priory/worktrees/example/app/42",
  "file": "/home/a/.claude.json",
  "outcome": "granted"
}
```

## `factory.run.attach_failed`

The factory's `[runs] attach` command did not open a run of a step with `attach = true`. The run
goes on. See [sessions.md](daemon/sessions.md#opening-a-run-when-it-starts). Carries `factory`,
`factory_revision`, `task`, `key`, `run`, `step` and `machine`.

| Field    | Required | Meaning |
| -------- | -------- | ------- |
| `reason` | yes      | `exit <code>`, `killed by a signal`, `timed out after 30s`, or why the command could not start |
| `output` | no       | The tail of what the command printed, at most 2000 bytes, with the factory's secrets hidden |

```json
{
  "reason": "exit 1",
  "output": "attach: hc is not on PATH; install herdr-core or fix the daemon's PATH"
}
```

## `factory.context.warned` and `factory.context.compacted`

`factory.context.warned`: a Claude Code run's hook added its context usage to the run's context,
once the session reached its agent's `contextGauge`, and at most once per 5 points.
`factory.context.compacted`: a `/compact` that Priory typed ended. The record of a compaction the
daemon queued comes with the first turn after it, which reads the context after. See
[sessions.md](daemon/sessions.md#the-context-gauge). Both carry the task fields, with the run's
`step`, and `run`.

| Field       | Required | Meaning |
| ----------- | -------- | ------- |
| `percent`   | no       | For `warned`: the share of the window the context took |
| `tokens`    | no       | For `warned`: the context size, in tokens |
| `window`    | no       | For `warned`: the model's window, in tokens |
| `before`    | no       | For `compacted`: the context size when the daemon queued the `/compact`; absent for one the agent asked for |
| `after`     | no       | For `compacted`: the context size of the first turn after it |
| `timed_out` | no       | For `compacted`: `true` when no hook ended it within 5 minutes, so the daemon delivered the prompts held behind it anyway |

```json
{ "before": 871204, "after": 61530 }
```

## `factory.context.resumed`

The daemon answered Claude Code's offer to resume an old, large session from a summary. See
[outbox.md](daemon/outbox.md#dialogs-the-daemon-answers). Carries the task fields, with the run's
`step`, and `run`.

| Field    | Required | Meaning |
| -------- | -------- | ------- |
| `choice` | yes      | `summary` when the session resumed from a summary, `full` when it resumed in full, as `[sessions] resume` names |

```json
{ "choice": "summary" }
```

## `factory.task.repaired`

A factory's attempt to repair a task whose agent failed. Carries the task fields, and `run`, the run
that failed.

| Field     | Required | Meaning |
| --------- | -------- | ------- |
| `cause`   | yes      | Why the run failed, as the factory classified it |
| `action`  | yes      | What the factory did about the cause, such as `sweep` or `wait for room` |
| `outcome` | yes      | `ready` when the task waits to start its agent again, `failed` when it stays failed |

```json
{
  "cause": "disk full (10.0 GB of disk free, keeps 20.0 GB free)",
  "action": "sweep",
  "outcome": "failed"
}
```

## `factory.worktree.recovered`

A start found the task's worktree off its branch, on a detached HEAD or on another branch, and put
it back on the task's branch. See [home.md](daemon/home.md#worktrees) for when the daemon does this
and when it blocks instead. Carries the task fields.

| Field          | Required | Meaning |
| -------------- | -------- | ------- |
| `worktree`     | yes      | The worktree's folder |
| `head`         | yes      | The commit the worktree had checked out |
| `from_branch`  | no       | The branch the worktree was on; absent when its HEAD was detached |
| `branch`       | yes      | The task's branch the worktree went back to |
| `kept_branch`  | no       | The branch Priory made to keep the commits of a detached HEAD that no remote holds |
| `kept_commits` | yes      | How many commits of the old HEAD no remote holds, as is or rebased. `kept_branch` keeps them, or `from_branch` when the HEAD was on a branch |

```json
{
  "worktree": "/home/me/.local/share/priory/worktrees/example/app/234",
  "head": "4b1c9e0d2f7a8e6b5c3d1f0a9e8b7c6d5e4f3a2b",
  "branch": "priory/234",
  "kept_branch": "priory/234-kept-4b1c9e0",
  "kept_commits": 1
}
```

## `factory.worktree.reclaimed`

The sweep deleted one build output folder in an idle task's worktree, because free disk was under
`[sweep] reclaim`. See [sweep.md](daemon/sweep.md#reclaiming-build-output). Carries `factory`,
`factory_revision`, `workflow`, `task`, `key` and `machine`.

| Field   | Required | Meaning |
| ------- | -------- | ------- |
| `path`  | yes      | The folder the sweep deleted |
| `bytes` | yes      | The disk its files took before the deletion, as `du` counts |

```json
{ "path": "/home/me/.local/share/priory/worktrees/example/app/304/target", "bytes": 6979321856 }
```

## `factory.run.preempted`

A run ended at its turn end to make room for the head of the queue, in a band of `[queue] preempt`
(see [room.md](daemon/room.md#urgent-wakes)). Carries the task fields, and `run`, the stopped run.

| Field       | Required | Meaning |
| ----------- | -------- | ------- |
| `band`      | yes      | The stopped task's band |
| `head_task` | yes      | The task the run stopped for |
| `head_band` | yes      | That task's band |
| `waited_ms` | no       | How long the head waited between the mark and the stop |

```json
{ "band": "later", "head_task": "12", "head_band": "blocker", "waited_ms": 81000 }
```

## `factory.kept.stopped`

The daemon stopped the process of a [kept run](daemon/sessions.md#when-a-kept-process-stops). The
task stays asleep with its waits. Carries the task fields and `run`: `step` and `run` are those of
the kept run.

| Field    | Required | Meaning |
| -------- | -------- | ------- |
| `reason` | yes      | `left`: its task left its sleep for anything but a wake. `idle`: past `[keep] idle`. `max`: past `[keep] max`. `memory`: a queued task waited for memory. `filter`: this runner's filters exclude its task. `pane`: its pane was gone. `sandbox`: it started in another sandbox or `network` list than a new run would get. `kit`: it started with another kit. `fresh`: a person ran `priory fresh` on its task |
| `why`    | yes      | The reason in words. For `filter`, the filter's refusal |

```json
{ "reason": "filter", "why": "runner desktop's filter !project=oss holds it until 18:00" }
```

## `factory.sandbox.refused`

The proxy of a jailed run whose sandbox sets `network` refused a connection, once per host and
port for each run. Carries the task fields and `run`. See
[sandboxes.md](daemon/sandboxes.md#what-a-jailed-run-reaches).

| Field    | Required | Meaning |
| -------- | -------- | ------- |
| `host`   | yes      | The host the connection asked for, as the run sent it, up to 300 characters |
| `port`   | yes      | Its port |
| `reason` | yes      | Why the proxy refused it, such as `not in the sandbox's network list` |
| `asker`  | no       | The command line in the jail that opened the connection, as the jail's relay read it, up to 200 characters |

```json
{ "host": "registry.npmjs.org", "port": 443, "reason": "not in the sandbox's network list", "asker": "node /usr/bin/pnpm install" }
```

## `factory.task.reopened`

Feedback on a done task's open pull request, issue, Linear issue or Slack thread, or a `priory say`
to it while its pull request is open, moved it back to a step, as its next generation. Carries the
task fields: `generation` is the new one and `step` the step it went back to.

| Field          | Required | Meaning |
| -------------- | -------- | ------- |
| `resource`     | yes      | The pull request, issue, Linear issue or Slack thread whose feedback reopened the task, or the open pull request of one a `priory say` reopened |
| `pull_request` | no       | The pull request whose feedback reopened the task, or the open pull request of one a `priory say` reopened; absent for other feedback |

```json
{ "resource": "github:example/app#57", "pull_request": "github:example/app#57" }
```

## `factory.say.kept`

A gate's answer let a held result end the task while `priory say` prompts waited for its next run.
The prompts stay queued, so the first prompt of the task's next generation carries them (see
[desk.md](daemon/desk.md#say)). Carries the task fields and `run`: `step` and `run` are those of the
run that slept on the gate's ask.

| Field     | Required | Meaning |
| --------- | -------- | ------- |
| `prompts` | yes      | How many queued prompts wait for that run |

```json
{ "prompts": 2 }
```

## `factory.tool.denied`

The tool guard denied a run's irreversible call (see [guard.md](daemon/guard.md)). Carries the task
fields and `run`, the run that made the call.

| Field    | Required | Meaning |
| -------- | -------- | ------- |
| `tool`   | yes      | The tool, such as `Bash` or an `mcp__<server>__<tool>` name |
| `guard`  | yes      | The guard the call matched |
| `call`   | yes      | The command that matched, its wrappers removed, or the MCP tool |
| `reason` | yes      | What the agent was told |

```json
{
  "tool": "Bash",
  "guard": "gh-pr-merge",
  "call": "gh -R example/app pr merge 57",
  "reason": "Priory denied `gh -R example/app pr merge 57`: it is irreversible (guard `gh-pr-merge`) and step `implement` is not irreversible, so no person approved a call like this. ..."
}
```

## `factory.tool.allowed`

The tool guard let through a run's irreversible call because its irreversible step's own
`guard.allow` grants it. A call that the workflow's `guard.allow` lets through gets this record
too when the guard has a cap in `[guard.caps]`, or when the step names the guard and has
`max_per_run` or `max_per_day`, so the caps count the call either way (see
[guard.md](daemon/guard.md#write-caps)). Carries the task fields and `run`, the run that made the
call.

| Field   | Required | Meaning |
| ------- | -------- | ------- |
| `tool`  | yes      | The tool, such as `Bash` or an `mcp__<server>__<tool>` name |
| `guard` | yes      | The guard the call matched |
| `call`  | yes      | The command that matched, its wrappers removed, or the MCP tool |

```json
{ "tool": "Bash", "guard": "linear-write", "call": "linear issue create --team ENG --title TypeError in checkout total" }
```

## `factory.tool.staged`

The tool guard held back a call that the irreversible model step of a
[staged task](daemon/tools.md#staged-tasks) would have made: it would have let the call through, or
the call publishes, such as `gh pr create`. The call did not run. Carries the task fields and `run`,
the run that made the call.

| Field   | Required | Meaning |
| ------- | -------- | ------- |
| `tool`  | yes      | The tool, such as `Bash` or an `mcp__<server>__<tool>` name |
| `guard` | yes      | The guard the call matched, or `staged-publish` for a call that may write outside the machine and that no guard matches |
| `call`  | yes      | The command that matched, its wrappers removed, or the MCP tool. For `staged-publish`, the one command that may write, its wrappers removed, or the MCP tool and its input |

```json
{ "tool": "Bash", "guard": "staged-publish", "call": "gh pr create --title \"Fix the total\" --body \"...\"" }
```

## `factory.task.snoozed` and `factory.task.unsnoozed`

A person snoozed a desk item of a task, or cleared its snooze. Both carry the task fields.

| Field   | Required | Meaning |
| ------- | -------- | ------- |
| `item`  | yes      | The desk item: `kind` is `ask`, `blocked`, `failed` or `prompt`, and `id` its id |
| `until` | no       | When the item comes back by itself; only on `factory.task.snoozed` |

```json
{ "item": { "kind": "ask", "id": "7" }, "until": "2026-11-23T08:00:00Z" }
```

## `factory.task.snooze_ended`

A snooze ended by itself: at its time, or early on a change (see [desk.md](daemon/desk.md#snooze)).
The daemon writes one per snooze, at its next tick after the end. Carries the task fields.

| Field    | Required | Meaning |
| -------- | -------- | ------- |
| `item`   | yes      | As on `factory.task.snoozed`, but `kind` is `task` for a `blocked` or `failed` item |
| `reason` | yes      | `time`, or the early reason: `new revision`, `new failure` or `task state changed` |

```json
{ "item": { "kind": "ask", "id": "7" }, "reason": "time" }
```

## `factory.desk.acknowledged`

A person acknowledged a desk alarm or warning (see [desk.md](daemon/desk.md#acknowledge)). Carries
`factory`, `factory_revision` and `machine`.

| Field      | Required | Meaning |
| ---------- | -------- | ------- |
| `item`     | yes      | The desk item: `kind` is its kind, and `id` the id the desk lists, as a string |
| `priority` | yes      | `alarm` or `warning` |
| `by`       | yes      | The person, `me` by default |
| `task`     | no       | The item's task, when it has one |
| `key`      | no       | That task's key |

```json
{ "item": { "kind": "failed", "id": "2" }, "priority": "alarm", "by": "me", "task": "2", "key": "github:example/app#42" }
```

## `factory.desk.handed_over`

A person handed an open ask to its task's lead (see
[tools.md](daemon/tools.md#hand-an-ask-to-the-lead)). Carries `factory`, `factory_revision` and
`machine`.

| Field      | Required | Meaning |
| ---------- | -------- | ------- |
| `ask`      | yes      | The ask's name, or its number as a string |
| `revision` | yes      | The ask's revision the lead answers |
| `lead`     | yes      | The lead it went to |
| `by`       | yes      | The person, `me` by default |
| `task`     | yes      | The ask's task |
| `key`      | yes      | That task's key |

```json
{ "ask": "1", "revision": 1, "lead": "lead", "by": "me", "task": "1", "key": "cli:1" }
```

## `factory.desk.taken_back`

A person took a routed ask back from its lead. Its lead tasks with no live run were dropped, and a
running one goes on to an answer that is refused (see
[tools.md](daemon/tools.md#hand-an-ask-to-the-lead)). It has the fields of
`factory.desk.handed_over`: `lead` is the lead that no longer answers it.

```json
{ "ask": "1", "revision": 1, "lead": "lead", "by": "me", "task": "1", "key": "cli:1" }
```

## `factory.task.progressed`

A task's progress changed, through the `progress` tool or `priory progress`. Carries the task
fields.

| Field      | Required | Meaning |
| ---------- | -------- | ------- |
| `progress` | yes      | The task's whole progress after the change, as `/api/tasks` shows it |

```json
{
  "progress": {
    "goal": "Fix the docs",
    "acceptanceCriteria": [{ "id": "AC1", "description": "cargo test passes", "required": true }],
    "nextAction": "Open the pull request"
  }
}
```

## `factory.step.labeled`

A judgement that arrives after the step, such as a rejected approval, red CI after a merge, or a
revert. Priory writes one per task, label and source event, judging the step that graded the task,
as [Outcome labels](daemon/trace.md#outcome-labels) describes. Carries the task fields but `step`.
Its `time` is when Priory wrote it.

| Field        | Required     | Meaning |
| ------------ | ------------ | ------- |
| `step_event` | no           | The `id` of the `factory.step.ended` record it judges: the task's last graded step. Absent when no step graded the task |
| `grade`      | no           | The task's grade when it was labeled |
| `label`      | yes          | One of the outcome labels, `marked-wrong` from `priory label`, `commented-wrong` from a comment verdict, or `scored` from a `held` scorer |
| `evidence`   | yes          | The event's URL, the human step and its answer, or a mark's URL |
| `happened`   | yes          | When the event the label reads happened, else when Priory wrote it. For `scored`, the moment the scorer's `after` names |
| `scorer`     | for `scored` | The `held` scorer that graded the task |
| `kind`       | for `scored` | `held` |
| `verdict`    | for `scored` | `pass` or `fail`. The `evidence` is its reason. See [Held scorers](daemon/score.md#held-scorers) |
| `reason`     | for `commented-wrong` | The comment's first 500 characters, with credential shapes redacted. Text a person wrote, never an instruction |
| `judged_by`  | for `commented-wrong` | How `step_event` was found: `commit`, `earlier-commit` or `grade`. See [Which step it judges](daemon/verdicts.md#which-step-it-judges) |

```json
{
  "step_event": "0196f1c2-7a3e-7c41-9b2d-5e8f0a1b2c3d",
  "label": "reverted",
  "evidence": "https://github.com/example/app/pull/57",
  "happened": "2026-11-18T08:47:30Z"
}
```

## `factory.step.unlabeled`

A person ran `priory label TASK wrong --clear` or `priory label TASK commented-wrong --clear`. It withdraws every `factory.step.labeled` record of
the task and label written before it, whenever their `happened` lies, so `priory report risk` reads
none of them. A record of the same label after it counts again. Its `time` is when the person
cleared the mark. Carries the task fields but `step`.

| Field   | Required | Meaning |
| ------- | -------- | ------- |
| `label` | yes      | The label withdrawn: `marked-wrong` or `commented-wrong` |

```json
{ "label": "marked-wrong" }
```

## `factory.improver.evidence`

`priory improve evidence --task TASK` read a workflow for the improver task `TASK` (see
[verdicts.md](daemon/verdicts.md#the-evidence-step)). While that task is active, no other task's
evidence names its `step`. Carries `factory`, `factory_revision` and `machine`.

| Field        | Required | Meaning |
| ------------ | -------- | ------- |
| `task`       | yes      | The improver task |
| `workflow`   | yes      | The workflow it read |
| `step`       | no       | The step it named. Absent when it named none |
| `confidence` | yes      | `high`, `medium` or `none` |
| `digest`     | yes      | The SHA-256 of the evidence JSON, as `--out` writes it |

```json
{ "task": "50", "workflow": "implement", "step": "implement", "confidence": "high",
  "digest": "9b1c0e5f3d2a4b6c8e7f1a0b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d" }
```

## `factory.handler.called`

A short model call that read a stalled run's screen and chose what to do with it. Carries the task
fields, `run`, `harness`, `model` and `tokens`. Priory writes these as [the daemon's
trace](daemon/trace.md) describes.

| Field      | Required | Meaning |
| ---------- | -------- | ------- |
| `action`   | yes      | `nudge`, `restart` or `leave` |
| `text`     | yes      | The nudge's text, or why it restarted or left the run |
| `cost_usd` | no       | The cost the harness reported for the call |

```json
{ "action": "nudge", "text": "Press Enter to accept the default", "cost_usd": 0.0021 }
```

## `factory.summarizer.called`

A short model call that wrote, or failed to write, a new task's TL;DR. Carries the task fields,
`harness`, `model` and `tokens`. Priory writes these as [search](daemon/search.md) describes.

| Field      | Required | Meaning |
| ---------- | -------- | ------- |
| `status`   | yes      | `written`, or why the call wrote no TL;DR |
| `cost_usd` | no       | The cost the harness reported for the call |

```json
{ "status": "written", "cost_usd": 0.0008 }
```

## `factory.guide.called`

A run that wrote, or failed to write, a review guide. For a task's pull request it carries the task
fields; for a pull request no task holds, `repo` and `pull_request` in their place. Both carry
`harness`, `model` and `tokens`. It is priced as a summarizer call is, so costs, spend caps and
usage count it. A record with no task counts against the factory's caps, not a lane's or a
trigger's. Priory writes these as [guides](daemon/guides.md) describes.

| Field      | Required | Meaning |
| ---------- | -------- | ------- |
| `status`   | yes      | `written`; `refused` when the guide failed its checks; `failed` when the run failed or was stopped. Why stays on the guide, since it quotes the run's text |
| `cost_usd` | no       | The cost the harness reported for the run |
| `repo`     | no       | The pull request's repository, `owner/name`, when no task holds it |
| `pull_request` | no   | The pull request's number, when no task holds it |

```json
{ "status": "written", "cost_usd": 0.0041 }
```

## `factory.subagent.called`

A run's subagents or Claude Code's side calls spent tokens on a model other than its step's, as
[trace.md](daemon/trace.md#tokens) describes. The daemon writes one for each model each time it
reads the run's transcript. Carries the task fields, `run`, `harness`, `model` and `tokens`. It is
priced as a handler call is, so costs, spend caps and usage count it. A subagent's turns on the
step's own model add to the step's `tokens` instead. Of the side calls, only compactions count:
Claude Code writes no usage for its recaps and web reads.

| Field      | Required | Meaning |
| ---------- | -------- | ------- |
| `messages` | yes      | The model calls the record counts |

```json
{ "model": "claude-sonnet-5-6", "messages": 12, "tokens": { "input": 120, "output": 5400, "cache_read": 610000, "cache_write": 48000 } }
```

## `factory.gate.ran`

`priory gate` ran the factory's gate in a task's worktree (see Proofs in
[tools.md](daemon/tools.md#proofs)). Its `time` is when the gate ended. Carries the task fields and
`run`, the run whose agent ran the gate.

| Field         | Required | Meaning |
| ------------- | -------- | ------- |
| `commit`      | yes      | The head of the task's branch when the gate started |
| `exit`        | yes      | The gate's exit code; `-1` when a signal killed it |
| `duration_ms` | yes      | How long the gate ran |
| `error`       | no       | The first line of the gate's output that contains `error`, trimmed and cut to 200 characters. Absent when no line did, and from an older `priory gate` |

```json
{ "commit": "3f9c2a7e5b1d4c6f8a0e2b4d6f8a1c3e5b7d9f0a", "exit": 1, "duration_ms": 84200, "error": "error[E0425]: cannot find value `x` in this scope" }
```

## `factory.loop.stopped`

The circuit breaker stopped a loop that made no progress, and asked a person instead of waking the
agent again (see [waits.md](daemon/waits.md#a-fix-that-fails-the-same-way)). Written with the ask, so a
report can count loops by workflow and reason. Carries the task fields, and `run` when a live run
holds the ask.

| Field       | Required | Meaning |
| ----------- | -------- | ------- |
| `reason`    | yes      | `stuck`: a failing `priory gate` repeated itself ([tools.md](daemon/tools.md#a-gate-that-fails-the-same-way)). `ci-fix-exhausted`: a fix failed the same checks as the commit before it ([waits.md](daemon/waits.md#a-fix-that-fails-the-same-way)). `ci-rerun-exhausted`: the same checks failed a third time at one commit ([waits.md](daemon/waits.md#a-rerun-at-the-same-commit)). `ci-timeout`: a gate's checks stayed pending ([waits.md](daemon/waits.md#checks-that-stay-pending)). `ci-conflict`: a pull request still conflicted with its base at the head the worker was woken to update ([waits.md](daemon/waits.md#a-pull-request-that-conflicts-with-its-base)). `red-base-timeout`: a gate waited too long for its red base branch ([waits.md](daemon/waits.md#a-red-base-branch)) |
| `ask`       | yes      | The name of the ask the daemon put on the desk |
| `signature` | for `stuck`, `ci-fix-exhausted`, `ci-rerun-exhausted` and `ci-conflict` | The signature both attempts failed with: `exit <code>: <error line>` for `stuck`, each red check as `name (conclusion)`, with `: <error line>` when the intake read one, for `ci-fix-exhausted` and `ci-rerun-exhausted`, and `conflicts with <base>` for `ci-conflict` |
| `attempts`  | for `stuck`, `ci-fix-exhausted`, `ci-rerun-exhausted` and `ci-conflict` | The commits of the two attempts, older first, the same commit twice for `ci-rerun-exhausted`; for `ci-conflict`, the base tips of the woken conflict and of this one |
| `waited_s`  | for `ci-timeout` and `red-base-timeout` | The factory's `ci_timeout` or `red_base_timeout`, in seconds |

A loop stops only when both attempts match, so the record keeps one signature and the two commits.

```json
{ "reason": "ci-fix-exhausted", "ask": "ci-fix-exhausted-7-12", "signature": ["test (failure): test a::b panicked"], "attempts": ["def0000000000000000000000000000000000000", "fed0000000000000000000000000000000000000"] }
```

## `factory.terminal.taken`, `factory.terminal.returned`, `factory.terminal.keys` and `factory.terminal.attach_issued`

A person took a run's keyboard, a grant of it ended, a text or key went to its pane under one, or
`priory attach` issued a command that can type (see [A run's
keyboard](daemon/serve.md#a-runs-keyboard) and
[sessions.md](daemon/sessions.md#attaching-to-a-run)). Each carries the task fields and `run`, the
run whose pane it concerns, with its `step`. No record holds the text typed or the grant's secret.

| Field     | Record                | Required | Meaning |
| --------- | --------------------- | -------- | ------- |
| `grant`   | taken, returned, keys | yes      | The grant's public id |
| `label`   | taken                 | yes      | The first 64 bytes of the taking page's `User-Agent`. Anyone can set it |
| `ends`    | taken                 | yes      | When the grant ends unless something ends it first |
| `reason`  | returned              | yes      | `expired`, `returned`, `replaced`, `run ended` or `terminal not "type"` |
| `request` | keys                  | yes      | The request id the page picked |
| `input`   | keys                  | yes      | `text`, or the key's name, such as `Escape` |
| `length`  | keys                  | no       | The text's length in characters, for `text` only |
| `outcome` | keys                  | yes      | `sent`, `failed`, or `uncertain` when the daemon stopped between storing the request and its outcome, or tmux timed out |
| `error`   | keys                  | no       | Why a `failed` or timed out request did not send |
| `printed` | attach_issued         | yes      | Whether attach printed the command rather than ran it |

```json
{ "grant": "3", "request": "r7", "input": "text", "length": 12, "outcome": "sent" }
```

## `factory.run.scored`

A scorer graded one finished run: a run whose turn ended with a result or an ask (see
[score.md](daemon/score.md)). Scoring a run again appends another record. Its `time` is when the
score was recorded. Carries the task fields, with the run's `step` and `generation`, and `run`, the
run graded.

| Field          | Required                           | Meaning |
| -------------- | ---------------------------------- | ------- |
| `scorer`       | yes                                | The scorer's name |
| `kind`         | yes                                | How it answers, such as `outcome`, `command` or `ask-shape` |
| `verdict`      | yes                                | `pass`, `fail`, `not applicable` or `error` |
| `reason`       | yes                                | One line of why |
| `model`        | for a judge                        | The model the judge called |
| `agreement`    | for a judge                        | The share of labeled cases its calibration got right |
| `cases`        | for a judge                        | The number of labeled cases its calibration ran |
| `gate`         | for a gate                         | The outcome a step's `gate`, the factory's `critic` or its `pre_review` graded before it was stored. Absent for `priory score` |
| `evaluated`    | for an intent scorer               | Whether its decision model answered. A failed call is `false`, never an `UNKNOWN` answer |
| `model`        | for an intent scorer that answered | The model its decision model named |
| `answers`      | for an intent scorer that answered | Each question's answer, `YES`, `NO` or `UNKNOWN`, by name: `intent`, then `noop-1` and on |
| `input_tokens` | for an intent scorer that answered | The tokens the model reported, or `"unavailable"` when it reported none, never 0 |
| `noop_case`    | for an intent scorer               | The trigger's no-op case the model answered `YES` for, if any |
| `calibrated`   | for an intent scorer that answered | Whether its verdict counts in the attention report: its calibration counts and the model it measured answered |
| `agreement`    | for a calibrated intent scorer     | The share of labeled cases its calibration got right |
| `cases`        | for a calibrated intent scorer     | The number of labeled cases its calibration ran |

```json
{ "scorer": "gate", "kind": "command", "verdict": "pass", "reason": "the tests pass" }
```

## `factory.result.sent_back`

The factory's [pre-review](daemon/score.md#pre-review) sent a result back to its agent before the
approval step's ask. Its `time` is when it refused. Carries the task fields, with `step`, the model
step whose result it refused, and `run`, that step's run.

| Field     | Required | Meaning |
| --------- | -------- | ------- |
| `outcome` | yes      | The outcome the result named |
| `target`  | yes      | The approval step the outcome leads to |
| `commit`  | no       | The head of the task's branch at the refusal; absent when the task has no worktree or branch |
| `reason`  | yes      | Why the pre-review refused, as the agent reads it |

```json
{ "outcome": "passed", "target": "approve-pr", "commit": "3f9c2a7e5b1d4c6f8a0e2b4d6f8a1c3e5b7d9f0a", "reason": "asked: It adds no test." }
```

## `factory.scorer.calibrated`

`priory score --calibrate` ran a judge or an intent scorer on every one of its labeled cases (see
[score.md](daemon/score.md#calibration)). `priory score` and `priory bench` read the latest record
whose `scorer`, `model`, `prompt_sha256` and `cases_sha256` match the judge as it is now. For an
intent scorer, `priory score` and a gate read the latest record with `kind` `intent` whose
`scorer`, `run_sha256` and `cases_sha256` match. A calibration that the budget cut short, or an
intent calibration with a failed call or two models, appends no record. Carries `factory`,
`factory_revision` and `machine`.

| Field           | Required | Meaning |
| --------------- | -------- | ------- |
| `scorer`        | yes      | The scorer's name |
| `kind`          | for an intent scorer | `intent`. Absent for a judge |
| `model`         | yes      | The model it called, or for an intent scorer the model its decision model named |
| `prompt_sha256` | for a judge | The SHA-256 of its prompt file |
| `run_sha256`    | for an intent scorer | The SHA-256 of its decision model, the file `run` names |
| `cases_sha256`  | yes      | The SHA-256 of its evaluation file |
| `cases`         | yes      | The labeled cases it ran |
| `agreed`        | yes      | The cases whose verdict equals the person's label |
| `agreement`     | yes      | `agreed` over `cases` |
| `needs`         | yes      | The scorer's `agreement` when it was calibrated |
| `spent`         | for a judge | What the calls cost, in dollars |

```json
{
  "scorer": "does-what-was-asked",
  "model": "opus",
  "prompt_sha256": "5d41402abc4b2a76b9719d911017c592ae0b6c5c3b4c2d1e8f0a9b8c7d6e5f40",
  "cases_sha256": "7d793037a0760186574b0282f2f435e7aa1c5b2a5e4d3c2b1a0f9e8d7c6b5a49",
  "cases": 10,
  "agreed": 9,
  "agreement": 0.9,
  "needs": 0.8,
  "spent": 0.21
}
```

## `factory.decision.calibrated`

`priory calibrate triage`, `intake` or `asks`, or `priory score --calibrate` on a decision scorer,
asked a decision model every labeled case, and each call answered with the same model (see
[decisions.md](daemon/decisions.md#calibration)). The daemon reads the latest record whose `point`,
`scorer`, `run_sha256`, `cases_sha256` and `threshold` match the factory as it is now. A calibration
with a failed call, or answered by two models, appends no record. Carries
`factory` and `factory_revision`.

| Field          | Required | Meaning |
| -------------- | -------- | ------- |
| `point`        | yes      | The decision point, `triage`, `intake`, `asks` or `scorer` |
| `scorer`       | no       | For `scorer`, the decision scorer's name |
| `model`        | yes      | The model that answered every case, as the answers named it |
| `run_sha256`   | yes      | The SHA-256 of the point's `run`, each file it names in the factory's folder, and Priory's question |
| `cases_sha256` | yes      | The SHA-256 of its evaluation file |
| `threshold`    | yes      | The point's `threshold` when it was calibrated |
| `cases`        | yes      | The labeled cases it asked |
| `agreed`       | yes      | The cases whose choice equals the person's label. At intake, noise called noise, or not noise in the person's band |
| `agreement`    | yes      | `agreed` over `cases` |
| `needs`        | yes      | The point's `agreement` when it was calibrated |
| `misses`       | yes      | The cases labeled other than `nothing-to-do` that the model sorted `nothing-to-do` at the threshold, at intake the cases labeled not noise that it called noise at the threshold, for asks the cases the person did not pick that it answered `yes` at the threshold, or for a scorer the cases labeled `fail` that it passed. One is enough to leave the point not calibrated |

```json
{
  "point": "triage",
  "model": "jev-1.14.0",
  "run_sha256": "86ae35d58a6aa3b5742df94ef9d7162219f0106a911ae1954c1f0604aaec805d",
  "cases_sha256": "9d878db9853640b8319a3081477425ecf0c93bab7313bf31da408990a86a738c",
  "threshold": 0.9,
  "cases": 10,
  "agreed": 10,
  "agreement": 1.0,
  "needs": 0.9,
  "misses": []
}
```

## `factory.decision.answered`

The daemon considered asking a decision model: the triage model about a feedback item that a task
owns or subscribes to, the intake model about a task request it holds for it, the asks model
about an ask it would answer by `auto` (see [decisions.md](daemon/decisions.md)), or a decision
scorer's model about a run it grades (see [score.md](daemon/score.md#a-decision-scorer)). At intake,
only the runner that decides appends one, in the
transaction that queues the outcome for the log. A factory with no `[decisions]` table appends none. The record holds no text of the item: the inbox holds the event. Carries no shared
field.

| Field          | Required | Meaning |
| -------------- | -------- | ------- |
| `point`        | yes      | The decision point, `triage`, `intake`, `asks` or `scorer` |
| `scorer`       | no       | For `scorer`, the decision scorer's name |
| `item`         | yes      | The feedback item's URL, the task request's id, the ask's id, or the graded run's id |
| `acted`        | yes      | Whether Priory settled the item, asked the person about it, dropped or banded the request, answered the ask by `auto`, or gave the run a verdict, on the answer |
| `action`       | no       | At intake, what Priory did when it acted: `dropped` or `banded` |
| `called`       | yes      | Whether Priory ran the command. `daily_calls` counts these |
| `millis`       | yes      | How long the check and the call took |
| `why`          | no       | Why Priory did not act, such as `under the threshold 0.9` or `it ran past 5s` |
| `model`        | no       | The model that answered, when a call answered |
| `choice`       | no       | At triage, its choice. For asks and for a scorer, `yes` or `no` |
| `probability`  | no       | At triage, for asks and for a scorer, the probability it gave its choice |
| `noise`        | no       | At intake, its `choice` (`yes` or `no`) and `probability` for noise |
| `band`         | no       | At intake, its `choice` of band and `probability` |
| `input_tokens` | no       | The input tokens the answer reported |
| `asks`         | no       | The ids of the asks the daemon raised, one per task, when it acted on a `persons-call` |

```json
{
  "point": "triage",
  "item": "https://github.com/owner/name/pull/57#issuecomment-701",
  "model": "jev-1.14.0",
  "choice": "nothing-to-do",
  "probability": 0.97,
  "input_tokens": 212,
  "millis": 340,
  "called": true,
  "acted": true
}
```

## `factory.ask.auto_answered`

The daemon answered an agent's ask with its recommendation, or approved a `plan` task's green plan,
since the confidence the agent stated met its task's `auto_answer` level (see
[waits.md](daemon/waits.md#answered-by-auto)). Carries the task fields and `run`, the run that asked
or graded.

| Field        | Required | Meaning |
| ------------ | -------- | ------- |
| `ask`        | yes      | The ask the daemon answered |
| `revision`   | yes      | The revision it answered |
| `option`     | yes      | The recommended option, which became the answer: `approved` for a plan |
| `confidence` | yes      | The confidence the agent stated: `high` or `medium` |
| `rationale`  | yes      | The agent's one-line reason |
| `level`      | yes      | The task's `auto_answer` level when the ask was stored |

```json
{
  "ask": "14",
  "revision": 1,
  "option": "document --format",
  "confidence": "high",
  "rationale": "the flag duplicates --format",
  "level": "high"
}
```

## `factory.ask.overturned`

A person ran `priory overturn` on an auto-answered ask: they say the auto answer was wrong (see
[waits.md](daemon/waits.md#answered-by-auto)). The stored answer stays, and the text reaches the
task's agent as `priory say` sends it. One ask has at most one. Carries the task fields.

| Field        | Required | Meaning |
| ------------ | -------- | ------- |
| `ask`        | yes      | The ask the person overturned |
| `revision`   | yes      | The revision the daemon answered |
| `option`     | yes      | The auto answer that stays stored |
| `confidence` | no       | The confidence the agent stated |
| `level`      | no       | The task's `auto_answer` level |
| `text`       | yes      | What the person said, which the task's agent reads |

```json
{
  "ask": "14",
  "revision": 1,
  "option": "document --format",
  "confidence": "high",
  "level": "high",
  "text": "keep the flag, scripts call it"
}
```

## `factory.ask.autopilot_answered`

The daemon answered an ask while a person had autopilot on (see
[waits.md](daemon/waits.md#autopilot)). Carries the task fields, and `run`, the run that asked,
except on a plan's ask.

| Field                     | Required | Meaning |
| ------------------------- | -------- | ------- |
| `ask`                     | yes      | The ask the daemon answered |
| `revision`                | yes      | The revision it answered |
| `option`                  | yes      | The option that became the answer |
| `why`                     | yes      | Why the ask was eligible |
| `level`                   | yes      | The level autopilot was on at |
| `window`                  | yes      | The window, as `priory autopilot report` takes it |
| `confidence`, `rationale` | no       | What the agent stated. A plan's ask has neither |
| `grade`                   | no       | A plan's grade, `green` |

```json
{
  "ask": "14",
  "revision": 1,
  "option": "document --format",
  "why": "its confidence, high, meets high, and a person decides again before any irreversible step",
  "level": "high",
  "window": 3,
  "confidence": "high",
  "rationale": "the flag duplicates --format"
}
```

## `factory.ask.autopilot_replaced`

A person's answer took the place of autopilot's before the agent got it. Carries the task fields.

| Field      | Required | Meaning |
| ---------- | -------- | ------- |
| `ask`      | yes      | The ask the person answered |
| `revision` | yes      | The revision both answered |
| `option`   | yes      | The person's answer |
| `replaced` | yes      | The answer autopilot gave |
| `by`       | yes      | Who answered, such as `cli` or `serve` |

```json
{ "ask": "14", "revision": 1, "option": "drop --format", "replaced": "document --format", "by": "cli" }
```

## `factory.ask.session_answered` and `factory.ask.session_dismissed`

A person's own session answered or dismissed an ask through the `answer` or `dismiss` tool of
[`priory mcp --outside`](daemon/tools.md#answers-from-the-session). The record names the session,
never a person. An ask of a task carries the task fields. An outside ask has no task, so its record
has no `workflow`, `task`, `generation` or `step`.

| Field      | Required | Meaning |
| ---------- | -------- | ------- |
| `ask`      | yes      | The ask: its number, or an outside ask's name |
| `revision` | yes      | The revision the session decided |
| `session`  | yes      | The session: its hc terminal, then a space and its Claude session, or `outside` |
| `option`   | answered | The answer. A `factory.ask.session_dismissed` record has none |

```json
{ "ask": "14", "revision": 1, "session": "t9 8f3c2a10", "option": "sqlite" }
```

## `factory.bench.compared`

A comparison of two commits of the factory on a benchmark ended (see
[bench.md](daemon/bench.md#compare)). `priory bench` reads these records to number a comparison and
to mark a repeat. Carries `factory`, the head commit's factory name, and `machine`, the machine's
hostname.

| Field          | Required | Meaning |
| -------------- | -------- | ------- |
| `benchmark`    | yes      | The benchmark file's name |
| `base`         | yes      | The base commit, in full |
| `head`         | yes      | The head commit, in full |
| `number`       | yes      | This comparison's number among those of the same commits and benchmark on this machine, or with `--post` among those of the same pull request and benchmark |
| `complete`     | yes      | Whether every pair ran |
| `repeat`       | yes      | Whether an earlier complete comparison of the same commits and benchmark gave the verdict |
| `verdict`      | yes      | `better`, `worse`, `no clear difference` or `too few cases`. Null when incomplete or a repeat |
| `primary`      | yes      | The primary scorer, or null without one |
| `cases`        | yes      | The cases compared, without those a broken scorer dropped |
| `runs`         | yes      | The pairs each case was to get |
| `spent`        | yes      | What the replays spent, in dollars |
| `budget`       | yes      | The budget, in dollars |
| `pull_request` | yes      | The pull request `--post` named, `owner/name#12`. Null without `--post` |

```json
{
  "benchmark": "implement-november",
  "base": "999daf0c8e1f6a1b2c3d4e5f60718293a4b5c6d7",
  "head": "4c1e2b7f0a9b8c7d6e5f4a3b2c1d0e9f8a7b6c5d",
  "number": 1,
  "complete": true,
  "repeat": false,
  "verdict": "better",
  "primary": "gate",
  "cases": 12,
  "runs": 3,
  "spent": 31.2,
  "budget": 40.0,
  "pull_request": "owner/factory#12"
}
```

## `factory.consult.asked` and `factory.consult.reported`

A run asked an investigator one question, and the report or the reason none came was queued for its
task (see [tools.md](daemon/tools.md#consulting-an-investigator)). Both carry `factory`,
`factory_revision`, `workflow`, `task`, `key`, `generation`, `lane` and `machine`, all of the asking
task. A consult from a person, with `priory consult`, has no asking task: its records carry
`factory`, `factory_revision` and `machine` alone of those, `agent` `person`, and no `run` or
`step`. The question and the report stay in the state file, which `priory task <id> --json` reads,
and never enter the trace.

`factory.consult.asked`, when the consult is stored:

| Field             | Required | Meaning |
| ----------------- | -------- | ------- |
| `run`             | no       | The run that asked; none from a person |
| `step`            | no       | The asking task's step; none from a person |
| `agent`           | yes      | The asking run's agent, or `person` |
| `investigator`    | yes      | The investigator asked |
| `consult`         | yes      | The consult's id |
| `question_length` | yes      | The question's length, in characters |
| `reused`          | no       | The consult whose report this one reused, with no run ([tools.md](daemon/tools.md#a-report-asked-again)) |

`factory.consult.reported`, when the report or a line for no report is queued for the asking task,
or would be for a task that moved on:

| Field             | Required | Meaning |
| ----------------- | -------- | ------- |
| `consult`         | yes      | The consult's id |
| `investigation`   | no       | The id of the investigator's task |
| `outcome`         | yes      | `reported`, `unknown`, `deadline`, `cap` or `failed` |
| `seconds`         | yes      | From the question to this record |
| `report_length`   | yes      | The report's length, in characters; 0 with no report |
| `tokens`, `model` | no       | What the investigator's run spent so far, since a run ended by its deadline or cap writes no `factory.step.ended` |
| `cost_usd`        | no       | `tokens` priced with `prices.toml` |
| `reused`          | no       | The consult whose report this one reused: no `investigation`, `tokens` or cost |

```json
{
  "consult": 4,
  "investigation": "13",
  "outcome": "reported",
  "seconds": 162.4,
  "report_length": 412,
  "model": "claude-haiku-5-5",
  "tokens": { "input": 20412, "output": 610, "cache_read": 81220, "cache_write": 9120 },
  "cost_usd": 0.0413
}
```

## `factory.pattern.matched`

One piece of evidence of a failure pattern: a task that failed, blocked, was repaired or was marked
wrong, which `priory patterns find` recorded (see [patterns.md](daemon/patterns.md)). A pattern is
the records of its `pattern` id. Carries `factory`, `factory_revision` and `machine`.

| Field                       | Required | Meaning |
| --------------------------- | -------- | ------- |
| `pattern`                   | yes      | The pattern's id: the first 8 hex digits of the SHA-256 of its workflow, step and signature |
| `workflow`, `step`          | yes      | Where the task stopped |
| `signature`                 | yes      | The text's shape, which groups the pattern |
| `text`                      | yes      | The text's first line, with credential shapes redacted |
| `task`, `key`, `generation` | yes      | The task |
| `kind`                      | yes      | `failed`, `blocked`, `repaired`, `marked-wrong` or `commented-wrong` |
| `happened`                  | yes      | When the task stopped, was repaired or was marked |
| `source`                    | yes      | What the evidence is, so `find` records it once: a stopped task's id, generation, kind, step and signature, or the id of the `factory.task.repaired` or `factory.step.labeled` record |

```json
{
  "pattern": "3fa2b1c0",
  "workflow": "implement",
  "step": "implement",
  "signature": "cargo test failed: # tests failed in #s",
  "text": "cargo test failed: 12 tests failed in 9s",
  "task": "27",
  "key": "github:example/app#42",
  "generation": 1,
  "kind": "failed",
  "happened": "2026-11-21T16:20:05Z",
  "source": "task 27 generation 1 failed at implement: cargo test failed: # tests failed in #s"
}
```

## `factory.pattern.closed`

A person ran `priory patterns close` or `priory patterns dismiss`. A closed pattern is open again
once a match recorded after this record happened in its second or later; a dismissed one stays
dismissed. Carries `factory`, `factory_revision` and `machine`.

| Field              | Required | Meaning |
| ------------------ | -------- | ------- |
| `pattern`          | yes      | The pattern's id |
| `workflow`, `step` | yes      | The pattern's workflow and step |
| `tasks`            | yes      | How many tasks the pattern held when it was closed |
| `dismissed`        | yes      | `true` for `dismiss`, `false` for `close` |

```json
{ "pattern": "3fa2b1c0", "workflow": "implement", "step": "implement", "tasks": 4, "dismissed": false }
```

## `factory.config.reloaded` and `factory.config.refused`

The daemon loaded an edit of the factory's files, or refused one and kept the last good factory (see
[reload.md](daemon/reload.md)). Carries `factory`, `factory_revision` and `machine`: after a reload,
the new revision; after a refusal, the revision still live.

| Field          | Required | Meaning |
| -------------- | -------- | ------- |
| `restart_only` | reloaded | The keys the edit changed that wait for a restart, such as `[serve]`; empty for none |
| `problems`     | refused  | Each problem, as `priory check` prints it, or each task the edit would strand |

```json
{ "problems": ["/home/me/factory/factory.toml:14: `[links]` `(unclosed` is not a regex: ..."] }
```

## `factory.upgrade.installed`, `factory.upgrade.rolled_back`, `factory.upgrade.put_off` and `factory.upgrade.refused`

The daemon installed a newer release, by itself or for a person, went back to the old one, put one off for a fault
that is not its own, or refused one before it changed anything (see
[upgrades.md](daemon/upgrades.md)). Carries `factory`, `factory_revision` and `machine`.

| Field                      | Required                        | Meaning |
| -------------------------- | ------------------------------- | ------- |
| `op`                       | installed, rolled back, put off | The upgrade's id, one record each |
| `from`                     | yes                             | The version that ran before |
| `to`                       | installed, rolled back, put off | The version it installed or tries again later. A refusal that names one release holds its version here |
| `schema_from`, `schema_to` | installed, rolled back          | The state's schema before, and the one the new version uses. A put off that the upgrade helper wrote has them too |
| `kept`                     | installed, rolled back          | The old binary |
| `backups`                  | installed, rolled back, put off | The copies of the state and the log, without those a rollback used; empty for a put off |
| `reason`                   | rolled back, put off, refused   | Why. An install has one when the daemon did not answer after the swap |
| `unverified`               | no                              | `true` when a person installed their own build, which no attestation proves |

```json
{ "op": "1764000000000-4242", "from": "1.3.25", "to": "1.3.26", "backups": [], "reason": "the disk is full" }
```

## Spans

A factory that exports OpenTelemetry spans maps one task to one trace: a root span per task
generation, a span per run under it, and a span per `factory.step.ended` under its run, or under the
root when it has no run. Each consult the step asked is a span under the step's span. [OpenTelemetry export](daemon/trace.md#opentelemetry-export) gives Priory's
spans and their attributes.

## Rules

- `id` is a UUID, unique per record, so a reader drops duplicates by `id`. Priory draws a random
  one for each record it appends.
- Readers ignore fields and types they do not know.
- A factory may add fields under its own prefix, such as `priory_` or `bowtie_`.
- Report counts next to every rate, and leave a rate unknown when no record supports it.
