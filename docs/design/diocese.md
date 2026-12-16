# The diocese

This note designs the diocese: a small rented VM that is always on and holds what every runner
shares. A diocese oversees many priories, as this VM serves the Priory daemon on every runner. It
holds the log, the intake, the trace store and a public MCP gateway that cloud runs reach as an
HTTP MCP server, with a run grant as their bearer token. Two runners, the desktop and a second machine, keep running the agents. The
note builds nothing. It holds what exists, the target, its security and failure modes, the VM's
size and cost, the open questions with a recommendation each, and six slices that each ship alone.

Status: built. The code of all six slices is on main: the log copy, the intake's role and watches
([watches.md](../intake/watches.md#where-the-list-comes-from)), the diocese heartbeat
([runners.md](../daemon/runners.md#a-log-outage-with-a-diocese)), Web Push from the hub
([serve.md](../daemon/serve.md#several-runners)), and the gateway that cloud runs call
([cloud.md](../daemon/cloud.md#through-the-gateway)). Renting and running the VM is a person's
work, and slice 4's optional task detail from another runner is not built.

## What exists today

- **Runners own tasks through the log.** Each runner reads every message of the log, and the first
  claim of a key in the log wins it. Each daemon publishes `priory.runner.alive` once a minute, and
  a runner's lease ends 30 minutes after its last one. Only a `waiting` task moves to another runner
  when the lease ends; a `kept` task stays. On Postgres, each message takes the time the database
  stored it, so leases compare one clock
  ([runners.md](../daemon/runners.md#holds-and-leases),
  [ADR 0003](../adr/0003-runners-own-tasks-through-claims-and-leases-on-the-shared-log.md)). A
  daemon reads the log on its tick, once a second.
- **Each runner keeps its own state.** Its tasks, asks, runs and waits live in its own state file,
  `PRIORY_DB`, next to its tmux server and worktrees ([runners.md](../daemon/runners.md#every-runner-reads-the-whole-log)).
- **The log lives on the desktop.** It is a Postgres container bound to `127.0.0.1`. The second
  machine reaches it through a reverse ssh tunnel that the desktop starts, so nothing listens
  beyond loopback on either machine ([adding-a-second-machine.md](../adding-a-second-machine.md)).
  The log's password is also the power to approve on every runner, since a message on the log is
  applied as a person's answer. When the desktop sleeps, the log is gone for both runners.
- **A runner cut off from the log keeps going.** Its started tasks run on, no `waiting` task
  starts, and its claims, holds and alive messages queue until the link is back
  ([runners.md](../daemon/runners.md#a-runner-cut-off-from-the-log)).
- **The intake runs on a runner.** `priory intake` polls GitHub, Linear and Slack and publishes
  events ([intake/README.md](../intake/README.md)). Each runner's daemon posts the waits, holds,
  subscriptions and task branches its intake would watch as `priory.watch.posted`, and the intake
  reads them from the log, so it watches every runner's waits. With no posting on the log, it reads
  them from the state file that `PRIORY_DB` names ([watches.md](../intake/watches.md)). Its other
  reads, such as red merges and its poll health, still need that state file. Webhook deliveries
  reach the daemon's server instead, and a trigger's `pre` script runs on the machine that took the
  event ([pre.md](../intake/pre.md#where-it-runs)).
- **The server listens on loopback.** `priory serve` and the daemon's `[serve]` refuse a
  non-loopback `listen` unless `public = true`, speak plain HTTP and check one bearer token,
  `PRIORY_TOKEN`. A phone reaches one machine through `tailscale serve`
  ([serve.md](../daemon/serve.md#beyond-this-machine)).
- **Tools reach the daemon over its socket.** A run's MCP server, `priory mcp --session <id>`, is a
  stdio process that sends each tool call to the daemon's Unix socket. `priory mcp --outside`
  serves the desk to a person's own session ([tools.md](../daemon/tools.md)).
- **A cloud run reports only by a branch push.** A Claude cloud session cannot reach the socket, so
  it has no `ask`, `wait` or `result`, unless slice 6's gateway is on. The daemon polls `origin`
  for the run's branch and stores the outcome `pushed`. The branch name is all that ties a push to
  its run
  ([cloud.md](../daemon/cloud.md), [cloud-runs.md](cloud-runs.md),
  [ADR 0005](../adr/0005-a-cloud-run-reports-by-pushing-a-branch-the-daemon-polls.md)).
- **Local runs load no connector.** Priory starts each Claude Code run with `--strict-mcp-config`,
  under which Claude Code loads none of the account's claude.ai connectors. An agent's
  `connectors` key drops the flag for the connectors it names
  ([claude-ai-connectors.md](claude-ai-connectors.md)). A session that `claude --cloud` starts
  loads none of them either, as open question 1's test found.
- **R8.5 is partly built.** Every runner's asks and tasks show on every desk, actions on another
  runner's task travel through the log, and `priory daemon --view-only` serves them from a machine
  with no runner file ([runners.md](../daemon/runners.md#a-machine-that-only-views)). An approval
  ask carries its plan, so every desk shows the plan it approves. Every desk also shows each task's
  state, its runs and merges, and the person's acts on every runner's asks. A task's other detail
  still shows only on its runner, and no view is served from a machine that stays on
  ([views-from-any-machine.md](views-from-any-machine.md#later-slices)).
- **Traces leave by OTLP.** The daemon sends its step records as spans to the `otlp` URL in
  `[telemetry]`, `http://127.0.0.1:4318` in the examples ([trace.md](../daemon/trace.md)).

## The target

### What runs where

| Part | The diocese VM | Each runner |
| ---- | ---------- | ----------- |
| The log | Postgres, on the private network address only | a client, through `PRIORY_LOG_URL` |
| The intake | `priory intake`, with read-only GitHub, Linear and Slack tokens, and the Slack shortcut's tokens | none |
| Views | `priory daemon --view-only`, its web view on the private network | its own daemon and web view, as today |
| The gateway | `priory gateway`, behind a TLS proxy on port 443 | none |
| Traces | OpenObserve, on the private network address only | the daemon's OTLP export points at it |
| Daemon, tmux, worktrees, state file | none | as today |
| GitHub writes: push, comment, pull request, merge | none | `gh`, signed in on the runner |
| Harness logins: `claude`, `codex` | none | as today |

The diocese runs no agent. Each runner keeps its daemon, tmux server, worktrees and state file, so a
task's runs, sessions and terminal stay where they are today.

### The network

The three machines join one Tailscale tailnet. The Runner concept already names a runner by its
Tailscale hostname, and `tailscale serve` already carries the web view to a phone. Plain WireGuard
works too, with the peers' keys kept by hand.

- Postgres listens on the diocese's tailnet address only, and its `pg_hba.conf` accepts that range only.
  The runners reach it directly, and the reverse ssh tunnel goes away.
- The tailnet's access rules let each runner reach the diocese's Postgres, OTLP and web view ports, and
  let the diocese reach no runner. A runner opens every connection.
- The VM's provider firewall opens port 443 only, for the gateway. ssh is reachable on the tailnet
  only.

### An MCP call from a cloud session

The gateway is the first part of Priory that a machine outside the factory reaches. It never calls
a runner. It hands each call to the runner that owns the task through the log, as `priory answer`
and `priory give` already hand writes to another runner.

1. Once a cloud run's session started, its runner makes a run grant: the session, the task, the
   run, the runner and a deadline. It publishes `priory.run.granted`. The repository's `.mcp.json`
   declares the gateway's MCP server, and the cloud environment holds the cloud key.
2. The session calls `ask`, `wait` or `result` on the gateway's MCP server, which sends the key as
   `Authorization: Bearer` and the session's id as `X-Priory-Session`.
3. The gateway checks the key and finds the grant by the session. The gateway reads
   the log as its own consumer, `priory.gateway`, and keeps the grants, claims and replies it needs
   in a state file of its own. It refuses a grant that is unknown, past its deadline or revoked, and a tool
   other than `ask`, `wait` and `result`.
4. It reads the task's claim. When the owner is not the grant's runner, it refuses the
   call.
5. It publishes `priory.run.called` with a call id, the grant, the tool and its arguments, and waits
   for the reply.
6. The owner reads the call on its next tick, within about a second. It applies it in one
   transaction, through the same checks as a call on its socket, and publishes `priory.run.replied`
   with the call id and the tool's text or error.
7. The gateway reads the reply from the log and answers the session. With no reply within 40
   seconds, the same bound a run's MCP server waits on the socket, it answers that the runner is
   away. The call id makes a retry apply once.

`ask` and `wait` end the session's turn, as they end a local run's turn. When the answer or the
event arrives, the runner wakes the session with `claude -p MSG --cloud ID`, as
[cloud-runs.md](cloud-runs.md#later-slices) plans for asks. `result` ends the step. The runner
still takes the code from the run's pushed branch, so the branch push of ADR 0005 stays the way
code arrives. `result` adds outcomes other than `pushed`, so a cloud step can route them as a
local step does, and `priory check` stops limiting a cloud step to `pushed` and `failed`.

### A task that moves

A run grant names one runner. A cloud run's task is `kept`, so it moves only when a person gives it
with `priory give --force`. A task that moves starts over at its workflow's start on the new owner
([runners.md](../daemon/runners.md)), so the new owner starts a new cloud run with a new session
and a new grant. The old grant stops working at once: the gateway refuses a call whose grant names a
runner that no longer owns the task, and the old owner publishes `priory.run.revoked` when it drops
the task.

The old session keeps running until its deadline, since no command stops a cloud session. Only a
runner signed in to the same Claude account can send it a message with `claude -p MSG --cloud ID`.
So both runners sign in to one Claude account, and the new owner tells the old session to stop.
With two accounts, the old session runs until it ends on its own, and its calls are refused.

## Security

The gateway is Priory's first listener beyond loopback. It serves only what a cloud run needs.

### Scopes

| Who | Signs in with | Reaches |
| --- | ------------- | ------- |
| A cloud session | a run grant, as a bearer token | `ask`, `wait` and `result` of its own task, while its run is live |
| A person, from slice 4 | the web view's token, `PRIORY_TOKEN`, on the tailnet only | the desk and the views of every runner |
| A person, if a later slice serves the view publicly | a sign-in that slice designs | the same |

Every cloud session holds a grant, so the gateway's MCP endpoint never serves the desk: a session
that could reach it could answer its own asks. The person's desk stays on the web view, on the
tailnet with its token from slice 4 (open question 4).

### Sign-in and tokens

A cloud session loads no claude.ai connector (open question 1), so the gateway runs no OAuth. A run
grant's token is the only credential it takes.

- A token is 128 random bits from the kernel. `priory.run.granted` carries its SHA-256 and the
  grant's lifetime in seconds. The deadline counts from when the log took the message, so a
  runner's clock never sets it.
- The gateway looks up the hash of each request's bearer token, and refuses a token that matches no
  grant, a grant past its deadline, and a revoked grant, with `401`.
- `priory gateway revoke GRANT` publishes `priory.run.revoked`, and the gateway refuses the grant
  from its next read of the log, within a second. While the gateway cannot read the log for over
  10 seconds, it answers `503` to every call, so a revocation it has not read never leaves a grant
  working. A grant message it cannot record is skipped with an audit line, so it never blocks the
  messages after it. A revocation it cannot record is not skipped: the gateway stops reading there
  and answers `503` until it records it.
- A run grant lasts until its run ends or its step's `timeout`, whichever comes first. The runner
  publishes `priory.run.revoked` when the run ends.

### Secrets on the diocese

| Secret | Its power |
| ------ | --------- |
| The superuser's password | any message on the log, so an answer on any runner; held by nothing that runs |
| The intake's database role | publishes only the event types the intake publishes, as Database roles says |
| The gateway's database role | publishes only `priory.run.called` |
| The view daemon's database role | publishes answers, dismisses and task actions, so it approves on any runner |
| A read-only GitHub App installation token per resource owner, each in the file that the owner's variable in `[intake] github_tokens` names as `@<path>` | reads issues, pull requests, checks and contents of that owner's repositories |
| Linear and Slack read tokens | reads what the triggers watch |
| The Slack shortcut's tokens, `SLACK_APP_TOKEN` and `SLACK_BOT_TOKEN` | opens a Socket Mode connection with `connections:write`, opens the form with `views.open`, posts to the shortcut's `response_url` ([slack.md](../intake/slack.md#message-shortcut)) |
| Webhook secrets, once webhooks move to the diocese | accepts a forged delivery |

The intake reads GitHub through `gh api`. An installation token covers one resource owner, so
`[intake] github_tokens` maps each owner to a variable in the intake's service environment, such as
`GH_TOKEN_ACME=@/etc/priory/gh/acme.token`. The intake reads that file at each call and passes the
token to `gh` as `GH_TOKEN` for that owner's repositories only, whether a trigger or a runner's wait
names them, so `gh` is never signed in there. A timer refreshes each file before its hourly token
expires, without restarting the intake ([github-polling.md](../intake/github-polling.md#tokens)).
The app reads as its bot, so the diocese's `factory.toml` must set `[intake] github_login` to the
login the runners post as, or agents' comments start feedback tasks on themselves. Every GitHub
write stays on the runners: pushes, comments, pull requests and merges use each runner's own `gh`.
The Slack shortcut is the diocese's one write to a source: a form and an ephemeral reply.

Each service runs as its own Unix user, with its own environment file, so the gateway cannot read
the intake's tokens or the view daemon's database password.

### Database roles

Today one password reaches the log, and it can publish any message, so whoever holds it approves on
every runner ([adding-a-second-machine.md](../adding-a-second-machine.md#limits)). The gateway is
the public listener and publishes to the log, so it must not hold that password. Each part gets a
Postgres role of its own:

| Role | May read | May publish | May move the cursor of |
| ---- | -------- | ----------- | ---------------------- |
| One per runner | every message | any message, as today | `priory.<runner>` |
| The view daemon | every message | answers, dismisses and task actions | `priory.view.<hostname>` |
| The intake | every message | the source events and requests its triggers make: never an answer, claim, hold, give or alive message | `priory.intake` |
| The gateway | every message | `priory.run.called` only | `priory.gateway` |

A row security policy on `priory_log_messages` checks the `type` field of each inserted message
against the role's list, and one on `priory_log_cursors` checks the consumer. A restricted role may
insert only the `output`, `id`, `published` and `message` columns: with `seq` it could insert a
message at seq 2^63-1 and push every reader's cursor past all later messages. A restricted role
skips the schema step a client runs on connect, since it may not create tables. Slice 2 builds both
with the intake's role, and slice 5 adds the gateway's with `priory log gateway-role ROLE`. The view
daemon's follows in its own change.

Each restricted role holds a capped number of connections: the intake's 3, its one and two spare
for a restart, and the gateway's 10, one per write worker, its read of the log and one spare. A
connection the cap refuses is an error its caller retries, not an outage. Running the role's SQL
again upgrades a role an older version made.

A restricted role still takes the advisory lock that orders publishes, since it publishes. Postgres
grants the advisory lock functions to every role, and no grant can limit one key. So a restricted
role can take that lock and stall every publisher: `pg_advisory_xact_lock` until its transaction
ends, and `pg_advisory_lock` until it unlocks or its session disconnects. The role's connection cap
bounds how many sessions do it; a person ends one with `pg_terminate_backend`.

### What an attacker with the VM gets

Root on the diocese reads and writes the log. So it can answer any ask on any runner, request tasks,
and give tasks away. Through those, it steers what agents do on the runners with their permissions.
It also reads the intake's tokens, the traces and the audit log. It cannot push to GitHub, open
a shell on a runner, or read a runner's state file, since the diocese reaches no runner.

Code execution in the gateway, through a bug in its HTTP handling, gets the gateway's Unix
user and its database role. It can then:

- publish `priory.run.called` for any live grant, so call `ask`, `wait` or `result` for any running
  cloud run, and end its step with any outcome that the step routes to. The runner still refuses a
  key the gateway's schema does not list, such as `ask`'s `command`, and a `wait` on anything but
  time or a pull request of the task's own repository;
- read the log, so every task's events, asks and answers;
- record grants of its own in its state file, which reach only the gateway.

It cannot answer an ask, claim, give or approve, and it cannot read the intake's tokens. A step
that a cloud run ends still leads to the human step before `open-pr`, so a forged `result` cannot
merge code.

This is the same power the log's password grants today. The diocese moves it from a desktop to a VM on
the internet, so the VM runs nothing else: unattended security updates, ssh on the tailnet with
keys only, no password login, and the one public port. Signed answers, which a runner checks
against a person's key, would take approval power away from the log. They are a later design.

### Backups, TLS, rate limits and the audit log

- **Backups.** A nightly `pg_dump`, encrypted with a public key whose private key is off the VM, is
  copied to object storage outside the VM's provider. A runner restores the latest one into a
  scratch container once a month. OpenObserve's data is not backed up: losing a few days of spans
  loses no task.
- **TLS.** A TLS proxy with an ACME certificate on a domain the owner holds, such as Caddy, ends TLS
  on port 443 and forwards to the gateway on `127.0.0.1`. The gateway keeps `serve`'s rule: it
  listens on loopback only.
- **Rate limits.** 10 refused requests a minute in all, since behind the TLS proxy every request
  comes from loopback. 60 calls a minute per grant. Both answer `429` with `Retry-After`. Request
  bodies up to 64 KB, and at most 128 calls waiting on a reply at once from slice 6, when a call
  first waits on a runner. A grant hands at most 6 new calls a minute to its runner, each with
  arguments of at most 8 KiB that its tool's schema lists, so one token writes at most 48 KiB a
  minute to the log. The gateway checks this before it publishes. It prunes its calls and replies
  once their grant ends.
- **Call scope.** The runner checks each call it is handed, whoever published it. It refuses a key
  the gateway's schema does not list, so a cloud session never proposes a command a person might
  approve with one click. The schema's `result` has no `batch` or `branches`, so a cloud session
  never plans a batch or names the branches `open-pr` opens pull requests for. It serves a `wait` only on time, or on a pull request, its checks or its
  review in the task's own repository, so a cloud session never takes over a Slack thread, a Linear
  issue or another repository's pull request.
- **Audit log.** Each refusal, each MCP call and each skipped grant message is one JSON line on the
  diocese, with the time, the grant, the tool, the status and the outcome, and from slice 6 one span
  in OpenObserve. Refusals past the limit write one line a minute in all. A call's arguments and
  the token are never logged, and a tool or method name keeps at most 64 bytes.

## Failure modes

| Failure | What keeps working | What stops | Back to normal |
| ------- | ------------------ | ---------- | -------------- |
| The VM is down | Each runner's started tasks, local asks answered on that machine, local runs' tools | New events, new claims, `waiting` tasks, cross-runner answers and gives, the gateway, the tailnet view | Runners publish their queues in order when it is back; the intake polls from its last cursor |
| One runner's link to the diocese is down | The same, on that runner; everything on the other | That runner's claims and starts | As today's tunnel cut: it reads the log before any run |
| A runner is away past its 30-minute lease | Its `kept` tasks wait for it | Its `waiting` tasks move to the other runner | Its tasks that moved are dropped with `moved to runner <name>` |
| The gateway is down | Cloud runs still push their branch | Cloud runs' `ask`, `wait` and `result` | The session retries; the call id applies a retry once |
| Clock skew | Leases use Postgres's clock | Token expiry is wrong by the VM's skew | chrony on the VM |
| Slow Postgres over the WAN | Everything, slower | Nothing, below the `[log]` `timeout` of 10 seconds | |

Notes on each:

- **The VM is down.** This is today's desktop-asleep case for the second runner, now for both. A
  cloud run whose gateway call fails can still end its step by pushing its branch, so ADR 0005's
  channel is also the fallback. A webhook delivery that fails is caught by the next poll.
- **An outage longer than 30 minutes moves `waiting` tasks.** When the log comes back, the first
  runner to publish an alive message sees the other's last alive message 30 minutes old, and claims
  its `waiting` tasks before the other's queued alive message lands. No task runs twice, since only
  never-started tasks move, but tasks shuffle for no reason. The same happens today when the
  desktop holding the log sleeps. Slice 3 fixes it with a diocese heartbeat: the diocese's view daemon
  publishes `priory.diocese.alive` once a minute. A lease does not run across a gap in the heartbeats,
  which means the log was down. When both runners sleep and the diocese stays up, the heartbeats go on,
  so the runners' leases end as they do today, and a runner that wakes first takes the other's
  `waiting` tasks.
- **A runner away.** A cloud run owned by that runner keeps working in its session, but its calls
  get "runner away" after 40 seconds. Its branch push waits on GitHub until the runner polls again.
- **Clock skew.** Postgres stamps alive, claim and held messages, so the runners' clocks never decide
  a lease. The diocese's clock decides token lifetimes, grant deadlines and TLS, so it runs chrony. Run
  grant deadlines travel as durations and take the log's time when stored.
- **Latency.** A publish takes the log's advisory lock and inserts in one transaction: three round
  trips, about 100 ms at a 30 ms round trip. A runner publishes about one message a minute and
  reads once a second, so two runners and the diocese make a few queries a second. A claim is first in
  the log, so the runner nearer the diocese wins a race slightly more often. With the diocese between them,
  neither runner is favored by being next to the log, as the desktop is today.

## Sizing and cost

What the diocese's parts need, estimated, to be measured in slice 1:

| Part | Memory | Disk |
| ---- | ------ | ---- |
| Postgres with the log | 512 MB to 1 GB | 1 GB, growing slowly: alive messages add about 2,900 rows a day for two runners |
| `priory intake` | 100 MB | its checkout of the factory |
| `priory gateway` and the view daemon | 200 MB | a state file of a few hundred MB |
| OpenObserve, single node | 1 to 2 GB | 5 to 20 GB for 30 days of spans |
| Tailscale, the TLS proxy, the OS | 300 MB | 5 GB |
| Total | about 3 GB at peak | about 30 GB with room |

So 4 GB of memory is the floor and 8 GB leaves room for OpenObserve's queries.

Approximate monthly prices, excluding VAT, checked on 2026-11-26 from third-party price trackers.
The providers' own pages win over this table, and Hetzner raised its prices twice in 2026.

| Option | vCPU | Memory | Disk | About |
| ------ | ---- | ------ | ---- | ----- |
| Hetzner CX33, x86, cost-optimized line | 4 | 8 GB | 80 GB | 9 EUR with IPv4, often out of stock |
| Hetzner CAX21, Arm | 4 | 8 GB | 80 GB | 11 EUR with IPv4 |
| Scaleway DEV1-M, x86 | 3 | 4 GB | block storage billed apart | 15 EUR, about 20 EUR with IPv4 and 40 GB |

Recommendation: the Hetzner CAX21. It fits the budget with 8 GB. It needs an aarch64 build of
`priory`, and Postgres and OpenObserve publish Arm images. Take the CX33 when it is in stock and an
x86 build matters more.

## Open questions

Decided on 2026-11-26: the owner took every recommendation below, and question 1's test ran.

1. **Does a `claude --cloud` session load the account's connectors?** Answered on 2026-11-26: no. A
   fresh cloud session listed only its built-in remote tools, and no Linear, Slack, Notion or
   Sentry connector, loaded or deferred. So slice 6 uses an HTTP MCP server in the cloud
   environment's settings, with the run grant as a bearer token, and slice 5 runs no OAuth.
   [claude-ai-connectors.md](claude-ai-connectors.md) and the MCP servers row of
   [cloud.md](../daemon/cloud.md#what-still-applies-and-what-a-cloud-run-gives-up) say so.
2. **One `priory gateway` command, or a separate service?** Recommendation: a command of the
   `priory` binary. It shares the log trait, the tools' schemas and the release, and a separate
   service would copy the tool contract. Slice 5 needed no new dependency.
3. **A GitHub OAuth app, or a GitHub App, for sign-in?** No longer needed by slice 5, since the
   gateway takes run grants only. It returns if a later slice serves the view publicly.
   Recommendation then: an OAuth app with no scope. Sign-in needs identity only, and an OAuth app
   needs no installation on any repository. A GitHub App is worth it later if it replaces the
   intake's read token with an installation token that expires.
4. **Is the web view also served from the VM?** Recommendation: yes, on the tailnet only, from the
   view daemon through `tailscale serve`, in slice 4. A phone then reaches the desk while both
   runners sleep. Serving it publicly needs a person's sign-in, which a later slice designs.
5. **Tailscale or plain WireGuard?** Recommendation: Tailscale. Runners are already named by their
   Tailscale hostnames, its access rules keep the diocese from reaching the runners, and its traffic
   needs no open port. Plain WireGuard removes the coordination service, at the cost of keys and
   rules kept by hand.

## Slices

Each slice ships alone and leaves the factory working.

### 1. The VM, Postgres and the private network, with the desktop as the only runner

- **Operations.** Rent the VM, join it to the tailnet, start Postgres bound to the tailnet address
  and OpenObserve beside it, set up the nightly dump. Stop the desktop's daemon and intake, copy the
  desktop's log to the VM with `priory log copy --from herdr-bus PATH` when it is still herdr-bus's
  file, or dump it and restore it there when it is Postgres already, point `PRIORY_LOG_URL` and
  `[telemetry]` `otlp` at the VM, and start them again.
- **Code.** None.
- **Tests.** The existing Postgres log tests, against the VM from the desktop. Measure a publish and
  a read from the desktop, median and 99th percentile, and the log's growth for a week. Restore the
  first nightly dump into a scratch container.
- **Rollback.** Stop the daemon, dump the VM's log, restore it into the desktop's container, and
  point `PRIORY_LOG_URL` back.

### 2. The intake on the VM

- **Operations.** A checkout of the factory on the VM, the read-only tokens, and `priory intake` as
  a service there. Stop the desktop's intake.
- **Code.** The intake's database role, as Database roles says: on `main`, as
  `priory log intake-role` and `PRIORY_LOG_RESTRICTED`. Each runner publishes what its
  intake would watch: its open waits, holds, subscriptions and task branches, as
  `priory.watch.posted`. The intake reads them from the log as its own consumer, `priory.intake`,
  in place of a state file. A `pre` script then runs on the VM, so its tools must be there.
  The posting and the intake's read of it are on `main`; a runner's list expires 7 days after its
  last posting ([watches.md](../intake/watches.md#where-the-list-comes-from)).
- **Tests.** A runner's wait on a pull request reaches the intake through the log, and its event
  routes back to that runner. A runner that ends the task removes the watch.
- **Rollback.** Stop the VM's intake and start the desktop's. Events carry their ids, so an event
  both published adds nothing.

### 3. The second runner

- **Operations.** The second machine joins the tailnet, and its `PRIORY_LOG_URL` points at the VM.
  Its runner file, such as `runners/server.toml`, already exists. Remove the reverse ssh tunnel.
- **Code.** The diocese heartbeat, `priory.diocese.alive`, and a lease that does not run across a gap in
  it, as Failure modes says, so a diocese outage moves no task.
- **Built.** `priory daemon --view-only --diocese` publishes the heartbeat, and a gap of more than
  3 minutes stops every lease until the heartbeats are back, when each lease runs 30 minutes again.
  A diocese silent for an hour while runners reach the log counts as gone, and the first heartbeat
  a runner reads changes no lease. `scripts/second-machine.sh cut local|remote` cuts one runner's
  link, and `diocese-up` starts the heartbeat. See [runners.md](../daemon/runners.md#a-log-outage-with-a-diocese).
- **Tests.** `scripts/second-machine.sh` with the log on the VM, its `tunnel-down` replaced by
  cutting one runner's tailnet link. A property test: after a log gap longer than 30 minutes, the
  first runner back claims none of the other's `waiting` tasks, and with the heartbeats going on, a
  runner asleep for 30 minutes still loses them.
- **Rollback.** Stop the second daemon. Its `waiting` tasks move after 30 minutes, or sooner with
  `priory give --force`.

### 4. Views from any runner (R8.5)

- **Operations.** The diocese's view daemon serves the web view on the tailnet through `tailscale
  serve`.
- **Code.** A task's detail and runs from another runner, the later slice 4 of
  [views-from-any-machine.md](views-from-any-machine.md#later-slices), only if a link to the owner's
  view proves too thin.
- **Tests.** The view-only tests already on `main`. By hand: answer an ask from a phone while the
  desktop sleeps, and see it applied when the desktop wakes.
- **Built.** The diocese's view daemon sends Web Push for every runner's asks, and runners leave
  their asks to it while its heartbeat says so ([serve.md](../daemon/serve.md#several-runners)).
  A runner posts an open approval ask with the plan its revision shows, and the hub's ask page shows
  that plan ([asks.md](../daemon/asks.md#the-plan-an-ask-approves)).
- **Rollback.** Stop the diocese's view daemon. Each runner still serves its own view.

### 5. The MCP gateway with bearer run grants

- **Operations.** A domain, the TLS proxy or `tailscale funnel` in front of `127.0.0.1:7429`, and
  port 443 open. Open question 1 is settled: no OAuth and no claude.ai connector.
- **Code.** `priory gateway`: the bearer check against run grants read from the log, revocation,
  the rate limits and the audit log. `priory gateway grant` and `revoke` publish
  `priory.run.granted` and `priory.run.revoked`, so a person can make a grant by hand until slice 6
  makes one per cloud run. The gateway's database role. Its MCP endpoint serves one `whoami` tool,
  which proves the connection and acts on nothing.
- **Tests.** A live grant reaches `whoami`. A missing, wrong, expired or revoked token gets `401`
  and an audit line. The 61st call of a grant in a minute and the 11th refusal get `429`. A
  listen address beyond loopback is refused. Against Postgres: the gateway's role cannot insert
  `priory.ask.answered`, and the intake's cannot insert a claim.
- **Rollback.** Stop the gateway and close port 443. Nothing else depends on it.

### 6. Cloud runs call `ask`, `wait` and `result` through the gateway

- **Operations.** None beyond slice 5.
- **Code.** A run grant per cloud run, put in the session's MCP server settings,
  `priory.run.called` and `priory.run.replied`, the owner applying a call as
  a socket call, waking a session with `claude -p MSG --cloud ID`, and `priory check` allowing
  `ask` and `wait` on a cloud agent, and other outcomes than `pushed`. Before it takes a pushed
  branch, the runner checks its commits and messages for the run's token, as it screens private
  terms, and fails the step and revokes the grant when it finds it. An ADR records that a cloud run
  reports through the gateway, with the branch push still carrying its code. A `[cloud] gateway` key turns it on per factory.
- **Tests.** A fake session calls each tool through the gateway, and the owner applies it once. A
  grant of another task, an ended run and a moved task are refused. An owner away answers "runner
  away" after 40 seconds, and the retry applies once. A pushed commit holding the token fails the
  step. A task given to the other runner gets a new grant, and the old one is refused.
- **Built.** `[cloud] gateway = true` and `gateway_url` make a grant per cloud run, bound to its
  session, which reaches the gateway through the repository's `.mcp.json` and the cloud key; the gateway serves `ask`, `wait` and `result` through
  `priory.run.called` and `priory.run.replied`; a `result` ends the step once the daemon looked for
  the push; a push holding the token fails the step; [ADR 0006](../adr/0006-a-cloud-run-reports-through-the-gateway-and-its-branch-push-carries-its-code.md)
  records it, and [cloud.md](../daemon/cloud.md#through-the-gateway) explains it. `--mcp-config`
  never reached a real cloud session: see below.
- **Rollback.** Set `[cloud] gateway = false`: cloud runs report by branch push only, as today.

#### What a CLI-started cloud session loads

Checked on 2026-12-01 with Claude Code 2.1.333, from a desktop, with two cloud sessions started on
a disposable branch of this repository. Every probe server pointed at a public MCP server that
needs no token, so no secret took part.

The first session ran:

```sh
env PRIORY_PROBE_SHELL=from-shell claude --debug-file debug.log \
  --mcp-config flag.json --settings settings.json --cloud "PROMPT"
```

`flag.json` declared an HTTP server named `probe-flag`. `settings.json` held
`{"env":{"PRIORY_PROBE_SETTINGS":"from-settings"}}`. The branch held a `.mcp.json` with three
HTTP servers: one plain, one with a header of `${PRIORY_PROBE_SETTINGS:-unset}`, and one with a
`headersHelper`. Its `.claude/settings.json` held `{"enableAllProjectMcpServers": true}`. The
prompt asked the session to list its servers and environment, and to push what it found.

| Way to declare the server | In the session? |
| --- | --- |
| `--mcp-config FILE` | No. The session had no `probe-flag` |
| `--settings FILE` with an `env` key | No. The variable was unset |
| The environment of the `claude --cloud` process | No. The variable was unset |
| `.mcp.json` committed on the branch | Yes. The session loaded all three servers and tried to connect |
| A `headersHelper` in that `.mcp.json` | No sign that it ran |
| The cloud environment's variables | None set. The environment allows setting them |

The CLI's debug log shows why the first three fail. The request that creates the session holds a
title, the prompt, the repository and branch, the model and the environment's id. It holds no MCP
server, setting or variable. A cloud session gets the prompt, the branch's files and the cloud
environment's configuration, and nothing else from the desktop. Claude Code's
[cloud environments page](https://code.claude.com/docs/en/cloud-environments) agrees: a session
loads the repository's `.mcp.json` and no server of `~/.claude.json`. Only the claude.ai settings
edit an environment, and anyone who uses the environment can read its variables.

The three servers that loaded did not connect. The environment's proxy refused the host with `403`,
since the environment's network access is `limited`. A second session could not reach the gateway either: its
connection was reset before any HTTP reply. The gateway then listened on a port other than 443, and
the environment had no allowed host of its own. A third session ran after the gateway moved to port
443 and its host joined the environment's allowed hosts. The proxy opened the tunnel, and the
gateway answered its unauthenticated request with `401`. So every way below needs the gateway on
port 443, with its host in the cloud environment's allowed hosts.

The cloud environment also has network secrets. The environment's proxy adds a saved header to
every request to one host, from every session of that environment. The value never enters the
session. A person saves one through a form in the session or in the environment's settings.

#### Ways to give the session its token

None of them keeps a token per run and out of the prompt, the arguments, the logs and the
repository.

| Way | Per run? | Where the token is exposed |
| --- | --- | --- |
| `--mcp-config` (built) | Yes | Nowhere, but the session never gets it |
| The token in the prompt | Yes | The session's transcript on claude.ai, for as long as it is kept |
| `.mcp.json` with `${PRIORY_RUN_TOKEN}`, the daemon setting the environment's variable before each start | Yes, if the daemon can update the environment | Everyone who uses the environment, and the session. No documented API lets the daemon update an environment |
| A network secret for the gateway's host, with the run named by a header in `.mcp.json` | No: one token per environment | Never in the session. Any session of the environment can call for any live run |
| A self-hosted environment, `claude --cloud --environment ccpool_...`, on a machine the person owns | Unknown | Not checked |
| A cloud key in the environment's variables, with the grant bound to the session's id (chosen) | The key: no. The grant: yes | Everyone who uses the environment, and every session. The key alone calls for no run: a call also names a live session |

The person picked the last way. The repository's `.mcp.json` declares the `priory` server with
`Authorization: Bearer ${PRIORY_CLOUD_KEY}` and `X-Priory-Session: ${CLAUDE_CODE_REMOTE_SESSION_ID}`.
Claude Code sets that variable to `cse_<id>` for the session the CLI prints as `session_<id>`:
a fourth session, checked on 2026-12-01 with Claude Code 2.1.333, read its own id as `cse_` and
the same suffix the CLI printed after `session_`. The
runner binds the run's grant to that session once the CLI printed it, and the gateway compares the
key's SHA-256 and finds the grant by the session. With the right key, a session connects and lists
the tools before its grant arrives, since its MCP client connects once, as the session starts. A
tool call of a session with no live grant gets `401`. A runner that holds the key screens each push
for it, as it screened pushes for a run's token.
