# Patterns from an agent cockpit in the web view

A person who supervises an unattended factory comes back to it a few times a day and wants three
answers fast: what needs me, what happened while I was away, and what is left before this ships.
[cockpit](https://quaresc.github.io/cockpit/), an MIT-licensed layout for the Herdr desktop app
and terminal by quaresc, answers the same questions for a person who sits beside their agents. This
note checks each of its ideas against the web view, ranks them, designs the first one, a Runbooks
page, and splits the kept ones into slices. It takes interaction and information patterns only.
The look stays Graphite, and [DESIGN.md](../../DESIGN.md) wins where they differ.

Status: slice 1 is built: the read-only Runbooks page and `GET /api/runbooks`
([serve.md](../reference/serve.md#runbooks), [DESIGN.md](../../DESIGN.md#runbooks-page)). Slice
10 is built: the `g n` chord ([DESIGN.md](../../DESIGN.md#accessibility)). Slices 11 and 12 are
built: the options of an ask on the Desk's next card and on the task page's open asks
([DESIGN.md, Desk](../../DESIGN.md#desk)). Slice 13 is built: the desk listing's `since_tasks`
([serve.md](../reference/serve.md#desk)). Slice 18 is built: `GET /api/usage`, which the rail
meters will read ([serve.md](../reference/serve.md#usage)). Slice 22 is built: the Say box lists
the queued prompts ([DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid)). The other slices
are not built.

The source is two pages: [desktop.html](https://quaresc.github.io/cockpit/desktop.html), the app,
and [terminal.html](https://quaresc.github.io/cockpit/terminal.html), the terminal plugin. Their
screens show a made-up company.

## Where the web view stands

Read from the web view's code and DESIGN.md on `main`:

| Question | Today |
| -------- | ----- |
| Places that walk a project's stacks and the steps between them | None. A [batch page](../../DESIGN.md#batch-page-and-lane-graph) draws a batch's entries and their edges, and each task page has its own pull request. Which stack to review next, and a migration or an apply between two stacks, live in the person's head. |
| Taps from the Desk to an answer | 3: the next card's Answer… or the phone's Answer capsule, then arm, then send. Since slice 11, 2 for an ask of up to 4 options with no command or plan: arm, then send on the card. |
| Keys from any page to the next ask | 4: `g a`, `j`, `Enter`. No key opens the ask that ranks first. |
| Panels a key reaches | 6 of 13 through `g` chords: Desk, Asks, Tasks, Runs, Inbox and Queue. |
| What a returning person reads per task | Since you looked lists every event, one line each, under the task's key. What the task did and what it waits for sit on its page, one tap per task. |
| Plan usage in the web view | None. The usage cap reads the Claude plan's windows ([usage-caps.md](usage-caps.md)); only the Herdr [usage line](../../DESIGN.md#usage-line) shows a figure. |

## Each idea against the web view

| Idea | The web view has | Missing | Value | Cost |
| ---- | ---------------- | ------- | ----- | ---- |
| Runbook: the steps left to ship, each linked to its PR or deploy | Batches with ordered entries and stacks ([daemon/batches.md](../daemon/batches.md)), the [pull request summary](../../DESIGN.md#pull-request-summary) per task | One ordered list per project of its stacks, the operational steps between them, and the gates, with a reminder when a step is ready | High: it is how a person ships a project of several stacks | High: a page, log messages, a plan field, a desk item, a CLI |
| The next move, with its choices as buttons | The Desk's next thing card, with the question, why and the recommendation ([DESIGN.md, Desk](../../DESIGN.md#desk)) | The options: one button, Answer…, opens the ask | High | Low: the ask detail's options, arm then send |
| A "Needs you" rail of asks answered in place | The Desk's Asks section; the ask drawer beside a list on wide screens ([Ask detail](../../DESIGN.md#ask-detail)) | Open asks beside any page | Medium: wide screens only | Medium: a third column in the frame |
| Agents grouped by stage, question inline | Ask rows carry their question; Tasks facets by state and workflow ([Tasks panel](../../DESIGN.md#tasks-panel)) | A grouping by step | Low: the Desk already ranks by what waits on a person | Low |
| Answer in place in a chat view of one agent, turns folded | The task page's open asks, Activity timeline with folding, terminal pane and Say ([Task detail](../../DESIGN.md#task-detail-and-workflow-grid)) | Answering an open ask on the task page: its row links to the ask | Medium | Low, once the next card's options exist |
| Recap for a returning person | Since you looked, one group per task; a task's Progress has the latest change and next action; the pull request summary has the file count | What each task did and waits for, in the group's head | High: it saves a tap per task every morning | Medium: the desk listing gains each task's progress and wait |
| Plan usage bars at the top of the rail | Readings the usage cap keeps per account and window, and the cap itself ([usage-caps.md](usage-caps.md)) | An endpoint, the meters, and their detail | Medium: a person sees how far work runs before new runs wait | Medium: an endpoint and a component |
| Review comments collected and sent as one message | Comments on a plan's lines ([plan-comments.md](plan-comments.md)); a pull request's review reaches the agent as one event | Nothing for a factory: diffs are reviewed on GitHub | Low | High |
| Notes on a page element with selector, source and screenshot | Nothing | Everything: it needs a browser beside the agent | Low for an unattended factory | High |
| Next agent waiting key, prompt queue, resume after a restart | Ask detail moves to the next ask after an answer; Say queues until the run is idle ([outbox.md](../daemon/outbox.md)); a restarted daemon resumes a lost run itself ([runs.md](../daemon/runs.md)) | A key from any page to the ask that ranks first; a list of the prompts still queued | Medium for the key, low for the queue | Low |
| Palette and a side panel (diff, files, plan diagram) | `/` searches one list; the `?` sheet and `g` chords ([github-patterns.md](github-patterns.md)); the Flows panel draws the workflow; the GitHub extension sits on the pull request page | One box to find any task, ask, panel or action; a diff beside the agent | Medium for the palette; low for the side panel | Medium for the palette, high for a diff |

## The ranked changes

Ranked by value to a person who supervises from a phone and a laptop: a clear path to a shipped
project, fewer taps to an answer, and a faster read after time away.

| # | Page | Change | DESIGN.md section | Slices |
| - | ---- | ------ | ----------------- | ------ |
| 1 | Runbooks, new; Desk | One runbook per batch: its PR stacks, operational steps and gates in order, proposed by the planning agent and edited by a person, with Run, Done and a reminder when a step is ready. | A new Runbooks panel; Desk | 9 |
| 2 | Desk, task page | The next thing card, and each open ask's row on the task page, show the ask's options. Each arms first and sends on a second tap. | Desk; Task detail | 2 |
| 3 | Every page, wide | The `g n` chord opens the ask that ranks first. | Accessibility | 1 |
| 4 | Desk | Since you looked opens each task's group with what it did, its state and what it waits for, and folds its events. | Desk | 2 |
| 5 | Every page, wide | A Needs you column of open asks, answered in place, beside any page. | Frame on a wide screen | 1 |
| 6 | Every page, wide | A palette, `Ctrl+P`, that finds a task, an open ask, a runbook, a panel or an action. | Accessibility | 2 |
| 7 | Rail, More | Plan usage meters: per account and window, the reading against the factory's cap and the pace, with when it resets and how fresh it is. | Frame on a wide screen; Costs panel | 4 |
| 8 | Task page | The Say box lists the prompts still queued for the agent. | Task detail | 1 |

Dropped: element notes and the side panel need a browser and a diff beside the agent, which an
unattended factory does not watch. Line-by-line review stays on GitHub, where the agent already
reads it. Resume after a restart is already the daemon's. Grouping by stage adds little to a Desk
that ranks by what waits on a person.

Changes 1, 2, 4 and 7 are drawn at 390 px, and changes 1, 5, 6 and 7 wide, in light and dark, in the
[cockpit patterns boards artifact](https://claude.ai/artifact/CNtJps7zKipzrqEBkuJbbh). The
artifact is private until its owner shares it. Screenshots of the source pages, the owner's
reference for the Runbooks page and the boards are in `~/shared/priory-cockpit-patterns/` on the
author's machine.

## The Runbooks page

A runbook walks a person through one project: an initiative of many issues, shipped as several
pull request stacks that must be reviewed and merged in order, with operational steps between
them, such as a `terraform apply` or a database migration. It answers which stack to review next,
what to run in between, and what is blocked on what.

### A runbook belongs to a batch

Of Priory's concepts, a batch is the closest to a project. It already holds many issues, one
planning agent orders them into tasks, `merged` and `waiting` edges say what starts after what,
and a `waiting` edge makes a stack across two tasks
([daemon/batches.md](../daemon/batches.md#the-waiting-condition-and-stacked-entries)).

- A lane is a routing class that outlives any project, and holds unrelated work.
- An issue-tracker project or a label lives outside Priory. It is a good way in, not a home:
  a later slice can start a batch from a Linear project or a GitHub label, as `priory batch add`
  starts one from a list of issues.

So each batch has one runbook, keyed by the batch's key, such as `batch:2026-11-21-1`.

### Steps

A runbook is an ordered list of steps of three kinds, with gates between them.

- **A stack step** is one chain of the batch's entries joined by `waiting` edges, with every pull
  request of their tasks, bottom first. A task's own stack, up to its workflow's `max_prs`, sits in
  the same step. Its status is read on each draw from the pull requests' review state and checks,
  as the [pull request summary](../../DESIGN.md#pull-request-summary) reads them: "in progress",
  "CI running", "lint failing", "ready to review", "changes requested", "ready to merge", "merged".
  It is never stored. A batch whose entries never stack has one stack step per entry.
- **An operational step** is work no entry does: a command, an infrastructure apply, a migration, a
  flag to turn on, a deploy, or something to watch. It has a title, a kind, an optional
  environment tag such as `prod`, `infra` or `logs`, an optional command, and its status: to do,
  ready, running (a task Run made works on it), or done by whom and when, with an optional version
  for a deploy.
- **A note** is free text under the steps, for what no gate says.

**A gate** says one step waits on another: "step 4 after step 2", or "stack C merges after step 4".
A gate before a stack holds its merge. Priory merges nothing itself, so the gate holds the stack's
"ready to merge" reminder and shows "waits on step 4" on its row. When a gate's stack has an entry
that has not started, the gate also holds its start, as a `merged` edge does.

### Who writes the steps

The planning agent that orders the batch proposes the runbook. Its `result(batch)` gains a `runbook`
field: the operational steps, the order of every step, and the gates. The daemon checks it as it
checks the plan: a gate to a step that does not exist, or a loop, is refused with the reason. A
person edits the runbook at any time, before and after the go: add, edit, move or remove an
operational step, add or remove a gate, and write notes. A stack step can move but not be removed,
since it is the batch's own work. Each step keeps who wrote it: the planning agent or a person.

### Ready, and the reminder

A step is **ready** when every gate before it is met and:

- a stack step's pull requests are green and wait on review ("ready to review"), or approved and
  green ("ready to merge");
- an operational step is not done.

When a step becomes ready, the runbook says so where an ask would: a **ready step** item in the
Desk's Needs me view, counted in the line under the count ("Also 1 runbook step ready"), and a
push to every device that turned notifications on, as a new ask sends. The item shows the batch,
the step, why it is ready ("Ready: step 2 is done. Stack C merges after it.") and, for an
operational step, Run… and Done; for a stack, the link to review its bottom pull request. It can be
snoozed like an ask. It leaves the Desk when the step is done, merged, or no longer ready. It never
blocks an agent: it is not an ask.

Only the runner that holds the batch sends the push, so two runners never send it twice. Every
runner shows the item.

### The page

- **Tabs**, one per batch with steps left, each with its title and "5 to do". `[` and `]` move
  between them.
- **Header**: the batch's title and key, "2 of 7 done, updated 16:35", who proposed and edited it,
  a progress bar in `--text-2` on `--raised`, and Refresh, Talk and Delete in `.btn secondary`.
  Talk opens Say to the planning task, or Add with the runbook as context once it has ended.
- **Filter**: a box that keeps the steps whose title, pull request or command holds the query.
  Every runbook searches all runbooks, ended ones too.
- **Steps**: numbered rows of status, title and link. A stack step lists its pull requests with
  each one's review state and checks' sum. An operational step shows its command in mono and its
  environment tag. A gate is a row of its own between the steps it joins, with the `lock` icon in
  `--warn-text` while it holds, `--text-3` once met. A ready step has a 2 px `--count` edge and a
  "ready" status in `--count`, since it waits on the person.
- **Step detail**: on a wide screen, a 340 px panel at the right with the picked step's title,
  status, kind and environment, its command in a copyable block, Copy and Edit, its gates, who
  wrote it, and Run… and Done at its foot. On a phone it opens as a page, with Done and Run… in a
  sticky bar like the answer bar.
- **Where it lives**: a rail entry and a tab in More on a phone, the `g b` chord, a Runbook link on
  the batch page, and "batch 4" on each of its task pages.

### Run and Done

**Run never runs a command from the browser, and the daemon never runs a step's command itself.**
Run… arms first, as Cancel does. The second tap requests a task for the step, keyed on the batch
and the step, in the batch's lane, under the factory's usual workflow and approvals, with the step
as its brief. The agent runs the command under its own permissions, and a step with an environment
tag reaches the person as a command ask, which needs a second, deliberate tap (principle 8). The
step shows "running" and links that task; the task's `done` marks the step done.

**Done** marks an operational step done, with who and when, and arms first. A stack step has no
Done: its status comes from its pull requests.

### Where a runbook is stored

On the log, so every runner and the diocese's view read the same runbook
([diocese.md](diocese.md)). Stack steps are never stored. The rest is small and a person or the
planning agent writes it, so each change is one message, as a hold is
([runners.md](../daemon/runners.md)):

| Message | Carries |
| ------- | ------- |
| `priory.runbook.step` | the batch, kind, title, environment, command, its place, who; an add takes its id from the message's id, an edit names its id, and a removal names its id with `remove` |
| `priory.runbook.gate` | the batch, the step that waits, the step it waits on, `start` or `merge`, who; or its removal |
| `priory.runbook.done` | the batch, the step id, who, when, and an optional version |
| `priory.runbook.note` | the batch and the text, its id taken from the message's id; or a note id with `remove` |
| `priory.runbook.order` | the batch, every step id in order, who |

The daemon publishes the planning agent's proposal as these messages, with `by` the planning task.
Each runner folds them into its state on its tick, as it does claims. An id taken from the
message's id is the same on every machine, so two people who add at once never write the same
step. A machine whose older build ignored these messages applies them in log order at its first
start on a build that reads them. Deleting a runbook publishes
the removal of its operational steps, gates and notes; the batch and its tasks stay. Every write
has a `priory runbook` command and an endpoint under `/api/runbooks`, and the view writes through
the endpoint, as Say does.

A step's command is text a person or the planning agent wrote. The agent that gets it through Run
treats it as a request, under its permissions.

### Keys

The key hint bar reads `j k` move, `[ ]` runbooks, `Enter` main action, `v` pick, `e` edit, `a` add,
`/` filter, `m` menu, `Ctrl P` commands, and `?` all keys. They follow the shortcut rules of the
GitHub patterns round: a single key never fires in a field or an open sheet, the device setting
turns every single key off, and the `?` sheet lists them in a Runbook group.

- `Enter` opens the picked step's detail on a phone-width layout, focuses Run… on a wide one, and
  opens the bottom pull request of a stack step.
- Nothing runs from one key press: `r` and `x` arm Run… and Done, and a second press sends.
- `v` picks the step under the cursor for the detail panel; `e` edits an operational step; `a` adds
  a step after it; `m` opens the step's menu (Copy, Edit, Move, Add a gate, Remove).
- `R` refreshes, `t` opens Talk and `D` arms Delete.
- `Ctrl+P` and `Cmd+P` open the palette (change 6) on every page, in place of the browser's print.
  They are not single keys, so the setting leaves them on.

## The plan usage meters

A person who sees "7d 51%" learns nothing: 51% of what, against which limit, and is it a problem?
The meters answer how far the factory can run before new runs wait, and when the window resets.

### Today

- The usage cap reads each account's windows, holds new runs past a `ceiling`, can hold on
  weekdays only with `when`, and fails closed on a reading older than `max_age`, 10 minutes by
  default ([usage-caps.md](usage-caps.md#the-source-of-truth)).
- The web view shows none of it. The Herdr [usage line](../../DESIGN.md#usage-line) shows Claude's
  7-day percent and, in its popup, a bar with when it resets.
- The [Costs panel](../../DESIGN.md#costs-panel) shows what the factory spent, not the plan's
  windows.

### One meter

On a wide screen the meters sit at the top of the rail, above Desk, inside its 72 px.

- **One block per account.** Its name in `--text-3`, 11 px, cut with an ellipsis. Under it, one
  meter per window that has a reading or a cap: `5h`, then `7d`.
- **One line per window.** The window at the left and the percent at the right, both 11 px, the
  percent in tabular figures. Under them, a 4 px bar on `--raised`.
- **The cap** is a 2 px line in `--text` across the bar, 2 px taller than it, at the ceiling of the
  cap that applies now. The part of the bar past it takes a hatch in `--control-line`: new runs
  wait there. A window with no cap, or a cap whose `when` does not hold now, has no line and no
  hatch.
- **The pace** is a small tick under the bar in `--text-3`: where the reading would be if the
  window were spent evenly, which is the share of the window gone since its last reset. Once the cap
  has a deadline (usage-caps slice 4), the tick is the cap's pace line, since that line holds runs.

### Color

The fill and the percent take their color from the distance to the cap. No meter is colored by
default, and none takes `--count`, which marks only what waits on a person.

| State | When | Fill | Percent |
| ----- | ---- | ---- | ------- |
| Under | below the cap by more than 10 points, and at or behind pace | `--text-2` | `--text-2` |
| Near | within 10 points of the cap, or ahead of pace | `--tile-warn` | `--warn-text` |
| At | at or past the cap | `--tile-danger` | `--danger-text` |
| No cap | the window has no cap now | `--text-2` | `--text-2`; ahead of pace still turns it Near |

### Stale and missing

- **Stale**, older than `max_age`: a `clock` icon before the percent, and the fill at 35% opacity.
  The clock and percent take `--text-3`, or `--warn-text` when a cap applies, since the cap then
  holds new runs. The detail says "as of 40 min ago" and, with a cap, "New runs wait for a fresh
  reading."
- **None**: "none" in `--text-3` and a dashed track with no fill. The detail says "Not reported
  yet" and why, such as "no Codex run has read its window".
- **Billed by use**: an account the status line marks `api` shows "api" and no bar, as the cap
  does not apply to it.

### The detail

Hover or focus on the meters, or a tap, opens a 320 px popover on `--surface`, as the Herdr usage
line's popup does. Per account: its full name and "as of 2 min ago"; per window, its name ("7-day
window"), the percent in 17 px, an 8 px bar with the same cap, hatch and pace, then one sentence of
state and one of reset:

- "8 points ahead of an even spend. 9 points left before new runs wait at the cap of 60%
  (weekdays)."
- "Resets in 2 h 10 min." under a day, "Resets Mon 09:00." beyond.

A legend under the windows names the cap line, the pace tick and the hatch. The popover ends with
"Open Costs for spend and usage", which opens the Costs panel's Plan usage section (slice 21).

On a phone the rail is the tab bar, so the same detail heads the More tab as a Plan usage
section, above Reports, Flows, Costs, Journals and Settings. Each meter's accessible name says it
whole: "Claude, 7-day window, 51%, cap 60%, ahead of pace, resets Monday 09:00."

## What each pattern borrows

1. **The runbook.** cockpit lists the steps left to ship a ticket, each with its pull request,
   deploy or command, kept current as they move. Priory widens it from a ticket to a project.
2. **The next move.** cockpit's Home puts the one prioritised question first, with its answers as
   numbered buttons. The Desk already picks the one next thing; it stops one tap short of the
   answer.
3. **Next agent waiting.** One key goes to whoever waits.
4. **While you were away.** cockpit's Recap says, per agent, what it did, the files it changed and
   what it waits for. Since you looked has the events but not the sentence.
5. **Needs you in the sidebar.** cockpit keeps the open questions beside every view, answerable
   there.
6. **The palette.** One box over every command, ticket and session.
7. **Usage bars.** cockpit shows each account's 5-hour and 7-day windows at the top of its
   sidebar.
8. **The prompt queue.** cockpit shows what waits to be typed into a busy agent. Priory queues the
   same prompts and shows them only as `queued` rows in the Activity timeline.

## Decisions

- **Patterns, not the look.** No icon, color, wording or layout comes from cockpit. Every board
  uses Graphite's tokens and Priory's terms.
- **A runbook belongs to a batch.** A project spans issues, stacks, repositories and steps no
  agent does. A batch already orders issues and stacks them; the runbook adds the steps between.
- **A ready step is a desk item, not an ask.** It reaches the person as an ask does, on the Desk
  and as a push, but blocks no agent.
- **Run hands work to an agent.** The browser never runs a command, and the daemon never runs a
  step's command itself. Every command passes through an agent's permissions and, for a tagged
  environment, a command ask.
- **Runbooks live on the log.** Every runner and the diocese read the same steps, and a runner that
  starts later reads the history.
- **An answer from the Desk still arms first.** A command ask keeps Answer… only, since its command
  needs reading.
- **The recap reuses the agent's own words.** What a task did is its latest Progress change, and
  what it waits for is its open ask or wait. No summary is generated for the Desk.
- **Phones keep the tab bar.** The palette, the Needs you column, the usage bars and the next-ask
  key are for wide screens, where the rail and the keys already live.

## Open questions

1. **Which concept holds a project?** Recommendation: the batch, as above. A later slice starts a
   batch from a Linear project or a GitHub label.
2. **May a project grow after the go?** A batch's plan is fixed once it went. Recommendation: let a
   person add issues to a going batch as a new plan revision that keeps the entries already
   started, in its own design note; until then, a runbook can hold operational steps for work
   outside the batch.
3. **Does a merge gate block a workflow's own merge step?** Priory merges nothing itself, but a
   workflow can have a merge step. Recommendation: yes, the step waits while the gate holds, with
   the reason `waits: runbook gate: step 4 of batch 4`.
4. **Where does "live v2026.10.22" come from?** Priory reads no deploy. Recommendation: from the
   version a person types when they mark a deploy step done; a later slice can read GitHub's
   deployment status through the intake.
5. **Is "ready to review" a reminder too?** Recommendation: yes, once per stack, since which stack to
   review next is the runbook's first question; "ready to merge" is a second one.
6. **How many options fit on the next card?** Recommendation: up to 4, each on one line at 390 px;
   otherwise the card keeps Answer… only.
7. **Does the palette run actions, or only open pages?** Recommendation: it opens pages, asks and
   runbooks, and starts Add. An action such as Pause opens its own confirmation.
8. **How are several accounts named in the rail?** A reading is keyed by the account's id, which
   means nothing to a person. Recommendation: the label of the agent's configuration folder the
   factory names, cut to the rail's width with the full name in the detail; "Claude" or "Codex"
   alone when the runner has one account of that kind.
9. **Does a reading past `max_age` with no cap say anything?** Recommendation: yes, the clock and
   "as of 40 min ago" in `--text-3`; only a cap that would fail closed turns it `--warn-text`.

## Later slices

Each slice is one pull request that changes `DESIGN.md` and the code together, after the lead
reviews the boards. Smallest first within each change; change 1 first.

1. Built. Runbooks, change 1: a read-only Runbooks page, one tab per going batch, with its stack steps,
   their pull requests, review states and checks, the header, progress bar and filter. It reads
   `GET /api/runbooks`, built from the batches and tasks listings.
2. Built ([events.md](../reference/events.md#runbooks), [cli.md](../reference/cli.md#asking-for-work),
   [serve.md](../reference/serve.md#runbooks)). Runbooks, change 1: the `priory.runbook.*` messages, their fold
   into each runner's state, and the `priory runbook` command for operational steps, gates, notes, order
   and done. `/api/runbooks` lists the operational steps among the stack steps, each step with its
   gates, and the notes. The page shows an operational step's number, status and title only; slice 3
   adds the gate rows, the command and its environment tag, and counts a `done` step as done in the
   tab. A factory of several runners still refuses batches, so a runbook shows on the page only on
   the batch's own runner.
3. Not built. Runbooks, change 1: operational steps, gates and notes in the view: Add a step, Edit, Move, Add a
   gate, Done, Delete, and the step detail with Copy.
4. Not built. Runbooks, change 1: ready steps: the desk item, its count in the line, the push, and snooze.
5. Not built. Runbooks, change 1: the planning agent's `runbook` field in `result(batch)`, its checks, and its
   proposal published as messages.
6. Not built. Runbooks, change 1: Run…, which requests a task for the step and marks it done with that task.
7. Not built. Runbooks, change 1: merge gates hold a workflow's merge step, once open question 3 is settled.
8. Not built. Runbooks, change 1: the keys and the key hint bar, the `g b` chord, and the Runbook group in the
   `?` sheet.
9. Not built. Runbooks, change 1: Every runbook and Refresh, which polls the runbook's pull requests at once.
10. Built, see [DESIGN.md](../../DESIGN.md#accessibility). Keyboard, change 3: the `g n` chord to
    the ask that ranks first, in the `?` sheet.
11. Built ([DESIGN.md, Desk](../../DESIGN.md#desk), [views.md](../reference/views.md#what-each-panel-shows)).
    Desk, change 2: the next card's options, arm then send, for a non-command ask of up to 4 options.
12. Built ([DESIGN.md, Task detail](../../DESIGN.md#task-detail-and-workflow-grid)). Task page, change 2:
    the same options on each open ask's row.
13. Built. Desk, change 4: the desk listing carries each task's latest progress change and wait, as
    `since_tasks` ([serve.md](../reference/serve.md#desk), [desk.md](../daemon/desk.md#visits-and-changed-marks)).
14. Not built. Desk, change 4: the group head and the folded events in Since you looked.
15. Not built. Frame, change 5: the Needs you column on wide screens.
16. Not built. Keyboard, change 6: the palette over tasks, asks, runbooks and panels, on `Ctrl+P`.
17. Not built. Keyboard, change 6: Add and the confirming actions in the palette, once open question 7 is
    settled.
18. Built ([serve.md](../reference/serve.md#usage)). Rail, change 7: `GET /api/usage`: each account's windows with the reading, its time, `resets_at`,
    the cap's ceiling and `when`, the pace, and the state (fresh, stale, none, api).
19. Not built. Rail, change 7: the meters at the top of the rail, with their four colors and the stale and
    missing states.
20. Not built. Rail, change 7: the detail on hover, focus or tap, and the Plan usage section at the top of More
    on a phone.
21. Not built. Costs, change 7: a Plan usage section in the Costs panel, which the detail links to.
22. Built. Task page, change 8: the Say box lists the queued prompts, in [DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid)
    and [serve.md](../reference/serve.md#task-in-detail).
