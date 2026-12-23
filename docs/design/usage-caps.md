# Usage caps

This page explains how a factory could pace its work to a Claude plan usage target, such as "we are
at 12% now; work until 40% by tomorrow 08:00", and what several factories on one account can
enforce. It keeps the slices that are not built.

Status: partly built. Later slices 1 to 3 are built: a fixed ceiling, read from the newest of the
snapshot file, Priory's own runs and a probe. A ceiling per weekday, `day_starts`, `stale`,
`source` and `priory budget set`, a part of slice 7 on one runner, are built too. Slices 4 to 6 and
the rest of 7 are not built, so `by`, `timezone`, `pace`, `burst` and `bands` are not keys yet.

## The model

Built for a ceiling without a deadline: [Usage caps](../daemon/spend.md#usage-caps) explains the
windows, the ceiling and [when new runs wait](../daemon/spend.md#when-new-runs-wait).

The slices below add an optional **deadline**, a local time of day such as `08:00`, by which the
factory may reach the ceiling and no sooner. "40% of seven_day by 08:00" reads: start no new run
once the reading is at 40% or more, and spread the runs so the reading reaches 40% near 08:00, not
in the first hour. The cap applies to the reading of the account, whoever used it. It is not a
budget of points for the factory: when the person's own sessions use 10 points, the factory gets
10 fewer.

### The deadline

- **Time zone.** A deadline is in the runner's local time zone, as a `day` cap and a lane's `when`
  are, unless the cap names a `timezone`. Runners in different zones should name one.
- **Which 08:00.** The next occurrence after the cap took effect. A deadline in `factory.toml`
  recurs: once one passes, the next one counts.
- **Already past the ceiling.** When the first reading is at or above the ceiling, no new run
  starts. The desk says so. It is not an error.
- **After the deadline.** Pacing ends and the plain ceiling holds until the next deadline's line
  starts. A one-off target set by a command (slice 7) ends at its deadline, or earlier when the same
  command clears it, and the factory goes back to the ceiling of its files, or no usage cap.
- **A reset before the deadline.** The window's `resets_at` can fall before the deadline. At that
  moment the reading is unknown. The daemon starts no run on the old reading and waits for a new
  one (see [Stale or missing](#stale-or-missing)). The ceiling then applies to the new window: 40%
  of the new week. The pacing line starts again from the first new reading.

### Pacing

Without a deadline, the cap is admission control on the ceiling alone: a run starts while the
reading is below the ceiling.

With a deadline, the daemon draws a line from the first reading `u0` at time `t0` to the ceiling
`C` at the deadline `D`:

```
allowed(t) = u0 + (C - u0) * (t - t0) / (D - t0)
```

A new run starts while the reading is below `allowed(t) + burst`. `burst`, in points, lets the
factory start work at once instead of waiting for the line to rise. It defaults to 5 points. With
`pace = "none"` the line is not drawn, and the factory may reach the ceiling as soon as it can.

At 12% now, a ceiling of 40% and a deadline 16 hours away, the line rises by 1.75 points an hour. A
reading of 21% after two hours is above the line's 15.5% plus a burst of 5%, 20.5%, so new runs wait
for the line to catch up.

### Past the cap

Built: [when new runs wait](../daemon/spend.md#when-new-runs-wait) describes the hold. With a
deadline, a waiting task's reason names the line instead of the ceiling, such as `waits: usage
cap: seven_day at 32% of its pace line of 31%`. Raise is a change of the ceiling in the factory's
files, or a one-off target by command (slice 7). There is no per-task raise, since no task owns the
percent.

## The source of truth

Built: [Where the reading comes from](../daemon/spend.md#where-the-reading-comes-from) and [The
probe](../daemon/spend.md#the-probe) describe it.

### Stale or missing

Built: [when new runs wait](../daemon/spend.md#when-new-runs-wait) describes the fail-closed
default and `stale = "start"`.

### Codex

Codex has its own plan and writes its own reading in each session file: `rate_limits.primary`, with
`window_minutes`. A cap for it names the agent kind and the window, such as `codex.primary`, and
admits only Codex runs. The daemon already reads Codex session files for tokens
([spend.md](../daemon/spend.md#what-counts-as-spent)), so slice 6 adds the field to that reader. A recent Codex session file holds `rate_limits.primary` with
`used_percent`, `window_minutes` (10080 for seven days) and `resets_at`, plus `secondary` and
`plan_type`. The format is not a documented interface, so the parser must accept missing and
unknown fields.

## Several factories and runners

Every factory and runner on one account reads the same percent, so the cap compounds by itself: the
factory sees the person's use and every other factory's use in the number.

The cap is admission control for runs Priory starts. It cannot stop use it did not start. The
reading can pass the ceiling by:

| Cause | Bound |
| ----- | ----- |
| A run already running when the reading crosses the ceiling | That run's remaining turns. A run is never cut short |
| Several runs started on one reading before it moves | One run per runner per reading, with spacing (below) |
| Several runners or factories starting on the same reading | One run per runner, summed over every runner on the account |
| A cloud run | Its whole session. `[cloud] max` and `sessions` bound how many |
| The person's interactive sessions | No bound. The cap only sees them in the next reading |

**Spacing.** After a runner starts a run under a usage cap, it starts no other run under that cap
until it has a reading taken after that start. This needs no shared state. It bounds the
admissions between two readings to one per runner of each factory. It does not bound what those
runs use: a run started at 39% keeps running after a later reading of 39.5% admits the next one,
and both may use much more. Factories on one machine do not coordinate, so each admits its own.

**Shared reservations** would give a tighter bound: each start publishes the points it expects to
use, and others count them before the reading moves. The runners of one factory share a log, so
they could publish reservations as they publish claims ([runners.md](../daemon/runners.md)).
Factories on one account share no log, so reservations across them would need a new shared service.
The points a run uses are also unknown before it runs. Recommendation: no reservations. Spacing
bounds the admissions, not the overshoot: the overshoot is what every running run still uses,
which no ceiling can promise to absorb. A lower ceiling leaves more room for it.

### Splitting the headroom

| Option | How | Cost |
| ------ | --- | ---- |
| First come | Every factory has the same ceiling | Nothing to configure. A busy factory can take all of it |
| A share per factory | Each factory may use a fraction of the headroom | Needs to know which factory used which point. A percent reading cannot say, and tokens per point vary by model |
| A priority order | Each factory, or each band, has its own ceiling. A lower ceiling stops first | One number per factory or band. No shared state |

Recommendation: a priority order by ceilings. Factory A stops at 40%, factory B at 30%, so the last
10 points go to A. Inside a factory, a band may carry its own ceiling: `later` stops at 30% while
`now` and `blocker` go on to 40%. The config lives in each factory's `factory.toml`. No file holds
the order across factories, so the person keeps the numbers consistent; `priory check` cannot see
another factory.

## Config and checks

Built for `ceiling`, `day_starts`, `max_age`, `stale`, `source` and `when`:
[`[caps.usage.<window>]`](../reference/factory.md#capsusagewindow) lists them. The slices below
add these keys:

```toml
# factory.toml
[caps.usage.seven_day]
ceiling = 40                  # percent of the window
by = "08:00"                  # optional deadline, the next occurrence, local time
timezone = "Europe/London"     # optional, the deadline's time zone
pace = "even"                 # "even" (default with `by`) or "none"
burst = 5                     # points above the pace line a start may go
bands = { later = 30 }        # optional ceilings per band
```

`priory check` should refuse a band ceiling outside 1 to 100, a `burst` below 0, a `by` that is not
`HH:MM`, a `timezone` not in the IANA database, a `pace` other than `even` or `none`, and a band
name not in `bands`. It should warn for a band ceiling above the window's ceiling, which never
applies. `priory costs` and `GET /api/costs` should add the pace line to each cap's row.

## Open questions

1. **A one-off target.** "40% by tomorrow 08:00" is a decision of the day, not of the files.
   Recommendation: a command that records the target on the log, in slice 7, so every runner of
   the factory reads it.

## Later slices

Each slice ships alone and is useful alone. Rolling one back is a revert of its pull request.
Removing the cap's keys from `factory.toml` turns off slices 4 to 6, which hold no state outside the
files. Slice 7 records a target on the log, which outlives the keys until its deadline, so it is
turned off by clearing the target with slice 7's command, or by a revert of slice 7.

1. Built: a fixed ceiling from the snapshot. [Usage caps](../daemon/spend.md#usage-caps) describes
   it.
2. Built: readings from Priory's runs. [Where the reading comes
   from](../daemon/spend.md#where-the-reading-comes-from) describes them.
3. Built: the probe. [The probe](../daemon/spend.md#the-probe) describes it.
4. **Deadline and pace.** Not built. `by`, `timezone`, `pace` and `burst`, with the line and the
   reset rules. Tests: the line against a substituted clock, across a reset, past the deadline, and
   already past the ceiling.
5. **Band ceilings and spacing.** Not built. Tests: a `later` task waits while a `now` task starts,
   and a runner starts one run per reading.
6. **Codex.** Not built. Read `rate_limits` from Codex session files and accept `codex.primary`.
   Tests: a Codex session file fixture.
7. **A one-off target.** Partly built: `priory budget set` sets today's ceiling until the next
   budget day, in a file of one runner's Priory home, with no deadline and no pace. Not built: a
   command that records a ceiling and a deadline on the log, its
   desk line. The same command clears a target: it records the target's end on the log. Tests: CLI
   tests for setting, replacing, clearing and expiry, and a cleared target that no runner reads
   after its next tick.
