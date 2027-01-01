# Abbots

An abbot is a named agent with a face that works one lane and owns the triggers that start its
work. Each file `abbots/<name>.toml`, `.yaml` or `.yml` holds one, and the file name is its id.
Each task one of its triggers starts is a wake: a fresh session that reads the abbot's journal,
then the event. [abbots.md](../design/abbots.md) explains the design.

Schema: [`config/abbot.json`](../schemas/config/abbot.json).

## Keys

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `name` | string | yes | | The name views show | `"Lookout"` |
| `avatar` | path | no | the name's first letter | A square PNG or SVG in the factory folder, at most 64 KB, relative to the factory folder | `"abbots/bonjour.svg"` |
| `description` | string | no | | What the abbot does, in one line | `"Runs the morning standup."` |
| `agent` | string | yes | | A `claude-code` agent with `session = "per-task"`, the default ([agents.md](agents.md)) | `"lookout"` |
| `lane` | string | yes | | The lane of every task its triggers start, `<team>/<theme>` | `"me/lookout"` |
| `triggers` | list of strings | no | `[]` | The triggers it owns, by file name. A trigger belongs to one abbot at most. Each starts a workflow whose first step is a triage step (see [Wakes](#wakes)) | `["alerts-slack", "sweep"]` |
| `workflows` | list of strings | no | `[]` | The workflows its wakes may start workers with, by file name | `["investigate"]` |
| `compact_at` | string | no | `"05:00"` | The local time, `HH:MM` in the runner's time zone, of its daily compaction | `"05:00"` |
| `dedupe_for` | string | no | `"6h"` | How long a repeated alert whose worker is still on it ends a wake with no triage, such as `90s`, `30m` or `6h` (see [Wakes](#wakes)) | `"2h"` |
| `caps` | table | no | no caps | What its wakes and workers may spend and run at once (see [Caps](#caps)) | `{ day = "2%", burn = "0.5%/h" }` |
| `projects` | table of tables | no | no projects | The projects it runs to done, by key (see [Projects](#projects)) | `{ admin = { name = "Admin", source = { label = "team=admin" }, goal = "Ship it." } }` |

## Caps

`[caps]` takes four keys. `day` and `burn` count every task labelled `abbot=<id>`: its wakes and
its workers. They count the same priced records as `priory costs` ([spend.md](../daemon/spend.md)).

| Key | Type | Meaning | Past it | Example |
| --- | ---- | ------- | ------- | ------- |
| `wake` | dollars | What one wake may spend: the `task` cap of each trigger it owns that sets none | The wake is held with the `raise` or `stop` ask | `0.4` |
| `workers` | integer, 1 or more | Its workers with a live run | A new worker waits with `waits: abbot <id> runs <n> workers` | `2` |
| `day` | `"N%"` or dollars | What it may spend in a budget day | New wakes and workers wait for the next budget day, with no ask | `"2%"` |
| `burn` | `"N%/h"` or dollars an hour | What it may spend over the last 60 minutes | Its breaker trips: new wakes and workers wait, with one ask | `"0.5%/h"` |

- **The budget day.** It starts at the seven-day usage cap's `day_starts`, else at local midnight.
- **A percent of the week.** A percent turns into dollars at the rate of the last seven days. The
  rate is the factory's priced spend between the oldest and newest seven-day readings of those
  days, divided by how many points the readings rose. A rise counts each step up within one
  window, and the whole reading of a new window. The start of the current window counts as a
  reading of 0. Priory keeps each fresh reading it sees, and prices again when a new one arrives.
- **With no rate.** With no reading in seven days, a rise of zero, or no priced spend, there is no
  rate. When no window's start anchors the readings, they also need a rise of 2 points or a span
  of 6 hours. A percent cap then holds nothing, and `spend.rate` is null. `priory abbots` prints
  `caps: no rate, percent caps hold nothing`, and the desk shows the line `abbot <id>: no rate,
  percent caps hold nothing` for each such abbot until a rate prices its caps. The account's own usage cap
  still bounds the week. A stale reading adds no sample, so the rate covers the days up to the
  last fresh one.
- **The breaker.** Past `burn`, Priory puts one ask on a task of its own, such as `Lookout
  spent 0.7% of the week in the last hour, over its 0.5% an hour. 4 wakes wait. Resume, or stay
  paused until 08:00? Answer to release; dismiss and cancel do not.` The time is the start of the next budget day. While the ask is open, new
  wakes and workers wait with `waits: abbot <id> paused by its breaker, until a person answers its
  ask`, and a second burst puts no second ask. Running tasks carry on.
  - `resume` releases them. The breaker does not trip again for the next 60 minutes.
  - `stay paused until HH:MM` keeps them waiting until that time, then releases them by itself.
  - Nothing else releases it: spend that falls below `burn` does not.
  - Only an answer releases the breaker. `priory dismiss` refuses its ask, and `priory say`,
    `revive`, `resume`, `hold` and `release` refuse its task.
  - The ask's task carries the label `abbot=<id>` and sits at the step `abbot-breaker`, which no
    workflow has, so it never runs and no runner claims it. It ends when the ask is answered, so
    no other task's end withdraws the ask. When its task is cancelled, Priory asks again on a new
    one on the next tick, and the cancel's reply says so, so a paused abbot always has its ask on
    the desk.
- **What the caps hold.** Only a task's first run waits. A task already running, or between two
  turns, carries on.

## Projects

Each `[projects.<key>]` table is one project. The key is lowercase letters, digits and hyphens,
and does not end with `-compact`.

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `name` | string | yes | | The name its tab shows | `"Admin redesign"` |
| `source` | table | yes | | Where its work comes from: `{ linear = "PROJECT-ID" }`, the Linear project its triggers filter on, or `{ label = "k=v" }`, a label its triggers set. The label key may not be `abbot` or `project` | `{ linear = "admin-redesign-1a2b" }` |
| `goal` | string | yes | | What done means, in one line | `"The new admin shell behind a flag."` |
| `workers` | integer, 1 or more | no | the abbot's `caps.workers` | Its workers that run or sleep between turns, such as on an ask, at most the abbot's `caps.workers` | `2` |
| `wake_at` | string | no | `"09:00"` | The local time, `HH:MM`, of its daily wake | `"08:30"` |

`projects.<key>.source` takes one of these keys:

| Key | Type | Meaning | Example |
| --- | ---- | ------- | ------- |
| `linear` | string | The Linear project's id or slug id, which a `linear.project` trigger's `project` or a `linear` trigger's `filter.project` names | `"admin-redesign-1a2b"` |
| `label` | string | A label `k=v` that the project's triggers set in their `labels` | `"team=admin"` |

- **The label.** Each of the abbot's triggers that matches one project gives its tasks the label
  `project=<key>`: a `linear.project` trigger whose `project` is the source's id, a `linear`
  trigger whose `filter.project` is, or a trigger whose `labels` hold the source's label. A worker
  that a project's wake adds carries the label too.
- **Its journal.** A wake labelled `project=<key>` reads and writes the journal
  `abbot-<id>.<key>`, and no other: its digest and the entries after it, as in [Wakes](#wakes).
  A wake with no project label keeps the abbot's journal `abbot-<id>`.
- **Its compaction.** The trigger `abbot-<id>.<key>-compact` compacts the project's journal at
  `compact_at`.
- **The plan.** The project's journal keeps a document `plan`, which its wakes write with
  `journal_put`: `{"issues": [{"id": "ENG-7", "title": "...", "waits": "ENG-6 merges", "done": false}]}`,
  in the order they run. `GET /api/abbots/{id}` reads progress as the issues with `done` true of
  all issues, and lists the first 3 not done as next. `GET /api/abbots/{id}` also serves every issue
  with its state and the tasks given out for it ([serve.md](serve.md#plan-issues)). A plan that is
  Markdown shows as text, with no progress.
- **The daily wake.** The trigger `abbot-<id>.<key>` wakes the abbot's own agent at `wake_at`,
  with no triage. It reads the plan, starts the first issue that waits on nothing open as one
  worker, and writes the plan back. Its fixed key keeps one daily wake per project.
- **Its workers.** While the project runs `workers` workers, a new worker of the project waits
  with `waits: project <key> of abbot <id> runs <n> of <cap> workers`. While it has `workers`
  workers not ended, queued and held ones too, its daily wake waits with
  `waits: project <key> of abbot <id> has <n> of <cap> workers`. Its other wakes go on. The
  abbot's own caps and breaker apply first.
- **What a wake adds.** A wake of the project adds at most as many workers as the project had
  free slots when the wake's run started. A further add is refused with `add refused: project
  <key> of abbot <id> had <n> free worker slots when this wake started, and this wake added <n>`.
  A worker of the abbot carries `project=<key>` only when the wake that added it has that
  project: Priory drops any `project` label the wake's agent passed.

## Wakes

- **Its journal.** Every wake writes one journal, `abbot-<id>`, whichever of its triggers started
  it. The `journal_*` tools reach it without a name, and a person reads it with
  `priory journal read --trigger abbot-<id>` ([tools.md](tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger)).
  Entries keep the `keep` of the trigger that wrote them.
- **What a wake reads.** The first prompt of each of its steps holds the step's prompt, then the
  journal's document `digest` and every entry after it, oldest first, then the event. The agent's
  `agent.md` comes before all of them. The journal part holds at most 10,000 tokens, counted as 4
  bytes each. The digest takes at most 5,000 of them: past it, a line points to `journal_get`.
  Past the cap, the oldest entries are left out, and a line says how many.
- **What a digest covers.** A `digest` that a wake writes covers the entries its run had read
  when its prompt was built. An entry written after that, even while the compaction ran, stays in
  the next wake's tail.
- **Triage.** The first step of each wake's workflow is a triage step: a model step with exactly
  the outcomes `ignore`, `note`, `act` and `ask`, run by an agent that sets its own `model` and is
  not the abbot's. `ignore` and `note` lead to `done`. Priory appends one entry of kind `triage`
  for the result, with the `outcome`, the `summary`, the `alert` (the task's key), the `trigger`
  and the `wake` (the task's id on the runner that wrote it).
- **A repeated alert.** Before a wake of a trigger other than a schedule starts its triage, Priory
  looks for a `triage` entry since the digest and within `dedupe_for` whose `alert` is the wake's
  key and whose outcome is `act` or `ask`. The alert counts as open while a worker of the entry's
  `wake` is still active, and that wake did not fail or stop. A wake that ended this way writes no
  entry, so every later repeat finds the same one. Then the wake ends `done` with no run,
  and that entry's `count` goes up by one. Any other repeat runs its triage, which reads the
  closed alert in the journal.
- **Its report.** A wake that writes a report with the `report` tool names it in the abbot's
  panel by the wake's own task, and its Talk shows it as a card under that wake
  ([reports.md](../daemon/reports.md#an-abbots-reports)).
- **Daily compaction.** Priory adds a schedule trigger `abbot-<id>-compact` at `compact_at`, every
  day, and its workflow of the same name. Its one step has the abbot's agent write a new `digest`
  with `journal_put`: the open items, the decisions taken, what it has seen and the person's
  standing preferences. It runs in the repository of the abbot's first trigger that names one,
  and has no triage.
- **`note`.** A wake replies with the `note` tool, which appends one entry of kind `said`
  ([tools.md](tools.md#notetext)).
- **Workers.** `priory add` run inside a wake's pane starts a worker, and so does `priory
  request` there on a Postgres log (see [runs.md](../daemon/runs.md#requesting-a-task-from-a-run)): its task carries
  `abbot=<id>` and relates to the wake. It takes only a workflow of `workflows`, and refuses
  `--intervention` and `--auto-answer`. Inside any run, `priory add` goes through the daemon,
  which reads the run from the process tree, so unsetting `PRIORY_SESSION` changes nothing. The
  daemon refuses an add from a run's process whose run it cannot find. Off Linux, where the daemon
  cannot read the process, it refuses every add from inside a run.
- **Reserved names.** `priory check` refuses a trigger or workflow file named `abbot-...`, and the
  factory loads without it: the prefix names abbots' journals, compactions and messages. It also
  refuses an abbot whose id ends with `-compact`, and loads without it, since the message trigger
  of `x-compact` would be the compaction trigger of `x`. It refuses the abbot `order` too, and loads
  without it, since `/api/abbots/order` is the saved order's endpoint, not that abbot's panel.

## Messages

- **The message trigger.** Priory adds a trigger `abbot-<id>` to each abbot, with the workflow and
  repository of its first trigger whose workflow starts with a triage step. An abbot with no such
  trigger has none, and `priory abbot say` refuses it.
- **A message.** `priory abbot say ID TEXT` and `POST /api/abbots/{id}/say` publish three messages
  on the log: an entry of kind `heard` in the journal `abbot-<id>`, with the text and the person,
  then a `priory.task.requested.cli` event and a task request on `abbot-<id>`, keyed `abbot:<id>`.
  Each message has its own ids, so two equal texts are two messages
  ([cli.md](cli.md), [serve-writes.md](serve-writes.md#writes)).
- **Where it goes.** An active task keyed `abbot:<id>` takes the message: a wake that runs or sleeps
  at a model step hears it as `priory say` sends it, and one that has not started reads it in its
  first prompt. Else the request starts a wake, which reads the text as its event
  ([routing.md](../daemon/routing.md#outcomes)). The task request that follows the text into an
  active task is recorded as `coalesced`, so each message reaches the task once, as its text.
- **Its triage.** A message is never a repeated alert, so it always runs its triage. When a message
  wake's triage ends `ignore` or `note`, Priory stores `act` instead, and its `triage` entry
  carries `triaged`, what the triage said. So a person's message always gets `act` or `ask`.
- **While awake.** A wake works while its task is `running` and its run holds no open ask, wait
  or consult. A message wake waits while another wake of its abbot works, with the reason
  `waits: abbot <id> is awake; the message waits for its wake to end`. A wake that waits on a
  person's ask holds no message, so the message gets an answer while the ask stays open. While a
  message wake is queued or `ready`, no other wake of its abbot starts, with the reason
  `waits: abbot <id> has a message waiting; its wakes start after it`. While it works, no other
  wake starts or resumes, with the reason `waits: abbot <id> is answering a message; its wakes
  start after it`.
- **While paused.** A message wake waits while the breaker's ask is unanswered, with the reason
  `waits: abbot <id> paused by its breaker; the message starts a wake once a person answers its
  ask`. Once a person answers, even `stay paused until`, it starts. The abbot's `wake` and `day`
  caps still hold it.
- **About a report.** `priory abbot say ID TEXT --about REPORT` and the say endpoint's `about`
  name a report, as `priory report show` takes its task: `7` here, or `desk:7` for runner desk's.
  The abbot may be asked about a report it wrote, and about one with no writer of a series of a
  trigger it owns, as `priory report list --abbot` lists them. Any other report, or one that no
  runner this machine reads holds, is refused with a reason, and nothing is published. The sender
  names the report by its runner, so each machine reads it as its own: the `heard` entry's `about`
  holds `task`, `runner`, `series` and `date`, and the source event's also holds the report's
  `headline`, cut at 280 characters. The journal page adds `report`, the task as the reading
  machine names it. The wake reads Priory's line before the person's words: "The person wrote the
  message below while reading your report of 2026-12-29, series trigger/nightly, from task 7 on
  runner desk. Read it with `priory report show 7` on desk, or `priory report show desk:7` on
  another runner." Then comes `Its headline:` and the headline, the agent's text, on its own `>`
  lines. A runner of the release before reads the words alone, as before, and its journal keeps no
  `about`.
- **Comments on its reports.** Once the task that wrote a report of the abbot ended, a person's
  comments, replies and reopens on it reach the abbot as one message, under a key, as above. The
  abbot's runs reply in the threads of every report it wrote with `priory report reply`
  ([reports.md](../daemon/reports.md#comments-after-its-task-ends)).

## Retiring

- **Retire.** `priory abbot retire ID` publishes `priory.abbot.set` with `retired` true
  ([events.md](events.md#prioryabbotset)). Every runner applies it in log order and keeps it in its
  state file, so it outlives a restart. From then on, a task request of any of the abbot's
  triggers is recorded as `retired` and starts no task, its schedules included. Its message
  trigger still starts a wake. A wake that its request queued before the retire is dropped
  when it would start, with the reason `retired: abbot <id> is retired`. Wakes already running
  carry on, and the journal is kept.
- **Workers.** Only a message wake of a retired abbot starts workers. `priory add` from any other
  wake's pane is refused with `add refused: retired: abbot <id> is retired; only its message wakes
  start workers`, and a worker such a wake queued before the retire is dropped when it would
  start, with the same reason.
- **Compaction.** The daily compaction is one of its triggers, so it stops too: a retired abbot
  costs nothing. A message wake still reads at most 10,000 tokens of the journal, and the first
  compaction after a resume covers every entry since the last digest.
- **Resume.** `priory abbot resume ID` publishes `priory.abbot.set` with `retired` false, and its
  triggers start tasks again.
- **The state.** `state` reads `paused` while its breaker holds it, `capped` past its `day`,
  `awake` while a wake works, `retired` once retired, else `asleep`. An abbot whose only wakes
  wait on asks reads `asleep`.

## What an abbot changes

- Each trigger in `triggers` gives its tasks the abbot's `lane` when the trigger names none.
- Each such trigger gives its tasks the label `abbot=<id>`, beside its own `labels`. The label is
  how `priory abbots` and the web view's abbot page find the abbot's items.
- A task with no `abbot` label shows in no abbot's lists.
- Only an abbot's own triggers, and its workers, set the `abbot` label. `priory check` refuses it on any other
  trigger, and `priory request`, `priory add` and the web view's add refuse `--label abbot=...`.
- A report's pick may request a task with `abbot=<id>` only when the report's own task carries
  `abbot=<id>`. `priory report pick` refuses any other value, and requests nothing.
- `GET /api/abbots/{id}/avatar` checks the file again on every read, as `priory check` does. A
  file that turned into a link out of the factory, a FIFO, or grew past 64 KB gets a 404.
- The avatar check reads where the opened file is from the open handle, so a folder on the path
  swapped for a link after the check is caught. Only Linux and macOS can read that, so on other
  systems every avatar is refused.

`priory abbots` prints each abbot ([cli.md](cli.md)), and `GET /api/abbots/{id}` serves its panel
([serve.md](serve.md#abbots)).

## Example

```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/abbot.json
name = "Lookout"
avatar = "abbots/lookout.svg"
description = "Watches the alerts channel and sweeps for what needs you each morning."
agent = "lookout"                     # agents/lookout/agent.md, with session = "per-task"
lane = "me/lookout"
triggers = ["alerts-slack", "sweep"]  # each gets the label abbot=lookout
workflows = ["investigate"]           # what its wakes may start as workers
compact_at = "05:00"                  # when it writes a new digest of its journal

[caps]
wake = 0.4                            # dollars a wake may spend
workers = 2                           # its workers running at once
day = "2%"                            # of the seven-day window, wakes and workers together
burn = "0.5%/h"                       # over any hour, past which its breaker trips
```

[`examples/abbot/`](../../examples/abbot/README.md) is a whole factory with this abbot.

## Errors from `priory check`

| Message | Cause |
| ------- | ----- |
| `` `agent` names `<name>`, which does not exist `` | `agent` names no agent |
| `` `agent` names `<name>`, a <harness> agent: an abbot's agent runs Claude Code `` | The agent's `harness` is `codex` or `claude-cloud` |
| `` `agent` names `<name>`, whose session is shared: an abbot's agent needs `session = "per-task"`, since each wake starts fresh `` | The agent's `session` is `shared` |
| `` `workflows` names `<name>`, which does not exist `` | An entry of `workflows` names no workflow |
| `` the trigger `<name>` starts workflow `<workflow>`, whose first step is no triage: a model step with exactly the outcomes ignore, note, act, ask `` | The first step is not a model step with those four outcomes |
| `` the trigger `<name>` starts workflow `<workflow>`, whose triage step runs the abbot's own agent `<agent>`: triage runs on a small model's agent `` | The triage step's agent is the abbot's `agent` |
| `` the trigger `<name>` starts workflow `<workflow>`, whose triage agent `<agent>` sets no `model`: name the small model triage runs on `` | The triage agent has no `model` |
| `` the trigger `<name>` starts workflow `<workflow>`, whose triage outcome `<outcome>` leads to `<step>`: it must end the wake with `done` `` | `ignore` or `note` leads elsewhere than `done` |
| `` `lane` is `<lane>`, not `<team>/<theme>` `` | `lane` has no `/`, or an empty part |
| `` `triggers` names `<name>`, which does not exist `` | An entry of `triggers` names no trigger |
| `` `triggers` lists `<name>` twice `` | One abbot names a trigger twice |
| `` the trigger sets the label `abbot`, which only an abbot's own triggers carry: list it in the abbot's `triggers` instead `` | A trigger no abbot owns sets `abbot` in its `labels` (reported on the trigger's file) |
| `` the trigger `<name>` belongs to the abbot `<other>` too `` | Two abbots name one trigger |
| `` the trigger `<name>` names lane `<lane>`, but its abbot works `<lane>` `` | The trigger sets a `lane` other than the abbot's |
| `` the trigger `<name>` sets the label `abbot=<value>`, which is not this abbot `` | The trigger's own `labels` set `abbot` to another id |
| `` `avatar` is <path>, which does not exist `` | No file at `avatar` |
| `` `avatar` is <path>, which is outside the factory folder `` | `avatar` is absolute, or climbs out of the factory with `..` or a link |
| `` `avatar` is <path>, <n> KB, over the 64 KB limit `` | The file is over 64 KB |
| `` `avatar` is <path>, which is not a regular file `` | The file is a FIFO, a device or a folder |
| `` `avatar` is <path>, which is neither a PNG nor an SVG `` | The file starts with neither the PNG signature nor an `<svg` element |
| `` the abbot's id `<id>` is not lowercase letters, digits and hyphens `` | The file's name has another character |
| `` the abbot id `order` names the endpoint `/api/abbots/order`, so its panel could not load: rename the file `` | The file is `abbots/order.toml` |
| `` `caps.workers` is 0: give at least 1, or leave it out `` | `workers = 0` |
| `` `caps` counts dollars, which prices.toml turns tokens into: add prices.toml `` | `wake`, `day` or `burn` is set and the factory has no `prices.toml` |
| `` `caps.<key>` is a percent of the week, which needs a seven-day reading: add `[caps.usage.seven_day]` to factory.toml, or give dollars `` | `day` or `burn` is a percent and `factory.toml` has no seven-day usage cap |
| `` "<text>" is not a percent of the week: write it as "2%", or give dollars as a number `` | `day` is a string without `%`, or `burn` one without `%/h` |
| `` project `<key>`: the key is not lowercase letters, digits and hyphens `` | The project's key has another character |
| `` project `<key>`: the key ends with `-compact`, which Priory keeps for projects' compactions `` | The key ends with `-compact` |
| `` project `<key>`: `source` is neither `{ linear = "PROJECT-ID" }` nor `{ label = "k=v" }` `` | `source` has another key, two keys, or an empty id |
| `` project `<key>`: `source.label` uses the key `<label>`, which Priory sets itself `` | The source's label key is `abbot` or `project` |
| `` project `<key>`: `workers` is <n>, above the abbot's `caps.workers` of <cap> `` | The project's `workers` exceeds the abbot's |
| `` project `<key>`: `workers` is 0: give at least 1, or leave it out `` | `workers = 0` |
| `` the trigger `<name>` matches the projects <keys>: give each project its own trigger `` | One trigger matches two projects' sources |
| `` the trigger `<name>` sets the label `project=<value>`, which names none of the abbot's projects `` | An abbot's trigger sets `project` to a key it does not list |
| `` unknown field `<key>`, expected one of ... `` | A key the table above does not list |
