# Costs across every runner

This note designs how `priory costs`, `/api/costs` and the web Costs page show what the whole
factory spent, on every machine, including a view-only machine that runs nothing. It keeps the
slice that is not built and its open questions.

Status: partly built. Slices 1 to 3 are built: each runner sends `priory.step.cost`, backfills its
earlier records once, and `priory costs` and `/api/costs` count every runner. Slice 4, the Costs
page, is not built.

## The message, the backfill and the count

Built: [Costs in trace.md](../daemon/trace.md#costs) describes them, and
[events.md](../reference/events.md#priorystepcost) lists the message's fields. The message carries
no price: `prices.toml` stays the one price source, so a changed price changes past costs on every
machine, as it does on one runner.

## The Costs page

The page needs a small design change, so a person reviews a design before the UI slice. The split
picker, tiles, day chart and tables keep their shape. What changes:

1. A line under the tiles names the runners counted, and each runner whose costs may be late: one
   away past its lease, or one with no cost reported. For example "2 runners counted. laptop last
   seen 3 h ago: its later costs arrive when it is back."
2. On a view-only machine, the page opens with `machine` as its first split, since a person there
   wants to see who spent what.
3. The spend caps and held tasks section says it shows this machine's caps only, or hides on a
   view-only machine, which has none.

Before the UI slice, a person reviews a Claude Design artifact that shows:

- The page on a runner of a 2-runner factory, both reporting.
- The page on a view-only machine, split by `machine`.
- One runner away past its lease, and one runner with no cost reported.
- The caps section on a runner and on a view-only machine.
- A phone width, and dark mode, per `DESIGN.md`.

## Slices

1. Built: publish `priory.step.cost`. [trace.md](../daemon/trace.md#costs) describes it.
2. Built: backfill on upgrade. [trace.md](../daemon/trace.md#costs) describes it.
3. Built: count every runner in `priory costs` and `/api/costs`.
   [trace.md](../daemon/trace.md#costs) describes it.

### 4. The Costs page

- **Code.** The reviewed design: the runners line, the default split on a view-only machine and the
  caps scope.
- **Tests.** The page's component tests for each state the design shows.

## Open questions

1. **Should spend caps count every runner?** A factory-wide `week` cap would then hold tasks on
   every runner from one total. Recommendation: not in these slices. A cap could read the rows
   slice 3 counts, but a runner cut off from the log would then hold or free tasks on stale
   numbers. Design that apart.
2. **Should merges and scores cross too?** A view-only machine owns no task, so it counts no merge
   and no score. Recommendation: a later slice adds the merged pull requests and the scores each
   runner counts as two small messages of the same kind, once a person asks for them on the hub.
