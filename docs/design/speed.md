# Speed: where a person or an agent waits

This page explains where Priory's time goes when a person or an agent waits on it, and ranks the
fixes, costliest first. The aim is a Priory 10 times faster where someone waits. Every number here
comes from the benchmark that [measuring-speed.md](../measuring-speed.md) runs, on its generated
state, in a release build. Scale 1 seeds 2,000 tasks and 300,000 inbox rows for the daemon's pass,
and 500 tasks, 5,000 inbox events and 300 asks for the web server. Scale 10 seeds ten times that.

Status: designed. The benchmark is on `main`, the browser's side with it. Fixes 1, 2, 4, 5, 6 and
7 are built, the server's half of fix 3, and the first part of fix 9. Fix 1: a pass's messages
phase now costs 1 read and 1 acknowledgement for 100 messages, and 1 publish for 20 queued ones. The table below holds the numbers from before them.
The first parts of fix 10 are built too.

## What was measured

Each time is the median of 7 runs unless a row says otherwise.

| What | Scale 1 | Scale 10 |
| ---- | ------- | -------- |
| A daemon pass's runs phase (`tend`), warm | 22 ms, 26 MB read | 172 ms, 301 MB read |
| Handling one message in the drain | 2.2 ms | 14 ms |
| Log calls to drain 100 messages | 1 read, 100 acks | the same |
| Log calls to flush 20 queued messages | 20 publishes | the same |
| `runners::prune`, once an hour | 0.28 s | 2.9 s |
| `GET /api/desk` after a write | 24 ms, 213 KB | 169 ms, 2.1 MB |
| `GET /api/tasks` after a write | 35 ms, 262 KB | 327 ms, 2.6 MB |
| `GET /api/asks` after a write | 20 ms, 312 KB | 192 ms, 3.1 MB |
| `GET /api/attention` after a write | 20 ms, 127 KB | 304 ms, 1.3 MB |
| `GET /api/abbots`, even unchanged | 124 ms, 113 KB | 1.15 s, 1.0 MB |
| A read with nothing changed, other pages | under 1 ms | under 1 ms |
| `priory request` until the task is stored | 1.09 s | 1.04 s, but 74 s behind the catch-up |
| The seed's TL;DR catch-up, one pass | 7.5 s | about 73 s |
| `priory hook PreToolUse --outside`, `hook StatusLine` | 2.7 ms, 2.3 ms | the same |
| `priory ask`, `priory progress`, `priory memory` | 26 ms, 49 ms, 10 ms | 45 ms, 44 ms, 9 ms |
| `app.js`, `chart.js`, `diff/view.js`, gzipped | 399 KB, 287 KB, 182 KB | the same |

The benchmark's log is a local file. On a Postgres log each call is one or more round trips: a
statement is a prepare and an execute, and a publish runs four statements in one transaction.

After fixes 4 and 7, on the same machine, `main` first then the fixes, each the median of its runs:

| What | Scale 1, before and after | Scale 10, before and after |
| ---- | ------------------------- | -------------------------- |
| `GET /api/abbots` after a write | 122 ms, 45 ms | 1,057 ms, 289 ms |
| `GET /api/abbots`, unchanged | 118 ms, 0.6 ms | 1,027 ms, 1.4 ms |
| `GET /api/abbots/a0`, after a write and unchanged | 53 ms, 34 ms and 0.5 ms | 424 ms, 198 ms and 0.7 ms |
| `runners::prune`, the longest pass | 278 ms, 64 ms | 2,989 ms, 75 ms |
| A request made during the TL;DR catch-up, until stored | 8.4 s, 1.1 s | 70.5 s, 1.1 s |
| The TL;DR catch-up, in all | 9.1 s, 1.7 s | 71.3 s, 12.0 s |

After fixes 5 and 6, on the same machine, `main` first then the fixes, each from one run of
`pass_costs` with 7 runs a measure:

| What | Scale 1, before and after | Scale 10, before and after |
| ---- | ------------------------- | -------------------------- |
| The runs phase, first pass | 182 ms and 57 MB, 136 ms and 13 MB | 740 ms and 973 MB, 454 ms and 493 MB |
| The runs phase, again | 36 ms and 27 MB, 10 ms and 0 MB | 172 ms and 301 MB, 62 ms and 22 MB |
| `gauge::time_out` | 0.2 ms, 0.1 ms | 83 ms and 246 MB, 0.1 ms and 0 MB |
| One message in the drain | 2.2 to 7.3 ms, 1.5 to 2.5 ms | 14.3 ms and 15 MB, 4.4 ms and 3.6 MB |
| 1,000 prompts sent, waits fired, asks answered | 207, 168, 296 ms, then 223, 176, 304 ms | 224, 177, 347 ms, then 230, 180, 305 ms |
| The outbox and its indexes on disk | 24.7 MB and 4 KB, 24.7 MB and 0.3 MB | 246 MB and 4 KB, 246 MB and 2.8 MB |
| Migration 260 on the seed | | 0.35 s |

Scale 1 on `main` varied from run to run on a shared machine. A write costs at most 16 µs more,
while each pass saves about 110 ms at scale 10.

After the server's half of fix 3, on the same machine, `main` first then the fix, each the median
of 7 runs, with another runner's asks seeded as many as the local ones. "Related" follows a write
to the tasks, "unrelated" an agent's report, and "2 s later" a read past the 2 s a body of the
same revision stands:

| What | Scale 1, before and after | Scale 10, before and after |
| ---- | ------------------------- | -------------------------- |
| `GET /api/desk`, related | 43 ms, 31 to 59 ms | 332 ms, 229 ms |
| `GET /api/desk`, unrelated | 40 ms, 0.8 to 1.4 ms | 330 ms, 3.4 ms |
| `GET /api/desk`, 2 s later | 41 ms, 1.2 ms | 324 ms, 3.5 ms |
| `GET /api/asks`, related | 42 ms, 30 to 32 ms | 385 ms, 277 ms |
| `GET /api/asks`, unrelated | 42 ms, 1.3 ms | 386 ms, 5.8 ms |
| `GET /api/tasks`, related | 56 ms, 35 to 56 ms | 456 ms, 250 ms |
| `GET /api/tasks`, unrelated | 50 ms, 1.4 ms | 459 ms, 3.2 ms |
| 1,000 prompts sent, waits fired, asks answered | 220, 172, 302 ms, then 286, 220, 393 ms | 224, 176, 326 ms, then 285, 231, 403 ms |
| Opening the state file | 5.0 ms, 6.6 ms | the same |

The scale 1 numbers after a related write varied from run to run on a loaded machine. The writes
are the best of 3 alternating runs of `pass_costs`. An unchanged read with nothing new stays
under 1 ms at scale 1 and about 3 ms at scale 10, the time to send its body of 2 to 4 MB.

After the Desk's facts were read once for all, on the same machine at a load of 8 to 20, `main`
first then the change, at scale 10. The CPU rows are the best of 5 runs of `desk_costs` on a copy
of the seed, in three alternating rounds; the reads are the medians of three alternating rounds
of `speed`, each the median of 5 runs:

| What | Before | After |
| ---- | ------ | ----- |
| `listing::desk`, on a CPU | 195 to 346 ms | 154 to 242 ms |
| `attention`, on a CPU | 149 to 199 ms | 55 to 57 ms |
| `recent_tasks`, on a CPU | 252 to 333 ms | 225 to 290 ms |
| `GET /api/desk` after a write | 662 ms, best 244 ms | 463 ms, best 188 ms |
| `GET /api/attention` after a write | 589 ms, best 314 ms | 235 ms, best 144 ms |

Every answer stayed the same, byte for byte without its revision, at scale 1 and 10. The Desk's
statements now take about 50 ms of its 155 ms on a CPU. The rest is the work on its 2,000 JSON
items in Rust: the turns about 25 ms, the ranking and its copies about 15 ms, and turning rows
into objects about 10 ms. Reaching 30 ms needs fewer items built for each read, which paged
listings bring.

After fix 8, on the same machine, `main` first then the fix, each the median of 5 runs of
`start_speed`: 5 tasks start at once on a repository of 50,000 files.

| What | Before | After |
| ---- | ------ | ----- |
| The longest pass while they start | 10.66 s | 0.94 s, at most 1.13 s |
| Until every run started | 10.88 s | 6.47 s |
| `git worktree add`, the 5 in all | 9.34 s, one after another | 12.84 s, at the same time |

Before, the runs phase took 10 of the pass's 11 seconds, and `git worktree add` took 9.3 of those,
about 1.9 s a start. The rest of the pass, about 1 s, is the 5 starts' tmux sessions and writes,
the same before and after. Together the adds take longer, since they share the disk, but no pass
waits for them.

Adding the worktree at its own path, instead of in a staging folder moved into place, costs no
pass time. In 5 runs a side, taken in turns at load 8 to 17, the longest pass had a median of
1.58 s with the staging folder and 1.72 s without it, with one run at 3.20 s. At that load
neither side keeps every pass under 1 s: the 5 starts' tmux sessions and writes take the pass
over it.

## The ranking

1. **The messages phase on a distant log.** Each pass reads up to 100 messages and acknowledges
   each in its own call, then publishes each queued message in its own transaction. At 100 ms a
   round trip, a drain of 100 messages costs about 20 s and a flush of 20 messages about 12 s,
   while the work on the state takes 0.2 s. The drain stops after 1 s, but the flush has no
   bound. *Smallest fix:* acknowledge once, the last message of each read, since a cursor only
   moves forward. Publish the queued messages with `publish_all`, one transaction, as a picture's
   parts already do. *Target:* 3 round trips a pass, 30 times fewer. *Must not break:* order,
   since `publish_all` keeps the queue's order; exactly-once, since a crash before the one
   acknowledgement hands the read's messages again and each must stay a no-op the second time;
   older releases on the log, since the messages do not change.
2. **A request waits for the next pass.** `priory request` takes 87 ms, then the task waits
   about 1 s for the next pass to read the log, which a slow messages phase stretches. *Smallest
   fix:* wake the pass when the log gets a message, as a socket line already does. *Target:*
   0.2 s. *Floor:* one read on the log and one transaction on the state. Do it after fix 1, or a
   woken pass only meets the slow phase sooner. *Built:* a message on the log until its task is
   stored now takes 75 ms on a herdr-bus file, from 1.08 s, and 157 ms on Postgres behind a 70 ms
   round trip, from 1.13 s. `priory request` until its task is stored takes 0.11 s, from 1.10 s.
   A schedule waited longer for another reason: the intake fired schedules only at the start of a
   poll, and a poll of about a minute followed by a minute's sleep left a firing waiting 0 to 2
   minutes. The intake now checks the schedules each second between polls. A slot that falls
   during a poll still waits for that poll's end.
3. **Pages read whole listings again after any write.** An open page reads every listing it
   shows again each time the revision moves, and every pass that changed something moves it.
   The Desk, Work and the asks grow with every task kept, ten times the tasks giving ten times
   the time and the bytes. *Smallest fix:* a revision per listing, so a write to the outbox does
   not make the Desk read its asks again. Then page `GET /api/tasks` and `GET /api/asks`.
   *Target:* the Desk under 30 ms at scale 10. *Must not break:* a page that misses a change.
   *Built, the server's half:* migration 261 counts each insert, update and delete of the 88
   tables that the Desk, the asks and the tasks read in `table_revisions`. While the server
   computes one of those listings, SQLite's authorizer names the tables its statements read. The
   body stands while their counts and the schema's version stay, in the minute its key names,
   and is served at the revision of now while they stand. A read that uses a table without counts keeps the
   2 s of a revision. A body with a held answer's countdown does too. `serve_kept_tests.rs` fails
   when a listing reads a table without counts, or when a write to one leaves its count still,
   and compares a kept body with a fresh one over random writes from two connections, minutes
   and schema changes. Another runner's asks and tasks now read their writes, claims and leases
   once for the listing, not once for each item.
   *Why tables, and not rows:* a count per table needs no list of what a listing reads to stay
   right, since the authorizer finds it on every computation. A write to a table a listing reads
   moves it, even when the row is one it does not show, so it reads too often rather than miss a
   change. The Desk reads the outbox, the inbox, the runs and the trace, which most passes write,
   so on a busy machine it is mostly read again: 229 ms at scale 10. The asks and Work gain more.
   *What it does not do:* a value that follows the clock or the disk with no write, such as a
   dialog's 30 seconds, a claim's 15 minutes or a worktree, shows up to 2 minutes late on an open
   page, as `docs/daemon/serve.md` lists. Each counted row costs a trigger: a write costs 20 to
   45 µs more a statement, and each opening of the state file 1.6 ms more.
4. **The Abbots page reads without the server's cache.** It takes the same 124 ms with nothing
   changed, ten times that at scale 10. The profile found two causes: the server kept no body of
   it, and each abbot's panel built every task ever labelled, with their stacks and relations, to
   show five closed ones. *Built:* the server keeps its body by revision and by the minute, since
   its schedules and its day's spend follow the clock. The panels read one desk, one ledger and
   the labelled tasks once, and build only the closed tasks they show.
5. **Each pass scans the outbox, actions, asks and waits.** The runs phase joins live runs to the
   outbox, and `EXPLAIN QUERY PLAN` shows `SCAN outbox`, `SCAN asks`, `SCAN waits` and an
   automatic index on `actions`: no index covers `outbox (task, state)`, `asks (run)`,
   `waits (run)` or `actions (task)`. The outbox holds every prompt ever sent, so the scan grows
   with history. `gauge::time_out` scans the outbox too, 83 ms at scale 10. *Smallest fix:* those
   four indexes, in one migration. *Target:* under 5 ms a pass at scale 10. *Risk:* building them
   takes seconds on a large state file, once, at the upgrade. *Built:* migration 260 adds nine
   indexes, partial where the statements read only open rows, and `state/pass_indexes.rs` fails
   when a statement of the pass reads one of the four tables whole again, with statistics and
   without them. A state file has none, since Priory never runs `ANALYZE`. Two statements also
   changed so the index applies: a time wait's lookup names its kinds, and the parked gates lead
   their join. The pass now takes 62 ms at scale 10: the rest scans `tasks` and `runs`.
6. **Each message scans the waits.** Two statements that find the CI asks of a wait join `waits`
   on a name built from its task and id, so SQLite scans `waits` for every message: 5 ms each at
   scale 10, a third of a message's time. *Smallest fix:* store the wait's id on the ask, or
   index the name. *Target:* 1 ms a message at scale 10. *Built:* neither. The ask's name already
   ends with the wait's id, so the statements read the open CI asks through an index and the wait
   by its key. No column changes, so an older release that asks keeps the rows right. A message
   now takes 4.4 ms at scale 10: most of the rest is the lookup of the tasks that own a resource.
7. **Work that waits for one pass to finish.** The hourly `runners::prune` takes 2.9 s at scale 10,
   and a factory with no summarizer marks every task without a TL;DR skipped in one pass, about
   15 ms a task. Nothing reads the log meanwhile. *Built:* a pass prunes at most 1,000 rows and
   marks at most 500 tasks skipped, in one transaction, and the next pass goes on.
8. **A start makes its worktree inside the pass.** A clone, a fetch and `git worktree add` run in
   the runs phase, about 1.9 s a start on 50,000 files, so 5 starts held the daemon for 11 s. A
   step's detached checkout cost the same again. *Built:* a thread makes the worktree, and the
   detached checkout, while a `starts` row counts the start against `max_running` and memory
   grants. A later pass records the worktree and drops the row in one transaction, then admits
   the task again, with every check. Git adds it at its own path. A stopped daemon's next start
   moves a row's folder to the trash only when no run came after the row and git shows nothing in
   the folder but the unfinished add, and keeps it otherwise (see
   [runs.md](../daemon/runs.md#making-the-worktree)). The disk checks count a worktree being
   made at its repository's last size. *Target:* every pass
   under 1 s with 5 starts. 4 runs of 5 met it on a machine at load 8. *Left:* an action that
   adds back a worktree, such as `open-pr`, still adds it inside the pass.
9. **The page's own time.** At a 4 times CPU throttle, on the demo's state with 500 more tasks,
   the Desk took 1.6 s to its first draw and kept the main thread busy 376 ms on a refresh with
   one changed row. A profile of the Desk ranked the costs: about 620 ms running React and the
   reads' promises, 340 ms parsing, compiling and running `app.js`, 160 ms of layout, and 170 ms
   on the draw and 105 ms on each refresh writing the copy the page keeps on the device. The
   reads also waited for the bundle to run before they started. *Built:* the page writes its
   copy when the tab hides, and while it shows at most every 30 s, once no read is in flight.
   `boot.js` starts the Desk's reads and the ones every page makes before the bundle parses.
   *Left:* a moved revision still draws every list again with nothing changed, 225 ms at 4 times
   on the Desk, since each listing's body names the revision and each row takes it as a property
   for its writes. Rows that read the revision when clicked, and listings whose data leaves the
   revision out, would draw only the row that changed. Splitting the bundle per page saves at
   most the 340 ms of `app.js`, so it waits behind that.

After fix 9's first part, on the same machine, `main` first then the fix, each the median of 5
runs taken in turns at load 4 to 58, with `browser.mjs`:

| What, at 4 times | Before | After |
| ---------------- | ------ | ----- |
| The Desk's first draw | 1,593 ms, 1,134 to 1,994 | 1,284 ms, 1,222 to 1,521 |
| The Desk's refresh with one changed row, main thread | 376 ms | 260 ms |
| The Desk's refresh with nothing changed, main thread | 353 ms | 225 ms |
| A task's refresh with one changed row | 325 ms | 209 ms |
| Review's refresh with one changed row | 273 ms | 167 ms |
| Work's first draw | 1,357 ms | 1,547 ms, within the spread |

10. **A quiet daemon still reads its state about once a second.** With no event, hook or person,
    the daemon's pass on the seed takes 4 % of a core at scale 1 and 17 % at scale 10, and reads
    490 MB and 4.7 GB a minute, page cache hits included. `quiet_costs` runs the daemon's own loop
    on the seed and adds up each part of its passes. At scale 1 the dearest parts a minute were
    the runs phase's `tend` (2.2 s of the loop), the desk's repeats (2.2 s), the TL;DR catch-up
    (1.3 s and 274 MB) and the unstarted answers (0.6 s and 100 MB). *Built:* the unstarted
    answers read an index of their own (migration 266), and with `[daemon] skip_quiet` a pass
    skips the desk's repeats and the TL;DR catch-up while nothing they read changed and their next
    due time has not come ([overview.md](../daemon/overview.md#quiet-parts-of-a-pass)). Every
    30 s a pass runs every part and logs a part that found work then. *Target:* under 1 % of a
    core, and no answer later. *Left:* the parts of `tend`, `evidence::tick`, `read_states` and
    `age_queue` run on every pass, so the target is not met yet.

    Two designs could choose what a pass skips. Design A, built: each part records the tables its
    statements read, as the server's kept listings do, and runs again when one of their counts of
    changes moves or its next due time comes. Design B: each write adds its task to a set, and a
    part reads only the tasks in it. B would skip more, since a write to one task would wake
    nothing for the others, but every write path would have to add to the set, and one that
    forgot would leave a task stuck until the full pass. A misses nothing a counted table holds,
    reuses the counts that migration 261 added, and runs a part on every pass when it reads a
    table without counts, so a mistake costs CPU and not a late answer.

    `quiet_costs` measures 60 s after a warm-up of 30 s at scale 1 and 180 s at scale 10, so the
    start's TL;DR catch-up is done. `QUIET_RUNS=5` makes 5 live runs report progress, one a second.
    Each cell is the median of three rounds on a desktop at a load of 6 to 20, with skip off and on
    alternating, and the range after it:

    | Share of a core | Without `skip_quiet` | With `skip_quiet` |
    | --------------- | -------------------- | ----------------- |
    | Scale 1, nothing happening | 3.9 % (3.8 to 3.9) | 2.1 % (2.1 to 2.2) |
    | Scale 1, 5 runs report progress | 4.5 % (4.1 to 5.1) | 5.2 % (4.9 to 5.2) |
    | Scale 10, nothing happening | 14.1 % (12.0 to 14.1) | 7.3 % (6.6 to 7.7) |
    | Scale 10, 5 runs report progress | 16.8 % (14.9 to 18.2) | 17.1 % (14.1 to 17.2) |

    With nothing happening the key halves the CPU, and the bytes read fall from 365 MB to 16 MB a
    minute at scale 1, and from 4.7 GB to 1.7 GB at scale 10. With runs that report progress it
    saves nothing: each progress call writes `tasks`, which both skipped parts read, so they run on
    every pass. What a quiet daemon with the key still spends is the runs phase's `tend`, its
    admission and `state::due` first, then `read_states`, `evidence::tick`, `age_queue` and
    `cloud::tick`.

    Before the index of migration 266, `main` took 4.1 % of a core and 490 MB a minute at scale 1,
    and 17.3 % and 4.7 GB at scale 10, one run each.

The 10 s `messages` passes on a live daemon are not this cost. At scale 10 the benchmark drains a
backlog in 0.74 s a pass, under 1 s, and #1224 left them: a daemon of 1.3.150 still logged 4 in
five minutes, each with 0.8 to 2.5 s in the log. The tick log names the phase and its slowest
command, a 0 s tmux call, so the rest of the phase is work on the state that the benchmark's seed
does not hold. Finding it means timing each part of the phase on that daemon.

On one daemon, 42 ticks of a day took over 10 s, and in them a median of 7.7 s of the messages
phase sat in no named cost, at most 14.5 s. A profile there named `watches::post`, which reads the
whole inbox for each task done in the last 10 minutes. Slice 10 makes the line name such a call:
the three slowest parts of the longest phase, such as `watches 7.2s`, the drain's messages, and
each statement of 100 ms or more by its verb and first table (see
[home.md](../daemon/home.md#long-ticks)). 10,000 parts take 6 ms in a debug build, 0.6 µs each,
and a pass times a few dozen.

The worst COMMIT there, 8.6 s, is not a checkpoint. SQLite reports a statement's time before it
runs the checkpoint that follows a commit, so that checkpoint was never in the COMMIT time. On a
496 MB file on this machine's disk, at load 9, 2,000 commits of one row had a worst of 64 to 83 ms
with the checkpoint after the commit, and 50 to 99 ms with a passive checkpoint on another
connection each second: no difference over the noise. So the checkpoint stays where SQLite runs it,
and the line now gives its time and the pages the commits wrote. A COMMIT of few pages that takes
seconds waits on the sync of a busy disk; `synchronous` stays FULL, since NORMAL would lose the
last commits on a power cut.

The hooks and commands an agent runs take 2 to 50 ms, under what a person notices: they need no
fix.

## Where 10 times is possible

- Fix 1 gives more than 10 times on a distant log: the floor is one read, one acknowledgement and
  one publish a pass.
- Fixes 3, 5 and 6 give 10 times at scale 10, since each removes a scan that grows with history.
- Fix 2 cannot: a request costs at least one round trip to the log and one write to the state.

## Order and conflicts

1. Fix 1 first: it shortens every pass on a distant log, and fix 2 depends on it.
2. Fixes 5 and 6 each add a migration. Put them in one, or merge them one after the other, since
   two pull requests that bump the schema version conflict.
3. Fix 3 changes the web view and the server. Its revision per listing needs the writes of fixes 5
   and 6 to bump the right listing, so it comes after them.
4. Fixes 2, 4 and 7 stand alone.

## Later slices

1. Built. Batch the acknowledgements and the outbox flush (fix 1).
2. Built. Wake the pass on a new message (fix 2).
3. Built. The indexes of the pass, and the wait found by the id in its ask's name (fixes 5 and 6).
4. Built, the server's half. A revision per listing (fix 3), and the Desk's, attention's and
   the tasks' facts read once for all their items. Not built: paged listings, and a page that
   reads only the listings whose tables moved.
5. Built. Profile and cache the Abbots page (fix 4).
6. Built. Bound the prune and the TL;DR catch-up (fix 7).
7. Built. The browser's first draw and a refresh at a 4 times CPU throttle, in the benchmark.
8. Built. Make a start's worktree and detached checkout on a thread (fix 8).
9. Not built. Add back an action's worktree on a thread, as fix 8 does for a start's.
10. Built. Time each part of the messages phase in the tick log, its statements over 100 ms, its
    checkpoints and the pages its commits wrote, to find the live 10 s passes.
11. Built, the first part. Keep the page's copy off the refresh, and start the first reads in
    `boot.js` (fix 9). Not built: rows that do not draw again when only the revision moves.
12. Built. Skip a quiet pass's desk repeats and TL;DR catch-up with `[daemon] skip_quiet` (fix 10).
13. Not built. Skip or index the rest of a quiet pass: in `tend`, the admission and `state::due`,
    then `cloud::tick`, `overlap`, `evidence::tick`, `read_states` and `age_queue`, each with its
    next due time, to bring a quiet daemon under 1 % of a core.
