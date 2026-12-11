# Keep busy

The file `keep-busy.toml`, `.yaml` or `.yml`, beside `factory.toml`, lists the pools that keep the
factory working while its person is away. A trigger with [`pool`](triggers.md#keys-every-trigger-takes)
puts each matching item in a pool instead of requesting a task at once. While the queue is idle and
the factory has headroom, the picker requests a task for the next item.
[runs.md](../daemon/runs.md#keep-busy) explains how the picker chooses.

Without the file, every trigger requests its tasks at once, and `priory check` refuses a trigger with
`pool`.

Schema: [`config/keep-busy.json`](../schemas/config/keep-busy.json).

## Top-level keys

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `depth` | integer | no | `1` | The most picked tasks that have not started, 1 or more. A held picked task counts until its first run | `2` |
| `pools` | array of tables | no | `[]` | The pools, in the order the picker walks them. See [Pool keys](#pool-keys) | see below |
| `zones` | table | no | the `zone:` labels; yellow picked with `plan`, green never | Where an item's zone comes from, and how each zone's task runs. See [Zones](#zones) | see below |

## Pool keys

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `name` | string | yes | | The name a trigger's `pool` gives | `"backlog"` |
| `band` | string | no | `"later"` | The band of the tasks the picker requests from the pool | `"today"` |
| `cooldown` | duration | no | `"7d"` | How long an item waits after a task with its key failed, `1h` or more. A duration is a whole number with `s`, `m`, `h` or `d` | `"2d"` |
| `settle` | duration | no | `"30m"` | How long an item waits after its issue was created or last changed, so that a person who just filed or started it can finish. It counts from the later of the source event's `created` and `updated`, which Linear events carry; an item from a source that sends neither does not settle. A later Linear event of the issue moves it on. `1s` or more | `"2h"` |
| `runner` | string | no | every runner | The one runner that fills and picks the pool. On every other runner, the pool trigger's requests are recorded as `pooled elsewhere` and make no task. Without it, in a factory of several runners, every runner fills the pool and picks from it, and the first pick of an item in the log wins ([runs.md](../daemon/runs.md#several-runners-and-one-pool)) | `"server"` |
| `weight` | integer | no | none: the pool waits for the pools above it | The pool's part of the picks, relative to the other weighted pools, from 1 to 10. The weighted pools split the last 20 picks of the weighted pools the runner picks, and take the place of the first one. A pool without weight cannot sit between two weighted pools ([Order and starvation](../design/keep-busy.md#order-and-starvation)) | `3` |

## Zones

The picker reads an item's zone when the item enters its pool, from a label or from a field of
the event that filled it. With zones from labels, a Linear label edit of an item in its pool sets
its zone again, from the labels the issue has now. A zone from a field keeps the value it entered
with:

| Labels, with the default prefix | Zone |
| ------------------------------- | ---- |
| `zone:green` | green |
| `zone:yellow` | yellow |
| `zone:red` | red |
| none, two zones, or another `zone:` label | red |

A red item is never picked. A yellow item is picked with `[zones.yellow]`, or with
`intervention = "plan"` without it. A green item is picked only when `[zones.green]` exists.

By default, only a person makes an item green. Before the picker takes a green item, it asks Linear
who added the green label last: the actor of the newest history entry that added it, or the issue's
creator when no entry of its last 50 did. The item is picked as yellow, with yellow's intervention,
workflow and `zone=yellow` label, when:

- that setter is the user of `LINEAR_API_KEY`, the factory's own login;
- the setter is unknown, such as an integration, or the label was added before the last 50 entries;
- the item is not a Linear issue, or the daemon has no `LINEAR_API_KEY`;
- the zone came from a field, whose setter the picker cannot read.

A failed read keeps the item out for an hour. The picker reads each green item once while it is in
its pool, and again after each label edit that changes its zone. A zone change after the pick
changes no task: the task keeps the zone it was picked in.

With `trust = "any"` in `[zones.green]`, the picker reads no setter and picks every green item as
green, from a label or a field, whoever set it. Whoever can add the green label can then start a
hands-off task.

### `[zones]` keys

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `from` | `label` or `field` | no | `label` | Whether the zone is a label or the value of an event field | `"field"` |
| `prefix` | string | no | `"zone:"` | The prefix of a zone label. With `from = "label"` only | `"agent:"` |
| `field` | string | with `from = "field"` | | The event field whose value, `green`, `yellow` or `red`, names the zone | `"zone"` |
| `green` | table | no | green is never picked | How a green item's task runs. See [Zone keys](#zone-keys) | |
| `yellow` | table | no | `intervention = "plan"` | How a yellow item's task runs. See [Zone keys](#zone-keys) | |

### Zone keys

`[zones.green]` and `[zones.yellow]` take these keys, and `[zones.green]` also takes `trust` and
`acknowledge`:

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `intervention` | `plan` or `hands-off` | no | `hands-off` for green, `plan` for yellow | Who answers the picked task's asks. A `hands-off` task's lead is its pool trigger's [`lead`](triggers.md#intervention-and-lead) | `"plan"` |
| `workflow` | string | no | the pool trigger's `workflow` | The workflow of the picked task | `"implement-green"` |
| `trust` | `person` or `any` | no | `person` | Whose green label makes an item green: a person other than the factory's own login, or any setter, with no read. `[zones.green]` only | `"any"` |
| `acknowledge` | table of warning code to string | no | none | The warnings of `priory check` about `[zones.green]` the factory keeps on purpose, each with its reason. A plain check prints none of them. The only code is `green-trusts-any`. `[zones.green]` only | `{ green-trusts-any = "a person reviews every pull request" }` |

A zone changes no approval. An irreversible step still waits for a person unless its workflow
marks it `autonomous`.

## Example

<!-- example: factory/keep-busy.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/keep-busy.json
depth = 1                      # picked tasks that have not started, at most

[[pools]]                      # walked top to bottom
name = "backlog"               # the name a trigger's `pool` gives
band = "later"                 # the band of its picked tasks; the default
cooldown = "7d"                # a failed item waits this long; the default
settle = "30m"                 # an issue changed this recently waits; the default
runner = "laptop"              # the one runner that fills and picks it; every runner when unset

[zones]
prefix = "zone:"               # zone labels are zone:green, zone:yellow and zone:red; the default

[zones.yellow]
intervention = "plan"          # a person approves the graded plan; the default
workflow = "implement"         # the pool trigger's workflow when unset
```

To split the picks between pools while each still has items, give each one a `weight`:

```toml
[[pools]]
name = "errors"
band = "today"
weight = 3                     # three picks in four

[[pools]]
name = "backlog"
weight = 1                     # one pick in four
```

To pick green items, add `[zones.green]`. Its default `hands-off` needs a `lead` on each pool
trigger:

```toml
[zones.green]
workflow = "implement-green"   # a workflow whose `open-pr` step a person marked `autonomous`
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
- a pool `band` the factory lacks, or a `cooldown` below `1h`;
- a `depth` below 1;
- a `runner` with no file in `runners/`;
- a `weight` outside 1 to 10, or a pool without `weight` between two weighted pools;
- a `share`, which `weight` replaced;
- a `[zones.red]` table, or a zone other than `green` and `yellow`;
- a zone `intervention` other than `plan` or `hands-off`, or a zone `workflow` the factory lacks;
- a `trust` other than `person` or `any`, or a `trust` in `[zones.yellow]`;
- `from = "field"` without `field`, or with `prefix`, and `field` without `from = "field"`;
- a `hands-off` zone while a pool trigger has no `lead`;
- an `acknowledge` code other than `green-trusts-any`, or an empty reason;
- a key this page does not list.

It warns of a pool that no trigger fills, and of a pool trigger with `staged = true`, whose picked
tasks stop before writing. With `trust = "any"` and a `hands-off` green, it warns of each
irreversible step marked `autonomous` in a workflow a green task runs: an item whose green label no
person set can reach it with no person. That warning has the code `green-trusts-any`. With
`acknowledge = { green-trusts-any = "..." }` in `[zones.green]`, a plain check prints it no more, and
`priory check --verbose` prints it with its reason. When the warning no longer fires, for example
after `trust` went back to `person`, `--verbose` prints the acknowledgement as stale so you can
remove the key, and a plain check prints nothing.
