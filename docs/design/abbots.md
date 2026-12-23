# Abbots

This page explains how a factory could run unattended assistants, called abbots. An abbot has a
name and a face. Priory wakes it when one of its intakes fires: a Slack mention, a CloudWatch alarm,
a Honeycomb trigger, a Linear update, a schedule or a person's message. It reads what woke it and
its journal, then acts on its own when the act is reversible and internal: it opens a ticket or
starts a Priory worker. It asks a person before anything external or irreversible, and whenever it
is unsure. A caps table keeps it from spending a person's tokens overnight.

Two roles share the model. A **watcher** follows alerts and channels for what needs the person. A
**chief of staff** runs a project, such as a Linear project or an "admin redesign", to done: it
plans, starts workers and verifiers, and asks for decisions. The factory's lead can be an abbot too.

Status: partly built. Slices 1 to 6 are on main: the abbot file and its `priory check` rules, wakes
with their triage and journal, caps and the breaker, messages and the retired state, the panel, and
projects. [abbots.md](../reference/abbots.md) describes them, and
[DESIGN.md](../../DESIGN.md#abbot-panel) describes the panel. Slice 7, the lead as an abbot, is not
built, nor are the parts each built slice lists under "Later" in [Slices](#slices).

## The model

Built: [abbots.md](../reference/abbots.md) describes the file, wakes, the journal and its digest,
caps and the breaker, workers, messages, retiring and projects.
[runners.md](../daemon/runners.md#every-runners-abbots) describes how a view-only machine shows an
abbot. What is not built yet:

- **A message wake stays asleep.** A wake started by a person's message stays asleep for 30 minutes
  after its reply, so the person's next `say` reaches the same session. A burst of conversation
  then shares context, and the next burst starts fresh with the journal.
- **Quiet hours.** An abbot's lane takes a `when`, as any lane does. A trigger whose band is
  `blocker` still wakes it at night. Every other wake waits for the lane's window, and costs nothing
  while it waits. Today a lane's `when` only chooses which `max_running` cap holds, and each cap is
  at least 1 ([lanes.md](../reference/lanes.md)), so it cannot silence an abbot yet.

### What it may do

The abbot acts by kind of act, not by how sure it feels:

| Act | Examples | How |
| --- | -------- | --- |
| Internal and reversible | open or comment on a ticket, start a worker on a branch, write its journal | does it, through its agent's `permissions` |
| External or irreversible | post to the team channel, page someone, merge, touch production | an ask with a `command`; the command runs on the host once a person approves it |
| Unsure | triage's `ask` outcome, or a case its brief does not cover | an ask with options |
| A person verb | answer, dismiss, cancel, label, accept a memory | never: the guard denies them to every run |

The agent's `permissions` hold only the internal tools. An external act it cannot run it proposes as
a command ask, so a person sees the exact command before it runs. A `hands-off` lead never answers a
command ask, so no other agent approves it either.

### The lead as an abbot

The factory's lead takes requests from a person, starts tasks, reads their results and answers the
asks a person hands it. That is a chief of staff whose project is the factory itself, with a
person's messages and the tasks' results as its intakes. As an abbot it gains the caps, the
journal and the panel. The `hands-off` rules do not change: it still answers no irreversible ask
and no command ask.

## Slices

1. **The file, its label and its read endpoint.** Built.
2. **Wakes.** Built.
3. **Caps.** Built.
   Later: a wake into a kept process passes no abbot cap; abbots require per-task agents, so none
   reaches it today.
4. **Messages and states.** Built.
   Later: the 30-minute window a message wake stays asleep after its reply.
5. **The panel.** Built, with the runner's `priory.abbot.status` post for view-only machines.
6. **Projects.** Built.
   Later: the label from an event's Linear project when the trigger filters on none, and a
   message addressed to one project.
7. **The lead as an abbot.** Not built.

## Open questions

1. **When does the context reset?** Recommendation: on every wake, with the journal's digest and
   tail as the memory, and a 30-minute window for a conversation. A clock (daily, every 2 hours)
   would wipe a session in the middle of an incident and keep one alive while idle.
2. **Should the lead become an abbot now?** Recommendation: last, after a watcher has run unattended
   for a week, since the lead's mistakes cost the most.
