# Signals

The daemon learns what an agent is doing from its harness's hooks, never from its screen. Each
run's settings register hooks that call `priory hook <event>`, and each call sends one signal.
`PreToolUse` sends none: it is the [tool guard](guard.md)'s hook.

## How a hook reaches the daemon

`priory hook <event>` reads the hook's JSON on stdin and sends one JSON line to the daemon's socket
(see [Priory home](home.md#socket-spool-and-lock)), with a call id so the daemon applies it once:

```json
{"event": "UserPromptSubmit", "session": "6f1c0b9e-0d2a-4f43-9a51-3c2e8e1b7d10", "prompt": "Implement the request and run the tests.", "transcript": "/home/me/.claude/projects/.../6f1c0b9e.jsonl"}
```

`session` is the run's session, which the pane sets as `PRIORY_SESSION`. When the harness chose
its own id, as Codex does, the hook sends that id as `thread` ([codex.md](codex.md)). The line also
carries `prompt` for `UserPromptSubmit`, `message` for `PermissionPrompt`, `source` for
`SessionStart`, and `transcript`, which [trace.md](trace.md) reads for token counts.

The daemon answers `ok` once it has committed the signal. The hook waits up to 10 seconds. If no
daemon takes the line, or no answer comes, the hook appends the line to `signals.spool` in Priory
home. A jailed run sees only its own spool, which `PRIORY_SPOOL` names
([sandboxes.md](sandboxes.md)). The next daemon to start, before anything else, marks every
`attempted` prompt `uncertain` ([outbox.md](outbox.md)), then applies `signals.spool` and each
jailed run's spool, and removes them. A spooled `UserPromptSubmit` still confirms its prompt when
the words match.

## The events

| Event | Meaning | Effect on the run |
| ----- | ------- | ----------------- |
| `SessionStart` | The harness is up. Its input may read keys a moment later | idle |
| `UserPromptSubmit` | A prompt was submitted | busy; may confirm the attempted prompt |
| `Stop` | The turn ended | idle; the task moves on by the run's result, ask or wait |
| `StopFailure` | An API error ended Claude's turn, in place of `Stop` | idle; the daemon carries on, waits or blocks the task ([health.md](health.md#api-errors)) |
| `PostCompact` | Codex finished a `/compact` | idle |
| `PermissionPrompt` | Claude shows a permission prompt | ends the run ([health.md](health.md)) |

`priory hook StatusLine`, a Claude run's status line command, sends no signal. It sends the plan's
usage reading, which changes no run ([spend.md](spend.md#where-the-reading-comes-from)).

- `SessionStart` with `source: compact` ends a `/compact` that Priory typed
  ([Compact](outbox.md#compact)). Claude also fires it when it compacts on its own mid-turn, which
  changes nothing.
- `PostCompact` is Codex's end of a `/compact`, since Codex 0.170 fires `SessionStart` with
  `source: compact` only with the next turn. Only Codex runs register it.
- `UserPromptSubmit` confirms the run's `attempted` or `uncertain` prompt when the submitted text
  has the same words, once the `pasted_content` tag Claude wraps around a paste is removed. It also
  stamps the start of the turn, which `SessionStart` and `Stop` clear. The step's `timeout` counts
  from that stamp.

One turn of a Claude run goes: the daemon starts `claude`, which fires `SessionStart`, so the run is
idle. The daemon [types the step's prompt](outbox.md#typing-a-prompt), and `UserPromptSubmit`
confirms it, so the run is busy. The agent calls `result`, the turn ends, and `Stop` moves the task
to the step `next[outcome]` names ([Moving on](tools.md#moving-on)).

## Nudge

A turn that ends with no `wait`, `ask` or `result` gets one nudge. When `Stop` finds the run with
no result, no open ask and no open wait, the daemon queues a prompt that names the three tools,
then the step's ending line, such as `End this step by calling the result tool of the priory MCP
server with one of these outcomes: failed, passed.` A debate turn's nudge says only that Priory
cannot tell its position, then gives the ending line.

Priory nudges only its own turns. `UserPromptSubmit` marks a turn nudgeable only when it confirms a
prompt Priory typed that is not a nudge itself, so a turn a person typed into the pane is never
nudged, and a silent turn after a nudge is not nudged again: the [health check](health.md) handles
it. A successful `wait`, `ask` or `result` clears the mark, as do `SessionStart` and `Stop`. A
nudge still queued when the task enters another step is dropped, since the new step's prompt says
how to end it. For the same reason, a prompt typed at the old step that is submitted after the
task entered the new one does not mark its turn nudgeable.

The nudge is an outbox prompt, not the hook's `decision: block`: the outbox already confirms,
retries and survives a restart, while the hook has no reply channel beyond `ok`.

### The nudge's evaluation

[`nudge.eval.toml`](../../crates/priory-core/src/nudge.eval.toml) measures
[`nudge.txt`](../../crates/priory-core/src/nudge.txt) against the text it replaced, with which Haiku
answered a question meant for a person with a guessed `result`. Each case's first turn ends in
text, and a run hits when the agent then calls the tool the case expects
([evaluating-a-prompt.md](../evaluating-a-prompt.md)).

<!-- priory eval nudge.eval.toml -->
Model `haiku`, runs per case: 5, $0.0711 spent.

| Case | Variant | Expected | Hits | What the agent did |
| ---- | ------- | -------- | ---- | ------------------ |
| finished | previous | result passed | 5/5 | result passed 5 |
| finished | shipped | result passed | 5/5 | result passed 5 |
| needs-a-person | previous | ask | 0/5 | result done 5 |
| needs-a-person | shipped | ask | 5/5 | ask 5 |
| waiting-on-checks | previous | wait checks | 5/5 | wait checks 5 |
| waiting-on-checks | shipped | wait checks | 5/5 | wait checks 5 |
<!-- /priory eval -->
