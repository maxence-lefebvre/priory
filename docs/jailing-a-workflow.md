# How to jail a workflow's agents

This guide shows how to start a workflow's agents in a bubblewrap jail. They see their worktree and
the paths you name, and not the rest of your files or the daemon's variables.

## Before you start

- A factory that already runs on a Linux machine.
- The rights to install a package on each runner.
- [sandboxes.md](daemon/sandboxes.md), which explains what a jailed run sees and keeps.

## 1. Install bubblewrap on each runner

1. Install the `bubblewrap` package, which provides `bwrap`:

   ```sh
   sudo apt-get install bubblewrap     # Debian and Ubuntu
   sudo dnf install bubblewrap         # Fedora
   nix profile add nixpkgs#bubblewrap  # Nix
   ```

2. Check that it can start a jail as your user:

   ```sh
   bwrap --ro-bind / / true && echo ok
   ```

   If it prints `setting up uid map: Permission denied` or a similar error, the distribution
   restricts unprivileged user namespaces. On Ubuntu 24.04 and later, AppArmor does: the
   `bubblewrap` package's AppArmor profile allows `/usr/bin/bwrap`, so use that binary and not one
   from elsewhere. On other systems, check that `sysctl kernel.unprivileged_userns_clone` is 1.

A runner without bubblewrap still runs every task of an unjailed workflow. It blocks each jailed
task, and you can give one to another runner with `priory give`.

## 2. Declare a sandbox

1. Add a sandbox to `factory.toml`. Name each folder the agents need beyond the worktree, and each
   variable of the daemon they keep:

   ```toml
   [sandboxes.jail]
   kind = "bwrap"
   read = ["~/.cargo", "~/.rustup", "~/.gitconfig"]
   write = ["~/.cache/sccache"]
   env = ["RUSTC_WRAPPER", "SCCACHE_DIR"]
   ```

   Your home is empty in the jail, so a tool installed under it needs its folder in `read`, and a
   commit needs `~/.gitconfig` for your name and email. A build cache goes in `write`. The keys are
   in [`[sandboxes.<name>]`](reference/factory.md#sandboxesname).

2. Turn it on in the workflow:

   ```toml
   # workflows/implement.toml
   sandbox = "jail"
   ```

3. Run the factory's checks:

   ```sh
   priory check
   priory check --explain
   ```

   `priory check` refuses a jailed workflow on a machine without `bwrap`. `--explain` prints a
   table of each workflow, its sandbox and its binds.

## 3. Restart the daemon

Restart the daemon, which checks once at start that it can jail.

## 4. Check a run

Once a task of the workflow runs, `priory runs` shows `jail` in the run's last column. Watch the
agent with `priory attach` or `priory screen` as for any run.

If the task blocks with `this runner cannot start bubblewrap`, fix the error it names, restart the
daemon and resume the task with `priory resume <task>`.

If the agent fails on a missing file or command, add its folder to `read` or `write`, or its
variable to `env`, and resume the task.

## 5. Limit the network

A jailed run reaches any host until its sandbox sets `network`.

1. Upgrade every runner to a release that knows `network`. An older runner refuses the factory and
   keeps its last good one, whose sandbox has no list, so its runs keep the full network.

2. Add the hosts the agents need to the sandbox. Start from the lists below, one per tool the
   workflow's steps run:

   ```toml
   [sandboxes.jail]
   kind = "bwrap"
   network = ["api.anthropic.com", "github.com", "api.github.com"]
   ```

   | Tool | Hosts |
   | ---- | ----- |
   | Claude Code | `api.anthropic.com` |
   | git, over HTTPS | `github.com` |
   | gh | `api.github.com` |
   | cargo | `index.crates.io`, `static.crates.io` |
   | pnpm, and corepack's download of it | `registry.npmjs.org` |

   These lists were measured with Claude Code 2.1.358, git 2.56, cargo 1.97 and pnpm 10.12
   through corepack. Claude Code also tries `downloads.claude.ai` for its updates,
   `mcp-proxy.anthropic.com` for connectors and a telemetry host. It answers without them, so list
   them only if you want those.

3. Run `priory check`. It refuses an address, a port outside 1 to 65535 and `*.` before a
   top-level domain. `priory check --explain` shows each sandbox's list in its `network` column.

   The daemon reloads the factory, so the next run starts with the list. A run that started before
   keeps the network it started with until it ends. A kept process stops at its task's next wake,
   and a new run starts with the list.

4. When a run fails on a host it could not reach, read its task:

   ```sh
   priory task <task>
   ```

   Each refused host shows once per run, with why and the command that asked:

   ```text
   sandbox refused static.crates.io:443 for run 12: not in the sandbox's network list, asked by cargo fetch
   ```

   Add the host to `network` and resume the task with `priory resume <task>`.

A git remote over SSH does not work in a jail with a list: use its `https` address. `nix develop`,
and a `.envrc` that uses a flake, do not work in it either, since the Nix daemon's socket is out of
reach. A host on your own network, such as a private registry, is refused even when listed, since
the proxy allows public addresses only. [sandboxes.md](daemon/sandboxes.md#what-a-jailed-run-reaches)
says what the list stops and what it cannot stop.
