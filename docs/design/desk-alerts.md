# Desk alerts

This page explains how the desk could rank, show, repeat and acknowledge what needs a person, with
a model borrowed from bridge alert management on ships. A ship's bridge has the same problem as the
desk: many systems raise conditions, and one tired person must see the urgent one first and still
trust that nothing else was lost. The page builds nothing. It holds the model, the slices that would
build it, and the open questions with a recommendation for each.

Status: slices 1 to 10 are built: each desk item carries its `priority`, the desk ranks by it,
only alarms, warnings and to-dos can be `next`, `priory ack` acknowledges one item at a time, an
unacknowledged alarm or ask notifies again, `priory quiet` silences every notification for a time,
a stalled queue is a desk row, and the pause, the spend caps and the pools fold what they hold.
Slice 11 is built: a runner cut off from its log folds its tasks that wait on the log.
Slice 12 is built: a failing intake source folds the timed-out waits on its events.
Slice 14 is built too: `priory handover` hands one ask to its task's lead.

An **alert** in this page is a desk item, a banner or a desk line, seen as a condition that needs a
person. The page keeps Priory's own words for each item, and uses "alert" only for the model.

## What existed when this note was written

### What reaches the desk

[desk.md](../daemon/desk.md) lists every item. Each kind, by where it reaches the desk:

- **Rows that rank.** `ask`, `delivery`, `blocked`, `failed`, `prompt`, `command`, `held`,
  `memory`, `memories`, `pattern`, `sweep`, `report`, `todo` and `retired`.
- **Rows that never rank.** `batch`, the `queue` rows, the `worktree` rows, and any snoozed item.
- **Lines before the rows** in `priory desk`: the pause, autopilot, each spend cap reached, each
  review limit that holds a task, the keep busy lines, one line per pool that is skipped, off or
  down, the stall banner while the queue is stalled, and the
  [intake banner](../daemon/desk.md#intake-banner). The intake banner also carries seven troubles
  of the daemon itself, such as an unreachable log or a long tick.
- **Count lines** for [unrouted events](../daemon/desk.md#unrouted-events), which never rank.
- **Since you looked**, the events after a person's last visit
  ([desk.md](../daemon/desk.md#visits-and-changed-marks)).

### How the desk ranks them

When this note was written, `urgency` gave each row a group, and `RANKS` ordered the groups.
`rank` sorted by group, then oldest first, and dropped snoozed items. The first ranked item was
the desk's `next`.

Slices 2 and 3 replaced this ranking. In `crates/priory-core/src/listing.rs`, `PRIORITY` now gives
each item its priority, and `ASKS` orders the asks inside the warnings. `rank` sorts by priority,
then by that order, then oldest first.

| Group | Kinds in it today |
| ----- | ----------------- |
| Alarms | `blocked`, `failed`, an `uncertain` `prompt` or `command`, and an unread `report` from `intake`, `landed wrong` or `stall` |
| Asks that open a door | an ask whose answer lets an irreversible step run, and an ask of a task that reviews a pull request |
| Plans | another ask at a human step |
| Other asks | every other ask |
| To-dos | each open `todo` |
| The rest | `delivery`, `held`, `memory`, `memories`, `pattern`, `sweep`, `retired`, and every other `report` |

"Alarm" is the only priority with a name. The other five groups have no name a person sees, and
twelve kinds of row share the last one. The banners and lines sit outside the ranking.

### How the desk tells a person

- A Web Push notification goes out once for a new ask, an ask asked again, a task that turns
  `blocked` or `failed`, every other alarm, a queue stall that lasted 5 minutes, and a spend cap
  reached ([serve.md](../daemon/serve.md#notifications)). It carries only a title.
- `[notify] desktop = true` runs `notify-send` once for each ask or alarm that becomes `next`
  (`crates/priory-core/src/notify.rs:20`). The `notified` table
  (`crates/priory-core/src/state.rs:1240`) records each item told, so nothing is told twice.
- Nothing repeated. An item that nobody answered stayed on the desk with no second notification
  and no change of rank. Slice 5 added repeats.

### What a person can do to an item

- **Resolve it.** Answer an ask, revive a failed task, release a hold, mark a report read, mark a
  to-do done, or accept or drop a memory. The item leaves the desk.
- **Snooze it.** `priory snooze` hides an `ask`, `blocked`, `failed` or `prompt` item until a time,
  or until something meaningful changes (`crates/priory-core/src/snooze.rs:75`,
  [desk.md](../daemon/desk.md#snooze)). A snoozed item neither ranks nor notifies.
- **Hand it over.** No person could. A `hands-off` task routes its asks to a lead agent before the
  person, by a fixed rule ([tools.md](../daemon/tools.md#hands-off)). The routed ask stays on the
  desk with a routed mark and sends no notification. A lead that does not answer gives the ask back
  as its next revision, which notifies. Slice 14 added `priory handover`.

No action means "I have seen this and own it" while the condition stays. Snooze hides the item;
every other action ends it.

### Grouping and suppression

Three rows already stand for many items: one `memories` row for every memory candidate, one
`batch` row for a going batch's held entries, and one `pattern` row for the tasks that stopped at
one step for one reason ([patterns.md](../daemon/patterns.md)). Nothing groups asks.

Before slices 8 and 9, nothing suppressed an item that a known cause explains: while the factory
was paused or a spend cap was reached, its line showed, and each queue row it held also showed its
own `waits: ` reason. Before slice 10, a pool off or down showed its line, and its waiting items
counted on no desk line. Before slice 11, a runner cut off from the log showed its banner line,
and the desk tied no other item to it.

### Palettes

[DESIGN.md](../../DESIGN.md#themes) has five themes, each in a light and a dark mode, chosen with
`data-theme` and `data-mode`. It has no dusk or night palette. Its Principle 2 already gives one
accent, `--wait`, only to what waits on a person.

## What bridge alert management says

These are the sources this note read, and what it takes from each. It quotes none of their text at
length and copies no asset.

- **IMO resolution MSC.302(87)**, the performance standards for bridge alert management (BAM),
  adopted 17 May 2010. Read from the IMO's public PDF.
- **IEC 62923-1:2018**, which turns MSC.302(87) into testable requirements. Read from its public
  preview: the introduction, the scope, the first definitions and the table of contents. The note
  cites no requirement from the parts the preview leaves out.
- **IEC 62923-2:2018**, alert and cluster identifiers. Read from its publisher's summary only, which
  says the identifiers help implement responsibility transfer.
- **IMO MSC.1/Circ.1609**, the guidelines for the standardization of user interface design for
  navigation equipment, called S-Mode. Read from the IMO's public PDF.
- **OpenBridge**, an open design system for maritime and industrial interfaces from the Ocean
  Industries Concept Lab at the Oslo School of Architecture and Design. Read: its website, its
  "Alerts, BAM & CAM" case page, and its public `openbridge-webcomponents` repository. The case
  page summarizes a Figma file, which this note did not read.

**Licenses.** The OpenBridge design guideline website is under the Apache License 2.0, per its
Terms of Service, and the OpenBridge name and logo need the school's permission. The
`openbridge-webcomponents` code is under AGPL 3.0 only, and each version or commit also becomes
available under Apache 2.0 180 days after it was first made public. A commercial license exists
for the time before that. Priory copies none of it: this note cites ideas, and any later slice
draws its own components. IEC standards are copyrighted and sold, so the note describes them in
its own words.

What the model borrows:

1. **Four priorities** (MSC.302(87) 6.1.1). An emergency alarm is immediate danger to life or the
   ship. An alarm needs immediate attention and action. A warning needs immediate attention but no
   immediate action: it is not hazardous yet, but may become so. A caution asks for awareness of a
   condition beyond the ordinary.
2. **States, and what each priority asks of the operator** (7.3 to 7.5). An alarm and a warning
   are unacknowledged until a person acknowledges each one, and flash until then. Acknowledged,
   they show steady until the condition is rectified. A caution shows steady, needs no
   acknowledgement, and goes by itself once its condition is rectified.
3. **Acknowledge and silence are different acts** (1.4, 7.3.5, 9.10). Silencing stops the sound
   for a while and leaves the alert unacknowledged, so an alarm still unacknowledged after 30 s
   sounds again. One action may silence everything; acknowledging is one alert at a time (9.9).
4. **Escalation** (6.2.2, 7.6.2). An unacknowledged warning repeats, or becomes an alarm, after a
   time that is at most 5 minutes.
5. **One alert per situation** (5.2), and **aggregation** (9.17). Only alerts of one priority
   combine. A person cannot acknowledge an aggregate, only its members. Each new member triggers
   the aggregate again, and no alert belongs to two aggregates.
6. **Order** (9.16). By default, alerts group by priority, then by the order in which they
   occurred.
7. **History** (9.18). An alert that ends stays in a history list with when it was raised,
   acknowledged and rectified.
8. **Responsibility transfer.** IEC 62923-1 has a clause of that name (6.9), whose text the
   preview leaves out. MSC.302(87) itself also names category C alerts, which the bridge sees but
   only another workplace, such as the engine room, can acknowledge (6.3.3).
9. **Day and night** (MSC.1/Circ.1609, appendix 4, table 2). Acknowledging an alert and silencing
   alerts each take a single operator action. Toggling day and night mode takes a simple operator
   action, which MSC.302(87) defines as at most two key presses. OpenBridge ships four palettes:
   bright, day, dusk and night.
10. **Alert standards as data.** OpenBridge's alert components take a standard as a tree: each
    priority lists the states it can be in, and each state sets its icon, its sort rank, its
    flashing and the actions it offers. The same components draw IEC 62923 and ANSI/ISA-18.2,
    which adds shelving and suppression by design as states of their own.

## The model

### Four priorities: alarm, warning, caution and info

The desk keeps BAM's three lower priorities, drops the emergency alarm, and adds info:

| Priority | Means for the desk | Example |
| -------- | ------------------ | ------- |
| Alarm | Work stopped, or its state is unknown, and only a person can move it | a failed task |
| Warning | Work waits on a person's decision, or a condition will stop work if it lasts | an ask |
| Caution | A condition limits the factory but needs no decision | the pause |
| Info | Something for a person to read or file, when they choose | a memory candidate |

No desk item is an emergency alarm: nothing Priory does puts a life or a ship at once in danger.
Keeping four levels with an unused top one would teach people to ignore the top of the scale.

Info is the variant. BAM has no level for "read when you like", because a bridge removes anything
that is not abnormal. The desk is also the person's inbox: to-dos and reports are not abnormal,
but a person still has to clear them. Info keeps them on the desk and below every caution.

Each kind of item, and where it goes:

| Item | Group today | Priority | Why it changes, when it does |
| ---- | ----------- | -------- | ---------------------------- |
| `blocked`, `failed` | Alarms | Alarm | |
| `prompt`, `command` (uncertain) | Alarms | Alarm | |
| `report` from `intake`, `landed wrong` or `stall` | Alarms | Alarm | |
| `base`, a red base branch that tasks wait on | Alarms | Alarm | |
| `delivery` | The rest | Alarm | An answer that never reached its session is work stopped as surely as a blocked task |
| Ask that opens a door, plan, other ask | Three ask groups | Warning | An agent asleep on an ask holds no process, so waiting costs time, not harm. The three groups stay as the order inside Warning |
| The stall banner | Not ranked | Warning, an alarm after 5 minutes | The 5 minutes is today's notification delay for a queue stall, and BAM's ceiling for escalation |
| `memory` held past an hour while others wait | The rest | Warning | It blocks other runs and will not clear by itself |
| `pattern` | The rest | Warning | Two or more tasks stopped for one reason; a third is likely |
| Spend cap reached | Not ranked | Warning | New runs wait until a person raises the cap or the window turns |
| `held`, `memory` waiting for room, `retired` | The rest | Caution | Each clears by itself when its condition ends |
| The pause, autopilot, a review limit, keep busy, a pool skipped, off or down | Not ranked | Caution | A person's own choice, or a limit working as set |
| The intake banner and the daemon's troubles | Not ranked | Caution, unless its report is an alarm | A failing poll is a caution until it posts its `intake` report, which stays an alarm |
| `todo`, `memories`, other `report`, `sweep` | To-dos, the rest | Info | |
| `batch`, `queue`, `worktree`, unrouted counts | Not ranked | Info, still never `next` | They ask for nothing |

### How each priority shows, repeats and ends

| | Alarm | Warning | Caution | Info |
| - | ----- | ------- | ------- | ---- |
| Ranks | first | after alarms | after warnings | last |
| Can be `next` | yes | yes | no | only a to-do |
| Notifies when it arrives | yes, as today | an ask, as today; the others no | no | no |
| Unacknowledged after the repeat time | notifies again | an ask notifies again once; the stall banner becomes an alarm | does not apply | does not apply |
| Acknowledged | shows steady, stops repeating | shows steady, stops repeating | needs none | needs none |
| Ends when | its condition clears: revived, cancelled, read | answered, or its condition clears | its condition clears, by itself | a person reads, files or completes it |

The order inside each priority stays as today, oldest first; once Acknowledge exists,
unacknowledged items come first. Inside
Warning, the three ask groups keep their order, so an ask that opens a door still comes before a
plan.

**Repeats.** BAM repeats an alarm after 30 s because the watch officer stands at the console. A
desk person reads a phone between other work, so a repeat every 30 s would be noise. The model
repeats an unacknowledged alarm after `[desk] repeat`, 30 minutes by default, and stops once it is
acknowledged. An ask repeats once at most: an agent that waits on it holds nothing. Each repeat is
a notification with the same title and the word "again", never a sound Priory makes.

**Acknowledge.** A new action, Acknowledge, records who saw the item and when, without resolving
it. The item stays where it is, drawn steady instead of marked as new, and stops repeating and
escalating. It is one item at a time, as MSC.302(87) 9.9 asks: a list of twenty unread alarms
should take twenty decisions, not one tap. Priory has no accounts, so "who" is the free-text person
that `priory seen` already takes.

**Silence.** The model keeps one "quiet for an hour" action that stops every repeat and
notification for a time, as BAM's single-action silence does. It acknowledges nothing: when the
hour ends, every unacknowledged alarm repeats once.

**Snooze stays.** Snooze hides one item, which BAM does not allow for an alarm on the bridge.
OpenBridge's ISA-18.2 standard calls the same act shelving. Snooze keeps its rules and its early
returns, and a snoozed alarm still counts in the desk's count line, so a person knows it is there.

**Resolve.** Resolving keeps today's actions. MSC.302(87) 9.18 asks for a history of every alert
with when it was raised, acknowledged and rectified; Priory's trace already records the raise and
the end of most items, and the acknowledgement would add a record.

### Responsibility transfer

Transfer means a person hands an item to an agent that answers in their place, and Priory records
that the person no longer owns it. Today the factory decides this ahead of time with `hands-off`.
The model adds the person's choice on one ask:

- **Hand to lead** on an ask sends it to the lead that its trigger names, exactly as `hands-off`
  routes it. The same rule as today decides which asks may go: never an ask that lets an
  irreversible step run, a human step that approves, an ask that runs a command, or Priory's own
  asks ([tools.md](../daemon/tools.md#hands-off)).
- While the lead holds it, the ask shows steady with the routed mark, does not repeat and is not
  `next`. The person can still answer first, as today.
- When the lead answers, the answer is recorded as the lead's, as today. When it gives up, the ask
  comes back to the person unacknowledged, with the reason, and notifies.
- An alarm never transfers. A failed task needs a person to decide whether to revive it, and an
  agent that answered in their place would hide the failure. The stall handler already acts
  before a stall becomes an alarm ([health.md](../daemon/health.md#stalls-and-the-handler)).
- A transfer between people is out of scope: Priory has no accounts, and every runner's desk is
  the same desk.

BAM's category C alert is the reverse case: the desk shows an item that only another place can
clear. Priory has one already: another runner's ask, which only that runner applies
([runners.md](../daemon/runners.md#answering-another-runners-ask)). The model gives it no new
behaviour.

### Aggregation: many similar asks as one row

Batches already show many entries as one row. The model adds one more aggregate, and gives every
aggregate BAM's rules:

- **Asks at one human step.** When two or more open asks wait at the same step of the same
  workflow, such as five plans at `approve-plan`, the desk shows one row: `5 plans wait at
  approve-plan`, oldest first inside it. Opening it lists each ask, and each is answered alone.
- **Same priority only.** An aggregate holds items of one priority. An irreversible ask never
  joins an aggregate of plans.
- **Members are acknowledged, not the aggregate.** The aggregate's state is its worst member's.
- **Each new member notifies once,** with the aggregate's title and its new count, in place of a
  notification per ask.
- **An item joins one aggregate at most.** A task in a pattern and a batch shows in the batch.

### Suppression by a known cause

MSC.302(87) 5.2 asks for one alert per situation. When the daemon knows why many items exist, the
model shows the cause and folds the items it explains under it:

| Cause | Its own priority | Items it folds |
| ----- | ---------------- | -------------- |
| The pause | Caution | tasks whose reason is `waits: priory is paused` |
| A spend cap reached | Warning | tasks that wait on that cap |
| A pool skipped, off or down | Caution | keep busy lines of that pool |
| A runner cut off from the log | Alarm | its tasks whose reason is `waits for its claim to reach the log` |
| An intake source that fails to poll | Alarm, from its report | waits on that source's events that time out while it fails |

Rules:

- A folded item stays on the desk under its cause, with its count, and is not lost. It does not
  rank, notify or repeat while the cause holds.
- Only a cause the daemon recorded can fold an item, matched on the item's stored reason or
  runner, never on its text.
- An ask is never folded: a cause can explain why work waits, never answer a question. The one
  exception is the daemon's own timeout ask of a wait on a failing source, such as
  `ci-timeout`: it asks only why no event came, which the failing source already answers.
- A cause folds only the items it produces. A run that started goes on while its runner is cut off
  from the log, and its hook events reach the local daemon
  ([runners.md](../daemon/runners.md#a-runner-cut-off-from-the-log)). So a `stall` report during
  a cut is almost always a real hang, and it stays a ranked alarm.
- When the cause clears, each folded item that is still there returns unacknowledged and notifies
  once. So a second fault hidden behind the first shows as soon as the first ends.

### Day, dusk and night palettes

Bridge consoles change palette with the light, so a screen read at night does not blind the person
reading it. OpenBridge has four palettes, and S-Mode makes the day and night switch one or two
actions away. A desk read from a phone in bed has the same need.

This is a later `DESIGN.md` change, not part of the model above. It would add `dusk` and `night` as
values of `data-mode` beside `system`, `light` and `dark`, so every theme gains them and no theme
changes its layout. `system` keeps following the device's light or dark setting. Night lowers the
luminance of every surface and keeps alarm color apart from wait color. It starts from a Claude
Design artifact that a person reviews, as AGENTS.md asks for any web view work. The palettes, the
web view's Appearance screen and Herdr each come in their own slice.

## What stays as it is

- One desk for every runner, oldest first inside a group, and one `next`.
- The ranking's order inside the warnings: the asks that open a door, then plans, then other asks.
  The model ranks alarms above the warnings, and cautions and info below them. The to-dos rank
  with the info items, last.
- Snooze, with every early return.
- Notifications carry a title only, never the question.
- Priory makes no sound. A phone or desktop sounds as its owner set it.
- `hands-off` and the lead's rules. The transfer reuses them.
- The `memories`, `batch` and `pattern` rows.

## Trade-offs

- **One more action.** Acknowledge adds a tap that resolving already implies. It pays only for
  items a person cannot resolve at once, such as a failed task that waits for a fix. If people
  never acknowledge, repeats become noise, so the repeat time defaults long.
- **Repeats against calm.** The desk's design wants a quiet screen. A repeat every 30 minutes on an
  alarm costs more notifications. The alternative, no repeat, is today's behaviour, where an
  alarm seen and forgotten at night stays forgotten.
- **Suppression can hide a second fault.** A folded item could have a second cause. The rule that
  every folded item returns when its cause clears bounds the harm to the time the cause lasted.
- **Asks are warnings, not alarms.** An ask that opens a door can matter more than a failed lint
  task. Keeping it a warning keeps "alarm" meaning "stopped and broken", and its group still sorts
  it first among warnings.
- **Two words for hide.** Snooze and silence both make the desk quieter. The model keeps them apart:
  silence stops repeats for everything for an hour and hides nothing; snooze hides one item.

## Later slices

Each slice is one pull request. Every slice that changes the web view or Herdr starts from a
Claude Design artifact that a person reviewed, before any code.

1. Built. The priority field: `priority` on every item of `priory desk --json` and
   `/api/desk`, with the priority the model gives its kind. `priory desk` prints the priority
   before the kind. The reference pages list it. Ranking, `next` and notifications stay as today,
   so `delivery`, `pattern` and a long `memory` grant still rank with the rest for now.
2. Built. Rank by priority: alarms, then warnings, cautions and info. This changes `next`:
   `delivery` ranks as an alarm and can come before an ask, and like every alarm it now sends a
   Web Push and, as `next`, a desktop notification. `pattern` and a long `memory` grant rank as
   warnings, after the asks.
3. Built. Only alarms, warnings and to-dos can be `next`. Today any ranked item can be `next`
   when nothing ranks above it, including `held`, `retired`, `memories` and `sweep`. After this
   slice they stay on the desk but are never `next`, so they never notify.
4. Built. Acknowledge: `priory ack KIND ID` and `POST /api/ack`, one item at a time, storing
   who and when, with `acknowledged_by` and `acknowledged_at` on the item and a trace record.
   Unacknowledged items sort first inside their priority. An item that ends and comes back, with
   a new `since` or, for an ask, a new revision, is unacknowledged again.
5. Built. Repeats: `[desk] repeat` in `factory.toml`, 30 minutes by default. The notifier
   sends again for an unacknowledged alarm, and once for an ask. See
   [serve.md](../daemon/serve.md#repeats).
6. Built. Quiet: `priory quiet --for DURATION` silences every repeat and notification until
   the time ends, and acknowledges nothing. Each unacknowledged alarm repeats once when it ends.
   `priory quiet --off` ends it early, and only a person runs either. See [desk.md](../daemon/desk.md#quiet).
7. Built. The stall as a desk item. Before it, a stall was a line before the rows, built from
   the `stalls` table, and its push was a separate push queue entry sent once after 5 minutes.
   Now a `stall` row stands on the desk while the queue is stalled, ranked as a warning. After 5
   minutes the row ranks as an alarm, and that alarm's push replaces the separate stall push,
   recorded so that a restart sends no second one. `priory desk` no longer prints the stall line.
   The web Desk and the Herdr Desk no longer draw `desk.banner` either, so a stall shows once.
   The field stays in the JSON for the Herdr Queue, which says why the waiting task waits.
8. Built. Suppression by the pause: tasks whose reason is `waits: priory is paused` fold under
   the pause line, with a test that they return when the pause ends.
9. Built. Suppression by a spend cap: tasks that wait on a reached cap fold under it, with a
   test that they return when the cap clears.
10. Built. Suppression by a pool: keep busy lines of a pool that is skipped, off or down fold
    under its pool line, with a test that they return when the pool comes back.
11. Built. Suppression by a runner cut off from the log: that runner's tasks that wait on the
    log fold under its banner line, with a test that they return when the runner reconnects. Its
    runs' `stall` reports do not fold, since a cut does not stop a started run. See
    [desk.md](../daemon/desk.md#the-logs-fold).
12. Built. Suppression by an intake source: the `ci-timeout` and `red-base-timeout` asks of the
    gates on a repository that no intake polls cleanly, and that failed since the gate's wait
    started, fold under the failing intake's `github` report and send no push, with a test that they return when the source polls again. See
    [desk.md](../daemon/desk.md#waits-on-a-failing-source).
13. Built. An aggregate of the asks at one human step, with one notification per new member:
    `aggregates` in `priory desk --json` and `/api/desk`, and one `aggregate` row in
    `priory desk` in place of its members, listing each member's id and question. A new member's
    push carries the aggregate's title, count and task. An ask only a person answers, such as an
    irreversible one, stays its own row. Members still repeat one by one, and another runner's asks join none, since their
    posted data has no workflow. See [desk.md](../daemon/desk.md#aggregates).
14. Built. Hand to lead: `priory handover ASK` and `POST /api/asks/{id}/handover`, under the
    `hands-off` rules. See [tools.md](../daemon/tools.md#hand-an-ask-to-the-lead). A routed ask
    can still be `next`, as under `hands-off`.
15. Not built. The web Desk shows each row's priority. Needs a reviewed design first.
16. Not built. The web Desk's Acknowledge action, after slice 4. Needs a reviewed design first.
17. Not built. The web Desk's Quiet for an hour action, after slice 6. Needs a reviewed design
    first.
18. Not built. The web Desk's aggregate rows, after slice 13. Needs a reviewed design first.
19. Not built. The web Desk's folded items under their cause, after slice 8. Needs a reviewed
    design first.
20. Not built. The web Desk's Hand to lead action, after slice 14. Needs a reviewed design first.
21. Not built. The Herdr Desk panel: slices 15 to 20 fitted to a pane, as one pull request per
    feature. Needs a reviewed design first.
22. Not built. Dusk and night palettes in `DESIGN.md` and `design/tokens/themes.css`, as values
    of `data-mode`. Needs a reviewed design first.
23. Not built. The web view's Appearance screen offers dusk and night, after slice 22. Needs a
    reviewed design first.
24. Not built. Herdr uses the dusk and night palettes, after slice 22. Needs a reviewed design
    first.

## Open questions

1. How long should `[desk] repeat` be by default? Recommendation: 30 minutes for alarms and one
   repeat for asks, since a person on a phone reads in bursts. A shorter time belongs to a factory
   that sets it.
2. Should an ask that opens a door be an alarm? Recommendation: no. It stays the first warning, so
   "alarm" keeps meaning "work stopped". Revisit if people miss such asks.
3. Should the desk have an emergency alarm? Recommendation: no, until an item exists that cannot
   wait for the next look, such as a guard that saw a secret leave the machine.
4. Who acknowledges, with no accounts? Recommendation: the person name `priory seen` takes, `me`
   by default, so one person's acknowledgement shows on every device.
5. Should a person be able to hand an alarm to an agent? Recommendation: no, as above. A lead that
   revives failed tasks would hide the failures this model exists to show.
6. Should dusk and night be modes or themes? Recommendation: modes, since a theme may change only
   colors and fonts and a person wants night in their own theme.
