# MCP probe

Probe run on 2026-12-01 in a Claude Code cloud session. No code changed.

## 1. MCP servers in this session

From the session's tool list and its MCP connection notice. The `/mcp` command cannot be run
from inside the agent, so this list comes from the tool list only.

| Server | Status | Tools |
| --- | --- | --- |
| `claude-code-remote` | Connected | `add_repo`, `archive_session`, `confirm_repository_trust`, `create_environment`, `create_session`, `create_trigger`, `delete_trigger`, `fire_trigger`, `get_environment`, `get_event`, `get_session`, `get_trigger`, `interrupt_session`, `list_computer_folders`, `list_environments`, `list_events`, `list_repos`, `list_sessions`, `list_triggers`, `read_documentation`, `register_repo_root`, `request_computer_folder`, `request_credential`, `send_later`, `send_message`, `set_session_tags`, `set_session_title`, `subscribe_pr_activity`, `switch_environment`, `unarchive_session`, `unsubscribe_pr_activity`, `unwatch_url`, `update_environment`, `update_trigger`, `watch_url` |
| `probe-helper` | Failed to connect | None |
| `probe-repo` | Failed to connect | None |
| `probe-repo-env` | Failed to connect | None |

The three `probe-*` servers each failed with the same error:

```text
ERR_PROXY_TUNNEL: Proxy refused to open a tunnel: 403 Forbidden (agent proxy: no rule or network setting allows this host)
```

No server named `probe-flag` appears in the tool list, the connection notice or `claude mcp list`.

## 2. Command output

`env | grep PRIORY_PROBE` printed nothing and exited 1: no `PRIORY_PROBE*` variable is set.

`cat /tmp/probe-helper.txt`:

```text
cat: /tmp/probe-helper.txt: No such file or directory
```

`ls ~/.claude.json`:

```text
/root/.claude.json
```

`claude mcp list`:

```text
Checking MCP server health…

probe-repo: https://mcp.deepwiki.com/mcp (HTTP) - ⏸ Pending approval (run `claude` to approve)
probe-repo-env: https://mcp.deepwiki.com/mcp (HTTP) - ⏸ Pending approval (run `claude` to approve)
probe-helper: https://mcp.deepwiki.com/mcp (HTTP) - ⏸ Pending approval (run `claude` to approve)
```

## 3. `read_wiki_structure` call

Not attempted. `probe-repo`, `probe-repo-env` and `probe-helper` failed to connect, and
`probe-flag` is not configured, so no `read_wiki_structure` tool exists in this session.
All three configured servers point at `mcp.deepwiki.com`, which the environment's network
policy does not allow.
