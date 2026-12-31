import { test } from "node:test";
import assert from "node:assert/strict";
import { shelfOf } from "./shelf.js";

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
  assert.deepEqual(shelf.days[0].rows[0], { task: 30, day: "2026-12-29", put: "2026-12-29T07:02:00Z", title: "Good morning", line: "41 orders", time: "07:02", runner: null });
  assert.equal(shelf.days[0].rows[1].line, null, "a report with no line shows its greeting alone");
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
