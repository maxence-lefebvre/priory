// What changed since the report before in its series (DESIGN.md, Reports, Since the report
// before): the head's words, the rows that carry "New", and a section that is mostly new.
import { dayWords, seriesName } from "./shelf.js";

// A section of at least this many items where more than half are new says so in its head, and
// tags none of its rows: "New" on most rows tells a person nothing.
const MOSTLY_FROM = 4;

/** A row's place, as `changes.fresh` names it. */
export const placeOf = (/** @type {string} */ section, /** @type {number} */ index) => `${section}\u0000${index}`;

/** "3 new and 2 gone", "3 new" or "2 gone", with counts of none left out. */
function countWords(fresh, gone) {
  return [fresh ? `${fresh} new` : null, gone ? `${gone} gone` : null].filter(Boolean).join(" and ");
}

/**
 * What `changes` from a report read says, or null when there is nothing to say: a first report,
 * a report before whose rows are only on its runner, or a report with no compared row.
 * `today` is the browser's day, `YYYY-MM-DD`.
 */
export function changesOf(changes, today) {
  if (!changes || changes.cut || changes.new == null) return null;
  const day = changes.date ? dayWords(changes.date, today) : null;
  const since = day ? `since ${day}` : "since the report before";
  const counted = changes.new + changes.kept;
  /** @type {Map<string, string>} */
  const notes = new Map();
  const mostly = new Set();
  for (const [section, { items, new: fresh }] of Object.entries(changes.sections ?? {})) {
    if (items >= MOSTLY_FROM && fresh * 2 > items) {
      mostly.add(section);
      notes.set(section, fresh === items ? "all new" : `${fresh} of ${items} new`);
    }
  }
  const tagged = new Set((changes.fresh ?? []).filter(([section]) => !mostly.has(section)).map(([section, index]) => placeOf(section, index)));
  const words = !counted ? null : changes.new || changes.gone ? `${countWords(changes.new, changes.gone)} ${since}` : `Same rows as ${day ?? "the report before"}`;
  return { words, day, with: changes.with, fresh: changes.new, gone: changes.gone, kept: changes.kept, tagged, notes };
}

/** The address of Compare: `report` against `against`. */
export const compareHref = (/** @type {string | number} */ report, /** @type {string | number} */ against) => `/reports/${encodeURIComponent(report)}?against=${encodeURIComponent(against)}`;

/** The report Compare opens against: the report before, else the one after, else none. */
export const againstOf = (report) => report.changes?.with ?? report.older ?? report.newer ?? null;

/**
 * The series' last `most` reports from the shelf list, oldest first, each `{task, day, words}`:
 * "This series" on a wide report, and Compare's Against strip.
 */
export function seriesDays(reports, series, today, most = 6) {
  if (!series || !reports) return [];
  const mine = reports.filter((report) => report.series === series);
  return mine.slice(0, most).reverse().map((report) => {
    const day = report.date ?? report.put?.slice(0, 10) ?? today;
    const words = dayWords(day, today);
    return { task: String(report.task), day, weekday: words.slice(0, 2), date: Number(day.slice(8, 10)), rest: words.split(" ").slice(2).join(" "), words };
  });
}

/** A number's change from `then` to `now`: "+6", "-3", "same", or "" when either is missing. */
export function changeWords(now, then) {
  if (typeof now !== "number" || typeof then !== "number") return "";
  const delta = Math.round((now - then) * 100) / 100;
  if (!delta) return "same";
  return `${delta > 0 ? "+" : "-"}${Math.abs(delta).toLocaleString("en-US")}`;
}

/**
 * What Compare draws from `/api/reports/compare`: its title, the numbers grouped by section, the
 * three groups of rows, and the notes under them.
 */
export function compareOf(compared, today) {
  const date = (head) => (head.date ? dayWords(head.date, today) : `task ${head.task}`);
  const now = date(compared.report);
  const then = date(compared.against);
  /** @type {Map<string, any>} */
  const sections = new Map();
  for (const stat of compared.stats ?? []) {
    if (!sections.has(stat.section)) sections.set(stat.section, { id: stat.section, title: stat.title, rows: [] });
    sections.get(stat.section).rows.push({
      label: stat.unit ? `${stat.label}, ${stat.unit}` : stat.label,
      then: stat.then,
      now: stat.now,
      change: changeWords(stat.now, stat.then),
    });
  }
  const cut = compared.report.cut != null ? compared.report : compared.against.cut != null ? compared.against : null;
  const groups = cut ? [] : [
    { id: "new", title: "New", rows: compared.new ?? [] },
    { id: "gone", title: "Gone", rows: compared.gone ?? [] },
    { id: "kept", title: "Still here", rows: compared.kept ?? [] },
  ];
  return {
    series: seriesName(compared.series),
    title: `${now} against ${then}`,
    columns: [then.split(" ").slice(0, 2).join(" "), now.split(" ").slice(0, 2).join(" ")],
    numbers: [...sections.values()],
    groups,
    same: !cut && !compared.new?.length && !compared.gone?.length,
    uncounted: compared.uncounted ?? 0,
    cut: cut ? { words: date(cut), runner: cut.runner, kb: Math.ceil(cut.cut / 1024) } : null,
  };
}
