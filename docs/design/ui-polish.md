# A polish round for the web view

The web view should feel as finished as the tools its users read all day, such as GitHub and
Linear. Those products differ from a working prototype in the parts nobody designs on purpose:
what a page shows while it loads or fails, whether two pages use the same title size, whether a
table's columns fit their content. This note audits the web view against that bar, ranks what it
finds by what each finding costs the person who runs a factory, and splits the fixes into slices.
Each slice applies its own edits to [DESIGN.md](../../DESIGN.md).

Status: partly built. Slice 1, frame first, is on `main`: the frame draws at once, and each page
loads and fails in its own region. Slice 4, page titles, is on `main`: every page title takes
`--type-page`. Slices 2, 3 and 5 to 11 are not built.

## How it was measured

The demo (`scripts/demo/serve.sh`) served every page, shot at 1440 and 390 px in Graphite light.
A second, unseeded factory gave the empty states. The loading, error and stale states came from
the same demo with every `/api/` request held, answered 503, or answered 503 after a first good
load. `scripts/demo/audit.mjs` prints the numbers below. Every slice reruns it to show its change:

```sh
PLAYWRIGHT=/path/to/playwright-core/index.mjs WEB=crates/priory-core/web node scripts/demo/audit.mjs [CHROMIUM]
```

| Measure on `main` | Today |
| ----------------- | ----- |
| Type declarations in `app.css` with a literal size, not a `--type-*` token | 75 of 221 |
| Sizes off DESIGN.md's type scale | 10, 10.5, 11.5, 13.5 and 24 px |
| Spacing px values off the 4 px grid | 217 of 469 |
| `border-radius` forms, where DESIGN.md names 5 tokens | 9 |
| `:hover` rules | 4 |
| Skeleton rules, where DESIGN.md asks for one on Costs | 0 (on every page after slice 1) |
| Page title sizes across 17 pages | 3 at 1440 px (22, 24, 34), 2 at 390 px (22, 34) |
| Control heights across the pages | 6 at 1440 px (24, 28, 32, 34, 38, 44), 6 at 390 px (24, 34, 36, 38, 44, 54) |
| Text width of a wide list page | 687 to 1367 px |
| Pages whose error or first load keeps the tab bar or rail | 0 of 7 tried (7 of 7 after slice 1) |

Some things already meet the bar and stay: `app.css` holds no literal color, every focusable
element takes the focus ring, every animation stops under reduced motion, and every list answers
the keyboard.

## Findings, ranked

Ranked by cost to the person: first what stops them from acting, then what misleads them, then
what slows them, then what only looks unfinished.

| # | Finding | Cost | Fix | Slice |
| - | ------- | ---- | --- | ----- |
| 1 | An error or a first load blanks the frame, and every page reports the Desk's request | Stops | Draw the frame first; each page loads and fails on its own | 1 |
| 2 | The stale strip repeats the top bar and names the Desk's endpoint and a status code | Misleads | The strip in plain words with the data's age | 2 |
| 3 | The Terminal page's tab bar floats under its rows, and its wide drawer talks about asks | Stops | Pin the tab bar; give the drawer its own empty text | 3 |
| 4 | Page titles take 3 sizes, one of them off the scale; a third of type sizes are literals | Looks | A `--type-page` token; every size through a token | 4, 5 |
| 5 | Controls take 6 heights at each width, 3 of them on no token | Slows | `--control-fine`, `--chip` and `--control` only | 6 |
| 6 | Table columns ignore their content | Slows | Short columns fit their content; one column takes the slack | 7 |
| 7 | Rows, chips and buttons give no feedback under a pointer | Slows | Hover fills under `(hover: hover)` | 8 |
| 8 | Empty states are one grey sentence under chips that filter nothing | Slows | Icon, title, sentence and the action that fills the list | 9 |
| 9 | Spacing and radii leave the 4 px grid and the 5 radius tokens | Looks | Move every value to a token, then check it in CI | 10 |
| 10 | Wide pages set their text width three ways | Looks | One rule for list, table and detail widths | 11 |

### 1. Errors and first loads blank the frame

![Costs on a phone while the daemon answers 503: a strip, one sentence, no title, no tab bar](../images/web-view-polish-error-390.png)

On Costs, Tasks, Runs and every other page tried, a failed first load shows a "Reconnecting:
/api/desk answered 503." strip and "Could not load the desk", with no title, no tab bar and no
rail. A slow one shows only "Loading the desk…".

![Costs on a phone while loading: a blank page that says Loading the desk](../images/web-view-polish-loading-390.png)

The person cannot leave the page, does not see which page they are on, and reads about a page they
did not open. The strip and the sentence also disagree: one says reconnecting, the other says it
could not load. DESIGN.md asks for this ("until the first listing arrives, the frame says Loading
the desk…"), so the fix starts there.

**Fix.** Draw the top bar, tab bar and rail at once, from what the device kept or with no counts.
Each page shows its own loading and error state in its own region: "Could not load costs", why in
plain words, Retry and Open the Desk. Put the endpoint and status in a quieter detail line. After
300 ms of loading, draw skeleton blocks in the page's own shape, on `--raised`.

### 2. The stale strip names the Desk's endpoint

![Tasks after the daemon stops: reconnecting in the top bar and a strip that names an endpoint](../images/web-view-polish-stale-390.png)

After a good load, a lost daemon puts "reconnecting" in the top bar and "Reconnecting:
/api/desk answered 503. Last update just now." under it, with Retry. The top bar's word is what
DESIGN.md asks for: a lost connection shows a dot and "reconnecting". The strip repeats that word,
and on Tasks it names the Desk's endpoint and a status code instead of saying how old the rows are.

**Fix.** The strip says "Offline. These tasks are from 2 min ago." and Retry. The age counts up.
The top bar keeps its "reconnecting", as DESIGN.md says.

### 3. The Terminal page on a phone and a wide screen

![Terminal on a phone with the tab bar right under its only row](../images/web-view-polish-terminal-390.png)

On a phone the tab bar sits under the last row instead of the bottom edge. Its row's dot sits left
of the gutter. On a wide screen the empty drawer says "Select an ask to read it here."

![Terminal at 1440 px with an empty drawer that talks about asks](../images/web-view-polish-terminal-1440.png)

**Fix.** Pin the tab bar as every other page does. Make each row a full-width link at the gutter,
with the task's title first and its key, state and age under it. The empty drawer says "Select a
running task to watch its terminal here."

### 4. Page titles and type sizes

![Three phone page heads: Asks at 22 px, Appearance at 34 px, Page not found at 22 px](../images/web-view-polish-titles-390.png)

On a wide screen, most list pages title themselves at 24 px; detail pages, Journals, Memories,
More and Page not found at 22 px; Appearance and Notifications at 34 px (`--type-screen`). 24 px
is on no scale. Under the titles, 75 of 221 type
declarations write a literal size, and 13.5 px, 11.5 px, 10.5 px and 10 px are off the scale.
DESIGN.md says "never write a literal color, typeface, size or radius in a component rule".

**Fix.** Add `--type-page` (22 / 28, display role) for every page title at every width, and keep
`--type-screen` for nothing or retire it. Then, after `--type-page` lands, move every other
literal size to its nearest token.

### 5. Control heights

Controls take 6 heights at each width: 24, 28, 32, 34, 38 and 44 px on a wide screen, and 24, 34,
36, 38, 44 and 54 px on a phone. DESIGN.md names four of them: a chevron button (24 px),
`--control-fine` (32 px), `--chip` (34 px) and `--control` (44 px). The rest are strays: the
Desk's task act buttons (28 px), the Reports pick segments (36 and 38 px) and Appearance's mode
segments (38 px). On Tasks at 1440 px, the search box is 34 px and the facet chips under it 32 px.

**Fix.** Every button, select and segment takes `--control-fine` on a fine pointer and `--control`
on a coarse one; chips keep `--chip`. A row of controls shares one height. A smaller visual keeps a
hit area of the right height.

### 6. Tables

![Runs at 1440 px: the Step column takes 450 px for words of at most 9 characters](../images/web-view-polish-runs-1440.png)

On Runs the Step column takes 450 px for "implement", so the eye crosses a gap to read the agent.
On Queue's Up next on a phone, "now, when a runner has room" wraps over 4 lines in a narrow first column.
On Tasks, a row whose workflow and step share a name reads "implement implement".

![Queue on a phone: the Up next column wraps its text over four lines](../images/web-view-polish-queue-390.png)

**Fix.** Short columns (state, ids, keys, numbers, ages) fit their content with `width: 1%` and no
wrap. One text column per table takes the slack. Up next drops to two lines: when, then what. A
step that repeats its workflow's name shows once.

### 7. Hover

`app.css` holds 4 `:hover` rules, for a facet menu, the key hints, the move menu and the terminal
menu. Rows, saved views, chips, buttons and rail items do not change under a pointer, so a desktop
user cannot tell what is clickable before clicking.

**Fix.** Under `@media (hover: hover)`, a row, chip or secondary button under the pointer takes
`--action-soft`; a primary button darkens by one step. Phones keep the pressed state only.

### 8. Empty states

![Tasks in a new factory: zero counts on every chip and one sentence](../images/web-view-polish-empty-390.png)

Every empty list shows one grey sentence at the top, under saved views that all read 0 and facet
chips that filter nothing. The sentence often names the fix ("Add one with the + button, or run
`priory add`."), but nothing on the page does it.

**Fix.** While a list is empty and no facet is set, hide the facet chips. Show the panel's icon, a
title ("No active tasks"), the sentence, and the one action as a button. A CLI command stays as a
line under it.

### 9. Spacing and radii

217 of 469 spacing values in `app.css` are off the 4 px grid. Some are hairline offsets (1 or 2 px)
that stay; most are 6, 10 and 14 px paddings that sit between two tokens. `border-radius` takes 9
forms, among them `calc(var(--radius-md) - 3px)` three times, `1px` and `50%`.

**Fix.** Move every spacing value to a `--space-*` token or a named hairline offset, and every
radius to a radius token. Then add a check to `corepack pnpm web:check` that fails on a literal
spacing value or radius in `app.css`, so the count stays at zero.

### 10. Widths of wide pages

![The Desk at 1440 px: three banners of different shapes above the list](../images/web-view-polish-desk-1440.png)

The text of a wide list page spans 687 px (Asks, the Desk) to 1367 px (Queue, More). Inbox and
Journals stop at 960 px, while Reports and More run the full width. Banners on the Desk take three
shapes: a card with a button, a bordered row with a button, and a bordered row without one.

**Fix.** Lists with a drawer keep their split. Tables take the full width. Every other page,
More included, stops at 960 px against the rail. The Desk's banners share one shape: icon, text,
then at most one button on the right.

## Proposed DESIGN.md edits

Each edit lands with the slice that needs it.

1. **Empty, loading and error states** (slice 1): replace "until the first listing arrives, the
   frame says Loading the desk…" with "the frame draws at once; each page loads and fails in its
   own region". Extend skeletons from Costs to every page, in the page's shape, after 300 ms.
   Errors name the page ("Could not load costs") and keep the endpoint and status for a detail
   line.
2. **Panel chrome** (slice 2): the stale strip reads "Offline. These tasks are from 2 min ago."
   The top bar's "reconnecting" stays as it is.
3. **Type scale** (slice 4): add `--type-page`, 22 / 28, display role, "every page title". Retire
   `--type-screen` or limit it to nothing.
4. **Buttons and inputs** (slice 6): "every button, select and segment is `--control-fine` or
   `--control` tall, chips are `--chip`, and a row of controls shares one height; a smaller visual
   keeps that hit area".
5. **Reports and tables** (slice 7): "short columns fit their content and never wrap; one text
   column takes the slack".
6. **Motion and states** (slice 8): add a hover state for rows, chips and buttons under
   `(hover: hover)`.
7. **Empty states** (slice 9): add the icon, title and action, and hide facet chips on an empty,
   unfiltered list.
8. **Layout, page width** (slice 11): name which pages stop at 960 px.

## Design artifact

The [web view polish boards](https://claude.ai/artifact/NZ6V2p936PqzyedJGbjjrn) show the top six
fixes before and after, at 390 and 1440 px in Graphite light: errors and loading, stale data, the
Terminal page, titles and control heights, empty states, and the Runs table. The artifact is
private until its owner shares it.

## Decisions

- **Fix the states before the looks.** Slices 1 to 3 change what a person can do; slices 4 to 11
  change how the view looks. The first three ship first.
- **Tokens, not new values.** Every fix uses a token DESIGN.md already has, except `--type-page`.
  No theme changes.
- **A check keeps each count at zero.** A cleanup without a check drifts back, so slices 5 and 10
  each add one to `web:check`.

## Open questions

1. **May the frame draw before the Desk's first listing?** The Desk count and the Answer capsule
   need it. Recommendation: draw the frame with no count, and the capsule once the listing
   arrives.
2. **Skeletons on every page, or only on Costs?** DESIGN.md chose Costs alone. Recommendation:
   every page, since the first load on a phone over a tunnel takes seconds.
3. **Does hover break "phone first"?** Recommendation: no. It only adds a state under
   `(hover: hover)`, and phones keep what they have.
4. **What happens to `--type-screen`?** Recommendation: retire it, so Appearance and
   Notifications title themselves as every other page does.

## Later slices

Each slice is one pull request that changes `DESIGN.md` and the code together, after a person
reviews the boards.

1. Built. Frame first: the frame draws at once, each page loads and fails in its own region,
   with skeletons and page-named errors.
2. Not built. Stale strip: one signal in plain words with the data's age.
3. Not built. Terminal page: the pinned tab bar, full-width rows, and the drawer's empty text.
4. Built. Page titles: `--type-page` on every page title. `audit.mjs` reads one title size at
   1440 and 390 px, and `titles.test.js` fails on a page title rule that sets its own size.
5. Not built. Type tokens, after slice 4: every literal size other than a page title moved to a
   token, and a check that fails on a new one.
6. Not built. Control heights: `--control-fine`, `--chip` and `--control` only, one height per row.
7. Not built. Tables: column widths on Runs, Tasks, Queue and Costs, and the repeated step name.
8. Not built. Hover states for rows, chips and buttons.
9. Not built. Empty states: icon, title, action, and no facet chips on an empty list.
10. Not built. Spacing and radii: every value on a token, and a check that fails on a new literal.
11. Not built. Page widths: one rule, and the Desk's banners in one shape.
