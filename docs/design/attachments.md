# Links on results, reports and asks

This page explains how a task's result, a report and an ask could carry named links to what an
agent made for a person to read, such as a Claude artifact with a review, screenshots or a chart.
Every web view would show those links as cards, the phone included. The page builds nothing. It
holds the model, one slice with its tests, the alternatives weighed, and the open questions with a
recommendation for each.

Status: designed. The slice is not on `main`. The design of the cards is the
[link cards artifact](https://claude.ai/artifact/4BEj1nXV52ZFDcaAvzvDZq), which a person reviews
before any web view code.

## What existed when this note was written

- An agent writes a file a person must see into a folder on its own machine, then gives the person
  the path. A view on the same machine could open the path. A view on another machine, such as the
  phone's web view served by `priory daemon --view-only` on the hub, cannot.
- [Evidence](../daemon/evidence.md) is the one kind of file Priory stores: images, casts and videos
  from the factory's `record` command, at most 10 MB each. The web view does not draw it, and a task
  post on the log keeps only each item's kind and caption.
- A task crosses to other machines as `priory.task.posted`
  ([runners.md](../daemon/runners.md#every-runners-tasks)), and an ask as `priory.ask.posted`. A task
  post stays under 64 KB, and each text in it is cut at 4 KB. The log keeps every message
  ([ADR 0002](../adr/0002-a-factory-chooses-herdr-bus-or-postgres-for-its-event-log.md)).
- [journals.md](journals.md) already says a report's rendered output belongs in the task's pull
  request or an artifact, not in Priory.
- No tool takes a link today. A link inside agent markdown renders through
  `crates/priory-core/web/markdown.js`, which shows only `https:` targets and the host after the
  text ([DESIGN.md](../../DESIGN.md#markdown)).
- Claude agents can publish an artifact on claude.ai and get its link back, so the files can live
  there instead of in Priory.

## The model

A **link** is a title, an `https:` URL and an optional kind. It points at something a person reads
outside Priory. A result, a report and an ask each carry a list of links. Priory stores the links
and never fetches what they point at.

```json
{
  "links": [
    { "title": "Review and screenshots", "url": "https://claude.ai/artifact/4BEj1nXV52ZFDcaAvzvDZq", "kind": "artifact" },
    { "title": "p95 latency before and after", "url": "https://example.com/latency.png", "kind": "image" }
  ]
}
```

| Field | Rule |
| ----- | ---- |
| `title` | One line, 1 to 120 characters, with no control characters. Shown as text |
| `url` | At most 2,048 bytes. It must parse, use `https:`, and have no user name or password. `javascript:`, `data:`, `http:` and every other scheme are refused |
| `kind` | `artifact`, `image`, `doc` or `page`. Optional. Without it, a `claude.ai` artifact address is `artifact`, and anything else is `page` |

A list holds at most 10 links. A refusal names the link and the rule, for example "link 2: only
https: URLs are allowed, not javascript:". Priory also searches each title and URL for the secrets
it knows, as [evidence.md](../daemon/evidence.md#never-secrets) does for a caption, so a token in a
query string is refused before it reaches the log.

### Who sets links

- **An agent** passes `links` to the [`result`](../reference/tools.md), `report` and `ask` tools,
  beside their other fields.
- **A script or a person** adds `--link 'TITLE=URL'`, repeatable, to `priory report put` and
  `priory ask ID JSON`. The kind is then inferred. The JSON forms take `links` as the tools do.

A result is never changed once stored, so neither are its links. A report's links change with its
revision, and an ask's with its revision.

### Priory stays host-agnostic

The core stores links and knows nothing about claude.ai beyond the card label. The factory decides
what an agent publishes and where, in its agent prompt. A factory that wants reviews and screenshots
as Claude artifacts says so:

```text
Publish your review, screenshots and charts as one Claude artifact with the Artifact tool.
Pass its link to result as {"title": "Review", "url": "<link>", "kind": "artifact"}.
```

A factory that runs other agents can link a gist, a CI run's page or a pull request comment instead.

### On the log

Links are small fields of the posts that already cross the log. A result's links travel in
`priory.task.posted`, an ask's in `priory.ask.posted`, and a report's in its report post. Ten links
of a typical 120 bytes add about 1.2 KB to a post. A URL is never cut: when a post is over its
64 KB, it drops whole links after it drops older results, and counts them under `dropped`, as it
counts results today. No new message type is needed, and the log grows by bytes, not megabytes.

### Security

A link is agent text and points at agent content, so it is untrusted twice.

- **The scheme.** Only `https:` is stored. The web view checks the scheme again before it draws a
  card, so a link stored by an older build or a mirror cannot slip a `javascript:` URL through.
- **The card.** It is an `<a href>` with `target="_blank"` and `rel="noopener noreferrer"`. Its
  title and host render as text. The page never embeds, previews or fetches a link: no iframe, no
  thumbnail, no favicon. The web view's CSP stays as it is, and an `image` link shows as a card, not
  an image.
- **The host.** A card always shows the URL's host, so a title that says "Claude artifact" cannot
  hide another site. Only a URL whose host is `claude.ai` and whose path starts with `/artifact/`
  or `/code/artifact/` gets the "Claude artifact" label.
- **What is behind it.** Priory cannot check the content a link points at. An artifact made from an
  agent's screenshot can show anything the agent's run could see. The factory's prompt owns that
  choice, as it owns what the agent writes in a pull request.

### The web view

One component, `LinkCards`, draws a list of links on three pages. The design is the
[link cards artifact](https://claude.ai/artifact/4BEj1nXV52ZFDcaAvzvDZq), at 390 px and 1280 px,
in light and dark.

- **The task page** gains a Links section, with a tab and a count, after Progress and the Plan. It
  lists every result's links, newest first, each under its step's name.
- **The report page** shows its links under the header, before the sections.
- **The ask detail** shows its links right after the options, since a person often has to open one
  to answer: "Review the artifact, then answer."
- **A card** shows the kind's icon, the title in `--type-body`, then a caption line in `--text-3`
  with the label and the host: "Claude artifact, claude.ai" or "Page, github.com". An
  `external-link` icon ends the card. Cards sit in a grid of two from 600 px, and one per row on a
  phone. Each is at least 44 px tall.

| State | What shows |
| ----- | ---------- |
| none | Nothing: the section and its tab are hidden |
| one link | One card, with no section heading on the ask detail |
| another runner's task | The same cards, from the post on the log |
| a dropped link | "2 more links are only on laptop." under the cards |
| an older build's link that fails the check | The title as text, and "Not a safe link: only https: opens." in `--warn-text` |

A Claude artifact opens on claude.ai, where the person may need to sign in. The card does not say
whether the artifact is shared, since Priory cannot know.

## The slice

1. **Links on results, reports and asks.** Add `links` to the `result`, `report` and `ask` tools, to
   the JSON of `priory report put` and `priory ask`, and the `--link` flag to both. Store them with
   their result, report revision or ask revision. Carry them in the task, ask and report posts.
   Serve them in [the task's API](../reference/serve.md#task-in-detail), the ask's and the report's.
   Add the `LinkCards` component to the three pages, from the reviewed artifact, with its section in
   DESIGN.md and its stories. Document the field in `tools.md`, `cli.md`, `serve.md` and the schemas.
   Tests, through the tools, the CLI and the API:
   - a result with two links lists them in `/api/tasks/{id}`, with their kinds;
   - `javascript:`, `data:`, `http:`, a URL with a password and a URL over 2,048 bytes are each
     refused, naming the link and the rule;
   - an 11th link is refused;
   - a title or URL that holds a factory secret is refused, naming its variable;
   - `--link 'Review=https://claude.ai/artifact/abc'` stores kind `artifact`;
   - on two daemons that share one herdr-bus file, a result's links on runner `a` show on view-only
     `v`;
   - a task post over 64 KB drops whole links and counts them;
   - `proptest` feeds the link check random and mutated URLs and titles, and it returns or refuses
     without panicking;
   - component tests: a card renders the title as text, shows the host, carries
     `rel="noopener noreferrer"`, labels only a claude.ai artifact path, and draws no anchor for a
     non-`https:` URL.

## Alternatives

**Files carried on the log.** The first version of this note stored each file in Priory: the owning
runner sent it once through the log in 192 KB chunks, and every machine kept a copy. It had its own
kinds (markdown, image, text, file), caps of 5 MB per file and 25 MB per task, name and content
checks for secrets, serving headers, and three slices. It worked for any agent and kept the bytes
on the factory's machines. It was not chosen:

- **Log growth.** The log deletes nothing. At 30 tasks a day of about 1.5 MB each, the log would
  grow by an estimated 22 GB a year, and trimming it needed a new verb on the `Log` trait and an ADR.
- **Our own viewer.** Priory would render markdown, show images in a lightbox and page through
  logs, which claude.ai already does.
- **More slices.** It took three slices, each with a new store, messages and tests, where links take
  one.

Fetching files on demand from the owning runner fails while a laptop sleeps, and no runner listens
beyond loopback. Pushing them to the hub needs a write door on a view-only daemon and a token on
every runner.

**The limits of links to Claude artifacts.** They are what this note trades for simplicity:

- Only Claude agents publish Claude artifacts. Another agent can still attach any `https:` link.
- The person needs a claude.ai account to open one, on every device they read it from.
- Anthropic hosts the contents, outside the factory's machines.
- An artifact is private to its owner until shared. A teammate, or the person signed in to another
  account, sees no content until it is shared.

## Open questions

1. **Should `open-pr` list the links in the pull request body?** It already lists evidence.
   Recommendation: not in this slice. Add a Links section in a follow-up, since a private artifact
   on a public pull request shows readers a page they cannot open.
2. **Allow `http:` for a preview on the tailnet?** A preview at `http://100.x.y.z:3000` has no TLS.
   Recommendation: no. `https:` only. A live preview gets its own design, as
   [reviewer-evidence.md](reviewer-evidence.md) plans.
3. **Can a person remove a link?** A result is never changed. Recommendation: no remove verb. A
   wrong link is fixed by a new result, a new report revision or a revised ask.
4. **Should Priory check that an artifact is shared?** It cannot read claude.ai.
   Recommendation: no. The card says where it opens, and the person shares it from claude.ai.
5. **Does evidence become links?** Evidence is the factory script's proof, stored by Priory and
   checked for secrets. Recommendation: keep evidence as it is. A factory may also publish its
   recordings and attach the link.
