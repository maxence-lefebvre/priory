# System containers as runners and as run sandboxes

This page explains how Incus system containers could hold a factory's work at two levels: a whole
runner inside a container, and one container per run as a sandbox kind. It answers what each level
needs, what it costs and what it breaks, compares the trust each gives with bubblewrap and rootless
Podman, and orders the slices. The note builds nothing.

Status: designed. No slice is on `main`.

Every claim about Incus links the Incus page it was read on. A claim that the session writing this
note could not read on an Incus page is marked *unread*, as [sandboxes.md](sandboxes.md) does, and
the slice that relies on it checks it first. `D` below stands for
`https://linuxcontainers.org/incus/docs/main`.

## Why

A runner today is a person's machine and a person's user account. Every run on it can read that
user's `~/.ssh`, `gh` login and cloud credentials, the PRD's risk "Agents run with the user's
credentials" ([prd.md](../prd.md#risks)). The bubblewrap jail
([daemon/sandboxes.md](../daemon/sandboxes.md)) hides them from a jailed run, but the daemon, its
recipes and every unjailed workflow still run as that user.

A host also carries one toolchain and one set of dependency caches, and one runner per host. A
person with one large server cannot split it into several runners that each hold the same project
environment, and a task that moves to another runner starts over with cold caches
([runners.md](../daemon/runners.md#limits)).

Measured on one server on 2026-12-22, a Priory factory's caches were 836 MB of Cargo registry and
4.4 GB of pnpm store. Its root file system was ext4. Incus was not installed.

## What exists

- **A runner** is a machine that runs agents, named by its Tailscale hostname, with its own file in
  `runners/`, its own Priory home and its own state file
  ([reference/runners.md](../reference/runners.md),
  [daemon/runners.md](../daemon/runners.md)). Runners share only the log.
- **The room check** reads `MemAvailable` and `MemTotal` in `/proc/meminfo`, the online CPUs in
  `/proc/stat` and the load in `/proc/loadavg` ([room.md](../daemon/room.md)). The agents slice
  caps `priory-agents.slice` from the same counts with `systemctl --user set-property`, and falls
  back to the room check alone without a systemd user manager
  ([agents-slice.md](../daemon/agents-slice.md)).
- **A second machine** reaches a Postgres log through a reverse ssh tunnel to its
  `127.0.0.1`, and holds no token but the log's connection string
  ([adding-a-second-machine.md](../adding-a-second-machine.md)).
- **A machine that only views** serves every runner's asks and tasks from the log
  ([runners.md](../daemon/runners.md#a-machine-that-only-views)).
- **The bubblewrap jail** binds every path at the same path inside as outside, so a hook's
  transcript path, Claude's trusted folders and the sweep's `/proc` check mean the same file on both
  sides ([sandboxes.md](sandboxes.md#what-a-jailed-run-sees)).
- **The planned container kind** is [sandboxes.md](sandboxes.md#later-slices)'s later slice 4,
  `kind = "podman"`, not built. Its section lists the open problems: an image per repository, the
  kill path, the same-path rule and cgroup placement outside `priory-agents.slice`.
- **Named secrets** live in the daemon's environment, such as `~/.config/priory/env`, and reach a
  run only by name ([agent-credentials.md](agent-credentials.md#a-secret-has-a-name-and-the-factory-never-holds-its-value)).
- **Moving a task.** A task given to another runner starts over from its request
  ([runners.md](../daemon/runners.md#giving-a-task-to-another-runner)).
  [task-handoff.md](task-handoff.md) designs a move at the current step, and a proposed note,
  `runner-moves.md`, designs moving a task that waits for room. This note reuses both and repeats
  neither.

## Incus in brief

- **License and release.** Apache 2.0 ([README](https://github.com/lxc/incus)). The latest release
  is 7.8, of 2026-12-18 ([releases](https://github.com/lxc/incus/releases),
  [news](https://linuxcontainers.org/incus/news/)). Its announcement says it "fixes 32 security
  issues", one of them critical, giving host root through disk devices and ID maps. Only the latest
  feature release is supported, beside the 7.0 and 6.0 LTS branches
  ([D/installing/](https://linuxcontainers.org/incus/docs/main/installing/),
  [D/explanation/security/](https://linuxcontainers.org/incus/docs/main/explanation/security/)).
- **Instance types.** A system container runs "full Linux distributions using a shared kernel".
  An application container runs a single application from an OCI image. A virtual machine uses
  QEMU ([D/explanation/instances/](https://linuxcontainers.org/incus/docs/main/explanation/instances/)).
  Incus "spawns whatever is located at `/sbin/init`" as a container's first process
  ([D/container-environment/](https://linuxcontainers.org/incus/docs/main/container-environment/)),
  so a system container from a distribution image runs systemd.
- **A root daemon.** "The Incus daemon runs as root and provides a Unix socket"
  ([D/explanation/security/](https://linuxcontainers.org/incus/docs/main/explanation/security/)).
  The server runs on Linux only. macOS and Windows get the client only
  ([D/installing/](https://linuxcontainers.org/incus/docs/main/installing/)).
- **Requirements.** Kernel 6.12 or later. LXCFS is "strongly recommended to properly report
  resource consumption inside the container"
  ([D/requirements/](https://linuxcontainers.org/incus/docs/main/requirements/)).

## A container as a runner

A whole Priory daemon runs in an Incus system container, as it runs on any Linux machine. The
container is a runner: it has its own hostname, its own runner file, its own Priory home and state
file, and it reads the log as any second machine does.

### What a person sets up

1. **An image** that holds the project environment: `git`, `tmux`, `jq`, `priory`, the harnesses,
   `gh`, the repositories' toolchains and their warm dependency caches. The toolchains and caches
   live outside the daemon user's home, such as under `/opt` through `CARGO_HOME` and pnpm's store
   folder, so a new image refreshes them and the home volume below keeps none. A person builds the
   image once in a container, then publishes it with `incus publish <instance>`, which needs the
   instance stopped and "can take quite a while"
   ([D/howto/images_create/](https://linuxcontainers.org/incus/docs/main/howto/images_create/)).
   Each runner is a launch of that image.
2. **A runner file** per container, `runners/<container hostname>.toml`, with `platform.os =
   "linux"`. Whether a container's hostname is its instance name by default is *unread*. Its
   `agents` shares apply to the container, as the next section explains.
3. **Secrets inside the container.** The person signs the harnesses and `gh` in from inside the
   container, with an account or token of the runner's own, and writes the daemon's environment
   file there, such as with `incus file push`
   ([D/howto/instances_access_files/](https://linuxcontainers.org/incus/docs/main/howto/instances_access_files/)).
   The image holds no secret. The daemon resolves the agents' named secrets from that file's
   variables at run time, as on any runner
   ([agent-credentials.md](agent-credentials.md#in-that-runs-environment-only)). No disk device
   binds the host person's home, so the runner never holds the host's `~/.ssh` or `gh` login.
4. **The log connection.** A container has its own network namespace and loopback (*unread*), so
   the second-machine guide's reverse tunnel to `127.0.0.1` lands in the container, not on the
   host. The guide recommends that the tunnel end inside the container, as on a second machine,
   so Postgres stays bound to the host's loopback. The host's Postgres listening on the container
   bridge's address, or an Incus proxy device that forwards a port into the container (*unread*),
   are the alternatives. Its own loopback also removes that guide's first limit, that every user
   of the second machine can reach the tunnel's port.

### What Priory needs to change

Nothing for a first slice, with one condition on the host: LXCFS.

Incus sets LXCFS up for each container "if LXCFS is present on the host", and it overrides a
number of `/proc` files
([D/container-environment/](https://linuxcontainers.org/incus/docs/main/container-environment/)).
LXCFS lists `/proc/meminfo`, `/proc/stat` and `/proc/cpuinfo` as container aware
([lxcfs](https://github.com/lxc/lxcfs)). `limits.cpu` restricts "which CPUs the instance can see
and use" ([D/reference/instance_options/](https://linuxcontainers.org/incus/docs/main/reference/instance_options/)).
So the room check and the agents slice would read the container's limits as the machine's size,
and `agents.cpu = "90%"` would mean 90% of the container. That `/proc/meminfo` shows
`limits.memory` is an inference from these pages, not a line on them (*unread*), and so is whether
`/proc/loadavg` is the container's own load (*unread*).

Without LXCFS each container's daemon reads the host's totals. Two container runners on a 32 GB
host, each limited to 16 GB, would each admit runs against 90% of 32 GB, and their runs would hit
the container's hard limit instead of waiting for room. The first slice's how-to guide makes LXCFS
a prerequisite, and its pull request records `/proc/meminfo`, `/proc/stat` and `/proc/loadavg`
inside a limited container.

The agents slice needs a systemd user manager whose cgroup tree it may write. Incus requires the
cgroup namespace ([D/requirements/](https://linuxcontainers.org/incus/docs/main/requirements/)),
but whether a container's systemd gets a delegated cgroup v2 tree, so that `systemd-run --user
--scope` and `systemctl --user set-property` work inside, is *unread*. When they fail, the daemon
already logs that runs start outside `priory-agents.slice` and the room check alone caps them, so
nothing breaks, and the container's own limits stay as the hard cap.

### Relaunching from a new image

A container's root file system comes from its image, so relaunching a runner from a new image
replaces it (*unread*: no Incus page read says so in these words). With it goes everything Priory
keeps in the daemon user's home: the Priory home with its clones and worktrees
([home.md](../daemon/home.md)), the state file `PRIORY_DB`, Claude's home with its sessions,
transcripts and trusted folders, and the runner's own `gh` login and environment file. A `kept`
task never moves by itself ([runners.md](../daemon/runners.md#holds-and-leases)), so a runner that
came back empty would leave its kept tasks owned by a runner that no longer knows them.

Two parts keep that state:

1. **A home volume.** The daemon user's home is a custom storage volume, attached as a disk device
   with `pool=` and `source=` naming the volume
   ([D/reference/devices_disk/](https://linuxcontainers.org/incus/docs/main/reference/devices_disk/)).
   How a custom volume is created, and that it outlives the instance it is attached to, is
   *unread*. The home then holds the state file, the Priory home, the harness homes and the
   secrets, and the image holds the programs, toolchains and caches. A relaunch attaches the same
   volume to the new instance, under the same hostname (*unread*), so the runner keeps its name,
   its tasks and its sessions.
2. **A drain before the relaunch.** A relaunch stops the container, so it ends every process in
   it, kept runs included. On the runner, a person:
   1. runs `priory pause`, which stops new admissions. An answer, a wait's event, `say` or `resume`
      still wakes a task and starts a run during a pause ([desk.md](../daemon/desk.md#pause));
   2. answers or waits out each task it wants to finish there, or moves it with
      `priory give <key> <runner> --force`, which starts it over on the other runner. Without
      `--force`, `give` refuses while this runner's lease is live, as it is during a drain. `give`
      also refuses a lead or consult task, which stays here
      ([runners.md](../daemon/runners.md#giving-a-task-to-another-runner));
   3. checks that `priory runs` shows no live run, and checks it again just before the next step;
   4. stops the daemon, relaunches the container from the new image with the same volume, starts
      the daemon, and runs `priory unpause`.

With the volume, an asleep task survives the relaunch: its state, worktree and session stay, and
its next wake resumes the session as after any restart. Without it, the drain must end or give
away every task the runner owns. The first slice needs both. The volume costs one device at
creation and is hard to add once a runner holds tasks, and the drain is a manual procedure in the
guide. Slice 3 automates the drain.

### How attach, the web view and the sweep reach a run

Everything Priory runs stays inside one container: the daemon, tmux, the worktrees, the clones and
the transcripts. So the same-path rule holds by itself, and the sweep reads `/proc` in the same
container as the runs it checks.

- **Attach and screen.** A person runs `priory attach` inside the container, through
  `incus exec <instance> -- <command>`, which runs as root in `/root` by default
  ([D/instance-exec/](https://linuxcontainers.org/incus/docs/main/instance-exec/)). Running it as
  the daemon's user needs the exec's user option (*unread*), or an ssh login into the container.
- **The web view.** The container's daemon serves its own `[serve]` on its own loopback. A person
  reaches every runner's asks and tasks from one machine that only views, or from any runner's
  view, through the log, as today. A view of another runner does not reach that runner's tmux, so
  a run's live terminal opens from the container's own view only.
- **The sweep, recipes and `record` commands** run in the container, where the toolchain is.

### Sharing one host between several runners

Each container gets `limits.cpu`, a count of CPUs that Incus load-balances or a set that it pins,
and `limits.memory`, with `limits.memory.enforce` `hard` by default; `soft` lets a container go
past its limit "when extra host memory is available"
([D/reference/instance_options/](https://linuxcontainers.org/incus/docs/main/reference/instance_options/)).
`limits.cpu.allowance` gives a soft share, such as `50%`, or a hard one, such as `25ms/100ms`
([same page](https://linuxcontainers.org/incus/docs/main/reference/instance_options/)).

A person sizes the containers so their memory limits add up to less than the host's memory, and
lets their CPU counts overlap, since agents are idle much of the time. Each daemon admits runs
against its own container through LXCFS, and the kernel enforces each container's memory limit,
which Priory's own slice only promises
([agents-slice.md](../daemon/agents-slice.md)). A host that also runs a person's own work keeps
that work outside the containers' limits.

Each container's [memory gate](../daemon/memory-gate.md) gates its own commands only. Two runners
on one host never share a gate, so the container's limit, not the gate, keeps one from starving
the other.

## A container per run

This level adds `kind = "incus"` to a sandbox, beside the planned `kind = "podman"`. Each run
starts in a copy-on-write clone of a warm snapshot that holds the toolchain and the dependency
caches, and the worktree is bound in.

### Storage: what copy-on-write needs

Btrfs, LVM, ZFS and Ceph RBD pools support instant cloning and optimized image storage. The `dir`
driver supports neither, so it "constantly copies the instance's full storage"
([D/reference/storage_drivers/](https://linuxcontainers.org/incus/docs/main/reference/storage_drivers/)).
LVM without a thin pool is "close to the `dir` driver"
([D/reference/storage_lvm/](https://linuxcontainers.org/incus/docs/main/reference/storage_lvm/)).
ZFS makes lightweight clones by default with `zfs.clone_copy`
([D/reference/storage_zfs/](https://linuxcontainers.org/incus/docs/main/reference/storage_zfs/)).
Incus clones "a pre-made image volume" so that instance creation is "near instantaneous", and the
first instance from an image "takes longer to create than subsequent ones"
([D/reference/storage_drivers/](https://linuxcontainers.org/incus/docs/main/reference/storage_drivers/)).

No Incus page read states a start or clone time in seconds (*unread*).
[D/howto/benchmark_performance/](https://linuxcontainers.org/incus/docs/main/howto/benchmark_performance/)
gives `incus-benchmark launch --count 10 <image>` to measure it. The measured server above has an
ext4 root, so it would get the `dir` driver and copy 5 GB of caches per run unless a person adds a
Btrfs, ZFS or thin LVM pool.

### The questions sandboxes.md asks of Podman

- **The hooks socket.** The daemon's socket folder and `signals.spool` are bound in at their paths
  with a disk device, `incus config device add <c> <name> disk source=<host path> path=<same path>`
  ([D/reference/devices_disk/](https://linuxcontainers.org/incus/docs/main/reference/devices_disk/)).
  An unprivileged container runs in a user namespace
  ([D/explanation/security/](https://linuxcontainers.org/incus/docs/main/explanation/security/)),
  so the run's uid inside must own files as the person's uid outside. `shift=true` sets up "a
  shifting overlay to translate the source UID/GID", and needs the kernel and file system to
  support idmapped mounts
  ([D/faq/](https://linuxcontainers.org/incus/docs/main/faq/)). `raw.idmap "both 1000 1000"` maps
  one uid to the same uid and needs a restart
  ([D/userns-idmap/](https://linuxcontainers.org/incus/docs/main/userns-idmap/)). Whether a client
  inside can connect to a host unix socket through either is *unread*: the slice tests it first.
- **The same-path rule.** The worktree, the clone's git folder, Claude's home, the run's MCP
  configuration, Priory's binary and the socket folder are each a disk device at the same path, as
  bubblewrap binds them. The transcript a hook names is then the host's file. The worktree never
  lives in the snapshot, so a stale snapshot never holds stale code.
- **The kill path.** The pane runs `incus exec <run container> -- <harness>`, so tmux still owns
  the client, and attach and the screen work as with Podman. Killing the tmux session ends the
  client, and whether that ends the process inside is *unread*. The kill path removes the container
  by its name, `priory-<task id>-<run id>`, and the sweep removes any such container whose run
  ended.
- **`memory` as a hard limit.** The agent's `memory` becomes the clone's `limits.memory`, which is
  hard by default
  ([D/reference/instance_options/](https://linuxcontainers.org/incus/docs/main/reference/instance_options/)).
  The room check then counts a promise the kernel enforces.
- **cgroup placement.** The container's processes are children of the Incus daemon, not of the
  pane, so they run outside the run's scope in `priory-agents.slice`. Where Incus places their
  cgroup is *unread*. The scope holds only
  the `incus exec` client, so the slice's CPU quota does not cover the run, and the usage the
  daemon reads from the scope is near zero. The run then counts twice: its use lowers measured
  free memory, and its whole `memory` promise counts again
  ([room.md](../daemon/room.md#known-limits)). That fails safe but wastes room. The slice reads the
  container's own cgroup for usage, or sets `limits.cpu.allowance` from the runner's share.
- **The sweep.** The sweep keeps a worktree while a process runs in it, read from `/proc`. Whether
  the daemon's user can read the working folder of a process in another user namespace is
  *unread*. The sweep can instead ask Incus whether the run's container still exists.
- **Recipes.** `setup`, `resume` and `teardown` run on the host, in the worktree
  ([runs.md](../daemon/runs.md#recipes)). For a repository whose toolchain only the snapshot holds,
  they must run in the clone too. That is the same gap the Podman kind has.

### Warm snapshots

A **warm snapshot** is a stopped container's snapshot that holds a repository's toolchain and
dependency caches, and no worktree and no secret, from which each run of that repository is
cloned. It is a new term, proposed for the Concepts table if its slice lands.

- **Who builds it.** The daemon, from a base image named in the sandbox, by running the
  repository's `setup` recipe in a fresh worktree inside a container, then `incus snapshot create`
  ([D/howto/instances_backup/](https://linuxcontainers.org/incus/docs/main/howto/instances_backup/)).
  The factory names the base image and the recipe, so the factory's pull request approves what the
  snapshot holds, as it approves recipes today.
- **Who refreshes it, and when.** The daemon, when the hash of the repository's lock files on its
  default branch changes, and at most once a day. A new snapshot replaces the old one once
  built, and runs that started from the old one keep their clones.
- **What a stale snapshot costs.** The run's `setup` fetches what changed since the snapshot, as a
  build in a reused worktree does. A snapshot that misses only a few packages costs seconds. A
  snapshot past a toolchain bump costs the whole install, and the run's trace should say so, as
  sandboxes.md's later slice 5 measures start times.
- **Disk.** On a copy-on-write pool each clone costs only what the run writes. On `dir` each clone
  is a full copy
  ([D/reference/storage_drivers/](https://linuxcontainers.org/incus/docs/main/reference/storage_drivers/)).

## Trust

The Incus daemon runs as root, and access to its socket through `incus-admin` should go "only to
users who you'd trust with root access to your system"
([D/explanation/security/](https://linuxcontainers.org/incus/docs/main/explanation/security/)).
That shapes each level differently.

- **A container as a runner.** The person who runs Incus is the host's administrator and makes the
  containers. The daemon and its agents run inside an unprivileged container, which operates
  "inside a user namespace"
  ([D/explanation/security/](https://linuxcontainers.org/incus/docs/main/explanation/security/)).
  They never see the Incus socket, since no device binds it in. A run can still read everything
  in its container, including the runner's own `gh` login and environment file, so the
  bubblewrap jail still applies inside it to hide those from a run. The host's own user and its
  keys are out of reach.
- **A container per run.** The daemon must start containers, so its user needs the Incus socket.
  In `incus-admin` that user is root-equivalent, and so is every unjailed run of that user, since
  each can reach the same socket: one unjailed workflow on the runner undoes every other
  workflow's sandbox. The `incus-user` daemon gives a member of the `incus` group a confined
  project ([D/howto/projects_confine/](https://linuxcontainers.org/incus/docs/main/howto/projects_confine/)),
  which "also prevents users from gaining root access"
  ([D/explanation/projects/](https://linuxcontainers.org/incus/docs/main/explanation/projects/)).
  A restricted project blocks nesting, privileged containers, `raw.idmap` and snapshots by default,
  and allows only managed disk devices
  ([D/reference/projects/](https://linuxcontainers.org/incus/docs/main/reference/projects/)).
  Apart from those defaults, a 7.8 commit makes `incus-user` take disk paths only from a home
  folder the user owns
  ([lxc/incus@1fc5fd6](https://github.com/lxc/incus/commit/1fc5fd6b3edcfaaae8fe0021cfae2916cdcc599d)),
  so worktrees must sit under that home. Whether `incus-user`'s project keeps the restricted
  defaults is *unread*. If it does, the kind needs `shift` instead of `raw.idmap`, and an
  administrator must allow snapshots.
- **bubblewrap** uses unprivileged user namespaces, with no daemon and nothing that runs as root.
  A bug in it gives the run the person's user, not root.
- **Rootless Podman** has no daemon and runs as the person's user, with `newuidmap` for its
  subordinate ids ([sandboxes.md](sandboxes.md#a-rootless-container-podman-or-docker)).

So a per-run Incus kind trades a smaller attack surface for clones and hard limits. The root
daemon's record is not abstract: its latest release fixed a critical host-root issue through disk
devices and ID maps ([news](https://linuxcontainers.org/incus/news/)), the two features the per-run
kind needs. The note keeps Incus at the runner level, where the person administers it and no agent
holds its socket, until slice 5's measurement says a per-run kind is worth that daemon.

## Cold caches

A task that moves today starts over on its new runner, from its request
([runners.md](../daemon/runners.md#giving-a-task-to-another-runner)). If that runner lacks the
clone or the caches, the first run pays for a fetch, a toolchain and, in the measured factory,
about 5 GB of caches.

- **Container runners from one image** start with the caches already in place. A task that moves
  between two of them pays only for the clone and the delta since the image was built. That makes
  the moves the proposed `runner-moves.md` designs cheaper, and its cost rule, which prefers a
  runner that already has the clone, matters less.
- **Warm snapshots** do the same for each run on one runner, and only there: a snapshot lives in
  one host's storage pool. Copying instances between servers is
  [D/howto/move_instances/](https://linuxcontainers.org/incus/docs/main/howto/move_instances/)'s
  topic, but whether a copy across hosts stays incremental is *unread*. So each host builds its own
  snapshots, and a move across hosts is as cold as the destination's snapshot is old.
- **A stale image** costs every runner made from it the same delta. Refreshing it means publishing
  a new image with `incus publish`
  ([D/howto/images_create/](https://linuxcontainers.org/incus/docs/main/howto/images_create/)) and
  relaunching each runner from it, after the drain in
  [Relaunching from a new image](#relaunching-from-a-new-image).

## Hosts

The Incus server runs on Linux only; macOS gets the client through Homebrew, and Windows through
Chocolatey or Winget ([D/installing/](https://linuxcontainers.org/incus/docs/main/installing/)).
That page also lists Colima with an Incus runtime, which runs Incus in a Linux VM.

- **A Linux host** can carry several container runners, and later a per-run kind.
- **A macOS runner** keeps what it has today: a bare runner, the room check as its only cap, and
  sandboxes.md's later slice 3, the harness's own sandbox. A container runner in a Colima VM on a
  Mac is a Linux runner whose runner file says `linux`, and the Mac's own desk reaches it through
  the log like any other runner.
- **A Windows runner** keeps the same, with no sandbox planned.

## Options rejected

- **A Podman image per repository for each runner.** An application container runs a single
  application
  ([D/explanation/instances/](https://linuxcontainers.org/incus/docs/main/explanation/instances/)),
  not a systemd user manager, tmux and a daemon, so a whole runner fits a system container better.
  Podman stays the per-run kind sandboxes.md plans.
- **A VM per run.** An Incus VM boots a kernel through QEMU
  ([D/explanation/instances/](https://linuxcontainers.org/incus/docs/main/explanation/instances/)),
  so each run pays a boot, and the same-path binds cross a VM boundary, as Firecracker's do in
  [sandboxes.md](sandboxes.md#a-microvm-firecracker). A VM per runner stays open to a person who
  wants a kernel boundary around a whole runner, and needs nothing from Priory.
- **Incus per run before Podman per run.** Both need the same new adapter: a way to start and stop
  the agent other than a prefix, the kill path, and usage from a cgroup outside the slice. Podman
  needs no root daemon. Build that adapter once, with Podman, then add Incus only if measured clone
  times or cache costs justify it.
- **A shared cache folder bound into every run instead of snapshots.** It is cheaper, but every run
  can write the cache every other run reads, which is the shared-clone problem of
  [sandboxes.md](sandboxes.md#open-questions) open question 3, for dependencies.

## Later slices

1. **A how-to guide: run a runner in an Incus container.** Not built. No code. The guide covers
   the image, LXCFS, the runner file, the secrets signed in inside, the log connection, the home
   volume, the drain before a relaunch, and the limits. Its pull request records `/proc/meminfo`,
   `/proc/stat` and `/proc/loadavg` inside a limited container, whether the agents slice works
   there, and the time to launch a runner from the image. It ships alone: a person can split a
   host the day it merges.
2. **The room from the daemon's own cgroup.** Not built. The room check reads `memory.max` and
   `cpu.max` of the daemon's own cgroup and uses them when lower than `/proc`'s totals, so a
   runner in any container without LXCFS sizes itself right. It helps Podman, Docker and systemd
   units too.
3. **A runner image refresh.** Not built. A recipe-like script, run by a person or a trigger, that
   rebuilds and publishes the runner image when the repositories' lock files change, then drains
   and relaunches each runner in turn, as
   [Relaunching from a new image](#relaunching-from-a-new-image) says. A desk item shows when a
   runner runs an image older than a week.
4. **The container adapter, with Podman.** sandboxes.md's later slice 4, unchanged: it brings the
   start and stop adapter, the kill path by name, and usage from the container's cgroup.
5. **`kind = "incus"` with warm snapshots.** Not built, and only after slice 4 and a measurement
   that Podman's per-run cost matters. It runs in a confined project, never as `incus-admin`.

## Open questions

1. **Is Incus approved as a dependency?** It is a runtime requirement for a person who chooses
   container runners, not a crate: Apache 2.0, last release 7.8 on 2026-12-18. Slice 1 adds
   nothing to Priory. Recommendation: approve it as an optional host requirement with slice 1, and
   ask again before slice 5.
2. **Does the agents slice work in a system container?** *Unread* above. Recommendation: slice 1
   tests it and writes the answer here.
3. **Does a container runner need a Tailscale name?** The Concepts table names a runner by its
   Tailscale hostname. A container on a bridge has only its container name. Recommendation: name the
   runner by the container's hostname, which is what the daemon reads, and let Tailscale inside
   the container stay optional, needed only to reach its `[serve]` from another machine.
4. **Which claims did this note not read?** For slice 1: the container's default hostname and
   network namespace, the proxy device, custom volumes that outlive their instance, the exec's
   user option, LXCFS for `/proc/meminfo` against `limits.memory` and for `/proc/loadavg`, cgroup
   delegation, and a runner's launch time. For slice 5: cgroup placement, clone times, socket
   access through `shift`, signals through `incus exec`, the sweep's `/proc` reads across user
   namespaces, the `incus-user` project's defaults, and incremental copies across hosts.
   Recommendation: each slice reads or measures its own list first.
