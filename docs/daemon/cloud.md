# Cloud runs

An agent with `harness = "claude-cloud"` runs its steps in a Claude cloud session, on Anthropic's
machines. Its builds and tests take no CPU, memory or disk on the runner, which only starts the
session and waits for its branch. This page explains how such a run starts, how it ends a step, and
what it gives up. To set one up, follow [How to run a step in the cloud](../running-a-step-in-the-cloud.md).
[ADR 0005](../adr/0005-a-cloud-run-reports-by-pushing-a-branch-the-daemon-polls.md) says why it
reports through a branch, and [ADR 0006](../adr/0006-a-cloud-run-reports-through-the-gateway-and-its-branch-push-carries-its-code.md)
why, with `[cloud] gateway = true`, it also reaches `ask`, `wait` and `result` through the
diocese's gateway.

## What the CLI allows

Claude Code creates a cloud session with `claude --cloud PROMPT`, from the folder of a GitHub
clone. When the Claude GitHub App is installed on the repository, the session clones it from GitHub
at the folder's branch. When it is not, even after `/web-setup`, the command uploads the folder's
repository: its history across all branches, and the uncommitted changes to its tracked files. No
command says beforehand which of the two it will do.

The command needs a terminal: with its output piped, or with `--print`, it refuses to start. In a
terminal it prints the session's id in a `View: https://claude.ai/code/session_<id>` line, then
exits. No command reads a session's state or its transcript, and none stops it. Inside the session,
`gh pr create` fails, because the session's GitHub proxy blocks GitHub's GraphQL API. The session
can push a branch.

## How a cloud run starts

When a task reaches a step whose agent runs in the cloud, the daemon:

1. creates the task's worktree as for any run, on the task's own branch, `priory/<task>`;
2. checks that the repository opted in with `cloud = true`, and that the worktree is on that branch
   with no staged, unstaged or untracked file, since the session would not see it. Otherwise the
   task blocks and says which. When git runs past 30 seconds here, the task waits a minute, twice
   as long after each further timeout, and blocks after the fifth in a row.
   A daemon restart starts the count again;
3. records the run, with a harness session id of its own and the commit the branch is at;
4. records Claude's trust of the folder below, when the factory sets `trust_worktrees`, since
   `claude --cloud` shows Claude's trust dialog in a folder it does not trust;
5. writes the prompt: the agent's prompt, the step's prompt, the task's event, everything queued
   for the task, and the rules below in place of the line that names the `result` tool. It leaves out the lines
   about a duplicate that tell an agent to use the `message`, `hand_over` or `ask` tool, and holds them with the message
   they answer for the next ask and the next local run.

Some tasks start no cloud run:

- A trigger with `staged = true`, whose task blocks, since a start pushes.
- A replay, which ends with `agent error`.
- A task stacked on another, while its branch holds commits of its parent that are not on `origin`,
  since the push would carry them. Priory checks the parent's branch and the commits the task
  started from, so a commit the parent amended away counts too. The state of the parent's pull
  request does not matter. Push those commits, or rebase the task's branch onto a branch that is on
  `origin`, then resume the task. Priory sets `remote.origin.prune = false` in the clone of a
  repository with `cloud = true`, over any value there, so a merged parent's branch still counts as
  pushed once GitHub deletes it. All tasks of that repository share the clone. Every other clone keeps a person's setting.
  The setting stays after the repository drops `cloud = true`, since Priory saves no earlier value.
  To undo it, run `git -C <Priory home>/repos/<owner>/<name> config --local --unset remote.origin.prune`,
  or set the value the clone had.
- A task whose commits past the default branch hold a private term of the factory, in a repository
  [`[private]`](../reference/factory.md#private) lists. It blocks before the push, and the reason
  names the rule and the place, never the term. It does not count as a session.
- A task that started `[cloud] sessions` cloud sessions, 10 when unset. It blocks until a person
  raises the limit.

A task whose last start made no session waits a minute before the next, and each further failure in
a row doubles the wait, to 30 minutes at most.

The rest runs off the daemon's tick, so a slow command delays no other run. One session starts at a
time. The daemon:

1. reads that the run is still live, after any check for private terms, so a cancel stops the push;
2. pushes the task's branch to `origin`, without force, and checks that `origin` has that commit;
3. makes a clone of that branch alone in `cloud/<owner>/<name>` under Priory's home;
4. reads again that the run is live, and runs `claude --cloud DESCRIPTION` in that clone, in a tmux session named `priory-cloud-<task>`, and
   waits up to `command_timeout` for it to exit. The description holds no task text: it says the task comes next;
5. removes the clone, and sends the prompt to the `session_<id>` the command printed, on the stdin
   of `claude -p --cloud SESSION`. A command's arguments are readable by every user of the machine,
   and its stdin is not. It reads that the run is live first, so a run cancelled meanwhile gets no
   prompt. When that read or the send fails, the task blocks as uncertain and names the session.
   The send does not wait for the session: a message sent while a turn runs joins that turn,
   checked on Claude Code 2.1.332;
6. stores that session as the run's cloud session, which `priory runs` shows in its `session` column.

When the state file cannot be read for those two checks, the daemon reads it again each second. One
start waits `command_timeout` at most for both together, past which a read under way still ends, and
only then fails.

The rules tell the session to push its work to the branch `claude/priory-<task>-<token>`, where
the token is the first 8 characters of the run's harness session id. They tell it to commit its last
commit with `git commit --trailer 'Priory-Result: pushed'`, to add commits on top of a pushed one
rather than amend or force-push it, to open no pull request, and to write any open question in the
last commit message under `Questions:`, since nobody answers during the session.

A session can push more than one `claude/priory-<task>-*` branch, such as a copy with a suffix, and
a copy can hold work the daemon did not take. [Branch cleanup](#branch-cleanup) says which ones
Priory deletes.

A cloud run never carries into the next step. The next cloud step is a new run with a new session,
the whole prompt and a branch of its own, and so is the same step again before the task has an
open pull request. The same step again while its pull request is open, as feedback brings it,
reuses the session: see [A feedback round](#a-feedback-round).

A start that made no session ends the step `failed`: a refused push, a failed clone, the trust
dialog, or an error exit with a text Priory knows to mean that no session exists, such as `Not
logged in`. Its summary starts with `the cloud session did not start:`. After any
`failed` ending, the feedback the run's prompt held waits for the task's next step.

A start that may have made one blocks the task with `cloud run <id> may have started a cloud
session`, so no retry starts a second: a timeout, a killed command, any other error exit, output
with no session id, or a session that started from another commit because the branch `is not on GitHub`. A daemon that stops
during a start blocks the task the same way. A person looks at claude.ai/code, then resumes the
task, which starts a new session.

## How a cloud run ends its step

At most once a minute, or every 15 seconds to confirm a push it saw and once the deadline passed,
off the tick, the daemon asks `origin` for each live cloud run's branch with
`git ls-remote`, which has 15 seconds, and fetches the commit it names, which has `command_timeout`.
Neither prompts. The daemon takes the commit only when all of these hold:

- a second look, 15 seconds later or more, finds the same commit, so a first part of the work or a
  push about to be replaced is not taken;
- it descends from the commit the session started at;
- the worktree is on the task's branch, at that same commit, with nothing uncommitted.

The trailer `Priory-Result: pushed` in the commit's message is the session's end signal. A commit
without it is work in progress: the daemon moves the worktree's branch forward to it and records it
as the run's head, which `priory runs` shows as `cloud_head`, and the step goes on. The next push
must descend from that commit. The trailer suits a session that cannot reach Priory: a quiet branch
would end a session that runs a long test suite, and the gateway's `result` needs
`[cloud] gateway = true`. Git reads the trailer only from the message's last paragraph, so the
prompt names `--trailer`, which writes it there.

A cloud run that was live when the daemon upgraded to this signal got no trailer rule in its
prompt. The upgrade records each such run, and it ends on its first push, as before.

Once a commit has the trailer, off the tick and after it read once more that the run has not ended, it moves the branch forward with `git merge --ff-only --no-overwrite-ignore`, so a local file
that git ignores is never replaced by one the push tracks, and stores the run's result as the run
would with the `result` tool: outcome `pushed`, the commit's subject as the summary, its body,
trailer included, as the evidence, and its SHA as the commit. It ends the turn as a `Stop` hook does, so the task moves by
the step's `next`, as after a local run.

A branch still at the start commit counts as no push yet. A commit that does not descend from the
start ends the step `failed`, and nothing moves. A failed fetch, a worktree that a person changed or
switched, or an ignored local file in the way waits: the daemon logs why and looks again
until the deadline.

The usual next step is a human step that approves `open-pr`. `open-pr` pushes the task's branch,
now at the session's commit, and opens the pull request from it. From then on the task is a task
with a pull request like any other: its checks, review feedback and merge step apply.

A run whose push has not been taken when the step's `timeout` passes, 2 hours when unset, ends
`failed`, with the summary `cloud session <id> pushed no branch <branch> within <n>s. A cloud run
cannot ask, so open the session to see why: https://claude.ai/code/<id>`, or with why it could not
take the push. A run whose last push had no trailer names that commit instead: `cloud session <id>
pushed <sha> ("<subject>") to <branch>, and no commit with `Priory-Result: pushed` within <n>s.`
Its work stays on the task's branch. The step's `next.failed` routes the task. The deadline counts from the run's start,
and the daemon looks once more after it, so a runner that slept while the session worked finds the
branch. Only a look that finds no push ends the run at once. After an error, or a push the worktree
cannot take, the daemon looks again every 15 seconds for as long as the `timeout`, counted from that
first late look, and then the run ends `failed` with the error.

A step with no `pushed` or `failed` outcome cannot store that result, so the task blocks with the
summary and the refusal. `priory check` refuses such a step first.

The daemon's self-upgrade waits for a cloud session that starts, even once its run was cancelled, and for any live run when the
release migrates. It does not wait for a cloud run whose session started, except while the daemon looks for its push.

A daemon restart keeps a live cloud run: it has no tmux pane to lose, so it is never `lost`, and the
next poll looks for its branch. A run stays what it started as when a person changes its agent's
`harness`.

`priory hold --now` refuses a live cloud run, since Priory cannot stop its session. A plain hold takes
effect once the run ends.

`priory cancel`, a review request's removal and a move to another runner drop the task, and its
reason names the session's page, which `priory cancel` prints too. During a start it says that a session
may still start. Once the start ends, the dropped task's reason says instead which session started,
that one may have, or that none did. When none did, the daemon looks on `origin` for the task's
branch, off the tick. The reason names the branch when it is there, so a person can delete it, and
says so when that look failed or the run ended after it. A daemon that stops during the start leaves the reason as it was.
A cancel that the last check before `claude --cloud` sees starts none. The session itself goes on until a
person archives it, and the branches it pushed stay on `origin`.

## A feedback round

Once `open-pr` opened the pull request, a review comment, a review that requests changes or a red
check sends the task back to its cloud step, through the checks gate, as for a local run (see
[waits.md](waits.md#feedback-on-a-pull-request)). When the pull request is open and the task's
last run was a cloud run of that step and agent that ended with a result other than `failed`, the
new run reuses its session. The
daemon:

1. records a new run, with a harness session id, so a branch `claude/priory-<task>-<token>`, of its
   own, and the commit the task's branch is at as its start;
2. makes it a grant, with `[cloud] gateway = true`, bound to the session's id once the message is
   sent, as for a new session; the gateway hands it the session's earlier grant;
3. pushes the task's branch to `origin`, as a start does;
4. sends the session one message on the stdin of `claude -p --cloud SESSION`: the step's prompt,
   everything queued for the task, which is the feedback, a line that names the commit to build on,
   and the push rules with the new branch. It leaves out the agent's prompt and the task's event,
   which the session read already. No new session starts, and the run does not count toward
   `[cloud] sessions`.

The run then ends as any cloud run does, and its push becomes the task's commit. The pull request
does not change yet. The step's `next` routes the task, so a human step asks again, since an
approval holds for one head commit. The pull request shows the new commit only once `open-pr` runs
again: after that approval, and after the commit passes the `[private]` screen. To update the pull
request without a person, route the cloud step's `pushed` straight to an `open-pr` step that has
`autonomous = "<reason>"`.

A send that fails or runs past `command_timeout` blocks the task as uncertain and names the session,
as a start that may have made a session does. Its messages go back to the queue, so the next run
reads them. That run starts a new session, since the last run has no result.

## A silent session

A session is silent when, for half the step's `timeout`, the daemon saw no push to its branch, it
made no call through the gateway, and no message went to it. The daemon then sends it one nudge,
which asks it to push its work and says when the step ends. It sends none while the run waits on an
ask or a `wait`, or after its `result`. It stores the nudge before it sends it, so a run gets one at
most, even across a restart. The deadline, the last look and the grace after it stay as above.

## Branch cleanup

After each cloud run of a task ends, while no other cloud run of the task is live and its pull
request is open, the daemon looks at the task's `claude/priory-<task>-*` branches on `origin`, off
the tick. When the run pushed, it waits until an `open-pr` after the run's result published the
push, so a feedback push that waits on its approval keeps its branch until then. It deletes each branch whose tip `priory/<task>` on `origin` holds, with
`git push --force-with-lease=refs/heads/<branch>:<tip> origin :refs/heads/<branch>`, so a push made
meanwhile keeps the branch. It keeps every other branch. `priory task <id>` lists each one it kept
and why, as does the `cloud_branches` field of `priory task <id> --json`.

It looks once per cloud run, and not at all once the pull request merged or closed, since GitHub may
have deleted `priory/<task>`. A look that fails, such as an `ls-remote` that times out, counts for
nothing: the daemon looks again after 1 minute, then waits twice as long after each further failure,
up to 1 hour. A restart looks again at once. Delete what it kept by hand once you have looked at it. With several
runners, two tasks can have the same id, so the same branch prefix. A sweep still deletes only a
branch whose tip its own task's branch holds.

## Through the gateway

With `[cloud] gateway = true` in `factory.toml`, a cloud run also reaches `ask`, `wait` and
`result`, through the [diocese's gateway](../design/diocese.md#an-mcp-call-from-a-cloud-session).
With it false, the default, everything else on this page holds as written.

- **The server.** A cloud session loads the MCP servers of the repository's `.mcp.json` and nothing
  from the runner: `claude --cloud` passes on no `--mcp-config`, setting or variable
  ([checked on 2026-12-01](../design/diocese.md#what-a-cli-started-cloud-session-loads)). So the
  repository declares a server named `priory` at `[cloud] gateway_url`, which sends the cloud key
  and the session's id, as [How to run a step in the cloud](../running-a-step-in-the-cloud.md#4-reach-the-gateway)
  shows. The cloud environment holds the key in `PRIORY_CLOUD_KEY`, and Claude Code sets
  `CLAUDE_CODE_REMOTE_SESSION_ID` to the session's id, `cse_<id>`.
- **The grant.** Once the session started, the daemon makes a run grant bound to it: the session
  the CLI printed, `session_<id>`, which the session itself knows as `cse_<id>`. It lasts twice the
  step's `timeout` and a minute, as long as the run may live with its grace. The daemon publishes
  `priory.run.granted` with the session, the task's key, the run and the runner. The grant holds no
  token, and the key is in no prompt, argument, log line or trace.
- **Signing in.** The gateway holds the key in its own `PRIORY_CLOUD_KEY`, and compares the
  SHA-256 of the key a request sends with it, in lower case on both sides. With the right key, a session may connect and list
  the tools before its grant reaches the gateway. A tool call needs a live grant for its session:
  a wrong key, an unknown session or a revoked or expired grant gets `401`. A session whose server
  never loads still ends its step by its push.
- **The rules.** The prompt still tells the session to push its branch, then to call `result`, and
  to call `ask` or `wait` and end its turn when it needs a person or an event.
- **A call.** The gateway publishes `priory.run.called`. The runner that made the grant reads it on
  its next tick, applies it as a call on its socket from the run's session, and publishes
  `priory.run.replied` with the tool's text. The gateway answers with it, or that the runner is
  away after 40 seconds. The same arguments sent again before a reply reached the session make the
  same call, so a retry applies once.
- **A wake.** Once an ask is answered, a wait fires or anything else is queued for the task after
  `ask` or `wait`, the daemon sends it on the stdin of `claude -p --cloud SESSION`, which
  starts the session's next turn. Its outbox rows stay `attempted` until the command exits. They
  become `confirmed` when it succeeded, and `uncertain` when it failed or ran past
  `command_timeout`, so the desk shows them. A daemon that stops meanwhile marks them `uncertain`
  at its next start.
- **The end.** `result` is an end signal too, as the trailer is. It stores nothing yet: the
  daemon keeps it, looks for the push within 15 seconds, and ends the step with that outcome,
  summary and evidence. Only a look that began after the result can end the step this way: a push
  that an earlier look takes is work in progress, and the next look takes the session's later
  push. It takes the pushed commit as above, with or without the trailer, or, when
  a look that began after the result finds no new commit, ends the step with the last commit it
  took as work in progress, or without one. A step's `next` may
  name any outcome, and a `result` naming one the step lacks is refused at once.
- **The key in a push.** Every session reads the key, so a push may hold it. A runner whose
  `PRIORY_CLOUD_KEY` holds the key hashes every run of 32 hex digits in the pushed commits'
  messages, authors, committers and changes before it takes a push, and fails the step when one is
  the key. It reads each change in full: a merge's against each parent, binary files and files
  marked `-diff` as text, and no diff driver or textconv of the repository. The summary never holds
  the key. It misses the key written in another form, such as base64 or split across lines; on
  another branch or tag the session pushed; in a commit a later push replaced; and in a file Git
  LFS stores outside the repository. A runner with the key screens each push, with or without
  `[cloud] gateway`. A runner without the key screens nothing. A daemon whose
  `PRIORY_CLOUD_KEY` is not 32 hex digits does not start. Make a new key once one leaks: the
  session's id alone signs no call in, but anyone with the key and a live session's id can call
  for that run.
- **The end of a grant.** The daemon publishes `priory.run.revoked` within a second of its run
  ending: by a result, a failure, a cancel, a move or a give. The gateway also refuses a call once
  the task's claim names another runner, so a task given away gets a new run with a new grant, and
  the old session's calls are refused.

### The gateway process

`priory gateway` runs on the diocese's machine. These are its limits and its records. See also
[the diocese](../design/diocese.md#sign-in-and-tokens).

- **Its address.** It listens on `127.0.0.1:7429`, or the loopback address `--listen` names, and
  refuses any other. A TLS proxy or `tailscale funnel` fronts it.
- **Signing in.** A cloud session sends the cloud key as `Authorization: Bearer` and its id as
  `X-Priory-Session: cse_<id>`. The gateway reads the key from `PRIORY_CLOUD_KEY`, 32 hex digits,
  and refuses to start with another value. A wrong key, or a tool call of a session with no live
  grant, gets `401`. Any other request carries a grant's token as `Authorization: Bearer`, and a
  missing, unknown, expired or revoked one gets `401`.
- **Rates and sizes.** A grant may make 60 calls a minute, and all requests together 10 refused
  ones, past which they get `429`. A method other than `POST` gets `405`, and a body over 64 KiB
  gets `413` before it is read. A grant may hand over 6 new calls a minute; making a call again for
  its reply does not count. At most 2 calls of one grant, and 128 in all, wait for a reply at once;
  past that, a call is refused at once.
- **A call.** It serves `whoami` to any grant, and `ask`, `wait` and `result` to a grant a runner
  made for a cloud run. It hands each of those to that runner as `priory.run.called`, refuses it
  once the task's claim names another runner, and answers with the runner's `priory.run.replied`,
  or that the runner is away after 40 seconds. Before it hands a call over, it refuses arguments
  that are not an object, that hold a key the tool's schema does not list or lack a required one,
  or that are over 8 KiB as JSON. The runner checks the keys again.
- **Its reads.** It reads grants, claims and replies from the log as the consumer `priory.gateway`
  into `$PRIORY_HOME/diocese-gateway.db`, each second, and answers `503` to every request while its
  last full read is over 10 seconds old. It skips a grant message it cannot record, such as one
  whose hash another grant has, but stops at a revocation it cannot record, so it answers `503`
  until it does. It deletes the calls and replies of each revoked or expired grant. A handler
  thread that cannot open the state file or the log answers `503` with a fixed message, writes why
  to stderr, and opens them again on its next request.
- **Its audit.** It appends one JSON line per call, refusal and skipped message to
  `$PRIORY_HOME/diocese-gateway.audit.jsonl`, without the token or the arguments, with at most 64
  bytes of a tool or method name, and one line in all for the refusals past the limit in a minute.

## While the daemon is behind its log

The daemon [holds work until it read the log to its end](README.md) after a start, after a lost log
answers again and, with a runner file, whenever it is behind. The rest of the log may withdraw the
task or give it to another runner. Meanwhile:

- **Start:** no cloud run starts. A start already under way waits before its push and before
  `claude --cloud`, with the `command_timeout` it has for a state file that cannot be read. Past that
  it ends `failed`, and a branch it pushed stays on `origin`.
- **Poll:** no new look begins. One under way may fetch, which moves nothing. A deadline that passes
  ends no run: the daemon looks once more after the catch-up, and its grace counts from that look.
- **Push:** none is taken. A look that would take one ends without it, and the next look tries again.

The end of a start is stored only after the catch-up, so a daemon that stops in between blocks the
task as one that may have started a session. A run that the backlog ends is dropped as by a cancel,
and its reason names the session.

Three windows stay. A start or look that checked just before the daemon found its backlog goes on,
as one does that checked just before a cancel. So does one while the log is lost. A later backlog without a runner file
holds no cloud run, as it holds no local one.

## Asks and feedback

The factory's pre-review and a step's gate send a result back to its session, which a cloud session
cannot act on, so neither reads a cloud push. The ask it leads to names the ones that did not run.

Without the gateway, a cloud run cannot ask a person. The session has no way to reach the `ask`
tool, and nobody answers inside it. A session that needs a decision writes it in its last commit message, which
becomes the result's evidence, for the human step after it. A session that waits for an answer
instead pushes nothing, and the deadline ends the step `failed` with the session's link.

Feedback that comes before the start is in the prompt. The session sorts none of it into the classes
a local run's result gives. A person's own items are still recorded as `persons-call`. The rest
has no class, so the human step after it is where a person reads what it did. Feedback that comes
during the run does not hold up its push: the next model step's prompt has it, and an ask that opens next shows it.
News that may end the work, such as an issue marked a duplicate, does the same: no session reads it,
so it never refuses the push, and the ask shows it with the task to agree with. The task's later
cloud prompts leave it out too: it stays for the next ask, which shows it once, and for the next
local run.

## What still applies, and what a cloud run gives up

| Guarantee | Cloud run |
| --------- | --------- |
| Room and the memory gate | A cloud run reserves no memory or disk, waits for no room, and waits behind no task that does |
| A bound on concurrent runs | `[cloud] max`, 4 when unset, on each runner |
| A bound on sessions per task | `[cloud] sessions`, 10 when unset |
| Worktree, sweep and recipes | Apply: the run has a worktree, and the sweep removes it as any other |
| Lane caps, time windows and runner filters | Apply: a live cloud run counts toward its lane's cap |
| Overlap holds | See a cloud run's files only once its push is taken |
| direnv | None: the session reads no `.envrc` of the runner |
| Private terms | The commits a start pushes are screened. What the session pushes is screened at `open-pr` only |
| Approvals, `open-pr`, checks and merge | Apply: they act on the task's branch after the push |
| Hooks, health checks and nudges | No hooks or health checks: the deadline replaces them. One nudge to a [silent session](#a-silent-session) |
| Tool guard and `permissions` | None: the cloud environment's own policy applies |
| Staged triggers | A cloud step's task blocks before its push |
| Step effects | `none` and `read` are refused by `priory check`: a start pushes the task's branch |
| Sandbox | Refused by `priory check`, and at the start: Priory cannot jail a session |
| `ask`, `wait`, `remember`, `progress` and MCP servers | `ask`, `wait` and `result` through the gateway with `[cloud] gateway = true`, as [Through the gateway](#through-the-gateway) says. Otherwise none: the session loads neither the agent's MCP servers nor the account's claude.ai connectors (tested on 2026-11-26) |
| Proofs, gates, `plan_requires`, `budget`, `model` and `effort` | Refused by `priory check` |
| Trust grants | Apply with `trust_worktrees`, for the folder `claude --cloud` runs in |
| Tokens and cost | Unknown: see Cost |

The session's GitHub access is the person's, through the Claude GitHub App or `/web-setup`. It can
push any branch the proxy lets it, so the repository's default branch needs a protection rule. The
branch name is all that ties a push to its run: anyone who can push to the repository can push it.

## Secrets

Priory passes the session its prompt and no environment variable. With `[cloud] gateway = true`,
the cloud environment holds the cloud key, which every session of that environment and everyone who
uses the environment can read, as [Through the gateway](#through-the-gateway) says. It pushes the task's
branch to GitHub before the session starts, so the branch's commits are there before a person
approves `open-pr`. A workflow of the repository with `on: push` runs on that push, with the
repository's secrets, before that approval too. A repository therefore opts in with `cloud = true`,
and `priory check` warns when a local step that may commit leads to a cloud step with no human step
between.

Without the Claude GitHub App on the repository, Claude Code uploads the repository it runs in. A
Priory worktree shares its clone with every other task, so the command never runs there. It runs in
a clone that holds one branch, with no uncommitted change and no other task's commit, and that
branch is already on GitHub. An upload can hold nothing more. The daemon logs the upload the CLI
reports, and the summary of a missed deadline names it, since such a session often cannot push.

The cloud environment's setup script installs tools and writes instructions, and holds no secret,
since anyone who uses the environment can read it.

## Instructions and skills

A cloud session reads the repository's own `CLAUDE.md` and `.claude/` folder, and the session
user's `~/.claude`. It does not get the plugin folder a local run gets. `priory cloud setup-script`
prints a bash script that writes the factory's instructions and skills, the kit's first, under
`~/.claude`, then runs each repository's `cloud_setup` script. A person pastes it into a cloud
environment's setup script once, and again after the kit changes. The cloud environment caches
what its setup script made, so it runs again only when the script changes, or after about seven
days.

## Cost

Priory cannot read a cloud session's tokens: the transcript stays in the cloud. The step's
`factory.step.ended` record has no `tokens`, so `priory costs` counts it under `tokens unknown for
N records` and never prices it at `$0`. The session's use counts against the person's Claude plan,
which claude.ai shows. `priory runs` shows each cloud run's session id, whose page is
`https://claude.ai/code/<id>`. Spend caps cannot count it, so
`[cloud] max` bounds the sessions at once and `[cloud] sessions` those of one task.
