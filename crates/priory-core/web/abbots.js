// The abbot panel's view model (DESIGN.md, Abbot panel): its view, kept per browser, the header's
// count, each automation's line, and the conversation built from its items.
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
 * The abbot's items as messages, oldest first: what each open item asks, and how each closed
 * one ended. Its replies of its own come with a later slice.
 */
export function conversation(panel) {
  const asked = (panel.needs ?? []).map((item) => ({ id: `n${item.id}-${item.kind}`, at: item.since, text: item.what || "", task: item.task, open: true }));
  const closed = (panel.closed ?? []).map((task) => ({ id: `c${task.id}`, at: task.since, text: task.tldr || task.title || task.key, task: task.id, state: task.state }));
  return [...asked, ...closed].sort((a, b) => String(a.at).localeCompare(String(b.at)));
}
