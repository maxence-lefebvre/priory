# Abbots

This page explains how a factory could run unattended assistants, called abbots. An abbot has a
name and a face. Priory wakes it when one of its intakes fires: a Slack mention, a CloudWatch alarm,
a Honeycomb trigger, a Linear update, a schedule or a person's message. It reads what woke it and
its journal, then acts on its own when the act is reversible and internal: it opens a ticket or
starts a Priory worker. It asks a person before anything external or irreversible, and whenever it
is unsure. A caps table keeps it from spending a person's tokens overnight.

Two roles share the model. A **watcher** follows alerts and channels for what needs the person. A
**chief of staff** runs a project, such as a Linear project or an "admin redesign", to done: it
plans, starts workers and verifiers, and asks for decisions. The factory's lead can be an abbot too.

Status: partly built. The first six slices are on main. Slice 1: the abbot file and its `priory
check` rules ([abbots.md](../reference/abbots.md)), the lane and label on its triggers' tasks,
`priory abbots`, `GET /api/abbots/{id}` with its avatar, and the panel's Control room and
Conversation at `/abbots/<id>` with the sections those reads fill
([DESIGN.md](../../DESIGN.md#abbot-panel)). Slice 2: wakes, with the per-task agent, `workflows`
and its labelled workers, the journal `abbot-<id>` with its digest and daily compaction, the
triage step, and the `note` tool ([abbots.md](../reference/abbots.md#wakes)). Slice 3: the
`[caps]` table, with `wake`, `workers`, `day` and `burn`, the percent priced from the seven-day
reading's rise, the breaker and its ask, and `state` and `spend` on the abbot reads
([abbots.md](../reference/abbots.md#caps)). Slice 4: the message trigger `abbot-<id>`, `priory
abbot say` and `POST /api/abbots/{id}/say`, the `heard` entry, and `priory abbot retire` and
`resume` ([abbots.md](../reference/abbots.md#messages)). Slice 5: the panel's meter, workers and
wakes. Slice 6: `[projects]`, the `project=<key>` label, each project's journal
`abbot-<id>.<key>` with its digest and compaction, the `plan` document, the daily wake and the
project's `workers`, and the panel's project tabs ([abbots.md](../reference/abbots.md#projects)).
[What changes in what is built](#what-changes-in-what-is-built) lists what the first slice keeps
and what later slices change. Slice 7 is not built.

## Why the model changed

The first version of this note described a secretary: a named agent with one shared session, a
standing task a person chats with, and scheduled routines such as a morning standup. A person
reviewing its panel wanted something else: an assistant that works while nobody watches, that
reads the sources a person would check, and that only interrupts when it must.

That changes three foundations. A wake starts fresh instead of growing one long session. Spend is
bounded per abbot, by the day and by the hour. What the abbot may do is set per kind of act, not by
how sure the model feels. The sections below start from those three.

## What existed when this note was written

- **Intakes.** A trigger turns an event of a source into a task: GitHub, Slack, Sentry, Linear,
  CloudWatch, Honeycomb, Intercom, Figma, webhooks and schedules ([intake/](../intake/README.md)).
  A trigger names its tasks' `lane` and `labels` ([triggers.md](../reference/triggers.md#keys-every-trigger-takes)),
  and its `key` keeps one active task per key, so a repeated alert does not start a second task.
- **Spend caps.** A trigger, a lane and the factory take dollar caps per task, day and week. Past a
  cap a running task is held with one ask, `raise` or `stop`, and new runs wait
  ([spend.md](../daemon/spend.md)). A usage cap bounds the account's five-hour and seven-day
  percent, and only ever holds new runs ([spend.md](../daemon/spend.md#usage-caps)).
- **Holds.** `priory hold --lane LANE` holds every queued or ready task of a lane until
  `priory release --lane` ([cli.md](../reference/cli.md)).
- **Journals.** A trigger keeps entries and documents across its runs, with `journal_append`,
  `journal_read`, `journal_put` and `journal_get`. Its `journal` key sets how long entries stay and
  which other journals its runs may read ([journals.md](journals.md),
  [tools.md](../reference/tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger)).
- **Asks with commands.** An ask may carry a `command` that runs on the host once a person picks
  the option that approves it ([tools.md](../reference/tools.md#commands-an-answer-runs)).
- **Leads.** A `hands-off` trigger's `lead` agent answers asks in the person's place, except an ask
  whose answer lets an irreversible step run and one whose answer runs a command
  ([triggers.md](../reference/triggers.md#intervention-and-lead)).
- **Sleep and say.** A task sleeps without a process between turns, and `priory say TASK TEXT`
  wakes it with a message ([sessions.md](../daemon/sessions.md#waking-an-asleep-task)).
- **A breaker.** A failure that repeats stops the task with one ask instead of a third attempt
  ([circuit-breaker.md](circuit-breaker.md)).

So the parts exist: intakes, dedupe by key, caps, lane holds, journals, command asks and sleeping
tasks. Missing are a name that ties them together, a cap that follows one abbot's work wherever it
runs, a breaker on spend, and a panel.

## The model

### An abbot is a file

An abbot is `abbots/<name>.toml` in the factory. Its triggers are ordinary triggers; the abbot file
owns them.

```toml
# abbots/lookout.toml
name = "Lookout"
avatar = "abbots/lookout.png"     # PNG or SVG in the factory, at most 64 KB
description = "Watches alerts and the team channel overnight."
agent = "lookout"                 # a claude-code agent with session = "per-task"
lane = "me/lookout"               # where its wakes run
triggers = ["alerts-slack", "cloudwatch-prod", "honeycomb-checkout", "sentry-new"]
workflows = ["implement", "investigate"]   # what it may start as workers

[caps]
wake = 0.4            # dollars a wake may spend, a task cap on each wake
day = "2%"            # of the seven-day window, for its wakes and its workers together
burn = "0.5%/h"       # spend over any hour that pauses it
workers = 2           # its workers running at once
```

`priory check` keeps the rules of the first slice and changes one: the agent must have
`session = "per-task"`, since each wake starts fresh. Each trigger still exists and belongs to one
abbot, a trigger with its own `lane` must name the abbot's, and the avatar stays a small PNG or SVG
under the factory. New rules: each name in `workflows` exists, `day` and `burn` need a usage cap's
reading or a `prices.toml`, and `workers` is at least 1.

Every task the abbot causes carries the label `abbot=<id>`: its wakes and its workers. Its wakes
run in its lane, and its workers run in the lanes their workflows give. The label is what the caps
count and what its panel reads.

### A wake

A wake is one task in the abbot's lane, started by one of its triggers. It is a fresh session that
reads, in this order:

1. the abbot's brief, its agent's `agent.md`;
2. its journal's digest and the entries since the digest ([Its journal](#its-journal));
3. the event that woke it, from the intake's envelope.

It acts, appends what it did and why to the journal, and ends. Nothing stays alive between wakes,
so no session grows overnight and no clock wipes it.

A wake's first step is a triage on a small model, with the outcomes `ignore`, `note`, `act` and
`ask`. Only `act` runs the abbot's own model step. `ignore` and `note` end the wake after one
journal entry. An alert the journal already holds bumps that entry's count instead of starting a
second triage: the trigger's `key` already keeps one active task per alert, and the triage reads
the journal for a closed one.

A wake started by a person's message stays asleep for 30 minutes after its reply, so the person's
next `say` reaches the same session. A burst of conversation then shares context, and the next
burst starts fresh with the journal.

### Its journal

An abbot keeps one journal, `abbot-<id>`, and its wakes write to it whichever trigger started them.
It replaces the per-trigger journals of the first version: an alert from Slack and one from
CloudWatch about the same outage belong in one place.

- **The tail.** A wake reads the digest and every entry after it, at most 10,000 tokens. Older
  entries stay on the log for `journal.keep`, readable with `journal_read`, but no wake loads them.
- **The digest.** A built-in schedule wakes the abbot once a day, at `compact_at` (default 05:00
  in the runner's time zone), with a compaction step: it reads the entries since the last digest
  and writes a new document `digest` with `journal_put`. A digest holds the open items, the
  decisions taken, what the abbot has already seen and the person's standing preferences.
- **A project's journal.** A chief of staff keeps one journal per project, `abbot-<id>.<project>`,
  so a wake for "admin redesign" loads only that project's tail. The dot keeps the name apart from
  another abbot's: abbot `a`'s project `b-c` and abbot `a-b`'s journal never meet.

### Caps

An abbot's caps count every task with its label, so a worker it started spends from its
abbot's budget. Four caps, from the narrowest:

| Cap | Counts | Past it |
| --- | ------ | ------- |
| `wake` | one wake's spend, as a trigger's `task` cap | The wake is held with the usual `raise` or `stop` ask |
| `workers` | its running workers | A new worker waits, with `waits: abbot lookout runs 2 workers` |
| `burn` | its spend over the last 60 minutes | The abbot pauses, with one ask (below) |
| `day` | its spend since the budget day started | New wakes and workers wait for the next budget day, with no ask |

**The breaker.** A daily cap alone can be spent in 20 minutes by a loop, before anyone wakes. The
`burn` cap catches the loop: past it, the daemon holds the abbot's lane, holds its queued workers,
and puts one ask on the desk:

```
Lookout spent 0.7% of the week in the last hour, over its 0.5% an hour. 4 wakes wait. Resume, or stay paused until 08:00?
```

`resume` releases the holds for the rest of the hour. `stay paused` keeps them until the time the
option names, then releases them by itself. Running workers carry on, as a run past any cap does.

**A percent of the week.** A Claude subscription bills no dollars per run, and a percent reading
cannot say which abbot used which point. So `day = "2%"` converts to dollars at admission: the
factory's priced spend over the last seven days, divided by the seven-day reading's rise over the
same days, gives dollars per point. The account's reading includes the person's own sessions,
which makes the rate smaller and the cap stricter, never looser. Without a reading, `day` and `burn`
need a dollar form, such as `day = 3.0`.

**On another machine.** The caps count from the state file of the runner that runs the abbot's
wakes, and only that runner holds the abbot by them. It posts the abbot's state, spend, workers and
wakes on the log, so a view-only machine shows its meters too, with the runner and the post's age
([runners.md](../daemon/runners.md#every-runners-abbots)).

**Quiet hours.** An abbot's lane takes a `when`, as any lane does. A trigger whose band is
`blocker` still wakes it at night. Every other wake waits for the lane's window, and costs nothing
while it waits.

### Workers

A worker is a task the abbot starts with `priory add` from a wake, with one of its `workflows`. The
daemon labels it `abbot=<id>` from the run that added it and refuses a workflow outside the list,
`--intervention` and `--auto-answer`. Its workers count against `workers` and against its `day` and
`burn` caps. Their asks reach the person, as any task's do: the abbot may not answer them unless a
trigger names it as `lead`, under the existing `hands-off` rules.

A chief of staff starts verifiers the same way: a worker with a review or verify workflow on another
worker's branch.

### What it may do

The abbot acts by kind of act, not by how sure it feels:

| Act | Examples | How |
| --- | -------- | --- |
| Internal and reversible | open or comment on a ticket, start a worker on a branch, write its journal | does it, through its agent's `permissions` |
| External or irreversible | post to the team channel, page someone, merge, touch production | an ask with a `command`; the command runs on the host once a person approves it |
| Unsure | triage's `ask` outcome, or a case its brief does not cover | an ask with options |
| A person verb | answer, dismiss, cancel, label, accept a memory | never: the guard denies them to every run |

The agent's `permissions` hold only the internal tools. An external act it cannot run it proposes as
a command ask, so a person sees the exact command before it runs. A `hands-off` lead never answers a
command ask, so no other agent approves it either.

### Messages

A message to an abbot is one more intake. `priory abbot say ID TEXT`, the panel's message box, and
the Claude Code plugin publish it on a built-in trigger, `abbot-<id>`, which starts a wake with the
text as its event. The wake replies with a new tool, `note(text)`, which adds one entry to the
abbot's journal of kind `said`, and the panel shows the exchange.

An abbot is in one of four states, and a message wakes it from each:

| State | Meaning | A message |
| ----- | ------- | --------- |
| Asleep | no wake works: none runs, or each waits on a person's ask or a wait | starts a wake |
| Awake | a wake works | queues behind it, or reaches it with `say` when the wake came from a message |
| Paused | its breaker tripped | starts a wake only once a person answers the breaker's ask |
| Retired | `priory abbot retire ID`: its triggers fire no more | starts a wake; the journal is kept |

A wake that asked a person does not keep its abbot awake, so a message gets its own wake and an
answer while the ask stays open. A message wake and another wake never work at once: each waits for
the other to end or to ask.

Retiring keeps the abbot addressable. It costs nothing, since no trigger fires and only a message
wake starts workers, and `priory abbot resume ID` turns its triggers back on.

### Projects

A chief of staff names its projects in its file:

```toml
[projects.admin-redesign]
name = "Admin redesign"
source = { linear = "PROJECT-ID" }   # or { label = "project=admin-redesign" }
goal = "The new admin shell behind a flag by January 15."
workers = 3                          # overrides the abbot's own, for this project
wake_at = "09:00"                    # its daily wake, 09:00 when unset
```

Its triggers filter on the project, such as a Linear trigger on that project's issues, and each
trigger that matches one project gives its wakes the label `project=<key>` too. A wake loads that
project's journal only. It keeps a `plan` document in that journal: the next issues in order, and
what each waits on. A schedule wakes it once a day per project, to start the next issue when a
worker slot is free. A worker asleep on a person's ask keeps its slot, so a project does not pile
up open issues while nobody answers. [abbots.md](../reference/abbots.md#projects) lists the keys
and the plan's shape.

### The lead as an abbot

The factory's lead takes requests from a person, starts tasks, reads their results and answers the
asks a person hands it. That is a chief of staff whose project is the factory itself, with a
person's messages and the tasks' results as its intakes. As an abbot it gains the caps, the
journal and the panel. The `hands-off` rules do not change: it still answers no irreversible ask
and no command ask.

### Its panel

One panel, `abbot`, at `/abbots/<id>`, with a rail item per abbot that shows its avatar and its
needs-you count. Two directions were drawn for this model: a control room and a conversation. A
person approved the control room, with a Control room | Conversation switch in its header, since an
unattended abbot is read more often than it is talked to. The Conversation view shows the abbot's
`note` replies and the person's messages in time order, beside its budget, workers and sources.
The Control room shows, from top to bottom:

1. **Header**: avatar, name, state ("Asleep since 04:31", "Paused by its breaker"), and a meter of
   today's spend against `day`, with the last hour against `burn`.
2. **Needs you**: its open asks and the asks of its workers, oldest first, options as buttons.
3. **Workers**: running and recently ended, each with its cost.
4. **Wakes**: the last wakes, each with its time, its source, what woke it, the triage verdict and
   its cost. A link opens the journal.
5. **Watching**: its triggers by source, with each one's last event.
6. **A message box** at the foot.

A chief of staff's panel adds a row of project tabs under the header, the project's goal and
progress, and its plan's next items.

`GET /api/abbots/{id}` gains `state`, `spend` (`{today, day, hour, burn}`), `workers`, `wakes` and,
for a chief of staff, `projects`.

On a view-only machine, such as the one a phone reads, the panel shows the newest status a runner
posted, and a line under the state, "From desktop, 2 min ago". Past 10 minutes the line takes
`--warn-text`, so a stale post reads as stale. With several runners posting, the one whose wakes
are newest wins.

## What changes in what is built

| Built in slice 1 | Keeps | Changes |
| ---------------- | ----- | ------- |
| `abbots/<name>.toml` | `name`, `avatar`, `description`, `agent`, `lane`, `triggers` | adds `workflows`, `caps`, `projects` and `compact_at` |
| `priory check` rules | trigger ownership, lane match, avatar rules, the Claude Code agent | the agent must be `per-task`, not `shared` |
| The lane and `abbot=<id>` label on its triggers' tasks | as built | workers get the label too |
| `priory abbots` and `GET /api/abbots/{id}` | `needs`, `closed`, `automations` | add `state`, `spend`, `workers`, `wakes`, `projects` |
| The avatar endpoint and its policy | as built | nothing |
| `examples/abbot/` | the folder | becomes the watcher Lookout on a Slack and a schedule trigger |

The first version's standing task, shared session and per-trigger journals are dropped.

## Slices

1. **The file, its label and its read endpoint.** Built.
2. **Wakes.** Built. The per-task agent rule, the abbot's journal with its digest and daily
   compaction, the triage step and its outcomes, and the `note` tool. Tests: a wake reads the
   digest and only the entries after it; an alert already in the journal starts no second triage.
3. **Caps.** Built. `wake`, `workers`, `day` in dollars and in percent, `burn` and its ask. Tests:
   a worker's spend counts against its abbot's `day`; a burst over `burn` holds the lane and puts
   one ask; `resume` releases it; `stay paused` releases it at the named time; a second burst
   puts no second ask; the ask outlives the abbot's tasks and a restart.
   Later: a wake into a kept process passes no abbot cap; abbots require per-task agents, so none
   reaches it today.
4. **Messages and states.** Built. The `abbot-<id>` trigger, `priory abbot say`, `retire` and
   `resume`. Tests: a message to a retired abbot starts a wake; a retired abbot's schedule fires
   nothing; a message while awake queues; a message while paused waits for the breaker's answer;
   a message is never deduped or ignored; resume turns the triggers back on; a wake queued
   before a retire is dropped; a waiting message holds new wakes; a message reaches a running
   wake once.
   Later: the 30-minute window a message wake stays asleep after its reply.
5. **The panel.** Built: the Control room's header with its state, since when or until when, and
   the meter of today's spend against `day` and the last hour's against `burn`; Needs you,
   Workers and Wakes with each one's cost, Closed and Watching; and the Conversation: its `note`
   replies, the person's messages, its open asks and the message box, which updates as journal
   entries move the state's revision. `GET /api/abbots/{id}` serves `state_since`,
   `state_until`, `workers` and `wakes`, priced by the spend book the caps count with.
   Built since: the runner's `priory.abbot.status` post, so a view-only machine serves the same
   state, spend, workers and wakes with `from`, and the Control room's "From" line. Tests: a post
   from runner A shows on view-only B with the same state, spend and wakes; a burst posts once in
   30 seconds; the newest wakes win between two runners; a post an older build ignored shows
   after an upgrade; a 15-minute-old post shows its age in `--warn-text`.
6. **Projects.** Built. `[projects]` and its `check` rules, the project label from a trigger's
   Linear project filter or its labels, the project's journal with its own digest and compaction,
   the `plan` document, the daily wake at `wake_at`, the project's `workers` slots, and the
   Control room's project tabs with `projects` on `GET /api/abbots/{id}`. Tests: a wake of a
   project reads only that project's journal; the daily wake starts one issue when a slot is free,
   and none while the project's `workers` is full; `check` refuses a project whose `workers`
   exceeds the abbot's.
   Later: the label from an event's Linear project when the trigger filters on none, and a
   message addressed to one project.
7. **The lead as an abbot.**

## Open questions

1. **When does the context reset?** Recommendation: on every wake, with the journal's digest and
   tail as the memory, and a 30-minute window for a conversation. A clock (daily, every 2 hours)
   would wipe a session in the middle of an incident and keep one alive while idle.
2. **How is the daily budget set?** Recommendation: a percent of the seven-day window, converted
   at the factory's own dollars per point, as above, with a dollar form when no reading exists. The
   `burn` breaker is the guard for the night; the daily cap alone is not.
3. **How does the breaker reset?** Recommendation: one ask, `resume` or `stay paused until`, and
   never by itself before a person answers. A breaker that resets each hour would let a loop spend
   one hour's cap every hour all night.
4. **Which acts need a person?** Recommendation: the table in [What it may do](#what-it-may-do),
   enforced by the agent's permissions and command asks, never by the model's confidence.
5. **What does retired mean?** Decided: triggers off, its daily compaction included, journal
   kept, still addressable by message.
6. **Where does a chief of staff's project come from?** Recommendation: a Linear project or a
   label first, since both already reach Priory through an intake; a free-text project waits for a
   person's use to show its shape.
7. **Should the lead become an abbot now?** Recommendation: last, after a watcher has run unattended
   for a week, since the lead's mistakes cost the most.
8. **Two directions for the panel.** Decided: the control room, with a switch to the conversation.
