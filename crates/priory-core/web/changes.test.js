import { test } from "node:test";
import assert from "node:assert/strict";
import { againstOf, changeWords, changesOf, compareHref, compareOf, placeOf, seriesDays } from "./changes.js";

process.env.TZ = "Europe/Paris";

const TODAY = "2026-12-29";
const changes = (fields) => ({ with: 29, date: "2026-12-28", runner: null, cut: null, new: 3, gone: 2, kept: 2, uncounted: 0, fresh: [["s", 0], ["s", 2], ["t", 1]], sections: { s: { items: 4, new: 2 }, t: { items: 1, new: 1 } }, ...fields });

test("the head counts new and gone since the day of the report before", () => {
  const seen = changesOf(changes(), TODAY);
  assert.equal(seen.words, "3 new and 2 gone since Mon 28 Dec");
  assert.deepEqual([...seen.tagged], [placeOf("s", 0), placeOf("s", 2), placeOf("t", 1)]);
  assert.equal(seen.notes.size, 0);
});

test("a count of none is left out, and nothing changed says so in few words", () => {
  assert.equal(changesOf(changes({ gone: 0 }), TODAY).words, "3 new since Mon 28 Dec");
  assert.equal(changesOf(changes({ new: 0, fresh: [] }), TODAY).words, "2 gone since Mon 28 Dec");
  assert.equal(changesOf(changes({ new: 0, gone: 0, fresh: [] }), TODAY).words, "Same rows as Mon 28 Dec");
});

test("a first report, a report with no compared row and a report before on its runner say nothing", () => {
  assert.equal(changesOf(null, TODAY), null);
  assert.equal(changesOf(changes({ cut: "laptop", new: null, gone: null, kept: null }), TODAY), null);
  assert.equal(changesOf(changes({ new: 0, kept: 0, gone: 5, fresh: [] }), TODAY).words, null);
});

test("a section of a 300-row report where most rows are new says how many and tags none of them", () => {
  const fresh = [...Array.from({ length: 200 }, (_, at) => ["moved", at]), ...Array.from({ length: 20 }, (_, at) => ["backlog", 80 + at])];
  const seen = changesOf(changes({ new: 220, gone: 170, kept: 80, fresh, sections: { backlog: { items: 100, new: 20 }, moved: { items: 200, new: 200 } } }), TODAY);
  assert.equal(seen.words, "220 new and 170 gone since Mon 28 Dec");
  assert.deepEqual([...seen.notes], [["moved", "all new"]]);
  assert.equal(seen.tagged.size, 20);
  assert.ok(seen.tagged.has(placeOf("backlog", 99)) && !seen.tagged.has(placeOf("moved", 0)));
});

test("a section mostly but not all new says how many of how many", () => {
  const seen = changesOf(changes({ fresh: [["s", 0], ["s", 1], ["s", 2]], sections: { s: { items: 4, new: 3 } } }), TODAY);
  assert.deepEqual([...seen.notes], [["s", "3 of 4 new"]]);
});

test("a small section keeps its tags, though each of its rows is new", () => {
  const seen = changesOf(changes({ fresh: [["t", 0], ["t", 1], ["t", 2]], sections: { t: { items: 3, new: 3 } } }), TODAY);
  assert.equal(seen.notes.size, 0);
  assert.equal(seen.tagged.size, 3);
});

test("Compare opens against the report before, else the one after", () => {
  assert.equal(againstOf({ changes: { with: "a:9" }, older: "a:9", newer: 7 }), "a:9");
  assert.equal(againstOf({ changes: null, older: null, newer: 7 }), 7);
  assert.equal(againstOf({ changes: null, older: null, newer: null }), null);
  assert.equal(compareHref("a:9", 7), "/reports/a%3A9?against=7");
});

test("a number's change says its sign, or same, or nothing when a side is missing", () => {
  assert.equal(changeWords(41, 35), "+6");
  assert.equal(changeWords(2070, 2318), "-248");
  assert.equal(changeWords(2, 2), "same");
  assert.equal(changeWords(14, null), "");
});

test("the series' last reports run oldest first with their weekday and date", () => {
  const reports = [{ task: 40, series: "trigger/morning", date: "2026-12-29" }, { task: 39, series: "trigger/stock", date: "2026-12-29" }, { task: 29, series: "trigger/morning", date: "2026-12-28" }];
  assert.deepEqual(seriesDays(reports, "trigger/morning", TODAY).map(({ task, weekday, date }) => [task, weekday, date]), [["29", "Mo", 28], ["40", "Tu", 29]]);
  assert.deepEqual(seriesDays(reports, null, TODAY), []);
});

test("Compare groups numbers by section and names both days", () => {
  const compared = {
    series: "trigger/morning",
    report: { task: 40, date: "2026-12-29", cut: null },
    against: { task: 29, date: "2026-12-28", cut: null },
    stats: [{ section: "n", title: "Overnight", label: "Orders", unit: null, now: 41, then: 35 }, { section: "n", title: "Overnight", label: "Errors", unit: "per hour", now: 14, then: null }],
    new: [{ key: "SHOP-431" }], gone: [], kept: [{ key: "SHOP-1" }], uncounted: 2,
  };
  const view = compareOf(compared, TODAY);
  assert.equal(view.title, "Tue 29 Dec against Mon 28 Dec");
  assert.equal(view.series, "Morning");
  assert.deepEqual(view.columns, ["Mon 28", "Tue 29"]);
  assert.deepEqual(view.numbers[0].rows.map((row) => [row.label, row.change]), [["Orders", "+6"], ["Errors, per hour", ""]]);
  assert.deepEqual(view.groups.map((group) => [group.title, group.rows.length]), [["New", 1], ["Gone", 0], ["Still here", 1]]);
  assert.equal(view.same, false);
  const cut = compareOf({ ...compared, against: { task: "a:9", date: "2026-12-28", cut: 600000, runner: "a" }, new: null, gone: null, kept: null }, TODAY);
  assert.deepEqual([cut.groups, cut.cut], [[], { words: "Mon 28 Dec", runner: "a", kb: 586 }]);
});
