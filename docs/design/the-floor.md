# The floor: the web view after the prototype

A person who runs a factory on three machines wants two answers from the web view: what each
machine is doing, and what waits on them. Today Work answers the first with lists by turn, machine
or lane, and the Desk answers the second. A prototype redraws both: Work opens on a floor of cards,
one band per machine and one column per stage, and the Desk reads one case or answers a run of
short questions. It also redraws History's costs and gives each abbot three views. This note turns
that prototype into slices that each ship alone, and decides what the prototype left open.

Status: slices 1 to 13 are on `main`.

## What is settled

- The four places stay: Desk, Work, History and Abbots. A laptop gets a top bar in place of the
  rail. A phone keeps its bottom bar, with Add in the middle.
- Work opens on the floor. Each runner gets a band, with a column each for Plan, Build, Review and
  Land. The list by turn stays one press away.
- Every card on the floor has the same height, so rows line up across the columns. A card holds
  two lines of title and two lines of what the agent says, cut with an ellipsis. The reader shows
  the full words. Where the columns stack, on a phone, each card takes its natural height.
- Quick run takes only asks whose every option can be undone. Each answer keeps its own 5 s of
  Undo. A swipe never answers, and a merge never enters.
- On the review page the code gets the window. The description, the guide and the screenshots open
  on request. The rule for split stays as PR #1199 sets it: split only while each side keeps 320 px
  of code.
- One answer rule holds everywhere, as #1197 merged it: one tap with Undo, and a second tap for an
  answer that cannot be undone or that runs on another machine.
- Agent text never poses as Priory's own words. An abbot's sentences start with its name.
- Work, History, Runbooks and Settings open under one title bar. One list of steps, the ladder,
  serves an abbot's plan, a runbook and a task's workflow.

## The prototype in numbers

The prototype is one HTML file with in-memory state. Settings, Prototype states, Busy factory
loads 70 tasks, 41 files, a 5,000-line replay and eight abbots. It was read at 1440, 1280, 768 and
390 px, light and dark. The sizes below come from its CSS.

- A floor card is 126 px tall while the floor is wider than 1,080 px, and 150 px from 741 to
  1,080 px, where its title wraps sooner. Below 741 px of floor, cards take their natural height.
- A Desk row is 56 px: the title on one line, then the recommendation or the stop reason.
- Prose stops at 680 px. Spare width beside the reader carries an outline, facts and
  attachments, from 870 px of reader.
- The review panel starts at 310 px, at most 52% of the window, and a handle resizes it.
- The title bar is sticky, with a 26 px title, 21 px on a phone. Pages under it stop at 1,390 px.
- The ladder's rungs are 26 px arches, one per step, joined by a solid line once done and a dotted
  one before. Each rung names its state in words beside its title.
- A meter is a 6 px bar, 96 px wide, for a budget or a share.
- The cost chart is 230 px tall, 200 px on a phone, with a column per day. This week's bar is
  filled and last week's is outlined, both with arched tops.
- Settings is one page: a 190 px index beside rows up to 720 px wide, each row at least 62 px.
- Prose runs at 14 to 17 px. Titles run at 26 to 30 px, and a cost total at 44 px, 36 px on a
  phone. Keys, times and code run at 12 to 14 px.
- Ink and paper are `#172032` on `#FFFFFF`, or `#F2F5FC` on `#121722` in dark mode. Cobalt
  `#315AE1` marks actions, and red `#AE3040` names stops.

## Pages before and after

```mermaid
flowchart LR
    accTitle: The pages before and after the floor
    subgraph Before
        R[Rail] --> D1[Desk: lists Yours, Snoozed, Answered, All asks]
        R --> W1[Work: by turn, by machine, by lane, with a terminal pane]
        R --> H1[History: feed, Costs and Attention lenses]
        R --> F1[Flows]
        R --> A1[Abbots: Talk, Work, Journal, Watching]
        R --> B1[Runbooks]
        R --> J1[Journals]
        R --> M1[Menu: Appearance, Notifications, Memories]
    end
    subgraph After
        T[Top bar, or bottom bar on a phone] --> D2[Desk: Stopped, Decide, Limits, Anytime, Later]
        D2 --> Q2[Quick run]
        T --> W2[Work: the floor]
        W2 --> L2[By turn]
        W2 --> B2[Runbooks]
        T --> H2[History: Feed and Costs]
        T --> A2[Abbots: Talk, Watching, Plan]
        T --> S2[Settings: one page of rows]
    end
```

In words: before, a rail held eight places. After, the top bar holds the four places, Search, Add
and Settings. Quick run opens from the Desk, and By turn and Runbooks from Work. Each abbot has
Talk, Watching and Plan. Flows, Journals, Memories, Appearance, Notifications and the machines
become rows of Settings. Costs becomes a tab of History.

## Decisions

### 1. Stages

A step gets one of the four stages from a new optional key, `stage`, with the value `plan`,
`build`, `review` or `land`. With no key, Priory works the stage out from what the step already
declares, by the first rule that matches:

1. A step with `effect = "irreversible"` is Land.
2. A step that no reversible or irreversible step can come before is Plan when it is a human
   step, or when its effect is `read` or `none`.
3. A model or code step with `effect = "reversible"` is Build.
4. Every other step is Review: a human step after a write, or a read after a write.

```mermaid
flowchart TD
    accTitle: How a step becomes a stage
    S[A step] --> K{Has a stage key?}
    K -- yes --> V[That stage]
    K -- no --> I{effect irreversible?}
    I -- yes --> Land
    I -- no --> U{Can a write come before it?}
    U -- no --> P{Human step, or effect read or none?}
    P -- yes --> Plan
    P -- no --> B
    U -- yes --> B{Model or code step, effect reversible?}
    B -- yes --> Build
    B -- no --> Review
```

In words: a `stage` key wins. Without one, an irreversible step is Land. A step before any write is
Plan when a person decides it or it only reads. A reversible model or code step is Build.
Everything else is Review.

Over the 65 steps of the 23 example workflows, the rule gives 18 Plan, 20 Build, 12 Review and 15
Land. Every `open-pr` step is Land, every `approve-pr` step is Review, and every first `read` step
is Plan. The rule misses where a step's effect does not say its purpose. Groom's first step writes
a plan file, so it lands in Build, and its `review` step is reversible, so it lands in Build too.
Those workflows add the key.

Why: `decides` and `effect` are already checked on every step, so a factory that changes nothing
still gets a floor that reads left to right. A rule on step ids would guess from words.

`priory check` says nothing about a missing key, so a factory that changes nothing stays clean. It
refuses an unknown value with the step's line. `priory check --explain` adds a table of each
step's stage and whether the key or the rule gave it. `priory draw` puts each stage's steps in a
Mermaid subgraph.

A task between steps sits at the step its last outcome led to. The floor's columns hold only
running tasks and tasks that wait on a person. A queued, waiting or asleep task folds into its
band's "Queued and waiting" row, which names its next step and that step's stage. A task that ends
leaves the floor for the band's "Answered" fold and History.

### 2. What the agent is doing

Each card holds one sentence. Every source below exists without a model call, and all of them
come from the run's transcript, whose path `runs.transcript` holds. `priory-runtime`'s
`transcript.rs` already parses it for usage, open tool calls and shell calls.

- **The last tool call.** The newest `tool_use` block in the transcript, for any tool. Priory
  renders it through a fixed template: "Running `cargo test`", "Editing `src/serve.rs`", "Reading
  `docs/prd.md`". These are Priory's words about the agent, drawn in Priory's muted style. The
  guard's trace records are not the source: they hold only the calls the guard matches, such as
  Bash, MCP tools and file writes under Claude Code.
- **The agent's last message.** The first sentence of the newest assistant text in the
  transcript, cut at 140 characters.
- **The agent's progress.** The `progress` tool's `latestChange` counts as a message.

The card shows the newest of these. A message or progress line is drawn as the agent's words,
under its face and name, the only place agent text appears on a card. A task that waits shows
Priory's own line in place of any agent text: "Your turn", the stop reason, "Waiting for room".

With no source yet, the card shows the step and its age in Priory's voice: "On `implement` for 3
min". Nothing is ever made up. A Claude cloud run writes no transcript on the runner, so it shows
that line until its result.

The runner reads the transcript's tail at most once every 10 seconds per busy run, as `serve`
reads the terminal's tail today. The sentence shows its age once it is 2 minutes old. Once the
newest source is 10 minutes old on a busy run, Priory's own "No word for 12 min" replaces it, as
Work's quiet warning does today.

Another runner's view gets the sentence through `priory.task.posted`, which gains `stage` and
`doing`: its text, its source and its time. A runner posts `doing` at most once a minute per task,
so another machine's card can lag by a minute plus the log's delay, and it shows the age. Before a
sentence leaves the runner, it goes through the same redaction as the terminal's tail, and the
worktree's path is cut from file names. The terminal tail itself still never crosses the log.

Why not the terminal tail: it is the last visible row of the screen, often a spinner or a box
edge, read only on the runner that owns it.

### 3. Faces

Each agent gets a pixel face: one of 4 body shapes, one of 3 eye shapes and one of 12 colours. The
web view draws it from a hash of the agent's folder name. Two runners with the same factory draw the
same face without sending anything. Within one factory, a name whose face matches an earlier name's,
in sort order, takes the next free face, so the factory's agents never share one. An abbot keeps
the avatar it has today, and an abbot without one gets a pixel face too.

Colour never stands alone. The name sits beside every face, and the 12 faces differ in shape as
well as colour, so a person who cannot tell two colours apart still tells two faces apart. Each
colour keeps a contrast of 3:1 on the card in both modes and in every theme.

Why a hash: agents have no id beyond their folder name, and a face kept in a table would need a
sync.

### 4. Themes

DESIGN.md lets a theme set only colours and the three font roles. The layout, sizes and type scale
belong to the structure, the same for every theme. So the floor, the bars, the ladder, the card
sizes and the new type scale reach all six themes at once.

The prototype's colours and fonts become a seventh theme, Cobalt:

- **A person who never picked a theme** gets Cobalt: `boot.js` falls back to it in place of
  Graphite when `priory.theme` is empty.
- **A person who picked a theme** keeps it. On their first visit after the update, the Desk shows
  one line above its list: "Priory has a new look, Cobalt." with a "Try Cobalt" button and a close
  button. Either answer stores `priory.cobalt` on the device, and the line never shows again on
  that device. Trying Cobalt sets `priory.theme`, so Appearance can switch back.
- **The modes** stay as they are. The top bar's moon or sun button pins light or dark, and
  Settings, Appearance keeps System beside the seven theme cards.

Why a new theme and not a new Graphite: Graphite's character, a grey ramp with amber for what waits
on you, is someone's choice. Cobalt's blue and red are a different one.

### 5. What each page loses

Every component in [DESIGN.md's index](../../DESIGN.md#index-of-components), and the frame around
them, has a row. "Stays" means every action and fact keeps its place, restyled.

| Today | After |
| ----- | ----- |
| Rail | The top bar on a laptop: the four places, Search, Add, the mode button and Settings. Flows, Journals and the Menu move to Settings. Runbooks moves to Work's title bar. Each abbot's waiting count moves to Abbots' directory. |
| Phone tab bar | Desk, Work, Add, History, Abbots. Menu moves to the top bar's Settings button. |
| Popup menus | Stays. |
| Turn marks | Stays. On the floor, a card's colour and its "Your turn" or "Stopped" word carry the turn. |
| State tile | Stays. On a ladder, each rung's word names its state. |
| Explorer list | Stays in By turn and the Desk list. The view chips became the Desk's All, Quick, Read and Stopped, and then its four bands. |
| Desk | Stays, as a 56 px list and a reader. The turn strip is dropped: the list sits beside the reader, and "2 of 9" with Previous and Next keeps the place. Snoozed becomes Later. Answered moves to History's Since I looked. All asks moves to Search's Asks group and History's Asks filter. The quiet Desk becomes the "You're caught up" page, with the same parts. Banners stay above the list. |
| Factory menu | The factory's name in the top bar switches factories. Its other rows, and Sign out, move to Settings. |
| Search | Stays, with every group and filter chip. It gains Commands: Add task, Switch theme, Keyboard shortcuts, Switch factory. |
| Memory candidates | Each candidate also shows as a Read turn on the Desk. The full list is a row of Settings. |
| History | Stays as Feed: range, filter chips, groups and Retry. Costs moves to its Costs tab. Machine coverage sits beside both, so an offline laptop is named, not shown idle. |
| Unrouted events | Stays: the Desk card acts, the feed's filter reads. |
| Add | Stays, from the top bar or the phone's middle button. |
| Asks list | Moves to History's Asks filter, with its facets and sections. |
| Routed ask | Stays. |
| Another runner's ask | Stays. Its second tap follows the one answer rule. |
| Ask detail | Stays as the reader. Its answer bar gains the star on the recommended option, and a row too narrow for every option stands them in a column. |
| Markdown | Stays. |
| Link cards | Stays, in the reader's attachments. |
| Review | Stays, with every key. Files, Description, Guide and Screenshots become panel tabs that open on request. The guide still starts writing on open, and a strip says when it is ready. |
| Pull request summary | Stays. |
| Trace waterfall and run blocks | Stays on the task page. |
| Answer history | Stays. |
| Appearance screen | Moves to Settings, Appearance: the three modes, seven theme cards and single keys. |
| Notifications screen | Moves to Settings, Notifications, with all seven kinds. |
| Task row and run row | Stays in By turn, the folds and History. |
| Another runner's task | Stays. Its card on the floor opens it. |
| Work | The floor. By machine is the floor's bands. By lane is dropped as a grouping: By turn's lane filter replaces it. Moving queued work, by menu, drag or `Alt+↑/↓`, stays in By turn's Waiting for room group, with lane caps and Up next. Give to machine moves to the task page. The side pane's terminal moves to the task page. `m` toggles Floor and By turn. |
| Task detail | Stays, under a back bar. The workflow is a ladder: a rung per step, with each run's model, tokens and time. An About list holds machine, lane, workflow and step, age, and spend so far. Say is the "Steer" box under the agent's words. |
| Batch page and lane graph | Stays. |
| Panel chrome | Stays. Work, History, Runbooks and Settings share the title bar. |
| Terminal pane | Stays on the task page, beside the ladder. |
| Reports and tables | Stays. |
| Reports panel | Stays in History. |
| Flows panel | A row per workflow in Settings, Workflows, with its steps as a chain and the tasks that use it now. The row opens the full panel, with its counts per irreversible step. |
| Costs panel | Moves to History's Costs tab, below. Every number stays: the tiles, merges per day, Split by, scores and pass rates, and Attention. |
| Journals panel | A row per journal in Settings, Journals. It stays on each abbot's page. |
| Abbot panel | A directory with face, last line, spend against cap, next wake and plan step. Each abbot has Talk, Watching and Plan, below. Needs you moves to the Desk, where an abbot's asks are turns, and a count stays in the directory. Workers show under the plan steps that gave them out, or in the wake log. Closed this week ends the Plan view. Reordering stays in the directory's Edit order. |
| Runbooks page | Stays, under the title bar. Each runbook's steps are a ladder, with every step action. The list beside them shows each runbook's steps done. |
| Buttons and inputs | Stays. |
| Empty, loading and error states | Stays, redrawn as the prototype's state pages. |
| Motion | Stays. The cost chart's bars rise once, and not under reduced motion. |

### 6. Watching, Plan and Costs: where each fact comes from

The prototype draws facts that the server may not hold. A fact with no record either gets a server
slice or is left out. Nothing is drawn from a guess.

| Fact | Record today | After |
| ---- | ------------ | ----- |
| Next wake | `/api/abbots/{id}`: each automation's `next`, each project's `next_wake` | The earliest, with the trigger that fires it |
| Why it wakes then | The automation's `when`, such as "Weekdays at 07:00" | Drawn as the rule's words. A cadence that changes during a rollout has no record and is left out |
| Each thing watched and its rule | `automations`: trigger, source, `on`, `when` | Drawn |
| A watch's latest reading | The newest of `wakes` from that trigger: its time and title | "Woke at 13:58: deploy to shop/main". A measured value against a threshold, such as "312 ms now", has no record and is left out, with its meter |
| Wake log: time, cause, cost | `wakes`: `at`, `trigger` or `source`, `what`, `verdict`, `cost`, the newest 10 | Drawn. `verdict` is only the outcome word, so the abbot's words, after its name, come from the `triage` entry of its journal for the same wake. With none, Priory says the outcome in muted text |
| Wake now | None: DESIGN.md keeps no Wake now, since the server has no write | Left out. A message in Talk wakes the abbot, within its caps |
| The plan's steps | The project's `plan` document: each issue's id, title, `waits` and `done`. The API serves only `progress` and the first 3 not done | Slice 11 serves every issue |
| A step's state | `done` in the plan; the state of the worker task keyed by the issue id | Slice 11 joins them: done, running, your turn, stopped, waiting on `waits`, or next |
| The tasks given out under a step | `workers`, keyed by the issue id | Slice 11 lists each step's tasks |
| A note under each step | None: the plan document holds a title per issue | Left out |
| A plan for an abbot with no project | None | Left out: its Plan view says it has no project |
| Cost per day on one machine | `priory.step.cost` from each runner, counted by its record's time. `/api/costs` sums every runner's days | Slice 9 adds `machine` to `/api/costs` |
| The same weekday a week earlier | `/api/costs` `days` covers the current and the previous window | Drawn |
| What landed each day | `days.merges` and lines added; the titles are in History's Landed group | The count and lines. Slice 9 adds up to 3 merged titles per day |
| By workflow | `split` with `by=workflow` | Drawn as shares |
| Costliest tasks | None: no split by task | Slice 9 adds `task` to `by` |
| Machine coverage | `runners`: `last_seen` and `last_cost` | Drawn |

**A day a machine was offline.** A runner sends its cost messages when it is back, and each counts
at its record's time. So a day after a runner's `last_cost`, while its `last_seen` is stale, is
unknown, not zero. On that machine's chart the day draws an outlined empty column labelled "No
record", and the caption says "Laptop's costs since Thursday have not reached this machine". The
week's total names the machine it leaves out. A day before `last_cost` with no record from the
machine is a real zero, and draws as $0.00. When the runner comes back, its days fill in.

### 7. Type

Cobalt uses Geist and Geist Mono, from the npm package `geist` 1.10.0, released 2026-12-10, under
OFL-1.1 with no Reserved Font Name. The owner approved this dependency. No npm package joins the
build. The two `woff2` files join `design/fonts/` with their license, as the other eight families
did.

| File | As the prototype embeds it | Subset |
| ---- | -------------------------- | ------ |
| Geist, weights 400 to 700 | 69,764 B | 23,820 B |
| Geist Mono, weights 400 to 600 | 71,196 B | 24,524 B |
| Together | 140,960 B | 48,344 B |

The subset keeps Google Fonts' Latin range and the weights the prototype uses, 400 to 690 in Geist
and 400 to 600 in Geist Mono. Glyphs outside it, such as ★, fall back to a system font.

Graphite's Instrument Sans and JetBrains Mono weigh 61,524 B, so a person on Cobalt downloads
13,180 B less than on Graphite. The binary grows by 48,344 B, since the other themes keep their
fonts.

## Later slices

Slices 1 to 12 are built. Each slice is one pull request that leaves every page whole, and each updates
DESIGN.md for what it changes. Each web slice runs its stories at 1440, 1280, 768 and 390 px, light
and dark.

1. **Look and frame.** Built. Cobalt in `themes.css`, the new type scale in `structure.css`, Geist in
   `design/fonts/`, served by `serve.rs`. The top bar and the phone's bottom bar replace the rail,
   and the Desk offers Cobalt once to a person with a theme. A person sees the new look on every
   page, and their own theme if they picked one. Proof: Shell stories in every theme, a story of
   the offer answered both ways, and `web:check` finds the license files.
2. **Desk.** Built. 56 px rows, the four filters and Later, the reader with its 680 px measure and side
   facts, the dock with the star and the options sheet. Proof: Desk stories, including a row too
   narrow for its options, and the `Undo.test.jsx` walk.
3. **Quick run.** Built. A page from the Desk that lists asks whose every option `holdable` allows, on
   this runner, with no command. Each answer keeps its own 5 s strip; `J`, `K`, digits and `Z`
   work; a swipe only moves. Proof: a story with a merge ask and another runner's ask, both absent,
   and three answers taken back in turn. An ask with a picture, a link, a plan or a text over 280
   characters leaves the Quick filter for Read, and a held answer leaves the Desk's counts.
4. **Review.** Built. Panel tabs on request, the code across the window, the resize handle, the
   guide's strip at a fixed height, and a sheet over the code below 1024 px. The address names the
   tab in `place`, and the device keeps the width and the last tab. Proof: `ReviewPanel.stories.jsx`
   and the review stories. #1199's width stories keep their play functions; two of them now open
   the Files panel first, at its widest and at 600 px, to keep the diff at the width they measure.
   This slice rebuilds `dist/diff/page.js` and the small part of `app.js` that holds the route.
5. **Stages on the server.** Built. The `stage` key and the rule in `priory-factory`, the
   schema, the `workflows.md` key table, `check --explain`, `draw`, and `stage` in the task list,
   the task view and `priory.task.posted`. The daemon records each step's stage in the state file
   when it starts and reloads, so every listing reads it without the factory. A changed stage posts
   each active task once. Desk items carry none: the floor reads it from the list by task. Stage
   joins the PRD's Concepts table. Proof: a test that runs the rule over the examples and expects
   18, 20, 12 and 15, which it gives.
6. **The agent's sentence on the server.** Built. `doing` in the task view and in
   `priory.task.posted`, from the transcript's last tool call and last message and from progress,
   redacted. Proof: tests per source, for the order, the 10 minute fall back, the once-a-minute
   post and the redaction.
7. **The floor.** Built. Bands, columns, cards of one height, faces, folds, the stopped count that jumps
   to its card, the phone's runner switch, and By turn behind `m`. Proof: Busy factory stories that
   check every card in a row has the same height on a laptop and natural heights on a phone, and a
   test for the face hash.
8. **Title bar and ladder.** Built. The title bar for Work, History, Runbooks and Settings,
   and the ladder. The task page and the runbooks page draw their steps as ladders, and the task
   view gives `spent_usd`. The meter moves to slice 10, with the Costs tab it reads. Proof: stories
   of a ladder in each state, a task page and a runbook with a stopped step.
9. **Costs on the server.** Built. `machine` for `/api/costs`, `task` for `by`, and each day's merged
   titles. Proof: tests of a day per machine, a runner whose costs arrive late, and the costliest
   tasks.
10. **History.** Built. Feed and Costs tabs, Machine coverage, the chart against last week, the rows by
    day, By workflow with the meter, Costliest tasks, and the kept tiles, scores and Attention. The
    Asks filter gains its facets and sections. Proof: stories with an offline runner whose days draw
    "No record" and fill in once its costs arrive, a first day, an empty day, 500 feed rows and a
    failed read. Three facts of the prototype have no record and are left out: a feed per machine,
    since `/api/history` takes no machine, attention per machine, which `/api/attention` refuses,
    and a link from a costly task to its page, since `by=task` names a key and no task id.
11. **Abbots on the server.** Built. Every plan issue in `/api/abbots/{id}`, each with its state and the
    tasks given out for it. Proof: tests of a plan with done, running, waiting and stopped issues,
    and a plan written as Markdown.
12. **Abbots.** Built. The directory, and Talk, Watching and Plan. Proof: stories with eight abbots,
    a project plan, an abbot with no project, one with no trigger, one paused, one capped, one on an
    offline machine and a read that failed. The wake log reads each wake's sentence from the abbot's
    `triage` journal entries, and the directory each abbot's last line from its `said` entries.
    Five facts of the prototype have no record and are left out: Wake now, a measured value against
    a threshold, a note under each step, a cadence that changes during a rollout, and Unread.
13. **Settings and the rest.** Built. One page of rows with its index: Appearance, Factory with its
    machines and autopilot, Notifications, Workflows, Journals, Memories and Sign out. The factory
    menu and its sheet are gone, and the factory's name links to Settings' Factory group. Search's
    Do group gains Switch theme. A journal's summary shows its plain words, not its Markdown. Proof:
    stories of one machine and several, no workflow, a journal and a memory candidate waiting,
    notifications blocked, offline, a read that failed and a second factory's name. Two facts of
    the prototype have no record and are left out: the version, which no endpoint gives, and the
    switch between factories, since a server serves one factory. Left for later: Switch factory in
    Search, which waits on that switch, and the class names in `app.css` that no source names,
    most of them built from a state at run time, which need a check by hand.

Slices 5, 6, 9 and 11 rebuild no bundle, so they run beside any other slice and beside each other.
Every other slice rebuilds `dist/app.js`, so they run one after another. Slice 7 waits for 1, 5
and 6. Slice 10 waits for 8 and 9, and slice 12 for 8 and 11.
