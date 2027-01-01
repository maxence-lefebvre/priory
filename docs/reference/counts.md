# Counts

A count file names the script that counts a migration for a standalone runbook. Each file
`counts/<slug>.toml`, `.yaml` or `.yml` holds one, and the file name is the runbook's slug: the
count of `runbook:framework-move` is `counts/framework-move.toml`. Only this file names a script.
[counts.md](../daemon/counts.md) explains how a count runs, and
[migration-progress.md](../design/migration-progress.md) explains the design.

Schema: [`config/count.json`](../schemas/config/count.json).

## Keys

| Key | Type | Required | Default | Meaning | Example |
| --- | ---- | -------- | ------- | ------- | ------- |
| `repo` | string | yes | | The repository the script reads, as `owner/name` | `"acme/api"` |
| `argv` | list of strings | yes | | The script and its arguments. `argv[0]` is an executable file inside the factory folder, which Priory execs with no shell | `["scripts/count-framework-move"]` |
| `unit` | string | yes | | The unit's singular, at most 32 bytes | `"operation"` |
| `units` | string | yes | | The unit's plural, at most 32 bytes | `"operations"` |
| `every` | string | no | `"15m"` | The longest time between two counts, from `5m` to `24h`. No timer reads it yet | `"15m"` |
| `timeout` | string | no | `"120s"` | How long the script may run, at most `10m` | `"120s"` |
| `env` | list of strings | no | `[]` | The variables the script gets beside `PATH`, `LANG`, `HOME`, `PRIORY_FACTORY` and `PRIORY_RUNBOOK`, copied from the process that runs it | `["GH_TOKEN"]` |

## The script's output

The script prints one JSON object on stdout, at most 64 KiB, and exits 0.

| Field | Type | Meaning |
| ----- | ---- | ------- |
| `version` | integer | 1 |
| `total` | integer | Every unit the migration moves |
| `groups` | list | One object per group, with the fields below |

Each group:

| Field | Type | Required | Meaning |
| ----- | ---- | -------- | ------- |
| `key` | string | yes | The group's key, at most 64 bytes. `unknown` holds the units no group claims |
| `title` | string | yes | Its title, at most 100 bytes, such as `Billing` |
| `issue` | string | yes, but for `unknown` | Its issue: a GitHub one, `github:acme/api#401`, or a Linear one, `linear:ENG-412` |
| `total` | integer | yes | Its units |
| `merged` | integer | yes | Units whose port is merged into the default branch |
| `in_pull_request` | integer | yes | Units that an open pull request removes, each counted once, for the lowest pull request of a stack |
| `left` | integer | yes | Units still to port with no open pull request |
| `set_aside` | list | no | Units left on purpose, each with `name`, `reason`, and optional `until`, a date such as `2027-02-01`, and `pull_request` |
| `pull_requests` | list | no | Each open pull request the group counts, as `{ "pull_request": "acme/api#531", "count": 7 }` |
| `left_names` | list of strings | no | The names of the units left, at most 500 |

Priory refuses a count that does not add up, and names the first fault:

- every number is a whole number of at least 0;
- in each group, `merged`, `in_pull_request`, `left` and the length of `set_aside` make its
  `total`;
- the groups' totals make `total`;
- each group has a `key` and a `title`, no two groups share a key, and each key but `unknown` has
  an `issue`;
- each pull request is in `repo`.

## Example

```toml
# counts/framework-move.toml
repo = "acme/api"
argv = ["scripts/count-framework-move"]
unit = "operation"
units = "operations"
timeout = "120s"
env = ["GH_TOKEN"]
```

```json
{
  "version": 1,
  "total": 40,
  "groups": [
    { "key": "billing", "title": "Billing", "issue": "github:acme/api#401", "total": 30,
      "merged": 22, "in_pull_request": 2, "left": 6, "set_aside": [],
      "pull_requests": [{ "pull_request": "acme/api#531", "count": 2 }] },
    { "key": "orders", "title": "Orders", "issue": "linear:ENG-412", "total": 10,
      "merged": 9, "in_pull_request": 0, "left": 1, "set_aside": [] },
    { "key": "unknown", "title": "No group", "total": 0, "merged": 0, "in_pull_request": 0,
      "left": 0, "set_aside": [] }
  ]
}
```

## Errors from `priory check`

| Message | Cause |
| ------- | ----- |
| `` `<slug>` is no runbook slug: name the file with lowercase letters, digits and hyphens, starting with a letter `` | The file's name is no runbook slug |
| `` `repo` needs `owner/name` `` | `repo` is not a GitHub `owner/name` |
| `` `argv` needs a program `` | `argv` is empty |
| `` `argv`: <path> leaves the factory folder `` | `argv[0]` is absolute, climbs out with `..`, or is a link that leads out |
| `` `argv`: <path> is not a file in the factory folder `` | No file at `argv[0]` |
| `` `argv`: <path> is not executable: chmod +x it `` | The file has no execute bit |
| `` `unit` needs 1 to 32 bytes `` | `unit` or `units` is empty or longer |
| `` `every` runs from 5m to 24h `` | `every` is outside its bounds |
| `` `timeout` is <n>s: a count runs at most 10m `` | `timeout` is over 10 minutes |
| `` `env`: `<name>` is not a variable name `` | An entry of `env` is not a variable name |
