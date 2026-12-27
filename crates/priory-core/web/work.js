// Work's pure parts (DESIGN.md, Work): every active task once, by machine on the floor or by whose
// turn, the queue's order, the runs gone quiet, and the move a drop or a key sends. No drawing, no IO.
import { searchOf } from "./frame.js";
import { remoteId, rowKey, taskViews } from "./tasks.js";

// The views, and where an older address's view lands: By machine became the floor's bands, and the Lane facet replaced By lane.
const VIEWS = { floor: "floor", turn: "turn", machine: "floor", lane: "turn" };
/** The groups by turn, in drawing order: the address's `group`, and its title. */
export const GROUPS = [["agents", "With agents"], ["room", "Waiting for room"], ["world", "Waiting on the world"], ["you", "Waits on you"]];
const OF_PARTY = { you: "you", agent: "agents", room: "room", world: "world" };
// A server from before `turn` says no party: its state gives the group.
const OF_STATE = { running: "agents", queued: "room", ready: "room" };
/** The group of a task: the queue's while it holds a place there, whatever its turn, else its turn's party. */
const groupOf = (task) => (queued(task) ? "room" : task.turn ? OF_PARTY[task.turn.party] ?? "you" : OF_STATE[task.state] ?? "you");

// A turn that comes from the task's own ask, which a pause leaves in front of it.
export const ownAsk = (task) => task.turn?.on?.kind === "ask" && (task.turn.on.task == null || task.turn.on.task === task.id);

/**
 * What holds the whole queue, as a pause or a spend cap does: the turn every queued row shares when
 * none of them waits for room, else null. A row that waits on its own ask keeps its sentence and
 * leaves the head to the others.
 */
export function queueHeld(rows) {
  const turns = rows.filter((row) => queued(row.task) && !ownAsk(row.task)).map((row) => row.task.turn);
  const [turn] = turns;
  return turn && turn.party !== "room" && turns.every((each) => each?.party === turn.party && each.why === turn.why) ? turn : null;
}

/** `[health] stalled`'s default: a run quiet for less never counts as quiet too long. */
const STALLED_MS = 600000;
/** How long a live run has been silent, once that passes twice its step's usual time and STALLED_MS, else 0. */
export function quietFor(run, now = Date.now()) {
  if (!run?.usual_ms) return 0;
  const quiet = now - Date.parse(run.signaled ?? run.started);
  return quiet > Math.max(2 * run.usual_ms, STALLED_MS) ? quiet : 0;
}

/** A span as the rows say it: "6 min", "2 h". */
export const span = (ms) => {
  const minutes = Math.max(1, Math.round(ms / 60000));
  return minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h`;
};


/** A task in the queue's start order, which a person can move: this machine's queued or ready task. */
const queued = (task) => task.id != null && task.position != null;

/**
 * Every active task of `/api/tasks` once, as { task, run, quiet }: its live run of `/api/runs?live=1`
 * and how long that run has been quiet, newest change first.
 */
export function workRows(tasks, runs = [], now = Date.now()) {
  const live = new Map(runs.map((run) => [run.task ?? remoteId(run), run]));
  return taskViews(tasks).active.map((task) => {
    const run = live.get(rowKey(task)) ?? null;
    return { task, run, quiet: quietFor(run, now) };
  });
}

/**
 * The rows by turn. Agents put the quietest run first. Room keeps the start order: by band in the
 * factory's order, then by place, then the room tasks outside the queue.
 */
export function byTurn(rows, bands = []) {
  const groups = Object.fromEntries(GROUPS.map(([name]) => [name, []]));
  for (const row of rows) groups[groupOf(row.task)].push(row);
  groups.agents.sort((a, b) => b.quiet - a.quiet);
  const band = (task) => (queued(task) ? (bands.includes(task.band) ? bands.indexOf(task.band) : bands.length) : bands.length + 1);
  groups.room.sort((a, b) => band(a.task) - band(b.task) || (queued(a.task) ? a.task.position - b.task.position : 0));
  return groups;
}

/** The room group as its bands, each { band, rows }, then the room tasks outside the queue under a null band. */
export function roomBands(rows) {
  const groups = [];
  for (const row of rows) {
    const band = queued(row.task) ? row.task.band : null;
    if (!groups.length || groups.at(-1).band !== band) groups.push({ band, rows: [] });
    groups.at(-1).rows.push(row);
  }
  return groups;
}

/**
 * The machines of the rows: each runner with its rows, this machine first, then by name, and last
 * the requests no runner accepts yet, under null. A factory of one runner names none: "".
 * `silent` is the time since another runner was last seen, once it passed 10 minutes or its lease
 * lapsed, else 0; `never` when it was never seen alive.
 */
export function byMachine(rows, unheard = [], now = Date.now()) {
  const found = new Map();
  const of = (name) => found.get(name) ?? found.set(name, { name, here: false, seen: null, rows: [] }).get(name);
  for (const row of rows) {
    const { task } = row;
    const machine = of(task.runner ?? (task.id == null ? null : ""));
    machine.rows.push(row);
    if (task.id != null) machine.here = true;
    else if (task.last_seen && task.last_seen > (machine.seen ?? "")) machine.seen = task.last_seen;
  }
  for (const name of unheard) of(name);
  const rank = (machine) => (machine.name === null ? 2 : machine.here ? 0 : 1);
  return [...found.values()].map((machine) => {
    const quiet = machine.seen ? now - Date.parse(machine.seen) : Infinity;
    const silent = machine.here || machine.name === null || (quiet <= STALLED_MS && !unheard.includes(machine.name)) ? 0 : quiet;
    return { ...machine, silent, never: silent === Infinity };
  }).sort((a, b) => rank(a) - rank(b) || String(a.name).localeCompare(String(b.name)));
}

/**
 * The `POST /api/tasks/{id}/move` body that puts task `id` at `index` of band `band`'s rows, from
 * band `from`, as a drop does; null when it lands where it was.
 * @param {any[]} rows the band's rows as the page drew them @param {number} id
 * @param {string} band @param {number} index @param {string} from @param {number} revision
 */
export function dropMove(rows, id, band, index, from, revision) {
  const others = rows.map((row) => row.task).filter((task) => task.id !== id);
  const at = rows.findIndex((row) => row.task.id === id);
  if (band === from && at === index) return null;
  const place = index < others.length ? { before: others[index].id } : others.length ? { after: others.at(-1).id } : {};
  return { revision, ...place, ...(band === from ? {} : { band }) };
}

/** The body Alt+Up (-1) or Alt+Down (1) sends for a row between tasks `above` and `below` of its band; null at the band's end. */
export function stepMove(above, below, step, revision) {
  const next = step < 0 ? above : step > 0 ? below : null;
  return next == null ? null : { revision, [step < 0 ? "before" : "after"]: next };
}

/** The task whose reader takes the focus once it draws, as a card opened from the keyboard asks. */
export const reader = { focus: null };

/**
 * What the address asks of Work: its view, the floor by default and By turn for a `group` to open
 * at, the task in the reader, the search, and the machine a phone shows.
 */
export function workAt(href) {
  const query = new URLSearchParams(searchOf(href));
  // A group By turn no longer has, such as the runbooks of older links, opens the floor.
  const group = GROUPS.some(([id]) => id === query.get("group")) ? query.get("group") : null;
  const view = VIEWS[query.get("view")] ?? (group ? "turn" : "floor");
  return { view, group, task: query.get("task"), q: query.get("q") ?? "", machine: query.get("machine") };
}

/** `href` with `name` set to `value`, or left out for null, every other part kept. */
export function withParam(href, name, value) {
  const [path] = href.split(/[?#]/);
  const query = new URLSearchParams(searchOf(href));
  if (value == null) query.delete(name);
  else query.set(name, value);
  const text = query.toString();
  return `${path}${text ? `?${text}` : ""}`;
}

/** The reader's task id in the address: its number here, or `<runner>:<key>`; none for a request no runner accepts yet. */
export const paneId = (task) => (task.id != null ? String(task.id) : task.runner ? remoteId(task) : undefined);
