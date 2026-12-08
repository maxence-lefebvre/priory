# Batches

This page explains the parts of batches that were left after the first slices, and the open
questions.
[docs/daemon/batches.md](../daemon/batches.md) describes what works today: `priory batch add`, the
plan and its refusals, edits, splits, the go, `merged` and `waiting` moments, stacked entries, the
failure, revive and issue asks, the desk line, the HTTP API and the web view.

Status: built. Every stacked entry item below is on main, as
[daemon/batches.md](../daemon/batches.md#the-waiting-condition-and-stacked-entries) describes. The
open questions stay open.

It is the design round for bowtie idea 10, trimmed to what is left. A **batch** is a set of issues
that one planning task turns into ordered tasks under one ask. An **entry** is one task of a batch.
A **stacked entry** is one with a `waiting` edge: it starts from its stacking parent's branch, and
its pull request is based on it.

## Stacked entries: what is left

- **Revalidate the parent at the start.** Built: see
  [daemon/batches.md](../daemon/batches.md#the-waiting-condition-and-stacked-entries).
- **Tell the entry when the parent pushes again.** Built: see
  [daemon/batches.md](../daemon/batches.md#the-waiting-condition-and-stacked-entries).
- **Skip the overlap hold for a stacking pair.** Built: see [runs.md](../daemon/runs.md#overlapping-files).
  The hold skips the tasks an entry stacks on, its parent and that parent's own parents, since the
  entry's branch holds their commits.
- **Handle the retarget before the merge.** Built: see
  [daemon/batches.md](../daemon/batches.md#the-waiting-condition-and-stacked-entries).

## Open questions

Each with a recommendation, taken for anything reversible.

1. **Add an issue to a going batch?** Start a second batch. A later slice can let `priory batch add
   --after TASK` make the new batch's roots wait on a task of the first.
2. **Cancel a going batch in one verb?** `priory cancel` per task works. Add `priory batch cancel`
   if the desk line needs a Cancel button.
3. **Several runners?** Batches stay refused in a factory of several runners until a slice adds
   claims: a local transaction cannot stop another runner from claiming a request on the same issue.
4. **Cap a chain of stacked entries?** `max_prs` caps one task's own stack. The plan adds no cap
   across tasks; add one if long chains of stacked entries prove hard to review.
