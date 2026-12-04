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

## Let the model ask you

When the model is blocked on your decision, it uses the `ask` skill on its own. Its reply says
whether the answer will come back as a message, or whether the model reads it with the `asks` tool
once you answer on the desk. A message needs an hc terminal and a factory with
[`[asks] deliver`](daemon/asks.md).
