# GitHub's interaction patterns in the web view

A person who runs a factory unattended checks it from a phone in the morning and from a laptop
during the day. GitHub's pages, which that person reads all day, solve the same problems: what is
new, what state a thing is in, what needs me, and how to move fast with a keyboard. This note picks
the GitHub patterns worth taking into the web view, ranks them, and splits each into slices. It
takes interaction and information patterns only. The look stays Graphite, and
[DESIGN.md](../../DESIGN.md) wins where they differ.

Status: partly built. Slices 1 to 9 are built: the task page's pinned header, tabs and Activity
timeline ([DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid)), the changed rows
([desk.md](../daemon/desk.md#changed-since-you-looked)), the checks' sum line
([DESIGN.md](../../DESIGN.md#pull-request-summary)) and the `?` sheet with its `g` chords. Slices
10 to 13, the swipe, named saved views and qualifiers, are not built.

## Where the web view stands

Measured on the demo data (`scripts/demo/serve.sh`) at 1280 and 390 px, in light and dark:

| Question | Today |
| -------- | ----- |
| Taps from the Desk to the next ask on a phone | 1, the Answer capsule. Answering takes 2 more: arm, then send. |
| Taps to the Inbox on a phone | 2: More, then Inbox. |
| Keys the web view answers | 6 on every list (`j`, `k`, `Enter`, `Esc`, `n`, `/`), plus `1` to `9` and `s` on an open ask. The key hint bar names 5. No key lists the rest. |
| Sections on the task page, in one scroll | Up to 12: open asks, actions, Say, answered asks, progress, plan, workflow, pull request, feedback, inbox, runs, terminal. Nothing stays pinned. |
| Rows marked as changed since the last visit | None. The Desk's Since you looked strip lists the events, but no list row shows that its task changed. |
| Checks in the pull request summary | One row per check, all with the same weight, and no line that sums them up. |

Two of GitHub's patterns are already in place: rows of state, key, title and a muted line, and
saved views with counts over facet chips. The task page and the lists are where the gap is.

## The ranked changes

Ranked by value to a person who runs the factory from a phone and a laptop: fewer taps to the next
ask, faster scanning of what changed overnight, clearer task state.

| # | Page | Change | DESIGN.md section | Slices |
| - | ---- | ------ | ----------------- | ------ |
| 1 | Task page | A pinned header (back link, state, key, title) with section tabs that carry counts: Task, Asks, PR, Activity, Runs, Terminal. A tab jumps to its section and marks the one in view. | Task detail and workflow grid | 2 |
| 2 | Tasks, Asks | A dot and a semibold title on each row whose task changed since the person last looked, and a Changed saved view on Tasks. | Task row and run row; Tasks panel | 2 |
| 3 | Task page, ask detail | One line that sums up the checks ("1 check failing, 2 passed, 1 skipped"), the failing and running ones open under it, the rest behind Show. | Pull request summary | 1 |
| 4 | Every page, wide | `?` opens a sheet of every key; `g` then a letter opens a panel; the sheet holds the setting that turns single-key shortcuts off. | Accessibility; Frame on a wide screen | 2 |
| 5 | Task page | An Activity timeline that merges answered asks, the task's inbox events and its runs, newest first, with long runs folded. | Task detail and workflow grid | 2 |
| 6 | Desk, Asks, phone | A swipe on an ask row snoozes it for 1 h. The Snooze button stays. | Touch and gestures; Desk; Asks list | 1 |
| 7 | Every list | Save the current facets and search as a named saved view, kept on this device. | Explorer list | 1 |
| 8 | Every list, wide | Typed qualifiers in the search box, such as `lane:search state:blocked`, that set the same facet chips. | Explorer list; Tasks panel | 2 |

The top four are drawn as boards, before and after, at 1280 and 390 px, in light and dark, in the
[GitHub patterns design artifact](https://claude.ai/artifact/NgcCaMDwMxTN9ost8q8tvV). The
artifact is private until its owner shares it. The study of GitHub's pages and the before
screenshots are in `~/shared/priory-gh-patterns/` on the author's machine: `github.md` and
`today/`, indexed by its `README.md`.

## What each pattern borrows

1. **The pull request header.** GitHub keeps the title, the state badge and the tabs with counters
   in view. A counter says where the activity is before a tap. The task page today makes a person
   scroll past the actions and Say box to learn that the pull request has a failing check.
2. **The unread dot.** GitHub's inbox marks unread rows, so "what is new" needs no reading. The
   Desk already records each visit for its Since you looked strip, so the view knows the time.
3. **The merge box.** GitHub sums up the checks in one line and opens only the failures. On a
   phone that saves three rows per pull request and puts the one that matters first.
4. **`?` and `g` chords.** GitHub makes every shortcut findable from one key, and keeps navigation
   on two-key chords so lists keep the single keys.
5. **The timeline.** GitHub puts every kind of event on one rail. A task's answered asks, inbox and
   runs are three lists of the same task's history.
6. **Inbox swipes.** GitHub Mobile triages a row with a swipe. Priory's equivalent of "later" is
   Snooze.
7. **Custom filters.** GitHub lets a person name the query they check every morning.
8. **Qualifiers.** GitHub's filters are text, so they can be typed, linked and saved.

## Decisions

- **Patterns, not the look.** No icon, color, wording or layout comes from GitHub. Every board uses
  Graphite's tokens, Lucide icons and Priory's terms.
- **Task page tabs jump; they are not routes.** A task keeps one address, `/tasks/<id>`. The tabs
  reuse the ask detail's section chips: in-page links that mark the section in view. The full page
  stays readable by scrolling, and a link to a task never lands on a hidden tab.
- **The Asks counter takes `--count`.** It is the one tab that waits on a person. Every other
  counter is `--text-3`, and the PR counter takes its checks' state color, as a state tile does.
- **The changed dot takes `--text`.** Amber marks only what waits on a person (principle 2). The dot
  is a `--radius-full` dot, which DESIGN.md already allows.
- **No key answers in one press.** `1` to `9` keep arming first. GitHub's `e` (done) has no safe
  Priory twin on an ask: Dismiss closes it with no answer and no undo. A Done key could fit a to-do
  or a report's Read, in a later slice.
- **No swipe answers.** A swipe can only snooze, which principle 8 allows, and the Snooze button
  stays for every gesture.
- **The Inbox stays a routing log.** GitHub's Done and Save fit Priory's Desk, which already has a
  finish line. They do not fit the Inbox panel, which lists events no task took.

## Open questions

1. **May a row swipe snooze an ask?** DESIGN.md allows only swipes between asks and tabs, on
   diagrams and the browser's back swipe. Recommendation: allow one row swipe, to snooze for 1 h,
   on the Desk and Asks lists only.
2. **Do typed qualifiers break "nobody has to learn a syntax"?** Recommendation: no, if the chips
   stay the primary way and the qualifiers only mirror them, on wide screens. The older design
   system artifact already names an optional query bar.
3. **What counts as changed?** Recommendation: a new state or step, a new event routed to the task,
   or a new ask. A new run alone does not count.
4. **Is the visit per person or per device?** The daemon stores it per person through
   `POST /api/seen`. Recommendation: per person, so the phone clears what the laptop saw.
5. **Does a tablet with a keyboard get the `?` sheet?** Decided: yes. The sheet opens on any
   press of `?`, whatever the width.

## Later slices

Each slice is one pull request that changes `DESIGN.md` and the code together, after the lead
reviews the boards.

1. Built. Task page, change 1: the pinned header and the section tabs, with no counters
   ([DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid)).
2. Built. Task page, change 1: the counters on the tabs, the PR one from slice 5's sum
   ([DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid)).
3. Built. Rows, change 2: the daemon tells the tasks and asks listings which tasks changed since the
   person's visit ([desk.md](../daemon/desk.md#changed-since-you-looked)).
4. Built. Rows, change 2: the dot, the semibold title and the Changed view on Tasks
   ([DESIGN.md](../../DESIGN.md#tasks-panel)).
5. Built. Pull request summary, change 3: the sum line, failures first, the rest behind Show
   ([DESIGN.md](../../DESIGN.md#pull-request-summary)).
6. Built. Keyboard, change 4: the `?` sheet and the `g` chords, and "? all keys" in the key hint bar
   ([DESIGN.md](../../DESIGN.md#accessibility)).
7. Built. Keyboard, change 4: the setting that turns single-key shortcuts off
   ([DESIGN.md](../../DESIGN.md#accessibility)).
8. Built. Task page, change 5: the Activity timeline, newest first, with the three lists merged
   ([DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid)).
9. Built. Task page, change 5: long runs of events folded behind "12 older events"
   ([DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid)).
10. Not built. Desk and Asks, change 6: the snooze swipe, once open question 1 is settled.
11. Not built. Lists, change 7: a named saved view, kept on this device.
12. Not built. Lists, change 8: qualifiers parsed from the search box into facet chips.
13. Not built. Lists, change 8: the chips write their qualifiers back into the box, once open
    question 2 is settled.
