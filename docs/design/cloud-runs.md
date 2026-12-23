# Cloud runs

This note designs how the daemon hands a model step to a Claude cloud session, which runs on
Anthropic's machines, so a slow or shared desktop only coordinates. It keeps what the CLI allows and
the slices not built yet. [cloud.md](../daemon/cloud.md) explains what is built, and
[ADR 0005](../adr/0005-a-cloud-run-reports-by-pushing-a-branch-the-daemon-polls.md) records how a
cloud run reports.

Status: partly built. The first slice, the feedback round (later slice 2), branch cleanup (later
slice 5) and the silent-session nudge (later slice 6) are on main ([cloud.md](../daemon/cloud.md)).
Asks work only through the gateway, and drift has the overlap hold but no merge check. Later slices
3, 7, 8 and 9 are not built.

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

Built: [cloud.md](../daemon/cloud.md#what-still-applies-and-what-a-cloud-run-gives-up) compares a
cloud run with a local one.

## The first slice

Built: [cloud.md](../daemon/cloud.md#how-a-cloud-run-starts) and
[cloud.md](../daemon/cloud.md#how-a-cloud-run-ends-its-step).

## A feedback round reuses the session

Built: [cloud.md](../daemon/cloud.md#a-feedback-round).

## Later slices

1. **Asks through messages.** Partly built. With `[cloud] gateway = true`, a session calls `ask`
   and the answer wakes it through `claude -p --cloud`
   ([cloud.md](../daemon/cloud.md#through-the-gateway)). Without the gateway, `Questions:` in the
   commit is only the result's evidence. The sketch was to turn `Questions:` in the pushed commit
   into the human step's ask text, and send a person's answer back with
   `claude -p MSG --cloud ID`, then wait for a new push.
2. **Feedback.** Built ([cloud.md](../daemon/cloud.md#a-feedback-round)).
3. **A merge gate.** Not built. The session holds the person's GitHub access. Before a dispatch,
   check that the default branch's rules refuse a merge without a status Priory sets.
4. **Drift.** Partly built. The check that the branch merges into the default branch is missing.
   Record the pushed branch's files for the overlap hold, and check that it merges into the default
   branch before the human step. The overlap hold sees a cloud run's files once its push is taken
   ([cloud.md](../daemon/cloud.md#what-still-applies-and-what-a-cloud-run-gives-up)).
5. **Branch cleanup.** Built ([cloud.md](../daemon/cloud.md#branch-cleanup)).
6. **A silent session.** Built ([cloud.md](../daemon/cloud.md#a-silent-session)).
7. **Several repositories and the kit.** Not built. A session with the kit repository beside the
   task's, once the CLI can start one. Until then the setup script carries the kit.
8. **Usage.** Not built. Tokens per session, once the CLI or an API reports them.
9. **An authenticated push.** Not built. More than the branch name that ties a push to its run.

## Open questions

1. **How does a missing GitHub connection show early?** The session starts and only its push fails,
   so the step waits for its deadline. Recommendation: a doctor check that pushes a branch by hand,
   as the how-to does, until the CLI reports access.
2. **Which environment does a dispatch use?** The CLI's default. Recommendation: one environment
   per person for now, and per-repository environments once the CLI takes an `env_` id.
