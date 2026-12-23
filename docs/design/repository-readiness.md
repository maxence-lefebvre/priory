# Repository readiness

This note designs `priory check --repo PATH`, from idea 9 of the scout report of other agent
factories (read 2026-11-22). [readiness.md](../reference/readiness.md) describes what works today.

Status: partly built. Slices 1 and 2, the check, its starter and its count of setup recipes, are
built: [readiness.md](../reference/readiness.md) describes them. Slice 3 is not built.

## Why

Most unattended runs that fail fail because of the repository, not the agent: no single test
command, no CI on pull requests, nothing that says how to build. Other factories score this.
Factory's Agent Readiness scores a repository on five levels and remediates with a command. Amp
publishes a checklist with a prompt per item. A score also gives a new user a first result before
any task runs.

## Design

Built: [readiness.md](../reference/readiness.md) describes the read-only check, its seven
criteria, who fixes each, unknown results and exit 0. The criteria carry no weights and no levels,
so seven of them read at a glance.

## Later slices

1. Built: [readiness.md](../reference/readiness.md) describes the check and the
   [`readiness`](../../examples/readiness/README.md) starter.
2. Built: [Setup files](../reference/readiness.md#setup-files) describes it.
3. Not built. Show the score in the web view, once `DESIGN.md` describes a panel for it.

## Open questions

1. **Levels?** Factory unlocks a level at 80 % of its criteria. Recommendation: not with seven
   criteria; revisit if the list grows past a dozen.
2. **Exit 1 on a gap?** It would let CI fail on a regression. Recommendation: add a flag such as
   `--strict` when someone asks, and keep exit 0 by default.
