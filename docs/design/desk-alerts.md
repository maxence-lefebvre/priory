# Desk alerts

This page explains how the desk ranks, shows, repeats and acknowledges what needs a person, with
a model borrowed from bridge alert management on ships. A ship's bridge has the same problem as the
desk: many systems raise conditions, and one tired person must see the urgent one first and still
trust that nothing else was lost. It holds the model, the slices that build it, and the open questions
with a recommendation for each.

Status: partly built. Slices 1 to 14 are built: priorities, ranking, `next`, `priory ack`,
repeats, `priory quiet`, the `stall` row, the folds under the pause, a spend cap, a pool, the log
and a failing intake source, the aggregate of asks at one human step, and `priory handover`.
[desk.md](../daemon/desk.md) describes them. The server side of the web Desk's actions is built
too: held Seen and hand-over with an undo, take-back, bulk hand-over, quiet, overturn, each ask's
`lead_refusal`, and what returns from a fold ([serve-writes.md](../reference/serve-writes.md)).
The web Desk's bands, Seen and Quiet, slices 15 to 17, and its aggregates, folds and Hand to lead,
slices 18 to 20, are built: [DESIGN.md](../../DESIGN.md#desk) describes them. The dusk and night
palettes, slices 22 and 23, are not built.

An **alert** in this page is a desk item, a banner or a desk line, seen as a condition that needs a
person. The page keeps Priory's own words for each item, and uses "alert" only for the model.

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

What the later slices still borrow, from the full list the model used:

- **States, and what each priority asks of the operator** (7.3 to 7.5). An alarm and a warning
  are unacknowledged until a person acknowledges each one, and flash until then. Acknowledged,
  they show steady until the condition is rectified. A caution shows steady, needs no
  acknowledgement, and goes by itself once its condition is rectified.
- **Acknowledge and silence are different acts** (1.4, 7.3.5, 9.10). Silencing stops the sound
  for a while and leaves the alert unacknowledged, so an alarm still unacknowledged after 30 s
  sounds again. One action may silence everything; acknowledging is one alert at a time (9.9).
- **Day and night** (MSC.1/Circ.1609, appendix 4, table 2). Acknowledging an alert and silencing
  alerts each take a single operator action. Toggling day and night mode takes a simple operator
  action, which MSC.302(87) defines as at most two key presses. OpenBridge ships four palettes:
  bright, day, dusk and night.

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

Built: [desk.md](../daemon/desk.md#the-next-thing) lists each kind of item and its priority.

### How each priority shows, repeats and ends

Built: [desk.md](../daemon/desk.md#the-next-thing) ranks by priority,
[desk.md](../daemon/desk.md#acknowledge) acknowledges, [serve.md](../daemon/serve.md#repeats)
repeats and [desk.md](../daemon/desk.md#quiet) silences. For the web Desk's slices: an
unacknowledged alarm or warning is marked as new, and an acknowledged one shows steady, as
MSC.302(87) asks. A snoozed alarm still counts in the desk's count line.

### Responsibility transfer

Built: [tools.md](../daemon/tools.md#hand-an-ask-to-the-lead) describes `priory handover`. An alarm
never transfers: a failed task needs a person to decide whether to revive it.

### Aggregation: many similar asks as one row

Built: [desk.md](../daemon/desk.md#aggregates) describes the aggregate of asks at one human step.

### Suppression by a known cause

Built: [desk.md](../daemon/desk.md#pause), [spend.md](../daemon/spend.md),
[runs.md](../daemon/runs.md#keep-busy), [desk.md](../daemon/desk.md#the-logs-fold) and
[desk.md](../daemon/desk.md#waits-on-a-failing-source) describe each fold. The rules every fold
follows, and the web Desk's slice 19 must keep:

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
Design artifact that a person reviews, as AGENTS.md asks for any web view work. The palettes and the
web view's Appearance screen each come in their own slice.

## Trade-offs

- **One more action.** Acknowledge adds a tap that resolving already implies. It pays only for
  items a person cannot resolve at once, such as a failed task that waits for a fix. If people
  never acknowledge, repeats become noise, so the repeat time defaults long.
- **Repeats against calm.** The desk's design wants a quiet screen. A repeat every 30 minutes on an
  alarm costs more notifications. The alternative, no repeat, was the old behaviour, where an
  alarm seen and forgotten at night stays forgotten.
- **Suppression can hide a second fault.** A folded item could have a second cause. The rule that
  every folded item returns when its cause clears bounds the harm to the time the cause lasted.
- **Asks are warnings, not alarms.** An ask that opens a door can matter more than a failed lint
  task. Keeping it a warning keeps "alarm" meaning "stopped and broken", and its group still sorts
  it first among warnings.
- **Two words for hide.** Snooze and silence both make the desk quieter. The model keeps them apart:
  silence stops repeats for everything for an hour and hides nothing; snooze hides one item.

## Later slices

Each slice is one pull request. Every slice that changes the web view starts from a
Claude Design artifact that a person reviewed, before any code.

1. Built: the `priority` field. See [desk.md](../daemon/desk.md#the-next-thing).
2. Built: rank by priority. See [desk.md](../daemon/desk.md#the-next-thing).
3. Built: only alarms, warnings and to-dos can be `next`. See [desk.md](../daemon/desk.md#the-next-thing).
4. Built: `priory ack`. See [desk.md](../daemon/desk.md#acknowledge).
5. Built: repeats. See [serve.md](../daemon/serve.md#repeats).
6. Built: `priory quiet`. See [desk.md](../daemon/desk.md#quiet).
7. Built: the stall as a desk row. See [desk.md](../daemon/desk.md).
8. Built: the fold under the pause. See [desk.md](../daemon/desk.md#pause).
9. Built: the fold under a spend cap. See [spend.md](../daemon/spend.md).
10. Built: the fold under a pool. See [runs.md](../daemon/runs.md#keep-busy).
11. Built: the fold under a runner cut off from the log. See [desk.md](../daemon/desk.md#the-logs-fold).
12. Built: the fold under a failing intake source. See [desk.md](../daemon/desk.md#waits-on-a-failing-source).
13. Built: the aggregate of asks at one human step. See [desk.md](../daemon/desk.md#aggregates).
14. Built: `priory handover`. See [tools.md](../daemon/tools.md#hand-an-ask-to-the-lead).
15. Built: the web Desk's four bands, one per priority, with the ladder of counts and the first
    row's why. See [DESIGN.md](../../DESIGN.md#desk).
16. Built: the web Desk's Seen, `A`, held 5 s with an Undo. See [DESIGN.md](../../DESIGN.md#seen).
17. Built: the web Desk's Quiet 1 h, `Q`, and End quiet. See [DESIGN.md](../../DESIGN.md#quiet).
18. Built: the web Desk's group rows, `X` to unfold, and the group's page. See
    [DESIGN.md](../../DESIGN.md#groups-and-causes).
19. Built: the web Desk's cause rows in Limits, with what waits under each, what clears it and what
    came back. See [DESIGN.md](../../DESIGN.md#groups-and-causes).
20. Built: the web Desk's Hand to lead, `H`, the lead's page with a tick per ask, take-back, and
    While you were away. See [DESIGN.md](../../DESIGN.md#hand-to-lead).
21. Dropped. The Herdr Desk panel: Priory no longer ships Herdr panels.
22. Not built. Dusk and night palettes in `DESIGN.md` and `design/tokens/themes.css`, as values
    of `data-mode`. Needs a reviewed design first.
23. Not built. The web view's Appearance screen offers dusk and night, after slice 22. Needs a
    reviewed design first.
24. Dropped. Herdr uses the dusk and night palettes: Priory no longer ships Herdr panels.

## Open questions

1. Should the desk have an emergency alarm? Recommendation: no, until an item exists that cannot
   wait for the next look, such as a guard that saw a secret leave the machine.
2. Should dusk and night be modes or themes? Recommendation: modes, since a theme may change only
   colors and fonts and a person wants night in their own theme.
