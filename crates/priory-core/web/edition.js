// The day's edition of Reports (DESIGN.md, Reports, "This morning"): what was written today, the
// reports that want a pick first, what is due and late, in the person's own time zone.
import { clock, dayOf, dayText, dayWords, formatted, rowOf, seriesName, shift, writerOf } from "./shelf.js";

/** The part of the day at `at`, by the local clock: morning to noon, day to 18:00, then evening. */
export const partOf = (/** @type {Date} */ at) => (at.getHours() < 12 ? "morning" : at.getHours() < 18 ? "day" : "evening");
const TITLES = { morning: "This morning", day: "Today", evening: "This evening" };
const EMPTY = "Nothing written yet today";
const ROW_LINE = "The day's reports as one page, picks first.";

const plural = (count, one) => `${count} ${count === 1 ? one : `${one}s`}`;
const NUMBERS = ["No", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten"];
const counted = (count) => NUMBERS[count] ?? String(count);
const capital = (text) => text[0].toUpperCase() + text.slice(1);
const open = (report) => report.picks?.open ?? 0;
const newestFirst = (a, b) => dayOf(b).localeCompare(dayOf(a)) || Date.parse(b.put ?? 0) - Date.parse(a.put ?? 0);
const hhmm = (/** @type {Date} */ at) => clock(at.toISOString());
const LONG_DAY = ["en-GB", { weekday: "long" }];

/** A span of time as "2 h 12 min", "18 min" or "3 h", never under a minute. */
export function spanWords(ms) {
  const minutes = Math.max(1, Math.round(ms / 60000));
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (!hours) return `${rest} min`;
  return rest ? `${hours} h ${rest} min` : `${hours} h`;
}

/** Who wrote a report, as a card names them: the abbot, the schedule's trigger, or by hand. */
const byWords = (writer) => {
  if (!writer) return null;
  if (writer.abbot) return writer.name;
  return writer.hand ? "By hand" : writer.trigger;
};

/** A report as a card, with "still open from Mon 28 Dec" when it is from an earlier day. */
function cardOf(report, today, earlier = false) {
  const row = rowOf(report);
  const when = earlier ? `still open from ${dayWords(row.day, today)}` : row.time;
  return {
    task: report.task,
    title: seriesName(report.series),
    headline: row.headline,
    line: report.line && report.line !== row.headline ? report.line : null,
    writer: row.writer,
    by: [byWords(row.writer), when].filter(Boolean).join(", "),
    runner: row.runner,
    picks: row.picks,
    open: open(report),
    unread: row.unread,
  };
}

/** How a late run's cause reads; a run with none recorded says the cause is not known. */
export function causeWords({ reason, runner }) {
  const run = runner ? `Its run on ${runner}` : "Its run";
  if (reason == null) return "No run of it is recorded here, so the cause is not known.";
  if (reason === "no report") return `${run} ended with no report.`;
  if (reason.startsWith("failed")) return `${run} failed${reason.slice("failed".length)}.`;
  if (reason.startsWith("dropped by")) return `It was ${reason}.`;
  if (reason.startsWith("dropped")) return `${run} was dropped${reason.slice("dropped".length)}.`;
  if (reason === "late") return "Its firing came past its late limit, so it was skipped.";
  if (reason.startsWith("skipped")) return `Its firing was ${reason}.`;
  if (/^(retired|ignored|refused)/.test(reason)) return `Its request was ${reason}.`;
  return `${capital(reason)}.`;
}

/**
 * What `due`, as `/api/reports/due` serves it, owes today at `at`: each series whose last slot
 * fell today and wrote nothing yet, or whose next slot falls today, soonest first.
 */
export function dueToday(due, at) {
  const today = dayText(at);
  const items = [];
  for (const entry of due?.due ?? []) {
    const last = entry.last && entry.last.state !== "written" ? new Date(entry.last.at) : null;
    const lastToday = last && dayText(last) === today ? last : null;
    const next = entry.next ? new Date(entry.next) : null;
    const nextToday = next && dayText(next) === today ? next : null;
    if (!lastToday && !nextToday) continue;
    const state = lastToday ? entry.last.state : "next";
    const slot = lastToday ?? nextToday;
    const words = {
      late: () => `Due at ${hhmm(slot)}, late by ${spanWords(at - slot)}. ${causeWords(entry.last)}`,
      started: () => `Due at ${hhmm(slot)}. ${entry.last.runner ? `Its run on ${entry.last.runner}` : "Its run"} started and has not written yet.`,
      waiting: () => `Due at ${hhmm(slot)}, not started yet.`,
      next: () => `Due at ${hhmm(slot)}, in ${spanWords(slot - at)}.`,
    }[state]?.() ?? `Due at ${hhmm(slot)}.`;
    const later = lastToday && nextToday ? ` Next at ${hhmm(nextToday)}.` : "";
    const writer = writerOf({ abbot: entry.abbot, trigger: entry.trigger, source: "schedule", workflow: entry.workflow });
    items.push({ series: entry.series, name: seriesName(entry.series), writer, state, at: slot.getTime(), words: words + later });
  }
  return items.sort((a, b) => a.at - b.at);
}

/** When a next slot comes, from `at`: "at 21:00", "at 07:00 tomorrow" or "on Thu 31 Dec at 07:00". */
function nextWords(next, at) {
  const today = dayText(at);
  const day = dayText(next);
  if (day === today) return `at ${hhmm(next)}`;
  if (day === shift(today, 1)) return `at ${hhmm(next)} tomorrow`;
  return `on ${dayWords(day, today)} at ${hhmm(next)}`;
}

/** "Monday" for a day of the last six, else "Mon 21 Dec". */
function fromWords(day, today) {
  if (day >= shift(today, -6)) return formatted(LONG_DAY, new Date(`${day}T12:00:00`));
  return dayWords(day, today);
}

/** The name a sentence gives a report: "The Morning briefing", or its headline in quotes. */
const named = (card) => (card.title ? `The ${card.title}` : `“${card.headline}”`);

/**
 * The edition of `reports`, as `/api/reports` lists them, at `now`, with `due` as
 * `/api/reports/due` serves it, or null when it could not be read, and `loading` while its first
 * read is on its way. `kind` is `none` with no report at all, `empty` when none is today's, else
 * `day`. Every count it says is a card it holds.
 */
export function editionOf(reports, { now, due = null, loading = false }) {
  const all = reports ?? [];
  if (!all.length) return { kind: "none" };
  const at = new Date(now);
  const today = dayText(at);
  const part = partOf(at);
  const date = `${dayWords(today, today)}, ${hhmm(at)}`;
  const row = (title) => ({ title, line: ROW_LINE, time: hhmm(at), at: at.toISOString() });
  const todays = all.filter((report) => dayOf(report) === today).sort(newestFirst);
  const wroteToday = new Set(todays.map((report) => report.series).filter(Boolean));
  // The newest report of each series from before today, and each one-off, with its picks open.
  const newest = new Map();
  for (const report of [...all].sort(newestFirst)) {
    if (dayOf(report) >= today) continue;
    const key = report.series ?? `task:${report.task}`;
    if (!newest.has(key)) newest.set(key, report);
  }
  const still = [...newest.values()].filter((report) => open(report) && !(report.series && wroteToday.has(report.series)));
  const items = due ? dueToday(due, at) : [];
  const late = items.filter((item) => item.state === "late");
  const paused = due?.paused ? "The factory is paused, so no run starts." : null;
  if (!todays.length) {
    const before = all.filter((report) => dayOf(report) < today).sort(newestFirst);
    const day = before[0] ? dayOf(before[0]) : null;
    const ofDay = before.filter((report) => dayOf(report) === day);
    const older = still.filter((report) => dayOf(report) !== day);
    const cards = [...ofDay.filter(open), ...ofDay.filter((report) => !open(report)), ...older].map((report) => cardOf(report, today, dayOf(report) !== day));
    const dueWords = loading ? null : !due ? "What is due is not known here." : items.length ? `${counted(items.length)} ${items.length === 1 ? "is" : "are"} due today:` : "Nothing is due today.";
    return {
      kind: "empty", part, date, title: EMPTY,
      row: row("Today"),
      sentences: ["No report since midnight.", dueWords, paused].filter(Boolean),
      known: Boolean(due),
      due: items,
      earlier: day ? { title: day === shift(today, -1) ? `Yesterday, ${dayWords(day, today)}` : dayWords(day, today), cards } : null,
    };
  }
  const want = [...todays.filter(open).map((report) => cardOf(report, today)), ...still.map((report) => cardOf(report, today, true))];
  const rest = todays.filter((report) => !open(report)).map((report) => cardOf(report, today));
  const count = todays.length;
  const opened = todays.filter((report) => report.read_at).length;
  const sentences = [];
  if (part === "evening") {
    const reads = opened === count ? (count === 1 ? ", and you opened it." : ", and you opened each of them.")
      : opened === 0 ? (count === 1 ? ", and you have not opened it yet." : ", and you have not opened any yet.")
        : `, and you opened ${opened} of them.`;
    sentences.push(`The day wrote ${plural(count, "report")}${reads}`);
    const picks = want.reduce((sum, card) => sum + card.open, 0);
    if (want.length === 1) sentences.push(`${named(want[0])} still holds ${plural(picks, "open pick")}.`);
    else if (want.length) sentences.push(`${want.length} reports still hold ${plural(picks, "open pick")}.`);
    const series = want.length === 1 ? all.find((report) => report.task === want[0].task)?.series : null;
    const next = series ? due?.due?.find((entry) => entry.series === series)?.next : null;
    if (next) sentences.push(`The next one is due ${nextWords(new Date(next), at)}.`);
  } else {
    sentences.push(opened === count ? (count === 1 ? "1 report since midnight, and you opened it." : `${count} reports since midnight, and you opened each of them.`) : `${plural(count, "report")} since midnight.`);
    const wanting = todays.filter(open).length;
    if (wanting) sentences.push(`${wanting} ${wanting === 1 ? "wants" : "want"} your picks.`);
    if (still.length === 1) sentences.push(`1 from ${fromWords(dayOf(still[0]), today)} is still open.`);
    else if (still.length) sentences.push(`${still.length} from earlier days are still open.`);
  }
  if (late.length) sentences.push(late.length === 1 ? "1 is late:" : `${late.length} are late:`);
  if (paused) sentences.push(paused);
  return {
    kind: "day", part, date, title: TITLES[part],
    row: row(TITLES[part]),
    sentences,
    due: late,
    want: { title: "Wants your pick", cards: want },
    read: { title: rest.some((card) => card.unread) ? "To read" : "Also today", cards: rest },
  };
}
