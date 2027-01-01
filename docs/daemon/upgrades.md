# Upgrades

With `[upgrade]` in `factory.toml`, the daemon installs newer releases of Priory by itself. Without
it, the daemon looks nothing up. To turn it on, follow
[How to upgrade Priory automatically](../upgrading-automatically.md).

## Finding and verifying a release

Every [`every`](../reference/factory.md#upgrade), the daemon reads the list of releases from GitHub
with `curl`, with no token and over HTTPS alone. It takes the newest version of its `channel`, never
a draft, a pre-release, an older version or a version it refused. Then it downloads the binary for
this machine, checks its sha256 against the `.sha256` beside it, and verifies GitHub's build
provenance attestation for that sha256.

The attestation is a Sigstore bundle. Priory checks it offline, with two keys in its source and no
`gh`:

1. Fulcio's intermediate key signed the certificate, which GitHub Actions asked for.
2. The certificate names `.github/workflows/release.yml` of this repository, at the tag `v<version>`,
   the repository's and its owner's numbers, which a rename does not change, the event `push`, and a
   GitHub-hosted runner.
3. The certificate's key signed the statement, which names the binary and its sha256.
4. Rekor's key signed an entry of this signature, at a time inside the certificate's 10 minutes.

It does not check the entry's Merkle proof, nor the certificate's timestamp from the transparency
log. When Sigstore rotates either key, each release is refused until a person installs one that
holds the new key. The running binary must verify the same way, or the daemon would replace a build
someone made themselves. The right to push a `v*` tag is enough to make a release that passes all of
this, since the workflow that runs is the one at the tag: protect the tags too.

## A quiet moment

A verified release waits in `$PRIORY_HOME/upgrade/`, which a jail hides, until it is outside
`[upgrade.not_during]`, Priory is not paused, and the daemon runs no command, recipe, sweep script,
handler, summary or delivery, and compacts no shared session. A restart would end each of those
`interrupted`. After a day, the desk says what it waits for. It never forces its way in.

A live run does not hold the upgrade back: its agent stays in tmux, and its tool calls, hooks and
`priory memory` wait up to 30 seconds for the next daemon, as in an upgrade by hand (see
[home.md](home.md#socket-spool-and-lock)). The tool guard does not wait: a guarded command the agent
starts in the gap is denied, and the agent sees why. A [cloud run](cloud.md) holds the upgrade back
only until its session started. An edit of a key that only a restart applies, such as `[serve]`,
puts the upgrade off until the daemon restarted with it.

## The rehearsal

Before anything stops, the old binary and then the new one run `priory check` on the factory, and
`priory upgrade probe` on copies of the state and the log. A release that fails where the old binary
passes is refused. When the old one fails too, the fault is this machine's and the upgrade is put
off. When the copies' version or tables changed, the release migrates. When the running binary can
still open the migrated state (see [Additive migrations](#additive-migrations)), the release installs
like one that does not migrate. Otherwise it needs no live run at all, not only a quiet moment.

## The swap

The daemon starts a helper, `priory upgrade resume` from a private copy of the old binary, in a
transient user unit. Once the helper holds its lock, within 10 seconds or the upgrade is put off,
the daemon starts nothing more. The helper first gets ready while both services run, within 30
seconds:

1. it copies the new binary beside the old one and verifies the copy and the old binary again, and
   checks with `priory upgrade startable` that the old binary could start again in the daemon's
   environment, so a missing token or a taken address puts the upgrade off;
2. it keeps the old binary under two more names, one for a rollback, and reserves 64 KiB for a
   rollback's last records;
3. it looks for a quiet moment again. For a release that migrates, no other process may have either
   database open, such as a standalone `priory serve`, whose webhooks a rollback would lose;
4. it records which units run, so it later starts those alone, never one a person stopped.

A failure so far stops nothing. Then it:

5. stops both services, looks for a quiet moment once more, and copies both databases with
   `VACUUM INTO`. When this fails, it starts them again;
6. renames the new binary over the old one, then runs `priory check` with it;
7. starts the services, waits up to 2 minutes for the daemon to answer its version on the socket,
   and watches for a minute that it stays the same process, and the intake too.

After a migration, only the daemon starts at step 7. It answers its version but reads no message,
serves nothing and starts no run, and any other process that would open the state or the log is
refused with `an upgrade of priory is in progress: try again in a few minutes`. The helper commits
once the minute passed, and the daemon goes on and the intake starts. Priory keeps the old binaries
and backups of the last 3 upgrades.

## Additive migrations

Each migration after schema 123 declares its kind in `KINDS` in `state.rs`. An additive one creates
tables, indexes and triggers on its own tables, adds columns that are null or have a default, refers
to no old table, and writes no value into an old column that the release before would misread.
Tests refuse a declared additive migration that does more.

The daemon keeps the oldest schema that may open the state in the file's `application_id`: the
schema of its last migration that is not additive. Any binary at least that old opens the newer file
and leaves it as it is. One of 1.3.10 or before reads no floor and refuses it. So an additive release
starts the intake with the daemon, holds nothing back, and keeps the state on a rollback.

## Rollback

When a step fails from step 6 on, the helper stops the services, puts the old binary back, and
starts them. It first moves back the backup of each database whose schema the release changed
without an additive migration. A rollback only renames and unlinks, so a full disk does not stop it.
The helper writes each phase to `$PRIORY_HOME/upgrade/journal.json` first, so a killed helper that
systemd starts again goes on before the swap and rolls back after it. A service that finds a journal
no helper works on, as after a reboot, starts the helper and exits.

## Refused or put off

A release is refused for good when the fault is its own: it fails `priory check` where the old binary
passes, it says another version, or its daemon ends by itself. When the old daemon does not answer
after the rollback either, the fault is this machine's, and the refusal is cleared.

Everything else puts the upgrade off, such as a missing tool, a timeout, an almost full disk, a
killed helper, a busy moment, or a service a person stopped meanwhile. It waits 1 hour, then twice as
long each time up to 24 hours, also across a restart, so a release whose daemon hangs is tried once a
day. `priory upgrade retry VERSION` forgets a refusal or a wait.

Each end writes one [`factory.upgrade.*` record](../trace-schema.md#factoryupgradeinstalled-factoryupgraderolled_back-factoryupgradeput_off-and-factoryupgraderefused)
and one report on the desk, which the daemon that runs next records from the helper's file.

## A person's upgrade

`priory upgrade PATH` stages a build of a person's own, and `priory upgrade --release VERSION`
stages a release of any channel, which it downloads and verifies as the daemon does. Either replaces
what the daemon had staged, forgets that the version was refused or put off, and returns. The
daemon then takes it through the same quiet moment, rehearsal, swap and rollback, even without
`[upgrade]` or with `upgrade = false` in the runner file, but within `[upgrade.not_during]`. It
looks for no release meanwhile. The units are the ones `[upgrade]` names, or `priory-daemon.service`
and `priory-intake.service`. What keeps it from upgrading, such as a unit that is not installed,
puts it off with its reason on the desk.

The helper skips the attestations of a build alone: it still checks its sha256, its `priory check`,
its version and that its daemon answers. Its `factory.upgrade.installed` record carries
`unverified`, and the desk says that no attestation proves it.

`priory upgrade --rollback` takes the last upgrade to the running version that Priory keeps. It says
which binary it puts back and which backups it restores, and does nothing more. With `--yes`, it
starts the helper from the kept binary, which stops the services, puts the binary back, restores the
backup of each database the upgrade migrated without an additive migration, and starts the services
that ran. The version is then refused, as after an automatic rollback. A backup restored loses every
change since the upgrade.

## Limits

- Priory cannot tell whether a release changes a Postgres log's tables without opening it, so
  `priory check` refuses `[upgrade]` with a Postgres log. Upgrade those runners by hand, one at a
  time and one right after the other: a runner left on an older build can claim requests that the
  others' filters refuse or drop ([runners.md](runners.md#upgrading-runners-that-use-filters)).
  On a herdr-bus log, `upgrade = false` in a runner file leaves one machine out.
- Upgrade the runners before the intake when they run on other machines. A runner older
  than the intake's merge-state or draft-state events starts one run per event for a task that
  subscribes to a pull request and has no gate of its own (see
  [pull-requests.md](../intake/pull-requests.md#merge-conflicts) and
  [drafts](../intake/pull-requests.md#drafts)).
- Once a migration is committed, going back is a person's choice: it loses what came after the backup.
- What a release writes into unchanged tables before it fails stays after a rollback.
- Only this user's processes are seen to hold a database, and one that opens it after the last look
  is not. A `herdr-bus` client of another program that writes the log's file is not held back.
- A run outside a jail is the same user, so it can write to `$PRIORY_HOME/upgrade/` after the
  installed copy was verified.
- A reboot mid-upgrade, with a new binary that does not start, leaves the services down.
- The binary's folder must be on a filesystem with hard links. Only systemd user services upgrade,
  with systemd 249 or later for the environment check. The daemon never re-executes itself.
