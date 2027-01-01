# Design notes

This page lists one design note per feature that is not fully on `main`. Each note's Status line
and its slices list say which parts are built. A built part is a one-line pointer to the page that
now describes it, and the note keeps what the unbuilt slices need. Once every slice of a note is
built, its explanation moves into the pages under [docs/daemon](../daemon/README.md),
[docs/intake](../intake/README.md) or [docs/reference](../reference/README.md), and the note is
deleted. [Concepts](../concepts.md) defines the terms, and the [PRD](../prd.md#milestones) holds the
milestones.

- **Partly built**: some slices are on `main`, and the note marks each slice Built or Not built.
- **Designed**: no slice is on `main` yet.

## Partly built

- [Abbots](abbots.md)
- [Credentials per agent](agent-credentials.md)
- [Skills per agent](agent-skills.md)
- [Approve by confidence](approve-by-confidence.md)
- [claude.ai connectors](claude-ai-connectors.md)
- [Cloud runs](cloud-runs.md)
- [Patterns from an agent cockpit](cockpit-patterns.md)
- [Consulting an investigator](consult.md)
- [A debate step](debate-step.md)
- [Decision models](deciders.md)
- [Desk alerts](desk-alerts.md)
- [Costs across every runner](diocese-costs.md)
- [The diocese](diocese.md)
- [Dreaming](dreaming.md)
- [Failure patterns](failure-patterns.md)
- [GitHub's interaction patterns in the web view](github-patterns.md)
- [Scripts before and after a task](intake-scripts.md)
- [Intake sources after V1](intakes-after-v1.md)
- [Keep busy](keep-busy.md)
- [Kept runs](kept-sessions.md)
- [MCP events and MCP tasks for a person's own session](mcp-events-and-tasks.md)
- [Identity and ownership](ownership.md)
- [Comments on a plan](plan-comments.md)
- [Pre-review against past rejections](pre-review.md)
- [A Priory plugin for a person's own sessions](priory-plugin.md)
- [Queue jams](queue-jams.md)
- [The review page](review-page.md)
- [Repository readiness](repository-readiness.md)
- [Review limit](review-limit.md)
- [Evidence a reviewer can watch](reviewer-evidence.md)
- [Moving tasks to a runner with room](runner-moves.md)
- [Sandboxes](sandboxes.md)
- [A simulator of the whole daemon](simulator.md)
- [The web view on shadcn, with Slate](shadcn-web-view.md)
- [Credentials of a staged run](staged-credentials.md)
- [Staged triggers](staged-triggers.md)
- [Intent and no-op cases on a trigger](trigger-intent.md)
- [A polish round for the web view](ui-polish.md)
- [Urgent wakes](urgent-wakes.md)
- [Usage caps](usage-caps.md)
- [Views from any machine](views-from-any-machine.md)
- [The web view arranged by whose turn it is](whose-turn.md)
- [Zero-downtime restarts](zero-downtime-restarts.md)

## Designed

- [System containers as runners and as run sandboxes](container-runners.md)
- [One factory record, pulled by every machine](factory-sync.md)
- [Priory v2: what we would build again, and how](v2.md)
- [The review page on a teammate's pull request](review-any-pull-request.md)
- [The floor: the web view after the prototype](the-floor.md)
- [Self-improving workflows](self-improving-workflows.md)
- [A session that follows a thread, a pull request or an issue](session-follow.md)
- [More than one Claude account on a runner](multiple-accounts.md)
- [Following a long migration from the Runbooks page](migration-progress.md)
- [Speed: where a person or an agent waits](speed.md)
- [Task handoff between runners](task-handoff.md)
