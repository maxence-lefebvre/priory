import { test } from "node:test";
import assert from "node:assert/strict";
import { SLOP, moveById, moveId, movedLine, pressPhase, sortAbbots, stepOf } from "./abbots.js";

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
