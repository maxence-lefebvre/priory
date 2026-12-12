# Review limit

A factory that opens pull requests faster than a person reviews them raises the attention each
merge costs, and its stale branches then cost rebases and tokens. The room check counts memory, disk
and CPU, not the reviewer. This note keeps the plan for holding starts on the person's review, from
the second scout report of other agent factories (idea 7). Sourcegraph Batch Changes inspired it:
its rollout windows set the rate at which changesets publish, and its bulk operations act on every
changeset that matches a filter.

Status: partly built. The first slice, `[queue] review_limit` with its desk line, is on main, as
[runs.md](../daemon/runs.md#review-limit) describes. So are a lane's own limit, from later slice 1,
the rollout window of later slice 4, and the notice of later slice 7.

## The first slice: hold new starts at the limit

Built. See [runs.md](../daemon/runs.md#review-limit).

1. `[queue] review_limit`, an integer of at least 1. Without it, nothing changes.
2. A pull request waits for a person while it is open and no agent works on its task: the task is
   not `queued`, `ready`, `running`, `failed` or `dropped`. Code decides this from the state file,
   with no model.
3. A queued task whose first run has not started waits while its batch, then its lane, has that many
   such pull requests. A woken or resumed task starts whatever the count, and so does a task of the
   first band. The waiting task holds back no other task.
4. The task's reason and one desk line per lane or batch say why, and `priory desk --json` carries
   the lines as `reviews`. No schema change: the lines come from the reasons the daemon writes.

## Later slices

1. Partly built. A limit per lane in `lanes.toml` is built: `[lane."x"] review_limit` replaces
   `[queue] review_limit` for that lane. Not built: a weight per pull request, such as by its
   changed lines. The intake records no changed lines yet, and the weight's formula is open.
2. Not built. Bulk verbs on a batch: one action over several entries, such as a comment on each
   pull request or a re-queue of the failed entries. Build them on the lane bulk verbs of the
   [fair lanes](fair-lanes.md) note, as a batch selector.
3. Not built. Adopting a pull request a person opened as a batch entry, so the limit counts it.
4. Built. A rollout window for a batch: `[batch] rollout` holds a batch's new entries while it
   opened that many pull requests in the last 24 hours, beside the review limit. It counts every
   pull request the batch opened, merged or closed ones too, since it paces publishing, not review.
   See [runs.md](../daemon/runs.md#rollout-window).
5. Not built. A preview of the difference between a batch's applied plan and an edited one, before
   the go.
6. Not built. The desk line on the web and Herdr Desks, from a design a person reviewed.
7. Built. A notice when the count stays at the limit for a long time: `[queue]
   review_limit_notice`, one day by default, puts one `review` row on the desk. The daemon records
   when each lane or batch reaches its limit and drops below it. See
   [runs.md](../daemon/runs.md#a-limit-held-too-long).

## Open questions

1. **Should an approved pull request still count?** It waits for a person's merge, which is the
   person's irreversible step, so it counts. Recommendation: keep counting it, and revisit if
   factories merge through a merge queue that no person drives.
2. **Should a draft count?** The intake does not report drafts yet. Recommendation: count it, until
   an agent opens drafts on purpose.
