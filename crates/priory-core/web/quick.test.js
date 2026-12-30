import { test } from "node:test";
import assert from "node:assert/strict";
import { deckOf, waitingOf } from "./desk.js";
import { quickAsks, rowState, runOrder, takes } from "./quick.js";

const ask = (id, extra = {}) => ({ id, state: "open", revision: 1, question: `Question ${id}?`, options: ["Yes", "No"], recommendation: "Yes", ...extra });
const held = { answer: "Yes", call: "c1", by: "serve", due: "2026-12-28T00:00:05Z" };
// Two plain asks, a merge, another runner's, a command, a plan, five options, and one whose answer is held.
const asks = [
  ask(1), ask(2),
  ask(3, { step: "merge", options: ["Merge", "Wait"], risk: ["irreversible"] }),
  ask("laptop:4", { runner: "laptop", submissions: [] }),
  ask(5, { command: { argv: ["make"], runs: ["Yes"] } }),
  ask(6, { approves_plan: true }),
  ask(7, { options: ["a", "b", "c", "d", "e"] }),
  ask(8, { pending: held }),
];
const desk = { ranked: asks.map((each) => ({ kind: "ask", id: each.id, turn: { party: "you" }, priority: "normal" })), items: [] };

test("Quick run takes the quick asks whose every option holdable allows, with a held one", () => {
  const deck = deckOf(desk);
  assert.deepEqual(quickAsks(deck, asks).map((each) => each.id), [1, 2, 8], "no merge, no other runner's, no command, no plan, no ask to read");
  assert.equal(takes(ask(9, { review: true })), false, "a review ask arms first");
  assert.equal(takes(ask(10, { command: { argv: ["make"], runs: ["Yes"] } })), false, "one option that runs a command keeps the ask out");
  assert.equal(takes(ask(11, { state: "answered" })), false);
});

test("a held answer leaves the Desk's turns until an Undo brings its ask back", () => {
  const deck = deckOf(desk);
  assert.equal(deck.length, 8);
  assert.equal(waitingOf(deck, asks).length, 7);
  const undone = asks.map((each) => (each.id === 8 ? { ...each, pending: null } : each));
  assert.equal(waitingOf(deckOf(desk), undone).length, 8);
});

test("the run keeps the order it first showed and puts a new ask at the end", () => {
  assert.deepEqual(runOrder(null, [ask(2), ask(1)]), ["2", "1"]);
  assert.deepEqual(runOrder(["2", "1"], [ask(3), ask(1)]), ["2", "1", "3"], "an answered ask keeps its row");
});

test("a row is open, held, sent, answered elsewhere, to read or gone", () => {
  const quick = (each) => takes(each);
  assert.equal(rowState(ask(1), null, quick), "open");
  assert.equal(rowState(ask(1, { pending: held }), "Yes", quick), "held");
  assert.equal(rowState(undefined, "Yes", quick), "sent", "the listing drops an ask once this page's answer applied");
  assert.equal(rowState(ask(1, { state: "answered", answer: "Yes" }), "Yes", quick), "sent");
  assert.equal(rowState(ask(1, { state: "answered", answer: "No" }), "Yes", quick), "elsewhere", "another device's answer won");
  assert.equal(rowState(ask(1, { state: "answered", answer: "No" }), null, quick), "elsewhere");
  assert.equal(rowState(ask(1, { revision: 2, options: ["Yes", "No", "Merge"], risk: ["irreversible"] }), null, quick), "reading", "new options that cannot be undone");
  assert.equal(rowState(ask(1, { state: "withdrawn" }), null, quick), "gone");
  assert.equal(rowState(undefined, null, quick), "gone");
});

test("an ask with a long text, a picture, a link or a plan is to read, out of Quick run", () => {
  const read = [ask(21, { text: "x".repeat(281) }), ask(22, { pictures: [{ path: "a.png" }] }), ask(23, { links: [{ url: "https://example.com" }] }), ask(24, { plan_file: { path: "plan.md" } })];
  const short = ask(25, { text: "x".repeat(280) });
  const all = [...read, short];
  const deck = deckOf({ ranked: all.map((each) => ({ kind: "ask", id: each.id, turn: { party: "you" }, priority: "warning" })), items: [] });
  assert.deepEqual(quickAsks(deck, all).map((each) => each.id), [25]);
});

test("Quick run takes its asks in the bands' order, the server's", () => {
  const ranked = [ask(2), ask(1)].map((each) => ({ kind: "ask", id: each.id, turn: { party: "you" }, priority: "warning" }));
  assert.deepEqual(quickAsks(deckOf({ ranked, items: [] }), [ask(1), ask(2)]).map((each) => each.id), [2, 1]);
});
