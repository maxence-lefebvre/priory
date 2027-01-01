import { test } from "node:test";
import assert from "node:assert/strict";
import { SLOP, aboutChip, conversation, directoryLine, forYou, latestReading, moveById, moveId, movedLine, nextWake, planRungs, pressPhase, reportCards, reportHref, reportRows, sortAbbots, stepOf, triageSaid, unplaced, untilWords, viewOf, wakeBars, withCards } from "./abbots.js";

const FACTORY = ["bonjour", "lookout", "scribe"].map((id) => ({ id, name: id }));
const ids = (abbots) => abbots.map((abbot) => abbot.id);

test("the saved order leads, an id no abbot has is dropped, and a new abbot follows in factory order", () => {
  assert.deepEqual(ids(sortAbbots(FACTORY, ["scribe", "bonjour", "lookout"])), ["scribe", "bonjour", "lookout"]);
  assert.deepEqual(ids(sortAbbots(FACTORY, ["ghost", "scribe", "scribe"])), ["scribe", "bonjour", "lookout"]);
  const added = [...FACTORY, { id: "wren", name: "Wren" }];
  assert.deepEqual(ids(sortAbbots(added, ["scribe", "bonjour", "lookout"])), ["scribe", "bonjour", "lookout", "wren"]);
});

test("with no saved order the abbots keep factory order", () => {
  assert.deepEqual(ids(sortAbbots(FACTORY, [])), ids(FACTORY));
  assert.deepEqual(ids(sortAbbots(FACTORY)), ids(FACTORY));
});

test("a move takes one id to its new place and clamps at the ends", () => {
  assert.deepEqual(moveId(["a", "b", "c"], 2, 0), ["c", "a", "b"]);
  assert.deepEqual(moveId(["a", "b", "c"], 0, 1), ["b", "a", "c"]);
  assert.deepEqual(moveId(["a", "b", "c"], 0, -1), ["a", "b", "c"]);
  assert.deepEqual(moveId(["a", "b", "c"], 2, 3), ["a", "b", "c"]);
});

test("only Alt with Up or Down moves an abbot, and the line names its new place", () => {
  assert.equal(stepOf({ key: "ArrowUp", altKey: true }), -1);
  assert.equal(stepOf({ key: "ArrowDown", altKey: true }), 1);
  assert.equal(stepOf({ key: "ArrowDown", altKey: false }), 0);
  assert.equal(stepOf({ key: "ArrowUp", altKey: true, shiftKey: true }), 0);
  assert.equal(stepOf({ key: "Enter", altKey: true }), 0);
  assert.equal(movedLine("Scribe", 0, 3), "Scribe moved to position 1 of 3.");
});

const press = (...steps) => steps.reduce((phase, [event, distance]) => pressPhase(phase, event, distance), "pressed");

test("a press held still stays armed, however long it was held", () => {
  assert.equal(press(["hold"]), "armed");
  assert.equal(press(["hold"], ["move", SLOP]), "armed");
});

test("only a held press that then moves lifts, and a lifted press stays lifted", () => {
  assert.equal(press(["hold"], ["move", SLOP + 1]), "lifted");
  assert.equal(press(["hold"], ["move", SLOP + 1], ["move", 0]), "lifted");
});

test("a press that moves before its hold ends is a scroll, and never lifts", () => {
  assert.equal(press(["move", SLOP + 1]), null);
  assert.equal(press(["move", SLOP + 1], ["hold"], ["move", 40]), null);
});

const order = (list) => list.map((abbot) => abbot.id).join(" ");
const of = (...names) => names.map((id) => ({ id }));

test("a drop moves the dragged abbot by its id, onto an order that changed during the drag", () => {
  assert.equal(order(moveById(of("a", "b", "c"), "a", 2)), "b c a");
  // Another device moved c to the top while a was held at place 2: a still lands at place 2, and c stays first.
  assert.equal(order(moveById(of("c", "a", "b"), "a", 2)), "c b a");
  // An index from the older order would have moved c, the abbot now at a's old place.
  assert.equal(order(moveById(of("c", "a", "b"), "a", 0)), "a c b");
  assert.equal(order(moveById(of("a", "b"), "a", 5)), "b a");
  assert.equal(order(moveById(of("a", "b"), "gone", 0)), "a b");
});

test("an address opens its view, and the older parts still land", () => {
  assert.deepEqual(viewOf(""), { view: "talk", journal: false });
  assert.deepEqual(viewOf("#watching"), { view: "watching", journal: false });
  assert.deepEqual(viewOf("#plan"), { view: "plan", journal: false });
  assert.deepEqual(viewOf("#reports"), { view: "reports", journal: false });
  assert.deepEqual(viewOf("#work"), { view: "plan", journal: false }, "Work held the projects, workers and closed items");
  for (const hash of ["#journal", "#documents", "#entry-j9"]) assert.deepEqual(viewOf(hash), { view: "watching", journal: true }, hash);
  assert.deepEqual(viewOf("#ask-4"), { view: "talk", journal: false });
});

const AT = (iso) => ({ trigger: iso, next: iso, when: `at ${iso}` });

test("the next wake is the earliest trigger or project wake, and the daily compaction is none", () => {
  const panel = { journal: "abbot-a", automations: [AT("2026-12-21T09:00:00Z"), { trigger: "abbot-a-compact", next: "2026-12-21T01:00:00Z" }, { trigger: "alerts", next: null }], projects: [{ name: "Admin", next_wake: "2026-12-21T08:30:00Z" }] };
  assert.deepEqual(nextWake(panel), { at: "2026-12-21T08:30:00Z", project: "Admin" });
  assert.deepEqual(nextWake({ ...panel, projects: [] }), { at: "2026-12-21T09:00:00Z", trigger: "2026-12-21T09:00:00Z", when: "at 2026-12-21T09:00:00Z" });
  assert.equal(nextWake({ journal: "abbot-a", automations: [] }), null);
});

test("the time to a wake reads in minutes, then hours, and not past a day", () => {
  const now = Date.parse("2026-12-21T14:18:00Z");
  assert.equal(untilWords("2026-12-21T14:30:00Z", now), "in 12 minutes");
  assert.equal(untilWords("2026-12-21T14:19:00Z", now), "in 1 minute");
  assert.equal(untilWords("2026-12-21T17:23:00Z", now), "in 3 h 5 min");
  assert.equal(untilWords("2026-12-21T16:18:00Z", now), "in 2 h");
  assert.equal(untilWords("2026-12-23T14:18:00Z", now), null);
  assert.equal(untilWords("2026-12-21T14:00:00Z", now), null);
});

test("a trigger's latest reading is its newest wake, and no wake reads as nothing", () => {
  const at = new Date();
  at.setHours(13, 58, 0, 0);
  const wakes = [{ trigger: "deploys", at: at.toISOString(), what: "Deploy to shop/main." }, { trigger: "deploys", at: "2026-01-01T00:00:00Z", what: "older" }];
  assert.equal(latestReading({ trigger: "deploys" }, wakes), "Woke at 13:58: Deploy to shop/main");
  assert.equal(latestReading({ trigger: "nightly" }, wakes), null);
});

test("a triage's sentence joins its wake, the newest first, and an entry with no summary gives none", () => {
  const said = triageSaid([{ body: { wake: 5, summary: "The report left 3 picks open" } }, { body: { wake: 5, summary: "older" } }, { body: { wake: 6, outcome: "note" } }, { body: "text" }]);
  assert.deepEqual([...said], [[5, "The report left 3 picks open"]]);
});

test("a plan's issues become rungs: their state in words, what each waits on, and the first not done is current", () => {
  const rungs = planRungs([
    { id: "ENG-1", title: "Cache", state: "done", tasks: [] },
    { id: "ENG-2", title: "Quarantine", state: "your_turn", tasks: [{ id: 4 }], tasks_left_out: 2 },
    { id: "ENG-3", title: "Retry", state: "waiting", on: ["ENG-2"], waits: "ENG-2 merges", tasks: [] },
    { id: null, title: "Renew", state: "waiting", on: [], waits: "the vendor", tasks: [] },
    { id: "ENG-5", title: "", state: "next", tasks: [] },
  ]);
  assert.deepEqual(rungs.map((rung) => [rung.state, rung.word, rung.current]), [["done", "Done", false], ["yours", "Your turn", true], ["waiting", "Waiting on ENG-2", false], ["waiting", "Waiting", false], ["next", "Next", false]]);
  assert.equal(rungs[3].note, "the vendor", "a wait on no issue of the plan says what it waits on");
  assert.equal(rungs[4].title, "ENG-5", "an issue with no title shows its id");
  assert.deepEqual([rungs[1].tasks.length, rungs[1].more], [1, 2]);
});

test("a worker shows once: under its step, else among the tasks given out with no step", () => {
  const projects = [{ issues: [{ tasks: [{ id: 21 }] }] }];
  assert.deepEqual(unplaced([{ id: 21 }, { id: 22 }], projects).map((worker) => worker.id), [22]);
  assert.deepEqual(unplaced(null, projects), []);
});

test("a directory row says its state beside the name, whatever waits on the person, and its next wake under it", () => {
  const now = Date.parse("2026-12-21T12:00:00Z");
  const base = { journal: "abbot-a", needs: [], state: "asleep", automations: [{ trigger: "t", next: null }], projects: [{ name: "P", next_wake: null, progress: { done: 2, planned: 6 } }] };
  assert.deepEqual(directoryLine(base, now), { state: null, kind: "asleep", line: null }, "the plan's steps are the side column's");
  assert.deepEqual(directoryLine({ ...base, state: "paused" }, now), { state: "Paused", kind: "paused", line: null });
  const stopped = { kind: "failed", id: 9, what: "It failed." };
  const ask = { kind: "ask", id: 4, what: "Post it?" };
  assert.equal(directoryLine({ ...base, state: "awake", needs: [stopped, ask] }, now).state, "Awake", "its asks and stopped tasks hide no state");
  assert.equal(directoryLine({ ...base, automations: [], projects: [] }, now).line, "No trigger");
  assert.match(directoryLine({ ...base, automations: [{ trigger: "t", next: "2026-12-22T06:00:00Z" }] }, now).line, /^Next wake \w{3} \d\d:\d\d$/);
  assert.equal(directoryLine({ ...base, from: { runner: "desktop", at: "2026-12-21T09:00:00Z" } }, now).state, "desktop is silent");
  const timed = { ...base, automations: [{ trigger: "t", next: "2026-12-22T06:00:00Z" }] };
  assert.deepEqual(directoryLine({ ...timed, state: "paused" }, now), { state: "Paused", kind: "paused", line: null }, "a paused abbot's row leaves its next wake out, as its page does");
  assert.equal(directoryLine({ ...timed, state: "capped" }, now).line, null, "so does a capped one's");
});

test("the wake bars read oldest first, name both ends and count each outcome in words", () => {
  const at = (hhmm) => `2026-12-17T${hhmm}:00`;
  const wakes = [
    { id: 4, at: at("09:00"), verdict: null, state: "running", cost: 0.1 },
    { id: 3, at: at("08:00"), verdict: "ignore", state: "done", cost: 0.05 },
    { id: 2, at: at("07:30"), verdict: "act", state: "done", cost: 0.4 },
    { id: 1, at: at("07:00"), verdict: "act", state: "done", cost: 0.2 },
  ];
  const shown = wakeBars(wakes);
  assert.deepEqual(shown.bars.map((bar) => [bar.id, bar.share]), [[1, 0.5], [2, 1], [3, 0], [4, 0.25]], "oldest first, tall as its cost, a wake that went back to sleep flat");
  assert.match(shown.first, /^\w{3} 07:00$/);
  assert.match(shown.last, /^\w{3} 09:00$/);
  assert.equal(shown.words, "2 acted, 1 went back to sleep, 1 still running.");
  assert.equal(wakeBars([wakes[2]]).last, null, "one wake names one end");
  assert.equal(wakeBars([]), null);
});

test("For you lists each stopped task before each ask, and calls a breaker's ask a pause", () => {
  const ask = { kind: "ask", id: 4, task: 1, what: 'Post it? ["post","skip"]', since: "2026-12-18T06:05:00Z" };
  const rows = forYou([
    { id: "a", name: "A", needs: [ask] },
    { id: "b", name: "B", needs: [{ kind: "blocked", id: 7, task: 7, what: "Tests failed.", since: ask.since }] },
    { id: "c", name: "C", breaker: { ask: 9 }, needs: [{ ...ask, id: 9 }] },
  ]);
  assert.deepEqual(rows.map((row) => [row.title, row.words, row.href]), [
    ["B's task stopped", "Tests failed.", "/tasks/7"],
    ["C paused itself", "Post it?", "/abbots/c?ask=9"],
    ["A asks", "Post it?", "/abbots/a?ask=4"],
  ]);
});

test("an abbot's report row says when it is for, its headline, a line only when it says more, and its open picks", () => {
  const now = Date.parse("2026-12-31T12:00:00Z");
  const rows = reportRows([
    { task: "a:7", date: "2026-12-29", put: "2026-12-29T12:02:00Z", greeting: "Good morning", headline: "A calm night", line: "41 orders.", picks: { open: 4, total: 5 }, runner: "a" },
    { task: 3, date: "2026-12-28", put: "2026-12-28T12:02:00Z", greeting: "Good morning", headline: "Good morning", line: "Good morning", picks: { open: 1, total: 1 }, runner: null },
    { task: 2, date: "2026-12-27", put: null, greeting: "", headline: null, line: null, picks: { open: 0, total: 0 }, runner: null },
  ], now);
  assert.match(rows[0].when, /^Tue 29 Dec, \d\d:\d\d$/);
  assert.deepEqual(rows.map(({ headline, line, picks, runner }) => [headline, line, picks, runner]), [
    ["A calm night", "41 orders.", "4 picks open", "a"],
    ["Good morning", null, "1 pick open", null],
    ["Report", null, null, null],
  ]);
  assert.equal(rows[2].when, "Sun 27 Dec");
  assert.equal(reportHref("lark", "a:7"), "/abbots/lark?report=a%3A7#reports");
  assert.equal(reportHref("lark"), "/abbots/lark#reports");
});

const WROTE = [
  { id: 9, at: "2026-12-29T07:30:00Z", trigger: "disk", source: "cloudwatch", report: null },
  { id: 8, at: "2026-12-29T07:00:00Z", trigger: "morning-brief", source: "schedule", report: 8 },
  { id: "laptop:schedule:weekly", at: "2026-12-29T06:00:00Z", trigger: "weekly", source: "schedule", report: "laptop:4" },
  { id: 6, at: "2026-12-29T05:00:00Z", trigger: "abbot-lark", source: "message", report: 6 },
];
const LISTED_REPORTS = [
  { task: 8, date: "2026-12-29", put: "2026-12-29T07:02:00Z", series: "trigger/morning-brief", headline: "A calm night", line: "41 orders.", picks: { open: 4, total: 5 } },
  { task: "laptop:4", date: "2026-12-29", put: "2026-12-29T06:05:00Z", headline: "Week 52", picks: { open: 0, total: 0 }, runner: "laptop" },
  { task: 3, date: "2026-12-28", put: "2026-12-28T09:00:00Z", headline: "Written by hand", picks: { open: 0, total: 0 } },
];

test("a report card comes from the listed row its wake names, oldest first, and a report no wake names gets none", () => {
  const cards = reportCards({ wakes: WROTE }, LISTED_REPORTS, Date.parse("2026-12-29T12:00:00Z"));
  assert.deepEqual(cards.map((card) => [card.id, card.card.woke, card.card.picks, card.at]), [
    ["report-laptop:4", "Weekly", null, "2026-12-29T06:05:00Z"],
    ["report-8", "Morning brief", "4 picks open", "2026-12-29T07:02:00Z"],
  ]);
  assert.deepEqual(reportCards({ wakes: null }, LISTED_REPORTS, 0), []);
});

test("a card sits after its wake's last note, else when its report was written, and before what this page has not sent", () => {
  const note = (id, at, task) => ({ id, at, task, seq: 1 });
  const messages = [note("n1", "2026-12-29T05:50:00Z", 5), note("n2", "2026-12-29T07:01:00Z", 8), note("n3", "2026-12-29T07:03:00Z", 8), note("n4", "2026-12-29T07:31:00Z", 9), { id: "sent", mine: true, state: "sending", at: "2026-12-29T08:00:00Z" }];
  const cards = reportCards({ wakes: WROTE }, LISTED_REPORTS, 0);
  assert.deepEqual(withCards(messages, cards).map((entry) => entry.id), ["n1", "report-laptop:4", "n2", "n3", "report-8", "n4", "sent"]);
  assert.deepEqual(withCards([{ id: "sent", mine: true, state: "failed", at: "2026-12-29T08:00:00Z" }], cards.slice(1)).map((entry) => entry.id), ["report-8", "sent"]);
  const asked = [{ id: "ask", open: true, at: "2026-12-29T06:30:00Z" }, { id: "heard", mine: true, at: "2026-12-29T06:40:00Z" }];
  assert.deepEqual(withCards(asked, cards.slice(1)).map((entry) => entry.id), ["ask", "heard", "report-8"], "an open ask and a heard message keep their time");
});

test("a message about a report carries a chip with the series' name and its day, and opens the report as this machine names it", () => {
  const now = Date.parse("2026-12-31T12:00:00Z");
  assert.deepEqual(aboutChip({ report: "desk:7", series: "trigger/nightly-backup", date: "2026-12-29" }, now), { report: "desk:7", words: "About Nightly backup, Tue 29 Dec" });
  assert.deepEqual(aboutChip({ report: 3, series: null, date: "2026-12-29" }, now), { report: "3", words: "About the report of Tue 29 Dec" });
  assert.deepEqual(aboutChip({ report: 3, series: null, date: null }, now), { report: "3", words: "About report 3" });
  assert.equal(aboutChip(null), null);
  const heard = [{ id: "h1", written: "2026-12-29T07:20:00Z", seq: 4, body: "why did this jump?", about: { task: 7, runner: "desk", series: "trigger/nightly", date: "2026-12-29", report: "desk:7" } },
    { id: "h2", written: "2026-12-29T07:21:00Z", seq: 5, body: "thanks" }];
  const [about, plain] = conversation({ needs: [] }, [], heard, []);
  assert.equal(about.about.report, "desk:7");
  assert.match(about.about.words, /^About Nightly, /);
  assert.equal(plain.about, null);
});
