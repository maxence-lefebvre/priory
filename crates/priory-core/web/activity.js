// A task's thread (DESIGN.md, Task detail): its results, runs, answered asks and routed events on one rail, oldest first.
import { answeredAsks } from "./asks.js";
import { plural } from "./desk.js";

// A finished stretch folds when it holds more rows than this beside its result.
const FOLD_PAST = 2;
// In the open stretch, a run of more events than this folds all but its newest EVENTS_KEPT.
const EVENTS_PAST = 5;
const EVENTS_KEPT = 3;

/** The task's results, runs, answered asks and inbox events as rows `{ kind, key, id, time, item }`, oldest first. */
export function threadOf(task) {
  const rows = [
    ...(task.runs || []).map((run) => ({ kind: "run", key: `run ${run.id}`, id: `run-${run.id}`, time: run.started, item: run })),
    ...(task.results || []).map((result) => ({ kind: "result", key: `result ${result.run} ${result.step}`, id: `result-${result.run}`, time: result.created, item: result })),
    ...answeredAsks(task.asks || [], task.id).map((ask) => ({ kind: "ask", key: `ask ${ask.id}`, id: `ask-${ask.id}`, time: ask.at, item: ask })),
    ...(task.inbox || []).map((event) => ({ kind: "event", key: `event ${event.id ?? `${event.time} ${event.type} ${event.subject}`}`, id: `event-${event.id}`, time: event.time, item: event })),
  ];
  return rows.sort((a, b) => (Date.parse(a.time) || 0) - (Date.parse(b.time) || 0));
}

// Each old anchor that named a section of the tabbed page, by the first row that now holds it.
const FIRST = { steps: (row) => row.kind === "result", links: (row) => row.item.links?.length, inbox: (row) => row.kind === "event", trace: (row) => row.kind === "run" };

/**
 * The id a link's hash lands on in the thread: an old section's name lands on its first row, and
 * `#asks` on the first open ask, else the newest answered one. Any other id stands.
 * @param {string} id @param {any[]} rows @param {any[]} open the task's open asks
 */
export function targetOf(id, rows, open) {
  if (id === "asks") return open.length ? `ask-${open[0].id}` : rows.findLast((row) => row.kind === "ask")?.id ?? id;
  return FIRST[id] ? rows.find(FIRST[id])?.id ?? id : id;
}

const WORDS = [["run", "run"], ["result", "result"], ["ask", "answer"], ["event", "event"]];

/** What a fold hides, in words: "2 runs, 9 events, 1 answer". */
export const foldWords = (rows) => WORDS.map(([kind, word]) => [rows.filter((row) => row.kind === kind).length, word]).filter(([count]) => count).map(([count, word]) => plural(count, word)).join(", ");

/**
 * The rows with each finished stretch folded: the rows up to and with a result, whose rows before
 * that result become one `{ kind: "fold", key, rows }` when there are more than FOLD_PAST of them.
 * The stretch after the last result is open: only a run of more than 5 events folds there, all but
 * its newest 3. A fold whose key is in `keep`, or that holds the row `target`, stays open.
 * @param {any[]} rows oldest first @param {Set<string>} keep @param {string | null} target
 */
export function foldThread(rows, keep, target) {
  const parts = [];
  let stretch = [];
  const fold = (hidden) => {
    const key = `fold ${hidden[0].key}`;
    if (keep.has(key) || hidden.some((row) => row.id === target)) parts.push(...hidden);
    else parts.push({ kind: "fold", key, rows: hidden });
  };
  for (const row of rows) {
    if (row.kind !== "result") {
      stretch.push(row);
      continue;
    }
    if (stretch.length > FOLD_PAST) fold(stretch);
    else parts.push(...stretch);
    parts.push(row);
    stretch = [];
  }
  let events = [];
  const close = () => {
    if (events.length > EVENTS_PAST) {
      fold(events.slice(0, -EVENTS_KEPT));
      parts.push(...events.slice(-EVENTS_KEPT));
    } else parts.push(...events);
    events = [];
  };
  for (const row of stretch) {
    if (row.kind === "event") events.push(row);
    else {
      close();
      parts.push(row);
    }
  }
  close();
  return parts;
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
