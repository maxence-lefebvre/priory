import { test } from "node:test";
import assert from "node:assert/strict";
import { causeWords, dueToday, editionOf, partOf, spanWords } from "./edition.js";

process.env.TZ = "Europe/Paris";

const lark = { abbot: { id: "lark", name: "Lark" }, trigger: "morning", source: "schedule", workflow: "briefing" };
const tally = { abbot: { id: "tally", name: "Tally" }, trigger: "stock", source: "schedule", workflow: "stock" };
const backup = { abbot: null, trigger: "nightly-backup", source: "schedule", workflow: "backup-check" };
const report = (task, put, fields = {}) => ({ task, date: null, put, greeting: "Hi", headline: `Report ${task}`, line: null, series: null, writer: null, picks: { open: 0, total: 0 }, read_at: null, ...fields });

// Tue 29 Dec 2026 in Paris, winter time, UTC+1.
const DAY = [
  report(40, "2026-12-29T06:02:00Z", { series: "trigger/morning", writer: lark, headline: "A calm night", line: "41 orders", picks: { open: 4, total: 5 } }),
  report(39, "2026-12-29T05:34:00Z", { series: "trigger/stock", writer: tally, headline: "Four items run low" }),
  report(38, "2026-12-29T03:12:00Z", { series: "trigger/nightly-backup", writer: backup, headline: "All three backups ran", read_at: "2026-12-29T06:30:00Z" }),
  report(30, "2026-12-28T07:06:00Z", { series: "trigger/weekly", writer: lark, headline: "Week 52", picks: { open: 3, total: 3 } }),
  report(29, "2026-12-28T06:02:00Z", { series: "trigger/morning", writer: lark, headline: "A slow weekend", picks: { open: 1, total: 1 } }),
  report(28, "2026-12-27T06:00:00Z", { series: "trigger/stock", writer: tally, headline: "Stock, Sunday" }),
];
const at = (iso) => Date.parse(iso);
const tasks = (cards) => cards.map((card) => card.task);

test("the morning's edition puts the reports that want a pick first, with an earlier one still open, then the rest", () => {
  const edition = editionOf(DAY, { now: at("2026-12-29T06:48:00Z") });
  assert.equal(edition.kind, "day");
  assert.equal(edition.title, "This morning");
  assert.equal(edition.date, "Tue 29 Dec, 07:48");
  assert.deepEqual(edition.sentences, ["3 reports since midnight.", "1 wants your picks.", "1 from Monday is still open."]);
  assert.deepEqual(tasks(edition.want.cards), [40, 30], "Monday's morning briefing stays out: its series wrote again today");
  assert.deepEqual(tasks(edition.read.cards), [39, 38]);
  assert.equal(edition.read.title, "To read");
  const [today, still] = edition.want.cards;
  assert.deepEqual({ title: today.title, by: today.by, headline: today.headline, line: today.line, picks: today.picks, unread: today.unread }, { title: "Morning", by: "Lark, 07:02", headline: "A calm night", line: "41 orders", picks: "4 picks open", unread: true });
  assert.equal(still.by, "Lark, still open from Mon 28 Dec");
  assert.equal(edition.read.cards[1].by, "nightly-backup, 04:12");
});

test("every count the edition says is a card it holds", () => {
  for (const now of ["2026-12-29T06:48:00Z", "2026-12-29T19:40:00Z"]) {
    const edition = editionOf(DAY, { now: at(now) });
    const shown = edition.want.cards.length + edition.read.cards.length;
    const said = Number(edition.sentences[0].match(/\d+/)[0]);
    assert.equal(said, edition.read.cards.length + edition.want.cards.filter((card) => !card.by.includes("still open")).length, now);
    assert.ok(said <= shown, now);
  }
});

test("a day whose reports were all opened says so, and its rest is Also today", () => {
  const read = DAY.map((each) => ({ ...each, read_at: "2026-12-29T06:50:00Z" }));
  const edition = editionOf(read, { now: at("2026-12-29T06:55:00Z") });
  assert.equal(edition.sentences[0], "3 reports since midnight, and you opened each of them.");
  assert.equal(edition.read.title, "Also today");
});

test("the evening counts what the day wrote and opened, and names when the one with picks comes next", () => {
  const read = DAY.map((each) => ({ ...each, read_at: "2026-12-29T08:00:00Z" })).filter((each) => each.task !== 30);
  const due = { due: [{ series: "trigger/morning", trigger: "morning", abbot: lark.abbot, next: "2026-12-30T06:00:00Z", last: { at: "2026-12-29T06:00:00Z", state: "written" } }], paused: false };
  const edition = editionOf(read, { now: at("2026-12-29T18:40:00Z"), due });
  assert.equal(edition.title, "This evening");
  assert.deepEqual(edition.sentences, ["The day wrote 3 reports, and you opened each of them.", "The Morning still holds 4 open picks.", "The next one is due at 07:00 tomorrow."]);
});

test("the hours of the day follow the local clock", () => {
  const words = ["10:59", "11:00", "16:59", "17:00"].map((time) => partOf(new Date(`2026-12-29T${time}:00Z`)));
  assert.deepEqual(words, ["morning", "day", "day", "evening"], "Paris is an hour ahead in winter");
  assert.equal(editionOf(DAY, { now: at("2026-12-29T11:00:00Z") }).title, "Today");
});

test("midnight starts the day, and a report written at 23:59 for the next day leads that day", () => {
  const late = report(50, "2026-12-29T22:59:00Z", { date: "2026-12-30", headline: "Tomorrow's" });
  const before = editionOf([...DAY, late], { now: at("2026-12-29T22:59:30Z") });
  assert.ok(!tasks(before.read.cards).includes(50), "it is not the 29th's");
  const after = editionOf([...DAY, late], { now: at("2026-12-29T23:00:30Z") });
  assert.equal(after.title, "This morning");
  assert.deepEqual(tasks(after.read.cards), [50]);
  assert.equal(after.read.cards[0].by, "23:59", "it keeps the time it was written");
  assert.deepEqual(tasks(after.want.cards), [40, 30], "yesterday's picks are still open");
  assert.deepEqual(after.sentences, ["1 report since midnight.", "2 from earlier days are still open."]);
});

test("the short and the long day of a change of clocks keep their midnights", () => {
  // 28 March 2027 has 23 hours in Paris, and 31 October 2027 has 25.
  const spring = [report(1, "2027-03-27T23:30:00Z"), report(2, "2027-03-27T22:30:00Z")];
  assert.deepEqual(tasks(editionOf(spring, { now: at("2027-03-28T21:30:00Z") }).read.cards), [1], "00:30 on the 28th is the 28th's, 23:30 on the 27th is not");
  assert.equal(editionOf(spring, { now: at("2027-03-28T21:30:00Z") }).title, "This evening", "23:30 summer time");
  const autumn = [report(3, "2027-10-31T00:30:00Z"), report(4, "2027-10-31T01:30:00Z"), report(5, "2027-10-31T22:59:00Z")];
  const long = editionOf(autumn, { now: at("2027-10-31T22:30:00Z") });
  assert.deepEqual(tasks(long.read.cards), [5, 4, 3], "both 02:30 of the 31st and its 23:59 are the 31st's");
  assert.equal(long.date, "Sun 31 Oct, 23:30");
});

test("an empty day lists what is due, names the late one with its cause, then yesterday's reports picks first", () => {
  const yesterday = DAY.filter((each) => each.put < "2026-12-29");
  const due = {
    paused: false,
    due: [
      { series: "trigger/morning", trigger: "morning", abbot: lark.abbot, next: "2026-12-29T06:00:00Z", last: { at: "2026-12-28T06:00:00Z", state: "written" } },
      { series: "trigger/nightly-backup", trigger: "nightly-backup", abbot: null, workflow: "backup-check", next: "2026-12-30T03:00:00Z", last: { at: "2026-12-29T03:00:00Z", state: "late", reason: null } },
      { series: "trigger/stock", trigger: "stock", abbot: tally.abbot, next: "2026-12-29T05:30:00Z", last: { at: "2026-12-28T05:30:00Z", state: "written" } },
      { series: "trigger/weekly", trigger: "weekly", abbot: lark.abbot, next: "2027-01-04T07:00:00Z", last: { at: "2026-12-28T07:00:00Z", state: "written" } },
    ],
  };
  const edition = editionOf(yesterday, { now: at("2026-12-29T05:12:00Z"), due });
  assert.equal(edition.kind, "empty");
  assert.equal(edition.title, "Nothing written yet today");
  assert.equal(edition.row.title, "Today");
  assert.deepEqual(edition.sentences, ["No report since midnight.", "Three are due today:"]);
  assert.deepEqual(edition.due.map((item) => [item.name, item.words]), [
    ["Nightly backup", "Due at 04:00, late by 2 h 12 min. No run of it is recorded here, so the cause is not known."],
    ["Stock", "Due at 06:30, in 18 min."],
    ["Morning", "Due at 07:00, in 48 min."],
  ]);
  assert.equal(edition.earlier.title, "Yesterday, Mon 28 Dec");
  assert.deepEqual(tasks(edition.earlier.cards), [30, 29], "Monday's, the ones with picks first");
  assert.equal(editionOf(yesterday, { now: at("2026-12-29T05:12:00Z") }).sentences[1], "What is due is not known here.");
});

test("a late run on a day with reports is counted and listed", () => {
  const due = { paused: true, due: [{ series: "trigger/sweep", trigger: "sweep", abbot: null, next: null, last: { at: "2026-12-29T05:00:00Z", state: "late", reason: "failed: exit 2", runner: "laptop" } }] };
  const edition = editionOf(DAY, { now: at("2026-12-29T06:48:00Z"), due });
  assert.deepEqual(edition.sentences.slice(-2), ["1 is late:", "The factory is paused, so no run starts."]);
  assert.deepEqual(edition.due.map((item) => item.words), ["Due at 06:00, late by 1 h 48 min. Its run on laptop failed: exit 2."]);
});

test("a firing not run on purpose says why, with no late span, and is not counted as late", () => {
  const due = { due: [
    { series: "trigger/sweep", trigger: "sweep", abbot: null, next: null, last: { at: "2026-12-29T04:00:00Z", state: "skipped", reason: "dropped by its pre script: quiet day" } },
    { series: "trigger/tidy", trigger: "tidy", abbot: null, next: null, last: { at: "2026-12-29T05:00:00Z", state: "skipped", reason: "first read past its trigger's late limit" } },
  ] };
  const day = editionOf(DAY, { now: at("2026-12-29T06:48:00Z"), due });
  assert.ok(!day.sentences.some((sentence) => /late/.test(sentence)), day.sentences.join(" "));
  assert.deepEqual(day.due, []);
  const empty = editionOf([report(1, "2026-12-28T07:00:00Z")], { now: at("2026-12-29T06:48:00Z"), due });
  assert.deepEqual(empty.due.map((item) => item.words), [
    "Due at 05:00, not run: dropped by its pre script, quiet day.",
    "Due at 06:00, not run: first read past its trigger's late limit.",
  ]);
});

test("a late run's cause reads from what was recorded, and never guesses one", () => {
  assert.equal(causeWords({ reason: "no report" }), "Its run ended with no report.");
  assert.equal(causeWords({ reason: "dropped by its workflow" }), "Its run was dropped by its workflow.");
  assert.equal(causeWords({ reason: "its request is still deciding" }), "Its request is still deciding.");
  assert.equal(causeWords({ reason: null, runner: "laptop" }), "No run of it is recorded here, so the cause is not known.");
  assert.deepEqual([spanWords(30000), spanWords(3600000), spanWords(7920000)], ["1 min", "1 h", "2 h 12 min"]);
});

test("a started run and one not started yet say so, and a run due tomorrow is not today's", () => {
  const due = { due: [
    { series: "trigger/a", trigger: "a", next: "2026-12-30T05:00:00Z", last: { at: "2026-12-29T05:00:00Z", state: "started", runner: null } },
    { series: "trigger/b", trigger: "b", next: "2026-12-30T05:40:00Z", last: { at: "2026-12-29T05:40:00Z", state: "waiting" } },
    { series: "trigger/c", trigger: "c", next: "2026-12-30T05:00:00Z", last: { at: "2026-12-28T05:00:00Z", state: "late" } },
  ] };
  assert.deepEqual(dueToday(due, new Date("2026-12-29T05:45:00Z")).map((item) => item.words), ["Due at 06:00. Its run started and has not written yet.", "Due at 06:40, not started yet."]);
});

test("a factory that never wrote a report has no edition", () => {
  assert.deepEqual(editionOf([], { now: at("2026-12-29T06:48:00Z") }), { kind: "none" });
});
