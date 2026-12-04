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

/**
 * The rows with each stretch of more than 5 routine rows cut to its newest 3, then a fold
 * `{ kind: "fold", key, rows }` of the rest. Answered asks never fold, nor does the newest run,
 * which the Runs tab jumps to.
 */
export function foldActivity(rows) {
  const newestRun = rows.find((row) => row.kind === "run");
  const parts = [];
  let stretch = [];
  const close = () => {
    if (stretch.length > FOLD_PAST) parts.push(...stretch.slice(0, FOLD_KEEPS), { kind: "fold", key: `fold ${stretch[FOLD_KEEPS].key}`, rows: stretch.slice(FOLD_KEEPS) });
    else parts.push(...stretch);
    stretch = [];
  };
  for (const row of rows) {
    if (row.kind === "ask" || row === newestRun) {
      close();
      parts.push(row);
    } else stretch.push(row);
  }
  close();
  return parts;
}
