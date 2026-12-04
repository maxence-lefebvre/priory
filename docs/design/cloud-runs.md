# Cloud runs

This note designs how the daemon hands a model step to a Claude cloud session, which runs on
Anthropic's machines, so a slow or shared desktop only coordinates. It holds what the CLI allows,
the model, the first slice and the slices after it. [cloud.md](../daemon/cloud.md) explains the
first slice as built, and
[ADR 0005](../adr/0005-a-cloud-run-reports-by-pushing-a-branch-the-daemon-polls.md) records how a
cloud run reports.

Status: partly built. The first slice, the feedback round, branch cleanup and the silent-session
nudge are on main ([cloud.md](../daemon/cloud.md)). Asks work only through the gateway, and drift
has the overlap hold but no merge check. The other later slices are not built.

## What the CLI allows

Checked against Claude Code 2.1.331 and its docs on 2026-11-24
([Claude Code on the web](https://code.claude.com/docs/en/claude-code-on-the-web),
[cloud environments](https://code.claude.com/docs/en/cloud-environments)):

- `claude --cloud PROMPT` creates a session from the current folder's GitHub remote and branch. It
  needs a terminal. With piped output it prints `--cloud requires an interactive terminal`, and
  with `-p` it prints `--cloud cannot be combined with --print`. In a terminal it prints `Created
  cloud session: <title>`, `View: https://claude.ai/code/session_<id>?...` and `Resume with: claude
  --teleport session_<id>`, then exits 0 within seconds.
- `claude -p MSG --cloud ID --output-format json` queues a message into a session and prints
  `{ok, session_id, url}`.
- No command reads a session's state or transcript, lists sessions, or stops or archives one.
- `--cloud` takes one repository. A session clones the GitHub remote, not the local checkout, when
  the Claude GitHub App is installed on it. Without the App, even after `/web-setup`, the CLI uploads
  the local repository: its history across all branches and the uncommitted changes to tracked
  files. No command says which one it will do. A real session of that kind could not push.
- `claude --cloud` shows the trust dialog in a folder Claude does not trust, and refuses a linked
  worktree under a temporary folder.
- Inside the session, a GitHub proxy allows branch pushes only, and blocks GraphQL, so `gh pr
  create` fails.
- Cloud environments are made and edited only in the web UI. `--environment` takes self-hosted
  `ccpool_` ids only. The CLI uses the environment `/remote-env` saved as the default. A missing id
  passed through `--settings '{"remote":{"defaultEnvironmentId":...}}'` was ignored without an
  error.
- An environment's setup script runs as root before Claude starts, and the environment caches what
  it made for about seven days. A `~/.claude/CLAUDE.md` it writes reaches the session as user
  instructions. The docs name no working folder for it.
- Usage counts against the person's Claude plan. No per-session usage is exposed.

## The model

An agent with `harness = "claude-cloud"` runs each of its steps as a cloud run. A cloud run is a
row in `runs`, with a worktree and a branch like any run, and no local process. The harness value
belongs to the agent, as `claude-code` and `codex` do, so one workflow mixes local and cloud steps.

| Priory duty | Local run | Cloud run |
| ----------- | --------- | --------- |
| Start | the harness in tmux, in the worktree | `claude --cloud PROMPT` in tmux, in an isolated clone of the pushed task branch, for the seconds it takes |
| Room | the agent's `memory` and `disk` | none |
| Prompt | typed when idle, confirmed by a hook | passed on the command line, confirmed by the printed id |
| Result | the `result` tool | the daemon stores `pushed` when the session pushes a commit with `Priory-Result: pushed` |
| Question to a person | the `ask` tool | none: questions go in the commit message |
| Tool guard and permissions | Priory's hooks and settings | the cloud environment's |
| Skills and instructions | the plugin folder and system prompt | `~/.claude`, written by the environment's setup script |
| Tokens | the transcript | unknown |
| Health | exit, timeout, permission prompt | the step's `timeout` |

## The first slice

Built. On `main` with this note:

1. `harness = "claude-cloud"`, and `priory check` rules: a cloud agent takes no `model`,
   `effort`, `session = "shared"`, `mcpServers`, `connectors`, `permissions`, `memory`, `disk` or
   `compactAt`. A cloud step takes no `proof`, `guard`, `plan_requires`, `gate`, `budget` or
   `attach`, and routes only `pushed` and `failed`. Its workflow takes no `sandbox`. A debate names no cloud agent. Handler, summarizer, lead and investigator already need
   `claude-code`.
2. Dispatch, off the tick: the worktree, the recorded run, the push of the task branch, the isolated
   clone, the whole prompt with the push rules, `claude --cloud` in tmux, and the session id in the
   run's `thread` column, which `priory runs` shows.
3. The branch poll with `git ls-remote`, the result `pushed` with the head commit, and the turn end,
   so `open-pr` behind a person's approval opens the pull request. A push ends the step only when
   its commit has the trailer `Priory-Result: pushed`. Any other push is work in progress, which
   moves the run's head and leaves the step running.
4. The deadline, and a start that made no session, as outcome `failed`. A start that may have made
   one blocks the task, and the daemon never dispatches the run again.
5. No room for a cloud run, and no health verdict on it. `[cloud] max` bounds the live ones.
6. `[repos."owner/name"] cloud_setup` and `priory cloud setup-script`.

## A feedback round reuses the session

Before this slice, the first push a run took ended it, and a cloud run never carried into the next
step. Feedback on the pull request sent the task back to its cloud step, which started a new session
with the whole prompt. Each round cost one of `[cloud] sessions`, and the new session started cold.

Decision: a feedback round is a new run that reuses the task's cloud session. It has its own row in
`runs`, its own branch token, start commit, deadline and grant. Its message goes to the session on the
stdin of `claude -p --cloud SESSION`, the transport the start already uses. Its push becomes the
task's commit, and the step's `next` routes the task as after any run. The pull request moves only
when `open-pr` runs again, so the approval, which holds for one head commit, and the `[private]`
screen both apply to the new commit. A first version pushed `priory/<task>` as soon as the daemon
took the push. That skipped both gates, so it was removed.

Checked on Claude Code 2.1.334 on 2026-12-02: a session that had pushed once pushed again on each
of three later messages sent this way, the last after four idle minutes. Each push descended from
the one before.

A run reuses the session only while the task's pull request is open, and when the task's last run
was a cloud run of the same step and agent that ended with a result other than `failed`. Any other run, such as after an uncertain send or on
another step, starts a new session as before.

The session reaches the gateway with the cloud key and its own session id, so the feedback run needs
no new secret. Its grant binds the same session id, and the gateway hands that session's grant to
the new run, for the same runner and task only.

## Later slices

1. **Asks through messages.** Partly built. With `[cloud] gateway = true`, a session calls `ask`
   and the answer wakes it through `claude -p --cloud`
   ([cloud.md](../daemon/cloud.md#through-the-gateway)). Without the gateway, `Questions:` in the
   commit is only the result's evidence. The sketch was to turn `Questions:` in the pushed commit
   into the human step's ask text, and send a person's answer back with
   `claude -p MSG --cloud ID`, then wait for a new push.
2. **Feedback.** Built. [A feedback round reuses the session](#a-feedback-round-reuses-the-session)
   says how, and [cloud.md](../daemon/cloud.md#a-feedback-round) explains it. It differs from the sketch:
   the feedback is a new run of the step, not a message to the run that pushed, since that run
   ended when its push was taken. A send that may have failed blocks the task instead of waiting
   for the deadline.
3. **A merge gate.** Not built. The session holds the person's GitHub access. Before a dispatch,
   check that the default branch's rules refuse a merge without a status Priory sets.
4. **Drift.** Partly built. The check that the branch merges into the default branch is missing.
   Record the pushed branch's files for the overlap hold, and check that it merges into the default
   branch before the human step. The overlap hold sees a cloud run's files once its push is taken
   ([cloud.md](../daemon/cloud.md#what-still-applies-and-what-a-cloud-run-gives-up)).
5. **Branch cleanup.** Built. It deletes a branch only when `priory/<task>` on `origin` holds its
   tip, and keeps and names the others, so it runs after each cloud run of a task with an open pull
   request, not once after `open-pr` ([cloud.md](../daemon/cloud.md#branch-cleanup)).
6. **A silent session.** Built. One nudge at half the step's `timeout`, never while the run waits
   on an ask or a `wait` ([cloud.md](../daemon/cloud.md#a-silent-session)).
7. **Several repositories and the kit.** Not built. A session with the kit repository beside the
   task's, once the CLI can start one. Until then the setup script carries the kit.
8. **Usage.** Not built. Tokens per session, once the CLI or an API reports them.
9. **An authenticated push.** Not built. More than the branch name that ties a push to its run.

## Open questions

1. **Does a session keep the branch name?** The prompt names `claude/priory-<task>-<token>`.
   Answered: yes. A real run with access pushed to that name, and to a copy with a suffix, and the
   daemon took the push.
2. **In which folder does the setup script run?** The docs do not say. Recommendation: the script
   `priory cloud setup-script` prints embeds each `cloud_setup` script's text, so it does not
   depend on the folder or the clone.
3. **How does a missing GitHub connection show early?** The session starts and only its push fails,
   so the step waits for its deadline. Recommendation: a doctor check that pushes a branch by hand,
   as the how-to does, until the CLI reports access.
4. **Which push ends the step?** Answered: the first whose last commit has the trailer
   `Priory-Result: pushed`, which the prompt asks for. A real session pushed a work-in-progress
   commit 11 minutes into a run and kept working, and the daemon took it as the result. A quiet
   branch for a set time was rejected, since a session can run tests for longer than any fair
   window. The gateway's `result` ends a step too, but needs `[cloud] gateway = true`.
5. **Which environment does a dispatch use?** The CLI's default. Recommendation: one environment
   per person for now, and per-repository environments once the CLI takes an `env_` id.
