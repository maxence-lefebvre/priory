# Abbots

An abbot is a named agent with a face that works one lane and owns the triggers that start its
work. Each file `abbots/<name>.toml`, `.yaml` or `.yml` holds one, and the file name is its id.
Each task one of its triggers starts is a wake: a fresh session that reads the abbot's journal,
then the event. [abbots.md](../design/abbots.md) explains the design.

Schema: [`config/abbot.json`](../schemas/config/abbot.json).

## Keys

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `name` | string | yes | | The name views show | `"Lookout"` |
| `avatar` | path | no | the name's first letter | A square PNG or SVG in the factory folder, at most 64 KB, relative to the factory folder | `"abbots/bonjour.svg"` |
| `description` | string | no | | What the abbot does, in one line | `"Runs the morning standup."` |
| `agent` | string | yes | | A `claude-code` agent with `session = "per-task"`, the default ([agents.md](agents.md)) | `"lookout"` |
| `lane` | string | yes | | The lane of every task its triggers start, `<team>/<theme>` | `"me/lookout"` |
| `triggers` | list of strings | no | `[]` | The triggers it owns, by file name. A trigger belongs to one abbot at most. Each starts a workflow whose first step is a triage step (see [Wakes](#wakes)) | `["alerts-slack", "sweep"]` |
| `workflows` | list of strings | no | `[]` | The workflows its wakes may start workers with, by file name | `["investigate"]` |
| `compact_at` | string | no | `"05:00"` | The local time, `HH:MM` in the runner's time zone, of its daily compaction | `"05:00"` |
| `dedupe_for` | string | no | `"6h"` | How long a repeated alert whose worker is still on it ends a wake with no triage, such as `90s`, `30m` or `6h` (see [Wakes](#wakes)) | `"2h"` |

## Wakes

- **Its journal.** Every wake writes one journal, `abbot-<id>`, whichever of its triggers started
  it. The `journal_*` tools reach it without a name, and a person reads it with
  `priory journal read --trigger abbot-<id>` ([tools.md](tools.md#journal_appendkind-body-journal_readlast-since-kind-trigger-journal_putname-body-and-journal_getname-trigger)).
  Entries keep the `keep` of the trigger that wrote them.
- **What a wake reads.** The first prompt of each of its steps holds the step's prompt, then the
  journal's document `digest` and every entry after it, oldest first, then the event. The agent's
  `agent.md` comes before all of them. The journal part holds at most 10,000 tokens, counted as 4
  bytes each. The digest takes at most 5,000 of them: past it, a line points to `journal_get`.
  Past the cap, the oldest entries are left out, and a line says how many.
- **What a digest covers.** A `digest` that a wake writes covers the entries its run had read
  when its prompt was built. An entry written after that, even while the compaction ran, stays in
  the next wake's tail.
- **Triage.** The first step of each wake's workflow is a triage step: a model step with exactly
  the outcomes `ignore`, `note`, `act` and `ask`, run by an agent that sets its own `model` and is
  not the abbot's. `ignore` and `note` lead to `done`. Priory appends one entry of kind `triage`
  for the result, with the `outcome`, the `summary`, the `alert` (the task's key), the `trigger`
  and the `wake` (the task's id on the runner that wrote it).
- **A repeated alert.** Before a wake of a trigger other than a schedule starts its triage, Priory
  looks for a `triage` entry since the digest and within `dedupe_for` whose `alert` is the wake's
  key and whose outcome is `act` or `ask`. The alert counts as open while a worker of the entry's
  `wake` is still active, and that wake did not fail or stop. A wake that ended this way writes no
  entry, so every later repeat finds the same one. Then the wake ends `done` with no run,
  and that entry's `count` goes up by one. Any other repeat runs its triage, which reads the
  closed alert in the journal.
- **Daily compaction.** Priory adds a schedule trigger `abbot-<id>-compact` at `compact_at`, every
  day, and its workflow of the same name. Its one step has the abbot's agent write a new `digest`
  with `journal_put`: the open items, the decisions taken, what it has seen and the person's
  standing preferences. It runs in the repository of the abbot's first trigger that names one,
  and has no triage.
- **`note`.** A wake replies with the `note` tool, which appends one entry of kind `said`
  ([tools.md](tools.md#notetext)).
- **Workers.** `priory add` run inside a wake's pane starts a worker: its task carries
  `abbot=<id>` and relates to the wake. It takes only a workflow of `workflows`, and refuses
  `--intervention` and `--auto-answer`. Inside any run, `priory add` goes through the daemon,
  which reads the run from the process tree, so unsetting `PRIORY_SESSION` changes nothing. The
  daemon refuses an add from a run's process whose run it cannot find. Off Linux, where the daemon
  cannot read the process, it refuses every add from inside a run.
- **Reserved names.** `priory check` refuses a trigger or workflow file named `abbot-...`, and the
  factory loads without it: the prefix names abbots' journals and compactions.

## What an abbot changes

- Each trigger in `triggers` gives its tasks the abbot's `lane` when the trigger names none.
- Each such trigger gives its tasks the label `abbot=<id>`, beside its own `labels`. The label is
  how `priory abbots` and the web view's abbot panel find the abbot's items.
- A task with no `abbot` label shows in no abbot's lists.
- Only an abbot's own triggers, and its workers, set the `abbot` label. `priory check` refuses it on any other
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
name = "Lookout"
avatar = "abbots/lookout.svg"
description = "Watches the alerts channel and sweeps for what needs you each morning."
agent = "lookout"                     # agents/lookout/agent.md, with session = "per-task"
lane = "me/lookout"
triggers = ["alerts-slack", "sweep"]  # each gets the label abbot=lookout
workflows = ["investigate"]           # what its wakes may start as workers
compact_at = "05:00"                  # when it writes a new digest of its journal
```

[`examples/abbot/`](../../examples/abbot/README.md) is a whole factory with this abbot.

## Errors from `priory check`

| Message | Cause |
| ------- | ----- |
| `` `agent` names `<name>`, which does not exist `` | `agent` names no agent |
| `` `agent` names `<name>`, a <harness> agent: an abbot's agent runs Claude Code `` | The agent's `harness` is `codex` or `claude-cloud` |
| `` `agent` names `<name>`, whose session is shared: an abbot's agent needs `session = "per-task"`, since each wake starts fresh `` | The agent's `session` is `shared` |
| `` `workflows` names `<name>`, which does not exist `` | An entry of `workflows` names no workflow |
| `` the trigger `<name>` starts workflow `<workflow>`, whose first step is no triage: a model step with exactly the outcomes ignore, note, act, ask `` | The first step is not a model step with those four outcomes |
| `` the trigger `<name>` starts workflow `<workflow>`, whose triage step runs the abbot's own agent `<agent>`: triage runs on a small model's agent `` | The triage step's agent is the abbot's `agent` |
| `` the trigger `<name>` starts workflow `<workflow>`, whose triage agent `<agent>` sets no `model`: name the small model triage runs on `` | The triage agent has no `model` |
| `` the trigger `<name>` starts workflow `<workflow>`, whose triage outcome `<outcome>` leads to `<step>`: it must end the wake with `done` `` | `ignore` or `note` leads elsewhere than `done` |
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
