# Patterns from an agent cockpit in the web view

A person who supervises an unattended factory comes back to it a few times a day and wants three
answers fast: what needs me, what happened while I was away, and what is left before this ships.
[cockpit](https://quaresc.github.io/cockpit/), an MIT-licensed layout for the Herdr desktop app
and terminal by quaresc, answers the same questions for a person who sits beside their agents. This
note checks each of its ideas against the web view, ranks them, designs the first one, a Runbooks
page, and splits the kept ones into slices. It takes interaction and information patterns only.
The look stays Graphite, and [DESIGN.md](../../DESIGN.md) wins where they differ.

The source is two pages: [desktop.html](https://quaresc.github.io/cockpit/desktop.html), the app,
and [terminal.html](https://quaresc.github.io/cockpit/terminal.html), the terminal plugin. Their
screens show a made-up company.

## Where the web view stands

Read from the web view's code and DESIGN.md on `main`:

| Question | Today |
| -------- | ----- |
| Places that list the steps left to ship an issue | None. A [batch page](../../DESIGN.md#batch-page-and-lane-graph) lists a batch's entries, and each task page has its own workflow grid and pull request. A deploy, a backfill or a flag lives in the person's head or an issue comment. |
| Taps from the Desk to an answer | 3: the next card's Answer… or the phone's Answer capsule, then arm, then send. |
| Keys from any page to the next ask | 4: `g a`, `j`, `Enter`. No key opens the ask that ranks first. |
| Panels a key reaches | 6 of 13 through `g` chords: Desk, Asks, Tasks, Runs, Inbox and Queue. |
| What a returning person reads per task | Since you looked lists every event, one line each, under the task's key. What the task did and what it waits for sit on its page, one tap per task. |
| Plan usage in the web view | None. The usage cap reads the Claude plan's windows ([usage-caps.md](usage-caps.md)); only the Herdr [usage line](../../DESIGN.md#usage-line) shows a figure. |

## Each idea against the web view

| Idea | The web view has | Missing | Value | Cost |
| ---- | ---------------- | ------- | ----- | ---- |
| Runbook: the steps left to ship, each linked to its PR or deploy | Batches, the workflow grid, the [pull request summary](../../DESIGN.md#pull-request-summary) per task | One list per issue across tasks, repos and manual steps | High: it is what a person checks before saying an issue is shipped | High: a page, log messages, a CLI |
| The next move, with its choices as buttons | The Desk's next thing card, with the question, why and the recommendation ([DESIGN.md, Desk](../../DESIGN.md#desk)) | The options: one button, Answer…, opens the ask | High | Low: the ask detail's options, arm then send |
| A "Needs you" rail of asks answered in place | The Desk's Asks section; the ask drawer beside a list on wide screens ([Ask detail](../../DESIGN.md#ask-detail)) | Open asks beside any page | Medium: wide screens only | Medium: a third column in the frame |
| Agents grouped by stage, question inline | Ask rows carry their question; Tasks facets by state and workflow ([Tasks panel](../../DESIGN.md#tasks-panel)) | A grouping by step | Low: the Desk already ranks by what waits on a person | Low |
| Answer in place in a chat view of one agent, turns folded | The task page's open asks, Activity timeline with folding, terminal pane and Say ([Task detail](../../DESIGN.md#task-detail-and-workflow-grid)) | Answering an open ask on the task page: its row links to the ask | Medium | Low, once the next card's options exist |
| Recap for a returning person | Since you looked, one group per task; a task's Progress has the latest change and next action; the pull request summary has the file count | What each task did and waits for, in the group's head | High: it saves a tap per task every morning | Medium: the desk listing gains each task's progress and wait |
| Plan usage bars at the top of the rail | Readings the usage cap keeps per account and window | An endpoint and a place in the frame | Medium: a person sees a cap coming before runs hold | Low |
| Review comments collected and sent as one message | Comments on a plan's lines ([plan-comments.md](plan-comments.md)); a pull request's review reaches the agent as one event | Nothing for a factory: diffs are reviewed on GitHub | Low | High |
| Notes on a page element with selector, source and screenshot | Nothing | Everything: it needs a browser beside the agent | Low for an unattended factory | High |
| Next agent waiting key, prompt queue, resume after a restart | Ask detail moves to the next ask after an answer; Say queues until the run is idle ([outbox.md](../daemon/outbox.md)); a restarted daemon resumes a lost run itself ([runs.md](../daemon/runs.md)) | A key from any page to the ask that ranks first; a list of the prompts still queued | Medium for the key, low for the queue | Low |
| Palette and a side panel (diff, files, plan diagram) | `/` searches one list; the `?` sheet and `g` chords ([github-patterns.md](github-patterns.md)); the Flows panel draws the workflow; the GitHub extension sits on the pull request page | One box to find any task, ask, panel or action; a diff beside the agent | Medium for the palette; low for the side panel | Medium for the palette, high for a diff |

## The ranked changes

Ranked by value to a person who supervises from a phone and a laptop: a clear path to a shipped
issue, fewer taps to an answer, and a faster read after time away.

| # | Page | Change | DESIGN.md section | Slices |
| - | ---- | ------ | ----------------- | ------ |
| 1 | Runbooks, new | One runbook per issue or epic: its steps from tasks and pull requests, plus manual steps, with Run and Done. | A new Runbooks panel | 7 |
| 2 | Desk, task page | The next thing card, and each open ask's row on the task page, show the ask's options. Each arms first and sends on a second tap. | Desk; Task detail | 2 |
| 3 | Every page, wide | The `g n` chord opens the ask that ranks first. | Accessibility | 1 |
| 4 | Desk | Since you looked opens each task's group with what it did, its state and what it waits for, and folds its events. | Desk | 2 |
| 5 | Every page, wide | A Needs you column of open asks, answered in place, beside any page. | Frame on a wide screen | 1 |
| 6 | Every page, wide | A palette, `Ctrl+P`, that finds a task, an open ask, a runbook, a panel or an action. | Accessibility | 2 |
| 7 | Rail | The plan usage bars, 5 h and 7 d per account, at the top of the rail. | Frame on a wide screen | 2 |
| 8 | Task page | The Say box lists the prompts still queued for the agent. | Task detail | 1 |

Dropped: element notes and the side panel need a browser and a diff beside the agent, which an
unattended factory does not watch. Line-by-line review stays on GitHub, where the agent already
reads it. Resume after a restart is already the daemon's. Grouping by stage adds little to a Desk
that ranks by what waits on a person.

Changes 1, 2 and 4 are drawn at 390 px, and changes 1, 5, 6 and 7 wide, in light and dark, in the
[cockpit patterns boards artifact](https://claude.ai/artifact/CNtJps7zKipzrqEBkuJbbh). The
artifact is private until its owner shares it. Screenshots of the source pages, the owner's
reference for the Runbooks page and the boards are in `~/shared/priory-cockpit-patterns/` on the
author's machine.

## The Runbooks page

### The page

- **Tabs**, one per runbook with steps left, each with its key and "6 to do". `[` and `]` move
  between them. A runbook with nothing left leaves the tabs and stays in Every runbook.
- **Header**: the issue's key in mono and its title, "2 of 8 done, updated 16:35", a progress bar
  in `--text-2` on `--raised`, and three actions in `.btn secondary`: Refresh, Talk and Delete.
- **Filter**: a box that keeps the steps whose title, link or command holds the query, as the
  Tasks search does. Every runbook searches the steps of all runbooks, ended ones too.
- **Steps**: numbered rows of number, status, title and link. A step with a command shows it in
  mono under its title. Add a step ends the list.
- **Notes**: under the steps, the runbook's notes, such as "Deploy api before web: the banner reads
  the new quota fields." A note is plain text. It orders nothing by itself.
- **Step detail**: on a wide screen, a 340 px panel at the right with the picked step's title,
  status, environment, its command in a copyable block, Copy and Edit, who added it and when, and
  Run… and Done at its foot. On a phone the step opens as a page, with Done and Run… in a sticky bar
  like the answer bar.
- **Where it lives**: a rail entry and a tab in More on a phone, the `g b` chord, and a "Runbook"
  link in the context line of each task that belongs to one.

### Steps

A step is one of two kinds.

- **A task step** comes from the runbook's tasks, one step per pull request, or one per task with
  none. It is never stored: each read builds it from the tasks listing, which already lists the
  tasks other runners hold. Its status is the task's and its pull request's live state, in plain
  words: "merged yesterday", "approved, CI green", "CI running", "lint failing", "waits on you",
  "to do". Its link is `repo#number` with the pull request's state, and opens the task page.
- **A manual step** is one a person adds: a command to run, a deploy, a flag to turn on, something
  to watch. It has a title, an optional environment tag such as `prod` or `logs`, an optional
  command, its place in the list, and its status: to do, or done by whom and when. A deploy step
  reads "live" with the version the person typed when they marked it done.

Each status takes a state's stroke icon and word in its role's text color, in a `--radius-sm` tag
with a `--line` edge. No status fills a shape, and only "waits on you" takes `--count`.

### Run and Done

**Run never runs a command from the browser.** Run… arms first, as Cancel does, and the second tap
hands the step to an agent:

1. When the runbook's issue has an active task, Run says to it: "Run step 3 of the ENG-410 runbook:
   `bin/rails quotas:backfill` in prod." The agent runs it under its own permissions. A command
   step with an environment tag reaches the person as a command ask, which needs a second,
   deliberate tap (principle 8).
2. Otherwise Run requests a new task for the issue, with the step as its brief, under the
   factory's usual workflow and approvals.

The step then shows the task or the say it made, and its status follows that task. A step with no
command has no Run.

**Done** marks a manual step done, with who and when, and arms first. A task step has no Done: its
status comes from the task.

### Where a runbook is stored

On the log, so every runner and the diocese's view read the same runbook
([diocese.md](diocese.md)). A runbook's own data is small and a person writes it, so each change is
one message, as a hold is ([runners.md](../daemon/runners.md)):

| Message | Carries |
| ------- | ------- |
| `priory.runbook.created` | the issue or epic key, its title, who |
| `priory.runbook.step` | the issue, the step id, title, environment, command, its place, who; a second one with the same id replaces the step |
| `priory.runbook.done` | the issue, the step id, who, when, and an optional version |
| `priory.runbook.note` | the issue, the note id and its text, or none to remove it |
| `priory.runbook.deleted` | the issue and who |

Each runner folds these messages into its state on its tick, as it does claims. Task steps are
never stored. Delete removes the runbook's manual steps and notes and leaves its tasks alone.
Every write has a `priory runbook` command and an endpoint under `/api/runbooks`, and the view
writes through the endpoint, as Say does.

A step's command is text a person typed. The daemon never runs it, and the agent that gets it
through Run treats it as a request, under its permissions.

### Keys

The key hint bar reads `j k` move, `[ ]` runbooks, `Enter` main action, `v` pick, `e` edit, `a` add,
`/` filter, `m` menu, `Ctrl P` commands, and `?` all keys. They follow the shortcut rules of the
GitHub patterns round: a single key never fires in a field or an open sheet, the device setting
turns every single key off, and the `?` sheet lists them in a Runbook group.

- `Enter` opens the picked step's detail on a phone-width layout and focuses Run… on a wide one.
  Nothing runs from one key press: Run… and Done arm on the first press and send on the second.
- `v` picks the step under the cursor for the detail panel; `e` edits a manual step; `a` adds a
  step after it; `m` opens the step's menu (Copy, Edit, Move, Remove).
- `R` refreshes, `t` opens Talk and `D` arms Delete. `r` and `x` arm Run… and Done.
- `Ctrl+P` and `Cmd+P` open the palette (change 6) on every page, in place of the browser's print.
  They are not single keys, so the setting leaves them on.

## What each pattern borrows

1. **The runbook.** cockpit lists the steps left to ship a ticket, each with its pull request,
   deploy or command, kept current as they move.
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
- **A runbook is per issue or epic, not per task.** An issue's work spans tasks, repositories and
  steps no agent does. The task page keeps its workflow grid, and links to the runbook.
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

1. **Which tasks belong to a runbook?** Recommendation: the tasks whose key is the issue, the
   entries of a batch that holds it, and the tasks related to one of them with `builds-on` or
   `fixes` ([relations.md](../daemon/relations.md)). A person can add or drop a task by hand.
2. **When does a runbook appear?** Recommendation: when a person creates one, and by itself for
   each batch, keyed by the batch. An issue with one task gets none until asked.
3. **Where does "live v2026.10.22" come from?** Priory reads no deploy. Recommendation: from the
   version a person types when they mark a deploy step done; a later slice can read GitHub's
   deployment status through the intake.
4. **May Run say to a task that is asleep or blocked?** Recommendation: a say to a sleeping task is
   kept until it wakes, as today; a blocked task gets a new task instead.
5. **How many options fit on the next card?** Recommendation: up to 4, each on one line at 390 px;
   otherwise the card keeps Answer… only.
6. **Does the palette run actions, or only open pages?** Recommendation: it opens pages, asks and
   runbooks, and starts Add. An action such as Pause opens its own confirmation.
7. **Which usage does the rail show with several accounts?** Recommendation: one pair of bars per
   account a run used in the last 7 days, each named by the account's label, with a bar in
   `--tile-warn` from 80% and `--tile-danger` at the cap's ceiling.

## Later slices

Each slice is one pull request that changes `DESIGN.md` and the code together, after the lead
reviews the boards. Smallest first within each change; change 1 first.

1. Runbooks, change 1: a read-only Runbooks page, one tab per batch, with its task steps, statuses,
   links, header, progress bar and filter. It reads `GET /api/runbooks`, built from the tasks
   listing.
2. Runbooks, change 1: the `priory.runbook.*` messages, their fold into each runner's state, the
   `priory runbook` command, and runbooks for an issue.
3. Runbooks, change 1: manual steps and notes in the view: Add a step, Edit, Done, Delete, and the
   step detail with Copy.
4. Runbooks, change 1: Run…, which says to the issue's task or requests a task, and shows what it
   made.
5. Runbooks, change 1: the keys and the key hint bar, and the Runbook group in the `?` sheet.
6. Runbooks, change 1: Every runbook and Refresh, which polls the runbook's pull requests at once.
7. Runbooks, change 1: deploy status from GitHub, once open question 3 is settled.
8. Keyboard, change 3: the `g n` chord to the ask that ranks first, in the `?` sheet.
9. Desk, change 2: the next card's options, arm then send, for a non-command ask of up to 4 options.
10. Task page, change 2: the same options on each open ask's row.
11. Desk, change 4: the desk listing carries each task's latest progress change and wait.
12. Desk, change 4: the group head and the folded events in Since you looked.
13. Frame, change 5: the Needs you column on wide screens.
14. Keyboard, change 6: the palette over tasks, asks, runbooks and panels, on `Ctrl+P`.
15. Keyboard, change 6: Add and the confirming actions in the palette, once open question 6 is
    settled.
16. Rail, change 7: an endpoint for the usage readings per account and window.
17. Rail, change 7: the bars at the top of the rail.
18. Task page, change 8: the Say box lists the queued prompts.
