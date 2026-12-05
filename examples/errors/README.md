# Errors

Every hour on workdays, an agent reads the error tracker's new issues and matches each one to
today's focus and to the pull requests merged in the last 7 days. It asks you before it files the
matches as Linear issues in team `ENG`, each with its evidence. Each filed issue waits in the
`errors` pool, and the picker starts a fix for it when the factory has headroom.
[keep-busy.md](../../docs/design/keep-busy.md#the-errors-pool) explains the design.

## What it needs

- `claude`, `gh`, `jq` and `curl` on `PATH`, and `PRIORY_DB` set for the intake and the daemon.
- `LINEAR_API_KEY` for the intake, the `linear` trigger and `bin/filed`.
- An error tracker token of read scope only, for the triage agent.
- A morning report that labels the day's focus tasks `focus=<date>`, so the triage can read them
  with `priory tasks --label focus=<date> --json`. Without focus, it matches merged pull requests
  only.

Replace `acme/app` in `triggers/` and `ENG` in `triggers/errors-pool.toml` and the triager's
prompt. Rename `runners/my-machine.toml` after your machine's Tailscale hostname.

## Gates

- `triage` reads both trackers and writes to neither. The guard denies every issue tracker write
  in it.
- `approve-filing` asks you before `file` creates any issue. `skip` ends the run.
- `file` may make the `linear-write` and `mcp-write` calls, and its `max_per_run = 3` and
  `max_per_day = 10` cap them. The guard denies the fourth issue of a run and the eleventh of a
  day. The agent lists what it held back, and the next run files it.
- `bin/filed` finds an issue that already names an error, open, closed or archived. Both steps
  run it, so an error you rejected by closing its issue is never filed again. The agent works in
  the target repository, so it calls the script as `"$PRIORY_FACTORY/bin/filed"`.
- Each issue gets `zone:yellow`, so its fix runs with a plan you approve, and `approve-pr` asks
  you before `open-pr` opens the pull request. Only you set `zone:green`.

To file without the approval, remove `approve-filing` and give `file` an `autonomous` reason that
you wrote, such as `"it files at most 3 issues a run, each one yellow"`.

## Run it

```sh
cp -r examples/errors my-factory
priory check my-factory
export PRIORY_DB=~/.local/state/priory-oss/priory.db
priory intake my-factory    # keeps polling: run the daemon in a second terminal
priory daemon my-factory
```

`e2e/files-once.toml` plays one run with a fake agent: `cargo test -p priory --test factory_e2e`.
