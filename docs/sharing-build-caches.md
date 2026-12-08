# How to share build caches between runs

This guide shows how to give a runner's agents a build cache, such as sccache or a Nix binary
cache. Each task builds in its own worktree and starts with an empty build folder, and a cache saves
that time.

## Before you start

- A factory that already runs on the machine.
- A daemon started as [How to run Priory as services](running-as-services.md) describes.

Priory does not install, start or configure a cache: a cache belongs to the machine, as R11.2 of the
[PRD](prd.md) says. Do every step below once on each runner, and every run there uses the cache.
The factory folder stays the same on every machine.

## 1. Install the cache tool

Install it on the machine, such as `cargo install sccache` or `nix profile add nixpkgs#sccache`.

## 2. Point runs at the cache

A model step's agent runs in a tmux pane and takes the tmux server's environment. When no server
runs on its socket, the daemon starts one with its own environment. A code step's `run` command
takes the daemon's environment directly. So a variable you set for the daemon reaches every run on
that machine. Priory adds only its own variables, such as `PRIORY_HOME`, `PRIORY_SESSION` and `PRIORY_FACTORY`. It
adds no cache variable, and no file in the factory sets one.

### sccache

Add the cache's variables to the daemon's environment file, `~/.config/priory/env`:

```sh
RUSTC_WRAPPER=/home/me/.cargo/bin/sccache
SCCACHE_DIR=/home/me/.cache/sccache
SCCACHE_CACHE_SIZE=20G
```

Use the absolute path in `RUSTC_WRAPPER`. The service's `PATH` may not reach the tool.

### A Nix binary cache

Set `substituters` and `trusted-public-keys` in the machine's Nix configuration, `/etc/nix/nix.conf`
or `~/.config/nix/nix.conf`. Nix fetches from the cache itself, so the daemon's environment needs
nothing.

### Where each setting goes

| What | Where you set it | Example |
| ---- | ---------------- | ------- |
| sccache on this machine | `~/.config/priory/env` | `RUSTC_WRAPPER`, `SCCACHE_DIR`, `SCCACHE_CACHE_SIZE` |
| A shared sccache store, such as S3 or Redis | `~/.config/priory/env`, with its credentials | `SCCACHE_BUCKET`, `SCCACHE_REDIS_ENDPOINT` |
| A Nix binary cache | `nix.conf` on the machine | `substituters`, `trusted-public-keys` |
| A cache's credentials | The machine only, never the factory folder | `~/.aws/credentials`, Nix's `netrc-file` |

## 3. Restart the daemon

Restart it so it reads the file:

```sh
systemctl --user restart priory-daemon
```

Runs that started before the restart keep their old environment.

## 4. Check that runs use it

Look at the tmux server's environment, with the daemon's `TMUX_TMPDIR` if it sets one:

```sh
tmux show-environment -g RUSTC_WRAPPER
```

It prints the variable. A server that was running before the daemon started keeps its own
environment, and prints `unknown variable`. Set the variable there for the panes started after it:

```sh
tmux set-environment -g RUSTC_WRAPPER /home/me/.cargo/bin/sccache
```

After a task builds, `sccache --show-stats` shows the cache hits.

## What to expect

- Dependencies hit the cache across tasks. The repository's own crates mostly do not, since each
  worktree has its own path, and Cargo's incremental builds are never cached.
- Every agent on the machine can read the daemon's variables. Give a shared cache a credential that
  can only reach that cache.
- The factory folder is in git and every runner reads it. Keep cache settings and credentials out
  of it.
