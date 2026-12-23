# Intent and no-op cases on a trigger

This page explains why a trigger names the outcome it exists for and the cases that must cost no
attention, and what reads them. It keeps the slice that is not built.

Status: partly built. The model and later slices 1 to 4 are built. Slice 5 is not built.

## The model

Built: [triggers.md](../reference/triggers.md#intent-and-noop) lists the keys,
[score.md](../daemon/score.md#an-intent-scorer) describes the scorer, and
[trace.md](../daemon/trace.md#no-op-tasks) describes the report.

## Later slices

1. Built: calibrating the intent scorer.
   [score.md](../daemon/score.md#calibrating-an-intent-scorer) describes it.
2. Built: weights per kind of attention. [trace.md](../daemon/trace.md#no-op-tasks) describes them.
3. Built: scoring every ended task of a trigger.
   [score.md](../daemon/score.md#every-ended-task-of-a-trigger) describes it.
4. Built: budget notices. [trace.md](../daemon/trace.md#attention-notices) describes them.
5. Not built. Show the intent and the cases on the web task page, from a design a person reviewed.
