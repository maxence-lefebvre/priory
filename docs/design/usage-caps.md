# Usage caps

This page explains how a factory could cap its work by Claude plan usage in percent, and pace that
work to a target such as "we are at 12% now; work until 40% by tomorrow 08:00". It holds the model,
the source of the reading, what several factories on one account can enforce, and the slices.

Status: partly built. Later slices 1 to 3 are built: a fixed ceiling, read from the newest of the
snapshot file, Priory's own runs and a probe. [Usage caps](../daemon/spend.md#usage-caps) explains
them. A ceiling per weekday, `day_starts`, `stale`, `source` and `priory budget set`, a part of
slice 7 on one runner, are built too. Slices 4 to 6 and the rest of 7 are not built, so `by`,
`timezone`, `pace`, `burst` and `bands` are not keys yet.

A Claude subscription has no dollar bill per run. It has windows that fill up: a five-hour window
and a seven-day window. Several factories on one Claude account, the person's own interactive
sessions and the account's cloud sessions all fill the same windows. A dollar cap cannot see most
of that use, so a person who wants to keep half the week for themself has no lever today.

## What exists today

- **Spend caps in dollars.** `[caps]` in `factory.toml` and `caps` in a trigger file set `task`,
  `day` and `week` caps, for the factory, a trigger or a lane
  ([spend.md](../daemon/spend.md), [`[caps]`](../reference/factory.md#caps)). The daemon prices
  transcript tokens with `prices.toml`. Past a cap:
  - a `task` cap holds the task with one ask, `raise` or `stop`;
  - a factory or trigger `day` or `week` cap holds a running task between two turns with an ask;
  - any `day` or `week` cap makes a new run wait, with no ask
    ([New runs wait](../daemon/spend.md#new-runs-wait));
  - a lane's `day` or `week` cap only ever holds new runs.

  Each runner counts only its own state file, so a `day` or `week` cap applies to each runner apart.
- **Cloud runs count nothing.** A cloud session's transcript stays in the cloud, so its step has no
  tokens and spend caps cannot count it ([cloud.md](../daemon/cloud.md#cost)). `[cloud] max` and
  `[cloud] sessions` bound how many run instead.
- **What is never stopped.** A spend cap never ends a run at an `irreversible` step, with an open
  keyboard grant, with a client that can type, or in a shared session
  ([room.md](../daemon/room.md#what-is-never-stopped)).
- **The Herdr usage line.** `adapters/herdr/mods/priory-usage/main.js` shows spend against the caps
  and, when the file exists, Claude's seven-day percent from `~/.cache/over9k/usage/claude.json`
  ([the usage line](../reference/herdr-panels.md#the-usage-line)).

### Where the percent comes from today

These facts were checked against Claude Code 2.1.334 and a recent Codex release. None of the
formats below is a documented interface, so each parser must accept missing and unknown fields.

| Source | What it holds | How it was checked |
| ------ | ------------- | ------------------ |
| Claude Code's status line input | `rate_limits.five_hour` and `rate_limits.seven_day`, each with `used_percentage` and `resets_at` in Unix seconds, or `null` | A status line command received it |
| `~/.cache/over9k/usage/claude.json` | `{"at": 1796224222, "five_hour": null, "seven_day": {"used_percentage": 12, "resets_at": 1796706000}}`, or `{"at": ..., "api": "API"}` when billed by use | Read the file |
| `claude -p --output-format stream-json --verbose` | One line `{"type": "rate_limit_event", "rate_limit_info": {"rateLimitType": "seven_day", "resetsAt": ..., "status": "allowed", "unifiedWindows": {"seven_day": {"utilization": 0.12, ...}}}}` | Ran a one-line prompt and read the stream |
| The session transcript (`.jsonl`) | Nothing about limits | Searched the same session's transcript |
| A Codex session file | `rate_limits.primary` with `used_percent`, `window_minutes` (10080 for seven days) and `resets_at`, plus `secondary` and `plan_type` | Read a recent session file |

The snapshot file is written by Over9k's optional status line script, or by a person's own status
line command that copies it, with `jq`. Claude Code passes `rate_limits` to the status line command
alone, so only a session that draws a status line writes the file. The file names no account. It
holds the reading of whichever session on that machine drew its status line last.

Both readings agreed: 12% of the seven-day window. Both had no five-hour reading, so a `null`
window means "no reading", never 0%.

The Herdr mod reads a `resets_at` in the past as 0% used. A usage cap must not do that: after a
reset, the reading is unknown until a new one arrives.

Priory starts each Claude run in tmux with its own `--settings`, which today hold hooks only
(`settings()` in `crates/priory-runtime/src/runtime.rs`). The same settings can carry a
`statusLine` command, so each run can report its own reading to the daemon.

## The model

A usage cap names:

- a **window**: `five_hour` or `seven_day`;
- a **ceiling** in percent of that window, such as `40`;
- optionally a **deadline**, a local time of day such as `08:00`, by which the factory may reach the
  ceiling and no sooner.

"40% of seven_day by 08:00" reads: start no new run once the reading is at 40% or more, and spread
the runs so the reading reaches 40% near 08:00, not in the first hour.

The cap applies to the reading of the account, whoever used it. It is not a budget of points for
the factory: when the person's own sessions use 10 points, the factory gets 10 fewer.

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

A usage cap inherits the policy of a lane's `day` or `week` cap: it only ever holds new runs.

- A queued or ready task does not start a run. It waits with no ask, and `priory tasks` shows
  `waits: usage cap: seven_day at 41% of its ceiling of 40%`, or `of its pace line of 31%`.
- A running task carries on. The percent is the account's, not the task's, so an ask per task
  would put one ask per running task on the desk for one fact.
- A lead's, an investigator's and a consult's task waits as it does for a spend cap.
- **Raise** is a change of the ceiling in the factory's files, or a one-off target by command
  (slice 7). There is no per-task raise, since no task owns the percent.
- **Stop** is the usual `priory cancel` on a task. A cap stops nothing by itself.
- **Reset**: a new reading below the ceiling, after the window resets, lets runs start again.

Nothing the cap does ends a run, so everything in
[What is never stopped](../daemon/room.md#what-is-never-stopped) stays running. Priory cannot
stop the person's interactive sessions or cloud sessions at all.

## The source of truth

Each runner keeps the latest reading per account and window, with the time it was taken. A reading
comes from, best first:

1. **Its own runs.** Priory adds a `statusLine` command to each run's `--settings`. Claude Code
   calls it after each turn with `rate_limits`, and the command sends the reading to the daemon on
   the hook socket. The run's account is known.
2. **A probe.** When the reading is stale and a task waits to start, the daemon runs
   `claude -p --output-format stream-json --verbose` with a one-word prompt on the cheapest model,
   and reads its `rate_limit_event`. At most one probe per account every 10 minutes.
3. **The snapshot file.** `~/.cache/over9k/usage/claude.json` on that runner, used only when it is
   newer than the other two and the runner has one Claude account. It catches the person's own
   interactive use between Priory's runs.

A reading whose window's `resets_at` has passed is stale, whatever its age.

### Stale or missing

A reading is fresh for `max_age`, 10 minutes by default. Past it, or with no reading at all, the
daemon probes. When the probe fails too, the cap fails closed: new runs wait, with
`waits: usage cap: no seven_day reading since 14:02`, and the desk shows one line.

Recommendation: fail closed. A factory with a usage cap exists to protect the plan for the person;
an open fail spends the week the person meant to keep. The probe keeps the closed case rare.

An account billed by use, which the status line marks as `api`, has no plan windows. The cap does
not apply to it, and the desk says so once.

### Several Claude accounts

A reading is keyed by the account's `accountUuid`, which Claude Code stores with its login. A
runner whose agents use two configuration folders holds a reading for each, and a cap applies to
the account each run would use. The snapshot file names no account, so it counts only on a runner
with a single account.

### Codex

Codex has its own plan and writes its own reading in each session file: `rate_limits.primary`, with
`window_minutes`. A cap for it names the agent kind and the window, such as `codex.primary`, and
admits only Codex runs. The daemon already reads Codex session files for tokens
([spend.md](../daemon/spend.md#what-counts-as-spent)), so slice 6 adds the field to that reader.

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

## With dollar caps

Both apply. A task runs only while every cap that covers it allows it, and the first one reached
wins. Dollar caps keep the only per-task bound and the only bound on a run already running. Usage
caps add the account-wide bound that dollar caps lack, including the use of cloud sessions and of
the person's own sessions.

## Config and checks

```toml
# factory.toml
[caps.usage.seven_day]
ceiling = 40                  # percent of the window
by = "08:00"                  # optional deadline, the next occurrence, local time
timezone = "Europe/London"     # optional, the deadline's time zone
pace = "even"                 # "even" (default with `by`) or "none"
burst = 5                     # points above the pace line a start may go
max_age = "10m"               # how old a reading may be
bands = { later = 30 }        # optional ceilings per band
when = { days = ["mon", "tue", "wed", "thu", "fri"], hours = "08:00-18:00" }   # optional
```

`when` takes the window of a lane's `max_running` ([lanes.md](../reference/lanes.md)). Outside it,
the cap holds nothing.

`priory check` refuses:

- a window other than `five_hour` or `seven_day`;
- a `ceiling` or band ceiling outside 1 to 100, or a `burst` below 0;
- a `by` that is not `HH:MM`, a `timezone` not in the IANA database, or a `pace` other than `even`
  or `none`;
- a band name not in `bands`, or a `max_age` below `1m`.

It warns for a band ceiling above the window's ceiling, which never applies, and for a factory with
no Claude Code agent. The `prices.toml` rule of `[caps]` applies only to its dollar keys.

### What a person sees

- `priory tasks` shows the wait reason on each waiting task.
- `priory desk` prints one line per usage cap that holds new runs:
  `usage cap: seven_day at 41% of its ceiling of 40%; new runs wait for the reset on Tue 06:00`.
  `--json` carries it in `caps`, and the web view and Herdr Desk show it as a banner, as spend caps
  are.
- `priory costs`, `--json` and `GET /api/costs` add a `usage` row per cap: window, reading, its
  age, ceiling, pace line and the reset time.
- The Herdr usage line reads the daemon's reading from the costs endpoint instead of the snapshot
  file, so it shows the reading the cap uses.

## Open questions

1. **Hold running tasks too?** A hard ceiling could hold running tasks between turns, as a factory
   `day` cap does. Recommendation: no, until a slice shows one run's overshoot matters. A person
   can set a lower ceiling.
2. **Ceiling or budget after a reset?** Recommendation: ceiling, since the plan limits the reading,
   not the points a factory used.
3. **Probe cost.** A probe uses a sliver of the plan. Recommendation: probe on the cheapest model,
   at most every 10 minutes, and only while a task waits on the cap.
4. **Five-hour window.** Both sources gave no five-hour reading here. Recommendation: support it
   from slice 1 with the same code, and treat `null` as no reading.
5. **A one-off target.** "40% by tomorrow 08:00" is a decision of the day, not of the files.
   Recommendation: a command that records the target on the log, in slice 7, so every runner of
   the factory reads it.

## Later slices

Each slice ships alone and is useful alone. Rolling one back is a revert of its pull request.
Removing the cap's keys from `factory.toml` turns off slices 1 to 6, which hold no state outside the
files. Slice 7 records a target on the log, which outlives the keys until its deadline, so it is
turned off by clearing the target with slice 7's command, or by a revert of slice 7.

1. **A fixed ceiling from the snapshot.** Built. See
   [Usage caps](../daemon/spend.md#usage-caps). Read `~/.cache/over9k/usage/claude.json`, accept
   `[caps.usage.<window>] ceiling` and `max_age`, make new runs wait past the ceiling or on a stale
   reading, and show the wait reason and the desk line. It also takes `when`, so a ceiling can
   hold on weekdays only. Tests: CLI tests with a snapshot file in a
   temporary home (below, at, above, stale, reset passed, `api`, malformed), a `proptest` over the
   file's parser, and the `priory check` rules.
2. **Readings from Priory's runs.** Built. See
   [Where the reading comes from](../daemon/spend.md#where-the-reading-comes-from). Add the
   `statusLine` command to each run's settings and the hook socket message, keyed by account. The
   daemon keeps each account's reading as a file in Priory home, not in the state database, so a
   status line call per turn needs no migration and wakes no view. Tests: a fake Claude that calls
   the status line with `rate_limits`, and a reading per account.
3. **The probe.** Built. See [The probe](../daemon/spend.md#the-probe). Run `claude -p` when the
   reading is stale and a task waits. Tests: a fake `claude` on `PATH` that prints a
   `rate_limit_event`, one that fails, and the 10-minute limit.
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
