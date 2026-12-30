// The tasks' pure parts, as Work and History list them: their views, facets and search. No drawing, no IO.

import { openPulls } from "./rebase.js";

const ENDED = ["done", "failed", "dropped"];

// Newest `since` first: when a task last changed state, or when another runner claimed it.
const newest = (list) => list.sort((a, b) => String(b.since ?? "").localeCompare(String(a.since ?? "")));

/**
 * `/api/tasks` as each saved view lists it, newest change of state first. @param {any[]} tasks
 */
export function taskViews(tasks) {
  return {
    active: newest(tasks.filter((task) => !ENDED.includes(task.state))),
    blocked: newest(tasks.filter((task) => task.state === "blocked")),
    ended: newest(tasks.filter((task) => ENDED.includes(task.state))),
  };
}

/** A task's name in the views: its key without the source, `linear:ENG-245` as "ENG-245". @param {string | null | undefined} key */
export const taskLabel = (key) => String(key ?? "").replace(/^(linear|github|slack|cli):/, "");

/**
 * A key's parts as the views draw it: the scheme, a tracker's team or a repository, and a trailing
 * date are quiet, so the name stands out. `schedule:cleanup@2026-12-25T01:00:00Z` gives three parts.
 * @param {string | null | undefined} key @returns {{ text: string, quiet: boolean }[]}
 */
export function keyParts(key) {
  const [, scheme = "", name = "", date = ""] = taskLabel(key).match(/^([a-z][\w-]*:)?(.*?)(@\d{4}-\d\d-\d\dT[\d:.]+Z?)?$/s) ?? [];
  const [, team = "", rest = name] = name.match(/^([A-Z][A-Z0-9]*-|[^\s#]+#)(\d+)$/) ?? [];
  return [[scheme, true], [team, true], [rest, false], [date, true]].filter(([text]) => text).map(([text, quiet]) => ({ text, quiet }));
}

// The places of `wanted`'s letters in `haystack`, each the first after the one before, from `start`.
function inOrder(wanted, haystack, start) {
  const found = [];
  for (const letter of wanted) {
    const at = haystack.indexOf(letter, found.length ? found.at(-1) + 1 : start);
    if (at < 0) return null;
    found.push(at);
  }
  return found;
}

/**
 * Where `query`'s letters sit in `text`, in order and in any case, its spaces aside: the first of
 * the tightest runs of them. Null when they are not all there.
 * @param {string} query @param {string | null | undefined} text @returns {number[] | null}
 */
export function hits(query, text) {
  const wanted = query.replace(/\s+/g, "").toLowerCase();
  const haystack = String(text ?? "").toLowerCase();
  if (!wanted) return [];
  let best = null;
  for (let start = haystack.indexOf(wanted[0]); start >= 0; start = haystack.indexOf(wanted[0], start + 1)) {
    const found = inOrder(wanted, haystack, start);
    if (!found) break;
    if (!best || found.at(-1) - found[0] < best.at(-1) - best[0]) best = found;
  }
  return best;
}

/** What a search reads of a task: what its row shows. @param {any} task */
const searchedText = (task) => [taskLabel(task.key), task.title || task.tldr, task.lane, task.workflow, task.step];

/** The tasks with `query` in their key, title, lane, workflow or step, in their order. @param {any[]} tasks @param {string} query */
export const searched = (tasks, query) => (query ? tasks.filter((task) => searchedText(task).some((text) => hits(query, text))) : tasks);

/**
 * What a Runner cell adds to another runner's name when it says something: "last seen 2 h ago" for a
 * runner quiet over 10 minutes, "never seen alive", else null. @param {any} task
 * @param {(iso: string) => string} ago
 */
export function staleSeen(task, ago, now = Date.now()) {
  if (task.id != null || !task.runner) return null;
  if (!task.last_seen) return "never seen alive";
  return now - Date.parse(task.last_seen) > 10 * 60000 ? `last seen ${ago(task.last_seen)}` : null;
}

/**
 * The actions another runner's task offers, by its hold, since its state stays on its runner: a
 * kept task also takes Say. Its runner refuses what does not fit. @param {any} task @returns {string[]}
 */
export function remoteActs(task) {
  if (task.id != null || !task.runner || task.hold === "ended" || ENDED.includes(task.state)) return [];
  if (task.hold !== "kept") return ["cancel"];
  // Its runner resumes only a blocked task and refuses any other, so a page offers Resume only then.
  return task.state && task.state !== "blocked" ? ["cancel", "release"] : ["resume", "cancel", "release"];
}

/** Another runner's task's id in `/api/tasks/{id}/{act}`: its runner and key, percent-encoded. @param {any} task */
export const remoteId = (task) => `${task.runner}:${encodeURIComponent(task.key)}`;

/**
 * The id of the say field a task's page draws, or null when it draws none: none while its runner refuses
 * every say there (`say_refusal`), a done task's only while a pull request is open, since a say reopens it
 * there, and another runner's only while it is kept. @param {any} task
 */
export const sayId = (task) => (task.say_refusal ? null : task.id == null ? (task.hold === "kept" ? remoteId(task) : null)
  : !ENDED.includes(task.state) || (task.state === "done" && openPulls(task).length) ? task.id : null);

/**
 * Where a row of task `id` and `key` opens: its own page, by its number here or by `runner` and key
 * for another runner's task, else Work searched for its key.
 * @param {number | null | undefined} id @param {string} key @param {string | null} [runner]
 */
export function taskHref(id, key, runner) {
  if (id != null) return `/tasks/${id}`;
  return runner ? `/tasks/${remoteId({ runner, key })}` : `/work?q=${encodeURIComponent(taskLabel(key))}`;
}

/** A React key for a task row of this runner or another. @param {any} task */
export const rowKey = (task) => task.id ?? remoteId(task);

/** A React key for a run row of this runner or another. @param {any} run */
export const runKey = (run) => (run.runner && run.task == null ? `${run.runner}:${run.run}` : run.run);

/**
 * What became of the newest action sent to another runner's task: pending, refused with why, or
 * applied, else null. @param {any} task @returns {{ text: string, tone: "action" | "warn" | "quiet" } | null}
 */
export function remoteSent(task) {
  const last = task.id == null ? task.submissions?.at(-1) : null;
  if (!last) return null;
  const what = last.act === "say" ? `say “${last.text}”` : last.act;
  if (last.outcome === "refused") return { text: `${task.runner} refused ${what}: ${last.why}`, tone: "warn" };
  if (last.outcome) return { text: `${task.runner} applied ${what}`, tone: "quiet" };
  return { text: `On its way to ${task.runner}: ${what}`, tone: "action" };
}

// How long a runner may be quiet before its tasks count as away: alive messages come once a minute.
const AWAY_MS = 3 * 60 * 1000;

/** When another runner last sent anything of its task: its detail's read or its post, else null. @param {any} task */
export const sentAt = (task) => [task.detail?.read, task.posted].filter(Boolean).sort().at(-1) ?? null;

/** Whether another runner's task's runner is away: quiet past 3 minutes, or never seen alive. @param {any} task */
export const ownerAway = (task, now = Date.now()) => task.id == null && Boolean(task.runner) && (!task.last_seen || now - Date.parse(task.last_seen) > AWAY_MS);

/** The time a page reads a task's ages at: when an away runner last sent it, so no age grows past what is known. @param {any} task */
export function clockOf(task, now = Date.now()) {
  const sent = ownerAway(task, now) ? sentAt(task) : null;
  return sent ? Math.min(now, Date.parse(sent)) : now;
}

/**
 * The note under another runner's task's acts, or null when none was sent: that an away runner
 * applies the act still on its way once back, else what became of it, refused or applied.
 * @param {any} task @param {(iso: string) => string} age @returns {{ text: string, tone: "action" | "warn" | "quiet" } | null}
 */
export function remoteNote(task, age, now = Date.now()) {
  if (task.id != null) return null;
  const last = task.submissions?.at(-1);
  // Only an act still on its way waits for an away runner: a refused or applied one says what became of it.
  if (last && !last.outcome && ownerAway(task, now)) return { text: `${task.runner} has been away${task.last_seen ? ` for ${age(task.last_seen)}` : ""}. It applies this when it is back`, tone: "quiet" };
  return remoteSent(task);
}

/**
 * Each facet's key, label and a task's values, as the Asks list's facets. A task with no lane, or
 * another runner's task with no workflow, shows under `none`. @type {[string, string, (task: any) => string[]][]}
 */
export const TASK_FACETS = [
  ["state", "State", (task) => [task.state ?? "elsewhere"]],
  ["lane", "Lane", (task) => [task.lane ?? "none"]],
  ["workflow", "Workflow", (task) => [task.workflow ?? "none"]],
];

/**
 * The task facets, with a Runner facet in a factory of several runners, where every task names one.
 * Like the Asks list's, it has no order and names this runner "<name> (here)". @param {any[]} tasks
 * @returns {any[]}
 */
export function taskFacets(tasks) {
  if (!tasks.some((task) => task.runner)) return TASK_FACETS;
  const named = (name) => (tasks.some((task) => task.runner === name && task.id != null) ? `${name} (here)` : name);
  return [...TASK_FACETS, ["runner", "Runner", (task) => [task.runner ?? "none"], null, named]];
}

/**
 * The items every picked facet value matches. @template T @param {T[]} items
 * @param {Map<string, string>} picks @param {[string, string, (item: T) => string[]][]} facets
 */
export const filtered = (items, picks, facets = /** @type {any} */ (TASK_FACETS)) =>
  items.filter((item) => facets.every(([key, , values]) => !picks.has(key) || values(item).includes(/** @type {string} */ (picks.get(key)))));

const TRIAGE_WORDS = { "nothing-to-do": "nothing to do", "persons-call": "your call" };

/** A feedback item's class as the task page words it. */
export const triageWords = (triage) => TRIAGE_WORDS[triage] || triage;

/** A task's workflow and step as a row shows them: the step once when it is the workflow's name. @param {any} task */
/** Whether a task stopped: blocked, which Resume makes ready, or failed, which Revive starts again. */
export const isStopped = (task) => task.state === "blocked" || task.state === "failed";
/** The word a task's state line says: "Stopped" for a stopped task, as Work's card names it. */
export const stateWord = (task) => (isStopped(task) ? "Stopped" : task.state ?? task.hold);
/** When a stopped task stopped, the one age its card, its reader and its page show. */
export const stoppedSince = (task) => task.turn?.since ?? task.since ?? null;

export const workStep = (task) => [task.workflow, task.step !== task.workflow && task.step].filter(Boolean).join(", ");
