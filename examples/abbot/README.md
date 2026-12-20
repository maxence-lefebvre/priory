# Abbot

Lookout is an abbot that watches: a named agent with a face that owns a Slack trigger on the
alerts channel and a schedule trigger that sweeps the desk at 08:00 on workdays. Each message and
each sweep wakes it in a fresh session. The wake reads Lookout's journal digest and the entries
since it, then the event. A small model sorts the wake first, as `ignore`, `note`, `act` or `ask`,
and only `act` runs Lookout's own agent. A message the journal already holds starts no second
triage: its entry's count goes up instead. At 05:00 a built-in schedule has Lookout write a new
digest of its journal.

Every task its triggers start gets the lane `me/lookout` and the label `abbot=lookout`, and so
does every worker it starts with `priory add --workflow investigate`. The web view's Lookout
panel at `/abbots/lookout` lists what needs you, what it closed this week and when it runs next.
See [abbots.md](../../docs/design/abbots.md).

## What it needs

`claude` on `PATH`, `PRIORY_DB` set for the intake and the daemon, and the Slack intake set up
([slack.md](../../docs/intake/slack.md)). The agent runs `priory`, so put Priory's binary on the
daemon's `PATH`. Replace `C0123` in `triggers/alerts-slack.toml` with your alerts channel's id,
replace `owner/repo` in each file of `triggers/` with the repository its runs work in, and rename
`runners/my-machine.toml` after your machine's Tailscale hostname.

## Gates

- No step is irreversible. The triage's `ask` puts one question on your desk: act, or ignore.
- Lookout starts only `investigate` workers, which read and change nothing.
- The agents' permissions deny file edits, `git push` and `gh api`. The triage agent runs no
  shell command.

## Run it

```sh
cp -r examples/abbot my-factory
priory check my-factory
priory abbots my-factory
export PRIORY_DB=~/.local/state/priory-oss/priory.db
priory intake my-factory    # keeps polling: run the daemon in a second terminal
priory daemon my-factory
```
