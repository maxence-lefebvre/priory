// A task's Activity timeline (DESIGN.md, Task detail): its answered asks, inbox events and runs on one rail.
import { answeredAsks } from "./asks.js";

const FOLD_PAST = 5;
const FOLD_KEEPS = 3;

/** The task's answered asks, inbox events and runs as rows `{ kind, key, time, item }`, newest first. */
export function activityOf(task) {
  const rows = [
    ...answeredAsks(task.asks || [], task.id).map((ask) => ({ kind: "ask", key: `ask ${ask.id}`, time: ask.at, item: ask })),
    ...(task.inbox || []).map((event) => ({ kind: "event", key: `event ${event.id ?? `${event.time} ${event.type} ${event.subject}`}`, time: event.time, item: event })),
    ...(task.runs || []).map((run) => ({ kind: "run", key: `run ${run.id}`, time: run.started, item: run })),
  ];
  return rows.sort((a, b) => (Date.parse(b.time) || 0) - (Date.parse(a.time) || 0));
}

// What each queued prompt's row says under its words.
const WAITS = { queued: "queued: typed once the agent is idle", held: "held for the next run" };

/**
 * The prompts still waiting for the task's agent, oldest first, as rows `{ id, tile, words, note, created }`:
 * a person's say in their own words, any other prompt by its first line.
 */
export function queuedPrompts(task) {
  return (task.prompts || []).filter((prompt) => WAITS[prompt.state]).map((prompt) => ({
    id: prompt.id,
    tile: prompt.state === "held" ? "asleep" : "queued",
    words: prompt.said || (prompt.text || "").split("\n").find((line) => line.trim()) || "",
    note: WAITS[prompt.state],
    created: prompt.created,
  }));
}

/**
 * The rows with each stretch of more than 5 events cut to its newest 3, then a fold
 * `{ kind: "fold", key, rows }` of the rest. Only events fold: an answered ask or a run, failed
 * or running, ends a stretch.
 */
export function foldActivity(rows) {
  const parts = [];
  let stretch = [];
  const close = () => {
    if (stretch.length > FOLD_PAST) parts.push(...stretch.slice(0, FOLD_KEEPS), { kind: "fold", key: `fold ${stretch[FOLD_KEEPS].key}`, rows: stretch.slice(FOLD_KEEPS) });
    else parts.push(...stretch);
    stretch = [];
  };
  for (const row of rows) {
    if (row.kind !== "event") {
      close();
      parts.push(row);
    } else stretch.push(row);
  }
  close();
  return parts;
}
