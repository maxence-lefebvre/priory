# How to compare a report with last week's

This guide shows how to write a report each weekday and have its agent compare today's numbers with
those of the same weekday last week. The agent reads last week's report from the command line,
with no browser. It assumes a factory with a runner, and an agent harness whose runs can call
`priory`.

## Before you start

- [reports.md](daemon/reports.md) for what a report holds and what its series is.
- [schedule.md](intake/schedule.md) for the schedule trigger's keys.

## 1. Fire a schedule each weekday

Add `triggers/weekday-report.toml`. Leave out `key`, so that each firing starts its own task, and
each task writes its own report:

```toml
source = "schedule"
repo = "owner/repo"
at = "07:00"
days = ["mon", "tue", "wed", "thu", "fri"]
late = "3h"
workflow = "weekday-report"
```

Every report of this trigger's tasks has the series `trigger/weekday-report`.

## 2. Write a step that reads last week's report first

Add `workflows/weekday-report.toml`, with one model step:

```toml
start = "write"

[[steps]]
id = "write"
decides = "model"
agent = "reporter"
prompt = """
Count today's open pull requests and failed CI runs.
Then run: priory report show --series trigger/weekday-report --date "$(date -d '7 days ago' +%F)" --json
If it exits 1, its message names the nearest dates; read the nearest one before instead.
Compare each number with the same number in that report, and write today's report with the
report tool. Put each number and its change in its own row.
"""
effect = "read"
timeout = "15m"
next = { written = "done", failed = "stop" }
```

`date -d '7 days ago' +%F` is GNU date. On macOS, use `date -v-7d +%F`.

## 3. Check the series after the first firing

Wait for the next firing: a request by hand, with `priory request`, starts a task of another
series. Once the firing's task ends, check that its report joined the series:

```sh
priory report show --series trigger/weekday-report
```

The first line names the task, the revision and the date. On the first week, the agent finds no
report from 7 days before. The command then fails with `series trigger/weekday-report has no
report`, and the agent writes today's report with no comparison.

## 4. See the weekdays that wrote no report

A weekday with no report can explain a comparison that skips a week:

```sh
priory report list --series trigger/weekday-report
```

Each report has a line, and each run that wrote none has a line such as `missing 2026-11-19 task
42: failed: exit 2`, or `missing 2026-11-20: late` for a firing past its `late`. Saturdays and
Sundays never show, since the trigger does not fire on them. `--json` puts the same runs under
`missing`, and [reports.md](daemon/reports.md#runs-that-wrote-no-report) says where each comes
from and what the list does not cover.
