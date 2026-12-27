# Markdown for agent text

Agents write GitHub markdown, and the web view renders it in one component, `Markdown` in
`crates/priory-core/web/components/Md.jsx`. It takes GFM, four named blocks, Mermaid charts and
coloured `diff` fences, and a plan ask's comments still anchor to the plan's lines. Agent text is
untrusted, so the component writes React elements and never an HTML string, and nothing in agent
text can run code or load a file. This page explains where agent text renders and how, the
parser's limits, the charts, and what agents are told. The look of each part is in
[DESIGN.md](../../DESIGN.md#markdown).

## Where agent text shows

| Place | How it draws |
| ----- | ------------ |
| An open plan ask's plan (`CommentedPart` in `PlanComments.jsx`) | Strict, as blocks that a tap selects, with no line numbers. "Source lines" shows the numbered raw lines |
| A plan on the task page (`TaskSections.jsx`) | Strict, wherever it shows |
| An ask's text and body (`AskSections.jsx`) | Rendered |
| The task page: brief, groom result and the plan step's summary (`TaskSections.jsx`) | Rendered |
| An issue's description (`TaskSections.jsx`) | Rendered: GitHub and Linear write GFM |
| A pull request's description on the review page (`Description.jsx`) | Rendered, with named blocks as their source |
| A step's result in the task's thread (`Thread.jsx`), and a desk card's last result (`Desk.jsx`) | Rendered |
| A note's body, from `notify` (`Desk.jsx`) | Rendered |
| An abbot's message (`Abbot.jsx`) | Rendered |
| An agent's comment in a report thread (`Reports.jsx`) | Rendered, only when its author is `agent` |
| A memory candidate's text and current text (`Memories.jsx`) | Strict: a person accepts it |
| A journal entry whose body is a string (`Journals.jsx`) | Rendered, with "Source" to see the stored text |
| A report row, a pick's note, an acceptance criterion | `inline` |
| A person's own message to an abbot, a person's comment in a report thread, every plan comment | As typed, with autolinks |

These stay plain text, with the factory's autolinks where they have them:

- **One-line rows**: Desk and list rows, a task's reason and tldr, an ask's heading, a batch's
  reasons, and every title. A row is one line, so a block would break it, and a title is also the
  document title.
- **The terminal**: it shows a screen of characters, not a document.
- **Inbox events and the trace**: webhook payloads and timings, shown as data.
- **A journal entry whose body is an object**: it stays a `pre` of its JSON.
- **Runbooks** hold no prose an agent writes: their steps are titles and pull request names.

`inline` draws the marks of a text that is one paragraph and nothing else. Any other text shows as
written, with its line breaks, so "Keep the API." never hides a second paragraph.

### Strict, rendered and as typed

Three rules say how a place draws its text:

- **A person approves or accepts it: strict.** Nothing of its source is hidden. A link shows its
  full address. A link with a title, a link with an empty label, and every image show as their
  source. A fence wraps its long lines, and its language line always shows. A character that shows
  nothing or reorders text, raw or from an entity such as `&ZeroWidthSpace;`, shows as its code
  point, such as `<U+200B>`. That covers every format, control and default-ignorable character, and
  the blank Braille cell U+2800. An emoji's U+FE0F and the joiners inside an emoji sequence stay, so
  emoji draw. A test draws every node type and fails when a word of the source is missing, so every
  block keeps this rule in a plan.
- **A person picks an option: rendered, not strict.** An ask's text, a report row and a pick's note
  sit beside options. The answer is the option, a label the person reads as plain text, and the
  agent text around it is not adopted. "Pick all recommended" sends each row's recommended option,
  which each row shows by name.
- **A person typed it: as typed.** It shows with autolinks and line breaks, never as markdown, since
  GFM would change `Fix __init__.py`, `a *b* c`, `src/**/*.ts` and `C:\_tmp\*.log`.

A text from outside Priory, such as a pull request's description, renders with `blocks` off: a
named block shows as its source, so a text from outside never speaks as Priory.

## The parser

`crates/priory-core/web/md.js` parses with `mdast-util-from-markdown`, `mdast-util-gfm`,
`micromark-extension-gfm`, `micromark-extension-directive` and `mdast-util-directive`, all MIT.
Every node carries its source position, which comments need. The page's policy, `WEB_HEADERS` in
`crates/priory-core/src/serve.rs`, has `script-src 'self'`, `style-src 'self'` and
`img-src 'self' blob:`, and no `'unsafe-eval'`, so no part may need `eval`. `Md.jsx` draws the tree:

- Raw HTML, and a link or image whose target is not `https:`, show as their source text.
- An image loads only when it names a picture Priory stored with its ask
  ([Pictures in an ask](asks.md#pictures-in-an-ask)). Outside strict text, an `https:` image shows
  its alt text and its host.
- A link shows its host after its text, unless its text is its address.
- Text nodes still pass through the factory's autolinks, cut into pieces of at most 2,048
  characters at a space, since autolinking takes time that grows with the square of a piece.
- A newline inside a paragraph breaks the line, as GitHub shows a comment. CommonMark would join
  the two lines.
- A text from a file, a plan part or a brief, takes `flow`: its paragraph's lines join, as GitHub
  shows a Markdown file, so a plan wrapped at 100 columns fills a wide page. Two spaces or a
  backslash at a line's end still break it. A plan comment still names the source lines of its
  block, and "Source lines" shows them as written.
- Headings draw two levels down, at most at `h5`, under the page's own headings.
- The daemon numbers lines at `\n` only, so the parser reads `\r\n` as `\n` and a lone `\r` as a
  space.
- `decode-named-character-reference` decodes an entity name through a detached element's
  `innerHTML` in its browser build. It reads only names of letters and digits, and no policy
  violation came from it.
- `10:30` and `key:value` parse as text directives, so a text or leaf directive always renders as
  its own source text. Tests cover both. Only container directives (`:::name`) are blocks.

`md.js` caches the tree of the last 200 texts, so a refresh does not parse again. A demo plan of 53
lines parses in 3.9 ms on a desktop.

## Limits

The parser's time grows with the square of some shapes, measured on a server:

| Text, about 65 KB | Time |
| ----------------- | ---- |
| Nested emphasis after an HTML block that holds a fence | 48 s |
| Setext headings, `a` then `=`, repeated | 34 s |
| A quote's first line, then lazy lines | 25 s |
| 64 KB of nested emphasis | 121 s, then a `RangeError` |

10,000 nested quotes threw at once. A scan for these shapes before the parse kept missing shapes,
so `md.js` bounds the time itself, not the shapes:

- **Up to 1 KiB**, a text parses on the page's thread. Its size bounds its time: the worst of the
  shapes above at 1 KiB parses in 28 ms on that server, and at 2 KiB in 91 ms. Short texts, most
  asks and rows, so draw rendered at once.
- **Longer texts** parse in `dist/md-worker.js`, one at a time. The text shows as plain text while
  it parses, then renders. A parse that runs past 1 s stops the worker, and the text stays plain.
  The next text starts a new worker. Every shape above stops at the deadline. The page starts the
  worker only when it first shows a text over 1 KiB. It is built with the packages' `worker`
  exports, since a worker has no `document`. The worker sends no tree deeper than 500 levels, which
  a browser cannot copy, so such a text stays plain.
- **Over 64 KiB**, a text shows as plain text without a parse.

A 53-line plan parses in under 5 ms in the worker. A 64 KB plan of prose and lists parses in about
0.3 s, and one dense with tables and links in about 1.25 s, so that one stays plain on that
server. The page's policy allows the worker, with `worker-src 'self'`, and the offline cache keeps
its file. A worker that cannot load or that throws leaves the texts it holds plain, and a later
text starts a new one. After 3 such failures, every text over 1 KiB stays plain until the page
loads again.

A text that throws as it renders shows as plain text, and the rest of the page stays drawn.
`Md.jsx` also stops at 32 levels of nodes, and shows a deeper node as its source text. A node shown
as its source goes through the same path as text, so it keeps its autolinks and line breaks.

### What loads when

- **The parser and `Md.jsx` are in `app.js`.** Agent text is on the first screen of the Desk, an ask
  and a task. Loading it later would draw raw text and then jump.
- **Mermaid loads only on a page with a chart**, as `dist/chart.js`. The page imports it the first
  time it shows a `mermaid` fence, and shows the fence as code until then.
- **`diff` fences and named blocks** cost no package: they are cases in `Md.jsx`.

## Named blocks

A fixed set of named blocks gives the parts a plan needs, in plain markdown that GitHub shows as
text:

| Block | Markdown | Renders as |
| ----- | -------- | ---------- |
| A callout | `:::callout{kind=risk}` ... `:::` | a box with an icon and "Risk"; `kind` is `note`, `risk` or `decision` |
| A collapsible part | `:::details[Why not an offset]` ... `:::` | a `details` row, closed |
| A before and an after | `:::before` ... `:::` then `:::after` ... `:::` | two labelled boxes, stacked on a phone, side by side from 900 px |
| A chart | a `mermaid` fence | the chart, see [Charts](#charts) |
| An outline | a `diff` fence | coloured lines, see [The outline](#the-outline) |

A container directive shows its source as code when:

- the view does not know its name;
- its last line is not a fence of at least its opening's colons, since the parser closes an open
  block at the end of its parent;
- it sits inside another named block;
- it holds an opening of at least its own colons: the parser ends an unclosed `:::details` at a
  later `:::callout`'s fence, so the fences cannot say which block they close. An opening of fewer
  colons nests and leaves the outer block drawn;
- its opening line is not exactly the form in the table, such as `:::callout{kind=risk}`, with
  only trailing spaces after it. The parser keeps the last value of a repeated key and drops some
  text, so `{kind="risk: deletes prod" kind=note}` would otherwise draw a plain Note;
- it is a `details` with an empty label;
- its text holds more than 100 blocks, which then all show as source.

A `diff` fence of more than 1,000 lines draws as plain code. Each costs the page's thread. A new
block is a case in `Md.jsx` and a line in DESIGN.md, reviewed like any component.

A closed details part says how much it holds, as "3 more lines, 41 words" at the end of its row,
and its text stays in the page. Like a chart, it never feeds `planUnread`: the options wait for the
plan of the ask's revision to be read, not for each part to be opened.

## A rendered plan, with comments on its lines

The open ask renders the plan with the same parser, and comments still anchor to source lines, so
the daemon, `lineAnchor` and the quote check work on lines
([plan-comments.md](../design/plan-comments.md)).

- **Blocks.** Each top-level block is a row: a heading, a paragraph, a fence, a callout. A list
  shows one row per item, nested items inside it. A table is one row. No line number shows beside
  the rendered plan, and "Source lines" keeps the numbers.
- **Selecting.** A tap on a block selects its lines, from its first to its last. A tap on another
  block extends the selection to cover both, and a tap inside the selection clears it. A tap on a
  table row selects only that row's line, so a person comments on one row. A visually hidden
  button on each row, named by its lines, is the keyboard's way in. A tap on the comment box or a
  comment selects nothing, and while the field holds words a tap keeps its lines. Until those words
  are sent or cancelled, no shortcut acts on the ask, and a held key brings the comment on screen
  with the reason. A comment on a part that a new revision drops shows its words with Discard.
- **Where a comment shows.** Under the row that holds the comment's last line. A line between
  blocks, such as a blank one, belongs to the row above it.
- **Source lines.** A toggle beside the note shows the numbered raw lines, for a comment on one
  line of a long block, such as one node of a chart. A part that does not parse, or that still
  parses, shows its numbered lines. A selection made while the plan still parses keeps the source
  lines, so the comment box stays.
- **A new revision.** A comment not yet sent survives a new revision, by ask and part, in whichever
  order the ask's revision and the task's plan arrive. Its selection moves to the one place its
  quote now sits. When the quote is gone or sits in more than one place, even on its old lines, the
  text stays, the selection clears, and one line says that its lines changed, so a comment never
  goes on lines the person did not pick. The field takes back its focus and caret when it returns,
  or the note takes the focus, and the keys typed meanwhile press no option.
- **Quote size.** A comment quotes at most 4 KB, so a longer block takes one only through its
  source lines. The ask says "These lines are over 4 KB, more than a comment can quote. Open Source
  lines and pick fewer lines."

## Charts

A `mermaid` fence draws as a flowchart or a sequence diagram with
`@mermaid-js/mermaid-base`, `@mermaid-js/diagram-flowchart` and `@mermaid-js/diagram-sequence`,
built into one file, `dist/chart.js`. Mermaid 13 draws without a document, so its tests run on Node
against the committed file.

- **Drawn as an image.** `chart.js` renders the SVG string with `securityLevel: "stricter"`, and
  shows it as `<img src="blob:...">`. An SVG image runs no script and loads nothing, and the page's
  `style-src` does not reach its own styles. Inserting the SVG into the page would break
  `style-src-attr` once per chart. Mermaid 13 draws HTML in a label as its text without an extension, so `htmlLabels` is gone.
  `"stricter"` keeps
  only relative `click` links and `img:` shapes, which an image never loads either; `"strict"` kept
  their `https:` address in the SVG.
- **What the chart's text cannot set.** Mermaid ignores `securityLevel`, `maxTextSize` and
  `maxEdges` in an `%%{init}%%` directive or front matter. `chart.js` adds the theme, its variables
  and CSS, the font, its size, the dark mode and the look to that list, so a chart keeps the
  page's colours.
- **Limits.** `maxTextSize: 20000` and `maxEdges: 500` refuse oversized charts: a 1 MB chart in
  under 1 ms. `Md.jsx` checks the same limit of characters first, so a longer chart never loads
  `chart.js`. A 3 s timer races the render once the module has loaded, so a slow download never
  fails a chart: the fence shows as code until the module comes. A timer cannot stop a layout once
  it starts, so the limits bound it first.
- **A module that does not load** is tried again on the next chart and when the page reads again.
  Until then its note says why: "you are offline, and this device has not saved the code that draws
  charts yet" when the browser has no network, and "the code that draws charts did not load, so
  reload the page" otherwise.
- **Failure.** A chart that does not parse, is over a limit, times out or whose module does not
  load stays as code, under one note that starts "This chart did not draw:", such as "This chart
  did not draw: line 19 does not parse." The reasons are the plan line that does not parse, "it is
  23,013 characters, over the limit of 20,000" for `Md.jsx`'s own check, Mermaid's limit with the
  size found, "it took longer than 3 s", and "only flowcharts and sequence diagrams draw". A chart
  never feeds `planUnread`, so approving is never blocked by one.
- **Theme.** Colours are the theme's tokens, resolved to `rgb()` through a probe element. The chart
  uses the platform's sans, because an image cannot load the page's fonts. A chart draws again
  when the person changes the theme or the mode, or the system turns dark, since its colours are
  fixed in the image.
- **Size.** The chart fits its box, but never under 75 % of its own size, so a label of 14 px
  never draws under about 10 px. Past that, it scrolls sideways in its box, which a keyboard
  reaches. A 5-node `flowchart LR` shrank its labels to about 4 px at 390 px before this rule.
- **In a plan.** Strict text hides nothing a person approves, so a chart there follows two more
  rules. A chart whose source holds a character that shows nothing or reorders text, raw or on the
  fence's opening line, stays as code under the note "it holds a character that shows nothing or
  reorders text", since the image would show `A[pay \u202E001]` as "pay 100". A chart whose fence
  has words after `mermaid` on its opening line, or whose source styles, configures or comments,
  still draws, but its Source row starts open under the note "This chart sets styles or holds text
  that the drawing may not show." A transparent `style`, a `classDef` of opacity 0, an init that
  hides participants and a `%%` comment can each hide a step. One check in `charts.js` finds them:
  the source names `%%`, a `---` line, `style`, `class`, `:::`, `@{`, `fill`, `stroke`, `color` or
  `colour`, `opacity`, `font`, `rgb(`, `rgba(`, `hsl(`, `hsla(`, a `#` hex colour, `transparent`,
  `hide`, `init`, `config`, `theme`, `link`, `box` or `rect`. It errs towards opening.
- **Reading.** Its `alt` is its `accTitle` when it has one, else its kind and its number of lines,
  and a bar under the chart shows it. "Source" in that bar is a closed `details` that holds the
  fence as code. In strict text the bar also counts its lines and words, the opening line's words
  included, as a closed named block does, so a plan hides nothing it does not count.
- **Open large.** "Open large" on that bar opens a modal `dialog` with the same image, which
  mounts only while it is open. It opens at the zoom that fits its box, never over the chart's own
  size. Zoom runs from 25 to 400 % and keeps the box's centre in place. The box scrolls to pan, by
  wheel, keys or one finger, and two fingers pinch it, since the box takes only pans from the
  browser. Close and `Esc` close it and put the focus back on "Open large". The dialog sits under
  `body`, so no scroll reaches the page behind.
- **Offline.** The service worker's install skips `chart.js`, about 786 KB, since many people
  never see a chart. The server serves the file at `/chart.<hash>.js` alone, where `<hash>` is the
  first 12 hex digits of the SHA-256 of its bytes, and `dist/chart.hash` holds it. `app.js` imports
  that path. The worker serves the path cache first and keeps the first copy a page fetches in its
  shell, in place of other builds' copies. A page of one release therefore never draws with
  another's file: the server answers an older hash with `404`, and the kept copy answers only its
  own. A new shell drops the copy with the older shells, and the next chart fetches it again.
- **On a phone.** A `flowchart TD` keeps its text readable at 390 px. A Before group above an
  After group, joined by `before ~~~ after`, stacks them.

## The outline

A `diff` fence colours each line by its first character: `+` added on `--tile-ok` at 16 %, `-`
removed on `--tile-danger` at 14 %, and `!` changed on `--tile-warn` at 16 %. The text stays
`--text`, since `--ok-text`, `--danger-text` and `--warn-text` reach only 3.55:1 to 4.47:1 on these
tints over `--raised` in light mode, and `--text` reaches 4.5:1 on every tint up to 29 %.
`web:check`'s contrast check holds the three pairs, `--text` on each tint. The mark stays as text,
and a visually hidden "Added: ", "Removed: " or "Changed: " starts each marked line, so the meaning
never rests on colour. One fence covers a data shape, a file tree and a call tree.

In a box 600 px or wider, such as an ask on a desktop, a `diff` fence is split: old lines on the
left and new lines on the right, each side numbered, with removed and added lines paired row by
row. A hunk header sets the numbers. A narrower box keeps the unified view, and so does a diff
inside a before and after pair that sits side by side. DESIGN.md gives the split view's rules.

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
plan run. The screenshot lines, added with [an ask's pictures](asks.md#pictures-in-an-ask), take it
to 1,155 bytes, and the eval below ran before them. It is the only starter step that writes a plan in prose: `plan-batch` sends its plan as
`result(batch)` fields. The writing guide ([writing.md](writing.md)) is the wrong place for them:
the daemon appends it to every run of every agent, and most runs write no plan. The guide holds one
shorter line instead, "Your text renders as GitHub markdown everywhere a person reads it.", 69
bytes or about 17 tokens on every run, which takes it from 1,154 to 1,223 bytes.

`examples/groom/groom.eval.toml` runs the `groom` step with and without these lines, both with the
guide. Its `fences` setting names the `mermaid` and `diff` fences of the result
([prompt-evals.md](../reference/prompt-evals.md)). One ticket moves webhook delivery from the
request to an outbox and a worker, which deserves a chart. The other changes one function of about
20 lines, which deserves none. The eval sits beside the starter and not in
`examples/writing.eval.toml`, since that file's variants turn the guide on and off, not the
step's prompt.

On Sonnet, the starter's model, the lines brought a chart to all three webhook plans and an outline
to two, and no fence to any small plan. Without them, no plan held a fence. A replayed webhook
plan's chart drew with `dist/chart.js` on Node. On Haiku, the webhook plans drew one chart in three
and an outline in all three, and the small plans stayed plain. Three runs per case show a
direction, not a rate.

<!-- priory eval groom.eval.toml -->
Model `sonnet`, runs per case: 3, $0.9174 spent.

| Case | Variant | Expected | Hits | What the agent did |
| ---- | ------- | -------- | ---- | ------------------ |
| queued-webhooks | old | result mermaid diff | 0/3 | result plain 3 |
| queued-webhooks | new | result mermaid diff | 2/3 | result mermaid diff 2, result mermaid 1 |
| local-midnight | old | result plain | 2/3 | result plain 2, result plain before the prompt 1 |
| local-midnight | new | result plain | 3/3 | result plain 3 |
<!-- /priory eval -->

## Why it works this way

| Choice | Why |
| ------ | --- |
| `mdast-util-from-markdown` and our own component, not `markdown-it`, `micromark` alone or `marked` | Every node keeps its source lines, which comments need, and the component writes React elements, so the view has no `dangerouslySetInnerHTML`. `markdown-it` and `micromark` write HTML strings, and `marked` passes raw HTML and `javascript:` links through |
| Not `react-markdown` | The same parser with a larger pipeline: 22 KiB more gzip for remark plugins, which this view does not need. It is the fallback if a person wants them |
| No MDX | MDX compiles a document to JavaScript. Under the page's policy, `evaluate` threw `EvalError`, and allowing it would need `'unsafe-eval'` for every page. Compiling on the daemon would run agent code with the person's token |
| Named blocks in place of components | A fixed set gives the parts a plan needs, in plain markdown that GitHub shows as text. Agent text loses components with props, expressions and imports |
| The parser in `app.js`, Mermaid apart | Agent text is on every first screen, and most pages show no chart |
| One chart file, not split | Split saves 79 KiB gzip but adds 20 files of changing names to `serve.rs`. One file stays until a phone shows the first chart is slow |
| A chart as an image | An SVG in the page breaks `style-src-attr` once per chart. An image runs nothing and loads nothing |
| A person's text stays as typed | `snake_case_name`, `*.rs` and `src/*.rs or tests/*.rs` would keep their characters as markdown, but `__init__.py` would turn bold |
| The chart lines in the `groom` prompt, not the writing guide | The guide reaches every run, and most runs write no plan |

## What is not built

- Charts and named blocks in the GitHub extension, whose `img-src 'self'` has no `blob:`. It is to
  render markdown with the same component, and charts only once a person asks.
