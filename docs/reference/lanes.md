# Lanes

A lane is a `<team>/<theme>` label, such as `core/intake`, that groups tasks in the listings, the
reports, the spend caps and the queue's turns. The file `lanes.toml`, `.yaml` or `.yml`, beside
`factory.toml`, gives a lane to each task whose trigger or request names none. Without the file,
every such task gets `<team>/misc`.

Schema: [`config/lanes.json`](../schemas/config/lanes.json). The three key tables on this page are
built from it: run `python3 site/reference.py` after you change a doc comment in
`crates/priory-factory/src/lanes.rs` and regenerate the schema.

## Top-level keys

<!-- keys: top -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `fallback` | string | no | A lane, in which `{team}` stands for the task's team, or `none` without one. Default `"{team}/misc"`. |
| `lane` | table of tables | no | Each lane's settings, by its `<team>/<theme>` name. |
| `rules` | array of tables | no | The rules, tried in order: the first that matches gives the lane. |
<!-- /keys -->

[Lane keys](#lane-keys) gives the keys of each `lane` table.

## Rule keys

A `[[rules]]` entry names at least one of `key`, `team`, `project` and `branch`. A rule that names several
matches only a task that fits all of them.

<!-- keys: Rule -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `branch` | string | no | A pattern for the task's branch, in which `*` matches any run of characters. |
| `key` | string | no | The task's key, exactly. |
| `lane` | string | yes | The lane the rule gives, `<team>/<theme>`. |
| `project` | string | no | The project of the task's source event, exactly. |
| `team` | string | no | The team of the task's source event, exactly. Linear events carry one. |
<!-- /keys -->

## Lane keys

A `[lane."<team>/<theme>"]` table sets how the queue treats one lane.

<!-- keys: Lane -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `max_running` | integer, at least 1 | no | The most of the lane's tasks that may have a live run at once; new starts past it wait. With `when`, only inside that window. In every band: the cap is hard. |
| `max_running_outside` | integer, at least 1 | no | The most that may run at once outside `when`; no cap when unset. |
| `review_limit` | integer, at least 1 | no | How many of the lane's pull requests may wait for a person before its new tasks wait to start; `[queue] review_limit` when unset. It replaces the factory's `[queue] review_limit` for this lane. |
| `weight` | integer, 1 to 10 | no | How many turns the lane takes under `[queue] fair = "lane"` for each turn of a lane of weight 1: from 1 to 10. Default 1. |
| `when` | table | no | When `max_running` holds; always when unset. It takes the `days`, `hours` and `timezone` of a runner filter's `when`, in the runner's own time zone without `timezone`. |
<!-- /keys -->

How the queue applies them: [at most so many running](../daemon/runs.md#at-most-so-many-running),
[review limit](../daemon/runs.md#review-limit) and [weights](../daemon/runs.md#weights). `when`
takes the window of a [runner filter](runners.md). `review_limit` and `weight` work with the
factory's [`[queue]`](factory.md#queue) table.

## When a lane is set

```mermaid
flowchart TD
    accTitle: When a lane is set
    new["The daemon creates a task"] --> named{"Does the trigger's lane<br>or the request's --lane<br>name a lane?"}
    named -- yes --> kept["That lane is kept.<br>No rule changes it."]
    named -- no --> first["Derive the lane from the rules.<br>The task has no branch yet,<br>so a rule with branch cannot match."]
    first --> run["The task's first run starts"]
    run --> second["Derive the lane once more,<br>with the run's branch if it has one"]
    second --> fixed["The lane does not change after that"]
```

In words:

1. A lane that the trigger's [`lane`](triggers.md#keys-every-trigger-takes) or the request's
   `--lane` names is kept, and no rule changes it.
2. Otherwise the daemon derives the lane when it creates the task. The task has no branch yet, so
   a rule with `branch` cannot match.
3. When the task's first run starts, the daemon derives the lane once more, with the run's branch
   if it has one. The lane does not change after that: a later edit of the file moves no task that
   has run.

## Example

<!-- example: factory/lanes.toml -->
```toml
#:schema https://raw.githubusercontent.com/maxence-lefebvre/priory/main/docs/schemas/config/lanes.json
fallback = "{team}/misc"       # {team} is the task's team, or `none` without one; this is the default

[[rules]]
key = "linear:ENG-7"           # the task's key, exactly
lane = "core/intake"

[[rules]]
team = "ENG"                   # a rule that names several fields needs all of them
project = "Desktop"
lane = "core/desktop"

[[rules]]
branch = "*desktop*"           # a glob on the task's branch; `*` matches any run of characters
lane = "core/desktop"

[lane."core/intake"]
max_running = 2                # at most two of the lane's tasks run at once; the others wait
when = { days = ["mon", "tue", "wed", "thu", "fri"], hours = "08:00-18:00" }   # only then
max_running_outside = 6        # six at other times; no cap when unset
review_limit = 3               # new tasks wait while three of its pull requests wait for a person
weight = 2                     # under fair = "lane", two turns for each turn of another lane
```

## Errors from `priory check`

| Message | Cause |
| ------- | ----- |
| `` lane `<lane>` is not `<team>/<theme>` `` | `fallback` or a rule's `lane` is not two parts around one `/`, or a part is empty or holds a space |
| `` a rule needs `key`, `team`, `project` or `branch` `` | A rule that names only a `lane` |
| `` `[lane]` `<name>` is not a lane such as `team/theme` `` | A `[lane]` table whose name is not `<team>/<theme>` |
| `` `max_running` is 0: give at least 1, or hold the tasks instead `` | `max_running = 0` or `max_running_outside = 0` |
| `` `weight` is 0: give at least 1, or hold the lane's tasks instead `` | `weight = 0` |
| `` `weight` is <n>: give at most 10, or move the other lanes' tasks to a lower band `` | `weight` above 10 |
| `` `[lane]` `<lane>` needs `max_running` beside `when`, and `when` beside `max_running_outside` `` | A window with no cap to hold, or an outside cap with no window |
| `` unknown field `<key>`, expected one of ... `` | A key the tables above do not list |
| `` `lanes` is also defined in lanes.toml `` | Two of `lanes.toml`, `lanes.yaml` and `lanes.yml` exist |

A bad `days`, `hours` or `timezone` gives the [runner filter's message](runners.md).
