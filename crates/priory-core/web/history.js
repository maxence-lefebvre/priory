// History's pure parts (DESIGN.md, History): its address, the time it counts from, and its groups.
import { taskHref } from "./tasks.js";
import { clock, date } from "./times.js";

export const KINDS = ["report", "answered", "snoozed", "asks", "ended", "unrouted"];
export const LENSES = ["costs", "attention"];
export const RANGES = ["looked", "today", "week"];

/** What `/history?...` shows: a filter, a lens, a report, and the range the feed counts from. */
export function historyAt(search) {
  const query = new URLSearchParams(search);
  const pick = (name, list) => (list.includes(query.get(name)) ? query.get(name) : null);
  return { kind: pick("kind", KINDS), lens: pick("lens", LENSES), report: query.get("report") || null, range: pick("range", RANGES) ?? "looked" };
}

// The visit as the app found it, before the Desk moves it, so "Since I looked" keeps its line.
let found;
/** Keeps the first `last_visit` a listing gives, once. */
export const keepVisit = (visit) => {
  if (found === undefined && visit !== undefined) found = visit;
};
/** Leaving History lets the next listing give the visit again. */
export const forgetVisit = () => {
  found = undefined;
};

/** The time the feed counts from, or null for the server's: the visit, else a day ago. */
export function sinceOf(range, now) {
  if (range === "looked") return found ?? null;
  const day = new Date(now);
  day.setHours(0, 0, 0, 0);
  if (range === "week") day.setDate(day.getDate() - ((day.getDay() + 6) % 7));
  return day.toISOString();
}

const ANSWERS = ["autopilot", "auto", "lead"];
const GROUPS = [["failed", "Went wrong"], ["answers", "Answered for you"], ["merge", "Landed"], ["notes", "Reports and journals"]];
const groupOf = (item) => (ANSWERS.includes(item.kind) ? "answers" : ["failed", "merge"].includes(item.kind) ? item.kind : "notes");

/** Who answered for the person, as the double chevron names it. */
export const answerer = (item) => ({ autopilot: "autopilot", auto: "its auto level" }[item.kind] ?? "a lead");

/** One feed item of each report `/api/reports` lists, written at or after `since`. */
export const reportItems = (reports, since) => (reports ?? [])
  .filter((report) => !since || Date.parse(report.put) >= Date.parse(since))
  .map((report) => ({ kind: "dossier", at: report.put, line: report.greeting, date: report.date, task: report.task, key: report.key, runner: report.runner }));

/** An item's identity, which stays the same from one read to the next. */
export const itemKey = (item) => `${item.kind} ${item.ask ?? item.report ?? item.entry ?? item.pull_request ?? item.task} ${item.kind === "failed" ? "" : item.at}`;

const newest = (a, b) => Date.parse(b.at) - Date.parse(a.at);

/**
 * The feed: the items at or after `boundary` by group, in the groups' order, then the older ones
 * newest first, so a page loaded later adds rows under what the person reads and never among them.
 */
export function feed(items, boundary) {
  const recent = (item) => boundary == null || Date.parse(item.at) >= Date.parse(boundary);
  const groups = GROUPS.map(([id, title]) => ({ id, title, items: items.filter((item) => recent(item) && groupOf(item) === id).sort(newest) }))
    .filter((group) => group.items.length);
  return { groups, older: items.filter((item) => !recent(item)).sort(newest) };
}

/** A group's note: how many rows, and for the answers who gave them. */
export function groupNote(group) {
  if (group.id !== "answers") return String(group.items.length);
  const by = new Map();
  for (const item of group.items) by.set(answerer(item), (by.get(answerer(item)) ?? 0) + 1);
  return [...by].map(([who, count]) => `${count} by ${who}`).join(", ");
}

/** The head's counts over the loaded items, with "+" while older pages wait. */
export function tally(items, more) {
  const plus = more ? "+" : "";
  const count = (test) => `${items.filter(test).length}${plus}`;
  return [[count((item) => item.kind === "merge"), "merged"], [count((item) => ANSWERS.includes(item.kind)), "answered for you"], [count((item) => item.kind === "failed"), "failed"]];
}

/** "Since 22:40 last night" and "9 h 20 min.", for the time the feed counts from. */
export function sinceWords(since, now) {
  const at = new Date(since);
  const days = Math.round((new Date(now).setHours(0, 0, 0, 0) - new Date(since).setHours(0, 0, 0, 0)) / 86400000);
  const when = days > 1 ? date(since) : `${clock(since)}${days ? (at.getHours() >= 18 ? " last night" : " yesterday") : ""}`;
  const minutes = Math.max(0, Math.floor((now - at) / 60000));
  const hours = Math.floor(minutes / 60);
  return { title: `Since ${when}`, span: `${hours >= 48 ? `${Math.floor(hours / 24)} days` : hours ? `${hours} h ${minutes % 60} min` : `${minutes} min`}.` };
}

const on = (item) => (item.runner ? [`on ${item.runner}`] : []);

/**
 * How a feed item draws: its turn mark or icon, the mark's name, its title, the parts after its key,
 * and where it opens, or null. What a machine answered for the person takes the double chevron.
 */
export function rowOf(item) {
  const task = item.task == null ? null : `/tasks/${item.task}`;
  switch (item.kind) {
    case "failed": return { mark: "stopped", label: "Failed", title: item.line, parts: [item.times > 1 ? `failed ${item.times} times` : "failed"], href: task };
    case "merge": return { mark: "done", label: "Merged", title: item.line, parts: on(item), href: task ?? (item.runner && item.key ? taskHref(null, item.key, item.runner) : null) };
    case "dossier": return { icon: "reports", title: item.line, parts: [item.date, ...on(item)].filter(Boolean), href: `/history?report=${encodeURIComponent(item.task)}` };
    case "report": return { icon: "message-text", title: item.line, parts: [item.read ? "read" : "unread"], href: task };
    case "journal": return { icon: "journal", title: item.line, parts: [item.trigger], href: `/journals/${encodeURIComponent(item.trigger)}` };
    default: return { mark: "auto", label: `Answered by ${answerer(item)}`, title: item.line, parts: [`Answered “${item.answer}” by ${answerer(item)}`, item.why].filter(Boolean), href: `/asks/${item.ask}` };
  }
}
