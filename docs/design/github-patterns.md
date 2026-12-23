# GitHub's interaction patterns in the web view

A person who runs a factory unattended checks it from a phone in the morning and from a laptop
during the day. GitHub's pages, which that person reads all day, solve the same problems: what is
new, what state a thing is in, what needs me, and how to move fast with a keyboard. This note picks
the GitHub patterns worth taking into the web view, ranks them, and splits each into slices. It
takes interaction and information patterns only. The look stays Graphite, and
[DESIGN.md](../../DESIGN.md) wins where they differ.

Status: partly built. Slices 1 to 9 are built: the task page's pinned header, tabs and Activity
timeline ([DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid)), the changed rows
([desk.md](../daemon/desk.md#changed-marks)), the checks' sum line
([DESIGN.md](../../DESIGN.md#pull-request-summary)) and the `?` sheet with its `g` chords. Slices
10 to 13, the swipe, named saved views and qualifiers, are not built.

## The ranked changes

Ranked by value to a person who runs the factory from a phone and a laptop: fewer taps to the next
ask, faster scanning of what changed overnight, clearer task state.

Changes 1 to 5, the task page's pinned header and tabs, the changed rows, the checks' sum line, the
`?` sheet with its `g` chords, and the Activity timeline, are built:
[DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid) describes them. The rest:

| # | Page | Change | DESIGN.md section | Slices |
| - | ---- | ------ | ----------------- | ------ |
| 6 | Desk, Asks, phone | A swipe on an ask row snoozes it for 1 h. The Snooze button stays. | Touch and gestures; Desk; Asks list | 1 |
| 7 | Every list | Save the current facets and search as a named saved view, kept on this device. | Explorer list | 1 |
| 8 | Every list, wide | Typed qualifiers in the search box, such as `lane:search state:blocked`, that set the same facet chips. | Explorer list; Tasks panel | 2 |

## What each pattern borrows

Patterns 1 to 5 are built. The rest:

6. **Inbox swipes.** GitHub Mobile triages a row with a swipe. Priory's equivalent of "later" is
   Snooze.
7. **Custom filters.** GitHub lets a person name the query they check every morning.
8. **Qualifiers.** GitHub's filters are text, so they can be typed, linked and saved.

## Decisions

The decisions on the task page's tabs, counters and changed dot are built:
[DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid) holds them.

- **Patterns, not the look.** No icon, color, wording or layout comes from GitHub. Every board uses
  Graphite's tokens, Lucide icons and Priory's terms.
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

## Later slices

Each slice is one pull request that changes `DESIGN.md` and the code together, after the lead
reviews the boards.

1. Built: the pinned header and the section tabs. See
   [DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid).
2. Built: the counters on the tabs. See [DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid).
3. Built: the changed tasks in the listings. See [desk.md](../daemon/desk.md#changed-marks).
4. Built: the changed dot and the Changed view. See [DESIGN.md](../../DESIGN.md#tasks-panel).
5. Built: the checks' sum line. See [DESIGN.md](../../DESIGN.md#pull-request-summary).
6. Built: the `?` sheet and the `g` chords. See [DESIGN.md](../../DESIGN.md#accessibility).
7. Built: the setting that turns single-key shortcuts off. See
   [DESIGN.md](../../DESIGN.md#accessibility).
8. Built: the Activity timeline. See [DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid).
9. Built: long runs of events folded. See
   [DESIGN.md](../../DESIGN.md#task-detail-and-workflow-grid).
10. Not built. Desk and Asks, change 6: the snooze swipe, once open question 1 is settled.
11. Not built. Lists, change 7: a named saved view, kept on this device.
12. Not built. Lists, change 8: qualifiers parsed from the search box into facet chips.
13. Not built. Lists, change 8: the chips write their qualifiers back into the box, once open
    question 2 is settled.
