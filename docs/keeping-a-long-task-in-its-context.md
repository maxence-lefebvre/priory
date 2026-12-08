# How to keep a long task inside its context window

This guide shows how to tune when a Claude Code agent hears that its context is filling, and when
the daemon compacts its conversation. By default, every Claude Code agent warns and compacts from
85% of its model's window.

## Before you start

- A factory whose Claude Code agents already run.
- [sessions.md](daemon/sessions.md#the-context-gauge), which explains what the daemon does.

## 1. Pick the threshold

Set `contextGauge` in the agent's frontmatter, in percent of the model's window:

```toml
+++
description = "Implements one task."
harness = "claude-code"
contextGauge = 85
+++
```

A lower value compacts sooner and keeps more room for the step that follows. Compacting too early
loses detail the agent still uses, so stay at 80 or above. Set `contextGauge = 0` to turn off both
the line and the compaction at a percent. A `compactAt` the agent sets still compacts at its token
count, and an `idleCompactAt` still compacts a shared session idle for 55 minutes. With none of the
three, Claude Code compacts by itself only when the window is full.

## 2. Name the window when Priory does not know the model

Without `contextWindow`, Priory reads the window from the model the transcript names. An id of
Claude's opus, sonnet, haiku, fable or mythos family gets 1M tokens from version 4.6 on, and 200k
before. Priory reads the family and version, not a list of models, so set `contextWindow` when a
model's window differs. For any other model, the gauge stays silent. Set it in tokens:

```toml
contextWindow = 200000
```

## 3. Run `priory check`

```sh
priory check my-factory
```

It refuses a `contextGauge` past 100, and either key on a Codex or a cloud agent. A Codex agent
keeps `compactAt`, which counts tokens.

## 4. Check the task's page

Open the task in the web view. Its Trace section lists, under each run, each warning with its
percent, and each compaction with the tokens before and after. A line marked `timed out` is a
compaction whose end Priory never heard: it delivered the prompts held behind it after 5 minutes.
`priory task TASK --json` holds the same rows under `context`.
