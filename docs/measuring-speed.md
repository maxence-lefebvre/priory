# How to measure where Priory's time goes

This guide shows how to run Priory's speed benchmark on a generated state, read its table, and
compare a change against `main`. The benchmark is not a CI gate: run it before and after a change
that should make a person or an agent wait less. [speed.md](design/speed.md) ranks what it found.

## Before you start

- A checkout of this repository, with the Rust toolchain and Python 3. It runs on Linux and macOS.
- About 4 GB of free memory for the release build, and 1 GB to run it.
- No running daemon of your own needs to stop: the benchmark seeds its own state in scratch
  folders, drops every `PRIORY_*` and `HERDR_*` variable, and gives tmux an empty folder.

## 1. Run it

From the repository root:

```sh
python3 scripts/bench/speed.py --json speed.json
```

The first run builds three test binaries in release mode, which takes several minutes. Later runs
take about 90 seconds at the default scale. The script prints five tables and writes the same
numbers to `speed.json`.

## 2. Pick the size

`--scale N` multiplies every seeded count. Scale 1 seeds 2,000 tasks and 300,000 inbox rows for
the daemon's pass, and 500 tasks, 5,000 inbox events and 300 asks for the web server. Scale 10
seeds ten times that, and takes about 5 minutes, most of it seeding.

`--runs N` sets how many times each command and read runs, 7 by default. Each row gives the
median, the 95th percentile and the worst of those runs.

## 3. Read the tables

- **Daemon pass step**: one step of a daemon pass, with its time, its SQL statements, the bytes it
  read from the state file, and its calls on the log. `MB read` counts reads that the operating
  system served from its cache, so it shows a scan even when the disk stays quiet. Linux only.
- **log ms @ RTT**: what those log calls would cost on a Postgres log at `--rtt-ms` per round
  trip, 100 by default. The benchmark's own log is a local file, so its log calls cost nearly
  nothing. Set `--rtt-ms` to your link's round trip to price them.
- **writes**: the last pass steps store and change 1,000 rows each of the outbox, the waits and
  the asks in one transaction. They show what an index costs each write.
- **table, MB, index MB**: the size on disk of the outbox, waits, asks and actions, and of their
  indexes.
- **group, measure**: each read a page of the web view makes, with the bytes it returns. Each read
  is timed after a write to the tasks, which every listing reads, after an unrelated write (an
  agent's report), and unchanged. The Desk, `/api/asks` and `/api/tasks` are also timed 2 s
  later, past the time the server keeps other bodies. The reads see another runner's asks, as
  many as the local ones. Then come the waits and the commands a run's hooks and tools call.
  `a message on the log until its task is stored` publishes a task request through an open
  connection and waits for the daemon's state to hold its task.
- **starts together**: 5 tasks that start at once on a generated repository of 50,000 files, with
  the daemon's longest pass meanwhile and the time each worktree phase took in all. `START_FILES`
  and `START_TASKS` change the files and the tasks. The repository takes about 200 MB under
  `target/tmp` while it runs.
- **bundle file**: each file of the web view's bundle, as served and gzipped.

## 4. Compare a change

Run the script on `main`, then on your branch, with the same `--scale`, on a quiet machine:

```sh
git switch main && python3 scripts/bench/speed.py --json before.json
git switch my-branch && python3 scripts/bench/speed.py --json after.json
```

Run each side at least 5 times, alternating, and call a gap real only when it is larger than the
spread between one side's runs.

A change that should only make a read faster must leave its answer the same. Run the `speed` test
once on each side with `SPEED_DUMP` set to a folder of its own, then compare the two folders:

```sh
git switch main && SPEED_DUMP=before cargo test -p priory --release --test speed -- --ignored --exact speed
git switch my-branch && SPEED_DUMP=after cargo test -p priory --release --test speed -- --ignored --exact speed
python3 scripts/bench/same-answers.py before after
```

The test writes each read's first answer on the seed, without its revision. The script prints
`same` for each read, or each JSON path that differs, and exits 1 on a difference. Name a field
your change drops on purpose with `--drop`, such as `--drop api_desk:items.*.generation`.

## 5. Time a Postgres log at a distance

With a Postgres database to spare, `--postgres URL` times the requests again on a Postgres log,
in a schema of its own that it drops after. A proxy adds `--rtt-ms` to each round trip:

```sh
python3 scripts/bench/speed.py --rtt-ms 70 --postgres 'postgresql://user:password@127.0.0.1/db'
```

It builds the test with `--features postgres`, and adds the rows that end in
`Postgres at 70 ms`. The URL's role must create schemas.

## 6. Measure a state of your own

The daemon's pass can run on a copy of a real state file. Copy it with SQLite's backup, never
with `cp` while a daemon writes it, then run the pass on the copy:

```sh
python3 -c "import sqlite3; s = sqlite3.connect('file:$HOME/.local/state/priory/priory.db?mode=ro', uri=True); d = sqlite3.connect('/tmp/copy.db'); s.backup(d)"
env -u TMUX TMUX_TMPDIR=$(mktemp -d) PASS_DB=/tmp/copy.db \
  cargo test -p priory-core --release --lib pass_costs -- --ignored --nocapture --exact daemon::pass_costs::pass_costs
rm /tmp/copy.db
```

The pass writes to the copy and asks tmux about the copy's live runs, so keep `TMUX` unset and
`TMUX_TMPDIR` on an empty folder. The copy holds your tasks' text: delete it when you are done.

To time the Desk's, the asks' and the tasks' reads on the copy, statement by statement, run
`desk_costs` as the comment at the top of `crates/priory-core/src/listing/desk_costs.rs` says,
with `DESK_DB` on the copy.

## 7. Time the browser

`scripts/bench/browser.mjs` times what the page itself costs: the first draw and one refresh of
the Desk, Work, a task, Review, Abbots and a report, with no CPU throttle and at 4 times, which is close to
a mid-range phone. It needs Node.js 22 or later, `sqlite3`, a Chromium and a `priory` binary. It
seeds the demo's state with 500 more tasks, 300 asks and 5,000 inbox rows from
`scripts/bench/browser-state.sql`, and serves the page from this checkout's
`crates/priory-core/web`, so a change to the web view needs `corepack pnpm web:build` and no Rust
build:

```sh
node scripts/bench/browser.mjs --priory ~/.local/bin/priory --chromium "$(which chromium)" --json browser.json
```

It takes about 8 minutes with 5 runs. `speed.py --chromium PATH [--priory BIN]` runs it after its
own tables and adds its rows to the JSON under `browser`, at the same `--runs` and at any
`--scale`. `--runs N` sets the runs of each measure, `--pages Desk,Work`
times only those pages, and `--web DIR` serves another folder shaped like `crates/priory-core/web`.
To compare a change with `main`, extract `main`'s files and run each side in turn:

```sh
mkdir /tmp/main-web && git archive main crates/priory-core/web design | tar -x -C /tmp/main-web
node scripts/bench/browser.mjs --runs 1 --priory ~/.local/bin/priory --chromium "$(which chromium)" \
  --web /tmp/main-web/crates/priory-core/web
```

Each row gives the median of its runs:

- **draw ms**: from the start of the page's load until it last changed, once its reads landed and
  it stayed still for 500 ms. The page opens with no copy kept on the device, and the bundle in
  the browser's cache.
- **busy**: the main thread's task time in that draw.
- **refresh busy**: the main thread's time after one task that each page shows changes, until the
  page is still again. The server's time is not in it. **reads** and **KB** count what it read again.
- **unchanged busy**: the same, after a move of the revision with no row changed.
