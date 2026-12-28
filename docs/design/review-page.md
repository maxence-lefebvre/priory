# The review page

A person asked to merge a pull request reads its diff on GitHub, away from the task, the ask and
the agent that wrote it. This note plans a page in the web view that reads the diff beside them.
The page also hosts a review guide later, which an agent writes for the commit.

Status: partly built. The first slice is built: the page, its tree of files, its description and
its states. [DESIGN.md](../../DESIGN.md#review) describes how it looks, and
[serve.md](../reference/serve.md#get-apitasksiddescription) its description read. Not built: the
later slices below.

## Where the diff comes from

The server reads the diff from a mirror of the GitHub repository that only the daemon writes, by
file and by line ([serve.md](../reference/serve.md#diff)). A change of any size opens without a
GitHub call from the page, and no agent can write what the person reads. The task's diff names its
`source`, the pull request or the branch, and when the daemon `fetched` it. The page says so in one
quiet line under its head: "From the pull request on GitHub, fetched 2 min ago."

When the last fetch failed, the commits are the ones fetched before it. The line then turns to a
warning that says GitHub could not be read, why, and the age of the diff on screen. A push while
the person reads moves nothing: the page keeps the commits it opened on, and a bar offers the new
push.

## The diff library

`@pierre/diffs` 1.7.3 (Apache-2.0) draws the diff. It draws split and unified layouts, word-level
changes, wrapped lines and only the rows on screen. The page loads it on demand, so no other page
loads a byte of it:

- `dist/diff/page.js` holds the page's own code: its tree, its diff files, its description and
  the review guide's panel, walk and quiz, 67 KB, 21 KB with Brotli.
  `app.js` keeps only the route, the links other pages show and the keys, 3.7 KB. The page imports
  React, the router and the query client from `app.js` through a table that `build.mjs` writes, so
  both share one copy of each.
- `dist/diff/view.js` holds its virtualized file view, and `dist/diff/worker.js` its highlighter.
- Each of 16 languages is a file of its own, loaded when a file of that language draws.
- esbuild aliases keep out the languages, themes, WASM engine and patch parser the page never
  uses. The highlighter writes a class for each token in place of a colour, so the page's policy
  of no inline styles holds, and the themes' own tokens colour the code.
- The server serves the files under a hashed folder, `/diff.<hash>/`, and the policy does not
  change.

The tree of files is the page's own. `@pierre/trees` was rejected: 281 KiB, with a pinned preact
beta.

## What the page keeps

The address names the file, the line and the panel's open tab, `place`: Back, reload, a second
tab and a shared link return there. Without a `place`, a wide screen opens the tab the device kept,
or none, and a phone opens the code. The device also keeps the panel's width, from 255 px to 52% of
the window. The device keeps, per pull request, the folded folders and the files
marked viewed, each with both its blob ids and both its modes. A push then clears "viewed" only for
the files it changed. A task of a stack owns several pull requests: the diff, the description and the
page all read the newest one of the task's own branch.
The device also keeps the person's choice of split or unified. Before a choice, a wide screen draws
split while each side keeps 320 px, its numbers included, and unified below.

Lines always wrap, with the library's own `overflow: "wrap"`. It lays a split out as one grid, so both
sides of a row stay level, and its virtualizer measures each drawn row. The page turns ligatures
off in code: with them, a 980-character run of `~` took 2.9 s to wrap in Chromium, and without them
it takes as long as an unwrapped line.

## Measures

On a server with a 4x CPU slowdown, at 390 px, cold, on a change of 40 files and 10,674 lines
(`scripts/demo/review.mjs`):

- The first diff text showed 2.7 to 2.9 s after the navigation. Parsing `app.js` took 1.1 s of
  it, as on every page. `page.js` and the library load side by side.
- The page's longest block was 400 ms, the library's first evaluation. Colours came 0.4 s after
  the text, with no change of layout.
- With the panel (slice 4 of `the-floor.md`), on the same demo and slowdown, three cold loads
  each: at 1440 px the diff takes 1440 px, where it took 800, and the first line showed in 1.5 to
  2.5 s, with a longest block of 467 to 622 ms. At 390 px it showed in 1.2 to 2.6 s, with a longest
  block of 221 to 747 ms. A refresh reads `/api/desk`, the task, its guide, its description and
  its review, and blocks at most once, for 61 ms.
- A 1 MB line is held as a generated file. It draws on request, cut at 4 KB, and its blocks stayed
  under 370 ms.

## Later slices

1. Built. The review guide: an agent's walk through the change in up to 8 steps, started on
   open, each step a window of a file. It reads in the Guide tab. The server writes it
   (`docs/reference/serve.md`), and the page draws it.
2. Built. Comments on lines and drafts, kept on the server, posted as a GitHub review under the
   login the runner's gh uses, with the answer and 5 s of undo.
3. Built. Screenshots with pins, which go to the agent only, and the quiz, a reading aid that
   blocks nothing, its first tries kept on the device.
4. Partly built. Drafts are on the server, so a second device sees them. Progress, the files
   viewed and the guide's walk, stays on the device.
