# A task's subjects join its requests under any key

Date: 2026-12-19. Status: accepted, amended by
[ADR 0008](0008-a-request-about-an-issue-another-workflow-holds-starts-nothing.md). Amends
[ADR 0003](0003-runners-own-tasks-through-claims-and-leases-on-the-shared-log.md).

## Context

A task's key names its work, and every dedupe compared keys: the claim, the router's join and the
keep-busy picker's skip. One issue can reach the factory under two keys. A person's
`priory request --key ENG-7` makes `cli:ENG-7`, and a pool pick of the same issue makes
`linear:ENG-7`. Both tasks ran, and a factory of two runners built some issues twice, with two pull
requests each. The overlap guard that ends a picked task whose issue has another pull request fired
only after runs had started.

The picker also took an issue again after its task ended, since an ended key keeps no outcome. In
one runner's state, 118 keys were picked twice. Almost every second pick came from the pool's own
`issue.left` trigger, whose request put the item back right after its leave took it out, not from
a new `issue.entered`.

## Decision

A task request carries `subjects`: the tracker items it is about, such as `linear:ENG-7`. The key
stays the task's identity: `cli:ENG-7` and `linear:ENG-7` remain valid keys, and `priory cancel
cli:ENG-7` still names its task. The subject is what joins them.

- The intake sets a GitHub or Linear trigger's subject from its key. `priory request` resolves
  `--key ENG-7`, `cli:ENG-7` and `--issue ENG-7` to `linear:ENG-7` when a Linear trigger may hold
  team `ENG`. The picker sets a pick's subject from its item.
- While a task about a subject is active, a second request about it in the same workflow joins
  that task. A request of another workflow, such as a ship after a triage, starts its own. In a
  factory of several runners, the claim carries the subjects. A fresh claim loses when an earlier
  claim of another key and the same workflow, whose task has not ended, holds one of them. Every
  runner reads one log order, so all agree. The runner with the first task joins the request, and
  the others record it as waiting. A request no runner joined is offered again once that claim
  ends, so none is lost.
- An `ended` hold says how the task ended (`done`, `failed`, `workflow`, `person`, `moved`) and who
  decided. Only a repeat that brings nothing new settles: a pool's refill after its issue left the
  view. When its last task in the same workflow ended done, or was dropped by its workflow, it ends
  `done` as it is created, with no run and a `settled:` reason. A trigger's own event and a CLI
  request always run, since an issue that enters a view again or is reopened is new work. The log
  already reads a CLI request with the key and text of an earlier one as that same request, and
  `priory request --again` sends it anew.
- A request or claim without `subjects`, from an older build, joins and settles nothing.

## Alternatives

- **One key per issue.** Rewriting `cli:ENG-7` to `linear:ENG-7` would join them, but it would
  change the key of every CLI task a person already names in `cancel`, `give` and holds, and a CLI
  request about an issue would subscribe to all its events.
- **Skip a done key in the picker only.** It saves the re-picks, but not a CLI request that
  duplicates a pick, or the reverse.

## Consequences

- A runner on an older build ignores subjects, so it can start a task a newer runner refused.
  Upgrade every runner of a factory together.
- A settled repeat still adds a `done` task row, with no run, so a person can see that a repeat
  came and why it did nothing.
- A drop counts as a person's when its reason says so: `cancelled from the desk`, `dropped by a
  person`, a drop because a person moved or closed the issue, or a removed review request. Any
  other drop counts as the workflow's, and settles a repeat.
