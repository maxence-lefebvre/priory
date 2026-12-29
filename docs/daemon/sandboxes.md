# Sandboxes

A workflow can start its runs' agents in a sandbox: a bubblewrap jail around the task's worktree. A
jailed agent sees its worktree and the few files it needs, and not the rest of the person's files
or the daemon's variables. To turn a sandbox on, follow
[How to jail a workflow's agents](../jailing-a-workflow.md). The design is in
[the design note](../design/sandboxes.md).

## A workflow turns a sandbox on

`factory.toml` declares each sandbox in [`[sandboxes.<name>]`](../reference/factory.md#sandboxesname),
and a workflow names one with [`sandbox`](../reference/workflows.md#top-level-keys). Every model
step of the workflow starts its agent in the jail, debate turns included.

A shared agent's run follows the workflow of the task it serves, so one conversation can run jailed
for one task and not for another. So does a lead's or an investigator's run, since its prompt holds
that task's agent's words: the lead that answers a jailed task's ask, and the investigator of its
`consult`, start in the same jail. An investigator's MCP servers start inside it too, so a server
that reads files under the home, such as its login, needs them in the sandbox's `read` or `write`.

Code steps, recipes, `record` commands, a human step's `command` and an idle compaction stay on the
host: they are the factory's own commands, not the agent's.

## What a jailed run sees

Every path is bound at the same path inside as outside, so a path a hook sends, a path a person
trusted and a path the sweep reads in `/proc` mean the same file on both sides.

| Path | Inside the jail |
| ---- | --------------- |
| `/` except `/home`, `/root`, `/tmp` and `/run/user` | read-only |
| `/home`, `/root`, `/tmp`, `/run/user` and `$HOME` | a new empty folder in memory, with only the binds below |
| `/dev` and `/proc` | the host's devices, and the jail's own processes |
| the container engines' sockets and folders: `docker.sock`, `docker`, `containerd` and `podman` under `/run` and `/var/run` | hidden, each one that exists, since an engine starts a container with the host's network and files |
| with `network` set: `/run`, `/var/run`, `/var/tmp` and `/nix/var/nix/daemon-socket` | a new empty folder in memory, with `/run/current-system` and `/run/wrappers` put back read-only when they exist, and the binds below |
| the task's worktree | read-write |
| the clone's git folder under `repos/` | read-write, since a commit writes there |
| the clone's `config`, `config.worktree`, `commondir` and `hooks`, its `worktrees` folder, and the links from the task's worktree to them | read-only, except the task's own folder in `worktrees` |
| Claude Code's home: `CLAUDE_CONFIG_DIR`, else `~/.claude` and `~/.claude.json` | read-only: the login, settings, plugins and trusted folders |
| its `projects` folder | read-write: the transcripts |
| its `session-env` and `shell-snapshots` folders | a new empty folder in memory |
| Codex's home: `CODEX_HOME`, else `~/.codex` | read-write: the login, sessions and trusted folders. Priory's trust profile in it, `priory-trust.config.toml`, is read-only |
| the folder of the state file `PRIORY_DB` names, and its link's target folder | a new empty folder in memory, with only the binds below it, even where a bind above names the same folder |
| the run's MCP configuration and system prompt files, Priory's binary, the factory's skills and memories folders | read-only |
| the harness's program, when it lives under a hidden folder such as `~/.local/bin` | its folder read-only, and its link |
| for a run that starts under direnv ([sessions.md](sessions.md#with-trust_worktrees)): the run's `direnv/<session>/` folder in Priory home, the person's `direnvrc` and `lib` it links to, and the `direnv` program as the harness's | read-only |
| the daemon's socket folder | read-write, or with `network` set, the run's [own socket folder](#the-runs-own-socket) in its place, read-only |
| `spools/<session>/` in Priory home, the run's own spool | read-write |
| `news/<session>/` in Priory home, where the daemon marks news for the run's hook | read-only |
| the sandbox's `read` and `write` paths | as declared, skipped when missing |
| `upgrade/` and `diffs/` in Priory home: an upgrade's next binary, and the mirror the diffs a person reviews come from | a new empty folder in memory, even where a sandbox path names the home |

A write anywhere else lands in the jail's own folders in memory, and is gone when the run ends.

The read-only paths are the ones a process on the host runs code from. Git runs the hooks,
`core.sshCommand`, filters and credential helpers that the clone's `config` names, and a worktree's
`.git` file and any `commondir` lead git there. So the jail writes a missing `commondir` as `.` and
a missing `config.worktree` empty, then binds them read-only. Outside a jail an agent can write the
clone's `config`, which the daemon's git then reads. Claude Code runs what its settings name, and its
shell sources the scripts in `session-env` and `shell-snapshots`, so a run writes its own in memory.
The daemon's git runs with `core.hooksPath=/dev/null` and `core.fsmonitor=false`, jailed or not.

The pane's command is the [agents slice's](room.md#agents-slice) scope, so every jailed process stays in
`priory-agents.slice`, then `bwrap` with these binds and `--die-with-parent`, `--new-session` and
`--unshare-pid`, then a shell that clears the variables, then the harness. The network is shared,
unless the sandbox sets `network`, as the next section says.

## What a jailed run reaches

A sandbox that sets [`network`](../reference/factory.md#sandboxesname) gives the jail no network of
its own: `bwrap` adds `--unshare-net`, so the jail holds only its own loopback. Set, even empty, the
list names the only hosts the run reaches:

```toml
[sandboxes.jail]
kind = "bwrap"
network = ["api.anthropic.com", "github.com", "*.githubusercontent.com"]
```

Each entry is a host name, or `*.` and a name for every name under it but not the name itself, with
`:port` when the port is not 443. An address is refused, as is `*.` before a top-level domain.

Upgrade every runner before you set `network`. A release before it refuses a factory that sets it
and keeps its last good factory, whose sandbox has no list, so its runs keep the full network.

The pane's command starts `priory sandbox proxy` on the host as the jail's parent, so the jail ends
with it. Inside, `priory sandbox relay` listens on the jail's loopback and carries each connection
to the proxy over a unix socket. The relay sets `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and their
lowercase forms to itself, and `NO_PROXY` empty, so every program that reads them, such as Claude
Code, git, gh, cargo and pnpm, goes through it. For each connection the proxy:

1. reads a `CONNECT host:port` request, and refuses any other, such as a plain `GET`;
2. refuses an address in place of a name, and a name or port the list does not hold;
3. resolves the name itself, once, and refuses it when any of its addresses is loopback, private,
   link-local, shared, multicast, reserved or a documentation range, or an IPv6 form of one;
4. connects to the address it checked, never to the name again;
5. reads the client's first TLS message, and closes the tunnel when it asks for another name, for
   none, or when a client of port 443 speaks no TLS. A client of another port that waits for its
   server to speak first, as SSH does, gets its tunnel after a second.

A refused connection gets `403 Forbidden` and a line that says why, which `curl` shows. The proxy
sends each refused host and port to the daemon once per run, with the command line in the jail
that opened it. The daemon writes a
[`factory.sandbox.refused`](../trace-schema.md#factorysandboxrefused) record, and `priory task`
shows it. A run records 100 refusals, then one that says more came, and no more:

```text
sandbox refused registry.npmjs.org:443 for run 7: not in the sandbox's network list, asked by node /usr/bin/pnpm install
```

To allow it, add the host to `network`, which the daemon reloads, and resume the task.

### The host's sockets

A network namespace cuts the network, but not the host's unix sockets: a read-only bind does not
stop a connect. So a jail with `network` set empties the folders the host's services keep their
sockets in: `/run`, `/var/run`, `/var/tmp` and the Nix daemon's. The system bus, the resolver and
the Nix daemon are then out of reach. `/etc/resolv.conf` may link into `/run` and lead nowhere,
which changes nothing, since the jail has no route to a resolver either. Every jail, with or without
`network`, hides the container engines' sockets.

A socket in another folder that the run can write to, or that grants any user, stays reachable.

### The run's own socket

A run whose sandbox sets `network` also gets a socket of its own. The daemon binds it in
`runs/<home>/<session>/` of its socket folder, both hashes, so two homes of one user never share
one, and the jail binds that folder, read-only, in place of the
socket folder. So the run's hooks and its `priory` MCP server find it at the daemon's socket path,
and see no other socket. The daemon refuses a line on it that names another run's session or
another task, any person's write, such as `act` or `answer`, and any outside session's call:

```text
act: only a person or an outside session sends it, and this socket takes only run priory-7-a1b2's lines. Priory changed nothing.
```

The daemon checks each line of a jailed run's own spool the same way, with the session the spool
belongs to, and drops the refused lines when it applies the spool.

A restarted daemon binds each run's socket again. It removes one five minutes after its session has
neither a live run nor a kept process. A kept process that started in another sandbox, or with
another `network` list, than a new run would get stops when its task wakes, with the reason
`sandbox`, and a new run starts in the current sandbox.

### The ways round, and what holds

| Way round | What happens |
| --------- | ------------ |
| An address in place of a name, such as `https://140.82.112.3` | Refused: the proxy allows names only |
| A listed name that resolves to a private address, or to one the second time | Refused when any address is not public. The proxy resolves once and connects to the address it checked |
| A redirect to an unlisted host | The client's next `CONNECT` names that host, and the proxy refuses it. The proxy follows no redirect itself, since it refuses plain HTTP |
| Another host inside an allowed tunnel | Refused when the TLS hello names it. See the limit below |
| DNS | The jail has no route to a resolver, and the resolver's socket under `/run` is hidden. A program that resolves a name itself fails, and only the proxy resolves |
| A host service's unix socket, such as the system bus or a listener in `/var/tmp` | Hidden: see [The host's sockets](#the-hosts-sockets) |
| A file the run inherits | The jail starts with only the pane's terminal. The proxy's socket leads to the proxy alone |
| Unsetting `HTTPS_PROXY`, or `NO_PROXY=*` | The program then has no route at all, so the connection fails |
| git over SSH | Port 22 has no route, and the jail holds no key. Use an `https` remote, or list `host:22` |

What the proxy cannot stop:

- **What a listed host accepts.** A run can send what it reads to a listed host that stores data,
  such as a gist or an issue on `github.com`. List only the hosts a step needs.
- **Another name behind the same front.** TLS is not opened, so a request inside a tunnel to a listed
  host that names another site in its HTTP `Host` header, as domain fronting does, reaches that
  host's servers. An encrypted client hello hides the real name the same way.
- **A listed port that is not HTTPS.** A tunnel to `host:22` carries whatever the run sends.
- **The timing of connections.** A run can signal by when and how often it connects to a listed host.

## What a jailed run keeps

The shell in the jail runs `env -i` with only these variables, each when it is set: `PATH`, `LANG`,
`TERM`, `HOME`, `XDG_RUNTIME_DIR`, `PRIORY_HOME`, `PRIORY_SESSION`, `PRIORY_SPOOL`, the variables
Priory gives the run (such as `PRIORY_GUARD`), `CLAUDE_CONFIG_DIR` or `CODEX_HOME`, `DIRENV_CONFIG`
under direnv, and the sandbox's `env`.

So a jailed run holds no other daemon variable, such as a webhook secret, and `priory check` refuses
an `env` that names a variable the factory reads a secret from. The jail empties the state file's
folder, and a state file directly in `/` blocks the jailed task, since the jail cannot hide it.

Hooks and the `priory` MCP server reach the daemon over its socket, so the guard, signals and tool
calls work as unjailed. A hook that finds no daemon appends to the run's own spool, which the next
daemon applies after `signals.spool` (see [signals.md](signals.md)).

## When the runner cannot jail

When any workflow turns a sandbox on, the daemon checks once at start that
`bwrap --ro-bind / / true` exits 0. When a sandbox sets `network`, it also checks
`bwrap --unshare-net --ro-bind / / true`, and only the tasks of such a sandbox block when that
fails. On a runner where it fails, or that is not Linux, a jailed task
never starts unjailed. It blocks with:

```
workflow implement needs sandbox jail, and this runner cannot start bubblewrap: <bwrap's error>
```

Tasks of other workflows run. A person can install bubblewrap, restart the daemon and resume the
task, give it to another runner with `priory give`, or remove `sandbox` from the workflow.

`priory runs` shows each run's sandbox, and each model step's
[`factory.step.ended`](../trace-schema.md#factorystepended) record carries `sandbox` and
`session_start_ms`, the time from the run's launch to its `SessionStart`.

## What the jail does not stop

- **The network,** unless the sandbox sets `network`. The run reaches any host. It cannot read the
  person's keys, but it can send out what it can read: the worktree and the harness's login.
- **The socket.** A line written to the daemon's socket by hand is a call no guard reads, as
  [guard.md](guard.md#how-a-command-is-read) says. The daemon still refuses a person's tool, such
  as `claim` or `answer`, from a jailed run's process
  ([tools.md](tools.md#who-calls-a-persons-tool)). A sandbox that sets `network` gives the run
  [its own socket](#the-runs-own-socket), which also refuses another run's session.
- **The clone.** The run can write other tasks' refs and objects in the shared clone, so a later
  step of another task can build on what this run wrote.
- **Code steps.** A code step runs on the host, with the full network, and runs what the agent
  wrote in the worktree, such as its tests or its build script.
- **Requests.** A run can request a task in a workflow that sets no sandbox, whose run then has
  the full network.
- **The harness's home.** The run can read its login and every session's transcript. A Codex run can
  write `config.toml`, which names the commands Codex runs.
- **The worktree.** Code steps, and a person who opens the worktree, run what the run wrote there.
- **The headless calls.** The stall handler, the summarizer and a judge run outside any jail. They
  get no tool and no [file mentions](guard.md#file-mentions), so they read only their prompt.

Known limits:

- `--new-session` detaches the agent from the pane's terminal, so a resize does not reach it.
- The tests run the jail with a fake `claude`, not with Claude Code or Codex.
- Claude Code cannot save its settings, plugin caches, `~/.claude.json` or a refreshed login inside
  the jail, so it runs on the login it started with.
- The run's git cannot change the clone's config, so `git push -u`, `git remote add` and
  `git branch --set-upstream-to` fail inside the jail.
