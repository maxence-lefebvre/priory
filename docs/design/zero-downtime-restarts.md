# Zero-downtime restarts

This page explains how Priory swaps its binary and restarts its processes without breaking a live
run. It keeps the slices that are not built and the options they depend on.

Status: partly built. The first slice and later slices 1 to 5 and 8 are built. Slice 6 is built on
one machine; runner after runner on a Postgres log is not. Slices 7 and 9 are not built.

## The model

An upgrade swaps one file and restarts two services. tmux already owns the agents, and the daemon
already adopts a run whose pane lives (R5.2). What breaks is everything that talks to the daemon or
the state across the swap. The design keeps two rules: only the daemon migrates the state, and every
client of the daemon waits briefly for it instead of failing.

### MCP servers survive a binary swap

Built: [tools.md](../daemon/tools.md#the-mcp-server) describes it.

### The daemon hands over without ending runs

Built for the graceful stop, clients that wait and hooks that keep their line:
[home.md](../daemon/home.md#socket-spool-and-lock) describes them. Two options are not built, and
they would close the last gap, the time the socket and the port are closed:

| Option | Cost | What it rules out | Constraint |
| ------ | ---- | ----------------- | ---------- |
| systemd socket activation. A `.socket` unit owns the hook socket and the serve port, so the kernel queues connections through the restart | Medium: the daemon takes `LISTEN_FDS`, and the units name a socket path that today hashes the home folder | Hosts without a systemd user manager, such as macOS, keep the gap | Needs the units installed from `contrib/systemd/` |
| Re-exec in place, passing the listening descriptors to the new binary | High: a second start path, and a failed `exec` leaves no daemon | Nothing, but it saves 1 to 2 seconds over a restart | systemd keeps tracking the same pid, so it works under the unit |

Agents and verbs already wait through the gap. A webhook does not: webhooks go to the same server as
the web view, so they are refused through the gap. GitHub and Linear are polled anyway. Sentry,
Honeycomb, Intercom, CloudWatch and Figma are not, so their deliveries in the gap are lost unless the
sender retries. Re-exec in place costs the most for that.

### The intake loses no event

The intake reads back what it already published to the log, so a restart resumes each poll where it
stood ([github-polling.md](../intake/github-polling.md#failures)). A schedule publishes only its
latest missed slot on purpose ([schedule.md](../intake/schedule.md#when-it-fires)). The
measurements confirm the schedule only. A GitHub or Linear poll across the gap still needs a
measurement before this design claims it. A webhook sent while the server is down is lost for the
sources that are never polled; that gap is the daemon's gap above.

### Migrations

Built: only the daemon migrates, as it starts ([upgrades.md](../daemon/upgrades.md)), and an
additive migration installs beside live runs
([upgrades.md](../daemon/upgrades.md#additive-migrations)). Not built: a migration still runs in one
transaction. Under WAL, readers keep reading through it, and other writers wait up to their 5 second
busy timeout. A migration that would take longer, such as a backfill over every trace record, should
split in two: a quick schema change at start, then a backfill in batches from the daemon's loop,
with the code reading both shapes until it ends.

### The `priory upgrade` verb

Built on one machine: [A person's upgrade](../daemon/upgrades.md#a-persons-upgrade) describes it.

## The first slice: no MCP server opens the state

Built: [tools.md](../daemon/tools.md#the-mcp-server) describes it.

## Later slices

Each is useful alone, in this order:

1. Built: the graceful stop. [home.md](../daemon/home.md#socket-spool-and-lock) describes it.
2. Built: call ids. [home.md](../daemon/home.md#socket-spool-and-lock) describes them.
3. Built: hooks that keep their line. [home.md](../daemon/home.md#socket-spool-and-lock) describes
   them.
4. Built: only the daemon migrates. [upgrades.md](../daemon/upgrades.md) describes it.
5. Built: live runs in the quiet moment. [upgrades.md](../daemon/upgrades.md#a-quiet-moment)
   describes it.
6. **`priory upgrade`.** Built on one machine, on a herdr-bus log
   ([upgrades.md](../daemon/upgrades.md#a-persons-upgrade)). Not built: one runner after another on
   a Postgres log. There, a runner would wait until each runner before it by name committed the
   version, and stop at the first rollback.
7. **Split migrations.** Not built. A long backfill runs in batches from the daemon's loop.
8. Built: additive migrations. [upgrades.md](../daemon/upgrades.md#additive-migrations) describes
   them.
9. **Socket activation.** Not built. Build it if the open question below says webhooks need it.

## Open questions

- **Do webhooks for unpolled sources justify socket activation?** A restart took 1 to 2 seconds here,
  plus its migration. Sentry and the other unpolled sources lose a delivery only when it lands
  then. Priory cannot count what it refused. Recommendation: not yet. Read the senders' delivery logs
  after a few upgrades, and build it if one shows a lost delivery.
