# A Priory plugin for a person's own sessions

This page explains how a person's own interactive Claude Code or Codex session reads the desk, adds
a task and asks a question through Priory, with a plugin and an MCP mode of `priory`. It holds the
slices still to build and the open question they need.

Status: partly built. The first slice and later slices 5 and 7 are built:
[claude-plugin.md](../adapters/claude-plugin.md) describes them, and
[tools.md](../daemon/tools.md#the-outside-server) holds the server and the hook. Later slices 1 to
4 and 6 are not built.

Principle 7 of the [PRD](../prd.md#principles) is the reason for this page: anything a person
must answer goes to the desk, never only to a terminal. The rule that shapes it is in
[guard.md](../daemon/guard.md): person verbs stay a person's.

## The model

### Two actors in one terminal

Built: [claude-plugin.md](../adapters/claude-plugin.md#two-actors-in-one-terminal) describes it.
Slice 1 adds two rows the model and the person may both use: search through the `search` tool, and
add a to-do to the desk through the `todo` tool.

### The MCP mode

Built: [tools.md](../daemon/tools.md#the-outside-server) describes it, and
[tools.md](../reference/tools.md#tools-of-priory-mcp---outside) lists the tools. Slice 1 adds:

| Tool | Does | Same as |
| ---- | ---- | ------- |
| `search(query)` | finds tasks by what they are about | `priory search` |
| `todo(text, band?, due?)` | adds a to-do to the desk | `priory todo add` |

### Answers from the session

Built: [tools.md](../daemon/tools.md#answers-from-the-session) describes it.

### The plugin for Claude Code

Built: [claude-plugin.md](../adapters/claude-plugin.md#what-the-plugin-holds) describes it.

### The setup for Codex

Codex has no plugin folder Priory can hand it. `priory plugin codex` prints what the person adds
to `~/.codex/config.toml`: the `mcp_servers.priory` entry and the same `PreToolUse` hook, which
Codex asks the person to trust once ([codex.md](../daemon/codex.md)). The three skills install as
files under the person's Codex skills folder. Priory prints the lines and writes no file of the
person's by itself.

### How the answer comes back

Built for an hc terminal: [claude-plugin.md](../adapters/claude-plugin.md#how-the-answer-comes-back)
describes it. Any other session, such as a Codex session or a terminal outside hc, gets the answer
stored only, and reads it with the `asks` tool. Slice 2 delivers to those.

### What the plugin is not

Built: [claude-plugin.md](../adapters/claude-plugin.md#what-the-plugin-is-not) describes it.

## The first slice: `priory mcp --outside` and the plugin folder

Built: [claude-plugin.md](../adapters/claude-plugin.md) describes it.

## Later slices

1. Not built. The `search` and `todo` tools, and the Codex setup: `priory plugin codex`, and the
   skills as files.
2. Built for Claude Code: the outside `ask` is an MCP task, so an answer reaches an interactive
   session in any terminal ([An ask as an MCP task](../daemon/tools.md#an-ask-as-an-mcp-task)).
   Not built for Codex: a `deliver` script that resumes its thread.
3. Not built. The factory's own skills for a person's session: `priory plugin sync` writes the kit's
   plugin folder where the person's Claude Code loads it, so a person works with the skills their
   agents have.
4. Not built. `/priory:handoff`: turns the session's current work into a task with a brief, the
   branch and the open questions, so a run continues it. It uses `add` and a relation, and nothing
   new.
5. Built:
   [Show the desk in the status line](../using-priory-from-your-own-session.md#show-the-desk-in-the-status-line)
   describes it.
6. Built another way: the outside `ask` never blocks, and its MCP task wakes the session when the
   person answers, after minutes or days ([mcp-events-and-tasks.md](mcp-events-and-tasks.md)).
7. Built: [tools.md](../daemon/tools.md#answers-from-the-session) describes it.

## Open questions

1. **Should `ask` block until the answer?** Blocking keeps the model in the turn and loses nothing
   when the person is at the desk. It holds a session open for a person who is not. Recommendation:
   never block by default. Where delivery is set up it wakes the session, and Principle 3 says a
   waiting agent holds no process.
