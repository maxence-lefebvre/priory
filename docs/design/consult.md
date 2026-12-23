# Consulting an investigator

This page explains how a run that lacks an MCP server, such as Sentry, Amplitude or Honeycomb,
asks a named investigator agent one question, and gets the report in its next prompt. It keeps
what the slices not built yet need.

Status: partly built. The first slice and later slices 2, 4, 5, 7 and 9 are on main
([tools.md](../daemon/tools.md#consulting-an-investigator)): the consult, the investigator and its
checks, a consult with no worktree, the consult from a person, a report kept for reuse, `priory
report consults` and the consult's span in the exported trace. Real-run tests prove two of the
three harness facts (later slice 8). Later slices 1, 3 and 6 are not built.

The daemon starts the investigator as a short, read-only run with its own MCP servers and a cost
cap. The asking run never gets those servers. Claude Code's own subagents cannot do this, by the
brief for this note: a subagent inherits its parent's MCP servers, so it reaches nothing the
worker lacks.

Three facts about the harness carry this design: that `--strict-mcp-config` limits a run to the
servers Priory names, that `dontAsk` denies every tool call no `allow` rule names, and the
inheritance above. The first slice checked each against Claude Code's own help and docs on
2026-11-22, not with a real run:

- `claude --help` of Claude Code 2.1.330 says `--strict-mcp-config` will "Only use MCP servers
  from --mcp-config, ignoring all other MCP configurations".
- The permissions page (code.claude.com/docs/en/permissions) says `dontAsk` "Auto-denies every
  call that would otherwise prompt", while reads in the working directories, calls that need no
  approval and calls an `allow` rule names still run. It adds that "a mod you installed can still
  approve some of those calls": Priory's own hooks approve none.
- The subagents page (code.claude.com/docs/en/sub-agents) says a subagent "Inherits every tool
  available to subagents" when its `tools` field is unset, and that its own `mcpServers` field can
  name an already configured server or define one inline. So a worker's subagent reaches its
  parent's servers, and could define its own: a consult does not rely on subagents for the wall.

## The model

Built: [tools.md](../daemon/tools.md#consulting-an-investigator) describes the consult, the
investigator's run, the report as data, the bounds and what happens when no report comes.
[agents.md](../reference/agents.md#investigators) lists what `priory check` asks of an
investigator, [factory.md](../reference/factory.md#consult) the `[consult]` keys, and
[trace-schema.md](../trace-schema.md#factoryconsultasked-and-factoryconsultreported) the trace
records.

Two built rules shape the slices left. A run holds at most one open consult, and a `result` or a
second `consult` after it is refused, as after an open ask. The question and the report are kept in
the state file with the consult, not in the trace, and `priory task ID --json` lists them.

## The first slice: one investigator, one hop

Built: [tools.md](../daemon/tools.md#consulting-an-investigator).

## Later slices

1. Not built. The question and the report on the task page, from a reviewed design.
2. Built. No worktree for a consult
   ([tools.md](../daemon/tools.md#consulting-an-investigator)).
3. Not built. Several consults in one turn: the worker asks two investigators and wakes when both
   reported. It needs a migration: the unique index `one_open_consult_per_task` on `consults` allows
   one open consult per task, and dropping it is not an additive migration.
4. Built. A consult from a person ([tools.md](../daemon/tools.md#a-consult-from-a-person)).
5. Built. A report kept for reuse ([tools.md](../daemon/tools.md#a-report-asked-again)).
6. Not built. Codex investigators, once a Codex run can be limited to named MCP tools.
7. Built. `priory report consults` ([trace.md](../daemon/trace.md#consults)).
8. Partly built. No real run proves yet that a subagent inherits its parent's MCP servers. The
   proof of the three harness facts with a real run of Claude Code, which the first slice checked
   in its help and docs only. The settings an investigator loads have that proof. Two ignored tests
   run the real `claude`: one shows that `--strict-mcp-config` loads no connector
   (`crates/priory/tests/runtime/mcp_servers.rs`), and one that `dontAsk` denies an investigator a
   `Bash` rule of the person's or the repository's settings
   (`crates/priory/tests/runtime/consult/mod.rs`).
9. Built. The consult as a span under the step that asked
   ([trace.md](../daemon/trace.md#opentelemetry-export)).

## Open questions

1. **Should the report be checked by code beyond its length and known secrets?** A scorer could
   grade reports, and a schema could force a shape. Recommendation: neither now. Read the
   `unknown` share and a sample of reports after a month, then decide.
2. **How does this fit `push = false`?** [agent-credentials.md](agent-credentials.md) makes an
   agent at a `read` step a `push = false` agent, and limits its MCP servers. Recommendation:
   whichever note is built second adopts the other's rule. An investigator is a `push = false`
   agent with no GitHub credential, and the `[mcp.<name>]` `read_only` sentence is the
   declaration that lets such an agent name a server.
