# Secrets

This page explains which of the daemon's variables a run keeps, and how a run gets the secrets its
agent or step names. To set one up, follow [How to give an agent its own token](../giving-an-agent-its-own-token.md).

## The factory's own secrets

The daemon reads a few secrets of its own from its environment: the server's token, each webhook's
secret, the Slack app token, the log's URL and the headers of `[telemetry] headers_env`. Their
variables are the defaults or the names `factory.toml` gives, such as `[serve] token_env`.

No run needs them. Every run starts without each of these variables, and without the `env` of every
declared secret. So does every other command the daemon starts for a task: a `run` action, a step's
`record` command, the command an answer runs, and a repository's recipes. Before tmux starts a run's
session, the daemon removes them from tmux's global environment, so the session, its `.envrc` and
`tmux show-environment -g` do not see them, even on a tmux server started elsewhere.

The commands the daemon starts for itself lose them too: a sweep script, the `[asks] deliver`
command, the `[runs] attach` command, the `[search]` embedding command, each `claude -p` call of
the handler, the summarizer or a judge scorer, the [usage probe](spend.md#the-probe)'s
`claude -p` call, each `claude -p --cloud` message to a cloud session, and the `claude mcp get`
check of an agent's `connectors`. `priory score` and `priory bench` start their judges the same way.
Each keeps the rest of the daemon's environment, since a sweep script may call `gh` or `docker` and
`claude -p` may need a model's API key. The attach command also gets
`PRIORY_TASK`, `PRIORY_RUN`, `PRIORY_TMUX` and `PRIORY_EXE`. None of these names a secret, so each
keeps the daemon's variables that a secret's `as` names, as a run of an agent without `secrets`
does. A recipe keeps them for the same reason. `priory search`, which the person runs, keeps their
whole environment.

The telemetry headers' variable goes even when it is the standard `OTEL_EXPORTER_OTLP_HEADERS`.
The daemon sends its spans and metrics itself, so no run needs it. An agent whose harness exports
its own telemetry gets it back through a [declared secret](#a-declared-secret) whose `env` and
`as` both name it.

`[serve] redact_env` and `[decisions.triage] key_env` only hide values on the screen. A run keeps
those variables, since a harness may need one, such as a model's API key.

## A declared secret

`factory.toml` declares each secret a run can get, by the variable of the daemon's environment that
holds it. The factory never holds a value:

```toml
[secrets.github-review]
env = "PRIORY_GH_REVIEW"   # the daemon's variable
as = "GH_TOKEN"            # the variable the run gets
repos = ["owner/name"]     # optional: only tasks of these repositories get it
```

An agent names the secrets its runs get with [`secrets`](../reference/agents.md#frontmatter-keys). A step names
the secrets its `run` command or `record` command gets with
[`secrets`](../reference/workflows.md#step-keys). Each lands under its `as` variable.

An agent that sets `secrets`, even to `[]`, also loses the `as` variable of every other declared
secret. So a run of an agent with `secrets = []` does not get the daemon's own `GH_TOKEN` when a
secret declares `as = "GH_TOKEN"`. An agent with no `secrets` key keeps the rest of the daemon's
environment, as before, so a factory moves one agent at a time.

## One repository's secret

A secret with `repos` serves only the tasks of those repositories, compared without case, as GitHub
compares them. A run of a task in another repository does not get it, and its `as` variable stays
unset for an agent that sets `secrets`. `priory check` warns about a `repos` entry that no `[repos]`
key, trigger or sweep names, since a typo there gives no run the secret.

So one agent can name two secrets under one `as`, one per repository, and each run gets the one of
its task's repository. `priory check` refuses two secrets of one agent or step under one `as` when
a repository could give both.

## How the value reaches the run

The daemon reads each value from its own environment when the run starts. A variable that is unset
or empty blocks the task with a reason that names the variable and never a value:

```text
agent reviewer: secret github-review: PRIORY_GH_REVIEW is not set
```

For an agent's run, the daemon writes `export NAME='value'` lines to a file under
`$PRIORY_HOME/secrets/`, with mode `0600`. The pane's first command is a small `sh` that reads the
file, removes it and execs the rest of the command. So no value is on tmux's command line, in `ps`,
in the session's environment, in the MCP or hooks settings, in the trace or in the daemon's log. A
run in a [sandbox](sandboxes.md) gets the file in its spool folder instead, and the `sh` runs inside
the jail, after the jail clears the environment, so no value is on the jail's command lines either. When tmux
cannot start the session, the daemon removes the file itself. A pane that dies before its `sh` runs,
such as a jail that cannot start, leaves the file. On each tick, the daemon removes the file of every
session that has no live run, so the file is gone within a tick of the run's end, and a file a
stopped daemon left is gone at its next start.

A `run` action's command and a `record` command get their values from the daemon as process
environment, never as arguments. The command an answer runs gets the secrets of the agent whose run
asked it. A recipe gets none. A missing value fails the `run` action with `cannot start:` and
the reason, and ends the `record` command as `failed`.

The screen's redaction hides each declared secret's value, as it hides the factory's own secrets
([serve.md](serve.md#a-runs-screen)). A `record` command's files are searched for them too
([evidence.md](evidence.md#never-secrets)).

A Codex run gets the same environment, since the handoff happens before the harness starts.
Whether Codex then passes a variable to the commands it runs depends on its own
`shell_environment_policy`.

## A staged run

With a [`[staged]`](../reference/factory.md#staged) table, the irreversible run of a
[staged task](tools.md#staged-tasks) gets the secrets `[staged]` names in place of its agent's own,
through the same file. Its other runs, and every run of a task that is not staged, get their
agent's secrets as before. A missing value blocks the task, and the daemon never falls back to the
agent's secrets or its own `GH_TOKEN`:

```text
staged: secret github-read: PRIORY_GH_READ is not set
```

A `[staged]` secret with [`repos`](#one-repositorys-secret) that do not serve the task's repository
is left out. If it was the run's only token, the run gets no GitHub token at all.

That run also starts from a short list, not the daemon's environment. It keeps `PATH`, `LANG`,
`TERM`, `HOME`, `XDG_RUNTIME_DIR`, `USER`, `LOGNAME`, `SHELL`, `DBUS_SESSION_BUS_ADDRESS`, the
harness's config folder (`CLAUDE_CONFIG_DIR` or `CODEX_HOME`), its sign-in variables
(`ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`, `OPENAI_API_KEY`, `CODEX_API_KEY`), and the
variables Priory gives the run. So `SSH_AUTH_SOCK` and any token the factory does not declare are
not in its environment. It also gets:

| Variable | Why |
| -------- | --- |
| `GH_CONFIG_DIR` | an empty folder in the run's spool, so `gh` finds no stored login and uses `GH_TOKEN` |
| `GIT_TERMINAL_PROMPT=0` | a refused push fails instead of asking |
| `GIT_CONFIG_COUNT` and its pairs | git sends `git@github.com:` and `ssh://git@github.com/` remotes over HTTPS, drops the person's credential helpers, and asks `gh auth git-credential`, which answers with `GH_TOKEN` |

The run reads its secrets after the worktree's `.envrc`, and drops `GH_TOKEN`, `GITHUB_TOKEN`,
`GH_ENTERPRISE_TOKEN` and `GITHUB_ENTERPRISE_TOKEN` just before. So an `.envrc` that direnv loads
cannot give the run a GitHub token, and it cannot read the staged secrets either.

In a [jail](sandboxes.md), the read-only token is the run's only GitHub credential, and a write the
hook misses fails at GitHub. Without a jail, the run is still the person's Unix user and can reach
other credentials on purpose:

- `~/.config/gh/hosts.yml` and the keys in `~/.ssh`, since it keeps `HOME`. The empty
  `GH_CONFIG_DIR` stops `gh` from reading them by itself, not a command that reads the files.
- The tmux server's global environment, with `tmux show-environment -g`. It holds the daemon's own
  `GH_TOKEN`, since the server starts with the daemon's environment.
- `/proc/<pid>/environ` of the tmux server and the daemon, which also hold the daemon's
  `GH_TOKEN`.

A jail hides the home folders, `/tmp` where the tmux socket is, and the host's processes. A jail
for every staged run is a later slice of the [design note](../design/staged-credentials.md#later-slices).
A factory without `[staged]` keeps today's behaviour. [How to give an agent its own
token](../giving-an-agent-its-own-token.md#give-staged-runs-a-read-only-token) shows how to make
the token.

## What a token may do

`priory check --tokens` asks GitHub, before any task runs, what each declared secret may do. A
person runs it on a runner, with the daemon's variables in their environment. No run can call it:
it is a [`priory-person`](guard.md) verb.

For each secret, it asks about each repository in its `repos`, or about every repository the
factory names when it has none, each once. It runs `gh api --include repos/OWNER/NAME` with the
value as `GH_TOKEN` in `gh`'s environment, never as an argument. `gh` gets a new, empty
`GH_CONFIG_DIR` that only the person can open, and no `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN` or
`GITHUB_ENTERPRISE_TOKEN`, so it cannot fall back to the person's login. It gets no `GH_HOST`
either, so the token goes to github.com only. A `gh` call that runs past 15 seconds, or past
[`command_timeout`](../reference/factory.md) when that is shorter, is killed and prints
`unknown: gh timed out`. Each line names the secret and the repository, never the
value, and the value is replaced with `[redacted]` wherever `gh` printed it:

```text
github-review owner/name: cannot push; scopes: none listed; expires: 2027-01-01 00:00:00 UTC
github-write owner/name: can push; scopes: repo, workflow; expires: none listed
```

| Verdict | When |
| ------- | ---- |
| `can push` | the token's scopes hold `repo` or `public_repo`, and the answer's `permissions.push` is true |
| `cannot push` | the answer's `permissions.push` is false. The field may describe the person and not the token, and a token cannot do more than its person |
| `unknown` | any other answer. A fine-grained or GitHub App token lists no scopes, and its `permissions.push` may describe the person, so the check does not trust it. Also a status other than those below, or a `gh` that fails |
| `refused` | GitHub answers 401 |
| `no access` | GitHub answers 403 or 404 |

`scopes` is GitHub's `X-OAuth-Scopes` header, which only a classic token's answer carries.
`expires` is its `GitHub-Authentication-Token-Expiration` header. A secret whose variable is unset
prints `review: FAKE_REVIEW_TOKEN is not set`, with its own names, and asks nothing. A secret with
no repository to ask about says so. The check exits 1 when a value is unset or GitHub gives no
answer, and 0 otherwise, whatever the verdicts.

## What this does not do

The run is still the person's Unix user. It can read `~/.ssh`, `~/.config/gh` and the rest of their
home, unless a [sandbox](sandboxes.md) hides them. A run's start does not check whether its token
can push, and `priory check --tokens` cannot tell for a fine-grained or App token. Both are later
slices of the [design note](../design/agent-credentials.md).
