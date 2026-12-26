# The review page

A person asked to merge a pull request reads its diff on GitHub, away from the task, the ask and
the agent that wrote it. This note plans a page in the web view that reads the diff beside them.
The page also hosts a review guide later, which an agent writes for the commit.

Status: partly built. The first slice is built: the page, its tree of files, its description and
its states. [DESIGN.md](../../DESIGN.md#review) describes how it looks, and
[serve.md](../reference/serve.md#get-apitasksiddescription) its description read. Not built: the
later slices below.

## Where the diff comes from

The server reads the diff from the task's clone, by file and by line
([serve.md](../reference/serve.md#diff)), so a change of any size opens without a GitHub call. The
clone is the agent's working copy, which its agent can write. The page therefore compares the
clone's head with the head the intake last read from GitHub, and shows a warning bar when they
differ. A push while the person reads moves nothing: the page keeps the commits it opened on, and
a bar offers the new push.

## The diff library

`@pierre/diffs` 1.7.3 (Apache-2.0) draws the diff. It draws split and unified layouts, word-level
changes, wrapped lines and only the rows on screen. The page loads it on demand, so no other page
loads a byte of it:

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

The address names the file, the line and, on a phone, the place: Back, reload, a second tab and a
shared link return there. The device keeps, per pull request, the folded folders and the files
marked viewed, each with its blob id. A push then clears "viewed" only for the files it changed.
The device also keeps the person's choice of split or unified.

## Measures

On a server with a 4x CPU slowdown, at 390 px, cold, on a change of 40 files and 10,674 lines
(`scripts/demo/review.mjs`):

- The first diff text showed 2.6 s after the navigation. Parsing `app.js` took 1.15 s of it, as on
  every page.
- The page's longest block was 400 ms, the library's first evaluation. Colours came 0.4 s after
  the text, with no change of layout.
- A 1 MB line is held as a generated file. It draws on request, cut at 4 KB, and its blocks stayed
  under 370 ms.

## Later slices

1. Not built. The review guide: an agent's walk through the change in up to 8 steps, started on
   open, each step a window of a file. On a phone it is a fourth place, Guide.
2. Not built. Comments on lines and drafts, kept on the server, posted as a GitHub review under
   the person's own login.
3. Not built. Screenshots with pins, and the quiz, a reading aid that blocks nothing.
4. Not built. Progress and drafts on the server, so a second device sees them.
