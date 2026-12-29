# Improver evidence

This factory finds its own weakest step and reports it. It changes nothing: a person reads the
report and decides what to edit.

- `implement` is the work it measures: an agent implements an issue, a person approves, and
  `open-pr` opens the pull request.
- `[patterns] comments = true` turns a reviewer's corrective comment on that pull request into a
  `commented-wrong` label of the step that wrote the commented commit.
- At 03:30, the `evidence` workflow runs `priory improve evidence --workflow implement` in a code
  step. It names the step whose tasks were judged wrong most often over 30 days, with the runs that
  show it, what they share and how sure it is. With too few runs, it says so and names no step. The
  report is the task's own, so the desk shows it in the morning. It runs no model.

[verdicts.md](../../docs/daemon/verdicts.md) explains each part.

## What it needs

`claude` on `PATH`, `gh` logged in with push access to the repository, and `PRIORY_DB` set for the
intake and the daemon. The code step runs `priory`, so put Priory's binary on the daemon's `PATH`.
Replace `owner/app` in the trigger with any repository, and rename `runners/my-machine.toml` after
your machine's Tailscale hostname.

## Seeing the numbers yourself

- `priory draw implement --since 30d` labels each edge of `implement` with its tasks and the share
  judged wrong.
- `priory improve evidence --workflow implement --out evidence.json` prints the report and writes
  the evidence as JSON, without holding a step.
- `priory label TASK commented-wrong --clear` withdraws a task's comment verdicts.
