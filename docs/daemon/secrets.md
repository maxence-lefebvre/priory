# Secrets

This page explains which of the daemon's variables a run keeps, and how a run gets the secrets its
agent or step names. To set one up, follow [How to give an agent its own token](../giving-an-agent-its-own-token.md).

## The factory's own secrets

The daemon reads a few secrets of its own from its environment: the server's token, each webhook's
secret, the Slack app token, the log's URL, the OTLP headers and the triage model's key. Their
variables are the defaults or the names `factory.toml` gives, such as `[serve] token_env`.

No run needs them. Every run starts without each of these variables, and without the `env` of every
declared secret. The `run` action and a step's `record` command start without them too. tmux's
global environment loses them when the daemon starts a run, so a later session and
`tmux show-environment -g` do not read them either.

`[serve] redact_env` only hides values on the screen. A run keeps those variables, since a person
may list one that the harness needs.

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

A secret with `repos` serves only the tasks of those repositories. A run of a task in another
repository does not get it, and its `as` variable stays unset for an agent that sets `secrets`.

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
run in a [sandbox](sandboxes.md) keeps its secrets' `as` variables through the jail. When tmux
cannot start the session, the daemon removes the file itself.

A `run` action's command and a `record` command get their values from the daemon as process
environment, never as arguments. A missing value fails the `run` action with `cannot start:` and
the reason, and ends the `record` command as `failed`.

The screen's redaction hides each declared secret's value, as it hides the factory's own secrets
([serve.md](serve.md#a-runs-screen)). A `record` command's files are searched for them too
([evidence.md](evidence.md#never-secrets)).

A Codex run gets the same environment, since the handoff happens before the harness starts.
Whether Codex then passes a variable to the commands it runs depends on its own
`shell_environment_policy`.

## What this does not do

The run is still the person's Unix user. It can read `~/.ssh`, `~/.config/gh` and the rest of their
home, unless a [sandbox](sandboxes.md) hides them. `priory check` cannot see whether a token can
push. Both are later slices of the [design note](../design/agent-credentials.md).
