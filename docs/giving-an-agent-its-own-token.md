# How to give an agent its own token

This guide shows how to give one agent a GitHub token of its own, such as a review token, in place
of the person's login. The factory names the token's variable, never its value.

## Before you start

- A factory whose daemon already runs.
- A token for the agent, such as a fine-grained personal access token limited to the repositories
  it works on.
- [secrets.md](daemon/secrets.md), which explains what a run keeps and loses.

## 1. Put the token in the daemon's environment

Add the token to the file your daemon reads its variables from, such as `~/.config/priory/env`
when it runs as a service ([running-as-services.md](running-as-services.md)):

```sh
PRIORY_GH_REVIEW=<the token>
```

Restart the daemon so it reads the new variable.

## 2. Declare the secret

In `factory.toml`, name the variable and the name the run gets it under:

```toml
[secrets.github-review]
env = "PRIORY_GH_REVIEW"
as = "GH_TOKEN"
```

`gh` prefers `GH_TOKEN` to the person's stored login. To give the token to one repository's tasks
only, add `repos = ["owner/name"]`.

## 3. Name it on the agent

In the agent's `agent.md`, list the secret:

```toml
+++
description = "Reviews one change."
harness = "claude-code"
secrets = ["github-review"]
+++
```

A step's `run` command or `record` command takes the same key on the step instead
([workflows.md](reference/workflows.md#step-keys)).

## 4. Check the factory

```sh
priory check --explain
```

`priory check` refuses a secret the agent names and the factory does not declare. The `--explain`
output lists each agent, its secrets and the variables it gets:

```text
agent	secrets	gets
reviewer	github-review	GH_TOKEN
implementer	-	the person's own credentials
```

To ask GitHub what the token may do, run the check with the daemon's variables:

```sh
set -a; . ~/.config/priory/env; set +a
priory check --tokens
```

```text
github-review owner/name: cannot push; scopes: none listed; expires: 2027-01-01 00:00:00 UTC
```

## Result

The agent's next run gets the token as `GH_TOKEN`, and starts without `PRIORY_GH_REVIEW`, the
server's token and the webhook secrets. When the daemon lacks `PRIORY_GH_REVIEW`, the task blocks
with `agent reviewer: secret github-review: PRIORY_GH_REVIEW is not set`.

The run is still your Unix user, so it can read your `~/.config/gh` and `~/.ssh` unless a
[sandbox](jailing-a-workflow.md) hides them. A run's start does not yet check that its token cannot
push: `priory check --tokens` asks only when you run it.

## Give staged runs a read-only token

A [staged task](daemon/tools.md#staged-tasks) runs its irreversible step as a trial. With a token
that only reads, a write that the hook misses fails at GitHub.

1. On GitHub, open Settings, Developer settings, Personal access tokens, Fine-grained tokens, and
   generate a token. Choose the resource owner of the factory's repositories and select those
   repositories. Under Repository permissions, set Contents, Issues, Pull requests and Actions to
   Read-only. Metadata is read-only by itself. Leave every other permission at No access. A
   classic token cannot do this: its `repo` scope writes.
2. Add it to the daemon's environment, such as `PRIORY_GH_READ=<the token>`, and restart the
   daemon.
3. Declare it and name it under `[staged]` in `factory.toml`:

   ```toml
   [secrets.github-read]
   env = "PRIORY_GH_READ"
   as = "GH_TOKEN"

   [staged]
   secrets = ["github-read"]
   ```

4. Run `priory check`. It refuses a `[staged]` name the factory does not declare.

The next staged irreversible run gets the token as `GH_TOKEN`, and none of the agent's own
secrets. Its environment holds no `gh` login or SSH agent, and its `.envrc` cannot replace the
token. Only a [sandbox](jailing-a-workflow.md) makes the token the run's only GitHub credential:
without one, the run can still read your `~/.config/gh` and `~/.ssh`, and the daemon's own token
([secrets.md](daemon/secrets.md#a-staged-run)). If the secret has `repos`, a task of another
repository gets no token at all. A token covers
one owner's repositories: a factory of two owners declares two secrets with `repos`. An
organization may hold the token as pending until it approves it, and a pending token reads public
resources only. Priory does not check that the token cannot write.
