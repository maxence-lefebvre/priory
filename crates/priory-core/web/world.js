// Waiting on the world by what each task waits for (DESIGN.md, Work): a date, a pull request, a
// deploy, CI, another task or issue, or something else. The kind comes from the task's conditions
// and waits, never from its sentence. No drawing, no IO.
import { clock } from "./times.js";

/** The kinds in drawing order, each with its title. */
const KINDS = [
  ["date", "For a date"],
  ["pull", "For a pull request"],
  ["deploy", "For a deploy"],
  ["ci", "For CI"],
  ["task", "For another task or issue"],
  ["rest", "For something else"],
];

const PULL = /^github:[^#@]+#\d+$/;
const OF_HOLD = { time: "date", deploy: "deploy", merge: "pull", task: "task", merged: "task", waiting: "task", issue: "task", blockers: "task" };
const OF_WAIT = { time: "date", pull_request: "pull", review: "pull", checks: "ci", task: "task", linear_state: "task" };

/** What a resource names on the page: `acme/shop#7`, `acme/shop@deploy:production`, `ENG-7`. */
export const named = (resource) => String(resource ?? "").replace(/^(github|linear):/, "");

/**
 * The one thing `task` waits on, as { kind, until, resource }: the hold condition or wait its turn
 * is on, else its first unmet condition, else its first open wait.
 */
export function waitOf(task) {
  const conditions = (task.conditions ?? []).filter((condition) => condition.met == null);
  const waits = task.waits ?? [];
  const on = task.turn?.on;
  const turned = on?.id == null ? null : on.kind === "hold" ? conditions.find((one) => one.id === on.id) : on.kind === "wait" ? waits.find((one) => one.id === on.id) : null;
  const found = turned ?? conditions[0] ?? waits[0];
  if (!found) return { kind: "rest", until: null, resource: null };
  const fromWait = turned ? on.kind === "wait" : !conditions.length;
  let kind = (fromWait ? OF_WAIT : OF_HOLD)[found.kind] ?? "rest";
  if (!fromWait && found.kind === "parked") kind = PULL.test(found.resource ?? "") ? "pull" : "task";
  return { kind, until: found.until ?? null, resource: found.resource ?? null };
}

/** A date as a row starts with it: "Today 21:00", "Tomorrow 10:00", "Mon 4 Jan 10:21". */
export function dayLabel(iso, now = Date.now()) {
  const at = new Date(iso);
  const day = (time) => new Date(time).toDateString();
  if (day(at) === day(now)) return `Today ${clock(iso)}`;
  if (day(at) === day(now + 86400000)) return `Tomorrow ${clock(iso)}`;
  const date = at.toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short", ...(at.getFullYear() === new Date(now).getFullYear() ? {} : { year: "numeric" }) });
  return `${date.replace(",", "")} ${clock(iso)}`;
}

const list = (names, noun) => (names.length <= 2 ? names.join(" and ") : `${names.length} ${noun}`);

/**
 * The world's rows as sections in KINDS order, each { kind, title, count, hint, groups }, with no
 * empty one. A group is { name, rows }: one per pull request, most rows first, and one unnamed
 * group elsewhere. Dates run soonest first. Each row carries its `wait`.
 */
export function worldSections(rows, now = Date.now()) {
  const by = new Map(KINDS.map(([kind]) => [kind, []]));
  for (const row of rows) {
    const wait = waitOf(row.task);
    by.get(wait.kind).push({ ...row, wait });
  }
  const soon = (row) => (row.wait.until ? Date.parse(row.wait.until) : Infinity);
  by.get("date").sort((a, b) => soon(a) - soon(b));
  return KINDS.filter(([kind]) => by.get(kind).length).map(([kind, title]) => {
    const found = by.get(kind);
    let groups = [{ name: null, rows: found }];
    if (kind === "pull") {
      const pulls = new Map();
      for (const row of found) {
        const name = named(row.wait.resource) || "A pull request";
        pulls.set(name, [...(pulls.get(name) ?? []), row]);
      }
      groups = [...pulls].map(([name, each]) => ({ name, rows: each })).sort((a, b) => b.rows.length - a.rows.length || a.name.localeCompare(b.name));
    }
    const names = (pick) => [...new Set(found.map(pick).filter(Boolean))];
    const dated = found.filter((row) => row.wait.until);
    const hint = {
      date: dated.length ? [...new Set([dated[0], dated.at(-1)].map((row) => dayLabel(row.wait.until, now)))].join(" to ") : "",
      pull: list(groups.map((group) => group.name), "pull requests"),
      deploy: list(names((row) => row.wait.resource?.split("@deploy:")[1]), "environments"),
      ci: list(names((row) => named(row.wait.resource)), "pull requests"),
      task: list(names((row) => named(row.wait.resource)), "tasks and issues"),
      rest: "",
    }[kind];
    return { kind, title, count: found.length, hint, groups };
  });
}
