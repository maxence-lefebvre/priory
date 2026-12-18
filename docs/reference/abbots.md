# Abbots

An abbot is a named agent with a face that works one lane and owns the triggers that start its
work. Each file `abbots/<name>.toml`, `.yaml` or `.yml` holds one, and the file name is its id.
An abbot adds no new runtime: it names an agent, a lane and triggers the factory already has, and
tags the tasks they start. [abbots.md](../design/abbots.md) explains the design.

Schema: [`config/abbot.json`](../schemas/config/abbot.json).

## Keys

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `name` | string | yes | | The name views show | `"Bonjour"` |
| `avatar` | path | no | the name's first letter | A square PNG or SVG in the factory folder, at most 64 KB, relative to the factory folder | `"abbots/bonjour.svg"` |
| `description` | string | no | | What the abbot does, in one line | `"Runs the morning standup."` |
| `agent` | string | yes | | A `claude-code` agent with `session = "shared"` ([agents.md](agents.md)) | `"bonjour"` |
| `lane` | string | yes | | The lane of every task its triggers start, `<team>/<theme>` | `"me/standup"` |
| `triggers` | list of strings | no | `[]` | The triggers it owns, by file name. A trigger belongs to one abbot at most | `["standup", "wrap-up"]` |

## What an abbot changes

- Each trigger in `triggers` gives its tasks the abbot's `lane` when the trigger names none.
- Each such trigger gives its tasks the label `abbot=<id>`, beside its own `labels`. The label is
  how `priory abbots` and the web view's abbot panel find the abbot's items.
- A task with no `abbot` label shows in no abbot's lists.
- Only an abbot's own triggers set the `abbot` label. `priory check` refuses it on any other
  trigger, and `priory request`, `priory add` and the web view's add refuse `--label abbot=...`.
- A report's pick may request a task with `abbot=<id>` only when the report's own task carries
  `abbot=<id>`. `priory report pick` refuses any other value, and requests nothing.
- `GET /api/abbots/{id}/avatar` checks the file again on every read, as `priory check` does. A
  file that turned into a link out of the factory, a FIFO, or grew past 64 KB gets a 404.
- The avatar check reads where the opened file is from the open handle, so a folder on the path
  swapped for a link after the check is caught. Only Linux and macOS can read that, so on other
  systems every avatar is refused.

`priory abbots` prints each abbot ([cli.md](cli.md)), and `GET /api/abbots/{id}` serves its panel
([serve.md](serve.md#abbots)).

## Example

```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/abbot.json
name = "Bonjour"
avatar = "abbots/bonjour.svg"
description = "Runs the morning standup, the dev-break check and the evening wrap-up."
agent = "bonjour"                               # agents/bonjour/agent.md, with session = "shared"
lane = "me/standup"
triggers = ["standup", "dev-break", "wrap-up"]  # each gets the label abbot=bonjour
```

[`examples/abbot/`](../../examples/abbot/README.md) is a whole factory with this abbot.

## Errors from `priory check`

| Message | Cause |
| ------- | ----- |
| `` `agent` names `<name>`, which does not exist `` | `agent` names no agent |
| `` `agent` names `<name>`, a <harness> agent: an abbot's agent runs Claude Code `` | The agent's `harness` is `codex` or `claude-cloud` |
| `` `agent` names `<name>`, whose session is per-task: an abbot's agent needs `session = "shared"` `` | The agent's `session` is unset or `per-task` |
| `` `lane` is `<lane>`, not `<team>/<theme>` `` | `lane` has no `/`, or an empty part |
| `` `triggers` names `<name>`, which does not exist `` | An entry of `triggers` names no trigger |
| `` `triggers` lists `<name>` twice `` | One abbot names a trigger twice |
| `` the trigger sets the label `abbot`, which only an abbot's own triggers carry: list it in the abbot's `triggers` instead `` | A trigger no abbot owns sets `abbot` in its `labels` (reported on the trigger's file) |
| `` the trigger `<name>` belongs to the abbot `<other>` too `` | Two abbots name one trigger |
| `` the trigger `<name>` names lane `<lane>`, but its abbot works `<lane>` `` | The trigger sets a `lane` other than the abbot's |
| `` the trigger `<name>` sets the label `abbot=<value>`, which is not this abbot `` | The trigger's own `labels` set `abbot` to another id |
| `` `avatar` is <path>, which does not exist `` | No file at `avatar` |
| `` `avatar` is <path>, which is outside the factory folder `` | `avatar` is absolute, or climbs out of the factory with `..` or a link |
| `` `avatar` is <path>, <n> KB, over the 64 KB limit `` | The file is over 64 KB |
| `` `avatar` is <path>, which is not a regular file `` | The file is a FIFO, a device or a folder |
| `` `avatar` is <path>, which is neither a PNG nor an SVG `` | The file starts with neither the PNG signature nor an `<svg` element |
| `` the abbot's id `<id>` is not lowercase letters, digits and hyphens `` | The file's name has another character |
| `` unknown field `<key>`, expected one of ... `` | A key the table above does not list |
