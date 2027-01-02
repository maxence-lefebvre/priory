# Sessions

## Shared sessions

An agent's `session` is `per-task`, one session per task, or `shared`: one conversation across
every task the agent serves, such as a lead's. The state stores a shared session per agent. After a
run reaches `SessionStart`, every later run of the agent, for any task, resumes it with `--resume`.

A session runs one turn at a time, so a shared agent has at most one live run. A task that needs the
agent while another task's run of it is live stays `queued` or `ready`, with the reason
`waits for agent <name>: its shared session serves task <id>`. It starts when that run ends by its
result, ask, wait or a verdict. The room is checked then, so a task behind it that needs another
agent can start ahead of it.

Each task keeps its own worktree and branch, and the resumed session starts in the task's worktree:
one worktree for the agent would put every task's commits on one branch and leave the sweep no task
to judge by. Each new run of a shared agent starts its task's first queued prompt with
`This is task <id> (<key>), from trigger <trigger>, in the worktree <path>. Earlier turns of this
conversation may belong to other tasks.`, so the conversation tells its tasks apart, even after a
crash cut a prompt short.

When the factory turns a shared agent back to `per-task`, each task starts a new session.

Known limits: whether `--resume` finds a transcript from another task's worktree depends on the
Claude version, and no test runs a real Claude. Signals and tool calls name the harness session, so
a process that survived its run's kill could still report for the run that resumed its session.

## The context gauge

Claude Code compacts a conversation by itself when its window fills, wherever the agent is in its
step. Models rarely compact on their own when a tool lets them, and one that compacts too early
loses accuracy. So Priory tells a Claude Code agent how full its context is, and compacts it
between turns, before the window fills.

The threshold is the agent's `contextGauge`, a percent of the model's window (see
[agents.md](../reference/agents.md#frontmatter-keys) for the default and how the window is found
from the model the transcript names). Codex and cloud agents have no gauge.

Each tool call that reaches Priory's `PreToolUse` hook reads the last 256 KiB of the session's
transcript and takes the context of the last message. At or past the threshold, the hook asks the
daemon, which adds this line to the call's context:

```
Context at 87%. Finish the current step, then record what the next step needs in the journal or your handoff.
```

It adds it once per 5 points: at 85, at 90 and at 95, and not at 87. Every run of the session
shares those steps. A turn whose context reads below the threshold at its `Stop` starts them over.
A subagent's call hears nothing. The hook tells the daemon once a call shows the line, and the daemon
records it as a `factory.context.warned` trace record only then. A call that the daemon does not
answer within a second hears nothing, and the line comes with a later call.

The same threshold compacts the conversation at the turn's `Stop`, as `compactAt` does (see
[Compacting a long session](#compacting-a-long-session)), so before the task sleeps on an ask, a
wait or a review. The daemon's `/compact` goes ahead of the prompts already queued, such as a
`priory say` that came during the turn, which follow its continuation line. A session's first prompt
after a resume is never the `/compact`. A result that carries the task into the next step on the
same process compacts before that step's prompt, and so does one a gate held at the `Stop`, once the
gate lets it through. The focus names what the task must keep:

```
/compact Keep what task 42 needs next. Goal: <goal>. Branch: <branch>. Pull request: <pull request>. Open findings: <keys>. Journal trigger: <trigger>. The full transcript stays at <path>: read it back for any detail you need.
```

The goal is the plan's goal, the progress goal, or the task's title, in that order. A part the task
lacks is left out. Each part has its own limit, so a long goal never cuts the references after it:
300 characters for the goal and path, 120 for the branch, pull request and trigger, 40 for each of
at most 10 finding keys.

The daemon never compacts a session less than 10 minutes after one of its compactions ended, nor
while the agent is inside a tool call. A compaction ends at Claude's `SessionStart` with `source:
compact`. When none comes within 5 minutes of the `/compact`, the daemon ends it anyway, delivers
the held prompts and records it as timed out. A turn that started after the `/compact`, as when a
person typed into the pane, keeps its run busy until it ends. Each compaction is a
`factory.context.compacted` record, with the tokens before and, from the next turn, after.

Known limits: a transcript whose last message sits in a line longer than 256 KiB, such as a very
large file write, reads as no context. A compaction of a very large context can take more than 5
minutes, and the daemon then types its held prompts while Claude may still compact.

## Compacting a long session

An agent's `compactAt` is a context size in tokens, a count rather than a share of the window. When
a turn ends with the context at or past it, the daemon queues a `/compact`, as the `compact` tool
does, and types it once the run is idle, followed by a continuation line (see
[outbox.md](outbox.md)).

The daemon reads the size at the turn's `Stop` hook, and at a resumed run's `SessionStart`, from the
transcript: the input, cached input, cache writes and output of the last message the model wrote,
not counting an error Claude writes itself (`<synthetic>`). So a turn that passes `compactAt` is
compacted after it ends, never during it, unless Claude fills the window first.

On Claude Code, a compaction at `compactAt` follows the rules of
[The context gauge](#the-context-gauge). On Codex, it is a bare `/compact`, since Codex's takes no
focus. Codex's size comes from its session file (see [trace.md](trace.md)), and its compaction ends
at its `PostCompact` hook (see [codex.md](codex.md)).

It compacts once per crossing: after the daemon queues a `/compact`, it queues no other until a
turn's context reads below `compactAt` again. Every run of the session shares that state, so a
compaction that leaves the context above `compactAt` is not repeated, even after the task sleeps
and wakes. A turn whose context reads below `compactAt` before the `/compact` is typed withdraws it.

While the daemon's `/compact` is queued, a turn's ask or wait does not settle: the task sleeps on it
at the first `Stop` after the compaction and its continuation. So a lead that ends every turn with
an ask or a wait is still compacted before it sleeps. A task whose answer's command still runs is
neither compacted nor kept awake: a later turn compacts. A `/compact` the agent asks for with the
tool keeps the tool's own rules.

A turn that stores a result is compacted only if the next step carries on in the same process.
Otherwise the session's next run checks at its `SessionStart`, and its first `result` is refused
until the compaction, as for the `compact` tool.

Known limit: an answer that reaches a run kept awake for its `/compact` can start its command
before the compaction, so the continuation may come while the command runs.

## Compacting an idle session

A shared session waits between tasks with no process. Anthropic's prompt cache keeps a conversation
for 5 minutes, or an hour with its longer lifetime, and Priory assumes the hour. A task that resumes
the session after that reads the whole context again at full price. So when an agent's shared
session has been idle for 55 minutes and its context is at or past the agent's `idleCompactAt`, the
daemon compacts it while the cache still holds it. Unset, Priory never compacts an idle session.

The 55 minutes count from the last hook of any run of the session, and leave five minutes for the
launch, the resume and the `/compact`. A session idle past the hour is left alone, since its cache
is gone. The daemon reads the context size as for `compactAt`, then:

1. resumes the session in a tmux session named `priory-idle-<agent>`, in the worktree of its last
   run, with the agent's flags, so the resume can reuse the cached conversation,
2. types `/compact` at Claude's `SessionStart`, or kills the tmux session if the hour has passed,
3. kills the tmux session at the `SessionStart` with `source: compact`.

It decides once per idle stretch. It skips a session whose last worktree is gone, and one whose
agent changed since it started (see [When the agent changes](#when-the-agent-changes)), since a
resume with other flags may not reuse the cache. It never compacts a session with a live run. While the compaction runs, a task that needs the agent
stays `queued` or `ready` with the reason `waits for agent <name>: its shared session is being
compacted`. A compaction that has not ended after 10 minutes is killed, and a daemon restart kills
the ones it finds live. A Codex agent cannot take `idleCompactAt`: a resumed Codex session sends no
`SessionStart` before its first prompt, so the daemon would never know when to type `/compact`.

Known limits: a session cached for 5 minutes, as with some API keys, is cold by then. Priory does not
check that the resume reused the cache, and counts no tokens or room for an idle compaction.

## Starting fresh after idle time

A shared session grows with every task it serves, such as each ask a lead answers. Compaction keeps
it inside the window, but each task still reads summaries of the tasks before it: more tokens, and
context that can colour an unrelated answer. An agent's `freshAfterIdle`, such as `"10m"`, lets
the session start over between bursts of work. Unset, a shared session is always resumed.

A task that already ran in a session of the agent resumes its own latest one, as in
`per-task`, even when another task started a newer shared session since. That resume leaves the
newer session shared, so the next new task joins the newer one. When the task's own session cannot
be resumed, as after a harness change, the task takes the path below.

For any other task, the daemon starts a new session instead of resuming the shared one when both of
these hold:

- no run of the shared session is live, and no prompt is queued for one;
- its last run ended at least `freshAfterIdle` ago. A run ends at the turn that stores its result,
  ask or wait, so idle time counts from that turn.

The new session becomes the agent's shared one, as with `onChange = "fresh"`, and the next task
resumes it. So asks that come close together share one session and its prompt cache, and a burst
after a quiet spell starts with a short context. The daemon reads only the state database to
decide, so a restart in between changes nothing.

What a lead keeps and loses:

- An ask it has not answered is kept. Each routed ask is its own lead task, whose first prompt
  carries the ask's fields, so a fresh session gets the whole ask. A task that waits for the agent
  while another run is live is not idle time either.
- A task that sleeps and wakes past the idle time keeps its own turns: it resumes the session it ran
  in, even after another task started a newer one.
- A follow-up on an earlier ask is lost: a new lead task for the ask's next revision reads the ask
  as it is now, not the lead's earlier reasoning.
- Its summaries of earlier tasks are lost. They stay in the old session's transcript.

`contextGauge` and `compactAt` work inside each session as before, and a fresh session starts below
them. `onChange = "fresh"` and `freshAfterIdle` each start a new session. `priory check` refuses
`freshAfterIdle` of 55 minutes or less beside `idleCompactAt`, since the idle compaction would run on
a session no task resumes, and warns when it is longer. A Codex agent can take it, since the rule
reads no hook.

A release that does not know `freshAfterIdle` refuses the agent's file as an unknown key. Set it
once every runner has a release that knows it.

An agent's sessions still run one at a time: the queue holds a task while any run of the agent is
live, whichever session that run resumed. The idle compaction only compacts the current shared
session, so an older one a task still resumes is never compacted while idle.

Known limits: `onChange = "fresh"` alone does not follow a task to its own session, so a task that
slept across a change resumes the new session without its own turns. A burst that straddles the boundary splits, so an ask one second past `freshAfterIdle`
starts a new session.

## When the agent changes

Each run of an agent gets the agent's current instructions, model and permissions as flags. A
shared session resumed days later still carries earlier turns that followed the old ones. So the
daemon records a digest of each part a shared session started with: its prompt (with the writing
guide, skills, instructions and memories), its tools (`mcpServers`, `connectors`,
`permissions.allow`, `permissions.deny` and `connectorSignIn`), its model and effort, and its flags
(`permissions.defaultMode`).

When a task resumes the session and a digest differs, its first prompt starts with a line that names
the parts that changed:

```
Your agent definition changed since this conversation started: its prompt, model.
```

The daemon then records the new digests, so the next task hears nothing. An agent with
`onChange = "fresh"` starts a new shared session instead (see
[agents.md](../reference/agents.md#frontmatter-keys)).

Known limit: when the launch of a resumed run fails, the line stays in that task's prompt, and
another task that resumes the session first does not get it.

## When a resume never starts

A Claude Code run that resumes a session can show the conversation and an idle prompt without
running Priory's hooks: it keeps the session id and writes to the same transcript, but sends no
`SessionStart`. Resuming the same session again does the same, while a new session starts. So when
a run that resumed a session sends no `SessionStart` within its window (see [By hand](#by-hand)),
its pane shows Claude's input box and its slice was not throttled, the daemon:

1. ends the run as `unresumed` and kills its tmux session,
2. repairs the task with the action `new session` (see [health.md](health.md#repair)), which
   appends a `factory.task.repaired` record whose `cause` names the old session's transcript, and
3. makes the task `ready` with a prompt ahead of its queued ones that names the old session and its
   transcript, so the agent reads its end for where it was, then checks the worktree and continues.

The task's next run starts a new session, and later runs resume that one: a session with an
`unresumed` run is never resumed again, by a debate either. For a `shared` agent, the new session
becomes the agent's shared session. The task's trace lists the repair.

A resume whose pane shows no input box, or in a throttled slice, blocks its task instead, since it
may only be slow. A new session that also sends no `SessionStart` blocks its task as
[By hand](#by-hand) describes. A resume that follows a repair and stored no result, ask or wait
fails the task, as a second failure after a repair does.

Known limits: a resume that would have started just past its window is replaced too, and the new
session reads the old transcript at full price. A Codex run is not covered, since Priory does not
recognize Codex's prompt (see [codex.md](codex.md)). Priory does not know why Claude skips the hooks.

### When the session's transcript is gone

Claude can lose a session's transcript while its task sleeps. `claude --resume` then prints `No
conversation found with session ID: <id>` and exits before `SessionStart`. When a resumed run's
pane dies that way, the daemon reads the dead pane before it kills it. Claude's line, with the run's
session id, is evidence that the session is gone. So is a blank pane when the transcript path that
Claude reported for the session no longer exists. A path Priory never recorded, or one it cannot
read for another reason, is not evidence. The daemon then:

1. ends the run as `unresumed`, so the session is never resumed again,
2. repairs the task with the action `new session`, as above, and
3. makes the task `ready` with a first prompt that says the earlier conversation is lost. It names
   the task's pull request and branch, or its branch, and tells the agent to check the worktree.
   The prompts that were queued follow it, each once.

Any other exit before `SessionStart` blocks the task with `claude no longer runs in tmux session
<name>`, as a login failure or a broken `.envrc` does. A task that blocked that way on a lost
session before this repair existed recovers on `priory resume`: the resume prints Claude's line
again, and the daemon repairs it. A resume that follows a repair gets no second one.

A lost session never stands in for an older one either. When the latest session of the task's
agent is lost, the next run starts a new session, even if an older session of that agent is still
whole.

## Starting a new session by hand

A session stays on the Claude account its first run started on ([spend.md](spend.md#several-accounts)).
When that account is full and another has room, `priory fresh TASK` moves the task: the person
gives up the conversation, and the task keeps its work. Priory never does this by itself. A usage
cap's wait reason names the command when another account that the agent may use has room, such as
``waits: usage cap: seven_day at 90% of its ceiling of 40%; `priory fresh 1` starts a new session
on second, which has room, and loses the conversation``.

In one transaction, the daemon:

1. records the session that the task's next run would resume in `dropped_sessions`, so no run and
   no debate resumes it again, as with an `unresumed` run, and an older session does not stand in;
2. queues a prompt ahead of the task's other prompts: an earlier session did the work so far, the
   task works on its pull request and branch, and the agent reads the worktree, the branch's
   commits, `.priory/` and the pull request before it continues;
3. stops the task's kept process, if it has one, with the reason `fresh`.

The task keeps its state, key, branch, worktree, asks, waits and owned pull requests. A task that
waits on an ask or an event keeps waiting, and the answer or the event reaches the new session. A
ready task starts as usual. Its next run starts a new session, which picks its account as any new
session does, and later runs resume that one on its account.

It refuses a running task, an agent whose session is `shared` or runs in the cloud, and a step that
runs no agent of its own or whose agent has no session to resume. Only this runner's tasks take it,
by their id.

## Attaching to a run

`priory attach TASK` attaches your terminal to the tmux session of the task's live run, so you see
the agent's screen ([cli.md](../reference/cli.md) lists its options). It finds the run's tmux
session on the server your `TMUX` and `TMUX_TMPDIR` name, checks that a live pane there carries the
run's `@priory` tag, then runs `tmux -S <socket> attach-session -t '=priory-<task id>'`. A session
missing from that server, or without a live tagged pane, is refused, so you never attach to another
server's session of the same name. tmux keeps owning the session, so the agent goes on after you
detach.

`--read-only` adds tmux's `-f read-only,ignore-size`: you watch without typing, and your terminal
sizes the agent's window only while no client can type. Such a client does not protect the run from
its [budget](health.md#budget), a [spend cap](spend.md) or an
[urgent wake](room.md#what-is-never-stopped). `--print` prints the command instead, so a view host
can run it in a pane.

tmux 3.8 refuses `send-keys` while the client it picks is read-only. When the daemon presses a key
and tmux refuses it, the daemon pastes the key's bytes into the pane instead, so a read-only view
never stops the agent's prompts.

A tmux client from `priory attach`, Herdr's tab included, sits outside everything the web view's
[screen and keyboard](serve.md#a-runs-screen) enforce: redaction, keyboard grants, the key list
and `[serve] terminal`. It is a person at a shell on the runner.

### Following a task across its runs

`priory attach TASK --read-only --follow` keeps one view of the task until the task ends. It
attaches read-only to the task's live run. When that run ends and the task does not, it prints one
line, such as
`task 12 asleep: waits on ask 5 (Which database?); reattaches when its next run starts`, checks the
task once a second, and attaches to the next run when it starts. When the task is `done`, `failed`
or `dropped`, it prints `task 12 done`, or the other end state, and exits 0. When you detach, the
run's pane keeps running, and it exits 0 too. A session that dies before the daemon writes the
run's end, as at a daemon start, counts as the run's end, not as a detach.

It reads the state database and wakes nothing. `--follow` without `--read-only` is refused, since
following must never wake a task or type into it, and so is `--follow` with `--run`. With
`--print`, it checks that the task exists and prints the command that runs the follow loop, with
the full path of the `priory` executable, so a view host can run it in a pane. The command starts
with `env -u TMUX` and sets `PRIORY_DB`, `PRIORY_HOME` and `TMUX_TMPDIR` to the values the printing
process uses, so it reaches the daemon's state and tmux server from a login session's environment.
It refuses a `TMUX` that names a socket no `TMUX_TMPDIR` names. The loop opens the state file read
only, and refuses one that is missing.

Without `--read-only`, attach first appends a `factory.terminal.attach_issued` record through the
daemon. It records that someone asked for a command that can type, not that a client attached nor
what it typed, since tmux does not report a client's keys. Attaching changes no run's idle flag or
turn, which come from hooks, tool calls and the daemon's own typing.

### Waking an asleep task

`priory attach TASK` on an asleep task with no live run asks the daemon to wake it, and waits up to
120 seconds for the new run's pane. The new run resumes the agent's session in the same worktree, as
an answer does, with the prompt `A person attached to your session to talk with you. Wait for what
they type.`

- The task's open asks, waits and consults stay open. The woken run takes them over, so an answer
  or a report still reaches the agent as a prompt.
- The woken run stays live at its turn ends while you talk. It sleeps again on its open ask, wait or
  consult once it has sat idle for a minute and no client that can type has been attached for a
  minute, so you can detach and come back within that minute.
- `--read-only` wakes nothing. Nor does a retired task, whose worktree is gone, or a task whose wake
  starts no run, such as one whose result a gate holds on a person's answer.
- A run that does not start in 120 seconds, as when it waits for room, still starts later.

tmux refuses to attach from inside another tmux client unless you unset `TMUX` first.

## Opening a run when it starts

A model step with `attach = true` opens each of its runs where a person can watch it, through the
factory's [`[runs] attach`](../reference/factory.md#runs) command. Priory never calls a view host
itself: the command is the view host's adapter, such as
[`adapters/herdr/attach`](../adapters/herdr.md#opening-runs-in-herdr). Each debate turn's run gets
the command too.

After the daemon starts a run's harness in tmux, it runs the command once, in the factory folder,
with the task id and run id as arguments and `PRIORY_TASK`, `PRIORY_RUN`, `PRIORY_TMUX` and
`PRIORY_EXE` added to the daemon's own environment.

The daemon goes on with its loop and never holds or fails the run. A command that cannot start,
exits with a status other than 0, or runs past 30 seconds gets a `factory.run.attach_failed` record
with the reason and the tail of its output, and is killed at 30 seconds. A run whose harness did not
start runs no command. Each new run starts a new tmux session and runs the command again. A wait
inside a run starts no new run, so it runs none.

The command runs at every run, so it opens a view once per task when the view lasts across runs, as
`priory attach TASK --read-only --follow` does. The command decides: `adapters/herdr/attach`
opens nothing for a task that already has a live terminal. Nothing closes a view that follows its
task until the task ends. A daemon that restarts while a command runs does not check or stop it, nor clean up its log,
`attach/<run>.log` in Priory home.

## Kept runs

A run that ends asleep usually takes its agent process with it: the daemon kills its tmux session,
and the task's next wake resumes the session with `--resume` in a new process. A step with
`keep = true` keeps the process instead. Its run ends asleep, as any sleep does, and Priory records it
as the task's **kept run**. The tmux session, the agent and its prompt box stay as they were.

```toml
[[steps]]
id = "report"
decides = "model"
agent = "bonjour"
prompt = "Write the morning report."
effect = "read"
keep = true
attach = true
```

[docs/design/kept-sessions.md](../design/kept-sessions.md) holds the decisions behind it and the
slices still to come.

### What keeps a process

Every way a run ends asleep keeps the process of a `keep` step: an ask, a wait or a consult at its
`Stop`, an answer whose command still runs, a plan gate's ask, a gate's ask about a result, a stack's
closed pull request, a done gate's checks and a human step's ask. The step whose run ends decides.

`priory check` refuses `keep` on a human step, a code step, a debate step, a cloud step, and a step
whose agent has `session = "shared"`, since another task resumes that session in its own process.
A task has at most one kept run.

### A wake

When an answer, an event or a fired wait makes the task `ready`, the queue starts its run in the kept
process when the task's step can carry on there:

- the same agent as the kept run's,
- not an irreversible step, and no debate,
- both steps in the task's worktree, with no `checkout = "detached"`,
- both steps with the same [`skills`](skills.md#skills-per-step).

The new run is a new row of `runs`, on the kept run's tmux and harness sessions, as a run carried into
the next step is ([tools.md](tools.md)). The [outbox](outbox.md) types the wake's prompt, with every
event no prompt carried yet, at the process's idle prompt. No harness starts.

A wake waits, with the same reason as any start, on:

- a reached `day` or `week` [spend cap](spend.md#new-runs-wait);
- a [usage cap](spend.md#usage-caps), when the kept run's agent runs on Claude;
- a check of the agent's claude.ai connectors still running in the background;
- a mount in the task's worktree folder, or a fetch of its repository still running.

It skips the lane's and the trigger's `max_running` and the room check, since the process already
exists and the room already measures it. It skips the pause and the
[review limit](runs.md#review-limit), which hold new work only. It skips the runner's
[filters](runners.md#placing-tasks-with-filters) too, which hold only a task that never ran. The
daemon stops an excluded kept process between wakes instead, as the next section says.

Any other step starts a new process, as without `keep`: its start kills the kept process, whose tmux
session it reuses.

### When a kept process stops

The daemon stops a kept process and forgets the kept run when:

- its task leaves its sleep for anything but a wake: cancel, drop, done, a hold or a block;
- it stayed idle past `[keep] idle`, 8 hours by default;
- the runner holds more than `[keep] max` kept runs, 2 by default: the longest idle stops first;
- a queued task waits for memory: the longest idle kept process stops, one per tick, before any
  [urgent wake](room.md#urgent-wakes) stops a live run;
- this runner's [filters](runners.md#placing-tasks-with-filters) exclude its task now, after an edit
  of its runner file or when a filter's window opens. A lead's, an investigator's or a sweeper's task
  stays, as it does for the filters' start check;
- its task wakes, and it started in another [sandbox](sandboxes.md) or `network` list than a new run
  would get now. A new run starts in the current one;
- at the daemon's start, tmux answers that its pane is gone, as after a reboot, or it started with
  another kit than a new run of its agent would get now ([skills.md](skills.md)). A tmux call that
  times out stops no kept process: each tick asks again, and wakes none until tmux answers. A
  wake whose pane check gets no answer waits for the rest of the tick, with the reason `waits for
  tmux to answer whether its kept process lives`. When tmux timed out, every start in that tick
  that needs tmux waits too ([runs.md](runs.md)); when it answered with another error, the tasks
  behind the wake still start.

A kept process that quits while its task sleeps leaves its tmux session, with a dead pane, until the
task wakes or its keep time ends.

The task stays asleep with its waits, and its next wake resumes the session in a new process.

The daemon checks these once a tick, and only a kept run counts. A wake's run takes the kept run with
it until its turn ends, so no stop lands in the middle of a turn: the process stops at the first
tick after the turn's `Stop` keeps it again.

Each stop appends a [`factory.kept.stopped`](../trace-schema.md#factorykeptstopped) record, with
the reason and the words that say it, such as `runner desktop's filter !project=oss holds it`.
`priory task` prints it as `kept process of run 1 stopped at <time>: <why>`, and its `--json` lists
it in `kept_stops`.

### Watching a kept run

A kept run's process stays in its tmux session, so a terminal that `[runs] attach` opened keeps
showing the agent. `priory attach --read-only` attaches to a kept run, by task or by `--run`, and
wakes nothing. Without `--read-only`, `priory attach` refuses a kept run: no one types into it, so a
wake never lands in a half-typed line.

### Room for a kept run

An idle kept process holds memory and no tokens. Its run has ended, so it reserves no unused promise,
and the room's measured free memory already counts what it uses ([room.md](room.md)). It stays in the
[agents slice](room.md#agents-slice), whose limits cover it.

## Trusting the worktrees and the clone

Claude and Codex ask whether to trust a folder on their first run there, before any hook fires.
Priory never answers that dialog.

### With `trust_worktrees`

When the factory sets [`trust_worktrees = true`](../reference/factory.md#top-level-keys), the
daemon records the trust itself before each run starts, so no run stops on the dialog. It records it
only for the run's worktree, `worktrees/<owner>/<name>/<n>`, and its clone, `repos/<owner>/<name>`,
under Priory home, for a repository the factory names: a trigger's `repo`, the sweeper's `repo` or a
`[repos]` key. It resolves both paths through symlinks and `..` first, and writes nothing for a path
that resolves outside those folders.

- **Claude Code** has no flag that skips the dialog. The daemon sets
  `projects["<path>"].hasTrustDialogAccepted` to `true` for both paths in Claude's config,
  `$CLAUDE_CONFIG_DIR/.claude.json` or else `~/.claude.json`, and changes no other value, though it
  writes the keys back in sorted order. Claude rewrites that file while sessions run, so the daemon
  renames its copy over the file only when the file's inode, size and modification time are still
  the ones it read, and otherwise redoes its change, up to 3 times. It refuses a config that is
  missing or not a JSON object.
- **Codex** ignores a `-c projects."<path>".trust_level` override, but reads a profile. The daemon
  sets `projects."<clone>".trust_level = "trusted"` in its own profile,
  `$CODEX_HOME/priory-trust.config.toml`, and starts the run with `-p priory-trust`. Codex keys a
  worktree's trust on its clone. The daemon never edits `config.toml`, and starts the run without
  `-p` when `config.toml` marks the clone `untrusted`, sets a default `profile` that `-p` would
  replace, or cannot be parsed. It refuses a profile that is a symlink or not a regular file, since a
  jailed Codex run can write `CODEX_HOME`. Codex still runs only the hooks a person trusted with
  `/hooks`, so that step stays manual.
- **direnv** refuses a folder's `.envrc` until a person runs `direnv allow`. When `direnv` is on the
  daemon's PATH and the worktree has an `.envrc` that passes the check below, the daemon writes a
  direnv config folder of its own for the run, `direnv/<session>/` in Priory home, and starts the
  harness as `direnv exec <worktree> <harness>` with `DIRENV_CONFIG` naming it. Every command the
  agent runs then gets the `.envrc` environment, such as a nix flake's toolchain. The folder holds
  the person's `direnv.toml` without its `[whitelist]`, direnv's allow files for the checked
  content, a copy of the checked bytes, and a `direnvrc` that runs the person's own, then makes
  direnv run the copy in place of the worktree's `.envrc`. So a change made between direnv's hash
  and its load has no effect. The daemon never edits the person's direnv files, and deletes its
  folder once the run ended. It refuses the grant, and starts the run without direnv, when the person's
  `direnv.toml` cannot be read or parsed, when the person ran `direnv deny`, when `direnv/` in
  Priory home is a symlink, or when the `.envrc` fails the check. The task's reason then says
  `started without its .envrc:` and why. An agent's own `direnv exec` needs the person's own
  `direnv allow`.

  A worktree outlives its run. So without a check, an `.envrc` that one run's agent wrote would run
  at the start of the next, outside the tool guard and the harness's permissions. The daemon grants
  direnv only when the `.envrc` is a regular file of at most 1 MiB with the same content as on the
  commit the task started from, or failing that on the default branch. A stacked task is checked
  against the commit its bottom task started from. The daemon reads the default branch's head from
  GitHub, outside the clone, since every worktree shares the clone's refs and objects and an agent
  can write both. It fetches a commit the clone lacks, waits for each at most 10 seconds, and hashes
  each commit and its tree again, so a forged object does not pass.

  So a run also starts without its `.envrc` when the file is untracked, when the task changed it or
  merged a branch that did (until the change is on the default branch), when it is an older version
  from neither commit, when git writes it with other content than it stores (`core.autocrlf` or a
  filter), or when a git command of the check fails or times out: the reason then says
  `could not be checked` with the command and its exit code or seconds.

  The check covers `.envrc` alone. What it loads runs as the worktree has it: `flake.nix`,
  `flake.lock`, `.direnv/`, `.env`, a sourced script, a parent's `.envrc` through `source_up`, and
  programs in a `PATH_add` folder. The daemon's git reads the clone's config, which an unjailed
  agent can write (see [sandboxes.md](sandboxes.md#what-a-jailed-run-sees)). A task that started
  while `trust_worktrees` was off has no base commit, so its `.envrc` must match the default branch.
  The variables an `.envrc` exports reach the harness outside the daemon's secret redaction, so keep
  secrets out of it.

  The harness starts only after the `.envrc` loads. direnv gets 600 seconds, and a run whose
  `.envrc` still loads then blocks with a reason that names direnv. When direnv fails before the harness starts, as when the
  `.envrc` exits non-zero or `nix` is not on PATH in a jail, the harness starts without the
  `.envrc`, and the daemon records direnv's error as a `failed` `factory.run.trusted` record and in
  the task's reason.

Each path gets a `factory.run.trusted` record, whose `outcome` is `granted`, `present` or `refused`
(see [trace-schema.md](../trace-schema.md#factoryruntrusted)).

A trusted folder lets the repository's own settings run, as a person's trust does: Claude's
`.claude/settings.json` hooks, `env` and `permissions.allow` rules, `CLAUDE.md` and skills, and
Codex's `.codex/config.toml`. The daemon does not check those files as it does an `.envrc`: hooks an
agent wrote into `.claude/settings.json` run in the next run on the same worktree, or on a branch
stacked on it, outside the tool guard, and a hostile one may weaken the guard, for example with
`disableAllHooks`. So turning the key on vouches for every repository the factory names. A run
without claude.ai connectors or a server Claude Code provides gets `--strict-mcp-config`, which keeps
`.mcp.json` servers out. A run with connectors or a server Claude Code provides goes without it, and
its guard denies the tools of every server its agent does not name. Investigators load no project settings.

When a harness shows its dialog although the run's grant was `granted` or `present`, the daemon
reads the harness's config again:

- When the grant is gone, the harness rewrote its config from an older copy. The daemon blocks the
  task with the reason `<harness> asked whether to trust <worktree>: it overwrote the trust Priory
  recorded before it read it`, and starts the run again once with the grant written again. A second
  loss fails the task.
- When the grant is still there, this version of the harness likely keys trust differently. The
  daemon blocks the task at once with a reason that says so and asks a person to trust the folder
  by hand or turn `trust_worktrees` off, and writes a `factory.run.trusted` record with
  `outcome = "missed"` and the harness's `--version` line.

### By hand

Without `trust_worktrees`, Priory writes no harness config. Which trusted folder covers a task's
worktree depends on the Claude Code version: `worktrees/` in 2.1.42 and 2.1.198, the clone from
2.1.198 on. So a person trusts both once: the worktrees folder before the first run, and each clone
after Priory created it.

```sh
cd "$PRIORY_HOME/worktrees" && claude              # accept the dialog, then /exit
cd "$PRIORY_HOME/repos/<owner>/<name>" && claude   # accept the dialog, then /exit
```

Each second, the daemon reads the screen of every run that has sent no `SessionStart`. At Claude's
trust dialog, it ends the run as `exited`, kills its tmux session and blocks its task with a reason
that gives the two commands above. Then `priory resume` starts the task again.

A run that sends no `SessionStart` within its window for another reason also ends as `exited`. The
window is 60 seconds from its start, or 180 when Priory recorded the run's trust. Under direnv, the
`.envrc` gets 600 seconds to load and the window counts from there. The daemon kills the tmux
session and blocks the task with the reason `<harness> showed no SessionStart within <n>s`, then
either the trust commands or a cause, then `. Resume the task to try again. Its pane ended with: `
and the last 5 non-empty lines of its pane, joined by ` | `, so a person sees the dialog or warning
that stopped it. The daemon log gets the last 30. Both hide secrets as the screen does (see
[serve.md](serve.md#a-runs-screen)), and show `[redacted]` alone when one still shows.

The cause is the first of these that applies:

- Since the run started, the CPU quota of the [agents slice](room.md#agents-slice) kept back at least 10%
  of the CPU its agents wanted: `priory-agents.slice was throttled: ...`, with the share and the
  quota.
- Claude's pane shows its input box: `its prompt is ready and asks for no trust, so its SessionStart
  hook is late or never reached the daemon`.
- Priory recorded trust for each path of a Claude run (see
  [With trust_worktrees](#with-trust_worktrees)): `it started too slowly`. The window then reads
  `within 180s although Priory recorded its trust`.

At Claude's input box, or with recorded trust, the cause replaces the trust commands, so a person
does not accept a trust that is not missing. Elsewhere, as at Codex's `Hooks need review`, a
throttling follows the commands.

The daemon never restarts such a run by itself, since a restart changes nothing that made it slow,
except as [When a resume never starts](#when-a-resume-never-starts) says. `priory resume` starts it
again. Its queued prompts stay queued, and a prompt it was launched with returns to the queue. The
`runs` metrics group counts these starts as `error` (see [metrics.md](metrics.md#the-runs-group)).

Priory does not read Claude's trust store to warn ahead of a run: the store is Claude's private
file, and its rule changed twice in the versions above.
