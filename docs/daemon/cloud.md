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

`claude --cloud PROMPT` creates a cloud session from the folder of a GitHub clone. With the Claude
GitHub App on the repository, the session clones it from GitHub at the folder's branch. Without it,
the command uploads the folder's repository: its history across all branches, and the uncommitted
changes to its tracked files. No command says beforehand which of the two it will do.

The command needs a terminal. It prints the session's id in a `View:` line, then exits. No command
reads a session's state or transcript, and none stops it. Inside the session, `gh pr create` fails,
since the session's GitHub proxy blocks GitHub's GraphQL API, but the session can push a branch.

## How a cloud run starts

When a task reaches a step whose agent runs in the cloud, the daemon:

1. creates the task's worktree on the task's branch, `priory/<task>`, as for any run;
2. checks that the repository opted in with `cloud = true`, and that the worktree is on that branch
   with nothing staged, unstaged or untracked, since the session would not see it. Otherwise the
   task blocks and says which. When git runs past 30 seconds here, the task waits a minute, twice as
   long after each further timeout, and blocks after the fifth in a row;
3. records the run, with a harness session id of its own and the commit the branch is at;
4. records Claude's trust of the folder below when the factory sets `trust_worktrees`, since
   `claude --cloud` shows the trust dialog in a folder it does not trust;
5. writes the prompt: the agent's and the step's prompts, the task's brief and verification when a
   result stored them, the task's event, everything queued for the task, and the push rules below
   in place of the line that names the `result` tool.

Some tasks start no cloud run:

- A trigger with `staged = true` blocks its task, since a start pushes. A replay ends `agent error`.
- A task stacked on another blocks while its branch holds commits of its parent that are not on
  `origin`, since the push would carry them. Push those commits, or rebase onto a branch that is on
  `origin`, then resume the task. So that a merged parent's branch still counts as pushed once GitHub
  deletes it, Priory sets `remote.origin.prune = false` in the clone of each repository with
  `cloud = true`, and leaves it set.
- A task whose commits past the default branch hold a private term, in a repository
  [`[private]`](../reference/factory.md#private) lists, blocks before the push. The reason names the
  rule and the place, never the term.
- A task that started [`[cloud] sessions`](../reference/factory.md#cloud) sessions blocks until a
  person raises the limit.

A task whose last start made no session waits a minute before the next, and each further failure in
a row doubles the wait, to 30 minutes at most.

The rest runs off the daemon's tick, one start at a time, so a slow command delays no other run. The
daemon:

1. reads that the run is still live, so a cancel stops the push;
2. pushes the task's branch to `origin`, without force, and checks that `origin` has that commit;
3. clones that branch alone into `cloud/<owner>/<name>` under Priory's home;
4. reads again that the run is live, then runs `claude --cloud DESCRIPTION` in that clone, in a tmux
   session named `priory-cloud-<task>`, for up to `command_timeout`. The description holds no task
   text;
5. removes the clone, reads that the run is live, and sends the prompt to the session on the stdin
   of `claude -p --cloud SESSION`, since a command's arguments are readable by every user of the
   machine. When that read or the send fails, the task blocks as uncertain and names the session;
6. stores the session as the run's cloud session, which `priory runs` shows in its `session` column.

The push rules tell the session to push its work to the `claude/` branch the session was given at
start, and to no other. They name no branch, so they never contradict the session's own rule. Every
commit it pushes carries the trailer `Priory-Run: <token>`, where the token is the first 8
characters of the run's harness session id, and its last commit also carries `Priory-Result: pushed`.
It adds commits on top of a pushed one rather than amend or force-push, opens no pull request, and
writes any open question in the last commit message under `Questions:`.

A cloud run never carries into the next step. The next cloud step is a new run with a new session
and a branch of its own, as is the same step again before the task has an open pull request. Once
the pull request is open, feedback reuses the session: see [A feedback round](#a-feedback-round).

A start that made no session ends the step `failed`, with a summary that starts with
`the cloud session did not start:`: a refused push, a failed clone, the trust dialog, or an error
exit with a text Priory knows to mean that no session exists, such as `Not logged in`. A start that
may have made one blocks the task with `cloud run <id> may have started a cloud session`, so no retry
starts a second: a timeout, a killed command, any other error exit, output with no session id, a
session that started from another commit, or a daemon that stopped during the start. A person looks
at claude.ai/code, then resumes the task, which starts a new session.

## How a cloud run ends its step

At most once a minute, off the tick, the daemon reads each live cloud run's branch on `origin` with
one `git ls-remote`. Until it took a commit of the run, it does not know the branch: it lists every
`claude/*` branch and fetches each tip it lacks, one at a time when a fetch of them all fails, and
skips a tip it cannot fetch or read. The run's branch is one with a commit since the run's start
that carries `Priory-Run: <token>`, so a tip from a nested worker or a merge still counts, or
`claude/priory-<task>-<token>`, the name that prompts gave before the trailer, so a run started
before an upgrade still ends. A branch with another run's token is not the run's. When no branch of
the run descends from its start, one that does not ends the step `failed` at once, so a copy picked
onto another branch fails no run whose own push is good. Two branches of the run at different commits are an
error that names both, and the daemon takes neither. When it finds no branch of the run and skipped
a tip, it says so and looks again at the next poll. Two at the same
commit, such as a copy a person made, are taken, but the daemon records neither name, since it
cannot tell which one the session pushed. Once it took a commit from one branch alone, it records
that branch in the state file, shows it as the run's `cloud_branch`, and reads that one branch from
then on. The trailer only picks the branch: a copied trailer gets a commit no further than a push
to the old name could. The daemon takes the commit only when:

- a second look, 15 seconds later or more, finds the same commit, so a push about to be replaced is
  not taken;
- it descends from the last commit the daemon took from the session, or from its start when it
  took none;
- the worktree is on the task's branch, at that same commit, with nothing uncommitted.

The trailer `Priory-Result: pushed` is the session's end signal. A commit without it is work in
progress: the daemon moves the worktree's branch forward to it, records it as the run's `cloud_head`,
and the step goes on. The trailer suits a session that cannot reach Priory: a quiet branch would end
a session that runs a long test suite. Git reads a trailer only from the message's last paragraph,
so the rules name `git commit --trailer`.

Once a commit has the trailer, the daemon fast-forwards the branch to it without replacing a local
file that git ignores, and stores the run's result as the `result` tool would: outcome `pushed`, the
commit's subject as the summary, its body as the evidence, and its SHA as the commit. The task then
moves by the step's `next`, usually to a human step that approves `open-pr`. Without the
gateway, a cloud step's `next` may name only `pushed` and `failed`, so `priory check` refuses any
other outcome.

A commit of the run's branch that does not descend from the start ends the step `failed`. A failed fetch, a worktree
that a person changed, or an ignored local file in the way waits: the daemon logs why and looks
again until the deadline.

A run whose push has not been taken when the step's `timeout` passes, 2 hours when unset, ends
`failed`, with a summary that names the run's trailer, or its branch and the last commit without
`Priory-Result: pushed`, and the session's link. The deadline counts from the run's start, and the daemon looks once more after it,
so a runner that slept while the session worked still finds the branch. After an error, or a push
the worktree cannot take, it looks again every 15 seconds for one more `timeout`, then fails.

A daemon restart keeps a live cloud run: it has no tmux pane to lose, so it is never `lost`.
`priory hold --now` refuses a live cloud run, since Priory cannot stop its session.

`priory cancel`, a review request's removal and a move to another runner drop the task, and its
reason names the session's page, or says that a session may still start. When no session started,
the daemon looks on `origin` for the task's branch, and the reason names it so a person can delete
it. The session itself goes on until a person archives it, and its branches stay on `origin`.

## A feedback round

Once `open-pr` opened the pull request, feedback sends the task back to its cloud step as for a
local run (see [waits.md](waits.md#feedback-on-a-pull-request)). When the task's last run was a
cloud run of that step and agent that ended with a result other than `failed`, the new run reuses
its session. The daemon records a new run, with its own token and the task's commit as its start,
pushes the task's branch, and sends the session one message: the step's prompt, with the task's
brief and verification when a result stored them, the queued feedback, the commit to build on, and
the push rules with the new token. The session pushes to the branch it pushed before. That branch
may hold commits the daemon did not take, so a push from the task's commit is not a fast-forward:
the message names the branch and tells the session to merge it first, never to force-push. With
`[cloud] gateway = true`, it then makes the run's grant. It does not count toward `[cloud] sessions`.

The run then ends as any cloud run does. The pull request shows the new commit only once `open-pr`
runs again, after its approval and the `[private]` screen. To update the pull request without a
person, route the cloud step's `pushed` straight to an `open-pr` step that has
`autonomous = "<reason>"`.

A send that fails or runs past `command_timeout` blocks the task as uncertain. Its messages go back
to the queue, and the next run starts a new session.

## A silent session

A session is silent when, for half the step's `timeout`, the daemon saw no push to its branch, no
call through the gateway, and sent it no message. The daemon then sends it one nudge, which asks it
to push its work and says when the step ends. It sends none while the run waits on an ask or a
`wait`, or after its `result`. It stores the nudge before it sends it, so a run gets one at most.

## Branch cleanup

A session can push more than one branch, and a copy can hold work the daemon did not take. After
each cloud run of a task ends, while no other cloud run of the task is live and its pull request is
open, the daemon looks at the branches the task's runs are known to push: each one it recorded,
and each run's `claude/priory-<task>-<token>`, the name prompts gave before the trailer. It deletes
each one whose tip `priory/<task>` on `origin` holds, and no other branch, so a copy, or a branch of
a run that tied with one, stays. It waits until an `open-pr` published the run's push, so a feedback push that waits on its
approval keeps its branch. The delete uses `--force-with-lease`, so a push made meanwhile keeps the
branch. `priory task <id>` lists each branch it kept and why.

It looks once per cloud run, and not at all once the pull request merged or closed, since GitHub may
have deleted `priory/<task>`. A look that fails is tried again after 1 minute, then twice as long
after each failure, up to 1 hour.

## Through the gateway

With `[cloud] gateway = true`, a cloud run also reaches `ask`, `wait` and `result`, through the
[diocese's gateway](../design/diocese.md#what-runs-where). Without it, everything
else on this page holds as written.

- **The server.** A cloud session loads the MCP servers of the repository's `.mcp.json` and nothing
  from the runner ([checked on 2026-12-01](../design/diocese.md#what-a-cli-started-cloud-session-loads)).
  So the repository declares a server named `priory` at `[cloud] gateway_url`, which sends the cloud
  key and the session's id, as [How to run a step in the cloud](../running-a-step-in-the-cloud.md#4-reach-the-gateway)
  shows.
- **The grant.** Once the session started, the daemon makes a run grant bound to it and publishes
  `priory.run.granted`. It lasts twice the step's `timeout` and a minute, as long as the run may
  live. The grant holds no token, and the key is in no prompt, argument, log line or trace.
- **Signing in.** The gateway compares the SHA-256 of the key a request sends with its own
  `PRIORY_CLOUD_KEY`. With the right key, a session may list the tools before its grant arrives, but
  a tool call needs a live grant for its session. A session the gateway knows no grant for gets
  `401`. A session whose last grant ended gets a tool error that says its last run ended: wait a
  minute and call again if it was just given new work, else stop and push nothing more. A feedback
  run reuses its task's session, and its grant takes over that session only once the gateway reads
  `priory.run.granted`, about a second later, or longer when the runner's outbox or the log lags.
  Until then its calls get that error, so the wait keeps a healthy run going. A session whose server
  never loads still ends its step by its push.
- **A call.** The gateway publishes `priory.run.called`. The runner that made the grant applies it
  as a call on its socket from the run's session, and publishes `priory.run.replied`. The gateway
  answers with it, or says the runner is away after 40 seconds. A retry of the same arguments before
  a reply makes the same call, so it applies once.
- **A wake.** Once an ask is answered, a wait fires or anything else is queued for the task after
  `ask` or `wait`, the daemon sends it on the stdin of `claude -p --cloud SESSION`, which starts the
  session's next turn. It runs with [file mentions](guard.md#file-mentions) off, so the local CLI
  sends no file of this machine that the text names. Its outbox rows end `confirmed`, or `uncertain` when the send failed, ran
  past `command_timeout` or a daemon stopped meanwhile, so the desk shows them.
- **The end.** `result` is an end signal too. The daemon keeps it and looks for the push within 15
  seconds. A look that began after the result takes the pushed commit of the run's branch, with or
  without `Priory-Result: pushed`, or ends the step with the last commit it took. A result whose
  outcome is `pushed` says there is work to take. When the daemon took none and finds no branch of
  the run, it wakes the session once to add `Priory-Run: <token>`, then ends the step `failed`,
  naming up to 3 branches since the start that lack the trailer, 10 minutes or the step's `timeout`
  later, whichever is less. A result with another outcome, such as a review that names the commit
  it read, ends the step as it says. When a branch since the start lacks the trailer, the daemon
  first wakes the session once in the same way, and the result's evidence then names that branch.
  Such a branch may be another run's, so it never fails the step. A step's `next` may name any outcome, and a
  `result` naming one the step lacks is refused at once.
- **The key in a push.** Every session reads the key, so a push may hold it. A runner whose
  `PRIORY_CLOUD_KEY` holds the key hashes every run of 32 hex digits in the pushed commits'
  messages, authors, committers and changes before it takes a push, and fails the step on a match.
  Until the run has a recorded branch, it also screens once each new `claude/` tip that descends
  from the run's start or holds the run's push, taken or not, and fails the step on a match, naming
  the branch but not the key. A key on one such branch therefore fails every live run that has no
  recorded branch and whose start that branch contains. It misses the key written in another form, pushed elsewhere, replaced by a later push, or
  stored in Git LFS. A daemon whose `PRIORY_CLOUD_KEY` is not 32 hex digits does not start. Make a new key
  once one leaks: anyone with the key and a live session's id can call for that run.
- **The end of a grant.** The daemon publishes `priory.run.revoked` once its run ends. The gateway
  also refuses a call once the task's claim names another runner.

### The gateway process

`priory gateway` runs on the diocese's machine. These are its limits and its records. See also
[the diocese](../design/diocese.md#sign-in-and-tokens).

- **Its address.** It listens on `127.0.0.1:7429`, or the loopback address `--listen` names, and
  refuses any other. A TLS proxy or `tailscale funnel` fronts it.
- **Signing in.** A cloud session sends the cloud key as `Authorization: Bearer` and its id as
  `X-Priory-Session: cse_<id>`. The gateway reads the key from `PRIORY_CLOUD_KEY`, 32 hex digits,
  and refuses to start with another value. It warns at start when the factory sets
  `[cloud] gateway = true` and the variable is unset. A wrong key, or a tool call of a session it
  knows no grant for, gets `401`. A tool call of a session whose grant was revoked or expired gets
  `200` with a tool error that says the session's last run ended, since a feedback run's grant may
  not have reached the gateway yet: see [Through the gateway](#through-the-gateway). Any other request carries a grant's token as `Authorization: Bearer`, and a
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

The daemon [holds work until it read the log to its end](overview.md) after a start, after a lost log
answers again and, with a runner file, whenever it is behind, since the rest of the log may withdraw
the task or give it to another runner. Meanwhile no cloud run starts, no new look begins, no push is
taken, and a deadline that passes ends no run. A start already under way waits before its push and
before `claude --cloud`, and ends `failed` past `command_timeout`. A start or look that checked just
before the daemon fell behind goes on, as one does that checked just before a cancel.

## Asks and feedback

The factory's pre-review and a step's gate send a result back to its session, which a cloud session
cannot act on, so neither reads a cloud push. The ask it leads to names the ones that did not run.

Without the gateway, a cloud run cannot ask a person. A session that needs a decision writes it in
its last commit message, which becomes the result's evidence for the human step after it. A session
that waits for an answer instead pushes nothing, and the deadline ends the step `failed`.

Feedback that comes before the start is in the prompt, and the session sorts none of it into the
classes a local run's result gives, except a person's own items, recorded as `persons-call`.
Feedback that comes during the run does not hold up its push: the next model step's prompt has it,
and an ask that opens next shows it. News that may end the work, such as an issue marked a
duplicate, never refuses the push either: the next ask shows it.

## What still applies, and what a cloud run gives up

| Guarantee | Cloud run |
| --------- | --------- |
| Room and the memory gate | A cloud run reserves no memory or disk, waits for no room, and waits behind no task that does |
| Bounds | [`[cloud] max`](../reference/factory.md#cloud) runs at once on each runner, and `[cloud] sessions` per task |
| Worktree, sweep and recipes | Apply: the run has a worktree, and the sweep removes it as any other |
| Lane caps, time windows and runner filters | Apply: a live cloud run counts toward its lane's cap |
| Overlap holds | See a cloud run's files only once its push is taken |
| direnv | None: the session reads no `.envrc` of the runner |
| Private terms | The commits a start pushes are screened. What the session pushes is screened at `open-pr` only |
| Approvals, `open-pr`, checks and merge | Apply: they act on the task's branch after the push |
| Hooks, health checks and nudges | No hooks or health checks: the deadline replaces them. One nudge to a [silent session](#a-silent-session) |
| Tool guard and `permissions` | None: the cloud environment's own policy applies |
| Step effects | `none` and `read` are refused by `priory check`: a start pushes the task's branch |
| Sandbox | Refused by `priory check`, and at the start: Priory cannot jail a session |
| `ask`, `wait`, `remember`, `progress` and MCP servers | `ask`, `wait` and `result` [through the gateway](#through-the-gateway). Otherwise none: the session loads neither the agent's MCP servers nor the account's claude.ai connectors (tested on 2026-11-26) |
| Proofs, gates, `plan_requires`, `budget`, `model` and `effort` | Refused by `priory check` |
| Trust grants | Apply with `trust_worktrees`, for the folder `claude --cloud` runs in |
| Tokens and cost | Unknown: see [Cost](#cost) |

The session's GitHub access is the person's. It can push any branch the proxy lets it, so the
repository's default branch needs a protection rule. The `Priory-Run` trailer, or the old branch
name, is all that ties a push to its run: anyone who can push to the repository can push either.

## On another account

A cloud run starts on `main`, the daemon's own Claude account. With
[`[accounts] pick = "room"`](spend.md#picking-an-account-with-room), it may start on another
account of the runner when that account's runner file entry names its own cloud environment:

```toml
accounts = [{ name = "second", dir = "~/.claude-second", cloud_environment = "env_01abc" }]
```

A cloud environment belongs to one account, and a session can take messages only from the account
that started it. So an account without `cloud_environment` takes no cloud run, and the run waits
for `main` instead.

- **The pick.** The run takes the first account with room, `main` first, then each account with
  `cloud_environment` in the runner file's order, with the caps, readings and login checks a local
  run gets. An agent with `connectors` stays on `main`.
- **The environment.** The other account's `settings.json` is a link to `main`'s, so a
  `remote.defaultEnvironmentId` saved there names `main`'s environment. The start therefore runs
  `claude --settings '{"remote":{"defaultEnvironmentId":"<id>"}}' --cloud DESCRIPTION`, whose
  settings outrank that file and the repository's. On `main`, it passes no `--settings`, as before.
- **Every call.** The start's `claude --cloud`, its prompt, a feedback round's message, each wake
  after an answer and the nudge run with `CLAUDE_CONFIG_DIR` set to the account's folder. The run
  records its account, so a daemon restart keeps it. A feedback round reuses the session only on
  that account, and waits while that account has no room. An account that can no longer take the
  session, as when the runner file no longer names it, gets no message: the send ends `uncertain`,
  and the session never moves to `main`.
- **Trust.** With `trust_worktrees`, the daemon records the trust of the folder `claude --cloud`
  runs in that account's `.claude.json`.

The branch looks, the push, a cancel and a drop run no `claude`, so they need no account.

Set up the other account's environment as `main`'s, at claude.ai/code signed in to that account:

1. Give it the same setup script, from `priory cloud setup-script`.
2. With `[cloud] gateway = true`, add the gateway's host to its allowed hosts, and the variable
   `PRIORY_CLOUD_KEY` with the gateway's key, as
   [How to run a step in the cloud](../running-a-step-in-the-cloud.md#4-reach-the-gateway) shows
   for `main`. Priory never reads or prints it.
3. Copy its `env_` id into `cloud_environment`. Run `claude` with the account's
   `CLAUDE_CONFIG_DIR` and type `/remote-env`, which lists each environment with its name and id,
   such as `Default  env_01...`. Copy the id beside the environment's name, then press Esc, which
   saves nothing. A pick there would land in the linked `settings.json`, so in `main`'s.

`priory check` refuses a cloud agent whose `accounts` names an account with no
`cloud_environment`, an id that does not start with `env_`, and two ids for one account.

## Secrets

Priory passes the session its prompt and no environment variable. With `[cloud] gateway = true`,
the cloud environment holds the cloud key, which every session of that environment and everyone who
uses it can read. The task's branch reaches GitHub before the session starts, so before a person
approves `open-pr`, and a workflow of the repository with `on: push` runs on it with the
repository's secrets. A repository therefore opts in with `cloud = true`, and `priory check` warns
when a local step that may commit leads to a cloud step with no human step between.

Without the Claude GitHub App, Claude Code uploads the repository it runs in. A Priory worktree
shares its clone with every other task, so the command never runs there. It runs in a clone that
holds one branch, with no uncommitted change, and that branch is already on GitHub, so an upload
holds nothing more. The summary of a missed deadline names the upload, since such a session often
cannot push. The environment's setup script holds no secret either, since anyone who uses the
environment can read it.

## Instructions and skills

A cloud session reads the repository's own `CLAUDE.md` and `.claude/` folder, and the session
user's `~/.claude`. It does not get the plugin folder a local run gets. `priory cloud setup-script`
prints a script that writes the factory's instructions and skills under `~/.claude`. With a
gateway, it also writes the gateway's server and its `mcp__priory` permission into the session
user's files. Then it runs each repository's `cloud_setup` script, as [How to run a step in the cloud](../running-a-step-in-the-cloud.md)
shows. The cloud environment caches what its setup script made, so it runs again only when the
script changes, or after about seven days.

## Cost

Priory cannot read a cloud session's tokens: the transcript stays in the cloud. The step's
`factory.step.ended` record has no `tokens`, so `priory costs` counts it under `tokens unknown for
N records` and never prices it at `$0`. The session's use counts against the person's Claude plan,
which claude.ai shows. Spend caps cannot count it, so `[cloud] max` bounds the sessions at once and
`[cloud] sessions` those of one task.
