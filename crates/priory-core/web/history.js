// History's pure parts (DESIGN.md, History): its address, the time it counts from, and its groups.
import { taskHref } from "./tasks.js";
import { clock, date } from "./times.js";
import { plural } from "./desk.js";

const KINDS = ["report", "answered", "snoozed", "asks", "ended", "unrouted"];
const LENSES = ["costs", "attention"];
export const RANGES = ["looked", "today", "week"];

/** What `/history?...` shows: a filter, the Costs tab as `lens`, a report, the range the feed counts from, and the machine Costs reads. */
export function historyAt(search) {
  const query = new URLSearchParams(search);
  const pick = (name, list) => (list.includes(query.get(name)) ? query.get(name) : null);
  return { kind: pick("kind", KINDS), lens: pick("lens", LENSES), report: query.get("report") || null, range: pick("range", RANGES) ?? "looked", machine: query.get("machine") || null };
}

/**
 * The time the feed counts from, or null for "Since I looked": the server keeps that line, the
 * end of the person's visit before this one, so every device, tab and reload counts from it.
 */
export function sinceOf(range, now) {
  if (range === "looked") return null;
  const day = new Date(now);
  day.setHours(0, 0, 0, 0);
  if (range === "week") day.setDate(day.getDate() - ((day.getDay() + 6) % 7));
  return day.toISOString();
}

const ANSWERS = ["autopilot", "auto", "lead"];
const GROUPS = [["failed", "Went wrong"], ["answers", "Answered for you"], ["merge", "Landed"], ["notes", "Reports and journals"]];
const groupOf = (item) => (ANSWERS.includes(item.kind) ? "answers" : ["failed", "merge"].includes(item.kind) ? item.kind : "notes");

/** Who answered for the person, as the double chevron names it. */
const answerer = (item) => ({ autopilot: "autopilot", auto: "its auto level" }[item.kind] ?? "a lead");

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
 * The range's `failures` come whole with the first page, so Went wrong holds every one of them.
 */
export function feed(items, boundary, failures = []) {
  const recent = (item) => boundary == null || Date.parse(item.at) >= Date.parse(boundary);
  const paged = items.filter((item) => item.kind !== "failed");
  const groups = GROUPS.map(([id, title]) => ({ id, title, items: id === "failed" ? [...failures].sort(newest) : paged.filter((item) => recent(item) && groupOf(item) === id).sort(newest) }))
    .filter((group) => group.items.length);
  return { groups, older: paged.filter((item) => !recent(item)).sort(newest) };
}

/**
 * A group's note: how many rows, and for the answers who gave them, with "+" while older pages
 * wait, as the head's counts take it. Went wrong counts the range whole: `failed` from the server.
 */
export function groupNote(group, more, failed) {
  if (group.id === "failed") return String(failed ?? group.items.length);
  const plus = more ? "+" : "";
  if (group.id !== "answers") return `${group.items.length}${plus}`;
  const by = new Map();
  for (const item of group.items) by.set(answerer(item), (by.get(answerer(item)) ?? 0) + 1);
  return [...by].map(([who, count]) => `${count}${plus} by ${who}`).join(", ");
}

/** The line under Went wrong when the range failed more than the first page lists, else null. */
export function hiddenFailures(group, failed) {
  const hidden = group.id === "failed" ? (failed ?? 0) - group.items.length : 0;
  return hidden > 0 ? `${plural(hidden, "older failure")} not shown.` : null;
}

/** The head's counts: merged and answered over the loaded items, with "+" while older pages wait; failed over the range. */
export function tally(items, more, failed) {
  const plus = more ? "+" : "";
  const count = (test) => `${items.filter(test).length}${plus}`;
  return [[count((item) => item.kind === "merge"), "merged"], [count((item) => ANSWERS.includes(item.kind)), "answered for you"], [String(failed ?? 0), "failed"]];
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
  // Another runner's task opens its page here too, by its runner and key.
  const task = item.task != null ? `/tasks/${item.task}` : item.runner && item.key ? taskHref(null, item.key, item.runner) : null;
  switch (item.kind) {
    case "failed": return { mark: "stopped", label: "Failed", title: item.line, parts: [item.times > 1 ? `failed ${item.times} times` : "failed"], href: task };
    case "merge": return { mark: "done", label: "Merged", title: item.line, parts: on(item), href: task };
    case "dossier": return { icon: "reports", title: item.line, parts: [item.date, ...on(item)].filter(Boolean), href: `/history?report=${encodeURIComponent(item.task)}` };
    case "report": return { icon: "message-text", title: item.line, parts: [item.read ? "read" : "unread"], href: task };
    case "journal": return { icon: "journal", title: item.line, parts: [item.trigger], href: `/journals/${encodeURIComponent(item.trigger)}#entry-${encodeURIComponent(item.entry)}` };
    default: return { mark: "auto", label: `Answered by ${answerer(item)}`, title: item.line, parts: [`Answered “${item.answer}” by ${answerer(item)}`, item.why].filter(Boolean), href: `/asks/${item.ask}` };
  }
}
