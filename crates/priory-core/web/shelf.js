// The Reports shelf's model (DESIGN.md, Reports): every report by its day, newest first, and the
// week strip, seven days that end today or a whole number of weeks before it.

const DAY = /^\d{4}-\d{2}-\d{2}$/;
const pad = (/** @type {number} */ value) => String(value).padStart(2, "0");
const dayText = (/** @type {Date} */ at) => `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}`;
const dateOf = (/** @type {string} */ day) => {
  const [year, month, date] = day.split("-").map(Number);
  return new Date(year, month - 1, date);
};
const shift = (/** @type {string} */ day, /** @type {number} */ days) => {
  const at = dateOf(day);
  at.setDate(at.getDate() + days);
  return dayText(at);
};
const daysBetween = (/** @type {string} */ from, /** @type {string} */ to) => Math.round((dateOf(to).getTime() - dateOf(from).getTime()) / 86400000);
const real = (/** @type {string | null | undefined} */ day) => (day && DAY.test(day) && dayText(dateOf(day)) === day ? day : null);

/** The day a report is for: its `date` when it is one, else the day it was written. */
const dayOf = (report) => real(report.date) ?? dayText(new Date(report.put));

const clock = (/** @type {string} */ iso) => new Date(iso).toLocaleTimeString("en", { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
/** "Tue 29 Dec", with its year when that is not this year's. */
const dayWords = (/** @type {string} */ day, /** @type {string} */ today) => dateOf(day).toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short", ...(day.slice(0, 4) === today.slice(0, 4) ? {} : { year: "numeric" }) }).replace(",", "");

/** When a report is for and was written, "Tue 29 Dec, 07:02", as its shelf row and day say it. */
export function writtenWords(report, now) {
  const words = dayWords(dayOf(report), dayText(new Date(now)));
  return report.put ? `${words}, ${clock(report.put)}` : words;
}

/** The end of the strip that holds `day`: today, or a whole number of weeks before it. */
const weekEnd = (/** @type {string} */ day, /** @type {string} */ today) => shift(today, -7 * Math.max(0, Math.floor(daysBetween(day, today) / 7)));

/**
 * The shelf of `reports`, as `/api/reports` lists them, at `now`. `day` is the day picked, which
 * the shelf alone shows, and `week` the strip's last day, both `YYYY-MM-DD` or null. With no week
 * before today, the strip holds the picked day, else ends today.
 */
export function shelfOf(reports, { now, day = null, week = null }) {
  const today = dayText(new Date(now));
  const picked = real(day);
  const end = real(week) && real(week) < today ? real(week) : weekEnd(picked && picked <= today ? picked : today, today);
  const rows = (reports ?? []).map((report) => ({
    task: report.task,
    day: dayOf(report),
    put: report.put,
    // The greeting, as the reader's head says it, then the report's one line.
    title: report.greeting || "Report",
    line: report.line && report.line !== report.greeting ? report.line : null,
    time: report.put ? clock(report.put) : null,
    runner: report.runner ?? null,
  }));
  const counts = new Map();
  for (const row of rows) counts.set(row.day, (counts.get(row.day) ?? 0) + 1);
  const strip = Array.from({ length: 7 }, (_, at) => {
    const each = shift(end, at - 6);
    const date = dateOf(each);
    return { day: each, weekday: date.toLocaleDateString("en-GB", { weekday: "short" }), number: date.getDate(), count: counts.get(each) ?? 0, today: each === today, picked: each === picked };
  });
  const shown = picked ? rows.filter((row) => row.day === picked) : rows;
  const byDay = new Map();
  for (const row of [...shown].sort((a, b) => b.day.localeCompare(a.day) || Date.parse(b.put ?? 0) - Date.parse(a.put ?? 0))) {
    if (!byDay.has(row.day)) byDay.set(row.day, []);
    byDay.get(row.day).push(row);
  }
  const days = [...byDay].map(([each, list]) => ({ day: each, title: each === today ? `Today, ${dayWords(each, today)}` : dayWords(each, today), rows: list }));
  return {
    days, strip, picked, total: rows.length,
    // The week after, or "" when that is this week, whose address names no week.
    earlier: shift(end, -7), later: end < today ? (shift(end, 7) >= today ? "" : shift(end, 7)) : null,
    span: `${dayWords(strip[0].day, today)} to ${dayWords(end, today)}`,
  };
}
