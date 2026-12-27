# `pre` scripts

A trigger's `pre` script runs on each event the trigger matches, before the task request is
published. It can let the request through, change some of its fields, hold it until a person
answers, or drop it. The script is
code a person wrote and merged into the factory, so a filter that code can decide needs no model.
Its keys are in [triggers.md](../reference/triggers.md#pre). To write one, follow
[How to filter and enrich events with a script](../filtering-and-enriching-events.md).

## What the script gets

Priory execs `argv` as the trigger file lists it, never through a shell, in the factory folder.
Its stdin is one JSON object, then end of file:

```json
{
  "event": { "id": "...", "type": "sentry.issue.created", "subject": "PYTHON-Y", "time": "...", "data": {} },
  "request": { "workflow": "bug-investigation", "key": "sentry:4812", "band": "today", "lane": null,
               "trigger": "sentry-api" }
}
```

`event` is the source event as the log holds it (see [events.md](../reference/events.md)).
`request` is the request the trigger built.

No field of an event or request is ever put in an argument, an environment variable or a shell
line. An issue title that holds `$(...)` reaches the script as bytes of a JSON string. What the
script prints is still untrusted text: it was computed from an event an outsider wrote, and it
reaches an agent's prompt as the event's own text does.

The environment holds only `PATH`, `LANG` and `HOME`, copied from the process that runs the
script, `PRIORY_FACTORY`, the factory folder, `PRIORY_TRIGGER`, the trigger's name, and the
variables `env` names. A variable the process lacks is left out.

## What its exit decides

| The script | The request |
| ---------- | ----------- |
| exits 0 and prints nothing | is published unchanged |
| exits 0 and prints a JSON object | is published with the object's fields applied |
| exits 1 | is dropped. Its first line on stdout, if any, is the reason |
| exits 3 | is published held, with an ask to a person. See [Asking a person](#asking-a-person) |
| exits with another code, is killed, runs past its timeout, cannot start, or prints what the rules below refuse | failed: see [When it fails](#when-it-fails) |

A trigger with [`decision = "intake"`](../reference/triggers.md#keys-every-trigger-takes) can also
have a decision model drop a request the script passed, or set its band, when the model is sure.
It never overrides a band or an ask the script set. See
[decisions.md](../daemon/decisions.md#intake).

A drop withholds the task request only. The source event is still published, so an event about an
existing task still reaches it.

The object may hold these fields, each a string. Any other field fails the script.

| Field | Effect | Checked |
| ----- | ------ | ------- |
| `title` | the task's title, in place of the event's | one line, at most 200 characters |
| `text` | the task's request text, in place of the event's | at most 16 KiB |
| `context` | text the task reads after its request, under a line that names the script | at most 16 KiB |
| `band` | the task's band | one of the factory's bands |
| `lane` | the task's lane | `<team>/<theme>` |
| `key` | which events are the same work | Priory adds the source's scope: `fp-7` from a Sentry trigger becomes `sentry:fp-7` |

The scope means a script cannot name another source's task. `github:owner/name#42` printed by a
Sentry trigger's script becomes `sentry:github:owner/name#42`, which no GitHub event reaches.

A GitHub, Linear or Slack event names its own issue, pull request or thread, not the printed key.
So the task the request creates or joins also subscribes to the resource the trigger named before
the script ran, such as `github:owner/name#43` or `linear:ENG-12`. Each merged issue's comments,
edits and closes still reach the task (see [routing.md](../daemon/routing.md#resources-what-a-task-owns)).

A script cannot change the workflow, the trigger, the repository, a hold or `intervention`.
`priory check` reads those from files to say which paths reach an irreversible step and who
answers asks.

A task reads `title` and `text` in place of its source event's: its first prompt shows the source
event with them, and `priory search` and the task's title use them. `context` follows the source
event in the first prompt, under `Context from the trigger's pre script <argv[0]>:`.

## Asking a person

A script that exits 3 lets the request through held, with an ask to a person, for the events code
cannot decide alone. Its stdout is either a JSON object or plain text:

- A JSON object may hold `reason`, the ask's question, beside any field of the table above. Those
  fields apply as they do on exit 0, and are checked the same way.
- Other text gives its first line as the question, as exit 1 does. A line that starts with `{` but
  is not JSON, such as an echoed issue title, is still the question.
- With no question, the ask reads `<argv[0]> asks whether to start this task`.

Priory removes control characters, terminal escape sequences and Unicode format characters, such
as a right-to-left override or a zero-width space, from the question, from exit 1's reason and from
the stderr tail of a failure. It does so before they reach stderr, the desk or an ask.

The request carries the question as `pre.asked` (see
[events.md](../reference/events.md#factorytaskrequested)). The task it creates is held on one
person condition beside any hold the trigger files, with the reason `asked by <argv[0]>:
<question>`. Its ask has two options:

| Answer | The task |
| ------ | -------- |
| `release` | meets the condition, and starts once the trigger's own hold conditions are met too |
| `drop` | is dropped with `dropped by a person after its pre script asked` |

These are the options of every hold's ask, such as one for a pull request closed without a merge
(see [runs.md](../daemon/runs.md#holds)). Auto answers and a `hands-off` lead leave the ask to the
person.

A pull request comment trigger's request also holds the task it would start:

- A done task that the comment would reopen is reopened by the request, not by the comment, once
  the script decided. Exit 3 reopens it held on the ask, and exit 1 reopens nothing.
- A task parked until the trigger fires stays held on the ask when the park is met.

An event whose key already has a task that is not parked and not done asks nothing: it reaches
that task, as a passed request would.

```sh
#!/bin/sh
# Ask before starting work on an issue that mentions a duplicate.
input=$(cat)
if printf '%s' "$input" | grep -qi duplicate; then
  printf '%s\n' '{"reason": "The issue mentions a duplicate. Start it?", "band": "later"}'
  exit 3
fi
```

## Limits

- **Time.** `timeout` counts from the start, the writing of stdin included, so a script that never
  reads its input is killed like any other. Past it, Priory kills the script and its process
  group.
- **Output.** Priory reads stdout and stderr as they come, and keeps at most 64 KiB of each. A
  script that prints more on either is killed and fails. Priory keeps the last 2000 bytes of
  stderr for the failure's text.
- **Children.** When the script ends, Priory kills its process group, so a child it left running
  ends with it.

## When it fails

A script that fails did not decide. `on_error` says what happens to the request:

| `on_error` | The request |
| ---------- | ----------- |
| `pass`, the default | is published unchanged, with `pre.failed` set to how the script failed |
| `drop` | is dropped, and the `factory.intake.dropped` record holds `failed` |

The default loses nothing: a script with a typo lets the alerts through as tasks, and the desk says
so.

With `drop`, a failed script also loses a comment on a done task's pull request. The script's
request, not the comment, reopens the task, so a dropped request leaves the task done. Keep `pass`
on a pull request comment trigger to have such a comment reopen its task when the script fails.

A script that exits 3 always holds its request on an ask, whatever `on_error` says. When its output
breaks a rule, such as a band the factory lacks, a `reason` that is not a string or an unknown
field, Priory applies none of its fields and sets `pre.failed` to the rule it broke. The ask keeps
a valid `reason`, else it reads `<argv[0]> asks whether to start this task`.

Either way, the process that ran the script posts one report from `intake`,
`pre of trigger <name>: <how it failed>`, which the desk shows as an alarm (see
[desk.md](../daemon/desk.md#intake-banner)). It posts again only when the text changes. The
trigger's next run that exits 0, 1 or 3 marks the report read, whether or not it changed anything.

## One decision per event

For one event and one trigger, one message says what `pre` decided: a `factory.task.requested`
with its `pre` object, or a `factory.intake.dropped`. Both take the same id, the UUIDv5 of the
trigger and the source event that the request has (see [task-requests.md](task-requests.md#keys-and-ids)).
The log keeps the first message of each id. So a script that runs twice for one event, and answers
differently the second time, still leaves the first decision.

A script can run twice. An intake that stops after the script ran and before the publish runs it
again at its next start, and so does a server restarted while requests wait. So a `pre` script
reads and changes nothing outside. Effects belong in a workflow step.

At its start, the intake reads its output of the last 7 days, at most 5000 messages. It runs the
script of each source event it polled whose trigger has a `pre` script and no decision on the log
yet, oldest first. Within that window, an event that already has its decision does not run again,
and neither does a schedule's firing that has one. A decision older than the window is not read, so
an older event can run again.

A drop is final for its event. A Linear view publishes `linear.issue.entered` once, when an issue
joins it, and no later edit of that issue runs the trigger again. So a script that drops an issue
because it lacks a fact today, such as an estimate, leaves it in the view with no task until it
leaves the view and enters it again. Filter on facts that do not change, or let the request through
and let a step wait for the fact.

`priory inbox` lists a dropped request after its source event, with `dropped by <script>: <reason>`
in its `line` column. `priory inbox --unrouted` lists each drop whose key no task has, with its
trigger, script, reason and key, apart from the events no trigger wanted (see
[serve.md](../reference/serve.md#unrouted)). History's Unrouted filter on the web shows them under Dropped, and
the Desk counts those of the last 24 hours (see [desk.md](../daemon/desk.md#unrouted-events)).

`priory report intake` counts, per trigger, the events matched and how many of their requests the
script dropped, changed or failed on, each beside its share (see
[trace.md](../daemon/trace.md#intake)).

## Where it runs

| Source | Process |
| ------ | ------- |
| Polled sources: GitHub, Linear, Slack | the intake |
| Schedules | the intake, once per firing |
| Webhook deliveries: GitHub, Linear, Sentry, CloudWatch, Honeycomb, Figma, Intercom | the server that took the delivery |
| `priory request` and `priory add`, through `triggers/cli.toml` | the command itself, before it publishes anything (see [cli.md](cli.md#the-pre-script)) |
| `priory add` inside a run, and `priory request` inside a run on a Postgres log, through `triggers/cli.toml` | the daemon, on a thread of its own, so no tick waits on the script |

`POST /api/request`, the MCP `add` tool, the web Add control, report picks, the Slack
shortcut and `priory batch add` publish a `cli` request without running the script.

Each runs the script from its own machine's checkout of the factory. Every request is published
once for the whole factory, so `pre` runs once per event, not once per runner.

A webhook sender waits for its reply, and a script may take 60 seconds. So the server still replies
`202` once it published the source event. In that same step it stores the request in the state
file, then runs `pre` on the stored requests, oldest first, and publishes each decision. A server that restarts finds the stored requests and runs them. It does so even when no
trigger has a `pre` script any more: a request whose trigger lost its script, or was removed, is
published as the trigger built it. A stored request that does not parse, such as one an older
Priory wrote, is deleted and posts one report from `priory`,
`dropped a stored webhook request that does not parse: <error>`, so the requests behind it run.

## Scripts at once

The intake and the server each run scripts beside their own work, so a slow script delays neither
the poll nor another trigger's events:

- At most `[intake] pre_scripts` scripts run at once in each process, 4 when unset (see
  [factory.md](../reference/factory.md#intake)). Past it, a script waits for one to end.
- One trigger runs one script at a time, in the order of its events. Its decisions reach the log in
  that order, and a slow script delays only its own trigger's later events, by at most its timeout
  each.
- Each decision is published once its own script decided. The source event is published first,
  so an event about an existing task reaches it while the script runs.
- A trigger reload waits for the running scripts and publishes their decisions. The next start
  runs the scripts that had not started, as it does after a stop.
- The daemon runs at most 4 scripts of `priory add` inside a run at once. Later adds wait their
  turn, in order, and the next starts as soon as a script ends, however long the daemon's pass
  takes. A client that sends an add again while its script runs gets that add's reply.
- A daemon stop waits 10 seconds for the running scripts, then ends the rest and publishes nothing
  for their adds. Each such add answers that the daemon stopped before it applied the line, so its
  client sends it again to the next daemon, which adds it once.

Scripts of different triggers can run at the same time, so two scripts that share a file outside
the factory can race. A `pre` script changes nothing outside, as
[One decision per event](#one-decision-per-event) says.

## Trying a script on one event

```sh
priory intake pre [DIR] TRIGGER < event.json
```

It runs the trigger's script on one source event, as the log holds it, and prints the message the
intake would publish, with `outcome` (`published`, `asked` or `dropped`) and `failed`. It publishes
nothing and posts no report. See [cli.md](../reference/cli.md).
