# Agents slice

On a host with a systemd user manager, each run gets its own scope inside one user slice,
`priory-agents.slice`. The run's tmux pane runs `systemd-run --user --scope --quiet --collect
--expand-environment=no --slice=priory-agents.slice -- <agent>`. A scope execs the agent in place,
so the pane's process is still the agent, and its children, such as builds and tests, stay in its
scope. `--expand-environment=no` keeps `${NAME}` in the agent's body, prompt and settings as
written. systemd 254 added the option, and older releases expand nothing, so the daemon omits it
there.

The tmux server gets a scope of its own, in the top-level slice `priory.slice`. tmux forks the
server from the first `tmux new-session`, so without it the server would stay in the daemon's
cgroup, and stopping the daemon's unit would end every run's pane. The daemon runs each `tmux
new-session` through the same `systemd-run` command with `--slice=priory.slice`. When a server is
already running, the client exits at once and its scope ends with it. The server stays outside the
agents slice, so the agents' CPU quota never slows the daemon's tmux calls. A `PRIORY_SLICE` with
no dash, such as `scratch.slice`, has no parent slice, so the server's scope gets no `--slice` and
lands in the user manager's default slice, `app.slice` on systemd 259.

When the daemon starts, it caps the slice from the runner's `agents` share (see
[runners.md](../reference/runners.md)) with `systemctl --user set-property --runtime`. A dash in a
slice name means nesting, so `CPUWeight=20` goes on `priory.slice`, beside the user's `app.slice`
(weight 100): agents yield the CPU to the user's apps when both want it. `CPUQuota`, the CPU share
times the CPUs, caps the agents together even on an idle machine. The daemon counts the online CPUs
in `/proc/stat`, so a quota or affinity on the daemon itself never lowers it. Past `MemoryHigh`, a
share of `MemTotal`, the kernel reclaims the agents' memory and throttles them. Priory sets no hard
limit such as `MemoryMax`, so a machine-wide out-of-memory kill can still end an agent.

`--runtime` keeps the limits under `$XDG_RUNTIME_DIR/systemd/user.control/`: they need no
`daemon-reload` and vanish at reboot, so each daemon start writes the current share again. Priory
touches no unit but its two slices; `systemctl --user revert priory.slice priory-agents.slice`
removes the limits. When the calls fail, the daemon logs `priory daemon: no systemd user manager, so
runs start outside priory-agents.slice and only the room check caps them: <error>`. The
[room check](room.md) is then the only cap, as on macOS and in the cloud.

## What each run used

At every tick, while it checks the room, the daemon reads each live run's scope and keeps its last
values and its highest memory: CPU time from `cpu.stat`, peak memory from `memory.peak` (or the
highest `anon + shmem` in `memory.stat` on a kernel without it), and IO from `io.stat`, summed over
devices. `memory.peak` also counts the file cache, so it reads higher than what the room check
counts. A user manager delegates only `cpu`, `memory` and `pids` by default, so IO stays `null`
until `Delegate=io` is added to `user@.service`. The daemon writes the values to the state file
every 15 seconds and when the run ends. `--collect` removes the scope as the agent exits, so the
last values stay.

When a run ends, a background thread sums the bytes of the task's worktree as `du -sb` does, on the
worktree's filesystem. It follows no link and enters no mount, such as a recipe's bind mount. An
entry the next run removes during the walk counts as absent, and a file with several hard links
counts once per link. A walk past 60 seconds, or one whose worktree is gone, stores no disk. A value
the daemon could not read, as for a run with no scope, is `null`. `priory runs --json` and `priory
task TASK --json` show the values (see [cli.md](../reference/cli.md)), and the
[metrics](../reference/metrics.md#runs) export one histogram value per ended run.

## Which daemon sets the limits

One daemon sets a slice's limits. Another starts its runs in the slice and leaves the limits alone,
logs `priory daemon: left the limits of priory-agents.slice alone: <why>` once per reason, and shows
the same on its desk's banner. It leaves them alone when:

- It runs inside the slice itself, as a daemon that an agent starts does.
- The daemon of another home took the slice and still holds that home's `daemon.lock`. The first
  daemon to set the limits writes its home to `$XDG_RUNTIME_DIR/priory/<slice>.owner`.
- `XDG_RUNTIME_DIR` is not set, so no owner can be recorded.
- `XDG_RUNTIME_DIR` is not `/run/user/<uid>`, and `DBUS_SESSION_BUS_ADDRESS` names a bus outside it,
  so `systemctl` would reach the real user manager while the owner file sat elsewhere.

A daemon checks this again at each sweep, and one that was refused sets its limits at the first
sweep that lets it. `PRIORY_SLICE` names another slice, so two daemons on one user manager, such as
a test daemon beside a real one, cap their agents apart.

## Restoring the limits

At each [sweep](sweep.md), the daemon that set the limits reads the slice's `cpu.max` and
`memory.high`. When the CPU quota differs, or the memory limit by more than 1 % of `MemTotal`, it
sets its limits again and logs `another process set priory-agents.slice to CPUQuota=90%
MemoryHigh=90%; the sweep restored its limits`. The desk's banner shows the last restore for 24
hours, kept in `$PRIORY_HOME/slice.json`. A slice in which nothing runs has no cgroup to read, so
the sweep sets its limits again silently. To change the limits, change the `agents` share and
restart the daemon; the sweep reverts a `systemctl set-property`.

A run that shows no `SessionStart` in time in a throttled slice blocks its task with that cause (see
[sessions.md](sessions.md#trusting-the-worktrees-and-the-clone)).

Known limits:

- The sweep runs every 10 minutes by default, so a changed limit can hold that long.
- A daemon that restarts can lose the slice to a refused daemon whose sweep runs in between, until
  that daemon stops.
- A process that an agent starts through a tmux server outside the slice runs in that server's
  cgroup, so a daemon there is refused only by a running owner.
- A user manager that stops after the daemon started fails each new run's `systemd-run`. Its pane
  exits and health blocks the task as an unexpected exit.
