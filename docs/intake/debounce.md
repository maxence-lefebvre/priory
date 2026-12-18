# Debounced triggers

Without `debounce`, each event a trigger matches publishes a task request. An alarm that fires four
times in an hour starts four tasks, and each one costs a run. A trigger with
[`[debounce]`](../reference/triggers.md#debounce) groups its events by a key and starts tasks only on
a group's edges: at once on its first event, once it closes, or both. Every source takes it, polled
or delivered by a webhook, except schedules and `priory request`.

## How a group opens, folds and closes

The intake builds the task request as it would without `debounce`, and runs the trigger's
[`pre` script](pre.md) on it first. Only a request the script keeps joins a group: a dropped event
neither opens nor extends one. The intake then reads the group key from the event: the trigger's
`debounce.key`, else the request's task key. An event whose key is missing starts its task at once.

| The event | With `leading` | With `trailing` | With `both` |
| --------- | -------------- | --------------- | ----------- |
| opens a group: no group of its key is open | starts a task at once | starts nothing yet | starts a task at once |
| arrives while the group is open | starts nothing | folds into the group | folds into the group |
| the group closes | starts nothing | starts one task from its latest event | starts one task from its latest event, if an event folded |

A group is open while its last event is less than `quiet` old and its first event is less than
`max_wait` old. So a burst of 5 alarms a minute apart, with `edges = "both"` and `quiet = "10m"`,
starts 2 tasks: one on the first alarm, and one 10 minutes after the fifth, which folded 4. A single
alarm starts 1. An alarm that keeps firing every 5 minutes starts a trailing task every `max_wait`,
1 hour by default, and the next alarm opens a new group.

The leading request carries `debounce = { group, edge = "leading", trailing }`, where `trailing`
says whether later events may fold into a trailing task. The trailing request is the one the
trigger and its script decided for the group's latest event, with `debounce = { group, edge =
"trailing", folded, latest }`. [events.md](../reference/events.md#factorytaskrequested) lists the fields.

The intake checks the groups once per poll, every 60 seconds. So a trailing task starts up to a
minute after its group closes, and the intake must run for it to start, even when only webhooks
deliver the trigger's events. An event that arrives after a group closed, and before that check,
first starts the closed group's trailing task, then opens a new group.

## Where the groups live

The groups are on the output, as one [`factory.intake.debounced`](../reference/events.md#factoryintakedebounced)
record per event a group took. The intake and the server, which publishes webhook deliveries, both
read the records back before they decide, under one lock file beside the log. So an event a webhook
delivers and an event a poll finds join the same group.

On the hub, the output is the log that [`[log]`](../reference/factory.md#log) names: the SQLite
file, or the Postgres database the runners share. The records survive a restart with it:

- A restart mid-window reads the open group back, and starts its trailing task once the group
  closes.
- A trailing request's id comes from the trigger and the group, so a second publish of it, after a
  restart or from a later poll, adds nothing to the log.
- A record's id comes from the trigger and the source event, so an event the intake dispatches
  again after a restart joins no group twice.
- A leading record holds its task request, so a stop between the record and the request publishes
  the request at the next check.

Each process reads the records of the last 7 days, at most 5,000 messages back, once, when it first
decides. It keeps the groups in memory, and before each later decision or check it reads only the
records past its cursor: those the other process wrote. On Postgres the query filters on the
record type, so only `factory.intake.debounced` rows cross the link. A factory without a debounced
trigger reads none of them and takes no lock.

So `max_wait` is at most `7d`. Each record copies the group's first time, last time and folded
count, so a busy group keeps them when its oldest records leave the window. A group that is still
open, or still owes its trailing task, outlives that window: once its newest record is more than
3.5 days or 2,500 messages back, the next check publishes a `carried` record that copies the whole
group.

On a Postgres log whose intake connects as a role of its own, rerun the SQL that
[`priory log intake-role ROLE`](../reference/factory.md#the-intakes-role) prints after an upgrade
that adds debounced triggers. A role made by an older version may not publish
`factory.intake.debounced`, and the intake stops with an error that names that command.

## With a `pre` script

The [`pre` script](pre.md) runs once on each event's request, before the event joins a group. A
dropped event joins no group, so noise neither swallows the real event that follows nor becomes
the trailing task's latest event. The record of each kept event holds the request the script
decided, and the trailing task starts from the latest one, so the script does not run again when
the group closes. A request the script holds on an ask joins its group as a kept one, and a
trailing task from it stays held on that ask.
