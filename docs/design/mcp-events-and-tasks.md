# MCP events and MCP tasks for a person's own session

This note weighs two MCP extensions for `priory mcp --outside`, the server of a person's own Claude
Code session: `io.modelcontextprotocol/tasks` (SEP-2663) and `io.modelcontextprotocol/events`
(SEP-3415). It says what each would give, what each costs, and which should come first. It builds
nothing itself. A person approved building tasks for the outside `ask` on 2026-12-26.

Status: partly built. Slices 1 and 2 are built: the `2026-07-28` revision and the outside `ask` as
an MCP task ([tools.md](../daemon/tools.md#an-ask-as-an-mcp-task)). Slices 3 to 5, the events,
are not built.

The short answer: build tasks first, for the outside `ask`. A probe showed that Claude Code
follows an MCP task by itself and wakes an idle session when the task completes, with no beta flag
and no approval prompt. That brings an answer back to any Claude Code session, which today only an
hc terminal with `[asks] deliver` gets. Events come second: Claude Code serves them only as a beta,
and only after a person approves each subscription at the session's own prompt.

## What exists

- [`crates/priory-runtime/src/mcp.rs`](../../crates/priory-runtime/src/mcp.rs) is a hand-written
  JSON-RPC server over stdio. It answers `server/discover`, `initialize`, `ping`, `tools/list` and
  `tools/call`, and nothing else. A request whose `_meta` names a protocol version gets revision
  `2026-07-28`, and any other request gets the older 4, the newest `2025-11-25`, as before. Both
  declare `capabilities: { tools: {} }` alone. It reads one line, answers it, and reads the next: it never
  writes a message nobody asked for.
- `priory mcp --outside` serves 8 tools: `desk`, `asks`, `task`, `ask`, `add`, `claim`, `answer`
  and `dismiss` ([tools.md](../daemon/tools.md#the-outside-server)). Its `ask` never blocks.
- An answer reaches the asking session only through an hc terminal and the
  [`[asks] deliver`](../reference/factory.md#asks) command, which `adapters/herdr/deliver`
  implements ([asks.md](../daemon/asks.md)). Any other session reads it with `asks`. Later slices 2
  and 6 of [priory-plugin.md](priory-plugin.md) want an answer to reach more sessions.
- `/api/events` in `crates/priory-core/src/serve/waiting.rs` holds a request until the state's one
  revision number moves. It has no event types and no filter by session.
- The diocese's gateway in `crates/priory-core/src/diocese.rs` serves `ask`, `wait` and `result`
  to a cloud run over HTTP MCP, with the same hand-written server.
- `rmcp` is not in `Cargo.lock`. `tokio` is there only behind the intake's optional `postgres`
  feature.

## What the two extensions need

Checked on 2026-12-26 at modelcontextprotocol.io and code.claude.com/docs/en/mcp. Check them again
before a slice starts: both extensions are still Beta.

- Both need revision `2026-07-28`. It removes `initialize`, `notifications/initialized` and
  `ping`. A stdio server must answer `server/discover`, and every request carries its protocol
  version and the client's capabilities in `params._meta`. Each result names a `resultType`.
- **Tasks**: on a `tools/call`, the server may answer `resultType: "task"` with a `taskId`, a
  `status`, a `ttlMs` and a `pollIntervalMs`, but only when that request declares the extension.
  The client then calls `tasks/get` until the status is `completed`, `failed` or `cancelled`. A
  task id is a durable handle: a client that went away may poll again within the TTL.
  `tasks/update` answers an `input_required` task, and `tasks/cancel` asks the server to stop.
- **Events**: the server lists event types with `events/list`. A type has a name, input and
  payload schemas, and its delivery modes: `poll` (`events/poll`), `push` (`events/stream`, with a
  heartbeat at least every 30 seconds) and `webhook`. Each event has an `eventId`. A cursor is
  opaque: `null` starts now, and `truncated: true` says events were skipped. The specification
  calls every payload untrusted, and says an event authorizes no action.
- **Claude Code** negotiates `2026-07-28` from 2.1.323 and falls back to the older handshake. It
  follows a task by polling `tasks/get` from 2.1.304, and never uses `tasks/result`, `tasks/list`
  or `notifications/tasks`. Events are a beta from 2.1.345 behind
  `CLAUDE_CODE_EXPERIMENTAL_MCP_EVENTS=1`, in a local interactive session signed in on a Pro, Max
  or Ultra plan. A stdio or HTTP server the person adds counts. A claude.ai connector does not.
  Exiting or `/clear` ends a subscription, and Claude stops answering events after 20 of them with
  no message from the person.

## The probe

A throwaway Python server outside the repository spoke revision `2026-07-28` over stdio. It
offered one tool, `asks`, and one event type, `ask.answered`, whose payload was an ask id and a
revision. The real `claude` 2.1.358 ran it in an interactive tmux pane, through `--mcp-config` and
`--strict-mcp-config` for that run alone, with the beta variable on the command line. The server
logged every message. No setting of the machine or the account changed.

What the log and the pane showed:

1. `claude` sent `server/discover` first, took `2026-07-28`, and sent `_meta` on every request.
   Its capabilities declared both `io.modelcontextprotocol/tasks` and
   `io.modelcontextprotocol/events`, with the beta variable set.
2. Asked to subscribe to `ask.answered`, the model called `events/list`, then tried to subscribe.
   Claude Code refused before any `events/poll` or `events/stream` reached the server:

   ```text
   Error: Only a person can approve an MCP event subscription, over Remote Control or at Claude
   Code's own prompt, in its VS Code panel, in a local session in an up-to-date Claude Desktop's
   Code tab, or in a terminal that they started, and this session has neither.
   ```

   The pane was started by an agent, so it did not count. Approving in a person's place would
   defeat the gate, so the probe stopped there. **How an event reaches the model is unproven**:
   poll or push, and in what words.
3. A call of `asks` with id 99 got `resultType: "task"` with `pollIntervalMs: 3000`. `claude`
   called `tasks/get` at once, then every 3 seconds, 4 times in all. It moved the call to a
   background task, and the model ended its turn: "the asks call went to a background task ... I'll
   send you the text when the task's completion notification arrives."
4. When `tasks/get` returned `completed`, the idle session started a new turn by itself, with no
   message from the person: "MCP task ... (probe/asks) completed. The text of ask 99 is: ask 99
   answered: approved".

So the main claim holds for tasks: an MCP task wakes a person's idle Claude Code session with the
answer, in any terminal. For events it holds only as far as discovery and the approval gate.

## Slice 2's proof

The real `claude` 2.1.358 ran against a scratch daemon, with a logging wrapper around
`priory mcp --outside`. The run showed four things beyond the tests:

1. An interactive session declared the tasks extension on every `tools/call` and `tasks/get`.
   `claude -p` declared it on `server/discover` and `tools/list`, but not on its `tools/call`.
   So the server decides per call, and `claude -p` gets today's reply.
2. The idle session polled every 10 seconds and woke by itself when `priory answer` came:
   "MCP task ask-2-... (proof/ask) completed. The desk answer to proof.ship (revision 1) is ship."
3. A server from before slice 1 answered `server/discover` with `-32601`, and Claude Code fell back
   to `initialize`. The next start, on the new binary at the same path, sent `server/discover`
   again: no 7-day memory followed that error. The memory comes after a server that exits or
   takes more than 3 seconds on the probe, as Claude Code's changelog says.
4. The daemon stopped for 2 minutes while the session followed an ask. Its 12 polls got
   `working` with "Priory is not answering", and the footer still showed "1 MCP task". After the
   restart and the answer, the session woke: "MCP task ask-3-... (proof/ask) completed. The
   answer to proof.outage is yes".

## Tasks out

### `ask`

The outside `ask` answers `resultType: "task"` when the request declares the tasks extension. The
task id names the ask and its revision, with a random part so nobody can guess it. While the ask is
open, `tasks/get` says `working`, with "waits for a person on the desk" as its `statusMessage`. An
answer makes it `completed`, and a dismissal does too, since `failed` means the call broke. A new
revision of the same ask keeps the task `working`.

The tool result says who answered, then gives the answer as `adapters/herdr/deliver` types it
today, with no [data line](../daemon/tools.md#the-outside-server). The answer is the decision the
session waited for, and that line would tell it to ignore the person. The line stays on the text
of others, which `desk`, `asks` and `task` return. The result names the ask's `answered_by`:

```text
A person answered ask 14 (revision 1): ship it
Session t9 8f3c2a10 answered ask 14 (revision 1): ship it
A person dismissed ask 14 without an answer. Continue your task.
```

Today only a person or another session can answer an outside ask: [autopilot](../daemon/waits.md#autopilot)
never does, and a [lead](../daemon/tools.md#hand-an-ask-to-the-lead) cannot take one. Should
either rule change, the result says `Lead task 7 answered` or `Autopilot answered` the same way.
`deliver` is never told `answered_by`, so it says "A person" for another session's answer too:
slice 2 passes it `answered_by` and uses the same words.

A session may act on an answer that no person gave only within what the person already allowed
it, never as the person's approval of a person verb such as a merge, and it tells the person who
decided.

Each `tasks/get` asks the daemon over the run socket, as a tool call does. With a poll every 3
seconds, an open ask costs the daemon one indexed read every 3 seconds per session, so
`pollIntervalMs` should be 10 seconds or more: a person answering on a phone does not notice.

This delivers slice 6 of [priory-plugin.md](priory-plugin.md), `ask` with `wait`, without breaking
Principle 3 of the [PRD](../prd.md#principles): the model's turn ends, and the only process that
waits is the session's own server, which the session runs anyway. It also delivers slice 2 for
Claude Code, in any terminal, Codex aside.

### When the session ends first

A Priory ask can wait for days and outlive the session. When the session exits, its server exits,
and Claude Code stops polling. The handle lives on, since the daemon keeps it. Slice 2's proof
showed what a resumed session does with it. A session quit with an open task, a person answered,
and `claude --resume` started the session again with a new server and the same
`CLAUDE_CODE_SESSION_ID`. Claude Code sent `tasks/get` for the old task right after `tools/list`,
got `completed`, and woke the session with the answer. A session that never resumes loses nothing
either, since the ask is a row on the desk: the answer goes to `[asks] deliver` when one is set
up, and otherwise waits for `asks`. `ttlMs` should be `null`, the ask's own
lifetime, since the daemon keeps the ask anyway. A `tasks/get` for an ask that is gone gets
`-32602`, as the specification asks.

### When both deliver the same answer

With hc and `[asks] deliver`, the same answer would reach the session twice: once from `tasks/get`
and once typed in by `deliver`. The daemon cannot know whether the session is still polling. So an
ask asked as a task records it, and its delivery waits 3 poll intervals after the answer before it
starts. A `tasks/get` that returns the answer first marks the delivery `delivered` by the session.
When no poll comes in that time, the session is gone, and `deliver` runs as today and resumes it.
Both carry the ask id and revision, so a duplicate in a race is easy to spot.

### `add`

An `add` stays a plain call. A Priory task runs for hours or days, and the session that added it
rarely lives that long. A background tool call that ends only with the task would hold a handle
that dies with the session, and would wake the person for every task they add. "Tell me when task 7
ends" is better as an event the person chooses to follow, below.

### Against a background tool call

A plain `tools/call` that blocks until the answer also runs in the background in Claude Code, but
it holds a JSON-RPC request open for the whole wait, and Claude Code's tool timeouts end it: 30
minutes idle on stdio. A task is polled, so it has no such limit, and a dropped connection can poll
again.

## Events out

Each event type is scoped to the session that subscribes, and its payload names things by id only.
The cursor is the daemon's state revision, as `/api/events` reads it, encoded as text. A poll
returns the matching rows that changed after that revision. That needs a revision column on asks
and tasks, or a short table of events kept for 7 days. A cursor older than what the daemon keeps
replays nothing and says `truncated: true`. Delivery is `poll` first, since the server only
answers requests today; `push` needs a second thread writing to stdout and a heartbeat.

| Event | Arguments | Payload | Replay |
| ----- | --------- | ------- | ------ |
| `ask.answered` | none: the session's own asks | `ask`, `revision`, `how`: `answered` or `dismissed` | every answer since the cursor |
| `task.changed` | `task`, optional: one task, or every task this session added | `task`, `state`: `done`, `failed` or `blocked` | every change since the cursor |
| `desk.ask` | none | `ask`, `band` | every new ask since the cursor |

`ask.answered` does what the tasks slice does, for a session that asked without a task. Once
tasks exist it is worth little, and it would wake a session twice. `task.changed` is the one need
tasks do not meet well: following work that outlives a turn. `desk.ask` turns a person's session
into a second desk, which the [desk](../daemon/desk.md) and the status line already are.

Who gains is narrow today: a person on a paid plan, in a local terminal they started, with the beta
variable set, who approves each subscription. The approval gate means an agent cannot subscribe a
session by itself, and the 20 event limit means a session left alone stops reacting.

## Events in

The intake could poll another server's events beside GitHub, Linear and Slack: `events/poll` with
a stored cursor fits its 60 second poll. Two servers offer events today, as far as I found:

- Appwrite's hosted server, `mcp.appwrite.io`, with push and webhook delivery of events such as
  `functions.execution.failed` and `sites.deployment.completed`
  ([its docs](https://appwrite.io/docs/tooling/ai/mcp-servers#events)).
- Hookdeck's `mcp-events-bridge`, which turns signed webhooks from GitHub, Stripe and others into
  MCP events ([its repository](https://github.com/hookdeck/mcp-events-bridge)).

GitHub's, Slack's, Linear's and Sentry's MCP servers, and the reference servers, offer none. The
bridge repeats what Priory's own [webhooks](../intake/webhooks.md) already take. So events in wait
until a person names a source Priory cannot read today. It would also need an MCP client, an HTTP
transport and OAuth in the intake, which this note does not cost.

## A run's own tools

No. Priory wakes the agents it starts itself: `wait`, `subscribe` and an answered `ask` start a
new run or type a prompt, and a waiting run holds no process. An event subscription also needs a
person at the prompt, which a run never has, as the probe showed for an agent's pane. A task would
keep a run's turn open while it waits, against Principle 3. The gateway's cloud sessions have the
same `wait`. Neither extension gives a run anything.

## Security

An answer, a task's title and an ask's text can come from a stranger, through an issue or a
comment, and a person's session acts with the person's permissions.

- An event payload carries ids, revisions and fixed words only: never a title, an answer or a
  task's text. The model reads text with `asks` or `task`, whose result starts with the data line.
- A task's result is the session's own ask's answer, worded as `deliver` types it today, after the
  name of who answered. It has no data line, since it is the decision the session waited for. An
  answer that no person gave is the answering session's decision, and the session treats it as
  [Tasks out](#ask) says.
- Every event type is scoped by the session the server names, as `ask` already is. `desk.ask`
  names asks the `desk` tool already lists. So a session sees nothing the outside tools do not show
  today.
- The person controls events twice: Claude Code asks them to approve each subscription, and the
  factory offers events only when `[outside] events = true`, off by default. Tasks need no key:
  they give the session the answer it would read with `asks` anyway.
- A task id has a random part, and the server answers only for the session that asked.

## Cost

The revision change is small in the hand-written server. `respond` gains `server/discover`, reads
`_meta` from each request, adds `resultType` to each result, and answers `-32022` for a version it
lacks. It keeps `initialize` and `ping` for older clients, since Codex may still use them. Tasks add
`tasks/get` and `tasks/cancel` and a call to the daemon, about 150 lines with tests. Poll events
add `events/list` and `events/poll`, about 200 lines, plus the daemon's side. Push adds a writer
thread.

`rmcp`, the official Rust SDK, would do the protocol for us. It is Apache-2.0. Its last release is
3.17.0, from 2026-12-22. The crate is 858,620 bytes, with 56,228 lines of Rust and 14 required
dependencies, `tokio` among them. It speaks `2026-07-28`, `server/discover` and the tasks
extension, but not events: its issue #1488 proposes them. It would bring an async runtime into
`priory-runtime`, which is synchronous and depends on no Priory crate. I propose not to add it now.
Ask again if events land in it and Priory needs more of MCP than these methods. A new dependency
needs a person's yes either way.

## Later slices

1. Built. Revision `2026-07-28` in `mcp.rs`: `server/discover`, `_meta`, `resultType` and
   `-32022`, keeping the older revisions. Tests: `respond` answers discover, a tool call on each
   revision, and an unknown version. A person sees nothing new. All three servers move, and the
   gateway checks the `MCP-Protocol-Version`, `Mcp-Method` and `Mcp-Name` headers.
2. Built: [An ask as an MCP task](../daemon/tools.md#an-ask-as-an-mcp-task) describes it. The
   outside `ask` as an MCP task: `mcp.rs`, `crates/priory-core/src/outside.rs` and
   `deliver.rs`. Tests: a `tools/call` with the extension returns a task, `tasks/get` turns
   `completed` after `priory answer`, a dismissal completes it, and a collected answer starts no
   delivery. A person answers on the desk, and their Claude Code session in any terminal wakes
   with the answer. Docs: [tools.md](../daemon/tools.md#the-outside-server) and
   [asks.md](../daemon/asks.md).
3. Not built. `task.changed` as a poll event, behind `[outside] events`: `mcp.rs`, `outside.rs`
   and the state's revision column. Tests: a poll after a task ends returns it once, and a cursor
   past retention says `truncated`. A person approves the subscription, and their session tells
   them when a task they added ends or blocks.
4. Not built. `desk.ask` and `ask.answered` on the same path, then `push` delivery.
5. Not built. Events in, once a person names a source.

## Open questions

1. **Should every outside ask be a task, or only one asked with `wait`?** Recommendation: every
   ask, when the client declares tasks. It wakes the session as `deliver` does today, and the
   model needs no new argument.
2. **What does `tasks/cancel` do?** Recommendation: it stops the session following the ask, and
   the ask stays on the desk. Withdrawing an ask is a person's act.
3. **How long does a delivery wait for a poll?** Recommendation: 3 poll intervals, 30 seconds at a
   10 second interval.
4. **Should events wait until Claude Code's beta ends?** Recommendation: yes for `desk.ask` and
   `ask.answered`. Build `task.changed` once tasks have shipped and a person asks to follow a task.
5. **Should Priory take `rmcp`?** Recommendation: no, while it lacks events and Priory serves only
   these methods.
6. **Is the hc delivery still needed once tasks work in every terminal?** Recommendation: keep
   it, for what tasks miss: a session that ended, which `deliver` resumes with `claude --resume`,
   and a client without tasks, such as Codex. Count after slice 2 how often a delivery still runs
   instead of being collected, and narrow `deliver` to resuming once that count is low.
