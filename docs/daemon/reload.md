# Reload

The daemon, `priory serve` and the intake follow edits of the factory's files without a restart,
which would stop the running tasks' daemon for a moment.

## How a reload happens

Every second, the daemon notes the size and modification time of each file the factory loads
from: `factory.toml`, `lanes.toml`, `keep-busy.toml` and `prices.toml` in any of their forms,
`instructions.md`, the guide `writing` names, the `.toml`, `.yaml` and `.yml` files directly in
`triggers/`, `workflows/`, `views/`, `scorers/`, `benchmarks/` and `runners/`, each
`agents/<name>/agent.md`, every file of each skill folder, hidden ones included, and every file
under `memories/`. Outside `skills/`, it skips hidden entries, editor backups such as `foo.toml~`
and `#foo.toml#`, and `__pycache__/` and `node_modules/`. It does not follow a linked folder. No
other file, such as one a `deliver` command writes, reloads the factory.

When the files changed, the daemon waits one more second, so a file an editor is still writing
never loads half written. If nothing changed again, it compares their bytes with the files the live
factory was loaded from, so a touch or an undo does nothing. Otherwise it loads the factory and runs
every rule of `priory check`. An edit that passes is live from the next tick, and the server
answers from it on the next request: the daemon prints `priory daemon: reloaded the factory`. An
edit that fails leaves the last good factory live: the daemon prints each problem once, as `priory
check` does, then `priory daemon: kept the last good factory`. When a problem names
`keep-busy.toml`, the daemon also posts one report from `keep-busy`, and the next reload that loads
marks it read. `priory daemon --view-only` and
`priory serve` reload the same way.

## What a reload changes

A reload changes everything the daemon reads on each tick: workflows, agents, lanes, prices, bands,
`[queue]`, `[caps]`, `[links]`, `[request]`, views, memories and the rest. The daemon then records
the new bands, fairness, irreversible approvals and `[patterns] least`, as it does when it starts. A reload that gives a
workflow its first `sandbox` checks that this runner can start bubblewrap (see
[sandboxes.md](sandboxes.md)).

These keys set up a process, a connection or a secret when the daemon starts, so they wait for a
restart: `name` (the `source` of every trace record and the ids of a task's spans),
[`[serve]`](../reference/factory.md#serve), [`[webhooks.*]`](../reference/factory.md#webhooksgithub),
[`[log]`](../reference/factory.md#log), [`[telemetry]`](../reference/factory.md#telemetry),
[`[notify]`](../reference/factory.md#notify), [`[search]`](../reference/factory.md#search),
[`[kit]`](../reference/factory.md#kit), [`[memories]`](../reference/factory.md#memories),
`command_timeout`, [`[sweep]`](../reference/factory.md#sweep) `every`, and `runners/`. When an edit
changes one, the daemon prints `priory daemon: <key> changed: restart priory daemon to apply it`,
and the rest of the edit is live. A runner file's [`[memory]`](../reference/runners.md) is live from
the next poll of a waiting command, though the daemon prints `runners/ changed` for it too. The
server's writes to another runner, such as a give, read the new runner files at once.

## Running tasks

A task reads its workflow and step from the live factory each time it moves. So a live run keeps
the prompt and agent it started with, and the next move follows the edited workflow, such as the
edited step's `next` when an ask is answered.

A task would strand if its workflow or its step vanished. So the daemon holds an edit that removes
the workflow or the step of an active task, keeps the last good factory, and prints once per task:

```text
workflows/implement.toml: task 12 is at step approve, which this edit removes: end or move task 12, or keep the step
```

Each second, the daemon checks the held edit again, and applies it once no task is at a workflow
or step it removes: when the task moves on, or after `priory cancel` ends it. `priory revive TASK
--step STEP` can restart a cancelled task at a step the edit keeps. A new edit replaces the held
one, and an edit back to the live files drops it. The guard checks this runner's tasks only:
another runner checks its own when it reloads.

## Trace records

Each trace record carries the factory's revision, the last commit that touched its folder. The
daemon watches the reflog of the factory's `HEAD`, so a commit or a checkout updates it with no
reload. Each reload appends a `factory.config.reloaded` record, and each refused one a
`factory.config.refused` record (see
[the trace schema](../trace-schema.md#factoryconfigreloaded-and-factoryconfigrefused)). `priory
serve` records none.

## The intake

The intake binds each trigger to its source when it starts. It watches the same files each second
while it waits the 60 seconds between two polls, but not during a poll, so an edit made during a
slow poll waits for it to end. Any edit that passes every rule of `priory check`, even one to a
workflow alone, makes the intake print `priory intake: reloaded the factory` and start its own
binary again, with the same arguments and process id. The new intake resumes each source from its
cursor on the log, so no event is lost or published twice, and polls at once. An edit that fails
leaves it polling with its last good triggers, after `priory intake: kept the last good factory`.
`priory intake --once` does not watch.

## Limits

Two edits are missed until the next edit: one made in the few milliseconds between the daemon's
load of the factory and the start of its watch, and one that keeps a file's size and modification
time on a file system that stores whole seconds. A script `factory.toml` names, such as `[asks]
deliver`, runs from disk each time, so its edit needs no reload.
