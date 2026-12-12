# The daemon

The daemon turns the intake's events into tasks and carries each task through its workflow. It
starts agents in tmux, types their prompts, hears their hooks and tool calls, and moves each task
from step to step.

```sh
priory daemon [DIR] [--once]
```

`DIR` is the factory folder, `.` by default. The daemon checks the factory as `priory check` does,
and refuses to start while it has problems. It then follows edits of the factory's files without a
restart ([reload.md](reload.md)).

It reads the output `factory.intake` of the event log, herdr-bus by default or Postgres with
[`[log] backend = "postgres"`](../reference/factory.md#log), as the consumer `priory`, or
`priory.<runner>` in a factory of several runners ([runners.md](runners.md)). It records each event
in the inbox and routes it to a task ([routing.md](routing.md)). Without `--once`, it reads new
events every second and starts runs ([runs.md](runs.md)).

One pass reads at most 100 events, and stops after the event that brings it past 1 second. While
events are left, the next pass follows at once, so a burst does not hold the hooks and calls that
wait on the loop. Two cases hold work until the log is read to its end:

- After a start, or after a lost log answers again, the daemon starts no run before its first
  catch-up, since the rest of the log may withdraw a task. Hooks and calls still apply.
- A runner that is behind its runner file starts nothing and applies no hook, call or answer, since
  another runner may have taken the task ([runners.md](runners.md)).

A [triage decision](decisions.md) runs its command inside the event's handling, so one pass can last
1 second plus that command's `timeout`. An [intake decision](decisions.md#intake) runs on a thread
of its own and holds no pass.

`--once` routes what is pending and exits. It starts no runs, since no daemon would stay to hear
their hooks. `priory daemon --view-only [DIR]` mirrors every runner's asks and tasks and runs
nothing ([runners.md](runners.md#a-machine-that-only-views)).

## The pieces

The drawing shows the intake, the log, the daemon, the agents and the views on one runner. Under
them, it shows several runners that share one log, which [runners.md](runners.md) explains.

![Priory's pieces. On one machine, the intake polls GitHub, Linear, Slack and schedules and publishes on the log, one SQLite file. The daemon reads the log, takes webhooks and starts agents, Claude Code or Codex, in tmux and a git worktree. Four views read the state and send answers: the web view, the GitHub extension, the Herdr panels and the command line. On several machines, runner a and runner b each hold a daemon, its agents and its own state file, and share one Postgres log with a view-only machine that runs nothing.](../images/diagrams/pieces.svg)

## State

The daemon keeps its state in one SQLite file, which `PRIORY_DB` names: the inbox, tasks, runs,
prompts, asks, waits, results and trace records. The listing commands, such as `priory tasks`, read
the same file. The daemon refuses to start without `PRIORY_DB`, and refuses an empty name,
`:memory:` or a `file:` URI, because SQLite may not keep those on disk.

Clones and worktrees live in a separate folder, Priory home ([home.md](home.md)).

## A task's life

For a task that a labelled issue starts, on a workflow whose first step is a model step:

1. The intake publishes the issue event and a task request. The daemon creates the task, `queued`
   at the workflow's start step ([routing.md](routing.md)).
2. When the runner has room ([room.md](room.md)), the daemon adds a worktree and starts the step's
   agent in tmux. The task is `running` ([runs.md](runs.md)).
3. The daemon types the step's prompt through the outbox ([outbox.md](outbox.md)). Hooks tell it
   when the agent is idle or busy ([signals.md](signals.md)).
4. The agent ends its turn with a tool: `result`, `ask` or `wait` ([tools.md](tools.md)). A result
   moves the task to the next step. An ask or a wait puts the task to sleep with no process, until
   an answer or an event wakes it ([waits.md](waits.md)).
5. Every second, the daemon checks each live run's health. A crash, a timeout or a permission
   prompt fails or blocks the task, and the desk shows it ([health.md](health.md),
   [desk.md](desk.md)).
6. At `done`, a task with a pull request waits for its checks before it is done
   ([waits.md](waits.md)). Later, the sweep removes its worktree ([sweep.md](sweep.md)).

## Which file to read

The keys of `factory.toml`, workflows and agents are in [docs/reference/](../reference/README.md),
and every command is in [the command reference](../reference/cli.md).

- [routing.md](routing.md): how one event is recorded, acked and routed to a task, the task's inbox,
  news during a turn, and feedback on a done or failed task.
- [home.md](home.md): what `PRIORY_HOME` holds: clones, worktrees, the socket, the spool and the lock.
- [runs.md](runs.md): how a run starts its harness, a repository's recipes, the queue and its bands,
  turns between lanes, `max_running`, the review limit, keep busy, and holds.
- [room.md](room.md): when a runner has room to admit a run, urgent wakes, and queue stalls.
- [runners.md](runners.md): which runner owns each task in a factory of several, leases, runner
  filters, `priory give`, and acting on another runner's asks and tasks.
- [agents-slice.md](agents-slice.md): the systemd slice that caps every agent's CPU and memory.
- [sandboxes.md](sandboxes.md): the bubblewrap jail a workflow's `sandbox` starts its agents in, and
  what a jailed run sees and keeps. To turn one on, follow
  [How to jail a workflow's agents](../jailing-a-workflow.md).
- [secrets.md](secrets.md): which of the daemon's variables a run keeps, and how a run, a `run`
  action and a `record` command get the secrets they name. To give one, follow
  [How to give an agent its own token](../giving-an-agent-its-own-token.md).
- [memory-gate.md](memory-gate.md): `priory memory acquire`, which queues heavy commands for memory.
- [sessions.md](sessions.md): shared sessions, the context gauge and compaction, attaching to a run,
  and trusting the worktrees and each clone.
- [codex.md](codex.md): how a Codex run differs from a Claude Code run.
- [cloud.md](cloud.md): cloud runs, which run a step in a Claude cloud session and end it by the
  branch the session pushes.
- [signals.md](signals.md): the hook signals a run sends, and the nudge after a silent turn.
- [skills.md](skills.md): how skills, `instructions.md` and memories reach every run, skills and
  memories by path, the kit and memories repositories, and the memories agents write.
- [writing.md](writing.md): the factory's writing guide, which every agent's system prompt carries.
- [guard.md](guard.md): the tool guard, which denies irreversible tool calls no person approved.
- [health.md](health.md): run verdicts, failed or blocked tasks, a step's budget, repair, and the
  stall handler.
- [desk.md](desk.md): the desk and its items, `priory post`, resume, say, pause, revive, snooze, and
  Since you looked.
- [sweep.md](sweep.md): worktree removal, reclaiming build output, retiring asleep tasks, and sweep
  scripts.
- [tools.md](tools.md): how a run uses the MCP tools: ending a turn, subscriptions, proofs, moving
  between steps, consulting an investigator, intervention, code steps, approvals and staged tasks.
  [MCP tools](../reference/tools.md) lists each tool.
- [evidence.md](evidence.md): evidence items, a step's `record` command, the checks that keep
  secrets out, and the pull request's Evidence section.
- [waits.md](waits.md): asks and answers, autopilot, wait conditions, and the checks gate before
  `done`.
- [decisions.md](decisions.md): decision models, triage of feedback, `priory calibrate`, and the
  fallback.
- [debates.md](debates.md): debate steps: two agents' turns, when the debate ends, its cost, and
  the report that measures them.
- [asks.md](asks.md): delivering an outside ask's answer to the session that asked.
- [outbox.md](outbox.md): prompt states and how the daemon types a prompt.
- [kept-runs.md](kept-runs.md): runs of a step with `keep = true`, whose agent process outlives their
  sleep, and how a wake, `[keep]` and a restart treat them.
- [reports.md](reports.md): reports of sections that a workflow writes, and the picks a person
  makes on them.
- [trace.md](trace.md): trace records, tokens, the OpenTelemetry export, `priory report`, costs,
  outcome labels, grades, risk and attention. To send the export to a backend, follow
  [How to send traces to an OpenTelemetry backend](../sending-traces-to-opentelemetry.md).
- [metrics.md](metrics.md): the metrics each process sends over OTLP, and what a failed send loses.
  To send them to a backend, follow [How to send metrics to an OpenTelemetry backend](../sending-metrics.md).
- [spend.md](spend.md): spend caps per task, day and week, the ask a reached cap raises, and usage
  caps on the Claude plan.
- [score.md](score.md): `priory score`, scorers, the intent scorer, gates, and calibrating a judge
  against a person's labels.
- [patterns.md](patterns.md): failure patterns, `priory patterns find`, and closing, dismissing or
  capturing a pattern.
- [bench.md](bench.md): turning a past task into a benchmark case, replaying one case, and comparing
  two commits of the factory on a benchmark.
- [batches.md](batches.md): batches, the plan a planning task sends, split issues, the go, and the
  `merged` and `waiting` conditions.
- [relations.md](relations.md): how tasks relate, `priory relate`, the relations Priory records
  itself, and `priory tasks --graph`.
- [search.md](search.md): TL;DRs, the summarizer, `priory search`, and the optional embeddings.
- [load.md](load.md): the load test and the limits it measured.
- [serve.md](serve.md): the HTTP server over the state, its token and its limits.
- [reload.md](reload.md): how the daemon and the server follow edits of the factory's files, and the
  keys that wait for a restart.
- [upgrades.md](upgrades.md): how the daemon finds, verifies, installs and rolls back a release.
- To run Priory as systemd user services, follow
  [How to run Priory as services](../running-as-services.md).
