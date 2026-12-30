import { test } from "node:test";
import assert from "node:assert/strict";
import { feed, groupNote, hiddenFailures, historyAt, itemKey, reportItems, rowOf, sinceOf, sinceWords, tally } from "./history.js";

const at = (hour, minute = 0) => new Date(2026, 11, 26, hour, minute).toISOString();
const answer = (ask, kind, hour) => ({ kind, at: at(hour), task: 12, key: "ENG-231", line: "Which page size?", ask, answer: "50", by: kind, why: null });
const merge = (n, hour) => ({ kind: "merge", at: at(hour), task: n, key: `ENG-${n}`, line: `acme/shop#${n} merged`, pull_request: `acme/shop#${n}`, runner: null });

test("the address names a filter, a lens, a report, a range and a machine, and ignores what it does not know", () => {
  assert.deepEqual(historyAt(""), { kind: null, lens: null, report: null, range: "looked", machine: null });
  assert.deepEqual(historyAt("?kind=snoozed&range=week"), { kind: "snoozed", lens: null, report: null, range: "week", machine: null });
  assert.deepEqual(historyAt("?lens=attention&kind=nope&range=year"), { kind: null, lens: "attention", report: null, range: "looked", machine: null });
  assert.equal(historyAt("?lens=costs&machine=laptop").machine, "laptop");
  assert.equal(historyAt("?report=laptop%3A4").report, "laptop:4");
});

test("Since I looked asks the server for its line, every time, and Today and This week count from midnight", () => {
  assert.equal(sinceOf("looked", Date.now()), null, "the server's line, which no read on this device moves");
  const saturday = new Date(2026, 11, 26, 9, 30).getTime();
  assert.equal(sinceOf("today", saturday), new Date(2026, 11, 26).toISOString());
  assert.equal(sinceOf("week", saturday), new Date(2026, 11, 21).toISOString(), "from Monday");
});

test("the feed groups what went wrong, the answers, the merges and the notes, newest first in each", () => {
  const failure = { kind: "failed", at: at(3), task: 9, key: "ENG-250", line: "failed at deploy", times: 1 };
  const items = [merge(1, 6), answer(41, "autopilot", 1), failure, answer(42, "lead", 2), merge(2, 2), { kind: "journal", at: at(5), line: "note: done", trigger: "deps", entry: 3 }];
  const { groups, older } = feed(items, null, [failure]);
  assert.deepEqual(groups.map((group) => [group.title, group.items.map(itemKey)]), [
    ["Went wrong", [itemKey(items[2])]],
    ["Answered for you", [itemKey(items[3]), itemKey(items[1])]],
    ["Landed", [itemKey(items[0]), itemKey(items[4])]],
    ["Reports and journals", [itemKey(items[5])]],
  ]);
  assert.deepEqual(older, []);
  assert.equal(groupNote(groups[1]), "1 by a lead, 1 by autopilot");
  assert.equal(groupNote(groups[1], true), "1+ by a lead, 1+ by autopilot", "a plus while older pages wait, as the head's");
  assert.equal(groupNote(groups[2], true), "2+");
});

test("a failure older than every loaded row still shows in Went wrong, and its count is the range's", () => {
  const old = { kind: "failed", at: at(0), task: 9, key: "ENG-250", line: "failed at deploy", times: 1 };
  const { groups, older } = feed([merge(1, 6), merge(2, 5)], at(5), [old]);
  assert.deepEqual(groups.map((group) => group.title), ["Went wrong", "Landed"]);
  assert.deepEqual(older, []);
  assert.equal(groupNote(groups[0], true, 3), "3", "the range's count, with no plus");
  assert.deepEqual(tally([merge(1, 6)], true, 3).at(-1), ["3", "failed"]);
});

test("past the failures the first page lists, Went wrong ends with how many older ones it leaves out", () => {
  const failures = Array.from({ length: 100 }, (_, task) => ({ kind: "failed", at: at(1), task, key: `ENG-${task}`, line: "failed", times: 1 }));
  const [wrong] = feed([], null, failures).groups;
  assert.equal(hiddenFailures(wrong, 104), "4 older failures not shown.");
  assert.equal(hiddenFailures(wrong, 101), "1 older failure not shown.");
  assert.equal(hiddenFailures(wrong, 100), null);
  assert.equal(hiddenFailures({ id: "merge", items: [] }, 104), null);
});

test("an older page adds its rows under the groups and never among the rows already read", () => {
  const first = [merge(1, 6), answer(41, "autopilot", 5)];
  const boundary = at(5);
  const before = feed(first, boundary);
  const after = feed([...first, merge(3, 4), answer(40, "auto", 3)], boundary);
  assert.deepEqual(after.groups, before.groups);
  assert.deepEqual(after.older.map(itemKey), [itemKey(merge(3, 4)), itemKey(answer(40, "auto", 3))]);
});

test("what a machine answered takes the double chevron and opens its ask; only a merge takes the check", () => {
  for (const kind of ["autopilot", "auto", "lead"]) {
    const row = rowOf(answer(41, kind, 1));
    assert.equal(row.mark, "auto", kind);
    assert.equal(row.href, "/asks/41");
  }
  assert.match(rowOf(answer(41, "autopilot", 1)).label, /^Answered by autopilot$/);
  assert.equal(rowOf(merge(1, 6)).mark, "done");
  assert.deepEqual(rowOf({ ...merge(1, 6), task: null, key: "ENG-1", runner: "desktop" }).parts, ["on desktop"], "another runner's merge names it");
  assert.equal(rowOf({ kind: "failed", line: "Export failed", times: 1, task: null, key: "linear:ENG-2", runner: "desktop" }).href, "/tasks/desktop:linear%3AENG-2", "another runner's failed task opens its page here");
  assert.equal(rowOf({ ...merge(1, 6), task: null, key: "ENG-1", runner: "desktop" }).href, "/tasks/desktop:ENG-1");
});

test("a report written since the start joins the feed and opens at its own address", () => {
  const reports = [{ task: 21, date: "2026-12-26", greeting: "Good morning", put: at(6), runner: null }, { task: "laptop:4", date: "2026-12-24", greeting: "Hi", put: "2026-12-24T06:00:00Z", runner: "laptop" }];
  const items = reportItems(reports, at(0));
  assert.deepEqual(items.map((item) => item.task), [21]);
  assert.equal(rowOf(reportItems(reports, null)[1]).href, "/history?report=laptop%3A4");
  assert.deepEqual(rowOf(reportItems(reports, null)[1]).parts, ["2026-12-24", "on laptop"]);
});

test("the head counts what it loaded, with a plus while older pages wait, and says when it starts", () => {
  assert.deepEqual(tally([merge(1, 6), answer(41, "auto", 1)], true, 0), [["1+", "merged"], ["1+", "answered for you"], ["0", "failed"]]);
  const now = new Date(2026, 11, 26, 8, 0).getTime();
  assert.deepEqual(sinceWords(new Date(2026, 11, 25, 22, 40).toISOString(), now), { title: "Since 22:40 last night", span: "9 h 20 min." });
  assert.deepEqual(sinceWords(new Date(2026, 11, 26, 7, 30).toISOString(), now), { title: "Since 07:30", span: "30 min." });
});
