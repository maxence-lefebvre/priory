# DESIGN.md

The design system for Priory's web view (`docs/prd.md`, R8). Follow it for every panel, view and
component. The
[Priory design system artifact](https://claude.ai/artifact/3YYj2s5hmKksarCCC3VgHb) is an older
reference: tokens, the main components and their states in every theme. The token files in
[`design/tokens/`](design/tokens/) are the source of truth for values. When the artifact, this
file and the token files disagree, the token files win for values and this file wins for rules.
Fix the others. The artifact still shows the older Ledger layout and four themes; redraw it for
Explorer.

The M2 test is "one working day of asks answered from a phone only". Every decision below serves
that first: a person on a phone, often one-handed, reads an ask and answers it correctly.

The view has one structure, called Explorer, and seven themes: Cobalt (the default), Graphite,
Indigo, Ink, Parchment, Abbey and Slate, each in light and dark. The frame, the type scale and
Cobalt follow [the floor](docs/design/the-floor.md). The
[Graphite board](https://claude.ai/artifact/PJWYYqCiEBRFnpVBE3HYRY) is the reviewed design for the
components below. A person picks a theme and a mode in
[Settings](#settings), under Appearance.

Explorer treats every list as one query over the factory. Saved views and facet chips narrow it,
so nobody has to learn a syntax. The Desk is a deck of the person's turns. An ask opens into a detail that
puts the decision first and everything to read after it.

## Index of components

Each component's rules are under [Components](#components), in this order:

- [Turn marks](#turn-marks)
- [State tile](#state-tile)
- [Explorer list](#explorer-list)
- [Desk](#desk), with [Quick run](#quick-run)
- [Settings](#settings)
- [Search](#search)
- [Memory candidates](#memory-candidates)
- [History](#history)
- [Unrouted events](#unrouted-events)
- [Add](#add)
- [Asks list](#asks-list)
- [Routed ask](#routed-ask)
- [Another runner's ask](#another-runners-ask)
- [Ask detail](#ask-detail)
- [Markdown](#markdown)
- [Link cards](#link-cards)
- [Review](#review)
- [Pull request summary](#pull-request-summary)
- [Trace waterfall and run blocks](#trace-waterfall-and-run-blocks)
- [Answer history](#answer-history)
- [Task row and run row](#task-row-and-run-row)
- [Another runner's task](#another-runners-task)
- [Work](#work)
- [Faces](#faces)
- [Task detail](#task-detail)
- [Batch page and lane graph](#batch-page-and-lane-graph)
- [Title bar](#title-bar)
- [Ladder](#ladder)
- [Panel chrome](#panel-chrome)
- [Terminal pane](#terminal-pane)
- [Reports and tables](#reports-and-tables)
- [Reports](#reports)
- [Flows panel](#flows-panel)
- [Costs panel](#costs-panel)
- [Meter](#meter)
- [Plan usage](#plan-usage)
- [Journals panel](#journals-panel)
- [Abbot panel](#abbot-panel)
- [Runbooks page](#runbooks-page)
- [Buttons and inputs](#buttons-and-inputs)
- [Empty, loading and error states](#empty-loading-and-error-states)
- [Motion](#motion)

## Principles

1. **The desk comes first.** What waits on a person (asks, blocked tasks, uncertain prompts, room
   banners) is the default view and the first tab. Everything else is context for an answer.
2. **Ink for actions, one accent for what waits on you, color for state.** Buttons a person taps
   take the theme's action color, ink in Graphite. The wait color marks only what waits on a
   person: the ask icon, the ask count and the Desk count. Every other color belongs to a state
   icon. Few shapes are filled: primary buttons, the active saved view and an armed option. A
   screen with nothing to do looks quiet.
3. **One turn at a time, decide first.** The Desk shows the person's turns as a list beside a
   reader, the first one open. The reader shows the turn's question and context, with its answers
   under the thumb, and the list never moves under the person: only their own act moves it on.
4. **Dense, not cramped.** Rows show state, key, step and age in one glance. Density comes from
   tight type and hairlines, never from small touch targets.
5. **Phone first, desktop extends.** Design each panel at 360 px wide first. Wider screens show
   more panels side by side; they do not get different components.
6. **State is a stroke icon and a word, then color.** Every state has an icon and its daemon
   name. Color only reinforces it, and no state draws a filled square.
7. **One structure, many themes.** A theme changes colors and the three font roles, nothing else.
8. **Never answer by accident.** No gesture answers an ask. Wherever an ask's options draw, an
   answer that can be undone goes out on one tap, held 5 s on the server for Undo. An answer
   that cannot be undone needs a second, deliberate tap: an irreversible ask's option the server
   does not list in `undoable`, a command's, a review ask's, a drop's, a cancel's, a give's and
   another runner's. A written answer is held 5 s for Undo too, wherever a tapped option of its
   ask would be. Words that answer an option a tap arms first, as the option itself or
   `OPTION: NOTE`, arm on Send and go on a second press. Other words to an ask whose options
   take two taps send on Send at once, with no hold.
   New options take no tap for 600 ms, and a key held down presses nothing.
9. **Agent text is untrusted.** Render questions, options, summaries and terminal output as text
   or sanitized Markdown. Never as HTML.
10. **Offline is normal.** Show the last known state with its age when the connection drops.
   Never blank a panel. The browser's `offline` event says it at once, and its `online` event reads again.

## Structure and themes

Tokens are CSS custom properties in two files. Components style only through their names. Never
write a literal color, typeface, size or radius in a component rule.

- [`design/tokens/structure.css`](design/tokens/structure.css): spacing, radii, sizes, the type
  scale, elevation and motion. The same in every theme.
- [`design/tokens/themes.css`](design/tokens/themes.css): colors and font roles, one block per
  theme. Every theme defines every token.

A theme may set only:

- **Colors.** Every color token listed under [Theme tokens](#theme-tokens), each as one
  `light-dark()` pair so the theme works in both modes.
- **The three font roles.** `--font-display` for the ask count, titles and questions;
  `--font-ui` for everything a person reads or taps; `--font-mono` for machine text. A role may
  carry its tuning: `--display-stretch`, `--display-weight`, `--count-stretch`, `--count-weight`
  and `--count-tracking`.

A theme never changes layout, spacing, radii, sizes, the type scale, motion, icons, copy or which
components appear. A design idea that needs any of these is a change to the structure, for every
theme, in this file.

### Choosing a theme and a mode

The view sets two attributes on `<html>`:

```html
<html data-theme="cobalt" data-mode="system">
```

- `data-theme` is `cobalt`, `graphite`, `indigo`, `ink`, `parchment`, `abbey` or `slate`. On
  `<html>`, a missing or unknown value gives Cobalt. A person who picked a theme before keeps it.
- The view stores a theme only when the person picks one, so a person who never picked follows
  the default when it changes. A person who picked another theme sees the [Cobalt offer](#cobalt-offer)
  once on that device.
- `data-mode` is `system`, `light` or `dark`. `system` follows `prefers-color-scheme` through
  `color-scheme: light dark`, with no script. `light` and `dark` pin the mode.
- The view stores both choices per device in local storage and applies them before first paint,
  so a theme never flashes.
- The same two attributes on any element scope a theme and mode to it. The Appearance previews
  use this to show every theme on one screen.

`light-dark()` needs Safari 17.5, Chrome 123 or Firefox 120.

## Structure tokens

[`design/tokens/structure.css`](design/tokens/structure.css) holds the values. The rules:

- **Spacing:** a 4 px grid, `--space-1` (4 px) to `--space-8` (48 px). Lay out siblings with
  `gap`, not margins. The side gutter is `--gutter`, 16 px or the safe-area inset, and 20 px
  in the wide layout.
- **Edges:** one rule per kind, which `scripts/demo/audit.mjs` measures on every page.
  - Every row of a page starts at `--gutter`. A page with a centred column, such as the task
    page or Runbooks, starts at its column's edge, and a control inside that column adds no gutter.
  - A card's text starts `--space-3` (12 px) inside its edge, and the card takes `--radius-card`.
  - A dock's first control starts at the text edge of the column it answers. On the Desk from
    870 px of reader, that is the centred reading column, not the reader's edge.
  - A field and its button stand `--space-3` apart.
  - A link on its own line in a dock, such as "Answer with a note…", starts at the column's edge.
  - A touch screen shows no `kbd` in a control, by one rule in `app.css`.
- **Radii:** two sizes. `--radius-md` (6 px) for buttons, saved views, inputs, the segmented
  control, the bar's places and the terminal. `--radius-card` (10 px) for panels: banners, the
  Desk card's dock, option buttons, the answer bar's buttons, sheets and theme
  cards. `--radius-sm` (4 px) for tags, key hints and facet chips. Progress and stage bars take
  `--radius-sm` too. `--radius-full` only for dots and radios, never for a button, a chip or a
  bar. `--radius-tile` (8 px) is a pane tile's, as the GitHub extension draws it. Rows have no radius.
- **Elevation:** hairlines (`--line`) separate. Only sheets and menus (`--shadow-sheet`) cast a
  shadow. A sheet on a phone sits
  over `--scrim`, which dims and disables everything behind it.
- **Sizes:** `--top-bar` (64 px from 761 px, 52 px for a phone's page top), `--tab-bar` (58 px
  plus the bottom safe area) and `--drawer` (640 px) on wide screens, `--chip` (34 px) for views
  and chips, `--answer-bar` (64 px) for the sticky answer bar, `--measure` (68ch) for Markdown.
- **Motion:** `--dur-1` (100 ms), `--dur-2` (160 ms) and `--dur-3` (200 ms), with `--ease-out` for
  what enters and `--ease-in` for what leaves. `--dur-wash` (1.2 s) fades a new row, and
  `--busy-delay` (300 ms) passes before a pending button shows its ring. The durations and the
  wash are zero under `prefers-reduced-motion`. [Motion](#motion) says which change takes which.

### Type scale

| Token             | Size / line | Role    | Weight   | Use                                            |
| ----------------- | ----------- | ------- | -------- | ---------------------------------------------- |
| `--type-count`    | 28 / 32     | display | theme    | the desk's ask count on a phone                |
| `--type-count-wide` | 21 / 26   | display | theme    | the ask count in the wide list header          |
| `--type-page`     | 26 / 32     | display | theme    | every page title; 21 / 26 below 600 px         |
| `--type-task`     | 30 / 36     | display | theme    | the task title on wide screens                 |
| `--type-question` | 26 / 31     | display | theme    | the question in an ask's detail on a phone     |
| `--type-question-wide` | 30 / 36 | display | theme   | the question in the ask drawer                 |
| `--type-hero`     | 21 / 26     | display | theme    | "asks need you" beside the count               |
| `--type-read-h1`  | 21 / 27     | display | theme    | Markdown h1                                    |
| `--type-option`   | 16 / 21     | UI      | 600      | option labels, answer bar                      |
| `--type-read-h2`  | 17 / 23     | UI      | 650      | Markdown h2 and h3, collapsible section titles |
| `--type-read`     | 16 / 26     | UI      | 400      | Markdown body: ask text, briefs and plans; 15 / 23 below 600 px |
| `--type-body`     | 14 / 21     | UI      | 400, 500 | row text, default text                         |
| `--type-small`    | 14 / 20     | UI      | 400, 500 | reasons, trade-off, banner text                |
| `--type-caption`  | 13 / 18     | UI      | 400, 600 | row metadata, section heads, ages              |
| `--type-mono`     | 12 / 18     | mono    | 400, 500 | task keys, ids, shas, commands, wide terminal  |
| `--type-mono-compact` | 12 / 16 | mono    | 400      | the terminal on compact screens                |
| `--type-tab`      | 12 / 16     | UI      | 600      | bottom bar labels                              |

- The display role takes `--display-weight` (640 in Cobalt, 600 in Graphite and Slate, 700 elsewhere) and
  `--display-stretch`; the count takes `--count-weight`, `--count-stretch` and `--count-tracking`
  instead. Graphite sets all of them to plain values: normal width, no tracking. Indigo and Ink
  use them for Mona Sans's wide cut. The wide count halves `--count-tracking`.
- Every page title takes `--type-page` at every width: the phone top bar, a list header, a
  screen such as Appearance, and a journal. A trigger's journal keeps the mono family. A detail
  page's heading is its question or task title, not a page title.
- Set inputs at 16 px at every width. Smaller inputs make iOS Safari zoom the page.
- Use `font-variant-numeric: tabular-nums` for every column of numbers, durations and times.
- Keep reading text within `--measure`.

## Themes

| Theme     | Character                                           | Display / UI / mono                         | Action | Waits on a person | Emphasis   |
| --------- | --------------------------------------------------- | ------------------------------------------- | ------ | ----------------- | ---------- |
| Cobalt    | The default. Ink on white, one cobalt blue for actions and your turn, red for what stopped. | Geist / Geist / Geist Mono | cobalt | cobalt | ink |
| Graphite  | A grey ramp, ink actions and one amber for what waits on you. | Instrument Sans / Instrument Sans / JetBrains Mono | ink | amber | ink |
| Indigo    | Ink emphasis with an indigo action.                 | Mona Sans / Mona Sans / JetBrains Mono      | indigo | indigo            | ink        |
| Ink       | Monochrome. What needs you is printed in solid ink. | Mona Sans / Mona Sans / JetBrains Mono      | ink    | ink               | ink        |
| Parchment | Parchment and iron-gall ink, rubric red and lapis.  | EB Garamond / IBM Plex Sans / IBM Plex Mono | lapis  | rubric red        | ink        |
| Abbey     | Vellum, lapis and gold, rubric red.                 | Alegreya / Alegreya Sans / IBM Plex Mono    | lapis  | rubric red        | deep lapis |
| Slate     | Cool blue-grey grounds, slate ink actions, one gold for your turn and crimson for what stopped. | Instrument Sans / Instrument Sans / JetBrains Mono | slate ink | gold | slate ink |

- **Cobalt marks actions and the person's turn.** In Cobalt, `--action` and `--you` are one blue,
  `#315AE1` light, with `--action-text` and `--count` a step darker, `#254FC5`, and `#A7C2FF` in
  dark mode. Red, `--tile-danger` `#AE3040`, marks only what stopped. The grounds are a cool
  white ramp, `#F6F8FB` under `#FFFFFF` surfaces.
- **Amber marks only what waits on a person.** In Graphite, `--wait` and `--count` are one amber,
  `#A84D06` light and `#F0A04B` dark: the ask icon, the ask count, the Desk count and the `ask`
  state word. Warnings take a darker ochre, `--warn-text`. The grounds are a neutral grey ramp
  with no hue, and no value comes from a platform's system palette.
- **Gold marks only the person's turn.** In Slate, `--wait`, `--badge` and `--you` are one gold,
  `#F5B400` light and `#FBBF24` dark, with slate ink on it. The gold is too light to be a word on
  a light ground, so `--count` takes a dark gold, `#8A5A00`, in light mode. Nothing else is gold:
  warnings take orange, `--warn-text` and `--tile-warn`.
- **Crimson marks only what stopped.** In Slate, `--danger-text` and `--tile-danger` are crimson,
  `#BE123C` light and `#FB7185` as text in dark mode: the stopped mark, a failure and the danger
  button. A state that only waits is never crimson.
- **Every theme has the turn tokens.** `--you` is the theme's colour for what waits on a person,
  `--agent` its action or link hue, apart from `--you`. In Ink both are ink, and the marks' shapes
  tell them apart.
- **Rubric red marks only what waits on a person.** In Parchment and Abbey, red appears on ask
  tiles, the ask count and the Desk badge, and nowhere else. Actions, including the recommended
  option, take the lapis action color. Failure takes dark oxblood, and
  danger text a pale rose in dark mode, both apart from rubric red in lightness.
- **The recommended option is outlined in `--recommended`, which is the theme's action color in
  every theme.** It is never `--wait`, and it is filled only while armed.
- **Fonts:** all ten families are under the SIL Open Font License 1.1. Ship their `woff2` files
  with the daemon and serve them from the view. Never load fonts from a CDN: the view must work on
  a factory with no internet. Load a theme's families only when that theme is active or shown
  in an Appearance preview. The `woff2` files and their licenses are in
  [`design/fonts/`](design/fonts/README.md). Slate uses Graphite's two families.
- **No jump on load.** Each font URL carries `?v=` and the first 8 hex digits of the file's
  SHA-256, so a new file is a new address. The page preloads Cobalt's two files when Cobalt is
  active. Geist falls back to a local Arial, and Geist Mono to a local monospace, scaled with
  `size-adjust` and the ascent and descent overrides to Geist's metrics, so text keeps its lines
  when the font lands.

### Theme tokens

| Token                                       | Meaning                                                                |
| ------------------------------------------- | ---------------------------------------------------------------------- |
| `--bg`                                      | page ground                                                            |
| `--surface`                                 | the drawer, sheets, option buttons, chips, inputs, native select lists |
| `--raised`                                  | pressed rows, the segmented control track, skeletons, code and commands |
| `--line`                                    | hairlines between rows and around panels; never the only edge of a control |
| `--control-line`                            | edges of inputs, option buttons and secondary buttons, at least 3:1    |
| `--bar`                                     | the top bar, the bottom bar and the answer bar                         |
| `--scrim`                                   | the dimmed backdrop behind a sheet; alpha over the page                |
| `--text`, `--text-2`, `--text-3`            | primary, secondary and metadata text                                   |
| `--emph`, `--on-emph`, `--on-emph-2`        | solid ink: the active saved view, an armed command option, a held answer's strip |
| `--action`, `--on-action`                   | primary buttons and the recommended option's outline                   |
| `--action-soft`, `--action-text`            | selected rows, set facet chips, links, ghost buttons, the focus ring   |
| `--wait`, `--on-wait`                       | what waits on a person: the ask tile in a pane, stripes in charts |
| `--count`                                   | the desk's ask count, the Desk count on the bottom bar and top bar, the ask icon and the `ask` state word |
| `--badge`, `--on-badge`                     | the Desk badge in a pane                                               |
| `--tile-live`, `--tile-warn`, `--tile-danger`, `--tile-ok`, `--tile-hold`, `--tile-muted` | chart and stage bar fills, and pane tiles |
| `--on-tile`, `--on-tile-live`               | the danger button's text, and the icon on a pane tile                  |
| `--warn-text`, `--danger-text`, `--ok-text` | reasons and state words in text                                        |
| `--term-bg`, `--term-fg`, `--term-dim`      | the terminal, dark in every theme and mode                             |
| `--term-black`, `--term-red`, `--term-green`, `--term-yellow`, `--term-blue`, `--term-magenta`, `--term-cyan`, `--term-white` | the terminal's eight SGR colours, dark in every theme and mode |
| `--recommended`, `--on-recommended`         | derived: equal to `--action` and `--on-action`                         |
| `--you`, `--you-line`, `--on-you`, `--you-soft` | the person's turn: the mark's fill and outline, a count on the fill, a chip or entry on the soft fill |
| `--agent`, `--agent-soft`                   | an agent's turn: the turning mark, its words, its chip                 |
| `--ok-soft`, `--danger-soft`                | the soft fill behind `--ok-text` and `--danger-text` in a chip         |

Contrast, checked for every theme in both modes: text tokens, state text tokens and
`--action-text` reach 4.5:1 on `--bg` and `--surface`, and `--action-text` also on
`--action-soft`; `--on-action`, `--on-emph`, `--on-emph-2`, `--on-badge` and the terminal text,
each of its eight colours included, reach 4.5:1 on their fill, and so does `--on-tile` on
`--tile-danger`, which is also the danger button; state icons, `--on-wait` and `--control-line`
reach 3:1; the count reaches 3:1 on `--bg`, and 4.5:1 on `--bg`, `--bar` and `--raised` in
Graphite and Slate, where it is also a word. In Cobalt, the tile fills and `--you-line` reach 3:1
on `--bg`, `--surface` and `--bar`, and `--control-line` on `--raised`; a story script also fails
on a drawn icon or mark under 3:1 against its ground. In Slate, `--text-3` also reaches 4.5:1 on
`--raised`. `--text` reaches 4.5:1 on each line tint of a `diff` fence over `--raised`: `--tile-ok`
at 16 %, `--tile-danger` at 14 % and `--tile-warn` at 16 %. On a risk callout's `--tile-warn` at
12 %, `--text` reaches 4.5:1 and its `--warn-text` icon 3:1. For the turn, `--on-you` reaches
4.5:1 on `--you`; `--you-line` reaches 3:1 on `--bg` and `--surface`; `--agent` reaches 4.5:1 on
`--bg`, `--surface` and `--agent-soft`; `--text` reaches 4.5:1 on `--you-soft` and
`--agent-soft`; and `--ok-text` and `--danger-text` reach 4.5:1 on their soft fills.
`corepack pnpm web:check` runs
`crates/priory-core/web/contrast.js`, which checks
every pair in every theme and mode and fails when one drops below its minimum.

### The illuminated initial is dropped

An illuminated initial, the count in a gilded square, was tried for Parchment and Abbey. It is
dropped: it would be the one place a theme changes layout, breaking principle 7, and its 84 px
square shrinks the count. Those themes keep their character through their serif display role
and the rubric red `--count`.

## Layout

### Breakpoints

| Name    | Width         | Layout                                                                |
| ------- | ------------- | --------------------------------------------------------------------- |
| compact | below 600 px  | One panel at a time. Bottom bar. Detail pages push over the list.     |
| medium  | 600 to 1023   | List and drawer side by side, list 320 to 400 px wide. The top bar holds the places from 761 px, the bottom bar below. |
| wide    | 1024 and up   | Top bar, list and drawer, or the view file's tree as written.         |

- The places move from the bottom bar to the top bar at 761 px, not at a size's edge: 760 px is
  the bottom bar's widest screen.
- A view file (R8.2) describes the wide layout. Each leaf panel becomes a place in the tree's
  order. Settings, the gear at the end of the top bar, opens `/menu`,
  [Settings](#settings), for the rest.
- The default view puts the desk first, then Work, History and flows. On a phone, flows sit
  under Settings. A view file's `tasks`, `runs`, `queue` and `terminal` panels draw
  [Work](#work), once in each node. The nav never offers the `inbox` panel: the Desk's Unrouted
  rows open its page, [Unrouted events](#unrouted-events). The Desk's Up next strip links to
  Work's queue.
- [Settings](#settings) reaches Workflows, Journals and Memory candidates at every width.
- "Asks" names the list of every ask. The PRD's inbox stays the log of events (R3).
- Panels lay out by their own width with container queries, not by the viewport.
- Every task, run and ask has its own URL, such as `/asks/42`. A link from a notification opens
  that ask directly, on any screen size.

### Frame on a phone

- **Top bar**, `--top-bar` (52 px), with a hairline under it: the factory name in the display
  role. A lost connection adds a dot and the word "reconnecting"; a live one shows nothing. A list
  panel shows its title in `--type-page`, then a search icon button and the factory name, a link
  that opens [Settings](#settings) at its Factory group. Every page top holds Search, then Add, a
  `plus` icon button that opens the [Add](#add) sheet. The Desk's top bar holds the factory name,
  the connection, Search and Add, with no title: its card names the turn.
  It stays sticky below the safe-area inset.
- Every page top ends with Settings, a gear that opens `/menu`.
- **Bottom bar**, `--tab-bar` (58 px plus the bottom safe area), on `--bar`, below 761 px: Desk,
  Work, History, Abbots in a factory that has one, and Reports, each an icon over a `--type-tab`
  label. The current place is in `--action-text`, with no fill. The Desk carries the open-ask
  count on `--badge`. Reports carries an 8 px `--action-text` dot at its icon's top right while any
  report is unread, and never a number: its words for a screen reader are "Reports, unread
  reports".
- The page never scrolls sideways. Only tables, diagrams and the terminal scroll inside their own
  box. Use `height: 100dvh` so mobile browser bars do not hide the bottom bar.

### Frame on a wide screen

- **Top bar**, `--top-bar` (64 px) on `--bar`, from 761 px: the brand mark and "Priory", the
  factory name, a link to [Settings](#settings) at its Factory group, the connection state
  while it is lost, then the places: Desk, Work, History, Abbots in a factory that has one, and Reports,
  each an icon and a label, the current one on `--action-soft` in `--action-text`. The Desk
  carries the open-ask count, and Reports the unread dot after its label, as in the bottom bar. On the right: the [plan usage](#plan-usage) meters from 1024 px,
  the [search](#search) button, "Search or run" with its `Ctrl K` key (`⌘ K` on a Mac), the
  [Add](#add) button, the mode button (moon or sun) and Settings. Under 1240 px the places drop
  their icons and Search its key. Under 1024 px Search is an icon and the bar's gaps narrow, and
  under 861 px Add is an icon too. While the meters show, each step comes sooner, so the bar stays
  one line in every theme with their longest word: under 1480 px the places drop their icons and
  Search its key, under 1280 px Search is an icon, under 1200 px Add is an icon, and under 1100 px
  the gaps narrow.
- The rail is gone. Workflows, Journals, Memories, Appearance, Notifications and sign out are groups
  of [Settings](#settings). Runbooks stay under Work and `g b`, and the abbots on the Abbots page.
- **List**: the selected view as an explorer list (below), at least 600 px wide at 1440 px. It
  holds no facet column and no histogram: facets are chips.
- **Drawer**, `--drawer` (640 px) on `--surface`: the selected ask, task or run. It opens beside
  the list and never covers it. On the Desk it holds the current card, its row marked in the list. Tasks, Runs, Queue and History have no drawer: the list takes the width.
- **Page width**: the task, batch and memories pages, and History's unrouted events, are at most 960 px
  wide, against the gutter. The Tasks and Runs tables and the Queue keep the full width.
- **Back link**: its chevron lines up with the context line under it.
- **Key hint bar** at the bottom of the Desk and Asks lists, 40 px: `J` `K` move, `Enter`
  open, `Esc` close, `N` add, `?` all keys. It sits at `--gutter`, as the list's rows do. "? all
  keys" is a button that opens the shortcuts sheet, so the sheet's setting stays reachable while
  single-key shortcuts are off. The Runbooks page has its own bar under a runbook: `J` `K` move,
  `A` add, `E` edit, `X` done, `Shift` `J` `K` reorder, `M` menu, `/` filter, `?` all keys.
  Settings' Appearance group holds the same setting for every other page.

## Iconography

- **The mark** is a closed book with a P cut out of its cover and its ribbon hanging out, the
  ribbon marking the page where a person is needed. It is provisional. [`design/logo/`](design/logo/) holds the files and their
  rules: clear space, minimum sizes and colors.
- **Where the mark appears:** the favicon, the PWA and home screen icons, the README header. The view's top bar keeps the factory name in the display
  role and shows no mark.
- **Flat or two-tone:** below 24 px, and in Ink, the mark is flat in the row's text color. From
  24 px, the book takes `--text` and the ribbon `--action`. The favicon alone drops the P, whose
  counter closes at 16 px.
- **Interface icons** come from [Lucide](https://lucide.dev) (ISC license), inlined as SVG in
  `crates/priory-core/web/icons.js`, with Lucide's license text in `LICENSE-lucide.txt` beside it.
  The mark never stands for a panel, a state or an action.

## Components

Every component below lists its states. Build no state that is not listed without adding it here
first. Icons come from [Lucide](https://lucide.dev) (ISC license), inlined as SVG.

### Popup menus

Every popup menu is `PopMenu` in `components/PopMenu.jsx`, on Base UI's Menu: the Desk card's
More, the terminal's More, Work's Move and the facet chips. Its button says `aria-haspopup="menu"`
and `aria-expanded`. The menu sits on `--surface` with a `--line` edge, one `--control` row per
act, and stays 8 px inside the screen, scrolling when the screen is too short. The arrow keys walk
its acts. Esc and a tap outside close it and give the focus back to its button, and the tap that
closes it presses nothing under it. A sheet stays a modal `dialog`, never a menu.

States: closed, open, and an act disabled while its write is in flight, in `--text-3`.

### Turn marks

A turn mark says whose turn it is: a 16 px shape with a name for screen readers, drawn by `Mark`
in `components/Mark.jsx`. The shape says it before the colour does, so each reads in Ink and in
forced colours.

| Mark | Shape | Colour | Name |
| ---- | ----- | ------ | ---- |
| `you` | a solid disc with an outline | `--you`, `--you-line` | Yours |
| `agent` | an arc that turns once in 1.6 s, still under reduced motion | `--agent` | An agent works |
| `room` | a thin ring | `--text-3` | Waits for room |
| `world` | an hourglass | `--text-3` | Waits on the world |
| `done` | a bare check | `--ok-text` | Done |
| `stopped` | a crimson square with a `--bg` bar | `--danger-text` | Stopped |
| `auto` | a double chevron: what autopilot or a lead did | `--text-3` | Answered for you, or the caller's label |

The parts every list of turns shares, in `components/Turn.jsx`:

- **Turn sentence**: the party's words in `--text` and 600, then the reason in the daemon's own
  words in `--text-2`, in `--type-caption`: "Waits on you: which cluster?". The words are "Waits on
  you", "An agent works", "Waits for room", "Waits on the world" and "Done".
- **Group header**: the group's title in 600 `--type-caption`, then its count or a short note in
  `--text-3`, such as "4, drag to reorder". A count of 0 shows; a group with no count shows none.
- **Key**: the key in 500 mono `--type-mono`, its source left out. Its scheme (`schedule:`), its
  team or repository (`ENG-`, `acme/shop#`) and a trailing date are `--text-3` in 400. The line
  breaks only between parts. A part breaks inside only when it is wider than the line by itself.
  A search marks its letters inside the parts. Every task row draws its key with it.

### State tile

A state tile names a task or run state: a 17 px Lucide stroke icon (1.75 px stroke) in the role's
color, centred in a `--tile` (20 px) column, with no fill and no edge. Next to it, the row shows
the daemon's exact word in lowercase, as `priory tasks` and `priory runs` print it. In wide
tables the icon is 15 px, before the word. A small tile, in history rows and context lines, is
an 18 px slot with a 15 px icon.

The icon and the word share the role's text color, which reaches 3:1 for an icon in every theme:
wait `--count`, live `--action-text`, warn `--warn-text`, danger `--danger-text`, ok
`--ok-text`, hold `--text-2`. A muted word takes `--text-2` and a muted icon `--text-3`.

An ask is not a state, but it takes a tile too: the `message-circle-question` icon in `--count`. A
running tile holds a live dot in `--action-text` instead of an icon; the dot pulses once per 2 s
and stays solid under reduced motion.

Task states (`crates/priory-core/src/state.rs`, `tasks.state`):

| State     | Role   | Icon            | Means for the person                        |
| --------- | ------ | --------------- | ------------------------------------------- |
| `queued`  | muted  | `circle-dashed` | Waits in the queue for its turn.            |
| `held`    | hold   | `pause`         | Held by a person or a condition; shows why. |
| `ready`   | live   | `circle-dot`    | Next to start when a runner has room.       |
| `running` | live   | live dot        | An agent is working on it now.              |
| `asleep`  | muted  | `moon`          | Waits on an event; holds no process.        |
| `blocked` | warn   | `hand`          | Needs a person. Always on the desk.         |
| `done`    | ok     | `check`         | Finished.                                   |
| `failed`  | danger | `circle-x`      | Ended in failure. Can be revived.           |
| `dropped` | muted  | `minus`         | Stopped on purpose. Can be revived.         |

An asleep task whose `retired` column is set shows `asleep` plus a muted tag `retired` with the
`archive` icon: it has no worktree and resurrects on its event.

Run states (`runs.ended_as`; a run with no `ended` is live):

| State       | Role   | Icon          | Means                                                            |
| ----------- | ------ | ------------- | ---------------------------------------------------------------- |
| `running`   | live   | live dot      | Live. Shows `idle` in `--text-3` when the agent waits for input. |
| `done`      | ok     | `check`       | The task reached done in this run.                               |
| `moved`     | muted  | `arrow-right` | The step ended; the task went to its next step.                  |
| `asleep`    | muted  | `moon`        | Ended by `wait` or `ask`.                                        |
| `blocked`   | warn   | `hand`        | Ended by a verdict that needs a person.                          |
| `lost`      | warn   | `unplug`      | Lost with its tmux server; resumes once.                         |
| `restarted` | muted  | `rotate-ccw`  | Restarted by a handler.                                          |
| `cancelled` | muted  | `x`           | Cancelled by a person.                                           |
| `dropped`   | muted  | `minus`       | The task was stopped.                                            |
| `exited`    | danger | `log-out`     | The agent process exited unexpectedly.                           |
| `failed`    | danger | `circle-x`    | The run failed.                                                  |

A scorer's verdict on a run (`factory.run.scored`) takes a tile too, with the verdict word as the
trace has it. An `error` means the scorer broke, not the run, so it is warn, never danger:

| Verdict          | Role   | Icon           |
| ---------------- | ------ | -------------- |
| `pass`           | ok     | `check`        |
| `fail`           | danger | `circle-x`     |
| `error`          | warn   | `circle-alert` |
| `not applicable` | muted  | `minus`        |

If the daemon reports a state not in these tables, show it as a muted tile with its raw word and
the `circle-help` icon. Add it here in the same change that adds it to the daemon.

Each role's fill in each theme, light / dark, from
[`design/tokens/themes.css`](design/tokens/themes.css). The web view and the GitHub extension draw
these only in charts, the stage bar and the danger button, never in a tile. The table leaves
Cobalt and Graphite out; `themes.css` holds their values.

| Role   | Token           | States                                               | Indigo                | Ink                   | Parchment             | Abbey                 |
| ------ | --------------- | ---------------------------------------------------- | --------------------- | --------------------- | --------------------- | --------------------- |
| wait   | `--wait`        | asks                                                 | `#5856D6` / `#5E5CE6` | `#0A0A0A` / `#EDEDED` | `#A4161A` / `#B9302A` | `#A31F1A` / `#B42A22` |
| live   | `--tile-live`   | running, ready                                       | `#5856D6` / `#5E5CE6` | `#0A0A0A` / `#EDEDED` | `#1F3F8F` / `#3F63C4` | `#24489C` / `#4466C8` |
| warn   | `--tile-warn`   | blocked, lost                                        | `#C96800` / `#C96800` | `#B45309` / `#B45309` | `#9A6400` / `#A36A00` | `#A86B00` / `#A86B00` |
| danger | `--tile-danger` | failed, exited                                       | `#D70015` / `#D70015` | `#CB1D26` / `#D92D35` | `#4A1A12` / `#6E2216` | `#5A1C17` / `#6E241E` |
| ok     | `--tile-ok`     | done                                                 | `#248A3D` / `#2E8B47` | `#18793A` / `#24873F` | `#3F6B2A` / `#4A7A33` | `#2F6B4F` / `#2F7A57` |
| hold   | `--tile-hold`   | held                                                 | `#8944AB` / `#9A55BF` | `#7340B8` / `#8550C8` | `#4B3F8F` / `#5C4FA8` | `#5B4A9C` / `#6A58B5` |
| muted  | `--tile-muted`  | queued, asleep, dropped, moved, restarted, cancelled | `#8E8E93` / `#636366` | `#8A8A8A` / `#555555` | `#8A7A5C` / `#6A5D48` | `#8C8170` / `#4C5468` |

An answered or withdrawn ask is not a task state either. In the asks list it takes a muted tile
with the `check` icon (answered) or the `minus` icon (withdrawn).

A batch is not a task state either. Its desk row takes a muted tile with the `layers` icon.

Memory candidates are not a task state either. Their desk row takes the ask role's `--wait` tile
with the `brain` icon, since they wait on a person.

Another runner's task shows its hold instead of a state: `kept` or `waiting`, beside a muted tile
with the `server` icon. `waiting` is a hold's word, never a task state of this runner.

### Explorer list

Every list panel (desk, asks, tasks, runs, inbox) is the same explorer over one query.

1. **Saved views**: a row of chips, `--chip` tall with `--radius-md` and a `--line` edge, each a
   name and a tabular count in `--text-3`. The active view is solid `--emph`, its count in
   `--on-emph-2`. Views name a whole query, such as "Needs
   me", "Running", "Asleep" or "All". On a phone the row fits the width; a view that does not fit
   moves to the view's menu, and the row never scrolls sideways.
2. **Facet chips**: one chip per facet the panel offers (lane, band, risk, step, runner, age, task, command),
   `--chip` tall like the views, with `--radius-sm` and a `--control-line` edge. Tapping one
   opens a [menu](#popup-menus) under it with values and counts, at every width. The menu starts at
   the chip's left edge, and shifts or flips to stay on screen. A chip holds one value. A set chip takes `--action-soft` and `--action-text`, shows its value
   and an `x` that clears it. The facet row shows on a phone too.
3. **Rows**, grouped by the view's sections, as described for each panel below.

On wide screens the list is a table: one row per item, `--row-wide` (38 px) at least. A long
question wraps to two lines instead of truncating.

### Desk

The Desk is a list of the person's turns beside a reader, which shows one turn at a time. Its
address names the open turn: `/?card=ask:12`, `/?card=blocked:7` or `/?card=unrouted:events`, and
a band, as `/?card=ask:12&list=decide`. A turn is an item of the desk's
`ranked` whose [turn](docs/design/whose-turn.md) is the person's, or an alarm that is not the
room's. A queue jam, and a stall whose sweeper is at work, wait on the room: they are no turn, and
the count and the badges leave them out. The list draws the turns in four bands, one per
[priority](docs/design/desk-alerts.md#the-model), in the server's order: Stopped (alarm), Decide
(warning), Limits (caution) and Anytime (info). Inside a band the rows keep the server's order,
where the turns no one saw come first. So the reader's "6 of 15" is the sixth row, and Next and J
open the row under it. A band steps through its own rows.

- **Arrival.** A person who arrives at `/` from 600 px lands on the first turn, once. A phone
  lands on the list, which ends with Start. A later read never
  moves a row the person saw: a turn that comes in, even one that ranks above, waits below the
  bands behind a `.newturn` line in `--you-soft`, "1 new turn since you looked", with Show in order,
  which sorts the list again. Over the reader the same line names it, "1 new turn since you looked:
  Ship the fix", with Show it. The open turn moves only on the person's own act: an answer,
  Later, Done, Read, Release or a step with Previous and Next. Each move pushes the address, so
  Back returns to the turn before, and a reload or a second tab shows the same one.
- <a id="cobalt-offer"></a>**Cobalt offer.** A person who picked another theme on this device sees
  one line under the Desk's top, on `--action-soft`: "Priory has a new look, Cobalt.", a ghost
  "Try Cobalt" and a close button, "Close, keep my theme". Either answer ends the offer on that
  device and the line leaves. It takes the line's own room above the list, so it never pushes a
  row down after the first draw.
- **List.** "Your turn" at `--type-page` with its count in `--text-3`, then Quiet and Quick run
  at the head's end. Under it the ladder: five 46 px cells in a row, 50 px on a phone, each a
  count in `--font-mono` over its name, All then the four bands. The current cell is filled in
  `--emph`; a press shows only that band. Each band opens with a sticky heading: its name, its
  count in `--text-3`, and from 1024 px what it holds, such as "Work halted. Only you can move it."
  All leaves out an empty band. After the bands, All lists Later, the turns put off, as a band of
  its own with Bring back, then Waiting on others. An ask is quick when it has at most 4
  options and no command, plan, picture, link or text over 280 characters (`quickAsk` in
  `desk.js`). Each row is
  56 px: the icon of the turn's kind in its colour, its title on one line, its age, then one
  sentence: for the first row "First: work stopped and waits on a person", the server's `why`;
  for an ask the agent's [confidence](#confidence) as pips and "Recommends staging-b", with ", unsure"
  at low confidence; the command its answer runs; or why its task stopped. A row someone saw reads
  in weight 430 and `--text-2`, and ends ", seen by you". A stopped task's title is its task's, never its reason. The kinds are Stopped
  (an octagon, `--danger-text`), Plan (a clipboard, `--agent`), Merge (a branch merging,
  `--ok-text`), Quick (a bolt, `--warn-text`), To-do (a checked box, `--text-2`) and Read (a page,
  `--action-text`), in that order of precedence: `turnKind` in `desk.js` picks one. The open
  row is marked in `--action-soft` with a 3 px `--action` edge. From 1024 px the list is
  `clamp(325px, 27vw, 430px)` wide, and 288 px from 600 px. The Desk's place, the list's count and
  the app icon's badge show one number: the person's turns. An ask whose answer is held leaves
  every count and its row at once, and an Undo brings it back to its place. "Quick run", an outlined
  button with the bolt and its count, ends the list's head and opens [Quick run](#quick-run). It
  is absent when Quick run would take no ask. The old filters' addresses still open:
  `?list=stopped` is Stopped, `?list=quick` and `?list=read` open Decide, and `?list=later` Later.
- **Start**, on a phone only, ends the list above the bottom bar: a filled button, 52 px, "Start
  with Import winter stock" over the first turn's `why`, and Quiet beside it as a 62 px ghost of an
  icon over its name. With no turn it says "Nothing waits on you." beside Quiet.
- <a id="quiet"></a>**Quiet** (`Q`), a ghost with the bell, "Quiet 1 h", stops every notification for
  an hour and hides nothing (`POST /api/quiet`). While it holds, the button says "End quiet" with
  the bell struck through, and a line under the ladder on `--raised` says "Quiet until 14:05. No
  notification, nothing hidden." End quiet is its Undo. The button changes under the finger, so
  it takes no press for 600 ms after it changes, and a double tap ends nothing.
- **Reader bar.** The turn's key and "Task", which opens its task (`T`), "2 of 9" in `--text-3`,
  and Previous and Next turn as icon buttons named with `K` and `J`, a disabled link at either end.
- **Reader.** The context line: the kind's name on a chip on its colour's soft ground, such as
  "Stopped" on `--danger-soft` or "Plan" on `--agent-soft`, then how long it waits, "Needs help",
  "Approval requested" or "Waiting for you" and the age, why it ranks there in `--text-3`, "First of
  20, because work stopped and waits on a person" for the first turn, and the runner when it is away. Then the
  title in `--type-question`, 32 px from 600 px of reader, whole. On a phone the reader has the
  page's `--surface` ground, not the list's. The text stops at 680 px; a plan approval or an attached plan takes
  the reader's whole width for its tables and charts. From 870 px of reader a 230 px rail stands
  beside the text: On this turn, the text's headings, each a button that scrolls to it; Facts, the
  key, step, runner, lane and workflow; and Attachments, the links the agent attached. Agent text
  opens with a byline in place of a heading: the agent's pixel face from the Work floor, its name,
  and "Agent on desktop", the run's agent from the task and the machine that holds it. When the ask gives a rationale, the
  agent's pick reads as its own sentence under the byline: "I recommend merge. CI is green." With
  none, no line repeats the starred option. <a id="confidence"></a>Under that sentence, in
  `--text-3`, the agent's confidence: three 5 by 10 px pips filled to its level, high 3, medium 2
  and low 1, the word, "Medium confidence", in `--text-2`, then "stated by Builder". At low
  confidence it adds ", so no option is filled in for you"; with none stated the line says
  "Builder stated no confidence, so no option is filled in for you." Then the recommended option
  keeps its star but not its fill. When autopilot left the ask to the person, a
  line with the bot icon says why: "Autopilot left this to you: its confidence is medium and
  autopilot answers at high." A row shows the pips alone, before its sentence. A turn someone saw
  says "Seen by you 3 min ago. It stays here until it ends, and repeats no more." Words whose agent is unknown, such as an outside
  asker's, keep the heading What the agent asks. Priory's own words have no byline. Each thing shows once. An ask's title is its question; under it comes what the
  [ask's page](#ask-detail) shows, drawn by the same components: what this desk sent another
  runner, the routed note, the History line, what follows the answer, the agent's words when they
  say more than the title, the links and pictures, the plan or brief with its comments, the go ask's
  batch plan, the command its answer runs, and the answer history once there is a second revision.
  The sections line up with the title, with no inset, since a phone needs the width for the plan.
  While the plan loads, its section keeps a place 40 % of the screen tall, so nothing moves under a
  tap. A plan that cannot be read says why, with Retry. A report shows its text as [Markdown](#markdown). A stopped task shows its
  task's title, then its reason as the agent's text under its byline, "Blocked 3 h ago at implement.", the last 8 lines its
  last code step left in `--term-bg`, else its last result, and what Resume or Revive does. A
  comment that reached no agent says who wrote it and why, then its events with their words and
  the acts the [unrouted card](#unrouted-events) has for its task. A "Then" line names the turn
  after it, at the end of the scroll. The dock at the bottom holds the answer: every ask shows all
  its options, which answer as [Principle 8](#principles) says. A plan approval's options wait for
  its plan, and the comments on the plan go with the answer. A command's option shows its command
  once armed, above the options. The options stand in one row, each with its digit from 600 px of reader. The
  recommended one is filled in `--action` with its star when one tap sends it and the agent's
  confidence is high or medium. One that takes two
  taps stays outlined, its star in `--recommended`, and says "Tap twice" before the first tap. When
  they do not fit in one row, they stand in a column, one per row at full width, in the agent's
  order, each with its star, its note and its digit, and Write an answer, Later and More go in the
  row under them. The column takes the dock to half the reader's height at most. Past that, as
  with eight options on a phone, it scrolls inside the dock and stops halfway through an option,
  so the person sees there is more. No dock cuts its options to "N options" or opens them in a sheet.
  A stopped task shows Resume, a filled button on every width, or Revive, outlined since it takes
  two taps; Cancel task waits behind More and shows in the row once armed there. Seen (`A`) stands
  after it as a ghost with the eye. A to-do shows
  Done, a report Read, a held task Release, the memory candidates Review, and the unrouted card the
  acts of [Unrouted events](#unrouted-events).
- **The dock is one row**, or a column of options over that row: the options or the acts, then ghost buttons in `--text-2`. From 600 px
  they are Write an answer and Later, then More. On a phone the row is All, which opens the list
  as a sheet, the options, then More, which holds Write an answer and Later too. Write an answer
  opens a field under the row whose draft stays with the ask while offline. The field, the options,
  the command block and Send share the dock's left and right edges, with `--space-3` above and
  below the field. While the
  form has the focus, Send included, the tab bar gives its room to the keyboard, and the dock keeps
  the field and Send at its end, under the question. When someone else answers the ask first, the
  words stay under its "Answered" line, in a read-only field to copy. Later
  snoozes an ask or a stopped task for 1 h and puts it in the Later list. Its name is "Later, back
  in 1 h", and the next card says "Later: Deploy to staging is back in 1 h, at 11:45." More, an
  icon button, opens a menu above it, at its right edge: "Seen, stop repeating" (`A`) for an ask
  no one saw, Review the diff (`R`) for a turn with a
  pull request, Snooze until tomorrow 09:00, Dismiss, Cancel task for a stopped task, and Open
  ask, the ask's page with its history and a note. The note after Later has an Undo, which ends
  the snooze and opens the turn again.
- <a id="seen"></a>**Seen** (`A`) keeps an alarm or a warning on the Desk and stops its repeats
  (`POST /api/ack` with its `mark`). The daemon holds it 5 s, and the reader moves on. A strip like
  a held answer's stays above the reader, "Seen Import winter stock. Applies in 5 s.", with Undo
  and its countdown, on every device the desk shows `pending_seen` to. Undo withdraws it and opens
  the turn again. A refused Seen says the server's sentence under the dock, "Not marked seen: it
  came back as a new alarm.", and moves nothing. The row stays in its band, and sorts under the
  unseen rows from the next sort.
  The arrow keys move through its acts. Esc and a tap outside close it and give the focus back to
  More, and the tap that closes it presses nothing under it.
- **A new card takes no tap for 600 ms** (`SHOWN_MS`) anywhere in its dock, and no key: a double
  tap's second tap or a key meant for the card before never answers, marks done, reads or puts off
  the next card. Options that change under the finger, with a new revision or a new list, take no
  tap for 600 ms either, on the card and in a task's dock. While an answer is sending, every card's
  options are disabled. An answer goes with the card's ask id and revision, and a reply that lands
  after the person moved on moves nothing and takes no focus.
- **After the person's own act**, an answer, Later, Done or Read, the next card's title takes the
  focus, or the quiet Desk's title once no turn is left. What the next card says about the last one
  is a live region that stays mounted.
- **An answer that did not go** after the person moved on says so above the card they are on,
  "Your answer to “Which cluster?” did not go: <why>.", with Back to it. It goes once that card
  shows again.
- **Another runner's ask** says on its card and its row what this desk sent it, "Sent to laptop:
  split it", or that runner's refusal in `--warn-text`. A routed ask's row names its lead, "with
  lead", and its card says the lead is answering.
- **A held answer** stays above the next card as the [held strip](#ask-detail), with Undo and its
  countdown, after a reload and in a second tab too. Each answer held at once has its own strip,
  the soonest to send first, and a card shows its own held answer once, in its dock. Undo brings its card back, with the focus on
  the option it withdrew. An Undo too late says "Too late to undo: order id was sent."
- **A card that left** the deck, as one answered on another device, stays drawn with what became of
  it, "Answered: staging-b. By a person 2 min ago.", and Next turn. A notification opens such a card too.
- **Keys.** `J` and `K` step to the next and previous turn, `1` to `9` press the reader's options,
  `Z` the Undo of the Seen or hand-over this tab holds last, else of the answer it gave last, `A`
  its Seen, `L` its Later, `Q` Quiet or End quiet, `H` hands it to its lead, `X` folds or unfolds
  its group or cause, `W` opens While you were away, `T` opens its task and `R` its diff. That Undo
  shows `Z`; a second `Z` takes back the answer before it. An answer another tab, a phone or
  autopilot holds keeps its own Undo, and `Z` never presses it. `Z` works the same on an ask's
  page and a task's page. A key held down presses nothing, and a digit
  presses nothing for 600 ms after a sheet or the search closes. From 600 px the bar under the
  list names `J` `K` Move, `A` Seen, `L` Later and `Z` Undo, and Keys opens the rest. A list
  narrower than 377 px drops Later and Undo, so it fits a 288 px list on one line.

<a id="quick-run"></a>**Quick run**, at `/?view=run`, answers short asks one after another. It
takes the quick asks, in the bands' order, whose every option `holdable` in `asks.js` sends on one tap
with Undo: never a merge or another irreversible option, another runner's ask, a review ask or an
option that runs a command. It takes the page's whole width, with no reader beside it.

- **Bar.** Desk, which goes back, "Quick run" at `--type-page` with "3 left" in `--text-3`, the
  keys from 600 px, and Previous and Next ask as icon buttons.
- **Rows.** One per ask, in the order the run first showed them: an ask that comes in joins the
  end. Its first line holds the agent's face, the ask's key, which opens it on the Desk, and its
  title in `--type-pane-question`; on a phone the title takes its own line. Then the agent's name,
  with its machine only when that is not this one, before its rationale or short text, and
  "Trade-off · ...". Every option shows, as the reader's dock draws them: wrapped at the row's
  right, 43 % of it at most; below 900 px of page at the left under the text; on a phone stacked
  at full width. No row cuts them to "N options". The ask in focus is framed with a 2 px
  `--action` edge on `--bg`, and only its options show their digits and a filled recommended
  option. The page's ground is `--surface`.
- **An answer** sends on one press, held 5 s, and its row becomes its held strip in place, with
  its own countdown and Undo; the focus moves to the next ask. Once it sends, the row says
  "Answered staging-b. Sent." An Undo brings the row back. A phone's Undo shows no `Z`.
- **Nothing moves on its own.** A row that gets shorter without the person's act (its strip ends,
  another device answers it, its options change) keeps its height until the person's next move or
  answer, so a press aimed before lands on the same option after.
- **Rows that leave.** An ask answered on another device says "Answered elsewhere", with no Undo.
  An ask whose options can no longer all be undone, by a new revision or because the daemon
  refused the hold, says "Needs reading now" with Open it, and nothing arms on the run. A new
  revision whose options can still be undone says "The question changed" and takes no press for
  600 ms. An answer that did not go keeps its ask, says why, and links back to it on the Desk.
- **Offline.** The app's own line says it reconnects and when the last update came. The options
  are disabled, the recommended one is no longer filled, and only the ask in focus says
  "Reconnect to answer." A press sends and holds nothing.
- **None left.** "No quick asks left." in `--type-hero`, how many asks the person answered here,
  and Back to Desk, above the rows, so each held strip keeps its Undo.
- **Keys and touch.** `J` and `K` move round the asks left, `1` to `9` answer the ask in focus,
  and `Z` takes back the newest answer still held, then the one before. No digit and no tap
  answers for 600 ms after the rows move: a move, an answer, `Z`, or an answer's strip that lands
  with a slow reply. A second tap of a double tap so lands on nothing. A sideways swipe of more than 65 px moves to the next or previous ask
  and never answers, also when it ends on an option.

With no turn, the Desk is caught up. "You're caught up." in `--type-hero`, a line naming how many
tasks are with agents or the world and when the person's last answer went out, then Add a task
(`--action`) and these sections:

- **With agents**: the 3 newest live runs as [run rows](#task-row-and-run-row), and "Open what runs", which opens Work at what runs.
- **Up next** follows.
  Each line shows when, the task and why, and opens the task. A queued task waiting for its place
  shows "now, when a runner has room"; one with its own wait reason shows "now" and that reason. With none, a
  plain sentence with no strip says "Nothing is queued or scheduled to run next." An "Open the
  queue" link ends the strip, or follows that sentence, and opens Work at its queue, where Move
  and the held tasks live.
- **Since you looked**: how much History holds since the person's line, and "Open History".
- **Asleep**: "9 tasks asleep on waits", which opens Work at what waits on the world.

When turns come in while the person reads a quiet Desk, its title becomes "15 turns wait on you
now." and a `.newturn` bar names the first, with Show it. Nothing else on the page moves.

From 600 px the reader also draws this page whenever a list is open and no turn is selected, as
`/?list=decide`. Its title follows what waits on the person, not the open list: an empty list
beside lists that hold turns says "5 turns wait on you now." and names the first. A press on a
ladder cell keeps the focus on the cell, and a move between lists keeps the page drawn, with its
scroll.

The banners sit above the card and the quiet Desk:

- **Banners** that say nothing starts, the pause, the intake and a spend cap reached: a `--line`
  edge on `--surface` with `--radius-card`, an icon, and the daemon's sentence. Each other banner
  is a line in `--text-2` over a `--line` rule, its sentence wrapping to two lines at most, so a
  touch screen reads all of it, and its act at its end. Several stack as lines. The intake banner has the `unplug` icon: which source fails to poll, since when and
  why, or since when the intake has not polled. The pause banner has the `pause` icon and the
  desk's `paused` line, and one banner per day or week spend cap reached has the `hourglass` icon
  and its line of `caps`. A desk that sends its `pause` and `spend_caps` blocks draws them as
  [cause rows](#groups-and-causes) in Limits instead, so each says its state once. A stalled queue (R4.3) has no banner: its `stall` row in Also waiting says
  what is short, by how much, and the waiting task. While `keep_busy.green` is `any`, one
  banner with the `shield` icon says "Green labels are trusted from any setter." The order is
  pause, intake and the caps, then the lines: autopilot, the reclaim and the green trust. The
  autopilot line, with the `bot` icon, says "Autopilot is on until 08:00 (high, every lane). It
  answered 3 and left 1." with Turn off as a ghost button at its end.
  A tap reads "Turning off" until the reply, and the banner goes once off. When no other runner was
  told, its sentence turns `--danger-text`, "Autopilot is off here, and no other runner was told:
  <why>.", with Tell them again at its end. A refused off keeps the banner, with why in its note. Offline it
  says "Autopilot was on 4 min ago, until 08:00 (high, every lane)." and its button is disabled.

**Lists.** The ladder names the list, as `/?list=decide`; All is the default. The older
`/?list=yours` opens All, `/?list=snoozed` Later, and `/?list=answered` and `/?list=asks` open
History's Answered and Asks filters. An ask's options never show in a row. Under All, **Waiting on others** lists the rest of the desk
with its acts: held tasks with Release, going batches, sweeps, memory waits, retired tasks and
worktrees that stay. A queue jam's row has the head's key, title and runner, the daemon's one
sentence as its title, three lines at most, what happens next in `--text-2`, then the holders as a
list: one per line over a `--line` rule, the task's key and title, what it holds and since when in
`--text-3`, and the memory in mono at the line's end, largest first. Work shows the same block above
the queue it holds.

A row cuts its title at one line, with the whole title in its tooltip; the reader shows it whole.
Every other alarm's title is the daemon's short sentence. Later opens with **Work put off**: each
stopped task or prompt put off with Later, when it comes back, and Bring back, which ends its
snooze now. **Asks put off** follows.

- A chain of [planned holds](docs/daemon/desk.md#planned-holds) is one line in its oldest
  member's place: the `pause` tile in the hold role and the daemon's line, such as "4 tasks wait
  on ENG-231". It is a calm `.row.one` with the count and a chevron. Opening it
  lists its held rows under it, indented 16 px, each with its Release button. The line asks for
  nothing: the Waiting on others count leaves its tasks out.

<a id="groups-and-causes"></a>**Groups and causes.** A row stands for several where the daemon says they belong
together, and a 44 px chevron (`.tog`) at its right edge unfolds them under it. `X` folds or
unfolds the open group, cause or failing source, or the group of the open member.

- A **group** is one row in its first member's place in Decide: the `layers` tile, "3 asks wait
  at approve-plan", and the questions under it. It needs two members in the band; one left alone
  is its own row. Unfolded, each member is a row indented 26 px, with no tile. Its page lists
  each member under its agent's face and name, with the agent's recommendation, its pips and their
  word, and "Read the plan" or "Open it". Nothing on the page answers: a plan is opened before
  it can be approved, so its approving option is on its own card. Its dock is "Read the first plan"
  then an outlined "Hand all 3 to foreman", on one row; a phone says "First plan" and "Hand all 3",
  beside the lead's face. Hand all hands only the members the page first drew: one that came in
  since waits below the line until it is read.
- A **cause** is a row in Limits, under the muted line "Holding work, not a turn", in
  `--text-3`: the pause, each spend or usage cap, a log the runner cannot reach. Its title is the
  daemon's line, and its subtitle says how many tasks wait under it. A usage cap's title is "New
  runs wait at the 7-day cap", with the `gauge` tile, and its page says that the plan usage shows
  the reading, the cap, the pace and the reset, with an Open plan usage button: the numbers live
  in one place. A failing source's report
  row folds the timed-out waits under it the same way. Its page gives the daemon's line in the
  page's clock, "Paused since 00:33 until 04:08: moving the till database.", then what waits, one
  line per task from the text's edge, and what clears it, such as "The pause ends at 14:00." or "It clears with a higher ceiling
  (`priory budget set`), a lower reading, or the end of its window." It has nothing to decide, so
  its dock says so. A cause that cleared stays one row, "Cleared: <line>", with the `rotate-ccw`
  tile, and its page lists what came back, each linking to its turn. Causes count in no band.

<a id="hand-to-lead"></a>**Hand to lead.** On All, two rows above the bands open their own pages:

- "**foreman can take 6**", with the lead's face, when it can take two or more: "Of 9 decisions,
  3 stay with you". Its page has a tick per ask the lead would take, unticked below medium
  confidence, and an ask that came in since the page opened waits below the line, unticked whatever
  its confidence, then "3 stay with you", each with "Only you answer: <the daemon's reason>." One
  primary "Hand 6 to foreman" sends them in one `POST /api/handovers`, held 5 s in one strip with
  one Undo. A reply that took some names which went, which the daemon refused and why, which may
  still apply, and which were not sent: "Handed 2 of 5 to foreman. Not handed: “…”, <why>."
- `H` hands the open ask, as "Hand to foreman" does in the dock; a strip "Handed to foreman"
  holds it 5 s with Undo. An ask the lead cannot take says why in the reader's note. A handed ask
  sits in its own band, **With foreman**, after Later: "foreman is answering". It can still be
  answered, and "Take back from foreman" takes it back, until the lead answered.
- "**4 asks answered for you while away**" opens **While you were away**: what autopilot, an auto
  level and the lead answered since the person's line, each under who answered, with Overturn
  where the server still takes one. Overturn opens a field, "What should its task hear?", and
  sends on its second press. Then what failed, with Open, and what merged. The line is kept by the
  server for the person, so every device lists the same; it moves on a look an hour or more after
  the last. `W` opens the page. Its dock is "Start with <first turn>" and Open History.
- Under 1024 px, "**Plan usage 7d 54%**", with the `gauge` tile, is the last row above the bands,
  on every list of the Desk's All, with or without turns: "Near cap, new runs wait at 60%". It
  opens the [plan usage](#plan-usage) detail. From 1024 px the top bar holds the meters instead.

On a phone the reader fills the screen, and its dock's All opens the list as a sheet; `/?list=all`
with no turn shows the list alone. The phone's top bar holds the factory name, a link
to [Settings](#settings), the connection, Search and Add. From 600 px the list sits beside the reader, the current row marked, and a list with no turn
selected has the caught-up page in the reader.

### Settings

`/menu`, opened by the gear at the end of each top bar and by the factory's name. Settings is one
page of rows, in groups: Appearance, Factory, Notifications, Workflows, Journals, Memories and
Sign out. `/menu?group=NAME` opens it at a group.

- **Wide screen**: the [title bar](#title-bar), "Settings" alone, since the top bar names the factory.
  Under it an index of the groups, 190 px wide and sticky, 150 px below 1120 px, beside the rows,
  at most 720 px wide. The index marks the address's group with `aria-current`, and an address
  with a group scrolls to it. Each group is a section with a 19 px head.
- **Phone**: the page top, then a list with one 56 px row per group, its icon, its name and one
  line from what is read already, such as "Slate, System" or "1 candidate waiting". Notifications
  says this device's state: on, off, blocked by this browser, or not available here. Sign out
  stands under the list. A row opens its group alone, with Back to Settings over its head.
- **Row**, at least 62 px, with a hairline above it: the setting's name in 600 weight, one line in
  `--text-2` under it, and its control at the right end. Where the words would get less than about
  200 px, the control goes under them, at the left edge: a segmented control, a long button, a
  chain or a tag in a group under 480 px wide, any control under 340 px. A short button, such as
  Sign out or Turn off, stays beside two lines. A checkbox's label stands beside its box and wraps
  there, its first line level with the box.
- A setting takes effect at once and says so in the row's line, a `role="status"` line with a
  check. Where a mistake costs something, the line holds Undo for 5 s. A line says "on this
  device" for a setting the browser keeps, and "every machine of this factory" for one the
  factory keeps.
- A hard act stands apart, 18 px below the rows before it, at the end of its group: Turn off
  autopilot and Sign out. It takes a second press from 300 ms after the first, within 5 s, as an
  ask's option does. A double tap only arms it.
- A group whose read failed says "Could not read the workflows: why." with Retry, in place of its
  rows. The other groups still draw.

The groups:

1. **Appearance**: Mode, a [segmented](#buttons-and-inputs) control, System, Light and Dark, with Undo.
   Theme, the theme's name with "Choose a theme", which shows one card per theme in the order
   Cobalt, Graphite, Indigo, Ink, Parchment, Abbey, Slate. Each card shows the real Desk in that
   theme, light and dark side by side at two fifths scale, its name, one sentence and a radio; the
   cards are a `radiogroup`. A pick applies at once, with Undo. Then Keyboard shortcuts, which opens
   the shortcuts sheet, "Single-key shortcuts on this device" and the review guide's checkbox.
2. **Factory**: the factory's name and its repositories, as `GET /api/request` gives them. Then
   one row per machine, from the same reads as the floor's machine bands: this machine, "The
   machine this page is served from", another heard from in the last 10 minutes, or "Away since
   HH:MM", with what runs and what stopped on it in words. Then Autopilot: "Off" with the command
   that starts it, or the Desk banner's sentence, "It runs for every machine of this factory", and
   Turn off apart. The version and other factories are left out: no read gives them.
3. **Notifications**: the "This device" row, its status in words and one button, Turn on (primary)
   while off or Turn off (secondary) while on or unconfirmed. A status other than on or off is a
   warning line with an icon:

   | Status      | Line |
   | ----------- | ---- |
   | on          | "On for this device." |
   | off         | "Off for this device." |
   | unconfirmed | "On in this browser, but the daemon did not confirm it. Check that the daemon runs, then reload the page." |
   | blocked     | "This browser blocks notifications for this site. Allow them in the browser's site settings, then come back." |
   | install     | "On iPhone and iPad, only Priory on the Home Screen can get notifications. Tap Share, then Add to Home Screen, and open Priory from there." |
   | insecure    | "Notifications need HTTPS. Open Priory at its https address, such as the one tailscale serve gives, or at localhost on this machine." |
   | unsupported | "This browser cannot get notifications from a web page." |

   While on, one row per kind the daemon has, each a native checkbox: Asks, Stopped tasks, Intake
   failures, Uncertain work, Spend caps, Landed wrong and Queue stalls. A change applies at once;
   while it saves, the boxes are `aria-disabled`. A refusal puts the box back with a `--warn-text`
   alert. With no box checked, a note says "Nothing is chosen, so this device gets no
   notification." Install Priory shows only when the browser offers to install the view. The
   permission prompt opens only from Turn on, as iOS requires: the view never asks on its own.
4. **Workflows**: one row per workflow, its name a link to its diagram, how many active tasks use
   it now, and its steps as a chain of mono names with arrows. "Open the flows, drawn step by step"
   opens the [Flows panel](#flows-panel). A factory with none says to add one under `workflows/`.
5. **Journals**: one row per trigger's journal and its newest summary, as plain words. An abbot's
   journal shows its [face](#faces) and name before the trigger. "Open every journal" opens the
   [Journals panel](#journals-panel).
6. **Memories**: each waiting candidate's name, description and tag, then "Review it", which opens
   [Memory candidates](#memory-candidates).
7. **Sign out**: "Sign out of this device", apart, with a second press. Every other device stays
   signed in.

Its full pages keep their addresses: `/menu/workflows` ([Flows panel](#flows-panel)),
`/menu/journals` ([Journals panel](#journals-panel)) and `/menu/memories` ([Memory
candidates](#memory-candidates)). On a wide screen each has a title bar with a back link to its
group; on a phone, Back to Settings. `/menu/appearance` and `/menu/notifications` replace
themselves with their groups, as `/settings`, `/settings/appearance` and
`/settings/notifications` do. `/more`, `/workflow`, `/memories` and `/journals` replace themselves
with the panels. `/journals/NAME` does too once the abbots are read, unless an abbot owns NAME:
then it opens that abbot's page at its journal. Until the abbots are read, `/journals/NAME` draws
nothing that can be opened. The abbots, and their order, live in the [Abbots
directory](#abbot-panel), not here.

A notification's title is "Priory". Its text is the ask's title, `task <key> asks at <step>` for
an ask without one, or `task <key> <state>` for a task that turned blocked or failed, and nothing
else. Tapping it opens the ask or the task, in an open Priory window when there is one.

### Search

One field over every page finds what a person names and opens it. `Ctrl K` or `Cmd K` opens it
from any page, in a field too, and so do the top bar's button and the phone's search icon. Over
the shortcuts sheet it closes that sheet first. Over the Add sheet or an
answer, which hold words, it does nothing. `/` opens it on a page with no filter of its own; on
Tasks and Runbooks `/` still focuses the filter. On a phone the search icon sits in each list's
top, in the back bar of the task, batch, abbot, Runbooks, Terminal and Settings pages. The phone
Desk's top holds the factory name, the connection, Search and Settings.
On a wide screen it is a 640 px box at 12% from the top on `--surface`; on a phone it fills the
screen, with Close at the top.

- **Field**: a combobox, 56 px on a wide screen with `Esc` on its right, and on a phone a 44 px
  box with a 1.5 px `--text` edge. It keeps what was typed until the person changes it, also over
  a close and a reopen.
- **Groups**, in this order, each a 13 px head with its count: Tasks, Abbots, Runbooks and
  Workflows from `GET /api/search`; then what this device holds: Asks with no task and Memories
  from the Desk, Pages, Settings, Journals from the journals read and Reports from the reports
  read; then Do. Do holds Add a task, with the text typed, Keyboard shortcuts, and Switch theme, which flips light
  and dark on this device. While a draft
  waits in the Add sheet, it reads only "Add a task", with "Your draft waits there".
- **Order**: a group with a task whose key starts with the text comes first. Then a group with a
  page, a setting or a command whose name starts with it, so "queue" and Enter opens the Queue.
  Such an item leads its group. Tasks list the person's own first, then the other open ones, then
  the ended ones, each in the server's order.
- **Old names**: a page or setting is also found by the name it had: Settings, More and Flows.
  So the Workflows page is also found as Flows, and Settings is also found as Menu.
  Inbox, Reports, Costs and Changed find their place in History. A row found by its old name says
  "Was Settings".
- **Row**, 44 px or more: the turn's [mark](#turn-marks) for a task, else an icon; the title in
  600 weight; then the key in mono and the turn's line in `--text-3`, under it on a phone. A task
  whose best match is not its title shows that passage in quotes on a second line. A matched word
  takes the Tasks filter's `.hit`, bold and underlined: gold stays for what is the person's. The
  marks come from the passage's spans and from the words typed, and are drawn as text, never as
  HTML. The current row sits on `--raised`, with "Enter" on its right on
  a fine pointer.
- **Filters**: once tasks are found, chips Everything, Yours, Running and Ended, each with its
  count, keep the tasks whose turn is the person's, an agent's or nobody's. A filter keeps Do.
  New text and each open put it back to Everything.
- **Typing**: the server is asked 150 ms after the last key, with at most 200 characters. Each
  open, and each reconnect while it is open, asks again, so a task's state is never stale. A newer search drops the older
  one's reply, and the rows on screen stay until the newer one answers. Past 1 s a line says
  "Still searching tasks…". A `503` keeps the last tasks and says which text they are for. Another
  failure says why and keeps the pages and commands. Offline, the search asks nothing and says that
  tasks and the rest need the server. With nothing found, the last line names only what was
  searched: "No page or setting holds" while the tasks were not.
- **Keys**: the arrows move the current row, around the ends, and Enter opens it. The current row
  stays on its item while rows land around it, and goes back to the first once its item is gone.
  While the newest text has no answer, Enter waits and says "Opens the first result once the
  search answers…", then opens the row selected once the reply lands. It opens at once a row the
  person moved to, or a first row whose name starts with the text while it is the row selected:
  Enter opens the row that shows as selected, or waits. New text, Esc and a close drop
  it. Enter never opens a task kept from an older text, as after a `503`, unless the person moved
  to it. A held Enter never opens Add: once the reply is empty, failed or busy it drops, the search
  stays open, and the status line says what happened, or "Nothing found to open. Press Enter again
  to add it as a task." Once the search has settled, Enter opens the Add row it shows selected. An Enter that ends an input method's composition opens nothing. Esc closes the
  search and gives the focus back to what opened it, and so does the person's own Back or
  Forward. The app's own moves under it, such as the Desk opening its first ask or an answer moving
  to the next one, keep it open with the focus in its field. The focus stays in the field: a tap on a row or a chip never takes it. A screen reader
  hears the count found and the slow, busy, failed, offline and waiting lines from status regions,
  and the current row through `aria-activedescendant`.
- **Acts**: a row opens its page. Add a task opens the [Add](#add) sheet with the text typed, when
  its draft is empty, and the person sends it there. The search itself changes nothing.

### Memory candidates

`/menu/memories` lists the memory candidates that wait for a person, oldest first, as a page of its own
with a back link to the Desk, like the batch page. Accepting one gives it to every task's runs, so
the page shows everything a person needs before they tap. Its back link goes to Settings' Memories group:

- A heading with the count, and one note: an agent wrote each one; Accept gives it to every task's
  runs, on every runner; Drop discards it.
- Per candidate, in a section: a small memories tile, the name in mono, a tag, and the age. The tag
  is `new`, `forget`, or in `--warn-text` `replaces a memory runs get`, `forgets a memory runs
  get` or `may replace a memory runs get`, when this machine cannot tell, such as one with no kit
  checkout. It never says `new` unless the server confirmed it. Then the description in `--text-2`, the full text as strict [Markdown](#markdown) on `--raised` with `--radius-md`, never
  cut, and for a candidate that replaces a memory, the current text behind a "Current text"
  disclosure, closed by default, which stays as the person left it across redraws. Then "Written by KEY on RUNNER, candidate ID" in `--text-3`.
- Accept in `.btn primary` and Drop in `.btn secondary`. Accept arms on its first tap, as Cancel
  does, and sends on the second within 4 seconds. Drop sends at once: a dropped candidate reaches
  no other task.
- Once sent, both buttons turn off and a note under them says what the server answered. The
  candidate leaves the list once the daemon reads the verdict from the log. A refusal says why in
  the same note.
- With none waiting: "No memory candidate waits. Agents write them with the remember and forget
  tools."

### History

`/history` has two tabs, Feed and Costs, a [Segmented](#buttons-and-inputs) control with the
`tasks` and `costs` icons beside the title in the [title bar](#title-bar), or on a phone in the
first row under the top bar. Feed answers "what happened since I was last here", and Costs "what
did it cost" (the [Costs panel](#costs-panel)). Feed reads `/api/history?since=` and a page of
older entries at a time with `before`. Its nav item and tab carry the `history` icon. The page sits
on `--surface`. A view
file's `inbox` and `costs` panels draw History, once per node. A view file whose only
such panel is `inbox` opens History on Unrouted, and its nav item goes to `/history?kind=unrouted`.

- **Since line**: "Since 22:40 last night" in the page role, with its span, "9 h 20 min.", in
  `--text-2` under it. Since I looked counts from the server's line, the end of the person's
  visit before this one, or a day ago before a second visit. The page sends no `since` for it, so
  every device, tab and reload shows the same line. A look with a person behind it an hour or more
  after the one before starts a new visit (see [serve.md](docs/reference/serve.md#history)). The
  Desk sends `active` when it has just come into view, or after a key or pointer input in the last
  5 minutes, so a Desk left on a second screen all night moves no line. A segmented control picks
  Since I looked, Today or This week, keys `1`, `2` and `3`, kept in `?range=`.
- **Tally**: merged, answered for you, failed and spent, each a numeral over its caption. Merged and
  answered take "+" while older entries wait to load. Failed counts the whole range, so it never
  takes one.
- **Groups** in this order, each a group header with its count: Went wrong, Answered for you
  ("1 by autopilot, 2 by a lead"), Landed, then Notes and journals. A group's count takes "+"
  when the head's does. Went wrong holds every failure of the range, however old, up to 100, and
  past them ends with a `--text-3` line, "4 older failures not shown.". A failure that is over
  reads "failed, now done", since the task's reason now names something else. A row is a turn mark or an
  icon, its line in bold with its time aside, then its key and its parts in `--text-2`:
  - An answer the machine made carries the `auto` mark, the double chevron, named "Answered by
    autopilot", "its auto level" or "a lead", and never the `done` check. Its parts read
    "Answered “50” by autopilot" and the why. The row opens its ask.
  - A merge carries the `done` mark and opens its task. Its line says what landed, "acme/shop#211
    merged: Show the VAT number on the invoice PDF", with the pull request's title, else its
    task's. Another runner's merge reads "on desktop".
  - A failure carries `stopped` with "failed 2 times". A posted note carries `message-text`; a
    journal entry carries `journal` and opens its journal. Reports live in [Reports](#reports).
- **Older entries** go under an **Earlier** group, below the groups, so a page that loads never
  moves what the person reads. The groups keep only the entries older than the oldest one the
  first page held. "Show older entries" loads the next page, and reads "Loading older entries…"
  meanwhile.
- **Foot**: one `--text-3` line says what the list does not hold: "Another runner's answers,
  failures and posted notes stay on that runner: only its merges and journal entries reach
  here."
- **Filters**, chips in the address, on Feed only: All, Answered, Snoozed and Asks (the [Asks list](#asks-list)), Ended (ended tasks), Unrouted
  (the [unrouted events](#unrouted-events)). The Costs tab is `?lens=costs`, and the old
  `?lens=attention` opens it scrolled to Your attention. Unrouted shows its count, the Desk's unrouted, unheard and dropped
  events, when it is above zero. It counts the last 24 hours, as its list holds them.
- **Machine coverage**, beside both tabs: an h2, then on Costs a Segmented row of "Every machine"
  and each runner from `/api/costs` `runners`, which sets `&machine=`. A runner in `current.missing`
  is named once, with `unplug` and "laptop is offline, last seen 2 days ago". Under them a
  `--text-2` line: on Costs "21 to 27 December, on every machine. A machine's days fill in once
  its costs reach this one.", on Feed the foot's sentence. A factory of one runner shows no
  coverage. On a phone the heading is hidden, the machine row scrolls sideways in one row, and on
  Costs the offline line is left out, since the head's gap line names the runner.
- **Wide**: from a panel 940 px wide each tab sits beside a 270 px or wider column, at most 1,390 px
  in all, two parts to one: the feed beside Machine coverage, and Costs beside Machine coverage, By
  workflow and Costliest tasks. The column sticks to the top as the page scrolls. The width is the
  panel's scroller's border box, which its own scrollbar does not narrow, so a narrow panel in a
  view file's tree stacks them and the column never comes and goes with its scrollbar.
- **Asks**: an ask opened from History goes back to History at the same filter, with Esc and with
  its back link, which reads "History".
- **States**: nothing read yet draws the head, then nothing for 300 ms, then a skeleton, "Loading the
  history…". A failed first read keeps the head and its range control above the page state "Could
  not load the history" with Retry. A failed re-read
  keeps the rows with a warning note and Retry. Nothing since the visit reads "Nothing happened for
  you since 22:40 last night." and what shows here.
- **Moved addresses**: `/tasks?view=changed`, `/costs`, `/costs?view=attention` and `/inbox`
  redirect to History's matching address, keeping the rest of the query and the hash.
  `/history?report={task}` and `/history?kind=report` redirect to [Reports](#reports).

### Unrouted events

Unrouted events are [History](#history)'s Unrouted filter, `/history?kind=unrouted`, which the
Desk's unrouted card holds, with their acts. History's filter keeps the record without the acts,
and links the card. The filter lists the
`owned` groups of `/api/inbox?unrouted=1`, one per resource, newest first, over the last 24 hours
the Desk counts. A `.hfoot` line under the list says so: "The last 24 hours, as the Desk counts
them. `priory inbox --unrouted` lists every one." A group shows the
resource in mono with its event count, then its task as a caption line: state tile, "task 12"
linking to the task page, state and key. Then its 5 newest events as history rows (`queued` tile,
type in plain words in bold, such as "Linear issue updated" for `linear.issue.updated`, subject, the event's first line in `--text-2` under them, time), and "and 3 older"
past that. Under them, the one action that routes the next event, by the task's state: the task
page's **Revive** (armed, as there) for a failed or dropped task; **Request a task** for a done
one, which opens the [Add](#add) sheet with the task's workflow, or the default when the factory
opts it out (one the factory lacks stays, and the daemon refuses it), and the group's `request_text`,
whose GitHub or Linear URL makes the new task's key that resource (a Slack thread gets a
`--text-2` line instead: "No new task can take this resource from here: start one from its
thread."); **Subscribe task 12** for an active one (`POST /api/subscribe` with the revision the
unrouted read was at). The daemon's sentence shows under the row, as a
desk action's note does. A last `--text-2` line counts the events no task ever owned: "No task
ever owned: 41 github events, 6 slack events." With no owned group: "No event of a task's resource
went unrouted. An event about an ended task's pull request or issue shows here."

When `unrouted.unheard` has groups, an **Unheard** section, "no agent read them", comes first, then
an **Unrouted** heading, "reached no task", over the owned groups. Each unheard group is the owned
group's card for one task: its key in mono with its event count, the caption line with its
workflow, then its 5 newest events with the `asleep` tile. Under them, by the task's state:
**Say to task 12** (`.btn secondary`, one tap, not armed) for an asleep task, which sends the
group's `say_text` through the task's say verb, with "Say sends “...”" in `--text-2`; Say and the
task page's **Resume** for a blocked one, whose line adds "It reads them when it resumes."; the
owned group's Revive or Request a task for an ended one; "Its next run reads them." otherwise.

When `unrouted.dropped` has entries, a **Dropped** section, "a script judged each once", comes
after Unheard and before Unrouted. Each entry is a group card with no action: its key in mono with
its event count, a caption line with the `dropped` tile, "trigger linear-view,
scripts/has-estimate", then its source event as a history row with the `dropped` tile, then a
`--text-2` line with why and the way back: "Dropped: no estimate yet. A new event of it that a
trigger wants runs the script again." A script that failed reads "Dropped: the script failed:
exit status 2."
Events open no detail, so the filter has no drawer on wide screens.

### Add

Add queues a task by hand, as `priory add` does. It opens a sheet with one text field and three
chips, and nothing else. `N` opens it on a keyboard, and the Add button in the top bar opens it
with a pointer, on a phone too.

- **The sheet** is a modal `dialog` over `--scrim`: "Add a task" in the display role and a close
  button, then the field, the chips, and the primary Add button at the bottom right. On a phone it
  slides up from the bottom edge with `--dur-3`; from 600 px it sits centered, 560 px wide. `Esc`, the
  close button and a tap on the scrim close it, and focus returns to the Add button. Back, or any
  change of page, closes it too and keeps the draft, so it never stays open over another page.
- **The field** is 16 px text, "What should the factory do?" as its placeholder, with focus on open.
  `Enter` queues. A GitHub or Linear link in the text sets the repository and the key.
- **The chips** read "Workflow implement", "Band today" and "Lane routed": the name in `--text-3`,
  the value in `--text` at 500, and `chevron-down`. Each opens the platform's own picker. Workflow
  and Band start on the `[request]` defaults, and follow them until the person picks; Lane starts on "routed", which leaves the lane to the
  factory's lane rules. Workflow lists the factory's requestable workflows, read each time the sheet opens, Band its bands in order, and Lane
  each lane a listed task carries. Chips are `--chip` tall with a `--control` target on a coarse
  pointer.
- **Keys and targets.** `N` never fires inside a field or while the sheet is open. Every control is
  at least `--control` tall on a coarse pointer and `--control-fine` on a fine one.

| State   | What the person sees |
| ------- | -------------------- |
| empty   | The field and the chips; Add is disabled (`aria-disabled`, `--text-3` on `--raised`). |
| swapped | Opened by **Request a task** for a workflow that is not requestable: a `--warn-text` line with `circle-alert`, "Workflow sweep is not requestable, so this starts the default, implement.", or "Workflow sweep is not requestable. Pick one." with no `[request]` default. It leaves once the person picks a workflow, discards the draft or adds the task. |
| sending | The field turns read-only and Add reads "Adding…". |
| refused | Under the field, in `--danger-text` with `circle-x`: "Could not add: " and the daemon's sentence. The text and chips stay. "Discard draft" appears. |
| added   | The sheet shows the new task in place: its state tile, key in mono, workflow and state, the request, band and lane, with "Added. The task waits in the queue for its turn." Then "Add another" (secondary) and "Close" (primary). |
| offline | A `--warn-text` line with `unplug`: "Offline. The draft stays on this device, and nothing is sent until you confirm it after you reconnect." Add reads "Keep draft" and sends nothing. |
| back    | Once the page reconnects, the line reads "Reconnected. This draft has not been sent. Send it now?" and the button reads "Send". Only that tap sends: the view never resends a draft by itself. |
| unsure  | A send lost its connection, or the daemon did not confirm it, so it may have queued the task. The line says so and keeps the draft. Once back, it says to check the Desk's All view, then send if the task is missing. |

The draft and its chips stay in the browser's local storage until the daemon takes the task, so a
reload or a closed tab keeps them.

Rows on the desk are at least `--row-min` (64 px) tall with a hairline above each: a state tile
on the left, then line 1 (task key in mono, step, tags, and the age on the right in `--text-3`),
line 2 (the question or reason, clamped at 2 lines), and a chevron. An ask row adds line 3 in
`--type-caption`: "Recommends" and the recommended option in `--text-2` at 600, then icons for
what the ask carries (`file-text` brief, `list-checks` plan, `git-pull-request` and the pull
request number). The whole row is the touch target.

### Asks list

History's Answered and Asks filters hold every ask, at `/history?kind=answered` and
`/history?kind=asks`. The older `/asks` address and the Desk's older asks lists open them. The Asks
filter shows facet chips, Band, Risk and Runner, on a phone too, kept in the address with the
filter, such as `/history?kind=asks&band=fast`. An ask opened from it steps through the asks they
leave. Band picks the task's band, with
its values in the factory's band order, then `none` for an ask with no band, such as an outside
ask. Risk picks what answering risks, with its values in this order: `irreversible`, when the
answer lets an irreversible step run or runs an agent's command; the task's merge risk `high`,
`medium` or `low`; the task's grade `red`, `yellow` or `green`; then `none` for an ask with none of
them. An ask can carry `irreversible`, a merge risk and a grade, and counts under each. Risk is a facet chip like Band, with the same tokens, and its values are words,
so it adds no token. An ask whose task changed since the person last looked has the changed dot and
a semibold question, as a [task row](#task-row-and-run-row) does. Each view shows these sections, in order, and leaves out an empty one:

| Section          | Open | Snoozed | Answered | All | Order        | Line 3                                       |
| ---------------- | ---- | ------- | -------- | --- | ------------ | -------------------------------------------- |
| Open             | yes  |         |          | yes | oldest first | "Recommends" and the recommended option      |
| Snoozed          |      | yes     |          | yes | oldest first | the `clock` icon and "Snoozed until 12:05"   |
| Answered today   |      |         | yes      | yes | newest first | "Answered", the answer, then who answered    |
| Answered earlier |      |         | yes      | yes | newest first | as above, with a date instead of a time      |
| Withdrawn        |      |         |          | yes | newest first | "Withdrawn" and why, such as "task revived"  |

Answered and withdrawn rows take the muted tiles from the state tile section. A long section
loads more rows as the person scrolls; its header keeps the total.

A snoozed ask leaves the Open section and the Open count until its snooze ends. The list reads the
asks of the last 7 days first; scrolling to the end of Answered or All loads the older ones.

### Routed ask

An open ask of a `hands-off` task can be routed to a lead agent (`routed_to`). It shows a **routed
mark**, "with lead", in the lead's name:

- **Rows** (Desk, Asks list): a `.tag` beside "Command" on line 1, or after the question in the
  wide table. It shrinks with an ellipsis when the row is narrow. The next thing's card shows the
  mark as a line in `--action-text` under the question. An answered
  or withdrawn ask has no mark.
- **Ask detail**: under the question, a line in `--action-text`, with the `corner-down-right` icon
  on the web: "lead is answering. You can still answer first: the first answer stands." The options stay enabled.
- The mark adds no token and no color: it reuses `.tag` and `--action-text`. An unrouted ask looks
  as before.

### Another runner's ask

In a factory of several runners, the lists mix every runner's asks in the usual order
([runners.md](docs/daemon/runners.md#every-runners-asks)). An ask of this runner looks as before.
Another runner's ask shows:

- **Rows** (Desk, Asks list): a `.tag` with the runner's name on line 1, which never shrinks. Once
  the runner's last alive message is over 3 minutes old, the tag takes `--warn-text` and line 3
  starts with "desktop last seen 40 min ago" in `--warn-text`. The wide table shows the whole tag,
  "desktop, last seen 40 min ago", after the question.
- **Runner facet**: a facet chip like Band, offering each runner with its count. This runner reads
  "workstation (here)". It shows only when the asks name runners.
- **Sent**: an answer or dismiss to another runner's ask is a submission, which its runner applies
  when it reads the log. Until then line 3 reads "Sent to desktop: approved" in `--action-text`, and
  the detail says under the question "Sent to desktop: approved. It applies when desktop reads the
  log." A refused submission reads "desktop refused approved: why" in `--warn-text` instead. An
  applied one shows as the ask's own answer.
- **Could not send**: a write the log did not take shows its error in place of the Sent line:
  nothing was sent, and the draft stays.
- **Command**: the armed option's command block and the Command section say "Runs on laptop".
- **Ask detail**: the context line carries the runner tag; under the actions a note says "This ask
  belongs to laptop. Your answer goes there through the log, and laptop applies it when it reads
  it. Snooze stays on laptop." Snooze is hidden. The task lives on that runner, so the context's
  key links to `/tasks?q=<key>`, where its row opens its actions.

It adds no token: it reuses `.tag`, `.facet`, `--action-text` and `--warn-text`.

### Ask detail

An ask opens into its detail: a full screen on a phone, the drawer on wide screens. It is ordered
for a decision. Every ask has its own URL, such as `/asks/42`.

**Decide** (the top, inside the thumb's reach on a phone):

1. **Header**: a back chevron with the list's name, the position "1/3" in `--type-small` and
   `--text-2` with tabular numbers, and previous and next buttons.
2. **Context line**: the ask tile, task key, step, lane, a "Command" tag for a command ask, age
   and revision. It wraps. The task key is an underlined link to the task's page, `/tasks/<id>`,
   and stays one after the ask is answered. On a touch screen its target is at least `--control`
   tall. An ask of another runner's task links to Work searched for its key.
   An ask whose answer lets an irreversible step run, and that has a `risk_estimate`, adds a
   **History line** under it: the `lock` icon and the server's `line` in `--type-caption` and
   `--text-2`. It takes no color, tile or level, so it never reads as a verdict on this change.
3. **Heading** in `--type-question`, or `--type-question-wide` in the drawer: the ask's title.
   A title that is the question without its question mark gives way to the question, so the
   page says it once. An untitled ask uses its question when that is one line of at most 80 characters. Otherwise
   the heading is "ENG-212 asks at approve-pr", or the question's first sentence for an ask with
   no task, cut at a word to about 80 characters with an ellipsis. A long agent question never
   fills the heading, so the options stay in view. Rows, the Desk's next thing and a task's open
   asks use the same heading.
   When the task came from an issue, the issue's title follows on the line below, in
   `--type-small` and `--text-2`, unless the heading already says it.
4. **Recommendation**, with no box: "Recommended: Merge." in `--text` at 600, the agent's reason
   in `--text-2`, then a `corner-down-right` line with what the agent does next after that
   answer.
5. **Options**: one full-width button per option, in the agent's order. Never reorder them. Each
   is at least `--option-min` (58 px) tall with `--radius-card` and a left-aligned label in
   `--type-option`. Ordinary options sit on `--surface` with a 1 px `--control-line` edge. The
   recommended option keeps the `--surface` fill with a 2 px `--recommended` edge, and shows
   "Recommended" under its label in `--text-3`, plus "Runs a command" when its answer runs one. An
  option its asker marked as approving the attached plan adds "Approves the plan as shown. The task
  will not ask again." between them, on any option, so a person knows what the mark does before
  they tap. In the drawer the options sit in one row, each with
   its key `1` to `9`.
6. **Write an answer**: a ghost button that expands into a 16 px text field with a "Send"
   button, on every open ask. A step's ask and a hold's ask need an answer, so they show no
   Dismiss (`dismissable` is false).
7. **Dismiss** and the [snooze](#snooze) buttons: ghost buttons on the same line as "Write an
   answer". Dismiss closes the ask with no answer and sends at once, with no undo bar, as
   `priory dismiss` does. Snooze shows only on an ask that belongs to a task.

**Read** (below, in the order a doubt follows). The ask page holds the ask's own parts; the task's
issue, brief, pull request and runs are entries of its [thread](#task-detail). An ask of a task
here, opened from outside the app, as an older notification does, opens in that thread at
`/tasks/<task>#ask-<id>`. One opened from a list keeps this page, as do another runner's ask and
an ask outside a task.

1. **Why**: the full question in `--type-read`, with its line breaks and links, when the heading
   does not show all of it; then what the agent says, as Markdown, with the run that asked; then "Trade-off." and
   "What waits." as two facts with the `scale` and `hourglass` icons.
2. **Plan**: the task's plan as Markdown; a checklist shows done items with `check` in
   `--ok-text`. Each file of it has its own `.sh` line with its path.
3. **History**: the answer history (below).
4. **Command**: for a command ask, the command and its target (below).

A section the task lacks, such as a plan, is left out.

An open ask that **approves a plan** puts Plan first, before Why, as the section the detail opens on.
Its options are disabled until the plan of its revision on screen is read, under a `layers` note,
"Reading the plan of revision 2 before you answer.", or "Could not read the plan: ..." when the read
fails. The answer bar shows the same note. While the plan is read, the Plan section holds its
place with "Reading the plan of revision 2."; a failed read says "Could not read the plan of
revision 2: ..." with Retry, which reads it again. When a file is cut, a `.note.warn` under the options, in the
answer bar and in the answer sheet says "The plan is cut at 64 KB. Read the rest at ... before you
answer.".

While such an ask is open and its plan is read, the Plan section draws each part as **rendered
blocks** that take comments, under a one-line note, "Tap a block to comment, another for a range.", through [Markdown](#markdown), with no line numbers beside them. Each
heading, paragraph, fence and top-level list item is a row, and a table is one row whose own rows
each select alone. A tap or click on a block's own content selects its source lines, except on a
link, a control or text being selected; a tap on its comment box or its comments selects nothing.
A first tap selects its lines, a tap outside the selection extends it to cover both, and a tap
inside it clears it. While the comment field holds words, a tap keeps its lines and its box and
moves the focus to the field: only Cancel or sending ends it. A block shows `--raised` at 55 % under a hovering
pointer and `--raised` when selected, with 4 px by 8 px of room around its text. On a coarse
pointer each block and table row is at least `--control` tall. Each row also holds
a button named by its lines, such as "Lines 3-4", that a keyboard reaches: it is visually hidden,
spans its block so Tab scrolls the whole block into view, and draws as a 2 px `--action-text` ring
on its block when focused. A table header row's button sits before the table, so a column header's
name is its own text. Cancel, `Esc` in an empty field and a sent comment return the focus to the
block's button without scrolling the page. Cancel keeps the words as a draft of those lines: the
next pick of the same lines brings them back, a pick of other lines starts empty, and a cancelled
draft holds no keys. "Source lines", a ghost toggle with
`file-text` on the part's heading row, beside its file name, shows the part as **numbered lines** instead, the same way, one
number per line; a part that does not parse, or that is still parsing, shows only those. A
selection made while the part parses keeps the numbered lines. Nothing of the source is hidden in a
plan: a link with a title or an empty label, and every image, show as their source; any other link
shows its full address; a fence wraps its lines; and a character that shows nothing or reorders
text, such as a zero-width space, a variation selector, a Hangul filler, a blank Braille cell or a
bidirectional control, shows as its code point, such as `<U+200B>`, in the blocks and in the
numbered lines. An emoji keeps its presentation selector and the joiners between its parts. A new
revision keeps a comment not yet sent, by ask and part, while its plan is read: its text stays, and
its selection moves to the one place its quote now sits. When the quote is gone or now sits in more
than one place, even on its old lines, the selection clears, and a `.warnline` says "The lines you
chose changed in revision 3. Pick them again to send your comment." No composer opens until the
person picks lines again. A field that had the focus takes it back with its caret once its section
returns, or gives it to that note. Until then, and while the note has the focus, a character key
presses no option and no other ask shortcut. While a comment on the ask's plan holds unsent words,
in either view and wherever the focus is, no shortcut acts: the asks entry's `held(event)` hook,
which `useShortcuts` asks before any shortcut, holds every key but Tab, and keys with Ctrl or Cmd
reach the browser. A key typed into a field, or a character key while single-key shortcuts are off,
asks the hook nothing, as no shortcut acts on it. A click on an option still answers. A held key says why: the comment box comes
on screen, from another section or phone tab if need be, with a `.warnline` "Keys wait for this
comment. Send it, or cancel it to use them." The words of a comment on a part that the new revision
no longer has show under the plan's last part, after "Revision 3 no longer has
.priory/plan-api.md, so your comment on it was not sent:", with a ghost Discard that frees the keys. A stored comment clears its draft only while the field
still holds the text sent, and a draft goes once its ask closes. A comment
and the composer sit under the row that holds their last line, so a blank line belongs to the row
above it and a table row's comment sits under the table. There, a composer on `--surface` with a `--control-line` edge and
`--radius-card` holds "Comment on lines 14-15", a 16 px text field, a ghost Cancel and a primary
Comment. A comment sits between two hairlines: its age and a ghost Delete, then its
text. A comment of an earlier revision reads "From revision 2, line 21." in `--text-2`, and one whose
lines are gone shows under "Resolved", with its quote struck through. One whose text now repeats
adds ", whose text now repeats", and one on a dropped file names it and shows after the last part. While comments wait, a
`corner-down-right` note beside the options says "2 comments go with your answer, whichever option
you pick." The options keep their labels.

A **go ask**, the human step of a batch's planning task, reads the batch first: Plan, Closes and
Splits, then Why. Plan is the [lane graph](#batch-page-and-lane-graph) with
numbered circles and each entry's files, under "Plan, 8 tasks in start order" and the plan revision.
Closes lists each issue the go closes, with why and its evidence; Splits each split issue, its parts
and why. The task's own plan result is left out, since the batch plan says the same. While the batch
is `asked`, "Edit the plan", a ghost button with `pencil` before the snooze buttons, jumps to the
Plan, and each entry row ends in a `more` icon button that opens its menu under the row: Move up,
Move down and Drop, `.btn secondary` at `--control` height. A move with no neighbour that way is
disabled. Drop on an entry that others start after arms first, as Cancel does on a task: the button
turns `--emph` with an `--action` ring and reads "Tap again to drop it and ENG-41.2, ENG-42". Each
edit sends the plan revision the page drew; the plan's `.note` then says the daemon's sentence, such
as "batch 4 is at plan revision 3", or why it was refused. Edit the plan never answers. The plan
shows only once it is read for the ask's revision on screen, so a Go never answers a plan the page
did not show. Until then the options are disabled under a `layers` note, "Reading the plan of revision
2 before you answer.", or "Could not read the plan: ..." when the read fails.

**Answer while reading.** On a phone, once the options scroll out of view:

- The header shrinks to one line: the heading, clamped, over the task key, step and revision,
  such as "ENG-212, approve-pr, revision 1", once the options scroll above the view. Options still
  below the fold leave the header whole. The back link keeps its chevron and drops its word, at
  `--control` width, and the position leaves. Scrolling the options back restores the header.
- A **sticky answer bar** on `--bar`, `--answer-bar` tall, holds two buttons with
  `--radius-card`: a secondary "3 options" with `chevron-up`, and the recommended option as a
  primary button with "Recommended" under its label. The recommended button answers as every
  option does: on one tap, held 5 s for Undo, when it can be undone, else on a second tap. A held
  answer keeps the page on its ask, with its strip. "3 options" opens the answer sheet. Only
  this bar has it: a dock shows every option, in a row or a column.
- The **answer sheet** slides up over `--scrim`: "Answer ask #42" and the revision, every
  option, the command block for a command ask, and a close button. Tapping the scrim closes it.

In the drawer, the decide part stays pinned at the top and the reading part scrolls under it.
The pinned part takes at most 50 % of the drawer's height and scrolls on its own past that. In
it, the question clamps at 3 lines and the recommendation at 4, each with a "More" ghost button
that expands it. Options sit in one row while each label fits on two lines, and wrap to a column
otherwise.

- After an answer, the next ask slides in and the position updates.
- Previous, next and a horizontal swipe move without answering. Nothing answers except a second
  tap on an armed option or "Send".
- **An option that cannot be undone arms first.** [Principle 8](#principles) is the rule: an
  answer that can be undone goes out on one tap, held 5 s for Undo. Only an irreversible ask's
  option outside its `undoable`, such as Merge beside Wait, a command's, a review ask's and another runner's arm first. The first tap arms it: it turns solid `--emph` with a 3 px
  `--action` ring, reads "Tap again to send" over "Confirm: Merge" and "This press lapses in 4 s", and a
  24 px ring, the `Countdown` of `components/Countdown.jsx`, empties over the 4 s. In a dock the
  armed option keeps the size it had before the tap: its words stay the option's, "Tap again to
  send" takes its note's line, the ring takes its star's place, and "Confirm" and the lapse are
  said to a screen reader. A notice such as "Could not send" stands above the options, so it moves
  none when it goes. Under reduced
  motion it stays full. The other options dim their text to `--text-3`. A second tap on it within the 4 s sends at
  once, with no undo bar. A second tap within 250 ms of the first does nothing, so an accidental
  double tap cannot send. A held key does not repeat into a send. A tap on another option moves the arm there. After the 4 s the option
  disarms, and the next tap arms it again. A new revision of the ask disarms it, so a second tap
  never answers an older question. In the drawer, the option's key pressed twice does the same.
- "Send" under the text field sends at once: pressing it is already a second, deliberate step.
- Leaving the detail returns to the list at the same scroll position.

Ask states:

| State     | What the person sees                                                                      |
| --------- | ----------------------------------------------------------------------------------------- |
| open      | As above.                                                                                 |
| sending   | The pressed option shows the loading state on itself: a spinning ring and "Sending…" under its label, which stays at full strength. The other options dim and take no press. Send under a written answer, and the bar's answer button on a phone, do the same. An open answer sheet stays open until the reply. A written answer that can be undone then shows the held strip with its words, as a tapped option does; one to an ask whose options take two taps has no Undo. |
| answered  | The card collapses to the question, the answer, who answered and when. No buttons.        |
| refused   | A `--warn-text` banner: "The question changed. Read revision 3 and answer again." The detail reloads the new revision; the old answer stays in the text field and in the history. |
| taken     | "Already answered 2 min ago: Merge." Shown when another answer came first.                |
| withdrawn | Muted: "Withdrawn: the task was revived." No buttons.                                     |
| offline   | Options stay visible but disabled, with "Reconnect to answer".                            |
| unsent    | A `--warn-text` line says why the answer did not go, such as "no priory daemon runs beside this server". The draft stays in the text field. |
| stored    | The next open ask opens as soon as the server says stored, drawn from its reply, while the lists read again behind it. |
| lost      | A dropped connection, or a reply that never came, gives the choice back with a `--warn-text` line: "The connection dropped before Priory confirmed this. It may be stored: send it again, and it is stored once." The draft stays. Sending the same answer again carries the same call id. |

A **command ask** (R6.8) binds one option to a command. Its answer runs the command, so:

- The option says so before any tap: "Recommended. Runs a command", or "Runs a command".
- The Command section and the answer sheet show the command in a mono block on `--raised`: each
  word of its argv in its own boxed chip, so a space, a quote or an empty word shows as it is, its
  target folder, the revision it is bound to, and "Runs at most once."
- It arms on the first tap as every option does, but reads "Tap again to run". The second tap
  sends the answer and runs the command.
- While armed, the command block sits right under the armed option on the ask's page and in the
  answer sheet, or right above the answer bar when armed there: the command line, its target and
  "Bound to revision 2". In a dock, at the screen's foot, it takes the full width above the options,
  in a row or a column: the dock grows upward, so no option moves under the finger. A long command
  scrolls inside its block, at most a quarter of the screen high. The person sees exactly what the
  second tap runs before it.
- After sending it shows the outcome: `running`, `done`, `failed` with the error, or `uncertain`
  in `--warn-text`: "Priory stopped while this ran. Check the target before you act on it."

### Markdown

Agent text renders as sanitized Markdown, never as HTML (principle 9): ask text, briefs and plans,
notes, an abbot's messages, an agent's report thread comments, memory candidates and string
journal bodies. Report rows, acceptance criteria and pick notes take its `inline` mode: a text of
one paragraph shows its bold, italics, code and links on one line, and any other text shows as
written, in a `.mdl` span that takes the Markdown link and code styles. Text a person approves or
accepts is `strict`, as a plan is: every plan, and a memory candidate's text and current text, with
its name and description showing hidden characters as code points. Text a person typed shows as typed, with autolinks and line breaks, since GFM would
read `__init__.py` or `a *b* c` as emphasis: their message to an abbot, their report thread
comments and every plan comment ([markdown.md](docs/daemon/markdown.md)).

- `Markdown` in `components/Md.jsx` renders GitHub markdown as React elements: paragraphs,
  headings, quotes, bullet, numbered and check lists, nested lists, tables, rules, bold, italics,
  strikethrough, inline code, fenced code blocks, links and images. A newline inside a paragraph
  breaks the line, except in a text from a file, a plan part or a brief, whose lines join as GitHub
  shows a file; two spaces or a backslash at a line's end still break it. Raw HTML and text and leaf directives show as their source text. A fence line's
  other words show as a `.info` line in mono over the block. A link or image whose target is not
  `https:` shows as its source text.
- Four **named blocks** draw from container directives. A block draws only when its opening line is
  exactly one of the forms below, with nothing else but trailing spaces, and its last line is a
  fence of at least as many colons as it opened with. Any other container directive shows its
  source as code: an unknown name, a block with no closing fence, a named block inside another, an
  opening line in any other form, a block that holds an opening of as many colons or more, whose
  fence could close either, and every block of a text with more than 100 of them.
  - `:::callout{kind=note|risk|decision}`: a box on `--raised` with `--radius-md` and 12 px of
    padding, and no rule down one side. A risk's box is `--tile-warn` at 12 % over `--raised`. A
    title line in 600 `--type-small` holds the icon and the word, 8 px apart: `message-text`
    "Note", `triangle-alert` "Risk" in `--warn-text`, or `check` "Decision".
  - `:::details[label]`: a `details` row, closed, at least `--control-fine` tall (`--control` on a
    coarse pointer), with a `chevron-right` in `--text-3` that turns 90 degrees when open, the label
    in weight 600, and "3 more lines, 41 words" in `--text-3` at its end. The count says how much
    the part holds, so a closed part hides nothing a person approves, even one long line. Its text
    stays in the page. An empty label shows the block as source.
  - `:::before` and `:::after`: a box each, as a callout without a rule, titled "Before" and
    "After" in `--text-2`. A before followed by an after share a `.bapair` row: side by side in a
    container 900 px or wider, stacked in a narrower one. In a plan ask each is a row of its own,
    so they stack. The pair is a wrapper, never a `:has()` rule: a `:has()` on `.md` recalculated
    the style of a 32,000-line fence for 30 s.
- A **`diff` fence** marks each line by its first character, on a tint of the block's width: `+`
  on `--tile-ok` at 16 %, `-` on `--tile-danger` at 14 % and `!` on `--tile-warn` at 16 %. Its
  text stays `--text`, since `--ok-text` falls under 4.5:1 on any tint of `--raised` in light
  mode. The mark stays, and a visually hidden "Added: ", "Removed: " or "Changed: " starts the
  line, with `user-select: none` so a copied patch still applies. Its `diff` info line shows only
  in strict text or with more words. A fence of more than 1,000 lines draws as plain code.
- In a container 600 px or wider, a `diff` fence is **split**: old lines on the left and new lines
  on the right, each side with its own line numbers in `--text-3`. Removed and added lines pair row
  by row, with an empty cell where one side runs out. A context line and a `!` line show on both
  sides. A `@@ -40,2 +40,3 @@` hunk header sets the numbers, which start at 1 without one; it and a
  `---` and `+++` file header span the row. Until a hunk's counts are spent, `---` and `+++` lines
  are a removed and an added line. A `\ No newline at end of file` note follows its line in the same
  cell, with no number of its own, and keeps the pairing. Any other line that starts with `\`, such
  as one first in the fence, after a header, or after a line that already has its note, is a row
  of its own, so every line of the source shows in the split view and in its copy. A 1 px `--line` divides the sides, and a long line
  wraps in its own column. The numbers and the right copy of a line on both sides are hidden from a
  screen reader and from a copy, so a copy reads as a patch. The width is the panel's, so the
  plan ask's 640 px drawer on a 1280 px window splits. Below 600 px, each side would hold fewer than
  about 30 characters, so a narrower panel keeps the unified view, and so does a diff inside a
  before and after pair that sits side by side.
- A **`mermaid` fence** draws as a chart: a flowchart or a sequence diagram, as an SVG image in a
  `--line` box with `--radius-md` on `--surface`, 12 px of padding, never wider than its box and
  never under 75 % of its own size: past that, it scrolls sideways in its box, a region named by
  the chart's `alt` that a keyboard reaches. The
  image's colours are the theme's tokens and its font is the platform's sans, since an image loads
  no font. It draws again when the theme or the mode changes. A bar under it, at least
  `--control-fine` tall (`--control` on a coarse pointer), shows the chart's `alt` in
  `--type-caption` `--text-2`, then "Source" with a `file-text` icon in `--action-text`: a closed
  `details` that holds the fence as code, and "Open large" with a `maximize-2` icon in the same
  type, on the bar's right. It opens a modal `dialog`: full screen under 600 px, and from 600 px
  inset 6 % with a `--line` border, `--radius-card` and `--shadow-sheet`, over `--scrim`. Its head,
  on `--bg` above a `--line` hairline, holds the chart's `alt` in 600 `--type-body`, a Zoom range
  from 25 to 400 % in `--type-small` `--text-2`, and Close as a secondary button. Under it a box
  that a keyboard reaches scrolls to pan and takes a two-finger pinch. The chart opens at the size
  that fits the box, never over its own. Close and `Esc` return the focus to "Open large". In
  strict text the bar also counts the fence's lines and
  words, the opening line's other words included, in `--text-3`. Until `chart.js` draws it, the
  fence shows as code. A chart that does not parse, is over a limit, takes over 3 s once the file
  loaded, or whose file does not load stays as code under one note in
  `--type-small` `--warn-text` with a `triangle-alert` icon: "This chart did not draw: line 19 does
  not parse." A limit's note names the size found. Offline, before the device kept the file, the
  note says "This chart did not draw: you are offline, and this device has not saved the code that
  draws charts yet." In strict text, a chart with a character that
  shows nothing or reorders text stays as code under such a note. One whose fence has other words
  on its opening line, or whose source styles, configures or comments, draws with its Source row
  open under the note "This chart sets styles or holds text that the drawing may not show." A
  chart never holds an answer back
  ([markdown.md](docs/daemon/markdown.md#charts)).
- A text over 1 KiB shows as plain text, with its line breaks and autolinks, while it parses off
  the page's thread. So does a text that does not parse in time, that throws or that is over 64 KiB
  ([markdown.md](docs/daemon/markdown.md#limits)).
- A table scrolls sideways inside its box, which a keyboard reaches: a region named "Table, N
  columns".
- A check list's open item shows an empty box in `--text-3`.

- Body in `--type-read`, at most `--measure` wide. Headings: h1 in `--type-read-h1`, h2 and h3 in
  `--type-read-h2`. Lists indent 22 px with markers in `--text-3`.
- Inline code in mono 13 px on `--raised` with `--radius-sm`. Code blocks in `--type-mono` on
  `--raised` with `--radius-md`; a long line scrolls inside its block, never the page.
- A heading section longer than a screen can collapse: a `details` row, `--control` tall, with a
  `chevron-right` that turns 90 degrees when open, the heading, and a count in `--text-3`, such
  as "4 criteria". A brief opens with Goal and Scope expanded and the rest collapsed.
- Links show their host after the text. An image on the web does not load: it shows its alt text
  and host. An **ask's picture**, an image that names a file Priory stored beneath `.priory/` when
  the ask was asked, draws in the chart's box: `--line`, `--radius-md`, on `--surface`, the image
  on `--raised` at most its own width. Until it loads, the box keeps the height of the size Priory
  measured, so the text under it does not move. A bar under it shows the alt text in
  `--type-caption` `--text-2` with the path under it in 12 px mono `--text-3`, and "Open large" on
  the right, which opens the chart's dialog; a tap on the picture opens it too. Two pictures in
  one paragraph draw as a pair, side by side in a panel 900 px wide or more. A video shows no
  frame and loads nothing until "Play video", a `--control` button with a `play` icon in
  `--action-text`, over its length and size in `--type-small` `--text-2` and "Loads when you play
  it" in `--text-3`. A picture that did not load, or that Priory refused, keeps its caption and
  says why in `--type-small` `--warn-text` with a `triangle-alert` icon: "Not shown: an SVG or
  HTML file is refused: it can carry script." A picture that did not load or draw adds a Retry
  button, and locks the options as an unread plan does. The options' note then says "A picture of
  this ask did not load. Retry above, or answer without it." with an "Answer without it" ghost
  button that opens them for that revision
  ([asks.md](docs/daemon/asks.md#pictures-in-an-ask)).
- A quote sits in a 1 px `--line` box with `--radius-md` and 8 px by 12 px of padding, its text in
  `--text-2`. No block has a rule down one side. Strikethrough is in
  `--text-2`. A rule is a 1 px `--line`.
- A table sits in a `--line` box with `--radius-md`, in `--type-small`, and scrolls inside it,
  never the page. Headers are weight 600 in `--text-2` on `--raised`. A cell is at most 28ch wide.

### Link cards

A result, a report and an ask carry up to 10 links to what an agent made for a person to read
(see [tools.md](docs/reference/tools.md#links)). `LinkCards` draws them on three pages.

- **A card** is an `<a href>` with `target="_blank"` and `rel="noopener noreferrer"`, at least 44 px
  tall, on `--surface` with a `--line` border and `--radius-md`. It shows the kind's icon in
  `--text-2` (`panels-top-left` for an artifact, `image`, `file-text` for a doc, `globe` for a
  page), the title in `--type-body` weight 500, a caption in `--type-caption` and `--text-3`, and
  an `external-link` icon in `--text-3`. A long title wraps inside the card.
- **The caption** is the label and the URL's host: "Claude artifact, claude.ai" or "Page,
  github.com". Only a `claude.ai` URL under `/artifact/` or `/code/artifact/` reads "Claude
  artifact", so a title cannot hide another site.
- **The layout** is a grid of two from 600 px and one per row below it. The ask detail keeps one
  per row.
- **The task page** has a Links section after the Plan, with a tab and a count. It lists each
  result's links, newest first, under its step's name and age.
- **The report page** shows its links under the header, before the section chips.
- **The ask detail** shows its links right after the options, under "Open these before you answer"
  when there are two or more.
- Nothing is embedded, previewed or fetched: no iframe, thumbnail or favicon. An `image` link is a
  card, not an image.

| State | What shows |
| ----- | ---------- |
| none | Nothing: the section and its tab are hidden |
| another runner's task | The same cards, from the post on the log |
| a dropped link | "2 more links are only on laptop." under the cards, in `.note` |
| a link that fails the check again | A card with no link: `triangle-alert` and the title, then "Not a safe link: only https: opens." in `--warn-text` |

### Review

The review page, at `/review/<task>`, reads a task's pull request: its diff, its files as a tree and
its description. The task's page, the Desk's card and the ask's detail open it with a secondary "Review
the diff, N files". `docs/design/review-page.md` holds its plan and its measures.

- **Wide screen**: the page sits on `--surface` under the top bar, in three rows and a workspace.
  The title bar, 58 px, holds "‹ Task", `#N` and the pull request's title, the chips for the checks,
  `+N -N` and the head sha, then the panel's tabs and one primary "Answer `A`". The tabs are Files
  `F`, Description `D`, Guide, and Screenshots `P` with its count, each a toggle with
  `aria-pressed`: a press opens its tab in the panel, and a press on the open tab closes it. The
  guide's strip, 44 px, says what the guide does in a word, with "Read it" or "See why", and the
  files viewed. Its height never changes, so the line read stays put. The workspace holds the
  panel, when one is open, and the diff, which takes the rest of the window. The panel starts at
  310 px and its handle, 9 px with a 3 by 36 px grip, sets it between 255 px and 52% of the window,
  by a drag or by `←` `→` (25 px), `Home` and `End`. The device keeps the width and the last tab.
  The panel's head names the tab, with a Close button; the end of the review drops the head, since
  it names itself and has "‹ The diff". The diff's bar holds Split and Unified as a segmented
  control, the file's path, and "Next file: name `]`" or "Back to step N". A key hint bar spans
  the foot. Until the person picks a layout, the diff is split while each side, its numbers
  included, keeps 320 px, and unified below that. A picked layout holds at any width, and the
  device keeps it. A colleague's pull request uses the same page with Files and Description only.
- **Phone and tablet**, below 1024 px: the frame's tab bar hides. A 46 px header holds "‹", `#N`
  and the title. The guide's strip sits under it, and the code takes the rest: unified, with
  wrapped lines. The foot holds the acts row, "Next file: name" or "Back to step N" and "Drafts,
  N", only while no tab is open, then one row of the tabs and Answer, down to 360 px, where
  Screenshots shows as its icon. A tab opens as a sheet over the code, inset 0, which keeps the
  code's scroll; the code under it is inert. The address names the open tab in `place`, so Back
  closes the sheet.
- **File card**: `--surface`, a `--line` edge, `--radius-card`. Its sticky head holds the path in
  mono with its folder in `--text-3`, a tag for what the file is ("new", "deleted", "renamed, 98%
  alike", "mode", "binary", "generated", "too large"), `+N` in `--ok-text`, `-N` in `--danger-text`,
  and a Viewed checkbox with its `V` key. A file with no lines to draw says what it is in
  `--text-2`: "A binary file: there are no lines to show.", "Only its mode changed, from 100644 to
  100755.", "A new empty file.". A generated file holds its lines behind a ghost "Show its N changed
  lines", unless a draft or an open comment box is on it.
- **Lines**: an added line on `--ok-soft`, a removed one on `--danger-soft`, its number on the same
  tint, with a 4 px bar in `--ok-text` or `--danger-text`. A changed word sits on `--diff-add-word`
  or `--diff-del-word`. Picked lines and their numbers sit on `--you-soft`, unmixed with the line's
  tint. Code is mono, 12.5 px on 20 px, with no ligatures, so each character shows as itself. Lines
  wrap in both layouts, and nothing scrolls sideways. A wrapped line keeps one number, on its first
  row, and its next rows sit 2 characters past the line's own indent. Both sides of a split row stay
  level. A copy of a wrapped line holds no break. A resize keeps the line at the top of the diff.
- **Syntax**: `--syn-keyword`, `--syn-function`, `--syn-constant`, `--syn-string` and
  `--syn-comment` (italic), each at 4.5:1 or more on every line background, as `contrast.js`
  asserts. No gold: gold stays the person's. Colours come after the text with no change of layout.
- **Tree**: folders first, each by name, with numbers by value: `step_2` before `step_10`. A folder
  that holds one folder joins it in one row (`crates/mailer/src`). A folder's name takes the whole
  row, and "2 files, 0 viewed" and its lines go under it. A file row holds a checkbox, its name and
  its lines, or its tag in one word: "renamed", where the file's head says "renamed, 98% alike". The file on screen sits on `--action-soft` with a 3 px `--action` edge. Above the tree,
  a filter with its `/` key and "Fold all" or "Unfold all". Rows are 28 px on a fine pointer and
  44 px on a coarse one.
- **Description**: the summary, the text before its first heading or else its first section, under "The description" and
  "its summary", then "Read all of it `D`". Read in full, it lists its sections as chips, draws
  GitHub's folds open under a dashed `--control-line` rule ("GitHub folds what follows under “Logs”.
  Here it is open."), and draws a file the diff holds, named in code, as a link that opens it. A
  source line names where the text came from and when: "#212 from GitHub, last changed there 2 min
  ago, head abc1234", or "as it stood when the pull request closed 3 days ago". A named block such as
  `:::callout` shows as its source, so the author's text never looks like Priory's own.
- **Hostile content**: names and lines stay text. A character that shows nothing or reorders
  text, such as a direction override, a zero-width character, a line separator, a soft hyphen, a
  tag, a variation selector or a control byte, shows as its code in `«U+202E»`. A carriage
  return stays only at a line's end, and the file's head warns in `--warn-text` with the count. A
  line longer than 4 KB ends with `«line cut at 4 KB»`, and the head counts such lines. The head
  also says a change of mode, "Its mode changed from file (100644) to executable file (100755).",
  whenever both sides exist, and "Only its line endings changed, between CRLF and LF" when that is
  all. A file the highlighter does not colour within 8 s shows as text: "Colouring this file took
  too long, so it shows without colours."
- **States**: while the page's own code loads, it shows three `--raised` bars, and a failed load
  offers a ghost Retry. A file waiting for its lines shows the same bars. A failed read says what
  failed and offers a ghost Retry, and never retries by itself. Offline, the library's failure says
  the page is offline. A push while the person reads shows a bar on `--agent-soft`, "A new push
  came: head abc1234. The diff on screen stays until you show it.", with "Show the new push". The
  head's sha and totals stay those of the diff on screen. Once a diff is on screen, a busy read of
  the task keeps it.
- **Source**: one `--text-3` line above the diff says where it comes from and how old it is: "From
  the pull request on GitHub, fetched 2 min ago." When GitHub could not be read, the line turns to
  `--warn-text` with `triangle-alert`, in a `--line` border: "GitHub could not be read: why. This
  is the pull request on GitHub as fetched 14 min ago." When the clone's head is not GitHub's, the
  warning line gives the server's sentence: "Commit 4f2a9c01d3e7 is in the clone and not on GitHub
  yet: this is the pushed head 9b1e07c2aa44. Fetched 2 min ago." When both hold, the line gives
  GitHub's failure first, then the clone's sentence. While the first fetch runs, the
  page says "The diff is being fetched from GitHub" and reads the task again every 2 s.
- **Keys**: a touch screen shows no key hints: no hint bar, and no `kbd` on a button or the filter.
  `]` and `[` the next and previous file, `↓` `↑` a file's lines, and `J` `K` too until a guide is
  ready, `Shift` with them more or fewer lines. With a ready guide, `J` and `K` open the next and
  previous station, and `0` returns to the open step or to where a quiz's line moved the diff from.
  `C` comment on the picked lines, `V` mark viewed, `F` the Files tab with the focus on the tree's
  current row, `D` the Description tab, `/` the filter, `P` the Screenshots tab, `A` the end of the
  review, `T` the task's page, `Esc` closes the panel, then the Desk. At load and after `]` or `[`,
  the open file's lines take the focus, so the arrows and `C` act at once. The end gives its
  heading the focus. In the screenshots, `]` and `[` move
  between them. In a comment, `Ctrl` `Enter` saves and `Esc` cancels. In the written answer,
  `Ctrl` `Enter` sends, as "Send the answer" does. The summary takes no send key.
  `V`, `]`, the bar's "file N of M", the tree's current row and "Next file" all name one current
  file, read at the moment of the press. A click, `]`, `[`, the tree or the address chooses a file:
  the page aligns it to the top of the diff, or as near as the end of the diff lets it. The choice
  holds while the file stays within 4 px of where the align left it. When a file above draws and
  moves it, the page aligns it again. Once anything else moves it, such as a key, a finger, a
  screen reader or the focus, the current file is the one at the top of the diff. `V` always marks
  the file the bar names, also from the tree: `Enter` on a row opens it, which makes it the bar's
  file. On a phone, Files shows the bar's file as the current row. A held `V` marks once. An address with a line scrolls to that line once its file draws, and a click on a
  line leaves the scroll where it is. A line past the lines read says "Line 2500 is past the lines
  drawn: read on to reach it." beside "Read on". The setting that turns single keys off turns these
  off too, and `G` then a letter stays the place's. A file stays viewed while both its sides and its modes stay the same.
  In the tree, `→` unfolds then enters, `←` folds then climbs, `Shift` `←` folds all, `Enter` opens.
  No key on this page answers an ask.
- **Guide strip**: under the title bar, one bar per step, a dashed square for "Outside the guide" and a
  square for the quiz. The open station is a 14 px outlined bar, a visited one is filled in
  `--text`. Its line says "Step 2 of 5", "5 steps, not started" or "Outside the guide, 0 of 35
  viewed". After a push it adds ", 1 changed since the guide", or ", 1 differs on screen" while the
  guide is for a push the screen does not show yet. Before a guide is ready, the same strip shows the files viewed, one bar per file or per
  group of files, so the guide's arrival moves nothing.
- **Guide panel**: one `--surface` box with a `--control-line` edge and a fixed least height of
  156 px, so its states replace each other in place. Its title is a live `status` and takes no
  focus. It says what the guide does, in one of these states:
  - reading: "Reading the guide's state".
  - waiting or writing: a spinner, "A review guide waits to be written" with the server's reason,
    such as "Waits for room: 0.4 GB of memory free, 1 GB needed", or "A review guide is being
    written", the commit it is for, and a ghost "Do not write this one" or "Stop writing this one".
    In every state, another guide of the pull request that waits or runs is listed with "Stop
    guide 3", so each Stop names what it stops.
  - idle: "No guide yet" and why none started: a change under 50 lines ("A small change, 12 lines:
    a guide starts on a tap."), the device's setting off, with a link to Settings, or a closed
    pull request. A secondary "Write a guide" starts one. A start that another start answers with
    `202` keeps the button busy and reads again every 2 s, for 30 s at most.
  - failed or stopped: `triangle-alert` in `--warn-text`, the reason, "The diff is whole without
    a guide", and "Try again" or "Write it again".
  - ready: "Guide ready: 5 steps, quiz of 3", who wrote it ("Written by a run of haiku" or "From
    the pull request's description") and for which commit, then a primary "Walk from step N `J`"
    and a secondary "Keep reading", which shrinks the box to one line.
  - after a push: "A push came after this guide was written", which steps changed, and a
    secondary "Write a fresh guide". The steps move to the diff on screen.
  - a guide for a push not shown yet: "This guide is for commit c0ffee4, and you still read
    a1f3c9e", which steps differ there, and a secondary "Show the new push". The steps move back to
    the diff on screen, and no line carries the diamond. A step whose lines differ says "These lines
    differ in the diff on screen", with "Show the new push".
  - another runner's task, offline or a failed read: one sentence that says where the guide is or
    what failed, with no dead button.
- **Guide walk**: the panel gives way to the stations as rows: a numbered square, the step's title
  and its place in mono, then "Outside the guide" and "Quiz". The open step is a card: "Step 2 of
  5", its title, its text through the Markdown component in strict mode, with a named block shown
  as its source, and its place. A one-line `--text-3` note above says who wrote it and that its text
  is untrusted. A wide screen's foot holds "Next: title `J`".
- **Step lines**: a step takes the diff to its file and line. Its file draws only the step's lines
  and 3 around them, between two `--raised` bars: "386 lines of the diff above, outside this
  step." with a ghost Show. A step's lines carry a 2 px `--text` rail in the gutter. After a push,
  a line new since the guide carries a diamond, and a quiz's cited line an outline. The file's
  head carries a "step 3" tag, also for a file a step names only among its other ranges, or a
  dashed "not in the guide" for a file outside it. A guide never marks a file viewed. Away from the
  step's file, the diff bar holds "Back to step N `0`". A draft or an open comment box on lines the
  window folds away sits above the file's lines, with "Step 1 shows lines 20 to 24 of this file, so
  these lines are folded away."
- **Outside the guide**: its station says how many files and lines no step shows, and the tree
  shows only those files, in the same folders, under All and Outside as a segmented control. The
  diff lists the same files as the tree and opens the first of them. It also counts the changed
  lines of the steps' own files that no step shows, with one row per file that opens its first such
  line, so a step on 5 of a file's 900 lines never counts the file as read. A file the guide lists
  outside counts there only. When those lines do not read, it says "Could not count the lines no
  step shows." with a ghost Retry. The station shows whenever a file or a line is outside, or the
  count failed. All, a draft, or a file opened elsewhere brings every file
  back. A file with an open comment box stays listed.
- **Quiz**: a card that blocks nothing: "Quiz, question 1 of 3", "A reading aid. It never blocks
  your answer or a merge.", the question, and up to four options as radio rows with their digit.
  `1` to `4`, `Enter` and `S` act only while the quiz holds the focus. Its buttons, Check, Try
  again, Next question and Skip, stand in the page's foot beside Answer, so none is ever under the
  fold. A wrong answer says "Not this
  one", why, and the cited line, and the diff moves to that line with "The diff moved to line 22
  of retry.rs, for the quiz" and `0` to go back. The score shows at the end, and the first tries
  stay on the device.
- **Screen reader**: the tree is a `tree` of `treeitem`s with one tab stop. Each line reads its
  change and its number, such as "added line 12:", and the gutter is hidden. A move between lines
  is announced in a live region. Focus never jumps: only the diff's own column scrolls.
- **Comment**: a click or a drag on line numbers, a tap, or `Shift` with the arrows picks lines.
  A named "+" ("Comment on these lines", 24 px, 30 px on a coarse pointer, `--text` on `--surface`
  with a `--control-line` edge) sits left of the last picked line's number, in room the gutter keeps
  for it, so it hides no number. It opens the box under the lines: "Comment on lines 21 to 23", a
  hint, a 16 px field, "Kept as a draft until you send. It goes with your answer, and GitHub gets
  it as login.", Cancel and a primary "Save draft". The box scrolls itself into the room between the
  bar and the keyboard, with its last line above it. A save that fails keeps the words, says why in
  `--danger-text` and turns the button to "Save again". No "+" shows where no comment can go.
  One box is open at a time: "+", `C`, Edit or a pin over a box with unsaved words says "Save or
  cancel the comment you are writing first." and keeps it. A new comment's words move to new lines.
  The box keeps the head its lines were picked on, through a push shown, and keeps its focus when a
  draft arrives on its file. An edit whose draft was sent or deleted stays, as a new comment. A
  box whose lines the diff on screen does not show sits above the file's lines with its quote, and
  above the list when its file left the diff: an open box is always on the page. It takes the
  focus when the person opens it, never when it is drawn again. A save runs once at a time.
  `Esc` or Cancel closes an empty box at once. A box with words closes with "Comment closed." and
  "Bring it back", which opens it again with its words and the focus. Another tab of the same
  review takes the words, the summary and the answer this one keeps, so neither writes over them.
- **Drafts**: a draft is a card on `--you-soft` between its lines: "Your draft" and its lines in
  mono, its words, ghost Edit and Delete. Delete reads "Deleting" until the reply. A draft a push
  moved says "A push moved it here from lines 11 to 12."; one on lines a push removed sits above
  its file's lines, "On an older commit: abc1234 lines 40.", with the line it quoted. The tree shows
  a gold count per file and per folder, named "2 drafts". "Your drafts N" lists them under the
  description, each a button that opens it.
- **Screenshots**: the tab shows one picture at a time under a bar: previous and next, "1 of 2:
  order page, 390 light" and "Click the picture to pin a note.", or "Tap" on a touch screen. Before
  and After sit in a segmented control above the picture. Each picture is a button named for its screenshot: arrows move a cross,
  `Enter` pins. A pin is a 26 px gold disc with its number. The foot says "A note on a screenshot
  goes to the agent only. GitHub does not get it."
- **End**: `A` or Answer opens "What your answer sends", or "What your review sends" with no ask.
  It opens in the panel, at least 640 px or 52% of the window, with no panel head, since it names
  itself; on a phone it is a sheet. Its end shows the ask's question under its title in
  `--text-2`. Its back link, "‹ The diff", closes the panel. A box "To GitHub: one review
  with N comments", or "with its summary" when only a summary goes, says "On repo#212, posted as login, the login this Priory uses." and lists them,
  each a button to its lines. A box "To the agent" lists the notes on screenshots, each with the
  number its pin shows on its screenshot. Three comments
  and a note fit above the options at 1440x900. A longer list ends in a strip, "2 more below", that
  counts every comment, the summary and the written answer out of sight, and scrolls to them, and the options stay in the foot. The foot takes at most half the
  screen and scrolls, and its rows keep their height, so no option clips its words. A ghost "Add a summary" says "GitHub shows it
  as the review's text, and the agent reads it first." "Not sent: which files you viewed. That stays
  on this device." The foot holds each option of the ask, "Send
  back with 3 comments and 1 note", with "5 s to undo." or "It cannot be undone. Tap twice.", the
  recommended one drawn as the Desk draws it and marked "Recommended.". Then a secondary "Rebase and
  resolve conflicts", which writes its line into the answer and sends nothing, and ghost "Write an
  answer", "Send 3 comments, answer later" and "Open the ask". The written answer says "It goes to
  the agent only, with the 3 comments. GitHub gets the comments and the summary, not this answer."
  Without an ask it says the agent reads them at its next turn. The summary, kept per pull request,
  and the written answer, kept per ask, outlive a visit to the diff, a reload, an Undo and a new
  ask. An answer written for an older revision stays, with "You wrote this answer for revision 2.
  The question changed since: read revision 3 before you send it." Once the review applies, a field
  clears only while it holds the words that review carried, also when it applied while the page was
  away. New options, options whose drafts,
  words or head changed, and an answer box that opens, take no tap for 600 ms, and an armed option
  disarms. "Write an answer" keeps its room once the box opens, so nothing slides under a second tap.
- **Undo**: one tap sends the comments and the answer together, held 5 s. A strip at the foot of
  the page, on a phone's end above the foot so it covers no option, shows the countdown, "Sending your answer and your 3 comments. Nothing goes to the agent
  or GitHub for 5 s." and "Undo `Z`". An undo brings the drafts back as they were, "Undone: ...,
  back as they were." An answer that cannot be undone, such as Merge, arms on the first tap, "Tap
  again: Merge with 3 comments", and goes on the second, with no hold. A reload keeps the hold. An
  undo whose request failed keeps the strip and its Undo, with why beside them. A send whose reply
  dropped says "Not confirmed", then shows the hold or the review the server has. A held review the
  server refused says why once its hold ends, and one it applied says "Sent:". "Not confirmed" stays,
  with the options and sends off, until a read names the call; only a call the server refused or withdrew reads "Not sent". An undo
  whose reply dropped leaves the strip once a read shows the review gone. It says "Undone" only
  once a read shows the call withdrawn: a read with no trace of the call, as while the send is
  still on its way, says "Not confirmed" and looks again.
- **Not on GitHub**: on the end's 640 px, "The agent has your answer. GitHub does not have the
  review." and the time in 24 hours, or "GitHub may have the review." when the post did not say,
  a box "Delivered to the agent", a `--danger-soft` box "Not posted on GitHub" with GitHub's reason
  and the comments, what to do ("sign in again with gh auth login on the runner, then post again"),
  then a primary "Post the review again" and "Copy the 3" in the foot, with no Copy for a review
  with no comment on code.
- **Cannot comment**: a task on another runner says "This task runs on runner name: its drafts and
  its diff stay there. Comment in that runner's web view." A merged or closed pull request says
  comments still reach the agent. Offline, a warning line says "You are offline. What you write
  stays in its box: save it once you are back." No button stays that does nothing.
- **A pull request no task holds**: the page takes comments as a task's does, with no Guide and no
  Screenshots tab, and its draft box says "GitHub gets it as login." `A` opens "What your review
  sends", which ends in up to three options side by side on a wide screen and stacked on a phone:
  "Approve as login" ("Approves head a1f3c9e, with 3 comments. 5 s to undo."), "Request changes as
  login" and "Comment as login". An option GitHub would not take draws no button: its why shows
  once below the others, such as a merged pull request's "a verdict gates nothing now". Request
  changes and Comment with nothing written say "Write a comment or a summary first." A first tap
  on Approve that may merge arms it: "Tap again: approve as login", "Auto-merge is on, so this
  may merge it at once. Then 5 s to undo." A newer head stops Approve in `--warn-text`. The strip
  says "Approving with 3 comments. Nothing goes to GitHub for 5 s.", then follows the post. A
  review GitHub refused shows a `--danger-soft` box, "Your last review did not reach GitHub", with
  why, above its drafts, which are back. The note under the summary links to others' comments on
  GitHub.

### Pull request summary

The pull request's title, then a line of branch, base, additions in `--ok-text`, deletions in
`--danger-text`, file count and head sha. Then the largest files, up to 4 on a phone and 5 in
the drawer: path in mono (ellipsized from the left), counts, and five squares of added and
deleted share in `--tile-ok` and `--tile-danger`. Then the checks, in a box on `--surface` with a
`--line` edge and `--radius-card` (class `pr-checks`, apart from Markdown's task list `checks`),
and the review state. A check that passed takes the `check`; one
with no conclusion yet takes the live dot and "running"; a `skipped` or `neutral` one takes the
muted `minus`; a `cancelled` one takes the warn `rotate-ccw` and "cancelled", since it needs a rerun,
not a fix; every other conclusion takes the `x`. Check and review states read in plain words:
"passed", "changes requested", "timed out".

The box opens with one sum line, `--control` tall: the worst state's tile, its count in semibold in
that state's text color ("1 check failing", "1 check running", "2 checks passed"), then the other
counts in `--text-2` ("2 passed, 1 skipped"). Failing comes before cancelled, cancelled before
running, running before passed, passed before skipped. Under the line, one row per failing,
cancelled or running check, each with its tile, name and the sum line's word for its state:
"failed", "cancelled", "running", "passed" or "skipped", and "timed out" for a check that ran out
of time, which takes the `x` with the failing ones. A cancel that another workflow event's run of
the same check replaced draws no row. When a check was cancelled, none failed and every check
ended, a `.note.warn` under the rows says "Cancelled, and no run replaced them: rerun them on this
head. No code failed.", in the singular for one. When GitHub did not say why a check was cancelled,
it says "Cancelled, and GitHub did not say why: read their logs first, as a job that runs out of
time is cancelled too." instead. The passed and skipped checks fold behind a ghost "Show 2 passed and 1 skipped"
under those rows, with `aria-expanded`; it reads "Hide 2 passed and 1 skipped" while they show.
When no check fails or runs, the sum line alone draws, with a ghost "Show" at its trailing edge,
whose `aria-label` names what it opens: "Show 2 passed and 1 skipped".

A task with a stack of two or more pull requests adds "Stack, bottom first: 3 PRs" in
`--text-2`, then one `.hist` row per pull request, bottom first: a small tile, the number as a link
in mono, "branch into base", the checks when known ("1 of 2 checks failing", else "1 of 2 checks cancelled", for the latest one
only), and the state at the trailing edge. Tiles: merged `done`, closed `dropped`, the next to merge
`ready`, other open ones `queued`. The lowest open one reads "open, next to merge" in
`--action-text`. One pull request keeps the summary above with no stack rows. A stack whose latest
pull request has no events yet shows the stack rows alone, under the title "3 PRs".

### Trace waterfall and run blocks

The trace is the task's runs and waits on a time axis, ending at now.

- One row per run or wait, 28 px tall: a label (state icon in the role's text color, step and
  run id) and a bar on the axis. Bars: `--tile-muted` for moved and asleep runs, `--tile-warn`
  for lost ones, `--tile-ok` for done, a dashed outline for a wait, and stripes of `--wait` for
  the open ask. The duration sits after the bar, or before it near the right edge.
- The ask's row is selected: `--action-soft`, with no leading bar.
- On a phone the label column is 138 px and the axis shows two ticks; in the drawer, 190 px and
  every half hour.
- **Run blocks** are the same bars without labels, 10 px tall in one strip: a task's runs at a
  glance in a row or a card.

### Answer history

Every revision and answer of the ask, newest first: a small tile, a sentence and a time in mono.
The answer of the current revision says who gave it: "Answered Merge by agent:lead", or "by a
person" for an answer from the CLI or the web view. An answer from before Priory recorded who
answered says nothing. An answered row in the lists and the answered card say it too: "Answered
Merge by agent:lead", and "By agent:lead." after the age.
A refused answer shows on a warn tile with "Refused:" and the answer in `--warn-text`, and why.
Another runner's ask also lists each answer and dismiss sent to it, at the time it was sent: "Sent
approve to desktop for revision 2. Not applied yet" on a `queued` tile, then "desktop applied it" on an
`answered` tile, or on a `withdrawn` tile for a dismiss. A refused one reads "desktop refused it: why"
on a warn tile in `--warn-text`.

### Task row and run row

- **Phone**: one component, `TaskListRow` in `components/TaskRows.jsx`, draws every task row of
  Tasks, the Queue and the Desk's Queue, Asleep and All views. Its first column is the
  [Turn mark](#turn-marks) of the task's `turn`, centred in a `--tile` column. A `failed` or
  `blocked` task has the `stopped` mark, and its sentence still says "Waits on you". A `dropped`
  task is nobody's turn but not done: it keeps its muted [tile](#state-tile), and its sentence says
  "Dropped: ENG-300 replaces it". Line 1 is the title in 600 `--type-body`, or "No title yet" in
  400 `--text-3`, with the age at the right end of its column in `--text-3`. Line 2, the meta line in
  `--type-caption` and `--text-3`, holds the [Key](#turn-marks), then workflow and step, state, the
  PRs and batch tags, lane, band and the runner. A part with nothing to say is left out. Line 3 is the [Turn sentence](#turn-marks), from
  `turn.party` and `turn.why`. The page works out no turn of its own. A row has no chevron: a tap
  anywhere on it opens the task, on the Desk as on every list, and its key is a link named by the
  whole key, so a screen reader hears "ENG-239" in one piece. A live run's row is the same, and its
  meta line holds the key, step, agent and model, band, runner and run id. Its mark is its task's
  turn: the `agent` mark while the agent works, or the party that has the turn, such as `you` for
  an open ask, whose sentence then follows the meta line.
- **Older server**: a row with no `turn` keeps its state's [tile](#state-tile) in place of the
  mark, and the daemon's reason, when it has one, in place of the sentence. It guesses no party.
- **The step never truncates.** The meta line names the step once when it equals the workflow's
  name, "implement" rather than "implement implement", and "implement, approve-pr" otherwise.
  When its parts do not fit, such as a long key, a step or a tag, each part that does not fit
  moves whole to the next line. A word breaks inside only when it is wider than the row by
  itself, as a long key can be. The lines under the title also take the age's column, except on a
  Queue row, whose Move menu sits there.
- **Wide**: a table, `--row-wide` (38 px) at least, with columns for state, key, title, workflow
  and step, runner in a factory of several runners, lane, band and age (tasks), or state, run id, key, step, agent and model, outcome,
  duration, tokens and started (runs). On Tasks the state cell holds the turn mark and the state
  word, the Task column is 176 px so a key's date part fits whole, and the turn sentence sits under
  the title. Numbers are right aligned in `tabular-nums`.
- **Title**: on the Tasks table a title wraps to two lines and is cut with an ellipsis only past
  them, with its PRs and batch tags kept whole after it. The turn sentence and a Sent line each
  keep their own line. A key or a step never truncates: a key part that does not fit moves whole to the next
  line, as on a phone. A step that does not fit moves whole under its workflow. A step
  equal to its workflow's name is written once. A narrow last column holds the `chevron-right`, so Age holds the
  time alone and shows a full date at 1440 px.
- **No title**: a task with no TL;DR and no request text reads "No title yet" in `--text-3`, never
  its key a second time. A schedule's task is titled by its schedule instead, such as "Mutation
  cleanup, 25 Dec 02:00" (see [Schedule titles](docs/reference/serve.md#schedule-titles)).
- A task that is a batch's entry or planning task carries a `.tag` with the `layers` icon, "batch
  4", that opens the batch's page, `/batches/4`. The row's key is a link too, so a keyboard reaches
  the task; a tap anywhere else on the row opens it.
- A task with a stack of two or more pull requests shows `3 PRs` as a `.tag` after its state, in
  task, asleep and stopped rows. The wide desk table puts it above the row's reason. A task with one
  pull request shows none.
- States: default, pressed (`--raised`), selected (`--action-soft`, with no leading bar), new (fading `--action-soft`), focused (focus ring).
- **Changed**: a task that changed since the person last looked has an 8 px `--radius-full` dot in
  `--text`, centered in the row's left gutter. Its title is 600, as every task row's is, and "No title yet" stays 400. Amber stays for what waits on a
  person. The dot takes no column, so changed and unchanged rows keep the same columns. A screen
  reader hears "Changed." before the row. A change is a new step or state, an event routed to the
  task, or a new ask; a run alone is not. Opening the task's page records a visit to it, for this
  person on every device, which clears its dot until its next change. Another runner's task has
  none. The Asks list marks an ask the same way, by its task.
- A live run shows its duration counting up once per minute, not per second. Tapping a run opens
  its task's page at that run, which holds its Activity timeline and the terminal.
- Tokens add up input, output and cache tokens: "640", "1.5k", "312k", "3.3M". The task page's
  trace and the Costs lens use the same format.
- Another runner's task row is the same component. Its mark and sentence come from the `turn` this
  server works out from what that runner's claim says, and "Waits on you" once its lease lapsed. Its hold's word stands in for
  the state, and its workflow shows without a step. Its meta line ends with the runner's name, and
  " last seen 1 h ago" in `--warn-text` once that runner is quiet for 10 minutes. The last act sent
  to it keeps its own line under the sentence. Its key links to its page there. See
  [Another runner's task](#another-runners-task) for its actions.

### Another runner's task

A remote task row opens its task's page, `/tasks/<runner>:<key>`, as a task here does, and that page
holds the actions below, under its open asks.

Its title is its request's TL;DR, else its source's title or first line of text, as a task here.

- **Actions** follow the hold, since the state stays on its runner: Cancel and Release for a `kept`
  task, with Resume too while it is `blocked`, since its runner refuses to resume any other. Cancel
  only for a `waiting` one, which has no run to resume, release or say to. They
  reuse the task page's `.btn secondary` buttons, and Cancel arms on the first tap. A `kept` task
  adds the Say box. There is no Revive, since an ended task leaves the list, and no Hold.
- **Note**, under them, with the `corner-down-right` icon, only when there is something to say:
  the newest act sent, below. While laptop is away and that act is still on its way, it says
  "laptop has been away for 2 h. It applies this when it is back." A refused or applied act says what
  became of it, away or not. The state line already says "on laptop", so a page with no act sent
  has no note.
- **Away**: once laptop was last seen more than 3 minutes ago, or never, nothing on the page looks
  live. The
  state line, the current rung and the terminal's meta read "was running, 2 h ago" in `--text-3`,
  with the muted `elsewhere` tile instead of the state's dot, and every clock stops at what laptop
  last sent. One line under the state line says when: "As laptop sent it, 2 h ago."
- **Detail and screen**: with `[log] task_details`, the page shows laptop's prompts, scores and
  costs as a task here does. A detail read over 2 minutes before the post says its own age in one
  `.note`. With `[log] task_screens`, the terminal pane shows laptop's screen, read-only, with no
  Type and its age at the head's end. A runner that shares neither, its key unset or its release
  older, says so in one `.note` line each, naming the key that turns it on. A screen laptop refuses
  says laptop's reason, such as "a secret on this screen stays visible after redaction"; an ended
  run and `[serve] terminal = "off"` say so. A prompt laptop withheld reads "A prompt kept on its
  runner: it may hold a secret".
- **Give**: once the task's machine was last seen more than 10 minutes ago, or never, the dock
  offers Give to each machine that answers, this one first unless it is view-only. A first tap arms
  it, "Tap again to give to laptop", and a second sends `POST /api/tasks/{runner}:{key}/give` with
  no force. Under the buttons the CLI's warning reads "desktop may still run ENG-264. A give starts
  it over from its request, and it runs on both until desktop reads the claim."
- **Sent**: the newest submission takes a line of its own under the row's title, and ends the
  page's note. "On its way to laptop: cancel" in `--action-text` until laptop applies it; "laptop
  refused resume: task 2 is running, not blocked" in `--warn-text`; "laptop applied release" in
  `--text-3`. A say reads `say “text”`.
- **Not sent**: a 409 says "Not sent: task laptop:ENG-262 is at generation 3, not 2. The list reads
  it again: check the task, then send again."; a 503 says "Could not send: why. Nothing was sent: try again.";
  both under the actions, as the task page's notes. The Say draft stays. A sent action leaves no note:
  it shows as the Sent line once the page reads it again. A Cancel armed at one generation disarms
  when the page shows another.

It adds no token: it reuses `.task-acts`, `.acts-note`, `.writeform`, `.term`, `--action-text`,
`--warn-text` and `--text-3`, through one `.was` class. The board is in `~/shared/priory-remote-task-actions/board/` on the author's machine.

### Work

Every active task once, at `/work`: on the floor by machine and stage, or By turn under whose turn
it is. It replaces the Tasks, Runs, Queue and Terminal pages. A view file's `tasks`, `runs`,
`queue` and `terminal` panels draw Work, once in each node.

- **Head**: "Work", then "12 active, 1 quiet too long" in `--text-3`, and "4 tasks ended in the last
  day" as a link to History's Ended. Then a segmented control, Floor (`panels-top-left`) and By
  turn (`tasks`), each segment as wide as its name and icon need, a Runbooks link, the search box
  and the facet chips State, Lane, Workflow and Runner. The search and the chips share a row:
  beside the title at 1440 px, under it at 1280 px. On a phone the head is one row under the top
  bar: the control, which fills what is left, Runbooks, and one filter button, `list-filter`
  labelled "Filter tasks", that opens the search and the chips under the head and counts what
  filters the list. It never shows a second search icon beside the top bar's. The counts leave the phone. The view lives in the
  address as `?view=turn`; the floor has none. The facets and `?q=` live there too, and a letter
  typed replaces the address, so Back leaves Work. `?group=` opens By turn at a group: `agents`,
  `room`, `world` or `you`. The older `?view=machine` opens the floor, and `?view=lane` By turn.
- **Floor**: a sticky row of the four stage names, Plan, Build, Review and Land, each with its icon
  (`file-text`, `play`, `eye`, `workflow`), then a band per machine: this one first, then by name,
  then "No runner accepts it yet". The stage comes from the task's `stage`, never worked out here.
- **Band**: its head names the machine in mono 16 px at 600, beside `server`, then a dot in
  `--tile-ok` and "3 running", or a dot in `--tile-muted` and "away since 14:02" in `--warn-text`
  once the machine was last seen more than 10 minutes ago, or "away, never seen alive". It never
  says lost. "1 stopped" in `--danger-text` follows when a card is stopped: it scrolls to the
  band's first stopped card and gives it the focus. At the head's end two folds, "Queued and waiting
  2" and "Answered 1", in `--action-text`. Queued and waiting holds the band's queued, ready,
  asleep and held-on-the-world tasks as [task rows](#task-row-and-run-row), queued ones in their
  place order, each with its stage, then "Reorder in By turn". Answered holds the tasks that ended
  in the last day, then "Open History". A fold draws its rows only while open. A band with no card
  says "Nothing runs here, and nothing waits on you." Under the columns, "No stage" holds the cards
  of tasks with no stage, with why: "laptop runs a release that sends no stage", or the factory as
  this machine loaded it has none for their step.
- **Columns**: four equal columns, 10 px apart, each an `h3` with its count, which a screen reader
  hears and a laptop hides under the sticky row. A column holds the band's tasks that run or wait
  on the person: stopped first, then the person's turns, then held tasks, then the agents' work, each
  oldest first, so a new card joins the end.
- **Card**: one link, so one stop, with nothing focusable inside. 126 px tall while the floor is
  wider than 1,080 px, and 150 px from 741 to 1,080 px, so every card of a row has one height and
  rows line up across the columns. Below 741 px of floor, the columns wrap two to a row, and one
  below 521 px, each with its name, and each card takes its natural height and shows its whole title. Radius 9 px, `--surface` with
  a 1 px `--line` ring; a stopped card `--danger-soft` with a `--tile-danger` ring; a card that
  waits on the person `--you-soft` with `--you-line` at 42% in its ring; hover and the picked card a
  2 px `--action-text` ring. Its first line: the agent's [pixel face](#faces) and name at 600, the
  key in mono, then at its end "Stopped" in `--danger-text`, "Your turn" or "Held" in `--you`, and
  the age of its turn. Then the title, 15 px at 600, two lines. Then one sentence, two lines.
- **The sentence**: the agent's own words, `--text-2`, for its last message or progress, its stop
  summary or its question. A screen reader hears "builder says:" before them. Priory's words,
  `--text-3`, for the agent's last tool call ("Running `cargo test`"), a hold, a lapsed lease, "No
  word for 12 min" once a busy run's newest source is 10 minutes old, the turn of a task that runs
  nothing ("autopilot answers it: Open the pull request for ENG-212?"), and "On `implement` for 3
  min" for a run with no source. A sentence 2 minutes old adds its age. Nothing is made up.
- **Phone**: one band at a time. A switch above it names each machine in mono, with its stopped
  count in `--danger-text`, as `?machine=laptop`. A tap on a card opens the task's page.
- **Reader**, on a wide screen only: a tap on a card or row picks it, as `?task=7`, replacing the
  address, and opens the reader beside the list, `clamp(395px, 37vw, 620px)` wide. It shows the
  task's head and turn, Open the task, Say and the task's acts, or another runner's acts. Enter on a
  card opens it and gives its first act the focus; Esc or the close button shuts it and gives the
  card back the focus. The terminal is on the task's page. With no pick, no reader.
- **By turn**: four groups, in this order: With agents, Waiting for room, Waiting on the world, and
  Waits on you. On a wide screen each group is a column with its own scroll, and the world's and
  the person's groups share the third column, one under the other. On a phone they stack. Its rows
  are task rows of [Task row](#task-row-and-run-row), and each row's sentence is the server's
  `turn`. A row says only what its place on the page does not. Its meta line holds the key, the
  step and, when the tasks run on more than one machine, the runner. It shows no state word, band,
  lane or workflow: the reader, the task's page and the filters hold them. The batch tag shows only
  where it fits at the line's end. The sentence keeps to two lines and leaves out its group's
  words: under Waiting for room it reads "Behind ENG-239". A screen reader still hears "Waits for
  room: behind ENG-239".
- **With agents** puts the quietest run first. A row adds its run's last terminal line in mono
  `--text-3`. A run quiet past twice its step's usual time, and never under 10 minutes, adds "No
  output for 40 min. This step usually takes 6 min." in `--warn-text`. It raises no Desk alarm of
  its own. The group's count reads "6, 1 quiet too long".
- **Waiting for room** is the queue, in start order: one band after another in the factory's band
  order, with "Band now" and its count over each, then "Outside the queue" for a ready task that
  holds no place. A row's meta line starts with its place in the band (`#2`). Each row keeps its
  **Move** menu: To the top and Up one when a task is ahead, Down one when one is behind, then To
  band X for each of the factory's other bands. A row also drags: a press held 150 ms then moved
  lifts it, as on the Abbots page, and Alt+Up and Alt+Down move it past its neighbour. Each move
  sends `POST /api/tasks/{id}/move` with the revision the page drew, as `priory move --expected`
  does. The row shows at its new place at once. A refused move puts it back and says why under it,
  with the `circle-x` icon in `--warn-text`. Move is an icon button under the row's age, named
  "Move ENG-239", 44 px square on a coarse pointer. Its [menu](#popup-menus) opens under it, at its
  right edge, and closes once a move is picked; Move stays busy until the reply. The group's head reads "Waiting for room 4" on
  one line, and the key bar says the rows drag. Up next,
  the strip of the next 3 runs as on the Desk, and the Lane caps strip end the group. With no task
  waiting it says "Nothing waits. A new task starts as soon as a runner has room."
- **Waiting on the world** and **Waits on you** list the rest. A held task's sentence is its hold's
  turn, which names its reason and its conditions: "Waits on the world: held: needs the paged
  endpoint, waits for task ENG-231 to end". Waits on you shows its first 3 rows, then "7 more wait
  on you", which opens the rest in place, and Open the Desk.
- **Waiting on the world by kind**: the group folds its rows by what each task waits for, in this
  order: For a date, For a pull request, For a deploy, For CI, For another task or issue, and For
  something else. A kind with no task draws nothing. The kind comes from the task's `conditions`
  and `waits`: the one its turn is on, else its first unmet condition, else its first open wait.
  It never comes from the sentence, so a task shows once. Another runner's asleep task carries no
  waits, so it lands under For something else. Each kind's head is a `summary`, 44 px tall, with
  a `chevron-down` in `--text-3`, its title in 600 `--type-caption` `--text-2`, its count, and,
  while shut, a hint at its right end in `--text-3`: "Today 21:00 to Mon 8 Mar 09:00",
  "acme/shop#212 and acme/api#88", "production". For a pull request starts open, every other kind
  shut. A search or a filter opens every kind, and the picked row's kind stays open. A shut kind
  draws no row. Under For a date the rows run soonest first, and each meta line starts with its
  date, "Tomorrow 10:00", as a queued row starts with `#2`. Under For a pull request, a strip on
  `--bg` names each pull request in 500 mono `--type-mono`, linked to GitHub, with "3 wait on it"
  at its end, over the tasks that wait on it. The pull request most tasks wait on comes first.
  Each row keeps the server's sentence. The design is the Claude Design canvas "Work By turn:
  Waiting on the world by kind", with the folds of its second variant.
- **Keys**: `j` and `k` move the pick across cards or rows, `Enter` opens the picked task, Alt+Up
  and Alt+Down reorder a queued row By turn ("reorder, or drag" in the key bar), `s` focuses Say,
  `m` switches between the floor and By turn, and `/` searches. A key bar under the board shows
  them, hidden on a coarse pointer.
- **Refresh**: a read that lands while a pointer rests on a card or a card has the focus moves no
  card. Each card keeps its place in its column, a card that ended leaves an empty slot above the
  held card, and new cards join the column's end. Whatever still moves the held card, such as a
  band above it that grew, the floor scrolls back by the same amount.
- Empty: the floor of an idle factory draws this machine's band, empty. By turn reads "No active
  task. Add one with +, or run priory add." A search or a filter with no match reads "No active
  task matches “q”." Rows and bands outside the screen skip layout (`content-visibility: auto`), a
  filtered queued row stays mounted and hidden, and a shut fold draws no row, so 500 tasks scroll
  and filter with no long task.
- Actions live on the task page and the reader, not in the card or row. Two exceptions, since acting on
  them is why they are there: the Desk's stopped rows, and Work's queued rows By turn, which carry Move.
- Old addresses move to Work and keep their query: `/tasks` and `/queue` to Work, their `running`
  view to `?group=agents`, `blocked` to `you` and `held` to `world`, their Changed and Ended views
  to History. `/runs` and `/terminal` move to `?group=agents`, and the Desk's old `?view=` to the
  matching group. `/runs/<id>` opens its task's page at the run, `/tasks/<task>#run-<id>`, once
  the runs listing holds it, and reads the older runs when it has to. A run the listing no longer
  holds reads "No run 7: Priory no longer lists it." with a link to Work.

### Faces

Each agent has a pixel face, 20 px on a card: one of 4 bodies and 3 eyes, in one of 12 colours,
from the FNV-1a hash of its folder name (`faces.js`). Every runner of a factory draws the same face
with nothing sent. A name whose face an earlier name in sort order took takes the next free face,
so a factory's first 12 agents never share one. The body takes the colour for the mode, the eyes
the card's `--surface`. Each colour stands 3:1 on a card, a card that waits on the person and a
stopped card, in every theme and mode, which `node contrast.js` checks. The name sits beside every
face, and the faces differ in shape as well as colour. An abbot keeps its avatar or letter.

### Task detail

The task page reads top to bottom: a [title bar](#title-bar) with the way back and the task's key,
the head, the agent's own words or its open ask under its face and name with Steer, the workflow
as a [ladder](#ladder), and What happened, the thread, oldest first. The terminal and About sit
beside them on a wide screen, and after the ladder on a phone. The dock under the page answers the
open ask. It has no tabs, and its whole content sits in 1274 px at most, centered, on the
`--surface` ground the Desk's reader has; the title bar takes it too. The task keeps one address, `/tasks/<id>`,
and each entry has an id, so `/tasks/<task>#run-<id>`, `#ask-<id>`, `#result-<run>` and
`#event-<seq>` open the page at that entry, with its fold open. `#steps`, `#links`, `#inbox` and
`#trace`, from older links, open the first result, result with links, event or run. The page goes
there once the task and its asks are read, and keeps it there while late parts draw, until the
person scrolls, touches or types. With no entry named, it opens at its top.

- The back link names the list the person came from and returns to it, view included: Desk,
  Work or History. A task page opened first goes back to Work. The batch page does the same. On a
  wide screen it sits in the title bar, beside the task's key in mono; a phone keeps its own top bar.
  Both bars end with **More**, a ghost icon button with `more`, the Desk's menu. It holds Cancel
  task, and Release on another runner's kept task. Cancel's first press arms it in place, "Confirm:
  Cancel task" in `--danger-text` with its 5 s countdown, and the menu stays open for the second
  press. A done or failed task has no More.
- **Head**: the title, the state line, the reason, the pull request and its conflicts. It scrolls
  with the page.
- State line: the task's state tile and word, what its turn adds, the task key in mono, "on
  laptop" for another runner's task, and the lane. It says the state once. A running agent's turn
  adds nothing, since the byline names the step and the ladder the run, and neither does a turn on
  the ask the page shows. Any other turn adds its reason, "until 10:00", past a leading "done" or
  "dropped" that the state word says.
- Title in `--type-task`, `--type-question` on a phone, then the issue's title in `--type-small` and `--text-2` when the task came
  from an issue and the title does not already say it.
- The task's reason follows the state line in `--text-2` when the turn does not already say it. A
  live run's entry gives its minutes and no age beside them.
- **Pull request**, pinned: one bordered link to it on GitHub, with `--radius-card`: the
  `workflow` icon, `acme/shop#212` in mono and 600, its state and its checks' sum, "open, 1 check
  failing, 1 passed", and `external-link`. A failed sum turns the edge `--danger-text`.
- **Rebase and resolve conflicts**: a `.btn secondary` that puts "Update #212 to the latest main
  and resolve the conflicts. Rebase, or merge main if this repository forbids force-pushes. Then run
  the checks again." in Say, on a line of its own after any draft, and moves the focus there. It
  sends nothing, and a second tap adds nothing. On this machine's blocked task it sends the line
  and resumes the task in one act instead, and leaves the draft as it is: a say alone would wait
  there. A second tap before the run takes the line queues nothing. An open pull request that conflicts with its base
  draws "Conflicts with main" in `--warn-text` with `triangle-alert` under the pin, and the button
  beside it. Once the daemon woke the agent for that conflict, the line adds "The agent was woken
  to resolve it." and the button moves to the dock. Without a conflict it is one of the dock's
  quiet acts. With several open pull requests each has its own, named "Rebase #213 and resolve
  conflicts". It shows only where Say does: a done task keeps Say while a pull request is open,
  since a say reopens it on the pull request its text names.
- **The agent**: its pixel [face](#faces) and name, "Agent · fix", then its own latest words in
  `--type-body`, or Priory's sentence about the step when it posted none, as the floor's card says
  it. A done task has no words. While an ask waits on the person, the ask the dock answers stands
  in for those words, drawn as the [Desk's reader](#desk) draws it: the ask's title as an h2, then
  "I recommend **Behind a flag**." and why, the ask's text with its pictures, the trade-off, what
  waits and the plan to approve. The thread then leaves that ask out. Then **Steer**: Say,
  labelled "Steer builder · read on its next turn", and under it the task's other acts as a quiet
  row of text buttons in `--text-2`: Revive on a failed task, Give on another runner's silent
  task, and the quiet Rebase. Resume on a stopped task is an outlined button, as Work's reader
  and the Desk's dock at 1440 px draw it. A stopped task's state line says "Stopped" and how long
  ago it stopped, as its card on Work's floor does, and its turn reads "Stopped: why".
- **Workflow**: an h2, the [ladder's](#ladder) segments and words, "build: 4 of 6 steps done, step
  5 is running", and a rung per step of the task's workflow, in the factory's order. Each rung that
  ran gives its latest run's model, tokens and time, with "2 runs" first when it ran more than once.
  A step the task came back from reads "Runs again", and the current rung notes "Back from review".
  Another runner's task draws only the step it is at, and says "laptop keeps each run's model,
  tokens and time."
- **About this task**: Machine, Lane and band, Workflow and step, Started or Changed as an age,
  "2 h ago", "Spent $4.21 so far" from the task's `spent_usd`, the batch, and the level it answers
  its own asks at.
- **Thread**: a list of entries on one rail, a 1 px `--line` from each entry's 16 px mark to the
  next. An entry is its mark, a `--text-3` caption line of who or what and its time, then what it
  says. It opens with the issue and the brief, then each run, result, answered ask and event, in
  time order, then the progress and the pull request, the terminal, the prompts not typed yet, and
  the open asks last.
- A code step that stored a JSON result is an entry at its time: its state tile, "probe, found"
  and "Code step" after a `terminal` icon in `--text-3`, with no box. The object's `summary` string
  follows as plain text, never Markdown, since a program wrote it. The whole object sits in a closed
  fold drawn as a `:::details` row, "JSON result" with "4 lines, 4 words", which opens to the
  object as indented JSON in mono on `--raised`, at most 24 lines tall, scrolling inside its box.
  A step that stored no object has no entry: a stopped task's card shows its error.
- An answered entry's question links its ask's page. An answer a person gave takes the "Yours"
  mark, "Answered by a person"; auto's, autopilot's, a lead agent's and a session's take the double
  chevron. An answer with no recorded author reads "Answered". A withdrawn ask is an entry too:
  "Ask withdrawn", its question and why, so its notification lands on it.
- Another open ask's entry says what its page says before the options: "asked 3 h" and its "with
  <lead>" tag, its risk history line, the lead's note, the trade-off, what waits and "Next." with
  what the agent does after the answer.
- **Folds**: a finished stretch folds into one entry, "Show 2 runs, 9 events, 1 answer", a ghost
  button with `chevron-down` that opens it in place and moves the focus to the first entry it
  revealed. A stretch ends at each result, and one of 2 rows or fewer stays open. The last stretch
  stays open, but more than 5 events in a row there show their newest 3 after a fold of the rest.
  A fold that holds the entry an address names opens. Only entries the page never drew fold: an
  entry it drew stays out of every fold while the page is up, so a new event or a result never
  folds or unfolds what the person reads, and a fold keeps its place as it grows.
- The page opens where the person left it, else at the entry its address names, else, with more
  than one open ask, at the entry of the ask the dock answers, else at its end, where the open turn
  is. The thread's scroll padding is the sticky head's height, so any scroll to an entry clears it. New entries join at the end and a fold opens in place, so nothing moves
  what the person reads.
- **Dock**: under the page, on `--bar` with a top hairline, only while an ask is open. It answers
  the open ask the address names, else one whose answer is held, else the oldest not snoozed. For an
  ask with options, the [next thing](#desk) card's dock: every option, a plan approval's locked
  until its plan is read, in one row or a column by the same rule, then "Answer with a note…". For an ask with no options, a primary
  "Answer: " and its heading, to the ask page. With more than one
  open ask, a line in `--type-small` and `--text-2` first names the ask it answers, "Answering
  **Which cluster?**", and leads to the next, "1 more waits: show the next", which puts that ask in
  the address. The line names the ask too once its options took another ask's place, and new
  options in the dock, or a new revision of the same ask's, ignore taps for 0.5 s, so a late tap
  meant for the options before answers nothing. An abbot's dock shares the rule for an ask of up to
  4 options with no command and no plan to read. The say field, in Steer, grows with its text up to
  40dvh, then scrolls inside, and shrinks again after the send.
- **One tap** answers an ask when its answer can be undone: the option sends with a 5 s hold on the
  server ([whose-turn.md](docs/design/whose-turn.md#undo)). A `.sent` strip replaces the options:
  on `--emph` in `--on-emph`, "Answered stop. Sends in 4 s." and an Undo button whose ring counts
  the 5 s down. With more than one open ask it names its ask: "Answered stop to “Which cluster?”."
  Every tab and a reload show the same strip, from the ask's `pending`, counted from the time the
  server says is left. Past its deadline it reads "Sending…" and keeps Undo until the server says
  the answer applied; the ask that the dock answers changes only then. The focus moves to Undo in
  the tab that answered, and back to the option after an Undo, only while it is still on the tapped
  option, the strip or nowhere: a person who went on to type keeps it. A hold that ends with the
  focus on Undo leaves it on the dock, on no option. A page change forgets both moves. A live region that stays mounted
  says "Answered stop. Undo before it sends." An Undo too late says "Too late to undo: stop was
  sent." A second answer while one holds says "An answer is on its way: stop." and shows the strip.
  The Desk's card and the ask page show the same strip in place of their options, and the phone's
  answer bar goes until an Undo. An Undo's note shows on the answered entry once the ask leaves the
  dock.
- **Written words** take the same hold from Send or `Ctrl` `Enter`, where a tapped option of the
  ask would. The strip names them, cut after 120 characters with "…"; the live region says them
  whole. The Desk's reader moves on after them as after a tap, and the ask page keeps its ask.
  An Undo, from the strip or with `Z`, puts the words back in the ask's box. So does a send that
  fails and a hold the server refuses at its deadline, under the refusal's note, such as "The
  question changed. Read revision 3 and answer again.". The box opens with the focus in it and the
  caret after the words, and the Desk's reader goes back to the ask first. Words typed in the box
  since stay, after the words that came back. Words the server will not hold are sent again at
  once, with no hold, as they were before. These keep the
  second tap, with "Tap twice" under each
  option: an irreversible ask, an option that runs the ask's command, a review ask and another
  runner's ask. When the daemon will not hold an answer, the notice says "This answer cannot be
  undone. Tap it again to send it." and the option arms.
- A page that holds only its error or its loading skeleton fills the screen, so the tab bar stays at
  the bottom.
- **Panes**: on a wide screen the page and its dock fill the left half, and the terminal and About
  fill the right half, at least 320 px, each scrolling on its own. On a phone and a tablet the
  terminal and About follow the ladder, before What happened.
- A **carried approval** is an entry with Priory's own mark, the double chevron: Priory passed the
  step, and the person answered earlier. It reads "Priory passed approve-plan" and its time, then
  one line that links the earlier ask: "Plan approved in ask 893 on 26 Dec, unchanged". When the
  plan changed before the next step started, the line says so in the ask's own sentence, and the
  step's ask follows as an open ask.
- An **answered ask** is an entry with a [Mark](#mark) for who answered: auto for auto, autopilot
  or a lead agent, you for a person or a session. It reads "Answered by a person" and its time,
  the ask's title, then the answer in 600 on `--you-soft`, or in a dashed `--control-line` outline
  for an auto answer, and "Recommended 50." only when another option won. A session reads "by session `7f3c2a`" in mono.
  When the agent stated a confidence, a `--text-3` caption shows it as three bars, filled in
  `--text` up to its level (high 3, medium 2, low 1), then "medium: " and the rationale. An auto
  answer's row opens wider: its title in 600, "**high** confidence, the agent's own. The task
  answers at high and above.", then a `--raised` box of Why, Trade-off and The ask, then a caption
  "The first answer stands. To change course, tell the agent." with underlined links to Say and to
  the ask. There is no overturn control: the daemon refuses a second answer, and `priory overturn`
  is CLI only. An autopilot answer's row opens the same way, without the task's level, and its box
  adds Autopilot: why it could answer.
  Its caption reads "Until the agent gets it, priory answer replaces it. After that, tell the
  agent.", or for a plan "To change course, cancel the task, then revive it at the plan's step."
- **Actions**, under Steer: Resume and Cancel task for a blocked task, Revive for a failed or
  dropped one, Cancel task for any other active task. Cancel task and Revive arm on the first tap, as a
  command option does: the button turns `--emph`, reads "Tap again to cancel" over its verb, and a
  ring counts 4 s down. The second tap sends. After it, a `--text-2` note says the verb and the
  daemon's sentence: "Cancelled: task 3 dropped."
- **Say**: for an active task, a text box "Say to the agent" and a primary Say button. The draft
  stays on this device until the daemon takes it. The prompts not typed yet are entries near the
  thread's end, oldest first: a person's say in their own words, any other prompt by its first
  line. A queued prompt has the `queued` tile and "queued: typed once the agent is idle"; a held
  one has the `asleep` tile and "held for the next run".
- **Progress**, when the task's agent or a person published one: the goal, the acceptance
  criteria as rows of id in mono, description and a Required or Optional tag, then the latest
  change and the next action. Each part hides when unset. The **plan** entry follows the result of
  the run that planned it, or the brief when no such result is in the thread.
- **Feedback**, in the pull request section: each review feedback item the agent sorted, as a
  history row with its link and its class in plain words: "trivial", "nothing to do" or "your call".
  On wide screens each check's result and each item's class sit beside its name, in one column,
  not at the row's right edge.
- **Issue**, when the task came from an issue: a Linear task's state opens it, "In **In Review**
  since 2 h ago", and the section's meta names the state. A state alone, with no description, still
  shows the entry.
- **Brief**: a request over 1,200 characters shows its start, then the whole request behind a
  `details` "Show the whole brief".
- **Brief**: a request over 1,200 characters shows its start, then the whole request behind a
  `details` "Show the whole brief".
- A **result** entry shows the outcome's state tile, the step and its outcome, the summary's first
  paragraph as Markdown, and the links the step gave as link cards.
- **No live terminal**: an ended task whose last run ended shows a Terminal entry with one note:
  "No live terminal: the task is done and its last run, run 640, ended 2 days ago."
- **Another runner's task** has the same page at `/tasks/<runner>:<key>`, read from the story its
  runner posts on the log. The context line adds "on laptop", and the head says "As laptop last
  posted it, 40 s ago.". Its open asks come from that post and from the asks that runner posted
  for its key, named `<runner>:<ask>`. The remote task actions above replace the actions. Its
  Terminal entry holds one note: "This terminal runs on laptop, and its screen does not cross the
  log. Open it in laptop's web view, or run `priory attach TASK --read-only` there." It draws no pane, and no part that has nothing.
- An **open ask** entry is What the agent asks: the ask's heading in 500, then its Why as on the
  ask page, its links under "Open these before you answer", and "Open ask 3: its history, a note,
  snooze or dismiss", a link to the ask page.
- An **event** entry shows a tile for its prompt (`done` delivered, `queued` still queued, `running`
  being typed, `prompt` unconfirmed, `dropped` withdrawn, `asleep` kept for the next run, `ready`
  otherwise), the type
  in plain words in bold, as in Unrouted events, and the subject, then what it did under them in `--text-2`, worded as `priory task ID`
  prints it: "kept, still queued" or "woke, delivered as prompt, fired wait 3".
- A **run** row shows its step in bold, its id in mono, its agent and model, its minutes, outcome and tokens. Under it, one row per scorer
  with the run's latest score: its verdict tile, the scorer in mono, the verdict word in its role's
  text color, and the reason under them in `--text-2`. A run with no score shows no row.
  After them, one plain text row per context record, with no tile and its time in mono: "Context
  at 86%: told the agent to finish its step", "Compacted from 871k to 62k tokens", or, in
  `--warn-text`, "Compaction of 905k tokens timed out after 5 min: held prompts sent anyway".
- A **run** entry shows its step, its id, its agent and model, its minutes, outcome and tokens. Under it, one row per scorer
  with the run's latest score: its verdict tile, the scorer in mono, the verdict word in its role's
  text color, and the reason under them in `--text-2`. A run with no score shows no row.
  After them, one plain text row per context record, with no tile and its time in mono: "Context
  at 86%: told the agent to finish its step", "Compacted from 871k to 62k tokens", or, in
  `--warn-text`, "Compaction of 905k tokens timed out after 5 min: held prompts sent anyway".
- The full workflow diagram (steps as nodes, outcome edges) keeps the same encodings, top to
  bottom on compact and left to right on wide, with pinch, drag and a "Fit" button.

### Batch page and lane graph

The batch page, `/batches/<id>`, opens from the desk's batch row and from the task page of each of
its tasks. On a phone it sits under the Tasks tab with a back link to the list the person came
from, as the task page's; on wide
screens it fills the list, as the task page does.

- Context line: the batch tile, the planning task's key in mono, which opens the task, the batch's
  state, lane, "went 5 h ago by sam" and "plan rev 2".
- Title in `--type-question`, then the **stage bar**: one 8 px bar with `--radius-sm`, a part
  per stage with entries, as wide as its count: merged `--tile-ok`, started `--tile-live`, blocked
  `--tile-warn`, failed `--tile-danger`, waiting, queued and dropped `--tile-muted`, and planned a
  1.5 px `--tile-hold` outline. Under it, the words: each stage's count in bold and its word, in the
  order merged, started, waiting, queued, blocked, planned, failed, dropped, then "2 closed at the
  go". The bar is hidden from screen readers; the words say it.
- Then "8 entries in start order", the key line, the lane graph, then Closes and Splits as in the go
  ask.

The **lane graph** draws a plan, in the batch page and in a go ask.

- One row per entry in start order, with a hairline between rows. Line 1: the issue in mono, a
  `split` tag for a part, then the task as a link and its state word in its role's text color, or,
  before the go, the entry's files in `--text-3`. Line 2: the title. Line 3, in `--text-2`: when it
  starts in words ("starts at the go", "stacks on #1 ENG-40", "starts once #4 ENG-41.1 merges"),
  then the task's reason, or its step and age.
- The node sits in the row's lane: the state tile at 22 px after the go, a numbered 22 px circle on
  `--surface` with a `--control-line` ring before it. Lanes are 18 px apart.
- After the start words, line 3 names the task's latest pull request, such as "#231 merged", when it has one.
- An edge runs down its predecessor's lane and turns into the entry's lane just above the entry. A
  single 2 px `--text-3` line is `merged`; a double line, two `--text-2` rails 2 px apart, is
  `waiting`. Each line has a halo in the panel's background. A key line above the graph names both.
- An entry takes the lane of the first predecessor it is the last to wait on, else the lowest lane
  whose entry has no successor left below. A phone shows at most three lanes; entries past them share
  the third, and their words still say when each starts.

| State | What shows |
| ----- | ---------- |
| loading | "Loading batch 4…" |
| error | "Could not load batch 4: ..." and `priory batch show 4` |

### Title bar

Every page but the Desk opens with one title bar, sticky, on `--bg` with a bottom hairline, or on
`--surface` over a page on `--surface`, such as History. Its
row holds an optional back link, `chevron-left` and the list's name in `--action-text`, then the
page's h1 in `--type-page`, then the page's facts and controls. Work, Runbooks, History and Settings
use it. A task page's bar holds the back link and the task's key in mono, with the title in the
page under it. On a phone the top bar names the page, so Work's bar holds only its views and its
filter button, `list-filter`, labelled "Filter tasks", the page's only filter beside the top bar's
search.

### Ladder

One ladder draws a task's workflow and a runbook's steps: an ordered list of rungs, its label
"Steps of build", and `aria-current="step"` on the current rung.

- A rung is a 26 px node, an arch with `13px 13px 4px 4px` corners, then the step's title in 570
  15 px, its state word, and its facts in mono at its right; on a phone the facts take a line of
  their own, each fact unbroken. A note and the step's own lines sit under its title.
- A done node is `--text` with `check`, and the line to the next rung is solid. Every other line is
  dotted. Running is `play`, your turn `hand` on `--action`, stopped `octagon-alert` in
  `--danger-text`, held `pause`, waiting `hourglass` in `--warn-text`, skipped `minus` and dropped
  `x`. A next step shows its number.
- Each state has a word, so colour never says it alone: Done, Running, Your turn, Stopped, Held,
  Waiting, Next, Skipped, Dropped, or the task's or step's own status, such as "Failed" or
  "Capacity failing".
- The segments, one 22 px bar per rung in its state's colour, and the words, "1 of 3 steps done,
  step 2 has stopped", sum the ladder up. The segments are hidden from screen readers.
- A refresh moves no rung: the rungs keep their order and size, and only words change.

### Panel chrome

- Header, 44 px, sticky: title in `--type-page`, count in `--text-3`, then up to two icon
  buttons (filter, menu). Any further action goes in the menu.
- Body scrolls on its own with `overscroll-behavior: contain`.
- When the event stream drops, a `--warn-text` strip under the header says "Reconnecting. Last
  update 2 min ago." The panel keeps its rows.

### Terminal pane

- Always the `--term-*` tokens, dark in every theme and mode, with `--radius-md`. Mono at 12 / 16
  on compact, 12.5 / 19 on wide.
- tmux sets the width, so lines never wrap. The pane scrolls sideways inside its own box, and its
  scrollbar takes the `--term-*` colours in every theme. A "Fit" toggle scales the text down to fit
  the width, never below 9 px.
- A new screen rewrites only the rows whose text or style changed, so a selection in the other rows
  stays while the agent writes.
- The cursor fills its cell with `--term-fg`, its character in `--term-bg`, without blinking. It
  shows only when the screen carries one, never while earlier rows sit above the screen and never
  on an ended run. Under forced colours it takes a `CanvasText` outline.
- Read-only by default. "Type" opens a one-line input at the bottom, with a "Say" button, that
  sends the line on Enter through the task's say verb: it reaches the agent once its run is idle,
  never as a slash command. The header's tag reads `read-only`, or `say` while the input is open.
  A said line clears and a `--term-green` line under the input says so; a refused line stays in
  the input and a `--term-yellow` line says why. Escape or "Type" again closes it. An ended run
  has no "Type".
- Header: the `terminal` icon, session name in mono, run id, "Type" with the `message-text` icon,
  "Copy screen", "Fit", and More (`more`), whose [menu](#popup-menus) opens under it, at its
  right edge, outside the pane's clip. The menu holds "Copy attach command", which copies
  `priory attach N --read-only`, since a page cannot open a tmux client, and the keyboard rows
  below. Under 480 px of pane width the buttons show their icon only, with their name as a label,
  and under 400 px the run id hides.
- Keys, only when the screen says `keyboard: true` (`[serve] terminal = "type"`). The menu's "Take
  the keyboard" opens a confirm sheet, a modal `dialog` over `--scrim` like Add's: "Take the
  keyboard of run N?", then the line "Your keys reach the agent and its shell directly. Priory's
  guard does not check them." in `--warn-text` with `shield`, then three facts with `clock`,
  `pause` and `pencil`: 15 minutes, the agent's prompts wait, the trace keeps each key and each
  text's length, never the text. "Take the keyboard" is the danger button; "Keep watching" closes.
- While the page holds the keyboard, the pane takes a 2 px `--term-yellow` ring and the tag reads
  `keys` in `--term-yellow`. A bar at the bottom says "Your keys until 14:32" with "Give back". Its
  input pastes text without Enter: Return in it sends the text only, and a note says "Sent 15
  characters. Press ⏎ to submit them." Under it a key row sends one key a tap: Esc and ⌃C first,
  edged in `--term-red`, then ⏎ Enter, Tab, ⇧Tab, the arrows, PgUp, PgDn, ⌃D, y, n and 1 to 9,
  scrolling sideways, each `--control` on a coarse pointer. Each send reads the screen at once.
- "Give back" opens a second sheet that shows the screen's last two rows and says that text typed
  and not submitted stays in the agent's input box: clear it with ⌃C or submit it with ⏎ first.
  "Give back" there is primary. When a grant ends on its own (its 15 minutes, another device took
  it, the run ended), the bar and ring go and a `.note` above the pane says why, with "Take it
  again". The grant's secret lives in the page's memory only; leaving the page or switching runs gives the keyboard back.
- SGR colours draw in the eight `--term-*` colours. Bright colours, the 256 palette and RGB take the
  nearest of the eight. A background is its colour at 30 % over `--term-bg`. Reverse video fills the
  cell with the text's colour, solid, in `--term-bg` text. Bold, faint, italic and underline show;
  any other escape shows as text. An ended run's screen drops its
  colours with the rest of its text to `--term-dim`.
- A `[redacted]` in the screen takes `--term-dim` with a dotted underline, whatever its colour.
- "Load earlier" sits above the screen, a quiet button with the `chevron-up` icon, while tmux holds
  rows above those shown. Each tap reads 500 more, up to 2,000. The earlier rows sit above a dashed
  rule where the screen starts. At 2,000 a `--term-dim` caption replaces the button: "The last 2,000
  lines are as far back as this pane reads."
- Notes about the screen sit above the pane in page tokens, as `.note` lines: `--warn-text` with
  the `shield` icon for "2 secrets hidden on this screen", `--warn-text` with `unplug` for
  "Reconnecting. Screen from 14:02, 40 s ago." when a poll fails, and `--text-2` with the run's
  ended state icon for "Run 1 ended as done. This is the last screen this page saw."
- When the run ends, the pane keeps its last screen, dims its text to `--term-dim` and shows the
  run's state tile.
- The page keeps no screen in local storage, and drops it on sign-out, on a `401` and when the pane
  switches runs.

### Reports and tables

- Numbers right-aligned in `tabular-nums`. The first column stays sticky when the table scrolls
  sideways on a phone.
- Headers in `--type-caption`, `--text-3`, sentence case.

### Reports

Reports is a place of its own, after Abbots, with the `reports` icon and `g r`. `/reports` is the
shelf beside the reader; `/reports/{task}` opens that report in the reader, and its page title reads
"Report". A view file's `reports` panel draws it.

- **Shelf**: a list panel, "Reports" at `--type-page`, `clamp(272px, 30vw, 368px)` wide beside the
  reader. Its title bar ends with a Segmented "By day" and "By series", as History's tabs; on a
  phone it sits above the filters. Under the title sit the filters, then the week strip, then every
  report by day, newest first, each day a group header, "Today, Thu 31 Dec" or "Wed 30 Dec", with
  its count.
- **Filters**: saved-view chips "All 12", "Unread 4" and "To pick 3", the reports of the picked day
  or of every day, those the person has not opened, and those with an open pick. A report opened
  while Unread is on keeps its row, without its dot, until the person leaves the list.
  `?show=unread` keeps Unread, `?show=pick` To pick and `?by=series` By series, so a
  reload and a second tab open the same list. A chip or the Segmented keeps the report the reader
  shows, even when the filter leaves its row out.
- **Week strip**: seven days that end today or a whole number of weeks before it, each its weekday
  in `--text-2` over its number, and its count under it when it has reports. Today's number is in
  `--action-text`; the picked day sits on `--emph`. A day opens `?day=YYYY-MM-DD`, which lists that
  day alone and ends with "Show every day". The arrows, or `[` and `]`, move the strip a week,
  `?week=` naming its last day; the later arrow is disabled on the current week. Under 1280 px and
  from 600 px the arrows sit above the days, so each day keeps its width.
- **Shelf row**: its writer in a 24 px column, then its title in weight 600 with its time aside in
  `--text-2`, a line in `--text-2`, and a caption line in `--text-3`. Title and line each stop at 2
  lines with an ellipsis.
  - Title and line: a report of a series has the series' name as its title, made from the series
    id: the trigger's name, or the workflow of a request by hand, with dashes as spaces and a
    capital first letter, so `trigger/nightly-backup` reads "Nightly backup". The headline is its
    line. A report with no series has its headline as its title and its `line` under it when that
    says more.
  - Writer: an abbot's face, its avatar or its pixel face, with its name in the caption. A report
    no abbot wrote has a `clock` tile, a 24 px `--control-line` outlined square, and
    "nightly-backup, with backup-check", the trigger and the workflow, or "By hand, with digest".
    A report whose writer is unknown has an empty slot and no words. Another runner's report adds
    "on laptop".
  - Unread: an 8 px `--action-text` dot before the title, with "Unread: " for a screen reader, on
    a report the person has not opened. A series row has it when any of its reports is unread.
    The dot is never the only sign: the Unread chip counts the same rows. A report counts as
    opened once it has shown in the reader for 2 s in a shown tab, and one the reader opened by
    itself also waits for a press, a key, a wheel turn or a touch inside it. Every open page drops
    the dot at the same moment, with no reload. There is no "Mark as unread".
  - Picks: "4 picks open" at the caption's end, in `--action-text` weight 600 with an inset
    `--action` outline, and nothing when none is open.
  - The report the reader shows carries `aria-current="page"` on `--action-soft` with an inset
    `--action` outline. `j` and `k` open the next and previous row. A row keeps the day, week,
    order and filter, so the shelf never moves while the person reads. A row off screen has
    `content-visibility: auto`, so a long shelf lays out only the rows on screen.
- **By series**: each series once, newest first, as a row: its writer, its name with "6 kept" aside,
  "Newest: Tue 29 Dec." and that report's headline, its writer's words and its newest report's
  picks. The row opens its newest report, and holds the current mark while any report of the series
  is open. Under it a strip of its last 7 reports, oldest first, each a `--control-line` outlined
  box with its weekday's two letters over its day's number, opens that report; the open one is
  solid `--emph`. On a touch screen each box is 44 px. Reports with no series follow under "One-off
  reports", as rows.
- **Edition**: `/reports` with no report, day, week, filter or order named shows the day's edition,
  in the browser's time zone. On a wide screen it fills the reader, and the shelf's first row, a
  `reports` tile with the edition's title, its time and "The day's reports as one page, picks
  first.", is current while it shows; `j` from it opens the next row. On a phone it is the first
  part of the shelf's scroll, under the Segmented and the chips, then an "Every report" band, the
  week strip and the earlier days, with today's rows left out.
  - Head: the day and time in `--type-small` `--text-2`, the title in the display role at
    `--type-page`, then one sentence in `--text-2`. The title is "This
    morning" until noon, "Today" until 18:00, then "This evening"; the shelf row says the same.
  - Sentence: "3 reports since midnight. 1 wants your picks. 1 from Monday is still open.", or
    "..., and you opened each of them." In the evening: "The day wrote 3 reports, and you opened 2 of
    them. The Morning briefing still holds 4 open picks. The next one is due at 07:00 tomorrow."
    "1 is late:" comes before the list of late runs. Each number counts cards the edition draws.
  - Groups: "Wants your pick", today's reports with an open pick, then each earlier report with open
    picks that is the newest of its series or a one-off, with "still open from Mon 28 Dec", then
    "To read", today's other reports, titled "Also today" once each is opened. Each group's title
    is in `--type-option` weight 650 with its count in `--text-3`.
  - Card: as a report card in an abbot's Talk: the writer's face at 20 px, the series' name in
    weight 600 and "Lark, 07:02" in `--text-2`, the unread dot at the end, the headline at 18 px
    weight 650, the line, then "4 picks open" and Open report, its one way in. A card seen is not a
    report read. A card draws no chart until the list carries its numbers.
  - Empty day: "Nothing written yet today", "No report since midnight. Three are due today:", then a
    list of each schedule due today, its face and name over "Due at 06:30, in 18 min." or "Due at
    04:00, late by 2 h 12 min." and its cause, or "Due at 04:00, not run: dropped by its pre script, quiet day." for a run the factory chose not to start, "No run of it is recorded here, so the cause is not
    known." when none is recorded. Then the last day's reports, "Yesterday, Mon 28 Dec", picks first.
    "What is due is not known here." when the due read failed.
  - No report ever: "No report yet" and "Reports are what abbots and scheduled jobs write: a morning
    briefing, a weekly review, a sweep's findings. The first one lands here."
- **Reader**: with a day, week, filter or order named and no report, it shows the shelf's newest, and keeps that report while the
  address stays, though a pick agreed or a newer report changes the list. `j` and `k` from a
  report whose row a filter left out open its neighbours, newest first. On a phone the shelf is a
  page of its own and a report pushes over it, with a back link, "Reports", to the same day, week,
  order and filter. Back puts the row of the report just left where it was, though the rows off
  screen have a guessed height.
- **Toolbar**: above the scroll region, the report's date, Next pick, which scrolls to the next pick to agree and focuses its first option, a `search` button, Compare, Ask NAME when an abbot wrote it, and the Comment button of [comment mode](#comment-mode-on-a-report).
- **Ask NAME**: a secondary button with the abbot's face at 20 px and "Ask Lark", and `a`. From 1121 px it opens `/abbots/ID?report=TASK`, the report beside its abbot's talk; narrower, `/abbots/ID?reading=TASK#talk`, the talk under its strip. It pushes the address, so Back returns to Reports. In a reader narrower than 560 px only the face shows, named by its words. A report that no abbot wrote has none.
  Search opens a field under the toolbar; its text
  keeps the rows whose key, text, meta, owner or comments hold it, with "3 found" beside it, and
  "Nothing in this report holds “x”." when none does.
- **Writer line**: a report that no abbot wrote opens its header with a `clock` tile and "A schedule
  wrote this: `nightly-backup`, with the workflow `backup-check`. No abbot, so no talk about it." and
  Open its task, in `--type-small` `--text-2`. Another trigger reads "The trigger `x` wrote this",
  and a request by hand "A request by hand wrote this". It offers no Ask: there is no talk to open.
- **Header**: the headline in the display role, as an `h1` of at most 28 characters a line, with
  the greeting over it in `--text-2` when the report has both, then one `--text-2` line with the date, a link to
  the task that wrote it and "Since 18:00. 2 picks to agree.", then a 6 px `--action` progress bar
  on `--raised` with "1 of 4 agreed". A report with no pick shows no bar.
- **Sections** in the report's own order, each a `.sect` with its title and its count. Section
  chips sit under the header and stick to the top. With 720 px of reader width they become a 200 px list on the
  left, sticky, with each section's count. The lit chip is the last section whose top has passed
  under the chip bar, or the last section once the list is scrolled to its end. On a phone the
  chip strip scrolls sideways to keep the lit chip in view.
- **Blocks**: a section with a `kind` draws its block, and the rows that stand in for it are left out.
  - **Numbers**: cards of at least 150 px in a grid between two `--line` rules: the label in
    `--text-2`, the value at 22 px weight 640 with its unit in `--text-2`, then "+6 from 35" or
    "same as before" in `--type-caption`. The change is `--ok-text` when `better` says it is good;
    when it is bad, the change and the value are `--danger-text`.
  - **Chart**: one series colour, so the last report differs by its dash and never by colour alone.
    When any point has a `previous` value, a legend in `--type-caption` `--text-2` names the two
    series, "This report" and "Last report". The plot is 150 px tall, 130 px below 600 px, with a
    scale at its left: three `--line` rules at 0, half and a round top, their values in 11.5 px
    `--text-3`. A column per point fills the plot's whole height. A bar is at most 24 px wide with
    a rounded top, in `--tile-muted`, the last point in `--tile-live`. The last report's value is
    a 1.5 px dashed `--text-2` tick across its bar. A `line` form draws a 2 px `--tile-live` line
    with a fill at 10% under it and the last report's values as a dashed line beneath it. Only the
    highest and the last point carry their value, in 600 12 px `--text`, over the bar or its tick,
    whichever stands higher, and a line dots those two points. Under the plot sit the labels, all of
    them up to 7 points and about six past that, then "Show as a table", which opens the chart's
    values and the last report's as a table, then the note and the unit in `--text-3`.
  - **Chart tip**: a point's label, value and last report's value, as "Wed: 9 min. Last report:
    10 min", on `--emph` over the plot. It shows on hover, on focus and on a tap, over the point,
    and Escape or a tap elsewhere hides it. A line also draws a 1 px `--text-3` rule at the point.
    Out of the mode the chart is one tab stop: the arrows, Home and End move the tip between points.
  - **Table**: `--type-small` cells with `--line` rules, the titles in `--text-3` caption weight
    500, each column aligned as its `align` says. It scrolls sideways inside its section.
  - **Prose**: each paragraph, the daemon's lines between blank lines, as [Markdown](#markdown) in
    `--text-2` within `--measure`.
- **Row**: its tile, its key in mono, its text, then a caption line with its meta, owner and time.
  The text draws as inline [Markdown](#markdown), so a link shows its label with its host after it, and
  the key takes the factory's autolinks. The meta stops at 2 lines within `--measure`, with its
  full text in its `title`. With 720 px of panel width, a pick's control sits right of the text
  and meta, its Picking line under it; narrower, it follows the meta.
- **Since the report before**: under the header's date line, a link in `--type-small`
  `--action-text`, "3 new and 2 gone since Mon 28 Dec", with a count of none left out, or "Same
  rows as Mon 28 Dec" when nothing is new or gone. A first report, a report with no compared row,
  and one whose report before is only on its runner show nothing. The link opens Compare.
  - A row of a new thing ends its first line with a "New" tag, `--action-text` on `--action-soft`,
    so the word, not the colour, says it. A search and the section chips keep the tags.
  - A section of at least 4 things where more than half are new tags none of its rows, and says
    "78 of 103 new", or "all new", in its head in `--text-3`: a mark on most rows tells nothing.
  - With 720 px of reader width, the sections' column adds, under a `--line` rule, "Since Mon 28
    Dec" with the new, gone and still-here counts and "Compare the two", then "This series", the
    last 6 reports of the series as the By series strip draws them, the open one solid `--emph`.
    In comment mode the column gives way to the drafts.
- **Compare**: `/reports/{task}?against={task}` replaces the report in the reader, so a reload,
  Back and a shared link keep it. It opens from the toolbar's Compare, a secondary button with the
  `compare` icon, from the head's words, and from Shift C; `c` stays comment mode. The button is
  solid `--emph` while Compare shows, and it or Shift C goes back to the report. With no other
  report of its series, the button is disabled, titled "The only report of its series here". In a
  reader narrower than 560 px only its icon shows.
  - Head: a `--action-soft` chip with the series' name and "two of the same series", then "Tue 29
    Dec against Mon 28 Dec" in the display role, then "Against" and the series' other days as the
    By series strip, the one compared against solid `--emph`, scrolling sideways on a phone.
  - Numbers: each `stats` section as a table, the label, the earlier day, the later day and the
    change, "+6", "-3" or "same", numbers right aligned in `tabular-nums`. A side without the
    number says "none" in `--text-3`. A unit joins its label, so four columns fit 390 px; a longer
    table scrolls inside its box with its label column sticky.
  - Rows: New, Gone and Still here, each a section with its count and its rows as the report draws
    them, each thing once, with its section's title in the caption. New rows carry "New", gone
    rows "Gone" in `--text-2` on `--raised`. Under them, in `--type-caption` `--text-3`: "Compared
    by each row's key, or its id when it has no key." and how many rows have neither, then Back to
    the report.
  - A report before too big for the log: "The report of Mon 28 Dec is 586 KB, more than the log
    carries, so its rows are only on runner laptop." A report no machine holds: "No machine here
    holds the report of task laptop:3 any more, or the report compared with it." with Back to the
    report.
- **Pick**: a segmented control on `--raised`. A `check` means chosen, so no option shows one
  before a choice. The recommended option has a dotted underline, and its label adds
  "recommended" for a screen reader; an open pick has no note. A tap turns the option solid `--emph`
  with a `check`, and the caption under the control says `Picking "Take"` with a ghost Undo for
  4 s. Nothing is sent before the 4 s end. Each row's pick has its own caption and Undo, so the
  other rows stay open to pick meanwhile. An agreed pick folds to one line:
  a `check` in `--ok-text`, "Picked Take." and what the workflow did with it. Until the workflow
  applies it, a ghost Change button ends the line: it reopens the control with the choice solid,
  "Pick another option to change it." and Keep Take, and a new option goes through the same Undo.
- **Section chips**: a section with a pick has a row of chips under its title, styled as saved
  views: All, Open and Picked with their counts, then "Recommends" in `--text-3` and one chip per
  recommended option, None last. A pressed chip is solid `--emph`. The row ends with a primary
  "Pick all recommended" button and its count, disabled at 0 or while the section's batch waits.
  While it waits, a `--raised` strip under the chips says `Picking the recommended option on 9 rows
  in Sentry` with a secondary "Undo all 9"; each row in it says "With the batch" under its control.
- **Threads** sit under their row or part, oldest first, a part's under its block, or under its
  paragraph for prose. A thread opens with the quote it was written on, behind a 3 px `--you-line`
  bar. On a part that reads differently now it adds "Written on an earlier version of this part."
  in `--warn-text`. A part's disclosure names it: "1 comment on Open PRs: 41 (was 35)". Threads
  whose part is gone sit in a note under the header: "1 thread is on a part this report no longer
  shows.", each with its quote and "This part is no longer in the report.". An open thread is a
  `--surface` card: each comment's author in `--text-2` weight 600 and its time in `--text-3`, on
  one caption line, then its text in `--type-small`, as [Markdown](#markdown) for an agent and as typed for a person; replies follow in the same card. Reply and
  Resolve are ghost buttons in the card. A resolved thread folds to one `--text-3` caption line, a
  `check` in `--ok-text`, "Resolved: " and its text, with Reopen. A
  row's threads fold behind a disclosure, `message-text` and "2 comments", which opens them with
  an open reply field keeps it open. Reply opens a field under the thread, with "Replying in thread
  3" above it, "Goes to Lark now, on its own." beside Cancel and Reply: a reply goes at once, in
  comment mode and out of it. A row takes a new comment only in comment mode.

| State | What shows |
| ----- | ---------- |
| empty shelf | "No report yet. A workflow writes one with the `report` tool or `priory report put`." |
| empty day | "No report is for this day." |
| nothing to pick | "No report wants a pick.", or "No report of this day wants a pick." with a day picked |
| no such report | "No report has this address. See every report.", the link going to `/reports` |
| loading | The page's loading state, then the report |
| offline | The stale strip. Picks and Reply are disabled, and each open pick says "Reconnect to pick." |
| picking | The chosen option solid, `Picking "Take"` with Undo under it for 4 s, then `Sending "Take"…` while it sends. Other rows stay pickable |
| refused pick | The report redraws, and the row says why in `--warn-text`, naming the option: "Take: Already picked Later." or "Take: The report changed to revision 5. Read it and pick again." |
| refused reply | The row says why in `--warn-text`, and the field keeps its text |

#### Comment mode on a report

A person comments on any part of a report in one mode, and sends the drafts together, so the agent
wakes once. It opens on every report, on Reports and on an abbot's page. The parts are the
headline, each row, each number, each chart point, each paragraph and each table row. Each goes
as the anchor `POST /api/reports/comments` takes.

- **Comment button**: the toolbar's last control, a secondary button with `message-text`,
  "Comment", the draft count in a `--you` pill, and `C`. While the mode is on it is solid `--emph`
  and reads "Commenting". `c` turns the mode on and off; Shift C opens Compare. The report read's `reader` says who
  reads the comments. With `nobody`, the button gives way to `lock` and "Comments closed" in
  `--text-3`, and a note above the sections says why: "Comments are closed. Task 7 is done, and no
  abbot wrote its report. The report stays readable." with Open its task. Reply goes too; Resolve
  and Reopen stay. A read with no `reader`, from an older server, closes this machine's report
  whose task is done, failed or dropped: "This report's task is done, so no agent reads new
  comments or replies."
- **Finished task, abbot reads**: with `abbot`, a note above the sections, before anyone types,
  with `message-text`: "This report's task is done. Comments and replies go to **Lark**, the abbot
  that wrote it." An abbot that reads them later adds a second line in `--text-2`: "Lark is paused
  by its breaker: it reads them once a person answers its ask.", "Lark is at its day cap: it reads
  them after 08:00." or "Lark is retired. Its message wakes still read them." In the mode the band
  reads "Comment mode. This task is done: your comments go to Lark, the abbot that wrote it, as one
  message." and that line stays above the sections with `clock`.
- **Band**: under the toolbar while the mode is on, on `--you-soft` with a `--you-line` rule:
  "Comment mode. Tap anything in the report to write a draft. Your drafts go to Lark together, and wake it once.",
  Lark being the report's abbot or "the agent", then "Picks wait until you leave." in `--text-2`,
  and a Done button.
- **Parts**: in the mode each part is a button under its words, named by its kind and its quote:
  "Comment on row:", "Comment on headline:", "Comment on number:", "Comment on chart point:",
  "Comment on paragraph:" or "Comment on table row:". It has a 1 px dashed `--you-line` outline
  at 30 %, solid on hover and 2 px `--action-text` on focus. Past 14 points a chart's points show
  their outline only on hover and focus, so a dense chart stays readable. `j` and `k` move
  between parts from the headline, and Enter writes on one. A part with a draft is tinted
  `--you-soft` and carries a numbered `--you` pin at its top right, in or out of the mode.
- **Chart points**: a chart is one tab stop. The arrows, Home and End move between its points.
  A point's button is its whole column, the plot's full height, so a finger finds it at 390 px.
  A tap opens the point's draft box, and the tip names the point above it while the box is open.
  Past 14 points a column is too narrow to aim at: a tap writes on the point under the finger, and
  the draft box holds "The points are narrow here. Move the draft to the one you mean." with
  Earlier and Later, which move the box and its words to the next point. A table row's button
  sits in its first cell, so the table keeps its rows and cells for a screen reader.
- **Draft box**: a tap opens it under the row, or under the part's block, on `--surface` with a `--you-line` edge: the part's
  quote behind a 3 px `--you-line` bar, the field, "Stays a draft until you send them all.",
  Cancel and Save draft with `Ctrl Enter`. Esc saves too. A saved draft is a `--you-soft` card:
  "Draft 1 on" and its quote, its words, Edit and Delete.
- **Picks in the mode**: an option is disabled, and a tap on it opens the row's draft; "Leave
  comment mode to pick." sits under the control. A pick already waiting out its Undo keeps it. Pick
  all recommended is disabled.
- **Drafts list**: with 900 px of panel width, a 280 px card beside the sections lists the drafts,
  numbered, each with its quote, words, Show and Delete, then the mode's keys; the section chips go
  back to their strip above. Narrower, the bar's Drafts opens the same list in a sheet.
- **Drafts bar**: at the panel's foot in the mode, on `--you-soft`: "3 drafts for Lark" over "Sent
  together, Lark wakes once.", Drafts, and a primary Send 3, also `Ctrl Enter` outside a field.
  With none it says "No draft yet".
- **Leave sheet**: Done, `c` or Esc with drafts opens it: "You have 3 drafts", who wakes, the
  drafts themselves when there are 3 or fewer, then Send 3 comments ("Starts Lark now. 5 s to
  undo."), Keep as drafts, Discard, which takes a second tap and turns danger, and Back to
  commenting. Send, Keep as drafts and Discard carry `send`, `message-text` and `trash-2`, and the
  bar's Send carries `send`.
- **Hold**: Send turns the bar `--emph`: a draining ring, "Sending 3 comments to Lark in 4 s." and
  Undo with `Z`, for 5 s; nothing leaves before. Undo brings the mode and every draft back. Leaving
  the report during the hold sends nothing, and keeps the drafts.
- **Live bar**: after a send, a `--raised` strip under the toolbar: "Lark is reading your 3
  comments." with a pulsing `--tile-live` dot, and "Lark is working on it" in each new thread. Once
  every thread has a reply: "Lark replied to your 3 comments, in their threads." with Next reply,
  which walks them.
- **Drafts on this device**: they stay in this browser per report until sent, and another tab
  sees them. Out of the mode a note says "2 drafts from your last visit are kept on this device.
  Nothing was sent." with Open comment mode.
- **A send in parts**: more than 20 drafts, or more than another runner's report takes, go in
  several sends the person sees as one. When a later one fails, the alert says "20 of 22 sent. The
  other 2 are kept as drafts." and why.
- **A send Priory never confirmed**: when the connection drops or the server answers 5xx, the part
  may be stored. This device keeps it beside the drafts, as it went, with its call id and revision,
  through a reload too. It is kept before the send goes, and dropped once Priory answers, so a page
  closed or reloaded during the send still holds it. The next Send sends it first, as the same bytes, so Priory stores it once,
  then the rest at the report's new revision. A 409 to it means it was never stored, so its drafts
  go again with the rest. A draft of that part edited meanwhile goes as a new comment after it; a
  deleted one may already be stored, so deleting it does not take it back.
- **A report written again**: a part that its name finds keeps its drafts by it: a row with an id,
  the headline, a number or a chart point by its label. While no part has that name, the draft is
  gone, and it comes back with the name. A part found by its place, a row without an id, a
  paragraph or a table row, follows its quote: when the part at its place reads differently, the
  draft moves to the one part of its kind and section that reads as its quote, and the open box
  does the same; with none or several, it is gone.

| State | What shows |
| ----- | ---------- |
| no draft | The band, the bar's "No draft yet", and "None yet. Tap a row, a number, a bar, a paragraph or a table row." in the list |
| gone part | A `--warn-text` note: "This report was written again. What 1 draft was on is gone. It stays a draft, and if you send it, it goes as a comment on the report with its quote." With the list beside, the note leaves out the card, so the draft shows once |
| refused send | An alert: "Not sent. Your 3 drafts are kept, as you wrote them." and why; the draft the daemon names shows its reason in `--warn-text` |
| stale send | The same alert with "The report changed while you wrote. Read what changed, then send again." |
| offline | Send is disabled: "Offline. Reconnect to send.", and the band adds "You are offline: drafts stay on this device." |
| another runner's report | After a send, "Sent to laptop. Your 3 comments show here once laptop applies them." |

### Flows panel

The web view's `/menu/workflows`, named Workflows, as Settings names its group: each workflow of the factory drawn as a timeline, from
`GET /api/flows`. It reads the factory once, so it needs no refresh; the history is as of that read. It lives at `/menu/workflows`, under [Settings](#settings); a view file's Flows tab opens it.

- **Key**: a `.sect` under the header with the six node shapes, the four line styles and the
  highlight, in `--type-caption` and `--text-2`, so no reader has to guess a mark.
- **One `.sect` per workflow**: its name, then "7 steps" in `--text-3`, then an inline SVG that
  scales to the panel's width, at most 560 px wide. The step the workflow starts at is the top row.
  Each step sits one row below the latest step that leads to it, and `done` and `stop` close the
  last row. A row holds at most two steps, so a wide branch wraps to the next row and the labels stay
  readable on a phone. No chart or graph library draws it.
- **Node shape is the step's kind, and never color alone**: a pill for `read`, a rectangle for a
  `reversible` write, an octagon for an `irreversible` write, a hexagon for an `ask` (a human step),
  a parallelogram for an `answer` (a human step that approves a gate) and a diamond for a `verdict`
  (a step with effect `none` that only decides). Terminals are `--raised` pills. Step id in mono at
  12 px, its kind in a `--text-3` line at 10 px. `ask` and `answer` fill `--action-soft`, `verdict`
  `--raised`, the rest `--surface`, all with a 1.5 px `--control-line` edge.
- **An irreversible step** has a 2.5 px `--danger-text` edge and a `lock`. Its second line is the
  gate in `--danger-text`: "approved by approve-pr", or "autonomous:" and its reason, clipped to 24
  characters. The approvers are the human steps that approve it and lead to it, as `priory check
  --explain` lists them. A step with no gate reads "no approval".
- **Edge line style is who decides**, in dash and weight as well as color: `code` thin and dashed
  `6 2` in `--text-3`, `model` dashed `9 5` in `--action-text`, `human` solid and heavy (3.5 px) in
  `--emph`, `asleep` dotted in `--text-3`. Each ends in an arrowhead, and carries its outcome in 11
  px `--text-2` over a `--bg` halo. An edge that skips a row, or loops back, runs down a lane right
  of the nodes with its label turned sideways, so it never crosses a step. So does an outcome that
  shares both ends with another, so each keeps its own line and label. Lanes sit 20 px apart, and
  a turned label sits right of its own line, clear of the next lane, at the middle of the longest
  stretch that no outer lane's bend crosses. A slanted edge's label sits on the side the edge
  heads to, where its own curve is not.
- **Ungated paths**: each edge on a path from the start to an irreversible step that follows no
  `human` edge, the paths `priory check --explain` lists, has a 6 px `--danger-text` halo at 22 %.
  Under the diagram, "Reaches an irreversible step with no person's decision:" lists each path in mono
  in `--danger-text`.
- **History**: when `GET /api/flows` carries a `risk_estimate`, a `.ctbl` table follows the
  diagram, under "Tasks through each irreversible step in the last 180 days, judged within 30 days
  of it." in `--type-caption` and `--text-2`. One row per irreversible step: Step in mono, Caught,
  Judged wrong and Landed wrong. Each outcome cell holds its count, such as "17 of 53", over "95 %
  bound 43.4 %" or "needs 20" in caption `--text-3`. Under 600 px of panel width the table stacks:
  the step and "Caught 4" on one line, then "Judged wrong 17 of 53, 95 % bound 43.4 %" and "Landed
  wrong 3 of 53, 95 % bound 13.7 %" as two caption lines, so Landed wrong never starts off screen.
  With no state, the table is left out.
- **Text alternative**: the SVG has `role="img"` and an `aria-label` that reads each step, its kind
  and where each outcome leads, decided by whom. Each node and edge has a `title`. A "Steps as
  text" disclosure, 44 px tall, lists the same facts as an ordered list.

| State | What shows |
| ----- | ---------- |
| loading | "Loading the flows…" |
| error | "The flows did not load: ..." with `priory check --explain` as the fallback, in `role="alert"`, and a secondary Retry button |
| empty | "This factory has no workflows. Add one under `workflows/`." |

### Costs panel

History's Costs tab, `/history?lens=costs`, and `&machine=RUNNER` for one runner's week: what the
factory spent this week against last week (`/api/costs`), by day, workflow and task, and what it
cost the person (`/api/attention`, which counts every machine). It reads `by=workflow` and
`by=task` for the machine picked, the split picked, and `by=workflow` on every machine for
[Machine coverage](#history). A read for another machine never shows the last machine's numbers
while it loads.

- **Head**: the week's total in the display face at 44 px, 36 px on a phone, beside a 15 px
  sentence: "This week on desktop. That is $6.25 more than last week, which cost $58.90.", or "There
  is no last week to compare yet." in a first week. A line under them names the runners the total
  leaves out, with `unplug`: "laptop's costs since Friday have not reached this machine.", or says
  "Every machine's costs have reached this machine." in a factory of several runners, so the line
  keeps its place when the costs arrive.
- **Week chart**: a legend, "This week" as a filled arch and "Last week" as an outlined one, and
  "US dollars a day" in mono at its right. Then a 230 px plot, on a round dollar scale of three to
  six steps with a mono label on each line, and a column per day from Monday. A column is a button:
  this week's bar filled in `--action`, last week's outlined in `--text-3`, both 26% of the column
  and at most 22 px wide with arched tops. A real $0 keeps a 2 px bar. Today's value sits above its
  bar in mono, rounded to dollars on a phone. A day after today draws last week's side only, and is
  disabled. A day with no record draws a dashed outline the plot's height, with "No record" set
  upright inside it, never a $0 bar. Under the plot each day's weekday and date, "today" for
  today, in `--text-3`. Pressing a column picks it: its column and its By day row take `--raised`,
  and the caption under the chart, on `--raised`, reads it: "Sunday 27 cost $9.27 so far, $2.17
  more than the Sunday before. Ship the glaze filter." Picking moves nothing.
- **Week chart, for every reader**: filled against outlined says this week against last week
  without colour. Each column's name is its sentence, "Friday 25: $2.83 without laptop. A week
  earlier: $9.64. 1 merge.", and the caption is a polite live region. The bars rise once, 45 ms
  apart, as the tab first draws, never on a refresh, and stand still under reduced motion. Under
  forced colours the filled bars and meters take `CanvasText`.
- **By day**: the chart's text twin, an h2 and a table of the days up to today, newest first: the
  day in mono, this week in 650, last week, and what landed, the day's first three titles and "and
  2 more", or "Nothing landed". A day missing a runner on every machine reads "$2.83" over a caption
  "without laptop"; on that runner's own week it reads "No record". On a phone what landed takes a
  line of its own and the head drops its column. A first week has no Last week column.
- **By workflow**, in the side column or after By day on a phone: one row per priced workflow,
  costliest first, its name in mono, its cost and its share, then a full-width [meter](#meter).
- **Costliest tasks**: the five tasks of `by=task` that cost the most, each its key in mono, its
  title cut to one line and its cost in 650, opening Work searched for its key. A caption counts the
  others: "31 other tasks cost $41.20."
- **Stat tiles**: a row of equal cells in one `--radius-md` box with hairlines between them, each a
  `--text-3` caption label, a value in the display role at `--type-option`, and a caption line.
  A comparison's line is a `trending-up` or `trending-down` icon and "-31% vs last week", in
  `--text-2`: more cost is not good or bad by itself, so no state color. With no previous value it
  reads "No change to show".
- **This week**: tiles for cost, merges and cost per merge. A cost with no priced token reads `-`,
  never `$0`. Unpriced tokens and records without tokens follow in a note: "Not in the cost." with
  each model and its tokens, and where to price them.
- **Split**: "This week by workflow" with a Split by `select` (workflow, agent, model, machine,
  repo, lane), then a table of the value in mono, cost, tokens and notes. The first column sticks when
  the table scrolls sideways.
- **Scores**: under the split, when the window has scores, "Scores by workflow" with the caption
  "The pass rate leaves out errors and not applicable." Then a table of the value and the scorer in
  mono, the pass rate (`pass` over `pass` and `fail`, `-` with neither), and the count of each
  verdict. Below 600 px each row stacks: the value and scorer on line 1, then a `--text-2` caption,
  "pass rate 79%, 11 pass, 3 fail, 1 error", which names only the verdicts it counted.
- **Attention headline**: "Your attention", "this week, on every machine", then the person's
  minutes per merged pull request in `--type-count` and `--text`, never `--count`, which belongs to
  asks; beside it "minutes of your attention per merge" in the display role and a caption with the
  minutes, merges and acts. Below 600 px, where the words wrap, the number sits on its own line
  above them.
- **Ask waits**: tiles for the median and p90 wait, each with its time "while you were present",
  and the asks acted on with those still open.
- **Where each task's time went**: one row per task, its key in mono linking to the task, its
  workflow and its wall time, then a 12 px SVG bar split by a 2 px `--bg` line into working
  (`--tile-live`), waiting on you (stripes of `--wait`), waiting on the world (a dashed `--text-3`
  outline) and queued (`--raised`), the trace waterfall's encodings. A legend names the four
  parts, each part has a `title`, and the bar's accessible name is the whole split as a sentence.

| State | What shows |
| ----- | ---------- |
| empty | "No cost in the last two weeks. Costs appear once a model step records its tokens. Price each model in `prices.toml` in the factory folder." The tiles, the split and its scores, and Your attention stay. Attention alone: "No attention counted this week. Your answers, dismissals and snoozes on asks count here, and each task's time once it runs." |
| loading | Machine coverage on a phone, then nothing for 300 ms, then skeleton blocks on `--raised`: three tiles, the chart and four lines |
| offline | The stale strip over the last costs read, which the device keeps for each split and machine, under "Costs as read Nov 21, 09:14." The Split by `select` is disabled |
| error | With no costs read, the page's error, "Could not load costs" with Retry, and no number. Over a read, a `--warn-text` line above the last costs read: "Could not load costs: why. Check that the daemon runs on its runner, then retry." with Retry, then "Costs as read Nov 21, 09:14." |
| a machine offline | Its days after its last cost say "No record" on its week, and "without laptop" on every machine's. They fill in when its costs arrive, and nothing above them moves |

Opening the tab reads its reports again when the last read is over a minute old. While a
read over a minute old shows, "Costs as read" says when it was read. A comparison
with no change shows its line without an icon.

### Meter

A meter shows a share or a budget: a 6 px bar, 96 px wide unless its row gives it the width,
`--line` behind a `--text` fill, with round ends. It is a `role="meter"` with its value from 0 to
100 and an `aria-valuetext` in words, such as "65% of this week's priced cost", and the same words
or number sit beside it, so the bar never says it alone. By workflow in the [Costs panel](#costs-panel)
uses it. A plan usage meter adds a cap line, a hatch, a pace tick and a state: see
[Plan usage](#plan-usage).

### Plan usage

How full the Claude plan's windows are, from `/api/usage`, against the usage cap that holds now.
The design is [cockpit-patterns.md](docs/design/cockpit-patterns.md#the-plan-usage-meters).

- **Top bar, from 1024 px**: one button before Search, 44 px tall, with a window per block, `5h`
  then `7d`: its name and its percent in 11.5 px mono, and under them a 58 by 4 px meter. A word
  follows only when a window is not under, the worst one: "At cap", "Stale" (with a cap), "Near
  cap", "Ahead of pace", "Stale", "No reading". The button's right edge stays put, so a word that
  comes or goes moves nothing under the pointer.
- **The meter**: the fill in `--text-2`; `--tile-warn` when near, `--tile-danger` at the cap. The
  cap is a 2 px `--text` line, 2 px taller than the bar, at the ceiling that holds now, and the
  part past it is a hatch in `--control-line`: new runs wait there. The pace is a 1 by 4 px tick
  in `--text-3` under the bar, from the server's `pace` only. A cap whose `when` does not hold now
  draws no line and no hatch.
- **Stale and missing look apart from low**: a stale reading fades its fill to 35% and says
  "Stale", in `--warn-text` while a cap holds new runs, else `--text-3`. No reading draws a dashed
  track and "none", never 0%. An account billed by use says "Billed by use", with no meter. Before
  the first read, or with no reading and no cap, nothing is drawn.
- **The detail**: a press on the meters, `U`, or the Desk's row opens it. From 600 px it is a
  340 px popover on `--surface` beside what opened it, with a clear scrim; on a phone it is a
  sheet. It holds "Plan usage", "The account the runs use, as of 2 min ago", then per window its
  name, word and percent in 17 px, an 8 px meter, and one paragraph: how old when stale, the
  points ahead of or behind an even spend, the points left before the cap or "New runs wait",
  and "Resets in 2 h 10 min." under a day or "Resets Mon 09:00.". A legend names the line, the
  hatch and the tick, and "Open Costs for spend" opens History's Costs. Offline it keeps the last
  reading and adds "Not read again while the connection is lost." The focus lands on its title
  and goes back to its opener on `Esc`. It takes no tap for 600 ms, so a double tap never lands
  in it.
- **Reads**: `/api/usage` on the first draw, then again with a refresh at most once a minute,
  and on an open once the reading is a minute old.

### Journals panel

The Journals panel shows what each trigger's runs keep between them: its
[journal](docs/daemon/journals.md). It only reads. Runs write a journal and people read it.
It lives under [Settings](#settings), at `/menu/journals`. Its pages are at most 960 px wide,
like the task page.

- **List** (`/menu/journals`): one row per trigger with a journal, newest write first. A row holds the
  trigger's name in mono, the time of its last write, the newest entry's summary on one line, then
  its counts and a 64 px usage bar with the size beside it, such as "1.1 MB of 8 MB".
- **Trigger page** (`/menu/journals/NAME`): the back link to Journals and the name in mono at
  `--type-page`. Under them one `--type-small` line in `--text-2`: "Journal, 1 KB of 8 MB, keeps 90
  days", in `--warn-text` near the limit, then "Also reads" and each journal it reads, a link. Then
  its entries, then the caption head "Documents" with their count and its documents. An abbot's
  journal draws the same parts on the abbot's page.
- **Entries**: one row of chip menus over them: Journal, on an abbot's page that owns two journals
  or more, and Kind, with All kinds first, when the journal has two kinds or more. Each entry's
  head line shows its kind as a mono tag, who wrote it (its task, as a link when this runner has
  it, or "imported by a person"), its time and, for a string body, a ghost Source toggle at its
  right end that shows the stored text in a `pre` block. An object body adds its one-line summary.
  Under them, a string body draws as [Markdown](#markdown) on `--raised`. An object body stays its
  JSON in a `pre` block. Either clips to 64 px when it runs
  past four lines.
  "Show the whole entry" opens it in full, with no scroll of its own. "Show older entries" reads the next 50.
- **Documents** (`/menu/journals/NAME/documents` arrives at them, as `#documents` does on an abbot's page): one row per document, its name, who put it, when
  and its size. A row opens to its body, drawn as an entry's is, with Copy and "Open its run".
- **Summary**: the body's `summary` string when it has one, else its first line.
- **Agent text**: a summary is a text child, never HTML. A string body is [Markdown](#markdown).
- **Usage bar**: `--tile-live` on `--raised`. Over 80 % of 8 MB, the bar is `--tile-warn` and its
  size `--warn-text`. Nothing else changes color.
- **One entry**: `#entry-ID` arrives at that entry once the usage above it is read, with an
  `--action` edge on `--action-soft`. It reads up to 10 pages of older entries to find it.
- **New entries**: an entry that arrives while the page is open fades in from `--action-soft`, as
  in [Motion](#motion). When the person has scrolled, the list keeps their place and a "1 new"
  pill at the top scrolls back up.

| State | What it shows |
| ----- | ------------- |
| Empty list | "No journals yet. An automation writes one with `journal_append` or `journal_put`, or you move its files in with `priory journal import`." |
| Empty journal | "No entries in NAME. Its runs add one each time they call `journal_append`." Documents say the same of `journal_put`. |
| Loading | "Loading the journal of NAME…". A list that has rows keeps them while it reads again. |
| Offline | The strip under the header: "Reconnecting. Last update 2 min ago." Every row stays. |
| Error | "Could not load the journal of NAME: WHY. Check that the daemon runs on its runner, then retry." with a Retry button. |
| Near the limit | The ochre bar and "7.1 MB of 8 MB. Writes past 8 MB fail. Lower the trigger's keep, or prune with `priory journal prune`." |

![The Journals list on a phone.](docs/images/web-view-journals-390-light.png)
![An abbot's journal on a phone in dark mode: one line, the Journal and Kind menus, then its entries.](docs/images/web-view-journal-390-dark.png)

### Abbot panel

Abbots is a place of its own. `/abbots` is a directory of every [abbot](docs/design/abbots.md), and
each abbot has a page at `/abbots/ID` with four views: **Talk**, **Reports**, **Watching** and **Plan**. The
page reads, and it sends what the person writes to the abbot. A row opens the ask or the task, as
the Desk's rows do. The page sits on `--surface`.

- **Place**: from 600 px the directory is a column of `clamp(282px, 26vw, 390px)` on `--bg` with a
  `--line` edge, and the open abbot fills the rest. `/abbots` opens the first abbot in the person's
  order beside it, and its row is current: `--action-soft` with the name in `--action-text`. On a
  phone `/abbots` is the directory alone, and `/abbots/ID` the abbot alone, with a back link.
- **Directory**: "Abbots" at `--type-page` with "Edit order" at its right, then **For you** when
  anything of an abbot waits on the person, then the abbots.
  - **For you**: a 14 px head with its count, then one row per open ask and stopped task of each
    abbot, from its `needs`. Stopped ones come first: a `blocked`, `failed` or `prompt` item, and the
    ask of a breaker that paused it. Each group keeps the abbots' order, then the oldest first, so a
    refresh moves no row. A row, padded 9 px by 15 px, holds an icon at 20 px, `circle-alert` in
    `--danger-text` for a stopped one and `zap` in `--warn-text` for an ask. Beside it, "Tally asks",
    "Warden paused itself", "Sexton's task failed", "Sexton's task stopped" or "Sexton's task waits
    at its pane" in weight 600, its age at the right, and its words in 13 px `--text-2` on up to two
    lines. An ask opens its abbot at `/abbots/ID?ask=N`, so the dock answers it; a stopped task
    opens the task. While Edit order is on, the group goes.
  - **Everyone**: the same head with the count and "in your order" at its right, shown only under
    For you. Then one row per abbot, in the person's order, padded 9 px by 15 px: the face at 26 px,
    then three lines.
  - The first holds the name in `--text` weight 600, cut with an ellipsis, and beside it its state
    in 13 px weight 600 when it is not asleep: "Awake" in `--ok-text`, "Paused" in
    `--danger-text`, "Capped" or "desktop is silent" in `--warn-text`, "Retired" in `--text-2`. Its
    asks and stopped tasks sit in For you, so they hide no state.
  - The second is the summary of the newest `said` entry of its journal, its own words, in 13 px. It
    wraps to two lines and ends with an ellipsis only after that. It keeps room for two lines, so new
    words move no row. With none, "NAME has said nothing yet." in `--text-3`.
  - The third says, in 12 px `--text-2`, "Next wake Tue 06:00" or "No trigger", which a paused or capped abbot leaves out as its page does, and at its right
    today's spend against its day cap, "$1.20 of $3.00", and a 48 px meter of the same. From 80% of
    its day the meter is `--tile-warn` and the words `--warn-text`, as in the head. Under 1024 px the
    meter stays and the words go. Nothing on the line is cut at 390, 1280 or 1440 px. Its plan's
    steps are the side column's. The open row's own runner is not called silent twice.
  - A refresh changes the words in place: no row moves under a finger or a pointer.
- **Order**: the person's own, saved on the server for every device, so the Abbots page draws the same
  order on each. A new abbot joins at the end, in factory order.
  - On the Abbots page, a press held 150 ms and then moved lifts an abbot, with a mouse or a touch. It
    follows the pointer on `--surface` with `--shadow-sheet` and a `--line` edge, and the abbots it
    passes slide aside to show where it lands. Releasing saves at once, and Escape puts it back
    without the page's own Escape. An order another device saves during the drag shows once the
    abbot is dropped, with the abbot moved onto it. A drop in its own place saves nothing. The
    abbot keeps the focus, unless the person has put it elsewhere since. A release with no move
    opens the abbot, however long the press. A move before the 150 ms scrolls the list, and a drag
    near its top or bottom edge scrolls it under the abbot.
  - A row cuts a long name with an ellipsis on one line. The page's
    head wraps a long name, even one with no space, so the page never scrolls sideways.
  - Alt+Up and Alt+Down move the focused abbot one place. Plain arrow keys keep moving the focus.
    The live region says "NAME moved to position N of M."
  - "Edit order", a ghost button, turns each row into up and down buttons, 44 px each, labelled
    "Move NAME up" and "Move NAME down". The first row's up and the last row's down are disabled.
    "Done" saves. It sits at the Abbots page's head on a wide screen, under the rows beside "Hold
    and drag an abbot to move it." on a phone, and at the head of the phone menu's Abbots list.
  - A refused save puts the order back and says why in the live region.
- **Face**: the avatar, 20 px beside a message, 26 px in a row, 34 px in the
  head, in a square with `--radius-md`. The image comes through the token's fetch, since an `img`
  request carries no token. A missing or unread avatar draws the name's pixel face from the set the
  rail uses, so one abbot keeps one face everywhere.
- **Head**: the face, the name at `--type-page`, and the description in 15 px `--text-2`
  beside it on a wide screen and under it on a phone. Under them one line of vitals in 14 px, which
  wraps on a phone: the state line, then "Next wake Tue 06:00, in 3 h 5 min" unless it is paused or
  capped, then a 96 px meter of today against its day cap with "$2.46 of $3.00 today". From 80% the
  meter is `--tile-warn` and the words, in `--warn-text`, add ", 82% of its day", or ", it spent its
  day". On a view-only machine the line ends with where its runner posted from. The line stands in
  for any tile: no other part of the page repeats the state, the next wake or the spend.
- **Its asks**: one card under the vitals, at most 680 px wide on `--surface` with a
  `--control-line` edge and `--radius-md`, for the ask the dock answers: the address's `?ask=N`,
  else the oldest. It holds its face at 20 px, its name, "asks you, 5 min ago" and its task, then
  the question in 17 px weight 600 cut at two lines, which opens the ask's page in full. The ask's
  context text follows in 13 px `--text-2`, cut at two lines on a phone and one on a wide screen.
  When more wait, "2 more asks: show the next" sits at the right of the first line and moves the
  card and the dock to the next ask, after the last back to the first. So on a phone the ask is the
  first thing under the name, and with three asks and a 600-character question the views, some of
  the thread, the options and the message box stay on a 390 by 844 or a 1280 by 800 screen. The
  thread does not repeat it, and the dock in Talk holds its options. The card shows in Talk on a
  wide screen and in every view on a phone. On a short screen it goes, and the dock says
  "Answering QUESTION" above the options in its place.
  While the person types on a short screen, under 600 px tall as a phone is above its keyboard, the
  head keeps only the face and the name.
- **State line**: an 8 px dot, then the state in `--text-2`, with the time it started or ends:
  "Asleep since 04:31" with a `--tile-muted` dot; "Awake since 09:12", or "Awake, thinking about
  your message" while the person's message is the newest, with a `--tile-live` dot; "Paused by
  its breaker since 03:12. Answer its ask", the link opening the breaker's ask, or "Capped until
  06:00", each with a `--tile-warn` dot; "Retired since Dec 18. A message still wakes it." A time
  today is `HH:MM`; a start on another day is its date, and an end its date and time.
- **Views**: a segmented control with Talk, Reports, Watching and Plan, each an icon and its name, 34 px tall
  and 44 px on a coarse pointer. The checked one is on `--action-soft` in `--action-text`. A
  `--line` rule ends the head. The pick replaces the address's hash (`#talk`, `#reports`, `#watching`,
  `#plan`), so a reload and a second tab open it, and Back leaves the page. The older `#work` opens
  Plan, and `#journal`, `#documents` and `#entry-ID` open the journal under Watching. While a
  message failed, Talk reads "Talk, not sent" with the last words in `--danger-text`, and a new
  failure is said in the live region while another view shows. It is a `radiogroup` with one tab
  stop, the checked option. The arrow keys move the choice and the focus, wrapping at the ends, and
  Home and End go to the first and last option.
- **Beside the view**: from 1120 px a column of 215 to 300 px at the right holds only what the
  vitals line does not say: **Plan** with the project, its segments, "1 of 4 steps done" and "Step
  2, waiting: TITLE", or "No project, so no plan."; then **Last 10 wakes** as wake bars and "See
  what it watches"; then **Reports**, its three newest, each its headline as a link in 14 px
  weight 600 `--action-text` over "Tue 29 Dec, 07:02. 4 picks open" in 13 px `--text-2`, then
  "All its reports", or "All 7 of its reports" past three. Each is left out beside its own view. Below 1120 px the column goes, and the
  view holds its facts in full, at most 680 px wide.
- **Wake bars**: one 8 px bar per wake of `wakes`, 3 px apart and 24 px tall at most, oldest on the
  left. A bar is as tall as its cost against the dearest of them, from 30%, with a 2 px rounded top:
  `--text-2` for a wake that acted or took a note, `--you` for one that asked, and a flat 3 px
  `--text-3` stub for one that went back to sleep. Under the bars, the first and the last wake's
  times at the two ends in 12 px `--text-2`, "Thu 07:00" and "07:20", and under them a count in
  words in 14 px: "6 acted, 2 wrote a note, 2 went back to sleep." A wake still running counts as
  "still running", and one with no verdict as "left no verdict". The bars are one `img` whose name
  says the count, the two ends and the words. With no wake: "It has not woken yet." On a
  view-only machine with no post, nothing.
- **Watching**: headings at 20 px in `--text`.
  - **Wakes next**: the time at 32 px, "in 12 minutes" or "in 3 h 5 min" within a day, and the
    trigger that fires it with its rule, or the project whose daily wake it is. With none, "No wake
    is set. A message in Talk or a trigger's event wakes it." The abbot's daily compaction counts as
    no wake. The page has no Wake now: the server has no write that wakes an abbot.
  - **Watching N**: each trigger it owns, a row with a `--line` rule: the source's icon, the name in
    mono, a link to its journal when it has one, the source and its rule, and at the right its latest
    reading, "Woke at 13:58: TITLE" from its newest wake, when it has one. With none, "It owns no
    trigger yet. A message in Talk still wakes it."
  - **Wake log**, "last N": the [wake bars](#abbot-panel) under its head, then its last 10 wakes, newest first: the time in mono, then the source's
    icon, what woke it in weight 600 and the source in `--text-3`, then its triage's sentence after
    its face and name, from the `triage` entry of the same wake. With no sentence, Priory says the
    outcome in `--text-3`: "It acted.", "It wrote a note.", "It went back to sleep." or "It asked
    you.". The cost sits at the right. Each row opens its task.
  - **Caps**, the meter below, then **Journal** with its newest entry: its age on a line of its
    own in `--text-3`, then its summary cut at 3 lines, a link to that entry in the journal. Under
    it, "Open the journal, N entries".
  - On a view-only machine one line replaces the wake log and the caps: "Spend, workers and wakes
    show on the machine that runs this abbot." Once another runner's post is 10 minutes old, the
    head says "From desktop, 2 h ago. It may still run there." once, as a `.warnline` with
    `circle-alert` in `--warn-text`; younger, "From desktop, 2 min ago" in `--text-3`.
- **Reports**: its own reports, from `/api/reports?abbot=ID`, which also keeps its older reports
  with no writer whose series is a trigger it owns now. "Reports" at 20 px with the count in
  `--text-2`, then one card per report, newest first, 12 px apart: `--surface` with a
  `--control-line` edge, `--action` on hover, `--radius-md`, padded 14 px by 16 px. A card holds
  "Tue 29 Dec, 07:02" in 13 px `--text-2`, with ", on desktop" for another runner's, then the
  headline in 17 px weight 600, then the report's line in `--text-2` cut at two lines when it says
  more than the headline, then "4 picks open" in 13 px weight 600 `--action-text` with an
  `--action` edge when any pick is open. The series head, the week strip, the chart and the unread
  dot of the design wait for the server's series names and blocks, and for this card to read the
  read state. A card opens
  `/abbots/ID?report=TASK#reports`.
- **A report on its page**: the report in the [Reports reader](#reports), one component, under a
  back link named after the abbot that returns to `#reports`. The head and views go while it is
  open. The browser's Back returns to where the person was, Talk or Reports.
  - From 1121 px it fills the main column, and the side column holds "Talk with NAME" at 16 px,
    the conversation, and "Open the whole talk". The dock with the one message box sits under the
    report, so the report's drafts bar and the message box are two bars, each naming whom it
    reaches. `a` puts the focus in the box.
  - Narrower, the back link's bar holds Ask NAME, with the face, which opens
    `?reading=TASK#talk`: the talk under a strip on `--action-soft`, with `file-text`, "You are
    reading HEADLINE, Tue 29 Dec, 07:02", cut at two lines, and a secondary "Back to the report". That returns to
    `?report=TASK` at the place the person left it. Leaving a report keeps its drafts on the
    device, the words of an open draft box too, and ends comment mode.
- **Journal**: under Watching, with a link back to it, the journal as the [Journals
  panel](#journals-panel) draws it, with a Journal menu of each journal it owns that holds anything,
  its own first, when it owns two or more. The address's `?journal=NAME` picks one, and a name it
  does not own opens its own. Its "Journal" heading follows the back link, and its rows start at
  the view's edge, with no gutter of their own.
- **Moving between them**: a link, Back or the Journal menu that moves between Watching and a
  journal shows the top of what it opened and gives its heading the focus. A pick in the views
  keeps the focus on the views.
- **States** each say themselves once, in words:

  | State | What the page says |
  | ----- | ------------------ |
  | No abbot | "No abbots yet." and how to add one, with no directory rows |
  | No project | Plan: "NAME has no project, so it keeps no plan." Beside the view: "No project, so no plan." |
  | No trigger | Watching: "It owns no trigger yet." The row: "no trigger" |
  | No wake yet | Beside the view: "It has not woken yet." Watching: no bars, and the log says so |
| No report | Reports and beside the view: "NAME has written no report yet." The server sends no time for its next one, so the line names none |
  | Nothing waits on the person | No For you and no Everyone head: the abbots alone |
  | Paused | The head's state line links the breaker's ask; the row says "Paused" |
  | Capped | "Capped until 06:00" in the head; the row says "Capped", its meter full |
  | Another machine, offline | The head's one warnline; the row says "desktop is silent" |
  | A read that failed | The page's failed state with Retry, in place of the view |

- **Spend**: dollars, or a share of the week once a usage rate prices the plan (`spend.rate`), as on
  a subscription: "0.42%" in a row, "0.5% of its 2% day" on a bar.
- **Meter**: a box on `--surface` with a `--line` edge. A bar for each cap set: "Today" against
  `day` and "Last hour" against `burn`, each a label, "$2.46 of $3.00" with the spend in `--text`,
  and a 6 px `--text-2` bar on `--raised`, a `progressbar` named "$2.46 of its $3.00 day". From
  80% the bar is `--tile-warn` with "82% of its day." in `--warn-text`; past `day`, "It spent its
  day."; past `burn`, the bar is `--tile-danger` with "Over its $1.00 an hour." in
  `--danger-text`, since its breaker trips. An abbot with no cap shows "$0.84 today, $0.12 in the
  last hour. No caps set." and no bar.
- **Plan**: each project as a [ladder](#ladder), from `/api/abbots/{id}`'s `issues`.
  - With two projects or more, a row of tabs with a `--line` rule under it: its name, then "3/8",
    done of planned, "no plan", or nothing for a plan in words, in `--text-3`. The picked tab's name
    is `--text` over a 2 px `--text` edge. Each tab is at least 44 px tall, and the row scrolls
    sideways on a phone. It is a `tablist` with one tab stop: the arrow keys move the pick and the
    focus, wrapping, and Home and End go to the first and last.
  - The project's name at 20 px, its goal in `--text-2`, its segments with "1 of 6 steps done, step
    2 is running", and "1 of 2 workers running. Its daily wake is at 09:00." in `--text-3`.
  - One rung per issue, in plan order, with its id in mono and its state in a word after the title:
    "Done", "Running", "Your turn", "Stopped", "Waiting on ENG-41" or "Next". An issue that waits on
    something no step names keeps those words as its note. The first issue not done is the current
    step. The tasks the abbot gave out for an issue sit under its rung: their state word, key and
    title, each a link, then "N older tasks for this step".
  - "N more steps the plan leaves out", a plan in words as text, or "No plan yet. Its daily wake
    writes one." Then "Open its journal".
  - A note links its stopped items that are no ask to the Desk: "1 of its tasks has stopped. The Desk
    holds it, with its acts." Its asks sit in the head.
  - **Given out, no step** lists the tasks no issue holds, running first, then those ended in the
    last 24 hours, with "2 running" in `--text-3`: the state tile, the key in mono, "implement,
    running", the cost at the right, and the title. With no project it is **Given out**.
  - **Closed this week** ends the view: its items done or dropped in the last 7 days, newest first,
    at most 5, with "N more" in `--text-3`.
  - An abbot with no project says "NAME has no project, so it keeps no plan. A [projects] table in
    its file gives it one."
- **Conversation**: the [task's thread](#task-detail) and its dock. The notes its wakes wrote
  with `note`, the `said` entries of its journal `abbot-ID` and the person's messages are entries
  on one rail, oldest first: "NAME, task N" and the time in `--text-3` over the text. Its open asks
  sit in the head, as [Its asks](#abbot-panel) says, and not on the rail. The abbot's entries take
  the hollow dot and draw as [Markdown](#markdown); a note whose
  body is an object shows its `text` or `summary` field. The abbot's words sit under its face and name, the
  name in weight 600; Priory's own lines read as muted text. The person's entries take the Yours mark too, "You",
  and their text as typed on `--you-soft`, with autolinks. A message this page sent shows at once,
  marked "Sending", then "Sent, waiting for the factory to read it" until its `heard` entry
  arrives. A failed one has a `--danger-text` edge, "Not sent: WHY. Your text is kept.", and
  Retry. Its stopped items that are no ask stay in Plan. The newest entry sits over the dock,
  however few there are, and stays in view as the dock or an entry grows, unless the person
  scrolled up.
- **Report card**: a report one of its last 10 wakes wrote, matched by the wake's `report`, is a
  card on the rail under that wake: after the wake's last note, else at the time the report was written. On
  `--surface` with a `--control-line` edge and `--radius-md`, padded 14 px by 16 px, it holds the
  face at 20 px, the name of its series as the [shelf](#reports) names it, such as "Nightly", or "Your message" for a wake a message started, and "Tue 29 Dec, 07:02" in 13 px
  `--text-2`; the headline in 17 px weight 600; the line in `--text-2` cut at two lines; then,
  over a `--line` rule, "4 picks open" with an `--action` edge when any are open, and "Open report"
  in `--action-text` at the right, which opens `/abbots/ID?report=TASK`. It reads the rows of
  `/api/reports?abbot=ID`, so it draws no chart: no row holds a chart's numbers. A wake that wrote
  no report adds nothing, and while that read waits or fails the rail has no card.
- **Dock**: the task page's dock over the message box. It answers the oldest open ask not snoozed,
  or the one `?ask=ID` or `#ask-ID` names, with its options: a normal answer goes out on one tap,
  held 5 s by the server with Undo; an irreversible option outside the ask's `undoable`, a review
  or a command keeps its second tap. It names the ask it answers as the task's dock does: with two open asks or more, and once
  its options took the place of the ask it answered first. "1 more waits: show the next" puts
  that ask in the query, so the view keeps the hash, and shows its question; the link is 44 px
  tall. A held Enter answers once and does not go on to press Undo.
  While the person types on a short screen, the options fold to one 44 px line, "Answer
  QUESTION" with `chevron-down`. A tap on it closes the keyboard and focuses the first option,
  which the options' 500 ms guard holds off, so that tap answers nothing.
- **Message box**: the dock's foot, above the tab bar on a phone, a textarea of two
  lines and a Send button, each at least 44 px tall. Enter sends and Shift+Enter adds a line,
  except on a touch screen, where Enter adds a line and Send sends. The draft is kept per abbot
  while the person moves between pages. The viewport resizes with the phone's keyboard, so the
  box stays above it.
- **About a report**: while a report sits beside the talk, or the strip "You are reading" shows, a
  line over the message box names it: `file-text`, then "About Nightly, Tue 29 Dec" in
  `--type-small` `--text`, with the series' name as the shelf says it, and "About the report of
  Tue 29 Dec" for a report of no series. The line is cut at one line. A 44 px close with `x`, named
  "Leave out the report: About Nightly, Tue 29 Dec", takes it off for the next message, and so does
  Backspace in the empty box; the focus stays in the box, and a polite live region says "Your next
  message leaves out the report". From 761 px the box's placeholder reads "Ask NAME about this
  report" while the line shows; a narrower screen keeps "Message NAME", which stays on one line.
  The box is described by the line. Above a short phone's keyboard, the folded ask, the line, the
  box and Send all show whole, and the thread gives way to them. After a send the line is back. The sent message,
  and its retry, keep the report, and its entry in the thread shows the same words with `file-text`
  as a link under the text, which opens `/abbots/ID?report=TASK`.

| State | What it shows |
| ----- | ------------- |
| Empty section | "No worker in the last 24 hours. A wake starts one with priory add.", "It has not woken yet. A trigger or a message wakes it.", "Nothing closed in the last 7 days.", "Its journal holds no entry yet. Each wake writes one." or "It owns no trigger yet." |
| No abbot | "No abbots yet. An abbot is a file under `abbots/` in the factory." |
| Abbots unread | The rows draw from the factory's names, each line empty until its turn is read. A failed read says why under them, with Retry. |
| Empty conversation | "NAME has said nothing yet. Write below to start.", with the message box |
| Unknown abbot | "No abbot named ID. An abbot is a file under abbots/ in the factory." |
| Loading, offline, error | As on every page, with "this abbot". |

The page offers no Wake now and no Pause: the server has neither. Each needs a write endpoint and a
daemon act to wake or pause an abbot.

### Runbooks page

The Runbooks page walks a person through shipping each going [batch](#batch-page-and-lane-graph):
which pull request stack to review or merge next, and what each one waits on. It also shows each
open runbook that belongs to no batch, which a person starts with `priory runbook new` (see
[runbooks.md](docs/daemon/runbooks.md)) with its New runbook form. A person
adds, edits, moves, gates, marks done and removes steps, writes notes, and closes a standalone
runbook from the page. `GET /api/runbooks`
builds it on each read from the batches' entries and their pull requests and the steps on the log,
and stores nothing. It lives under Work, with the `book-open` icon. Its pages are at most 960 px wide, like the task page. The
[cockpit patterns note](docs/design/cockpit-patterns.md#the-runbooks-page) holds the later
slices: Run, the ready step on the Desk, and Every runbook.

- **Title line**: "Runbooks", then "2 runbooks, 7 steps left, 2 ready" in `--text-3`. A step left is neither done, merged, dropped nor closed.
- **Title bar**: the page's [title bar](#title-bar), with the way back to Work on a wide screen.
  The list and the runbook sit in 1274 px at most, centered.
- **List** (`/work/runbooks/ID`): one tab per going batch and per open standalone runbook, in the
  order they started, each its title in 600 and, under it, the [ladder's](#ladder) segments and "1
  of 3 steps done". On a wide screen the list is a column of 220 to 410 px beside the runbook, its
  tablist vertical, and the picked tab is `--action-soft` with `--action-text`. A phone lists them
  the same way, one a row, above the open runbook's steps, then New runbook. A tab is never wider
  than the list: a long title ends with an ellipsis. `/work/runbooks` picks the first. `/runbooks` and `/runbooks/ID`, from older links, move there.
- **Header**: the batch's title, 17 px semibold, with "batch 4" in mono `--text-3`. Under it,
  "Updated 16:35." and the batch's key as a mono link to its batch page. A standalone
  runbook's header has its key, such as `runbook:invoice-review`, in place of "batch 4", and "Opened
  by ana." and its issue in mono in place of the batch's key. Its tab is at `/work/runbooks/SLUG`.
  When an agent's task opened it, the line reads "Opened by ana through task cli:review.", the
  key a mono link to the task page, with ", which ended." once the task ended. **Talk**, a `.btn
  secondary` at the header's right, wraps under the line on a phone. While the task is active it
  opens the task page with Say focused (`/tasks/ID#say`). Once the task ended it opens Add with
  "About runbook:SLUG: " in its field. A runbook a person opened, or whose task this machine does
  not hold, has no Talk.
- **Progress**: the ladder's segments and words, "2 of 7 steps done, step 3 is your turn", a
  `progressbar` named by the words.
- **Filter**: a 16 px search box, `--control` tall, "Filter by title, task or pull request". It
  keeps the steps whose title, a task's title or key, or a pull request's name or title holds the
  query, in this runbook only.
- **Steps**: a [ladder](#ladder), one rung per step. Each rung is its node, the title, its status
  as the rung's word, then under the title its pull requests bottom first, "shop#212 approved, 3/3", the name a mono
  link to GitHub, and its tasks' keys in mono `--text-3`, each a link to its task page. A
  trailing "2 PRs", or "no PR yet" on a stack step, sits in `--text-2`. A pull request step
  shows its one pull request the same way, with no count. The count and the step's menu end the
  rung's first line.
- **Status**: the rung's word is the status, capitalized. The status comes from the lowest open
  pull request, as the [pull request summary](#pull-request-summary) reads it, and gives the rung
  its state.

| Status | Rung state |
| ------ | ---------- |
| merged, done | done |
| ready to review, ready to merge | your turn |
| CI running, in progress | running |
| changes requested, waits on step 4 | waiting |
| lint failing, failed | stopped |
| to do, draft, not seen yet, closed | next |
| dropped | dropped |

A ready step waits on the person, so its node has a 2 px `--count` ring. Nothing else on the page
takes `--count`. A draft pull request is never ready, whatever its checks say: its rung reads
"Draft" as a step to come, and its pull request row starts with "draft", as in "shop#253 draft,
1/1".

- **New runbook**: a `.btn secondary` after the tabs opens the form in place of the runbook. On
  the empty page the form is the page. "Start a runbook", one line on how a list reads, then
  Title, Steps (a mono box, "Links, owner/repo#12, or #12 in the repository below") and
  "Repository for #12". Under them, "6 steps: 5 pull requests and 1 command." and one row per step
  it lists: its place, its pull request in mono or "command", and its title. A refused line shows
  under the box in `--danger-text` with `circle-x`. Start runbook is the primary, off until the
  list reads at least one step and refuses none. The form ends with the CLI line.
- **Header actions**: Talk, then **Add step** and, on a standalone runbook, **Close runbook**, each
  a `.btn secondary` that wraps under the line on a phone. Close arms first: "Tap again to close"
  with the drain. Once every step counted is done or merged, the progress reads "All 19 steps done"
  and Close runbook is the primary. A closed runbook leaves the tabs as the person presses, and the
  page goes to `/work/runbooks`.
- **Command row**: a step with a command shows it under its title in mono on `--raised`, and where
  it runs as a `.tag`.
- **Gate line**: a gate is a line in the rung of the step it holds, with `lock`: "Waits on step 4,
  Backfill invoice numbers", in `--warn-text` while it holds and `--text-3` once it is met. An operational step to do behind a gate that holds shows "waits on step 4", as a pull
  request step does.
- **Step panel**: a row's title is a button that opens its step. On a wide screen the step takes a
  340 px panel on `--surface` at the page's right, from the title line down, and its rung takes
  `--action-soft`. On a phone it is a sheet over `--scrim`. The panel holds "Step 4 of 20" in
  `--text-3`, the title in the display role, the pill and where it runs, the pull request, the
  command in a mono block with Copy and Edit, what it waits on and what waits on it with `lock`,
  then Kind, Written by and when, and Done by. Done is the primary at its foot and arms first: "Tap again to
  mark it done". A step marked done offers Undo done instead, which needs no arming and stays off
  until the Done has folded. A stack step, or one merged or closed, has no Done. A step opened from its row takes
  the focus to the panel's heading. Close (`x`) and `Escape` close it and give the focus back to
  the row. On a phone, a tap on the scrim closes it too.
- **Step form**: Add step, Add after and Edit open it in the panel, or the sheet on a phone. "Add a
  step" or "Edit step 4", then the kind as a segmented control (Pull request, Command, Other…,
  which adds a list of the other kinds), the pull request or the title, command and where it runs,
  Place (a list: At the end, At the top, After step N), and the box "Step 5, title, waits on this
  step" for the step after that place. The box starts as the list has it, and again when the place
  or that step changes. Cancel and Save step sit side by side at its foot. The form takes the focus
  to its first field. Cancel, Close and `Escape` close it, on a phone too, and the step it came
  from shows again, or the panel closes. A tap on the scrim closes it only while it holds nothing
  the person typed. Add step, Add after and Edit leave a form the person typed in open, and move
  the focus to it. A pull request reads as `owner/name#12` or its link. A missing one, or a
  missing title, shows under the fields in `--danger-text` and sends nothing.
- **Notes**: under the steps, "Notes", then each note on `--raised` with who wrote it and when, and
  a ghost Remove that arms first. A field "Add a note" and Add note end the list.
- **Row menu**: the `more` button at the end of each row opens Edit, Add after, Move up, Move down,
  Move to… (a native list of places, which a phone opens as its own picker), Add a gate… (a
  native list of steps, "Wait on step 2, title", or "Stop
  waiting on step 2" for one it waits on) and Remove inline under the row. Remove arms first, as
  Cancel task does, and a stack step has no Edit and no Remove. From the keyboard, an arrow or a letter on the closed list only picks a
  place, "Enter moves it there" shows, and Enter sends it. A write's refusal shows under the
  header of its runbook.
- **Pending writes**: each write draws at once over the list read, and the next press
  works from that order. It stays drawn until the server says this machine folded its message,
  or 10 s on, when the list read holds again. Of the notes under a runbook, the newest shows, and
  notes said within a second of each other show together, so two writes that end at once both
  say so. A press clears the note: a save's later writes and a gate sent after its add's fold
  do not. A
  removal moves the focus to the next row's menu button. A runbook just started shows "Opening
  Invoice API review…" at its address until its fold. An address that names no runbook here says
  "There is no runbook invoice-review here." and shows no other runbook. A refused add or edit
  opens its form again with its words, and a refused note puts its text back in the field, unless
  the person typed another since. One that Priory did not confirm does the same once its 10 s
  end, and its note says what it did not send, such as "Its move was not sent." If it folds
  first, the note says "Priory saved this edit after all. Its move was not sent." Save step holds
  the page's writes from its first write to its last. A write pressed meanwhile says "Not sent:
  another change on this page was still being sent. Try it again.", and Save step pressed then
  keeps its form and says why. An added
  step stays on the device until its gate is sent, and one dropped after an hour says its gate
  was not sent. Each runbook's open form and unsent note stay on the device.
  A refused add or edit that comes back while another form is open waits behind it, oldest
  first, and its note says "Its words come back in the form once you save or close the one
  open." It opens with its own note once the person saves or closes the open one. The forms that
  wait stay on the device, as long and as many as the writes the page waits for, and so does the
  last note, until the next press. A refused note says "Its words are back in the field.", or,
  when the field holds other words, "The field holds other words, so its words are here:
  "WORDS"." An edit sent again with this machine's unfolded edits leaves out the fields its kind
  does not have.
- **Keys**: `j` and `k` move a cursor over the steps the filter keeps, drawn as a 2 px
  `--action-text` ring inside the row. The cursor starts at the step open in the panel, or the
  first. `[` and `]` open the runbook before or after. `Enter` opens the step, and on a wide screen
  focuses its Done. `a` adds a step after it, or at the end with no cursor, `e` edits it and `m`
  opens its menu with the focus on Edit. `Shift+J` and `Shift+K` move it one place. `x` arms Done,
  and on a wide screen first opens its panel, where Done is drawn. A second `x` sends it. `Shift+D` arms Close runbook, and a second sends
  it. `/` focuses the filter. The key hint bar at a wide screen's foot reads `J` `K` move, `A`
  add, `E` edit, `X` done, `Shift` `J` `K` reorder, `M` menu, `/` filter and `?` all keys. No key acts in a field or an open sheet, and the setting "Single-key
  shortcuts on this device" turns every one off but `Enter`.
- **Agent text**: titles come from issues and pull requests, so each is a text child, never HTML.

| State | What it shows |
| ----- | ------------- |
| Empty | The New runbook form. It ends "Or from a terminal: `priory runbook new --title "TITLE" < list.txt`. A batch gets its own runbook once it goes." |
| A list that reads nothing | "No step in this list. Paste a pull request link, owner/name#12 or #12, one per line." Start runbook stays off. |
| Unconfirmed write | "Priory may have saved this but did not confirm it. The page read the runbooks again: check them before you send it again." |
| List behind a write | 10 s after the answer, and one more read: "The list has not caught up with this move after 10 s. Priory took it: check the order before you move a step again." It goes once the fold lands. The page never sends it again. |
| Write the fold refused | "Priory did not make this move: the list changed before it was applied. Check the order." |
| All done | "All 19 done." in the header, and Close runbook as the primary. |
| Closing | "Closing runbook:invoice-review…" at its address until its fold. |
| No step | "No steps yet." on a runbook that has none |
| No match | "No step of Daily quotas holds “quota”." |
| Loading | "Loading the runbooks…". A page that has runbooks keeps them while it reads again. |
| Offline | The strip under the header: "Reconnecting. Last update 2 min ago." Every row stays. |
| Error | "Could not load the runbooks: WHY. Check that the daemon runs on its runner, then retry." with a Retry button. |

![Runbooks on a phone in light mode: the runbooks one a row with their steps done, above the open runbook and its steps as a ladder.](docs/images/web-view-runbooks-390-light.png)

![A runbook at 1280 px in light mode, with the cursor on step 2 and the key hint bar at the foot.](docs/images/web-view-runbook-keys-1280-light.png)

![The same runbook in dark mode, after x opened step 2's panel and armed its Done.](docs/images/web-view-runbook-keys-1280-dark.png)

### Runbook count

A standalone runbook whose migration a script counts shows the count between its header and its
steps, so the page answers "where are we?" first ([counts.md](docs/daemon/counts.md),
[migration-progress.md](docs/design/migration-progress.md)). A runbook with no count looks as
before.

- **Answer**: "131 of 255 operations merged" in the display role at `--type-count`, with the same
  weight, stretch and tracking as a count, the numbers in `tabular-nums`. "of 255 operations
  merged" is in `--text-2`. The total leaves out the units set aside. The unit comes from the count
  file, so the page never says "items". It says "merged", never "done" or "shipped".
- **Bar**: 10 px high, four parts with 2 px between them, each as wide as its number: merged in
  `--tile-ok`, in a pull request in `--tile-live`, left on `--raised` with a 1 px `--line` edge, and
  set aside hatched in `--tile-hold`, so it shows without colour. A part of 0 is not drawn. The bar
  is hidden from screen readers, since the key says it all.
- **Key**: under the bar, in `--type-caption` `--text-2`, a 10 px swatch before each part in words:
  "131 merged", "41 in a pull request", "83 left", and "1 set aside" when there is one. It wraps on a
  phone.
- **Counted at**: "Counted at 14:05 on main 3f2a1c9, 12 min ago." in `--type-caption` `--text-3`
  with the `clock` icon, the commit in mono, the age a live time.
- **Failed**: when the newest run failed, a box over the answer on `--surface`, with a 1 px `--line`
  edge, a 3 px `--tile-warn` left edge and the `triangle-alert` icon in `--warn-text`: "The count at
  16:05 failed." in `--warn-text` weight 600, then "It timed out after 120 s. These numbers are from
  14:05, 2 h ago." in `--text-2`. The answer turns `--text-2`, the merged and pull request parts turn
  `--tile-muted`, and the Counted at line goes, so the old number never reads as current. With no
  count that worked yet, the box ends "No count has worked yet." and nothing follows it.

### Runbook groups

A count's groups follow it, so the page answers "what is stuck?" second
([counts.md](docs/daemon/counts.md#how-work-joins-a-group)).

- **Stuck banner**: between the count and the groups, on `--surface` with a 1 px `--line` edge and a
  3 px `--tile-warn` left edge, the `octagon-alert` icon in `--warn-text`: "Billing is stopped." in
  `--warn-text` weight 600, then what blocks it in `--text-2`, such as "cli:billing-2 failed at
  build 3 days ago. Its stack of 3 waits, top api#533." or "cli:billing-2 is blocked at build 3
  days ago.", its pull request a mono link in `--action-text` as in the rows, and "and 1 more stuck" when more are
  stopped. Open group at its end, in `--action-text` weight 600, moves to the group's row and
  focuses it, until the group's panel exists. No group stopped, no banner. The stopped group keeps
  its row, first.
- **Head**: "Groups" at 17 px weight 600, then "10, stuck and your turn first" in `--type-caption`
  `--text-3`. On a failed count it says "Counts from 14:05, states live".
- **Phone**: one [ladder](#ladder) rung per group: the node, the title, its state word, and
  "22 of 40" at the right in weight 600, with "1 set aside" under it when there is one. Under the
  head, a 6 px bar of the group's four parts as the count's bar draws them, then what blocks it or
  what runs in `--type-small`, each pull request a link in mono, then the task that works, "at" its
  step, and the runner when it is another, in `--type-caption` `--text-3`.
- **From 1024 px**: a table: Group (node, title, state word and a 88 px bar), Merged, In a PR,
  Left and Now. The numbers are right-aligned in `tabular-nums`, and Left adds "+1 aside" under it.
- **Words**: Stopped in `--danger-text`, Your turn and Running in `--action-text`, Next with its
  number in the node, Done with the `check` node, and No group last with a `?` node, its count and
  "Operations the map gives no group show here, so a gap is seen." in `--text-3`.
- **Links**: a stack links to its top pull request, never to GitHub's page of the stack. A draft
  reads "api#560 is a draft." and is never ready to review.
- **Failed count**: the merged and pull request parts of each group's bar turn `--tile-muted`, and
  the states stay in colour, since they come from the tasks and pull requests.

### Buttons and inputs

| Kind      | Fill            | Text            | Edge             | Use                                  |
| --------- | --------------- | --------------- | ---------------- | ------------------------------------ |
| primary   | `--action`      | `--on-action`   | none             | One per region: the expected action. |
| secondary | `--surface`     | `--text`        | `--control-line` | Every other action.                  |
| ghost     | none            | `--action-text` | none             | Links and low-weight actions.        |
| danger    | `--tile-danger` | `--on-tile`     | none             | Cancel task, drop. Always confirms.  |

- Height `--control` (44 px) on a coarse pointer, `--control-fine` (32 px) on a fine one.
- States: pressed, focused, disabled (`--text-3` text, no fill change, `aria-disabled`), busy (an
  inline 12 px spinner replaces the icon; the label stays).
- Inputs: 16 px text, `--surface` fill, `--control-line` edge, `--radius-md`. Errors show under
  the field in `--danger-text` with the `circle-x` icon.

### Empty, loading and error states

- **Empty**: one sentence that says what appears here and what makes it appear, plus the action
  or CLI command. "No open asks. Agents ask here when they need you."
- **Loading**: the frame draws at once; each page loads and fails in its own region. Before the
  views are read, the frame draws the view Priory ships, or the one this device kept, with no
  factory name. The Desk's count waits for the desk. A page draws its title, then nothing for
  300 ms, then skeleton blocks on `--raised` in its own shape: a list's rows, or Costs's tiles,
  chart and lines, with "Loading costs…" under them. Sentences with the one verb
  "Loading" stay where a page loads a part: "Loading task 7…", "Loading the flows…". A list that
  loads its older rows ends with "Loading older runs…". The terminal says "Loading the screen…". The ask's plan says "Reading the plan of revision 2
  before you answer.", since it gates the answer. Never a full-page spinner. A list that has data
  keeps it while it refreshes.
- **Error**: where it failed, why, and how to fix it, with a "Retry" button. A first load that
  fails names the page, in its own region under its title: the `unplug` icon in `--danger-text`,
  "Could not load costs", why in plain words ("The daemon on this runner did not answer. Check
  that `priory serve` or the daemon runs, then retry."), Retry and "Open the Desk", then a quiet
  detail line with the endpoint and status: "Details: GET /api/costs, 503." The `.stale` strip
  stays away until a page shows data. Keep any stale data visible under the error. A task that cannot be read again keeps its last read under
  a `.note`: "Could not read task 7 again: why. This is its last read." A listing that no answer depends
  on says the same in the `.stale` strip, with Retry, and the top bar shows no connection state. A page that fails to draw
  keeps the frame, says "Could not draw this page" and why, and has "Retry" and "Open the Desk".
- **Not found**: the title "Page not found", the sentence "No page lives at this address." and an
  "Open the Desk" button in `.btn secondary`.

### Motion

Motion shows what the person's own act changed, in 200 ms or less. Nothing moves on its own
except the dot of a live run, an agent's turn mark and the ring of a request that runs. Under `prefers-reduced-motion`
every duration is zero, so each change below happens in place.

| Change | Motion |
| --- | --- |
| A sheet opens on a phone | It rises from the bottom edge with `--dur-3` and `--ease-out`, and its scrim fades in with it. |
| A sheet closes on a phone | It goes back down with `--dur-2` and `--ease-in`, and still shows what it held. |
| A sheet opens from 600 px | It fades in and rises 8 px with `--dur-2`. It fades out with `--dur-1`. |
| A button's request runs | The pressed button keeps its label at full strength, and the others turn `--text-3` with `--dur-1`. After `--busy-delay` the pressed button shows a turning ring, so a quick request shows none. The other cells of its row dim to 55%. |
| The person reads, releases or marks done a Desk row | The focus moves to the next row, else the previous row, else the Desk heading. The row folds away with `--dur-2` and `--ease-in` as they press, since the live read can drop it before the answer lands. It stays folded and takes no press until a read no longer lists it, and comes back with its note if the request fails. A row a read still lists after 10 s comes back with a note that says so. A table row fades instead. |
| A refresh adds a row to the Desk | The row's background fades from `--action-soft` over `--dur-wash`. Only a view drawn for a second washes its new rows, so a first draw, a page change or a switch of views washes nothing. |
| The person lifts or drops an abbot on the rail | It lifts with `--dur-2` and `--ease-out`, the abbots it passes slide aside with the same, and on the drop it settles into its place with them. With reduced motion every abbot jumps to its place. |
| A Queue section opens | Its chevron turns 90° with `--dur-1`, and its body fades in and drops 4 px with `--dur-2`. It closes at once. |
| The Costs tab first draws its week chart | Each bar rises from the base in 550 ms, 45 ms after the one before, and its value fades in after it. A refresh, a picked day or a day that fills in moves nothing. |
| A count changes, the page changes, or a row leaves because someone else acted | No motion. |

- A new journal entry takes the same wash. With reduced motion it keeps a small dot until the
  person scrolls past it.
- Never animate the height of a list that updates live. Only a row the person removed folds away.
  Insert rows without moving the row under the person's thumb: if they scrolled, keep their
  position and show "3 new" at the top instead.

## Touch and gestures

- Touch targets are at least 44 by 44 px on coarse pointers and 24 by 24 px everywhere, with
  8 px between neighbours.
- A link drawn smaller than that, such as an ask's or batch's context line, a task key on the batch
  page or another runner's chevron, keeps its look and takes a transparent hit area of `--control`
  height on coarse pointers, where no other link sits under it. A row's task key needs none: the
  whole row opens the same task. A chevron button is 24 by 24 px at least everywhere.
- Put the primary action of a screen in its bottom third on compact screens.
- Every gesture has a visible button that does the same thing.
- Allowed gestures: horizontal swipe between asks in an ask's detail and between tabs; pinch and
  drag on diagrams; the browser's own back swipe. Nothing else.
- No pull to refresh: panels update live. Set `overscroll-behavior: contain` on scrolling panels.
- No long press, no hover-only controls, no double tap except the second tap of an ask's option, a
  Cancel or a Revive.
- Respect the safe-area insets on all four edges.

## Accessibility

- Meet WCAG 2.2 AA in every theme and mode. The tokens already meet the contrast part; keep it so.
- Focus ring: 2 px solid `--action-text` with a 2 px offset, on every focusable element, using
  `:focus-visible`.
- Every control works by keyboard. Desktop shortcuts: `j` and `k` move over a list's asks, never
  over a thread's or a dock's links to one, and step only from the open row: with none open, a
  page's own list, such as History's, keeps them. On the Desk a step hands the next turn's title the
  focus, and Previous and Next keep it on themselves. `Enter` opens, `1` to
  `9` pick an option of the open ask (twice for a command), `n` adds a task, `Esc` closes. `l`
  snoozes the open ask for 1 h, as Later does on the Desk, when it is open, not snoozed, belongs to a task on this runner, and
  the page is online with no answer sending. `t` opens the open ask's task. `/` focuses the list's filter, or opens the [search](#search) on a page with none. `Ctrl K` and `Cmd K` open the search from any page, a field included, unless the Add sheet or an answer is open. `g` then a letter opens a
  panel: `d` Desk, `a` the All asks list, `w` Work, `h` History, `b` Runbooks. `g` then `n` opens the
  next ask's card: the open ask that ranks first. With no open ask it opens the Desk. The chord waits 1.5 s for its letter. Any other key ends the chord and acts as itself, so `g` then `Esc` still closes. Single-key shortcuts never fire inside an input or an open sheet.
- **Send key.** In a multi-line box with its own Send or Save button, `Ctrl` `Enter`, or `Cmd`
  `Enter` on a Mac, presses that button through `sendKey` in `components/SendKey.jsx`. So it keeps
  the button's rules: nothing while it is disabled, empty, offline or sending, the same 5 s Undo,
  and the same second press for an answer that cannot be undone. A held key presses once, and an
  input method's Enter presses nothing. Plain `Enter` keeps the box's own behaviour. The button
  carries `aria-keyshortcuts` and a `kbd` "Ctrl Enter" (`⌘ Enter` on a Mac), hidden on a touch
  screen. A box under several acts, such as a review's summary, takes no send key.
- **Shortcuts sheet.** `?` opens it at any width. It is a modal `dialog` over `--scrim`, like Add's:
  the title "Keyboard shortcuts", a Close button, then the groups of name and `kbd` rows: Anywhere, with Search or run `Ctrl K`, Plan usage `U` and Send what you wrote `Ctrl Enter`, Go to,
  This list, A runbook, The Desk, Reports (`j` `k`, `[` `]` and `/` to search the report), Quick
  run, A review, A task, Work, History and An open ask. One letter means one
  thing on every page that has it: `s` is Say, `l` is Later, `t` opens the task. Go to ends with Next ask, `g n`. The groups sit in two columns at 600 px and wider, one below. Its last
  row is the checkbox "Single-key shortcuts on this device", on by default and kept in this
  browser. Off, no letter, digit or symbol key acts (WCAG 2.2, 2.1.4); `Enter` and `Esc` still
  do.
- The sheet over `--scrim` is a modal `dialog`: focus moves into it, stays there, and returns to
  the answer bar when it closes.
- Each panel is a `region` labelled by its title. The tab bar is a `nav`.
- Each page has one `h1`: the panel's title, or a detail page's question or title. The phone
  Desk's `h1` is visually hidden. In a drawer, the ask's question is an `h2` under the list's `h1`.
- The document title names the page, then Priory: "ENG-224 · Priory", "Ask #3 · Priory",
  "Queue · Priory".
- A new ask is announced once through a polite live region: "New ask from task 61." Never
  assertive.
- A state tile has the state word as its accessible name when the word is not shown beside it.
  Decorative icons are `aria-hidden`.
- The terminal is a `pre` with an accessible name ("Terminal of run 18") and a "Copy screen"
  button, so its text can be read elsewhere.
- Text reflows at 320 px wide and at 200 % zoom. Only the terminal, diagrams and wide tables
  scroll in two directions.
- Under `prefers-contrast: more`, `--line` takes the value of `--control-line`.
- Under `forced-colors: active`, cards and option buttons keep a 1 px `CanvasText` edge.

## Copy

- Use the terms of the PRD's Concepts table: task, run, ask, desk, inbox, queue, wait, result,
  lane, band, runner. Never "job", "ticket", "worker" or "prompt" for these.
- Show state names exactly as the daemon writes them, in lowercase. A pull request's review and
  check states are GitHub's, not the daemon's: they read in plain words ("changes requested",
  "passed").
- Name a task by its key without the source prefix: "ENG-245", not "linear:ENG-245". The numeric
  id never stands alone; it goes in the `title`.
- Name actions with the CLI verb: Answer, Resume, Cancel, Revive, Hold, Release, Move, Attach.
  Confirmations reuse the verb: "Answered", "Resumed".
- Errors say what failed, why, and what to do. No apologies, no "Oops", no exclamation marks.
- Times: "just now" under a minute, relative under 24 h ("12 min", "3 h"), then a date ("Nov
  18, 14:02"). A task's inbox and its trace follow it too. The full
  timestamp is in the element's `title` and in `<time datetime>`.
- Sentence case for everything. No uppercase labels.
- Plain English, short sentences, active voice, no em dashes.
- Agent text appears as the agent wrote it, as text. Links in it show their host.
- A notification carries one line a stranger could read on the lock screen: the ask's title, or a
  task's key and state. Never a brief, plan, option, command or answer.

## Panes

A host that draws Priory in a pane beside other content, such as the GitHub extension, keeps this
file's structure, tokens, state tiles, copy and ask rules, and takes the `--pane-*` tokens from
[`design/tokens/structure.css`](design/tokens/structure.css): rows of at least `--pane-row` (52 px)
with a `--pane-tile` (24 px) tile, views and chips `--pane-chip` (28 px) tall, options
`--pane-option` (40 px) tall, the question in `--type-pane-question` (18 / 24), the desk count in
`--type-pane-count` (40 / 1), and buttons at `--control-fine`. Every pane should work at
`--pane-narrow` (420 px). Below `--pane-split` (720 px) a selected row opens its detail in place,
under the row. From `--pane-split`, the list and the detail sit side by side.

## Snooze

A person can snooze any ask or Desk item. Snoozing hides the item for a while; the agent keeps
waiting, and the daemon does nothing different.

- On an ask's page, **Snooze 1 h** and **Snooze until tomorrow 09:00** sit in the ask's overflow
  menu next to the answer bar, and beside "Write an answer". `L` snoozes the selected row for 1 h.
  The Desk says **Later** for the same 1 h snooze, with the same `L`, and keeps "Snooze until tomorrow
  09:00" in its More menu.
- A snoozed item leaves the Needs me count, the Open count and the Desk badge. It moves to the
  Desk's Later list, with its count.
- A snoozed row keeps its tile and shows "Snoozed until 12:05" in `--text-3`, with the `clock`
  icon. Its detail offers Unsnooze and the other snooze.
- A meaningful change brings the item back early: a new ask revision, a change of task state or a
  new failure. The row then shows the `rotate-ccw` icon and "Back early: new revision 2" in
  `--action-text`.

## Open questions

- **The same ask three times.** In the full layout the oldest ask shows as the Desk's next thing,
  as the Desk's first row and in the Asks panel. The maintainer will revisit it.
- **Not built in the web view.** These were drawn and are not on `main`: the wide top bar's
  runner name, the phone top bar's filter button, the query bar, and the `w` and `[` `]` keys. Build each with its rule here, or leave it out.

## Docs site

The documentation website, built by mdBook from `site/`, uses the Slate theme, light and dark,
and this file's type, spacing, radii and copy rules. It borrows the view's bar, its places and its
turn marks, and it reads on its own, so it differs from the view:

- **Tokens.** `site/build.py` stages `design/tokens/` beside the pages, and the theme links both
  files. `<html>` carries `data-theme="slate"`. `site/theme/site.css` adds only the docs' own
  sizes and copies no color, except black on white for print.
- **Type.** Body text is 16 / 26 within `--measure`, except beside a wide table. On wide screens,
  the title is 36 / 42 and h2 22 / 28, at `--display-weight` and normal width; h3 is 17 / 24 at
  600. The paragraph under the title is the lede, 17 / 27 in `--text-2`.
- **Layout.** The view's 52 px top bar with the lockup, the section tabs, search and a light or
  dark toggle. From 1200 px, a 264 px navigation on the left, the page at most `--measure` wide,
  and a 216 px "On this page" list on the right. From 900 px, the list folds under the title.
  Below 900 px, the navigation and the search open over the page, the tabs hide, and a bottom bar
  carries the sections.
- **Bottom bar.** Below 900 px, the four sections sit in a 60 px bar fixed at the foot of the page,
  as in the view's phone layout: an icon over a 12 px label in `--text-2`, on `--bar` with a
  `--line` edge above. The current section sits on `--raised` in `--text` at 600. Each target is
  at least 44 px tall, and the bar adds the phone's safe area below it. `site/build.py` writes it
  into each page, so it works with no script. It does not print. `contrast.js` holds `--text-2`
  on `--bar` and `--text` on `--raised` to 4.5:1.
- **Search.** Results sort into the four sections. The group that holds the best result comes
  first, so a search for a page's subject opens on that page. Each group opens with its name and
  count in `--text-3`, such as "Concepts, 3", and keeps mdBook's ranking inside. Headings weigh 3
  times their text, and the landing is left out of the index, since it only repeats other pages.
  A row of pill chips above the list, "All" and one per section with its count in the bar's
  order, shows one group; the chosen chip is `--emph` with `--on-emph` text, and a section with no
  result is disabled. Below the list, a line says that search leaves out the requirements,
  decisions and design notes and links each; from 900 px, a line of keys follows: arrows,
  Enter, Esc, `/` or Ctrl K. Ctrl K or Cmd K opens search as `/` and `s` do. Each chip is 44 px
  tall below 900 px.
- **Section tabs.** Start, Guides, Reference and Concepts, the sections of `site/sections.py`,
  drawn as the view's places: 36 px tall, 15 px at 500 in `--text-2`. Each links to its landing
  page. The tab of the current page's section sits on `--raised` in `--text` at 600. The Project
  section has no tab: the footer links its groups, and search leaves its pages out.
- **Turn marks.** The view's marks tell whose turn a step is: a gold `--you` dot with a
  `--you-line` edge for the person, a `--agent` arc for an agent, a dashed `--text-3` ring for
  Priory or the world, and an `--ok-text` check for done. Gold marks only the person's turn, so
  nothing else on the site takes `--you` or `--wait`, except a person's step in a diagram.
- **Home.** A 46 / 52 title, 32 / 38 below 900 px, with the README's intro as its lede and two
  buttons: "Run your first task" in `--action` and "How it works" outlined. Beside it, the install
  box on `--surface`, with the script, the Nix line and what Priory needs. Then "One task, turn by
  turn", a thread of turn marks beside four short claims; "Find your page", the four sections with
  four pages each; and what Priory is not for, beside its state and limits. Each band has a
  `--line` rule above it. Under the hero, the real Desk at 1440 px, its light or dark shot by the
  page's mode, with a caption.
- **Copy as Markdown.** A 28 px `--line` button right of "Edit on GitHub" copies the page's source
  Markdown. `site/build.py` writes each page's source beside it as `<page>.md.txt`, so the site
  needs no server. It shows only once the script can reach the clipboard, and it is 44 px tall
  below 900 px. The not-found page has neither crumbs nor this button.
- **Navigation.** The current section's name as a caption in `--text-3`, then its groups. Each
  group is a `<details>` whose summary shows a chevron, its name and page count, and only the
  current page's group is open. The current page sits on `--raised`. Below 900 px, the bottom bar
  carries the four sections. `site/build.py` writes the sidebar, the crumbs and "On this page"
  into each page, so they work with no script; with none, the sidebar follows the page below
  900 px. In "On this page", a hairline runs beside the list and the current heading takes a
  2 px `--emph` rule.
- **Links.** A link whose text is only a file name, such as `waits.md`, shows the title of the page
  it links: `site/build.py` writes it. Links are underlined in `--control-line`, and in their own
  color on hover. Focus is a 2 px `--agent` outline.
- **Reference tables.** They scroll in their own box with the key column sticky. Below 900 px, each
  row stacks into one block: key, type and "yes" when required, then meaning, default and example.
- **Code** follows the mode: `--raised` with a `--line` edge and `--radius-card`. The theme loads
  mdBook's highlight.js for each block that names a language other than `text`, and colors it with
  text tokens only: comments in `--text-3`, keywords and TOML tables in `--agent`, strings in
  `--ok-text`, numbers in `--warn-text` and variables in `--danger-text`. `contrast.js` holds each
  of them to 4.5:1 on `--raised`. Each block's first row is 44 px, with a 36 px copy button on
  `--surface` at its right. The button shows only once the script can reach the clipboard.
  Callouts are a `--line` box on `--surface`, with no tinted fill.
- **Diagrams** are images, so each SVG keeps a copy of the Slate colors.
  `python3 site/build.py diagrams` rewrites them, and a test fails when they drift. A person's
  step is outlined in `--wait`. A chart is a mermaid fence that `site.js` draws with the view's
  `chart.js`, its source folded under it. Diagrams and charts share one style: each keeps its drawn
  size on a `--surface` card with a `--line` edge, scrolls sideways in its own box when wider than
  the page, and then shows "Scroll sideways to see the whole drawing." under it. Without a script,
  a diagram shows that line below 760 px.
- **Print.** The page prints alone: no bar, navigation, "On this page", crumbs, pager or buttons.
  Text is black on white, code wraps, a block, table or figure does not break across pages, and
  each link to another site prints its address after it.

## When to change this file

Change `DESIGN.md` and the token files in the same pull request as the code that needs the
change, and update the artifact to match. A new component, state, token or theme starts here, not
in the code. A new theme defines every token in `themes.css`, passes the contrast checks above in
both modes, and adds a card to Settings' Appearance group.
