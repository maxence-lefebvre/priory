# Abbot

Bonjour is an abbot: a named agent with a face that owns three schedule triggers. At 07:00 on
workdays it writes a standup, at 10:30 it checks that you took a break, and at 18:30 it writes a
wrap-up. Each line goes to your desk with `priory post bonjour`. Every task its triggers start gets
the lane `me/standup` and the label `abbot=bonjour`, and the web view's Bonjour panel at
`/abbots/bonjour` lists what needs you, what it closed this week and when it runs next. See
[abbots.md](../../docs/design/abbots.md).

## What it needs

`claude` on `PATH`, and `PRIORY_DB` set for the intake and the daemon. The agent runs `priory`,
so put Priory's binary on the daemon's `PATH`. Replace `owner/repo` in each file of `triggers/`
with the repository its runs work in, and rename `runners/my-machine.toml` after your
machine's Tailscale hostname.

## Gates

- No step is irreversible, so it asks you nothing unless a line needs your decision. Its only
  writes are report lines on your own desk, which `priory inbox read SEQ` marks read.
- The agent's permissions deny file edits, `git push` and `gh api`.

## Run it

```sh
cp -r examples/abbot my-factory
priory check my-factory
priory abbots my-factory
export PRIORY_DB=~/.local/state/priory-oss/priory.db
priory intake my-factory    # keeps polling: run the daemon in a second terminal
priory daemon my-factory
```
