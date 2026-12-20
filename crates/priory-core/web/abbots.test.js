import { test } from "node:test";
import assert from "node:assert/strict";
import { moveId, movedLine, sortAbbots, stepOf } from "./abbots.js";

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
