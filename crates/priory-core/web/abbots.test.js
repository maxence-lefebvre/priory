import { test } from "node:test";
import assert from "node:assert/strict";
import { SLOP, directoryLine, latestReading, moveById, moveId, movedLine, nextWake, planRungs, pressPhase, sortAbbots, stepOf, triageSaid, unplaced, untilWords, viewOf } from "./abbots.js";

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

test("a directory row says its state once, its next wake and how far its plan has come", () => {
  const now = Date.parse("2026-12-21T12:00:00Z");
  const base = { journal: "abbot-a", needs: [], state: "asleep", automations: [{ trigger: "t", next: null }], projects: [{ name: "P", next_wake: null, progress: { done: 2, planned: 6 } }] };
  assert.equal(directoryLine(base, now), "2 of 6 steps done");
  assert.equal(directoryLine({ ...base, state: "paused" }, now), "Paused, 2 of 6 steps done");
  assert.equal(directoryLine({ ...base, automations: [], projects: [] }, now), "No trigger");
  assert.equal(directoryLine({ ...base, from: { runner: "desktop", at: "2026-12-21T09:00:00Z" } }, now), "desktop is silent, 2 of 6 steps done");
});
