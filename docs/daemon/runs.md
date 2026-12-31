# Runs

A run is one task step worked by one agent's harness process. Each second, the daemon starts a run
for each `queued` or `ready` task whose step decides `model`, in [queue](#queue) order, if it fits
in the [room](room.md), so a factory never runs more agents than its machines can take. A model step
that leads to another model step with the same agent carries the process on into a new run, so each
run has at most one result. A step with another agent, or with other
[`skills`](skills.md#skills-per-step), gets a new run and a new process (see
[tools.md](tools.md#moving-on)).

Before it starts runs, each tick checks every `queued` and `ready` task's step. A step its workflow
no longer has blocks the task with `step <id> is not in workflow <name>`. A human step with no open
ask gets its ask and the task falls `asleep`, as a move into the step does, so a workflow can start
at a human step. A held task gets its ask once its hold releases it.

A run works in the task's repository: its task request's `repo`, else its trigger's, stored when the
task is created. The daemon creates the worktree on a new branch from the remote's default branch
(see [home.md](home.md#worktrees)), and stores that commit as the task's `base_sha` the first time,
so a scorer and a benchmark know where the task started. A clone, a fetch and a checkout take
seconds on a large repository, so a thread makes a missing worktree outside the tick (see
[Making the worktree](#making-the-worktree)). When the repository has
[recipes](#recipes), a setup or resume runs first. The daemon then records the run and task as
`running`, kills any tmux session `priory-<task id>` an ended run left, and starts the agent's
harness in a new detached session of that name, in the worktree. Each step starts its own agent's
harness, so one workflow can mix `claude-code` and [`codex`](codex.md). `claude` gets:

- `--session-id`, a UUID Priory stores, or `--resume <id>` when an earlier run of the step's agent
  reached `SessionStart`. A task keeps one session per agent, and an agent with `session = "shared"`
  keeps one across tasks (see [sessions.md](sessions.md#shared-sessions)).
- The agent's `--model` and `--effort`, the factory's skills as `--plugin-dir` (see
  [skills.md](skills.md)), and the agent body, then the factory's [writing guide](writing.md), as
  `--append-system-prompt`, or `--append-system-prompt-file` with `instructions.md`.
- `--permission-mode`: the agent's `permissions.defaultMode`, or `manual`, whatever the user's own
  settings choose. In `manual` mode every permission request reaches Priory's deny hook (see
  [health.md](health.md)); in `auto` mode Claude's auto mode decides. `priory check` refuses
  `bypassPermissions`.
- `--settings`: the `SessionStart`, `UserPromptSubmit` and `Stop` hooks; a permission for the
  `priory` MCP server's tools plus the agent's `allow` and `deny` rules; a `PreToolUse` hook that
  denies `AskUserQuestion` and tells the agent to call `ask`; the permission hooks; and a
  `skillOverrides` that turns off `auto-mode-setup`, whose panel would hold the session until a key
  closes it; and a `statusLine` command, `priory hook StatusLine`, that sends the plan's usage to
  the daemon ([spend.md](spend.md#where-the-reading-comes-from)). It replaces a status line of the
  person's own settings in the run.
- `--mcp-config`: `$PRIORY_HOME/prompts/<session>.mcp.json`, readable by its owner only. It holds
  the `priory` MCP server and the servers the agent's `mcpServers` names, copied from the user scope
  of the person's Claude config at each start. A definition can hold tokens, so it never goes on the
  command line or in a log. A name the config lacks blocks the task (see
  [agents.md](../reference/agents.md#mcpservers)).
- `--strict-mcp-config`, so the run loads no other MCP server of the person's config. Claude Code
  loads no claude.ai connector and none of its own servers under it, so a run with
  [`connectors`](../reference/agents.md#connectors) or a server Claude Code provides, such as
  `claude-artifacts`, goes without the flag: its `--settings` deny every other server of the
  person's config and of their enabled plugins, and its tool guard denies a tool of any server or
  connector it does not name.

The same tmux command tags the new pane with the option `@priory`, set to the harness session id.
The daemon types only into that pane, even when a person opens other panes in the session. Each
second, it checks every live run's [health](health.md). A git or tmux error ends the run as
`failed`, or blocks the task when no run exists yet.

tmux owns the agents, so the daemon can stop and start again without stopping them. On start, it
lists every tagged pane in one tmux call. It keeps every live run whose session still exists, and
kills each tmux session whose tagged pane carries the session of an ended run that no live run
continues there. When that call times out or fails without saying the session or the server is
gone, the start ends no run and kills no session. Each tick then makes the same call first, until
these checks run. Until then, a tick ends no run whose pane it finds gone: the checks end it
`lost` once tmux answers them, as a tmux server killed while they waited can answer the first call
with an error and the next with no server at all. A tick whose call got no answer asks tmux nothing more, as below. A tmux server that is not running
answers that every pane is gone, and one left running with no session answers `no current target`.

Within a tick, each tmux call waits at most the loop timeout, 30 seconds or the `command_timeout`
when that is shorter. A start's `new-session` is the exception: it waits the `command_timeout`, as
a start that gets no answer blocks its task. Once a tmux call of a tick gets no answer, the tick
asks tmux nothing more: no listing, capture, kill, paste or key press. A start's `new-session` still
runs after its own `set-environment` got no answer, since the start would fail otherwise. So a tmux
that hangs for good holds a tick for one loop timeout, or for one loop timeout and one
`command_timeout` when it meets a start's `set-environment` and then its `new-session`.

A decision that needs tmux waits out its silence for at most the silence limit: the
`command_timeout`, and at least 60 seconds, counted from the first tick of a run of ticks that each
got no answer. A pasted prompt waiting for its Enter or its submit stays as it is in such a tick,
and its minute of failures starts over. Once the silence lasts the limit, the prompt becomes
`uncertain` and the desk shows it. The capture after a second Enter, and the screen a run that sent
no `SessionStart` is judged by, wait the same way, so a resumed run is not judged on a screen tmux
did not send. A tick with no answer starts no run that
needs a tmux process: each such task waits with the reason `waits for tmux to answer before it
starts a process`, and starts on a later tick. A cloud run waits too, since its session starts in
tmux, and the tick starts no idle compaction. A start whose `new-session` gets no answer, or whose
client a signal killed, fails, and tmux may still make its session later: the next tick that gets
an answer kills that session, so no agent runs behind a failed run or compaction. A kill that gets
no answer, or that the tick does not make, is made the same way: the next tick that gets an answer
kills the session of every ended run. After a kill of a session got no answer, the daemon does not
kill that session again for 5 minutes, or the silence limit when that is shorter, so the ticks
between go on with their other work. Until then, each kill of it asks only whether the session still
exists. One that is gone counts as killed, as does one whose name tmux gave to a new session. A
start that needs that session gone waits while tmux gives no answer. It blocks only when the
session still exists, with the reason that an ended run's agent may still run in it, and the
seconds after which a resume can kill it. That sweep finds a session by the tag on its pane, which the
session of a cloud start's `claude --cloud` lacks: a kill of that session that gets no answer is not
made again.

At the start, a live run whose tagged pane is listed dead, and whose `SessionStart` arrived, had an
agent that quit while its server ran, as each window keeps `remain-on-exit`. Its result, ask or
wait settles it as the turn's `Stop` would have. Otherwise the start leaves it to the first tick,
which ends it `exited` ([health.md](health.md)). A dead pane of a run with no `SessionStart` counts
as gone. A live run whose pane is gone
was lost with its tmux server, by a reboot or a killed server, so the agent is not at fault. While
the daemon runs, a tick ends a run the same way when its pane is gone and no tmux server runs
([health.md](health.md#a-tmux-server-that-dies)). Unless
its result, ask or wait ended the turn, the run ends `lost` and its task becomes `ready` with the
prompt `Priory found tmux session <name> gone, as after a reboot or a killed tmux server, so this
run was interrupted. Check the worktree, then continue.` When the task's previous run was lost too, or
repaired after an exit, and this one stored no ask or wait, the task blocks
([health.md](health.md#interrupted-twice)). A prompt the lost run attempted stays `uncertain`, unless the run never
reached `SessionStart`: then it is queued again after the one that says the run was lost.

A code step's [`run` action](tools.md#the-run-action) is not a run: it starts a command without
tmux, an agent or a room check, and a restarted daemon kills that command and fails its step.

## Making the worktree

On a repository of 50,000 files, `git worktree add` takes 1 to 2 seconds. While a tick runs it,
the daemon reads no message, answer or finished step, so five starts in one tick held the daemon
for 11 seconds. A start whose worktree is missing therefore hands the clone, the fetch and the
checkout to a thread, and the tick goes on:

1. The start records a row in `starts` and sets the task's reason to `makes its worktree`. The
   queue skips the task while the row is there.
2. The row counts as a live run of the step's agent: against the lane's and the trigger's
   `max_running` and the cloud's run cap, for the memory the run needs, which memory grants see
   too, and as the holder of a [shared session](sessions.md#shared-sessions).
3. A later tick finds the thread done. It records what the start records: the commit the branch
   starts from, a recovery, and the setup or resume recipe owed. Then it drops the row.
4. The same tick admits the task again, with every check of a start, and finds the worktree in
   place. A task cancelled or given away meanwhile starts nothing, and keeps its worktree as a
   start that waits keeps it. A task that took a [pass](room.md) ahead of a head that waits for
   room keeps that pass.

A step with `checkout = "detached"` gets its run's own checkout the same way, with the reason
`makes its detached checkout`, and its run takes the session that checkout was made for.

A failed creation blocks the task with git's words, as a start inside the tick did. A fetch that
timed out makes the task wait, as before. A worktree that is already there, the case of each
later step, is read inside the tick, since that takes two quick git calls.

Git adds the worktree at its own path in `worktrees/`, as a start inside the tick did. The row in
`starts` names that folder, and says whether the start makes the task's branch. The tick that finds
the thread done records the worktree and drops the row in one transaction, so no run starts on a
folder the row still names. An upgrade waits while a row is there.

A daemon can still stop while a row is there, by a crash, a signal or a release that ran before
it. At its next start it moves the row's folder to [the trash](sweep.md#the-trash) only when every
one of these holds:

- No run of the task started after the row was written. A release before 264 ignores the row and
  can run the task in that folder.
- The folder is a real folder, with no symlink on the way from `worktrees/`.
- Git's entry in the clone names that folder, and the folder's `.git` names the entry.
- Git's entry still carries the lock of an add under way, or `git status` shows no change, no
  untracked file and no ignored file in it.
- A ref other than the task's branch holds the commit of the folder's HEAD, or the branch stays
  and holds it. A commit made on a detached HEAD therefore keeps the folder. A HEAD git cannot
  read keeps it too, unless the lock shows that the add never wrote one.

It deletes the task's branch only when the start made it and another ref holds the branch's tip.
A branch with a commit of its own keeps the folder and the branch. Then the task starts again,
once, with its setup.

In every other case the folder stays as it is, and so does a folder whose move to the trash fails.
No setup ran in it, so the task blocks with the folder's path and why it stays, in place of
starting on it. The block and the row's drop are one transaction, so a later stop keeps the block.
Keep what you need from it, delete it, then run `priory resume TASK` to make it again. A row whose
task ran since only goes: that run used the folder.

While a process still works in the folder, as git that a killed daemon started can, or while git
fails, the row stays. The task reads `makes its worktree again once the last daemon's git ends:`
and the reason, and the daemon tries again every 10 seconds. After 30 tries, about 5 minutes, the
task blocks the same way. A task that ended meanwhile keeps its own reason. Its folder goes to the
trash under the same rules, so a revive makes the worktree again with its setup. Its row goes even
when the folder stays. A task that is held or blocked keeps its row, and the folder as it is, until
it waits for its start again: then a pass judges the folder as above.
[starts-model.md](starts-model.md) says why.

The checks that read the disk count a worktree being made before git writes it: at the size of the
last worktree of its repository the daemon made, or else at twice the clone's packed objects. While
a thread clones a repository for the first time, a start of another task in it waits with
`waits for room: owner/repo is being cloned, so its size is not known yet`. Starts in other
repositories go on.

A task that stacks on another task's branch takes that branch's head when its thread adds the
worktree. A later move of that branch is the other task's ordinary work, as for a task that runs.

Several threads can add worktrees of one clone at once, since git locks each new worktree's entry
while it adds it. Their fetches take turns on the clone's fetch lock. A start of a worktree that is
there takes no fetch lock, so a fetch that runs never holds the tick. No cap limits the adds at
once beyond `max_running` and the disk checks: 5 adds of 50,000 files at once took 12.8 s of git
in all against 9.3 s one after another, and every run started 4.4 s sooner.

## A person's words before a result

A task never sleeps, moves to its next step or ends over a person's words that no run read. Those
words are a person's `say` and a person's answer to an agent's ask. Each waits in a queued prompt
while the run works, and the run reads it at the end of its turn.

- A `result` that arrives while such words wait is refused. The reply quotes the words and tells
  the agent to end its turn, read them as its next prompt, then call `result` again. A result is
  final, so the words must be able to change it. The words stay queued, so a reply that a crash
  or a harness loses still leaves them to type. The agent may read them twice. A cloud run reads
  nothing after its start, so its result is not refused.
- Words that arrive after the `result`, before the turn's `Stop`, keep the run live: they are typed
  first, and the run's next `Stop` settles the result. When the result leads to a model step, that
  step's first prompt carries them instead.
- A checks gate that turns green waits for them ([waits.md](waits.md#done-and-checks)).
- A task that must end anyway, such as at a merge, a cancel or a close of a parked pull request,
  keeps the words queued and names the first of them in its reason: `done with a say no run read:
  TEXT`, `done with an answer no run read: Answer to ask ...`, or its own reason followed by
  `; a say no run read: TEXT`. A reopen or a revive starts the next generation with them. Words
  still queued come before a prompt that was typed but not yet submitted, since its run may have
  read it already.
- A say to a task that waits on a step's ask shows on that ask, so the person who answers it reads it.
  The answer leaves the say queued: when it leads to a model step, the task wakes there at once and
  its run reads the say.
- An answer autopilot gives, and an answer to an ask that was withdrawn or replaced, are not a
  person's words here.
- Another task's words, from its `message` or `hand_over` tool or a run's `priory add`, refuse a
  `result` the same way. The reply quotes them as data under that task's name, and an ended task's
  reason reads `a message from task N no run read`. They never count as a person's: prompts merge,
  so a prompt that holds any agent's words is that agent's, and only the says and answers that a
  merge put in it, each after the words Priory puts before it, stay a person's.
- An answer belongs to the ask it names, which stays on its runner. So a takeover never carries
  it, and the person gets the note `Your answer to task N was not sent`
  ([runners.md](runners.md#a-say-moves-with-its-task)).

On its start, the daemon marks the queued answers of active tasks that a person gave before an
upgrade to these rules, and wakes each asleep task at a model step that holds such words and waits on
no open step ask, as a say would. Tasks that ended stay as they are.

## Requesting a task from a run

A run starts without the factory's secret variables (see [secrets.md](secrets.md)), so it never
holds the log's connection string. When a run's agent types `priory add`, or `priory request` on a
factory whose `[log] backend = "postgres"`, the command sends the request to the daemon over its
socket. The daemon finds the run from the process that sent it, checks the request as the command
does, then publishes it on the log. A request refuses with `request refused: ...` in these cases:

- It comes from a process outside every run's pane, so the daemon cannot tell which run sent it.
- Off Linux, the daemon cannot read which process sent it, so it refuses every request from a run.
- It names a factory folder other than the daemon's own.
- An active task of another workflow holds its issue, and it does not pass `--alongside`.
- It parks its task, which no flag of `priory request` does.
- A run of an abbot's wake breaks the abbot's worker rules or its project's `workers` cap, as
  `priory add` would (see [abbots.md](../reference/abbots.md#wakes)).

A run of an abbot's wake starts a worker, as its `priory add` does. The worker carries the
abbot's label and the wake's project label, and relates to the wake's task.

The daemon stamps the source event's `task` with the run's task, which it reads from the process
that sent the line. In a factory with runners, `runner` names the runner that holds that task,
since each runner numbers its own tasks. The event's `person` is the `$USER` of the run's process,
which the CLI sends. On a herdr-bus log, a run's `priory request` publishes directly, as a
person's does.

## Recipes

A repository's recipes tell the daemon how to prepare a worktree, so no run has to find out how to
install and build it. [`[repos."owner/name"]`](../reference/factory.md#repos) holds them:

| Recipe | When it runs |
| ------ | ------------ |
| `setup` | After the daemon adds a task's new worktree, before the first run's agent starts |
| `resume` | After the daemon adds back a worktree that a retirement or a sweep removed, before the next run's agent starts. Also after a teardown ran in a worktree that then stayed |
| `teardown` | Before the sweep removes the worktree of an ended task, and before a retirement removes the worktree of an asleep task (see [sweep.md](sweep.md)) |

A recipe runs as a code step's command does: in the task's worktree, in its own process group, with
stdin closed and the environment of the [`run` action](tools.md#the-run-action). Past its `timeout`
it is killed with its children, and children it leaves in the background are killed when it ends.
Only `exit 0` succeeds. The daemon keeps the last 2000 bytes of its stdout and stderr together.

A recipe runs in the background, so the daemon goes on with other tasks and hooks. While a setup or
resume runs, its task stays `queued` or `ready` with the reason `runs its setup` or `runs its
resume`. When it succeeds, the run starts at the next tick. A failed setup or resume blocks the task,
with the status and the last 5 lines of output, secrets hidden as a
[run screen](../reference/serve.md#run-screen) hides them:

```text
setup failed: exit 3. Its output ended with: installing | token [redacted] | npm ERR! missing script: build
```

`priory resume <task>` runs the recipe again, then starts the run once it succeeds. A cancelled
task's recipe is killed. A restarted daemon kills a recipe its predecessor left running and ends it
`interrupted by a daemon restart`, which blocks its task. The daemon follows an edit of
`factory.toml` without a restart (see [reload.md](reload.md)), so `priory resume <task>` after a fix
to the recipe runs the fixed recipe.

[`priory check --repo`](../reference/readiness.md#setup-files) counts a repository's setup recipe
as meeting its `setup` criterion.

A recipe has no decider or effect of its own: it works in the task's worktree, which is reversible,
and the factory's pull request is the person's approval of what it runs. So `priory check` refuses a
recipe whose command the [tool guard](guard.md) holds irreversible, such as `gh pr merge`.

A code step that adds back a retired worktree, such as `open-pr`, runs no resume; the task's next run
starts it first. Known limits: the room check does not count a recipe's memory or CPU, since the
agent's admission comes after it, and a recipe runs on the runner that owns the task, so each runner
needs the recipe's tools.

## Queue

The queue holds the `queued` and `ready` tasks at a model step. It starts their runs in band order,
then in the order a person set inside the band, then oldest first, or in
[turns between lanes](#turns-between-lanes). Code steps run oldest first (see
[tools.md](tools.md#code-steps)). A lead's or an investigator's task starts ahead of every other
task of its band, even ones a person ordered (see [Work already running](#work-already-running)).

The bands are the factory's [`bands`](../reference/factory.md#top-level-keys), highest first. A new
task's band is its request's `band`, else its trigger's, else its workflow's, else the last band. A
request band the factory lacks counts as no band, and a task whose band a later `factory.toml`
dropped comes after the last band. The daemon records the bands, `age`, `fair` and each workflow's
`wake_band` in the state file when it loads the factory, so listings and `priory move` read them
without the factory.

[`priory move`](../reference/cli.md) puts an active task in another band, after the tasks a person
ordered there, or sets its place in the person's order of a band. A move that sets a place numbers
every active task of the band in its current order, so tasks that arrive later go after them. It
writes the state file directly, needs no daemon, and the daemon reads the new order on its next tick.
`move`, `hold`, `release` and `cancel` take `--expected REVISION`, so a change made on a stale read
never applies.

A task at the head of the queue in a band of `[queue] preempt` may mark live runs of lower bands to
stop at their next turn end, so it fits. See [room.md](room.md#urgent-wakes).

### Milestone order

The tasks of `linear.view` and `linear.project` triggers follow their project in Linear. Per band, a
project's `queued` and `ready` tasks keep the places their age gives them in the queue, and fill
those places by their milestone's order, then its target date (a milestone with no date after one
with a date, and issues with no milestone last), then the issue's own order. So tasks 3 and 8 of one
project trade places when task 8's issue is in the earlier milestone, and the tasks between them stay
where they are. A task in any other state gives its place to no one. Each project is ordered by
itself, and a task whose issue has no project starts by age.

A later milestone queues behind an earlier one, but does not wait for it to have no open task. The
intake's next poll after a change in Linear reorders the queue. Bands, [aging](#aging) and a person's
order come first: a task that [age](#aging) moved up trades places only with those that start in the
same band, and a task `priory move` placed keeps its place and follows no later change in Linear.
`priory move <task> --band <band>` gives a task's place back. With
[`fair = "lane"`](#turns-between-lanes), lanes take turns before milestones.

### Aging

Strict band order lets a steady flow of `today` tasks keep a `later` task waiting forever.
[`[queue] age`](../reference/factory.md#queue) bounds that wait: for each `age` a task has waited in
the queue, it starts as if it were one band higher. Its wait counts from when it last became
`queued` or `ready`, so a run, a sleep or a hold starts it again. It stops at the highest band that
is not in `preempt`: with `age = "24h"` and `preempt = ["blocker"]`, a `later` task reaches `now`
after two days. In the band it reaches, it starts after the tasks a person ordered there, then with
the other tasks by age, or in its lane's turn under `fair = "lane"`.

Aging changes start order only. The task keeps its own band: `priory move`, the listings and an
urgent wake read it, so an aged task never stops a run. `priory queue` shows the band it moved up to
in its `aged` column. One wait remains by design: an aged task never passes a task of a band that
preempts, so a factory whose `blocker` tasks never end still keeps every other band waiting.

### Wake band

A task that sleeps on an `ask` or a `wait` keeps its band, so a review on its pull request queues it
behind every younger task of a higher band.
[`wake_band`](../reference/workflows.md#top-level-keys) gives the work a person waits on a higher
band. When any wake makes one of the workflow's tasks `ready`, the task takes `wake_band` if it is
higher than its own, after the tasks a person ordered there. Unlike aging, the raise changes the
task's band, so a `wake_band` in `preempt` lets the woken task stop a run. The task returns to its own
band when it next sleeps or ends, and takes its place there by queue order. A `priory move` while it
is raised ends the raise.

### Turns between lanes

Inside a band, the queue starts the oldest task first, so 40 tasks in one lane hold every other
lane's work of that band behind them. [`[queue] fair = "lane"`](../reference/factory.md#queue) makes
the queue take turns between lanes instead. Among the tasks of a band that no person ordered, it
starts the oldest task of each lane before the second task of any lane. Among those, the lane whose
last run, of any of its tasks in the band, started longest ago goes first, and a lane with no run
yet goes before any other. A tie goes to the oldest task. So three new tasks in `a/x` and two in
`b/y` start as `a/x`, `b/y`, `a/x`, `b/y`, `a/x`.

The queue keeps no turn state. It derives the order from the state file on each tick, from each
task's rank in its lane and the lane's latest run id, so a restart or a second reader computes the
same order, and `priory tasks` shows it. Run ids break ties, since two runs can start in the same
second.

A person's order still wins: the tasks placed with `priory move` start first, and a move numbers the
band in its fair order. Fairness changes only the order: a task that waits for room still holds back
every task behind it.

`fair = "trigger"` takes turns between triggers in the same way, for a factory whose lanes do not
match its sources: the oldest task of each trigger first, then the trigger whose last run started
longest ago. A task with no trigger file, such as one from `priory request` or `priory add`, has
the trigger `cli`. So all such tasks share one turn.

### Weights

Under `fair = "lane"`, a lane's [`weight`](../reference/lanes.md#lane-keys) gives it that many turns
for each turn of a lane of weight 1. A lane of weight 2 shares a turn between its two oldest tasks,
and counts its run two runs back as its last. So four tasks in `a/x` of weight 2 and two in `b/y`
start as `a/x`, `a/x`, `b/y`, `a/x`, `a/x`, `b/y`. The order still derives from the state file on
each tick, with no turn state to keep. A weight counts only under `fair = "lane"`: under
`fair = "trigger"`, every trigger has weight 1.

### At most so many running

`max_running` on a [lane](../reference/lanes.md) or a [trigger](../reference/triggers.md) holds new
starts past a count. A run counts from its start to its end, so an asleep task counts for nothing.
Once a lane's or trigger's tasks have that many live runs, each of its other `queued` or `ready` tasks
waits with the reason `waits for its lane: 2 of 2 running`, or `waits for its trigger: ...`. Unlike
a task that waits for room, it holds no one back, and it starts on the tick after one of those runs
ends. A woken task waits too, since its run is a new start, and so does a task a person ordered. The
cap never stops a running task.

While a lane's or a trigger's cap holds a task, `priory desk` and the web desk show one line for it,
such as `lane core/intake at max_running: 2 of 2 running; 3 tasks wait`. The line goes once the
tasks start or stop waiting.

The cap is hard: a task of the first band waits too, unlike under the [review limit](#review-limit).
A lane or a trigger caps its runs for a service that limits its rate, and an urgent task would hit
that limit as any other. A task at its cap waits for its lane, not for room, so it never stops a
lower band's run under `preempt`. Only a lead's or an investigator's task passes the cap. Under
`fair = "lane"`, the queue passes over a lane at its cap. A start whose worktree a thread still
makes counts as a live run (see [Making the worktree](#making-the-worktree)).

A lane's cap can hold only in a window of the week, its `when`, with `max_running_outside` outside it.
The daemon reads its clock on each tick. When the window opens with more live runs than the cap, they
carry on, and new starts wait with a reason such as `waits for its lane: 3 of 2 running`. `priory
queue DIR` and the web view's Work By turn show each capped lane's live runs, the cap in force and its
window. With several runners, each daemon counts only its own runs.

### A lane's tasks at once

`priory move --lane LANE` and `priory hold --lane LANE` act on every `queued` or `ready` task of a
lane in one change: a refusal for one task applies to none. A running task is left as it is.
`move --lane` keeps the lane's order: with `--top`, its first task goes to the top of the band and
the others follow. `hold --lane` takes only `--reason` and `--until`.

`priory release --lane LANE` releases only the tasks that `hold --lane` holds. A task held another
way, such as with `--merge` or `--after`, stays held until its own conditions are met or a person
runs `priory release TASK`. A task held again with `priory hold TASK` after a lane hold is held
another way. See [cli.md](../reference/cli.md).

### Review limit

A factory can open pull requests faster than a person reviews them. Each waiting pull request costs
attention, and a branch that waits long costs a rebase later.
[`[queue] review_limit`](../reference/factory.md#queue) holds new starts while too many pull requests
wait for a person.

A pull request waits for a person while it is open and its task is not `queued`, `ready`, `running`,
`failed` or `dropped`: the task sleeps on its checks, an ask or a wait, is held or blocked, or is done
with the pull request still open. A task that a review wakes is `ready`, so its pull request stops
counting while its agent answers.

A lane's own [`review_limit`](../reference/lanes.md#lane-keys) in `lanes.toml` replaces the
factory's for that lane, and holds even when the factory sets none. A batch counts against
`[queue] review_limit`.

Each tick, a `queued` task at a model step whose first run has not started counts the pull requests
that wait for a person in its batch, when it is a [batch](batches.md) entry, then in its lane (tasks
with no lane count together). When either count reaches the limit, the task stays `queued` with the
reason `waits: review limit: lane core/intake has 5 pull requests waiting for a person, at the limit
of 5`, or `batch 4 has ...`. It holds back no other task, and starts on the first tick after a merge,
a close or a woken task brings the count under the limit. A batch's entries thus spread over the days
its person takes to review.

A task of the factory's first band starts whatever the count, so an incident fix does not wait for an
unrelated review, and so does a lead's or an investigator's task. The limit holds only a task's first
run: a woken, resumed, revived or stopped task works on a pull request that already exists. `priory
desk` prints one line per lane or batch whose limit holds a task: `review limit reached: lane
core/intake has 5 pull requests waiting for a person, at the limit of 5; its new runs wait`.

#### A limit held too long

Each tick, the daemon also counts the waiting pull requests of every lane and batch that has a limit,
whether or not a task waits on it. It records when a count reaches its limit and when it drops below
it, and writes nothing on a tick that changes neither. A factory with no limit counts nothing. A
count that stays at the limit for
[`[queue] review_limit_notice`](../reference/factory.md#queue), one day by default, puts one `review`
row on the [desk](desk.md): `lane core/intake stayed at its review limit since
2026-12-01T10:00:00Z: its pull requests wait for a person and its new tasks wait to start`. The row
is a `warning`. For a batch whose every entry ended, the row leaves out its new tasks. It stays one
row however many ticks pass, and leaves the desk on the tick the count drops. A count that reaches the limit again starts a new row and a new wait.

Known limits:

- The count reads only the pull requests a task opened or claimed, not one a person opened by hand.
- A pull request counts until the intake reports its merge or close. A draft counts too.
- A workflow whose first step is a code step starts that step whatever the count.
- With several runners, each daemon counts only the tasks of its own state file.

### Rollout window

[`[batch] rollout`](../reference/factory.md#batch) caps how many pull requests a [batch](batches.md)
opens in a day, beside the review limit. It sets the pace of a batch however fast its person merges.

Each tick, a batch entry whose first run has not started counts the pull requests its batch's tasks
opened in the last 24 hours, open, merged or closed. When the count reaches the window, the entry
stays `queued` with the reason `waits: rollout window: batch 4 opened 3 pull requests in the last
day, at the window of 3`. It starts once the oldest of them is a day old. The batch's review limit
counts first. The same exceptions apply: a task of the first band, a lead's or an investigator's task
and a task's later runs never wait. `priory desk` prints one line per batch that the window holds:
`rollout window reached: batch 4 opened 3 pull requests in the last day, at the window of 3; its new
runs wait`.

Known limits:

- A claimed pull request counts as opened when its task claims it, since its `created` time
  defaults to the moment the daemon records it.

### Work already running

A task that consults an investigator, or asks under `intervention = "hands-off"`, sleeps and gives
back its room. The daemon queues a task for the investigator or the lead in the asking task's band
and lane, with the trigger `priory/consult` or `priory/lead`. Its answer is the rest of work already
started, so the queue treats it as such:

- It starts ahead of every other task of its band, so a backlog does not take the room the asking
  task gave back. A consult's `[consult] deadline` counts the wait (see
  [tools.md](tools.md#consulting-an-investigator)).
- `priory pause` does not hold it, as it holds no woken task.
- The review limit does not hold it: the person is not told about a routed ask.
- `max_running` does not hold it, since the asking task's run, which counted, has ended.

A reached `day` or `week` spend cap or a usage cap still holds it (see
[spend.md](spend.md#new-runs-wait)): the answer would buy nothing, since the asking task's next run
is held by the same cap. A higher band's task, a task that waits for room ahead of it, the runner's
filters and a busy shared session hold it as any task.

### Keep busy

A trigger with [`pool`](../reference/triggers.md#keys-every-trigger-takes) fills a pool of
[`keep-busy.toml`](../reference/keep-busy.md) instead of requesting a task. Its task request becomes
an item of the pool, and `priory inbox` shows it as `pooled`. The trigger's `issue.left` takes the
item out again. A request routed a second time, as on a replay, does not bring back a picked item.

The picker fills only an idle queue. After a pass over the queue that started nothing, it requests
one task when fewer picked tasks than `depth` have not started, no usage cap holds (see
[spend.md](spend.md#usage-caps)), no queued task waits for room, and the would-be task passes the
queue's own start checks: the pause, the runner's filters, spend and usage caps, the review limit,
`max_running` and room.

It walks the pools in their order, and each pool's items in the order they entered. The pools with
a `weight` split the picks in proportion to their weights, in the place of the first of them: the
one furthest behind its part of recent picks goes first, and an empty one passes its turn on.
Recent picks are the last 20 picks of the weighted pools this runner walks: a pool pinned to
another runner, a pool turned off and a pool without weight do not count. A shared pool's picks
count whichever runner made them, since every runner reads every pick from the log. So weights of
3 on `errors` and 1 on `backlog` give `backlog` one pick in four while both have items. Before those
pools have a pick, no pool goes first, so a fresh start walks the pools in their order. Without a
`weight`, a pool waits for the pools above it. [Order and
starvation](../design/keep-busy.md#order-and-starvation) explains the rule. It passes over an item
when:

- its zone is red, none, two zones or an unknown zone, or green without `[zones.green]`;
- an active task has its key, or an open pull request of a task with its key exists;
- an active task has its subject, in any workflow, on this runner. The reason names the task, its
  key and its workflow: `task 3 has its subject: linear:ENG-7 is active as cli:ENG-7 in groom`
  (see [Subjects](../intake/task-requests.md#subjects));
- another runner holds a claim of another key about its subject that has not ended, in any
  workflow. The reason names the runner: `linear:ENG-7 is active as cli:ENG-7 in groom on runner
  a`. The item comes back once that claim's hold is `ended`. The skip reads no lease, so the claim
  of a runner that never comes back keeps the item skipped. To end it, give the key to a live runner
  with `priory give KEY RUNNER --force`, then cancel the task there (see
  [runners.md](runners.md#giving-a-task-to-another-runner)). A claim of the item's own key needs no
  skip: the pick goes to the claim's runner, which joins it to its task in any workflow (see
  [runners.md](runners.md#claims));
- an open pull request covers the issue: its title or branch names the id, or its body closes it.
  The body closes it with a closing keyword, then a list of ids that holds it: `Fixes ENG-6`,
  `Fixes ENG-5, ENG-6 and ENG-7`, `Fixes ENG-5/ENG-6`, `Closes issue ENG-6`. A line that starts
  with `Linear:` or `Issue:` and such a list closes it too, after any list, heading or quote
  marker. The keywords are those of GitHub and of Linear's GitHub integration, ignoring case:
  close, closes, closed, closing, fix, fixes, fixed, fixing, resolve, resolves, resolved,
  resolving, complete, completes, completed, completing, implement, implements, implemented,
  implementing, and `linear issue`. A Linear issue link counts as its id, as plain or in a
  markdown link, so `Fixes [login](https://linear.app/team/issue/ENG-6/login)` closes ENG-6, and
  the slug after the id does not count. Any other link counts as its text. Punctuation other than
  a colon or a sentence's end only separates words. The list ends at a word that is not an id or
  `and`, at a sentence's end, and at the line's end unless a colon follows the keyword:
  `The login is fixed. ENG-6 is next.` does not close ENG-6, and `Fixes:` closes the ids on the
  lines below it. A body that only mentions the id, such as `Follow-ups: ENG-6`, `Refs ENG-6` or
  `Part of ENG-6`, does not cover it, so
  the picker still takes the issue. Before each pick, the picker runs `gh pr list --search` on the
  quoted id, and when no hit covers the issue, reads the branches of the 200 newest open pull
  requests. It re-checks each search hit against its title, body and branch, since the search also
  returns near matches. The id must stand alone, ignoring case: `ENG-6` is named by
  `fix/eng-6-login`, not by `eng-60`. A found
  pull request keeps the item out for an hour, and a failed look ends the walk and keeps the item
  out for an hour;
- a person's claim holds its key: `a person holds linear:ENG-7 until <time>` (see [A person's
  claim](#a-persons-claim));
- a task with its key failed within the pool's `cooldown`, 7 days by default;
- a person dropped a task with its key, with `priory cancel` or a hold's drop, until
  `priory pools unskip KEY`, or until the item's zone differs from the one it was picked in,
  after it enters its pool again or a label edit changes it. A drop from before Priory recorded the pick's zone holds until the unskip;
- the read of who set its green label failed within the hour.

By default, only a person makes an item green. Before it takes a green item, the picker asks Linear
who added the label last, once per item and again after a label edit changes its zone. A Linear
label edit of an item in its pool sets its zone from its labels now, through
`linear.issue.updated`, since the intake watches every Linear issue a pool holds. A green label that the factory's own login set, or whose
setter it cannot read, counts as yellow ([keep-busy.md](../reference/keep-busy.md#zones) lists each
case). With `trust = "any"` in `[zones.green]`, the picker reads no setter and takes every green
item as green.

An item whose task cannot start for a reason of its own passes the walk to the next item, in its
pool and then in the lower pools: its lane or trigger at `max_running`, its lane or batch at the
review limit, or a lane or trigger spend cap reached. A reason that holds every new task stops the
walk: the pause, the runner's filters, a factory spend cap, a usage cap, or the machine's room. So
a lower pool's item runs in an idle lane while a higher pool's items wait on a full one.
The picked task has the pool's `band`, its zone's `intervention` and `workflow` from `[zones]`, and
the labels `pool=<name>` and `zone=<zone>`, besides the trigger's. A green task is `hands-off` by
default, and its pool trigger's `lead` answers its asks. The task keeps the zone it was picked in,
even when the issue's zone changes later. Its item leaves the pool and comes back only when its
issue enters the view again. A pick of an item that its pool trigger put back after the issue left
the view settles with no run when the issue's last task in the pick's workflow ended done, or was
dropped by its workflow, under any key: its task ends `done` as it is created, with the reason
`settled: linear:ENG-7 ended done as cli:ENG-7 on 2026-12-18`. `priory pools` lists each item, why the picker passes over it, and the
next pick.

Before each step of a picked task starts, a run or a code step's action, the daemon reads its Linear
issue again with `LINEAR_API_KEY`. Only tasks the picker created are read: a person's own
`priory request --label pool=NAME` is not. The daemon ends the task as a duplicate, with no ask, when:

- the issue is in a started state that a user other than the task put it in, while the task holds
  no pull request yet, with the reason `duplicate: a person moved ENG-7 to In Progress`;
- an open GitHub pull request that no task with the issue's key opened is linked to the issue, with
  the reason `duplicate: pull request github:owner/name#12 is linked to ENG-7`.

The task tells its own changes apart this way. A pull request is its own when the `pull_requests`
rows of any task with the issue's key hold it, or when its head branch is the branch of such a task
or a branch of a stack named after it, such as `priory/7-api`. The branch covers a pull request an
agent opens in its run, which Linear links at once and GitHub's event only records later. A pull
request whose base is such a branch, or the head of a pull request that is the task's own, is the
task's own too, whatever its head is called. The daemon takes that base from the task's own records
or the pull request's GitHub events, and else reads it on GitHub, for up to 5 seconds. A base it
cannot read counts as no task's. A pull request the task only waits on, such as a person's
competing one, is not its own. Only a link
whose Linear metadata says it is open counts: Linear keeps closed and merged pull requests linked, and
a link with no status, such as a plain URL attached by hand, is unknown, and both are ignored. Once the task holds a pull request, moves stop counting: a person who reviews
it moves the issue to a state such as In Review. A move is its own when the factory's own login made
it, or when it happened during a run of a task with the issue's key, or within a minute after one
ended: an agent can move its issue as the person's own login, and does so only in a run. A move with
no user, such as Linear's GitHub integration reacting to a pull request, is ignored, since the pull
request check covers it. So a person's move made while the task's run is live counts as the task's
own, and only their linked pull request ends the task. A failed read, a read that takes more than 5
seconds, or a daemon without `LINEAR_API_KEY` lets the step start. The task's item already left its
pool at the pick, and its reason is no person's drop, so the issue can enter its pool again.

#### Several runners and one pool

In a factory of several runners, a pool with `runner` is pinned: that runner fills and picks it,
and the others record the trigger's requests as `pooled elsewhere`. A pool without `runner` is
shared: every runner fills it and picks from it with its own start checks.

A pick is the claim of its item. Every runner gives the pick of one item the same id, so when two
runners pick it at once, the log keeps the first, and the first pick in the log wins. A picked
request names its runner, and only that runner claims the task's key
([runners.md](runners.md#claims)). Every other runner takes the item out of its pool when it reads
the pick.

A runner can lose its lease between its pick and its claim of the key, such as when its machine
stops. When a runner reads its own alive message, it releases each such pick of another runner
whose lease ended before it, unless a task holds the key. It publishes
[`priory.pool.released`](../reference/events.md#priorypoolreleased), and every runner puts the item
back in its pool. A pick whose claim reached the log is never released: a waiting task moves with
its key as [runners.md](runners.md#holds-and-leases) explains.

Upgrade every runner before you remove a pool's `runner`: an older build refuses a pool without
`runner` in a factory of several runners. To move a factory from `share` to `weight`,
delete every `share` first, so each pool waits its turn. Then upgrade every runner, and add `weight`
last. While a `share` remains, the new build refuses the factory: its daemon does not start, and
`priory upgrade` refuses the release. An older build refuses `weight`.

A person steers the picker from the CLI. `priory pools skip KEY` keeps an item out, for good or
`--until` a time, and `priory pools unskip KEY` puts it back. `priory pools off NAME` stops the walk
of one pool, which keeps filling, and `priory pools on NAME` restarts it. `priory pause` stops the
picker with everything else. Each runner keeps its own state, so these verbs act on the runner
that runs them. `off` and `on` refuse a pool another runner picks and name that runner. On a shared
pool, `off` stops only this runner's walk, and the other runners still pick its items: run it on
each runner to stop the pool everywhere.

Each pass of the picker records why it requested nothing, such as the pause, a full lane's review
limit, `depth` reached, or the cooldown every item left waits out. While items wait and the picker
is idle, `priory desk` prints `keep busy: 14 items wait in 2 pools; idle: <reason>`, and one line
per pool that is off or down. That first line counts only the pools in the walk. The items of a
pool off or down fold under its own line, which ends with their count, such as
``keep busy: pool errors is off: `priory pools on errors` restarts it; 3 items wait in it``. When the
pool is on or up again, its items count on the first line again. A pool's items fold by its name,
under that pool's line only, so another pool's items stay on the first line. A pool is down while the intake fails to poll the source of a
trigger that fills it for longer than [`[intake] alarm_after`](../reference/factory.md#intake),
since its items may then be closed issues. The picker skips a down pool until a poll of that
source succeeds, and the line reads `keep busy: pool backlog is down: the intake fails to poll
linear since <time>, so its items may be closed`. `priory pools` gives each of its items that
reason. Intake health is per host and source, not per repository or view: with several hosts, one
live intake that fails past `alarm_after` stops a shared pool on every runner, and one failing
repository marks every pool of that source down. The desk's JSON carries them as `keep_busy`
([serve.md](../reference/serve.md#desk)), with who green trusts, and the web view's Desk says so
in a banner while green trusts any setter. A reload that finds a bad `keep-busy.toml` keeps the last
good factory, as every refused edit does, and posts one report from `keep-busy` with the problem.
The same problem again posts no second report, and the next good reload marks it read.

### A person's claim

A person who works on an issue in their own session, outside Priory, holds its key with
[`priory claim KEY`](../reference/cli.md#priory-claim), or with `/priory:claim` from the [Claude Code
plugin](../adapters/claude-plugin.md). The claim goes on the log as
[`priory.key.claimed`](../reference/events.md#priorykeyclaimed), so every runner reads it. It names
who holds the key and until when: 4 hours by default, at most 7 days.

While a claim holds a key:

- keep-busy passes over the key's item, before it looks for an open pull request;
- a task of the key that never ran a step waits in the queue with the reason
  `a person holds KEY until <time>`, whether a request, a trigger or a keep-busy pick made it;
- `priory tasks` lists the claim with the state `claimed`, and the desk lists it as
  `claimed by NAME: a person holds KEY until <time>`.

A claim never stops a task that ran a step, here or on another runner: the reply of
`priory claim` names each one and the `priory cancel` line that stops it, for the person to run if
they mean to. Without a claim, only the re-check of a picked task's issue, above, notices a
person's work, and only once the task was picked.

A claim lapses at its time with no message, so a forgotten claim holds a key for 7 days at most.
Claiming the key again renews it, and `priory claim --release KEY` ends it at once. Either way the
waiting task starts at the next pass of the queue. The plugin's `SessionEnd` hook releases the
claims its session made, and does nothing in a run. Each runner judges `until` on its own clock, so
a wrong clock lapses a claim early or late there. A runner also caps `until` at its own time plus 7
days when it reads the claim, so a publisher's wrong clock cannot stretch it. Reading a claim or a
release drops the rows of the claims that lapsed. Anyone who can write on the log can claim or release any key, as with
every other message there.

## Holds

`priory hold <task> --reason <text>` holds a `queued` or `ready` task, so it never starts until its
hold is released. A `running` task is held at the end of its turn (see
[Holding a running task](#holding-a-running-task)). It refuses any other state: an asleep task waits
on its own ask or wait, whose wake would race the hold. `priory release <task>` lets a held task go,
back to the state it was held from. Both go to the daemon over its socket, so a hold and a run start
never race. The daemon also holds a task itself when it passes a [spend cap](spend.md).

A hold takes conditions, which release it without a person once all are met. A condition met stays
met. The flags are in [cli.md](../reference/cli.md):

| Condition | Met when |
| --------- | -------- |
| none | a person runs `priory release` |
| `--until <time>` | the time passes: an RFC 3339 instant, or a duration from the hold |
| `--after <task>` | the other task is done, failed or dropped. `<task>` is an id or a key such as `cli:login` |
| `--after <issue>` | the Linear issue, such as `ENG-7`, is Done or Canceled |
| `--stack-on <task>`, on `priory request` | the other task waits on its open pull request (see [Stacking on another task](#stacking-on-another-task)) |
| `--after-merge <task>` | every pull request of the other task merged, or the task ended with none |
| `--merge <pr>` | the pull request merges: `owner/name#42`, or `42` in the task's repository |
| `--blockers` | the task's Linear issue has no open blocker left |
| `--deployed <ref> --environment <env>` | the commit is live in that GitHub environment, and `--then` has passed since (see [Waiting for a deploy](#waiting-for-a-deploy)) |
| `parked`, set by `priory adopt` | a comment or review trigger requests a task for the task's pull request (see [routing.md](routing.md#parked-pull-requests)) |

`--after <task>` releases a build task once it is done, which comes before its pull request is
reviewed and merged. `--after-merge <task>` waits for that merge, so a slice built on the task
starts on merged code. The other task's pull requests are those of its stack, else the one it made.
It also counts as merged once the task enters a step that runs after its merge. A task that is done,
failed or dropped with no pull request meets the condition, as `--after` does. One that fails or
is dropped with a pull request still open asks a person to release or drop the held task.

`--if-closed` says what a pull request closed without a merge does to every `--merge` and
`--after-merge`: `release`
meets the condition, `drop` drops the task with `<pr> closed without a merge`, and `ask`, the
default, puts an ask with `release` and `drop` on the desk while the task stays held. A merge after
the ask meets the condition and answers the ask. A close whose `merged` is null, as when GitHub no
longer returns the pull request, asks whatever `--if-closed` says.

`--blockers` reads the `blockers` field of Linear events (see
[linear.md](../intake/linear.md#blockers), which says when a blocker closes), and is refused for a task whose source event is not a Linear one.
The newest event about the issue that carries `blockers` decides: an empty list releases the task,
and a null one, which Linear's paging left unknown, does not. `--after <issue>` reads the newest
Linear event about the issue, and the intake polls Linear for the issue while the condition is unmet
(see [watches.md](../intake/watches.md)). With `LINEAR_API_KEY`, the daemon also reads the issue's
state off its loop when the hold is stored and then once a minute, so an issue already closed meets
the condition within a tick or two.

The daemon judges each condition when the hold is stored, then time and task conditions on each tick,
and merge, blockers and issue conditions on each message that names their pull request or issue. An
issue or blockers condition is unmet again when a later message shows the issue open again or a
blocker back. A task request with `hold` (see [task-requests.md](../intake/task-requests.md)) creates
its task held the same way, and a task given to another runner keeps its hold there (see
[runners.md](runners.md#giving-a-task-to-another-runner)). While Priory is
[paused](desk.md#pause), a released task waits for the pause to end, at `priory unpause` or at
the end that `--until` or `--for` set.

A held task has the reason `held: <reason>, <condition> and <condition>`, such as `held: needs the
schema, until github:owner/repo#7 merges, and asks if it closes unmerged`. The JSON listings carry
each condition under `conditions`, with `met` and `met_as`. A batch entry is held on one `merged`
condition per entry it starts after (see [batches.md](batches.md)).

### Waiting for a deploy

`--deployed` holds a task until a commit is live in a GitHub environment, then for a delay. It
suits a check such as "on the first full UTC day after the production deploy", whose date nobody
knows when the work ends:

```sh
priory hold 12 --reason "compare the error counts" --deployed acme/shop@18e5f79 \
  --environment production --then full_utc_day
```

`<ref>` is `owner/name@<sha>`, with 7 to 40 hexadecimal digits, or `owner/name#<number>`, a pull
request that stands for its merge commit once it merges. Without `owner/name`, it is in the task's
repository. `--then` is `30m`, `24h`, `2d` or `full_utc_day`, which waits until the next UTC day
from 00:00 to 24:00 has passed. It defaults to no delay, and takes at most 90 days. A hold's
`deployed` key, a task request's and `check_later`'s `when` take the same values (see
[triggers.md](../reference/triggers.md#hold)).

The intake reads the environment's deployments (see
[github-polling.md](../intake/github-polling.md#deployments)). The commit is live when the
environment's current deployment contains it: GitHub's compare of the commit and the deployed one
says `ahead` or `identical`. Deployments count by when they succeeded, then by id, since two jobs of
one release can finish in either order. The current one is the newest whose state is still
`success`. A deploy of a tag, a branch or a sha all count, since a deployment names the commit its
ref resolved to. A deployment that failed, errored or is still pending changes nothing. The delay
counts from the success, not from the poll that saw it. When a run of deployments up to the current
one all contain the commit, it counts from the oldest of them, so a commit already live when the
hold is set counts from its first deploy.

For work in a pull request, hold on the pull request. A squash merge drops the branch's commits, so
they never deploy, and a sha GitHub does not know never goes live. When GitHub's compare answers 404
or 422 for the commit, the reason says so.

A newer successful deployment that does not contain the commit is a rollback. Before the delay
ends, the hold waits for the commit again, and the delay starts over at its next deploy. After it
ended, the hold was met and stays met.

The task's reason follows each phase:

| Phase | Reason |
| ----- | ------ |
| A pull request not merged yet | `waits for acme/shop#42 to merge, then for its merge commit in production, then 24 h` |
| Not live | `waits for acme/shop 18e5f79 in production, then 24 h` |
| Live | `waits until 2026-12-26T00:00:00Z, deployed at 2026-12-24T10:02:41Z` |
| Rolled back | the not-live reason, then `(rolled back at <time>)` |
| Unreadable | the reason, then `(cannot read deployments of production in acme/shop: <why>)` |
| Unknown commit | the not-live reason, then `(GitHub does not know commit 18e5f79 in acme/shop: a commit lost in a squash merge never deploys, so hold on its pull request)` |

Every other runner and view-only machine shows the same reason, and lists the task as waiting on
the world (see [runners.md](runners.md#every-runners-tasks)). A task given to another runner keeps
its deploy hold there (see [runners.md](runners.md#giving-a-task-to-another-runner)).

`--give-up-days`, 14 by default and at most 90, bounds the wait for the deploy. Past it, the
daemon asks a person once: `Commit acme/shop 18e5f79 is still not live in production after 14
days, and task 12 waits on it: <reason>. It keeps waiting until you answer. Release the task, or
drop it?` The task stays held, so a deploy before the answer still releases it. A pull request
closed without a merge asks the same way.

An environment the intake cannot read shows on the reason. The intake says why, as its
[`github.deployment.unreadable`](../reference/events.md#githubdeploymentunreadable) event's
`cause` (see [github-polling.md](../intake/github-polling.md#deployments)):

| Cause | GitHub's answer | Fix the ask names |
| ----- | --------------- | ----------------- |
| `permission` | 403 | Grant the permission the event names, such as `Deployments: read`, then make a new installation token |
| `repository` | 404 on the repository | Check the repository's name, and that the token's repository access includes it |
| `token` | 401 | Make a new token, and check the variable or file `[intake] github_tokens` names |
| `environment` | an empty list, and 404 on the environment | Wait on one of the repository's real environments |

A rate limit, a 429, a 5xx or a timeout is not a cause: it fails the intake's GitHub health, the
next poll tries again, and no hold shows it. The reason stays while the intake keeps saying so, for
26 hours after it last did, and until it reads the environment again, which only its
`github.deployment.read` event says.

Once an environment has stayed unreadable for an hour, the daemon asks a person once, whether or
not the commit was ever seen live. Every open hold on that repository and environment shares that
one ask, named `deploy-unreadable-<task>-<hold>`, and a hold made later joins it. The question
names the cause and its fix, then the tasks that wait, at most 10, then how many more it acts on.
For a hold whose commit was deployed it adds `so a rollback would go unseen`. Its options are
`release` and `drop`, which apply to every hold that shares it.

The question always names the holds that the answer acts on, and the newest cause. A hold that
joins or leaves, or a cause that changes, rewrites it and raises its revision, so an answer to the
older text is refused. A hold that leaves, released by hand, met, or as its task is cancelled or
dropped, leaves the ask open for the others, and moves it to a task that still waits when the
ask was its task's. When the ask closes in another way, as when its task ends by itself, the next
pass asks again about the holds that still wait. An answer that is none of its options reaches its
task as text, and the ask stays open for every hold. For the `environment` cause it also offers `wait on <name>` for up to
5 of the repository's environments: that answer moves each hold to that environment, and the hold
waits there as a new one would. Every task stays held until the answer. When the intake reads the
environment again, the daemon withdraws the ask, and each hold goes on by itself: a hold whose
delay ended and whose commit is still live is released.

A new hold is refused with `<repo> has no environment <name>: wait on one of <names>` when the
intake said that the environment does not exist, or when its newest full list of the repository's
environments, from the last 26 hours, lacks the name. The refusal names at most 20, then how many
more, and leaves out `: wait on ...` when the intake listed none. A list cut at 100, or empty,
refuses nothing, and the case of a name does not count. Any other cause lets the
hold wait, and its reason says why. A hold whose delay ended stays held while the environment is
unreadable, since a rollback may have gone unseen.

The daemon judges every phase from the inbox again, so a restart in any phase finds the same
state. When its delay ends, it judges the hold once more on what the inbox holds then, and on each
tick after that while it stays held, writing only what changed. While the
intake is down, no event comes, so a rollback during that time goes unseen: the hold is released
when its delay ends, on the last deploy the inbox holds. The intake's stopped health shows on the
desk then. A task given to another runner waits for a person there instead, since the hold's
deploy is carried as a person's condition.

Known limits: a pull request closed, reopened and merged later is judged on its newest close only,
after `drop` or `ask` already acted. `--after <issue>` knows Linear's default state names, Done and
Canceled, so a team that renamed them needs a person to release the task.

### Holding a running task

`priory hold` on a running task marks it and changes nothing until its turn ends. The task's reason
reads `holds after this turn: <reason>, <condition>`. The mark is stored, so it survives a daemon
restart, and a second hold replaces it. `priory release` withdraws it, with the reply `task 12 is no
longer to be held`. At the turn's end, the run settles as an
[urgent wake](room.md#what-happens-at-the-turn-end) does, but ends as `held`:

- A turn that ended with no tool, or whose process would carry on, parks the task held. A result
  moves the task to its next step first.
- A turn that ended with an ask or a wait puts the task to sleep, and it is held once it is ready.
  A say, an answer or an event that wakes an asleep task still wakes it, so it is held then, and
  its run after the release reads them. A release while it still sleeps leaves it asleep.
- A result that ends the task closes the hold.

A running task with no live run, such as one whose code step runs a command, has no turn to end. The
task is held before its next run, or the hold closes when it ends. Its reason reads `holds once it is
ready: <reason>, <condition>`, as a marked task's does while it sleeps.

The daemon judges the hold's conditions from when the task is held, and releases it at once when all
are met. The task keeps its worktree, branch, uncommitted files and session. Once released, its next
run resumes the session, with a prompt that names the hold ahead of any other queued prompt.

`--now` does not wait for the turn's end, for an emergency such as a full disk. It ends the run at
once and kills its tmux pane; a process that left the pane's session goes on, with its
[memory grants](room.md#memory-gate). A file the agent was writing may be incomplete, so the next run's
prompt tells the agent to check, unless the turn already sent an ask, a wait or a result that ends
the process. A result, ask or wait the turn sent still counts. When the task is not held at once,
the reply ends with `the hold still applies` or `the hold no longer applies`. While a gate grades the
result, the run goes on and the task is held after the verdict. A prompt typed but not confirmed
stays `uncertain`, and a run that never took a prompt gives it back to the queue. `--now` refuses a
task with no live run, and changes nothing on a queued or ready one.

A run at an `irreversible` step, in a shared session, in a cloud session, in a debate turn, or with
a keyboard a person holds is not stopped: `--now` refuses it, and a hold keeps its mark until the
next turn end at which none of those is true. A run whose gate grades, one with an unconfirmed
prompt and one that took no prompt yet also keep the mark. A tmux client attached to the run does
not keep it from being held.

A marked run that sits idle between turns, with no prompt queued, typed or uncertain and no recipe
running, is held in the next pass, since no later turn end may come: a turn a person typed into the
pane ends with no nudge. At an `irreversible` step it keeps its run until its result moves the
task on. A subagent, a background shell or a tool's task can still run after the turn ended, with
no sign of it in the agent's processes, and a push stopped there would lose its pull request. The
task's reason then says so, as `holds after this turn: ...; task 4 is at irreversible step ship and
Priory cannot tell whether its agent's work still runs, so the hold waits for its result`, or names
the memory grant its task's command still holds. A keyboard a person holds, a shared, cloud or
debate session, and a gate that grades also keep the run.

A hold until a time that passes while the task is marked is met then: the turn's end or the next
pass stops nothing, and the mark leaves the task's reason.

When a task's Linear issue leaves the watched view or project before the task's first run, the daemon
holds the task and asks whether to drop it, since the view may have said "not this one": `ENG-7 left
the view My loop backlog. Drop the task?`, with `drop` and `keep`. `drop` drops the task with
`dropped by a person after its issue left the view`, and `keep` releases the hold. When the issue
enters the same view again before anyone answers, the daemon answers `keep` itself. Leaving a second
project or filter asks again; leaving a second view does not. A task that already ran gets no ask:
its agent hears `linear.issue.left` as an event of its own key (see
[tools.md](tools.md#subscriptions)). A batch entry gets the same ask.

A [later check](../reference/tools.md#check_latertitle-text-when) is a task held until a time, or
until a deploy and a delay. When
its parent task is dropped, by a person or by its workflow, a check still held is dropped too, on
the tick after the drop, on whichever runner holds it. A revive of the parent brings none back.

Events for a held task are kept for its first run, as for a queued one, and a schedule's tick for it
is coalesced. `priory cancel` drops a held task and ends its hold.

### Stacking on another task

`priory request --stack-on <task>` builds the new task on another task's open pull request, as a
batch's `waiting` edge does (see [batches.md](batches.md#the-waiting-condition-and-stacked-entries)).
`<task>` is an id, or a key such as `cli:login`, so a chain of requests can name each task before it
has an id:

```sh
priory request --workflow implement --key login "Add the login form"
priory request --workflow implement --key login-api --stack-on cli:login "Call the login API"
priory request --workflow implement --key login-docs --stack-on cli:login-api "Document the login"
```

A key names the newest task of that key on this runner, an active one first. The daemon reads it
when it creates the new task, so request the tasks in the order they stack. Without `--hold`, the
hold's reason is `stacks on <task>`.

The new task is held until the other task owns an open pull request and its run ended: it is `done`,
or it sleeps on the gates that `done` or a step with `after = "merged"` stores. It does not wait for
the merge. Then:

The other task's branch here is the branch of its own pull request: the one from its `priory/...`
branch, else the newest it adopted from a branch of another name. That pull request is picked
first, and only an open one gives a branch to start from. A branch with no local copy in Priory's
clone starts from origin's.

- Its worktree starts from the other task's branch, and its pull request goes into that branch.
  Its first prompt starts with `You start from task <n>'s branch <branch>, whose pull request <pr>
  is open. Your pull request goes into <branch>, so it shows only your own commits.`
- The [overlap check](#overlapping-files) never holds it on a task below it in the stack.
- When the other task pushes its branch again, the stacked task hears `task <n> pushed <branch> to
  <sha>; rebase onto it`.
- When the other task's pull request merges, the stacked task hears the line a task's own stack
  gets, such as `#7 merged; rebase #8 onto main`. The daemon retargets the stacked pull request
  to the base branch through that path. It never force-pushes the branch itself.

The other edge cases:

| The other task | What happens |
| -------------- | ------------ |
| merged before the new task is created | No hold: the new task starts from the default branch |
| merges while the new task waits | The condition is met, and the new task starts from the default branch |
| is dropped or fails, or its pull request closes without a merge | An ask: `Task <n> (<key>) dropped, and task <m> waits on it. Release the task, or drop it?`. A release starts it from the default branch |
| moved its branch after the condition was met, before the start | An ask, as for a batch entry: release starts from the branch as it is now |
| is the new task, or stacks on it | Refused: a stack cannot loop |
| works in another repository | Refused |
| is on another runner, or no task has the key | Refused: a key names a task of this runner |
| has already run | Refused, for `priory hold`: only a task that has not started can stack |

A refused `--stack-on` holds the new task for a person, with the reason that says why, as any
request hold whose condition fails. `--after` alone keeps the overlap hold: it orders the starts,
but the later task still starts from the default branch.

### Overlapping files

When two active tasks change the same files, they conflict at merge. So the daemon holds the later
task, the one with the higher id, until the earlier one merges.

At the end of each run, the daemon records the files the task's branch changes against the default
branch (`git diff origin/HEAD...<branch>`). On each tick, it looks at each `queued` or `ready` task.
If an earlier task of the same repository that is not failed or dropped changed any of the same
files, the task gets an ordinary hold with the reason `overlaps task N on <files>`. The hold waits for
the earlier task's open pull request to merge, or, when it has none, for that task to end. An
earlier task that is done with no open pull request places no hold. A pull
request closed without a merge releases it. After `priory release`, the daemon does not hold the task
for that earlier task again.

A task whose pull requests all merged is never held, and never holds another task: its changes are
already on the default branch. Such a task can be queued again, as when a merge fires its `checks`
wait (see [waits.md](waits.md#waits)). A task that changed no file holds no task either, even
while it is `held`. On each tick, from the first after a start, the daemon releases an open overlap
hold when the earlier task or the held task now has every pull request merged, or when the earlier
task changed no file. It does so even with the check turned off. It releases only holds the check
placed, never a hold a person or an agent placed, whatever its reason says.

The check keeps new work from starting beside open work. A task that already has work on an open
pull request of its repository, such as a review or CI fix, is never held. It has such work when the
pull request is recorded for it, when its key names it, with or without the `cli:` prefix, or when
its branch and the pull request's branch are in one line: either holds every commit of the other.
An agent that opens its pull request inside its run can end the run before the daemon records that
pull request, so the check may hold the task first. On each tick, the daemon releases an overlap
hold it placed once the held task has such work, with `met_as` such as `task 2 has its own open
pull request github:owner/repo#8`. A stacked batch entry never waits on a task it is stacked on
(see [batches.md](batches.md)).

A pull request that the key names may belong to a task of another runner, so this runner records
no row for it. Its newest event then gives its state. An `opened` event reads it open, and a
`closed` event reads it closed or merged. Any other event that carries `open` reads that value. A
merge stands whatever comes after it. Priory publishes no event for a reopen: the next event that
reads the pull request open, such as a new comment, shows it. When no event names the pull request,
a row recorded for it decides, as for a pull request of this runner. A hold released this way has
`met_as` such as `task 2 works on open pull request github:owner/repo#8`. Once the pull request
closes, the check can hold the task again.

A file that matches a glob of [`[queue] overlap_ignore`](../reference/factory.md#queue) never
counts. List the generated files a rebase regenerates, such as `pnpm-lock.yaml` or
`**/Cargo.lock`: two tasks that change only such a file place no hold, and a hold on other files
names only those. A glob starts at the repository root, so `pnpm-lock.yaml` matches only the root
file. Do not list a file that people edit by hand: its conflicts would go unseen.

[`[queue] overlap = false`](../reference/factory.md#queue) turns the check off. A workflow's own
[`overlap = false`](../reference/workflows.md#top-level-keys) keeps its tasks from being held, though
they can still hold later tasks. Use it for a task that regenerates shared files on every run, such
as a dependency upgrade that rewrites the lockfile.

Known limits:

- Only a task between runs is held. A task that overlaps while running is held at its next queued
  step, if it has one.
- The branches are compared as the clone last pushed or fetched them. When an amend or a rebase made
  them diverge, the task is held.
- The daemon keeps a match until the task's next run, the pull request's close or its own restart,
  even when the pull request's branch is rewritten.
- When git cannot compare the branches, the daemon places no hold and asks again on the next tick.
- The files come from the end of a run. Later commits in a running task show at its next run's end.
