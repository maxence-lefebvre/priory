# Reports and picks

A workflow writes a report for a person: ordered sections of rows, such as a morning dossier. A row
can carry a pick, a choice the person makes. Priory keeps the latest report of each task, with a
revision, so a workflow that runs each morning in a new task leaves one report per morning.

This report is not `priory report --workflow`, which sums trace records ([trace.md](trace.md)), nor
a report line that `priory post` puts on the desk ([desk.md](desk.md)). [cli.md](../reference/cli.md)
lists the `priory report` verbs, and [serve.md](../reference/serve.md#report) the report's JSON.
In a factory of several runners, every machine shows every runner's reports and takes picks and
comments on them, as [runners.md](runners.md#every-runners-reports) explains.

## Write a report

An agent step calls the `report` tool
([tools.md](../reference/tools.md#reportdate-since-greeting-sections-links)). A code step or a script
runs `priory report put TASK FILE`, or `-` for stdin. `docs/schemas/report.json` is the JSON Schema
of the shape. A short example:

```json
{
  "date": "2026-11-20",
  "since": "2026-11-19T18:00:00+01:00",
  "greeting": "Good morning",
  "sections": [
    {
      "id": "errors",
      "title": "Errors",
      "rows": [
        {
          "id": "err-101",
          "key": "ERR-101",
          "text": "Release build pauses on a breakpoint",
          "pick": {
            "id": "2026-11-20_errors_err-101",
            "options": ["Take", "Later", "Drop"],
            "recommended": "Take"
          }
        }
      ]
    }
  ]
}
```

Priory checks the shape first and refuses a bad one with the reason, storing nothing. It refuses:

- a missing required field, an unknown field or a field of the wrong type;
- a `date` that is not a date, or a `since` that is not an RFC 3339 instant;
- two sections or two picks with one id, or a pick id that another task's report holds, so a pick
  id names one report;
- a pick that keeps a choice its new options drop;
- a pick with no options, or whose `recommended`, `requests` or `asks` key is not one of its
  options, or an option that both requests a task and acts on an ask;
- a row whose `comments` is not empty: Priory fills it with the row's threads.

Each write replaces the task's report and raises its revision by one. A write keeps the choice
already made on each pick, by pick id, whatever `chosen` it carries, and keeps its `applied` when
the write leaves `applied` empty.

## Who wrote a report, and its series

Each report carries its `writer`, its `series` and its counts, in `priory report list` and in a
report read in full. The list reads them from a head that each write keeps, never from the reports
themselves, so a list of a thousand reports parses none of them.

- **`writer`.** The abbot that wrote it, by its id and name, then its task's trigger, the trigger's
  `source` (such as `schedule`, or `cli` for a request by hand) and its workflow. The abbot is the
  task's `abbot` label, or the abbot that owns the task's trigger. A report with no abbot has a null
  `abbot`: a schedule, a script or a one-off task writes many. Priory never guesses one.
- **`series`.** A name that every report of one job carries, day after day:
  - a task a trigger started: `trigger/<trigger>`, such as `trigger/morning`;
  - a request by hand whose key holds a date: `cli/<workflow>/<key>`, with each `YYYY-MM-DD` of the
    key as `*`, such as `cli/digest/cli:digest-*`;
  - any other request by hand: null, since it is a one-off.

  Trigger names are unique in a factory, and the two prefixes never meet, so two jobs never share a
  series.
- **`picks`.** `open`, the picks with no choice yet, and `total`. **`comments_open`** counts the
  unresolved threads on the rows the report shows.

A report read in full also carries `older` and `newer`: the task of the report before and after it
in its series, by `date` and then by when it was written, on any runner, or null. A missing day
leaves no gap: the report before it is the one of the day before that.

The report's first write takes its writer and series from the factory as it is then, and later
writes keep them. So a renamed trigger, or an abbot renamed or given another trigger, leaves the
reports already written where they were. A report written before Priory kept heads has a writer
from its task alone: its abbot has no `name` and its trigger no `source`, and a request by hand has
no series. A report that a release before this one writes first has no writer and no series.

`priory report list --series SERIES` and `--abbot ABBOT`, or `GET /api/reports?series=&abbot=`,
keep the reports of one series or one abbot. Each pick and each comment verb raises the report's
revision, so the list's `revision` moves with its counts on every machine that shows the report.

## Read one report of a series

`priory report show --series SERIES` prints the newest report of the series, by `date` and then by
when it was written, on any runner. With `--date YYYY-MM-DD`, it prints the report of that date.
When a date has several reports, such as after a run written again by hand, it prints the last one
written, and its `on_date` says how many there are. When the date has none, the command exits 1
and names the nearest dates of the series before and after it, such as `the nearest are 2026-11-16
before and none after`. [Comparing a report with last week's](../comparing-a-report-with-last-week.md)
shows an agent that reads the same weekday of last week.

## Runs that wrote no report

With a series, `priory report list --json` and `GET /api/reports?series=` also carry `missing`:
the runs of the series that wrote no report, newest date first. It is a key of its own beside
`reports`, so a reader of `reports` sees the same list as before. A list without a series has no
`missing`. Each run has its `date`, its `task` when it has one, its `runner` for another runner's
task, and its `reason`.

Priory finds these runs in what it already records, and never infers a run from a schedule's
settings:

- **A task of this machine** of the series that ended `failed` (`failed: <reason>`), `dropped`
  (`dropped: <reason>`), or `done` with no report (`no report`). Its date is its request's `due`
  day, in the trigger's zone, else the first date of its key, else the day it was created, in
  UTC. A task still running is never missing.
- **A schedule firing that started no task**, from its `schedule.fired` entry in the inbox and the
  request routed after it: `late`, `skipped: <reason>`, `dropped` by the intake model or a person,
  `retired`, `ignored`, or `dropped by its pre script: <reason>`. A firing coalesced into a task,
  or whose `pre` script still runs, is not missing. Its date is the request's `due` day, else the
  slot's day in UTC.
- **Another runner's task** of the series, from its claim and the outcome its `ended` hold carried
  ([runners.md](runners.md#holds-and-leases)): `failed`, `dropped by its workflow`, `dropped by a
  person`, or `done` with no report from that runner. A task given to another runner is not
  missing. Its `task` is `<runner>:<key>`.

The inbox keeps every `schedule.fired` entry and task request, so firings are known back to the
first message this state database read. A day on which the schedule does not fire has no entry,
so it is never missing.

These runs are not covered:

- A slot the intake never published. After the intake was down, only the latest missed slot fires,
  and an intake that skips a `late` firing only logs it.
- A schedule trigger with a fixed `key`: every firing names one task, whose report each write
  replaces. Its firings' requests carry that key as their subject, which the list does not read.
- Another runner's run that sent no `ended` hold, such as one on a release before outcomes, or a
  firing that only that runner's intake skipped.
- A report whose `date` its writer set to another day than its run's: the list compares no dates.

## Pick an option

`priory report pick PICK OPTION --expected REVISION`, or `POST /api/reports/pick` from the web
view, records `OPTION` as the pick's `chosen`. The daemon refuses the pick when:

- `REVISION` is older than the report's last write by its agent, or newer than the report;
- the pick already has a choice and the report is at another revision than `REVISION`, since
  someone may have picked it after the person read it;
- the pick's choice is already `OPTION`, or the workflow already applied its choice (`applied` is
  set): an applied choice stands;
- `OPTION` is not one of the pick's options.

Every pick and comment raises the report's revision, and a person can pick open rows one after
another with the revision they read, until the agent writes the report again.

A plain option tells the report's agent with one line, as `priory say` does: the line is its next
prompt, and it wakes an asleep task. The daemon types none of the task's prompts until 5 seconds
after its last pick, so picks made in a row reach the agent as one prompt. The pick is refused, and
nothing is recorded, when `say` would refuse the line: the task is done, failed or dropped, or its
step is one no agent runs. A task with no run yet keeps the line for its first run.

```text
The person picked Take on 2026-11-20_errors_err-101 in your report: apply it, then write the report again with the pick's applied filled.
```

The workflow applies the choice and writes the report again with `applied` set. Until then, a
person can change the choice at the report's current revision, and the line says `changed their
pick ... from Take to Later: apply Later instead`. When the agent writes `applied` for the old
choice after a change, the choice stands with that text until the change's line reaches the agent
and it writes the report again.

An option that requests a task or acts on an ask fills `applied` at once, so that choice cannot
change. A first pick of such an option wakes no task. A change to one tells the agent not to apply
the first choice.

## Comment on a row

A person comments on a row to direct the report's agent. A comment starts a thread, and replies
follow in it:

```sh
priory report comment ROW --expected REVISION TEXT
priory report reply COMMENT TEXT
priory report resolve COMMENT
priory report reopen COMMENT
```

`ROW` is the row's `id`, or its `key`: a row without an `id` takes no comments. The daemon takes
the report written last among those with a row of that id, or else of that key. `COMMENT` is a
comment's number, a thread's or a reply's, and each verb acts on its thread. Each verb raises the
report's revision. The daemon refuses a comment at another revision than `REVISION`, a reply in a
resolved thread, and a comment or reply that `priory say` would refuse.

A comment or a reply wakes the report's task with one line, as `priory say` does, unless the
report's own agent wrote it. The daemon knows its agent by `PRIORY_SESSION` when it names a live
run of that task. That agent's replies, and every resolve and reopen, wake nothing.

```text
The person commented on row err-101 in your report (reply with `priory report reply 1 TEXT`): Check the release branch first
```

`priory report show --json` lists each row's threads in `comments`, oldest first. `author` is
`agent` for the report's own agent and `person` for anyone else. Rows that share an id, in two
sections, share their threads. Threads stay with their row id across writes: a write that drops the
row hides its threads, and a write that brings it back shows them again.

## Request a task from a pick

A pick's `requests` maps an option to a task request, with the fields of `priory request`
([docs/intake/cli.md](../intake/cli.md)):

```json
"requests": {
  "Take": { "workflow": "fix", "key": "ERR-101", "text": "Fix the pause", "repo": "owner/repo" }
}
```

In one transaction, picking that option records the choice, sets `applied` to `requested` and a
summary of the request, and keeps the request as a pending dispatch. The daemon then publishes it,
as `priory request` does. Its ids hold the pick's id, so a later pick of the same key and text
requests another task, and publishing one pick twice adds nothing.

When the publish fails, the pick stays recorded and `priory report pick` exits with the error. The
daemon publishes every pending dispatch again when it starts, and once its log answers again, at
most every 10 seconds while a publish keeps failing. So a lost log or a crash after the choice never
loses its task, and a crash before it never requests one.

## Act on an ask from a pick

A pick's `asks` maps an option to an act on an open ask, named by the id that `priory asks` lists:

```json
"asks": {
  "Dismiss ask": { "act": "dismiss", "ask": "deploy.merge-order" },
  "Not today": { "act": "snooze", "ask": "deploy.merge-order", "until": "2026-11-24T06:00:00Z" }
}
```

`dismiss` closes the ask with no answer, as `priory dismiss` does. `snooze` hides it from the desk
until `until`, as `priory snooze` does, or until the next 06:00 UTC when `until` has passed. In one
transaction, picking that option applies the act, records the choice and sets `applied` to
`dismissed` or `snoozed until <until>`. The act lands even while the report's agent is busy or
asleep. The pick is refused, and nothing is recorded, when the act is refused: the ask is not open,
or a step's ask or a hold's ask takes no dismissal.
