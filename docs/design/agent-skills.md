# Skills per agent

This page explains how an agent names the skills its runs get. Only the web view's part is not
built yet.

Status: partly built. The first slice and later slices 1, 2 and 3 are on main, and
[skills.md](../daemon/skills.md#skills-per-agent) describes them. The web view's Flows panel, the
rest of later slice 3, is not built: it needs a design a person reviewed.

## The model

Built: [skills.md](../daemon/skills.md#skills-per-agent) describes the key, a name nobody holds,
how the list reaches a Claude Code and a Codex run, a shared session, and why the list is not a
permission.

## The first slice: `skills` on an agent

Built: [skills.md](../daemon/skills.md#skills-per-agent).

## Later slices

1. Built: [skills.md](../daemon/skills.md#checking-against-a-kit), `priory check --kit DIR`.
2. Built: [skills.md](../daemon/skills.md#skills-per-step), `skills` on a workflow step.
3. Built in part: [serve.md](../reference/serve.md#flows), each step's skills in `priory flows
   --json` and `GET /api/flows`. The web's Flows panel is not built: it needs a design a person
   reviewed.

### Follow-ups

- The web view's Flows panel: show each step's skills, from a design a
  person reviewed.
- `GET /api/flows` with the runner's kit commit, so its sources name the kit's skills.
- Debate steps in the listing: each debater's skills.
- `priory check` counting each step's narrower list toward a Codex agent's limit. It counts the
  agent's, which can refuse an agent whose every step narrows its list.
