# Sandboxes

A workflow can start its runs' agents in a sandbox: a bubblewrap jail around the task's worktree. A
jailed agent sees its worktree and the few files it needs, and not the rest of the person's files
or the daemon's variables. To turn a sandbox on, follow
[How to jail a workflow's agents](../jailing-a-workflow.md). The design is in
[the design note](../design/sandboxes.md).

## A workflow turns a sandbox on

`factory.toml` declares each sandbox in [`[sandboxes.<name>]`](../reference/factory.md#sandboxesname),
and a workflow names one with [`sandbox`](../reference/workflows.md#top-level-keys). Every model
step of the workflow starts its agent in the jail, debate turns included.

A shared agent's run follows the workflow of the task it serves, so one conversation can run jailed
for one task and not for another. So does a lead's or an investigator's run, since its prompt holds
that task's agent's words: the lead that answers a jailed task's ask, and the investigator of its
`consult`, start in the same jail. An investigator's MCP servers start inside it too, so a server
that reads files under the home, such as its login, needs them in the sandbox's `read` or `write`.

Code steps, recipes, `record` commands, a human step's `command` and an idle compaction stay on the
host: they are the factory's own commands, not the agent's.

## What a jailed run sees

Every path is bound at the same path inside as outside, so a path a hook sends, a path a person
trusted and a path the sweep reads in `/proc` mean the same file on both sides.

| Path | Inside the jail |
| ---- | --------------- |
| `/` except `/home`, `/root`, `/tmp` and `/run/user` | read-only |
| `/home`, `/root`, `/tmp`, `/run/user` and `$HOME` | a new empty folder in memory, with only the binds below |
| `/dev` and `/proc` | the host's devices, and the jail's own processes |
| the task's worktree | read-write |
| the clone's git folder under `repos/` | read-write, since a commit writes there |
| the clone's `config`, `config.worktree`, `commondir` and `hooks`, its `worktrees` folder, and the links from the task's worktree to them | read-only, except the task's own folder in `worktrees` |
| Claude Code's home: `CLAUDE_CONFIG_DIR`, else `~/.claude` and `~/.claude.json` | read-only: the login, settings, plugins and trusted folders |
| its `projects` folder | read-write: the transcripts |
| its `session-env` and `shell-snapshots` folders | a new empty folder in memory |
| Codex's home: `CODEX_HOME`, else `~/.codex` | read-write: the login, sessions and trusted folders. Priory's trust profile in it, `priory-trust.config.toml`, is read-only |
| the folder of the state file `PRIORY_DB` names, and its link's target folder | a new empty folder in memory, with only the binds below it, even where a bind above names the same folder |
| the run's MCP configuration and system prompt files, Priory's binary, the factory's skills and memories folders | read-only |
| the harness's program, when it lives under a hidden folder such as `~/.local/bin` | its folder read-only, and its link |
| for a run that starts under direnv ([sessions.md](sessions.md#with-trust_worktrees)): the run's `direnv/<session>/` folder in Priory home, the person's `direnvrc` and `lib` it links to, and the `direnv` program as the harness's | read-only |
| the daemon's socket folder | read-write |
| `spools/<session>/` in Priory home, the run's own spool | read-write |
| `news/<session>/` in Priory home, where the daemon marks news for the run's hook | read-only |
| the sandbox's `read` and `write` paths | as declared, skipped when missing |
| `upgrade/` and `diffs/` in Priory home: an upgrade's next binary, and the mirror the diffs a person reviews come from | a new empty folder in memory, even where a sandbox path names the home |

A write anywhere else lands in the jail's own folders in memory, and is gone when the run ends.

The read-only paths are the ones a process on the host runs code from. Git runs the hooks,
`core.sshCommand`, filters and credential helpers that the clone's `config` names, and a worktree's
`.git` file and any `commondir` lead git there. So the jail writes a missing `commondir` as `.` and
a missing `config.worktree` empty, then binds them read-only. Outside a jail an agent can write the
clone's `config`, which the daemon's git then reads. Claude Code runs what its settings name, and its
shell sources the scripts in `session-env` and `shell-snapshots`, so a run writes its own in memory.
The daemon's git runs with `core.hooksPath=/dev/null` and `core.fsmonitor=false`, jailed or not.

The pane's command is the [agents slice's](room.md#agents-slice) scope, so every jailed process stays in
`priory-agents.slice`, then `bwrap` with these binds and `--die-with-parent`, `--new-session` and
`--unshare-pid`, then a shell that clears the variables, then the harness. The network is shared.

## What a jailed run keeps

The shell in the jail runs `env -i` with only these variables, each when it is set: `PATH`, `LANG`,
`TERM`, `HOME`, `XDG_RUNTIME_DIR`, `PRIORY_HOME`, `PRIORY_SESSION`, `PRIORY_SPOOL`, the variables
Priory gives the run (such as `PRIORY_GUARD`), `CLAUDE_CONFIG_DIR` or `CODEX_HOME`, `DIRENV_CONFIG`
under direnv, and the sandbox's `env`.

So a jailed run holds no other daemon variable, such as a webhook secret, and `priory check` refuses
an `env` that names a variable the factory reads a secret from. The jail empties the state file's
folder, and a state file directly in `/` blocks the jailed task, since the jail cannot hide it.

Hooks and the `priory` MCP server reach the daemon over its socket, so the guard, signals and tool
calls work as unjailed. A hook that finds no daemon appends to the run's own spool, which the next
daemon applies after `signals.spool` (see [signals.md](signals.md)).

## When the runner cannot jail

When any workflow turns a sandbox on, the daemon checks once at start that
`bwrap --ro-bind / / true` exits 0. On a runner where it fails, or that is not Linux, a jailed task
never starts unjailed. It blocks with:

```
workflow implement needs sandbox jail, and this runner cannot start bubblewrap: <bwrap's error>
```

Tasks of other workflows run. A person can install bubblewrap, restart the daemon and resume the
task, give it to another runner with `priory give`, or remove `sandbox` from the workflow.

`priory runs` shows each run's sandbox, and each model step's
[`factory.step.ended`](../trace-schema.md#factorystepended) record carries `sandbox` and
`session_start_ms`, the time from the run's launch to its `SessionStart`.

## What the jail does not stop

- **The network.** The run reaches any host. It cannot read the person's keys, but it can send out
  what it can read: the worktree and the harness's login.
- **The socket.** A line written to the daemon's socket by hand is a call no guard reads, as
  [guard.md](guard.md#how-a-command-is-read) says. The daemon still refuses a person's tool, such
  as `claim` or `answer`, from a jailed run's process
  ([tools.md](tools.md#who-calls-a-persons-tool)).
- **The clone.** The run can write other tasks' refs and objects in the shared clone.
- **The harness's home.** The run can read its login and every session's transcript. A Codex run can
  write `config.toml`, which names the commands Codex runs.
- **The worktree.** Code steps, and a person who opens the worktree, run what the run wrote there.
- **The headless calls.** The stall handler, the summarizer and a judge run outside any jail. They
  get no tool and no [file mentions](guard.md#file-mentions), so they read only their prompt.

Known limits:

- `--new-session` detaches the agent from the pane's terminal, so a resize does not reach it.
- The tests run the jail with a fake `claude`, not with Claude Code or Codex.
- Claude Code cannot save its settings, plugin caches, `~/.claude.json` or a refreshed login inside
  the jail, so it runs on the login it started with.
- The run's git cannot change the clone's config, so `git push -u`, `git remote add` and
  `git branch --set-upstream-to` fail inside the jail.
