# Codex

A run of a `harness = "codex"` agent starts `codex --no-daemon`, or `codex resume <thread>
--no-daemon`, in the same tmux session, worktree and outbox as a Claude run. Codex chooses its own
session id, its thread, so Priory keeps its own UUID as the run's session, in `PRIORY_SESSION`, and
stores the thread that `SessionStart` names. Every setting goes in as a `-c key=value` override, so
Priory writes no Codex file. `--no-daemon` keeps the run off the background server that a person's
other Codex sessions share, with their environment and cached hook trust.

Codex 0.170 fires `SessionStart` with the first turn, not at startup, so the daemon cannot wait for
it. It marks the task's oldest queued prompt `attempted` and passes it as Codex's last argument,
after `--`, through a file under `$PRIORY_HOME/prompts`, since tmux refuses a command over about 16
KiB. `UserPromptSubmit` confirms it, and every later prompt is [pasted](outbox.md#typing-a-prompt).

| Priory duty | Claude Code | Codex |
| ----------- | ----------- | ----- |
| The `priory` MCP server | `--mcp-config` | `-c mcp_servers.priory={...}`, with `default_tools_approval_mode = "approve"` |
| No MCP server but the agent's | `--strict-mcp-config` | `-c mcp_servers.<name>.enabled=false` for every other server of `$CODEX_HOME/config.toml` and the worktree's `.codex/config.toml` |
| Idle signal (R5.4) | `SessionStart`, `UserPromptSubmit`, `Stop` hooks | the same, as `-c hooks.<Event>` |
| End of a `/compact` | `SessionStart` with `source: compact` | `PostCompact` ([signals.md](signals.md#the-events)) |
| Tokens | the transcript | the session file's `token_count` events ([trace.md](trace.md)) |
| `idleCompactAt` | `/compact` after the resume's `SessionStart` | none: a resumed session sends no `SessionStart` first |
| A permission prompt shown anyway | `Notification` hook | none: it stalls the turn until the step `timeout` blocks the task |
| A turn an API error ends | `StopFailure` hook ([health.md](health.md#api-errors)) | none: Codex 0.172 retries a cut stream itself and has no such hook; if its `Stop` does not fire, the turn stalls |
| Permission policy (R7.2) | `--permission-mode`, rules, `PermissionRequest` deny hook | the table below, and the same deny hook |
| Built-in question tool (R6.4) | `PreToolUse` deny on `AskUserQuestion` | `PreToolUse` deny on `request_user_input` |
| Tool guard ([guard.md](guard.md)) | `PreToolUse` on `Bash`, `mcp__.*` and the file tools | `PreToolUse` on every tool |
| Skills by path, the factory's skills | the `PreToolUse` hook, `--plugin-dir` | none |
| Model, effort, prompts | `--model`, `--effort`, `--append-system-prompt` | `-c model`, `-c model_reasoning_effort`, `-c developer_instructions`, under 8192 bytes ([skills.md](skills.md)) |

`approvals_reviewer` is always set, so a person's own reviewer never decides a `manual` run's
prompts. `priory check` refuses what cannot map ([agents.md](../reference/agents.md)).

| `defaultMode` | `sandbox_mode` | `approval_policy` | `approvals_reviewer` |
| ------------- | -------------- | ----------------- | -------------------- |
| `manual`, or none | `read-only` | `on-request` | `user`, so the deny hook answers |
| `acceptEdits` | `workspace-write` | `on-request` | `user` |
| `auto` | `workspace-write` | `on-request` | `auto_review`, as Claude's auto mode |
| `dontAsk` | `read-only` | `never` | `user` |

## Trusting the hooks

Codex runs only the hooks a person trusted in its `/hooks` review, by hash, and asks whether to
trust a folder. Priory answers neither. The hooks are the same in every run, so a person trusts them
once, with the clone. A run that sends no `SessionStart` within 60 seconds blocks its task with
`codex showed no SessionStart within 60s; trust the clone and Priory's hooks once: cd <clone> &&
codex -c 'hooks.SessionStart=...' ..., accept the folder, type /hooks and trust Priory's hooks, then
exit. Resume the task to try again`, then the pane's last lines
([sessions.md](sessions.md#trusting-the-worktrees-and-the-clone)). With
[`trust_worktrees`](sessions.md#with-trust_worktrees), Priory records the folder trust but not the
hooks', so such a run blocks with the same reason after 180 seconds.

Codex keys hook trust on the command, so a new hook or a new path to Priory needs trust again. The
hooks name Priory by `PRIORY_EXE`, else the absolute path it was invoked by, else its resolved
binary. Under Nix, use a profile link such as `~/.nix-profile/bin/priory`, not a store path.

Known limits:

- No test runs a real Codex. Whether `/hooks` keeps trust for `-c` hooks, `auto_review` runs before
  the deny hook, the shell tool and MCP calls reach `PreToolUse`, and `enabled = false` turns a
  server off comes from Codex's documentation, unchecked. So `priory check --explain` lists a Codex
  agent's MCP calls as reachable with no human decision.
- Whether Codex fires `Stop` after a turn that ends in an API error is unchecked: Codex runs only
  hooks a person trusted, so a headless test sees none. If it does not, the run's stall report is
  the only sign, with no cause, since Priory reads an API error only from Claude's transcript.
- A server from a Codex profile, or from a config above the worktree, still starts. An agent whose
  harness changes mid-task starts a new session.
