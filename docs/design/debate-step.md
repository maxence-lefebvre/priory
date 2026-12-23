# A debate step

This page explains how a workflow step has two agents debate one question for a fixed number of
rounds, keeps the transcript as the step's evidence, takes their joint verdict as the step's
result, and asks a person when they do not converge. It keeps what the slices not built yet need.

Status: partly built. The first slice, the CLI half of later slice 1, the report of later slice 2
and the roles of later slice 3 are on main ([debates.md](../daemon/debates.md)). The task page half
of later slice 1, and later slices 4 and 5, are not built. The maintainer approved every open
question's recommendation on 2026-11-22, and the built slices follow them.

The two agents should differ, ideally by harness: a Claude Code agent and a Codex agent. Two
models that fail in different ways catch more than one model asked twice.

The page rules out open-ended chat between agents. The daemon owns the rounds, the turn order and
the cost cap, as Principle 2 of the [PRD](../prd.md#principles) asks: code decides what code can
decide.

## The model

Built: [debates.md](../daemon/debates.md) describes the turns, the end conditions, the result and
the cost, [workflows.md](../reference/workflows.md) the `debate` table, and
[tools.md](../reference/tools.md#positionverdict-argument-concedes) the `position` tool.

### When they do not converge

The ask goes to a person, never to a lead ([debates.md](../daemon/debates.md#the-end)). Routing a
split between two models to a third model is the chat this page rules out, one message longer.
Later slice 4 keeps that rule: a debate may take an agent's ask in place of a lead, and a debate's
own split still goes to a person.

### What this is not

- **Not a room.** No channel exists that an agent can post to or wait on.
- **Not status.** A worker reports to the factory with `result`, `progress` and `finding`, and
  the daemon routes events. No agent tells another agent how its work is going.
- **Not a team.** A debate has two agents and one question. Three agents, or a question that
  changes mid-debate, is another task.
- **Not a judge.** A scorer grades finished work ([score.md](../daemon/score.md)). A debate
  decides before the work.

## The first slice: two agents, fixed rounds, a verdict or an ask

Built: [debates.md](../daemon/debates.md).

## Later slices

1. Partly built. Positions listed in `priory task ID --json` as they arrive, before the result
   exists: built, as the task's `debates` field
   ([serve.md](../reference/serve.md#task-in-detail)). It withholds the first opening until the
   second is stored, so the openings stay blind. On the task page: not built, and it needs a
   reviewed design.
2. Built. `priory report debates` ([debates.md](../daemon/debates.md#measuring-debates)).
3. Built. Roles ([debates.md](../daemon/debates.md#turns)). The transcript and the trace do not
   record roles yet.
4. Not built. A debate on an agent's ask: a trigger routes eligible asks to a debate in place of a
   lead, under the same limits as `hands-off`.
5. Not built. The transcript on the web task page as a two-column exchange, from a
   reviewed design.
