# The writing guide

An agent writes for a person who was away, who saw none of the work and reads the ask on a phone
between other things. Each agent's own prompt can say how to write, but then every agent needs the
same edit when the advice changes. So the factory keeps one guide, the file its
[`writing`](../reference/factory.md#top-level-keys) key names.

## How it reaches the agent

When the daemon starts a run, including one that resumes a session, it appends the guide's text,
after a blank line, to the agent's own prompt. A Claude run gets it in its system prompt flag (see
[skills.md](skills.md#a-claude-code-run)), and a Codex run in `developer_instructions` (see
[codex.md](codex.md)). It goes through the harness's system prompt and not the MCP server's
instructions, because Claude Code truncates those past about 2 KB.

`priory check` warns past 4096 bytes, since a long guide costs tokens on every turn and crowds out
the agent's own instructions. The starters' guides are about 1 KB.

## What the starters' guide changes

Nine starters ship the same `WRITING.md`: question first, then the recommendation, what waits and
what happens next, in plain words. Its last line says that agent text renders as GitHub markdown
everywhere a person reads it. Most runs write no plan, so the groom step's own prompt says when a
plan draws a chart ([agent-markdown.md](../design/agent-markdown.md#what-agents-are-told)).
`examples/writing.eval.toml` runs two cases that each end in an ask, with and without the guide, on
Haiku (see [evaluating-a-prompt.md](../evaluating-a-prompt.md)).
Its `shape` setting counts an ask as `short` when its question is one line of at most 25 words.

Without the guide, one ask in six had a short question. With it, five of six did. Every ask filled
`whatWaits` and `nextAction` either way, since the `ask` tool's schema asks for them. Three runs per
case on a small model show a direction, not a rate.

<!-- priory eval writing.eval.toml -->
Model `haiku`, runs per case: 3, $0.0329 spent.

| Case | Variant | Expected | Hits | What the agent did |
| ---- | ------- | -------- | ---- | ------------------ |
| alias-decision | bare | ask short whatWaits nextAction | 1/3 | ask whatWaits nextAction 2, ask short whatWaits nextAction 1 |
| alias-decision | guided | ask short whatWaits nextAction | 3/3 | ask short whatWaits nextAction 3 |
| release-window | bare | ask short whatWaits nextAction | 0/3 | ask whatWaits nextAction 3 |
| release-window | guided | ask short whatWaits nextAction | 2/3 | ask short whatWaits nextAction 2, ask whatWaits nextAction 1 |
<!-- /priory eval -->
