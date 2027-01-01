import { test } from "node:test";
import assert from "node:assert/strict";
import { editionOf } from "./edition.js";

// A person in Tokyo, UTC+9, reading a factory whose schedules keep Paris time.
process.env.TZ = "Asia/Tokyo";

test("a person in another zone than the server reads today and every time in their own", () => {
  const reports = [
    { task: 2, date: null, put: "2027-01-01T20:00:00Z", headline: "Written at 05:00 on the 2nd in Tokyo", picks: { open: 0, total: 0 }, read_at: null },
    { task: 1, date: null, put: "2027-01-01T10:00:00Z", headline: "Written at 19:00 on the 1st in Tokyo", picks: { open: 0, total: 0 }, read_at: null },
  ];
  // 07:00 in Paris on the 2nd is 06:00Z, 15:00 in Tokyo.
  const due = { due: [{ series: "trigger/morning", trigger: "morning", abbot: null, next: "2027-01-02T06:00:00Z", last: { at: "2027-01-01T06:00:00Z", state: "written" } }] };
  const edition = editionOf(reports, { now: Date.parse("2027-01-01T22:00:00Z"), due });
  assert.equal(edition.date, "Sat 2 Jan, 07:00");
  assert.equal(edition.title, "This morning");
  assert.deepEqual(edition.read.cards.map((card) => card.task), [2]);
  assert.equal(edition.read.cards[0].by, "05:00");
  const empty = editionOf(reports.slice(1), { now: Date.parse("2027-01-01T22:00:00Z"), due });
  assert.deepEqual(empty.due.map((item) => item.words), ["Due at 15:00, in 8 h."]);
  assert.equal(empty.earlier.title, "Yesterday, Fri 1 Jan");
});
