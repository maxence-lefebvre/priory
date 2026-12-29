# Sandboxes

This page explains how a run starts its agent inside a sandbox, so the agent sees the task's
worktree and the few files it needs, and not the rest of the person's machine. It compares five
ways to build the sandbox, then holds the slices still to build and the open questions they need.

Status: partly built. The first slice, a bubblewrap jail per workflow, is built, and
[sandboxes.md](../daemon/sandboxes.md) describes it. Later slices 1 and 2, a network allowlist and a
socket per run, are built for a sandbox that sets `network`. The other later slices are not built. The
maintainer approved bubblewrap (LGPL-2.1) as a runtime requirement on 2026-11-23, for factories
that turn a sandbox on only.

This note keeps the worktree and puts the sandbox around it. The comparison below shows why: every
sandbox that replaces the worktree also loses attach, the screen, the sweep or the evidence.

[Mastra Factory](https://github.com/mastra-ai/mastra/blob/main/mastracode/factory/README.md) runs
its agents in sandboxes and measures, per sandbox provider, how long a sandbox takes to be ready,
start failures by cause, and how many are active. Later slice 5 takes the idea of measuring a
sandbox's start and failures, in Priory's own trace and words.

## Five ways to build the sandbox

The evidence below comes from each project's own pages. Where this note's session could not open a
page, the claim is marked *unread*: it comes from a search summary of that page, and the first
slice that relies on it checks it first.

### The harness's own sandbox

Claude Code can run its Bash commands in a sandbox
([Claude Code sandboxing](https://code.claude.com/docs/en/sandboxing)). It uses Seatbelt on macOS,
and bubblewrap with `socat` on Linux. Writes are limited to the working directory, a temporary
folder and paths a person adds. Reads are allowed almost everywhere unless denied. Network traffic
goes through a proxy on the host that checks each host name against `allowedDomains`, which starts
empty. The page names its limits: only TCP is covered, TLS is not inspected, and Docker does not
work inside it. It is built on Anthropic's
[sandbox-runtime](https://github.com/anthropic-experimental/sandbox-runtime), Apache-2.0, labelled a
research preview.

- **Start time:** none to speak of: the harness starts as today, and each command starts in its
  own sandbox.
- **What the agent keeps:** everything. Claude itself, its file tools, its MCP servers and its
  hooks run outside the sandbox. Only Bash commands are inside.
- **Network and secrets per workflow:** a network allowlist per run, through `--settings`, which
  Priory already writes. Reads must be denied path by path, so `~/.ssh` is hidden only if the
  factory names it.
- **Guard and hooks:** unchanged, since hooks run outside.
- **Cost and license:** free; part of the harness.
- **What breaks:** nothing in the worktree model. What it leaves open is the point of this note:
  Claude's own `Read` tool, its MCP servers and the processes they start are not inside. Codex has
  its own sandbox with other settings, so a factory of both harnesses gets two policies.

### A namespace jail: bubblewrap

Built: [sandboxes.md](../daemon/sandboxes.md) describes the jail. bubblewrap is Linux only, runs
no image and no daemon, and is free, LGPL-2.1. Its network is shared or cut whole:
`--unshare-net` leaves no route to the model's API. sandbox-runtime shows the way between: cut the
network, and bind in the unix sockets of a host proxy that allows listed hosts only. Later slice 1
takes that.

### A rootless container: Podman or Docker

Rootless Docker needs `newuidmap`, `newgidmap` and at least 65,536 subordinate ids
([Docker rootless](https://github.com/docker/docs/blob/main/content/manuals/engine/security/rootless/_index.md)),
and its CPU and memory limits need cgroup v2 and systemd
([tips](https://github.com/docker/docs/blob/main/content/manuals/engine/security/rootless/tips.md)).
Rootless Podman needs the same ids and a user-mode network tool, pasta by default
([Podman rootless tutorial](https://github.com/containers/podman/blob/main/docs/tutorials/rootless_tutorial.md)).
`--userns=keep-id` maps the person's uid to the same uid inside, so files in a bound worktree keep
their owner ([userns](https://github.com/containers/podman/blob/main/docs/source/markdown/options/userns.container.md)).
`--network none` leaves only a loopback device
([Docker](https://github.com/docker/docs/blob/main/content/manuals/engine/network/drivers/none.md),
[Podman](https://github.com/containers/podman/blob/main/docs/source/markdown/options/network.md)).
On macOS, Podman "requires a virtual machine"
([podman-machine](https://github.com/containers/podman/blob/main/docs/source/markdown/podman-machine.1.md)),
and so does Docker Desktop (*unread*). Podman is Apache-2.0 and needs no daemon or setuid binary
([podman](https://github.com/containers/podman)). The Docker Engine's upstream, Moby, is Apache 2.0.
Docker Desktop is free for small businesses and paid for larger ones
([license](https://docs.docker.com/subscription/desktop-license/), *unread*).

- **Start time:** neither project states one.
- **What the agent keeps:** what the image holds and what is bound in. Claude, `gh`, `node`,
  every MCP server's program and the repository's toolchain must be in the image, so each
  factory maintains an image per repository. The login is bound in as with bubblewrap.
- **Network and secrets per workflow:** a container per run gives `--network none` or a
  network of its own, and variables by name. A host allowlist still needs a proxy.
- **Guard and hooks:** on Linux, the socket folder bound in at its path works. On macOS the
  container is in a VM, and a host unix socket does not cross into it; Docker Desktop special-cases
  its own socket only (*unread*). So on macOS the hooks would need a TCP bridge.
- **Cost and license:** free on Linux with Podman. Docker Desktop costs a large company money.
- **What breaks:** the pane runs `podman run -it`. tmux still owns that client, so attach and the
  screen work, but killing the session kills the client and maybe not the container: the kill
  path must remove the container by name. The same-path rule must hold for the transcript and the
  sweep, or each breaks. Podman's own cgroup handling may place the container outside
  `priory-agents.slice`. In return a container can enforce the agent's `memory` as a hard limit,
  which the room today only promises.

### A microVM: Firecracker

Firecracker boots a guest to `/sbin/init` in 125 ms or less, with a minimal kernel and the serial
console off, and adds 5 MiB or less of memory for a 1-vCPU guest
([specification](https://github.com/firecracker-microvm/firecracker/blob/main/SPECIFICATION.md)).
It needs KVM, can give the guest a vsock device, and ships a jailer
([firecracker](https://github.com/firecracker-microvm/firecracker)). Apache 2.0. Its tested hosts
are bare-metal EC2 machines. With no KVM on macOS, it is Linux only. Kata Containers wraps such VMs
as containers ([kata](https://github.com/kata-containers/kata-containers), Apache 2.0). gVisor runs
containers on a user-space kernel, `runsc` ([gvisor](https://github.com/google/gvisor), Apache-2.0).

- **Start time:** the fastest kernel boot of the five, before a root file system that holds
  Claude, Node and the toolchain is built and mounted.
- **What the agent keeps:** nothing by default. There is no shared home: the login, the MCP
  configuration and the worktree must be copied in or served over a virtual disk.
- **Network and secrets per workflow:** the strongest wall: a tap device per VM and nothing else.
- **Guard and hooks:** a unix socket does not cross a VM. A relay in the guest would carry hook
  lines over vsock to the host socket, and the transcript would have to come back the same way.
- **Cost and license:** free software, on a host with `/dev/kvm`. A laptop VM or a cloud VM without
  nested virtualisation has none.
- **What breaks:** the worktree model. The worktree lives in the guest, so the sweep's checks,
  the overlap hold's diff, `record` and `open-pr` need its commits copied back first. The screen
  needs a console into the guest.

### A hosted sandbox service

[e2b](https://github.com/e2b-dev/infra) runs each sandbox as a Firecracker microVM, and its
infrastructure is Apache-2.0 and can be hosted on one KVM machine. Its pages give per-second
prices per vCPU and per GiB, pause and resume, and egress rules (*unread*:
[pricing](https://e2b.dev/pricing), [network](https://e2b.dev/docs/network/internet-access)).
[Daytona](https://github.com/daytonaio/daytona) claims sandboxes that start "in under 90ms", is
AGPL-3.0, and its README says since June 2026 that the repository is no longer maintained.
[Modal](https://modal.com/docs/guide/sandbox-networking) builds its sandboxes on gVisor, can block
all networking or allow listed address ranges, and passes secrets as variables or injects them into
HTTPS headers from outside the sandbox (*unread*; its license is closed).

- **Start time:** sub-second by each vendor's claim.
- **What the agent keeps:** nothing on the person's machine. The Claude login must travel to the
  vendor, which puts a credential the person signed in with on a third party's machine.
- **Network and secrets per workflow:** the best tools of the five: egress rules and secrets per
  sandbox, set by API.
- **Guard and hooks:** the daemon is on a laptop that binds only 127.0.0.1. A hook in the vendor's
  machine cannot reach it, so every hook and tool call would need a tunnel, or the daemon would have
  to poll the sandbox. Both change the PRD's architecture, "Agents outlive the daemon. Their MCP
  tools reach it through a stdio bridge on a local socket".
- **Cost and license:** a bill per second. As a scale, at e2b's listed rates (*unread*), a 2-vCPU,
  4-GiB sandbox for an hour costs about $0.17, before the model's tokens. The PRD's non-goals
  exclude "a hosted service or billing" for Priory itself, not a factory's use of one.
- **What breaks:** everything the microVM breaks, plus offline: Principle 5 says a machine that goes
  away loses nothing, and a laptop that sleeps loses its tunnel. [cloud-runs.md](cloud-runs.md)
  already chose, for work that runs elsewhere, to give up the hooks and judge only the pull request.
  A hosted sandbox would be that model again, with a vendor in place of Anthropic.

### Side by side

| | Harness's own | bubblewrap | Rootless container | Firecracker | Hosted |
| - | - | - | - | - | - |
| Start time | none added | not stated; measured by the first slice | not stated | 125 ms boot, plus the root file system | sub-second, by claim |
| Hides `~/.ssh` and `gh` login | only paths named | yes, by default | yes | yes | yes |
| Covers Claude's own tools and MCP servers | no | yes | yes | yes | yes |
| Network allowlist | built in | with a host proxy | with a host proxy | own tap device | built in |
| Hooks reach the daemon | unchanged | bind the socket | Linux only | relay over vsock | tunnel |
| Attach, screen, sweep, evidence | unchanged | unchanged | kill path and paths to watch | copy back | copy back |
| macOS | yes | no | through a VM | no | yes |
| License | the harness's | LGPL-2.1 | Apache 2.0 | Apache 2.0 | vendor's |
| Cost | none | none | none, or Docker Desktop | a KVM host | per second |

## The model

### A sandbox has a name, and a workflow turns it on

Built: [sandboxes.md](../daemon/sandboxes.md#a-workflow-turns-a-sandbox-on) describes it.

### What a jailed run sees

Built: [sandboxes.md](../daemon/sandboxes.md#what-a-jailed-run-sees) describes it. Every later
kind keeps its rule: every path is bound at the same path inside as outside.

### When the runner cannot jail

Built: [sandboxes.md](../daemon/sandboxes.md#when-the-runner-cannot-jail) describes it.

### What the jail does not stop

Built: [sandboxes.md](../daemon/sandboxes.md#what-the-jail-does-not-stop) lists it. Later slice 1
closes the network and later slice 2 the socket, for a sandbox that sets `network`. Open question 2
asks about the clone.

## The first slice: a bubblewrap jail per workflow

Built: [sandboxes.md](../daemon/sandboxes.md) describes it.

## Later slices

1. **A network allowlist.** Built:
   [sandboxes.md](../daemon/sandboxes.md#what-a-jailed-run-reaches) describes it. The proxy runs in
   the pane as the jail's parent, not in the daemon, so a run keeps its network while the daemon
   restarts. Refused hosts are trace records, read from the trace, so no table was added. A sandbox gains `network = ["api.anthropic.com",
   "github.com"]`. The jail cuts the network with `--unshare-net` and binds in the unix sockets of a
   proxy the daemon runs on the host, which allows those hosts only, as
   [sandbox-runtime](https://github.com/anthropic-experimental/sandbox-runtime) does. Each refused
   host leaves a trace record. This is the network half of
   [agent-credentials.md](agent-credentials.md)'s later slice 2.
2. **A socket per run.** Built, for a sandbox that sets `network` only, so a sandbox without it
   runs as before: [sandboxes.md](../daemon/sandboxes.md#the-runs-own-socket). The daemon binds one socket per jailed run, which takes only
   that session's hooks and tool calls, and binds it in in place of the shared one. A line that
   names another session, or a person's verb, is refused there.
3. **The harness's own sandbox, on macOS.** Not built. A sandbox with `kind = "harness"` writes the
   harness's sandbox settings: Claude's `sandbox` settings with the same paths and hosts, and
   Codex's `sandbox_mode`. It covers only commands, and the how-to guide says so, but it is the one
   kind that works on a macOS runner.
4. **A container kind.** Not built. `kind = "podman"` with an `image`, for a repository whose
   toolchain the host lacks, with `--userns=keep-id`, the same-path binds, a container named after
   the run that the kill path removes, and the agent's `memory` as a hard limit.
5. **Sandbox measures.** Not built. `priory report` gains each sandbox's start times, its failures
   to start by reason, and its jailed runs that ended `failed` or `blocked` beside unjailed ones, so
   a person sees what a jail costs.
6. Not built. **A sandbox for recipes and `run` actions**, once a factory asks to jail its own
   commands.

Firecracker and hosted services stay out of this list. Each replaces the worktree, and with it the
hooks, the screen and the sweep. A factory that wants a run elsewhere has
[cloud-runs.md](cloud-runs.md), which already says what Priory gives up for it.

## Open questions

1. **Do user namespaces work where runners run?** Some distributions restrict unprivileged user
   namespaces. The check passed in the container that built the first slice, bubblewrap 0.9.0 on
   Ubuntu, run as root. It was not run on the maintainer's runners or on CI, which does not install
   bubblewrap. Where it fails, the block reason names the distribution's setting, and the how-to
   guide says how to allow bubblewrap.
2. **Should a jailed run get its own clone?** The shared clone lets a run write other tasks' refs.
   A clone per task costs disk and a fetch. Recommendation: not in the first slice. Measure whether
   any jailed run touches a ref outside its branch, with the reflog, before paying for it.
3. **Should a jailed run keep Claude's whole home?** `~/.claude` holds every session's transcript,
   so a jailed run can read other tasks' conversations. Recommendation: yes in the first slice,
   since resume and trust need it. Revisit with a `CLAUDE_CONFIG_DIR` per factory if a factory's
   tasks must not see each other.
4. **Is this the second adapter of the runtime boundary?** No: a jail is a prefix, as the agents
   slice is, and the harness trait is untouched. Recommendation: no adapter trait until a container
   kind brings a second way to start and stop the agent.
5. **Which claims did this note not read?** The pages of e2b, Modal, Daytona's pricing, Docker
   Desktop's license and Mastra's metrics page could not be opened from the session that wrote it.
   The recommendation does not rest on any of them. Recommendation: read them before a later slice
   cites one.
