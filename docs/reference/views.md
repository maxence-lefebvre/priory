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

The web view's Desk shows the same desk. It opens on the next thing: the alarm or ask that ranks
first, with why it ranks there. An ask of up to 4 options, with no command and no plan to read,
shows its options on that card: the first tap arms one and the second sends it. A task page's open
asks show their options the same way. Any other ask keeps Answer…, which opens it. Under Asks, Notes lists each unread report with its title on one line and Read, before Up
next. A click or `Enter` on a note opens its whole text in a modal. Opening the Desk records the visit as `priory seen` does, which the changed marks count from.

![The same desk in dark mode.](../images/web-view-desk-ask-1440-dark.png)

![The desk on a phone in light mode, scrolled to a stopped task and the batch row "Invoice exports: 1 merged, 2 started, 1 planned. Next: task 9 starts when task 8 merges."](../images/web-view-batch-390-light.png)

The web view's Asks panel has the saved views Open, Snoozed, Answered and All. A snoozed ask leaves
Open and waits in Snoozed. On a phone, once the options scroll out of view, the answer bar's
"N options" opens a sheet with every option. On a desktop, `S` snoozes the selected ask for 1 h.
A batch's go ask shows the plan as a lane graph, and each entry's menu moves or drops it before you
answer. The desk's batch row opens the batch page, with each entry's state and when it starts.

![The same ask scrolled to its pull request, checks and inbox events in dark mode. The header has shrunk to the question over "ENG-212, approve-pr, revision 1", and the answer bar is fixed at the bottom: "2 options" and "open, Recommended".](../images/web-view-answer-bar-390-dark.png)

The web view's Tasks panel lists every task, with the saved views Active, Running now, Changed,
Blocked and Ended and filters by state, lane and workflow. Running now lists each live run with its
task, step, agent and model, runner and age, and opens the task's page at that run. Changed lists the tasks that [changed since you
looked](../daemon/desk.md#changed-marks), and their rows carry a dot and a bold title; each row opens the task's page, and a batch's entries link to
the batch. A task's page lists each of its runs in its thread, with the agent, model,
outcome, minutes and tokens, and `/tasks/<task>#run-<id>` opens the page at one run. The web nav
does not offer the Runs panel. `/runs` still lists the runs of the last 7 days, filtered by
outcome, agent or step, and `/runs/<id>` opens that run on its task's page. `priory tasks` and `priory runs` print the
same tasks and runs. In a factory of several
runners, the Tasks panel also lists the tasks the other runners hold and filter by runner. Such a
task's page stays on its runner, so a tap opens its row in place, with the actions its hold allows:
Resume, Cancel, Release and Say for a `kept` task, Cancel for a `waiting` one. Each goes to its
runner through the log, and the row then shows "Sent to laptop: cancel", or what laptop did with it.

![Tasks on a 1440 px screen in light mode: the saved views Active, Blocked and Ended, the filters State, Lane, Workflow and Runner, and a table of tasks with their state, key, title, workflow and step, lane, band and age. A blocked task shows its reason under its title, and three tasks carry a batch 1 tag. The last two rows are tasks the runners laptop and desktop hold, each with a server tile, its hold word, and the runner it is on; one shows the cancel sent to desktop.](../images/web-view-tasks-1440-light.png)

![Tasks on a phone in dark mode.](../images/web-view-tasks-390-dark.png)

![Running now on a 1440 px screen in light mode: the Tasks saved views with Running now selected, and a table of live runs with their state, task, title, step, agent and model, and age.](../images/web-view-tasks-running-1440-light.png)

![Running now on a phone in dark mode.](../images/web-view-tasks-running-390-dark.png)

The `history` panel, History, answers what happened since you last looked at the Desk. It groups
what went wrong, what autopilot, an auto level or a lead answered for you, what landed, and the
reports and journal entries, under a since line and a tally of merges, answers, failures and spend.
An answer the machine made carries a double chevron and opens its ask. Older entries load below the
groups, so nothing you read moves. Its filters live in the address: `?kind=report`, `answered`,
`snoozed`, `asks`, `ended` and `unrouted`, and the lenses `?lens=costs` and `?lens=attention`.
Another runner's answers, failures and notes stay on that runner: only its merges, reports and
journal entries reach History. A view file's `inbox`, `reports` and `costs` panels draw History,
and the old `/inbox`, `/reports` and `/costs` addresses, and `/tasks?view=changed`, redirect to it.

![History on a 1440 px screen in light mode: the since line, the tally, then the groups Went wrong, Answered for you, Landed, and Reports and journals, beside the week's costs and attention.](../images/web-view-history-1440-light.png)

![History on a phone in dark mode.](../images/web-view-history-390-dark.png)

History's Unrouted filter, `/history?kind=unrouted`, opens from the Desk's Unrouted, Unheard and Dropped rows. It groups unrouted events by resource and offers actions to subscribe an existing task or request a new one. Above them, it lists the events a sleeping task kept that no agent read, with a Say that tells the task to read them. Then it lists the requests a trigger's `pre` script dropped, each with why.

![History's unrouted events on a 1440 px screen in light mode: first the events sleeping tasks kept that no agent read, each task with a Say or a route button, then the unrouted events grouped by resource.](../images/web-view-inbox-1440-light.png)

![History's unrouted events on a phone in dark mode.](../images/web-view-inbox-390-dark.png)

The Queue panel, under the factory menu on a phone, shows its sections on one page: Running, with each live
run's task, band, step, runner and age, then Waiting, Up next, Held and Last day. Each header opens
or closes its section, and the browser keeps that choice. Waiting lists each band's tasks in the
order they start, with why each one waits. Its Move menu moves a task to the top of its band, up or down
one, or to another band, as `priory move` does. `priory queue` prints the same queue.

Running lists every runner's live runs: another runner's run opens a search for its task's key. When
none runs, Running says so for this runner, or for every runner on a view-only machine. It counts the
tasks in state `running` with no live run, such as at a script or gate step, and the `blocked` ones. It
says the factory is idle only when no task is running or blocked, none waits, is held or is asleep, and
every runner was heard from.

![The queue on a 1440 px screen in light mode: the Running section with the live run's task, band, step, runner and age, then Waiting with the bands today and later, each task with its place, state, key, title, why it waits and a Move button, then Up next, Held and a closed Last day.](../images/web-view-queue-1440-light.png)

A workflow can write a report for you, such as a morning dossier: `priory report show` prints the
last one, and `priory report list` lists the earlier ones. In the web view a report opens from its row in History, at `/history?report=<task>`, and takes its picks and row comments as
`priory report pick` and `priory report comment` do. See [docs/daemon/reports.md](../daemon/reports.md).

History's Costs lens shows what the factory spent this week against last week, each day, and
split by workflow, agent, model, machine, repository or lane, as `priory costs` prints it. Beside it,
Attention shows the minutes of your attention per merged pull request, how long asks waited for
you, and where each task's time went, as `priory report attention` prints it. On a phone, the Attention lens shows that half. See [docs/daemon/trace.md](../daemon/trace.md#costs).
Once you grade runs with `priory score`, the Costs lens adds each scorer's pass rate under the
split, and a task's page lists each run's scores under it. See
[docs/daemon/score.md](../daemon/score.md#where-scores-show).

![The implement workflow in Flows on a phone in dark mode.](../images/web-view-flows-390-dark.png)

![Costs on a phone in dark mode.](../images/web-view-costs-390-dark.png)

The web view's Journals page is no panel of a view: it sits under the factory menu, at
`/menu/journals`, and above Settings on the rail. It lists each trigger's journal with its size against the 8 MB limit, and shows a
trigger's entries, newest first, and its documents, as `priory journal read` and `priory journal
get` print them. A trigger no abbot owns has its journal at `/menu/journals/<trigger>`, and the menu
lists it. An abbot's journal is on the abbot's page, at `/abbots/<id>#journal`, and `/journals/<trigger>`
leads there. It only reads. See [serve.md's Journals](serve.md#journals) and
[docs/daemon/journals.md](../daemon/journals.md).

![A trigger's journal near its 8 MB limit, on a 1440 px screen in light mode.](../images/web-view-journal-1440-light.png)

![An abbot's journal at its documents on a phone in light mode.](../images/web-view-journal-documents-390-light.png)

The web view's Abbots page is no panel of a view either, and no view file names it. `/abbots` lists
every abbot with whose turn it is: what waits on the person, what it does, why it waits, or what it
last did and when it wakes next. It is the last tab on a phone, in place of Menu, and a group on the
rail under the view's panels. Each [abbot](abbots.md) gets a page at `/abbots/<id>`: its
conversation with the person beside its work, its journal and the triggers it watches. The work holds
its stopped items, its projects, its workers and wakes, its caps, its journal's newest entry and its
items closed in the last 7 days. A person writes to the abbot from the page; a row opens the ask or
the task, as the Desk's rows do. See [serve.md's Abbots](serve.md#abbots).

The web view's Runbooks page is no panel of a view either: it sits under the factory menu and above
Journals on the rail. It shows one tab per going batch, with how many of its steps are done, and
each step: a stack of the batch's entries with every pull request, its review and its checks, and
the status the stack waits on, such as "ready to review" or "lint failing". A person starts,
edits and closes a runbook that belongs to no batch there, with the pointer or the keys that `?`
lists. See
[serve.md's Runbooks](serve.md#runbooks) and
[docs/design/cockpit-patterns.md](../design/cockpit-patterns.md#the-runbooks-page).

![Runbooks on a 1440 px screen in light mode: the tabs Invoice exports and Quota limits, the header "1 of 4 done", a progress bar, the filter, and four numbered steps with their status, title and pull requests.](../images/web-view-runbooks-1440-light.png)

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
the factory menu, `/menu`, holds the rest. On a wide screen, a `tabs` root becomes the rail beside the list, and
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
