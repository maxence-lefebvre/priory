# The web view on shadcn, with Slate as a sixth theme

This page explains how the web view's controls move to shadcn (radix base) on Tailwind v4, slice
by slice, and how Slate joins Graphite, Indigo, Ink, Parchment and Abbey as a sixth theme. The
owner chose this stack after three prototype rounds. They compared the current view, shadcn and
Untitled UI on the Tasks screen, the ask sheet and the abbot rail, in every theme, at 390 px and
1280 px, light and dark. They also chose plain dim overlays with no backdrop blur, and approved
shadcn's stock Slate palette as a theme.

Status: slice 0 is built. Slices 1 to 4 are designed. The maintainer approved `@dnd-kit/react`, and
slice 0's three-line patch to `@dnd-kit/dom`. Every other new package, and every other
`pnpm patch`, waits on the owner's approval.

## Why

The web view draws every control by hand: buttons, inputs, segmented controls, radio cards and
two kinds of sheet. Each one carries its own focus, keyboard and ARIA code in
`crates/priory-core/web/components/` and its own rules in the 1,243 lines of `app.css`. Radix
primitives bring the focus traps, roving focus, portals and dismiss rules that the sheets and
radio groups already need, and they are tested on many more screens than ours. shadcn gives those
primitives as source files that we copy into the repository and own, so they stay readable and
editable like the rest of the view. Tailwind is the styling layer that shadcn's files are written
in.

## Measured before slice 1

| What | Number | How |
| --- | --- | --- |
| `dist/app.js` | 686,885 B raw, 215,113 B gzip -9 | `wc -c` and `gzip -9c` after merging `main` on 2026-12-22. The brief quoted 214,555 B from an earlier build. |
| `app.js` budget | 687,104 B (671 KiB) raw, so 219 B of headroom | `BUDGET` in `crates/priory-core/web/build.mjs` |
| `app.css` | 113,518 B raw, 20,681 B gzip -9 | served beside the bundle by `serve.rs`, fonts excluded |
| GitHub extension `dist/frame.js` | 275,026 B raw, 85,353 B gzip -9 | it imports `store.js`, `AskOption.jsx` and `Icon.jsx` from the web view |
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
40.5 KB gzipped, or 31,599 B plus 8,946 B for `tailwind-merge`. The maintainer approved
`@dnd-kit/react` at its 36,718 B for the abbot rail (slice 0).

## 1. One place for the theme tokens

`design/tokens/themes.css` stays the only file that holds a color or a font role. shadcn's
components read their own variable names, such as `--background`, `--primary` and `--input`. A
generated file maps each of those names onto a Priory token by reference, never by value:

```css
/* design/tokens/shadcn.css, written by design/tokens/shadcn.mjs. Do not edit. */
:root, [data-theme] {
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
`light-dark()` pair, and `data-mode` sets `color-scheme`, so every mapped variable follows the
mode by itself.

The selector is `:root, [data-theme]`, as the `--recommended` line at the end of `themes.css`
uses, and never `:root` alone. A custom property that holds `var(--bg)` resolves on the element
that declares it, and its children inherit the resolved value. The Appearance screen draws the
Desk inside elements with their own `data-theme` and `data-mode` (`Settings.jsx`, lines 79 and
80). Declared only on `:root`, `--background` would carry the page's theme into every preview.
Declared again on each `[data-theme]` element, it resolves against that element's tokens.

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

`shadcn.css` names no single theme: its one selector, `:root, [data-theme]`, matches every theme
alike, and it holds no value. Tailwind's theme layer holds no color value either. So a new theme,
Slate included, is still one block in `themes.css` and nothing else.

### Tailwind's names and Priory's names

Tailwind v4 keeps its theme in CSS variables such as `--font-mono`, `--radius-sm` and
`--color-red-500`. Priory already uses `--font-mono`, `--radius-sm` and `--radius-md` in
`structure.css` and `themes.css`, with other values. Two rules keep the two sets apart:

1. **Prefix.** Import Tailwind with `prefix(tw)`. Its variables become `--tw-*`, and its classes
   read `tw:bg-background`. shadcn's `components.json` has a `prefix` key, so its CLI writes the
   prefixed classes. The prefix also shows at a glance which elements a slice has moved.
2. **Empty theme.** Clear every Tailwind default with `--*: initial` inside `@theme`, not only
   the colors and fonts. Clearing `--color-*` and `--font-*` alone would leave Tailwind's text
   sizes, line heights, tracking, shadows and breakpoints. Then declare only Priory's names with
   `@theme inline`: each `--color-<shadcn name>` points at the mapped variable, `--font-sans` at
   `--font-ui`, `--font-heading` at `--font-display` and `--font-code` at `--font-mono`. Point
   `--spacing` at `--space-1` (4 px), each `--radius-*` at the structure token, `--shadow-sheet`
   at the structure token, and each breakpoint at DESIGN.md's. Priory's `--type-*` tokens are
   `font` shorthands, such as `15px/20px`, so they do not fit Tailwind's `--text-*` pairs. Instead,
   `tw.css` declares one `@utility` per type token, such as `type-body`, which sets
   `font: 400 var(--type-body) var(--font-ui)`. The copied components drop `text-sm` and its
   siblings for those utilities. No class can then reach a stock Tailwind color such as
   `tw:bg-slate-500`, a stock size or a stock shadow.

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
- `input` at line 62 and `textarea` at line 363, which set the height, padding, border and radius.

Left unlayered, these rules would beat `tw:p-*`, `tw:m-*`, `tw:border` and `tw:h-*` on every
copied shadcn control, and the controls would draw without their padding, edge or height. So
slice 1 also moves `app.css`'s reset and element rules into `@layer base`, declared before
Tailwind's `utilities` layer with `@layer base, utilities;`. Class rules in `app.css` stay outside
any layer, so a hand-written class still wins over a utility on the same element until its slice
deletes it.

Two rules need care in that move:

- **Borders.** Tailwind's `tw:border` sets only `border-width`. Preflight is what gives every
  element `border-style: solid` and a border color, and slice 1 leaves preflight out. So the `*`
  reset in `@layer base` adds `border: 0 solid var(--line)`, and a `tw:border` then draws a
  `--line` edge. Inputs set `--control-line` through `tw:border-input`.
- **The focus ring.** The `:focus-visible` rule at line 22, which draws DESIGN.md's 2 px
  `--action-text` outline, stays outside any layer, so no utility can remove the focus ring. The
  copied components also lose `outline-none`, `focus-visible:ring-*` and `ring-ring/50`, which
  would otherwise draw a second, fainter ring. The generator's check fails on those classes in
  `components/ui/`.

The move must change nothing on screen: slice 1 takes the 390 px and 1280 px screenshots of every
demo page, in Graphite light and dark, before and after the move, and they must match pixel for
pixel.

`adapters/github/frame.css` has the same kind of rules: the `*` reset at line 6 and the `button`,
`textarea` and `input` rules at lines 9 and 10. Its `:focus-visible` rule at line 11 stays
outside any layer, as `app.css`'s does. It moves them into `@layer base` in the slice that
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
to a step of the Tailwind ramp the stock value comes from, so Slate keeps its palette. Two more
fix pairs outside those 68 that Slate also fails: the count, which Slate draws as small text as
Graphite does, and `muted-foreground` on `muted`, which shadcn pairs in its own components. Every
other token stays stock.

| Token | Mode | Stock | Proposed | Pair it fixes | Before | After | Needs |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `--warn-text` | light | amber-500 `oklch(0.769 0.188 70.08)` | amber-700 `oklch(0.555 0.163 48.998)` | on `--bg` and on `--surface` | 2.15:1 | 5.05:1 | 4.5:1 |
| `--ok-text` | light | teal-600 `oklch(0.6 0.118 184.704)` | teal-700 `oklch(0.511 0.096 186.391)` | on `--bg` and on `--surface` | 3.66:1 | 5.39:1 | 4.5:1 |
| `--badge` | light | orange-600 `oklch(0.646 0.222 41.116)` | orange-700 `oklch(0.553 0.195 38.402)` | `--on-badge` on it | 3.43:1 | 5.00:1 | 4.5:1 |
| `--count` | light | orange-600 `oklch(0.646 0.222 41.116)` | orange-700 `oklch(0.553 0.195 38.402)` | the count as small text on `--bg`, `--bar` and `--raised` | 3.59:1, 3.43:1, 3.28:1 | 5.23:1, 5.00:1, 5.00:1 | 4.5:1 |
| `--raised` | light | slate-100 `oklch(0.968 0.007 247.896)` | slate-50 `oklch(0.984 0.003 247.858)` | `--text-3` on it, shadcn's `muted-foreground` on `muted` | 4.35:1 | 4.55:1 | 4.5:1 |
| `--control-line` | light | slate-200 `oklch(0.929 0.013 255.508)` | slate-500 `oklch(0.554 0.046 257.417)` | on `--bg` and on `--surface` | 1.23:1 | 4.77:1 | 3:1 |
| `--control-line` | dark | white at 15% | slate-500 `oklch(0.554 0.046 257.417)` | on `--bg` | 1.44:1 | 4.23:1 | 3:1 |
| | | | | on `--surface` | 1.56:1 | 3.74:1 | 3:1 |
| `--on-emph-2` | dark | the stock `ring`, `oklch(0.551 0.027 264.364)` | slate-600 `oklch(0.446 0.043 257.281)` | on `--emph` | 3.93:1 | 6.14:1 | 4.5:1 |
| `--tile-danger` | dark | red-400 `oklch(0.704 0.191 22.216)` | red-700 `oklch(0.505 0.213 27.518)` | `--on-tile` (white) on it, the danger button | 2.76:1 | 6.13:1 | 4.5:1 |
| `--term-blue` | both | blue-700 `oklch(0.488 0.243 264.376)` | blue-400 `oklch(0.707 0.165 254.624)` | on `--term-bg`, light and dark | 2.96:1 | 7.65:1 | 4.5:1 |

With these values, Slate fails 0 of 68 pairs in light and dark, and the four added pairs pass. The
check reused the prototype's contrast code unchanged: it parses `oklch()`, composites alpha over the
ground, and computes the WCAG 2 ratio for DESIGN.md's pairs. The Slate slice adds the same check for
every theme to `web:check`, with the four added pairs for Slate, so a later change to any theme
fails the build when a pair drops below its minimum.

Three notes on the choices:

- **The field edge.** shadcn's stock `input` is as faint as its `border`, a hairline. DESIGN.md
  requires a control's edge to reach 3:1, since `--line` is never the only edge of a control.
  Slate-500 is already Slate's `--text-3`, so the fix brings in no new color.
- **The count and the badge.** `--count` and `--badge` both take orange-700 in light mode. The
  count is also the `ask` state word and the Desk count on the tab bar and rail, small text that
  needs 4.5:1 on `--bg`, `--bar` and `--raised`. Stock orange-600 reaches only 3.28:1 to 3.59:1
  there. `--wait` keeps the stock orange-600: it fills the ask tile and chart stripes, and
  `--on-wait` on it passes its 3:1 pair.
- **The raised ground.** `--raised` takes slate-50 in light mode, so `--text-3` reads at 4.55:1
  on it. Slate-50 is also Slate's `--bar`, so in light mode a pressed row and the rail share one
  ground. Both stay apart from the white `--bg`.
- **Danger in dark mode.** `--tile-danger` darkens, and `--danger-text` keeps the stock red-400,
  which passes as text on the dark ground.

### Slate's tokens

The block the Slate slice adds to `themes.css`. The nine changed lines end in `fixed`. The block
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
  --raised:       light-dark(oklch(0.984 0.003 247.858), oklch(0.279 0.041 260.031)); /* fixed */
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
  --count:        light-dark(oklch(0.553 0.195 38.402), oklch(0.769 0.188 70.08)); /* fixed */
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
shadcn.

The prototype's stock overlay was black at 10%. The block above gives Slate Graphite's `--scrim`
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
  on a person.** In Slate, `--wait` is orange-600 light and amber-500 dark. `--count` and the
  Desk badge take the darker orange-700 in light mode, so the count reads at 4.5:1 as a word and
  the badge's white count reads at 4.5:1."
- The Type scale's display weight bullet reads "600 in Graphite and Slate, 700 elsewhere".
- The contrast paragraph says the count reaches 4.5:1 "in Graphite and Slate, where it is also a
  word", on `--bg`, `--bar` and `--raised`.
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
| 0 | The abbot rail on dnd-kit | `@dnd-kit/react`, `@dnd-kit/abstract`, `@dnd-kit/dom` | 37,000 B planned. Built: 39,330 B, since dnd-kit 0.5.4 alone weighs 38,996 B in this bundle's build | 0 B. Built: 77 B less, as `app.css` loses the drag's rules |
| 1 | Tooling and the generated variables | `tailwindcss`, `@tailwindcss/cli` (dev) | 0 B | 4,000 B for `dist/tw.css` and `shadcn.css` |
| 2 | Slate as a theme | none | 500 B | 1,800 B for `themes.css` |
| 3.1 | Leaf controls: Settings | `radix-ui`, `class-variance-authority`, `clsx`, `tailwind-merge` | 22,000 B | 3,000 B |
| 3.2 to 3.8 | Leaf controls: the seven later pull requests | none | 2,000 B each, 14,000 B in all | 1,500 B each, less as `app.css` shrinks |
| 4 | Every modal sheet on Dialog and Drawer | `vaul` | 21,000 B | 3,000 B, with vaul's copied rules |

All slices together add at most 94,500 B: 215,113 B gzipped today becomes at most 309,613 B, and
the ceiling is 312,000 B. In raw bytes, the packages add about 250,700 B, of which 115,976 B is
`@dnd-kit/react`, so `BUDGET` in `build.mjs` rises from 671 KiB to about 945 KiB over the slices.
The prototype grew 76,197 B with nearly the same packages: it had the `cn` helper and
`lucide-react` in place of `clsx` and `tailwind-merge`.

Slice 0 needs no shadcn code and no Tailwind, so it ships alone and can go first. Slices 1 to 4
then follow in order.

### Slice 0: the abbot rail on dnd-kit

The maintainer asked for `@dnd-kit/react` because the rail's drag does not feel smooth, and
approved it at 36,718 B gzipped. The slice moves the rail in `RailAbbots.jsx` onto its sortable
preset, `useSortable` inside a `DragDropProvider`, and deletes the hand-written drag: the pointer
capture, the `touchmove` guard, the drop slot math at the top of `RailAbbots.jsx`, and the
`.lifted`, `.drop-before` and `.drop-after` rules in `app.css`. `moveId`, `movedLine` and
`stepOf` in `abbots.js` stay, since the keyboard reordering and its announcement use them.
`pressPhase` and `SLOP` stay too, for the hold below. The order still saves through
`useSaveOrder`, on each drop.

What it keeps:

- **The 150 ms hold, and a release that opens the abbot.** Today a press held 150 ms only arms
  the drag, and the row lifts at the first move after that. A release with no move opens the
  abbot, however long the press (DESIGN.md, Abbot panel). dnd-kit's `Delay` constraint is not
  the same: it starts the drag when its timer fires, and dnd-kit then prevents the click, so a
  long press with no move would open nothing. dnd-kit also activates on the first of several
  constraints that fires, so `Delay` and `Distance` together cannot express "hold, then move".
  The slice writes one constraint instead, `HoldThenMove`, a subclass of `ActivationConstraint`
  from `@dnd-kit/abstract`. It records the press, arms after 150 ms, aborts on a move of more
  than 5 px before it arms, so a quick swipe still scrolls the rail, and activates on the first
  move of more than `SLOP` (4 px) after it arms. It reads the phases from `pressPhase` in
  `abbots.js`, the logic the rail uses today. A release before that move starts no drag, so the
  browser's click opens the abbot.
- **Keyboard reordering.** Alt+Up and Alt+Down still move the focused abbot and save at once,
  through the rail's own key handler, and Escape still puts a lifted abbot back. The slice leaves
  dnd-kit's keyboard sensor out, so Space and Enter on a rail link still open the abbot.
- **The rail's own announcement.** The slice leaves out dnd-kit's `Accessibility` plugin. Its
  default adds a description that tells a screen reader to press Space, which the rail does not
  use with the keyboard sensor left out, and a second live region that announces raw ids. The
  rail's live region keeps saying "NAME moved to position N of M." The slice passes
  `plugins: (defaults) => defaults.filter((plugin) => plugin !== Accessibility)`.

What it adds, which the hand-written drag lacks:

- **A rail that scrolls.** `.rail` takes `overflow-y: auto`, so a quick swipe scrolls a long rail and
  dnd-kit's scroller has a box to scroll. Its items keep their height, and a long name ends in an
  ellipsis on one line.

- **The other rows make way.** As the lifted row passes, the rows between its start and its slot
  slide aside with `--dur-2` and `--ease-out`, and the 2 px drop line goes away. The rows it
  passed settle with it on the drop, not only the dropped row.
- **Touch.** dnd-kit's pointer sensor takes the touch after the hold, and its scroller scrolls
  the rail while the lifted row nears its top or bottom edge, so a long list needs one drag.
- **Reduced motion.** dnd-kit reads `prefers-reduced-motion` itself: under it, the sortable
  transition and the drop animation take zero time, so every row jumps to its place, as
  DESIGN.md's Motion table asks.

The slice changes DESIGN.md's Motion row for the rail to say the other rows slide aside, and its
Abbot panel text to drop the 2 px line. It starts from a design reviewed by a person, as every web
view change does.

**The content security policy.** dnd-kit writes styles three ways:

- It sets each dragged row's position through `element.style.setProperty`, with variables such
  as `--dnd-translate`, and slides rows with the Web Animations API. A script that writes
  `element.style` or calls `element.animate()` is not inline style under the policy, so
  `style-src 'self'` lets both through.
- For a shadow root, its `StyleInjector` plugin adds a constructed `CSSStyleSheet` to
  `adoptedStyleSheets` (`@dnd-kit/dom`'s `index.js`, near line 523).
- For the document, it prepends a `<style>` element to `<head>` instead (line 466 picks the
  path). The policy blocks that element.

The rules it registers matter only during a drag, and some would break the page if they stayed:
`position: fixed` and the variables on `[data-dnd-dragging]` from the Feedback plugin,
`* { user-select: none !important; }` from PreventSelection, and
`* { cursor: grabbing !important; }` from Cursor. `StyleInjector` adds them when a drag starts and
removes them when it ends. So the slice copies none of them into `app.css`: a copy would make all
text unselectable and every cursor a grab, for good.

The policy stays as it is. dnd-kit exports no option that sends the document down the
constructed sheet path, and its manager always adds `StyleInjector`. So the slice adds the
smallest `pnpm patch` on `@dnd-kit/dom`, three lines in `index.js`:

1. Line 466 calls `injectAdoptedSheet_fn` for every root, the document included.
2. Line 532 finds the window through `root.ownerDocument`, which is null for a document. The patch
   reads the document's own `defaultView`. Without this line, the first drag throws.
3. The cleanup of an adopted sheet, near line 549, removes the sheet only for a shadow root whose
   host is attached. The patch removes it for the document too. Without this line, the first drag
   would leave `user-select: none` on the page for good.

The Feedback plugin registers its rules with `retain: true`, so their sheet stays after the first
drag ends. Each of its rules matches only an element with a `data-dnd-*` attribute, so it changes
nothing between drags. The sheets of PreventSelection and Cursor go when the drag ends.

The rail imports `Accessibility` and `Feedback` from `@dnd-kit/dom`, to drop the first and to give
the second the rail's drop animation. `@dnd-kit/react` does not export them, and the build's minified
names rule out matching them by name, so `@dnd-kit/dom` 0.5.4 is a direct dependency. It adds no
bytes: `@dnd-kit/react` already brings the same patched copy.

A constructed sheet comes after the document's own sheets in the cascade, so its `@layer dnd-kit`
ranks above any layer that `app.css` declares. `app.css`'s class rules have no layer, so they
still win, and the rail keeps them.

A browser check against the real daemon confirmed the path. `scripts/demo/serve.sh` served the
view with the daemon's own header, `default-src 'none'; script-src 'self'; style-src 'self'; ...`.
In headless Chromium 159 on that page:

- A `<style>` element prepended to `<head>` with `body { outline: 7px solid red !important; }`
  did not apply. The body's outline stayed 3 px.
- A constructed sheet added to `document.adoptedStyleSheets`, holding `body { letter-spacing: 2px
  !important; }` and the same rule inside `@layer dnd-kit`, applied: 2 px, and the layered rule
  applied too.
- Taking the sheet out of `adoptedStyleSheets` returned the letter spacing to `normal`.
- `element.style.setProperty("--dnd-probe", "5px")` applied.

`Document.adoptedStyleSheets` needs Firefox 101 and Safari 16.4. Slice 0 ran `scripts/demo/rail.mjs`
in Playwright 1.66's Firefox and WebKit against the same daemon, so the scoped fallback was not
needed. That fallback copies each rule under a selector that matches only during a drag, such as
`html:has([data-dnd-dragging]) *`, and never a bare `*`.

- In both, the constructed sheets applied during a drag, logged no policy error, and left no
  page-wide rule after the drop.
- Firefox passed every check.
- Headless WebKit passed every check but one: on the first drag after a page loads, the lifted row
  stops after its first move, so the rows do not slide aside. Every later drag works. dnd-kit
  0.5.4 behaves the same there unpatched, with its default pointer sensor and with no policy, so
  the cause is upstream, not the patch or `HoldThenMove`. A real Safari was not checked.

**Tests.** `RailAbbots.test.jsx` draws with `renderToStaticMarkup`, and the package has no DOM
library, so the interaction tests go in a demo browser check, `scripts/demo/rail.mjs`. It drives
the page that `serve.sh` serves, through Playwright as `shoot.mjs` does, and adds no dependency.
It checks:

- A press held 300 ms and released with no move opens the abbot's page.
- A press held 150 ms then moved lifts the row, the rows between slide aside, and the drop saves
  the new order.
- A quick swipe, a move within the first 150 ms, scrolls the rail and saves nothing.
- Alt+Up and Alt+Down reorder, and Escape during a drag puts the row back.
- Each of these with touch events at 1024 px, the narrowest width with a rail, and with a mouse
  at 1280 px. At 390 px the view draws no rail, and More keeps its Edit order button.
- A quick swipe and a drag near the rail's bottom edge each scroll the rail, in a window short
  enough for it to overflow.
- With reduced motion emulated, the rows reach their places with no transition.
- During a drag, the page holds dnd-kit's page-wide rules. After a drop, none is left,
  `document.adoptedStyleSheets` stops growing after the first drag, and text on the page can be
  selected again.
- The console shows no policy error.

A node test feeds `HoldThenMove` plain event objects with mocked timers, to check its phases
without a browser. `RailAbbots.test.jsx` keeps its markup tests.

### Slice 1: tooling and the generated variables

- Add `tailwindcss` and `@tailwindcss/cli` as dev dependencies of the web view package.
- Add `design/tokens/shadcn.mjs`, `design/tokens/shadcn.css` and its `--check`.
- Add `crates/priory-core/web/tw.css`, with the prefix and the cleared theme, and build it into
  the committed `dist/tw.css` from `web:build`. Serve it from `serve.rs` at `/tw.css`, and link it
  from `index.html` before `app.css`.
- Serve `design/tokens/shadcn.css` at `/tokens/shadcn.css`, as `structure.css` and `themes.css`
  are served, and link it from `index.html` after `themes.css`. It stays its own file, so the
  extension can copy it as it copies the other two.
- Add `/tw.css` and `/tokens/shadcn.css` to `FILES` in `sw.js`, and rename `SHELL` from
  `priory-shell-3` to `priory-shell-4`, so an installed view drops its old cache.
- Teach `scripts/demo/refresh.mjs`, `shoot.mjs` and `audit.mjs` to serve `dist/tw.css` from
  `$WEB`, beside `app.css` and `dist/app.js`. Without it, a check with `$WEB` set would draw the
  server's old `tw.css`.
- Give Storybook both files. `/tokens/shadcn.css` is already served by the `design/tokens`
  entry in `staticDirs` in `.storybook/main.js`, so `preview-head.html` links it beside the two
  token links it has. `dist/tw.css` is not in any static folder, so `.storybook/preview.jsx`
  imports it with `import "../dist/tw.css";`, which Storybook's Vite build loads.
- Move `app.css`'s reset and element rules into `@layer base`, with screenshots before and after
  that match, as section 1 says.
- Add `components.json`, set to the radix base, no TypeScript, the `tw` prefix and our paths.
- No component changes, so every page draws as it does today. Check it with
  `scripts/demo/refresh.mjs` and the screenshots.

### Slice 2: Slate as a theme

- Add Slate's block to `themes.css`, and its card to the Appearance screen.
- Copy the new `themes.css` to `adapters/github/vendor/themes.css`. `vendor.test.js` fails on a
  stale copy.
- Change DESIGN.md as section 2 says, and add the contrast check for every theme to `web:check`.
- This slice needs no shadcn component. It can ship before slice 1 if the owner wants Slate first.

### Slice 3: leaf controls, one panel at a time

The first pull request adds `cn()`, a three-line helper over `clsx` and `tailwind-merge`. Each
pull request moves the buttons, inputs, textareas, segmented controls, radio cards and badges of
the pages it names to the copied shadcn components, restyled to DESIGN.md's sizes: `--control`
and `--control-fine` heights, `--radius-md`, and the type roles.

Many `app.css` rules serve more than one page, such as `.btn`, `.chip`, `.ghost` and the `input`
and `textarea` element rules. A pull request deletes a rule only when it moves the rule's last
user, and it lists the rules it deletes. A shared rule stays until then. The order runs from the
pages with the least live data to the pages a person answers from. The count is the native
`button`, `input`, `textarea` and `select` elements in each file today:

1. Settings (4) with `Segmented.jsx` (1): the mode's segmented control becomes a Toggle group,
   and the theme cards become a Radio group. This pull request adds the leaf set.
2. Runbooks (1), Memories (1), AbbotProjects (1), PageError (1) and `PageState.jsx` (1).
3. Queue (2), Tasks (1), Costs (2), Batch (3), `Checks.jsx` (1), `TaskActs.jsx` (1) and
   `RemoteActs.jsx` (2).
4. TaskPage (2) and `PlanComments.jsx` (5).
5. Inbox (4), Journals (7), More (5), Abbot (3) and `Activity.jsx` (1).
6. Reports (19).
7. Shell (2) and `Frame.jsx` (2): the top bar, the tab bar and the rail's buttons.
8. Asks (11) and Desk (6), with `AskOption.jsx` (1) last, because the GitHub extension imports it
   (section 6).

Runs, Flows, Later, Terminal, NotFound and PageGrid draw no native control, and move in no
slice. `TerminalPane.jsx` (20) stays hand-written with the terminal. `AddSheet.jsx` (7) and
`KeysSheet.jsx` (2) move with slice 4.

Radix's `RadioGroup` and `ToggleGroup` give the roving focus and arrow keys that DESIGN.md's
Accessibility section asks for. Two limits on them:

- **A single Toggle group can clear its value.** Radix's `ToggleGroup` with `type="single"`
  sends an empty value when the person presses the pressed item again. The mode control must
  always hold System, Light or Dark, so its handler ignores an empty value, and a test presses the
  pressed segment and expects no change.
- **An ask's options are never a Radio group.** `AskOption.jsx` stays a `button` for each option,
  restyled only. In a Radix `RadioGroup`, an arrow key moves the focus and checks the next item in
  one step, so an arrow key would arm an option. That breaks principle 8, "Never answer by
  accident". The recommended option keeps its `--recommended` outline and stays filled only
  while armed, as DESIGN.md says.

### Slice 4: every modal sheet on Dialog and Drawer

The slice moves every modal sheet in the view. Each is a native `<dialog>` opened with
`showModal()` today:

- the answer sheet, `Asks.jsx` line 629;
- Add, `AddSheet.jsx`;
- the shortcuts sheet, `KeysSheet.jsx`;
- the Desk's note sheet, `NoteSheet` in `Desk.jsx`, lines 307 to 338;
- the confirm sheet for "Take the keyboard", `TerminalPane.jsx` line 193.

- Below 600 px, the answer sheet and Add rise from the bottom edge as a `vaul` Drawer. From 600 px,
  they open as a Radix Dialog drawn as DESIGN.md's sheet. The other three open as a Radix Dialog
  at every width.
- Motion follows DESIGN.md's Motion table: `--dur-3` and `--ease-out` to open on a phone, `--dur-2`
  and `--ease-in` to close, and zero under `prefers-reduced-motion`. The CSS sets vaul's
  transition with these tokens, since vaul's default is 500 ms.
- A swipe down only closes the drawer. It never answers, so rule 8 holds. A closed sheet keeps its
  draft, as today. DESIGN.md's Touch and gestures section allows no such swipe today: its list
  names a horizontal swipe between asks and tabs, pinch and drag on diagrams, and the browser's
  back swipe, "Nothing else". Swipe to close needs that list changed, and the owner decides it.
  Without it, slice 4 turns vaul's drag off, and then vaul brings nothing that Radix Dialog lacks,
  so the slice drops vaul.

**Single-key shortcuts behind a sheet.** `useShortcuts.js` ignores a key while
`document.querySelector("dialog[open]")` finds a sheet. Radix Dialog and vaul draw a `div` with
`role="dialog"` and `data-state="open"`, not a `<dialog>`, so that check would miss them, and keys
such as 1 to 9 would act on the page behind an open sheet. Radix sets no `aria-modal`, so the
check cannot key on it. Slice 4 changes the check to
`dialog[open], [role="dialog"][data-state="open"]`. The test goes in a demo browser check,
`scripts/demo/sheets.mjs`, since the package has no DOM library: it opens each of the five sheets
on the page `serve.sh` serves, presses 1, and expects the page behind to keep its state. The same
check opens and closes each sheet with the daemon's policy in force.

**The content security policy.** The daemon sends `style-src 'self'` (`serve.rs`, line 156), so
the browser refuses any `<style>` element a script adds. Two of the new packages add one:

- vaul inserts its drawer rules with `__insertCSS` when its module loads. They hold the slide
  transition, `touch-action` and `user-select` for the drag, keyed on `[data-vaul-drawer]`.
  Blocked, the drawer has no slide, and its drag fights the page's own scrolling.
- Radix Dialog's scroll lock, through `react-remove-scroll-bar` and `react-style-singleton`,
  inserts the rules that hide the page's scroll bar, keyed on `body[data-scroll-locked]`.

The policy stays as it is. The rules move into our own CSS instead: slice 4 copies vaul's rules
from the pinned version into `crates/priory-core/web/vendor/vaul.css`, with vaul's MIT notice,
and `tw.css` imports it into the committed `dist/tw.css`. The scroll lock's rules are short, and
`tw.css` writes them for `body[data-scroll-locked]`. The page's `body` already has
`overflow: hidden`, so the rule that matters there is the one on the scroll container. Each
blocked insert still logs a policy error in the console. Slice 4 removes vaul's `__insertCSS` call
with a `pnpm patch` and accepts the scroll lock's logged error, or patches it out the same way. A
patch is a change to a dependency, so the owner approves it with vaul. A test compares the copied
rules with the pinned vaul's own, so an upgrade cannot leave them stale.

Slice 4 is tested against the real daemon, through `scripts/demo/serve.sh`, which sends the policy.
Storybook sends none, so a sheet that works there can still fail in the view.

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

The abbot rail keeps its own markup and styles. Only its drag moves to dnd-kit, in slice 0.

## 5. Bundle size

| | Today | Prototype, shadcn | Ceiling after slice 4 |
| --- | --- | --- | --- |
| `app.js`, gzip -9 | 215,113 B | 152,241 B for three screens, +76,197 B over those screens today | 312,000 B |
| `app.css` and `dist/tw.css`, gzip -9 | 20,681 B | 10,736 B for three screens | 35,000 B, falling as `app.css` loses each moved panel |
| `frame.js`, raw | 275,026 B | not built | 302,080 B, the 295 KiB `BUDGET` in `adapters/github/build.mjs`, unchanged |
| `frame.js`, gzip -9 | 85,353 B | not built | 87,000 B |

`react-dom` was 206 KB minified in every prototype variant, so React itself does not change. The
ceiling leaves about 20 KB above the weighed 77.3 KB of packages, `@dnd-kit/react` included, for
each slice's own code. `frame.js` does not draw the rail, so slice 0 does not change it. The
extension's budget leaves 27,054 B raw today, less than `tailwind-merge` alone (29,353 B raw).
Section 6 keeps `frame.js` under it.

## 6. The GitHub extension

`adapters/github/frame.jsx` imports `store.js`, `AskOption.jsx` and `Icon.jsx` from the web view,
and its frames load `vendor/structure.css`, `vendor/themes.css` and `frame.css`, never `app.css`.

- Slice 1 changes nothing the extension draws.
- Slice 2 copies the new `themes.css` to `vendor/themes.css`, so Slate reaches the extension.
- Slice 3 leaves `AskOption.jsx` for last. When it moves, the extension needs the Tailwind
  classes that the component uses, and the variables those classes read:
  - `vendor/shadcn.css`, a copy of `design/tokens/shadcn.css`, added to `COPIES` in
    `test/vendor.test.js` so a stale copy fails.
  - Its own Tailwind input, `adapters/github/tw.css`, with sources limited to `frame.jsx` and the
    web view components it imports. Its output joins `dist/` and the stale check in
    `github:check`.
  - Links to `vendor/shadcn.css` and the built CSS in both `frame.html` and `command.html`, after
    `vendor/themes.css` and before `frame.css`.
  - The same pull request moves `frame.css`'s reset and element rules into `@layer base`, as
    section 1 says.

  The frames are their own documents, so the classes cannot leak into GitHub's page.
- `AskOption.jsx` stays a `button` (section 4), so it needs no Radix primitive. It joins its
  classes with `class-variance-authority` and `clsx`, 978 B raw, and not with `cn()`: no caller
  overrides its classes, so it needs no `tailwind-merge`. `frame.js` then stays under its 295 KiB
  budget, and grows by at most 2,000 B gzipped.
- `Icon.jsx` stays as it is. `store.js` has no UI.

## 7. Dependencies to approve

Read from the npm registry on 2026-12-22: each package's latest version, its license, and that
version's release date from `npm view <package> time`. Slice 1, the first slice of the shadcn
move, needs the two packages marked yes. Slice 0 needs `@dnd-kit/react`, which the maintainer
approved. No other package is added until the owner approves it.

| Package | License | Latest | Released | Slice 1 | Why |
| --- | --- | --- | --- | --- | --- |
| `tailwindcss` | MIT | 4.3.5 | 2026-11-06 | yes | The styling layer that shadcn's components are written in. Dev dependency: its output is the committed `dist/tw.css`. |
| `@tailwindcss/cli` | MIT | 4.3.5 | 2026-11-06 | yes | Builds `dist/tw.css` beside esbuild, which has no Tailwind plugin. It brings `lightningcss` 1.33.0 (MPL-2.0, 2026-07-20) and `@tailwindcss/oxide` 4.3.5 (MIT), both build time only. Nothing from them ships to a browser. |
| `radix-ui` | MIT | 1.9.1 | 2026-12-17 | no, slice 3 | The primitives under shadcn's radix base: Slot, RadioGroup, ToggleGroup, Toggle and Separator in slice 3, Dialog in slice 4. One package, as shadcn's CLI writes `import { ... } from "radix-ui"`. |
| `class-variance-authority` | Apache-2.0 | 0.7.1 | 2024-11-26 | no, slice 3 | The variant tables in shadcn's Button, Badge and Toggle. 535 B gzipped with `clsx`. |
| `clsx` | MIT | 2.1.1 | 2024-04-23 | no, slice 3 | Joins class names in `cn()`. |
| `tailwind-merge` | MIT | 3.7.3 | 2026-12-01 | no, slice 3 | Lets a caller's class override a component's own class in `cn()`. 8,946 B gzipped. |
| `@dnd-kit/abstract` | MIT | 0.5.4 | 2026-12-12 | no, slice 0 | Already a dependency of `@dnd-kit/react`. `HoldThenMove` imports its `ActivationConstraint`, so the web view lists it directly, at the same version. |
| `@dnd-kit/react` | MIT | 0.5.4 | 2026-12-12 | no, slice 0, approved | The abbot rail's drag: rows that make way, edge scrolling on touch, and a drop that settles every moved row. 36,718 B gzipped with its sortable entry. It brings `@dnd-kit/dom`, `@dnd-kit/abstract`, `@dnd-kit/state`, `@dnd-kit/geometry` and `@dnd-kit/collision`, all MIT and 0.5.4, and `tslib` (0BSD). It needs a `pnpm patch` on `@dnd-kit/dom` that sends its document styles through a constructed sheet (slice 0). |
| `vaul` | MIT | 1.1.2 | 2024-12-14 | no, slice 4, only if the owner allows swipe to close | The phone drawer: drag to close, and a snap that follows the keyboard. It depends on `@radix-ui/react-dialog`. It needs a `pnpm patch` that removes its style insert (section 4). |

Patches to approve. Each is a `pnpm patch`, recorded under `pnpm.patchedDependencies` in the
root `package.json`, and pinned to the exact version it patches:

| Package | Version | Slice | What the patch changes | Why |
| --- | --- | --- | --- | --- |
| `@dnd-kit/dom` | 0.5.4 | 0 | Two lines in `index.js`: `StyleInjector` adds a constructed sheet for the document too, and removes it again when the drag ends. | The policy blocks the `<style>` element it inserts for the document today. |
| `vaul` | 1.1.2 | 4 | Removes the `__insertCSS` call that runs when the module loads. | The policy blocks its `<style>` element, and the rules move to `vendor/vaul.css`. |
| `react-style-singleton` | the version Radix pins | 4, optional | Skips its `<style>` insert. | Only to silence the policy error the scroll lock logs. The slice can accept the error instead. |

Considered and not proposed:

| Package | License | Latest | Released | Why not |
| --- | --- | --- | --- | --- |
| `@tailwindcss/vite` | MIT | 4.3.5 | 2026-11-06 | The app builds with esbuild. Storybook links the built `dist/tw.css`. |
| `lucide-react` | ISC | 1.95.0 | 2026-12-22 | `Icon.jsx` already inlines the Lucide SVGs the view uses. The copied components take their icons from `Icon.jsx`. |
| `tw-animate-css` | MIT | 1.5.0 | 2026-12-15 | Two transitions written with DESIGN.md's motion tokens replace it. |
| `cn` | MIT | 0.5.2 | 2026-11-02 | The prototype's merge helper. At 10,374 B gzipped it is heavier than `clsx` with `tailwind-merge`. |
| `shadcn` | MIT | 4.24.1 | 2026-12-04 | The CLI that copies components. Run it with `corepack pnpm dlx` when a slice copies a component. It is never installed. |

## Risks

- **`light-dark()` inside Tailwind's opacity classes.** Classes such as `tw:bg-destructive/10` use
  `color-mix()` on a variable that holds `light-dark()`. The prototype drew them in every theme,
  but only in one Chromium. Slice 1 checks one such class in Chromium, Firefox and Safari before
  slice 3 relies on it.
- **The `tw` prefix.** Slice 1 confirms that the prefix renames Tailwind's theme variables as well
  as its classes, so `--tw-radius-sm` and Priory's `--radius-sm` never meet. shadcn's CLI writes
  prefixed classes, but a component copied by hand from the docs would not have them. The
  generator's check can search for unprefixed classes in `components/ui/`.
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
5. Should DESIGN.md's gestures allow a swipe down to close a sheet on a phone? If not, slice 4
   drops `vaul` and uses Radix Dialog alone.

## Later slices

- [x] 0. The abbot rail on dnd-kit.
- [ ] 1. Tooling and the generated variables. Not built.
- [ ] 2. Slate as a theme. Not built.
- [ ] 3. Leaf controls, one panel at a time. Not built.
- [ ] 4. Every modal sheet on Dialog and Drawer. Not built.
