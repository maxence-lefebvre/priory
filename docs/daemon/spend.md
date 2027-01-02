# Spend caps

A spend cap is the most a task, a trigger's tasks, a lane's tasks or the whole factory may spend,
in dollars, per task, per local day or per week from Monday. An unattended factory cannot notice by
itself that a task went round in circles all night, so the daemon checks the caps and stops
spending before a person looks.

`factory.toml` holds the factory's caps in [`[caps]`](../reference/factory.md#caps), and each
lane's in `[caps.lanes."<lane>"]`. A trigger file holds its own as
[`caps`](../reference/triggers.md). A cap counts toward every task it covers: the factory's toward
all, a trigger's toward the tasks it started, and a lane's toward the tasks in the lane now.

## What counts as spent

The daemon prices tokens with `prices.toml`, as [`priory costs`](trace.md#costs) does: the records
of ended model steps, debate turns, handler calls, summarizer calls and subagent calls, and the
tokens of the step each active task is at now. A step's tokens hold its subagents' turns too,
which Claude Code writes in files of their own, and its compactions. Its recaps and web reads stay
uncounted, since Claude Code writes no usage for them ([trace.md](trace.md#tokens)). A task's spend is all its records, across every generation. A day or
week's spend is the records the window holds, plus the current steps of the active tasks the cap
covers. An abbot's `day` and `burn` windows count a current step's tokens by when the daemon read
them from its transcript, so a step that spent before the window and sleeps adds nothing to it.

A model with no price counts nothing toward a cap, so its spend goes unseen. `priory check` refuses
a dollar cap with no `prices.toml`, and warns for the agent of a model step whose `model` has no
price, unless that model is a Claude Code alias such as `sonnet`, since Claude's transcript names
the full model. Codex names the model it was given, so a Codex agent's `model` must be in
`prices.toml` exactly as the agent names it ([trace.md](trace.md#tokens)).

## Past a cap

The daemon checks the caps every second. A cap is reached once the spend equals it or goes past
it. What happens depends on the cap:

| Cap | When the daemon checks | What happens |
| --- | ---------------------- | ------------ |
| Any `task` cap | A running task between two turns, and a queued or ready task at a model step | The task is held with one ask |
| A factory or trigger `day` or `week` cap | A running task between two turns | The task is held with one ask |
| Any `day` or `week` cap | A queued or ready task about to start a run | The run waits, with no ask |

### Held with one ask

The daemon never ends a run that an [urgent wake](room.md#what-is-never-stopped) would not stop
either, such as a run at an `irreversible` step or one a person can type into. Such a run carries
on past the cap, and the daemon holds its task at the first moment between two turns outside them,
such as the next step.

When the task has a run, the daemon reads its transcript once more, ends the run as `capped` and
kills its tmux session. It then holds the task and puts one ask on the desk, with the options
`raise` and `stop`:

```
Task 7 spent $203.00 of trigger agent-label's day cap of $150.00. Raise the cap for this task by $150.00, or stop the task?
```

- `raise` lets this task spend one more cap from what it had spent, here up to $353.00 under
  this cap, for the rest of its life. Other tasks keep the cap of the factory's files, which change
  by pull request. A task whose run was
  ended goes back to `ready`, and its next run resumes the session with `A person raised the spend
  cap this task reached. Check the worktree, then continue.` first. A task held before it started
  goes back to the state it was held from.
- `stop` drops the task, with the reason `stopped by a person at a spend cap`.

When the day or week of the cap ends with no answer, the daemon lets the task go by itself, with
no raise, and answers its ask with `the cap's day ended` or `the cap's week ended`. A task whose run
was ended resumes its session with `The day of the spend cap this task reached ended. Check the
worktree, then continue.` first, or `week`. It then waits like any new run.

### New runs wait

A queued or ready task that a reached `day` or `week` cap covers does not start. It waits, with no
ask, and `priory tasks` shows why: `waits: spend cap: lane core/intake spent $12.40 of its day cap
of $10.00`. It starts once the next day or week begins, or once the cap is raised in the factory's
files. A running task carries on. A lane's `day` and `week` caps only ever hold new runs.

While the cap holds, the desk folds the `queue` rows of the tasks that wait on it under the cap's
line: it matches each task's stored reason against the cap and lists no row for it. A task that
waits on anything else keeps its row. `priory desk` adds their count to the line, such as
``spend cap reached: lane core/intake spent $12.40 of its day cap of $10.00; its new runs wait for
the next day; 2 queued tasks wait for it; see them with `priory queue` ``. `priory desk --json`
and `/api/desk` carry them in `spend_caps`. Once the cap clears, each task still queued shows as
its own row again, marked `returned` for a day (see
[desk.md](desk.md#returned-from-a-fold)).

A lead's or an investigator's task waits too, though the pause, the review limit and `max_running`
let it pass. It would spend past the cap, and the task it answers could not use the answer yet. A
consult whose deadline passes in the wait wakes its task with no report. See
[runs.md](runs.md#work-already-running).

### An abbot's caps

An abbot's `[caps]` count its wakes and its workers together, by the label `abbot=<id>`, from the
same priced records. Its `day` makes their new runs wait, and its `burn` trips a breaker with one
ask. Either can be a percent of the seven-day window, priced at the factory's own dollars per
point. [abbots.md](../reference/abbots.md#caps) lists the keys and what each does past its cap.

## Usage caps

A Claude subscription has no dollar bill per run. It has windows that fill up, a five-hour one and
a seven-day one, which every session on the account fills: the factory's, other factories' and the
person's own. A usage cap ([`[caps.usage.<window>]`](../reference/factory.md#capsusagewindow)) is
a ceiling on one window's reading, in percent. [The design note](../design/usage-caps.md) lists the
slices still to come.

### Where the reading comes from

Each time it checks, the daemon takes, for each window, the newest reading of three sources:

- **Its own runs.** Each Claude run's `--settings` names `priory hook StatusLine` as its status
  line command ([runs.md](runs.md)). Claude Code calls it after each turn with `rate_limits` in its
  input, and the command sends the `five_hour` and `seven_day` windows to the daemon on the socket,
  with the run's `PRIORY_SESSION` and `CLAUDE_CONFIG_DIR`. It prints nothing, so the run's status
  line stays empty. Input with no `rate_limits`, as for an account billed by use, sends nothing,
  and so does a command with no `PRIORY_SESSION`. The daemon refuses a reading whose session names
  no live run, or whose config folder is not the main account's. A run's
  id is no secret, so this check does not stop a process that knows one.
- **The probe.** See [The probe](#the-probe).
- **The snapshot file.** `~/.cache/over9k/usage/claude.json` in the daemon's own `HOME`:
  `{"at": 1796224222, "five_hour": null, "seven_day": {"used_percentage": 12, "resets_at":
  1796706000}}`. A Claude Code status line command of the person's own sessions writes it, such
  as Over9k's status line script, or a command that copies `rate_limits` from its input. It holds
  the reading of whichever session drew its status line last, so it catches the person's own use
  between Priory's runs. It may name the config folder of the session that wrote it in
  `config_dir`, such as `"config_dir": "/home/person/.claude"`, where an empty string stands for
  `~/.claude`. A file that names another folder than the main account's never counts.

The daemon keeps the latest reading of its runs and of the probe in `usage/<account>.json` in
[Priory home](home.md), in the snapshot file's format. It drops a reading older than the one it
keeps, refuses one dated more than 2 minutes past its clock, which would hide every later
reading until the clock caught up, and refuses a window whose `resets_at` has passed. When it picks
the newest source, it skips a snapshot file dated more than 2 minutes past its clock, and a window
of either source whose `resets_at` has passed, in the same way. So last week's idle session never
counts once the week resets, whether or not a reading of the new week is kept. [When readings
disagree](#when-readings-disagree) says which reading of one window counts. The daemon names the account, never the
run, so the status line command never reads Claude's config. `<account>` is
`oauthAccount.accountUuid` of `$CLAUDE_CONFIG_DIR/.claude.json`, else of `~/.claude.json`, or
`default` when it names none. A run uses the daemon's account, so the daemon reads only that
account's file: after a login to another account, the old account's readings no longer count. The
snapshot file names no account, so it counts for whichever account is logged in.

### Several accounts

A runner file can name other Claude accounts under
[`accounts`](../reference/runners.md#accounts), each with its own config folder. The daemon keeps
readings for each one, so the person sees every account's windows in one place. With the default
[`[accounts] pick = "main"`](../reference/factory.md#accounts), every run uses the main account,
the daemon's own, and no reading of another account holds or releases a run.

- Each account's readings are kept in `usage/<account>.json`, under its own
  `oauthAccount.accountUuid`. A folder whose `.claude.json` names no account has no readings.
- Only the probe reads another account. It runs with that account's `CLAUDE_CONFIG_DIR`, and the
  [probe's](#the-probe) rules and limits count for each account on its own: a cap that holds for
  want of a fresh reading, with work waiting, asks for a probe of that account too. With
  `pick = "room"`, so does a capped window with no fresh reading, whatever `stale` says. With
  `pick = "main"`, no run waits on another account's reading, so the daemon probes one at most
  once every 30 minutes. The
  snapshot file and a cap's `source` hold the person's own sessions, so they count for `main`
  alone.
- A linked `settings.json` runs the person's status line command in another account's sessions
  too, so it may write the snapshot file with that account's numbers. While another account's
  folder names a `statusLine`, the snapshot file counts for `main` only when its `config_dir`
  names the main account's folder. Otherwise the cap reads no snapshot, says why, and the probe
  reads `main` again. A status line command can write `config_dir` from `$CLAUDE_CONFIG_DIR`. The
  daemon records the other folders in `usage/folders.json` of Priory home.
- The daemon records its own `CLAUDE_CONFIG_DIR` and token variables in `usage/daemon.json` of
  Priory home. `priory accounts`, `priory budget` and `GET /api/usage` read `main` from it, so a
  shell of another account still names the daemon's account `main`, and says that its own
  `CLAUDE_CONFIG_DIR` differs. Before the daemon recorded anything, they read their own shell's, and
  say so.
- Two names whose folders are signed in to one account share one set of readings, and
  `priory accounts` and `priory budget` say so.
- With `CLAUDE_CODE_OAUTH_TOKEN` or `ANTHROPIC_API_KEY` set, every folder would read the one
  account of that credential. The daemon then probes only `main`, and `priory accounts` says why.

`priory budget` shows one block per account, `main` first, and `GET /api/usage` gives each account
its `name`. Another account's block says nothing of new runs: its `holds` is null. The web view's
meters show the first account, `main`, alone.

### Picking an account with room

Anthropic's terms do not say whether a move to a second subscription when the first one is full
is allowed, as [the design note](../design/multiple-accounts.md#what-anthropics-terms-say) reads
them. So the daemon moves no run unless the factory sets `[accounts] pick = "room"`, and
`priory check` prints a notice while it does.

With `pick = "room"`, a run that starts a new session walks the accounts its agent may use, `main`
first, then the runner file's order, and takes the first one that:

- has finished Claude Code's first start in its folder, by `hasCompletedOnboarding` of its
  `.claude.json`, which `priory accounts add` writes. Before it, a run would wait on Claude Code's
  theme question;
- has room under every usage cap, with the account's own
  [`ceiling`](../reference/runners.md#accounts) in place of the cap's when its runner file entry
  sets one. A `priory budget set` override still wins;
- has a fresh reading of each capped window. Another account is never picked on a guess, whatever
  a cap's `stale` says. So while work waits, the [probe](#the-probe) reads an account that lacks
  one, whatever `stale` says;
- is signed in, by `loggedIn` of `claude auth status --json` with its `CLAUDE_CONFIG_DIR`. The
  daemon asks it in the background, at most once a minute, and only for an account with room. It
  keeps the last answer meanwhile. Until the first answer, the account's reason is `its login is
  being checked`.

The agent key [`accounts`](../reference/agents.md#accounts) names the accounts its runs may use, `"any"` when
unset. A run whose agent names `connectors` takes only the accounts whose runner file entry lists
each of them under [`connectors`](../reference/runners.md#connectors-on-another-account), since
connectors belong to the account. Its connector check then asks the account it picked. When that
check fails there, that account takes no run naming the connector for 10 minutes, and the run
goes to the next account or waits for `main`. A
`claude-cloud` run takes only the accounts whose runner file entry names their own
`cloud_environment`, as [cloud.md](cloud.md#on-another-account) says. With `CLAUDE_CODE_OAUTH_TOKEN` or
`ANTHROPIC_API_KEY` in the daemon's environment, every run stays on `main`, and the wait reason says
why.

The run starts with `CLAUDE_CONFIG_DIR` set to its account's folder. The daemon records its folder
trust in that folder's `.claude.json`, and a [sandbox](sandboxes.md) binds that folder and the part
of the main folder each of its links leads to. A run of `main` keeps the daemon's own folder, as
before. `priory runs` names each run's account, and a reading that a run's status line sends
counts for the account it runs on.

When no account has room, the run waits, and its reason names each one, such as `waits: usage
cap: no account this run may use has room: main: seven_day at 83% of its ceiling of 80%; second:
signed out`. While new runs start on another account because `main` is full, the desk says so on
one line, such as `new runs use second: main is at its seven_day ceiling`.

A session stays on the account its first run started on. A resume, an answer, a wake of a kept
process, a compaction of an idle shared session and each message to a cloud session all take that
account, whatever the keys say now. The queue asks that account alone for room: the task waits while its cap holds, even when
`main` has room, and starts while it has room, even when the agent's `accounts` no longer names
it. The tasks behind a waiting one still start. When that account can no longer take the session, because
`pick` is back to `main`, a token is set, or the runner file no longer names it, the task waits
and its reason says which: it never moves to another account. `priory revive` resumes the same
session. `priory fresh` starts a new session, which picks again, and its reason names it while
another account has room ([sessions.md](sessions.md#starting-a-new-session-by-hand)).

A run's account is kept in the state database's `run_accounts`, one row per run of an account other
than `main`. A release before it opens the file, ignores the rows, and starts and resumes every
run on `main`.

### When readings disagree

Two readings of one window with the same `resets_at` are of the same window. Usage only grows
until the reset, so the higher of the kept reading and the snapshot file's counts, unless the file
was read before the kept reading.

Claude Code's status line input dates nothing in `rate_limits`, and an idle session redraws its
last turn's numbers with a new `at`. Nothing tells an old number from a new one, so the probe
decides, and only a run or the probe dates a window while the probe works:

- Only the probe can lower a window: it asks Claude itself, and no run can write its result. A run
  reading lower than the kept one is refused, and a lower snapshot never counts.
- A run's higher reading lands, since a live run read it at its last turn, unless a probe refuted
  that number in the last hour. A live run that stays idle redraws its old number too.
- The snapshot can raise a window's number but never makes it fresh. With no run reporting, the
  reading goes stale after `max_age`, and the probe reads it again.
- A reading 10 points or more from the kept one, above or below, waits for a probe. A higher one
  counts until the probe answers, so a stale number never starts runs past a ceiling.
- A probe 10 points or more below the kept reading records a reset, with its time, the kept number
  and its own.
- A probe refutes each waiting number 10 points or more from its own, and renews each refutation
  still 10 points or more from its own. For an hour after the last probe that refuted it, a
  refuted number from a run or the snapshot neither counts nor asks again, while it stays 10 points
  or more from the kept one. Once real use comes near it, it counts again. Once the hour passes
  with no probe, as in a long probe outage, it waits for a probe again, and a higher one counts
  until then.
- After a probe fails, the snapshot dates a window as a run does, until a probe or a run lands. A
  machine fed only by the person's sessions then keeps reading them while the probe is out. A
  number the window doubts is never kept this way: it counts while a session shows it, and no
  longer.
- While the probe fails, a reset stays unseen: no low number a probe has not read lowers a
  window, so new runs wait until the probe works again. `priory budget` then says that the probe
  fails, since when and why, and `priory budget set` raises today's ceiling to let runs start for
  the day.

Each window keeps its own time, so a reading that lands for one window never makes the other
fresh. A reading with a different or missing `resets_at` is of a new window, and the newer reading
counts. `<account>.json` keeps each window's source, time, reset, and the numbers refuted or
waiting, until the window resets.

On the day of a reset, from 64% to 0% with a snapshot that shows 0, 60, 42 and 0 in 4 minutes, the
daemon probes twice: once for the 0, then once for the 60 and the 42, 10 minutes later, or 30
minutes later when no cap holds. A number that an idle session keeps redrawing asks again each
hour, up to 24 probes a day, whether or not a cap holds.

### The probe

The factory needs a Claude agent. The daemon then probes in each of these cases:

- A usage cap holds, and a reading waits for a probe.
- No usage cap holds, and a reading waits for a probe. Nothing is held, but until a probe answers,
  the cap shows the wrong number and refuses each true reading of a run. The daemon probes at most
  once every 30 minutes for it, and only while a number waits. One probe that answers settles
  every number that waits when it runs, so a run's low number after a free reset costs one
  probe. A number that first shows after that probe waits for the next one.
- A usage cap holds for want of a fresh reading, or every holding cap is at or past its ceiling,
  and a task is queued or ready, or a keep-busy pool holds an item it could start while the
  factory is not paused. The pool requests no work while a cap holds, so it waits for the probe
  too.
- With `pick = "room"`, another account has no fresh reading of a capped window, and work waits
  as above. No cap need hold it: under `stale = "start"` a missing reading holds nothing, but the
  picker still refuses the account. The daemon probes it at most once every 10 minutes while a
  cap holds `main`, since a run waits on that reading, and at most once every 30 minutes while
  `main` has room, so the account is ready when `main` fills and `priory accounts` shows a
  reading. Once `main` fills, the next probe of such an account runs at most 10 minutes after its
  last one.

It runs `claude -p --output-format stream-json --verbose --model haiku --no-session-persistence
--strict-mcp-config --setting-sources project hi` in `usage/` of Priory home. It keeps the
`unifiedWindows` of each `rate_limit_event` line in the stream, whose `utilization` is a fraction
of the window, as a reading of the daemon's account.

At most one probe runs at a time, and the daemon probes an account at most once every 10 minutes,
so a probe that fails never loops. When no reading waits and every holding cap's last number is at
or past its ceiling, the daemon probes at most once every 30 minutes, even while runs report: such
a cap holds anyway, and a live run that redraws its old number would hide a reset. A reset is then
seen up to 30 minutes late. A probe that fails, gives no `rate_limit_event`, or runs past 60
seconds keeps nothing: the daemon logs why, `priory budget` shows it, and new runs keep waiting
with the stale reason. A
probe spends a one-word prompt on the cheapest model of the plan. A daemon that restarts may probe
again at once.

A cap that holds while no run reports goes stale every `max_age`, 10 minutes by default, so the
daemon probes about every 10 to 11 minutes while work waits: 131 to 144 probes a day. An empty or
paused keep-busy pool adds none. At or past the ceiling with nothing doubted, the daemon probes
about 48 times a day. While runs report, a day adds only the probes for doubted numbers. With
`pick = "room"` and work waiting, each other account with no fresh reading adds up to 48 probes a
day while `main` has room, and up to 144 while a cap holds `main`.

A `max_age` under 10 minutes goes stale before the probe may run again. Between probes, the
snapshot then dates the window as after a failed probe, so the person's sessions keep it fresh;
with no session reporting either, new runs wait until the next probe, up to 10 minutes.

### When new runs wait

A queued or ready task at a model step of a Claude Code or Claude cloud agent does not start while
a usage cap holds. It waits with no ask, as for a [`day` cap](#new-runs-wait), and `priory tasks`
shows why, such as `waits: usage cap: seven_day at 41% of its ceiling of 40%`. A cap holds when the
reading is at the ceiling or above, older than `max_age`, stamped more than a minute ahead of the
runner's clock, past the window's `resets_at`, `null`, or missing.

By default a usage cap fails closed: with no fresh reading, new runs wait. A cap exists to keep
part of the plan for the person, and an open failure would spend it. A cap with `stale = "start"`
fails open instead: a missing, unreadable or malformed reading holds nothing. A stale reading still
holds at the ceiling or above until its window's `resets_at` passes or the ceiling rises above it,
since usage only grows until the reset. One with no `resets_at` holds until a fresh reading below
the ceiling. While a stale reading holds, the probe may run for it. A `null` window is no reading,
never 0%. While a stale reading lets runs start, `priory budget` says why, such as `seven_day: no
fresh reading (...) of today's ceiling of 80%; new runs start, since stale = "start" counts the
last reading, 64%, which is below the ceiling`.
Outside its `when`, a cap holds nothing. A running task always carries on, and a Codex run never
waits for a usage cap: it uses another plan. A snapshot of an account billed by use,
`{"at": ..., "api": "API"}`, has no plan windows, so the cap holds nothing, and a browser subscribed
to notifications gets one notification that says so.
While a usage cap holds, the desk folds the `queue` rows of the tasks that wait on it under its
line, as for a dollar cap: `spend_caps` carries an entry with `cap` `usage.<window>`, such as
`usage.seven_day`. A task folds by the window its stored reason names.
A task starts only while every cap that covers it, dollar or usage, allows it. The
[keep-busy picker](runs.md#keep-busy) requests no task while any usage cap holds, whatever the
picked task's agent.

### Today's ceiling

A `ceiling` table gives one ceiling per weekday, such as `{ tue = 20, wed = 40, thu = 60, fri = 80,
mon = 97 }` for a week that resets on Tuesday. A budget day starts at the cap's `day_starts`, in
the runner's time zone, so with `day_starts = "06:00"` Wednesday 05:00 still takes Tuesday's 20%.
A day the table leaves out takes the nearest earlier day's ceiling: Saturday and Sunday above keep
Friday's 80%.

`priory budget set PERCENT` sets today's ceiling until the next budget day starts. It writes
`usage/set.ceilings.json` in [Priory home](home.md), which every admission pass reads, so the
daemon needs no restart and held tasks start once the new ceiling is above the reading. At the next
budget day, the table applies again. `priory budget` shows each cap's ceiling today, its reading,
which source took it and when, a reset the probe saw, and whether it holds new runs.

Nothing lifts a usage cap's hold but a higher ceiling, a lower reading, the end of its `when` or,
with `stale = "start"`, the loss of a fresh reading. The hold and a person's
[`priory pause`](desk.md#pause) are separate: a budget that lets runs start leaves a pause in
place, and `priory unpause` leaves the budget hold in place.

## What a person sees

- `priory desk` prints one line per `day` or `week` cap reached, such as `spend cap reached: lane
  core/intake spent $12.40 of its day cap of $10.00; its new runs wait for the next day`, and one
  per usage cap that holds new runs. The web view's Desk shows each as a banner,
  and a browser [subscribed to notifications](serve.md#notifications) gets one when it first shows.
- `priory costs` ends with a table of every cap, its limit and what it spent. A `task` cap shows the
  most an active task under it spent, and which task. Its `--json` also lists each task held at a
  cap (see [serve.md](../reference/serve.md#costs)).
- `GET /api/usage` gives each plan window's reading, its cap, its pace and whether the reading is
  fresh (see [serve.md](../reference/serve.md#usage)).

## Known limits

- A run can overshoot a cap by one turn, by a lot for a long turn. Tokens arrive when a turn ends,
  and the daemon never cuts a turn short.
- Spend is approximate. A step that ran across a window's start counts in the window its record
  lands in. A step whose agent changed model is priced at its last model. Prices apply when the
  daemon reads them, so a changed price changes what counts as spent.
- A window's spend counts the current step of every active task, whenever its tokens were spent. A
  task let go when its day ends can wait again at once if the steps of held or running tasks alone
  reach the cap.
- A lane cap follows each task's current lane, so a task that changes lane takes its spend with it.
- `priory release` on a task held at a cap lets it go without a raise, and the next check holds it
  again. A code step never waits for a cap: it spends nothing.
- With several runners, each daemon counts only the records of its own state file, so a `day` or
  `week` cap applies to each runner apart.
