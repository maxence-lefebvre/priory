# The web view on shadcn, with Slate as a sixth theme

This page explains how the web view's controls move to shadcn (radix base) on Tailwind v4, slice
by slice, and how Slate joins Graphite, Indigo, Ink, Parchment and Abbey as a sixth theme. The
owner chose this stack after three prototype rounds. They compared the current view, shadcn and
Untitled UI on the Tasks screen, the ask sheet and the abbot rail, in every theme, at 390 px and
1280 px, light and dark. They also chose plain dim overlays with no backdrop blur, and approved
shadcn's stock Slate palette as a theme.

Status: designed. No slice is on `main`. Every new package below waits on the owner's approval.

## Why

The web view draws every control by hand: buttons, inputs, segmented controls, radio cards and
two kinds of sheet. Each one carries its own focus, keyboard and ARIA code in
`crates/priory-core/web/components/` and its own rules in the 1,228 lines of `app.css`. Radix
primitives bring the focus traps, roving focus, portals and dismiss rules that the sheets and
radio groups already need, and they are tested on many more screens than ours. shadcn gives those
primitives as source files that we copy into the repository and own, so they stay readable and
editable like the rest of the view. Tailwind is the styling layer that shadcn's files are written
in.

## Measured before slice 1

| What | Number | How |
| --- | --- | --- |
| `dist/app.js` | 683,670 B raw, 214,026 B gzip -9 | `wc -c` and `gzip -9c` on `main` at 6f559994. The brief quoted 214,555 B from an earlier build. |
| `app.js` budget | 684,032 B (668 KiB) raw, so 362 B of headroom | `BUDGET` in `crates/priory-core/web/build.mjs` |
| `app.css` | 112,170 B raw, 20,453 B gzip -9 | served beside the bundle by `serve.rs`, fonts excluded |
| GitHub extension `dist/frame.js` | 274,522 B raw, 85,220 B gzip -9 | it imports `store.js`, `AskOption.jsx` and `Icon.jsx` from the web view |
| Prototype, current components | JS 76,044 B gzip -9 | three screens only, so smaller than the real bundle |
| Prototype, shadcn variant | JS 152,241 B gzip -9, CSS 10,736 B gzip -9 without its inlined fonts | the same three screens |
| Slate, stock, against DESIGN.md's contrast pairs | 13 of 68 pairs fail | the prototype's contrast script; the five shipped themes fail 0 |

The prototype's shadcn variant adds 76,197 B gzipped over the same screens. Weighed one by one
with React left out, that growth breaks down as follows.

| Code | Raw | Gzip -9 |
| --- | --- | --- |
| Radix Slot, RadioGroup, ToggleGroup, Toggle, Separator, with `class-variance-authority` and `clsx` | 37,504 B | 11,909 B |
| Radix Dialog alone | 51,234 B | 16,413 B |
| `vaul`, which includes Radix Dialog | 79,291 B | 23,978 B |
| All of the above in one bundle, sharing Radix internals | 105,318 B | 31,599 B |
| `tailwind-merge` | 29,353 B | 8,946 B |
| `cn`, the merge helper the prototype used | 26,015 B | 10,374 B |
| `@dnd-kit/react` with its sortable entry | 115,976 B | 36,718 B |

So `@dnd-kit/react` alone is half the prototype's growth. The controls and sheets cost about
40.5 KB gzipped, or 31,599 B plus 8,946 B for `tailwind-merge`.

## 1. One place for the theme tokens

`design/tokens/themes.css` stays the only file that holds a color or a font role. shadcn's
components read their own variable names, such as `--background`, `--primary` and `--input`. A
generated file maps each of those names onto a Priory token by reference, never by value:

```css
/* design/tokens/shadcn.css, written by design/tokens/shadcn.mjs. Do not edit. */
:root {
  --background: var(--bg);
  --foreground: var(--text);
  --card: var(--surface);
  --primary: var(--action);
  --primary-foreground: var(--on-action);
  --input: var(--control-line);
  --destructive: var(--danger-text);
  /* ...one line per shadcn variable */
}
```

The prototype copied each theme's values into a block per theme and mode. A mapping by reference
needs one block for every theme. It also needs no `.dark` class: each Priory token is already a
`light-dark()` pair, and `data-mode` sets `color-scheme` on `<html>`, so every mapped variable
follows the mode by itself.

### The map

The prototype's map, unchanged apart from the danger button and the overlay:

| shadcn variable | Priory token |
| --- | --- |
| `background`, `foreground` | `--bg`, `--text` |
| `card`, `popover`, and each `-foreground` | `--surface`, `--text` |
| `primary`, `primary-foreground` | `--action`, `--on-action` |
| `secondary`, `muted` | `--raised` |
| `secondary-foreground`, `muted-foreground` | `--text`, `--text-3` |
| `accent`, `accent-foreground` | `--action-soft`, `--action-text` |
| `destructive` | `--danger-text` |
| `destructive-fill`, `destructive-fill-foreground` (new) | `--tile-danger`, `--on-tile` |
| `border`, `input`, `ring` | `--line`, `--control-line`, `--action-text` |
| `chart-1` to `chart-5` | `--tile-live`, `--wait`, `--tile-ok`, `--tile-hold`, `--tile-muted` |
| `sidebar` and its seven siblings | `--bar`, `--text`, `--action`, `--on-action`, `--action-soft`, `--action-text`, `--line`, `--action-text` |
| `wait`, `ok`, `hold` (Priory extras) | `--wait`, `--ok-text`, `--tile-hold` |
| `scrim` (Priory extra) | `--scrim` |

shadcn's stock danger button draws white text on `destructive`. In Priory, `destructive` is the
danger text color, which is a pale rose in dark mode, so white on it fails. The danger button
takes `destructive-fill` and `destructive-fill-foreground` instead. `--on-tile` on `--tile-danger`
is a pair DESIGN.md already checks at 4.5:1 in every theme and mode.

### What the generator checks

`design/tokens/shadcn.mjs` writes `shadcn.css` from the map. With `--check`, which
`corepack pnpm web:check` runs, it fails when:

- `shadcn.css` differs from what the map gives, so the file is never edited by hand.
- A token in the map is missing from any theme block in `themes.css`.
- A theme block sets a property that is neither a color token from DESIGN.md's Theme tokens, nor
  one of the three font roles (`--font-display`, `--font-ui`, `--font-mono`), nor one of the five
  tuning tokens that DESIGN.md lets a font role carry: `--display-stretch`, `--display-weight`,
  `--count-stretch`, `--count-weight` and `--count-tracking`. Every shipped theme sets those five,
  so a check without them would fail all five themes. This is DESIGN.md rule 7, "A theme changes
  colors and the three font roles, nothing else", made into a check.

`shadcn.css` holds no theme selector, and Tailwind's theme layer holds no color value. So a new
theme, Slate included, is still one block in `themes.css` and nothing else.

### Tailwind's names and Priory's names

Tailwind v4 keeps its theme in CSS variables such as `--font-mono`, `--radius-sm` and
`--color-red-500`. Priory already uses `--font-mono`, `--radius-sm` and `--radius-md` in
`structure.css` and `themes.css`, with other values. Two rules keep the two sets apart:

1. **Prefix.** Import Tailwind with `prefix(tw)`. Its variables become `--tw-*`, and its classes
   read `tw:bg-background`. shadcn's `components.json` has a `prefix` key, so its CLI writes the
   prefixed classes. The prefix also shows at a glance which elements a slice has moved.
2. **Empty theme.** Clear Tailwind's default palette and fonts with `--color-*: initial` and
   `--font-*: initial` inside `@theme`. Then declare only Priory's names with `@theme inline`:
   each `--color-<shadcn name>` points at the mapped variable, `--font-sans` at `--font-ui`,
   `--font-heading` at `--font-display` and `--font-code` at `--font-mono`. Point `--spacing` at
   `--space-1` (4 px) and each `--radius-*` at the structure token. No class can then reach a
   stock Tailwind color such as `tw:bg-slate-500`, and no class can bring a value from outside
   `design/tokens/`.

### The build

The web view builds with esbuild, and Tailwind has no esbuild plugin. The Tailwind CLI,
`@tailwindcss/cli`, reads `crates/priory-core/web/tw.css` and writes `dist/tw.css`. Like
`dist/app.js`, the output is committed ([ADR 0004](../adr/0004-the-web-view-is-a-react-app-whose-built-bundle-is-committed.md)),
`serve.rs` embeds it, and `web:check` fails on a stale copy. `tw.css` names its sources with
`@source` and turns off automatic detection with `source(none)`, so the output depends only on
the web view's files.

Slice 1 leaves out Tailwind's preflight reset, and keeps `app.css` as the reset. Tailwind's
utilities sit in a cascade layer, and a rule outside any layer beats every layered rule, whatever
its specificity. `app.css` has no layer today, and it holds global element rules:

- `*, *::before, *::after { margin: 0; padding: 0; }` at line 16.
- The `button` reset at line 19, which sets `border: 0` and `background: none`.
- `input` at line 62 and `textarea` at line 348, which set the height, padding, border and radius.

Left unlayered, these rules would beat `tw:p-*`, `tw:m-*`, `tw:border` and `tw:h-*` on every
copied shadcn control, and the controls would draw without their padding, edge or height. So
slice 1 also moves `app.css`'s reset and element rules into `@layer base`, declared before
Tailwind's `utilities` layer with `@layer base, utilities;`. Class rules in `app.css` stay outside
any layer, so a hand-written class still wins over a utility on the same element until its slice
deletes it. The move must change nothing on screen: slice 1 takes the 390 px and 1280 px
screenshots of every demo page, in Graphite light and dark, before and after the move, and they
must match pixel for pixel.

`adapters/github/frame.css` has the same kind of rules: the `*` reset at line 6 and the `button`,
`textarea` and `input` rules at lines 9 to 11. It moves them into `@layer base` in the slice that
gives the extension its own Tailwind build (section 6), checked with the extension's frames
before and after.

A slice that moves a component deletes that component's class rules from `app.css` in the same
pull request.

## 2. Slate, a sixth theme

Slate takes shadcn's stock Slate base color, from the registry's `cssVarsV4`, as Priory tokens.
The prototype's `slate.css` maps each shadcn variable onto the token with the same role. Priory
tokens with no stock shadcn role take Slate's chart colors or the Tailwind slate ramp that Slate
is built from. Graphite stays the default.

### The 13 failing pairs

Stock Slate fails 13 of the 68 pairs DESIGN.md checks. Seven token changes fix all of them, each
to a step of the Tailwind ramp the stock value comes from, so Slate keeps its palette. Every other
token stays stock.

| Token | Mode | Stock | Proposed | Pair it fixes | Before | After | Needs |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `--warn-text` | light | amber-500 `oklch(0.769 0.188 70.08)` | amber-700 `oklch(0.555 0.163 48.998)` | on `--bg` and on `--surface` | 2.15:1 | 5.05:1 | 4.5:1 |
| `--ok-text` | light | teal-600 `oklch(0.6 0.118 184.704)` | teal-700 `oklch(0.511 0.096 186.391)` | on `--bg` and on `--surface` | 3.66:1 | 5.39:1 | 4.5:1 |
| `--badge` | light | orange-600 `oklch(0.646 0.222 41.116)` | orange-700 `oklch(0.553 0.195 38.402)` | `--on-badge` on it | 3.43:1 | 5.00:1 | 4.5:1 |
| `--control-line` | light | slate-200 `oklch(0.929 0.013 255.508)` | slate-500 `oklch(0.554 0.046 257.417)` | on `--bg` and on `--surface` | 1.23:1 | 4.77:1 | 3:1 |
| `--control-line` | dark | white at 15% | slate-500 `oklch(0.554 0.046 257.417)` | on `--bg` | 1.44:1 | 4.23:1 | 3:1 |
| | | | | on `--surface` | 1.56:1 | 3.74:1 | 3:1 |
| `--on-emph-2` | dark | the stock `ring`, `oklch(0.551 0.027 264.364)` | slate-600 `oklch(0.446 0.043 257.281)` | on `--emph` | 3.93:1 | 6.14:1 | 4.5:1 |
| `--tile-danger` | dark | red-400 `oklch(0.704 0.191 22.216)` | red-700 `oklch(0.505 0.213 27.518)` | `--on-tile` (white) on it, the danger button | 2.76:1 | 6.13:1 | 4.5:1 |
| `--term-blue` | both | blue-700 `oklch(0.488 0.243 264.376)` | blue-400 `oklch(0.707 0.165 254.624)` | on `--term-bg`, light and dark | 2.96:1 | 7.65:1 | 4.5:1 |

With these values, Slate fails 0 of 68 pairs in light and dark. The check reused the prototype's
contrast code unchanged: it parses `oklch()`, composites alpha over the ground, and computes the
WCAG 2 ratio for DESIGN.md's pairs. The Slate slice adds the same check for every theme to
`web:check`, so a later change to any theme fails the build when a pair drops below its minimum.

Three notes on the choices:

- **The field edge.** shadcn's stock `input` is as faint as its `border`, a hairline. DESIGN.md
  requires a control's edge to reach 3:1, since `--line` is never the only edge of a control.
  Slate-500 is already Slate's `--text-3`, so the fix brings in no new color.
- **The badge.** Only `--badge` darkens. `--wait` and `--count` keep the stock orange-600, which
  already passes its 3:1 pairs, so the ask count keeps Slate's stock color.
- **Danger in dark mode.** `--tile-danger` darkens, and `--danger-text` keeps the stock red-400,
  which passes as text on the dark ground.

### Slate's tokens

The block the Slate slice adds to `themes.css`. The seven changed lines end in `fixed`. The block
sets the five font tuning tokens itself, with Graphite's values, as every shipped theme does. Left
out, Slate would still take Graphite's values, since Graphite's block also matches `:root`, but it
would then depend on Graphite's block for part of its type.

```css
[data-theme="slate"] {
  --font-display: ui-sans-serif, system-ui, sans-serif, "Apple Color Emoji", "Segoe UI Emoji", "Segoe UI Symbol", "Noto Color Emoji";
  --font-ui: ui-sans-serif, system-ui, sans-serif, "Apple Color Emoji", "Segoe UI Emoji", "Segoe UI Symbol", "Noto Color Emoji";
  --font-mono: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, "Liberation Mono", "Courier New", monospace;
  --display-stretch: 100%; --count-stretch: 100%; --count-weight: 600; --count-tracking: 0px; --display-weight: 600;

  --bg:           light-dark(oklch(1 0 0), oklch(0.129 0.042 264.695));
  --surface:      light-dark(oklch(1 0 0), oklch(0.208 0.042 265.755));
  --raised:       light-dark(oklch(0.968 0.007 247.896), oklch(0.279 0.041 260.031));
  --line:         light-dark(oklch(0.929 0.013 255.508), oklch(1 0 0 / 10%));
  --control-line: light-dark(oklch(0.554 0.046 257.417), oklch(0.554 0.046 257.417)); /* fixed */
  --bar:          light-dark(oklch(0.984 0.003 247.858), oklch(0.208 0.042 265.755));
  --text:         light-dark(oklch(0.129 0.042 264.695), oklch(0.984 0.003 247.858));
  --text-2:       light-dark(oklch(0.446 0.043 257.281), oklch(0.869 0.022 252.894));
  --text-3:       light-dark(oklch(0.554 0.046 257.417), oklch(0.704 0.04 256.788));
  --emph:         light-dark(oklch(0.208 0.042 265.755), oklch(0.929 0.013 255.508));
  --on-emph:      light-dark(oklch(0.984 0.003 247.858), oklch(0.208 0.042 265.755));
  --on-emph-2:    light-dark(oklch(0.704 0.04 256.788), oklch(0.446 0.043 257.281)); /* fixed */
  --action:       light-dark(oklch(0.208 0.042 265.755), oklch(0.929 0.013 255.508));
  --on-action:    light-dark(oklch(0.984 0.003 247.858), oklch(0.208 0.042 265.755));
  --action-soft:  light-dark(oklch(0.968 0.007 247.896), oklch(0.279 0.041 260.031));
  --action-text:  light-dark(oklch(0.208 0.042 265.755), oklch(0.984 0.003 247.858));
  --wait:         light-dark(oklch(0.646 0.222 41.116), oklch(0.769 0.188 70.08));
  --on-wait:      light-dark(oklch(0.984 0.003 247.858), oklch(0.208 0.042 265.755));
  --count:        light-dark(oklch(0.646 0.222 41.116), oklch(0.769 0.188 70.08));
  --badge:        light-dark(oklch(0.553 0.195 38.402), oklch(0.769 0.188 70.08)); /* fixed */
  --on-badge:     light-dark(oklch(0.984 0.003 247.858), oklch(0.208 0.042 265.755));
  --tile-live:    light-dark(oklch(0.208 0.042 265.755), oklch(0.929 0.013 255.508));
  --tile-warn:    light-dark(oklch(0.769 0.188 70.08), oklch(0.769 0.188 70.08));
  --tile-danger:  light-dark(oklch(0.577 0.245 27.325), oklch(0.505 0.213 27.518)); /* fixed */
  --tile-ok:      light-dark(oklch(0.6 0.118 184.704), oklch(0.696 0.17 162.48));
  --tile-hold:    light-dark(oklch(0.627 0.265 303.9), oklch(0.627 0.265 303.9));
  --tile-muted:   light-dark(oklch(0.704 0.04 256.788), oklch(0.551 0.027 264.364));
  --on-tile:      light-dark(oklch(0.984 0.003 247.858), oklch(0.984 0.003 247.858));
  --on-tile-live: light-dark(oklch(0.984 0.003 247.858), oklch(0.208 0.042 265.755));
  --warn-text:    light-dark(oklch(0.555 0.163 48.998), oklch(0.769 0.188 70.08)); /* fixed */
  --danger-text:  light-dark(oklch(0.577 0.245 27.325), oklch(0.704 0.191 22.216));
  --ok-text:      light-dark(oklch(0.511 0.096 186.391), oklch(0.696 0.17 162.48)); /* fixed */
  --term-bg:      light-dark(oklch(0.129 0.042 264.695), oklch(0.129 0.042 264.695));
  --term-fg:      light-dark(oklch(0.984 0.003 247.858), oklch(0.984 0.003 247.858));
  --term-dim:     light-dark(oklch(0.704 0.04 256.788), oklch(0.704 0.04 256.788));
  --term-black:   light-dark(oklch(0.704 0.04 256.788), oklch(0.704 0.04 256.788));
  --term-red:     light-dark(oklch(0.704 0.191 22.216), oklch(0.704 0.191 22.216));
  --term-green:   light-dark(oklch(0.696 0.17 162.48), oklch(0.696 0.17 162.48));
  --term-yellow:  light-dark(oklch(0.769 0.188 70.08), oklch(0.769 0.188 70.08));
  --term-blue:    light-dark(oklch(0.707 0.165 254.624), oklch(0.707 0.165 254.624)); /* fixed */
  --term-magenta: light-dark(oklch(0.627 0.265 303.9), oklch(0.627 0.265 303.9));
  --term-cyan:    light-dark(oklch(0.6 0.118 184.704), oklch(0.6 0.118 184.704));
  --term-white:   light-dark(oklch(0.929 0.013 255.508), oklch(0.929 0.013 255.508));
  --scrim:        light-dark(rgb(12 12 12 / 0.40), rgb(0 0 0 / 0.64));
}
```

Slate's font roles are Tailwind's default stacks, which shadcn uses when it sets no font. They
draw the platform's own faces, so Slate needs no `woff2` file and works on a factory with no
internet. They are also the one theme whose type changes from one machine to the next.

This changes a DESIGN.md rule, and the owner decides it. DESIGN.md's Fonts bullet says to ship
every family's `woff2` files with the daemon and serve them from the view. Slate would be the first
theme that ships no font file. The other choice keeps the rule: give Slate one of the eight
shipped families, such as Instrument Sans, and accept that Slate's type then differs from stock
shadcn. The
prototype's stock overlay was black at 10%. The block above gives Slate Graphite's `--scrim`
instead, because DESIGN.md's scrim "dims and disables everything behind it" and 10% barely dims.
See the open questions.

### The DESIGN.md text the Slate slice adds

The Slate slice changes `DESIGN.md` in the same pull request. This note proposes the text and does
not change `DESIGN.md` itself.

- In "Structure and themes", the opening sentence lists "six themes: Graphite (the default),
  Indigo, Ink, Parchment, Abbey and Slate".
- `data-theme` accepts `slate`.
- A new row in the Themes table:

  | Theme | Character | Display / UI / mono | Action | Waits on a person | Emphasis |
  | --- | --- | --- | --- | --- | --- |
  | Slate | shadcn's stock Slate. Cool blue-grey grounds, slate ink actions and one orange for what waits on you. | the platform's sans / the platform's sans / the platform's mono | slate ink | orange | slate ink |

- A new bullet beside "Amber marks only what waits on a person": "**Orange marks only what waits
  on a person.** In Slate, `--wait` and `--count` are orange-600 light and amber-500 dark. The
  Desk badge takes the darker orange-700 in light mode, so its white count reads at 4.5:1."
- If the owner accepts the font rule change below, the Fonts bullet adds: "Slate uses the
  platform's own faces and loads no font."
- The Appearance screen lists Slate's card last: Graphite, Indigo, Ink, Parchment, Abbey, Slate.

## 3. Overlays

No overlay blurs what is behind it. The prototype dropped the `backdrop-blur-xs` class from
shadcn's Sheet and Drawer, and the owner kept that choice. Each overlay in the copied components
takes `tw:bg-scrim`, which is `--scrim`, in place of the stock `bg-black/10`.

The overlay slice adds this rule to DESIGN.md's Principles, and the same text under Motion:

> **Overlays dim, they never blur.** A sheet, drawer or dialog sits over `--scrim` alone. No
> `backdrop-filter`, and no `backdrop-blur` class, anywhere in the view or the GitHub extension.

`web:check` enforces it with a search of the web view's sources, `app.css` and `dist/tw.css` for
`backdrop-filter` and `backdrop-blur`. `github:check` runs the same search on the extension's
sources, `frame.css` and its own built CSS, since the rule covers the extension too.

## 4. Slices

Each slice ships alone: it passes the five Verify commands, keeps every page drawn as it was apart
from the change it names, and has its own screenshots at 390 px and 1280 px. The budgets are
ceilings on growth, measured with `gzip -9` on `dist/app.js`, and taken from the weights above.
Each slice raises `BUDGET` in `build.mjs` by its measured raw growth, with a comment line as the
file does today.

| # | Slice | Packages it adds | `app.js` gzip growth, at most | CSS gzip growth, at most |
| --- | --- | --- | --- | --- |
| 1 | Tooling and the generated variables | `tailwindcss`, `@tailwindcss/cli` (dev) | 0 B | 4,000 B for `dist/tw.css` |
| 2 | Slate as a theme | none | 500 B | 1,800 B for `themes.css` |
| 3 | Leaf controls, the first panel | `radix-ui`, `class-variance-authority`, `clsx`, `tailwind-merge` | 22,000 B | 3,000 B |
| 3b | Leaf controls, each later panel | none | 3,000 B each | 1,500 B each, less as `app.css` shrinks |
| 4 | The ask sheet and Add on Sheet and Drawer | `vaul` | 21,000 B | 2,000 B |

All slices together stay under 275,000 B gzipped for `app.js`, against 214,026 B today, or about
61 KB of growth. The prototype grew 76 KB, and 36.7 KB of that was `@dnd-kit/react`, which no
slice adds.

### Slice 1: tooling and the generated variables

- Add `tailwindcss` and `@tailwindcss/cli` as dev dependencies of the web view package.
- Add `design/tokens/shadcn.mjs`, `design/tokens/shadcn.css` and its `--check`.
- Add `crates/priory-core/web/tw.css`, with the prefix and the cleared theme, and build it into
  the committed `dist/tw.css` from `web:build`. Serve it from `serve.rs`, and link it from
  `index.html` before `app.css`.
- Move `app.css`'s reset and element rules into `@layer base`, with screenshots before and after
  that match, as section 1 says.
- Add `components.json`, set to the radix base, no TypeScript, the `tw` prefix and our paths.
- No component changes, so every page draws as it does today. Check it with
  `scripts/demo/refresh.mjs` and the screenshots.

### Slice 2: Slate as a theme

- Add Slate's block to `themes.css`, and its card to the Appearance screen.
- Change DESIGN.md as section 2 says, and add the contrast check for every theme to `web:check`.
- This slice needs no shadcn component. It can ship before slice 1 if the owner wants Slate first.

### Slice 3: leaf controls, one panel at a time

The first pull request adds `cn()`, a three-line helper over `clsx` and `tailwind-merge`. Each
pull request moves one panel's buttons, inputs, textareas, segmented controls, radio cards
and badges to the copied shadcn components, restyled to DESIGN.md's sizes: `--control` and
`--control-fine` heights, `--radius-md`, and the type roles. It deletes that panel's control
rules from `app.css`. The order runs from the panel with the most controls and the least live
data to the panels a person answers from:

1. Settings and Appearance: the mode's segmented control becomes a Toggle group, and the theme
   cards become a Radio group.
2. Runbooks.
3. Queue and Tasks, with their facet chips and saved views.
4. Asks and the Desk, `AskOption.jsx` last, because the GitHub extension imports it (section 6).

Radix's `RadioGroup` and `ToggleGroup` give the roving focus and arrow keys that DESIGN.md's
Accessibility section asks for. A recommended option keeps its `--recommended` outline and stays
filled only while armed, as DESIGN.md says.

### Slice 4: Sheet and Drawer for the ask sheet and Add

- Below 600 px, the answer sheet and Add rise from the bottom edge as a `vaul` Drawer. From 600 px,
  they open as a Radix Dialog drawn as DESIGN.md's sheet.
- Motion follows DESIGN.md's Motion table: `--dur-3` and `--ease-out` to open on a phone, `--dur-2`
  and `--ease-in` to close, and zero under `prefers-reduced-motion`. The CSS sets vaul's
  transition with these tokens, since vaul's default is 500 ms.
- A swipe down only closes the drawer. It never answers, so rule 8 holds. A closed sheet keeps its
  draft, as today.
- `KeysSheet.jsx` and the task page's confirm sheet move in the same slice, since they share the
  modal code that this slice deletes.

`tw-animate-css` is not proposed. Two transitions written with the motion tokens replace its
classes.

### What stays hand-written

These parts have no shadcn counterpart, or one that would draw less than they do:

- The terminal pane and its `--term-*` colours.
- The trace waterfall and run blocks.
- The batch lane graph and the workflow grid.
- The Costs and Flows charts.
- State tiles and the stroke icons in `Icon.jsx`, which already inline Lucide's SVGs.
- Markdown rendering, which stays sanitized text (rule 9).
- The abbot rail, with its own drag in `RailAbbots.jsx`: a 150 ms hold, then a move, and keyboard
  reordering.

### Where `@dnd-kit/react` would enter

No slice adds it. The rail's drag is 0 bytes of package code, and `@dnd-kit/react` costs
36,718 B gzipped, more than every Radix primitive above together. It would enter only when a
second list needs reordering, such as saved views or a workflow's steps. Then one library would
replace two hand-written drags, and that pull request would move the rail onto it as well.

## 5. Bundle size

| | Today | Prototype, shadcn | Ceiling after slice 4 |
| --- | --- | --- | --- |
| `app.js`, gzip -9 | 214,026 B | 152,241 B for three screens, +76,197 B over those screens today | 275,000 B |
| `app.css` and `dist/tw.css`, gzip -9 | 20,453 B | 10,736 B for three screens | 34,000 B, falling as `app.css` loses each moved panel |
| `frame.js`, gzip -9 | 85,220 B | not built | 111,000 B |

`react-dom` was 206 KB minified in every prototype variant, so React itself does not change. The
ceiling leaves about 20 KB above the weighed 40.5 KB of packages for each slice's own code. The
ceiling for `frame.js` is today's size plus the leaf set and `tailwind-merge`.

## 6. The GitHub extension

`adapters/github/frame.jsx` imports `store.js`, `AskOption.jsx` and `Icon.jsx` from the web view,
and its frames load `vendor/structure.css`, `vendor/themes.css` and `frame.css`, never `app.css`.

- Slices 1 and 2 change nothing for the extension. Slate reaches it through `vendor/themes.css`.
- Slice 3 leaves `AskOption.jsx` for last. When it moves, the extension needs the Tailwind classes
  that the component uses. The extension then gets its own Tailwind input,
  `adapters/github/tw.css`, with sources limited to `frame.jsx` and the web view components it
  imports. The same pull request moves `frame.css`'s reset and element rules into `@layer base`,
  as section 1 says. Its output joins `dist/` and the stale check in `github:check`. The frames are their own
  documents, so the classes cannot leak into GitHub's page.
- `frame.js` grows by the leaf set and `tailwind-merge`, at most 25,000 B gzipped.
- `Icon.jsx` stays as it is. `store.js` has no UI.

## 7. Dependencies to approve

Read from the npm registry on 2026-12-22: each package's latest version, its license, and that
version's release date from `npm view <package> time`. The first slice needs the two packages
marked yes. No package is added until the owner approves it.

| Package | License | Latest | Released | Slice 1 | Why |
| --- | --- | --- | --- | --- | --- |
| `tailwindcss` | MIT | 4.3.5 | 2026-11-06 | yes | The styling layer that shadcn's components are written in. Dev dependency: its output is the committed `dist/tw.css`. |
| `@tailwindcss/cli` | MIT | 4.3.5 | 2026-11-06 | yes | Builds `dist/tw.css` beside esbuild, which has no Tailwind plugin. It brings `lightningcss` 1.33.0 (MPL-2.0, 2026-07-20) and `@tailwindcss/oxide` 4.3.5 (MIT), both build time only. Nothing from them ships to a browser. |
| `radix-ui` | MIT | 1.9.1 | 2026-12-17 | no, slice 3 | The primitives under shadcn's radix base: Slot, RadioGroup, ToggleGroup, Toggle and Separator in slice 3, Dialog in slice 4. One package, as shadcn's CLI writes `import { ... } from "radix-ui"`. |
| `class-variance-authority` | Apache-2.0 | 0.7.1 | 2024-11-26 | no, slice 3 | The variant tables in shadcn's Button, Badge and Toggle. 535 B gzipped with `clsx`. |
| `clsx` | MIT | 2.1.1 | 2024-04-23 | no, slice 3 | Joins class names in `cn()`. |
| `tailwind-merge` | MIT | 3.7.3 | 2026-12-01 | no, slice 3 | Lets a caller's class override a component's own class in `cn()`. 8,946 B gzipped. |
| `vaul` | MIT | 1.1.2 | 2024-12-14 | no, slice 4 | The phone drawer: drag to close, and a snap that follows the keyboard. It depends on `@radix-ui/react-dialog`. |

Considered and not proposed:

| Package | License | Latest | Released | Why not |
| --- | --- | --- | --- | --- |
| `@tailwindcss/vite` | MIT | 4.3.5 | 2026-11-06 | The app builds with esbuild. Storybook links the built `dist/tw.css`. |
| `lucide-react` | ISC | 1.95.0 | 2026-12-22 | `Icon.jsx` already inlines the Lucide SVGs the view uses. The copied components take their icons from `Icon.jsx`. |
| `tw-animate-css` | MIT | 1.5.0 | 2026-12-15 | Two transitions written with DESIGN.md's motion tokens replace it. |
| `cn` | MIT | 0.5.2 | 2026-11-02 | The prototype's merge helper. At 10,374 B gzipped it is heavier than `clsx` with `tailwind-merge`. |
| `@dnd-kit/react` | MIT | 0.5.4 | 2026-12-12 | See section 4: 36,718 B gzipped, for one list the rail already reorders. |
| `shadcn` | MIT | 4.24.1 | 2026-12-04 | The CLI that copies components. Run it with `corepack pnpm dlx` when a slice copies a component. It is never installed. |

## Risks

- **`light-dark()` inside Tailwind's opacity classes.** Classes such as `tw:bg-destructive/10` use
  `color-mix()` on a variable that holds `light-dark()`. The prototype drew them in every theme,
  but only in one Chromium. Slice 1 checks one such class in Chromium, Firefox and Safari before
  slice 3 relies on it.
- **The `tw` prefix.** Slice 1 confirms that the prefix renames Tailwind's theme variables as well
  as its classes, so `--tw-radius-sm` and Priory's `--radius-sm` never meet. shadcn's CLI writes
  prefixed classes, but a component copied by hand from the docs would not have them. The generator's check can search for unprefixed classes in
  `components/ui/`.
- **`vaul`'s last release is two years old.** If it stops working with a React release, Radix
  Dialog alone can draw the phone sheet without drag to close, for 7,565 B less gzipped. Slice 4
  keeps the sheet behind one component so that swap touches one file.
- **System fonts in Slate.** Slate draws a different face on each platform, and a server without a
  sans face can fall back to a monospace one. The Slate slice's screenshots need a sans fontconfig,
  as the prototype's did.
- **The budgets come from a three-screen prototype.** The weights above are exact for the
  packages, but a panel's own code is an estimate. Each slice measures its growth and states it in
  its pull request.

## Open questions

1. Should Slate keep shadcn's stock overlay, black at 10%, or take Graphite's `--scrim` as
   proposed?
2. Should Slate ship before the tooling? Slice 2 needs no shadcn code.
3. Is the `tw:` prefix acceptable in the markup, or should Priory rename its `--font-*` and
   `--radius-*` tokens so Tailwind can run unprefixed? The rename touches every CSS file and the
   extension's.
4. Should Slate draw the platform's own faces, which changes DESIGN.md's rule to ship every
   theme's `woff2` files, or take one of the eight shipped families?

## Later slices

- [ ] 1. Tooling and the generated variables. Not built.
- [ ] 2. Slate as a theme. Not built.
- [ ] 3. Leaf controls, one panel at a time. Not built.
- [ ] 4. Sheet and Drawer for the ask sheet and Add. Not built.
