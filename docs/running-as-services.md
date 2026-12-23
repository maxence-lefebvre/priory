# How to run Priory as services

This guide shows how to keep the intake and the daemon running as systemd user services on Linux,
from a first install to an upgrade.

## Before you start

- A Linux machine with systemd, and a clone of the repository.
- A factory that `priory check` accepts.
- `claude`, `git`, `gh` and `tmux` installed, and `gh` logged in as the user the services run as.
- Tailscale, if you want the web view on a phone ([step 5](#5-serve-the-web-view-over-https)).

## 1. Install the units

`contrib/systemd/` holds two user units: `priory-daemon.service` runs `priory daemon` and
`priory-intake.service` runs `priory intake`. Both restart 5 seconds after a failure. Keep that
restart: the daemon ends when another writer holds its state too long, and only a start recovers
what it left running. They share one environment file, `~/.config/priory/env`, so you set the
factory folder and state paths once. Each unit starts only once that file exists.

Install the binary where the units look, `~/.cargo/bin/priory`. Then install the units, from your
clone:

```sh
cargo install --path crates/priory
mkdir -p ~/.config/systemd/user
cp contrib/systemd/*.service ~/.config/systemd/user/
systemctl --user daemon-reload
```

If home-manager, a package or a dotfiles tool already links the units into
`~/.config/systemd/user/`, skip the `cp`. Point `ExecStart` at the `priory` it installs, as
[Installing a release](installing-a-release.md) says.

## 2. Pick a state folder

Give the factory a state folder of its own, so its clones, worktrees and databases stay apart from
any other factory on the machine. Create it now, since systemd creates no folder:
`mkdir -p ~/.local/state/priory-acme`.

## 3. Write the environment file

`~/.config/priory/env` holds one `NAME=value` per line, with no quotes and no `export`. Systemd
reads each value literally and expands neither `~` nor `$PATH`, so write every path in full:

```sh
PRIORY_FACTORY=/home/me/factory
PRIORY_HOME=/home/me/.local/state/priory-acme
PRIORY_DB=/home/me/.local/state/priory-acme/priory.db
HERDR_BUS_DB=/home/me/.local/state/priory-acme/bus.db
PATH=/home/me/.local/bin:/home/me/.cargo/bin:/usr/local/bin:/usr/bin:/bin
PRIORY_TOKEN=<the web view's token>
```

- `PRIORY_HOME` holds the clones and worktrees (see [Priory home](daemon/home.md)). `PRIORY_DB`
  is the state database and `HERDR_BUS_DB` the message bus.
- User services skip your shell profile, so `PATH` is all they get. It must reach `claude`, `git`,
  `gh` and `tmux`. Print the folder of each with `dirname "$(command -v claude)"` and so on, and
  list every one.
- Keep secrets, such as `PRIORY_TOKEN` and the variables your factory's `token_env` and secrets
  name, in this file only. Never put them in a unit or in `factory.toml`.

Each unit has `ConditionPathExists` on this file. Until the file exists, a home-manager or package
switch that links the units starts neither the daemon nor the intake. So write it when you are
ready for them to run, then make it readable by you alone: `chmod 600 ~/.config/priory/env`.

Export the same `PRIORY_FACTORY`, `PRIORY_HOME`, `PRIORY_DB` and `HERDR_BUS_DB` in your shell
too, so `priory tasks`, `priory inbox` and the other commands read the services' state. Every
command that takes a factory folder reads `PRIORY_FACTORY` when you leave the folder out (see
[the `priory` commands](reference/cli.md)).

Check that the services see the same `PATH`:

```sh
env -i $(grep -v '^PRIORY_TOKEN=' ~/.config/priory/env | xargs) sh -c 'command -v claude git gh tmux'
```

It prints four paths. A missing line names the tool to add to `PATH`.

## 4. Trust the worktrees folder in Claude Code

Claude Code asks whether to trust a folder on its first run there, and Priory never answers that
dialog. Which trusted folder covers a worktree depends on the Claude Code version (see
[Trusting the worktrees and the clone](daemon/sessions.md#trusting-the-worktrees-and-the-clone)),
so trust both folders once. Trust the worktrees folder before the first run:

```sh
mkdir -p ~/.local/state/priory-acme/worktrees
cd ~/.local/state/priory-acme/worktrees && claude   # accept the dialog, then /exit
```

You trust each clone in [step 9](#9-trust-each-clone-in-claude-code), after Priory makes it.

## 5. Serve the web view over HTTPS

A phone's browser needs HTTPS to install the web view as an app and send push notifications. Keep
the daemon on loopback and let Tailscale terminate HTTPS in front of it. In `factory.toml`:

```toml
[serve]
listen = "127.0.0.1:7340"
url = "https://runner.example.ts.net"
```

Then run `tailscale serve --bg 7340` once.
[How to use the web view](using-the-web-view.md#3-reach-it-from-a-phone) covers the phone's side:
install the view and turn on notifications.

## 6. Start them

If you copied the units in step 1, enable them, so they start now and at login:

```sh
systemctl --user enable --now priory-intake priory-daemon
```

If a manager linked them, it enabled them too. Start them without `enable`:

```sh
systemctl --user start priory-intake priory-daemon
```

| Action  | Command                                                  |
| ------- | -------------------------------------------------------- |
| Status  | `systemctl --user status priory-intake priory-daemon`    |
| Logs    | `journalctl --user -u priory-daemon -u priory-intake -f` |
| Restart | `systemctl --user restart priory-daemon`                 |
| Stop    | `systemctl --user stop priory-daemon priory-intake`      |

## 7. Keep answers fast under load

A busy machine delays the daemon, and with it the web view. Give its unit a larger CPU share than
the other programs of your session:

```sh
mkdir -p ~/.config/systemd/user/priory-daemon.service.d
printf '[Service]\nCPUWeight=1000\n' > ~/.config/systemd/user/priory-daemon.service.d/cpu.conf
systemctl --user daemon-reload
systemctl --user restart priory-daemon
```

The weight splits the CPU between the daemon and the other units of `app.slice`, whose default is
100. It does nothing while the CPU has idle time. The agents run elsewhere: `priory.slice` has a
weight of 20 against 100 for the whole of `app.slice` (see [agents slice](daemon/room.md#agents-slice)).
So `app.slice` already gets 5 times the CPU of the agents when both want it.

`systemctl --user show priory-daemon -p CPUWeight` shows the weight.

## 8. Keep them up after you log out

Without lingering, user services stop when your last session ends. On an always-on machine, run
`loginctl enable-linger "$USER"` once. It changes the machine, so run it yourself.
`loginctl show-user "$USER" --property=Linger` then prints `Linger=yes`.

## 9. Trust each clone in Claude Code

Once Priory cloned a repository under `$PRIORY_HOME/repos/`, trust the clone in Claude Code:

```sh
cd ~/.local/state/priory-acme/repos/<owner>/<name> && claude   # accept the dialog, then /exit
```

A task whose run met the dialog is blocked with a reason that names both folders. After you trust
them, `priory resume TASK` starts it again.

## 10. Check the services and the first poll

`systemctl --user status priory-intake priory-daemon` shows both `active (running)`. A unit that
shows `start condition unmet` has no environment file at `~/.config/priory/env`.

The intake's first poll of each stream is a baseline: it records the recent events it finds, and
requests no task for them (see [Baseline](intake/github-polling.md#baseline)). On a busy
repository, that is thousands of check runs, so do not read the whole of `priory inbox --json`.
Note the last seq once the first poll ended, then read only what came after it, or search:

```sh
priory inbox | tail -n 1                 # the seq is the first column
priory inbox --since 4210
priory inbox | grep 'check_run' | wc -l
```

## Upgrade the binary

To let the daemon do this by itself, follow
[How to upgrade Priory automatically](upgrading-automatically.md). To have the daemon install one
build or release you choose, with its backups and rollback, run `priory upgrade PATH` or
`priory upgrade --release VERSION` while the daemon runs under its units (see
[A person's upgrade](daemon/upgrades.md#a-persons-upgrade)). The steps below do it by hand.

The daemon of a newer release migrates the state database forward when it starts. A command of
that release that writes the state, such as `priory tasks` or `priory pause`, prints a line and
waits up to 30 seconds for this, once per process. Then it refuses with `the state is at schema N
and this priory uses M`, and names the two ways out: restart the daemon on this binary, or run
`priory daemon --once` when no daemon runs. A command that only reads, such as `priory memories`
or `priory serve`, refuses at once. `priory answer`, `revive` and the other acts on another
runner's `RUNNER:ID` go to that runner unchecked, as on a machine with no state file.

After the migration, an older release refuses the database with `state schema N is newer than this
priory knows (M)`. So back up both databases before every upgrade, to roll back:

```sh
systemctl --user stop priory-daemon priory-intake
sqlite3 "$PRIORY_DB" ".backup '$PRIORY_DB.before-upgrade'"
sqlite3 "$HERDR_BUS_DB" ".backup '$HERDR_BUS_DB.before-upgrade'"
cargo install --path crates/priory     # or install the release, as installing-a-release.md says
systemctl --user start priory-intake priory-daemon
```

You can install while runs are live when the release's migrations are additive (see
[Additive migrations](daemon/upgrades.md#additive-migrations)) and the installed priory is newer
than 1.3.8. Then skip the stop: install, and restart both units at once.

```sh
cargo install --path crates/priory     # or install the release
systemctl --user restart priory-daemon priory-intake
```

A live run keeps its agent in tmux, and the `priory mcp` server its session started, on the old
binary. That server only relays calls to the daemon's socket. A tool call it makes while the
daemon restarts waits up to 30 seconds for the new daemon, and so do hooks, `priory memory` and a
command that writes. The daemon answers a call in flight when it stops, unless it is killed.

Stop first, as above, when a migration is not additive, when the log migrates, or when the
installed priory is 1.3.8 or older. An older binary cannot read such a state, so going back
restores the backup. A session started on 1.2.0 or earlier keeps a server that opens the state
itself, so install over one only when `priory runs` shows no live run.

After the upgrade, `priory --version` prints the new version and `systemctl --user status` shows
both units running. To roll back after an additive migration, install the older binary and restart both units. It
opens the newer state and keeps what the new release wrote. To roll back after any other
migration, stop both units, install the older binary and copy each backup over its database. That
loses what happened since the backup.

## What a stop does to agents

The daemon's lock is per `PRIORY_HOME`. Give each state database one home: a `priory daemon
--once` with another home would migrate a database that a daemon of the first home runs on.

With a systemd user manager, the daemon starts its tmux server in a scope of its own (see [agents
slice](daemon/room.md#agents-slice)). A stop or restart of the daemon's unit then leaves the server and
every agent running, and the new daemon reconnects to them. So `systemctl --user stop` leaves
agents running. End one with `tmux kill-session -t =priory-<task id>` when you mean to.

The daemon unit also sets `KillMode=process`. With the default, `control-group`, a tmux server
started by release 1.3.34 or earlier sits in the unit's cgroup, and a stop kills it with every agent.
Set `KillMode=process` before you upgrade from such a release, or upgrade while no run is live.

### Fix the daemon's unit warnings

At start, a daemon run by a systemd user unit reads the unit's `KillMode`. It warns in its log and
on the desk when the mode makes a stop kill the whole cgroup. It takes the warning off the desk at
the first start where the mode is `process` or `none`.

`the daemon's unit <unit> has KillMode=<mode>`: with `control-group` or `mixed`, a stop or restart
of the unit kills every process left in its cgroup. To fix it:

1. Run `systemctl --user edit <unit>` and add `KillMode=process` under `[Service]`, as
   `contrib/systemd/priory-daemon.service` does.
2. Restart the unit while no run is live: `systemctl --user restart <unit>`.

`the tmux server <pid> runs in the cgroup of <unit>`: the server started before the daemon could
start it in a scope of its own, so with that mode a stop of the unit ends every run. Fix the mode
first. Then, once no run is live, run `tmux kill-server`: the daemon starts the next server in its
own scope.
