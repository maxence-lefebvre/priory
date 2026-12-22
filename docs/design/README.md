# Design notes

This page lists one design note per feature, with how much of it is on `main`. Each note's
Status line and its slices list say which parts are built. [Concepts](../concepts.md) defines
the terms, and the [PRD](../prd.md#milestones) holds the milestones.

- **Built**: every slice of the note is on `main`.
- **Partly built**: some slices are on `main`, and the note marks each slice Built or Not built.
- **Designed**: no slice is on `main` yet.
- **Removed**: the note's slices were built, then taken off `main`.

## Built

- [Agent terminals](agent-terminals.md)
- [Batches](batches.md)
- [The diocese](diocese.md)
- [Intake sources after V1](intakes-after-v1.md)
- [Journals](journals.md)
- [Metrics over OpenTelemetry](metrics.md)
- [The risk estimate](risk-estimate.md)
- [Scorers and benchmarks](scorers-and-benchmarks.md)
- [Shared skills, instructions and memories](shared-skills-and-memories.md)
- [The web view in React](web-react.md)

## Partly built

- [Abbots](abbots.md)
- [Credentials per agent](agent-credentials.md)
- [Skills per agent](agent-skills.md)
- [Approve by confidence](approve-by-confidence.md)
- [A circuit breaker on a repeated failure](circuit-breaker.md)
- [Patterns from an agent cockpit](cockpit-patterns.md)
- [claude.ai connectors](claude-ai-connectors.md)
- [Cloud runs](cloud-runs.md)
- [Consulting an investigator](consult.md)
- [A debate step](debate-step.md)
- [Decision models](deciders.md)
- [Dreaming](dreaming.md)
- [Failure patterns](failure-patterns.md)
- [Fair lanes](fair-lanes.md)
- [GitHub's interaction patterns in the web view](github-patterns.md)
- [Scripts before and after a task](intake-scripts.md)
- [Keep busy](keep-busy.md)
- [Identity and ownership](ownership.md)
- [Comments on a plan](plan-comments.md)
- [Pre-review against past rejections](pre-review.md)
- [A Priory plugin for a person's own sessions](priory-plugin.md)
- [Queue jams](queue-jams.md)
- [Repository readiness](repository-readiness.md)
- [Review limit](review-limit.md)
- [Evidence a reviewer can watch](reviewer-evidence.md)
- [Sandboxes](sandboxes.md)
- [Staged triggers](staged-triggers.md)
- [Intent and no-op cases on a trigger](trigger-intent.md)
- [A polish round for the web view](ui-polish.md)
- [Urgent wakes](urgent-wakes.md)
- [Usage caps](usage-caps.md)
- [Views from any machine](views-from-any-machine.md)
- [Zero-downtime restarts](zero-downtime-restarts.md)

## Designed

- [Costs across every runner](diocese-costs.md)
- [Credentials of a staged run](staged-credentials.md)
- [Desk alerts](desk-alerts.md)
- [Kept runs](kept-sessions.md)
- [Links on results, reports and asks](attachments.md)
- [Moving tasks to a runner with room](runner-moves.md)
- [One factory record, pulled by every machine](factory-sync.md)
- [Priory v2: what we would build again, and how](v2.md)
- [Self-improving workflows](self-improving-workflows.md)
- [System containers as runners and as run sandboxes](container-runners.md)
- [Task handoff between runners](task-handoff.md)
- [The web view on shadcn, with Slate](shadcn-web-view.md)

## Removed

- [Herdr from view files](herdr-from-view-files.md)
