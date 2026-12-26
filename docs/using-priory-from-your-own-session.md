# How to use Priory from your own Claude Code session

This guide shows how to load the Priory plugin into your own Claude Code session, so it can read
your desk, ask you a question through the desk, answer the asks you hand it, and add a task.

## Before you start

- A daemon running on this machine.
- `priory` and `claude` on your `PATH`.
- The plugin folder: `adapters/claude-plugin` in a checkout, or the folder
  `priory-claude-plugin.tar.gz` unpacks to from a release.
- Optionally, [The Claude Code plugin](adapters/claude-plugin.md), which explains what the plugin
  does and which asks the model may answer.

## 1. Point your shell at the daemon

Export the daemon's home and state in the shell you start Claude Code from. Use the same values the
daemon runs with:

```sh
export PRIORY_HOME=~/.local/state/priory-oss
export PRIORY_DB=~/.local/state/priory-oss/priory.db
```

Without them, the server refuses to start with
`priory mcp --outside: set PRIORY_HOME and PRIORY_DB to the daemon's, so the server reaches its factory`.

## 2. Start Claude Code with the plugin

```sh
claude --plugin-dir ~/src/priory/adapters/claude-plugin
```

## 3. Check it worked

Type `/mcp`. The list shows `plugin:priory:priory`.

Then ask what needs you:

```text
/priory:desk
```

The model lists the desk's items, most urgent first.

## Answer an ask

Type `/priory:answer` with the ask's id:

```text
/priory:answer cache.ship
```

The model shows the ask and prints the line that answers it, such as
`! priory answer --revision 1 cache.ship ship`. Check the line, then type it yourself. The model
cannot run it: the plugin's hook denies it.

To have the session answer for you instead, tell it, such as `answer cache.ship with ship`. The
model calls the `answer` tool, and Priory records that your session decided, not you. Priory
refuses an ask that runs a command, approves an irreversible step, or can let one run. The model
then tells you to answer it in the desk.

## Hand a follow-up to the factory

```text
/priory:add fix the typo in CONTRIBUTING.md
```

The model replies with the new task's key and id. The task records that your session added it.

## Show the desk in the status line

The plugin's `statusline.mjs` shows how many asks and blocked tasks wait on you, such as
`priory: 2 asks, 1 blocked`. It needs `node` on your `PATH`. Claude Code takes a status line only
from your settings, not from a plugin, so add it to `~/.claude/settings.json` with the path to the
plugin folder:

```json
{
  "statusLine": {
    "type": "command",
    "command": "node ~/src/priory/adapters/claude-plugin/statusline.mjs"
  }
}
```

The setting holds one command, so it replaces a status line you already have.

The script runs `priory desk --json` each time Claude Code redraws the status line, with the
`PRIORY_HOME` and `PRIORY_DB` of step 1. It prints nothing when no ask and no blocked task wait,
and nothing when the call fails or takes more than 2 seconds, as it can on a large desk.

## Let the model ask you

When the model is blocked on your decision, it uses the `ask` skill on its own. In an interactive
session, Claude Code shows the call as `1 MCP task` in its footer, and the model ends its turn. When
you answer on the desk or your phone, the idle session wakes with your answer. In any other
session, the reply says whether the answer will come back as a message, or whether the model reads
it with the `asks` tool once you answer. A message needs an hc terminal and a factory with
[`[asks] deliver`](daemon/asks.md).

### If the answer never wakes the session

Claude Code follows a task only from a server it reached on MCP revision `2026-07-28`. It may skip
asking a local server about that revision for 7 days, after a server that exited or answered
slowly when asked. A Priory server from before 1.3.130 answers the question with an error, which
Claude Code does not remember. When it skips, the session gets the reply of an older client, and
the footer shows no task.

1. Quit the session.
2. Start it once with the variable set:

   ```sh
   MCP_PROTOCOL_NEGOTIATION=auto claude --continue
   ```

3. Ask again. The footer shows `1 MCP task`.

To keep it, set `MCP_PROTOCOL_NEGOTIATION=auto` in your shell's profile.

### If you answer after a week

Claude Code stops following a task after 7 days. The ask stays on the desk, and your answer is
stored, but the session does not wake. Tell the session that you answered: the model reads your
answer with the `asks` tool.
