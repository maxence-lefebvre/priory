# Health

Each second, the daemon gives every live run one of these verdicts, in this order:

| Verdict | Detected by | Run ends | Task | Reason |
| ------- | ----------- | -------- | ---- | ------ |
| Unexpected exit | tmux answers that the tagged pane is gone or dead while its server still answers, and no result, ask or wait ended the turn. A tmux call that times out is no answer: the next tick asks again, and checks no other pane in this one. A tmux call waits at most the loop timeout, 30 s. While the start's pane checks wait for tmux, a gone pane waits for them, and they end the run `lost`. A pane they find dead after the run's `SessionStart`, as an agent that quit while the daemon was down leaves it, ends `exited` on the next tick, unless its result, ask or wait ended the turn | `exited` | `failed`, then repaired: see [Repair](#repair) | `run <id> exited: claude no longer runs in tmux session <name>` |
| Lost server | tmux answers that the tagged pane is gone and that no tmux server runs, and no result, ask or wait ended the turn: see [A tmux server that dies](#a-tmux-server-that-dies) | `lost` | `ready`, or `blocked` right after another interruption: see [Interrupted twice](#interrupted-twice) | `run <id> was lost again before it made progress: tmux session <name> is gone` |
| Trust dialog | the screen of a run with no `SessionStart` shows the harness's trust dialog | `exited` | `blocked` | `claude asked whether to trust <worktree>; Priory never answers it. ...` |
| Unresumed | a run that resumed a session shows its input box but sent no `SessionStart` in time, in a slice that was not throttled ([sessions.md](sessions.md#when-a-resume-never-starts)) | `unresumed` | `ready`, repaired with a new session | `claude showed no SessionStart within 60s when Priory resumed session <id>` |
| No `SessionStart` | no `SessionStart` within 60 seconds, 180 with recorded trust or 600 while direnv loads ([sessions.md](sessions.md#trusting-the-worktrees-and-the-clone)) | `exited` | `blocked` | `claude showed no SessionStart within 60s; ...`, then the cause it can see, then `Resume the task to try again` |
| Unanswered dialog | a dialog held the run's queued prompt back, unchanged and with no client that can type attached, for `[sessions] dialog_timeout` ([outbox.md](outbox.md#a-dialog-nobody-answers)) | `blocked` | `blocked`, its prompt still queued | `run <id> ended, as a dialog asked "<question>" and nobody answered it within 1h. Its prompt stays queued: resume the task, then answer the dialog` |
| Permission prompt | a `PermissionPrompt` signal | `permission` | `blocked` | `run <id> stopped on a permission prompt: <message>` |
| Timeout | a turn older than its step's `timeout`, `3h` by default | `timeout` | `blocked` | `run <id> timed out: its turn ran past <n>s` |

The daemon commits the verdict, then kills the tmux session. A crash in between leaves an ended
run, which the next start cleans up.

A run with no `SessionStart` is judged by its screen. When tmux gives that tick no answer,
its verdicts wait for a later tick, for at most the silence limit
([runs.md](runs.md)): a resumed run that showed its input box ends `unresumed`, not `exited`.

## Failed or blocked

Two ends make a task `failed`, since the daemon can tell why and act on it: an unexpected exit
after the run's `SessionStart`, whose [repair](#repair) decides whether it stays failed, and a turn
over its step's `budget` or whose cost Priory cannot price.

Everything else that stops a task needs a person and makes it `blocked`: no `SessionStart`, an exit
before `SessionStart`, a permission prompt, a timeout, a run lost right after another interruption,
an [API error](#api-errors) that needs a person or came back four times, a code step's action that is not built, a step with no known agent, a task with no repo, and a git
or tmux error at the start of a run. A person reads the reason on the desk, then resumes or cancels the task. An exit before
`SessionStart` blocks, because a harness that never came up dies the same way when restarted; its
prompt, never taken, is queued again for the next run. `open-pr`'s own failure is not an end: it is
the `failed` outcome, which the workflow routes like any other.

A run whose agent is gone after its result, ask or wait ended the turn is not an unexpected exit.
It settles as its `Stop` would (see Moving on in [tools.md](tools.md)), but a next model step
always gets a new run. A run whose agent exits after a wait fired, or after its ask was answered,
but before its `Stop`, is an unexpected exit.

Priory never approves a permission prompt. Each run's `PermissionRequest` hook denies every
request and tells the agent to go on without it, or to call `ask` or `result`. A prompt that shows
anyway, when that hook failed, sends a `PermissionPrompt` signal and ends the run on the next tick.

## A tmux server that dies

Each run's window keeps `remain-on-exit` on, so an agent that quits leaves a dead pane, and its
tmux server keeps answering until the daemon kills the session. A pane is gone with no server
running only when the server itself died: a kernel that killed it for memory, a crash, or a person
who ran `tmux kill-server`. The agent is not at fault, so every run on that server ends `lost`, as
after a reboot ([runs.md](runs.md)). Each task becomes `ready` and its next run resumes the same
session, after the [room check](room.md) admits it. A server that died for want of memory restarts
nothing until the room has memory for the run again.

Once tmux answers that no server runs, every local run that was live in that tick counts as on the
dead server. Each ends `lost` once its pane is gone, even when a run restarted since has started a
new server that answers. A run whose pane still lives is left alone.

### Interrupted twice

An exit and a loss each interrupt a run. When a run is interrupted before it stored a result, ask
or wait of its own, the daemon looks at how the run just before it ended:

| The run before | This run | Task |
| -------------- | -------- | ---- |
| repaired after an exit | exits | `failed`: `it failed again after its repair, so Priory did not restart the agent` |
| lost | exits | repaired, as after a first exit |
| lost | is lost | `blocked`: `run <id> was lost again before it made progress` |
| repaired after an exit | is lost | `blocked`: `run <id> was lost right after its repair, before it made progress` |

An exit stops only right after a repair, and a loss stops right after either. A reboot loses each
run once and resumes it, so a run that exits after the reboot, or whose resume shows no
`SessionStart`, still gets its repair. At most three runs in a row then end with no progress, as
in lost, exited, lost. A server that dies again and again, or a kernel that kills the agent once and
tmux the next time, then blocks the task, and a person reads the end on the desk.

A server that a person kills on purpose is the same case for the daemon. Each of its tasks resumes
once, and a second kill before the runs make progress blocks them, as above. To stop a run on
purpose, hold or cancel its task instead. A person who kills only a run's tmux session, while the server answers,
ends that run `exited` one tick later: a server that is exiting can still answer for a moment, so
the daemon asks again before it decides. A kill of the server's last session ends the server too,
so it reads as a killed server.

## Budget

A model step's [`budget`](../reference/workflows.md#step-keys) is the dollars the task may spend at
that step. At each `Stop`, the daemon adds the turn's tokens to the step's count, which holds every
run of the step since the task entered it. It prices that count with `prices.toml`, by the model the
transcript names, before the turn's result moves the task, since a move resets the count. Then:

| At the turn end | The daemon |
| --------------- | ---------- |
| Under the budget | Goes on as without one |
| Over it, and the turn sent a result | Moves the task by the result. The step's `factory.step.ended` record carries `overrun` |
| Over it, and the turn sent no result | Ends the run as `budget` and fails the task: `step <id> spent $<n>, over its budget of $<b>` |
| The cost is unknown: no tokens, no model, or no price for the model | Ends the run as `budget` and fails the task: `step <id> has a budget, and run <n>'s cost is unknown: <why>` |

The amount shows cents, or six decimals when cents would hide that it passed the budget. A task the
budget failed gets no repair: the budget would stop the restarted run too.

A budget bounds one step and fails the task, so nothing waits on a person at night. A
[spend cap](spend.md) bounds more and holds the task with an ask, between turns.

### Inside a turn

A turn can pass the budget before it ends, so the daemon also reads the transcript of each run in
the middle of a turn at a step with a `budget`: at its first tick after the transcript grows, then
at most once a minute while it keeps growing. It prices the count plus what the transcript gained,
and counts nothing itself: the turn end counts the turn. Over the budget, or at an unknown price, it
ends the run as `budget` and fails the task, with the same reason as at a turn end.

It leaves a run to its turn end, where an overrun stands, when the run sent its result or a gate
holds it, the step is `irreversible`, a person holds its keyboard, its agent's session is
`shared`, or a tmux client that can type is attached (or tmux cannot tell). A stop there could
leave a push without its pull request, take the keyboard from a person mid-line, or end a session
that other tasks share.

The check reads tokens Claude has written, so a turn can still pass the budget by up to a minute of
its spending.

### The budget notice

The same read tells a run when its step spent 80% of the budget or more, and not past it, so the
agent wraps up before the budget ends the run. The daemon leaves one line for the run, which the
`PreToolUse` hook adds to the context of the run's next tool call, such as:

```text
Priory: this step spent $1.12 of its $1.25 budget. Wrap up: commit what works, then send your result before the budget ends the run.
```

A run hears it once: the hook tells the daemon once a call shows it, and the daemon takes the line
only then. A call that the daemon does not answer within a second leaves it for a later call. A
subagent's call leaves it for the main agent. The hook asks the daemon only
while the line waits in a file in the run's news folder, so a call costs no round trip otherwise.
The daemon records the notice on the run, so a restart does not send it again. A run that sent
its result hears nothing, and neither does a cloud run, which has no budget.

## Repair

When an unexpected exit fails a task, the daemon makes one repair attempt. It classifies the cause
from the room, measured as for admission, after the run's promise is released:

| Cause | Found when | Action | Restarts when |
| ----- | ---------- | ------ | ------------- |
| `out of memory (<room>)` | the room has no memory for the agent | `wait for room` | the room check admits the run again |
| `disk full (<room>)` | the room has no disk | `sweep`: a sweep starts, the run waits for it to end, and the room is measured again | the disk is no longer short |
| `the harness crashed` | the room has space | `restart` | at once |

A cause that is gone, or that the room check will confirm gone before the run starts, makes the task
`ready` with the prompt `Priory repaired this task after: <reason>. ... Check the worktree, then
continue.` ahead of its other prompts. The next run resumes the step's agent session. A disk still
short after the sweep leaves the task `failed`: `The cause persists, so Priory did not restart the
agent.`

A task gets one repair per run. When the run a repair restarted exits too, before it stored a
result, ask or wait, the task stays `failed`: `it failed again after its repair, so Priory did not
restart the agent`. A run that a loss restarted gets its repair ([Interrupted
twice](#interrupted-twice)). A later run's exit, or the first after a revive, gets a repair again.
A resumed Claude run whose session's transcript is gone gets the action `new session` instead, as
[sessions.md](sessions.md#when-the-sessions-transcript-is-gone) says.
`priory revive` restarts a failed task; `priory resume` refuses one. Each repair appends a
[`factory.task.repaired`](../trace-schema.md#factorytaskrepaired) record.

Known limits:

- The cause is read after the agent died, when its memory is already free. An agent the kernel
  killed for memory often reads as `the harness crashed` and still restarts once.
- Waiting for room has no deadline, and a sweeper task never waits for room.
- The daemon ends the run, then repairs in a second transaction, since the sweep runs outside any
  transaction. A daemon that stops in between leaves the task `blocked` with the exit's reason.

## API errors

The API can stop a response in the middle, or refuse it. Claude Code then prints an `API Error`
line, goes back to its prompt, and fires its `StopFailure` hook in place of `Stop`. The hook names
the error, such as `server_error`. The run is idle again, and the daemon decides by the error, never
by the screen's words, which an agent can print too:

| Error | Kind | What the daemon does |
| ----- | ---- | -------------------- |
| `server_error` (a 5xx or an overloaded API), `unknown` (a cut stream or a network fault), `max_output_tokens`, and any value Claude Code adds later | Passes by itself | Types `Priory: an API error (<error>) cut your last response, so it may be incomplete. Check what your last calls did, then carry on.` and the step's ending line, 30 s after the first error, 2 min after the second and 8 min after the third |
| `rate_limit` | A usage or rate limit | While a [usage cap](spend.md#usage-caps) holds new Claude runs, ends the run as `capped` and makes the task `ready` with the same prompt first. The task waits for the cap as any new run does, and its next run resumes the session. While no cap holds, it waits and retries as an error that passes |
| `authentication_failed`, `oauth_org_not_allowed`, `account_on_hold`, `billing_error`, `cloud_credential_error`, `invalid_request`, `model_not_found` | Needs a person | Blocks the task with the cause and its fix, such as `run 4 stopped on an API error: Claude's login ended or was refused (authentication_failed). Log in again on the runner, then resume the task` |

A fourth error in a row, with no turn that ended well between them, blocks the task: `an API error
(unknown) cut run 4 4 times in a row. Resume the task to try again`. For `rate_limit` it reads
`Claude's usage limit (rate_limit) ...`. A run at an `irreversible` step that is not `autonomous` is
never retried in silence: any API error blocks it, since its last call may have pushed or posted.
The person checks what the run did, then resumes the task. Each blocked run ends as `api-error`.

A person's say that waited for the turn's end joins the carry-on prompt, so each goes in once. A say
typed during the wait goes in at once, as into any idle run. The daemon keeps the count, the next
prompt's time and the cause in its state file, so a restart types each retry once. A turn that
already sent its result, ask or wait settles as after a `Stop`, and so does a debate's or a cloud
session's turn. A subagent's error leaves the main turn going: the hook sends nothing for it.

While a retry waits, the run is no stall. An older Claude Code fires no `StopFailure`, so its run
stays in its turn until it stalls. Its stall report then names the error that its transcript's last
message shows: Claude writes it there as a message of model `<synthetic>`.

## Stalls and the handler

A live run is stalled when it sent no hook event and its pane did not change for the factory's
`stalled` duration ([factory.md](../reference/factory.md)). Each tick, the daemon reads the screen
of every live run that reached `SessionStart`, shows no permission prompt, has no open ask or
wait and waits for no API error's retry, in the pane Priory tagged for the agent. A tick whose tmux gives no answer decides nothing
about stalls and applies no handler answer, and no run counts as still from before tmux answers
again.

On a stall, the daemon first looks for a Claude Code panel that holds the session until a key
closes it, such as `Teach auto mode about your environment?`. It presses Esc once in the agent pane
and posts a `stall: Priory pressed Esc ...` report, marked read at the run's next hook event. A
panel still open after the Esc goes on as any other stall.

Any other stall reaches the desk as the report `stall: run <id> of task <task> sent no hook event
and its screen did not change for <duration>; its screen ends with: <line>`. When the run's
transcript ends in an [API error](#api-errors), the report adds `; its transcript shows that an API
error (<error>) ended its last turn, and Claude Code sent no StopFailure hook for it` before its
screen's line. Without a handler,
the report follows the stall at once. With one, it follows once the handler can no longer act: its
answer was `leave`, its call failed or was not applied, or the run used its 3 calls. The report is
marked read when the stall ends. The desk ranks it as an alarm ([desk.md](desk.md#the-next-thing)).

The handler is opt-in: `handler` in `factory.toml` names a Claude Code agent whose model it uses,
`haiku` when the agent sets none. On a stall, the daemon makes one headless `claude -p` call in
`PRIORY_HOME/handlers`, with none of the user's settings or MCP servers, no tool, no session kept
and no [file mentions](guard.md#file-mentions), since the screen can hold anyone's text. The
handler reads the step's prompt, the task's last three prompts that were not withdrawn, its last
three trace records and the last 30 screen lines. It answers one of:

- `nudge` with a text. Priory queues `Priory's handler read your screen after this run stalled:
  <text>` ahead of the task's other prompts and marks the run idle.
- `restart` with a reason. Priory ends the run as `restarted`, kills its tmux session and makes the
  task `ready` with the prompt `Priory's handler restarted this run after it stalled: <why>. Check
  the worktree, then continue.` The next run resumes the same session in the same worktree.
- `leave` with a reason, which Priory records and acts on no further. The handler's prompt asks
  for it on a question or a menu.

The call runs in the background, so the daemon keeps ticking, and is killed after 2 minutes. Any
call that does not exit 0 with a successful result counts as `leave`, with the error as its reason.
Before it applies an answer, the daemon reads the screen again. It records the answer as `(not
applied: the run moved on)` when, since the call, the run ended, sent a hook event, changed its
pane, stored a result, ask or wait, or was typed a prompt. A run whose earlier prompt is still
`attempted` or `uncertain` cannot take a nudge. A step gets at most 2 handler restarts before the
task stores its next result, since each restart starts a new run with new calls; a third `restart`
sends the run's stall to the desk as a report. Each refused answer gets its own note:

- a nudge to such a run: `(not applied: an earlier prompt still waits for its confirmation)`;
- a third restart: `(not applied: the handler already restarted this step twice)`.

A run gets one handler call per stall and at most 3 in all. Each call stores the screen it read,
so a restarted daemon does not call again on that screen. A daemon that stops mid-call kills the
call when it starts again, and records it as not applied, or as `leave` with `interrupted by a
daemon restart`. The call still counts. Each answered call appends a
[`factory.handler.called`](../trace-schema.md#factoryhandlercalled) record.

Known limits:

- Only Claude Code runs the handler, though a Codex run can be handled.
- Priory cannot check the text of a nudge.
- A run that ends its turn while a background command runs, and waits for its notification, shows
  the same quiet screen as a stalled one. Raise `stalled` above the longest such wait to keep its
  report off the desk.
- A release of Claude Code that rewords a panel misses the Esc, and the stall still gets its report.
- A run that stores a result in the second before the nudge is typed carries the nudge into its
  next step's prompt.
