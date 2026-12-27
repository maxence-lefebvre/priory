// The floor's pure parts (DESIGN.md, Work): a band per machine, a column per stage, each card's
// sentence and whose words it is, and the folds. No drawing, no IO.
import { byMachine, span } from "./work.js";
import { rowKey } from "./tasks.js";

/** The four stages, in the floor's order: the `stage` key's value and its name. */
export const STAGES = [["plan", "Plan"], ["build", "Build"], ["review", "Review"], ["land", "Land"]];
const STAGE_NAMES = Object.fromEntries(STAGES);
/** A stage's name, or null for a task with none. */
export const stageName = (stage) => STAGE_NAMES[stage] ?? null;

/** `doing`'s age past which the card says it, and past which a busy run reads as quiet. */
const AGED_MS = 2 * 60000;
const QUIET_MS = 10 * 60000;

/** What a card is: stopped, the person's turn, held by a person, or an agent's work. */
export function cardKind(task) {
  if (task.state === "blocked") return "stopped";
  if (task.state === "held" && task.turn?.party === "you") return "held";
  return task.turn?.party === "you" ? "yours" : "agent";
}
const RANK = { stopped: 0, yours: 1, held: 2, agent: 3 };

/**
 * A task on a card: one that runs, or that waits on a person or an agent. A task with a place in the
 * queue folds whatever its turn, as By turn keeps it under Waiting for room, so a paused queue stays folded.
 */
const carded = (task) => task.state === "running" || (task.position == null && ["you", "agent"].includes(task.turn?.party));

/**
 * The card's sentence, and whose words they are. An agent's message, progress, stop summary or
 * question is the agent's; a tool call and every line Priory writes are Priory's. `at` is the time the card shows beside it.
 * @returns {{ text: string, voice: "agent" | "priory", at: string | null }}
 */
export function sentenceOf(task, run, now = Date.now()) {
  // A stop's summary and an ask's question are the agent's words; a hold's or a lapsed lease's are Priory's.
  if (task.turn?.party === "you") return { text: task.turn.why, voice: task.state === "blocked" || task.turn.on?.kind === "ask" ? "agent" : "priory", at: null };
  const doing = task.doing;
  const age = doing ? now - Date.parse(doing.time) : 0;
  if (doing && task.state === "running" && age >= QUIET_MS) return { text: `No word for ${span(age)}`, voice: "priory", at: null };
  if (doing) return { text: doing.text, voice: doing.source === "tool" ? "priory" : "agent", at: age >= AGED_MS ? doing.time : null };
  // A task that runs nothing, such as one autopilot answers, says what its turn waits for.
  if (task.state !== "running" && task.turn?.why) return { text: task.turn.why, voice: "priory", at: null };
  const since = run?.started ?? task.turn?.since ?? task.since;
  return { text: `On \`${task.step}\` for ${span(now - Date.parse(since))}`, voice: "priory", at: null };
}

/** The agent each step of `/api/flows` names, by workflow and step. */
export function agentsOf(flows) {
  const found = new Map();
  for (const workflow of flows?.workflows ?? []) for (const step of workflow.steps ?? []) if (step.agent) found.set(`${workflow.name}\n${step.id}`, step.agent);
  return found;
}
/** The agent of `task`'s step, or null for a human or code step, or a step the factory lost. */
export const agentOf = (agents, task) => agents.get(`${task.workflow}\n${task.step}`) ?? null;

// Stopped first, then the person's turns, then the agents' work, each oldest first, so a new card joins the end.
const since = (row) => row.task.turn?.since ?? row.task.since ?? "";
const byCard = (a, b) => RANK[cardKind(a.task)] - RANK[cardKind(b.task)] || since(a).localeCompare(since(b)) || String(rowKey(a.task)).localeCompare(String(rowKey(b.task)));

/**
 * The floor: a band per machine, this one first, as Work named them by machine. Each band holds its
 * cards by stage, `none` for a task with no stage, its queued and waiting rows, the tasks that ended
 * in the last day, and its running and stopped counts.
 * @param {any[]} rows Work's rows of the active tasks @param {any[]} ended the tasks that ended
 * @param {string[]} unheard the runners whose lease lapsed @param {string | null} self this runner
 */
export function floorOf(rows, ended = [], unheard = [], self = null, now = Date.now()) {
  const day = now - 86400000;
  const machines = byMachine(rows, unheard, now);
  if (self != null && !machines.some((machine) => machine.here)) machines.unshift({ name: self, here: true, seen: null, rows: [], silent: 0, never: false });
  return machines.map((machine) => {
    const columns = Object.fromEntries([...STAGES.map(([stage]) => [stage, []]), ["none", []]]);
    const waiting = [];
    for (const row of [...machine.rows].sort(byCard)) {
      if (!carded(row.task)) waiting.push(row);
      else columns[stageName(row.task.stage) ? row.task.stage : "none"].push(row);
    }
    waiting.sort((a, b) => (a.task.position ?? Infinity) - (b.task.position ?? Infinity));
    const cards = Object.values(columns).flat();
    const answered = ended.filter((task) => (task.id != null ? machine.here : task.runner === machine.name) && Date.parse(task.since) > day);
    return {
      ...machine,
      columns,
      waiting,
      answered,
      running: cards.filter((row) => row.task.state === "running").length,
      stopped: cards.filter((row) => cardKind(row.task) === "stopped").map((row) => rowKey(row.task)),
    };
  });
}

/** A drawn slot's key: its task's, or the key of the card that left it. */
export const slotKey = (row) => row.gone ?? String(rowKey(row.task));

/**
 * The columns with each card the page drew before kept at its place, a card that left keeping its
 * slot as `{ gone }` while a card below it is drawn, and new cards after, so a refresh never moves
 * the card a person reads or holds. @param {Map<string, string[]>} before each column's slot keys as
 * last drawn, by `<band> <stage>` @param {string} band @param {Record<string, any[]>} columns
 */
export function steady(before, band, columns) {
  return Object.fromEntries(Object.entries(columns).map(([stage, rows]) => {
    const was = before.get(`${band} ${stage}`);
    if (!was) return [stage, rows];
    const now = new Map(rows.map((row) => [slotKey(row), row]));
    const kept = was.map((key) => now.get(key) ?? { gone: key });
    while (kept.at(-1)?.gone) kept.pop();
    return [stage, [...kept, ...rows.filter((row) => !was.includes(slotKey(row)))]];
  }));
}
