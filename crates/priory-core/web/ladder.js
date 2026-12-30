// The ladder's pure parts (DESIGN.md, Ladder): one rung per step of a task's workflow or of a
// runbook, its state, the word that names it, and what each rung's runs cost. No drawing, no IO.
import { tokenText } from "./costs.js";
import { span } from "./work.js";

/** Each state a rung draws, and the word it shows when nothing more precise names it. */
const WORDS = { done: "Done", running: "Running", yours: "Your turn", stopped: "Stopped", held: "Held", waiting: "Waiting", next: "Next", skipped: "Skipped", dropped: "Dropped" };

/** What a run took: "4m 05s", or "for 21 min", then "for 3 h", while it runs. */
export function runTime(run, now = Date.now()) {
  const ms = (run.ended ? Date.parse(run.ended) : now) - Date.parse(run.started);
  if (!run.ended) return `for ${span(ms)}`;
  const seconds = Math.max(0, Math.round(ms / 1000));
  if (seconds >= 3600) return `${Math.floor(seconds / 3600)}h ${String(Math.floor((seconds % 3600) / 60)).padStart(2, "0")}m`;
  return `${Math.floor(seconds / 60)}m ${String(seconds % 60).padStart(2, "0")}s`;
}

/** The facts of a step's latest run, model, tokens and time, with the count of its runs when it ran more than once. */
function runFacts(runs, now = Date.now()) {
  const last = runs.at(-1);
  if (!last) return [];
  const tokens = tokenText(last.tokens);
  return [runs.length > 1 ? `${runs.length} runs` : null, last.model, tokens ? `${tokens} tokens` : null, last.started ? runTime(last, now) : null].filter(Boolean);
}

// The state of the step a task is at, and its word when the task's own state says more than the state's.
function hereState(task) {
  if (task.state === "failed") return ["stopped", "Failed"];
  if (task.state === "dropped") return ["dropped", "Cancelled"];
  if (task.state === "blocked") return ["stopped", WORDS.stopped];
  if (task.state === "held") return ["held", WORDS.held];
  if (task.turn?.party === "you") return ["yours", WORDS.yours];
  if (task.state === "running") return ["running", WORDS.running];
  if (task.state === "queued") return ["waiting", "Queued"];
  return ["waiting", WORDS.waiting];
}

/**
 * A task's rungs: one per step of `workflow` in the order the factory declares them, or, with no
 * workflow known, the step the task is at alone. A step before the current one that never ran and
 * that no person decides was skipped. A later step that already ran shows the loop back: it runs again.
 * @returns {{ rungs: Array<{ id: string, title: string, state: string, word: string, facts: string[], note: string | null, lock: boolean, current: boolean }>, at: number }}
 */
export function taskRungs(task, workflow, now = Date.now()) {
  const steps = workflow?.steps?.length ? workflow.steps : task.step && task.step !== "done" ? [{ id: task.step }] : [];
  const runsOf = (id) => (task.runs ?? []).filter((run) => run.step === id);
  const done = task.state === "done";
  const at = done ? steps.length : steps.findIndex((step) => step.id === task.step);
  const ran = (step) => runsOf(step.id).length > 0;
  // The latest step that ran after the current one: the task came back from it.
  const back = at >= 0 && !done ? steps.slice(at + 1).filter(ran).map((step) => [step.id, runsOf(step.id).at(-1)]).sort((a, b) => String(a[1].started).localeCompare(String(b[1].started))).at(-1)?.[0] : null;
  const rungs = steps.map((step, index) => {
    const runs = runsOf(step.id);
    const base = { id: step.id, title: step.id, facts: runFacts(runs, now), note: null, lock: step.kind === "irreversible", current: false };
    if (index === at) {
      const [state, word] = hereState(task);
      return { ...base, state, word, current: true, note: back ? `Back from ${back}` : null };
    }
    if (at < 0) return { ...base, state: ran(step) ? "done" : "next", word: ran(step) ? WORDS.done : WORDS.next };
    if (index < at) return ran(step) || step.decides === "human" ? { ...base, state: "done", word: WORDS.done } : { ...base, state: "skipped", word: WORDS.skipped };
    return ran(step) ? { ...base, state: "next", word: "Runs again" } : { ...base, state: "next", word: WORDS.next };
  });
  return { rungs, at: Math.min(at, rungs.length) };
}

// A runbook step's status, as runbooks.js names it, to the rung state it draws.
function bookState(status) {
  if (status === "merged" || status === "done") return "done";
  if (status === "dropped") return "dropped";
  if (status.startsWith("ready to ")) return "yours";
  if (status === "CI running" || status === "in progress") return "running";
  if (status === "changes requested" || status.startsWith("waits on ")) return "waiting";
  if (status === "failed" || status.endsWith(" failing")) return "stopped";
  return "next";
}

/** A runbook step's rung state and word: its status, as the row showed it, in words. */
export function bookRung(status) {
  return { state: bookState(status), word: status.charAt(0).toUpperCase() + status.slice(1) };
}

const PHRASE = { running: "is running", yours: "is your turn", stopped: "has stopped", held: "is held", waiting: "is waiting", next: "is next", skipped: "was skipped", dropped: "was dropped" };

/**
 * "1 of 3 steps done, step 2 has stopped": the rungs done, then the first that is not, in its
 * state's phrase, or its own word for a state with none, as "was running, 2 h ago". Rungs with
 * `counted: false`, such as a closed runbook step, count for neither.
 */
export function ladderWords(rungs) {
  const counted = rungs.filter((rung) => rung.counted !== false);
  const done = counted.filter((rung) => rung.state === "done").length;
  const first = counted.findIndex((rung) => !["done", "skipped", "dropped"].includes(rung.state));
  const head = counted.length && done === counted.length ? `All ${done} steps done` : `${done} of ${counted.length} ${counted.length === 1 ? "step" : "steps"} done`;
  return { done, total: counted.length, words: first < 0 ? head : `${head}, step ${rungs.indexOf(counted[first]) + 1} ${PHRASE[counted[first].state] ?? counted[first].word}` };
}
