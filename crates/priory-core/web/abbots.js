// The abbot panel's view model (DESIGN.md, Abbot panel): its view, kept per browser, the header's
// count, each automation's line, and the conversation built from its journal notes and asks.
import { clock, today } from "./times.js";

const KEY = "priory.abbot.view";
export const VIEWS = [["control", "Control room"], ["conversation", "Conversation"]];

/** The view this browser last picked, the control room by default. */
export function keptView() {
  try {
    return localStorage.getItem(KEY) === "conversation" ? "conversation" : "control";
  } catch {
    return "control";
  }
}

export function keepView(view) {
  try {
    localStorage.setItem(KEY, view);
  } catch {
    // A private window may refuse; the view then lasts as long as the page.
  }
}

export const needsLine = (count) => (count ? `${count} needs you` : "Nothing needs you");

/** "16:00" today, else "Mon 09:00". */
export function nextLabel(iso) {
  if (!iso) return null;
  return today(iso) ? clock(iso) : `${new Date(iso).toLocaleDateString("en", { weekday: "short" })} ${clock(iso)}`;
}

/** What an automation's row says after its name: when it fires, and whether it waits. */
export function automationLine(automation) {
  const held = automation.paused ? "Paused with the factory." : automation.held ? "Holds each task it starts." : "";
  return [automation.when, held].filter(Boolean).join(". ");
}

/**
 * The exchange, oldest first: the notes its wakes wrote to its journal, the `said` entries, and
 * what each open item asks. The person's own messages join it when the abbot can be messaged.
 */
export function conversation(panel, said) {
  const notes = said.map((entry) => ({ id: entry.id, at: entry.written, text: String(entry.body ?? ""), task: entry.task_id }));
  const asked = (panel.needs ?? []).map((item) => ({ id: `n${item.id}-${item.kind}`, at: item.since, text: item.what || "", task: item.task, open: true }));
  return [...notes, ...asked].sort((a, b) => String(a.at).localeCompare(String(b.at)));
}

/**
 * The abbots in the order the person saved: the ids it lists first, in its order, then the
 * abbots it does not list, in factory order. An id no abbot has is dropped.
 */
export function sortAbbots(abbots, order = []) {
  const at = new Map();
  for (const id of order) if (!at.has(id)) at.set(id, at.size);
  const listed = abbots.filter((abbot) => at.has(abbot.id)).sort((a, b) => at.get(a.id) - at.get(b.id));
  return [...listed, ...abbots.filter((abbot) => !at.has(abbot.id))];
}

/** `ids` with the one at `from` moved to `to`, both indexes into the result's places. */
export function moveId(ids, from, to) {
  const moved = [...ids];
  const [id] = moved.splice(from, 1);
  moved.splice(Math.max(0, Math.min(to, moved.length)), 0, id);
  return moved;
}

/** What a screen reader hears once an abbot moved to place `index`. */
export const movedLine = (name, index, count) => `${name} moved to position ${index + 1} of ${count}.`;

/** -1 for Alt+Up, 1 for Alt+Down, else 0: plain arrows keep moving the focus. */
export const stepOf = (event) => (!event.altKey || event.ctrlKey || event.metaKey || event.shiftKey ? 0 : event.key === "ArrowUp" ? -1 : event.key === "ArrowDown" ? 1 : 0);

/** How far a press moves before it counts as a move, in px. */
export const SLOP = 4;

/**
 * A press on a rail abbot after `event` ("hold", "move" by `distance` px from where it went down, or
 * "up"): `pressed`, `armed` once held, `lifted` once armed and moved, null once it moved too soon,
 * and `click` or `drop` on release.
 */
export function pressPhase(phase, event, distance = 0) {
  if (event === "up") return phase === "lifted" ? "drop" : "click";
  if (event === "hold") return phase === "pressed" ? "armed" : phase;
  if (phase === "lifted" || distance <= SLOP) return phase;
  return phase === "armed" ? "lifted" : null;
}
