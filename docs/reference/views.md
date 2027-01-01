# Views

A view is a layout of the web view: a tree of rows, columns and tabs whose leaves are panels. Each
file `views/<name>.toml`, `.yaml` or `.yml` holds one view, named by its file. Priory ships the view
`default`; a factory file of the same name replaces it. The web view lays out the view named
`default`.

Schema: [`config/view.json`](../schemas/config/view.json).

## Keys

| Key | Type | Required | Meaning | Example |
| --- | ---- | -------- | ------- | ------- |
| `layout` | node | yes | The tree's root | `{ tabs = [{ panel = "desk" }] }` |

`layout` and each node under it is a table with exactly one of these keys:

| Key | Value | Meaning |
| --- | ----- | ------- |
| `row` | array of nodes | The children side by side |
| `column` | array of nodes | The children one above the other |
| `tabs` | array of nodes | One child at a time, picked from a tab bar or the rail |
| `panel` | panel name | A leaf: one panel |

The panels are `desk`, `asks`, `inbox`, `queue`, `tasks`, `runs`, `terminal`, `workflow`,
`reports` and `costs`.

## What each panel shows

The web view's Desk shows the same desk as a list beside a reader. The list holds the person's
turns as 56 px rows, each with the icon of its kind (Stopped, Plan, Merge, Quick, To-do or Read),
in four bands, one per [priority](../daemon/desk.md#the-next-thing): Stopped, Decide, Limits and
Anytime, in the server's order. A ladder of counts above them shows All or one band. The first row
says why it is first, and an ask's row shows the agent's confidence as three pips. After the bands
come Later, the turns put off, and what waits on others. The reader
opens on the first turn: the alarm or ask that ranks first, with its kind, how long it waits and
why it ranks there. On a phone the Desk opens on the list instead, and Start opens the first turn.
It shows what the ask's page shows, its plan and command included, under the agent's face, name
and machine, then the agent's confidence and rationale, and why autopilot left the ask, and every
option of the ask in one row with its digit. The recommended option is
filled and starred when one tap sends it and the agent's confidence is high or medium; at low
confidence or none it keeps only its star. An option that can be undone
sends on one tap and waits 5 s for Undo; a command, a review ask, another runner's ask and an
irreversible step take two taps, and say so on the option. A written answer is held 5 s for Undo
on the same asks, and Undo puts the words back in the box; on the others it sends at once. A row too narrow for every option
stands them in a column, which scrolls past half the reader's height. A plan approval's options wait until its plan is read. Later puts a turn
off for an hour, with an Undo. Seen (`A`) keeps an alarm or a warning on the Desk and stops its
repeats, held 5 s for Undo ([desk.md](../daemon/desk.md#acknowledge)). Quiet (`Q`), at the list's
head and beside Start on a phone, stops every notification for an hour and hides nothing; End
quiet takes it back ([desk.md](../daemon/desk.md#quiet)). An
[aggregate](../daemon/desk.md#aggregates) is one row in its band, and `X` unfolds its members under
it; its page opens each member and answers none. The pause, a spend or usage cap and an unreachable
log are rows in Limits that count in no band, each with what waits under it and what clears it, then
what came back once it cleared. Hand to lead (`H`) gives the open ask to its task's lead, held 5 s
for Undo, and "foreman can take 6" above the bands opens a page that hands several at once, with
the daemon's reason beside each ask it cannot take. A handed ask sits under With foreman, where Take
back returns it. "Answered for you while away" (`W`) lists what autopilot, an auto level and the
lead answered since the person's line, with Overturn where the server still takes one. The plan
usage meters sit in the top bar from 1024 px, and in a row above the bands under it; a press or
`U` says per window how full it is, against the cap that holds now, how old the reading is and
when it resets ([spend.md](../daemon/spend.md#usage-caps)). A usage cap's row in Limits names its
window and leaves the numbers to them. A task page's dock and an ask's own page answer the same way; only an ask with no
options keeps Answer…, which opens it. A plan part and a brief show their paragraphs joined, as
GitHub shows a Markdown file. The dock is one row: the options, then Write an answer, Later and More. On a phone the
reader fills the screen, and its row is All, which opens the list, the options and More. On a wider
screen, a list with no turn selected, as `/?list=decide`, has the caught-up page in the reader: its
title counts every turn that waits, whichever list is open. History's Answered and Asks filters list every ask. Opening the Desk records the visit as
`priory seen` does, which the changed marks count from.

The Desk's lists before the bands, and where each is now:

| Old list | Address | Key | Now |
| -------- | ------- | --- | --- |
| All | `/` or `/?list=all` | none | All, the ladder's first cell |
| Quick | `/?list=quick` | none | Decide, `/?list=decide`; Quick run takes the quick asks |
| Read | `/?list=read` | none | Decide, `/?list=decide`; reports and to-dos are in Anytime, `/?list=anytime` |
| Stopped | `/?list=stopped` | none | Stopped, `/?list=stopped` |
| Later | `/?list=later` | none | Later, `/?list=later`, and a band under All's bands |

![The Desk on a 1440 px screen in dark mode: the plan usage meters in the top bar, 5h at 46% and 7d at 54% with Near cap, the list of 6 turns under the ladder All, Stopped, Decide, Limits and Anytime, in the bands Stopped and Decide, and beside it the reader for "Pick the retry policy for webhooks", 6 of 6, under the implementer's name, with its high confidence, a table of three policies, the facts in a rail, and one row of three options, the first filled and starred, then Write an answer, Later and More.](../images/web-view-desk-1440-dark.png)

![The same card on a phone in light mode: 6 of 6, the question and its table, and one row of All, the options and More.](../images/web-view-desk-390-light.png)

The review page, at `/review/<task>`, gives the code the window. Its title bar holds the pull
request's number, title and checks, the tabs Files `F`, Description `D`, Guide and Screenshots
`P`, and Answer `A`. A tab opens in a panel beside the diff, and a press on the open tab, Close or
`Esc` closes it. The panel starts at 310 px. Its handle resizes it, from 255 px to 52% of the
window, by a drag or by the arrow keys, 25 px a press. The device keeps the width and the last tab,
and the address names the open tab in `place`. A strip under the title bar says when the guide is
being written, ready or failed, and never moves the code. Below 1024 px a tab opens as a sheet over
the code, and the tabs and Answer sit in one row at the foot.

![The review page on a 1440 px screen in light mode: the title bar with #212, its checks, the tabs with Files pressed, and Answer; the guide's strip, ready; the Files panel with 40 files grouped by folder; and the split diff beside it.](../images/web-view-review-1440-light.png)

![The same review on a phone in dark mode: the title, the guide's strip, the unified diff, and at the foot Next file and Drafts, then Files, Description, Guide, the screenshots' icon and Answer.](../images/web-view-review-390-dark.png)

The review page also opens a pull request that no task holds, such as a teammate's, at
`/review/<owner>/<name>/<number>`. Ctrl K offers "Review owner/name#12" for a pasted pull request
address, `owner/name#12`, or `#12`, which gives one row for each repository the factory names. A
repository the factory does not name gets a row that says so. The GitHub extension's strip adds
"Review in Priory" on a pull request no task holds. None of these reads GitHub before the page
opens. The page shows the files, the diff, the description, the guide and the end. Its guide starts
only when you press Write a guide: the panel first names the model, about a minute and 32k tokens,
and the five-hour usage window. A guide block in the description for this head shows as the page
opens, with no run.

![The review page of a teammate's pull request, #215, on a 1440 px screen in light mode: the title bar with Files, Description, Guide pressed, and Send; the Guide panel says No guide yet, that a guide is one run of haiku, about a minute and 32k tokens, that nothing starts until you press, and that the description holds no guide for head f512bab, above Write a guide; the split diff beside it.](../images/web-view-review-teammate-1440-light.png)

![The same Guide panel on a phone in dark mode, with Files, Description, Guide and Send at the foot.](../images/web-view-review-teammate-390-dark.png) A
pull request that is an active task's own opens that task's review instead. The server refuses a
repository no factory names, as [Pull request](serve.md#pull-request) says, and the page says
which.

The web view's Asks panel has the saved views Open, Snoozed, Answered and All. A snoozed ask leaves
Open and waits in Snoozed. On a phone, once the ask page's options scroll out of view, its
answer bar's "N options" opens a sheet with every option. A dock never opens one. On a desktop, `L` snoozes the selected ask for 1 h, as Later does on the Desk.
A batch's go ask shows the plan as a lane graph, and each entry's menu moves or drops it before you
answer. The desk's batch row opens the batch page, with each entry's state and when it starts.

![The ask "Open the pull request for ENG-212?" on a phone in light mode, on its task's page: the pull request with its checks, the steps, the question with its reasons, and the options open, recommended, and stop at the bottom.](../images/web-view-ask-390-light.png)

Work, at `/work`, opens on the floor: a band per machine, with a column for each
[stage](workflows.md#stages), Plan, Build, Review and Land. Each task that runs or waits on you
has a card with its agent's face and name, one sentence of what the agent is doing, and how long.
A sentence from the agent's message or progress is the agent's own, under its name. A tool call,
a hold and every line Priory writes, such as "On `implement` for 3 min", are Priory's, in a
quieter grey. A stopped task and a task that waits on you lead their column, and a band's stopped
count jumps to the first. Queued and waiting tasks fold into the band's Queued and waiting line, and
the tasks that ended in the last day into its Answered line. A band whose machine went quiet says
since when it is away. A task from a release that sends no stage sits under the band's No stage.
On a phone a switch shows one machine at a time. `m`, or By turn, lists every active task once
under whose turn it is: With agents, Waiting for room, Waiting on the world, and Waits on you.
A view file's `tasks`, `runs`, `queue` and `terminal` panels draw Work, once in each node. By turn,
a live run's row shows its last terminal line, and a run quiet past twice its step's usual time,
and never under 10 minutes, says both spans. Waiting for room is the queue in start order, band by
band, and a row moves with its Move menu, a drag, or Alt and an arrow key, as `priory move` does.
The view, the filters by state, lane, workflow and runner, and the search live in the address:
`?view=turn`, `?state=held`, `?q=ENG`. The older `?view=machine` opens the floor, `?view=lane` By
turn, and `?group=room` By turn at that group. On a wide screen a tap opens the task in a reader
beside the list, with its turn, Say and acts. A task's page holds its live terminal, and lists each
of its runs in its thread, and `/tasks/<task>#run-<id>` opens the page at one run. A task whose
machine went quiet offers Give on its page, as `priory give` does without `--force`.
`priory tasks`, `priory runs` and `priory queue` print the same tasks, runs and queue. Another
runner's task opens in the reader, with the actions its hold allows: Resume, Cancel, Release and
Say for a `kept` task, Cancel for a `waiting` one. Each goes to its runner through the log, and the
task then shows "Sent to laptop: cancel", or what laptop did with it. The old `/tasks`, `/queue`,
`/runs`, `/terminal` and `/runbooks` addresses redirect to Work with their query, and `/runs/<id>`
opens that run on its task's page.

![Work on a 1440 px screen in light mode: the floor's columns Plan, Build, Review and Land, then a band per machine with its running count, its folds and a card per task, each with its agent's face, its sentence and its age.](../images/web-view-work-1440-light.png)

![Work on a phone in dark mode: the machine switch, then one machine's band with its stages one under the other.](../images/web-view-work-390-dark.png)

A task's page reads top to bottom: the way back, the task's key and More, which holds Cancel
task, then the title and its state line, the agent's own words under its face and name with
Steer, the workflow as a ladder of steps with each run's model, tokens and time, and what
happened. While an ask waits on you, its title, text, recommendation and trade-off stand in for
the agent's words, as on the Desk, and the dock answers it. The terminal and About, with what the
task spent so far, sit beside them on a wide screen, and after the ladder on a phone.

![A running task's page on a 1440 px screen in light mode: "Export invoices as PDF", the agent's words and Steer, its workflow as a ladder at the implement step, and beside them the live terminal and About this task.](../images/web-view-task-1440-light.png)

The `history` panel, History, has two tabs. Feed says what happened, and Costs says what it cost.
Machine coverage sits beside both: a runner whose costs have not reached this machine is named
once, so an offline laptop never reads as idle. The Feed answers what happened since you last
looked at the Desk. It groups what went wrong, what autopilot, an auto level or a lead answered for you, what landed, and the
notes and journal entries, under a since line and a tally of merges, answers, failures and spend.
An answer the machine made carries a double chevron and opens its ask. Older entries load below the
groups, so nothing you read moves. Its filters live in the address: `?kind=answered`,
`snoozed`, `asks`, `ended` and `unrouted`. The Asks filter lists every ask by section, open first,
with its band, risk and runner facets in the address too. The Costs tab is `?lens=costs`, with
`&machine=RUNNER` for one runner's week, and `?lens=attention` opens it at Your attention.
Another runner's answers, failures and notes stay on that runner: only its merges and journal
entries reach History. A view file's `inbox` and `costs` panels draw History, and the old `/inbox`
and `/costs` addresses, and `/tasks?view=changed`, redirect to it.

![History's Feed on a 1440 px screen in light mode: the since line, the tally, then the groups Answered for you, Landed, and Reports and journals, beside Machine coverage, which names the offline desktop.](../images/web-view-history-1440-light.png)

![History on a phone in dark mode.](../images/web-view-history-390-dark.png)

History's Unrouted filter, `/history?kind=unrouted`, opens from the Desk's Unrouted, Unheard and Dropped rows. It groups unrouted events by resource and offers actions to subscribe an existing task or request a new one. Above them, it lists the events a sleeping task kept that no agent read, with a Say that tells the task to read them. Then it lists the requests a trigger's `pre` script dropped, each with why.

![History's unrouted events on a 1440 px screen in light mode: first Unheard, the events sleeping tasks kept that no agent read, by task, then Dropped, the requests a script dropped, then Unrouted, grouped by resource.](../images/web-view-inbox-1440-light.png)

![History's unrouted events on a phone in dark mode.](../images/web-view-inbox-390-dark.png)

A workflow can write a report for you, such as a morning dossier: `priory report show` prints the
last one, and `priory report list` lists the earlier ones. The `reports` panel, Reports, is a
place of its own, after Abbots. It lists every report on a shelf by day, under a week strip, and
opens one in the reader beside it, at `/reports/<task>`. `/reports` alone opens on the day's
edition: one sentence that counts the day's reports, then "Wants your pick", today's reports with
an open pick and each earlier report whose picks are still open as the newest of its series, then
"To read", today's other reports, each as a card with its writer, series, headline, line, open picks
and Open report. Today, its hours and every time shown are the browser's: until noon it is "This
morning", until 18:00 "Today", then "This evening", with words of its own. A day with no report yet
says "Nothing written yet today", lists what is due today and when, names a late run with its
cause, or says the cause is not known, then shows the last day's reports. A run the factory
decided not to start, such as one its pre script dropped, reads "not run" with its reason, never
as late, and the count of late runs leaves it out. It reads what is due from
`/api/reports/due`, as [reports.md](../daemon/reports.md#what-a-schedule-owes-today) says. On a wide
screen the edition fills the reader and the shelf's first row opens it; on a phone it opens the
shelf, with "Every report", the week strip and the earlier days under it. A day, a week, a filter or
By series in the address shows the list instead, and the reader opens its newest report. A card
seen is not a report read. Each row names its writer, the abbot's face
and name, or for a report no abbot wrote a clock with its trigger and workflow, and its open picks,
as "4 picks open". A report of a series has the series' name as its title, made from the trigger's
name, and its headline under it. A dot before the title marks a report you have not opened, and
the Reports place in the top bar and the phone's bar carries a dot while any report is unread.
Unread, `?show=unread`, keeps those reports, and one you open meanwhile keeps its place until you
leave the list. A report counts as opened once it has shown in the reader for 2 s, as
[reports.md](../daemon/reports.md#which-reports-the-person-opened) says. To pick, `?show=pick`, keeps the reports with an open pick, and By
series, `?by=series`, lists each series once with its newest report, how many the shelf keeps and a
strip of its last days. Pick a day in the strip, `?day=YYYY-MM-DD`,
to list that day's reports alone. The strip's arrows, or `[` and `]`, move it a week, `?week=` its
last day. `j` and `k` open the next and previous report, and `/` searches the one open. On a phone
the shelf and the reader are pages of their own. A report no abbot wrote names its schedule or trigger and its
workflow above its headline, with a link to its task, and offers no talk. The reader draws a report's blocks: its numbers, charts, tables and
paragraphs. A chart point shows its value and the last report's on hover, focus or a tap, and
"Show as a table" lists them all. It takes picks as `priory report pick` does. Its Comment button, or `c`, turns on
comment mode: tap anything in the report to write a draft on it, the headline, a row, a number, a
chart point, a paragraph or a table row. On a chart, the arrow keys move between points. Each
part keeps its threads, with the quote each was written on, and a thread whose part is gone shows
under the report's head. Send sends every draft together after 5 s with Undo, as
`priory report comment --batch` does, so the agent wakes once. Drafts stay in the browser until
they are sent. A report whose task is done, failed or dropped says comments are closed. A report
of a series says what changed since the report before it under its headline, such as "3 new and 2
gone since Mon 28 Dec", or "Same rows as Mon 28 Dec". A new row carries "New", and a section of 4
rows or more where most rows are new says "78 of 103 new" in its head instead. A first report, and
one whose report before is only on its runner, say nothing. On a wide screen the sections' column
adds "Since Mon 28 Dec", with new, gone and still here, and "This series", the days of its last 6
reports. Compare, from the toolbar, those words or Shift C, shows two reports of the series at
`/reports/<task>?against=<task>`: their numbers side by side with their change, then New, Gone and
Still here, and the series' other days to compare against. Shift C closes it. See
[reports.md](../daemon/reports.md#what-changed-since-the-report-before). The old `/history?report=<task>` and
`/history?kind=report` addresses redirect to Reports. See [docs/daemon/reports.md](../daemon/reports.md).

History's Costs tab opens on the week's total against last week, then a column per day from Monday,
this week filled beside the same weekday a week earlier, outlined. Pick a day's column to read its
cost and what landed. By day lists the same days as rows, so the chart reads without colour.
Beside them, By workflow shows each workflow's share, and Costliest tasks the five tasks that cost
the most. A day whose costs another runner has not sent yet says "No record" on that runner's week,
and "without laptop" on every machine's, never $0, and it fills in once the costs arrive. Under
them stay the tiles, the split by workflow, agent, model, machine, repository or lane, as
`priory costs` prints it, and Your attention: the minutes of your attention per merged pull request,
how long asks waited for you, and where each task's time went, as `priory report attention` prints
it. See [docs/daemon/trace.md](../daemon/trace.md#costs).
Once you grade runs with `priory score`, the Costs tab adds each scorer's pass rate under the
split, and a task's page lists each run's scores under it. See
[docs/daemon/score.md](../daemon/score.md#where-scores-show).

![The implement workflow in Flows on a phone in dark mode.](../images/web-view-flows-390-dark.png)

![History's Costs tab on a 1440 px screen in light mode: the week's total, the chart of Monday against the Monday before, By day, then the tiles, beside Machine coverage, By workflow and Costliest tasks.](../images/web-view-costs-1440-light.png)

![Costs on a phone in dark mode.](../images/web-view-costs-390-dark.png)

The web view's Settings page is no panel of a view either. The gear at the end of the top bar
opens it at `/menu`, and the factory's name opens it at its Factory group. It is one page of rows
in groups: Appearance, Factory, Notifications, Workflows, Journals, Memories and Sign out, with an
index of them beside the rows on a wide screen. A phone lists the groups, and each opens alone.
`/menu?group=<name>` opens one group, such as `/menu?group=notifications`. A setting takes effect
at once. Each row says whether this device keeps it or the factory does.

![Settings on a 1440 px screen in light mode: the index of groups beside Appearance's rows, then Factory's machines.](../images/web-view-settings-1440-light.png)

![Settings on a phone in dark mode: one row per group, then Sign out.](../images/web-view-settings-390-dark.png)

![Settings' Factory group on a phone in light mode: the factory, each machine with what runs on it, and autopilot.](../images/web-view-settings-factory-390-light.png)

The web view's Journals page is no panel of a view: it sits under Settings, at
`/menu/journals`. It lists each trigger's journal with its size against the 8 MB limit, and shows a
trigger's entries, newest first, and its documents, as `priory journal read` and `priory journal
get` print them. A trigger no abbot owns has its journal at `/menu/journals/<trigger>`, and Settings'
Journals group lists it. An abbot's journal is on the abbot's page, at `/abbots/<id>#journal`, and `/journals/<trigger>`
leads there. It only reads. See [serve.md's Journals](serve.md#journals) and
[docs/daemon/journals.md](../daemon/journals.md).

![A trigger's journal near its 8 MB limit, on a 1440 px screen in light mode.](../images/web-view-journal-1440-light.png)

![An abbot's journal at its documents on a phone in light mode.](../images/web-view-journal-documents-390-light.png)

The web view's Abbots page is no panel of a view either, and no view file names it. `/abbots` is a
directory of every abbot: its face and name, the last thing it said, today's spend against its cap,
its next wake, its plan's step and how many of its asks wait on the person. It is a tab on a phone,
before Menu, and a group on the rail under the view's panels. Each [abbot](abbots.md) gets a page at
`/abbots/<id>`, beside the directory on a wide screen, with four views. Talk is the conversation
with the person, who writes to the abbot there and answers its asks. Reports lists the reports it
wrote, newest first, each with its date, its headline and its open picks, from
`/api/reports?abbot=<id>`, which also keeps its older reports with no writer, as
[reports.md](../daemon/reports.md#an-abbots-reports) says. In Talk, a report one of its last 10
wakes wrote is a card under that wake: what woke it and when, the headline, one line, its open
picks and Open report. `/abbots/<id>?report=<task>` opens one in the reader Reports uses, on the
abbot's page: its back link returns to the Reports view, and the browser's Back to where the person
was. From 1121 px the talk sits beside the report, with one message box under it. Narrower, the
report's top bar has Ask NAME, which opens `/abbots/<id>?reading=<task>#talk`: the talk under a
strip whose Back to the report returns to the place the person left. Beside the report, and under
the strip, the message box carries a chip that names the report, such as "About Nightly, Tue 29
Dec": the message is about it, and its wake reads the report's task, series, date and headline
first. The chip's close, or Backspace in the empty box, sends the next message without it. The
sent message keeps the chip in the thread, and the chip opens the report. On Reports, a report an abbot
wrote has Ask NAME too, key `a`, which opens the abbot's page with the report still open. On a wide
screen the column beside the view lists its three newest reports, with a link to all of them. Watching is its next wake, the
triggers it owns with their latest reading, the log of its last wakes with each wake's cause, its
triage's words and its cost, and its caps and journal. Plan is each project's issues as a ladder,
with the tasks the abbot gave out under their step, the tasks no step holds and its items closed in
the last 7 days. The address's hash picks the view: `#talk`, `#reports`, `#watching` or `#plan`. `#work` opens
Plan and `#journal` the journal under Watching. A row opens the ask or the task, as the Desk's rows
do. See [serve.md's Abbots](serve.md#abbots).

![An abbot's Plan on a 1440 px screen in light mode: the directory of abbots on the left, and the abbot's project as a ladder of steps, each with its state in a word and the task given out under it.](../images/web-view-abbot-plan-1440-light.png)

![An abbot's Watching on a phone in dark mode: its next wake in large type and each trigger it watches with its rule.](../images/web-view-abbot-watching-390-dark.png)

The web view's Runbooks page is no panel of a view either: it sits under Work, at
`/work/runbooks`. It lists each going batch beside the open one, with how many of its steps are
done, and draws each step as a rung of a ladder: a stack of the batch's entries with every pull request, its review and its checks, and
the status the stack waits on, such as "ready to review" or "lint failing". A person starts,
edits and closes a runbook that belongs to no batch there, with the pointer or the keys that `?`
lists. See
[serve.md's Runbooks](serve.md#runbooks) and
[docs/design/cockpit-patterns.md](../design/cockpit-patterns.md#the-runbooks-page).

![Runbooks on a 1440 px screen in light mode: the list of runbooks with their steps done, and beside it the open runbook with its progress words, the filter, and its steps as a ladder, each with its title, status and pull requests.](../images/web-view-runbooks-1440-light.png)

## The default view

```toml
[layout]
tabs = [
  { panel = "desk" },
  { panel = "asks" },
  { panel = "tasks" },
  { panel = "runs" },
  { panel = "inbox" },
  { panel = "queue" },
  { panel = "reports" },
  { panel = "workflow" },
  { panel = "costs" },
]
```

On a phone, every leaf becomes a tab in the tree's order: the bottom bar shows the first four and
Settings, `/menu`, reaches Workflows, Journals and Memory candidates. On a wide screen, a `tabs` root becomes the rail beside the list, and
the drawer beside the Desk and Asks; any other root is laid out as written. See [DESIGN.md](../../DESIGN.md#layout).

## Example

<!-- example: factory/views/default.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/view.json
# The desk beside a column of the queue over the runs, replacing the default view.
[layout]
row = [
  { panel = "desk" },
  { column = [{ panel = "queue" }, { panel = "runs" }] },
]
```

## Errors

`priory check` reports each problem with its file and line:

| Message | Cause |
| ------- | ----- |
| `` unknown variant `kanban`, expected one of `desk`, ... `` | A panel name Priory does not ship |
| `` unknown variant `grid`, expected one of `row`, `column`, `tabs`, `panel` `` | A node key other than the four |
| `a row, column or tabs needs at least one child` | An empty `row`, `column` or `tabs` |
| `` `default` is also defined in views/default.toml `` | `default.toml` and `default.yaml` both exist |

`priory serve` and the daemon read the views when they start, and again a few seconds after an edit
(see [reload.md](../daemon/reload.md)).

## Printing the views

`priory views [DIR] --json` prints the resolved views as `GET /api/views` serves them: the views
Priory ships, each replaced by the factory's view of the same name, then the factory's other views.
See [serve.md](serve.md#views).
