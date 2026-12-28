# Views from any machine

This page explains how R8.5 works: "Any machine of the factory can serve the views and act on the
factory's state." It keeps the part of later slice 4 that is not built and the model it depends on.

Status: partly built. The first slice and later slices 1 to 3 are built, and later slice 4 is
partly built. A task's detail and a run's screen cross on request, and Search finds another
runner's tasks. The page does not draw the screen or the detail's age yet, and Desk and History
rows link to no other machine's view.

## The model

### Reads: each runner mirrors what the others publish

Built: [Every runner's asks](../daemon/runners.md#every-runners-asks) and [Every runner's
tasks](../daemon/runners.md#every-runners-tasks) describe the mirrors.

Only asks cross in full. Tasks cross as their owner, hold, state, runs and merges. A task's detail
page, a run's screen and its terminal stay on its runner: a person opens that runner's own
web view for them, since no runner knows another's view address, and R5.6's attach needs a shell on
that machine anyway.

Two other ways were weighed:

| Way | For | Against |
| --- | --- | ------- |
| A serve asks the other runners' serves over the network | Always fresh; no new message | A cut-off runner's asks vanish from every view; each serve must listen beyond loopback; a page load waits on the slowest machine |
| One shared state database | One truth | Breaks R9.2: a runner must keep its tasks going with the others away. ADR 0003 kept each state file private |

The log already carries what a cut-off runner needs when it comes back, and every runner reads it.
Mirrors keep that: a runner away still shows its last asks everywhere, with how long ago it was last
seen.

### Writes: routed to the owner through the log

Built: [Answering another runner's ask](../daemon/runners.md#answering-another-runners-ask) and
[Acting on another runner's task](../daemon/runners.md#acting-on-another-runners-task) describe
them.

### A machine that only serves

Built: [A machine that only views](../daemon/runners.md#a-machine-that-only-views) describes
`priory daemon --view-only`.

## The first slice: every runner's asks on every desk

Built: [runners.md](../daemon/runners.md#every-runners-asks) describes it.

## Later slices

1. Built: every runner's tasks. [runners.md](../daemon/runners.md#every-runners-tasks) describes
   them.
2. Built: actions on another runner's task.
   [runners.md](../daemon/runners.md#acting-on-another-runners-task) describes them.
3. Built: `priory daemon --view-only`.
   [runners.md](../daemon/runners.md#a-machine-that-only-views) describes it.
4. Partly built. Each task's state, its runs, its merges and the person's acts on its asks show on
   every machine, from `priory.task.held`'s `state`, `priory.run.posted` and `priory.pr.merged`
   ([runners.md](../daemon/runners.md#a-machine-that-only-views)). Not built: a task's detail page,
   a run's screen and its terminal stay on its runner, and a remote row links to no other machine's
   view yet.

## A task's whole page on any machine

This section designs the rest of later slice 4. Any row of the Desk, Work, History or Search opens
the task's page on the machine that serves the view, wherever the task runs. That page is the one
a local task has. It shows steps, last result, prompts, asks, plan, checks and costs, and the
diff when this machine can read it. It shows the run's screen with its age.

### What the page lacks today

A remote page reads the task's post, its claim and its posted runs. Measured on a factory of two
runners, over the 268 newest tasks of one of them:

| Part | Median | 90th percentile | Largest |
| ---- | ------ | --------------- | ------- |
| A local page, `priory task N --json` | 23.4 KB | 61.6 KB | 103.9 KB |
| What the post carries of it | 9.9 KB | 24.4 KB | 68.7 KB, cut to 64 KB |
| Prompts, checks, scores, waits and costs, which never cross | 1.2 KB | 3.0 KB | 12.5 KB |

The rest of a local page is its events (0.5 to 15 KB, the largest part), its pull request rows
and its relations. This runner made 34,905 posts for 1,748 tasks, about 20 posts a task. A
run's screen is about 5 to 12 KB with its colours, at 200 columns by 50 rows.

Rows open no remote page in four places: a Desk item, the Desk's Up next, History's failed and
report rows, and Search, which reads only this machine's tasks.

### Copies or reads on request

| Way | Prompts, checks, scores, waits, costs | A live run's screen |
| --- | ------------------------------------- | ------------------- |
| Always, on each post | +1.2 KB a post, +24 KB a task: about 42 MB over the 34,905 posts above. A queued or sent prompt must post again, so posts grow in number too | Every live run's screen every 15 s, for nobody: 5 live runs cost 6 to 15 MB an hour |
| On request, while a page is open | A want of about 400 bytes and a reply of 1.2 KB, at most once a minute a page. A page nobody opens costs nothing | A want and a screen of 5 to 12 KB, at most every 10 s a page: 2 to 4 MB an hour for an open page, less when the screen holds still |

Reads on request win: they cost only while a person looks, and prompts change between posts.
Their price is a wait of one round trip on the log before the parts show, and no fresh copy
while the owner is away. Both use the log, as asks' pictures do, so no serve listens beyond
loopback.

### The design

1. **Rows.** A Desk item, Up next, History's failed and report rows and Search open
   `/tasks/<runner>:<key>` for another runner's task. Search also matches the mirrored posts' key
   and title. They use what crosses today, so they need no key.
2. **The task's detail, with `[log] task_details = true`.** On a page read of another runner's
   task, the server publishes `priory.task.detail.wanted` when its copy is a minute old or
   missing. The owner answers with `priory.task.detail.sent`, which only the machine that wanted
   it keeps. `/api/tasks/<runner>:<key>` puts the copy on the post's fields, with `detail.read`,
   the time the owner read it. The page shows it as a local task's.
3. **The screen, with `[log] task_screens = true`.** The page reads
   `/api/runs/<runner>:<run>/screen`. Its server publishes `priory.run.screen.wanted` when its
   copy is 10 seconds old or missing, and answers with that copy and `taken`, its age. The owner
   reads the screen as its own serve does, with no scrollback, and sends `priory.run.screen.sent`.
   An unchanged screen goes as its hash alone.
4. **The diff.** It never crosses. A remote task's pull request opens its [review
   page](review-any-pull-request.md), `/review/<owner>/<name>/<number>`, which reads the diff on
   this machine when its clone or gh can.
5. **An owner away**, its lease over or quiet past 3 minutes, gets no want. The page shows the
   post, the last detail and the last screen, says once how old they are, and names the acts that
   wait for the owner.

Without the two keys, no machine sends or keeps anything new, and the page is today's.

### What crosses, and why each field is safe

The detail follows the post's rules: each text is cut at 4 KB, each list keeps its newest 40, and
a detail stays under 64 KB. It drops the oldest prompts, then checks, then scores, past that. It
also follows the rules of [`doing`](../daemon/doing.md): a text that holds one of the factory's
secret values or a token's shape crosses as `withheld` and no text.

| Field | What it holds | Why it is safe |
| ----- | ------------- | -------------- |
| `prompts` | The queued and held prompts: id, state, created, said and text | Priory writes them from the request, the comments and the says, which already cross. A CI log or a pasted value may hold a secret, so the text check applies |
| `checks` | The checks the task left for later: title, when, state and text | The agent's own words; the text check applies |
| `scores`, `held_scores` | Each scorer's verdict and reason | A judge's reason is a model's text; the text check applies |
| `context`, `kept_stops` | Each compaction's percent and tokens, and why a kept session stopped | Numbers and fixed lines; the text check applies to `why` |
| `waits` | Each wait's kind, resource, target and times | Names of issues, pull requests and threads that the post's events already name |
| `usage`, `spent_usd`, each run's `usage` | CPU, memory, disk and the dollars spent | Numbers |

A screen can hold a secret, and its redaction is best effort: [serve.md](../daemon/serve.md)
hides known values and secret shapes, and misses a secret that is a plain word. So a screen
crosses only when the factory sets `task_screens`, a choice the person makes for every machine of
the factory, as `[serve] terminal` is for every device that holds the token. The key sits in
`[log]`, since it says what crosses the log, so a runner that serves no view still answers. The
owner sends no screen that redaction is not sure of, and never its scrollback. The machine that
wanted it keeps only the newest screen of each run, for 10 minutes. The log keeps each message as
it keeps every other: a factory whose log must not keep screens leaves the key unset.

A detail goes as one message, not in parts: at the 90th percentile it is 3 KB, and its largest
measured, 12.5 KB, fits the 64 KB cap with room. One message needs no reassembly and no part
that can go missing.

### Old beside new

Each runner names `task-details` and `run-screens` in its alive message's `features` when its
factory sets the key. A machine wants only from an owner that names the feature, so an older owner
gets no want, and its page says that its release sends no detail. An older machine records each
new message as an ignored inbox row, as it records a picture's want.

## Open questions

1. **Do asks cost too much log space?** One post per ask change, and an ask changes a few times.
   Recommendation: no limit in the first slice. Measure the log's growth on the maintainer's factory for a
   week before adding one.
2. **Should `serve` on a runner be reachable from the other machines?** Not needed: each machine
   serves its own mirror. Recommendation: keep `listen` on loopback, and keep `tailscale serve` as
   the way a phone reaches one machine.
