# A circuit breaker on a repeated failure

This page explains how the daemon could stop a fix loop that makes no progress: a step's gate, a
red check or a repair that fails the same way as the attempt before. It holds the model, the slice
that is built, the slices after it, and the open questions with a recommendation for each.

Status: built. The first slice, the `ci-fix-exhausted` reason for the done gate's red checks, is
described in [A fix that fails the same way](../daemon/waits.md#a-fix-that-fails-the-same-way).
Every later slice is built, and each links to the page that describes it. Slice 6, a red base
branch, came after the others.

## Why

A spend cap ends a loop late, after the money is gone, and it cannot tell a loop from honest work
([spend.md](../daemon/spend.md)). A repeated failure can: a fix whose checks fail with the same
signature as the commit before it changed nothing the checks can see. That is a fact code can
check, so the daemon decides it, as Principle 2 of the [PRD](../prd.md#principles) asks. What to do
next is not, so a person decides.

Other factories do the same. GitHub Agentic Workflows' loop guide says to "attempt bounded fix
retries, stop on repeated identical signature, pause with structured reason". Cline's SDK stops a
session with `finishReason: "mistake_limit"` after consecutive recoverable mistakes. Kiro Crew's
Task Runner retries "up to 3 attempts, then re-plan".

## What existed when this note was written

- The checks gate wakes the agent on every red check at its result's commit, with no bound (`judge`
  in `crates/priory-core/src/tools/checks.rs`, [waits.md](../daemon/waits.md#done-and-checks)). A
  result that names a commit whose checks already failed wakes the agent again at once.
- A repair restarts a run once, then leaves the task failed ([health.md](../daemon/health.md#repair)).
- The stall handler makes at most 3 calls per run ([health.md](../daemon/health.md#stalls-and-the-handler)).
- `priory gate` sends the daemon only its commit and exit code, not its output
  ([tools.md](../daemon/tools.md#proofs)).
- A check event carries a check's name and conclusion, not its error text
  ([events.md](../reference/events.md#githubcheck_runcompleted)).
- The daemon already asks a person about a stack, with a named agent ask that ends the task's gates
  (`ask_stack` in `tools/stacks.rs`).

## The model

A failure has a signature. A loop is two consecutive attempts with the same signature. On a loop,
the daemon does not wake the agent: it ends the task's gates and puts one agent ask on the desk,
named after a typed reason:

| Reason | Loop | Signature |
| ------ | ---- | --------- |
| `ci-fix-exhausted` | the done gate's red checks | the red checks' names and conclusions |
| `stuck` | a failing `priory gate` | the exit code and the first error line |
| `ci-timeout` | a check that never finishes | none: the time the gate has waited |

The options are `try again` and `stop`. An answer ends the streak, so each answer buys one attempt.

## Later slices

1. Built. `stuck`: `priory gate` keeps the first error line of its output, the trace record
   carries it, and two failed gate runs in a row with the same line and exit code ask a person. See
   [A gate that fails the same way](../daemon/tools.md#a-gate-that-fails-the-same-way).
2. Built. `ci-timeout`: a gate whose checks stay pending past a factory duration asks a person. See
   [waits.md](../daemon/waits.md#checks-that-stay-pending).
3. Built. The first error line of a check: the intake reads the check run's annotations and output
   title, so a fix that changes which test fails inside one job no longer matches. See
   [A red check's error line](../intake/pull-requests.md#a-red-checks-error-line).
4. Built. A `factory.loop.stopped` trace record with the reason and the signature, so a report can
   count loops by workflow. See [the trace schema](../trace-schema.md#factoryloopstopped).
5. Built. Budget notices: tell the agent how much of its step's budget is left, so it wraps up
   instead of being cut off. See [The budget notice](../daemon/health.md#the-budget-notice).
6. Built. A red base branch: when the base branch fails every check that the pull request fails,
   the gate neither wakes the agent nor asks. It waits for the base to turn green, then wakes the
   agent to merge it. One desk row says how many tasks wait. A red main once cost one fix run and
   one `ci-fix-exhausted` ask per task. See [waits.md](../daemon/waits.md#a-red-base-branch).

## Choices made while building

The note left these open. Each is the smallest option consistent with it.

- **The gate's first error line** is the first output line, stderr before stdout, that holds an
  error marker, such as `error:` or `FAILED`, and does not end in ` ok`. A bare `error` anywhere
  would match a passing test named after errors, which every run prints, and stop a loop that
  makes progress. A gate run with no such line never trips, since an exit code alone cannot
  tell honest work from a loop.
- **A check's first error line** comes from its first `failure` annotation, skipping GitHub
  Actions' `Process completed with exit code N.`, else from its output title. GitHub Actions leaves
  the output empty and puts errors in annotations, so reading the output alone would miss most
  checks. The intake reads each red run's annotations once per process, and again after a read
  that failed. A fork's CI writes them, so the intake drops their escape sequences and control
  characters, and the ask names the lines as data.
- **The record keeps one signature and the two commits.** A loop trips only when both attempts
  match, so "both signatures" are one value. All three reasons write the record, `ci-timeout` with
  the seconds it waited, so one query counts every stopped loop.
- **The streak after an answer** restarts at the first gate run after the stop: a failure counts
  against the run before it only when no `factory.loop.stopped` record of the task lies between.
- **The budget notice** goes out once per run, recorded in the `notices` table so a daemon restart
  does not send it again, at 80% of the step's budget, through the
  `PreToolUse` hook's context. The share is fixed, as open question 2 keeps the breaker's count
  fixed. It does not use task news, since news holds the next push and result once.

## Open questions

1. **Can the daemon stop a `priory gate` loop inside a turn?** It cannot end a turn early (see
   [urgent wakes](urgent-wakes.md#open-questions)). Resolved as recommended: `priory gate` prints a
   line that tells the agent a person decides next, and the ask belongs to the run, so the run ends
   asleep at its `Stop`.
2. **Should a factory turn the breaker off or raise its count?** Recommendation: not until a month
   of asks shows false trips. A count of 2 matches the loop guide.
