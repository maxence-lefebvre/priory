# claude.ai connectors

A person connects an MCP server once in claude.ai, under Settings, Connectors, and it follows their
Claude login to every machine where Claude Code runs. A cloud session that `claude --cloud` starts
loads none of them: tested on 2026-11-26, a fresh one listed only its built-in remote tools. A cloud
run reaches Priory through an HTTP MCP server in the cloud environment's settings instead
([diocese.md](diocese.md#sign-in-and-tokens)). Slack refused the local MCP server a factory used,
so a run needs the person's connectors. Priory starts every Claude Code run with
`--strict-mcp-config`, and under that flag Claude Code loads no connector. This note keeps how a
run gets the connectors its agent names, and no other.

Status: partly built. The first slice and later slice 2 are on main: the agent key `connectors`,
its denials, its check, and the denial of each enabled plugin's servers
([agents.md](../reference/agents.md#connectors)). Later slices 1 and 3 are not built.

## What Claude Code does

Measured with Claude Code 2.1.330, and read in its code:

1. `claude -p --strict-mcp-config --mcp-config <a file with no servers>` loads no tool named
   `mcp__claude_ai_*`. The code agrees: it fetches the account's connectors only when strict mode is
   off, no managed config holds the servers exclusively, and it is not `--bare`. No flag, setting or
   variable turns them on under strict mode. `disableClaudeAiConnectors` and
   `ENABLE_CLAUDEAI_MCP_SERVERS=false` only turn them off.
2. A connector's server is `claude.ai <display name>`, and a second of the same name gets ` (2)`.
   Its tools are `mcp__claude_ai_<name>__<tool>`, after Claude Code turns each run of other
   characters into one `_`.
3. A permission rule names one server exactly: `mcp__claude_ai_*` matches no server. Only `mcp__*`
   reaches every server, and it would deny Priory's own.
4. `claude mcp get "claude.ai <name>"` exits 0 for a connector of the account and 1 with
   `No MCP server named` for none. The account's list is fetched each time; no file caches it.

## The first slice: `connectors`, its denials and its check

Built: [agents.md](../reference/agents.md#connectors) and
[guard.md](../daemon/guard.md#servers-a-connector-run-does-not-name).

## Later slices

1. Not built. Keep the servers a connector run does not name from starting, once Claude Code has a
   flag or setting that does it. Today they start and only their tools are denied.
2. Built. Read a plugin's servers from the person's enabled plugins
   ([agents.md](../reference/agents.md#connectors)).
3. Not built. Show each connector's last check on the runner's health page.
4. Built. Check the connectors on the account the run will use, with its `CLAUDE_CONFIG_DIR`, and
   keep what was found per account. A run may use another account whose runner file entry lists
   each connector ([runners.md](../reference/runners.md#connectors-on-another-account)).
