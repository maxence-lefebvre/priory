# The web view arranged by whose turn it is

A person approved a structure for the web view. It has four places: Desk, Work, History and
Abbots. It also has one factory menu and one search, and each task is a single thread. Each task waits on exactly
one party at a time, and the view is arranged by that party. This note defines that turn for every
state Priory has, the data the places need from the server, how undo can work, where today's
addresses go, how the bundle makes room, and an order of slices that each ship alone. It also lists
where the drawings show what Priory does not have, break a rule, or lose what a page does today.
It covers structure, data and order. Colour, type and spacing are still under review and are not
part of this note. It builds nothing.

Status: partly built. Slices 0 to 12 and 11a are built: the look and its shared parts, the turn
on every task and desk item, usual step durations and the tail on live runs, the history feed, give
over HTTP, pending answers on the server for undo, the task as one thread with one-tap answers, the
turn mark and sentence on every task row, the Desk as a deck, Work in place of Tasks, Queue, Runs
and Terminal, the History page, search over HTTP, the factory menu and the search over every page,
and Abbots as a place with each abbot's journal under it. Slice 13 is built in part: its server has
the diff reads, the screenshots' shot, the review comments and the review guide with its quiz, and
the [review page](review-page.md) shows the diff by file. Slice 14 is not built.

## What exists

- The router serves 15 page names, each as `/<name>` and `/<name>/*`, plus `/`, `/index.html` and
  `/batches/$batch`: 33 route patterns (`crates/priory-core/web/routes.jsx:14`). Each page is an
  entry under `crates/priory-core/web/entries/`, and `entries/index.js` registers 17 entries.
- `crates/priory-core/web/pages/` holds 25 page components.
- The task page has up to 8 tabs: Task, Issue, Asks, Links, PR, Activity, Runs and Terminal
  (`taskTabs` in `crates/priory-core/web/pages/TaskPage.jsx:103`). The tabs are links to anchors in
  the page.
- No endpoint returns a turn. `/api/desk`, `/api/tasks`, `/api/queue` and `/api/tasks/{id}` each
  hold part of one ([serve.md](../reference/serve.md)). `/api/tasks` carries no ask and no wait per
  task (`crates/priory-core/src/listing/tasks.rs:187`).
- The attention report already splits a task's time among four kinds, a person, working, the world
  and queued. The kind with the highest precedence wins where intervals overlap (`split` in
  `crates/priory-core/src/report/attention.rs:417`). It is the closest thing to a turn today.
- Every option of an ask arms first and sends on a second tap within 4 s (`ARM_MS` in
  `crates/priory-core/web/asks.js:136`). Report picks wait out a 4 s Undo in the client before they
  are sent (`UNDO_MS` in `crates/priory-core/web/picking.js:4`).
- `dist/app.js` is 981,288 bytes, under a budget of 959 KiB, or 982,016 bytes
  (`crates/priory-core/web/build.mjs:25`). That leaves 728 bytes.
- The default view names nine panels (`crates/priory-factory/views/default.toml`). A factory's own
  `views/*.toml` can name any panel that `docs/schemas/config/view.json` lists.

## The turn

### The parties

| Party | Who acts next | Example sentence |
| ----- | ------------- | ---------------- |
| `you` | A person: answer, release, revive, raise a cap, triage, read | `Waits on you: which staging cluster should the tests use?` |
| `agent` | An agent run, or a lead or autopilot that answers for the person | `An agent works: implement, run 103, 3 min` |
| `room` | This factory's capacity: room on a machine, a lane cap, a usage cap, the head of the queue | `Waits for room: short of 4 GB of memory` |
| `world` | Something outside Priory: GitHub checks, a review, a merge, an issue, a time, a deploy | `Waits on the world: CI, 4 of 6 checks` |
| `nobody` | No one: the task ended | `Done: pull request #212 merged` |

The sentence starts with the party's words, then the reason in the daemon's own words, so it keeps
the rule "Show state names exactly as the daemon writes them" (`DESIGN.md`, Copy).

### Every task state

`tasks.state` has no check constraint (`crates/priory-core/src/state/schema_v1.rs:2`). Its values
come from R4.1 (`docs/prd.md:438`) and the code.

| State | Party | Since | Why |
| ----- | ----- | ----- | --- |
| `queued` | From the queue reason, below | `tasks.changed` | `tasks.reason`, written by admission (`crates/priory-core/src/state/admission.rs:155`) |
| `ready` | `room` | `tasks.changed` | `woken, waits to run` |
| `running` with a live run | `agent` | `runs.started` of the live run | `<step>, run <id>, <elapsed>` |
| `running` with no run (a script or gate step) | `agent` | `tasks.changed` | `runs its <step> step` |
| `asleep` on an ask | From the ask, below | `asks.created` | The ask's question, first line |
| `asleep` on waits | From the first open wait, below | `waits.created` | `waits on <on>`, as `priory waits` prints it |
| `held` | From the hold, below | `holds.created` | `hold.rs` text for the kind (`crates/priory-core/src/hold.rs:530`) |
| `asleep` or `held` on nothing open | `you` | `tasks.changed` | `asleep with nothing to wake it`, or `held with nothing to wake it` |
| `blocked` | `you` | `tasks.changed` | The agent's blocked summary |
| `failed` | `you` | `task_ends` time | `failed at <step>: <reason>`; revive or drop |
| `done`, `dropped` | `nobody` | `task_ends` time | `done`, with the merged pull request when there is one; `dropped: <reason>` |

`tasks.changed` moves on every state change, waking and running included
(`crates/priory-core/src/state/schema_v1.rs:133`). So a `since` read from it resets each time a
timer wakes the task. The turn takes the reason's own time where one exists: the ask's, the hold's,
the wait's or the run's. Only `queued`, `ready`, `blocked` and a run-less `running` read
`tasks.changed`.

### Asks

| Ask | Party | Since | Why |
| --- | ----- | ----- | --- |
| Open, no `routed_to` | `you` | `asks.created`, or the latest `ask_revisions.created` after a re-ask | The question |
| Open, `routed_to` a lead | `agent` | `asks.created` | `with lead <lead>`; the person can still answer first (`docs/daemon/tools.md:479`) |
| Open, autopilot on and eligible | `agent` | `asks.created` | Autopilot answers at once in the ask's own transaction, or on the next tick (`crates/priory-core/src/autopilot.rs:861`). An ask it left has `autopilot_left` and is `you` |
| Open, `review` or a command or `irreversible` risk | `you` | `asks.created` | Only a person answers these (`docs/daemon/waits.md:78`) |
| Answered, withdrawn | No turn: the task's next state gives it | | |
| Snoozed | `you`, with `snoozed_until` | `asks.created` | Snooze is not a state: the `snoozes` table hides the item until then |
| Outside ask (no task) | `you` | `asks.created` | A desk item of its own, see below |

### Hold kinds

The latest check lists `person`, `time`, `task`, `merge`, `blockers`, `issue`, `merged`, `waiting`
and `parked` (`crates/priory-core/src/state/schema_v99.rs:170`). A deploy hold is another kind
with a `deploy_holds` row (`crates/priory-core/src/deployed.rs:22`).

| Hold | Party | Why |
| ---- | ----- | --- |
| `person`, and `priory hold --lane` | `you` | `held by <who>: <reason>`; Release |
| `time` | `world` | `until <time>` |
| `task` | The other task's party, one step deep | `waits for task <key> to end` |
| `merge` | `world` | `waits for <owner/name>#<n> to merge` |
| `blockers`, `issue` | `world` | `waits for <issue> to have no open blocker`, `to be Done` |
| `merged`, `waiting` (batch edges) | The other task's party, one step deep | `waits for <key>'s pull requests to merge`, `to wait on its pull request` |
| `parked` | `world` | `parked on <pull request>: a comment or review wakes it` |
| deploy | `world` | `waits for <commit> to be live in <environment>` |
| Any hold whose `holds.ask` is open | `you` | The ask's question, as a closed pull request with `if_closed = "ask"` raises |

Every kind but `person` starts with the hold's own reason, `held: <reason>, `, so the turn keeps
why a person or a workflow held the task: `held: needs the paged endpoint, waits for task ENG-231
to end`. A reason that only repeats the kind, as a parked hold's `parked` does, is left out.

"One step deep" means the turn names the other task and copies its party. When that task itself
waits on a task, the turn stops there and says `world`. That way a cycle of holds cannot loop.

### Wait kinds

The latest check lists `pull_request`, `checks`, `review`, `time`, `task`, `linear_comment`,
`linear_state`, `slack_reply` and `disk` (`crates/priory-core/src/state/schema_v1.rs:326`).

| Wait | Party | Why |
| ---- | ----- | --- |
| `pull_request`, `checks`, `review` | `world` | `waits on CI: 4 of 6 checks`, `waits for a review on #212` |
| `time` | `world` | `sleeps until <time>` |
| `task` | The other task's party, one step deep | `waits for task <key>` |
| `linear_comment`, `linear_state`, `slack_reply` | `world` | `waits for a reply on <resource>` |
| `disk` | `room` | `waits for disk space` |

### Queue reasons

A queued task's reason is the first check that holds it, in the order of
`crates/priory-core/src/starts.rs:83`, then the room checks in `crates/priory-core/src/state/admission.rs`.

| Reason | Party | Text today |
| ------ | ----- | ---------- |
| Pause | `you` | `waits: priory is paused` (`crates/priory-core/src/state/pause.rs:124`) |
| Runner filter | `room` | `no runner accepts it until 18:00` (`admission.rs:402`) |
| A person's claim of the key | `you` | from `person_claims.rs:144` |
| Spend cap | `you` | `waits: spend cap: ...` (`spend.rs:855`) |
| Abbot cap, usage cap | `room` | `waits: <reason>` (`plan_usage.rs:516`) |
| Review limit, rollout window | `you` | `waits: review limit: ... waiting for a person` (`review.rs:118`) |
| Lane or trigger `max_running` | `room` | `waits for its lane: 2 of 2 running` (`admission.rs:472`) |
| Claim not on the log yet | `world` | `waits for its claim to reach the log` (`runners/outbox.rs:179`) |
| Shared agent busy | `agent` | `waits for agent X: its shared session serves task N` (`admission.rs:171`) |
| Cloud | `room` | the four texts of `cloud.rs:280` |
| Room, or behind the head | `room` | `waits for room...`, `waits behind task N` (`admission.rs:235`) |
| None of these | `room` | `behind <key>`, the task the start pass reaches before it; `starts when a runner has room` for the first |

The spend cap and the review limit name the person. They are waits for room, but only a person
can lift them: raise the cap, or review the open pull requests.

### Claims and other runners' tasks

| Case | Party | Since | Why |
| ---- | ----- | ----- | --- |
| A request no runner's filters accept | `room` | The request's time | Its `reason`, such as `no runner accepts it until 18:00` (`crates/priory-core/src/runners/remote.rs:343`) |
| Another runner's task, lease live | From its published `state` and hold reason, as above | `coalesce(said.changed, claim.time)` (`remote.rs:297`) | Its `reason` when held. Waits and queue reasons do not cross, so the sentence is `<state> on <runner>` |
| Another runner's task, lease lapsed | `you` | The runner's `last_seen` | `<runner> was last seen 2 h ago; it may still run this task` |
| Another runner's open ask | `you` | The post's `created` | The question, with `on <runner>` |

A lapsed lease is a person's turn because only a person can tell whether the machine is gone.
`priory give` exists for that (`docs/daemon/runners.md:583`). A cut-off runner keeps its started
tasks going (R9.2), so the sentence never says the task stopped.

### Desk items with no task

`/api/desk` has 21 item kinds ([serve.md](../reference/serve.md#desk)). The ones with no task, or
whose task is not the point:

| Kind | Party | Since | Why |
| ---- | ----- | ----- | --- |
| `report` | `you` | `inbox.time` of the unread `priory.report` (`crates/priory-core/src/listing.rs:399`) | `<greeting>: <n> picks wait on you` |
| `memories` | `you` | `min(memory_candidates.written)` (`listing.rs:411`) | `<n> memory candidates to accept or drop` |
| `memory` (a grant) | `you` | its `created` (`listing.rs:374`) | The grant's request |
| `delivery` | `you` | `deliveries.ended` (`listing.rs:274`) | `the answer to <session> failed to deliver: <error>` |
| `comment` | `you` | The newest comment (`listing.rs:462`) | `<n> comments no agent read` |
| `todo` | `you` | `todos.created` (`listing.rs:408`) | The to-do |
| `pattern` | `you` | its `last` (`listing.rs:419`) | The failure pattern |
| `base` | `world` | `min(parked_gates.since)` (`listing.rs:444`) | `the base branch of <repo> is red` |
| `sweep`, `worktree`, `retired` | `you` | `started`, or null for a worktree | What the sweep or worktree needs |
| `stall` | `room` while its sweeper task is active, else `you` | `stalls.since` (`listing.rs:347`) | The banner's own text |
| `jam` | `room` | `jams.since` (`listing.rs:347`) | Its first sentence and its holders |
| `queue` (a key no runner accepts) | `room` | The request's time | Its reason |
| Unrouted, unheard, dropped, outsider events | `you` | The oldest of the 24 hours | One item for `counts.unrouted` and the others when one is not zero: `<n> events no trigger took` |

Unrouted events are counts today, not items (`serve.md`, Desk, `counts.*`). The turn makes them one
`you` item, so the Desk carries them.

A failed push has no desk row: `push_queue` keeps no failure for a person
(`crates/priory-core/src/state/schema_v1.rs:814`). This note adds none: a push that fails still
leaves its item on the Desk.

### When two apply

A task can hold several reasons at once: several open holds, an ask and a fired wait in the same
turn, a hold on a running task that applies after the turn
(`crates/priory-core/src/listing.rs:319`). The desk shows only the first hold today
(`listing.rs:325`).

The rule copies the attention report's precedence and adds `room` and `nobody`:
**`you` wins over `agent`, which wins over `world`, which wins over `room`. `nobody` applies only when nothing else does.**
Within one party, the oldest `since` wins, so the sentence names what has waited longest.
`conditions` keeps every hold, so the thread can list the others under the sentence.

`you` must win because a held task with an open `holds.ask` cannot move until a person answers,
whatever else it waits for. `agent` beats `world` because a running task with a hold set for later
is still working now. `world` beats `room` because a queued task whose claim has not reached the
log is not waiting for capacity.

### The JSON

Every task row of `/api/tasks`, `/api/queue` `waiting` and `asleep`, and `/api/tasks/{id}` adds one
object:

```json
"turn": {
  "party": "world",
  "since": "2026-12-25T09:12:00Z",
  "why": "waits on CI: 4 of 6 checks",
  "on": { "kind": "wait", "id": 88, "task": null }
}
```

`on.kind` is `ask`, `hold`, `wait`, `run`, `queue`, `claim`, `lease` or `end`. `on.id` is that
row's id, and `on.task` is the other task when the party was copied from one. Each desk item adds
the same `turn`, so the Desk, Work and the thread read one shape. A function in
`crates/priory-core/src/turn.rs` computes it from rows the listings already read, plus the open
asks, holds and waits of the listed tasks. Those three tables are small, and the query does not
touch `inbox`. No migration.

### Where slice 1 differs

Slice 1 follows the code where it and the tables above disagree:

- A `person` hold says `held: <reason>`. A hold stores no name of who held it.
- `on.kind` is also `item`, for a desk item with no task, such as a to-do or a report.
- The desk has 22 kinds, `review` among them. `prompt`, `command` and `review` are `you`. A
  `blocked`, `failed`, `held`, `batch` or `queue` item takes its task's turn. Folded items carry none.
- The queue has more reasons than the table. `waits for workflow <name>, which the factory lacks`
  and an abbot's breaker that waits for a person's answer are `you`. A red base branch and
  `waits to fetch` are `world`. Waiting for tmux, a connectors check and a worktree that waits to
  be added back are `room`. A queued task with no reason says `behind <key>`, naming the task
  the start pass reaches before it, without its scheme, and a schedule's firing by its trigger.
  The pass skips a breaker's ask's task, a task with an unreleased hold, and one whose worktree
  runs a recipe, as admission does. When that task's band differs, the band follows:
  `behind A-1, band now`. The first says `starts when a runner has room`, and `waits in the
  queue` is left for a task the pass skips. Only such a task makes a listing sort the queue.
- An ask is autopilot's turn while a window covers its lane and autopilot has not judged its
  revision. The full eligibility needs the factory, which the listings do not read.
- A running task's holds give no turn: it works now, and they apply after its turn.
- A met condition counts only when every open condition of the hold is met.
- A queue reason with no rule gives `room`: the queue still moves the task. A state, hold or wait
  with no rule gives `you`, with `why` starting `no rule gives its turn:`, since no agent and no
  queue moves it. A test fails on each one the code can write.
- Only the newest unread report of each source is `you`, and its `why` names its line and the picks
  of its report that wait. Each older unread report is `nobody`.
- A `retired` or `worktree` item takes its task's turn. A worktree with no task is `you`.
- Unrouted events are not one desk item yet: they stay counts.

## The data

The cost column assumes a state of 330,000 inbox rows. Each line says whether the query reads
`inbox` and which index it takes. The figures come from the indexes in the schema files, not from a
measured state.

| Need | What exists | Endpoint and JSON to add | Cost on 330,000 inbox rows | Migration | Another runner's task |
| ---- | ----------- | ------------------------ | -------------------------- | --------- | --------------------- |
| The turn | Parts in four endpoints, above | `turn` on each row, above | No `inbox` read; three grouped reads of open asks, holds and waits | No | Its state and held reason only, as above |
| A reading effort | An ask has `question`, `text`, `options`, `links` and `plan_file.files[].text` (capped at 64 KB) ([serve.md](../reference/serve.md#asks)) | On each ask desk item: `"read": {"words": 1840, "links": 3, "plan": true, "effort": "long"}`. `effort` is `quick` under 120 words with no plan and no command, else `long` | Reads the open asks' stored text: dozens of rows, no `inbox` | No, computed when read | Computed from the post, which carries the same text. An older runner's post has no plan, so its effort is a guess from the question alone |
| The usual duration of a step | `runs.started`, `runs.ended`, `runs.signaled`, the last hook event (`crates/priory-core/src/state/schema_v1.rs:350`); `runs_by_end` (`schema_v197.rs:40`); `factory.step.ended` with `duration_ms` in the trace ([trace-schema.md](../trace-schema.md)) | Built: on each run of `/api/runs?live=1`: `"signaled": "<time>", "usual_ms": 360000`, the median of the same workflow and step's counted runs over 30 days. See [serve.md](../reference/serve.md#live-runs) | A range on `runs_by_end` joined to `tasks`; no `inbox` | No | `priory.run.posted` has `started` and no `signaled`, so a remote run shows its elapsed time and no quiet mark |
| One history feed since the last visit | `visits` and `task_visits` (`schema_v1.rs:623`, `schema_v141.rs:227`); `asks.answered_by`, `autopilot_asks` (`schema_v99.rs:337`); `task_ends`; the `MERGED` clause (`crates/priory-core/src/merge_lines.rs`); `priory.report` inbox rows; `journal_entries`; the spend of `/api/costs` | Built: `GET /api/history?since=<time>&before=<cursor>&limit=<n>`, the `me` visit by default: `{"since": "...", "visit": "...", "items": [{"kind": "autopilot", "at": "...", "task": 9, "key": "ENG-231", "line": "...", "ask": 41}], "more": true, "next": "<cursor>", "spend": {"usd": 6.12, "caps": [...]}}`, with `kind` one of `autopilot`, `auto`, `lead`, `merge`, `failed`, `report`, `journal`. The spend carries every cap, since a factory can have several. See [serve.md](../reference/serve.md#history) | Reads `inbox` through `inbox_by_day` newest first from the cursor, and stops when the page is full. Each candidate merge's earlier closes are looked up by subject through `inbox_by_subject`. On a real state of 330,000 inbox rows, each query takes 24 ms or less over 14 days. `MERGED` keeps no time bound: on that state it takes 14 ms for any window, while a bounded clause took 13 ms for a day and 165 ms for 14 days with equal counts, so costs and attention keep `MERGED` | No | Another runner's merges and journal entries cross the log. Its answers, failures and reports do not, and a remote task has no `changed` mark (`docs/daemon/desk.md:563`) |
| Screenshots with viewport, mode and a before | `evidence` with `kind`, `media`, `caption`, `commit_sha` (`schema_v99.rs:4`); `GET /api/evidence/{id}`; before and after is reviewer-evidence slice 4 ([reviewer-evidence.md](reviewer-evidence.md)) | Built: on each attachment of `/api/tasks/{id}`: `"viewport": {"width": 390, "height": 844}, "scheme": "light", "before": 77`, from a `.shot` file the `record` command writes, or `priory evidence add`'s flags for a cast. See [evidence.md](../daemon/evidence.md#what-an-item-was-made-at) | No `inbox` read; one join on `evidence_shots` | Yes, additive: `evidence` rows refuse every update, so the shot is a side table, `evidence_shots` (240). The releases before it open the file and show no shot | A post keeps only `kind` and `caption`, so a remote task shows captions only |
| The branch's diff by file | `runtime::changed_files` gives names only (`crates/priory-runtime/src/runtime/forge.rs:139`); `merge_lines` keeps totals of merged commits (`schema_v198.rs:324`) | Built: `diff` on `/api/tasks/{id}` holds the totals, `{"state": "ready", "onto": "main", "base": "<sha>", "head": "<sha>", "github": {...}, "files": 4, "added": 86, "deleted": 12, "binary": 0}`. `GET /api/tasks/{id}/files` lists the files and `GET /api/tasks/{id}/diff` one file's hunks, from the merge base the pull request shows, read from the clone as a bare repository. See [serve.md](../reference/serve.md#diff) | The task's row, its branch's pull request row and three intake reads. A warm detail starts one git process, `for-each-ref`; a new pair of commits also starts `merge-base` and the list. At most 2 diff reads run git at once, in a lane of their own, and a failure is kept 30 s. With 5 files on a debug build, the detail took 29 to 34 ms warm and 57 to 62 ms cold | No | The clone is on its runner: `diff` reads `remote`, and the reads answer `404` with the runner's name |
| Comments on the diff and on screenshots | Comments on a plan's lines, keyed by ask and revision (`ask_comments`, [asks.md](../daemon/asks.md#comments-on-a-plan)); held answers (`pending_answers`) | Built: `GET /api/tasks/{id}/review` with the drafts placed on the diff now, the held review, the last 10 sent and the `gh` login; `POST .../review/drafts`, `POST .../review` with an optional answer and `hold_ms`, `DELETE .../review/{call}` and `POST .../review/{call}/retry`. See [reviews.md](../daemon/reviews.md) | Indexed reads of `review_drafts` and `reviews`, no `inbox` read except the pull request's last head for an irreversible answer; the diff's file list and one file's hunks per file with a draft. See [reviews.md](../daemon/reviews.md#cost) | Yes, additive: `review_drafts` and `reviews` (247). The releases before it open the file and show no review | The drafts and the diff stay on its runner: the read and the writes answer `404` with the runner's name |
| The last terminal line of each live run | `/api/runs/{id}/screen` reads one pane, at most 2 at once (`crates/priory-core/src/serve/views.rs:39`); the client polls one run each second while its pane shows (`crates/priory-core/web/terminal.js`) | Built: on each run of `/api/runs?live=1`: `"tail": {"line": "running 14 tests", "at": "..."}`, redacted like the screen. See [serve.md](../reference/serve.md#live-runs) | No tmux read in the request: a background read of each pane at most once per 10 s, within the screens' 2 places; no state read | No | A screen never crosses the log (`docs/daemon/runners.md:358`): a remote run has no tail |
| Moving a lost task in one act | `priory give <key> <runner> [--force]` (`docs/daemon/runners.md:583`, `crates/priory-core/src/runners/acts.rs:55`) | Built: `POST /api/tasks/{runner}:{key}/give` with `{"to": "<runner>", "call": "<uuid>"}`, answering `{"ok": "..."}`, `409` with the CLI's sentence while the lease is live, and `422` for a retired runner or one whose filters refuse the task. It takes no `force`: see open question 4 | Reads `claims`, `leases` and the claim's request in `inbox`, for its labels and a resend's first reply | No | It applies only to another runner's task |

Two needs change from the reader page:

- **The tail goes on `/api/runs?live=1`, not inside the events poll.** `/api/events` reads only the
  state's revision, sleeping 100 ms between reads, for up to 128 waiters
  (`crates/priory-core/src/serve/waiting.rs:45`). A screen change never bumps the revision. A tmux
  read in that loop would run once per waiter every 100 ms and break the cap of 2 screens. Each
  revision change already makes the page refetch its queries, so the tail rides on the runs read.
  It can also be refetched every 10 s while Work or the now line shows.
- **Quiet reads `runs.signaled`, not the pane.** The time a pane last changed lives only in the
  daemon's memory (`crates/priory-core/src/daemon.rs:114`), and `priory serve` can run without the
  daemon. A run is quiet when `now - coalesce(signaled, started)` passes twice its step's
  `usual_ms`, and at least `[health] stalled`. Before that point, the existing stall report already
  puts it on the Desk as an alarm ([health.md](../daemon/health.md)). A step with fewer than 5
  ended runs has no `usual_ms`, and Work then shows no quiet mark.

**What slice 2 built differs from this design in two ways.** A tmux read in the request would
hold it for 2 s for each hung pane, and `Shared` recomputes the listing at each revision. So the
server reads each pane in the background at most once every 10 s, and the listing shows the last
line read. The first listing after a start has no tail. And `usual_ms` counts only runs that ended
`done`, `moved`, `asleep` or `debated` and asked nothing. On a real state, `build` runs that asked
took 625 s at the median against 237 s for the rest, so killed, lost and asked runs would bend it.

## Undo

The reader page has a reversible answer wait 5 s in the client, and sends it at once if the page
closes. In the code, that loses answers in three of the five cases:

| Case | Held in the client |
| ---- | ------------------ |
| The page closes | Lost, or sent. A write carries `Authorization: Bearer` (`crates/priory-core/web/session.js:50`), so `sendBeacon` cannot send it. Only `fetch` with `keepalive` on `pagehide` can, and a phone browser does not always fire `pagehide` for a closed tab. Report picks show the gap today: their 4 s Undo lives in `picking.js`, and nothing sends a pending pick when the page goes |
| The phone sleeps | Lost. A frozen page runs no timer. The answer sends when the phone wakes, maybe minutes later and on a stale revision, so it gets `409` |
| The network drops | Not lost, but delayed. The send gets status 0, and the view keeps the draft and asks for a resend (`writeNote` in `crates/priory-core/web/asks.js:183`). The call id lives in a `Map` in memory (`Asks.jsx:290`), so a reload makes a new call |
| Another person, a lead or autopilot answers first | Refused, with no harm done. The first answer to a revision stands (`docs/daemon/waits.md:15`), and a later one gets `409` with the stored ask (`crates/priory-core/src/serve/lines.rs:399`). The person has seen their answer counted down and then refused. Autopilot answers an eligible ask when the ask is stored, so it rarely races a person |
| Two tabs | Not doubled. Each tab makes its own call id, the first answer stands, and the second tab gets `409`. Neither tab shows the other's pending answer while it counts down |

No case doubles an answer, because the first answer stands and the call id makes a resend
idempotent for 7 days ([serve-writes.md](../reference/serve-writes.md#writes)). But a held answer can be lost
when the page closes or the phone sleeps. On a phone, that is the usual way to leave.

**The better design holds the answer on the server.** `POST /api/asks/{id}/answer` takes
`"hold_ms": 5000`. The daemon stores the answer as pending, with a deadline, and applies it once
the deadline passes. `DELETE /api/asks/{id}/answer/{call}` withdraws it before then. A pending
answer bumps the revision, so every tab and device shows it with its countdown and Undo. Another
person's answer meanwhile gets `409` naming the pending one. Autopilot and the lead leave an ask
alone while it holds a pending answer. Closing the page, sleeping or losing the network then
changes nothing: the server sends it. It needs one table, `pending_answers` (call, ask, revision,
answer, due), so it needs a migration. The daemon checks it on each tick.

Autopilot's answer is already replaceable on the server until its agent receives it
(`docs/daemon/waits.md:161`). The pending answer reuses that rule and does not add a second one.

Slice 5 built the server side. Slice 6 sends `hold_ms` from a task's thread, after a person said
yes to open question 1. One tap sends an answer with a 5 s hold, and the dock shows the answer, the
seconds left and Undo, which sends the `DELETE`. Every tab and a reload show the same strip from
the ask's `pending`. The page turns the `left_ms` the server sends into a deadline on its own
clock as the read arrives, so a device clock that runs fast or slow counts the same 5 s, and the
copy of the reads it saves keeps no held answer. The strip keeps Undo until the server says the
answer applied.
The Desk's card and the ask page show the same strip in place of the options. An Undo forgets the
answer's call id, so the next tap is a new answer. These answers keep the second tap and no hold:

- an ask whose risk is irreversible;
- an option that runs the ask's command;
- a review ask;
- another runner's ask, since that runner applies its own answers.

A drop, a cancel and a give are acts, and they keep arming first. When the daemon refuses the hold
with `422`, the option arms, and the second tap sends it with no hold.

**The answers that are not reversible** keep the second tap and get no hold:

- An option of an ask whose `risk` holds `irreversible` that is not in its `undoable`: its answer
  lets an irreversible step run, a merge or a deploy among them ([workflows.md](../reference/workflows.md)).
- An option listed in `command.runs`, which runs the ask's command and needs `run: true`
  (`crates/priory-core/web/asks.js:153`).
- An ask with `review: true`, which only a person answers.
- An answer that drops or cancels a task, and a give.

Option names are free text, so the view must read `risk` and `command.runs`. A word such as
"merge" in an option tells it nothing.

The hold changes DESIGN.md Principle 8, "Never answer by accident", and the Ask detail rule that
every option arms first and sends "with no undo bar". It also reverses the decision "An answer from
the Desk still arms first" in [cockpit-patterns.md](cockpit-patterns.md). Open question 1 asks
whether a person accepts that. Slice 5 built the server side only and changed none of the three. No
client sends `hold_ms`, so every option still arms first. If a person says yes, slice 8 changes the
principle and the decision with the client.

**What slice 5 built differs from this design in six ways.** The details are in
[waits.md](../daemon/waits.md#held-answers) and [serve-writes.md](../reference/serve-writes.md#writes).

- `hold_ms` runs from 1 to 10,000 ms, and needs `call`, which the withdraw names.
- The HTTP gate checked the origin and read a body only for `POST`. `DELETE` now passes the same
  origin and token checks, in `crates/priory-runtime/src/http.rs`.
- The server finds out what an answer would do by applying it and rolling it back, so a hold
  refuses at once what the answer would refuse. `irreversible` already covers every ask with a
  command, so an option in `command.runs` needs no check of its own.
- A few answers the daemon writes itself, such as a hold's `drop` on a closed pull request, skip the
  check that refuses other answers. The held answer is then refused at its deadline, and the ask's
  `refused` says why.
- Another runner's ask refuses `hold_ms` with `422`, because its own runner applies its answers.
- More answers take no hold than this note lists: an ask already answered, a hold's release before
  an irreversible step, a gate's "let it through", and an answer with plan comments.

## Old addresses

The server serves the page for every path outside `/hooks` ([serve-web.md](../reference/serve-web.md#web-view-files)),
so the redirects live in the router and need no server change. Each redirect replaces the history
entry, so Back does not land on it again.

| Address today | Redirects to |
| ------------- | ------------ |
| `/`, `/index.html` | The Desk, unchanged |
| `/?view=needs` | `/` |
| `/?view=running`, `/?view=queue`, `/?view=asleep` | `/work?group=agents`, `/work?group=room`, `/work?group=world` |
| `/?view=all` | `/work` |
| `/asks`, `/asks?view=open` | `/?list=all` |
| `/asks?view=snoozed`, `/asks?view=answered`, `/asks?view=all` | `/?list=later`, `/history?kind=answered`, `/history?kind=asks` |
| `/asks/{id}` with a task | `/tasks/{task}#ask-{id}` |
| `/asks/{id}` with no task (an outside ask), `/asks/{runner}:{ask}` | Unchanged: the ask page stays for these |
| `/tasks` and its `view` (`active`, `running`, `changed`, `blocked`, `ended`) | `/work`, with `changed` to `/history` and `ended` to `/history?kind=ended`; `state`, `lane`, `workflow`, `runner` and `q` carry over |
| `/tasks/{id}`, `/tasks/{runner}:{key}` | Unchanged: the thread |
| `/tasks/{id}#task`, `#issue`, `#brief`, `#progress`, `#plan`, `#links`, `#steps`, `#pr`, `#inbox`, `#trace`, `#asks`, `#activity`, `#run-{id}`, `#terminal`, `#say` | The thread's entry of the same name, so every anchor keeps a target |
| `/runs` and its `view`, `/runs/{id}` | `/work?group=agents`; `/runs/{id}` already opens its task's run (`linkedRun` and `runHref` in `crates/priory-core/web/runs.js:34`) |
| `/queue` and its `view` | `/work?group=room`, and `?view=held` to `/work?group=world` |
| `/terminal` | `/work?group=agents` |
| `/inbox`, `/inbox?view=unrouted` with `#unheard` or `#dropped` | `/` with the unrouted item open |
| `/reports`, `/reports/{task}` | `/history?kind=report`, `/history?report={task}` |
| `/costs`, `/costs?view=attention` | `/history?lens=costs`, `/history?lens=attention` |
| `/journals`, `/journals/{trigger}`, `/journals/{trigger}/documents` | `/abbots/{id}#journal` for an abbot's trigger, else `/menu/journals/{trigger}` |
| `/abbots/{id}` | Unchanged |
| `/memories` | `/menu/memories` |
| `/runbooks`, `/runbooks/{id}` | `/work?group=runbooks`, `/work/runbooks/{id}` |
| `/workflow` | `/menu/workflows` |
| `/settings`, `/settings/appearance`, `/settings/notifications` | `/menu/appearance`, `/menu/notifications` |
| `/more` | `/menu` |
| `/batches/{id}` | Unchanged |

What builds an address outside the web view:

| Builder | Address | After |
| ------- | ------- | ----- |
| Push notifications (`ask_page`, `task_page` in `crates/priory-core/src/listing.rs:28`; `crates/priory-core/src/push.rs`) | `/asks/{id}`, `/tasks/{id}`, `/queue`, `/` | `ask_page` writes the ask's card, `/?card=ask%3A{id}`, for an ask with a task, and `/queue` becomes `/work?group=room`. Old notifications still open through the redirects |
| The service worker (`crates/priory-core/web/sw.js:67`) | Keeps only the path of a push's `url` | It keeps the query and the hash too, or the card is lost |
| The pull request body's Evidence section (`crates/priory-core/src/evidence.rs:924`) | `{[serve] url}/tasks/{id}` | Unchanged |
| The GitHub extension's Open task (`adapters/github/frame.jsx:308`) | `/tasks/{id}` | Unchanged |
| The Herdr adapter, the Claude Code plugin, the CLI | No web view address | Nothing to do |
| `manifest.webmanifest` | `start_url: "/"` | Unchanged |

The docs name addresses too: `DESIGN.md`, `docs/reference/views.md`, `docs/daemon/runners.md`,
`docs/daemon/batches.md` and two how-to guides. Each slice changes the docs for the addresses it
moves.

## The bundle

An esbuild metafile of `main.jsx` splits `dist/app.js` into 425,408 bytes of the view's own modules
and about 556,000 bytes of packages. The packages stay: React DOM is 209,857 bytes, `@dnd-kit`
about 113,000, TanStack Router and Query about 104,000, and the markdown parser about 70,000. Only
the view's own modules make room, so each client slice deletes before it adds.

| Module | Bytes today | Imported by | Deleted by |
| ------ | ----------- | ----------- | ---------- |
| `pages/Asks.jsx` | 34,969 | `entries/asks.js`, `Desk.jsx`, `Inbox.jsx`, `TaskPage.jsx`, `Abbot.jsx` | The Desk deck: the list page (`AsksList`, `AsksPage`, `AskTableRow`, `OlderRow`, the facets). The answer parts stay for the thread and the deck |
| `pages/Desk.jsx`, `desk.js` | 27,810, 5,972 | `entries/desk.js`, `Settings.jsx`, `Abbot.jsx` | The deck: the saved views, the count header and the overview rows that Work takes |
| `pages/Reports.jsx`, `reports.js` | 16,260, 4,023 | `entries/reports.js` | History: the list and its chrome. The report body and picks stay |
| `components/TaskSections.jsx`, `pages/TaskPage.jsx` | 11,709, 6,985 | `entries/tasks.js` | The thread: the tab bar and the section frames. The sections' content stays as entries |
| `pages/Costs.jsx`, `costs.js` | 10,400, 3,935 | `entries/costs.js` | Nothing: it becomes History's lens |
| `pages/Queue.jsx`, `queue.js` | 9,654, 2,695 | `entries/queue.js` | Work |
| `pages/Journals.jsx`, `journals.js` | 9,644, 1,605 | `entries/journals.js` | Abbots: the list page; the entry reader stays |
| `pages/Settings.jsx` | 9,009 | `entries/settings.js` | Nothing: its forms move into the menu |
| `pages/Inbox.jsx`, `inbox.js` | 7,002, 1,673 | `entries/inbox.js` | The Desk's unrouted item takes its acts; History takes the rest |
| `pages/Flows.jsx`, `flows.js` | 6,397, 4,079 | `entries/flows.js` | Nothing: it moves under the menu |
| `pages/Tasks.jsx` | 5,641 | `entries/tasks.js` | Work |
| `pages/Runs.jsx`, `runs.js` | 4,355, 594 | `entries/runs.js` | Work, but `/runs/{id}` keeps its redirect |
| `pages/Memories.jsx` | 4,222 | `entries/memories.js` | Nothing: its acts stay on the Desk |
| `components/Activity.jsx`, `activity.js` | 3,989, 894 | `TaskPage.jsx` | The thread: it is the activity, oldest first |
| `pages/More.jsx` | 3,100 | `entries/more.js` | The menu |
| `pages/Terminal.jsx` | 1,032 | `entries/terminal.js` | Work |

These are bytes in the bundle, before the code that replaces them. A slice's own pull request
measures what it frees with the same metafile, and states the bundle's size before and after.

## Slices

Each slice is one pull request. It leaves no half-built page, keeps `corepack pnpm web:check`
green, and changes `DESIGN.md` and the docs with its code. The server slices need no drawing and
come first. Slices on the same line under "Runs with" share no file and can be built at the same
time.

| # | Slice | Owns | Runs with |
| - | ----- | ---- | --------- |
| 0 | Built: the look: Slate's approved values and fonts, the turn tokens in every theme, the `Mark` with its seven shapes, and the parts every client slice shares: the turn sentence, the group header, the key, the option's states and the countdown ring. No page changes its layout | `design/tokens/themes.css`, `contrast.js`, new `components/Mark.jsx`, `components/Turn.jsx` and `components/Countdown.jsx`, `app.css`; `DESIGN.md` Themes, Theme tokens and Turn marks | 1, 2, 3, 4, 5 |
| 1 | Built: the turn on every task and desk item, server only | New `crates/priory-core/src/turn.rs`; `listing/tasks.rs`, `listing/queue.rs`, `listing/desk.rs`, `listing/task.rs`, `runners/remote.rs`; `docs/reference/serve.md` Tasks, Queue, Desk | 2, 3, 4 |
| 2 | Built: usual step durations, `signaled` and the tail on live runs | `listing/runs.rs`, `serve/views.rs`, `screen.rs` `tail`; `serve.md` Runs | 1, 3, 4 |
| 3 | Built: the history feed, `GET /api/history` | New `crates/priory-core/src/history.rs`, `serve/routes.rs`, `merge_lines.rs` (the checks for an owned and a first merged close; `MERGED` stays unbounded); `serve.md` | 1, 2, 4 |
| 4 | Built: give over HTTP | `serve/remote.rs`, `runners/acts.rs`; `serve.md` Writes | 1, 2, 3 |
| 5 | Built: pending answers on the server, for undo | A migration in `state/`, `serve/writes.rs`, `tools/answers.rs`, `autopilot.rs`; `serve.md` Writes, `docs/daemon/waits.md`; `DESIGN.md` Principle 8 and Ask detail | 1, 2, 3, 4 |
| 6 | Built: the thread: a task as one page, oldest first, the ask as its last entry, one tap with server undo in its dock; `/asks/{id}` with a task redirects | `pages/TaskPage.jsx`, `components/TaskSections.jsx`, `components/Activity.jsx`, `activity.js`, `entries/asks.js`, `router.js`, `listing.rs` `ask_page`, `sw.js`; `DESIGN.md` Task detail | 7 |
| 7 | Built: the row: the turn mark and the "waits on" sentence in today's Desk, Tasks and Queue lists. The Queue's waiting and running tables became rows, as the drawing has them | `components/TaskRows.jsx`, `queue.js` `waitReason` and `parked`, `pages/Queue.jsx` rows; `DESIGN.md` Task row | 6 |
| 8 | Built: the Desk as a deck: first decision first, the turn strip, the unrouted item, one tap with server undo. The asks lists moved into the Desk's lists, not History. Later, the card took the ask page's own sections and every option, with no Answer… link: a plan approval showed a title and an empty card | `pages/Desk.jsx`, `desk.js`, `frame.js`, `pages/Asks.jsx` list parts, `entries/desk.js`; `DESIGN.md` Desk | 10 |
| 9 | Built: Work replaces Tasks, Queue, Runs and Terminal, with the queue's drag; quiet too long. Runbooks moved under `/work/runbooks`, and the chords G T and G Q became G W. It differs from the drawing in four places: the quiet floor is `[health] stalled`'s default of 10 minutes, since the page does not read the factory's value; a machine shows only while it holds an active task or its lease lapsed, since no endpoint lists runners; a held task's conditions show in its turn sentence, not as a list; and the Runs page's 7-day list of outcomes and tokens is gone, agreed in review, with each run kept on its task's page and `priory runs` listing them. Its rows keep the key, the step and the runner, and a sentence of two lines without its group's words, so 15 tasks show at 1440x900 where 11 did. The bundle grew 3,006 bytes | New `pages/Work.jsx`, `work.js`, `entries/work.js`; deletes `pages/Tasks.jsx`, `Queue.jsx`, `Runs.jsx`, `Terminal.jsx` and their entries; `routes.jsx`, `moved.js`, `frame.js`, `push/notices.rs` | 10 |
| 10 | Built: History replaces the Changed view, the Reports list and Inbox; Costs becomes its lens. History keeps the Inbox acts until slice 8 takes them, and the bundle rose 10,263 bytes, as Mark and Turn first enter it | New `pages/History.jsx`, `entries/history.js`; deletes `pages/Reports.jsx` list parts and `pages/Inbox.jsx`; `entries/costs.js` | 8, 9 |
| 11a | Built: search over HTTP, server only: `GET /api/search` and its `typeahead` index | New `crates/priory-core/src/search/http.rs`, a migration in `state/`, `serve/routes.rs`; `serve.md` Search, `docs/daemon/search.md` | 11 |
| 11 | Built: the factory menu and search: More, Flows, Settings, Memories and Journals of triggers with no abbot go under it. The bundle rose 18,045 bytes, as the search is new: its model, its dialog and what an abbot owns | New `pages/Menu.jsx`, `components/Search.jsx`, `search.js`; deletes `pages/More.jsx`; `entries/more.js`, `flows.js`, `settings.js`, `memories.js`; `routes.jsx`, `moved.js` | 12 |
| 12 | Built: Abbots as a tab and a rail group, with `GET /api/abbots` for whose turn each abbot has; an abbot's journal moves under it. The phone keeps its Menu tab beside Abbots until the Desk has a top. The bundle rose 7,379 bytes, as the list and the two-column page are new | `pages/Abbot.jsx`, `components/RailAbbots.jsx`, `pages/Journals.jsx`, `serve/abbots.rs` | 11 |
| 13 | Evidence: screenshots side by side, the diff by file, and the review guide. The server is built: the diff's reads, the screenshots' shot, and the guide with its quiz and a video read that says there is none ([guides.md](../daemon/guides.md)). The [review page](review-page.md) shows the diff by file. Not built: screenshots side by side and the guide on the page | A migration and `evidence.rs` for viewport, mode and before; `listing/task.rs` `diff`; a migration, `guide.rs` and `serve/guides.rs` for the guide; the thread's evidence entry | |
| 14 | The now line | `pages/Shell.jsx` | |

What the code changes in the reader page's order:

1. **The thread comes before the row.** The row adds code and deletes almost nothing, and 728 bytes
   cannot hold it. The thread deletes the Activity tab and the tab bar, and `/asks/{id}` needs the
   thread as its target. So the thread goes first and makes room for the row.
2. **The Desk deck needs the server undo first.** Slice 8's one tap relies on slice 5. Without it,
   the deck keeps today's arm and second tap.
3. **The factory menu comes before Abbots.** Journals belong to triggers, and a trigger need not
   have an abbot ([journals.md](../daemon/journals.md)). Moving journals under abbots first would
   leave those journals nowhere. The menu gives them a place.
4. **Evidence follows reviewer-evidence.** The web view draws no attachment yet
   ([evidence.md](../daemon/evidence.md)), and before and after is reviewer-evidence slice 4. Slice
   13 waits for both.
5. **Search came before the menu.** Slice 11a built `GET /api/search`. Slice 11's menu calls it,
   and adds what the index does not hold: pages and settings, commands such as Add a task, asks
   with no task, journals, memories, reports, plans and briefs apart from a task's results, batch
   runbooks and another runner's tasks.
6. **Every slice that retires a panel keeps its name.** Factory view files name `asks`, `tasks`,
   `runs`, `inbox`, `queue`, `reports`, `workflow` and `costs` (R8.2), and the schema enumerates
   them (`docs/schemas/config/view.json:72`). A retired panel name stays valid and draws the place
   that took it, so no factory's view file stops loading.

## What the drawings get wrong

Ranked by how much they cost to fix later.

1. **One tap and 5 s of undo break a rule and a decision.** DESIGN.md Principle 8 says "Never
   answer by accident", and every option arms first with "no undo bar" (`DESIGN.md:864`). The
   cockpit patterns decided "An answer from the Desk still arms first"
   (`docs/design/cockpit-patterns.md:290`). Recommendation: build the server hold of
   [Undo](#undo), which slice 5 did on the server only. Decided: a person said yes to open question
   1. Slice 6 changed the principle and sends one-tap answers from a task's thread. The Desk and
   the ask page keep arming first until slice 8.
2. **The offline state queues an answer.** The offline drawing says it "Sends when the connection is
   back". DESIGN.md says offline options are "visible but disabled, with 'Reconnect to answer'"
   (`DESIGN.md:884`). The view never resends a draft by itself. A queued answer can also land on a
   changed revision. Recommendation: keep the draft and ask for one tap after reconnecting.
3. **A silent machine's tasks are drawn as lost, and "Move both" revives them from their last
   push.** A cut-off runner keeps its started tasks going (R9.2, `docs/daemon/runners.md:235`).
   `lost` is a run outcome, not a task state (R4.1). A given task starts over from its request
   (`runners.md:595`), not from a push. Recommendation: say "silent since 42 min, may still run",
   and offer Give with the CLI's warning that the task may run twice.
4. **Remote tasks are drawn with local data.** Another machine's task shows a live terminal line, a
   diff and screenshots. Only asks cross in full
   ([views-from-any-machine.md](views-from-any-machine.md)), and a screen never crosses the log.
   Recommendation: draw the remote form of every new surface. Each row of [The data](#the-data)
   says what it can show.
5. **The stage rail is fixed: Request, Plan, Build, Review, Merge, Deploy.** Workflows are the
   factory's files, and the task page's workflow grid draws the real steps and locks the
   irreversible ones (`DESIGN.md`, Task detail). Recommendation: build the rail
   from the task's workflow steps, and keep the lock mark. Slice 6 did.
6. **"Why it was sure: 0.94".** Confidence is a word, `high`, `medium` or `low`, with a rationale
   (`crates/priory-core/web/asks.js:197`), and autopilot's plan answers carry none. Recommendation:
   show the word and the rationale.
7. **Fifteen pages become four, but R8.2 and R8.3 name panels.** R8.3 ships panels for the desk, the
   inbox, the queue, tasks, runs, terminals, workflow diagrams and reports, and R8.2 lets the user
   change every view (`docs/prd.md:553`). Recommendation: make the four places the default view,
   and keep every retired panel name as a leaf that draws its place (slice rule 6).
8. **"An ask is the last entry of its task" leaves out asks with no task.** An outside ask has no
   task ([asks.md](../daemon/asks.md)). Recommendation: keep the ask page for those and for another
   runner's asks, and redirect only `/asks/{id}` with a task.
9. **Quiet too long lives only in Work.** A stalled run already gets an alarm on the Desk after
   `[health] stalled`, 10 minutes by default ([health.md](../daemon/health.md)), and the PRD's
   principle 7 sends what a person must unblock to the desk (`docs/prd.md:63`). Recommendation: keep the stall as a Desk turn, and show the usual
   duration in Work as context.
10. **The diff is drawn line by line, with line comments, and screenshots carry pinned notes.** The
    cockpit patterns dropped both: "Line-by-line review stays on GitHub", and element notes need a
    person watching (`docs/design/cockpit-patterns.md:42`). A person reopened that decision: see
    open question 3.
11. **Context sits above the options on the Desk.** DESIGN.md Principle 3 shows the question, the
    recommendation and the options before any context. The drawings put the reasons above the thumb
    and the options under it. Recommendation: accept it as a change to Principle 3 in slice 8, since
    the options stay in the thumb's reach.
12. **Drag reorders the queue.** DESIGN.md allows only a few gestures, and every gesture needs a
    visible button (`DESIGN.md:2079`). The queue's Move menu also has "To the top" and "To band X"
    (`crates/priory-core/web/queue.js:102`). Recommendation: keep the menu as the button, and say
    what a drop across a band does.
13. **Data Priory does not have.** A hold from the web: the web's task acts are resume, revive,
    cancel, release and say, and a hold has no remote form (`docs/daemon/runners.md:562`). A
    machine's "2 of 3 runs": room is memory, disk and CPU against an agent's needs (R4.3), and a
    runner file has no slot count. A dollar cost per run: `/api/runs` gives tokens. An abbot's
    Wake now and Pause: the abbot page only reads. "This week $41.20" in the rail: a factory on a
    subscription gets usage, not dollars. Recommendation: drop each from the first slices, or name
    its server slice.
14. **What today's pages do that the drawings leave out.** The Desk's to-dos, its Turn off for
    autopilot, the planned-hold chains with Release, batch rows and uncertain prompts. The Asks
    list's facets and snooze with Back early. The Tasks list's Ended view past 7 days. The task
    page's Progress, Steps, Brief, scorer rows and the workflow diagram. The Queue's Held section
    with Release and its "To band X". The Inbox's Unheard and Dropped sections. The Reports
    comment threads and section filters. The Memories full text before Accept. The Runbooks edits
    and keys. The Batch page's lane graph. Today `s` snoozes and `t` opens the task, while the
    drawings use `S` for say and `P` for two acts. Recommendation: each slice lists the acts of the
    pages it retires, and either gives each a place or names it as dropped in its pull request.
15. **"Since you looked" returns.** It was built on the Desk, then removed
    (`docs/design/cockpit-patterns.md:36`). Recommendation: History carries it, and the Desk shows
    only the count on a quiet morning, as drawn.

## Open questions

1. Decided: an answer to a reversible ask goes out on one tap, with 5 s to undo held on the
   server. Slice 6 built it in a task's thread, as [Undo](#undo) says.
2. Do the four places become the default view over panels that stay nameable, or do they replace
   R8.2 and R8.3?
3. Decided by the person: they comment on the lines of a diff and pin notes on screenshots inside
   Priory, with the diff beside the review, and the comments on code are copied to GitHub so that
   teammates see them. The server half of slice 13 built the diff and the screenshots' shot, then
   the comments: drafts, one send with an answer under the undo, the agent's message and the copy
   on GitHub ([reviews.md](../daemon/reviews.md)). Replies to a comment and teammates' comments
   beside the person's are a later slice. Decided by the person: the review opens a guide made
   lazily, with the diff beside it, and a quiz that is a reading aid. Teammates' pull requests
   come later. The guide's server is built.
4. On a silent machine, may the web view offer a forced give, which can run a task on two machines
   until the old one reads the claim?
5. May `dist/app.js`'s budget rise for the Work page's drag and the diff, or must every slice free
   what it adds?
