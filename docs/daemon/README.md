# The daemon

The daemon turns the intake's messages into tasks and carries each task through its workflow. It
starts agents in tmux, types their prompts, hears their hooks and tool calls, and moves each task
from step to step.

```sh
priory daemon [DIR] [--once]
```

`DIR` is the factory folder, `.` by default. The daemon checks the factory first, as `priory check`
does, and refuses to start while it has problems. It then follows edits of the factory's files
without a restart (see [reload.md](reload.md)).

It reads the output `factory.intake` of the event log, herdr-bus by default or Postgres with
[`[log] backend = "postgres"`](../reference/factory.md#log), as the consumer `priory`, or `priory.<runner>` in a
factory of several runners (see [runners.md](runners.md)). It records each message in
the inbox and routes it to a task (see [routing.md](routing.md)). Without `--once`, the daemon looks
for new messages every second and runs agents, as [runs.md](runs.md) describes.

One pass of its loop handles at most 100 messages, and stops after the message that brings it past 1
second. The second starts once the first read of the log ended. While messages are left, the next
pass follows at once and goes on in order, so a burst does not hold the hooks and calls that wait on
the loop. Two cases hold work until the log is read to its end:

- After a start, or after a lost log answers again, the daemon runs nothing before its first
  catch-up. A task that the rest of the log withdraws never starts. Hooks and calls still apply.
- A daemon with a runner file that is behind runs nothing and applies no hook, call or answer,
  since another runner may have taken the task (see [runners.md](runners.md)).

A [triage decision](decisions.md) runs a command inside its message's handling. A pass can so last 1
second and one more command's `timeout`, 5 seconds by default. While work is held, the commands of
its passes add up, until `daily_calls` is spent.

`--once` routes what is pending and exits. It starts no runs, since no daemon would stay to hear
their hooks.

`priory daemon --view-only [DIR]`, on a machine with no runner file in a factory of several,
mirrors every runner's asks and tasks and serves them, and runs nothing (see
[runners.md](runners.md#a-machine-that-only-views)).

## The pieces

The drawing shows the intake, the log, the daemon, the agents and the views on one machine. Under
them, it shows several machines that share one log, which [runners.md](runners.md) explains.

![Priory's pieces. On one machine, the intake polls GitHub, Linear, Slack and schedules and publishes on the log, one SQLite file. The daemon reads the log, takes webhooks and starts agents, Claude Code or Codex, in tmux and a git worktree. Four views read the state and send answers: the web view, the GitHub extension, the Herdr panels and the command line. On several machines, runner a and runner b each hold a daemon, its agents and its own state file, and share one Postgres log with a view-only machine that runs nothing.](../images/diagrams/pieces.svg)

## State

The daemon keeps its state in one SQLite file, which `PRIORY_DB` names. It holds the inbox, tasks,
runs, prompts, asks, waits, results and trace records. The listing commands, such as `priory tasks`,
read the same file.

The daemon refuses to start without `PRIORY_DB`. It also refuses an empty name, `:memory:` or a
`file:` URI, because SQLite may not keep those on disk.

Clones and worktrees live in a separate folder, Priory home. The daemon's socket sits at a short
path derived from it (see [home.md](home.md#socket-spool-and-lock)).

## A task's life

For a task that a labelled issue starts, on a workflow whose first step is a model step:

1. The intake publishes the issue event and a task request. The daemon creates the task, `queued`
   at the workflow's start step ([routing.md](routing.md)).
2. When the machine has room ([room.md](room.md)), the daemon adds a worktree and starts the step's
   agent in tmux. The task is `running` ([runs.md](runs.md)).
3. The daemon types the step's prompt through the outbox ([outbox.md](outbox.md)). Hooks tell it
   when the agent is idle or busy ([signals.md](signals.md)).
4. The agent ends its turn with a tool: `result`, `ask` or `wait` ([tools.md](tools.md)). A result
   moves the task to the next step. An ask or a wait puts the task to sleep with no process, until
   an answer or an event wakes it ([waits.md](waits.md)).
5. Every second, the daemon checks each live run's health. A crash, a timeout or a permission
   prompt fails or blocks the task, and the desk shows it ([health.md](health.md),
   [desk.md](desk.md)).
6. At `done`, a task with a pull request waits for the pull request's checks before it is done
   ([waits.md](waits.md)). Later, the sweep removes its worktree ([sweep.md](sweep.md)).

## Which file to read

The keys of `factory.toml`, workflows and agents are in [docs/reference/](../reference/README.md).

- [routing.md](routing.md): how one message is recorded, acked and routed to a task.
- [home.md](home.md): what `PRIORY_HOME` holds: clones, worktrees, the socket and the lock.
- [runs.md](runs.md): how a run starts its harness, a repository's setup, resume and teardown
  recipes, and the queue, bands, turns between lanes, `max_running` and holds.
- [room.md](room.md): when the machine has room to admit a run, and queue stalls.
- [runners.md](runners.md): which runner owns each task in a factory of several, leases,
  `priory give`, and answering another runner's ask.
- [agents-slice.md](agents-slice.md): the systemd slice that caps every agent's CPU and memory.
- [sandboxes.md](sandboxes.md): the bubblewrap jail a workflow's `sandbox` starts its agents in,
  what a jailed run sees and keeps, and the runner that cannot jail. To turn one on, follow
  [How to jail a workflow's agents](../jailing-a-workflow.md).
- [memory-gate.md](memory-gate.md): `priory memory acquire`, which queues heavy commands for memory.
- [sessions.md](sessions.md): shared agent sessions, attaching to a run's terminal, and trusting the
  worktrees folder and each clone for Claude.
- [codex.md](codex.md): how a Codex run differs from a Claude run.
- [cloud.md](cloud.md): cloud runs, which run a step in a Claude cloud session and end it by the
  branch the session pushes.
- [signals.md](signals.md): the hook signals a run sends, the nudge after a silent turn, and the
  nudge's evaluation.
- [skills.md](skills.md): how the factory's skills, `instructions.md` and memories reach every
  run, the `skills` an agent names to narrow them, the skills and memories a run gets when it
  touches a file under their `paths`, the `[kit]` and `[memories]` repositories each runner fetches, the hashes and commits each run records, the
  memories agents write with `remember` and `forget`, which a person accepts, and the daily pull
  request that moves accepted ones into the memories repository or the kit.
- [writing.md](writing.md): the factory's writing guide, which every agent's system prompt carries,
  and its evaluation.
- [guard.md](guard.md): the tool guard, which denies irreversible tool calls no person approved.
- [health.md](health.md): run verdicts, failed or blocked tasks, a step's budget, repair, and the stall handler.
- [desk.md](desk.md): `priory desk`, reports and `priory post`, resume, cancel, revive, snooze, say,
  pause, and `priory seen` for Since you looked.
- [sweep.md](sweep.md): worktree removal, reclaiming build output, retiring asleep tasks, sweep scripts and the sweeper.
- [tools.md](tools.md): how a run uses the MCP tools: ending a turn, subscriptions, consulting an
  investigator, proofs and `priory gate`, moving between steps, intervention, code steps, the `run`
  action, approvals and staged tasks, which a `staged` trigger runs as a trial that writes nothing.
  [MCP tools](../reference/tools.md) lists each tool.
- [evidence.md](evidence.md): evidence items, a step's `record` command, `priory evidence add`,
  the admission checks that keep secrets out, the pull request's Evidence section and how long
  items stay.
- [waits.md](waits.md): asks and answers, autopilot, wait conditions, and the checks gate before `done`.
- [decisions.md](decisions.md): decision models, the triage model that settles feedback which asks
  the agent for nothing, `priory calibrate`, and the fallback.
- [debates.md](debates.md): debate steps: two agents' turns, when the debate ends, the result or
  the ask it leaves, and its cost.
- [asks.md](asks.md): delivering an outside ask's answer to the session that asked.
- [outbox.md](outbox.md): prompt states and how the daemon types a prompt.
- [reports.md](reports.md): reports of sections that a workflow writes, and the picks a person
  makes on them.
- [trace.md](trace.md): trace records, token counts, `priory report`, `priory costs`, the attention
  report, outcome labels, `priory grades`, `priory report risk` and the OpenTelemetry export. To send
  the export to a backend, follow
  [How to send traces to an OpenTelemetry backend](../sending-traces-to-opentelemetry.md).
- [metrics.md](metrics.md): the metrics each process sends over OTLP, the process, log, runs, intake, work and room groups,
  `PRIORY_METRICS`, the per-minute cap and what a failed send loses. To send them to a collector
  or a backend and set alerts, follow [How to send metrics to an OpenTelemetry backend](../sending-metrics.md).
- [spend.md](spend.md): spend caps per task, day and week on the factory, a trigger or a lane,
  the ask to raise a cap or stop a task, the new runs a reached cap holds, and usage caps on the
  Claude plan's percent.
- [score.md](score.md): `priory score`, which grades a task's finished runs with the factory's
  scorers, the intent scorer, which asks a decision model about the trigger's intent and no-op
  cases, and `priory score --calibrate`, which measures a judge scorer against a person's labels.
- [patterns.md](patterns.md): failure patterns, `priory patterns find`, which groups the day's
  failed, blocked, repaired and marked-wrong tasks by step and reason, the desk's `pattern` row,
  closing and dismissing a pattern, and capturing its tasks as benchmark cases.
- [bench.md](bench.md): `priory bench capture`, which turns a past task into a benchmark case,
  `priory bench replay`, which plays one case under one configuration, and `priory bench` with
  `--base` and `--head`, which compares two commits of the factory on a benchmark.
- [batches.md](batches.md): batches, `priory batch add`, `priory batch show` and `priory batch edit`, split issues, the plan a
  planning task sends, the go and the `merged` hold condition.
- [relations.md](relations.md): how tasks relate, `priory relate`, the relations Priory records
  itself, and `priory tasks --graph`.
- [search.md](search.md): TL;DRs, the summarizer, `priory search`, and the optional embeddings.
- [load.md](load.md): the load test, how to rerun it and the limits it measured.
- [serve.md](serve.md): the HTTP server over the state, its token and its limits.
- [reload.md](reload.md): how the daemon and the server follow edits of the factory's files, the
  keys that wait for a restart, and what an edit does to a running task.
- [upgrades.md](upgrades.md): how the daemon finds, verifies and installs a newer release by itself,
  and how it rolls back.
- To run Priory as systemd user services, follow
  [How to run Priory as services](../running-as-services.md). The listing commands, such as
  `priory runs`, are in [the command reference](../reference/cli.md).
