# Markdown for everything an agent writes

Agents write markdown. The web view renders a small part of it in some places, shows raw `**`
and `##` in others, and shows plain text in the rest. A plan ask shows its plan as numbered raw
lines. This note plans one renderer for all agent text, with GFM and a few named blocks, Mermaid
charts and coloured `diff` fences as its plugins, and comments that still anchor to plan lines.
It builds nothing.

Status: built. Slices 1 to 7 are built.

## What exists

- Before slice 1, `crates/priory-core/web/markdown.js` parsed a subset in 102 lines: paragraphs,
  headings, flat lists, check lists, bold, inline code, fences, links and images. Tables, nested
  lists, italics, quotes and strikethrough showed as raw text. `Markdown` in `components/Text.jsx`
  wrote its HTML string with the view's one `dangerouslySetInnerHTML`. Slice 1 replaced both.
- An open plan ask does not use it. `CommentedPart` in `components/PlanComments.jsx` shows each
  plan file as numbered raw lines, and a comment anchors to a line range
  ([plan-comments.md](plan-comments.md)).
- The page's policy, `WEB_HEADERS` in `crates/priory-core/src/serve.rs`, has
  `script-src 'self'; style-src 'self'; img-src 'self' blob:` and no `'unsafe-eval'`.
- Before slice 1, `dist/app.js` was 808,081 bytes, and `build.mjs` capped it at 790 KiB (808,960
  bytes), so 879 bytes were left. After slice 1 it is 911,202 bytes, under a cap of 940 KiB.

## Where agent text shows

| Place | Today | Change |
| ----- | ----- | ------ |
| An open plan ask's plan (`CommentedPart`) | numbered raw lines | rendered blocks that a tap selects, with no line numbers; "Source lines" shows the numbered raw lines |
| An ask's text and body (`Asks.jsx`) | `markdown.js` subset | full renderer |
| The task page: brief, groom result, plan, story parts (`TaskSections.jsx`) | `markdown.js` subset | full renderer |
| An issue's description (`TaskSections.jsx`) | `markdown.js` subset | full renderer; GitHub and Linear write GFM |
| A note's body, from `notify` (`Desk.jsx`) | paragraphs as plain text | full renderer |
| An abbot's message (`Abbot.jsx`) | plain text | full renderer |
| A person's own message to an abbot (`Abbot.jsx`) | plain text | stays as typed, with autolinks: GFM reads `__init__.py` and `a *b* c` as emphasis |
| A report thread's comments (`Reports.jsx`) | plain text | full renderer for an agent's comment; a person's stays as typed |
| A plan comment (`PlanComments.jsx`) | plain text | stays as typed, with autolinks: a person writes it |
| A memory candidate's text and current text (`Memories.jsx`) | plain text | full renderer, strict: a person accepts it |
| A journal entry whose body is a string (`Journals.jsx`) | `pre` | full renderer, with "Source" to see the stored text |
| A report row (`Reports.jsx`) | `markdown.js` subset | inline marks of a text of one paragraph |
| A pick's note, an acceptance criterion | plain text with autolinks | inline marks of a text of one paragraph |

These stay plain text, with the factory's autolinks where they have them today:

- **One-line rows**: Desk and list rows, a task's reason and tldr, an ask's heading, a batch's
  reasons, the first line of each result in Steps, and every title. A row is one line, so a block
  would break it, and a title is also the document title.
- **The terminal**: it shows a screen of characters, not a document.
- **Inbox events and the trace**: webhook payloads and timings, shown as data.
- **A journal entry whose body is an object**: it stays a `pre` of its JSON.
- **Runbooks** hold no prose an agent writes: their steps are titles and pull request names.

`Markdown` in `components/Md.jsx` is the one component that renders agent markdown, with an
`inline` mode for rows, so every place above changes by swapping a text child for `Markdown`.
`inline` draws the marks of a text that is one paragraph and nothing else. Any other text shows
as written, with its line breaks, so "Keep the API." never hides a second paragraph.

Three rules say how a place draws its text:

- **A person approves or accepts it: strict.** Nothing of its source is hidden: a link shows its
  full address, a link with a title, an empty label and every image show as their source, a
  fence wraps, and a character that shows nothing shows as its code point. A plan ask's plan is
  strict, since the person approves it. A memory candidate's text and current text are strict,
  since the accepted text reaches every later run.
- **A person picks an option: not strict.** An ask's text, a report row and a pick's note sit
  beside options. The answer is the option, a label the person reads as plain text, and the agent
  text around it is not adopted. "Pick all recommended" sends each row's recommended option, which
  each row shows by name.
- **A person typed it: as typed.** It shows with autolinks and line breaks, never as markdown, since
  GFM would change `Fix __init__.py`, `src/**/*.ts` and `C:\_tmp\*.log`. This covers a person's
  message to an abbot, a person's comment in a report thread, and every plan comment. A report
  thread's comment is markdown only when its author is `agent`.

## The parser

Every number comes from the probe scripts in the mockups folder, run on 2026-12-23 with esbuild
0.28.2 and `--minify`, React left out because `app.js` already holds it. One corpus tested each
feature: a table, a check list, a nested list, a fence, an `<img onerror>` and a `<script>` line,
and a `javascript:` link.

| Option | License, last release | Added, min / gzip | Tables, check lists, nested lists | Raw HTML | `javascript:` link | Source lines per block |
| ------ | --------------------- | ----------------- | --------------------------------- | -------- | ------------------ | ---------------------- |
| Grow `markdown.js` | ours | 3.8 / 1.8 KiB today | no, only when every item is one, no | escaped | text | to write |
| `markdown-it` 15.2.1 with `markdown-it-task-lists` 2.1.1 | MIT 2026-12-23, ISC 2018-03-06 | 104.1 / 42.2 KiB | yes, yes, yes | escaped with `html: false` | dropped | `map` on blocks, list items and rows |
| `micromark` 4.0.3 with `micromark-extension-gfm` 3.0.0 | MIT 2026-09-26, MIT 2023-06-26 | 73.2 / 21.0 KiB | yes, yes, yes | escaped | dropped | none: it writes HTML |
| `marked` 18.4.4 | MIT 2026-12-22 | 64.2 / 20.5 KiB | yes, yes, yes | **passed through** | **kept** | none |
| `react-markdown` 10.1.0 with `remark-gfm` 4.0.1 | MIT 2025-03-07, MIT 2025-02-10 | 162.9 / 49.6 KiB | yes, yes, yes | escaped | dropped | `node.position` in each component |
| `mdast-util-from-markdown` 2.1.0 with GFM and directives, rendered by our own component | MIT | 97.0 / 27.6 KiB | yes, yes, yes | shown as text | shown as text | `position` on every node |

None of them uses `eval` or `new Function`. `marked` needs a sanitizer to be safe, so it is out.

Recommendation: **`mdast-util-from-markdown` with `mdast-util-gfm`, `micromark-extension-gfm`,
`micromark-extension-directive` and `mdast-util-directive`, rendered to React elements by one
component of our own, `Md.jsx`, of about 150 lines.**

- It is the parser under remark and `react-markdown`, without the HTML tree in between. Every
  node carries its source lines, which comments need.
- Our component writes React elements, never an HTML string, so the view's one
  `dangerouslySetInnerHTML` goes away. A link that is not `https:` and any raw HTML show as text,
  as DESIGN.md asks today. Text nodes still pass through `Linked`, so factory autolinks keep
  working.
- `react-markdown` is the same parser with a larger pipeline: 22 KiB more gzip for one feature,
  remark plugins, which this view does not need. It is the fallback if a person wants them.
- `markdown-it` is fresh and complete, but it writes HTML strings, so the view would keep
  `dangerouslySetInnerHTML`. Its task-list plugin has had no release since 2018.
- Growing `markdown.js` means writing tables, nested lists, emphasis rules and line positions by
  hand. That is a second CommonMark parser to keep correct.
- The five direct packages bring 48 in all, every one MIT. The largest is
  `micromark-core-commonmark` at 27 KiB. `decode-named-character-reference` decodes an entity
  name through a detached element's `innerHTML` in its browser build. It reads only names of
  letters and digits, and no violation came from it.

Two rules come with directives. `10:30` and `key:value` parse as text directives, so a text or
leaf directive always renders as its own source text. Tests cover both. Only container
directives (`:::name`) are blocks.

A demo plan of 53 lines parses in 3.9 ms on a desktop, and a 64 KB plan, the size a part is cut
at, in 138 ms. `md.js` caches the tree of the last 200 texts, so a refresh does not parse again.

A newline inside a paragraph breaks the line, as GitHub shows a comment and as `markdown.js` did.
CommonMark would join the two lines.

### Limits

The parser's time grows with the square of some shapes, measured on a server:

| Text, about 65 KB | Time |
| ----------------- | ---- |
| Nested emphasis after an HTML block that holds a fence | 48 s |
| Setext headings, `a` then `=`, repeated | 34 s |
| A quote's first line, then lazy lines | 25 s |
| 64 KB of nested emphasis | 121 s, then a `RangeError` |

10,000 nested quotes threw at once. Slice 1 first scanned each text for these shapes before it
parsed it, but a scan that copies the parser's rules keeps missing shapes: the first three passed
it. So `md.js` bounds the time itself, not the shapes:

- **Up to 1 KiB**, a text parses on the page's thread. Its size bounds its time: the worst of the
  shapes above at 1 KiB parses in 28 ms on that server, and at 2 KiB in 91 ms. Short texts, most
  asks and rows, so draw rendered at once.
- **Longer texts** parse in `dist/md-worker.js`, one at a time. The text shows as plain text while
  it parses, then renders. A parse that runs past 1 s stops the worker, and the text stays plain.
  The next text starts a new worker. Every shape above stops at the deadline. The page starts the
  worker, 128,124 bytes, only when it first shows a text over 1 KiB. It is built with the
  packages' `worker` exports, since a worker has no `document`.
- **Over 64 KiB**, a text shows as plain text without a parse.

A 53-line plan parses in under 5 ms in the worker. A 64 KB plan of prose and lists parses in about
0.3 s, and one dense with tables and links in about 1.25 s, so that one stays plain on that
server. The page's policy already allows the worker, with `worker-src 'self'`, and the offline
cache keeps its file. A worker that cannot load leaves every long text plain.

A text that throws as it renders shows as plain text, and the rest of the page stays drawn.
`Md.jsx` also stops at 32 levels of nodes, and shows a deeper node as its source text. A node
shown as its source goes through the same path as text, so it keeps its autolinks and line breaks.

### What loads when

The prototype bundle with the renderer is 914,474 bytes, 108.5 KB more than today, 30.6 KiB more
gzip. The old `markdown.js` leaves the bundle with it.

- **The parser and `Md.jsx` go in `app.js`.** Agent text is on the first screen of the Desk, an
  ask and a task. Loading it later would draw raw text and then jump. Slice 1 raises `BUDGET`
  from 790 KiB to 940 KiB, with a comment, as earlier budget raises did: 110 KiB for the parser
  and 40 KiB for slices 2 to 6.
- **Mermaid loads only on a page with a chart**, as `dist/chart.js`: 765.6 KiB, 279.2 KiB gzip.
  The page imports it the first time it shows a `mermaid` fence, and shows the fence as code
  until then.
- **`diff` fences and named blocks** cost no package: they are cases in `Md.jsx`.

## MDX

MDX compiles a document to JavaScript that the page runs. Measured: `@mdx-js/mdx` 3.1.1 adds
443.1 KiB, 131.2 KiB gzip. Under the real policy, `evaluate` threw `EvalError` and the page
reported a `script-src eval` violation. Allowing it would need `'unsafe-eval'` for every page.
Compiling on the daemon and serving the result as a `'self'` script would run agent code with the
person's token. Agent text is untrusted, so MDX is rejected.

What a person loses is components with props, expressions and imports in agent text. A fixed set
of named blocks gives the parts a plan needs, in plain markdown that GitHub shows as text:

| Block | Markdown | Renders as |
| ----- | -------- | ---------- |
| A callout | `:::callout{kind=risk}` ... `:::` | a box with an icon and "Risk"; `kind` is `note`, `risk` or `decision` |
| A collapsible part | `:::details[Why not an offset]` ... `:::` | a `details` row, closed |
| A before and an after | `:::before` ... `:::` then `:::after` ... `:::` | two labelled boxes, stacked on a phone, side by side from 900 px |
| A chart | a `mermaid` fence | the chart, below |
| An outline | a `diff` fence | coloured lines, below |

A name the view does not know shows its source as code. So does a block whose last line is not a
fence of at least its opening's colons, since the parser closes an open block at the end of its
parent, and a named block inside another. So does a block that holds an opening of at least its
own colons: the parser ends an unclosed `:::details` at a later `:::callout`'s fence, so the
fences cannot say which block they close. An opening of fewer colons nests and leaves the outer
block drawn. The opening line must be exactly the form in the table,
such as `:::callout{kind=risk}`: the parser keeps the last value of a repeated key and drops some
text, so `{kind="risk: deletes prod" kind=note}` would otherwise draw a plain Note. A text with
more than 100 blocks shows them all as source, and a `diff` fence of more than 1,000 lines draws
as plain code: each costs the page's thread. A new block is a case in `Md.jsx` and a line
in DESIGN.md, reviewed like any component.

A closed details part in a plan says how much it holds, as "3 more lines, 41 words" at the end of
its row, and its text stays in the page. An empty label shows the block as source. Like a chart, it never feeds `planUnread`: the options wait for the
plan of the ask's revision to be read, not for each part to be opened.

## A rendered plan, with comments on its lines

The open ask renders the plan with the same component, and comments still anchor to source lines,
so the daemon, `lineAnchor` and the quote check stay as they are.

- **Blocks.** Each top-level block is a row: a heading, a paragraph, a fence, a callout. A list
  shows one row per item, nested items inside it. A table is one row. No line number shows beside
  the rendered plan: a person asked for the markdown alone, and "Source lines" keeps the numbers.
- **Selecting.** A tap on a block selects its lines, from its first to its last. A tap on another
  block extends the selection to cover both, and a tap inside the selection clears it. A tap on a
  table row selects only that row's line, so a person comments on one row. A visually hidden
  button on each row, named by its lines, is the keyboard's way in. A tap on the comment box or a
  comment selects nothing, and while the field holds words a tap keeps its lines. Until those words
  are sent or cancelled, no shortcut acts on the ask, and a held key brings the comment on screen
  with the reason. A comment on a part that a new revision drops shows its words with Discard.
- **Where a comment shows.** Under the row that holds the comment's last line, as today. A line
  between blocks, such as a blank one, belongs to the row above it.
- **Source lines.** A toggle beside the note shows the numbered raw lines, as today, for a comment
  on one line of a long block, such as one node of a chart.
  A selection made while the plan still parses keeps the source lines, so the comment box stays.
  A comment not yet sent survives a new revision, by ask and part, in whichever order the ask's
  revision and the task's plan arrive. Its selection moves to the one place its quote now sits.
  When the quote is gone or sits in more than one place, even on its old lines, the text stays, the
  selection clears, and one line says that its lines changed, so a comment never goes on lines the
  person did not pick. The field takes back its focus and caret when it returns, or the note takes
  the focus, and the keys typed meanwhile press no option. While a new revision parses in the
  worker, the part shows its numbered lines.
  A comment quotes at most 4 KB, so a longer block takes one only through its source lines.
- **Nothing hidden.** A person approves a plan by what it shows, so every character of its source
  shows. A link with a title or an empty label, and every image, show as their source. Any other
  link shows its full address. A fence wraps its long lines. A character that shows nothing or
  reorders text, raw or from an entity such as `&ZeroWidthSpace;`, shows as its code point, such
  as `<U+200B>`: every format, control and default-ignorable character, and the blank Braille
  cell U+2800. An emoji's U+FE0F and the joiners inside an emoji sequence stay, so emoji draw. A test draws every node type and fails when a word of the source is missing, so the
  blocks of later slices (callouts, charts, outlines) keep this rule in a plan.
- **Line ends.** The daemon numbers lines at `\n` only, so the parser reads `\r\n` as `\n` and a
  lone `\r` as a space.

The mockups show a comment on a table row selecting line 38 only.

## Charts

The first round of this note measured the renderers. Its numbers still hold:

| Option | License, last release | Size, min / gzip | Violations under the policy |
| ------ | --------------------- | ---------------- | --------------------------- |
| `@mermaid-js/mermaid-base` with `diagram-flowchart` and `diagram-sequence` 13.0.0, one file | MIT, 2026-12-16 | 765.6 / 279.2 KiB | 0 as an image, 1 per chart in the DOM |
| The same, split | MIT, 2026-12-16 | 536.0 / 200.7 KiB, 20 files | 0 as an image |
| `mermaid` 13.0.0 with every diagram, split | MIT, 2026-12-16 | 547.4 / 214.7 KiB for a flowchart and a sequence | 0 as an image |
| `@mermaid-js/tiny` 12.4.1 | MIT, 2026-12-01 | 2,995.7 / 817.2 KiB | 20 or more even as an image |
| `beautiful-mermaid` 1.1.3 | MIT, 2026-02-26 | 1,593.6 / 482.5 KiB | 0 as an image, 2 per chart in the DOM |
| `mermaid-rs-renderer` 0.3.1 on the daemon | MIT, 2026-07-06 | 0 in the page; 34 crates | not measured |

With the CPU slowed four times at 390 px, the recommended file loads in 422 ms and draws a
flowchart in 451 ms and a sequence in 91 ms.

The built `dist/chart.js` is 785,658 bytes. Mermaid 13 draws without a document, so its tests run
on Node against the committed file.

- **Drawn as an image.** `chart.js` renders the SVG string with `securityLevel: "stricter"`, and
  shows it as `<img src="blob:...">`. An SVG image runs no script and loads nothing, and the
  page's `style-src` does not reach its own styles. Inserting the SVG into the page breaks
  `style-src-attr` once per chart. Mermaid 13 draws HTML in a label as its text without an
  extension, so `htmlLabels` is gone. Under `"strict"`, a `click` link and an `img:` shape kept
  their `https:` address in the SVG. `"stricter"` keeps only relative ones, which an image never
  loads either.
- **What the chart's text cannot set.** Mermaid ignores `securityLevel`, `maxTextSize` and
  `maxEdges` in an `%%{init}%%` directive or front matter. `chart.js` adds the theme, its
  variables and CSS, and the font to that list, so a chart keeps the page's colours.
- **Limits.** `maxTextSize: 20000` and `maxEdges: 500` refuse oversized charts: a 1 MB chart in
  under 1 ms. `Md.jsx` checks the same limit of characters first, so a longer chart never loads
  `chart.js`. A 3 s timer races the render once the module has loaded, so a slow download never
  fails a chart: the fence shows as code until the module comes. A module that does not load is
  tried again on the next chart and when the page reads again. Until then its note says why:
  "you are offline, and this device has not saved the code that draws charts yet" when the
  browser has no network, and "the code that draws charts did not load, so reload the page"
  otherwise. A timer cannot stop a layout once
  it starts, so the limits bound it first. The note says which limit and the size found, such as
  "it has 23,013 characters, over the limit of 20,000".
- **Theme.** Colours are the theme's tokens, resolved to `rgb()` through a probe element. The
  chart uses the platform's sans, because an image cannot load the page's fonts.
- **Failure.** A chart that does not parse, is over a limit, times out or whose module does not
  load stays as code, under one
  note in `--warn-text` that names the plan line, such as "This chart did not draw: line 19 does
  not parse." A chart never feeds `planUnread`, so approving is never blocked by one.
- **Size.** The chart fits its box, but never under 75 % of its own size, so a label of 14 px
  never draws under about 10 px. Past that, it scrolls sideways in its box, which a keyboard
  reaches. A 5-node `flowchart LR` shrank its labels to about 4 px at 390 px before this rule.
- **In a plan.** Strict text hides nothing a person approves, so a chart there follows three more
  rules. A chart whose source holds a character that shows nothing or reorders text, raw or on
  the fence's opening line, stays as code under the note "it holds a character that shows nothing
  or reorders text", since the image would show `A[pay \u202E001]` as "pay 100". A chart whose
  fence has words after `mermaid` on its opening line, or whose source styles, configures or
  comments, still draws, but its Source row starts open under the note "This chart sets styles or
  holds text that the drawing may not show." A transparent `style`, a `classDef` of opacity 0, an
  init that hides participants and a `%%` comment can each hide a step. One check finds them: the
  source names `%%`, `---`, `style`, `class`, `:::`, `@{`, a colour, `fill`, `stroke`, `opacity`,
  `font`, `hide`, `init`, `config`, `theme`, `link`, `box` or `rect`. It errs towards opening. The
  count includes the opening line's words.
- **Reading.** Its `alt` is its `accTitle` when it has one, else its kind
  and its number of lines, and a bar under the chart shows it. "Source" in that bar is a closed
  `details` that holds the fence as code. In strict text the bar also counts its lines and words,
  as a closed named block does, so a plan hides nothing it does not count. "Open large" on that
  bar opens a modal `dialog` with the same image, which mounts only while it is open. It opens at
  the zoom that fits its box, never over the chart's own size. Zoom runs from 25 to 400 % and keeps
  the box's centre in place. The box scrolls to pan, by wheel, keys or one finger, and two fingers
  pinch it, since the box takes only pans from the browser. Close and `Esc` close it and put the
  focus back on "Open large". The dialog sits under `body`, so no scroll reaches the page behind.
- **Theme changes.** A chart draws again when the person changes the theme or the mode, or the
  system turns dark, since its colours are fixed in the image.
- **Offline.** The service worker's install skips `chart.js`, 785,658 of the 2,053,230 bytes it
  would fetch, since many people never see a chart. The server serves the file at
  `/chart.<hash>.js` alone, where `<hash>` is the first 12 hex digits of the SHA-256 of its bytes
  and `dist/chart.hash` holds it. `app.js` imports that path. The worker serves the path cache
  first and keeps the first copy a page fetches in its shell, in place of other builds' copies.
  A page of one release therefore never draws with another's file: the server refuses an older
  hash, and the kept copy answers only its own. A new shell drops the copy with the older shells,
  and the next chart fetches it again.
- **On a phone.** A `flowchart TD` keeps its text readable at 390 px. A Before group above an
  After group, joined by `before ~~~ after`, stacks them. The mockups show this plan at 390 px.

## The outline

In a box 600 px or wider, such as an ask on a desktop, a `diff` fence is split: old lines on the
left and new lines on the right, each side numbered, with removed and added lines paired row by
row. A hunk header sets the numbers. A narrower box keeps the unified view, and so does a diff inside a before and after pair that sits side by side. A person reviewing the slice asked for this
on a desktop. A `diff` fence colours each line by its first character: `+` added on `--tile-ok` at
16 %, `-` removed on `--tile-danger` at 14 %, and `!` changed on `--tile-warn` at 16 %. The text stays
`--text`. The mockups coloured it `--ok-text`, `--danger-text` and `--warn-text`, but in light mode
those reach 3.55:1 to 4.47:1 on these tints over `--raised`, and `--ok-text` reaches only 4.59:1 on
`--raised` alone. `--text` reaches 4.5:1 on every tint up to 29 %. The mark stays as text, and a
visually hidden "Added: ", "Removed: " or "Changed: " starts each marked line, so the meaning
never rests on colour. One fence covers a data shape, a file tree and a call tree. `web:check`'s
contrast check gains the three pairs, `--text` on each tint.

## What agents are told

These lines go in the prompt of the step that writes a plan, in a factory's workflow file, such as
the `groom` step of `examples/groom/workflows/groom.toml`:

> Write the plan in GitHub markdown: headings, short lists, and a table when you compare things.
> When the plan changes how parts call each other or how data moves, add one chart in a `mermaid`
> fence. Use a `flowchart TD` with a Before group above an After group for a changed flow, or a
> `sequenceDiagram` for calls between parts. For a changed data shape or file tree, add a `diff`
> fence with `+` added, `-` removed and `!` changed lines. Use at most two of these, and none for
> a change to one file or under about 50 lines. Keep a chart under 15 nodes, with labels of a few
> words, and start it with an `accTitle:` line. Put a risk in a `:::callout{kind=risk}` block.
> When the plan changes a screen you can run, save a before and an after screenshot beneath
> .priory/ and put both in one paragraph, as `![Before: 12 rows](.priory/before.png) ![After: 24
> rows](.priory/after.png)`. Add a video only when the ticket asks for one.

They took the `groom` prompt from 231 to 896 bytes: 665 bytes, about 165 tokens, paid once per
plan run. The screenshot lines, added with [an ask's pictures](../daemon/asks.md#pictures-in-an-ask),
take it to 1,155 bytes, and the eval below ran before them. It is the only starter step that writes a plan in prose: `plan-batch` sends its plan as
`result(batch)` fields. The writing guide ([writing.md](../daemon/writing.md)) is the wrong place
for them: the daemon appends it to every run of every agent, and most runs write no plan. The
guide gains one shorter line instead, "Your text renders as GitHub markdown everywhere a person
reads it.", 69 bytes or about 17 tokens on every run, which takes it from 1,154 to 1,223 bytes.

`examples/groom/groom.eval.toml` runs the `groom` step with and without these lines, both with the
guide. Its `fences` setting names the `mermaid` and `diff` fences of the result
([prompt-evals.md](../reference/prompt-evals.md)). One ticket moves webhook delivery from the
request to an outbox and a worker, which deserves a chart. The other changes one function of about
20 lines, which deserves none. The eval sits beside the starter and not in
`examples/writing.eval.toml`, since that file's variants turn the guide on and off, not the
step's prompt.

On Sonnet, the starter's model, the lines brought a chart to all three webhook plans and an outline
to two, and no fence to any small plan. Without them, no plan held a fence. A replayed webhook plan's chart
drew with `dist/chart.js` on Node. On Haiku, the webhook plans drew one chart in three and an outline in all three,
and the small plans stayed plain. Three runs per case show a direction, not a rate.

<!-- priory eval groom.eval.toml -->
Model `sonnet`, runs per case: 3, $0.9174 spent.

| Case | Variant | Expected | Hits | What the agent did |
| ---- | ------- | -------- | ---- | ------------------ |
| queued-webhooks | old | result mermaid diff | 0/3 | result plain 3 |
| queued-webhooks | new | result mermaid diff | 2/3 | result mermaid diff 2, result mermaid 1 |
| local-midnight | old | result plain | 2/3 | result plain 2, result plain before the prompt 1 |
| local-midnight | new | result plain | 3/3 | result plain 3 |
<!-- /priory eval -->

## Later slices

Each slice ships alone, and each makes something a person sees better.

1. **One renderer.** Built. The five parser packages, `md.js` with its worker and deadline, `Md.jsx` with
   `Markdown` and its `inline` mode, the budget raise, `markdown.js` and its
   `dangerouslySetInnerHTML` removed, and its tests ported, the directive rules included. Every
   place that rendered markdown gains tables, nested lists, emphasis, quotes and strikethrough.
   Until slice 5, a `mermaid` fence shows as code.
2. **A rendered plan ask.** Built. `CommentedPart` on blocks, a table row's own pick, the
   "Source lines" toggle, and their tests. Slice 4 took the line numbers away from the rendered
   blocks, which a tap now selects. A part shows its source lines while the worker parses
   it, and when it does not parse.
3. **Every other place.** Built. Notes, abbot messages, an agent's report thread comments, memory
   candidates (strict) and string journal bodies on `Markdown`, a journal's with a Source toggle;
   report rows, criteria and pick notes on its `inline` mode. A person's own message to an abbot,
   a person's thread comment and every plan comment stay as typed: `snake_case_name`, `*.rs` and
   `src/*.rs or tests/*.rs` would keep their characters as markdown, but `__init__.py` would turn
   bold.
4. **Named blocks and the outline.** Built. Callout, details, before and after, the `diff`
   colours, the contrast pairs and the DESIGN.md Markdown rules, with the blocks in the demo's
   seed.
5. **Charts.** Built. The Mermaid packages, `dist/chart.js` with its budget of 800 KiB and its
   `asset!` line, the image under `"stricter"`, the limits, timer, theme and note, the Source
   row, the smallest size, the plan rules, and the fifth service worker shell. `app.js` grew by
   3,238 bytes for the loader, the chart and its rules.
6. **Open large.** Built. The dialog under `body`, its zoom from the fitting size, the pan box
   with its pinch, Close, `Esc` and the focus back on the button. `app.js` grew by 2,413 bytes.
7. **What agents are told.** Built. The lines in the `groom` step's prompt, the line in the
   starters' writing guide, the eval's `fences` setting, and `examples/groom/groom.eval.toml`.

## Open questions

1. **Are the parser packages approved?** `mdast-util-from-markdown` 2.1.0 (2026-10-03),
   `mdast-util-gfm` 3.1.0 (2025-02-10), `micromark-extension-gfm` 3.0.0 (2023-06-26),
   `micromark-extension-directive` 4.0.0 (2025-02-27) and `mdast-util-directive` 3.2.1
   (2026-11-20), all MIT, 48 packages in all, 97.0 KiB minified and 27.6 KiB gzip.
   Approved by a person on 2026-12-23 for slice 1.
2. **May `app.js` grow by about 110 KiB?** Approved by a person on 2026-12-23: to 900 KiB, since
   the text of every page needs the parser on its first draw. On 2026-12-24 a person raised it to
   940 KiB for slices 2 to 6, since nothing in the approved packages frees more than 2 KB.
3. **Are the Mermaid packages approved?** `@mermaid-js/mermaid-base`, `core`, `shared`,
   `diagram-flowchart` and `diagram-sequence` 13.0.0, all MIT, 2026-12-16, loaded only with a
   chart. Approved by a person on 2026-12-23 for slice 5.
4. **One chart file or split?** Split saves 79 KiB gzip but adds 20 files of changing names to
   `serve.rs`. Recommendation: one file until a phone shows the first chart is slow.
5. **Charts and blocks in the GitHub extension.** Its `img-src 'self'` has no `blob:`.
   Recommendation: render markdown there with slice 1's component, and charts only once a person
   asks.
