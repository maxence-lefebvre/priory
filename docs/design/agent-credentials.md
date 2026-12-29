# Credentials per agent

This page explains how an agent could name the secrets it gets, how Priory could set them in that
run's environment only, and how `priory check` could prove that no review agent holds a token that
can push. It holds the model of what is not built yet, the slices after it, and the open questions
with a recommendation for each.

Status: partly built. Part of the first slice, and later slices 3, 4 and 5, are on main
([secrets.md](../daemon/secrets.md)): `[secrets.<name>]`, `secrets` on an agent and on a step, the
check rules that need no probe, the `--explain` table, the scrub, the file handoff, a secret per
repository and `priory check --tokens`. `push`, the short list for a `push = false` agent, the
token's probe at a run's start, the `review` starter's `push = false` agents and later slices 1 and
2 are not built, since no probe is shown to work on real tokens yet (open question 7).

The idea comes from a read of other agent factories on 2026-11-22. [OpenHands' software factory
guide](https://docs.openhands.dev/openhands/usage/use-cases/software-factory) gives triage,
developer and reviewer three fine-grained tokens, so the reviewer "cannot push code". [Devin's
security profiles](https://docs.devin.ai/product-guides/security-profiles) bind network, MCP and git
limits to an automation. [Codex](https://developers.openai.com/codex/cloud/environments) removes
secrets before the agent phase.

The PRD lists the risk and no mitigation: "Agents run with the user's credentials"
([prd.md](../prd.md#risks)).

## The model

### A secret has a name, and the factory never holds its value

Built: [secrets.md](../daemon/secrets.md#a-declared-secret) describes `[secrets.<name>]` and an
agent's `secrets`. Not built: `push`. On a secret, `push = true` or `push = false` is a declaration
a person makes when they create the token. The daemon checks it against GitHub before a review
agent's run starts. On an agent, `push = false` says the agent must never hold a token that can
push:

```toml
[secrets.github-review]
env = "PRIORY_GH_REVIEW"
as = "GH_TOKEN"
push = false                 # a person's statement: this token cannot push or merge
```

```toml
harness = "claude-code"
secrets = ["github-review"]
push = false                 # this agent must never hold a token that can push
```

### In that run's environment only

Built: [secrets.md](../daemon/secrets.md#how-the-value-reaches-the-run) describes the file handoff,
the unset list and the redaction. A `push = false` agent keeps none of the daemon's environment, as
the next section says.

### A reviewer token that cannot push

"Cannot push" is narrower than "cannot write". The `review` starter's reviewer writes a pending
review, so its token writes pull request reviews. What it must not do is change code: push a
branch, merge, or write a file through the API.

An agent with `push = false` does not inherit the daemon's environment at all. Its run starts
from a short list, `PATH`, `LANG`, `TERM`, `HOME`, Priory's own variables and what the harness
needs to sign in, plus its named secrets. So a token under a name the factory never declared does
not reach it. The run also gets:

| Setting | Why |
| ------- | --- |
| `GH_TOKEN` from its secret, or unset when it names none | `gh` prefers it over the person's stored login. An agent that needs no GitHub access gets none |
| `GH_CONFIG_DIR` set to an empty folder | `gh` finds no stored login to fall back on |
| `SSH_AUTH_SOCK` unset | git finds no agent that holds the person's keys |
| `GIT_CONFIG_COUNT` pairs that rewrite `git@github.com:` to `https://github.com/` and name `gh` as the credential helper | a push authenticates with the run's token, and GitHub refuses it |
| `GIT_TERMINAL_PROMPT=0` | a refused push fails instead of asking |

A person's `push = false` on a secret is a claim. The daemon checks it before it trusts it. When
a `push = false` run starts, the daemon probes GitHub, with the run's token, for what the token
may do in the task's repository. It starts the run only when the probe shows the token cannot
push. A token that can push, and a probe the daemon cannot read, both block the task:
`agent reviewer: secret github-review can push to owner/name, and the agent has push = false`.
Unknown is never safe. The answer is kept for an hour per token and repository, by the token's
hash.

The probe is not chosen yet, and the slice may not claim this proof until one is shown to work.
The repository's `permissions` field may describe the person and not the token. A write request
that cannot succeed, such as creating a ref at a commit that does not exist, may answer
differently with and without the right to push, and changes nothing either way. Before the slice
builds the check, it runs the candidate against a real token of each kind it supports, a
fine-grained personal token and a GitHub App token, with and without the right to push, and
records the answers in this note. A kind with no working probe is refused for a `push = false`
agent. See open question 7.

One limit remains, and it is why this is a default and not a wall. The run is still the person's
Unix user. It can read `~/.ssh` and `~/.config/gh/hosts.yml`, and an agent that goes looking will
find them. The claim is exact: a review agent's environment holds no token that can push, and its
git and `gh` do not use the person's login. Later slice 2 makes it a wall.

### What `priory check` proves

Built: the rules for an undeclared secret, a secret with no `env` or `as`, and two secrets under one
`as` ([secrets.md](../daemon/secrets.md#one-repositorys-secret)). Not built, since they need
`push`, `priory check` refuses, with file and line:

- a `push = false` agent that names a secret with `push = true`:
  `agents/reviewer/agent.md:5: agent reviewer has push = false and names secret github-write, which can push`;
- a `push = false` agent with `mcpServers`, since an MCP server holds credentials the factory
  cannot see, unless each server is declared read-only in `factory.toml`, as
  [consult.md](consult.md) describes;
- an agent without `push = false` on a workflow that a `pull_request.review_requested` trigger
  starts, or at a step whose `effect` is `read`: the factory says the work changes no code, so its
  agent must not be able to;
- a `push = false` agent at a step whose `guard.allow` holds `git-push-default`,
  `git-push-force` or `gh-pr-merge`.

The `priory check --explain` table gains `push`. No row with `push = false` lists a secret declared
to push.

So the proof has two halves. `priory check` proves it for the files: no review agent names a
token declared to push, or keeps a variable or an MCP server that could hide one. The check at a
run's start proves it for the token itself. Neither sees the files in the person's home, and the
table says so under it.

## The first slice: named secrets, the scrub, the check and the token's proof

Built without `push`: the secrets, the check rules that need no probe, the run's environment without
the short list, the blocked task for a missing secret, and the docs
([secrets.md](../daemon/secrets.md), [How to give an agent its own token](../giving-an-agent-its-own-token.md)).
Not built:

1. `push` on a secret and on an agent, in the schema and the JSON Schemas.
2. The check rules above that need `push`, and `push` in the `--explain` table.
3. The short list and settings for a `push = false` run.
4. The probe at the start of a `push = false` run, once it is shown to work on real tokens, and
   the blocked task when the token can push or the answer is unknown.
5. The `review` starter declares `github-review`, and its two agents set `push = false`.
6. A how-to guide, "How to give a review agent a token that cannot push".

Tests, through the CLI and a run that prints its environment, as the runtime tests start a fake
harness. GitHub is a local HTTP server, the network's stand-in:

- A run of a `push = false` agent does not see an unrelated variable of the daemon, such as an
  undeclared `OTHER_GH_TOKEN`, and still starts its harness.
- A run of a `push = false` agent has an empty `GH_CONFIG_DIR`, no `SSH_AUTH_SOCK`, and
  `git config --get-regexp '^url\.'` shows the rewrite. Its `git push` to a remote on the local
  HTTP server, which refuses the review token, fails, and the server saw that token and no other.
- When the local server says the token can push, the `push = false` run does not start and the
  task blocks with the message above. The same when the server answers `500`, and when it is
  down.
- A second run within the hour asks the server nothing, and a run after it asks again.
- Each new check rule fails with its line: a `push = false` agent with a pushing secret, with an
  undeclared MCP server, on a step that allows `git-push-default`, and a review-request workflow
  whose agent lacks `push = false`.
- `priory check` passes on every starter in `examples/`.

## Later slices

1. Not built. A check of an MCP server's own credential, where the service has a request that shows
   what it can do.
2. Not built. Network policy, and with it the wall. On a systemd host, a run starts in its own scope
   ([room.md](../daemon/room.md#agents-slice)). An agent gains `network`, a list of hosts. The
   run reaches the network only through a local proxy that allows those hosts, and the same change
   hides the person's `~/.ssh` and `gh` login from a `push = false` run. See open question 2. A
   jailed run gets this wall from its sandbox's `network`
   ([sandboxes.md](../daemon/sandboxes.md#what-a-jailed-run-reaches)): the jail has no network, so
   the proxy is a limit and not a request. An unjailed run still has none.
3. Built. `priory check --tokens`
   ([secrets.md](../daemon/secrets.md#what-a-token-may-do)).
4. Built. Secrets for a step's `record` command and a `run` action
   ([secrets.md](../daemon/secrets.md#how-the-value-reaches-the-run)).
5. Built. A secret per repository
   ([secrets.md](../daemon/secrets.md#one-repositorys-secret)).

## Open questions

1. **How is a review agent identified?** By its workflow's name, by a `role`, or by `push = false`.
   A name is a convention nothing checks. A role invents a concept the PRD does not have.
   Recommendation: `push = false` on the agent, plus the rule that review-request workflows and
   `read` steps require it. The property is stated where it is enforced.
2. **What enforces the network policy?** systemd's `IPAddressAllow` works on addresses, not names,
   and a user manager may not be allowed to load its filter. A proxy named in `HTTPS_PROXY` is a
   request, not a limit. A mount namespace through `bwrap` or systemd's `PrivateTmp` and
   `InaccessiblePaths` can hide the person's credentials, and needs testing under a user manager.
   Recommendation: write a second design note after a spike that answers two things on the
   author's machines: whether a user scope can deny all addresses but the loopback, and whether
   it can hide two paths. Do not ship a policy that only the well-behaved agent obeys.
3. **Should every run lose the whole daemon environment?** A short list is safer than the unset
   list. It also breaks factories that rely on `CLAUDE_CODE_USE_BEDROCK` or a proxy setting.
   Recommendation: the short list for `push = false` agents only, where the proof needs it, and
   no way to add a name to it in the first slice. A variable such an agent needs is a declared
   secret, which the probe covers. Other agents keep the unset list until a factory
   asks for more.
4. **Does an implementer need a pushing token at all?** `open-pr` pushes from the daemon. An
   agent that only commits could run with `push = false`, and fixes after a review would need a
   code step that pushes. Recommendation: not in this note. Measure first how many starter steps
   push from the agent, with the guard's records.
5. **Where does the value come from besides the environment?** A password manager command, such
   as `op read`, keeps the value out of a file. Recommendation: `env` only in the first slice.
   Add `command = [...]` when a person asks, run at each start with its output never logged.
6. **Should Priory warn about a factory with no `[secrets]`?** Every factory today has none.
   Recommendation: no warning from `priory check`. The `--explain` table prints `the person's own
   credentials` for an agent with no `secrets`, which is the honest state.
7. **Which request proves what a token can do?** Unknown until tried. Recommendation: try the
   write request that cannot succeed first, against a scratch repository. If no request tells
   the two cases apart for a kind of token, support only the kinds where one does, and say so in
   the how-to guide. Do not fall back to trusting the declaration.
