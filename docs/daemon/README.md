# The daemon

The daemon turns the intake's events into tasks and carries each task through its workflow. Start
with [overview.md](overview.md): the command, the pieces, the state and a task's life. The keys
of the factory's files are in [docs/reference/](../reference/README.md), and every command is in
[the command reference](../reference/cli.md).

## Tasks and events

- [overview.md](overview.md): the command, its passes over the log, the pieces, the state, a task's life.
- [routing.md](routing.md): recording and routing an event, a task's inbox, news, feedback.
- [home.md](home.md): what `PRIORY_HOME` holds: clones, worktrees, the socket, the spool, the lock.
- [batches.md](batches.md): batches, their plan, split issues, the go, `merged` and `waiting`.
- [runbooks.md](runbooks.md): standalone runbooks, their key, holder, pull request steps and writes.
- [counts.md](counts.md): a standalone runbook's count, its script, where it runs and what it publishes.
- [relations.md](relations.md): how tasks relate, `priory relate` and `priory tasks --graph`.
- [search.md](search.md): TL;DRs, the summarizer, `priory search` and embeddings.
- [journals.md](journals.md): why a trigger keeps a journal on the log, its security and its limits.

## Runs and room

- [runs.md](runs.md): starting a harness, recipes, the queue, lanes, the review limit, keep busy, holds.
- [room.md](room.md): admitting a run, urgent wakes, jams, the memory gate and the agents slice.
- [runners.md](runners.md): task owners in a factory of several runners, leases and `priory give`.
- [claims-model.md](claims-model.md): the TLA+ model of claims and leases, what TLC proves and how to run it.
- [claims-trace.md](claims-trace.md): checking the shuffled test's runner against the claims model.
- [starts-model.md](starts-model.md): the TLA+ model of a start that makes its worktree on a thread.
- [passes-model.md](passes-model.md): the TLA+ model of a pass's pacing and kept lists, and the longest waits.
- [answers-model.md](answers-model.md): the TLA+ model of a held answer, its delivery and its command.
- [sandboxes.md](sandboxes.md): the bubblewrap jail of a workflow's `sandbox`.
- [secrets.md](secrets.md): the variables a run keeps and the secrets it names.
- [sessions.md](sessions.md): shared sessions, the context gauge, compaction, attaching, kept runs, trust.
- [codex.md](codex.md): how a Codex run differs from a Claude Code run.
- [cloud.md](cloud.md): runs in a Claude cloud session, ended by the branch it pushes.
- [signals.md](signals.md): the hook signals a run sends, and the nudge after a silent turn.
- [outbox.md](outbox.md): prompt states and how the daemon types a prompt.
- [skills.md](skills.md): skills, `instructions.md` and memories for every run, and the kit.
- [writing.md](writing.md): the factory's writing guide in every agent's system prompt.
- [markdown.md](markdown.md): how agent text renders, its limits, its charts and what agents are told.
- [guard.md](guard.md): the tool guard, which denies irreversible calls no person approved.
- [doing.md](doing.md): each agent's sentence of what it is doing, its sources and its redaction.

## Turns, asks and checks

- [tools.md](tools.md): how a run uses the MCP tools to end a turn, move, consult and stage.
- [waits.md](waits.md): asks and answers, autopilot, wait conditions and the checks gate.
- [asks.md](asks.md): delivering an outside ask's answer to the session that asked.
- [decisions.md](decisions.md): decision models, triage of feedback and `priory calibrate`.
- [debates.md](debates.md): debate steps, their end, their cost and their report.
- [evidence.md](evidence.md): evidence items, the `record` command and the Evidence section.
- [previews.md](previews.md): a person's preview of a task's app, its address, secret and lifetime.
- [reviews.md](reviews.md): a person's comments on a diff and its screenshots, sent to the agent and GitHub.
- [guides.md](guides.md): a pull request's review guide, its run, its checks and its quiz.
- [reports.md](reports.md): a workflow's section reports, and a person's picks on them.
- [health.md](health.md): run verdicts, failed or blocked tasks, budgets, repair and stalls.
- [desk.md](desk.md): the desk and what a person does from it.
- [sweep.md](sweep.md): worktree removal, build output, retiring asleep tasks, sweep scripts.

## Measures

- [trace.md](trace.md): trace records, tokens, the OpenTelemetry export, reports, costs and risk.
- [metrics.md](metrics.md): the metrics each process sends over OTLP.
- [spend.md](spend.md): spend caps and usage caps on the Claude plan.
- [score.md](score.md): `priory score`, scorers, gates and calibrating a judge.
- [patterns.md](patterns.md): failure patterns and what a person does with them.
- [verdicts.md](verdicts.md): comment verdicts, edge rates and the evidence on a workflow's weakest step.
- [bench.md](bench.md): benchmark cases, replay and comparing two factory commits.
- [load.md](load.md): the load test and the limits it measured.

## Serving and upgrades

- [serve.md](serve.md): the HTTP server over the state, its token and its limits.
- [reload.md](reload.md): following edits of the factory's files, and keys that wait for a restart.
- [upgrades.md](upgrades.md): finding, verifying, installing and rolling back a release.
- To run Priory as systemd user services, follow [How to run Priory as services](../running-as-services.md).
