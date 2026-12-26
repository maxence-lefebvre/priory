// The web Queue panel's pure parts: its sections, its bands, its empty texts and the Move menu. No drawing.

/** The Queue's collapsible sections, in drawing order. `?view=` names one, as the saved views did. */
export const QUEUE_SECTIONS = ["running", "waiting", "up_next", "held", "ended"];
const CLOSED = "priory.queue.closed";

/** The sections this browser closed; Last day until a person opens it. Storage may be missing or throw. @param {Storage | undefined} storage */
export function closedSections(storage) {
  try {
    const kept = JSON.parse(storage?.getItem(CLOSED) ?? "null");
    if (Array.isArray(kept)) return new Set(kept.filter((name) => QUEUE_SECTIONS.includes(name)));
  } catch {
    // A private window or blocked storage keeps the defaults.
  }
  return new Set(["ended"]);
}

/** Keeps the closed sections in this browser, when it allows. @param {Storage | undefined} storage @param {Set<string>} closed */
export function keepClosed(storage, closed) {
  try {
    storage?.setItem(CLOSED, JSON.stringify([...closed]));
  } catch {
    // The page still draws them closed until it reloads.
  }
}

/** `/api/queue`'s queued and ready tasks by band, in the factory's band order, each in admission order. @param {any} queue */
export function queueBands(queue) {
  const waiting = queue.waiting.filter((/** @type {any} */ task) => ["queued", "ready"].includes(task.state));
  const order = [...queue.bands, ...new Set(waiting.map((/** @type {any} */ task) => task.band).filter((/** @type {any} */ band) => !queue.bands.includes(band)))];
  return order.map((band) => ({ band, tasks: waiting.filter((/** @type {any} */ task) => task.band === band) })).filter((group) => group.tasks.length);
}

const names = (list) => (list.length < 2 ? list.join("") : `${list.slice(0, -1).join(", ")} and ${list.at(-1)}`);

const ON = { you: "on you", world: "on the world", room: "for room", agent: "on an agent" };

/** A sentence on the held and asleep tasks of `/api/queue` by whose turn each is, or "". @param {any} queue */
function heldOrAsleep(queue) {
  const tasks = [...queue.waiting.filter((/** @type {any} */ task) => task.state === "held"), ...(queue.asleep ?? [])];
  if (!tasks.length) return "";
  const counts = new Map();
  // A server from before `turn` says nothing of whose turn.
  for (const task of tasks) {
    const on = ON[task.turn?.party] ?? "on a person or a condition";
    counts.set(on, (counts.get(on) ?? 0) + 1);
  }
  return `${tasks.length} held or asleep ${tasks.length === 1 ? "task waits" : "tasks wait"}: ${[...counts].map(([on, count]) => `${count} ${on}`).join(", ")}.`;
}

/**
 * The Running section's text when no run is live. A runner speaks for itself, a view-only machine
 * for the runners it hears from. Only when every runner is heard from and no task runs, is blocked,
 * waits or is held is the factory idle. A daemon from before `view_only` and `unheard` reads as a runner. @param {any} queue
 */
export function idleText(queue) {
  const where = queue.view_only ? "on any runner" : "on this runner";
  const unheard = queue.unheard ?? [];
  if (queueBands(queue).length) return `No task runs ${where} now. The first waiting task starts when a runner has room.`;
  if (unheard.length) return `No task runs ${where} now. This machine has not heard from ${names(unheard)} lately, so ${unheard.length === 1 ? "it" : "they"} may still run tasks.`;
  // A task runs with no live run at a script or gate step, and a blocked task waits for its answer.
  const { running = 0, blocked = 0 } = queue.busy ?? {};
  if (running || blocked) return `No agent runs ${where} now, but the factory is not idle: ${running} running at a step with no agent, ${blocked} blocked.`;
  const waits = heldOrAsleep(queue);
  if (waits) return `No task runs ${where} now. ${waits}`;
  return "The factory is idle: no task runs or waits. Add a task, or wait for the next schedule below.";
}

/** The Waiting section's text when no task waits for room, counting the held and asleep ones. @param {any} queue */
export function noneWaitText(queue) {
  const waits = heldOrAsleep(queue);
  if (waits) return `No task waits for room. ${waits}`;
  return "Nothing waits. A new task starts as soon as a runner has room.";
}

/**
 * A capped lane of `/api/queue`'s `lanes`: its live runs against the cap in force now, then the
 * cap and its window, as `priory queue` prints it. @param {any} lane
 */
export function laneCap(lane) {
  const now = lane.cap === null ? `${lane.running} running, no cap now` : `${lane.running} of ${lane.cap} running`;
  const outside = lane.max_running_outside === null ? "no cap outside" : `${lane.max_running_outside} outside`;
  const cap = lane.window === null ? `max_running ${lane.max_running}` : `max_running ${lane.max_running} ${lane.window}, ${outside}`;
  return { lane: lane.lane, now, cap, full: lane.cap !== null && lane.running >= lane.cap };
}

/**
 * The Move menu of a waiting task: To the top, Up one and Down one within its band, then To band
 * for each other band of the factory, each with its `POST /api/tasks/{id}/move` body.
 * @param {any} task @param {{ band: string, tasks: any[] }[]} bands @param {string[]} factoryBands @param {number} revision
 */
export function moveOptions(task, bands, factoryBands, revision) {
  const tasks = bands.find((group) => group.band === task.band)?.tasks ?? [];
  const at = tasks.indexOf(task);
  return [
    ...(at > 0 ? [{ label: "To the top", body: { revision, top: true } }, { label: "Up one", body: { revision, before: tasks[at - 1].id } }] : []),
    ...(at >= 0 && at < tasks.length - 1 ? [{ label: "Down one", body: { revision, after: tasks[at + 1].id } }] : []),
    ...factoryBands.filter((band) => band !== task.band).map((band) => ({ label: `To band ${band}`, body: { revision, band } })),
  ];
}
