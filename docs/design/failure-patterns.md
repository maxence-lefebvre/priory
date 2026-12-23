# Failure patterns

This page explains how R10.8 works: "A failure pattern groups the tasks that failed, blocked, were
repaired or were marked wrong at one step for the same reason." It holds the model, the slices, and
the open questions with a recommendation for each.

Status: partly built. The first slice is built: `priory patterns find`, the desk row, close,
dismiss and capture, as [patterns.md](../daemon/patterns.md) describes. Later slices 3 and 4 are
built. Later slices 1, 2 and 5 are not.

## The model

Built: [patterns.md](../daemon/patterns.md) describes the evidence, the signature, the pattern, its
desk row, and close, dismiss and capture. Why it is built this way:

- Code decides the signature, so a pattern is the same tomorrow as today, and costs no model.
- Each piece of evidence is a trace record appended once. So a pattern needs no table, its count
  only grows, and the same failure next week joins it.
- Capture ties a factory change to the failures it was meant to end: the fix is compared on the
  pattern's own tasks with `priory bench` before it merges. LangSmith Engine works the same way: it
  turns production traces into tracked issues and replays an issue's traces against a fix.

## The first slice

Built: [patterns.md](../daemon/patterns.md) describes it.

## Later slices

1. Not built. A model step that proposes the fix: from a pattern, a task whose agent reads the
   pattern's matches and opens a pull request on the factory, labeled `benchmark`, so the existing
   comparison workflow runs on the captured cases.
2. Not built. A web panel for patterns, with Close, Dismiss and Capture, from a design a
   person reviewed. The web view shows the row as plain text.
3. Built: a stop is recorded when it happens. See
   [patterns.md](../daemon/patterns.md#finding-patterns).
4. Built: `[patterns] least`. See [factory.md](../reference/factory.md#patterns).
5. Not built. Learn from what a person does: a dismissed signature could lower the weight of similar
   ones.

## Open questions

1. **Should a model group the texts?** It would join reasons that code cannot, such as two
   phrasings of one fault. It also costs a call a night and moves a pattern's id with the model's
   mood. Recommendation: code only, until patterns that should be one show up in `--all`.
2. **Should a pattern span workflows?** A fault in a shared agent shows at steps of several
   workflows. Recommendation: no. The fix lands in one workflow's step or agent, and the step
   names where to look.
