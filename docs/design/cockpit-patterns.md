# Patterns from an agent cockpit in the web view

A person who supervises an unattended factory comes back to it a few times a day and wants three
answers fast: what needs me, what happened while I was away, and what is left before this ships.
[cockpit](https://quaresc.github.io/cockpit/), an MIT-licensed layout for the Herdr desktop app
and terminal by quaresc, answers the same questions for a person who sits beside their agents. This
note checks each of its ideas against the web view, ranks them, and splits the kept ones into
slices. It takes interaction and information patterns only. The look stays Graphite, and
[DESIGN.md](../../DESIGN.md) wins where they differ.

The source is two pages: [desktop.html](https://quaresc.github.io/cockpit/desktop.html), the app,
and [terminal.html](https://quaresc.github.io/cockpit/terminal.html), the terminal plugin. Their
screens show a made-up company.

## Where the web view stands

Read from the web view's code and DESIGN.md on `main`:

| Question | Today |
| -------- | ----- |
| Taps from the Desk to an answer | 3: the next card's Answer… or the phone's Answer capsule, then arm, then send. |
| Keys from any page to the next ask | 4: `g a`, `j`, `Enter`. No key opens the ask that ranks first. |
| Panels a `g` chord reaches | 6 of 13: Desk, Asks, Tasks, Runs, Inbox and Queue. Reports, Flows, Costs, Journals, Memories, Settings and Terminal have none. |
| What a returning person reads per task | Since you looked lists every event, one line each, under the task's key. What the task did and what it waits for sit on its page, one tap per task. |
| What the workflow grid says about a step | Its name, its decider and done, current or ahead. Nothing links a step to the pull request or the wait it made. |

## Each idea against the web view

| Idea | The web view has | Missing | Value | Cost |
| ---- | ---------------- | ------- | ----- | ---- |
| The next move, with its choices as buttons | The Desk's next thing card, with the question, why and the recommendation ([DESIGN.md, Desk](../../DESIGN.md#desk)) | The options: one button, Answer…, opens the ask | High: most asks are a plan or a choice the person settles from the card | Low: the ask detail's options component, arm then send |
| Agents grouped by stage, question inline | Ask rows carry their question; Tasks facets by state and workflow ([Tasks panel](../../DESIGN.md#tasks-panel)) | A grouping by step | Low: the Desk already ranks by what waits on a person | Low |
| Answer in place in a chat view of one agent, turns folded | The task page's open asks, Activity timeline with folding, terminal pane and Say ([Task detail](../../DESIGN.md#task-detail-and-workflow-grid)) | Answering an open ask on the task page: its row links to the ask | Medium | Low, once the next card's options exist |
| Recap for a returning person | Since you looked, one group per task ([DESIGN.md, Desk](../../DESIGN.md#desk)); a task's Progress has the latest change and next action | What each task did and waits for, in the group's head; files changed | High: it saves a tap per task every morning | Medium: the Desk's listing gains each task's progress and wait. Files changed needs new data. |
| Runbook: the steps left to ship, linked to PR or deploy | The workflow grid, the PR section's checks and the Activity timeline | A link from each step to what it left, and what the next step waits on | Medium | Medium: reads data the page already loads |
| Review comments collected and sent as one message | Comments on a plan's lines ([plan-comments.md](plan-comments.md)); a pull request's review reaches the agent as one event | Nothing for a factory: diffs are reviewed on GitHub | Low | High |
| Notes on a page element with selector, source and screenshot | Nothing | Everything: it needs a browser beside the agent | Low for an unattended factory | High |
| Next agent waiting key, prompt queue, resume after a restart | Ask detail moves to the next ask after an answer; Say queues until the run is idle ([outbox.md](../daemon/outbox.md)); a restarted daemon resumes a lost run itself ([runs.md](../daemon/runs.md)) | A key from any page to the ask that ranks first; a list of the prompts still queued | Medium for the key, low for the queue | Low |
| Palette and a side panel (diff, files, plan diagram) | `/` searches one list; the `?` sheet and `g` chords ([github-patterns.md](github-patterns.md)); the Flows panel draws the workflow; the GitHub extension sits on the pull request page | One box to find any task, ask, panel or action; a diff beside the agent | Medium for the palette; low for the side panel | Medium for the palette, high for a diff |

## The ranked changes

Ranked by value to a person who supervises from a phone and a laptop: fewer taps to an answer,
a faster read after time away, and a clearer path to a shipped task.

| # | Page | Change | DESIGN.md section | Slices |
| - | ---- | ------ | ----------------- | ------ |
| 1 | Desk | The next thing card shows the ask's options. Each arms first and sends on a second tap. | Desk; Ask detail | 1 |
| 2 | Every page, wide | One key opens the ask that ranks first, from any page. | Accessibility | 1 |
| 3 | Desk | Since you looked opens each task's group with what it did, its state and what it waits for, and folds its events. | Desk | 2 |
| 4 | Task page | An open ask's row shows its options, as the next card does. | Task detail and workflow grid | 1 |
| 5 | Every page, wide | A palette that finds a task, an open ask, a panel or an action. | Accessibility; Frame on a wide screen | 2 |
| 6 | Task page | The workflow grid as a runbook: what each done step left, what each step ahead waits on, and a line of what is left to ship. | Task detail and workflow grid | 1 |
| 7 | Task page | The Say box lists the prompts still queued for the agent. | Task detail and workflow grid | 1 |

Dropped: element notes and the side panel need a browser and a diff beside the agent, which an
unattended factory does not watch. Line-by-line review stays on GitHub, where the agent already
reads it. Resume after a restart is already the daemon's. Grouping by stage adds little to a Desk
that ranks by what waits on a person.

Changes 1, 3, 5 and 6 are drawn as boards, before and after, at 390 px and wide, in light and dark,
in the [cockpit patterns boards artifact](https://claude.ai/artifact/CNtJps7zKipzrqEBkuJbbh). The
artifact is private until its owner shares it. Screenshots of the source pages and of the boards
are in `~/shared/priory-cockpit-patterns/` on the author's machine.

## What each pattern borrows

1. **The next move.** cockpit's Home puts the one prioritised question first, with its answers as
   numbered buttons. The Desk already picks the one next thing; it stops one tap short of the
   answer.
2. **Next agent waiting.** One key goes to whoever waits. On the web view, the ask detail already
   moves to the next ask after an answer; the key gets a person there from anywhere.
3. **While you were away.** cockpit's Recap says, per agent, what it did, the files it changed and
   what it waits for. Since you looked has the events but not the sentence.
4. **Permissions answered in place.** cockpit answers a question inside the agent's conversation.
   The task page is Priory's view of one agent.
5. **The palette.** One box over every command, ticket and session. Priory's lists each have
   their own `/`, and seven panels have no key.
6. **The runbook.** The steps left to ship, each with its pull request or deploy, kept current as
   they move. The workflow grid is the same list without the links.
7. **The prompt queue.** cockpit shows what waits to be typed into a busy agent. Priory queues the
   same prompts and shows them only as `queued` rows in the Activity timeline.

## Decisions

- **Patterns, not the look.** No icon, color, wording or layout comes from cockpit. Every board
  uses Graphite's tokens and Priory's terms.
- **An answer from the Desk still arms first.** Principle 8 holds: a tap on an option arms it, a
  second tap within 4 s sends. A command ask keeps Answer… only, since its command needs reading.
- **The recap reuses the agent's own words.** What a task did is its latest Progress change, and
  what it waits for is its open ask or wait. No summary is generated for the Desk.
- **The runbook is the workflow grid.** It gains links and waits; it is not a new section.
- **Phones keep the tab bar.** The palette and the next-ask key are for wide screens, where the
  rail and the keys already live.

## Open questions

1. **How many options fit on the next card?** Recommendation: up to 4, each on one line at 390 px;
   otherwise the card keeps Answer… only.
2. **Which key opens the next ask?** `n` is Add. Recommendation: the `g n` chord, listed in the `?`
   sheet, which keeps single keys free and follows the WCAG setting that turns them off.
3. **Which key opens the palette?** Recommendation: `Ctrl+K` and `Cmd+K`, as GitHub's command palette
   uses; `/` keeps searching the list in view.
4. **Should the recap say which files a task changed?** The daemon does not record them.
   Recommendation: not in the first slices; a later slice can read the worktree's diff stat at
   each run's end.
5. **Does the palette run actions, or only open pages?** Recommendation: it opens pages and asks,
   and starts Add. An action such as Pause opens its own confirmation, never runs from the box.

## Later slices

Each slice is one pull request that changes `DESIGN.md` and the code together, after the lead
reviews the boards. Smallest first.

1. Keyboard, change 2: the `g n` chord to the ask that ranks first, in the `?` sheet.
2. Desk, change 1: the next card's options, arm then send, for a non-command ask of up to 4
   options.
3. Task page, change 4: the same options on each open ask's row.
4. Task page, change 7: the Say box lists the queued prompts, newest last.
5. Desk, change 3: the daemon's desk listing carries each task's latest progress change and wait.
6. Desk, change 3: the group head and the folded events in Since you looked.
7. Task page, change 6: the workflow grid's links and waits, and the "Left to ship" line.
8. Keyboard, change 5: the palette over tasks, asks and panels.
9. Keyboard, change 5: Add and the confirming actions in the palette, once open question 5 is
   settled.
