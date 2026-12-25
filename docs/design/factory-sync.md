# One factory record, pulled by every machine

This note designs how every machine that runs Priory reads the same factory. The record is the
factory's git repository, branch `main`. Each runner and each diocese service reads a read-only
clone that pulls `main` when the intake announces a new commit. People and agents edit in a
second clone and push. The note builds nothing. It holds what exists, the model, the failure
modes, the rejected alternatives, five slices that each ship alone, and the open questions with a
recommendation each.

Status: designed, not built. No slice is on main: no message announces a factory commit, no
machine pulls its factory, and `priory.runner.alive` carries no commit
([events.md](../reference/events.md#prioryrunneralive)).

## Why

Each machine keeps its own copy of the factory folder, and the copies drift. One diocese held three
copies of one factory, with 101, 96 and 94 files. Each factory change is copied by hand to every
machine, so a runner can run last week's workflow while another runs today's, and nothing shows
it.

## Settled before this note

The operator decided these points. The note designs around them.

1. The record is the factory's git repository, branch `main`. The diocese holds no second record.
2. Each machine reads a read-only clone that pulls `main`. Priory reads only that clone, and keeps
   no folder per commit.
3. People and agents edit in a second, read-write clone. A change reaches the machines only through
   a push to `main`.
4. The factory folder holds only configuration. Anything a run writes lives in Priory home.

## What exists today

- **A command finds the factory through `DIR` or `PRIORY_FACTORY`.** `factory::folder` and
  `factory::named_folder` in `crates/priory-factory/src/factory/mod.rs` take the given folder, then
  `PRIORY_FACTORY`, then the current folder. [Running as services](../running-as-services.md) sets
  `PRIORY_FACTORY` in each machine's `~/.config/priory/env`, so the folder is already outside the
  binary and the units.
- **The daemon reloads an edit and keeps the last good factory.** `reload::Watch::poll` in
  `crates/priory-core/src/reload.rs` fingerprints the files that `FILES` and `CONFIG_FOLDERS` name,
  and watches the reflog of `HEAD` through `reflog`. On a change it runs `rules::validated`, which
  is `priory check`. `Live::poll` in `crates/priory-core/src/daemon/serving.rs` applies a factory
  that passes and strands no task. A refused edit keeps the last good factory, prints each problem
  once through `reload::report`, and writes a `factory.config.refused` trace record through
  `reload::record`. A pull that moves files is such an edit, so the daemon reloads a pulled factory
  with no new code.
- **The intake starts again on a validated edit.** `intake_run` in `crates/priory/src/run/daemon.rs`
  passes `intake::run` a callback that polls its own `reload::Watch` once a second
  (`RELOAD_EVERY` in `crates/priory-intake/src/intake.rs`). On `Polled::Loaded` the loop returns,
  and `intake_run` execs the same binary with the same arguments. The new intake reads its triggers
  in `intake::run` and resumes from its cursors on the log. A refused edit prints its problems and
  keeps the running triggers.
- **Each record carries the factory's commit, but no message does.** `runtime::revision` in
  `crates/priory-runtime/src/runtime.rs` returns the last commit that changed files under the
  factory folder (`git log -1 -- .`). The daemon puts it in every trace record as
  `factory_revision`. It ignores uncommitted changes, and `priory.runner.alive`, which
  `runners::tick` in `crates/priory-core/src/runners/outbox.rs` publishes once a minute, carries
  only the runner's name.
- **A refused reload reaches the desk only for `keep-busy` files.** `keep_busy::reloaded` in
  `crates/priory-core/src/keep_busy.rs` posts an inbox report when a problem names a `keep-busy`
  file. Every other refused reload is a stderr line and a trace record.
- **Priory already pulls a git ref and keeps the last good commit.** `Fetcher::start` in
  `crates/priory-core/src/kit.rs` fetches the shared skills' ref into a mirror under Priory home,
  and keeps the last good commit when a fetch fails ([skills.md](../daemon/skills.md#a-kit-repository)).
- **The GitHub webhook takes no push.** `observe` in `crates/priory-intake/src/intake/webhook.rs`
  maps issues, pull requests, reviews and comments, and drops every other event.
- **The intake reads private repositories with an installation token.** `[intake] github_tokens`
  maps each owner to a token file that a timer refreshes
  ([diocese.md](diocese.md#secrets-on-the-diocese)).
- **Per-machine settings already live outside a shared file.** `runners/<hostname>.toml` holds a
  runner's platform, share, filters, memory gate and `upgrade` switch
  ([runners.md](../reference/runners.md)). Secrets and paths live in each machine's environment
  file.

### What writes into the factory folder

A search of every non-test use of `factory.dir` and `PRIORY_FACTORY` finds no file that Priory's
own code writes there. Task worktrees, clones, spools and the push keys are under Priory home
([home.md](../daemon/home.md#what-it-holds)). The clutter comes from three other places.

| Path or writer | Where it comes from | Where it moves |
| -------------- | ------------------- | -------------- |
| Files a factory script writes to its current folder | These programs run with the factory folder as their current folder: a `[pre]` script (`pre::decide` in `crates/priory-intake/src/pre.rs`), an `[asks] deliver` command (`deliver::tick` in `crates/priory-core/src/deliver.rs`), a `[runs] attach` command (`attach::start` in `crates/priory-core/src/attach.rs`), a decision model (`decision::call` in `crates/priory-core/src/decision.rs`) and an `intent` scorer (`intent::call` in `crates/priory-core/src/intent.rs`) | A folder per program under Priory home, such as `$PRIORY_HOME/scripts/<kind>/`, given as the current folder and as `PRIORY_SCRATCH` |
| Files a `run` action writes when its task has no worktree | `start_command` in `crates/priory-core/src/daemon/actions.rs` runs it in the factory folder when `due.worktree` is empty | `$PRIORY_HOME/tasks/<task>/`, its folder for the task |
| Upgrade backups, such as `priory.db.upgrade-<version>-<op>` | `upgrade::plan` in `crates/priory-core/src/upgrade.rs` writes each backup beside `PRIORY_DB`, `HERDR_BUS_DB` and the binary. They land in the factory folder when one of those paths points into it | Nowhere new: `priory check` refuses `PRIORY_HOME`, `PRIORY_DB` or `HERDR_BUS_DB` inside the factory folder |
| Drafts, disabled triggers and other hand-kept files | People and their own scripts. No Priory code writes them | Out of the repository: a draft becomes a branch in the read-write clone, and a disabled trigger is deleted on a branch or paused with `priory pause` |

Config can also point outside its folder with a relative path: `[asks] targets` such as
`{ ops = "../ops" }`, and a kit's `repo` (`kit.rs` resolves it from the factory folder). A
relative path that leaves the factory folder breaks once the factory moves into Priory home, so the
runtime split refuses it.

## The model

### Announce

The diocese's intake watches the factory repository's `main` and publishes `factory.changed` with
the commit:

```json
{ "repo": "owner/factory", "branch": "main", "commit": "4f1c2e0", "previous": "9ab03d1" }
```

`[factory] repo` in `factory.toml` names the repository. The intake polls it once a minute, on the
same tick as its other sources (`EVERY` in `intake.rs`), with
`gh api repos/<repo>/commits/main` and the last ETag. An unchanged branch answers 304, which costs
no rate limit, so polling costs one conditional request a minute: 1,440 a day.

A `push` webhook fits the existing GitHub webhook: `observe` gains one case, `("push", _)` on the
factory repository's `refs/heads/main`, and the signature check stays as it is. The poll stays as
the fallback, as for every other GitHub source, and the message's id is the UUIDv5 of the commit,
so a webhook and a poll that see the same push publish one message.

### Pull

Each daemon and each diocese service that loads the factory reads `factory.changed` from the log.
On a commit it does not have, it runs, in its clone:

1. `git fetch origin main`.
2. `git merge --ff-only FETCH_HEAD`.
3. Nothing else. The file change is an edit that `reload::Watch` sees, so the existing path runs
   `priory check` and reloads. A failed check keeps the last good factory, as it does today.

The pull also runs at start and once an hour, so a machine that missed a message, or was off,
catches up.

The desk shows a failed check from any machine, not only `keep-busy` problems: `reload::record`
already has the problems, and the slice posts them as one report per machine and commit.

#### What read-only means

Both a clone Priory owns and file permissions:

- **Priory owns the clone.** It lives at `$PRIORY_HOME/factory/`, made by `priory factory clone
  <url>`, and `PRIORY_FACTORY` points at it. Priory refuses to pull a clone with local commits or
  uncommitted changes, and says which.
- **Its files are read-only.** After each pull Priory removes the write bits from every file and
  folder of the working tree, and restores them on its own folders only for the next pull. A
  script that writes there fails at once with a permission error, instead of leaving a file that
  drifts. Git keeps working, because Priory restores the bits before it merges.

#### A clone that is not fast-forwardable

It should never occur. The clone has no local commits, since nobody edits it and Priory refuses to
pull a dirty one, and branch protection on `main` refuses a force push. If it does occur, `main` was
rewritten. Priory then keeps the last good factory, stops pulling, and posts a report on the desk
with both commits. A person runs `priory factory clone --again`, which moves the old clone aside
and clones afresh. Priory never resets on its own, because a rewritten `main` is the one case where
a person should look first.

### The intake

The intake needs no new reload path. It loads its triggers in `intake::run`, and `intake_run`
already starts the binary again after its `reload::Watch` sees a validated edit. A pull is such an
edit. The restart is controlled: the intake resumes from its cursors on the log, and
`same_change` and the message ids stop a repeat. It takes about one second, and a GitHub webhook
delivered in that second is retried by GitHub.

The intake both announces the commit and pulls it. It publishes `factory.changed`, reads it back
like every other service, and pulls. One path for every service is simpler than a special case
for the announcer.

### Visibility

`priory.runner.alive` and `priory.diocese.alive` gain two fields:

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `factory` | string | The commit of the loaded factory: `HEAD` of the clone when it was loaded |
| `dirty` | boolean | The loaded factory has uncommitted changes, or a commit not on `origin/main` |

The desk shows each machine's commit beside the newest `factory.changed`. A machine on an older
commit for more than 10 minutes is drift. The desk also shows the last failed check of each
machine, with its problems, until a later commit loads.

`runtime::revision` stays as it is for trace records. The heartbeat reads `HEAD` instead, so it
matches the commit in `factory.changed` even when the commit changed no factory file.

### Credentials

Each machine reads the factory repository with a credential that can only read it, and the factory
never holds one:

- **On the diocese**, the intake already holds a read-only installation token per owner. Git reads
  it through a credential helper that prints the token file `[intake] github_tokens` names, so the
  diocese adds no secret.
- **On a runner**, a read-only deploy key, one per machine, in `~/.ssh/` and named in the
  machine's environment file through `GIT_SSH_COMMAND`. A deploy key reaches one repository only,
  and removing it cuts off one machine.

### Trying a change before pushing

A person points one daemon at the read-write clone for a short time with `PRIORY_FACTORY` and
restarts it. That machine's heartbeat then says `dirty: true`, and the desk shows "uncommitted
factory" in amber beside it, with the clone's branch. The daemon reloads on each save, as it does
today. Pointing it back at `$PRIORY_HOME/factory/` ends the trial. This needs no new mode, only the
`dirty` field.

### Per-machine differences

No machine needs a local edit:

- `runners/<hostname>.toml` holds the platform, the agents' share, filters, the memory gate and the
  `upgrade` switch, in the shared repository.
- The environment file holds paths and secrets: `PRIORY_FACTORY`, `PRIORY_HOME`, `PRIORY_DB`,
  `HERDR_BUS_DB`, tokens and the deploy key's `GIT_SSH_COMMAND`.
- `[intake] host` names the one machine that runs the intake.

A difference that fits neither belongs in a runner file key, added by its own change.

## Failure modes

| Failure | What happens |
| ------- | ------------ |
| GitHub is down | No `factory.changed` and no pull. Every machine keeps its factory. The hourly pull catches up |
| A machine misses the message | The hourly pull and the pull at start catch up. The desk shows its drift meanwhile |
| A pushed commit fails `priory check` | Every machine keeps the last good factory and the desk shows the problems on each machine. The fix is the next push |
| A commit passes on one machine and fails on another | The files are the same, so the check differs only with the binary, such as during an upgrade. The desk shows the failing machine on its own |
| A script writes into the factory folder | It fails with a permission error. Its log names the path |
| `main` is rewritten | The pull refuses, the machine keeps its factory, and the desk asks a person to clone again |

## Rejected alternatives

- **A snapshot folder per commit**: it multiplies folders to sweep, and a pull into one clone
  already gives an atomic enough switch, since the reload waits for the files to settle.
- **A record on the diocese, served over the log**: it makes a second record beside git, with its
  own history, review and access rules.
- **Rsync from one machine**: it copies drift as fast as it copies fixes, has no history, and stops
  when that machine is off.

## Slices

Each slice ships alone and leaves the factory working.

### 1. The runtime split

- `priory check` warns on a file in the factory folder that git does not track, and refuses
  `PRIORY_HOME`, `PRIORY_DB` or `HERDR_BUS_DB` inside it.
- Factory scripts and `run` actions without a worktree run in their folder under Priory home, with
  `PRIORY_SCRATCH`. They still get `PRIORY_FACTORY` to read the factory.
- `priory check` refuses a relative path in config that leaves the factory folder.
- Migration: the release notes say to run `priory check`, move each listed file out, and replace
  each relative path that leaves the folder with an absolute one.

It is useful without sync: a factory folder that holds only configuration can be committed whole.

### 2. The owned clone and the pull

`[factory] repo`, `priory factory clone`, the pull at start and once an hour, the read-only
permissions and the refusals on a dirty or rewritten clone. Machines converge within an hour.

### 3. `factory.changed`

The intake polls `main` and publishes `factory.changed`, and every service pulls on it. Machines
converge within about a minute.

### 4. Drift on the desk

The `factory` and `dirty` heartbeat fields, the drift and the last failed check per machine, and
the amber "uncommitted factory".

### 5. The push webhook

`observe` takes a push to the factory's `main`. Machines converge within seconds.

## Open questions

- **Should a failed check on one machine stop the others from loading the same commit?**
  Recommendation: no. Each machine checks its own files, and holding back the healthy ones turns
  one machine's problem into a factory-wide one.
- **Should Priory clone the factory over HTTPS with the GitHub App on runners too?** Recommendation:
  no for now. Runners hold no app token today, and a deploy key per machine is simpler to revoke.
- **Should `PRIORY_SCRATCH` be kept between runs of a script?** Recommendation: yes, per script, so
  a `[pre]` script can keep a cursor. The sweep removes a folder unused for 30 days.
