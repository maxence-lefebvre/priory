// The web Tasks panel's pure parts: its saved views and facets. No drawing, no IO.

const ENDED = ["done", "failed", "dropped"];

export const TASK_VIEWS = ["active", "changed", "blocked", "ended"];

// Newest `since` first: when a task last changed state, or when another runner claimed it.
const newest = (list) => list.sort((a, b) => String(b.since ?? "").localeCompare(String(a.since ?? "")));

/**
 * `/api/tasks` as each saved view lists it, newest change first: Changed by when the task changed
 * since the person looked, every other view by when it last changed state. @param {any[]} tasks
 */
export function taskViews(tasks) {
  return {
    active: newest(tasks.filter((task) => !ENDED.includes(task.state))),
    changed: tasks.filter((task) => task.changed).sort((a, b) => Date.parse(b.changed) - Date.parse(a.changed)),
    blocked: newest(tasks.filter((task) => task.state === "blocked")),
    ended: newest(tasks.filter((task) => ENDED.includes(task.state))),
  };
}

/**
 * Running now: each live run of `/api/runs` whose task `tasks` holds, newest first, as { run, task }.
 * `tasks` is the listing after its facets and search, so they keep or drop the run with its task.
 * Another runner's run has no task id here, so it finds its task by its runner and key.
 * @param {any[]} tasks @param {any[]} runs
 */
export function runningNow(tasks, runs) {
  const byId = new Map(tasks.filter((task) => task.id != null).map((task) => [task.id, task]));
  const byRunner = new Map(tasks.filter((task) => task.id == null && task.runner).map((task) => [`${task.runner}\n${task.key}`, task]));
  const taskOf = (run) => (run.task != null ? byId.get(run.task) : byRunner.get(`${run.runner}\n${run.key}`));
  return runs.filter((run) => !run.ended && taskOf(run)).map((run) => ({ run, task: taskOf(run) }));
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

/**
 * Where another runner's task runs, from its claim: "On runner a, last seen 12 min ago", or null for
 * a task of this runner, which has an id. `ago` turns a time into "12 min ago".
 * @param {any} task @param {(iso: string) => string} ago
 */
export function elsewhere(task, ago) {
  if (task.id != null || !task.runner) return null;
  return `On runner ${task.runner}, ${task.last_seen ? `last seen ${ago(task.last_seen)}` : "never seen alive"}`;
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
  return task.hold === "kept" ? ["resume", "cancel", "release"] : ["cancel"];
}

/** Another runner's task's id in `/api/tasks/{id}/{act}`: its runner and key, percent-encoded. @param {any} task */
export const remoteId = (task) => `${task.runner}:${encodeURIComponent(task.key)}`;

/**
 * Where a row of task `id` and `key` opens: its own page, by its number here or by `runner` and key
 * for another runner's task, else the Tasks list searched for its key.
 * @param {number | null | undefined} id @param {string} key @param {string | null} [runner]
 */
export function taskHref(id, key, runner) {
  if (id != null) return `/tasks/${id}`;
  return runner ? `/tasks/${remoteId({ runner, key })}` : `/tasks?q=${encodeURIComponent(taskLabel(key))}`;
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
  return { text: `Sent to ${task.runner}: ${what}`, tone: "action" };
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

/**
 * A list's rows the server left out: `counted` in its view's count, only without a filter since
 * the server does not count them per facet, and `unloaded`, which loads them in the view that
 * shows history. @param {{ view: string, history: string, older: number | undefined, picked: boolean }} list
 */
export const olderPart = ({ view, history, older = 0, picked }) => ({ counted: picked ? 0 : older, unloaded: view === history ? older : 0 });

const TRIAGE_WORDS = { "nothing-to-do": "nothing to do", "persons-call": "your call" };

/** A feedback item's class as the task page words it. */
export const triageWords = (triage) => TRIAGE_WORDS[triage] || triage;

/** A task's workflow and step as a row shows them: the step once when it is the workflow's name. @param {any} task */
export const workStep = (task) => [task.workflow, task.step !== task.workflow && task.step].filter(Boolean).join(", ");
