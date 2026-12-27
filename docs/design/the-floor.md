# The floor: the web view after the prototype

A person who runs a factory on three machines wants two answers from the web view: what each
machine is doing, and what waits on them. Today Work answers the first with lists by turn, machine
or lane, and the Desk answers the second. A prototype redraws both: Work opens on a floor of cards,
one band per machine and one column per stage, and the Desk reads one case or answers a run of
short questions. This note turns that prototype into slices that each ship alone, and decides what
the prototype left open.

Status: designed, in part a draft. No slice is on `main`. The prototype is getting one more pass,
so the sizes below, the new places in the table under decision 5 and the slices are a draft until
that pass lands. The four places, the floor and the quick run stay.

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
- Agent text never poses as Priory's own words.

## The prototype in numbers

Draft: these numbers come from the prototype before its last pass. The prototype is one HTML file with in-memory state. Settings, Prototype states, Busy factory
loads 70 tasks, 41 files, a 5,000-line replay and eight abbots. It was read at 1440, 1280, 768 and
390 px, light and dark. The sizes below come from its CSS.

- A floor card is 126 px tall while the floor is wider than 1,080 px, and 150 px from 741 to
  1,080 px, where its title wraps sooner. Below 741 px of floor, cards take their natural height.
- A Desk row is 56 px: the title on one line, then the recommendation or the stop reason.
- Prose stops at 680 px. Spare width beside the reader carries an outline, facts and
  attachments, from 870 px of reader.
- The review panel starts at 310 px, at most 52% of the window, and a handle resizes it.
- Prose runs at 15 to 17 px, titles at 26 to 38 px, and keys and code at 12 to 14 px.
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
        T[Top bar, or bottom bar on a phone] --> D2[Desk: All, Quick, Read, Stopped, Later]
        D2 --> Q2[Quick run]
        T --> W2[Work: the floor]
        W2 --> L2[By turn]
        W2 --> B2[Runbooks]
        T --> H2[History: Feed and Costs]
        T --> A2[Abbots: talk, with Work, Journal and Watching beside it]
        T --> S2[Settings: Appearance, Notifications, Workflows, Journals, Memories]
    end
```

In words: before, a rail held eight places. After, the top bar holds the four places, Search, Add
and Settings. Quick run opens from the Desk, and By turn and Runbooks from Work. Flows, Journals,
Memories, Appearance and Notifications become sections of Settings. Costs becomes a tab of History.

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

Each card holds one sentence. Every source below exists without a model call:

- **The last tool call.** The `PreToolUse` hook already reaches the guard for Bash, MCP tools,
  Read, Edit, Write, MultiEdit and NotebookEdit under Claude Code, and for every tool under Codex.
  The daemon records each guarded call as a trace record. Priory renders the latest one through a
  fixed template: "Running `cargo test`", "Editing `src/serve.rs`", "Reading `docs/prd.md`".
  These are Priory's words about the agent, drawn in Priory's muted style.
- **The agent's last message.** `runs.transcript` holds the transcript's path, and
  `priory-runtime`'s `transcript.rs` already parses it for usage and shell calls. A new reader takes
  the first sentence of the last assistant text, cut at 140 characters.
- **The agent's progress.** The `progress` tool's `latestChange` counts as a message.

The card shows the newest of these. A message or progress line is drawn as the agent's words,
under its face and name, the only place agent text appears on a card. A task that waits shows
Priory's own line in place of any agent text: "Your turn", the stop reason, "Waiting for room".

With no source yet, the card shows the step and its age in Priory's voice: "On `implement` for 3
min". Nothing is ever made up. A Claude cloud run has no hooks, so it shows that line until its
result.

The sentence shows its age once it is 2 minutes old. Once the newest source is 10 minutes old on
a busy run, Priory's own "No word for 12 min" replaces it, as Work's quiet warning does today.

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
belong to the structure, the same for every theme. So the floor, the top bar, the card sizes and
the new type scale reach all six themes at once.

The prototype's colours and fonts become a seventh theme, Cobalt. Cobalt becomes the default
for a person who never picked a theme: `boot.js` falls back to it in place of Graphite when
`priory.theme` is empty. A person who picked any theme keeps it, because Settings stored their
pick. The three modes stay as they are. The top bar's moon or sun button pins light or dark, and
Settings, Appearance keeps System.

Why a new theme and not a new Graphite: Graphite's character, a grey ramp with amber for what waits
on you, is someone's choice. Cobalt's blue and red are a different one.

### 5. What each page loses

Every component in [DESIGN.md's index](../../DESIGN.md#index-of-components), and the frame around
them, has a row. The left column, today's actions and facts, is final. The right column is a draft
until the prototype's last pass. "Stays" means every action and fact keeps its place, restyled.

| Today | After |
| ----- | ----- |
| Rail | The top bar on a laptop: the four places, Search, Add, the mode button and Settings. Flows, Journals and the Menu move to Settings. Runbooks moves to Work's title bar. Each abbot's waiting count moves to Abbots' directory. |
| Phone tab bar | Desk, Work, Add, History, Abbots. Menu moves to the top bar's Settings button. |
| Popup menus | Stays. |
| Turn marks | Stays. On the floor, a card's colour and its "Your turn" or "Stopped" word carry the turn. |
| State tile | Stays. |
| Explorer list | Stays in By turn and the Desk list. The view chips become the Desk's All, Quick, Read and Stopped. |
| Desk | Stays, as a 56 px list and a reader. The turn strip is dropped: the list sits beside the reader, and "2 of 9" with Previous and Next keeps the place. Snoozed becomes Later. Answered moves to History's Since I looked. All asks moves to Search's Asks group and History's Asks filter. The quiet Desk becomes the "You're caught up" page, with the same parts. Banners stay above the list. |
| Factory menu | The factory's name in the top bar switches factories. Its other rows move to Settings. Sign out moves to Settings. |
| Search | Stays, with every group and filter chip. It gains Commands: Add task, Switch theme, Keyboard shortcuts, Switch factory. |
| Memory candidates | Each candidate also shows as a Read turn on the Desk. The full list moves to Settings, Memories. |
| History | Stays as Feed: range, filter chips, groups and Retry. Costs and Attention move to its Costs tab. A Machine coverage box joins the feed, so an offline laptop is named, not shown idle. |
| Unrouted events | Stays: the Desk card acts, the feed's filter reads. |
| Add | Stays, from the top bar or the phone's middle button. |
| Asks list | Moves to History's Asks filter, with its facets and sections. |
| Routed ask | Stays. |
| Another runner's ask | Stays. Its second tap now follows the one answer rule. |
| Ask detail | Stays as the reader. Its answer bar gains the star on the recommended option, and a row too narrow for every option shows "N options" for a sheet. |
| Markdown | Stays. |
| Link cards | Stays, in the reader's attachments. |
| Review | Stays, with every key. Files, Description, Guide and Screenshots become panel tabs that open on request. The guide still starts writing on open; a strip says when it is ready. |
| Pull request summary | Stays. |
| Trace waterfall and run blocks | Stays on the task page. |
| Answer history | Stays. |
| Appearance screen | Moves to Settings, Appearance, with modes, seven theme cards and single keys. |
| Notifications screen | Moves to Settings, Notifications, with all seven kinds. |
| Task row and run row | Stays in By turn, the folds and History. |
| Another runner's task | Stays. Its card on the floor opens it. |
| Work | The floor. By machine is the floor's bands. By lane is dropped as a grouping: By turn's lane filter replaces it. Moving queued work, by menu, drag or `Alt+↑/↓`, stays in By turn's Waiting for room group, with lane caps and Up next. Give to machine moves to the task page. The side pane's terminal moves to the task page. `m` toggles Floor and By turn. |
| Task detail | Stays. Its stage rail names the four stages. |
| Batch page and lane graph | Stays. |
| Panel chrome | Stays. |
| Terminal pane | Stays on the task page. |
| Reports and tables | Stays. |
| Reports panel | Stays in History. |
| Flows panel | Moves to Settings, Workflows. Its steps show their stage. |
| Costs panel | Moves to History's Costs tab: the Each day chart first, then Split by, scores and Attention. |
| Journals panel | Moves to Settings, Journals, and stays on each abbot's page. |
| Abbot panel | A directory with face, last line, spend against cap and next wake. Talk takes the middle. Work, Journal and Watching sit beside it on a laptop, and in one fold on a phone. Reordering stays in the directory's Edit order. |
| Runbooks page | Stays, opened from Work's title bar. |
| Buttons and inputs | Stays. |
| Empty, loading and error states | Stays, redrawn as the prototype's state pages. |
| Motion | Stays. |

Three things the prototype dropped come back, at these places:

- **The cost chart.** History, Costs opens on `DayChart`, the Each day bars of both weeks with
  merges under them, above "By workflow".
- **Watching.** On a laptop it is the third section beside an abbot's talk, after Work and Journal.
  On a phone the fold reads "Work, Journal and Watching".
- **An abbot's plan.** The Work section keeps the project tabs, the "3 of 8 issues done" bar and
  "Next in the plan", above the workers.

### 6. Type

Cobalt uses Geist and Geist Mono, from the npm package `geist` 1.10.0, released 2026-12-10, under
OFL-1.1 with no Reserved Font Name. The owner approved this dependency. No npm
package joins the build. The two `woff2` files join `design/fonts/` with their license, as the
other eight families did.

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

Draft until the prototype's last pass. None is built yet. Each slice is one pull request that leaves every page whole, and each updates DESIGN.md for what
it changes. Each runs its stories at 1440, 1280, 768 and 390 px, light and dark.

1. **Look and frame.** Cobalt in `themes.css`, the new type scale in `structure.css`, Geist in
   `design/fonts/`, served by `serve.rs`. The top bar and the phone's bottom bar
   replace the rail. A person sees the new look on every page, and their own theme if they picked
   one. Proof: Shell stories in every theme; `web:check` finds the license files.
2. **Desk.** 56 px rows, the four filters and Later, the reader with its 680 px measure and side
   facts, the dock with the star and the options sheet. Proof: Desk stories, including a row too
   narrow for its options and the `Undo.test.jsx` walk.
3. **Quick run.** A page from the Desk that lists asks whose every option `holdable` allows, on
   this runner, with no command. Each answer keeps its own 5 s strip; `J`, `K`, digits and `Z`
   work; a swipe only moves. Proof: a story with a merge ask and another runner's ask, both absent,
   and three answers taken back in turn.
4. **Review.** Panel tabs on request, the code across the window, the resize handle. Proof: the
   review stories, and #1199's width stories unchanged. This slice rebuilds `dist/diff/page.js`
   and the small part of `app.js` that holds the route.
5. **Stages on the server.** The `stage` key and the rule in `priory-factory`, the schema, the
   `workflows.md` key table, `check --explain`, `draw`, and `stage` in the task view and
   `priory.task.posted`. Stage joins the PRD's Concepts table. No page changes yet. Proof: a test
   that runs the rule over the examples and expects 18, 20, 12 and 15.
6. **The agent's sentence on the server.** `doing` in the task view and in `priory.task.posted`,
   from the trace record, the transcript and progress, redacted. No page changes yet. Proof: tests
   per source, for the order, the 10 minute fall back, the once-a-minute post and the redaction.
7. **The floor.** Bands, columns, cards of one height, faces, folds, the stopped count that jumps
   to its card, the phone's runner switch, and By turn behind `m`. A person sees Work as the
   prototype draws it. Proof: Busy factory stories that check every card in a row has the same
   height on a laptop and natural heights on a phone, and a test for the face hash.
8. **History.** Feed and Costs tabs, Machine coverage, `DayChart` back on Costs. Proof: History and
   Costs stories with an offline runner.
9. **Abbots.** The directory, the talk, and Work, Journal and Watching beside it, with plan
   progress. Proof: Abbot stories with eight abbots, a project plan and an abbot with no trigger.
10. **The rest.** Settings and its sections, Search's Commands, the task page's stage names, the
    state pages, and the removal of the rail and the old Work views, which knip then confirms.

Slices 5 and 6 rebuild no bundle, so they run beside any other slice, and beside each other.
Every other slice rebuilds `dist/app.js`, so they run one after another. Slice 7 waits for 1, 5
and 6.

