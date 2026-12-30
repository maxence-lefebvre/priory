# Approve by confidence

This page explains how the daemon answers a reversible ask with the agent's own recommendation,
when the agent states a confidence and a person set the level that is enough. It holds the
slices that build it.

Status: partly built. The first slice and later slices 1 to 4 are on main:
[waits.md](../daemon/waits.md#answered-by-auto) describes the fields, the level, the auto answer,
`priory overturn`, `priory report asks` and [the audit sample](../daemon/waits.md#the-audit-sample),
and the task page's list of answered asks. A decision model's second confidence is built as
[`[decisions.asks]`](../daemon/decisions.md#asks). Later slice 5, the web Desk's confidence and
rationale on an open ask, is built too: [DESIGN.md](../../DESIGN.md#confidence) describes it.

The name is the scout report's. The feature answers a question. It never grants an approval.

The idea comes from a read of other agent factories on 2026-11-22. GitHub Copilot rates each issue
change high, medium or low, and a repository's [automation
level](https://docs.github.com/en/copilot/concepts/agent-capabilities/agent-powered-workflows-and-operations/about-automation-rationale-and-approvals)
sets which ones apply without a person, each with a kept rationale. [Mastra
Factory](https://factory.mastra.ai/llms-full.txt) phases have "Approve only when" conditions.
[Cursor](https://cursor.com/docs/approval-agents) approves low-risk pull requests from policy files.

Principle 4 of the [PRD](../prd.md#principles) does not move: an irreversible step runs only after
a person approved that step, unless the factory marks it autonomous with a reason.

## The model

Built: [waits.md](../daemon/waits.md#answered-by-auto) describes what the agent states, what a
person sets, which asks are eligible and what the daemon does.
[tools.md](../reference/tools.md#confidence) lists the fields, and
[triggers.md](../reference/triggers.md#auto_answer) the level.

### Why an agent's own word is enough here, and where it is not

A confidence is a claim by the party that wants to go on. Four things bound the damage:

- Only reversible work follows an auto-answer. The irreversible step still waits for a person, who
  reads the result and the list of auto-answered asks before approving.
- The level is a line in a trigger file, changed by a pull request.
- Every auto-answer leaves a record with its rationale.
- A person can overturn one (later slice 2), and the share overturned is the measure of whether
  the level is right.

The confidence never reaches a place that widens it: it is not a grade, not a merge risk, and no
input to queue order or routing.

## The first slice: fields, level and the auto-answer

Built: [waits.md](../daemon/waits.md#answered-by-auto).

## Later slices

1. Built. A plan approved by confidence ([tools.md](../daemon/tools.md#plan)).
2. Built. `priory overturn` ([waits.md](../daemon/waits.md#answered-by-auto)).
3. Built. `priory report asks` ([trace.md](../daemon/trace.md#asks)).
4. Built. The audit sample ([waits.md](../daemon/waits.md#the-audit-sample)).
5. Built. The web Desk shows confidence and rationale on an open ask
   ([DESIGN.md](../../DESIGN.md#confidence)).

## Open questions

1. **Can an agent raise its confidence to avoid waiting?** Yes, and nothing in a prompt prevents
   it. Recommendation: accept it inside the bounds above, never tell the agent its task's level,
   and let the audit sample show it.
