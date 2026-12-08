# Load test

The load test measures the daemon and its reads on one state file under load. It seeds 500 tasks
(300 asleep with an open or answered ask, the rest done), 5,000 inbox events, 300 asks and 2,000
trace records, times each path below and fails when one passes its budget. It is ignored by
default, so run it on a release build:

```sh
LOAD_SCALE=10 cargo test -p priory --test load --release -- --ignored --nocapture
```

`LOAD_SCALE` multiplies every count and defaults to 1. The budgets do not scale: they are the limits
the daemon keeps at ten times the load.

## Measures and limits

Milliseconds on one laptop, the slowest of 3 runs for the CLI and 5 for the HTTP reads. Each CLI row
includes the process start. Numbers vary by about 2x between runs.

| Measure | Budget | 1x | 10x |
| ------- | ------ | -- | --- |
| `priory daemon --once`, nothing pending | 1,000 | 25 | 75 |
| `priory daemon --once`, routing 100 new issues (200 messages) | 3,000 | 380 | 500 |
| `priory desk --json` | 500 | 20 | 95 |
| `priory report attention` | 500 | 12 | 62 |
| `priory costs` | 500 | 17 | 100 |
| `GET /api/asks` | 500 | 21 | 180 |
| `GET /api/tasks` | 500 | 30 | 250 |
| `GET /api/events` wake after a commit | 250 | 98 | 90 |
| one write, including its revision triggers | 50 | 3 | 10 |

- `/api/asks` and `/api/tasks` grow in step with the rows they return, since each row carries
  several lookups. At 10,000 open and recent asks, expect about 650 ms; the 7-day window for closed
  rows keeps the count down.
- `/api/events` wakes within one poll, 100 ms, of a commit.
- The seed adds no deliveries or actions, so the test does not measure the per-ask lookups that
  read them.
- The desk and the attention report depend on indexes such as `asks_by_ref` and `trace_by_day`.
  Without them, these two reads grow faster than the data: the report took seconds at 10x.
