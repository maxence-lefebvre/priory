# Charts in the plan a person approves

A person who approves a plan in the web view reads prose only. A before/after flowchart, a
sequence diagram or a coloured outline of the files that change makes a plan quicker to grasp, as
it already does in a pull request body. This note chooses a renderer, and says how a chart stays
safe under the page's Content-Security-Policy, how it fails, where it shows, how a person
comments on it, and what agents are told. It builds nothing.

Status: designed. No slice is on `main`.

## What exists

- `crates/priory-core/web/markdown.js` renders a fenced block as escaped `<pre><code>`. Any words
  after the fence show as a `.info` line above it, so a `mermaid` fence shows its source and a
  `diff` fence shows no colour.
- An open plan ask does not use `markdown.js` for its plan. `CommentedPart` in
  `components/PlanComments.jsx` shows each plan file as numbered raw lines, and a comment anchors
  to a line range ([plan-comments.md](plan-comments.md)). The task page's Plan section and an
  answered ask show the same text through `Markdown` in `components/Text.jsx`.
- The page's policy, `WEB_HEADERS` in `crates/priory-core/src/serve.rs`, is
  `default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob:; worker-src 'self'`
  and more. It allows no inline style and no inline script.
- `dist/app.js` is 805,951 bytes, 255,467 gzip. `build.mjs` caps it at 806,912 bytes, so 961 bytes
  are left. Any renderer has to load as a file of its own.
- `serve.rs` embeds each file it serves with `asset!`, and `sw.js` fetches network first, so a new
  embedded file needs one `asset!` line and no service worker change.

## The renderer

Every number below comes from the probe scripts in the mockups folder, run on 2026-12-23 with
esbuild 0.28.2, `--minify`, ES2022, as `build.mjs` builds. Times are the median of three runs in
headless Chromium 159 at 390 px, with the CPU slowed four times to stand for a phone. They compare
the options; they are not a phone's real numbers. "Violations" counts the page's
`securitypolicyviolation` events under the exact `WEB_HEADERS` policy.

| Option | License, last release | Added size, min / gzip | Loads only with a chart | Load, flowchart, sequence (ms) | Violations |
| ------ | --------------------- | ---------------------- | ----------------------- | ------------------------------ | ---------- |
| `mermaid` 13.0.0, every diagram, split | MIT, 2026-12-16 | 547.4 / 214.7 KiB for a flowchart and a sequence (58 files); 2,581.7 / 987.7 KiB for all 209 | yes | 100, 377, 127 | 0 as an image, 1 per chart in the DOM |
| `mermaid-base` 13.0.0 with `diagram-flowchart` and `diagram-sequence`, one file | MIT, 2026-12-16 | 765.6 / 279.2 KiB | yes | 422, 451, 91 | 0 as an image, 1 per chart in the DOM |
| The same, split | MIT, 2026-12-16 | 536.0 / 200.7 KiB (20 files) | yes | 204, 322, 92 | 0 as an image |
| `@mermaid-js/tiny` 12.4.1 | MIT, 2026-12-01 | 2,995.7 / 817.2 KiB, one prebuilt script | yes, as one script | not timed | 20 or more even as an image |
| `beautiful-mermaid` 1.1.3, the smaller library | MIT, 2026-02-26 | 1,593.6 / 482.5 KiB, most of it `elkjs` | yes | 804, 1,709, 33 | 0 as an image, 2 per chart in the DOM |
| Drawing the SVG on the server, `mermaid-rs-renderer` 0.3.1 | MIT, 2026-07-06 | 0 in the page; the daemon gains the crate and 33 more crates | not applicable | not timed | 0, an image from `'self'` |
| A renderer of our own for flowcharts and sequences | ours | about 49.1 / 17.0 KiB for `@dagrejs/dagre` 3.1.5 (MIT, 2026-12-11) as its layout, plus a parser and an SVG writer | yes | not built | 0, as an image |

Recommendation: **`@mermaid-js/mermaid-base` 13.0.0 with `@mermaid-js/diagram-flowchart` and
`@mermaid-js/diagram-sequence` 13.0.0**, built into one file, `dist/chart.js`, that the page loads
with `import()` the first time it shows a `mermaid` fence.

- It is the same Mermaid syntax that agents already write in pull request bodies. A diagram type
  that is not registered fails with `UNSUPPORTED_DIAGRAM`, and the chart shows its source.
- One file needs one `asset!` line. The split build saves 79 KiB gzip but adds 20 files whose
  names change with each build. Open question 2 weighs that.
- Its packages have no dependencies outside themselves: d3, dagre and the rest are bundled into
  `@mermaid-js/core`. The five packages, `@mermaid-js/shared` included as the diagrams' peer, are
  the only new entries in the lockfile.
- `beautiful-mermaid` needs no DOM, so it could run in a worker, but it is twice the size and four
  times slower on a flowchart. It applies no size limit: 1,500 edges took 5.4 s.
- `@mermaid-js/tiny` breaks the policy even when drawn as an image, because it measures text by
  writing inline styles into the page.
- Drawing on the server keeps the page free of a renderer. But the daemon would parse
  agent-written charts in its own process, and the crate is young. The output also differs from
  what GitHub shows for the same fence. Keep it as the fallback if the dependency is refused.
- Our own renderer is the smallest, but it is a second Mermaid parser to keep correct. A person
  who learns that some syntax draws on GitHub and not on Priory loses trust in both.

## Safety

Plan text is written by an agent and is untrusted. The chart keeps the policy as it is.

- **Drawn as an image.** `chart.js` renders the chart to an SVG string, wraps it in a `Blob` and
  shows it as `<img src="blob:...">`, which `img-src 'self' blob:` already allows. An SVG shown as
  an image runs no script, follows no link and loads nothing, and the page's `style-src` does not
  apply to its own `<style>`. Inserting the same SVG into the page breaks `style-src-attr` once per
  chart, which is why the DOM is never used.
- **Strict mode.** `securityLevel: "strict"` and `htmlLabels: false`. A label of
  `<img src=x onerror=...>`, a `<script>` label, an `<a href="javascript:...">` label and the
  `click` directives were tried. The SVG held no `script`, `foreignObject`, `on*` attribute or
  `javascript:` value, the labels showed as plain text, and no alert ran.
- **Limits.** `maxTextSize: 20000` and `maxEdges: 500`. A 24,795-character chart was refused in
  under 3 ms, and a 700-edge chart in 9 ms. A 300-edge chart drew in 39 ms unthrottled.
- **Time.** A 3 s timer races the load and the render. Mermaid lays out on the main thread, and
  it needs the DOM to measure text, so a timer cannot stop a layout once it starts. The limits
  bound that work before it starts.
- **Theme.** The SVG's colours are the theme's tokens, resolved to `rgb()` by a probe element's
  computed colour, because the tokens are `light-dark()` pairs. The probe's colour is set
  through the CSSOM, which the policy allows. The chart is drawn again when the mode changes.
- **Proof.** The mockups loaded `chart.js` as a `'self'` script into the demo's plan ask under
  `priory serve`'s own headers. The page reported 0 violations in all 16 shots, and the console
  showed none.

## When a chart fails

A chart that does not parse, is over a limit, is of a diagram type that is not registered, or takes
longer than 3 s stays as its source. One note in `--warn-text` sits above it, such as "This chart
did not draw: line 18 does not parse. Its source lines are shown instead." The line is the plan's
line, not the chart's. A chart never feeds `planUnread` or any other check that unlocks the
options, so approving is never blocked by a chart. If `chart.js` fails to load, every fence on the
page stays as code.

## Where it applies

| Place | Follows | Why |
| ----- | ------- | --- |
| An open plan ask's lines (`CommentedPart`) | yes, first | where a person approves |
| The task page's Plan section and an answered plan ask (`Markdown`) | yes, first | the same plan |
| The brief (`TaskSections`) | yes, second | written by the same plan step |
| A result summary and a story part | yes, second | they explain a change after the fact |
| An ask's text (`Asks.jsx`) | yes, second | an ask that is not a plan can still carry a flow |
| A report row (`Reports.jsx`) | no | a row is one line |
| A task's description | no | it comes from an issue, and GitHub already draws its charts |
| The GitHub extension | no, for now | its `img-src 'self'` has no `blob:`; it links to the web view |

`Markdown` is the one place agent markdown becomes HTML, so the second group follows with no
code of its own once the first slice lands.

## Comments on a chart

A comment still anchors to plan lines, so the daemon, `lineAnchor` and the quote check stay as
they are.

- In `CommentedPart`, a `mermaid` fence's lines collapse into one row. The row keeps the opening
  fence's line number, and its chart sits where the fence's text was.
- The chart's bar holds "Comment on lines 16-28". It selects the fence's first and last lines, as
  two taps on their numbers would, and opens the usual composer under the last line.
- "Source" shows the fence's numbered lines again under the chart, so a person can comment on one
  line of it, such as a single node. "Source" again hides them.
- A comment that anchors inside a collapsed fence opens "Source", so the comment shows under its
  own line.

## Reading it

- **Colours** from the theme tokens in light and dark: nodes on `--raised` with a
  `--control-line` edge, text in `--text`, edges in `--text-2`, groups on `--bg` with a `--line`
  edge, notes on `--action-soft`. The figure sits on `--surface` with a `--line` edge and
  `--radius-md`, as a code block does.
- **Font.** An image cannot load the page's fonts, so a chart uses the platform's sans, in the
  page for measuring and in the image for drawing. Embedding the theme's font in the SVG is open
  question 4.
- **Width.** The chart always fits its box, so its whole shape shows on a 390 px screen. When that
  would shrink it below 65 % of its size, the bar says "Open it large to read it."
- **Open large.** A modal `dialog`, full screen on a phone and centred at 900 px and wider: the
  chart at its own size, a zoom range from 50 % to 300 %, panning by scroll, pinch zoom, Close and
  `Esc`. Focus starts on Close and goes back to "Open large".
- **Screen reader.** The image's `alt` is the chart's `accTitle` and `accDescr` when the agent
  wrote them, else "Flowchart, 6 steps". "Source" is a button with `aria-expanded`, and the source
  is text a screen reader reads line by line. Mermaid 13's text output (`diagram-*/ascii`, 38 KiB
  more) could give a fuller description later.
- **Source** is always one tap away, and the large view's title names the chart.

## The outline

A `diff` fence draws with no dependency. `markdown.js` gives each line a class from its first
character, and `CommentedPart` does the same on its lines.

- `+` added: `--ok-text` on `--tile-ok` at 16 %.
- `-` removed: `--danger-text` on `--tile-danger` at 14 %.
- `!` changed: `--warn-text` on `--tile-warn` at 16 %. `!` is the changed mark of a context diff.
- Any other line is context, in `--text`.

The mark stays as text, so the meaning never rests on colour alone. A visually hidden "Added: ",
"Removed: " or "Changed: " starts each marked line for a screen reader. One fence covers a data
shape (fields added and removed), a file tree (indented paths) and a call tree (indented calls).
`web:check`'s contrast check gains the three text and fill pairs.

## What agents are told

These lines go in the prompt of the step that writes a plan, in a factory's workflow file, such as
the `groom` step of `examples/groom/workflows/groom.toml`:

> When the plan changes how parts call each other or how data moves, add one chart in a
> `mermaid` fence: a `flowchart TD` with Before and After groups for a changed flow, or a
> `sequenceDiagram` for calls between parts. For a changed data shape or file tree, add a `diff`
> fence: `+` added, `-` removed, `!` changed. Use at most two of these. Add none for a change to
> one file or under about 50 lines. Keep a chart under 15 nodes with labels of a few words, and
> start it with an `accTitle:` line.

They are 492 bytes, about 120 tokens, paid once per plan run. The writing guide
([writing.md](../daemon/writing.md)) is the wrong place: the daemon appends it to every run of
every agent, and most runs write no plan. The starters ship the lines in their plan steps, and a
factory edits or drops them there.

## Later slices

1. **The outline.** Not built. `diff` fence colours in `markdown.js` and `CommentedPart`, the
   hidden labels, the contrast pairs, the DESIGN.md Markdown rule, and tests. About 150 lines.
2. **`chart.js` and the Plan section.** Not built. The five packages, a second esbuild entry with
   its own budget, its `asset!` line, a chart slot from `markdown.js` that keeps the `pre` as the
   fallback, the image, the limits, the timer, the note and the theme. The DESIGN.md rule and a
   story come with it. It needs the dependency approved. About 450 lines.
3. **Charts in the lines view.** Not built. The collapsed fence, "Comment on lines", "Source", a
   comment inside a fence, and the `CommentedPart` tests. About 250 lines.
4. **Open large.** Not built. The dialog, zoom, focus and `Esc`. About 200 lines.
5. **What agents are told.** Not built. The prompt lines in the starters' plan steps, and an eval
   case in `examples/writing.eval.toml` that counts plans with at most two views. About 60 lines.

## Open questions

1. **Are the five packages approved?** `@mermaid-js/mermaid-base`, `@mermaid-js/core`,
   `@mermaid-js/shared`, `@mermaid-js/diagram-flowchart` and `@mermaid-js/diagram-sequence`, all
   MIT, 13.0.0 of 2026-12-16. They add 765.6 KiB minified and 279.2 KiB gzip to the binary, loaded only on a page
   with a chart. Recommendation: approve them for slice 2. If they are refused, draw on the server
   with `mermaid-rs-renderer` instead.
2. **One file or split?** Split loads 79 KiB less gzip and draws a flowchart 130 ms sooner on a
   slow phone, but `serve.rs` would need to embed a folder of hashed names. Recommendation: one
   file now, and split only if a phone measurement shows the first chart is slow.
3. **More diagram types?** State and class diagrams cost a package each. Recommendation: none
   until an agent's plan needs one; the source shows meanwhile.
4. **The theme's font in a chart.** Embedding a `woff2` as a `data:` URL in the SVG adds 29.4 KiB
   (Instrument Sans) to each chart. Recommendation: keep the platform's sans.
5. **Charts in the GitHub extension.** Its policy needs `blob:` in `img-src`. Recommendation: wait
   until a person asks for it.
