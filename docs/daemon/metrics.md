# Metrics

Priory can send its own health as OpenTelemetry metrics, beside the spans of
[the trace export](trace.md#opentelemetry-export). Spans say what a task did after its step ends.
Metrics say how each Priory process is doing every interval, what the factory's work looks like,
and why tasks wait for room. [The metrics reference](../reference/metrics.md) lists every metric,
and [How to send metrics to an OpenTelemetry backend](../sending-metrics.md) sets up a backend and
alerts.

## Switching it on

Metrics go to the same endpoint as spans, at `<otlp>/v1/metrics`, with the same headers. They are
off until [`[telemetry] metrics`](../reference/factory.md#telemetry) names the groups to send.

`PRIORY_METRICS` replaces `metrics` for one process, as a comma-separated list such as `process,log`,
or `none`. A person turns metrics on or off for one daemon while chasing a problem, without editing
the factory every runner shares. A process refuses to start when the variable names an unknown
group.

## Which process sends what

The daemon, the intake and `priory serve` each send their own requests, from a thread of their own.
Each sends its first request when it starts, then one every `metrics_every`. The daemon starts
sending once it migrated the state, so no request reads the state before its migration. `--once`
sends no metrics. A daemon with `[serve]` runs its server inside itself, so its server requests
count in the daemon's tick.

Each process sends only the groups it owns, as [the reference](../reference/metrics.md#groups)
lists, and skips the others that `metrics` names. Each process sends its own part of `intake`: the
intake its polls, and the process whose server takes webhooks its deliveries.

`service.name` is `priory` on every request, as on spans, so a backend joins both. No data point
carries a task, run, ask or key id: per-task detail lives in spans.

## The process group

The process group says how the process itself is doing: its loop's tick, its memory, its CPU time
and its uptime. `PRIORY_PROC` names another folder for `/proc`, as it does for
[the room check](room.md), and on macOS without it `ps` reads them (see
[room.md](room.md#on-macos)). A process that cannot read its own use logs it once and sends the
rest.

The tick is a gauge of three statistics over the interval, not a histogram. `max` shows the one
slow clone that held the daemon's thread for 40 seconds, which a backend's p95 from buckets would
hide. Counters and histograms are cumulative from the process's start, so a restart reads as a
reset.

## The log group

The log group says whether the daemon reaches its log, and what waits while it does not. It shows a
runner cut off from the log for an hour ([runners.md](runners.md#a-runner-cut-off-from-the-log))
as a history, where the desk's banner shows only the moment.

- **The probe.** The daemon times the first read of its log in each tick. While the log does not
  answer, the daemon tries again after 2 seconds, then twice as long each time up to a minute, so a
  long cut adds a probe a minute.
- **The backlog.** Once a tick reaches the log, the daemon asks it how many messages wait past each
  consumer's cursor on `factory.intake`. A runner sees another runner's backlog grow while that one
  is cut off. A daemon that cannot reach its log sends no backlog.
- **The leases.** Each runner's lease age is in log time, as leases are compared
  ([runners.md](runners.md#holds-and-leases)). A cut-off runner's age climbs on the other runners,
  and past 1800 seconds its waiting tasks can move. On the cut-off runner itself, log time stops, so
  the ages hold still.
- **The connection.** On Postgres, a call that hangs holds the log's one connection until its
  timeout, which the connection wait shows.

## The runs group

The runs group says how long a run takes to reach its harness's `SessionStart`, which starts hang,
and how long each part of a worktree's start takes.

- **The start.** A run that ends before any `SessionStart`, on the trust dialog, after its window
  with none, or because its harness exited, counts as `error`
  ([sessions.md](sessions.md#trusting-the-worktrees-and-the-clone)). A run that carries its process
  into the next step has no start.
- **The hung start.** A start that hangs on a dialog the screen check does not know climbs to its
  window every time: 60 seconds, 180 with recorded trust, or 600 while direnv loads.
- **The worktree.** The clone, the fetch and the checkout run on the daemon's thread, so a slow one
  also shows in the tick's `max`. The recipes are those of [runs.md](runs.md#recipes).

The daemon reads the starts and the recipes from the state file, and counts those that ended since
it started, so a restart counts again from zero.

## The intake group

The intake group says whether the intake keeps up with its sources, and whether webhooks arrive.

- **The events.** A poll and a webhook can both report one change. The second writer counts it as
  `duplicate` ([webhooks.md](../intake/webhooks.md#duplicates)). A poll that reads its own event
  again, as a schedule's slot or a watched Slack thread's replies, counts nothing.
- **The missed webhooks.** `priory.intake.poll.missed` counts the events a poll published for a
  source whose webhook the factory takes. A factory that opened its server to GitHub expects it near
  zero. A rising count says deliveries stopped, and the poll caught them up to a minute late. A
  change that a poll reads in the second before its delivery arrives counts too.
- **The poll age** is read from the state, as the desk's [intake banner](desk.md#intake-banner)
  reads it.

To count its publishes, the process reads the newest message on `factory.intake` before each one,
and the stored message when the log already held its id.

## The work group

The work group says what the factory does, not how its processes feel. The daemon reads it from the
state file each interval, with the queries its desk and reports use. The asks count as the desk
lists them, less the snoozed ones. Ended tasks count in spans, not here.

The attention per merge is the `per merge` column of
[`priory report attention`](trace.md#attention) over its default window. It costs a query over the
week's acts and asks, so the daemon reads it at its first interval and once every 10 intervals
after. The tokens and cost count the records the daemon appended since it started, as
[`priory costs`](trace.md#costs) reads them, so a restart starts both counters again. The spend
headroom of each [spend cap](spend.md) goes below 0 past the cap.

## The room group

The room group says why tasks wait: the machine against the ceilings of [the room check](room.md),
the memory gate's grants, and the tasks waiting for room by cause.

- **The measurement.** The daemon sends what its admission check last measured in the tick. When no
  task reached that check, it measures once per request, so on an idle runner the values are up to
  one `metrics_every` old. A daemon whose tick hangs sends none, rather than old ones.
- **The tasks waiting.** The tasks behind the queue's head count under what the head lacks, though
  some would fit alone. A task that waits for disk to add back its worktree counts as `disk`. A task
  that a pause, a lane, a spend cap or a shared agent holds counts nowhere.
- **The promises.** The promised memory and the grants' memory add up to what the room check
  subtracts. Disk that runs promised is not sent, so a task can wait for disk while the free disk is
  above the floor.

## The cap

A process counts the points it sent over the last minute. When the next request would go past
`metrics_cap`, it drops gauges first, then histograms, then counters, each from the group with most
of that kind, until the request fits. A cumulative counter or histogram carries its total in its
next point, so a dropped one loses a minute's resolution, not counts. `priory.metrics.dropped`
counts each dropped point, and the cap never drops it.

## A failed send

A request that the endpoint refuses with a status other than 2xx, or that gets no answer, is not
retried: its counters arrive with their totals in the next request. It counts in
`priory.metrics.dropped` with `kind = send`, and the process logs it once per error text.
[The reference](../reference/metrics.md#errors) lists the log lines.

`curl` sends each request, as it does spans, and gives up after `command_timeout`. The request body
goes to `metrics-<service>.json` in Priory home, and the header lines to `otlp-headers-<service>`,
readable by its user only.

Priory writes the OTLP JSON itself, as it does for spans, with no OpenTelemetry crate. The metrics
are a few dozen instruments with bounded attributes, sampled at an interval, and the cap's drop
order is Priory's own rule. The Rust SDK would add a second HTTP client and a pre-1.0 API for an
aggregation problem Priory does not have.

## What stays out

- **Spans.** Spans are durable: each comes from a trace record and is sent again until the
  endpoint accepts it. Metrics are samples, lost when a send fails. Step counts, outcomes and
  per-task durations stay in spans, and no metric repeats them.
- **Per-task attributes**, so the number of series stays bounded by the factory's workflows,
  agents, models, lanes, sources and runners.
- **Exemplars** that point a histogram's bucket at a span: a run's start has no span until its step
  ends.
- **A Prometheus endpoint.** It would need the server and its token. A collector turns OTLP into
  Prometheus.
- **The harness's own metrics.** Claude Code exports its own with `CLAUDE_CODE_ENABLE_TELEMETRY`.
- **Logs** as an OpenTelemetry signal, and **a metrics panel** in the web view. The daemon's stderr
  stays its log, the desk's banners say what needs a person now, and a backend draws the history.

## Open questions

- **A metrics endpoint of its own.** Some backends take traces and metrics at different URLs or
  keys. One `otlp` serves both until a person needs two.
