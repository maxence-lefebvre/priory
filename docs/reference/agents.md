# Agents

An agent is who runs a model step: a harness, a model and its permissions. Each agent is a folder
`agents/<name>/` holding `agent.md`. The folder name is the agent's name.

`agent.md` starts with frontmatter, fenced by `+++` for TOML or `---` for YAML. The Markdown after
the closing fence is the agent's instructions.

The agent runs in the task's worktree. Its environment holds `PRIORY_FACTORY`, the factory folder as
an absolute path, so its instructions and the step's `prompt` can call a factory script as
`"$PRIORY_FACTORY/bin/<name>"`. A sandboxed step sees the factory folder only when its sandbox's
[`read`](factory.md#sandboxesname) list names it. A Claude cloud session gets no environment
variable.

Schema: [`config/agent.json`](../schemas/config/agent.json). Editors do not validate frontmatter
against it, but `priory check` applies the same rules. The two key tables on this page are built
from it.

## Frontmatter keys

<!-- keys: top -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `accounts` | `any` or array of strings | no | The Claude accounts of its runner the run may use, when `[accounts] pick = "room"`: `"any"`, or a list of names such as `["main", "second"]`, tried in the runner file's order with `main` first. `"any"` when unset. Not on a Codex agent, whose runs stay on `main`. An agent with `connectors` takes only the accounts whose runner file entry lists each of them, and a `claude-cloud` agent only the accounts that name a `cloud_environment`. |
| `compactAt` | integer, at least 1 | no | The context size, in tokens, past which the daemon compacts the conversation between turns. |
| `connectorSignIn` | boolean | no | Lets the run call an MCP server's `authenticate` and `complete_authentication` tools. Off by default: an unattended run that signs in clears the stored token every later run needs. |
| `connectors` | array of strings | no | The claude.ai connectors the run gets, by the name claude.ai shows, such as `Linear`. A Claude Code run that names one loads no other connector's or server's tools. Claude Code only; none when unset. |
| `contextGauge` | integer, 0 to 100 | no | The share of the model's context window, in percent, from which a Claude Code run hears its context usage and the daemon compacts its conversation at the next boundary. 85 when unset; 0 turns both off. Claude Code only. |
| `contextWindow` | integer, at least 1 | no | The model's context window, in tokens, for `contextGauge`. Unset, a Claude model id of the opus, sonnet, haiku, fable or mythos family gets 1M from version 4.6 on and 200k before, and any other model no gauge. Claude Code only. |
| `description` | string | yes | One line on what the agent does. |
| `disk` | size | no | What a runner keeps free on disk for a run of this agent, past its floor, in bytes: the disk a run reserves above the runner's floor. |
| `effort` | string | no | The harness's reasoning effort, such as `high`; the harness default when unset. |
| `freshAfterIdle` | duration | no | How long a shared session sits idle, from the end of its last run, before the next task starts a new session instead of resuming it. Unset, a shared session is always resumed. `session = "shared"` only. Set it once every runner has a release that knows it. |
| `harness` | `claude-code`, `codex` or `claude-cloud` | yes | The coding agent CLI that runs it. `claude-cloud` runs each step in a Claude cloud session. |
| `idleCompactAt` | integer, at least 1 | no | The context size, in tokens, past which the daemon compacts a shared session left idle for 55 minutes, before its prompt cache expires. Unset, it never compacts an idle session. Claude Code and `session = "shared"` only. |
| `investigator` | boolean | no | Makes the agent an investigator: a read-only agent that only answers other agents' consults, one question each, in a fresh run. False when unset. |
| `mcpServers` | array of strings | no | The MCP servers the run gets beside `priory`, and no others, by their names in the person's own harness config; none when unset. |
| `memory` | size | no | What a runner must have free to admit a run of this agent, in bytes. |
| `model` | string | no | The harness's model name, such as `sonnet`; the harness default when unset. |
| `onChange` | `tell` or `fresh` | no | What a resumed shared session gets when the agent changed since it started; `tell` when unset. `tell`: a line naming what changed. `fresh`: a new session. `session = "shared"` only. |
| `permissions` | table | no | Claude Code's own `permissions` settings, so rules copy across. |
| `runner` | string | no | Reserved for pinning the agent's runs to one runner, by Tailscale hostname, or `any`. `priory check` accepts it and nothing reads it yet: a run starts on the runner whose daemon owns its task. |
| `secrets` | array of strings | no | The secrets of `factory.toml` the run gets, by name, each under its `as` variable. Set, even empty, the run also loses every other declared secret's `as` variable. Unset, it keeps the daemon's: the person's own credentials. Not on a cloud agent. |
| `session` | `per-task` or `shared` | no | `per-task`: one conversation per task, as when unset. `shared`: one conversation across tasks, such as a lead. |
| `skills` | array of strings | no | The skills the run gets, by name, from the factory's `skills/` or the kit's. Unset, it gets every skill; empty, none. |
<!-- /keys -->

More on each key:

- `harness`: [codex.md](../daemon/codex.md), [cloud.md](../daemon/cloud.md)
- `session`: [sessions.md](../daemon/sessions.md)
- `compactAt`: [sessions.md](../daemon/sessions.md#compacting-a-long-session)
- `contextGauge`: [sessions.md](../daemon/sessions.md#the-context-gauge)
- `idleCompactAt`: [sessions.md](../daemon/sessions.md#compacting-an-idle-session)
- `freshAfterIdle`: [sessions.md](../daemon/sessions.md#starting-fresh-after-idle-time)
- `onChange`: [sessions.md](../daemon/sessions.md#when-the-agent-changes)
- `memory`: [room.md](../daemon/room.md#memory-gate)
- `mcpServers`: [mcpServers](#mcpservers)
- `connectors`: [connectors](#connectors)
- `skills`: [skills.md](../daemon/skills.md#skills-per-agent)
- `connectorSignIn`: [guard.md](../daemon/guard.md#connector-sign-in)
- `secrets`: [`factory.toml`](factory.md#secretsname), [secrets.md](../daemon/secrets.md)
- `investigator`: [Investigators](#investigators)

A size is a number followed by `KB`, `MB`, `GB` or `TB`, such as `"512MB"` or `"1.5TB"`. Units are
binary, as in `/proc/meminfo`. A duration is a whole number followed by `s`, `m`, `h` or `d`, such
as `"10m"`.

### `permissions`

<!-- keys: Permissions -->
| Key | Type | Required | Meaning |
| --- | ---- | -------- | ------- |
| `allow` | array of strings | no | Claude Code permission rules the run allows, such as `Bash(cargo test:*)`; none when unset. |
| `defaultMode` | `acceptEdits`, `plan`, `auto`, `dontAsk` or `manual` | no | The run's `--permission-mode`, not a setting: Claude's flag outranks every settings file. `manual` when unset. `default` reads as `manual`. `bypassPermissions` is refused. |
| `deny` | array of strings | no | Claude Code permission rules the run denies, such as `Bash(git push:*)`; none when unset. |
<!-- /keys -->

A Codex agent takes `defaultMode` only, and not `plan`: Codex has no per-tool rules.

A `deny` rule matches the command's text, so it misses wrapped forms such as `gh -R owner/repo pr
merge` or `bash -c '...'`. Priory's tool guard denies irreversible calls whatever their wrapper,
in every mode (see [guard.md](../daemon/guard.md)).

### `mcpServers`

A run gets the `priory` server and the servers its agent names, and no server of the person's
config that its agent leaves out. The daemon finds each name in the person's own config when the
run starts, on the runner that starts it, so a definition and its tokens never enter the factory
or the trace.

| Harness | Where a name is defined | How the run is limited |
| ------- | ----------------------- | ---------------------- |
| Claude Code | `mcpServers` of `$CLAUDE_CONFIG_DIR/.claude.json`, else `~/.claude.json`: the user scope, as `claude mcp add --scope user` writes it | `--strict-mcp-config`, and the definitions in the `--mcp-config` file. See [runs.md](../daemon/runs.md) |
| Codex | `mcp_servers` of `$CODEX_HOME/config.toml`, else `~/.codex/config.toml`, or of the worktree's `.codex/config.toml` | `-c mcp_servers.<name>.enabled=false` for each other server of those files. See [codex.md](../daemon/codex.md) |

A name can also be a server Claude Code provides itself, which no config file defines. Priory
knows one: `claude-artifacts`, whose tools are `mcp__claude-artifacts__<tool>`. The daemon copies
no definition for it, since Claude Code defines it. Claude Code loads it only without
`--strict-mcp-config`, so a run that names it starts the way a run with a connector does: the
other servers of the person's config load too, and their tools are denied (see
[connectors](#connectors)). A Codex run cannot reach it.

```toml
mcpServers = ["sentry", "claude-artifacts"]
```

`priory check` does not read the config files, since each runner has its own. It refuses a name
it can tell is wrong:

| Message | Cause |
| ------- | ----- |
| `` `mcpServers` names `<name>`, which Claude Code does not provide: the servers it provides are claude-artifacts `` | A Claude Code agent names a near miss of a server Claude Code provides: ignoring case, `-` and `_`, the same name, a prefix of it, or it followed by more characters, such as `claude_artifacts` or `claude-artifact`. `claude-flow` passes |
| `` a codex agent cannot take `claude-artifacts` in `mcpServers`: Claude Code provides it `` | A Codex agent names a server Claude Code provides |

The daemon refuses a run whose other names the config does not define, and blocks its task with
one of the errors below.

| Message | Cause |
| ------- | ----- |
| `agent <agent> names MCP server <name>, which the mcpServers of <path> do not define; add it with claude mcp add --scope user` | A Claude Code agent names a server the person's user scope lacks. A server of the local or project scope does not count |
| `agent <agent> names MCP server <name>, which neither <user config> nor <worktree>/.codex/config.toml defines under mcp_servers` | A Codex agent names a server neither file defines |
| `agent <agent> names MCP server priory, which Priory serves to every run itself; remove it from mcpServers` | An agent names `priory` |
| `agent <agent> cannot read its MCP servers: <path> is not valid JSON at line <n> column <m>` | The Claude Code config does not parse. The message never quotes the file, which can hold tokens |
| `agent <agent> cannot read its MCP servers: <path> is not valid TOML at line <n>` | A Codex config does not parse. A file that cannot be read gives `<path>: <error>` after the colon |

### `connectors`

A claude.ai connector is an MCP server a person connects once in claude.ai, under Settings,
Connectors. It follows their Claude login to every machine, so no runner's config defines it.
Claude Code names its server `claude.ai <name>` and its tools `mcp__claude_ai_<name>__<tool>`, with
each run of characters other than letters, digits, `-` and `_` turned into one `_`. So `Google Drive`
gives `mcp__claude_ai_Google_Drive__<tool>`.

```toml
connectors = ["Linear", "Slack"]
```

A connector is its own key rather than a name in `mcpServers`, for three reasons. Its definition
lives in the person's claude.ai account, not in a config file Priory copies. Claude Code loads no
connector under `--strict-mcp-config`, so a run with one starts differently (see
[runs.md](../daemon/runs.md)). And a Codex run cannot reach one.

Without `--strict-mcp-config`, Claude Code loads every server of the person's config and every
connector of their account. So a run whose agent names a connector also gets:

| Limit | What it covers |
| ----- | -------------- |
| A deny rule `mcp__<server>` in its `--settings` for each server it does not name | The `mcpServers` and each project's `mcpServers` of the person's Claude Code config, the worktree's `.mcp.json`, the machine's `managed-mcp.json`, the connectors listed under `claudeAiMcpEverConnected` in the config (those that once connected on this machine), and the servers of each plugin the person's or the worktree's Claude Code settings enable |
| The tool guard's denial of any other MCP tool (see [guard.md](../daemon/guard.md#servers-a-connector-run-does-not-name)) | A connector Priory cannot list, and a server of a plugin whose files Priory cannot read |

A server it does not name still starts, since Claude Code has no flag that keeps one out once strict
mode is off. Its tools are denied.

Priory finds a plugin's servers in its files and never runs the plugin. A plugin is enabled when
`enabledPlugins` sets it to `true` in `settings.json` of the person's Claude Code folder
(`$CLAUDE_CONFIG_DIR`, else `~/.claude`), or in the worktree's `.claude/settings.json` or
`.claude/settings.local.json`; a later file's `false` turns it off. Its folder comes from
`plugins/installed_plugins.json`, and from the marketplace's folder for a local marketplace. Its
servers are those of its `.mcp.json` and of its manifest's `mcpServers`, and Claude Code names each
`plugin:<name>:<server>`, `<name>` being the manifest's `name`. So the rule is
`mcp__plugin_<name>_<server>`. Priory reads only regular files of at most 1 MiB, and only inside
the plugin's folder: it refuses a manifest path that is absolute, holds `..` or resolves through a
symlink to outside the folder. A file Priory cannot read or parse adds a line
`priory daemon: agent <agent>: skipped "<file>": ...` to `daemon.log`, with names and paths quoted
and escaped, and the run starts without its rules: the guard still denies those tools.

`priory check` refuses a name it can tell is wrong. Whether the person's account has the connector,
only the runner can tell: before the run starts, the daemon runs `claude mcp get "claude.ai <name>"`
for each connector, in the empty folder `connectors` of Priory's home, in the background. It asks
the account the run will use, with that account's `CLAUDE_CONFIG_DIR`, and a connector found on one
account counts for that account alone. The task waits with the reason
`checks its connectors with claude mcp get` meanwhile. A connector found counts as found for 10
minutes, so most runs start with no check. The daemon also asks for `claude.ai <name> (2)`, the name
Claude Code gives a second connector of the same name. It never keeps what `claude mcp get` prints.
When `claude mcp get` finds no such server, it lists the servers it has, sorted, and shows the
first 8. A lookup that fails quickly, or whose list names no `claude.ai ` server, is tried 3 times,
3 seconds apart, before the task is blocked. On the `claude.ai <name> (2)` lookup, a list cut
before any `claude.ai ` server means no second connector, since the first lookup found one.

The daemon looks up 2 of an agent's connectors at a time, since each lookup starts a `claude`. A
lookup that does not answer within 60 seconds is tried once more, so a hanging connector blocks the
task after about 123 seconds: 2 tries of 60 seconds with a 3 second pause between them. Once a connector is found
wrong, no other connector's lookup starts, so 3 hanging connectors also block it after about 123
seconds. The task is blocked with the reason of the first connector in `connectors` that was found
wrong.

| Message | Cause |
| ------- | ----- |
| `agent <agent> names connector <name>, which the claude.ai account that claude signs in with on this runner does not have: connect it in claude.ai under Settings, Connectors, then resume the task` | `claude mcp get` finds no such server, and lists other `claude.ai ` servers |
| `agent <agent> names connector <name>, which the claude.ai account holds twice, as claude.ai <name> and claude.ai <name> (2): rename one in claude.ai, then resume the task` | The account has two connectors of that name |
| `agent <agent> cannot check its connector <name>: claude mcp get "<server>" lists no claude.ai connector, so claude on this runner could not load the account's connector list or the account has none: check claude's sign-in and network, then resume the task` | `claude mcp get` finds no such server, and its full list names no `claude.ai ` server. `<server>` is `claude.ai <name>` or `claude.ai <name> (2)` |
| `agent <agent> cannot check its connector <name>: claude mcp get "claude.ai <name>" did not find it, and its list of servers is cut before any claude.ai connector: run claude mcp list on this runner to see whether the account has it, then resume the task` | `claude mcp get` finds no such server, and its list shows 8 servers that sort before `claude.ai ` and cuts the rest |
| `agent <agent> cannot check its connector <name>: claude mcp get "<server>" <error>` | `claude mcp get` ended with another status, did not answer within 60 seconds, or could not start |

On `main`, and for a resumed session on any account, each of them blocks the task, and
`priory resume` checks again. For a new session on another account, the message starts with
`account <account> for agent <agent>:`, ends with `then wait: Priory asks account <account> again
after 10 minutes`, and the task waits instead: the next pass tries the next account or waits for
`main`. A missing connector and a lookup that failed or timed out both skip the account, and the
message says which one happened. See
[runners.md](runners.md#connectors-on-another-account). A connector that needs a sign-in
offers an `authenticate` tool, which the guard denies unless the agent sets `connectorSignIn` (see
[guard.md](../daemon/guard.md#connector-sign-in)).

### `accounts`

With [`[accounts] pick = "room"`](factory.md#accounts), `accounts` names the Claude accounts of its
runner that the agent's runs may use: `"any"`, the default, or a list such as `["main", "second"]`.
They are tried in the runner file's order, with `main` first. See
[spend.md](../daemon/spend.md#picking-an-account-with-room).

```toml
accounts = ["main", "second"]
```

`priory check` refuses:

- a name in `accounts` on an agent with `connectors`, when that account's runner file entry does not
  list each of them under [`connectors`](runners.md#connectors-on-another-account);
- a name in `accounts` on a `claude-cloud` agent, when that account has no `cloud_environment`;
- `accounts` on a Codex agent;
- an empty list, and a name no runner file's `accounts` names.

### Investigators

An investigator answers a `consult` from a run of another agent (see
[tools.md](../daemon/tools.md#consulting-an-investigator)). It only reads, so `priory check`
refuses one that could write:

| Rule | Why |
| ---- | --- |
| `harness = "claude-code"` | Only Claude Code takes per-tool rules |
| `permissions.defaultMode = "dontAsk"` | Claude Code denies every call that would prompt, so the run can call only what `allow` names, and reads in its worktree |
| No `allow` rule names `Edit`, `MultiEdit`, `Write`, `NotebookEdit` or `Bash` | Each of them writes |
| No `allow` rule names `Agent` or `Task` | Each starts a subagent, which can carry its own permission mode |
| No `allow` rule holds a `*` or names a whole MCP server such as `mcp__sentry` | Each MCP tool is written out by its exact name, so a tool the server adds later is denied until a person adds it |
| Each of its `mcpServers` has a `read_only` sentence under [`[mcp.<name>]`](factory.md#mcpname) | The person states where the service enforces that the server only reads. Priory cannot check it |
| Each of its `connectors` has a `read_only` sentence under `[mcp."claude.ai <name>"]`, and an `allow` rule that names one of its tools | The same statement, for a connector. A connector loads beside every other one of the account, so the run may call only the connector tools `allow` names |
| No `session = "shared"` and no `connectorSignIn` | Each consult starts a fresh session, and an unattended run never signs in |
| A `model` that `prices.toml` prices | The daemon prices the run's tokens each second against `[consult] cap` |
| No workflow step and no trigger's `lead` names it | It only answers consults |

```toml
+++
description = "Reads Sentry issues, events and releases, and answers questions about them."
harness = "claude-code"
model = "claude-haiku-5-5"
investigator = true
mcpServers = ["sentry"]
permissions = { defaultMode = "dontAsk", allow = ["mcp__sentry__search_issues", "mcp__sentry__get_issue_details", "Read", "Grep"] }
+++
You read Sentry and answer one question.
```

`priory check --explain` prints each investigator's `allow` rules and each server's `read_only`
sentence, so a person can review both.

The daemon also starts an investigator's `claude` with two flags that no factory file sets:

| Flag | Effect |
| ---- | ------ |
| `--setting-sources ""` | Claude Code loads no user, project or local settings file. Only Priory's `--settings` apply, so an `allow` rule in `~/.claude/settings.json` or in the repository's `.claude/settings.json` never reaches the run. A key the person keeps there, such as `env` or `apiKeyHelper`, does not reach it either |
| `--disallowedTools Edit,MultiEdit,Write,NotebookEdit,Bash,Agent,Task` | Claude Code denies these tools even if a rule allows them |

## Examples

TOML frontmatter:

<!-- example: factory/agents/implementer/agent.md -->
```markdown
+++
description = "Implements one task and opens its pull request."
harness = "claude-code"
model = "sonnet"
effort = "high"
runner = "any"
session = "per-task"           # or "shared": one conversation across tasks
compactAt = 150000             # compact between turns once the context reaches it
contextGauge = 85              # warn and compact from 85% of the model's window
memory = "6GB"                 # what a runner must have free to admit a run
disk = "20GB"                  # disk a run reserves above the runner's floor
mcpServers = ["github"]
permissions = { defaultMode = "auto", allow = ["Bash(cargo test:*)"], deny = ["Bash(git push:*)"] }
+++
# Implementation

Read the issue and its acceptance criteria, make the smallest correct change, and test it.
```

YAML frontmatter:

<!-- example: factory/agents/reviewer/agent.md -->
```markdown
---
description: Reads stalled runs and writes task TL;DRs.
harness: claude-code
model: haiku
permissions:
  defaultMode: manual          # bypassPermissions is refused
  allow: ["Read"]
---
# Review

Answer in one short paragraph.
```

## Errors from `priory check`

| Message | Cause |
| ------- | ----- |
| `frontmatter is not closed by +++` | No closing fence. The same with `---` |
| `` unknown field `<key>`, expected one of ... `` | A key the tables above do not list. Keys are camelCase |
| `` missing field `<key>` `` | No `description` or `harness` |
| `` agent `<agent>` names secret `<secret>`, which `factory.toml` does not declare `` | `secrets` names no `[secrets.<name>]` |
| `` agent `<agent>` gets `<VAR>` from both secret `<a>` and secret `<b>` `` | Two secrets of the agent share an `as`, and a repository could give both |
| `"<text>" is not a size such as 512MB or 6GB` | A bad `memory` or `disk` |
| `` `bypassPermissions` is not allowed: Priory never skips permission checks `` | `defaultMode = "bypassPermissions"` |
| `` a codex agent cannot take `permissions.defaultMode = "plan"`: use manual, acceptEdits, auto or dontAsk `` | A Codex agent in plan mode |
| `` a codex agent cannot take `permissions.allow`: Codex has no per-tool rules, so its sandbox and approvals follow `defaultMode` alone `` | A Codex agent with `allow`. The same for `deny` |
| `` a codex agent cannot take `idleCompactAt`: a resumed Codex session sends no `SessionStart` before its first prompt, so Priory never knows when to type `/compact` `` | A Codex agent with `idleCompactAt` |
| `` a codex agent cannot take `contextGauge`: the gauge reads Claude Code's transcript. Use `compactAt` `` | A Codex agent with `contextGauge`. The same for `contextWindow` |
| `` `contextGauge` is a percent of the context window: <n> is past 100. Set 0 to turn it off `` | `contextGauge` above 100. A negative value gets serde's message |
| `` a codex agent takes its own prompt on its command line, as `developer_instructions`: it is <n> bytes, over the limit of 8192 `` | A Codex agent's prompt and the writing guide pass 8192 bytes. With `instructions.md`, memories or skills, the message names each part it counts and says `together they are` (see [skills.md](../daemon/skills.md#a-codex-run)) |
| `` `idleCompactAt` needs `session = "shared"`: only a shared session is resumed across tasks `` | `idleCompactAt` on a `per-task` agent. The same for `freshAfterIdle` and `onChange = "fresh"` |
| `` `freshAfterIdle` of 55 minutes or less cannot go with `idleCompactAt`: the idle compaction runs at 55 minutes, on a session no task resumes again `` | Both keys on one agent, with `freshAfterIdle` at 55 minutes or less |
| `` warning: agents/<name>/agent.md:<line>: `idleCompactAt` compacts a session that `freshAfterIdle` drops later, unless a task resumes it in between: keep one of the two `` | Both keys on one agent, with `freshAfterIdle` past 55 minutes. `priory check` still exits 0 |
| `` `skills` names `<name>`, which is not a skill of this factory: <names> `` | A name in `skills` with no folder in `skills/`, in a factory without `[kit]`. With `[kit]`, the kit may hold it, and `priory check` accepts it |
| `` `skills` names `<name>`, which neither this factory nor the kit holds: <names> `` | With `priory check --kit KIT`, a name in `skills` that neither the factory nor the kit in `KIT` holds. The list names both sets |
| `` `skills` names `<name>` twice `` | A name repeated in `skills` |
| `` `skills` holds an empty name `` | `""` in `skills` |
| `` a codex agent takes its own prompt on its command line, as `developer_instructions`: it is <n> bytes, over the limit of 8192 `` | A Codex agent whose prompt and writing guide pass 8192 bytes. With instructions, memories or skills the run gets, the message names them too. See [skills.md](../daemon/skills.md#a-codex-run) |
| `` investigator `<name>` needs harness = "claude-code": only Claude Code takes per-tool rules `` | A Codex investigator |
| `` investigator `<name>` needs permissions.defaultMode = "dontAsk", so every tool it may call is named in `allow` `` | An investigator in another mode |
| `` investigator `<name>` may not allow `<rule>`: it names a tool that writes `` | An `allow` rule of `Edit`, `MultiEdit`, `Write`, `NotebookEdit` or `Bash` |
| `` investigator `<name>` may not allow `<rule>`: it starts a subagent, which can carry its own permission mode `` | An `allow` rule of `Agent` or `Task`, such as `Agent(Explore)` |
| `` investigator `<name>` may not allow `<rule>`: it holds a `*`: write out each tool by its exact name `` | A pattern in `allow`, such as `mcp__sentry__get_*` |
| `` investigator `<name>` may not allow `<rule>`: it names a whole MCP server: write out each of its tools by its exact name `` | A rule such as `mcp__sentry` |
| `` investigator `<name>` names MCP server `<server>`, which needs a `read_only` sentence under [mcp.<server>] in factory.toml: where the service enforces that it only reads `` | A server with no `read_only` sentence |
| `` investigator `<name>` cannot take session = "shared": each consult starts a fresh session, so no task's data reaches another's report `` | A shared investigator |
| `` investigator `<name>` cannot take `connectorSignIn`: an unattended investigator never signs in `` | `connectorSignIn = true` on an investigator |
| `` investigator `<name>` names connector `<connector>`, which needs a `read_only` sentence under [mcp."claude.ai <connector>"] in factory.toml: where the service enforces that it only reads `` | A connector with no `read_only` sentence |
| `` investigator `<name>` names connector `<connector>`, but its `allow` names none of the connector's tools: write each as mcp__claude_ai_<connector>__<tool> `` | A connector none of whose tools `allow` names |
| `` `connectors` holds an empty name `` | `""` in `connectors` |
| `` `connectors` names `<name>` twice `` | A name repeated in `connectors` |
| `` `connectors` names `claude.ai <name>`: write the connector's name as claude.ai shows it, `<name>`, since Claude Code adds `claude.ai ` itself `` | A name with Claude Code's prefix |
| `` `connectors` names `<a>` and `<b>`, whose tools Claude Code names alike, mcp__claude_ai_<server>__<tool>: keep one `` | Two names that give one tool prefix, such as `Google Drive` and `Google_Drive` |
| `` a codex agent cannot take `connectors`: claude.ai connectors reach Claude Code alone `` | A Codex agent with `connectors` |
| `` harness = "claude-cloud" cannot take `<key>`: <why> `` | A cloud agent with `model`, `effort`, `session = "shared"`, `mcpServers`, `connectors`, `permissions`, `memory`, `disk`, `compactAt`, `contextGauge` or `contextWindow`. See [cloud.md](../daemon/cloud.md) |
| `` investigator `<name>` needs a `model` with a price in prices.toml, so its cap can be enforced `` | No `model`. With a model `prices.toml` lacks: `` runs model `<model>`, which prices.toml does not price, so its cap cannot be enforced `` |
| `invalid value: integer `0`, expected a nonzero u64` | `compactAt = 0`, `idleCompactAt = 0` or `contextWindow = 0`. A negative or non-integer value gets serde's matching message |

Other files name agents too: a workflow's model steps, a trigger's `lead`, and `handler`,
`[search] tldr`, `[sweep] agent` and `[consult.allow]` in `factory.toml`. Their pages list those
errors. A workflow step or a `lead` that names an investigator gets `` agent `<name>` is an
investigator, which only answers consults ``.
