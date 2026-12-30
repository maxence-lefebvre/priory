# How to measure the path from a pull request to main

This guide shows how to record, for a week of a repository's history, how long CI takes to give a
verdict, how much runner time it uses, and how often a run passes only on a rerun. Run it before
and after a change to CI, and keep each output beside the command that made it.

## Before you start

- Node.js 20 or later, and `gh` logged in with read access to the repository.
- Optional: a clone of the repository, to count reverts on its default branch.
- The script reads GitHub's REST API and changes nothing. A week of 1,500 CI runs makes about
  1,600 calls, one for each run's jobs, out of the 5,000 an hour that GitHub allows a person's token.

## 1. Run it

From the repository root:

```sh
node scripts/ci-stats/baseline.mjs --repo OWNER/NAME --end 2026-12-29 --days 7 \
  --git . --cache ci-cache --json baseline.json > baseline.txt
```

`--end` is the first UTC day left out, today by default, so the default window is the last 7 full
days. `--workflow` names the workflow file, `ci.yml` by default. `--branch` names the default
branch, `main` by default, which `--git` reads as `origin/BRANCH`: fetch it first.

`--cache` keeps each response whose runs and jobs all ended more than a day before, under the
repository's name. A second run over the same days reads them from the folder, so it calls GitHub
only for the pull request list and for runs that a rerun may still change. The script retries a
call that GitHub answers with a 5xx error up to 3 times.

## 2. Read the table

- **wall min, first attempt**: from the run's creation to the last job of its first attempt, for
  first attempts that ended in success or failure. A run that was rerun keeps the time of its
  first verdict. The rows split pull request runs from pushes.
- **queue min**: from the run's creation to its first job's start. **slowest job wait** is the
  longest that one job of the first attempt waited for a runner, which shows a cap on concurrent
  jobs that the first number hides.
- **job-minutes per run**: the runner time of every job of every attempt, skipped jobs left out.
  **test shards' share** counts the jobs named `test (N)`.
- **runs with run_attempt over 1**: the share of all runs created in the window that were rerun.
  **runs green only after a rerun** counts only the runs whose first attempt failed and whose last
  attempt passed. The Flakes workflow, `.github/workflows/flakes.yml`, names the tests behind
  them: each has an open issue labelled `flaky-test`.
- **pull request runs per merge**: for each pull request merged in the window, the runs on its
  head branch while it was open. Runs from up to 14 days before the window count.
- **open to merge**: from a pull request's creation to its merge.
- **reverts**: commits on the default branch's first-parent history whose subject starts with
  `Revert`, with the commit each one names and how long that commit stayed.

## 3. Compare two weeks

Run the script with two values of `--end` and compare the JSON files. A workflow change inside a
window mixes two versions of CI: read the workflow file's history with
`git log --first-parent -- .github/workflows/ci.yml` and pick windows on one side of it.

## Limits

- Wall time starts at the run's creation, so it includes the time GitHub took to start the first
  job.
- A pull request whose branch was renamed, or whose branch name was used by an earlier pull
  request, can count runs that were not its own.
- GitHub keeps run data for 90 days by default, so the script cannot measure older weeks.
