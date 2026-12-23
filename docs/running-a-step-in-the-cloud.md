# How to run a step in the cloud

This guide shows how to run one model step of a workflow in a Claude cloud session, so its builds
and tests run on Anthropic's machines instead of your desktop.

## Before you start

- A factory that already runs a workflow with an `open-pr` step on a GitHub repository.
- A Claude subscription. A cloud session does not take an API key.
- The rights to install a GitHub App on the repository and to protect its default branch.
- [cloud.md](daemon/cloud.md), which explains how a cloud run works and what it gives up.
- For [step 4](#4-reach-the-gateway) only: a gateway on port 443.

## 1. Connect Claude to the repository

1. Sign in to Claude Code with your Claude account: `claude auth login`.
2. Install the Claude GitHub App on the repository from claude.ai/code, so a session clones it from
   GitHub. `/web-setup` alone gives a session your `gh` login's access, and Claude Code still uploads
   the clone it starts from: see [Secrets](daemon/cloud.md#secrets) for what that clone holds.
3. Protect the repository's default branch, so a session cannot push to it. A session can push any
   other branch.
4. Check the access by hand from a new clone, since without the App the command uploads every
   branch of the clone it runs in:

   ```sh
   git clone --single-branch https://github.com/owner/name.git access-check && cd access-check
   claude --cloud "Push an empty commit to the branch claude/access-check. Open no pull request."
   ```

   It prints `Created cloud session` and a `View:` link. Wait until
   `git ls-remote origin claude/access-check` prints a commit. A session with no access to the
   repository still starts, from an uploaded copy with no `origin`, and its push fails. Then delete
   the branch, and archive the session on claude.ai/code. Archive a run's session the same way once
   the run ends. A person can still resume a session after its run ends, but its gateway calls then
   fail and tell it that its last run ended.

## 2. Give cloud sessions your instructions and skills

1. If the repository needs tools that a cloud session lacks, add a script to it that installs
   them, such as `scripts/cloud-setup.sh`, and name it in `factory.toml`:

   ```toml
   [repos."owner/name"]
   cloud_setup = "scripts/cloud-setup.sh"
   ```

   Keep secrets out of it: anyone who uses the environment can read it.
2. Print the setup script for the agent that runs in the cloud:

   ```sh
   priory cloud setup-script --agent implementer > cloud-setup.sh
   ```

   It writes the factory's instructions and that agent's skills under `~/.claude`, then runs each
   `cloud_setup` script. It refuses a script over 64 KB.
3. On claude.ai/code, add an environment, and paste the script into its setup script.
4. Make it your default environment: run `/remote-env` in Claude Code and pick it.

Print and paste the script again after the kit or the factory's skills change.

## 3. Mark the step's agent

1. Give the step its own agent, with the cloud harness and no local settings:

   ```markdown
   +++
   description = "Implements one task in a cloud session."
   harness = "claude-cloud"
   +++
   You implement one issue.
   ```

2. Route the step's two outcomes, and keep the human step that approves `open-pr`:

   ```toml
   [[steps]]
   id = "implement"
   decides = "model"
   agent = "cloud-implementer"
   prompt = "Implement the issue and run the tests."
   effect = "reversible"
   timeout = "3h"
   next = { pushed = "approve-pr", failed = "stop" }
   ```

   `effect` is `reversible` or `irreversible`, since a start pushes the task's branch. On a public
   repository, the commits earlier steps made become public at that push, before a person approves
   `open-pr`. Put a human step before the cloud step if a person must see them first.

3. Let Priory trust the folder `claude --cloud` runs in, `cloud/owner/name` under Priory's home,
   since the command shows Claude's trust dialog in a folder it does not trust. Set
   `trust_worktrees = true` in `factory.toml`, and name the repository in a trigger or in `[repos]`.
   A trusted home folder is not enough: Claude reads the trust flag of the folder itself, and running
   plain `claude` there does not set it.
4. Make sure no setup recipe leaves untracked files that the repository does not ignore: a worktree
   with changes starts no session.
5. Opt the repository in, since a start pushes a branch that a person has not approved:

   ```toml
   [repos."owner/name"]
   cloud = true
   ```

   A workflow with `on: push` runs on that push: see [Secrets](daemon/cloud.md#secrets). To change
   how many cloud runs a runner has at once, 4 when unset, or how many sessions one task may start,
   10 when unset, set `max` or `sessions` under `[cloud]`.
6. Run `priory check`. It names any key a cloud agent or step cannot take.

## 4. Reach the gateway

With `[cloud] gateway = true`, a cloud session calls `ask`, `wait` and `result` through the
diocese's gateway. It needs the gateway on port 443 and a key it shares with the gateway. Skip
this step without a gateway.

1. Make a key, and keep it out of every repository:

   ```sh
   openssl rand -hex 16
   ```

2. Set `PRIORY_CLOUD_KEY` to it on the gateway's machine, in the environment of `priory gateway`,
   and restart the gateway. Set it for the daemon of each runner too, so the runner fails a push
   that holds the key.
3. In the cloud environment's settings at claude.ai/code, add the gateway's host to the allowed
   hosts, and add the variable `PRIORY_CLOUD_KEY` with the key. Everyone who uses the environment
   can read it.
4. Give the session the server named `priory` at your `gateway_url`, in one of two ways. The
   setup script of [step 2](#2-give-cloud-sessions-your-instructions-and-skills) does it for you
   once `gateway = true` is set, as step 6 shows.
   - The setup script writes a user-scope server into the session's own `~/.claude.json`. This
     suits a repository that a team shares and that should not hold the file. The setup script
     sees no environment variables, so it writes the `${...}` names, never their values, and keeps
     every other entry of the file. A server written this way was seen to load in a session.
   - Or commit a `.mcp.json` at the root of each repository with `cloud = true`:

   ```json
   {
     "mcpServers": {
       "priory": {
         "type": "http",
         "url": "https://diocese.example/mcp",
         "headers": {
           "Authorization": "Bearer ${PRIORY_CLOUD_KEY}",
           "X-Priory-Session": "${CLAUDE_CODE_REMOTE_SESSION_ID}"
         }
       }
     }
   }
   ```

   Either file holds no secret: Claude Code fills in both variables inside the session.
5. Allow the gateway's tools in the session: the setup script adds `mcp__priory` to
   `permissions.allow` of the session's `~/.claude/settings.json`, and keeps the rules there.
   Without it, each gateway call waits for a person to approve it, often for longer than the run's
   grant lasts.
6. Set `gateway = true` and `gateway_url` under `[cloud]` in `factory.toml`, and run `priory check`.
   Then print the setup script again, as step 2 shows, and paste it into the environment.
7. Start or restart `priory gateway`. It prints a warning at start when the factory sets
   `gateway = true` and its environment has no `PRIORY_CLOUD_KEY`, since every session's call then
   gets `401`. `priory check` cannot see this: the key lives in the gateway's environment, not in
   the factory.

## 5. Check the run

Once a task reaches the cloud step:


- `priory runs` shows the cloud session's id in the `session` column. Its page is
  `https://claude.ai/code/<id>`.
- The session pushes to the `claude/` branch it was given. The prompt names no branch: it gives the
  run's trailer, `Priory-Run: <token>`, which tells Priory which branch is the run's. The last
  commit also carries `Priory-Result: pushed`, so the prompt asks for
  `git commit --trailer 'Priory-Run: <token>' --trailer 'Priory-Result: pushed'`.
- Whoever makes the commits must see that rule. If your step prompt starts a nested worker, pass
  the rule on to it, or Priory finds no branch of the run.
- When the session pushes a commit with `Priory-Result: pushed`, the task moves to `approve-pr`, and
  its result holds the commit. `priory task <id> --json` shows the branch as the run's
  `cloud_branch`.
- A push without `Priory-Result: pushed` is work in progress. `priory task <id> --json` shows its
  commit as the run's `cloud_head`, and the step keeps running.
- Without the gateway, a session that never pushes a commit with both trailers ends `failed` at
  the step's `timeout`. The summary names its last commit, which stays on the task's branch. With
  the gateway, a session that reports `pushed` while Priory finds no branch with its trailer is
  asked once to add it, then ends `failed`.
- Let live cloud runs end before you go back to an older Priory release. A release without
  `Priory-Run` polls only `claude/priory-<task>-<token>`, so it never sees a newer session's push.
- A step that ends `failed` says why in its summary, with the session's link.
- Once the run ends, by its result, a failure or a cancel, or once its grant expires, each gateway
  call of the session gets a tool error that says its last run ended. It tells the session to wait a
  minute and call again if it was just given new work, and else to stop and push nothing more. This
  holds for a session a person resumes later. A wrong key or an unknown session gets `401`.
- Its tokens show as unknown in `priory costs`. Your Claude plan's usage page shows what it used.
