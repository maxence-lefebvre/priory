import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dossier, everyPart, refusal } from "./reports.js";

process.env.TZ = "UTC";

// `/api/reports/latest` as `priory report show --json` prints it.
const fixture = (name) => JSON.parse(readFileSync(new URL(`./fixtures/${name}`, import.meta.url), "utf8"));
const read = fixture("report.json");
const now = Date.parse("2026-11-20T08:30:00Z");
const rows = (view) => view.sections.flatMap((section) => section.rows);

test("sections keep the report's own order", () => {
  assert.deepEqual(dossier(read, { now }).sections.map((section) => section.id), ["reading", "slack", "sentry", "agree", "blocked", "moved", "numbers", "ci", "spend", "notes"]);
});

test("a block section draws its block, and the rows that stand in for it are left out", () => {
  const blocks = dossier(read, { now }).sections.slice(6).map((section) => [section.id, section.count, section.rows.length, section.block.kind]);
  assert.deepEqual(blocks, [["numbers", 2, 0, "stats"], ["ci", 3, 0, "chart"], ["spend", 2, 0, "table"], ["notes", 1, 0, "prose"]]);
});

test("each part is named as the daemon's anchor names it, and quotes what the daemon stores", () => {
  const parts = everyPart(dossier(read, { now })).filter((part) => part.kind !== "row").map((part) => [part.quote, part.anchor]);
  assert.deepEqual(parts, [
    ["Two fixes ship today, one pick waits", { kind: "headline" }],
    ["Open PRs: 41 (was 35)", { kind: "stat", section: "numbers", label: "Open PRs" }],
    ["CI median: 9 min (was 12 min)", { kind: "stat", section: "numbers", label: "CI median" }],
    ["Mon: 12 min (was 11 min)", { kind: "chart", section: "ci", label: "Mon" }],
    ["Tue: 10 min (was 12 min)", { kind: "chart", section: "ci", label: "Tue" }],
    ["Wed: 9 min (was 10 min)", { kind: "chart", section: "ci", label: "Wed" }],
    ["web · $12.40", { kind: "table", section: "spend", index: 0 }],
    ["api · $3.50", { kind: "table", section: "spend", index: 1 }],
    ["The cache review waits on **one** answer: ship it today or after the freeze.", { kind: "prose", section: "notes", index: 0 }],
  ]);
  const long = structuredClone(read);
  long.report.sections[9].text = `${"é".repeat(300)}\n\n  \nSecond\nline`;
  const prose = dossier(long, { now }).sections[9].parts;
  assert.deepEqual(prose.map((part) => [Array.from(part.quote).length, part.anchor.index]), [[281, 0], [11, 1]], "a paragraph ends at a blank line, and a quote at 280 characters and its …");
});

test("a thread shows on its part with the quote it was written on, and one whose part is gone under the report's head", () => {
  const report = structuredClone(read);
  const thread = { author: "person", text: "Why up?", created: "2026-11-20T08:05:00Z", resolved: false, replies: [] };
  report.report.comments = [
    { ...thread, id: 7, anchor: { kind: "stat", section: "numbers", label: "Open PRs" }, quote: "Open PRs: 38 (was 35)", part: "changed" },
    { ...thread, id: 8, anchor: { kind: "table", section: "spend", index: 1 }, quote: "api · $3.50", part: "here" },
    { ...thread, id: 9, anchor: { kind: "prose", section: "notes", index: 2 }, quote: "An old paragraph", part: "gone" },
    { ...thread, id: 10, anchor: { kind: "headline" }, quote: "Two fixes ship today, one pick waits", part: "here" },
  ];
  const view = dossier(report, { now });
  const on = Object.fromEntries(everyPart(view).filter((part) => part.threads.length).map((part) => [part.id, part.threads.map((each) => [each.id, each.quote, each.part])]));
  assert.deepEqual(on, {
    '["headline"]': [[10, "Two fixes ship today, one pick waits", "here"]],
    '["stat","numbers","Open PRs"]': [[7, "Open PRs: 38 (was 35)", "changed"]],
    '["table","spend",1]': [[8, "api · $3.50", "here"]],
  });
  assert.deepEqual(view.gone.map((each) => [each.id, each.quote]), [[9, "An old paragraph"]]);
  assert.deepEqual(dossier(report, { now, query: "api" }).sections.map((section) => section.id), ["spend"], "a search finds a table row, and shows its table");
});

test("a pick is open with its options, agreed once chosen, and applied once the workflow says so", () => {
  const picks = rows(dossier(read, { now })).filter((row) => row.pick).map((row) => [row.id, row.pick.state, row.pick.chosen]);
  assert.deepEqual(picks, [
    ['["sentry","eng-2409"]', "applied", "Take"],
    ['["sentry","eng-2413"]', "open", null],
    ['["agree",0]', "agreed", "Take"],
    ['["agree",1]', "open", null],
  ]);
});

test("an agreed pick keeps its options to change, and an applied one offers none", () => {
  const picks = Object.fromEntries(rows(dossier(read, { now })).filter((row) => row.pick).map((row) => [row.id, row.pick]));
  assert.deepEqual(picks['["agree",0]'].options.map((option) => [option.label, option.key]), [["Take", "1"], ["Later", "2"], ["Drop", "3"]]);
  assert.deepEqual(picks['["sentry","eng-2409"]'].options, []);
  // A change refused because someone else changed it, or the workflow applied it meanwhile.
  const sent = { pick: "2026-11-20_agree_priory-schedules", option: "Later", revision: 3, from: "Take" };
  const changed = structuredClone(read);
  changed.report.sections[3].rows[0].pick.chosen = "Drop";
  assert.equal(refusal(sent, changed, "pick is at revision 4"), "Already picked Drop.");
  const applied = structuredClone(read);
  applied.report.sections[3].rows[0].pick.applied = "scheduled";
  assert.equal(refusal(sent, applied, "pick is already Take"), "Already picked Take.");
  const moved = { revision: 8, report: { ...read.report, revision: 5 } };
  assert.equal(refusal(sent, moved, "pick is at revision 5"), "The report changed to revision 5. Read it and pick again.");
});

test("a search keeps the rows whose key, text, meta, owner or threads hold it, in their sections", () => {
  const found = (query, report = read) => dossier(report, { now, query }).sections.map((section) => [section.id, section.rows.map((row) => row.key ?? row.id)]);
  assert.deepEqual(found("pri-6"), [["blocked", ["PRI-69"]], ["moved", ["PRI-63", "PRI-60"]]]);
  assert.deepEqual(found("  on sam "), [["blocked", ["PRI-55"]]]);
  assert.deepEqual(found("18:00"), [["sentry", ["ENG-2409"]]]);
  assert.equal(dossier(read, { now, query: "pri-6" }).found, 3);
  assert.equal(dossier(read, { now }).found, null);
  assert.deepEqual(found("nothing like this"), []);
  const commented = structuredClone(read);
  commented.report.sections[2].rows[1].comments = [{ id: 1, author: "person", text: "Check the release branch", created: "2026-11-20T08:05:00Z", resolved: false,
    replies: [{ id: 2, author: "agent", text: "It is clean", created: "2026-11-20T08:07:00Z" }] }];
  assert.deepEqual(found("is clean", commented), [["sentry", ["ENG-2413"]]]);
  // The section keeps its own count; the search counts what it found.
  assert.equal(dossier(read, { now, query: "pri-6" }).sections[1].count, 2);
});

test("threads sit under their row, oldest first, with their replies and resolved state", () => {
  const report = structuredClone(read);
  report.report.sections[2].rows[1].comments = [
    { id: 1, author: "person", text: "Check the release branch first", created: "2026-11-20T08:05:00Z", resolved: false,
      replies: [{ id: 2, author: "agent", text: "It is clean", created: "2026-11-20T08:07:00Z" }] },
    { id: 3, author: "person", text: "Done", created: "2026-11-20T08:10:00Z", resolved: true, replies: [] },
  ];
  const row = rows(dossier(report, { now })).find((candidate) => candidate.target === "eng-2413");
  assert.deepEqual(row.threads, [
    { id: 1, author: "person", when: "08:05", text: "Check the release branch first", resolved: false, quote: null, part: "here",
      replies: [{ id: 2, author: "agent", when: "08:07", text: "It is clean" }] },
    { id: 3, author: "person", when: "08:10", text: "Done", resolved: true, quote: null, part: "here", replies: [] },
  ]);
});

test("a refused pick says whether another choice took it or the report moved on", () => {
  const sent = { pick: "2026-11-20_sentry_eng-2413", option: "Take", revision: 3 };
  const revised = fixture("report-revised.json");
  assert.equal(refusal(sent, revised, "pick 2026-11-20_sentry_eng-2413 is already Later"), "Already picked Later.");
  assert.equal(refusal(sent, null, "the connection dropped"), "Not sent: the connection dropped.");
});

test("a filter a section no longer offers keeps every row, so no section empties without a chip to clear it", () => {
  const section = (filters, id) => dossier(read, { now, filters }).sections.find((each) => each.id === id);
  const shown = (filters, id) => section(filters, id).rows.map((row) => row.id);
  // A filter kept from another report, on a section of rows without a pick, which shows no chips.
  assert.deepEqual(shown({ blocked: { state: "open" } }, "blocked"), shown({}, "blocked"));
  assert.equal(section({ blocked: { state: "open" } }, "blocked").chips, null);
  // A recommends chip the section no longer lists.
  assert.deepEqual(shown({ sentry: { recommends: ["Gone"] } }, "sentry"), shown({}, "sentry"));
  // Take is recommended only on a picked row, so the open chip lists no Take chip to clear.
  assert.deepEqual(shown({ sentry: { state: "open", recommends: ["Take"] } }, "sentry"), ['["sentry","eng-2413"]']);
});

test("a row without an id shows its threads by its section and place", () => {
  const report = structuredClone(read);
  const thread = { id: 4, author: "person", text: "Worth it?", created: "2026-11-20T08:05:00Z", resolved: false, replies: [], quote: "x" };
  report.report.comments = [
    { ...thread, anchor: { kind: "row", section: "reading", index: 1 }, part: "here" },
    { ...thread, id: 5, anchor: { kind: "row", section: "reading", index: 0 }, part: "gone" },
  ];
  const reading = rows(dossier(report, { now })).filter((row) => row.section === "reading");
  assert.deepEqual(reading.map((row) => row.threads.map((each) => each.id)), [[], [4]], "a gone thread shows on no row");
});

test("a finished report's comments go to its abbot, and with nobody to read them they are closed", async () => {
  const { readerOf, abbotLater } = await import("./reports.js");
  const writer = { abbot: { id: "lark", name: "Lark" } };
  const lark = { kind: "abbot", task: "done", abbot: { id: "lark", name: "Lark", state: "capped", until: "2026-11-21T08:00:00Z" } };
  assert.deepEqual(readerOf({ writer, reader: lark }, "done"), { closed: null, abbot: { name: "Lark", task: "done", state: "capped", until: "2026-11-21T08:00:00Z" }, to: "Lark" });
  assert.deepEqual(readerOf({ writer, reader: { kind: "nobody", task: "failed", why: "task 7 is failed, and no abbot wrote its report" } }, "running").closed,
    { task: "failed", why: "task 7 is failed, and no abbot wrote its report" });
  assert.deepEqual(readerOf({ writer, reader: { kind: "task" } }, "done"), { closed: null, abbot: null, to: "Lark" });
  // A server before `reader`: this machine's ended task closes, another runner's stays open.
  assert.deepEqual(readerOf({ writer }, "dropped").closed, { task: "dropped", why: null });
  assert.equal(readerOf({ writer, runner: "b" }, undefined).closed, null);
  assert.equal(abbotLater(readerOf({ writer, reader: lark }).abbot, () => "08:00"), "Lark is at its day cap: it reads them after 08:00.");
  assert.equal(abbotLater({ name: "Lark", state: "asleep", until: null }, () => ""), null);
});
