# Runners

A runner is a machine that runs agents. Each file `runners/<hostname>.toml`, `.yaml` or `.yml`
describes one, named by the machine's Tailscale hostname. Capacity is measured live, so the file
holds only the platform and the share of the machine its agents may take together.

Schema: [`config/runner.json`](../schemas/config/runner.json).

## Keys

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `platform` | table | yes | | The machine's operating system and CPU architecture | `{ os = "linux" }` |
| `platform.os` | `linux`, `macos` or `windows` | yes | | The operating system | `"linux"` |
| `platform.arch` | string | no | | The CPU architecture | `"x86_64"` |
| `agents` | table | no | 90% of each | The share of the machine the runner's agents may take together. See [room.md](../daemon/room.md#agents-slice) | `{ cpu = "50%" }` |
| `agents.cpu` | share | no | `"90%"` | The share of the machine's CPUs they may load | `"50%"` |
| `agents.memory` | share | no | `"90%"` | The share of the machine's memory they may take | `"60%"` |
| `upgrade` | boolean | no | `true` | Whether the factory's [`[upgrade]`](factory.md#upgrade) applies to this machine | `false` |
| `filters` | list of tables | no | none | The tasks it claims and starts. See [Filters](#filters) | `[{ match = "!project=oss" }]` |
| `filters.match` | string | yes | | `key=value` accepts only tasks with that label. `!key=value` accepts only tasks without it | `"!project=oss"` |
| `filters.when` | table | no | always | When the filter applies. Outside it, the filter is lifted | `{ hours = "08:00-18:00" }` |
| `filters.when.days` | list of `mon` to `sun` | no | every day | The weekdays it applies on. With `hours` that pass midnight, the day they start on | `["mon", "tue", "wed", "thu", "fri"]` |
| `filters.when.hours` | string | no | the whole day | `HH:MM-HH:MM`, from the first time to before the second. It may pass midnight | `"08:00-18:00"` |
| `filters.when.timezone` | string | with two or more runner files | the machine's | The IANA zone the days and hours are read in | `"Europe/Paris"` |
| `memory` | table | no | the factory's `[memory]` | The memory gate on this machine | `{ give_up_after = "20m" }` |
| `memory.give_up_after` | duration, below `"1h"` | no | the factory's | Replaces the factory's [`[memory] give_up_after`](factory.md#memory) on this machine | `"20m"` |
| `moves` | table | no | the factory's `[moves]` | Replaces the factory's [`[moves]`](factory.md#moves) on this machine, with the same keys | `{ offer = false }` |
| `moves.offer` | boolean | no | `true` | Whether this machine offers its tasks. It takes other runners' offers either way | `false` |
| `moves.offer_after` | duration | no | `"10m"` | How long a task that never started waits for room before this machine offers it | `"30m"` |
| `moves.prefer_clones` | boolean | no | `true` | Whether a runner with a clone of the task's repository gets the offer first | `false` |
| `accounts` | list of tables | no | none | This machine's other Claude accounts, in the order the daemon tries them after `main`. See [Accounts](#accounts) | `[{ name = "second", dir = "~/.claude-second" }]` |
| `accounts.name` | string | yes | | The account's name, the same on every runner that has the account | `"second"` |
| `accounts.dir` | string | yes | | The account's config folder: `~/` and a path, or an absolute path | `"~/.claude-second"` |
| `accounts.ceiling` | table | no | each cap's own | The account's own usage cap ceilings, in percent, 1 to 100, with `[accounts] pick = "room"` | `{ seven_day = 95 }` |
| `accounts.ceiling.five_hour` | integer, 1 to 100 | no | the cap's own | The five-hour window's ceiling on this account | `90` |
| `accounts.ceiling.seven_day` | integer, 1 to 100 | no | the cap's own | The seven-day window's ceiling on this account | `95` |
| `accounts.cloud_environment` | string | no | none | The `env_` id of this account's own cloud environment. Without it, no `claude-cloud` run starts on this account. See [cloud.md](../daemon/cloud.md#on-another-account) | `"env_01abc"` |
| `accounts.connectors` | list of strings | no | none | The claude.ai connectors this account shares with `main`, each signed in to the same workspace as `main`'s. A run of an agent with [`connectors`](agents.md#connectors) starts on this account only when this list holds each of them. Names must match exactly. See [Connectors on another account](#connectors-on-another-account) | `["Linear", "Sentry"]` |

A share is a number followed by `%`, above 0 and at most 100, such as `"60%"`.

## Example

<!-- example: factory/runners/laptop.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/runner.json
platform = { os = "linux", arch = "x86_64" }
agents = { cpu = "50%", memory = "60%" }   # a laptop in use; omit for 90% of each
```

## Filters

A runner claims and starts only the tasks that every filter whose window is open accepts. A
filter matches the task's labels, which its trigger's `labels` or `priory request --label` set
(see [triggers.md](triggers.md)). This desktop keeps tasks labelled `project=oss` off it on
weekday work hours, and takes them at night and at weekends:

```toml
platform = { os = "linux" }

[[filters]]
match = "!project=oss"
when = { days = ["mon", "tue", "wed", "thu", "fri"], hours = "08:00-18:00", timezone = "Europe/Paris" }
```

A factory of one runner applies its runner file's filters too. A task they hold waits, queued,
with the reason `runner desktop's filter !project=oss holds it until 18:00`. The time is in the
filter's timezone, with the weekday when it is not today, such as `Mon 08:00`. A filter with no
window holds its tasks with no time. [runners.md](../daemon/runners.md#placing-tasks-with-filters)
says when each runner checks them.

## Accounts

`accounts` names this machine's other Claude accounts, each by a name and its config folder. The
main account, named `main`, is the one the daemon runs with: the folder of `$CLAUDE_CONFIG_DIR`,
else `~/.claude`. It needs no entry and always comes first. The others follow in the file's order.

```toml
platform = { os = "linux" }
accounts = [{ name = "second", dir = "~/.claude-second" }]
```

- `priory check` refuses an entry named `main`, two entries with one name or one folder, and a
  folder that is empty or relative.
- It warns for an entry whose folder is the main account's. That entry shows `main`'s readings.
- [`priory accounts add`](cli.md#priory-accounts) creates a folder, links it to the main
  account's, and adds the entry as an `[[accounts]]` table.
- Sign a folder in once with `CLAUDE_CONFIG_DIR=~/.claude-second claude auth login`. Priory never
  signs a folder in or out, and never reads its credentials.

[`priory accounts`](cli.md#priory-accounts) lists each account, whether it is signed in, and its
readings. The daemon probes each account for them. It also lists each connector whose last check
failed on an account, until that account is asked again. A run uses an account other than `main` only
when `factory.toml` sets [`[accounts] pick = "room"`](factory.md#accounts): see
[spend.md](../daemon/spend.md#picking-an-account-with-room).

- `priory check` also refuses a `ceiling` outside 1 to 100, and `pick = "room"` when no runner file
  names an account.
- It refuses a `cloud_environment` that does not start with `env_`, two runner files that give one
  account two ids, and a `claude-cloud` agent whose `accounts` names an account with none.
- It refuses an agent with `connectors` whose `accounts` names an account whose `connectors` lacks
  one of them.

### Connectors on another account

Connectors belong to the claude.ai account that `claude` signs in with. Priory cannot see whether
two accounts reach the same workspace, so an account's `connectors` is the person's word that each
one does:

```toml
accounts = [
  { name = "second", dir = "~/.claude-second", connectors = ["Linear", "Sentry"] },
]
```

- Names must match exactly, since Claude Code builds the tool names from them: `Honeycomb` and
  `Honeycomb MCP` are two connectors. `priory check` names the near miss when a listed name differs
  only in case, spaces or one added word.
- Without the key, no run of an agent with `connectors` starts on the account.
- Before the run, the daemon checks the connectors on the account the run will use, with that
  account's `CLAUDE_CONFIG_DIR`: see [agents.md](agents.md#connectors).
- When that check fails on an account other than `main`, the task is not blocked. For 10 minutes,
  no run that names that connector starts on that account, and no check asks it again. The run
  goes to the next account or waits for `main`, and its reason and `priory accounts` say why.
- A resumed session stays on its account. Its connector check asks that account, and a failure
  there blocks the task, as on `main`.

## Several runners

With two or more runner files, each task is owned by one runner at a time. The daemon is the
runner named by its machine's hostname, and refuses to start on a machine with no runner file:

```text
this machine, `<hostname>`, has no runner file in runners/, and the factory has several runners
```

A task that never started moves to another runner 30 minutes after its runner's last alive
message. `priory give [DIR] KEY RUNNER` moves any other once its runner's lease ends, or at once
with `--force`. See [runners.md](../daemon/runners.md).

A machine with no runner file serves every runner's asks and tasks with
`priory daemon --view-only [DIR]`, which claims and runs nothing. See
[A machine that only views](../daemon/runners.md#a-machine-that-only-views).

## Errors from `priory check`

| Message | Cause |
| ------- | ----- |
| `` missing field `platform` `` | No `platform` table |
| `` missing field `os` `` | `platform` without `os` |
| `` unknown variant `<os>`, expected one of `linux`, `macos`, `windows` `` | An operating system not listed above |
| `` unknown field `<key>`, expected one of ... `` | A key the table above does not list |
| `"<text>" is not a duration such as 90s, 15m or 2h` | A bad `memory.give_up_after` |
| `` `[memory] give_up_after` is below 1h, the default timeout of a gated command `` | A limit of 1h or more |
| `"<text>" is not a share such as 60% or 90%` | A share without `%`, or outside 0 to 100 |
| `"<text>" is not a match such as "project=oss" or "!project=oss"` | A `match` that is not a label, with or without `!` |
| `"<text>" is not hours such as "08:00-18:00"` | `hours` that are not two `HH:MM` times joined by `-` |
| `"<text>" starts and ends at once: leave hours out for the whole day` | `hours` such as `"08:00-08:00"` |
| `"<day>" is not a day: use mon, tue, wed, thu, fri, sat or sun` | An unknown entry of `days` |
| `` `days` is empty, so it never fires `` | `days = []` |
| `"<zone>" is not a time zone such as "Europe/Paris"` | An unknown `timezone` |
| `` filter `<match>` has a window with no `timezone`, which a factory of <n> runners needs `` | A `when` without `timezone`, with two or more runner files |
| `` `<hostname>` is also defined in runners/<hostname>.toml `` | `<hostname>.toml` and `<hostname>.yaml` both exist |
