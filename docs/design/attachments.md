# Files attached to tasks and reports

This page explains how a task or a report could carry files that a person reads: a markdown
review, screenshots, a chart or a log. The daemon would store and serve them, so every web view
shows them in place, the phone included. It builds nothing. It holds the model, three slices with
their tests, and the open questions with a recommendation for each.

Status: designed. No slice is on `main`. The design of the list and its viewers is the
[attachments artifact](https://claude.ai/artifact/4BEj1nXV52ZFDcaAvzvDZq), which a person reviews before any web view code.

## What existed when this note was written

- An agent writes a file a person must see into a folder on its own machine, then gives the person
  the path. A view on the same machine could open the path. A view on another machine, such as the
  phone's web view served by `priory daemon --view-only` on the hub, cannot.
- [Evidence](../daemon/evidence.md) is the one kind of file Priory stores. Its kinds are `image`
  (PNG, JPEG, WebP), `cast` and `video`. A file is at most 10 MB, and a task holds at most 20 items
  and 50 MB. An SVG or an HTML file is refused. Images and videos come only from the factory's
  `record` command, never from an agent. Items live at `PRIORY_HOME/evidence/<task>/<sha256>.<ext>`,
  and the sweep removes them 30 days after the task ends.
- [`GET /api/evidence/{id}`](../reference/serve.md#evidence) serves an item with a fixed content
  type, `X-Content-Type-Options: nosniff` and `Content-Security-Policy: sandbox`. The web view
  draws no evidence: `priory evidence TASK` lists it in a terminal.
- A task crosses to other machines as `priory.task.posted`
  ([runners.md](../daemon/runners.md#every-runners-tasks)). A post stays under 64 KB, each text is
  cut at 4 KB, and each result's attachments keep only their kind and caption. So a view-only
  machine has the name of each evidence item and none of its bytes.
- The log keeps every message, on herdr-bus and on Postgres
  ([ADR 0002](../adr/0002-a-factory-chooses-herdr-bus-or-postgres-for-its-event-log.md)). Its
  largest message is 256 KB ([journals.md](journals.md)). No runner listens beyond loopback: a
  second machine reaches the log through a tunnel ([diocese.md](diocese.md)).
- A report is local to its runner. The task that puts reports on the log (`priory.report.posted`,
  capped at 64 KB, a remote report named `<runner>:<task>`) is in progress, so this note names a
  report only by its task.
- The web view renders agent markdown with its own parser, `crates/priory-core/web/markdown.js`.
  It escapes every character, passes no raw HTML and loads no image
  ([DESIGN.md](../../DESIGN.md#markdown)).

## The model

An **attachment** is one file a task carries for a person to read. It belongs to a task, and it
shows on the task page. One placed on the task's report shows on the report page too. It has a
name, a kind, a size, a SHA-256, an optional caption, who added it (`agent`, `person` or `script`)
and when. Its bytes are copied into Priory's store when it is attached. Nothing ever changes them.

Attachments and evidence differ in who may add them and what they prove. Evidence is a factory
script's proof that a change works, and it goes into the pull request body. An attachment is
something an agent or a person wants read, and it proves nothing. The two share one store and one
set of admission checks, so the rules below that come from evidence stay in one place in code.

### How an agent attaches a file

- **The `attach` tool**: `attach(path, caption?, on?)`, where `on` is `task`, the default, or
  `report`. It returns the attachment's id, or the refusal's sentence.
- **The CLI**: `priory attach-file TASK PATH [--caption TEXT] [--report]` for a code step, a script
  or a person. `priory attachments TASK [--json]` lists them. `priory attachments rm TASK ID`
  removes one. The name `priory attach` is taken: it attaches a terminal.

The `attach` tool's MCP server, `priory mcp --session`, and `priory attach-file` both run as the
agent's own process. Each reads the file once and sends its bytes over the daemon's socket. The
daemon never opens a path that an agent named, and no record keeps the path. Only the file's base
name is kept, cut to 120 characters, with control characters and path separators removed. It shows
as text.

| Kind | Accepted as | Per file | Shown as |
| ---- | ----------- | -------- | -------- |
| `markdown` | A `.md` name and valid UTF-8 | 1 MB | Rendered by the web view's own parser |
| `image` | PNG, JPEG or WebP, by the file's first bytes | 5 MB | Inline, and in a lightbox |
| `text` | Any other valid UTF-8, HTML and SVG included | 5 MB | Mono text, the first 256 KB, and a download |
| `file` | Anything else | 5 MB | A download only |

A task holds at most 20 attachments and 25 MB, its report's included. The kind comes from the
bytes, and the name only decides between `markdown` and `text`. A refusal names the limit and the
size: "shot.png is 7.4 MB, over the 5 MB limit for an image." The daemon records each refusal with
the name, size and reason, and no bytes, so the page shows that the agent tried.

### Where the bytes live, and how they reach another machine

Three cases decide this. The phone reads a view-only daemon on the hub, which owns no task. A
laptop that ran the task may be asleep when the person looks. And whatever crosses the log stays
in it, because the log deletes nothing.

| Option | Phone on the hub | Laptop asleep | Log growth |
| ------ | ---------------- | ------------- | ---------- |
| A. Inline in one log message, under 192 KB | Works for markdown and logs. Screenshots are too big | Works | Every small file, once |
| B. Chunked through the log, each machine keeps a copy | Works | Works: the bytes left when the file was attached | Every file, once, plus a third for base64 |
| C. Fetched on demand from the owning runner | Needs the hub to reach the runner, and no runner listens beyond loopback | Fails | None |
| D. Pushed once to the view daemon over HTTP | Works for that hub only | Works, if the push finished | None, but a write door on a view-only daemon and a token on every runner |

**Recommendation: B.** The owning runner publishes each attachment once on the log, and every
machine that reads the log keeps its own copy in its store. Option A is B with one chunk, so small
files need nothing more. The log is the one path every machine already has, so B adds no listener,
no token and no second store to keep in step. C fails the sleeping laptop, which is the case the
person hits most. D works only for the machine it pushes to, and it opens the first write door on
a daemon that today refuses every write.

How B works:

1. Once the file passes the checks below, the owner stores it. Through its `sends` table, it
   publishes `priory.attachment.chunk` messages of 192 KB of bytes each, in base64, under the
   log's 256 KB message limit. Each chunk's id derives from the SHA-256 and the chunk's index, so a
   file attached twice, in one task or two, crosses the log once.
2. After the last chunk, it publishes `priory.attachment.posted`: the runner, the task key, the
   attachment's id, name, kind, size, SHA-256, caption, `on`, who added it, and the chunk count.
3. Every other machine writes chunks into `PRIORY_HOME/attachments/partial/<sha256>`, checks the
   SHA-256 when the count is complete, and moves the file to `PRIORY_HOME/attachments/<sha256>`.
   Until then, the list shows the attachment as arriving. Reading the whole log again finds every
   file already there and writes nothing.
4. A runner cut off from the log keeps its chunks queued in `sends`, as it keeps claims, and
   publishes them when the link is back.

The cost is disk on the log's host. One task of the brief that started this note, a markdown
review, three screenshots, a chart and a log file, comes to about 1.5 MB, or 2 MB in base64. At 30
such tasks a day, the log grows by about 60 MB a day, or 22 GB a year. That is an estimate from
typical sizes, not a measurement. The per-task cap bounds the worst case at 33 MB a task. Open
question 3 asks how to trim it. A factory that does not want file bytes on its log sets
`[attachments] share = "names"`. Other machines then get only the posted message and show "Only on
laptop".

### Security

An attachment is agent-written content, so every check treats it as untrusted.

**What is stored.** Every check runs before a file is stored, or the file is not stored.

1. **The name.** A file whose base name looks like a credential is refused, whatever its content:
   `.env` and `.env.*`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `id_rsa*`, `id_ed25519*`, `.netrc`,
   `.npmrc`, `.pypirc`, `.git-credentials`, `credentials*` and `kubeconfig`. A symbolic link is
   followed, and its target's name is checked too.
2. **The type.** The kind comes from the first bytes, as for evidence.
3. **The size.** The file and the task's budget are checked against the limits above.
4. **Known secrets.** The whole file and the caption are searched for every secret Priory knows,
   as [evidence.md](../daemon/evidence.md#never-secrets) does for a cast. That includes a PNG's
   text chunks and a JPEG's metadata, since the search reads the bytes.
5. **Secret shapes.** A text or markdown file is refused when it holds a PEM private key block, a
   token with a well-known prefix such as `ghp_`, `github_pat_`, `AKIA`, `xoxb-` or `sk-`, or when
   most of its lines are `NAME=value` with a name that holds `TOKEN`, `SECRET`, `PASSWORD` or
   `KEY`.

A match refuses the file and names the rule or the secret's variable, never the value.

No check reads pixels. An agent's screenshot can show anything its run can reach. Evidence keeps
agent images out for that reason. Attachments must take them, because a screenshot of the app is
what a reviewer asks for. Today the same screenshot already reaches the person through a folder on
the agent's machine. Attaching it also copies it to every machine of the factory. Open question 1
weighs this, and the page marks each image "added by the agent".

**What is served.** `GET /api/attachments/{id}` serves only from the store, by the record's
SHA-256. No request names a path, so no request reaches a file outside the store. A remote
attachment's id is `<runner>:<id>`, as for asks.

| Kind | `Content-Type` | `Content-Disposition` |
| ---- | -------------- | --------------------- |
| `markdown` | `text/plain; charset=utf-8` | `inline` |
| `image` | `image/png`, `image/jpeg` or `image/webp` | `inline` |
| `text` | `text/plain; charset=utf-8` | `inline` |
| `file` | `application/octet-stream` | `attachment` |

- With `?download=1`, every kind gets `attachment; filename*=UTF-8''<name>`, with the name
  percent-encoded.
- Every reply carries `X-Content-Type-Options: nosniff`,
  `Content-Security-Policy: default-src 'none'; sandbox` and `Cross-Origin-Resource-Policy:
  same-origin`, as an evidence item does. Its bytes never change, so it can carry `Cache-Control:
  private, max-age=31536000, immutable`.
- The web view fetches markdown as text and renders it with `markdown.js`. Raw HTML stays escaped,
  and an image in the markdown shows its alt text and host, as today. HTML and SVG are `text`, so a
  browser shows their source and never draws them.
- The web view's own CSP stays as it is. The page reads an image with its token and shows it as a
  `blob:` URL, as it shows avatars, under the existing `img-src 'self' blob:`.

### Retention, and what happens when a task or report is deleted

- **A task's attachments** stay while the task is active or asleep. [The sweep](../daemon/sweep.md)
  removes them 30 days after the task is `done`, `failed` or `dropped`, as it removes evidence.
  Every machine sweeps its own copies by the same rule, from the task's state on the log. So no
  message is needed, and a sleeping owner does not keep files alive elsewhere.
- **A report's attachments** follow the task that wrote the report. Reports are never deleted: a
  morning report outlives its 30 days, and its attachment rows then read "Removed 30 days after
  task 214 ended". Open question 6 asks whether reports should keep them longer.
- **A person removes one** with `priory attachments rm TASK ID` or the page's Remove. The owner
  publishes `priory.attachment.removed`. Every machine drops the record, and drops the file once no
  record names its SHA-256. An agent cannot remove an attachment, as it cannot remove a result.
- **Tasks are not deleted**, they end. So the sweep is the only other path that removes a file.
- **The log keeps the chunks** of a removed or swept file. A machine that reads the log from the
  start rebuilds the file, then reads the removal or sweeps it at once.

### The web view

One component, `Attachments`, draws the list on the task page and on the report page. The task
page shows it as a Files section, with a tab and a count, after Progress and the Plan. The report
page shows it under the header, before the sections. The design is the
[attachments artifact](https://claude.ai/artifact/4BEj1nXV52ZFDcaAvzvDZq), at 390 px and 1280 px, in light and dark.

- **A row** shows the kind's icon, the name in `--type-body` as text, then a caption line in
  `--text-3`: its size, its kind in words, who added it and its age. The caption follows in
  `--text-2`. Images also sit as a strip of thumbnails above the rows.
- **Markdown** opens in a reader: a full-height sheet on a phone, and the drawer from 1024 px. It
  renders at `--measure`, with Download and Close.
- **An image** opens in a lightbox over `--scrim`, with the name and caption as text, the count
  ("2 of 3"), previous and next, Download, and Esc or a swipe down to close.
- **A text file** opens in the reader as mono text, the first 256 KB: "Showing the first 256 KB of
  3.1 MB." A **file** is a download.

| State | What shows |
| ----- | ---------- |
| empty | "No files yet. An agent attaches one with the `attach` tool, or run `priory attach-file 214 PATH`." |
| loading | Three skeleton rows on `--raised` after 300 ms, then "Loading files…" |
| arriving | A row with "Arriving from laptop: 4 of 17 parts", and no open |
| too large | A refused row in `--warn-text`: "shot.png is 7.4 MB, over the 5 MB limit for an image. Not stored." |
| refused | The same row with its rule: "secrets.env looks like a credential file. Not stored." |
| failed | A row's own error with Retry: "Could not load review.md: the daemon did not answer." |
| only on its runner | With `share = "names"`: "Only on laptop. Open its web view to see it." |

DESIGN.md gains an Attachments section with these states in slice 2's pull request.

## Slices

1. **Attach and serve on one machine.** Add the `attachments` and `attachment_refusals` tables
   and the shared store at `PRIORY_HOME/attachments/`. Add the `attach` tool, `priory
   attach-file`, `priory attachments` and `GET /api/attachments/{id}`, and list them in the task's
   API and the report's API. Tests, through the CLI and the API:
   - each kind is decided by its first bytes, and an `.md` name with invalid UTF-8 is `file`;
   - a file over its kind's limit, and a task past 20 files or 25 MB, is refused, and the refusal
     is listed;
   - `.env`, `id_ed25519` and a link to `.env` are refused by name; an env-looking file and a PEM
     key are refused by shape; a file that holds a factory secret is refused, naming its variable;
   - HTML and SVG are served as `text/plain`, and every reply carries the headers above;
   - changing the source file after the attach leaves the served bytes as they were;
   - `proptest` covers the name cleaner and the type check with random and mutated input.
2. **The web view.** Add the `Attachments` component, the reader, the lightbox and every state
   above, on the task page and the report page, from the reviewed artifact. Add DESIGN.md's
   section, stories, and the demo seed's attachments. Tests: component tests for each state,
   `scripts/demo/refresh.mjs` on both pages, and screenshots at 390 px and 1280 px.
3. **Across machines.** Add `priory.attachment.chunk`, `priory.attachment.posted` and
   `priory.attachment.removed`, with their schemas in `docs/schemas/events/`. Add the mirror, the
   partial store, remote ids, serving on a view-only daemon and `[attachments] share`. Tests on two
   daemons sharing one herdr-bus file, as the runner tests do:
   - a file attached on runner `a` is served byte for byte by view-only `v`;
   - `a` stops, and `v` still serves it;
   - the same file attached to two tasks publishes its chunks once;
   - reading the whole log again writes nothing;
   - a removal on `a` removes the file on `v`;
   - `share = "names"` publishes no chunk, and `v` shows the row as only on its runner.

## Later slices

1. Not built. Evidence items cross the log as attachments do, so the phone shows evidence too.
2. Not built. Trim the chunks of swept files from the log. See open question 3.
3. Not built. A markdown attachment shows a sibling image inline, from `![alt](attachment:shot.png)`.
4. Not built. A report row links to an attachment by name.

## Open questions

1. **May an agent attach its own screenshots?** No check reads pixels, and attaching copies the
   image to every machine. Recommendation: yes, marked "added by the agent" and never counted as
   evidence. A factory that cannot accept the risk sets `[attachments] images = false`.
2. **Chunks on the log, or a push to the hub?** Recommendation: chunks on the log, option B above.
   Revisit D if the log's disk becomes the limit before trimming exists.
3. **How does the log shed old chunks?** The log deletes nothing today, on either backend.
   Recommendation: a later slice adds a `trim` verb to the `Log` trait that deletes chunk messages
   older than 30 days once every consumer's cursor has passed them, with its own ADR. Until then,
   the caps and `share = "names"` bound the growth.
4. **Should an SVG chart be drawn?** An SVG can carry script, and a sanitiser is one more parser of
   agent text. Recommendation: no. Show its source as `text`, and ask agents to attach charts as
   PNG.
5. **Our own secret shapes, or a crate's?** A rule set such as gitleaks' catches more token
   formats. Recommendation: the short fixed list above in slice 1, covered by `proptest`. Search
   crates.io for a maintained rule set before slice 3, and propose it with its license and last
   release.
6. **Should a report's attachments outlive its task's 30 days?** Reports are kept forever, and a
   person may open an old morning report. Recommendation: no. 30 days, as for evidence. Raise it
   when a person asks.
7. **5 MB per file, where evidence takes 10 MB?** Each file crosses the log once, in chunks.
   Recommendation: 5 MB, and 25 MB per task. A screenshot is well under 1 MB, and a larger log
   belongs in the pull request or an artifact.
