# Staged triggers

`priory check` proves who approves which irreversible step, and fake agents test the workflow's
graph. Neither shows what a new trigger does with a real model on a real event. This note keeps
the plan for a trial run that writes nothing, and for caps on what a step writes per task. It comes
from the second scout report of other agent factories (idea 5). GitHub Agentic Workflows inspired
it: `safe-outputs.staged` previews each output with no API call, and a `max` caps each output per
run. Antigravity starts new automations paused and records the permissions a run needed.

Status: partly built. The first slice and later slices 1, 2 and 4 are built. Later slices 3 and 5
are not built.

## The first slice: a trigger's tasks stop before writing

Built: [Staged tasks in tools.md](../daemon/tools.md#staged-tasks) describes it.

## Later slices

1. Built: `priory trigger try NAME`. [Staged tasks in tools.md](../daemon/tools.md#staged-tasks)
   describes it.
2. Built: an irreversible model step runs staged. [The guard's staged
   tasks](../daemon/guard.md#staged-tasks) describes it.
3. Not built. The trial's report: the tools, guards and permissions the task's runs used, from the
   trace and the guard's records, on the desk next to the preview.
4. Built: write caps per step and per task. [guard.md](../daemon/guard.md#write-caps) describes
   them.
5. Not built. The preview on the web Desk, from a design a person reviewed.
