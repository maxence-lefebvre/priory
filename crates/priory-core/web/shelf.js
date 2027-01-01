// The Reports shelf's model (DESIGN.md, Reports): every report by its day, newest first, and the
// week strip, seven days that end today or a whole number of weeks before it.

const DAY = /^\d{4}-\d{2}-\d{2}$/;
const pad = (/** @type {number} */ value) => String(value).padStart(2, "0");
export const dayText = (/** @type {Date} */ at) => `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}`;
const dateOf = (/** @type {string} */ day) => {
  const [year, month, date] = day.split("-").map(Number);
  return new Date(year, month - 1, date);
};
export const shift = (/** @type {string} */ day, /** @type {number} */ days) => {
  const at = dateOf(day);
  at.setDate(at.getDate() + days);
  return dayText(at);
};
const daysBetween = (/** @type {string} */ from, /** @type {string} */ to) => Math.round((dateOf(to).getTime() - dateOf(from).getTime()) / 86400000);
const real = (/** @type {string | null | undefined} */ day) => (day && DAY.test(day) && dayText(dateOf(day)) === day ? day : null);

/** The day a report is for: its `date` when it is one, else the day it was written. */
export const dayOf = (report) => real(report.date) ?? dayText(new Date(report.put));

// One formatter each, made at its first use: a new one per row costs most of a 300-report shelf.
const formats = new Map();
const TIME = ["en", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" }];
const DAY_WORDS = ["en-GB", { weekday: "short", day: "numeric", month: "short" }];
const DAY_YEAR_WORDS = ["en-GB", { weekday: "short", day: "numeric", month: "short", year: "numeric" }];
const WEEKDAY = ["en-GB", { weekday: "short" }];
const MONTH = ["en-GB", { month: "short" }];
export const formatted = (kind, at) => {
  if (!formats.has(kind)) formats.set(kind, new Intl.DateTimeFormat(...kind));
  return formats.get(kind).format(at);
};
export const clock = (/** @type {string} */ iso) => formatted(TIME, new Date(iso));
/** "Tue 29 Dec", with its year when that is not this year's. */
export const dayWords = (/** @type {string} */ day, /** @type {string} */ today) => formatted(day.slice(0, 4) === today.slice(0, 4) ? DAY_WORDS : DAY_YEAR_WORDS, dateOf(day)).replace(",", "");

/** When a report is for and was written, "Tue 29 Dec, 07:02", as its shelf row and day say it. */
export function writtenWords(report, now) {
  const words = dayWords(dayOf(report), dayText(new Date(now)));
  return report.put ? `${words}, ${clock(report.put)}` : words;
}

/** The end of the strip that holds `day`: today, or a whole number of weeks before it. */
const weekEnd = (/** @type {string} */ day, /** @type {string} */ today) => shift(today, -7 * Math.max(0, Math.floor(daysBetween(day, today) / 7)));

/**
 * The series' name, made from its id: a trigger's name, or a request by hand's workflow, with its
 * dashes as spaces and its first letter capital. `trigger/nightly-backup` is "Nightly backup".
 */
export function seriesName(series) {
  const [kind, ...rest] = String(series ?? "").split("/");
  const stem = kind === "trigger" ? rest.join("/") : kind === "cli" ? rest[0] : "";
  const words = (stem ?? "").replace(/[-_\s]+/g, " ").trim();
  return words ? words[0].toUpperCase() + words.slice(1) : null;
}

/**
 * Who wrote a report, as its `writer` says: an abbot by its id and name, or the trigger and
 * workflow of a report no abbot wrote, with `hand` for a request by hand. Null when unknown.
 */
export function writerOf(writer) {
  if (!writer) return null;
  if (writer.abbot?.id) return { abbot: writer.abbot.id, name: writer.abbot.name || writer.abbot.id };
  if (!writer.trigger) return null;
  const hand = writer.trigger === "cli" || writer.source === "cli";
  return { abbot: null, trigger: writer.trigger, source: writer.source ?? null, workflow: writer.workflow ?? null, hand };
}

/** The writer as a shelf row names it: the abbot, or "nightly-backup, with backup-check". */
const writerWords = (writer) => {
  if (!writer) return null;
  if (writer.abbot) return writer.name;
  const by = writer.hand ? "By hand" : writer.trigger;
  return writer.workflow ? `${by}, with ${writer.workflow}` : by;
};

const plural = (count, one) => `${count} ${count === 1 ? one : `${one}s`}`;

/** A report as a shelf row: the series' name over its headline, or its headline over its line. */
export function rowOf(report) {
  const headline = report.headline || report.greeting || "Report";
  const series = seriesName(report.series);
  const line = series ? headline : report.line && report.line !== headline ? report.line : null;
  const writer = writerOf(report.writer);
  const open = report.picks?.open ?? 0;
  return {
    task: report.task,
    day: dayOf(report),
    put: report.put,
    title: series ?? headline,
    headline,
    line,
    time: report.put ? clock(report.put) : null,
    runner: report.runner ?? null,
    series: series ? report.series : null,
    writer,
    by: writerWords(writer),
    picks: open ? `${plural(open, "pick")} open` : null,
    unread: !report.read_at,
  };
}

const newestFirst = (a, b) => b.day.localeCompare(a.day) || Date.parse(b.put ?? 0) - Date.parse(a.put ?? 0);

/** How many days of a series its strip shows. */
const SERIES_DAYS = 7;

/**
 * Each series among `shown` once, newest first: its name, writer and newest report there, how many
 * of its reports the shelf keeps, and its last days, oldest first, each opening its report.
 */
function seriesOf(rows, shown, today) {
  const all = new Map();
  for (const row of [...rows].sort(newestFirst)) {
    if (!row.series) continue;
    if (!all.has(row.series)) all.set(row.series, []);
    all.get(row.series).push(row);
  }
  const seen = new Set();
  const series = [];
  for (const row of [...shown].sort(newestFirst)) {
    if (!row.series || seen.has(row.series)) continue;
    seen.add(row.series);
    const kept = all.get(row.series);
    series.push({
      series: row.series, title: row.title, newest: row, writer: row.writer, by: row.by, kept: kept.length, unread: kept.some((each) => each.unread),
      newestWords: `Newest: ${dayWords(row.day, today)}.`,
      days: kept.slice(0, SERIES_DAYS).reverse().map((each) => {
        const date = dateOf(each.day);
        return { task: each.task, day: each.day, weekday: formatted(WEEKDAY, date).slice(0, 2), number: date.getDate(), month: formatted(MONTH, date) };
      }),
    });
  }
  return { series, loose: shown.filter((row) => !row.series).sort(newestFirst) };
}

/**
 * The shelf of `reports`, as `/api/reports` lists them, at `now`. `day` is the day picked, which
 * the shelf alone shows, and `week` the strip's last day, both `YYYY-MM-DD` or null. With no week
 * before today, the strip holds the picked day, else ends today. `show` is `pick` to keep the
 * reports with an open pick, or `unread` to keep those the person has not opened and the tasks
 * `kept` names, read while the filter was on. `by` is `series` to list each series once.
 */
export function shelfOf(reports, { now, day = null, week = null, show = null, by = null, kept = null }) {
  const today = dayText(new Date(now));
  const picked = real(day);
  const end = real(week) && real(week) < today ? real(week) : weekEnd(picked && picked <= today ? picked : today, today);
  const rows = (reports ?? []).map(rowOf);
  // Each report's place newest first among every report, so j and k find the neighbours of one no filter shows.
  const ranks = new Map([...rows].sort(newestFirst).map((row, at) => [String(row.task), (row.rank = at)]));
  const counts = new Map();
  for (const row of rows) counts.set(row.day, (counts.get(row.day) ?? 0) + 1);
  const strip = Array.from({ length: 7 }, (_, at) => {
    const each = shift(end, at - 6);
    const date = dateOf(each);
    return { day: each, weekday: formatted(WEEKDAY, date), number: date.getDate(), count: counts.get(each) ?? 0, today: each === today, picked: each === picked };
  });
  const inDay = picked ? rows.filter((row) => row.day === picked) : rows;
  const toPick = inDay.filter((row) => row.picks);
  const unread = inDay.filter((row) => row.unread);
  const filter = show === "pick" || show === "unread" ? show : "all";
  const shown = { all: inDay, pick: toPick, unread: inDay.filter((row) => row.unread || kept?.has(String(row.task))) }[filter];
  const byDay = new Map();
  for (const row of [...shown].sort(newestFirst)) {
    if (!byDay.has(row.day)) byDay.set(row.day, []);
    byDay.get(row.day).push(row);
  }
  const days = [...byDay].map(([each, list]) => ({ day: each, title: each === today ? `Today, ${dayWords(each, today)}` : dayWords(each, today), rows: list }));
  const grouped = by === "series" ? seriesOf(rows, shown, today) : { series: null, loose: null };
  return {
    days, strip, picked, total: rows.length, ranks, today,
    filter, by: grouped.series ? "series" : "day",
    counts: { all: inDay.length, unread: unread.length, pick: toPick.length },
    ...grouped,
    // The row the reader shows when the address names no report.
    first: (grouped.series ? grouped.series[0]?.newest ?? grouped.loose[0] : days[0]?.rows[0])?.task ?? null,
    // The week after, or "" when that is this week, whose address names no week.
    earlier: shift(end, -7), later: end < today ? (shift(end, 7) >= today ? "" : shift(end, 7)) : null,
    span: `${dayWords(strip[0].day, today)} to ${dayWords(end, today)}`,
  };
}
