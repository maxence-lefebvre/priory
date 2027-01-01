import { test } from "node:test";
import assert from "node:assert/strict";
import { seriesName, shelfOf } from "./shelf.js";
import { cpu } from "./fixtures/cpu.js";

process.env.TZ = "UTC";

const now = Date.parse("2026-12-29T09:00:00Z");
const REPORTS = [
  { task: 30, date: "2026-12-29", put: "2026-12-29T07:02:00Z", greeting: "Good morning", headline: "A calm night", line: "41 orders", runner: null },
  { task: 29, date: "2026-12-29", put: "2026-12-29T06:34:00Z", greeting: "Stock", headline: "Stock", runner: null },
  { task: "laptop:4", date: "2026-12-28", put: "2026-12-28T08:06:00Z", greeting: "Week 52", runner: "laptop" },
  { task: 12, date: "the week before", put: "2026-12-18T07:00:00Z", greeting: "Old one" },
];

test("the shelf lists every report by its day, newest first, and today says so", () => {
  const shelf = shelfOf(REPORTS, { now });
  assert.deepEqual(shelf.days.map((day) => [day.title, day.rows.map((row) => row.task)]), [["Today, Tue 29 Dec", [30, 29]], ["Mon 28 Dec", ["laptop:4"]], ["Fri 18 Dec", [12]]]);
  const { task, title, line, time } = shelf.days[0].rows[0];
  assert.deepEqual({ task, title, line, time }, { task: 30, title: "A calm night", line: "41 orders", time: "07:02" });
  assert.equal(shelf.days[0].rows[1].line, null, "a report with no line shows its headline alone");
  assert.equal(shelf.days[2].rows[0].day, "2026-12-18", "a date that is no day files the report under the day it was written");
});

test("the strip is the seven days to today, with each day's count, and goes back a week at a time", () => {
  const shelf = shelfOf(REPORTS, { now });
  assert.deepEqual(shelf.strip.map((day) => `${day.weekday} ${day.number} ${day.count}`), ["Wed 23 0", "Thu 24 0", "Fri 25 0", "Sat 26 0", "Sun 27 0", "Mon 28 1", "Tue 29 2"]);
  assert.equal(shelf.strip.at(-1).today, true);
  assert.deepEqual([shelf.earlier, shelf.later], ["2026-12-22", null], "there is no later week than this one");
  const before = shelfOf(REPORTS, { now, week: shelf.earlier });
  assert.deepEqual([before.strip[0].day, before.strip.at(-1).day, before.later], ["2026-12-16", "2026-12-22", ""], "the week after is this one, which names no week");
  assert.equal(shelfOf(REPORTS, { now, week: "2026-12-10" }).later, "2026-12-17");
  assert.equal(shelfOf(REPORTS, { now, week: "2027-01-05" }).strip.at(-1).day, "2026-12-29", "a week after today shows this one");
});

test("a picked day keeps only its reports, and its week holds it", () => {
  const shelf = shelfOf(REPORTS, { now, day: "2026-12-18" });
  assert.deepEqual(shelf.days.map((day) => day.rows.map((row) => row.task)), [[12]]);
  assert.deepEqual([shelf.strip[0].day, shelf.strip.at(-1).day], ["2026-12-16", "2026-12-22"]);
  assert.equal(shelf.strip.find((day) => day.picked).number, 18);
  assert.equal(shelfOf(REPORTS, { now, day: "2026-12-18", week: "2026-12-25" }).strip.at(-1).day, "2026-12-25", "a week moved past the picked day stays where it was moved");
  assert.equal(shelfOf(REPORTS, { now, day: "2026-02-31" }).picked, null, "a day that does not exist picks none");
});

const lark = { abbot: { id: "lark", name: "Lark" }, trigger: "morning", source: "schedule", workflow: "briefing" };
const backup = { abbot: null, trigger: "nightly-backup", source: "schedule", workflow: "backup-check" };
const SERIES = [
  { task: 40, date: "2026-12-29", put: "2026-12-29T07:02:00Z", greeting: "Good morning", headline: "A calm night", line: "41 orders", series: "trigger/morning", writer: lark, picks: { open: 4, total: 5 } },
  { task: 39, date: "2026-12-29", put: "2026-12-29T04:12:00Z", greeting: "Backups", headline: "Backups", series: "trigger/nightly-backup", writer: backup, picks: { open: 0, total: 0 } },
  { task: 38, date: "2026-12-28", put: "2026-12-28T07:01:00Z", greeting: "Good morning", headline: "Good morning", series: "trigger/morning", writer: lark, picks: { open: 1, total: 1 } },
  { task: 37, date: "2026-12-28", put: "2026-12-28T09:00:00Z", greeting: "By hand", headline: "A one-off", line: "Its line", series: null, writer: { abbot: null, trigger: "cli", source: "cli", workflow: "digest" } },
  { task: "laptop:9", date: "2026-12-27", put: "2026-12-27T07:00:00Z", greeting: "Hello", headline: "From the laptop", runner: "laptop", series: "trigger/weekly", writer: { abbot: { id: "wren", name: null } } },
  { task: 36, date: "2026-12-27", put: "2026-12-27T06:00:00Z", greeting: "Old", headline: "Old", series: null, writer: null },
];

test("a series' name comes from its trigger, or a request by hand's workflow", () => {
  assert.equal(seriesName("trigger/nightly-backup"), "Nightly backup");
  assert.equal(seriesName("trigger/stock_check"), "Stock check");
  assert.equal(seriesName("cli/digest/cli:digest-*"), "Digest");
  assert.equal(seriesName(null), null);
  assert.equal(seriesName("trigger/"), null);
});

test("a row is its series over its headline, with its writer and open picks, and says nothing of a writer it does not know", () => {
  const rows = shelfOf(SERIES, { now }).days.flatMap((day) => day.rows);
  const at = (task) => rows.find((row) => row.task === task);
  assert.deepEqual([at(40).title, at(40).line, at(40).by, at(40).picks], ["Morning", "A calm night", "Lark", "4 picks open"]);
  assert.deepEqual([at(39).title, at(39).by, at(39).picks, at(39).writer.abbot], ["Nightly backup", "nightly-backup, with backup-check", null, null]);
  assert.deepEqual([at(37).title, at(37).line, at(37).by], ["A one-off", "Its line", "By hand, with digest"], "a report with no series keeps its headline as its title");
  assert.deepEqual([at("laptop:9").by, at("laptop:9").writer.abbot], ["wren", "wren"], "another runner's abbot with no name shows its id");
  assert.deepEqual([at(36).by, at(36).writer], [null, null]);
});

test("To pick keeps the reports with an open pick, and both counts follow the picked day", () => {
  const shelf = shelfOf(SERIES, { now, show: "pick" });
  assert.deepEqual(shelf.counts, { all: 6, unread: 6, pick: 2 });
  assert.deepEqual(shelf.days.flatMap((day) => day.rows.map((row) => row.task)), [40, 38]);
  assert.deepEqual(shelfOf(SERIES, { now, day: "2026-12-28", show: "pick" }).counts, { all: 2, unread: 2, pick: 1 });
  assert.equal(shelfOf(SERIES, { now, show: "other" }).filter, "all");
});

test("Unread keeps the reports the person has not opened, and one read meanwhile keeps its place", () => {
  const read = REPORTS.map((report) => (report.task === 29 || report.task === 12 ? { ...report, read_at: "2026-12-29T08:00:00Z" } : report));
  const shelf = shelfOf(read, { now, show: "unread" });
  assert.equal(shelf.filter, "unread");
  assert.deepEqual(shelf.counts, { all: 4, unread: 2, pick: 0 });
  assert.deepEqual(shelf.days.flatMap((day) => day.rows.map((row) => [row.task, row.unread])), [[30, true], ["laptop:4", true]]);
  const later = read.map((report) => (report.task === 30 ? { ...report, read_at: "2026-12-29T09:00:00Z" } : report));
  const kept = shelfOf(later, { now, show: "unread", kept: new Set(["30", "laptop:4"]) });
  assert.deepEqual(kept.days.flatMap((day) => day.rows.map((row) => [row.task, row.unread])), [[30, false], ["laptop:4", true]], "its dot clears and its row stays");
  assert.equal(kept.counts.unread, 1);
});

test("By series lists each series once, newest first, with its count and last days, then the one-off reports", () => {
  const shelf = shelfOf(SERIES, { now, by: "series" });
  assert.deepEqual(shelf.series.map((entry) => [entry.title, entry.newest.task, entry.kept, entry.days.map((day) => day.task)]), [
    ["Morning", 40, 2, [38, 40]], ["Nightly backup", 39, 1, [39]], ["Weekly", "laptop:9", 1, ["laptop:9"]],
  ]);
  assert.deepEqual(shelf.series[0].days.map((day) => `${day.weekday} ${day.number}`), ["Mo 28", "Tu 29"]);
  assert.deepEqual(shelf.loose.map((row) => row.task), [37, 36]);
  assert.equal(shelf.first, 40);
  const picked = shelfOf(SERIES, { now, by: "series", day: "2026-12-28" });
  assert.deepEqual([picked.series.map((entry) => [entry.newest.task, entry.kept]), picked.first], [[[38, 2]], 38], "a picked day keeps the series with a report that day");
});

test("300 reports make their shelf by day and by series within a frame", async () => {
  const many = Array.from({ length: 300 }, (_, at) => ({ ...SERIES[at % 4], task: at + 1, date: `2026-12-${String(29 - (at % 28)).padStart(2, "0")}` }));
  assert.equal(shelfOf(many, { now, by: "series" }).series[0].days.length, 7);
  assert.ok((await cpu(() => { shelfOf(many, { now }); shelfOf(many, { now, by: "series" }); }, 5)) < 16);
});
