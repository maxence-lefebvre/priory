# A request about an issue another workflow holds starts nothing

Date: 2026-12-21. Status: accepted. Amends
[ADR 0007](0007-a-tasks-subjects-join-its-requests-under-any-key.md).

## Context

ADR 0007 joins a request to the active task of its workflow about the same subject, and says "a
request of another workflow, such as a ship after a triage, starts its own". A person ran
`priory request --workflow implement --key ENG-7 --issue ENG-7` while a `groom` task on
`linear:ENG-7`, on another runner, was about to build the same issue. Both tasks built it, and
both opened a pull request.

Every runner already folds the shared log into its state file: each claim's key, runner, hold,
subjects and workflow, and each held task's state and step. So a runner, and the CLI on its
machine, can see every runner's active task about a subject.

## Decision

A request about a subject that an active task of another workflow holds, on any runner, starts
nothing by default.

- `priory request` and `priory add` read the state file before they publish, when it is there
  and current. They decide as the daemon does, in one priory-core function: an active task or
  claim of the request's own workflow joins it first. Otherwise, when an active task of another
  workflow, under another key, holds one of the request's subjects, they publish nothing and exit
  non-zero. They check the request before the `pre` script runs. The line names the holding task, its key, workflow, step and
  runner, and names `--alongside`.
- `--alongside` sets `alongside: true` on the task request, which then starts its task as before.
  `--again` stays the flag that resends a request with an earlier one's key and text.
- The daemon applies the same rule to every task request without `alongside`: a trigger's
  request, a keep-busy pick, and a CLI request that raced the state file. It records the request
  as `skipped` with the reason `skipped: linear:ENG-7 is held by cli:ENG-7 in workflow groom`,
  and claims nothing. In a factory of several runners, every runner, the holder's own too, reads
  the holding task from its claim's hold, which changes only as the log is read, so all record
  the same outcome. A factory with no runners configured reads its tasks, which have no claims.
  When the rule first applies there as a task is created, the task ends `dropped` with that reason and
  no run, as a settled repeat ends `done`.
- A skipped trigger's request posts a report line to the desk that names the request, the subject
  and the holding task, so its work is never lost unseen.
- A skipped request is offered again once its holder ends `failed` or `dropped`, as a request
  that waits for a claim is: the holder did not do the work. A holder that ends `done` keeps the
  request skipped, since running it would build the issue a second time. A person who wants both
  tasks requests the second one with `--alongside`.
- A request of the same workflow keeps joining the active task, as ADR 0007 says.

## Alternatives

- **Refuse on the CLI only.** It fixes the person's case but leaves triggers and picks able to
  start the second build.
- **Make a trigger's request wait for the holder to end, whatever its outcome.** ADR 0007 already
  reoffers a request that waits for a claim of its own workflow. Reused as is, it would start the
  second build after a holder that ended `done`, which is the duplicate this decision removes.
  This decision reoffers only after `failed` or `dropped`.
- **Drop a skipped request for good.** A trigger that fires while another workflow's task holds
  the issue would then lose its work with no signal, even when that task fails.

## Consequences

- A chain where one workflow's step fires another workflow's trigger on the same issue, while the
  first task is still active, no longer starts the second task. Such a factory has the first task
  end before the event fires, or a person requests the second task with `--alongside`.
- The CLI reads its machine's state file. When no daemon runs there, the file can be stale: the
  CLI may then publish a request that the daemon skips, and exit 0.
- A runner on an older build ignores `alongside` and the rule. Upgrade every runner of a factory
  together.
