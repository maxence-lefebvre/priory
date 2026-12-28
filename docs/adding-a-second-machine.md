# How to add a second machine

This guide shows how to run one factory on two machines that share one event log. The log is a
Postgres database on this machine, bound to `127.0.0.1`. The second machine reaches it through a
reverse ssh tunnel that this machine starts, so nothing listens beyond `127.0.0.1` on either machine.

## Before you start

On this machine:

- A clone of this repository with its [build prerequisites](installing-a-release.md#from-a-clone).
- Docker, and ssh key access to the second machine.
- [runners.md](daemon/runners.md) read, for how the two runners share tasks.

On the second machine:

- A user account with `git`, `tmux` and `jq`. Priory needs no root.
- A clone of this repository of its own, over https, and its Rust toolchain. The script below uses
  the path under the home that `SECOND_MACHINE_CLONE` names, and checks out `SECOND_MACHINE_REF`
  there, `origin/main` by default. Run the script with no arguments to print both defaults. Without
  root, install `rustup` and `gcc` into the user's Nix profile,
  `nix profile add nixpkgs#rustup nixpkgs#gcc`, or install `rustup` into `~/.rustup`.
  `rust-toolchain.toml` picks the version on the first build.
- `priory` built with the Postgres log: `cargo build -p priory --features postgres`.
- A runner file named after its hostname, as `hostname` prints it, such as `runners/server.toml`.
- For real runs: the agents' harnesses signed in, such as `claude`, and `gh` signed in. The fake
  run in step 1 needs neither.
- For real Claude and Codex runs: `trust_worktrees = true` in `factory.toml`, so the daemon
  records the folder trust on each machine itself. Without it, trust the second machine's worktrees
  folder and each clone by hand, as
  [Trusting the worktrees and the clone](daemon/sessions.md#trusting-the-worktrees-and-the-clone)
  explains. A Codex run still needs Priory's hooks trusted once with `/hooks`.
- No token, ssh key or `.env` copied to it. The only secret it holds is the log's connection string.

## 1. Try it with fake agents

`scripts/second-machine.sh` sets up a scratch factory with one runner per machine, Postgres, the
tunnel and both daemons, with the fake `claude` and `gh` of `crates/priory/tests/fake/`. It prints
each command unless you pass `--run`. Replace `me@second` with your ssh target.

1. Read what it would do:

   ```sh
   scripts/second-machine.sh up me@second
   ```

2. Start it:

   ```sh
   scripts/second-machine.sh --run up me@second
   ```

   It stops when either machine has under 20 GB free, or when `~/priory-second-machine` exists.
   It prints both runner names and the log's port.

3. Ask for a task from this machine:

   ```sh
   scripts/second-machine.sh --run priory me@second local \
     request --workflow work --key demo-1 --repo demo/two-machines "Demo"
   ```

   The first claim on the log wins, usually this machine's runner, since the log is local. If the
   second runner wins, the task runs there at once: ask again with another key. This machine's
   runner file lets its agents take 1% of its memory, so its task stays queued, and `priory tasks`
   shows `waits for room`. Above 100 GB of memory, 1% fits the 1 GB agent: raise `memory` in
   `agents/worker/agent.md`.

4. Give it to the second machine, named by its hostname:

   ```sh
   scripts/second-machine.sh --run priory me@second local give cli:demo-1 server --force
   ```

   This machine's runner is alive, so `give` needs `--force` to move its task.

   The second runner runs the fake agent, and the task asks at its `approve` step.
   `scripts/second-machine.sh --run priory me@second remote asks` prints the ask's id and revision.

5. Answer it from this machine:

   ```sh
   scripts/second-machine.sh --run priory me@second local answer server:1 approved --revision 1
   ```

   The task is done on the second machine. A second answer to the same revision is refused.

6. Stop everything and remove both scratch folders and the container:

   ```sh
   scripts/second-machine.sh --run down me@second
   ```

`cut local|remote` and `mend local|remote` cut and restore one runner's link to the log: this
machine's runner reaches it through a relay of its own, the second machine's through the tunnel.
`tunnel-down` and `tunnel-up` do the same for the second machine. `stop local|remote` and
`start local|remote` stop and start a runner. `up` also starts a diocese on this machine,
`priory daemon --view-only --diocese`, which publishes the heartbeat straight to the log.
`diocese-down` and `diocese-up` stop and start it.

## 2. Run your own factory on two machines

1. Add one runner file per machine to the factory, each named by its hostname. Keep the same
   factory folder on both machines, such as one Git repository cloned on each.
2. Set the log in `factory.toml`:

   ```toml
   [log]
   backend = "postgres"
   ```

3. Start Postgres on this machine, bound to loopback, with a generated password:

   ```sh
   docker run -d --name priory-log --env-file postgres.env -p 127.0.0.1:PORT:5432 postgres:17-alpine
   ```

   Pick a random high `PORT`. `postgres.env` holds `POSTGRES_USER`, `POSTGRES_DB` and a
   `POSTGRES_PASSWORD` from `openssl rand -hex 24`. Keep it readable by you only.
4. Start the tunnel from this machine, and check that `ss -ltn` on the second machine shows it on
   `127.0.0.1` only. An sshd with `GatewayPorts yes` binds every address:

   ```sh
   ssh -f -N -o ExitOnForwardFailure=yes -o ServerAliveInterval=15 -o ServerAliveCountMax=2 \
     -R 127.0.0.1:PORT:127.0.0.1:PORT me@second
   ```

5. On each machine, set `PRIORY_LOG_URL` to
   `postgresql://priory:PASSWORD@127.0.0.1:PORT/priory?sslmode=disable` in the daemon's
   environment, from a file only you can read. The tunnel encrypts the link, so the plain
   connection inside it stays on loopback.
6. If the factory already ran on herdr-bus, stop its intake and daemon, then copy its log into
   Postgres, so that schedules, polls and readers resume where they stood:

   ```sh
   priory log copy <factory folder> --from herdr-bus "$HERDR_BUS_DB"
   ```

   Set `HERDR_BUS_DB` to the file the daemon used: its value in the daemon's environment, or
   `~/.local/share/herdr-bus/bus.db` when it set none.

   It copies the log the factory's `[log]` names, from its `url_env`, in one transaction. Each
   message keeps its seq, id, body and published time, and each consumer keeps its cursor, so the
   intake fires no schedule slot again and polls no baseline again. Later publishes get seqs past
   the last copied one. It prints the messages per output and the cursor per consumer.

   It refuses a Postgres log that holds any message or cursor, and a cursor past the last copied
   message, which a reader that acked during the copy leaves. A failed copy writes nothing. It
   skips taps, the bus's id, its outputs' descriptions and its requests' replies, which Postgres
   has no place for.

   Add `--dry-run` first: it prints the same counts and writes no message or cursor. See
   [cli.md](reference/cli.md#priory-log).
7. Start this machine's daemon first, then the second machine's, each with
   `priory daemon <factory folder>`.

## 3. Check that both runners share the log

On this machine, request a task, then run `priory tasks`. In a factory of several runners it adds
three columns (see [`priory tasks`](reference/cli.md#priory-tasks)): the runner that claimed each task, its
hold, and when that runner last published `priory.runner.alive`, which each daemon does once a minute.

## Limits

These come from a run between two real machines. Its timings are in the pull request that added
this guide.

- Every user of the second machine can reach `127.0.0.1:PORT` there, since loopback is shared.
  Only the password keeps them out, so generate it.
- Whoever holds the password can approve on both runners: a message on the log is applied as a
  person's answer, as [runners.md](daemon/runners.md#every-runner-reads-the-whole-log) says. Give
  `PRIORY_LOG_URL` only to the two daemons and to people who may approve.
  An intake that runs apart from the runners connects as a role that cannot approve, as
  [factory.md](reference/factory.md#the-intakes-role) says.
- When the tunnel closes or hangs, the second daemon keeps its started tasks going and shows
  `the log is unreachable since <time>` on its desk, as
  [runners.md](daemon/runners.md#a-runner-cut-off-from-the-log) says. It catches up once the
  tunnel is back: a request it missed stays with the runner that claimed it. A hung tunnel costs
  the daemon the `[log]` `timeout` on each try, at most once a minute.
- Each daemon holds two connections to Postgres, one of them to hear new messages at once. With
  the two runners, the intake and `priory serve`, the server's default `max_connections` of 100
  leaves plenty of room. A cut tunnel only costs the second daemon those notices: it reads the log
  each second until they are back.
- A cut longer than 30 minutes ends the second runner's lease, and its never-started tasks move.
- This machine holds the log. While it is down, the second runner keeps its started tasks going, as
  when the tunnel closes.
- A runner's tasks move only 30 minutes after its last alive message, and only those that never
  started. Use `priory give --force` to move one sooner.
- With a diocese, `priory daemon --view-only --diocese` on the machine that holds the log, no
  lease runs across a gap in its heartbeats, so a Postgres or machine outage moves no task. The
  heartbeats prove only that Postgres is up: a runner cut off from it by the network still loses
  its `waiting` tasks 30 minutes after its last alive message. Upgrade both runners before you start
  the diocese. See [A log outage with a diocese](daemon/runners.md#a-log-outage-with-a-diocese).
