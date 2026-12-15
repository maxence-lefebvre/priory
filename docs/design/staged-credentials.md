# Credentials of a staged run

This page explains why a staged run should hold no GitHub credential that can write, how each
credential its pane holds today could become a read-only one, and what that breaks. It holds the
model, the first code slice with its tests, the slices after it, and the open questions with a
recommendation for each.

Status: partly built. The first slice's `[staged] secrets`, the short list and its settings, the
blocked task and the check of the names are on main ([secrets.md](../daemon/secrets.md#a-staged-run)).
The `--explain` line, the check of MCP servers and the git push and `curl` tests against a local
server are not built.

A [staged task](../daemon/tools.md#staged-tasks) runs its irreversible model step as a trial. The
run's hook reads each command and denies, then records, every call that may write outside the
machine. That record is the preview a person reads before promoting the trigger. The hook's
reading is also the only thing that stops the write. Four review rounds of the change that built
it each found a new shape of command that the reading missed, and its own known limits list
script files, scripts read from stdin, programs in other languages and recipe runners as out of
reach. A wall that does not depend on reading commands is the credential: a call that the hook
misses should still fail at GitHub, because the run holds no token that can write.

This note narrows [Credentials per agent](agent-credentials.md) and [Sandboxes](sandboxes.md) to
staged runs. It reuses their models and adds only what a staged run needs.

## What existed when this note was written

- A staged task's irreversible model step gets the same environment as a real run, plus
  `PRIORY_STAGED=1` (`start` in `crates/priory-core/src/daemon/starts.rs`). Nothing about
  credentials changes.
- The hook calls `staged::writes` and sends each call it lists to the daemon when `PRIORY_STAGED`
  is set (`crates/priory/src/main.rs:6167`). `staged::writes` is
  `crates/priory-factory/src/staged.rs:234`. That file is 1,676 lines, with 10 test functions that
  hold 241 test cases.
- [Staged tasks in tools.md](../daemon/tools.md#staged-tasks) lists 9 known limits. Each is a
  write the hook cannot see in a command's words.
- Every run loses the daemon's own secret variables and the `env` of every declared secret (`launch`
  in `crates/priory-core/src/daemon/launches.rs`, [secrets.md](../daemon/secrets.md)). A declared
  secret reaches a run under its `as` name, such as `GH_TOKEN`, through a file the pane reads and
  removes. An agent with no `secrets` key keeps the rest of the daemon's environment, its `GH_TOKEN`
  included.
- The `push = false` short list, the empty `GH_CONFIG_DIR`, the unset `SSH_AUTH_SOCK` and the git
  rewrite of [A reviewer token that cannot
  push](agent-credentials.md#a-reviewer-token-that-cannot-push) are designed and not built. So is
  the probe of what a token can do (that note's open question 7).
- A jailed run keeps 7 of the daemon's variables, the ones its sandbox names and Priory's own
  (`crates/priory-runtime/src/jail.rs:23`). The jail hides `/home`, `/root`, `/tmp` and
  `/run/user` (`jail.rs:34`), and shares the network ([sandboxes.md](sandboxes.md#what-the-jail-does-not-stop)).
- The intake can read GitHub with an installation token of a GitHub App, which expires after an
  hour and which it rotates ([github-polling.md](../intake/github-polling.md)).

### What a staged pane holds on one runner

These rows come from one runner on 2026-12-08, read by the commands in the last column. No command
prints a value: `gh auth status` masks the token, and the others print names and settings.

| Channel | On that runner | Writes to GitHub | Command |
| ------- | -------------- | ---------------- | ------- |
| `GH_TOKEN` in the environment | set, a classic token with the `repo` scope; the repository reports `push` and `admin` for it | yes | `gh auth status`, `gh api repos/OWNER/NAME --jq .permissions` |
| `gh`'s stored login | `gh auth status` says the login comes from `GH_TOKEN` | through the token above | `gh auth status` |
| git's credential helper | `~/.gitconfig` names `gh auth git-credential` for `github.com` and `gist.github.com` | yes, it hands git the token above | `git config --show-origin --get-regexp credential` |
| SSH agent | `SSH_AUTH_SOCK` is set, the agent holds no key, and `insteadOf` rewrites `git@github.com:` to HTTPS | no on that runner, yes on a runner whose agent holds a key | `ssh-add -l`, `git config --get-regexp '^url\.'` |
| MCP servers | none but Priory's own | Priory's tools act through the daemon, whose `gh` can write | `claude mcp list` |
| the daemon's socket | bound into every run | a line written to it is a call no hook reads | [guard.md](../daemon/guard.md#how-a-command-is-read) |

So on that runner, two channels that share one token write to GitHub, a third does on a runner
with a loaded key, and the socket stays open whatever the run holds.

## The model

### A staged run holds a read token, never none

"No token" is the wrong goal. A staged run reads the real event: it fetches a private repository,
runs `gh pr view` and `gh pr diff`, and reads issues and checks. Without a token, every read of a
private repository fails, and public reads hit the anonymous rate limit of 60 requests an hour.
The goal is a token that reads the task's repository and can write nothing.

`factory.toml` names the secret that staged runs get, from the secrets it already declares:

```toml
[secrets.github-read]
env = "PRIORY_GH_READ"
as = "GH_TOKEN"

[staged]
secrets = ["github-read"]   # every staged irreversible run gets these, and only these
```

At a staged irreversible step, the daemon gives the run `[staged] secrets` in place of the agent's
own `secrets`, through the same file handoff. It also starts the run as a `push = false` run, with
the short list and the settings of [A reviewer token that cannot
push](agent-credentials.md#a-reviewer-token-that-cannot-push). That gives each channel its swap:

| Channel | Today | In a staged run |
| ------- | ----- | --------------- |
| `GH_TOKEN` | the daemon's, which can write | the `[staged]` secret, which reads |
| `gh`'s stored login | the person's | none: `GH_CONFIG_DIR` is an empty folder |
| git's credential helper | the person's `~/.gitconfig` | `gh` as the helper through `GIT_CONFIG_COUNT`, so git sends the read token |
| SSH agent | the person's | none: `SSH_AUTH_SOCK` is unset, and the rewrite sends `git@github.com:` over HTTPS |
| `GIT_TERMINAL_PROMPT` | unset | `0`, so a refused push fails instead of asking |
| other variables | the daemon's, minus its secrets | the short list only |
| MCP servers | the agent's | only servers `factory.toml` declares read-only, as for a `push = false` agent |

A missing `[staged] secrets` value blocks the task with the reason
[secrets.md](../daemon/secrets.md#how-the-value-reaches-the-run) gives, such as `staged: secret
github-read: PRIORY_GH_READ is not set`. It never falls back to the daemon's token. A factory with
no `[staged]` table keeps today's behaviour, and `priory check --explain` says `staged runs hold
the person's own credentials`.

### Two kinds of read token

- **A fine-grained personal token.** A person creates it with Contents, Issues, Pull requests,
  Actions and Metadata set to read, for the repositories of one resource owner
  ([GitHub's docs](https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/managing-your-personal-access-tokens#creating-a-fine-grained-personal-access-token)).
  It needs no app. Its permissions are the person's choice, so "read only" is a claim until a
  probe checks it. It covers one owner, so a factory of two owners declares two secrets with
  `repos`. An organization may hold it as pending until it approves it, and a pending token reads
  public resources only.
- **The GitHub App's installation token, minted read-only.** The create call takes `repositories`
  and `permissions`, and the token can hold less than the app does
  ([GitHub's docs](https://docs.github.com/en/rest/apps/apps#create-an-installation-access-token-for-an-app)).
  So Priory can mint, at the run's start, a token for the task's repository with every permission
  at `read`. Priory sets the permissions itself, so the token needs no probe. It expires after an
  hour, so a run longer than that loses its reads, and the daemon must mint it, which needs the
  app's private key on the runner.

A classic token cannot be read-only for a private repository: its `repo` scope writes. `priory
check` cannot tell a classic token from a fine-grained one by its variable, so the probe or the
minted token is what makes the claim true.

### What breaks

- **Reads outside the token.** A fine-grained token covers one owner's repositories, plus read
  access to every public repository. A step that reads a private repository of another owner
  fails. `gh` commands that need `read:org`, such as listing a team's members, fail unless the
  token holds the organization's Members read permission.
- **A long run with an installation token.** Reads fail with `401` after an hour. The daemon
  could rewrite the secret file mid-run, but the run's process already holds the old value.
  Recommendation below: the fine-grained token first.
- **The harness's own login.** The short list keeps what the harness needs to sign in to the
  model. Nothing here touches it.
- **Codex.** It gets the same environment, and its `shell_environment_policy` decides what its
  commands see, as [secrets.md](../daemon/secrets.md#how-the-value-reaches-the-run) says.
- **The preview.** A write the hook misses now fails at GitHub with `403` instead of going
  through. The run sees an error a real run would not, and may change course. The preview still
  lists only what the hook recorded, so the hook stays the record of intent.
- **Other services.** The token covers GitHub. A publish to npm, crates.io, a container registry or
  any other service uses that service's own credential, which this note does not touch.

### What still gets through

- **The person's files.** Without a jail, the run can read `~/.config/gh/hosts.yml`, `~/.ssh` and
  any token file in the person's home. The empty `GH_CONFIG_DIR` stops `gh` from using them by
  itself, not an agent that goes looking. Only the [jail](sandboxes.md) hides them.
- **The daemon's socket.** Priory's own write tools reach GitHub through the daemon, which holds
  the daemon's token. The hook denies them by name, and a raw line written to the socket gets
  through until [sandboxes.md](sandboxes.md#later-slices)'s socket per run.
- **The network.** The run reaches any host. A proxy that allows only `GET` and `HEAD` to
  `api.github.com` would need to read inside TLS, since a `CONNECT` proxy sees only the host. So
  the network allowlist of the sandboxes note can limit hosts, not methods, and the read token is
  what limits methods.

### The parser after this

The hook keeps every rule, since its record is the preview. With a read token, the rules that
only stop a write to GitHub become a second line of defence: a call they miss fails at GitHub.

| Rules of [Staged tasks in tools.md](../daemon/tools.md#staged-tasks) | After this note |
| -------------------------------------------------------------------- | --------------- |
| `gh` reads, `gh api` with no method other than GET and no field, GraphQL with no `mutation` | second line: GitHub refuses the write |
| `hub` reads | second line |
| git built-ins that send nothing, `push --dry-run`, aliases, `-c`, `GIT_*` and the credential options | second line for a push to GitHub. The `-c`, alias, editor and pager rules that stop git running a command stay needed, since that command runs on the machine |
| HTTP calls with no body and no method other than GET or HEAD, to GitHub hosts | second line |
| HTTP calls to any other host | still the wall |
| `npm`, `pnpm`, `yarn`, `cargo`, `docker`, `podman`, `twine` and `gem` publishing | still the wall, for each service's own credential |
| `ssh`, `scp` and `rsync` with a remote operand | still the wall for a host other than GitHub. With `SSH_AUTH_SOCK` unset and no jail, a key file in `~/.ssh` can still sign |
| writes to a git path | still needed: a hook there runs code at the next git call |
| Priory's own MCP tools that act beyond the run, and other servers' tools by name | still needed: they write through the daemon or the server's credential |

So the reading the four review rounds kept extending, the `gh`, `gh api`, git push and GitHub
HTTP rules, stops being the only thing between a trial and a write to GitHub.

## The first slice: staged runs start from the short list with a read token

Partly built: items 1, 2, 3 and 5, and the check of undeclared names in item 4.

1. `[staged] secrets` in `factory.toml`, in the schema and the JSON Schema. Each name must be a
   declared secret.
2. At a staged irreversible step, the daemon starts the run with the `push = false` environment of
   [agent-credentials.md](agent-credentials.md#a-reviewer-token-that-cannot-push): the short list,
   `[staged] secrets` in place of the agent's own, an empty `GH_CONFIG_DIR`, no `SSH_AUTH_SOCK`,
   the `GIT_CONFIG_COUNT` rewrite and helper, and `GIT_TERMINAL_PROMPT=0`. This slice builds that
   environment once, for both notes.
3. A missing value blocks the task with the secret's name and variable. No fallback.
4. `priory check` refuses a `[staged] secrets` name that is not declared, and a staged trigger in
   a factory whose staged runs would hold an agent's MCP server not declared read-only.
   `--explain` prints what staged runs hold.
5. [tools.md](../daemon/tools.md#staged-tasks), [factory.md](../reference/factory.md) and
   [secrets.md](../daemon/secrets.md) say it.

Tests, through the CLI and a fake harness that prints its environment and runs commands, with a
local HTTP server as GitHub, as the agent-credentials slice plans:

- A staged irreversible run sees `GH_TOKEN` with the value of `PRIORY_GH_READ`, an empty
  `GH_CONFIG_DIR`, no `SSH_AUTH_SOCK`, and not the daemon's `GH_TOKEN` or an unrelated variable.
- The same agent at the same step of a task that is not staged keeps today's environment.
- `git push` to a remote on the local server, which refuses the read token, fails without a
  prompt, and the server saw the read token and no other.
- A script file that runs `curl -X POST` against the local server, which the hook lets through,
  reaches the server with the read token, and the server refuses it.
- A missing `PRIORY_GH_READ` blocks the task, and the reason holds no value.
- Each check rule fails with its file and line, and every starter in `examples/` still passes.

## Later slices

1. Not built. A minted installation token: `[staged] github_app` mints, at each staged run's start,
   a token for the task's repository with every permission at `read`. It needs the app's key on
   the runner and a run shorter than an hour, or a refresh through a credential helper that asks
   the daemon.
2. Not built. The probe of [agent-credentials.md](agent-credentials.md)'s open question 7, run on
   the `[staged]` secret before the first staged run of each repository. A token that can write
   blocks the task.
3. Not built. A jail for every staged run, where the runner can start one, so the person's home is
   hidden. It reuses the [sandbox](sandboxes.md) with no extra paths.
4. Not built. The network allowlist and the socket per run, as
   [sandboxes.md](sandboxes.md#later-slices) plans them. Each refused host joins the preview.
5. Not built. A `403` from GitHub in a staged run joins the preview as `refused by GitHub`, so a
   write the hook missed still shows. It needs the hook's `PostToolUse` output or the proxy of
   slice 4 to see the answer.

## Open questions

1. **Every run of a staged task, or only its irreversible step?** Only the irreversible step sets
   `PRIORY_STAGED` today, and an earlier step may push the task's own branch. Recommendation: the
   irreversible step in the first slice, since that is where the hook denies by default. Measure
   whether any earlier step of a staged task writes to GitHub before widening it.
2. **A factory key or a trigger key?** A trigger could name its own read secret. Recommendation:
   `[staged]` in `factory.toml`, since one read token per owner serves every trigger, and a
   trigger can gain the key when two triggers need different tokens.
3. **A fine-grained token or the app's token first?** The app's token needs no probe, since Priory
   sets its permissions. It also needs the app's key on every runner, and it expires after an
   hour. Recommendation: the fine-grained token first, since a person can create it today and the
   short list closes the other channels. Add the minted token where an app already runs the
   intake.
4. **Should the hook's GitHub rules go once the probe exists?** They feed the preview, and a call
   they let through as a read is never shown. Recommendation: keep them. Stop adding rules for
   new GitHub write shapes, and let GitHub's refusal catch those.

## Recommendation

Build the first slice with a fine-grained read token: `[staged] secrets` and the `push = false`
environment, shared with [agent-credentials.md](agent-credentials.md). It needs no app setup, and
it turns a missed GitHub write from a write into a refusal. Then build the probe (later slice 2),
so the token's claim holds, and the jail (later slice 3), so the person's home stops leaking a
token the short list removed.
