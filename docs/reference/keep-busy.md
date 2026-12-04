# Keep busy

The file `keep-busy.toml`, `.yaml` or `.yml`, beside `factory.toml`, lists the pools that keep the
factory working while its person is away. A trigger with [`pool`](triggers.md#keys-every-trigger-takes)
puts each matching item in a pool instead of requesting a task at once. While the queue is idle and
the factory has headroom, the picker requests a task for the next item.
[runs.md](../daemon/runs.md#keep-busy) explains how the picker chooses.

Without the file, every trigger requests its tasks at once, `pool` or not.

Schema: [`config/keep-busy.json`](../schemas/config/keep-busy.json).

## Top-level keys

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `depth` | integer | no | `1` | The most picked tasks that have not started, 1 or more. A held picked task counts until its first run | `2` |
| `pools` | array of tables | no | `[]` | The pools, in the order the picker walks them. See [Pool keys](#pool-keys) | see below |

## Pool keys

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `name` | string | yes | | The name a trigger's `pool` gives | `"backlog"` |
| `band` | string | no | `"later"` | The band of the tasks the picker requests from the pool | `"today"` |
| `runner` | string | with several runners | the one runner | The runner that fills and picks the pool. On every other runner, the pool trigger's requests are recorded as `pooled elsewhere` and make no task. A factory of several runners needs it until runners claim pool items on the log | `"server"` |

## Zones

The picker reads an item's zone from its issue's labels when the item enters its pool:

| Labels | Zone | Picked |
| ------ | ---- | ------ |
| `zone:yellow` | yellow | yes, with `intervention = "plan"` |
| `zone:green` | green | no |
| `zone:red` | red | no |
| none, two zones, or another `zone:` label | red | no |

## Example

<!-- example: factory/keep-busy.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/keep-busy.json
depth = 1                      # picked tasks that have not started, at most

[[pools]]                      # walked top to bottom
name = "backlog"               # the name a trigger's `pool` gives
band = "later"                 # the band of its picked tasks; the default
runner = "laptop"              # the runner that fills and picks it; needed with several runners
```

A `linear.view` trigger that fills the pool:

<!-- example: factory/triggers/backlog.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/trigger.json
source = "linear.view"
view = "6b3c2f9a1d4e"          # a saved view sorted in the order to pick
on = "issue.entered"
repo = "owner/name"
workflow = "implement"
key = "issue.identifier"       # a pool trigger needs a key
pool = "backlog"               # fill the pool instead of requesting a task at once
```

## Errors from `priory check`

`priory check` refuses:

- a trigger `pool` that names no pool of `keep-busy.toml`;
- a trigger with `pool` and no `key`;
- two pools with one name;
- a pool `band` the factory lacks;
- a `depth` below 1;
- a pool without `runner` in a factory of several runners, or a `runner` with no file in `runners/`;
- a key this page does not list, such as `cooldown` or `[zones]`, which later slices of
  [the design](../design/keep-busy.md#slices) add.

It warns of a pool that no trigger fills, and of a pool trigger with `staged = true`, whose picked
tasks stop before writing.
