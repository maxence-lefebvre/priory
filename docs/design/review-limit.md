# Review limit

A factory that opens pull requests faster than a person reviews them raises the attention each
merge costs, and its stale branches then cost rebases and tokens. The room check counts memory, disk
and CPU, not the reviewer. This note keeps the plan for holding starts on the person's review, from
the second scout report of other agent factories (idea 7). Sourcegraph Batch Changes inspired it:
its rollout windows set the rate at which changesets publish, and its bulk operations act on every
changeset that matches a filter.

Status: partly built. The first slice, later slice 4 and later slice 7 are built, and so is the
lane limit of later slice 1: [runs.md](../daemon/runs.md#review-limit) describes them. Later slices
2, 3, 5 and 6, and the weight of slice 1, are not built.

## The first slice: hold new starts at the limit

Built: [runs.md](../daemon/runs.md#review-limit) describes it.

## Later slices

1. Partly built. A limit per lane in `lanes.toml` is built: see
   [runs.md](../daemon/runs.md#review-limit). Not built: a weight per pull request, such as by its
   changed lines. The intake records no changed lines yet, and the weight's formula is open.
2. Not built. Bulk verbs on a batch: one action over several entries, such as a comment on each
   pull request or a re-queue of the failed entries. Build them on the
   [lane bulk verbs](../daemon/runs.md#a-lanes-tasks-at-once), as a batch selector.
3. Not built. Adopting a pull request a person opened as a batch entry, so the limit counts it.
4. Built: [runs.md](../daemon/runs.md#rollout-window) describes it.
5. Not built. A preview of the difference between a batch's applied plan and an edited one, before
   the go.
6. Not built. The desk line on the web Desk, from a design a person reviewed.
7. Built: [runs.md](../daemon/runs.md#a-limit-held-too-long) describes it.
