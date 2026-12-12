# Priory plugin for Claude Code

This folder is a Claude Code plugin. It lets your own Claude Code session read the Priory desk,
ask you a question through the desk, and add a task. It answers or dismisses an ask only when you
tell it to, only an ask a lead could answer, and Priory records your session, not you, as the
decider.

To install it, follow
[How to use Priory from your own Claude Code session](../../docs/using-priory-from-your-own-session.md).
[docs/adapters/claude-plugin.md](../../docs/adapters/claude-plugin.md) explains what each file does.

- `.claude-plugin/plugin.json`: the manifest. The plugin is named `priory`.
- `.mcp.json`: starts `priory mcp --outside`.
- `hooks/hooks.json`: runs `priory hook PreToolUse --outside` before each Bash call, and
  `priory hook SessionEnd --outside` when the session ends, which releases the keys the session
  claimed. A session that claimed none releases nothing.
- `skills/`: the `desk`, `ask` and `add` skills, also `/priory:desk`, `/priory:ask` and `/priory:add`.
- `commands/answer.md`: `/priory:answer ASK`, which only you can run.
- `commands/claim.md`: `/priory:claim [KEY] [DURATION | release]`, which only you can run. It claims
  the key of the issue the session works on, so Priory starts no task of it while you work on it
  here. The claim lapses after 4 hours by default, and the session's end releases it.
- `statusline.mjs`: a status line with the count of open asks and blocked tasks. Claude Code
  does not take a status line from a plugin, so turn it on in your own settings, as the guide's
  "Show the desk in the status line" section says.
- `test/`: `node --test` tests for the files above.
