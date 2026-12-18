# Debounced triggers

Without `debounce`, each event a trigger matches publishes a task request. An alarm that fires four
times in an hour starts four tasks, and each one costs a run. A trigger with
[`[debounce]`](../reference/triggers.md#debounce) groups its events by a key and starts tasks only on
a group's edges: at once on its first event, once it closes, or both. Every source takes it, polled
or delivered by a webhook, except schedules and `priory request`.

## How a group opens, folds and closes

The intake builds the task request as it would without `debounce`, then reads the group key from
the event: the trigger's `debounce.key`, else the request's task key. An event whose key is missing
starts its task at once.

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
trigger builds from the group's latest event, with `debounce = { group, edge = "trailing", folded,
latest }`. [events.md](../reference/events.md#factorytaskrequested) lists the fields.

The intake checks the groups once per poll, every 60 seconds. So a trailing task starts up to a
minute after its group closes, and the intake must run for it to start, even when only webhooks
deliver the trigger's events.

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

The intake reads the records of the last 7 days, at most 5,000 messages back, so `max_wait` is at
most `7d`.

## With a `pre` script

The [`pre` script](pre.md) runs on each request a group starts: the leading one when its event
arrives, and the trailing one when the group closes. It does not run on a folded event. A script
that drops a leading request does not close its group, so the later events still fold into a
trailing request, which the script decides again.
