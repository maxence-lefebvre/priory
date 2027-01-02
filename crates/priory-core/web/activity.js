// A task's thread (DESIGN.md, Task detail): its results, runs, answered asks and routed events on one rail, oldest first.
import { answeredAsks, withdrawnAsks } from "./asks.js";
import { plural } from "./desk.js";

// A finished stretch folds when it holds more rows than this beside its result.
const FOLD_PAST = 2;
// In the open stretch, a run of more events than this folds all but its newest EVENTS_KEPT.
const EVENTS_PAST = 5;
const EVENTS_KEPT = 3;

// An inbox event is numbered by its `seq`.
function eventRow(event) {
  const seq = event.seq ?? event.id;
  return { kind: "event", key: `event ${seq ?? `${event.time} ${event.type} ${event.subject}`}`, id: `event-${seq}`, time: event.time, item: event };
}

// A code step's action that stored a JSON result (docs/daemon/tools.md#a-json-result).
const hasResult = (step) => step.result !== null && typeof step.result === "object" && !Array.isArray(step.result);

/** The task's results, code steps with a JSON result, runs, answered and withdrawn asks, approvals carried over from an earlier ask, inbox events and says read during a turn as rows `{ kind, key, id, time, item }`, oldest first. */
export function threadOf(task) {
  const rows = [
    ...(task.runs || []).map((run) => ({ kind: "run", key: `run ${run.id}`, id: `run-${run.id}`, time: run.started, item: run })),
    ...(task.results || []).map((result) => ({ kind: "result", key: `result ${result.run} ${result.step}`, id: `result-${result.run}`, time: result.created, item: result })),
    ...answeredAsks(task.asks || [], task.id).map((ask) => ({ kind: "ask", key: `ask ${ask.id}`, id: `ask-${ask.id}`, time: ask.at, item: ask })),
    ...withdrawnAsks(task.asks || [], task.id).map((ask) => ({ kind: "withdrawn", key: `ask ${ask.id}`, id: `ask-${ask.id}`, time: ask.at, item: ask })),
    ...(task.inbox || []).map(eventRow),
    ...(task.plan_carried || []).map((carried, index) => ({ kind: "carried", key: `carried ${index}`, id: `carried-${index}`, time: carried.at, item: carried })),
    ...(task.steps || []).filter(hasResult).map((step) => ({ kind: "step", key: `step ${step.id}`, id: `step-${step.id}`, time: step.created, item: step })),
    // A person's say the agent read on a tool call during its turn (docs/daemon/routing.md).
    ...(Array.isArray(task.heard) ? task.heard : []).filter((say) => say?.state === "read").map((say) => ({ kind: "heard", key: `heard ${say.prompt}`, id: `heard-${say.prompt}`, time: say.read, item: say })),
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

const WORDS = [["run", "run"], ["result", "result"], ["ask", "answer"], ["withdrawn", "withdrawn ask"], ["event", "event"], ["carried", "carried approval"], ["step", "code step"], ["heard", "read say"]];

/** What a fold hides, in words: "2 runs, 9 events, 1 answer". */
export const foldWords = (rows) => WORDS.map(([kind, word]) => [rows.filter((row) => row.kind === kind).length, word]).filter(([count]) => count).map(([count, word]) => plural(count, word)).join(", ");

/**
 * The rows with each finished stretch folded: the rows up to and with a result, whose rows before
 * that result become one `{ kind: "fold", key, rows }` when there are more than FOLD_PAST of them.
 * The stretch after the last result is open: only a run of more than 5 events folds there, all but
 * its newest 3. A row whose key is in `keep`, a row the page drew open, stays out of every fold, so
 * a new row or a result never folds or unfolds what the person reads. A fold that holds the row
 * `target` opens.
 * @param {any[]} rows oldest first @param {Set<string>} keep @param {string | null} target
 */
export function foldThread(rows, keep, target) {
  const parts = [];
  let stretch = [];
  // Only rows the page never drew fold, and a fold keeps its first row's key as it grows, so a new
  // row never opens it. A drawn row stays out of the fold, in its place.
  const fold = (hidden) => {
    if (hidden.some((row) => row.id === target)) return parts.push(...hidden);
    let shut = [];
    const flush = () => {
      if (shut.length) parts.push({ kind: "fold", key: `fold ${shut[0].key}`, rows: shut });
      shut = [];
    };
    for (const row of hidden) {
      if (!keep.has(row.key)) shut.push(row);
      else {
        flush();
        parts.push(row);
      }
    }
    flush();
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
// A queued say that the agent's next tool call shows, else its turn's end types.
const WAITING = "waiting for the agent: its next tool call shows it";

/**
 * The prompts still waiting for the task's agent, oldest first, as rows `{ id, tile, words, note, created }`:
 * a person's say in their own words, any other prompt by its first line.
 */
export function queuedPrompts(task) {
  const waiting = (Array.isArray(task.heard) ? task.heard : []).filter((say) => say?.state === "waiting").map((say) => say.said);
  const shows = (prompt) => prompt.state === "queued" && waiting.some((said) => String(prompt.said || "").includes(said));
  return (Array.isArray(task.prompts) ? task.prompts : []).filter((prompt) => WAITS[prompt?.state]).map((prompt) => ({
    id: prompt.id,
    tile: prompt.state === "held" ? "asleep" : "queued",
    // A prompt its runner withheld, since it may hold a secret, says so in place of its words.
    words: prompt.withheld && !prompt.said && !prompt.text ? `A prompt kept on its runner: ${prompt.withheld}` : String(prompt.said || "") || String(prompt.text || "").split("\n").find((line) => line.trim()) || "",
    note: shows(prompt) ? WAITING : WAITS[prompt.state],
    created: prompt.created,
  }));
}
